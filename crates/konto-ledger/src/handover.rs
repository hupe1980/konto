//! The books handed to the general ledger: the Übergabe.
//!
//! konto is the sub-ledger: open items stay here, the general ledger receives totals. An
//! Übergabe covers a stretch of the journal (everything booked since the previous one,
//! whatever its booking date), maps each Konto/Gegenkonto pair the journal derives to the
//! operator's accounts, and sums them per booking date, kind, debit and credit account. The
//! documents behind every posting travel with it, and a digest over konto's canonical
//! encoding (`konto/handover/v1`) seals all of it, so [`check`] can recompute a file
//! without konto.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use doubleentry::TreeHead;
use doubleentry::export::{DocumentRow, EntryRow, ExportRow, ExportScope, PairRow};
use doubleentry::log::Hash;
use konto_core::{
    Canon, CreditorId, Digest, Refusal, RefusalKind, day, format_date_de, format_eur,
};
use rust_decimal::Decimal;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use time::{Date, Month};

use crate::books::{BANK, Books, EXPENSES, INCOME, INPUT_VAT, OUTPUT_VAT, RECEIVABLES, ledger};

/// The most sections a mapping names per family.
pub const MAX_SECTIONS: usize = 1_000;
/// The most accounts a turnover report lists.
pub const MAX_TURNOVER: usize = 10_000;

/// Where konto's accounts land in the operator's general ledger: one creditor's Kontierung.
///
/// konto posts VAT itself, so every target account must be one that computes no tax; the
/// operator states it with `accounts_compute_no_tax`, after the tax adviser approved the
/// accounts. Money received and paid goes to a transit account (Geldtransit), which the
/// general ledger's own bank import clears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    /// The collective receivables account (Forderungen; Sammelkonto).
    pub receivables: String,
    /// The transit account for money received and paid out (Geldtransit).
    pub transit: String,
    /// The opening-balance account an import of another ledger is booked against
    /// (Saldenvorträge); needed only once an import exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<String>,
    /// Revenue per section key.
    #[serde(default, deserialize_with = "unique")]
    pub revenue: BTreeMap<String, String>,
    /// Expense per section key, for Gutschriften.
    #[serde(default, deserialize_with = "unique")]
    pub expense: BTreeMap<String, String>,
    /// VAT accounts per `{category}-{rate}`, such as `S-19`.
    #[serde(default, deserialize_with = "unique")]
    pub vat: BTreeMap<String, VatAccounts>,
    /// The adviser's confirmation that no target account computes tax.
    pub accounts_compute_no_tax: bool,
    /// The creditor's DATEV client, for Übergaben as DATEV booking batches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datev: Option<crate::extf::Settings>,
}

/// The two VAT accounts of one category and rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VatAccounts {
    /// Output VAT (Umsatzsteuer), from bills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Input VAT (Vorsteuer), from Gutschriften.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

/// A JSON object whose keys must be unique: a repeated key is a typo that would silently
/// redirect bookings.
fn unique<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct Unique<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> Visitor<'de> for Unique<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an object with unique keys")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, V>()? {
                if out.contains_key(&key) {
                    return Err(serde::de::Error::custom(format!("{key} steht doppelt")));
                }
                out.insert(key, value);
            }
            Ok(out)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}

