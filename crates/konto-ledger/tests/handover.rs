//! The Übergabe: a Gutschrift's accounts, exact coverage, unmapped accounts, the offline
//! check, the comparison with the general ledger and the month.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use konto_bill::{
    Bill, BillRequest, Charge, ChargeAmount, InvoiceNumber, PaymentReceived, Section, SelfBilling,
    VatTreatment, seal,
};
use konto_core::{
    AccountId, ChargeId, ContractRef, CreditorId, Decimal, Digest, PaymentId, Period, RefusalKind,
    SectionKey, day,
};
use konto_ledger::Books;
use konto_ledger::extf::{self, Lines, Lock, Settings};
use konto_ledger::handover::{
    DayStatus, Handover, Issued, Mapping, Status, Turnover, VatAccounts, check, compare, month,
};
use time::{Date, Month};

const CUT_AT: &str = "2027-02-05T18:00:00Z";

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn on(text: &str) -> Date {
    day::parse(text).unwrap()
}

fn household() -> serde_json::Value {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap();
    fixture["request"].clone()
}

fn creditor() -> CreditorId {
    CreditorId::new("sw").unwrap()
}

/// A bill of `lines` (section, net in cents, reduced rate) for `account`; a Gutschrift when
/// `self_billed`, with negative amounts as the generator's remuneration.
fn bill(
    account: &str,
    lines: &[(&str, i64, bool)],
    series: &str,
    sequence: u64,
    self_billed: bool,
) -> Bill {
    let p = Period::new(on("2027-01-01"), on("2027-02-01")).unwrap();
    let charges: Vec<Charge> = lines
        .iter()
        .enumerate()
        .map(|(i, (key, net, reduced))| Charge {
            id: ChargeId::new(format!("{series}-{sequence}-c{i}")).unwrap(),
            account: AccountId::new(account).unwrap(),
            creditor: creditor(),
            contract: ContractRef::new(format!("vertrag/{key}")).unwrap(),
            currency: "EUR".into(),
            section: SectionKey::new(*key).unwrap(),
            period: p,
            product: "p".into(),
            description: "d".into(),
            amount: ChargeAmount::Fixed {
                amount: Decimal::new(*net, 2),
            },
            vat: VatTreatment::Standard {
                rate: Decimal::from(if *reduced { 7 } else { 19 }),
            },
            source: "s".into(),
            evidence: Digest::of(b"e"),
            corrects: None,
            position: None,
            reversal: false,
            tax_included: false,
        })
        .collect();
    let keys: BTreeSet<&str> = lines.iter().map(|l| l.0).collect();
    let sections = keys
        .iter()
        .enumerate()
        .map(|(i, k)| Section {
            key: SectionKey::new(*k).unwrap(),
            producer: "p".into(),
            ordinal: u32::try_from(i).unwrap(),
            title: (*k).into(),
            blocks: vec![],
            facts: vec![],
            legal_basis: vec![],
        })
        .collect();
    let mut buyer = household()["buyer"].clone();
    if self_billed {
        buyer["vat_id"] = "DE987654321".into();
    }
    let request = BillRequest {
        account: AccountId::new(account).unwrap(),
        creditor: creditor(),
        currency: "EUR".into(),
        period: p,
        charges_end: None,
        issue_date: on("2027-02-01"),
        due_date: on("2027-02-15"),
        seller: serde_json::from_value(household()["seller"].clone()).unwrap(),
        buyer: serde_json::from_value(buyer).unwrap(),
        sections,
        charges,
        payments: vec![],
        preceding: vec![],
        self_billing: self_billed.then(|| SelfBilling {
            agreed_on: on("2026-12-01"),
            tax_number: None,
            vat_id: Some("DE987654321".into()),
            small_business_id: None,
            payee_iban: "DE02120300000000202051".into(),
        }),
    };
    let previous = InvoiceNumber {
        series: series.into(),
        sequence: sequence - 1,
    };
    seal(
        &request,
        InvoiceNumber {
            series: series.into(),
            sequence,
        },
        (sequence > 1).then_some(&previous),
    )
    .unwrap()
}

fn payment(id: &str, account: &str, amount: &str, date: &str) -> PaymentReceived {
    PaymentReceived {
        id: PaymentId::new(id).unwrap(),
        account: AccountId::new(account).unwrap(),
        creditor: creditor(),
        date: on(date),
        description: "Überweisung".into(),
        amount: d(amount),
        tax: None,
        contract: None,
    }
}

