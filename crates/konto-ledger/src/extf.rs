//! An Übergabe as DATEV booking batches (EXTF Buchungsstapel), one per calendar month.
//!
//! A batch must lie inside one fiscal year, and a fiscal year starts on the first of a month,
//! so a month always fits. The bytes depend on the stored Übergabe and the settings only: the
//! cut time is „Erzeugt am“, so the same month renders the same file every time.
//!
//! konto composes every text itself. A reference or contract account goes into a field only
//! when it is printable ASCII, takes the field's characters and does not start with `=`, `+`,
//! `-` or `@`: an id may hold anything, and a tax adviser opens these files in spreadsheets
//! too, where such a field would be a formula.

use ::datev::{
    Amount, Batch, Booking, Client, Date as DatevDate, Error as DatevError, ErrorKind, Header,
    Lock as DatevLock, Period, Timestamp,
};
use konto_core::{Canon, Refusal, RefusalKind, day, local};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::{Deserialize, Serialize};
use time::{Date, Month};

use crate::handover::{Handover, Mapping};

/// A creditor's DATEV client, as the tax adviser gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Beraternummer.
    pub adviser: u32,
    /// Mandantennummer.
    pub client: u32,
    /// The month the fiscal year starts in, 1–12 (WJ-Beginn is its first day).
    pub fiscal_year_start: u8,
    /// Sachkontenlänge, 4–8.
    pub account_length: u8,
    /// Festschreibung: whether DATEV locks the bookings on import. The adviser decides.
    pub lock: Lock,
    /// Sachkontenrahmen, such as `03` or `04`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<String>,
}

/// Festschreibung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lock {
    /// The adviser may still change the bookings.
    Open,
    /// The bookings are locked on import.
    Final,
}

/// What one line of the batch is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lines {
    /// One line per posting: what the general ledger posts and the adviser reconciles.
    #[default]
    Postings,
    /// One line per document: the drill-down to bills and payments.
    Documents,
}