fn valid_account(account: &str) -> bool {
    (1..=10).contains(&account.len()) && account.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn valid_key(key: &str) -> bool {
    (1..=100).contains(&key.len()) && !key.chars().any(char::is_control)
}

impl Mapping {
    /// Whether the mapping can be used.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::InvalidText`] naming the first field that is wrong.
    pub fn check(&self) -> Result<(), Refusal> {
        let wrong = |what: String| Err(Refusal::new(RefusalKind::InvalidText, what));
        if !self.accounts_compute_no_tax {
            return wrong(
                "accounts_compute_no_tax muss true sein: konto bucht die Umsatzsteuer selbst, \
                 Automatikkonten würden sie ein zweites Mal rechnen."
                    .into(),
            );
        }
        let mut accounts = vec![
            ("receivables", &self.receivables),
            ("transit", &self.transit),
        ];
        accounts.extend(self.opening.iter().map(|a| ("opening", a)));
        for (family, map) in [("revenue", &self.revenue), ("expense", &self.expense)] {
            if map.len() > MAX_SECTIONS {
                return wrong(format!(
                    "{family} nennt mehr als {MAX_SECTIONS} Abschnitte."
                ));
            }
            for (key, account) in map {
                if !valid_key(key) {
                    return wrong(format!("{family} hat einen ungültigen Abschnitt."));
                }
                accounts.push((family, account));
            }
        }
        if self.vat.len() > MAX_SECTIONS {
            return wrong(format!("vat nennt mehr als {MAX_SECTIONS} Steuersätze."));
        }
        for (key, pair) in &self.vat {
            if !valid_key(key) || (pair.output.is_none() && pair.input.is_none()) {
                return wrong(format!("vat.{key} braucht output oder input."));
            }
            accounts.extend(pair.output.iter().map(|a| ("vat", a)));
            accounts.extend(pair.input.iter().map(|a| ("vat", a)));
        }
        for (family, account) in accounts {
            if !valid_account(account) {
                return wrong(format!(
                    "{family}: „{account}“ ist kein Konto (1 bis 10 Buchstaben oder Ziffern)."
                ));
            }
        }
        match &self.datev {
            Some(settings) => settings.check(self),
            None => Ok(()),
        }
    }

    /// Every target account the mapping names.
    pub fn accounts(&self) -> impl Iterator<Item = &str> {
        [self.receivables.as_str(), self.transit.as_str()]
            .into_iter()
            .chain(self.opening.as_deref())
            .chain(self.revenue.values().map(String::as_str))
            .chain(self.expense.values().map(String::as_str))
            .chain(
                self.vat
                    .values()
                    .flat_map(|p| p.output.iter().chain(p.input.iter()).map(String::as_str)),
            )
    }

    /// The digest every Übergabe names.
    #[must_use]
    pub fn digest(&self) -> Digest {
        let mut c = Canon::new("konto/mapping/v1");
        c.text(&self.receivables)
            .text(&self.transit)
            .option(self.opening.as_deref(), |c, a| {
                c.text(a);
            });
        for map in [&self.revenue, &self.expense] {
            c.len(map.len());
            for (key, account) in map {
                c.text(key).text(account);
            }
        }
        c.len(self.vat.len());
        for (key, pair) in &self.vat {
            c.text(key)
                .option(pair.output.as_deref(), |c, a| {
                    c.text(a);
                })
                .option(pair.input.as_deref(), |c, a| {
                    c.text(a);
                });
        }
        c.tag(u8::from(self.accounts_compute_no_tax));
        c.option(self.datev.as_ref(), |c, s| s.digest_into(c));
        c.digest()
    }

    /// The target account of a konto account path, if mapped.
    #[must_use]
    pub fn target(&self, path: &str) -> Option<&str> {
        let vat = |rest: &str, output: bool| {
            self.vat.get(&unescape(rest)).and_then(|p| {
                if output {
                    p.output.as_deref()
                } else {
                    p.input.as_deref()
                }
            })
        };
        if path == BANK {
            Some(&self.transit)
        } else if path == crate::import::OPENING {
            self.opening.as_deref()
        } else if path.starts_with(&format!("{RECEIVABLES}:")) {
            Some(&self.receivables)
        } else if let Some(rest) = strip(path, INCOME) {
            self.revenue.get(&unescape(rest)).map(String::as_str)
        } else if let Some(rest) = strip(path, EXPENSES) {
            self.expense.get(&unescape(rest)).map(String::as_str)
        } else if let Some(rest) = strip(path, OUTPUT_VAT) {
            vat(rest, true)
        } else if let Some(rest) = strip(path, INPUT_VAT) {
            vat(rest, false)
        } else {
            None
        }
    }
}

fn strip<'a>(path: &'a str, family: &str) -> Option<&'a str> {
    path.strip_prefix(family)?.strip_prefix(':')
}

/// The inverse of the books' path escaping.
fn unescape(segment: &str) -> String {
    segment
        .replace("%3A", ":")
        .replace("%20", " ")
        .replace("%25", "%")
}

/// The contract account a receivables path belongs to.
fn contract_account(path: &str) -> Option<String> {
    strip(path, RECEIVABLES).map(unescape)
}