fn mapping() -> Mapping {
    let map = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<BTreeMap<_, _>>()
    };
    let vat = |output: &str, input: &str| VatAccounts {
        output: Some(output.into()),
        input: Some(input.into()),
    };
    Mapping {
        receivables: "1400".into(),
        transit: "1360".into(),
        opening: None,
        revenue: map(&[("strom", "8400"), ("glasfaser", "8401"), ("wasser", "8402")]),
        expense: map(&[("strom", "3400")]),
        vat: [
            ("S-19".to_owned(), vat("1776", "1576")),
            ("S-7".to_owned(), vat("1771", "1571")),
        ]
        .into_iter()
        .collect(),
        accounts_compute_no_tax: true,
        datev: None,
    }
}

fn books() -> Books {
    Books::new(&creditor(), 2026..=2028).unwrap()
}

#[test]
fn a_bill_over_nothing_is_sealed_and_books_nothing() {
    let mut books = books();
    let nothing = bill("VK-1", &[("strom", 0, false)], "R", 1, false);
    assert!(books.post_bill(&nothing).unwrap().is_none());
    assert!(books.post_bill(&nothing).unwrap().is_none(), "nor again");
    let account = AccountId::new("VK-1").unwrap();
    assert_eq!(books.items(&account).unwrap().len(), 0);
    books.audit().unwrap();
    // Two contracts that cancel each other out still owe each other.
    let both = [("strom", 1_000, false), ("wasser", -1_000, false)];
    let both = bill("VK-1", &both, "R", 2, false);
    assert!(books.post_bill(&both).unwrap().is_some());
    assert_eq!(books.items(&account).unwrap().len(), 2);
}

#[test]
fn a_gutschrift_is_the_creditors_expense_and_input_vat() {
    let mut books = books();
    books
        .post_bill(&bill("GEN-1", &[("strom", -10_000, false)], "G", 1, true))
        .unwrap();
    let journal = books.journal();
    assert!(journal.account("Expenses:strom").is_some());
    assert!(journal.account("Assets:VAT:Input:S-19").is_some());
    assert!(journal.account("Income:strom").is_none());
    assert!(journal.account("Liabilities:VAT:S-19").is_none());

    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let lines: Vec<(&str, &str, Decimal)> = h
        .postings
        .iter()
        .map(|p| (p.debit.as_str(), p.credit.as_str(), p.amount))
        .collect();
    assert_eq!(
        lines,
        [("1576", "1400", d("19.00")), ("3400", "1400", d("100.00"))]
    );
    assert_eq!(h.postings[0].text, "Gutschriften 01.02.2027");

    // An ordinary bill in the same books still books revenue and output VAT.
    books
        .post_bill(&bill(
            "VK-1",
            &[("strom", 10_000, false), ("wasser", 1_000, true)],
            "R",
            1,
            false,
        ))
        .unwrap();
    let h = books
        .handover(2, h.to, CUT_AT, &mapping())
        .unwrap()
        .unwrap();
    let lines: Vec<(&str, &str)> = h
        .postings
        .iter()
        .map(|p| (p.debit.as_str(), p.credit.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("1400", "1771"),
            ("1400", "1776"),
            ("1400", "8400"),
            ("1400", "8402")
        ]
    );
}

#[test]
fn a_deduction_inside_a_gutschrift_reduces_the_expense() {
    let mut books = books();
    books
        .post_bill(&bill(
            "GEN-1",
            &[("strom", -10_000, false), ("strom", 2_000, false)],
            "G",
            1,
            true,
        ))
        .unwrap();
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let expense: Decimal = h
        .totals
        .iter()
        .filter(|t| t.account == "3400")
        .map(|t| t.debit - t.credit)
        .sum();
    assert_eq!(expense, d("80.00"));
    assert!(
        h.totals
            .iter()
            .all(|t| t.account != "8400" && t.account != "1776")
    );
}

/// The household's year: bills, payments and a Gutschrift.
fn busy() -> Books {
    let mut books = books();
    books
        .receive(&payment("p-1", "VK-1", "50.00", "2027-01-15"))
        .unwrap();
    books
        .post_bill(&bill(
            "VK-1",
            &[("strom", 10_000, false), ("glasfaser", 3_990, false)],
            "R",
            1,
            false,
        ))
        .unwrap();
    books
        .post_bill(&bill("GEN-1", &[("strom", -4_210, false)], "G", 1, true))
        .unwrap();
    books
        .receive(&payment("p-2", "VK-1", "116.48", "2027-02-10"))
        .unwrap();
    books
}