impl Settings {
    /// Whether DATEV takes these settings, and every account of `mapping` as a Sachkonto.
    ///
    /// # Errors
    ///
    /// [`RefusalKind::InvalidText`] naming the first value DATEV would refuse.
    pub fn check(&self, mapping: &Mapping) -> Result<(), Refusal> {
        let wrong = |what: String| Refusal::new(RefusalKind::InvalidText, what);
        if !(1..=12).contains(&self.fiscal_year_start) {
            return Err(wrong(
                "datev.fiscal_year_start ist ein Monat von 1 bis 12.".into(),
            ));
        }
        let created = Timestamp::new(date(2026, 1, 1)?, 0, 0, 0, 0).map_err(|e| datev_error(&e))?;
        let period = Period::month(2026, self.fiscal_year_start).map_err(|e| datev_error(&e))?;
        let start = date(2026, self.fiscal_year_start, 1)?;
        Batch::new(self.header(start, period, created, "konto"))
            .map_err(|e| wrong(format!("datev: {}", german(&e))))?;
        for account in mapping.accounts() {
            let digits = u8::try_from(account.len()).unwrap_or(u8::MAX);
            if account.parse::<u32>().is_err() || digits > self.account_length {
                return Err(wrong(format!(
                    "„{account}“ ist für DATEV kein Sachkonto mit höchstens {} Ziffern.",
                    self.account_length
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn digest_into(&self, c: &mut Canon) {
        c.u64(u64::from(self.adviser))
            .u64(u64::from(self.client))
            .tag(self.fiscal_year_start)
            .tag(self.account_length)
            .tag(u8::from(self.lock == Lock::Final))
            .option(self.chart.as_deref(), |c, chart| {
                c.text(chart);
            });
    }

    fn header(&self, start: DatevDate, period: Period, created: Timestamp, text: &str) -> Header {
        let lock = match self.lock {
            Lock::Open => DatevLock::Open,
            Lock::Final => DatevLock::Final,
        };
        let header = Header::new(
            Client::new(self.adviser, self.client),
            start,
            self.account_length,
            period,
            lock,
            created,
        )
        .with_description(text);
        match &self.chart {
            Some(chart) => header.with_chart(chart),
            None => header,
        }
    }
}

/// The months an Übergabe has bookings in, as `2027-01`.
#[must_use]
pub fn months(handover: &Handover) -> Vec<String> {
    let mut months: Vec<String> = handover
        .dates()
        .into_iter()
        .map(|d| format!("{:04}-{:02}", d.year(), u8::from(d.month())))
        .collect();
    months.dedup();
    months
}

/// What DATEV's file for `month` of `handover` is named: `EXTF_` starts every file its
/// upload takes.
#[must_use]
pub fn file_name(handover: &Handover, year: i32, month: Month) -> String {
    let creditor: String = handover
        .creditor
        .as_str()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "EXTF_{creditor}_Uebergabe-{}_{year:04}-{:02}.csv",
        handover.number,
        u8::from(month)
    )
}

/// `month` of `handover` as a DATEV booking batch: EXTF, Formatversion 13, Windows-1252.
/// `None` when the Übergabe has no booking in that month.
///
/// # Errors
///
/// [`RefusalKind::DatevRefused`] with DATEV's line and field (more than 99,999 lines, in
/// practice); [`RefusalKind::IntegrityFailure`] for a cut time that is not konto's.
pub fn render(
    handover: &Handover,
    settings: &Settings,
    year: i32,
    month: Month,
    lines: Lines,
) -> Result<Option<Vec<u8>>, Refusal> {
    let in_month = |d: Date| d.year() == year && d.month() == month;
    if !handover.dates().into_iter().any(in_month) {
        return Ok(None);
    }
    let y = u16::try_from(year).map_err(|_| refused("Das Jahr passt nicht in DATEV."))?;
    let m = u8::from(month);
    let start_year = if m >= settings.fiscal_year_start {
        y
    } else {
        y - 1
    };
    let start = date(start_year, settings.fiscal_year_start, 1)?;
    let period = Period::month(y, m).map_err(|e| datev_error(&e))?;
    let text = format!("Übergabe {} {m:02}/{y}", handover.number);
    let mut batch = Batch::new(settings.header(start, period, created(handover)?, &text))
        .map_err(|e| datev_error(&e))?;
    let fallback = format!("UE-{}", handover.number);
    match lines {
        Lines::Postings => {
            for p in handover.postings.iter().filter(|p| in_month(p.date)) {
                let booking = booking(&p.debit, &p.credit, p.amount, p.date)?
                    .with_document(&fallback)
                    .with_text(&p.text);
                batch.push(booking).map_err(|e| datev_error(&e))?;
            }
        }
        Lines::Documents => {
            for d in handover
                .documents
                .iter()
                .filter(|d| d.debit != d.credit && in_month(d.date))
            {
                let document = safe(&d.reference, 36, true).unwrap_or(&fallback);
                let word = kind_word(&d.kind);
                let text = match d.account.as_deref().and_then(|a| safe(a, 40, false)) {
                    Some(account) => format!("{word} {account}"),
                    None => format!("{word}, Übergabe {}", handover.number),
                };
                let booking = booking(&d.debit, &d.credit, d.amount, d.date)?
                    .with_document(document)
                    .with_text(&text);
                batch.push(booking).map_err(|e| datev_error(&e))?;
            }
        }
    }
    Ok(Some(batch.to_bytes()))
}

/// `text` if it may stand in a DATEV field as it is: printable ASCII of at most `max`
/// characters, not starting with a spreadsheet's formula characters, and for Belegfeld 1
/// only the characters DATEV takes there.
fn safe(text: &str, max: usize, document: bool) -> Option<&str> {
    let allowed = |c: char| {
        if document {
            c.is_ascii_alphanumeric() || "_$&%*+-/".contains(c)
        } else {
            c.is_ascii_graphic() || c == ' '
        }
    };
    let formula = text.starts_with(['=', '+', '-', '@']);
    (!text.trim().is_empty() && text.len() <= max && !formula && text.chars().all(allowed))
        .then_some(text)
}

/// One document of a kind, as a line's text begins.
fn kind_word(kind: &str) -> &'static str {
    match kind {
        "bill" => "Rechnung",
        "gutschrift" => "Gutschrift",
        "statement" => "Aufstellung",
        "payment" => "Zahlungseingang",
        "payout" => "Auszahlung",
        "payout-return" => "Rücküberweisung",
        _ => "Buchung",
    }
}

fn booking(debit: &str, credit: &str, amount: Decimal, on: Date) -> Result<Booking, Refusal> {
    let account = |a: &str| {
        a.parse::<u32>()
            .map_err(|_| refused(&format!("„{a}“ ist für DATEV kein Sachkonto.")))
    };
    let cents = (amount * Decimal::ONE_HUNDRED)
        .to_u64()
        .filter(|_| amount.round_dp(2) == amount)
        .ok_or_else(|| refused("Ein Betrag ist nicht in ganzen Cent."))?;
    let on = date(
        u16::try_from(on.year()).map_err(|_| refused("Das Jahr passt nicht in DATEV."))?,
        u8::from(on.month()),
        on.day(),
    )?;
    Ok(Booking::debit(
        account(debit)?,
        account(credit)?,
        Amount::cents(cents),
        on,
    ))
}

/// „Erzeugt am“: the cut time on a German clock.
fn created(handover: &Handover) -> Result<Timestamp, Refusal> {
    let integrity = || {
        Refusal::new(
            RefusalKind::IntegrityFailure,
            format!(
                "Übergabe {}: Die Schnittzeit ist nicht lesbar.",
                handover.number
            ),
        )
    };
    let text = handover.cut_at.as_str();
    let (on, clock) = text
        .strip_suffix('Z')
        .and_then(|t| t.split_once('T'))
        .ok_or_else(integrity)?;
    let on = day::parse(on).ok_or_else(integrity)?;
    let mut parts = clock.split(':').map(str::parse::<i64>);
    let (Some(Ok(h)), Some(Ok(m)), Some(Ok(s)), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(integrity());
    };
    // 2 440 588 is the Julian day of 1970-01-01.
    let utc = i64::from(on.to_julian_day() - 2_440_588) * 86_400 + h * 3_600 + m * 60 + s;
    let german = utc + local::utc_offset(utc);
    let days = i32::try_from(german.div_euclid(86_400)).map_err(|_| integrity())?;
    let local_day = Date::from_julian_day(days + 2_440_588).map_err(|_| integrity())?;
    let seconds = german.rem_euclid(86_400);
    let on = date(
        u16::try_from(local_day.year()).map_err(|_| integrity())?,
        u8::from(local_day.month()),
        local_day.day(),
    )?;
    let part = |v: i64| u8::try_from(v).map_err(|_| integrity());
    Timestamp::new(
        on,
        part(seconds / 3_600)?,
        part(seconds / 60 % 60)?,
        part(seconds % 60)?,
        0,
    )
    .map_err(|e| datev_error(&e))
}

fn date(year: u16, month: u8, day: u8) -> Result<DatevDate, Refusal> {
    DatevDate::ymd(year, month, day).map_err(|e| datev_error(&e))
}

fn refused(message: &str) -> Refusal {
    Refusal::new(RefusalKind::DatevRefused, message)
}

/// Where DATEV would refuse, in German: the line and field, never the value.
fn german(error: &DatevError) -> String {
    if matches!(error.kind(), ErrorKind::TooManyBookings) {
        return "DATEV nimmt höchstens 99.999 Zeilen je Stapel; die Belege des Monats sind mehr. \
                Den Stapel mit einer Zeile je Buchung abrufen."
            .into();
    }
    let at = match (error.line(), error.field(), error.field_name()) {
        (Some(line), Some(field), Some(name)) => format!("Zeile {line}, Feld {field} ({name})"),
        (Some(line), _, _) => format!("Zeile {line}"),
        _ => "der Stapel".into(),
    };
    let why = match error.kind() {
        ErrorKind::Required => "Pflichtfeld leer".to_owned(),
        ErrorKind::TooLong { max } => format!("länger als {max} Zeichen"),
        ErrorKind::Character { position, .. } => {
            format!("Zeichen an Stelle {position} nicht erlaubt")
        }
        ErrorKind::Unencodable { position, .. } => {
            format!("Zeichen an Stelle {position} fehlt in Windows-1252")
        }
        ErrorKind::Format { expected } => format!("nicht in der Form {expected}"),
        ErrorKind::OutsidePeriod { .. } => "Belegdatum außerhalb des Zeitraums".to_owned(),
        ErrorKind::OutsideFiscalYear { .. } => {
            "Zeitraum außerhalb des Wirtschaftsjahres".to_owned()
        }
        ErrorKind::AccountLength { max } => format!("Konto länger als {max} Ziffern"),
        _ => "nicht im DATEV-Format".to_owned(),
    };
    format!("{at}: {why}.")
}

fn datev_error(error: &DatevError) -> Refusal {
    refused(&german(error))
}

/// One account where a batch and its Übergabe differ, in cents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountDifference {
    /// The account.
    pub account: u32,
    /// Debit and credit in the Übergabe's lines of the batch's period.
    pub handover: (i64, i64),
    /// Debit and credit DATEV posts from the batch.
    pub batch: (i64, i64),
}

/// What [`compare`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BatchComparison {
    /// The Übergabe's number.
    pub number: u64,
    /// The batch's period.
    #[serde(with = "day")]
    pub from: Date,
    /// The batch's period, inclusive.
    #[serde(with = "day")]
    pub to: Date,
    /// The batch's lines.
    pub bookings: usize,
    /// Every account that differs; empty when the batch is the Übergabe.
    pub differences: Vec<AccountDifference>,
}

impl BatchComparison {
    /// Whether DATEV posts exactly the Übergabe's lines of the period.
    #[must_use]
    pub fn matches(&self) -> bool {
        self.differences.is_empty()
    }
}

impl std::fmt::Display for BatchComparison {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let period = format!(
            "{} bis {}",
            konto_core::format_date_de(self.from),
            konto_core::format_date_de(self.to)
        );
        if self.matches() {
            return write!(
                f,
                "Stimmt mit Übergabe {} überein: {} Buchung{}, {period}.",
                self.number,
                self.bookings,
                if self.bookings == 1 { "" } else { "en" }
            );
        }
        let eur = |cents: i64| konto_core::format_eur(Decimal::new(cents, 2));
        let accounts: Vec<String> = self
            .differences
            .iter()
            .map(|d| {
                format!(
                    "Konto {}: Übergabe Soll {} Haben {}, Stapel Soll {} Haben {}",
                    d.account,
                    eur(d.handover.0),
                    eur(d.handover.1),
                    eur(d.batch.0),
                    eur(d.batch.1)
                )
            })
            .collect();
        write!(
            f,
            "Weicht von Übergabe {} ab ({period}): {}.",
            self.number,
            accounts.join("; ")
        )
    }
}

/// Whether the DATEV batch `bytes` posts exactly the lines of `handover` dated in its
/// period: DATEV's turnover per account, as its reader computes it, against the Übergabe's,
/// to the cent.
///
/// # Errors
///
/// [`RefusalKind::DatevRefused`] if `bytes` is not a batch DATEV would import, naming the
/// line and field; [`RefusalKind::InvalidText`] for an account of the Übergabe that is not a
/// number.
pub fn compare(handover: &Handover, bytes: &[u8]) -> Result<BatchComparison, Refusal> {
    let batch = Batch::read(bytes).map_err(|e| datev_error(&e))?;
    let period = batch.header().period();
    let as_date = |d: DatevDate| {
        Month::try_from(d.month())
            .ok()
            .and_then(|m| Date::from_calendar_date(i32::from(d.year()), m, d.day()).ok())
            .ok_or_else(|| refused("Der Zeitraum des Stapels ist kein Datum."))
    };
    let (from, to) = (as_date(period.from())?, as_date(period.to())?);
    let posted = batch.turnover().map_err(|e| datev_error(&e))?;
    let mut expected: std::collections::BTreeMap<u32, (i64, i64)> =
        std::collections::BTreeMap::new();
    for p in handover
        .postings
        .iter()
        .filter(|p| p.date >= from && p.date <= to)
    {
        let cents = (p.amount * Decimal::ONE_HUNDRED)
            .to_i64()
            .ok_or_else(|| refused("Ein Betrag der Übergabe ist zu groß."))?;
        let account = |a: &str| {
            a.parse::<u32>().map_err(|_| {
                Refusal::new(
                    RefusalKind::InvalidText,
                    format!("„{a}“ ist für DATEV kein Sachkonto."),
                )
            })
        };
        expected.entry(account(&p.debit)?).or_default().0 += cents;
        expected.entry(account(&p.credit)?).or_default().1 += cents;
    }
    let accounts: std::collections::BTreeSet<u32> =
        expected.keys().chain(posted.keys()).copied().collect();
    let differences = accounts
        .into_iter()
        .filter_map(|account| {
            let handover = expected.get(&account).copied().unwrap_or_default();
            let batch = posted.get(&account).map_or((0, 0), |t| (t.debit, t.credit));
            (handover != batch).then_some(AccountDifference {
                account,
                handover,
                batch,
            })
        })
        .collect();
    Ok(BatchComparison {
        number: handover.number,
        from,
        to,
        bookings: batch.bookings().len(),
        differences,
    })
}