/// What a kind of booking is called in the general ledger.
#[must_use]
pub fn kind_text(kind: &str) -> &'static str {
    match kind {
        "bill" => "Rechnungen",
        "gutschrift" => "Gutschriften",
        "statement" => "Aufstellungen",
        "receivable" => "Rechnungen aus Vorsystemen",
        "cancellation" => "Stornos aus Vorsystemen",
        "payment" => "Zahlungseingänge",
        "payout" => "Auszahlungen",
        "payout-return" => "Rücküberweisungen",
        _ => "Buchungen",
    }
}

/// One mapped Konto/Gegenkonto pair of one booking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentLine {
    /// The booking date.
    #[serde(with = "day")]
    pub date: Date,
    /// The kind of booking.
    pub kind: String,
    /// The bill number, payment id or payout id.
    pub reference: String,
    /// The contract account, where a side is its receivable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The target debit account.
    pub debit: String,
    /// The target credit account.
    pub credit: String,
    /// The amount, positive, two decimal places.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
}

/// What the general ledger books: documents summed per date, kind, debit and credit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostingLine {
    /// The booking date.
    #[serde(with = "day")]
    pub date: Date,
    /// The kind of booking.
    pub kind: String,
    /// The debit account.
    pub debit: String,
    /// The credit account.
    pub credit: String,
    /// The sum.
    #[serde(with = "rust_decimal::serde::str")]
    pub amount: Decimal,
    /// How many documents it sums.
    pub documents: u64,
    /// The posting text, German, at most 60 characters.
    pub text: String,
}

/// One target account's turnover: what konto handed over, or what the general ledger reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turnover {
    /// The account.
    pub account: String,
    /// Its debit turnover.
    #[serde(with = "rust_decimal::serde::str")]
    pub debit: Decimal,
    /// Its credit turnover.
    #[serde(with = "rust_decimal::serde::str")]
    pub credit: Decimal,
}

/// konto's reconciliation key: one stretch of the books for the general ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handover {
    /// 1, 2, … per creditor.
    pub number: u64,
    /// Whose books.
    pub creditor: CreditorId,
    /// The journal size before the cut: the first position covered.
    pub from: u64,
    /// The journal size at the cut: positions below it are covered.
    pub to: u64,
    /// The journal's RFC 6962 root at `to`, hex.
    pub root: String,
    /// When it was cut, RFC 3339.
    pub cut_at: String,
    /// The digest of the mapping it was made with.
    pub mapping: Digest,
    /// Every mapped pair, in journal order.
    pub documents: Vec<DocumentLine>,
    /// What the general ledger books.
    pub postings: Vec<PostingLine>,
    /// Per account, from the postings.
    pub totals: Vec<Turnover>,
    /// SHA-256 over all of the above (`konto/handover/v1`).
    pub digest: Digest,
}

impl Handover {
    /// The digest of the content, recomputed.
    #[must_use]
    pub fn content_digest(&self) -> Digest {
        let mut c = Canon::new("konto/handover/v1");
        c.u64(self.number)
            .text(self.creditor.as_str())
            .u64(self.from)
            .u64(self.to)
            .text(&self.root)
            .text(&self.cut_at)
            .digest_value(&self.mapping);
        c.len(self.documents.len());
        for d in &self.documents {
            c.date(d.date)
                .text(&d.kind)
                .text(&d.reference)
                .option(d.account.as_deref(), |c, a| {
                    c.text(a);
                })
                .text(&d.debit)
                .text(&d.credit)
                .decimal(d.amount);
        }
        c.len(self.postings.len());
        for p in &self.postings {
            c.date(p.date)
                .text(&p.kind)
                .text(&p.debit)
                .text(&p.credit)
                .decimal(p.amount)
                .u64(p.documents)
                .text(&p.text);
        }
        c.len(self.totals.len());
        for t in &self.totals {
            c.text(&t.account).decimal(t.debit).decimal(t.credit);
        }
        c.digest()
    }

    /// The booking dates it covers.
    #[must_use]
    pub fn dates(&self) -> BTreeSet<Date> {
        self.documents.iter().map(|d| d.date).collect()
    }

    /// The sum of its debit postings.
    #[must_use]
    pub fn total(&self) -> Decimal {
        self.totals.iter().map(|t| t.debit).sum()
    }
}