#[test]
fn two_cuts_cover_every_booking_exactly_once() {
    let mut books = busy();
    let first = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    assert_eq!(first.from, 0);
    assert!(
        books
            .handover(2, first.to, CUT_AT, &mapping())
            .unwrap()
            .is_none()
    );

    books
        .receive(&payment("p-3", "VK-1", "10.00", "2027-01-31"))
        .unwrap();
    books
        .post_bill(&bill("VK-2", &[("wasser", 2_500, true)], "R", 2, false))
        .unwrap();
    let second = books
        .handover(2, first.to, CUT_AT, &mapping())
        .unwrap()
        .unwrap();
    assert_eq!(second.from, first.to);
    // A late payment keeps its own booking date.
    assert!(second.documents.iter().any(|d| d.date == on("2027-01-31")));

    let whole = books.handover(9, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let sum = |hs: &[&Handover]| {
        let mut out: BTreeMap<String, (Decimal, Decimal)> = BTreeMap::new();
        for h in hs {
            for t in &h.totals {
                let slot = out.entry(t.account.clone()).or_default();
                slot.0 += t.debit;
                slot.1 += t.credit;
            }
        }
        out
    };
    assert_eq!(sum(&[&first, &second]), sum(&[&whole]));
    for h in [&first, &second, &whole] {
        check(h).unwrap();
    }
    // Payments land on the transit account, never a bank account.
    assert!(
        first
            .postings
            .iter()
            .any(|p| p.debit == "1360" && p.credit == "1400" && p.kind == "payment")
    );
    assert_eq!(first.mapping, mapping().digest());
}

#[test]
fn the_books_extend_an_earlier_head_and_nothing_else() {
    let mut books = busy();
    let (size, root) = (books.size(), books.root());
    books
        .receive(&payment("p-3", "VK-1", "10.00", "2027-02-11"))
        .unwrap();
    books.extends(size, &root).unwrap();
    let forged = root.replace(&root[..2], if &root[..2] == "00" { "11" } else { "00" });
    let refused = books.extends(size, &forged).unwrap_err();
    assert_eq!(refused.kind, RefusalKind::IntegrityFailure);
}

#[test]
fn every_unmapped_account_is_named_before_anything_leaves() {
    let books = busy();
    let mut partial = mapping();
    partial.revenue.remove("glasfaser");
    partial.vat.get_mut("S-19").unwrap().input = None;
    let refused = books.handover(1, 0, CUT_AT, &partial).unwrap_err();
    assert_eq!(refused.kind, RefusalKind::LedgerUnmapped);
    assert!(refused.message.contains("2 Konten"), "{}", refused.message);
    assert!(
        refused
            .message
            .contains("Income:glasfaser (seit 01.02.2027, z. B. R-000001)"),
        "{}",
        refused.message
    );
    assert!(
        refused.message.contains("Assets:VAT:Input:S-19"),
        "{}",
        refused.message
    );
}

#[test]
fn a_mapping_states_that_its_accounts_compute_no_tax() {
    mapping().check().unwrap();
    let mut m = mapping();
    m.accounts_compute_no_tax = false;
    assert!(m.check().unwrap_err().message.contains("Automatikkonten"));
    let mut m = mapping();
    m.transit = "1360 ".into();
    assert!(m.check().is_err());
    let duplicate = r#"{"receivables":"1400","transit":"1360","revenue":{"strom":"8400","strom":"8401"},"accounts_compute_no_tax":true}"#;
    assert!(serde_json::from_str::<Mapping>(duplicate).is_err());
    let unknown =
        r#"{"receivables":"1400","transit":"1360","bank":"1200","accounts_compute_no_tax":true}"#;
    assert!(serde_json::from_str::<Mapping>(unknown).is_err());
    assert_ne!(mapping().digest(), m.digest());
}

#[test]
fn no_personal_data_leaves_in_an_uebergabe() {
    let h = busy().handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let text = serde_json::to_string(&h).unwrap();
    for personal in [
        "Erika",
        "Mustermann",
        "DE02120300000000202051",
        "erika@example.de",
        "Musterstraße",
    ] {
        assert!(!text.contains(personal), "{personal}");
    }
}

/// A small deterministic generator: the test must fail the same way on every machine.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % below
    }
}

#[test]
fn a_thousand_single_changes_are_all_detected() {
    let h = busy().handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let ok = check(&h).unwrap();
    assert_eq!(
        ok.to_string(),
        format!(
            "Stimmt: Übergabe 1, {} Buchungszeilen aus {} Belegen, Soll = Haben = {}.",
            h.postings.len(),
            h.documents.len(),
            konto_core::format_eur(h.total())
        )
    );
    let cent = d("0.01");
    let mut rng = Lcg(19);
    for round in 0..1_000 {
        let mut m = h.clone();
        match rng.next(9) {
            0 => {
                let i = rng.next(m.documents.len());
                m.documents[i].amount += cent;
            }
            1 => {
                let i = rng.next(m.postings.len());
                m.postings[i].amount += cent;
            }
            2 => {
                let i = rng.next(m.totals.len());
                m.totals[i].credit += cent;
            }
            3 => {
                let i = rng.next(m.documents.len());
                m.documents[i].debit.push('9');
            }
            4 => {
                let i = rng.next(m.postings.len());
                m.postings[i].documents += 1;
            }
            5 => m.number += 1,
            6 => m
                .root
                .replace_range(0..1, if m.root.starts_with('a') { "b" } else { "a" }),
            7 => {
                let i = rng.next(m.documents.len());
                m.documents[i].reference.push('x');
            }
            _ => m.digest = Digest::of(&[u8::try_from(round % 256).unwrap()]),
        }
        assert!(check(&m).is_err(), "round {round} went unnoticed");
    }
}

#[test]
fn a_posting_off_by_a_cent_is_named_with_its_documents_sum() {
    let mut h = busy().handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    h.postings[0].amount += d("0.01");
    let refused = check(&h).unwrap_err();
    assert!(
        refused.message.starts_with("Buchungszeile 1 ("),
        "{}",
        refused.message
    );
    assert!(
        refused.message.contains("Belege ergeben"),
        "{}",
        refused.message
    );
}

#[test]
fn the_general_ledgers_turnover_is_compared_account_by_account() {
    let h = busy().handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let same: Vec<Turnover> = h.totals.clone();
    assert!(compare(&h, &same).unwrap().matches);

    let mut off = same.clone();
    off[0].debit += d("0.01");
    off.push(Turnover {
        account: "9999".into(),
        debit: d("1.00"),
        credit: d("0"),
    });
    let c = compare(&h, &off).unwrap();
    assert!(!c.matches);
    let named: Vec<&str> = c.differences.iter().map(|x| x.account.as_str()).collect();
    assert_eq!(named, [off[0].account.as_str(), "9999"]);
    assert!(c.differences[1].konto.is_none());

    let missing = compare(&h, &same[1..]).unwrap();
    assert!(missing.differences[0].reported.is_none());

    let refusals = [
        vec![same[0].clone(), same[0].clone()],
        vec![Turnover {
            account: "1400".into(),
            debit: d("-1.00"),
            credit: d("0"),
        }],
        vec![Turnover {
            account: "1400".into(),
            debit: d("1.001"),
            credit: d("0"),
        }],
        vec![Turnover {
            account: "14 00".into(),
            debit: d("1"),
            credit: d("0"),
        }],
        (0..10_001)
            .map(|i| Turnover {
                account: format!("{i}"),
                debit: d("0"),
                credit: d("0"),
            })
            .collect(),
    ];
    for reported in refusals {
        assert!(compare(&h, &reported).is_err());
    }
}