type PostingKey = (Date, String, String, String);

/// Postings and totals from documents: the one rule [`Books::handover`] and [`check`] share.
fn summed(documents: &[DocumentLine]) -> (Vec<PostingLine>, Vec<Turnover>) {
    let mut postings: BTreeMap<PostingKey, (Decimal, u64)> = BTreeMap::new();
    for d in documents.iter().filter(|d| d.debit != d.credit) {
        let slot = postings
            .entry((d.date, d.kind.clone(), d.debit.clone(), d.credit.clone()))
            .or_default();
        slot.0 += d.amount;
        slot.1 += 1;
    }
    let mut totals: BTreeMap<String, (Decimal, Decimal)> = BTreeMap::new();
    let postings: Vec<PostingLine> = postings
        .into_iter()
        .map(|((date, kind, debit, credit), (amount, count))| {
            totals.entry(debit.clone()).or_default().0 += amount;
            totals.entry(credit.clone()).or_default().1 += amount;
            PostingLine {
                text: format!("{} {}", kind_text(&kind), format_date_de(date)),
                date,
                kind,
                debit,
                credit,
                amount,
                documents: count,
            }
        })
        .collect();
    let totals = totals
        .into_iter()
        .map(|(account, (debit, credit))| Turnover {
            account,
            debit: two(debit),
            credit: two(credit),
        })
        .collect();
    (postings, totals)
}

fn two(mut value: Decimal) -> Decimal {
    value.rescale(2);
    value
}

/// One entry of the journal while it is read.
struct Open {
    entry: EntryRow,
    pairs: Vec<PairRow>,
    documents: Vec<DocumentRow>,
}