#[test]
fn a_month_says_whether_it_can_close_and_what_stands_in_the_way() {
    let dates = |list: &[&str]| list.iter().map(|t| on(t)).collect::<BTreeSet<_>>();
    let issued = [
        Issued {
            number: 1,
            status: Status::Reconciled,
            dates: dates(&["2026-11-02", "2026-11-03"]),
        },
        Issued {
            number: 2,
            status: Status::Superseded,
            dates: dates(&["2026-11-04"]),
        },
        Issued {
            number: 3,
            status: Status::Posted,
            dates: dates(&["2026-11-04"]),
        },
    ];
    let m = month(2026, Month::November, &issued, &BTreeSet::new()).unwrap();
    assert_eq!(m.days.len(), 30);
    assert!(m.closable);
    assert_eq!(
        m.sentence,
        "November 2026 kann abgeschlossen werden: an 3 Tagen gebucht, 2 davon abgestimmt."
    );
    assert_eq!(m.days[3].handovers, [3]);

    let pending = dates(&["2026-11-30"]);
    let mut late = issued.to_vec();
    late.push(Issued {
        number: 4,
        status: Status::Difference,
        dates: dates(&["2026-11-03"]),
    });
    let m = month(2026, Month::November, &late, &pending).unwrap();
    assert!(!m.closable);
    assert_eq!(m.days[2].status, DayStatus::Difference);
    assert_eq!(m.days[29].status_de, "nicht übergeben");
    assert_eq!(
        m.sentence,
        "November 2026 kann noch nicht abgeschlossen werden: am 03.11.2026 weicht Übergabe 4 vom Hauptbuch ab; an einem weiteren Tag steht noch etwas aus."
    );

    let empty = month(2027, Month::February, &[], &BTreeSet::new()).unwrap();
    assert_eq!(empty.days.len(), 28);
    assert_eq!(
        empty.sentence,
        "Februar 2027 hat keine Buchungen und kann abgeschlossen werden."
    );
}

#[test]
fn pending_dates_are_what_was_booked_since_the_last_cut() {
    let mut books = busy();
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    assert!(books.pending(h.to).unwrap().is_empty());
    books
        .receive(&payment("p-9", "VK-1", "1.00", "2027-01-31"))
        .unwrap();
    assert_eq!(
        books.pending(h.to).unwrap(),
        BTreeSet::from([on("2027-01-31")])
    );
}

/// The time budget (`just perf`): ten thousand documents cut and checked, each under a
/// second on optimised code.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures its own duration"
)]
fn ten_thousand_documents_are_handed_over_quickly() {
    let mut books = books();
    for i in 0..10_000 {
        books
            .receive(&payment(
                &format!("p-{i}"),
                &format!("VK-{}", i % 500),
                "12.34",
                "2027-01-15",
            ))
            .unwrap();
    }
    let started = Instant::now();
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let cut = started.elapsed();
    let started = Instant::now();
    let checked = check(&h).unwrap();
    let checked_in = started.elapsed();
    assert_eq!(checked.documents, 10_000);
    assert_eq!(checked.total, d("123400.00"));
    // A debug build on a busy machine says nothing about the budget: `just perf` holds it.
    if !cfg!(debug_assertions) {
        assert!(cut.as_millis() < 1_000, "cut in {cut:?}");
        assert!(checked_in.as_millis() < 1_000, "checked in {checked_in:?}");
    }
}

fn settings() -> Settings {
    Settings {
        adviser: 29_098,
        client: 55_003,
        fiscal_year_start: 1,
        account_length: 4,
        lock: Lock::Open,
        chart: Some("03".into()),
    }
}

/// DATEV's turnover per account of `bytes`, in cents.
fn datev_turnover(bytes: &[u8]) -> BTreeMap<u32, (i64, i64)> {
    datev::Batch::read(bytes)
        .unwrap()
        .turnover()
        .unwrap()
        .into_iter()
        .map(|(account, t)| (account, (t.debit, t.credit)))
        .collect()
}

/// The Übergabe's postings of one month, per account, in cents.
fn month_turnover(h: &Handover, year: i32, month: Month) -> BTreeMap<u32, (i64, i64)> {
    let cents = |a: Decimal| {
        (a * d("100"))
            .normalize()
            .to_string()
            .parse::<i64>()
            .unwrap()
    };
    let mut out: BTreeMap<u32, (i64, i64)> = BTreeMap::new();
    for p in h
        .postings
        .iter()
        .filter(|p| p.date.year() == year && p.date.month() == month)
    {
        out.entry(p.debit.parse().unwrap()).or_default().0 += cents(p.amount);
        out.entry(p.credit.parse().unwrap()).or_default().1 += cents(p.amount);
    }
    out
}