impl Books {
    /// The journal's size: where the next Übergabe starts.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.journal.head().size
    }

    /// The journal's root, hex.
    #[must_use]
    pub fn root(&self) -> String {
        self.journal.head().root.to_string()
    }

    /// Whether the books extend the head of size `size` and root `root`: a consistency
    /// proof from that head to the current one.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::IntegrityFailure`] when they do not.
    pub fn extends(&self, size: u64, root: &str) -> Result<(), Refusal> {
        let integrity = || {
            Refusal::new(
                RefusalKind::IntegrityFailure,
                format!(
                    "Die Bücher setzen den übergebenen Stand (Größe {size}) nicht fort; \
                     es wird nichts übergeben."
                ),
            )
        };
        let old = TreeHead {
            size,
            root: root.parse::<Hash>().map_err(|_| integrity())?,
        };
        let new = self.journal.head();
        if size == new.size {
            return if old == new { Ok(()) } else { Err(integrity()) };
        }
        self.journal
            .prove_consistency(size, new.size)
            .map_err(|_| integrity())?
            .verify(&old, &new)
            .map_err(|_| integrity())
    }

    fn entries(&self, from: u64) -> Result<Vec<Open>, Refusal> {
        let head = self.journal.head();
        if from >= head.size {
            return Ok(Vec::new());
        }
        let mut out: Vec<Open> = Vec::new();
        for row in self
            .journal
            .export(ExportScope::Positions(from..head.size), Some(head))
            .map_err(|e| ledger(&e))?
        {
            match row.map_err(|e| ledger(&e))? {
                ExportRow::Entry(entry) => out.push(Open {
                    entry,
                    pairs: Vec::new(),
                    documents: Vec::new(),
                }),
                ExportRow::Pair(pair) => {
                    if let Some(open) = out.last_mut() {
                        open.pairs.push(pair);
                    }
                }
                ExportRow::Document(document) => {
                    if let Some(open) = out.last_mut() {
                        open.documents.push(document);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// The booking dates of the entries at or after position `from`: what is not handed over.
    ///
    /// # Errors
    ///
    /// A mapped ledger refusal.
    pub fn pending(&self, from: u64) -> Result<BTreeSet<Date>, Refusal> {
        Ok(self
            .entries(from)?
            .iter()
            .map(|o| o.entry.booking_date)
            .collect())
    }

    /// Cut the Übergabe `number`: every entry at or after position `from`, mapped with
    /// `mapping`, at the journal's current head. `None` when nothing was booked since.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::LedgerUnmapped`] naming every unmapped account with its first booking
    /// date and one document, before anything is returned; a mapped ledger refusal.
    pub fn handover(
        &self,
        number: u64,
        from: u64,
        cut_at: &str,
        mapping: &Mapping,
    ) -> Result<Option<Handover>, Refusal> {
        let entries = self.entries(from)?;
        if entries.is_empty() {
            return Ok(None);
        }
        let mut documents = Vec::new();
        let mut unmapped: BTreeMap<String, (Date, String)> = BTreeMap::new();
        for open in &entries {
            let key = open.entry.key.as_str();
            let reference = open.documents.first().map_or_else(
                || key.split_once('/').map_or(key, |(_, r)| r).to_owned(),
                |d| d.reference.clone(),
            );
            let kind = open
                .entry
                .kind
                .as_ref()
                .map_or_else(String::new, |k| k.as_str().to_owned());
            let date = open.entry.booking_date;
            for pair in &open.pairs {
                let (debit_path, credit_path) =
                    (pair.debit_path.to_string(), pair.credit_path.to_string());
                let mut target = |path: &str| {
                    let found = mapping.target(path).map(str::to_owned);
                    if found.is_none() {
                        unmapped
                            .entry(path.to_owned())
                            .or_insert_with(|| (date, reference.clone()));
                    }
                    found
                };
                let (Some(debit), Some(credit)) = (target(&debit_path), target(&credit_path))
                else {
                    continue;
                };
                let exponent = u32::from(pair.exponent);
                documents.push(DocumentLine {
                    date,
                    kind: kind.clone(),
                    reference: reference.clone(),
                    account: contract_account(&debit_path)
                        .or_else(|| contract_account(&credit_path)),
                    debit,
                    credit,
                    amount: two(Decimal::from_i128_with_scale(pair.minor_units, exponent)),
                });
            }
        }
        if !unmapped.is_empty() {
            let list: Vec<String> = unmapped
                .iter()
                .map(|(path, (date, example))| {
                    format!("{path} (seit {}, z. B. {example})", format_date_de(*date))
                })
                .collect();
            return Err(Refusal::new(
                RefusalKind::LedgerUnmapped,
                format!(
                    "Für das Hauptbuch fehlt die Zuordnung von {} {}: {}.",
                    list.len(),
                    if list.len() == 1 { "Konto" } else { "Konten" },
                    list.join("; ")
                ),
            )
            .about(unmapped.keys().next().cloned().unwrap_or_default()));
        }
        let (postings, totals) = summed(&documents);
        let head = self.journal.head();
        let mut handover = Handover {
            number,
            creditor: self.creditor().clone(),
            from,
            to: head.size,
            root: head.root.to_string(),
            cut_at: cut_at.to_owned(),
            mapping: mapping.digest(),
            documents,
            postings,
            totals,
            digest: Digest::of(b""),
        };
        handover.digest = handover.content_digest();
        Ok(Some(handover))
    }
}

/// What [`check`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Checked {
    /// The Übergabe's number.
    pub number: u64,
    /// Its postings.
    pub postings: usize,
    /// Its documents.
    pub documents: usize,
    /// Debit equals credit equals this.
    #[serde(with = "rust_decimal::serde::str")]
    pub total: Decimal,
    /// Its digest.
    pub digest: Digest,
    /// The journal root it was cut at.
    pub root: String,
}

impl fmt::Display for Checked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Stimmt: Übergabe {}, {} Buchungszeile{} aus {} Beleg{}, Soll = Haben = {}.",
            self.number,
            self.postings,
            if self.postings == 1 { "" } else { "n" },
            self.documents,
            if self.documents == 1 { "" } else { "en" },
            format_eur(self.total)
        )
    }
}

fn positive_cents(amount: Decimal) -> bool {
    amount > Decimal::ZERO && amount.scale() <= 2
}

/// Recompute an Übergabe from its own documents: each posting, each total, debit against
/// credit, and finally the digest. A match proves the file is consistent, not that konto
/// made it: compare the digest with kontod's authenticated answer for that.
///
/// # Errors
///
/// [`RefusalKind::IntegrityFailure`] naming the first difference.
pub fn check(handover: &Handover) -> Result<Checked, Refusal> {
    let wrong = |what: String| Err(Refusal::new(RefusalKind::IntegrityFailure, what));
    if let Some(d) = handover
        .documents
        .iter()
        .find(|d| !positive_cents(d.amount))
    {
        return wrong(format!(
            "Beleg {} vom {}: {} ist kein positiver Betrag in Cent.",
            d.reference,
            format_date_de(d.date),
            d.amount
        ));
    }
    let (postings, totals) = summed(&handover.documents);
    for (i, expected) in postings.iter().enumerate() {
        let Some(found) = handover.postings.get(i) else {
            return wrong(format!(
                "Die Buchungszeile „{}“ {} an {} fehlt.",
                expected.text, expected.debit, expected.credit
            ));
        };
        if found != expected {
            return wrong(format!(
                "Buchungszeile {} („{}“ {} an {}): {} angegeben, die {} Belege ergeben {}.",
                i + 1,
                found.text,
                found.debit,
                found.credit,
                format_eur(found.amount),
                expected.documents,
                format_eur(expected.amount)
            ));
        }
    }
    if handover.postings.len() != postings.len() {
        return wrong(format!(
            "Die Übergabe hat {} Buchungszeilen, die Belege ergeben {}.",
            handover.postings.len(),
            postings.len()
        ));
    }
    if handover.totals != totals {
        let first = handover
            .totals
            .iter()
            .zip(&totals)
            .find(|(a, b)| a != b)
            .map_or_else(
                || "Die Summen nennen andere Konten als die Buchungszeilen.".to_owned(),
                |(a, b)| {
                    format!(
                        "Konto {}: Soll {} / Haben {} angegeben, die Buchungszeilen ergeben Soll {} / Haben {}.",
                        a.account,
                        format_eur(a.debit),
                        format_eur(a.credit),
                        format_eur(b.debit),
                        format_eur(b.credit)
                    )
                },
            );
        return wrong(first);
    }
    let debit: Decimal = totals.iter().map(|t| t.debit).sum();
    let credit: Decimal = totals.iter().map(|t| t.credit).sum();
    if debit != credit {
        return wrong(format!(
            "Soll {} und Haben {} sind nicht gleich.",
            format_eur(debit),
            format_eur(credit)
        ));
    }
    if handover.content_digest() != handover.digest {
        return wrong(format!(
            "Die Prüfsumme {} passt nicht zum Inhalt: die Datei ist nicht die, die konto erstellt hat.",
            handover.digest
        ));
    }
    Ok(Checked {
        number: handover.number,
        postings: handover.postings.len(),
        documents: handover.documents.len(),
        total: two(debit),
        digest: handover.digest,
        root: handover.root.clone(),
    })
}

/// konto's side and the general ledger's side of one account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// The account.
    pub account: String,
    /// What konto handed over; `None` if konto handed nothing over on it.
    pub konto: Option<Sides>,
    /// What the general ledger reported; `None` if it reported nothing.
    pub reported: Option<Sides>,
}

/// Debit and credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sides {
    /// Debit.
    #[serde(with = "rust_decimal::serde::str")]
    pub debit: Decimal,
    /// Credit.
    #[serde(with = "rust_decimal::serde::str")]
    pub credit: Decimal,
}

/// The general ledger's turnover against konto's totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    /// Every account and side agrees.
    pub matches: bool,
    /// The accounts that do not.
    pub differences: Vec<Difference>,
}