#[test]
fn an_uebergabe_becomes_one_datev_batch_per_month() {
    let books = busy();
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    assert_eq!(extf::months(&h), ["2027-01", "2027-02"]);
    for (year, month) in [(2027, Month::January), (2027, Month::February)] {
        let summed = extf::render(&h, &settings(), year, month, Lines::Postings)
            .unwrap()
            .unwrap();
        let batch = datev::Batch::read(&summed).unwrap();
        assert_eq!(
            batch.to_bytes(),
            summed,
            "DATEV reads back what konto wrote"
        );
        let period = batch.header().period();
        assert_eq!(
            (period.from().month(), period.to().month()),
            (u8::from(month), u8::from(month))
        );
        assert_eq!(
            batch.header().fiscal_year_start(),
            datev::Date::ymd(2027, 1, 1).unwrap()
        );
        assert_eq!(
            datev_turnover(&summed),
            month_turnover(&h, year, month),
            "{month}"
        );
        // The same month renders the same bytes; per document it posts the same.
        let again = extf::render(&h, &settings(), year, month, Lines::Postings).unwrap();
        assert_eq!(again.as_deref(), Some(&summed[..]));
        let documents = extf::render(&h, &settings(), year, month, Lines::Documents)
            .unwrap()
            .unwrap();
        assert_eq!(datev_turnover(&documents), datev_turnover(&summed));
    }
    assert!(
        extf::render(&h, &settings(), 2027, Month::March, Lines::Postings)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        extf::file_name(&h, 2027, Month::January),
        "EXTF_sw_Uebergabe-1_2027-01.csv"
    );
}

#[test]
fn a_bill_line_names_its_bill_and_never_a_tax_key() {
    let books = busy();
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let bytes = extf::render(&h, &settings(), 2027, Month::February, Lines::Documents)
        .unwrap()
        .unwrap();
    let batch = datev::Batch::read(&bytes).unwrap();
    let bill = batch
        .bookings()
        .iter()
        .find(|b| b.contra() == 8400)
        .unwrap();
    assert_eq!(bill.document(), Some("R-000001"));
    assert_eq!(bill.text(), Some("Rechnung VK-1"));
    assert!(batch.bookings().iter().all(|b| b.tax_key().is_none()));
    let summed = extf::render(&h, &settings(), 2027, Month::February, Lines::Postings)
        .unwrap()
        .unwrap();
    let summed = datev::Batch::read(&summed).unwrap();
    assert!(
        summed
            .bookings()
            .iter()
            .all(|b| b.document() == Some("UE-1"))
    );
    assert_eq!(summed.header().description(), Some("Übergabe 1 02/2027"));
}

#[test]
fn erzeugt_am_is_the_cut_on_a_german_clock() {
    let books = busy();
    for (cut, hour) in [("2027-02-05T18:00:00Z", 19), ("2027-07-01T10:00:00Z", 12)] {
        let h = books.handover(1, 0, cut, &mapping()).unwrap().unwrap();
        let bytes = extf::render(&h, &settings(), 2027, Month::January, Lines::Postings)
            .unwrap()
            .unwrap();
        assert_eq!(
            datev::Batch::read(&bytes)
                .unwrap()
                .header()
                .created()
                .hour(),
            hour,
            "{cut}"
        );
    }
}

#[test]
fn a_fiscal_year_from_july_starts_before_january() {
    let books = busy();
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let july = Settings {
        fiscal_year_start: 7,
        ..settings()
    };
    let bytes = extf::render(&h, &july, 2027, Month::January, Lines::Postings)
        .unwrap()
        .unwrap();
    assert_eq!(
        datev::Batch::read(&bytes)
            .unwrap()
            .header()
            .fiscal_year_start(),
        datev::Date::ymd(2026, 7, 1).unwrap()
    );
}