/// Compare the general ledger's reported turnover with what the Übergabe handed over.
///
/// # Errors
///
/// [`RefusalKind::TooLarge`] for more than [`MAX_TURNOVER`] accounts;
/// [`RefusalKind::InvalidAmount`] for a negative side or fractions of a cent;
/// [`RefusalKind::DuplicateId`] or [`RefusalKind::InvalidText`] for a repeated or malformed
/// account.
pub fn compare(handover: &Handover, reported: &[Turnover]) -> Result<Comparison, Refusal> {
    if reported.len() > MAX_TURNOVER {
        return Err(Refusal::new(
            RefusalKind::TooLarge,
            format!("Höchstens {MAX_TURNOVER} Konten je Meldung."),
        ));
    }
    let mut theirs: BTreeMap<&str, Sides> = BTreeMap::new();
    for t in reported {
        if !valid_account(&t.account) {
            return Err(Refusal::new(
                RefusalKind::InvalidText,
                "Ein Konto hat 1 bis 10 Buchstaben oder Ziffern.",
            ));
        }
        for side in [t.debit, t.credit] {
            if side < Decimal::ZERO || side.scale() > 2 {
                return Err(Refusal::new(
                    RefusalKind::InvalidAmount,
                    format!("Konto {}: {side} ist kein Betrag in Cent ≥ 0.", t.account),
                )
                .about(t.account.clone()));
            }
        }
        let sides = Sides {
            debit: t.debit,
            credit: t.credit,
        };
        if theirs.insert(&t.account, sides).is_some() {
            return Err(Refusal::new(
                RefusalKind::DuplicateId,
                format!("Konto {} steht doppelt in der Meldung.", t.account),
            )
            .about(t.account.clone()));
        }
    }
    let ours: BTreeMap<&str, Sides> = handover
        .totals
        .iter()
        .map(|t| {
            (
                t.account.as_str(),
                Sides {
                    debit: t.debit,
                    credit: t.credit,
                },
            )
        })
        .collect();
    let accounts: BTreeSet<&str> = ours.keys().chain(theirs.keys()).copied().collect();
    let differences: Vec<Difference> = accounts
        .into_iter()
        .filter_map(|account| {
            let (k, r) = (ours.get(account).copied(), theirs.get(account).copied());
            let same =
                matches!((k, r), (Some(k), Some(r)) if k.debit == r.debit && k.credit == r.credit);
            (!same).then(|| Difference {
                account: account.to_owned(),
                konto: k,
                reported: r,
            })
        })
        .collect();
    Ok(Comparison {
        matches: differences.is_empty(),
        differences,
    })
}

/// Where an Übergabe stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Cut, not reported.
    Open,
    /// Posted by the general ledger, no turnover compared.
    Posted,
    /// Posted, and the reported turnover agrees.
    Reconciled,
    /// Posted, and the reported turnover differs.
    Difference,
    /// Rejected by the general ledger; the next cut covers it again.
    Rejected,
    /// Covered again by a later Übergabe.
    Superseded,
}

impl Status {
    /// The stored and published name.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Posted => "posted",
            Self::Reconciled => "reconciled",
            Self::Difference => "difference",
            Self::Rejected => "rejected",
            Self::Superseded => "superseded",
        }
    }

    /// From the stored name.
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        [
            Self::Open,
            Self::Posted,
            Self::Reconciled,
            Self::Difference,
            Self::Rejected,
            Self::Superseded,
        ]
        .into_iter()
        .find(|s| s.code() == code)
    }

    /// In German, for the clerk.
    #[must_use]
    pub const fn de(self) -> &'static str {
        match self {
            Self::Open => "übergeben",
            Self::Posted => "gebucht",
            Self::Reconciled => "abgestimmt",
            Self::Difference => "Differenz",
            Self::Rejected => "abgelehnt",
            Self::Superseded => "ersetzt",
        }
    }
}

/// A day of a month, from the least to the most pressing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayStatus {
    /// Nothing was booked.
    None,
    /// Everything is posted and reconciled.
    Reconciled,
    /// Everything is posted.
    Posted,
    /// An Übergabe is not posted yet.
    Open,
    /// A booking is not handed over yet.
    Pending,
    /// The general ledger rejected an Übergabe.
    Rejected,
    /// The general ledger's turnover differs.
    Difference,
}

impl DayStatus {
    /// In German.
    #[must_use]
    pub const fn de(self) -> &'static str {
        match self {
            Self::None => "keine Buchungen",
            Self::Reconciled => "abgestimmt",
            Self::Posted => "gebucht",
            Self::Open => "übergeben",
            Self::Pending => "nicht übergeben",
            Self::Rejected => "abgelehnt",
            Self::Difference => "Differenz",
        }
    }

    const fn blocks(self) -> bool {
        matches!(
            self,
            Self::Open | Self::Pending | Self::Rejected | Self::Difference
        )
    }
}

/// An Übergabe as the month sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issued {
    /// Its number.
    pub number: u64,
    /// Where it stands.
    pub status: Status,
    /// The booking dates it covers.
    pub dates: BTreeSet<Date>,
}

/// One day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Day {
    /// The date.
    #[serde(with = "day")]
    pub date: Date,
    /// The most pressing status.
    pub status: DayStatus,
    /// The same, in German.
    pub status_de: &'static str,
    /// The Übergaben with bookings of the day.
    pub handovers: Vec<u64>,
}

/// A calendar month from the general ledger's point of view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MonthView {
    /// `YYYY-MM`.
    pub month: String,
    /// Every day of it.
    pub days: Vec<Day>,
    /// Whether nothing stands in the way of closing it.
    pub closable: bool,
    /// One German sentence saying so, or naming the first obstacle.
    pub sentence: String,
}

const MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// The month `year`-`month`: each day's status from the Übergaben that are not superseded
/// and the dates not handed over yet.
///
/// # Errors
///
/// [`RefusalKind::InvalidPeriod`] for a month that does not exist.
pub fn month(
    year: i32,
    month: Month,
    issued: &[Issued],
    pending: &BTreeSet<Date>,
) -> Result<MonthView, Refusal> {
    let first = Date::from_calendar_date(year, month, 1)
        .map_err(|_| Refusal::new(RefusalKind::InvalidPeriod, "Diesen Monat gibt es nicht."))?;
    let mut days = Vec::new();
    let mut date = first;
    while date.month() == month {
        let mut status = DayStatus::None;
        let mut handovers = Vec::new();
        for h in issued.iter().filter(|h| h.dates.contains(&date)) {
            let s = match h.status {
                Status::Open => DayStatus::Open,
                Status::Posted => DayStatus::Posted,
                Status::Reconciled => DayStatus::Reconciled,
                Status::Difference => DayStatus::Difference,
                Status::Rejected => DayStatus::Rejected,
                Status::Superseded => continue,
            };
            status = status.max(s);
            handovers.push(h.number);
        }
        if pending.contains(&date) {
            status = status.max(DayStatus::Pending);
        }
        days.push(Day {
            date,
            status,
            status_de: status.de(),
            handovers,
        });
        let Some(next) = date.next_day() else { break };
        date = next;
    }
    let name = format!("{} {year}", MONTHS[usize::from(u8::from(month)) - 1]);
    let blocking: Vec<&Day> = days.iter().filter(|d| d.status.blocks()).collect();
    let closable = blocking.is_empty();
    let booked = days.iter().filter(|d| d.status != DayStatus::None).count();
    let sentence = if let Some(first) = blocking.first() {
        let number = first
            .handovers
            .iter()
            .copied()
            .find(|n| {
                issued.iter().any(|h| {
                    h.number == *n
                        && matches!(
                            (h.status, first.status),
                            (Status::Difference, DayStatus::Difference)
                                | (Status::Rejected, DayStatus::Rejected)
                                | (Status::Open, DayStatus::Open)
                        )
                })
            })
            .unwrap_or_default();
        let on = format_date_de(first.date);
        let why = match first.status {
            DayStatus::Difference => format!("am {on} weicht Übergabe {number} vom Hauptbuch ab"),
            DayStatus::Rejected => format!("am {on} hat das Hauptbuch Übergabe {number} abgelehnt"),
            DayStatus::Open => format!("am {on} ist Übergabe {number} noch nicht gebucht"),
            _ => format!("am {on} sind Buchungen noch nicht übergeben"),
        };
        let more = match blocking.len() - 1 {
            0 => String::new(),
            1 => "; an einem weiteren Tag steht noch etwas aus".to_owned(),
            n => format!("; an {n} weiteren Tagen steht noch etwas aus"),
        };
        format!("{name} kann noch nicht abgeschlossen werden: {why}{more}.")
    } else if booked == 0 {
        format!("{name} hat keine Buchungen und kann abgeschlossen werden.")
    } else {
        let reconciled = days
            .iter()
            .filter(|d| d.status == DayStatus::Reconciled)
            .count();
        format!(
            "{name} kann abgeschlossen werden: an {booked} Tag{} gebucht, {reconciled} davon abgestimmt.",
            if booked == 1 { "" } else { "en" }
        )
    };
    Ok(MonthView {
        month: format!("{year:04}-{:02}", u8::from(month)),
        days,
        closable,
        sentence,
    })
}