#[test]
fn hostile_ids_never_break_or_poison_a_batch() {
    let mut books = books();
    for (i, (id, account)) in [
        ("=HYPERLINK(\"x\")", "VK-1"),
        ("+1", "=1+1"),
        ("@a", "@SUM(A1)"),
        ("-2", "-VK"),
        ("p 3", "VKü-1"),
        ("p-🙂", "VK 🙂"),
        ("ok/1", "VK-2"),
    ]
    .into_iter()
    .enumerate()
    {
        books
            .receive(&payment(
                id,
                account,
                &format!("{}.00", i + 1),
                "2027-01-15",
            ))
            .unwrap();
    }
    let h = books.handover(1, 0, CUT_AT, &mapping()).unwrap().unwrap();
    let bytes = extf::render(&h, &settings(), 2027, Month::January, Lines::Documents)
        .unwrap()
        .unwrap();
    let batch = datev::Batch::read(&bytes).unwrap();
    assert_eq!(batch.bookings().len(), 7);
    let text: String = bytes.iter().map(|&b| char::from(b)).collect();
    for line in text.lines().skip(2) {
        for field in line.split(';') {
            let field = field.trim_matches('"');
            assert!(
                !field.starts_with(['=', '+', '-', '@']),
                "{field} in {line}"
            );
        }
    }
    let documents: Vec<_> = batch
        .bookings()
        .iter()
        .map(|b| b.document().unwrap())
        .collect();
    assert_eq!(
        documents,
        ["UE-1", "UE-1", "UE-1", "UE-1", "UE-1", "UE-1", "ok/1"]
    );
    // Windows-1252 takes the umlaut; the emoji is not in it, so the text falls back.
    let texts: Vec<_> = batch.bookings().iter().map(|b| b.text().unwrap()).collect();
    assert_eq!(texts[4], "Zahlungseingang VKü-1");
    assert!(
        texts[5].starts_with("Zahlungseingang, Übergabe 1"),
        "{}",
        texts[5]
    );
}

#[test]
fn datev_settings_are_checked_with_the_mapping() {
    let with = |s: Settings| Mapping {
        datev: Some(s),
        ..mapping()
    };
    assert!(with(settings()).check().is_ok());
    assert_ne!(with(settings()).digest(), mapping().digest());
    for (why, bad) in [
        (
            "fiscal month",
            Settings {
                fiscal_year_start: 13,
                ..settings()
            },
        ),
        (
            "adviser",
            Settings {
                adviser: 5,
                ..settings()
            },
        ),
        (
            "length",
            Settings {
                account_length: 3,
                ..settings()
            },
        ),
        (
            "chart",
            Settings {
                chart: Some("3".into()),
                ..settings()
            },
        ),
    ] {
        assert!(with(bad).check().is_err(), "{why}");
    }
    let mut long = with(settings());
    long.revenue.insert("strom".into(), "84000".into());
    assert!(long.check().unwrap_err().message.contains("84000"));
    let mut letters = with(settings());
    letters.transit = "GT1".into();
    assert!(letters.check().is_err());
    for json in [
        r#"{"adviser":29098,"client":55003,"fiscal_year_start":1,"account_length":4}"#,
        r#"{"adviser":29098,"client":55003,"fiscal_year_start":1,"account_length":4,"lock":"open","bu":"9"}"#,
    ] {
        assert!(serde_json::from_str::<Settings>(json).is_err(), "{json}");
    }
}

/// An Übergabe of `n` payments on one day, built directly: the render does not care how it
/// was cut.
fn payments(n: usize) -> Handover {
    let documents: Vec<_> = (0..n)
        .map(|i| konto_ledger::handover::DocumentLine {
            date: on("2027-01-15"),
            kind: "payment".into(),
            reference: format!("p-{i}"),
            account: Some(format!("VK-{}", i % 500)),
            debit: "1360".into(),
            credit: "1400".into(),
            amount: d("12.34"),
        })
        .collect();
    let mut h = Handover {
        number: 1,
        creditor: creditor(),
        from: 0,
        to: 1,
        root: String::new(),
        cut_at: CUT_AT.into(),
        mapping: mapping().digest(),
        documents,
        postings: Vec::new(),
        totals: Vec::new(),
        digest: Digest::of(b""),
    };
    h.digest = h.content_digest();
    h
}

/// The budget holds for a release build only: `just perf` runs it.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures its own duration"
)]
fn ten_thousand_document_lines_render_quickly_and_a_hundred_thousand_are_refused() {
    let h = payments(10_000);
    let started = Instant::now();
    let bytes = extf::render(&h, &settings(), 2027, Month::January, Lines::Documents)
        .unwrap()
        .unwrap();
    let took = started.elapsed();
    assert_eq!(datev::Batch::read(&bytes).unwrap().bookings().len(), 10_000);
    if !cfg!(debug_assertions) {
        assert!(took.as_millis() < 1_000, "rendered in {took:?}");
    }
    let refused = extf::render(
        &payments(100_000),
        &settings(),
        2027,
        Month::January,
        Lines::Documents,
    )
    .unwrap_err();
    assert_eq!(refused.kind, RefusalKind::DatevRefused);
    assert!(refused.message.contains("99.999"), "{}", refused.message);
}
