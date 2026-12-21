//! Invoices another system sealed: booked once, owed like any bill, cancelled exactly.

use doubleentry::prelude::Side;
use konto_core::{AccountId, ContractRef, CreditorId, Digest, RefusalKind, SectionKey, day};
use konto_ledger::{Books, Cleared, EntryKind, Receivable, ReceivableItem};
use rust_decimal::Decimal;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn books() -> Books {
    Books::new(&CreditorId::new("sw").unwrap(), 2026..=2027).unwrap()
}

fn account() -> AccountId {
    AccountId::new("VK-1").unwrap()
}

fn item(contract: &str, net: &str, tax: &str) -> ReceivableItem {
    ReceivableItem {
        contract: ContractRef::new(contract).unwrap(),
        section: SectionKey::new("glasfaser").unwrap(),
        category: "S".into(),
        rate: d("19"),
        net: d(net),
        tax: d(tax),
    }
}

fn invoice(number: &str, items: Vec<ReceivableItem>) -> Receivable {
    Receivable {
        number: number.into(),
        digest: Digest::of(number.as_bytes()),
        account: account(),
        issue_date: day::parse("2026-12-03").unwrap(),
        due_date: day::parse("2026-12-17").unwrap(),
        gross: items.iter().map(|i| i.net + i.tax).sum(),
        items,
        mandate: None,
        cancels: None,
    }
}

fn storno(number: &str, of: &Receivable) -> Receivable {
    let mut storno = of.clone();
    storno.number = number.into();
    storno.digest = Digest::of(number.as_bytes());
    storno.issue_date = day::parse("2026-12-10").unwrap();
    storno.gross = -of.gross;
    storno.cancels = Some(of.number.clone());
    for item in &mut storno.items {
        item.net = -item.net;
        item.tax = -item.tax;
    }
    storno
}

fn two() -> Receivable {
    invoice(
        "TK-1",
        vec![
            item("telco/1", "33.61", "6.39"),
            item("telco/2", "8.40", "1.60"),
        ],
    )
}

#[test]
fn an_invoice_is_booked_once_and_owed_per_contract() {
    let mut books = books();
    let first = books.post_receivable(&two()).unwrap();
    let head = books.head();
    let again = books.post_receivable(&two()).unwrap();
    assert!(!first.replayed && again.replayed && first.entry == again.entry);
    assert_eq!(books.head(), head);
    let open: Vec<_> = books
        .items(&account())
        .unwrap()
        .into_iter()
        .map(|i| (i.key, i.open, i.due.to_string()))
        .collect();
    assert_eq!(
        open,
        [
            ("TK-1#0".to_owned(), d("40.00"), "2026-12-17".to_owned()),
            ("TK-1#1".to_owned(), d("10.00"), "2026-12-17".to_owned()),
        ]
    );
    let statement = books.statement(&account()).unwrap();
    assert_eq!(statement.lines[0].kind, EntryKind::Receivable);
    assert_eq!(
        statement.lines[0].text_de,
        "Rechnung TK-1, gesondert zugestellt"
    );
    assert_eq!(statement.closing_de, "Offen 50,00 €");
    books.audit().unwrap();
}

#[test]
fn other_content_under_the_number_is_refused() {
    let mut books = books();
    books.post_receivable(&two()).unwrap();
    let head = books.head();
    let mut other = two();
    other.mandate = Some("M-1".into());
    let refusal = books.post_receivable(&other).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::DuplicateId);
    assert_eq!(books.head(), head);
}

#[test]
fn what_does_not_add_up_is_refused() {
    type Change = fn(&mut Receivable);
    let mut books = books();
    let head = books.head();
    let cases: [(Change, RefusalKind); 11] = [
        (|r| r.gross = d("50.01"), RefusalKind::InvalidAmount),
        (
            |r| {
                r.items[0].tax = d("6.42");
                r.gross = d("50.03");
            },
            RefusalKind::InvalidAmount,
        ),
        (
            |r| r.items[0].category = "E".into(),
            RefusalKind::InvalidAmount,
        ),
        (
            |r| r.items[0].category = "X".into(),
            RefusalKind::InvalidAmount,
        ),
        (|r| r.items[0].rate = d("0"), RefusalKind::InvalidAmount),
        (|r| r.items[0].net = d("33.605"), RefusalKind::InvalidAmount),
        (
            |r| {
                r.items.clear();
                r.gross = d("0");
            },
            RefusalKind::InvalidAmount,
        ),
        (|r| r.number = " TK-1".into(), RefusalKind::InvalidId),
        (|r| r.number = "T".repeat(65), RefusalKind::InvalidId),
        (
            |r| r.due_date = day::parse("2026-12-02").unwrap(),
            RefusalKind::DueBeforeIssue,
        ),
        (
            |r| r.items = vec![r.items[0].clone(); 201],
            RefusalKind::TooLarge,
        ),
    ];
    for (n, (change, kind)) in cases.into_iter().enumerate() {
        let mut bad = two();
        change(&mut bad);
        assert_eq!(books.post_receivable(&bad).unwrap_err().kind, kind, "{n}");
    }
    assert_eq!(books.head(), head);
}

#[test]
fn tax_may_be_rounded_per_line_or_per_invoice() {
    // 3 × 0,03 € at 19 %: 0,01 € each per line, 0,02 € on the sum.
    let lines: Vec<_> = (1..=3)
        .map(|n| item(&format!("t/{n}"), "0.03", "0.01"))
        .collect();
    books().post_receivable(&invoice("A", lines)).unwrap();
}

#[test]
fn a_cancellation_clears_what_is_open() {
    let mut books = books();
    books.post_receivable(&two()).unwrap();
    let cancel = storno("TK-2", &two());
    books.post_receivable(&cancel).unwrap();
    assert!(books.post_receivable(&cancel).unwrap().replayed);
    assert_eq!(books.items(&account()).unwrap(), []);
    assert_eq!(books.cancelled_by("TK-1"), Some("TK-2"));
    let statement = books.statement(&account()).unwrap();
    assert_eq!(
        statement.lines[1].text_de,
        "Storno TK-2 zur Rechnung TK-1, gesondert zugestellt"
    );
    assert_eq!(statement.closing_de, "Ausgeglichen");
    books.audit().unwrap();
}

#[test]
fn a_cancellation_of_a_paid_invoice_leaves_a_credit() {
    let mut books = books();
    let paid = invoice("TK-1", vec![item("telco/1", "33.61", "6.39")]);
    books.post_receivable(&paid).unwrap();
    let cleared = collect(&mut books, "2026-12-05");
    books.post_receivable(&storno("TK-2", &paid)).unwrap();
    let items = books.items(&account()).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].side, items[0].open), (Side::Credit, d("40.00")));

    // The debit returned after the cancellation opens the item again; the credit meets it.
    books
        .return_debit(
            "L-1-0001",
            &account(),
            &cleared,
            (d("0"), "AM04"),
            day::parse("2026-12-20").unwrap(),
        )
        .unwrap();
    let net: Decimal = books
        .items(&account())
        .unwrap()
        .iter()
        .map(|i| {
            if i.side == Side::Debit {
                i.open
            } else {
                -i.open
            }
        })
        .sum();
    assert_eq!(net, d("0.00"));
    books.audit().unwrap();
}

/// Pay every open item as a direct debit would, and answer what it cleared.
fn collect(books: &mut Books, on: &str) -> Vec<Cleared> {
    let key = konto_core::ReviewKey::from_bytes([7; 32]);
    let debtors = [konto_ledger::Debtor {
        account: account(),
        bills: vec!["TK-1".into()],
        revision: Digest::of(b"m"),
    }];
    let on = day::parse(on).unwrap();
    let collection = day::parse("2026-12-18").unwrap();
    let (review, debits) = books
        .review_collections(
            &key,
            konto_core::ReviewId::new("L-1").unwrap(),
            "clerk",
            (on, collection),
            &debtors,
        )
        .unwrap();
    books
        .confirm_collections(&key, &review, "clerk", (on, collection), &debtors)
        .unwrap();
    debits[0].cleared.clone()
}

#[test]
fn only_the_exact_opposite_cancels_and_only_once() {
    let mut books = books();
    books.post_receivable(&two()).unwrap();
    let head = books.head();
    let mut unknown = storno("TK-2", &two());
    unknown.cancels = Some("TK-9".into());
    assert_eq!(
        books.post_receivable(&unknown).unwrap_err().kind,
        RefusalKind::NotBooked
    );
    let cases: [fn(&mut Receivable); 4] = [
        |r| {
            r.items.pop();
            r.gross = d("-40.00");
        },
        |r| r.account = AccountId::new("VK-2").unwrap(),
        |r| r.items[0].contract = ContractRef::new("telco/3").unwrap(),
        |r| r.issue_date = day::parse("2026-12-01").unwrap(),
    ];
    for change in cases {
        let mut bad = storno("TK-2", &two());
        change(&mut bad);
        assert_eq!(
            books.post_receivable(&bad).unwrap_err().kind,
            RefusalKind::CancellationMismatch
        );
    }
    assert_eq!(books.head(), head);
    let cancel = storno("TK-2", &two());
    books.post_receivable(&cancel).unwrap();
    for (number, of) in [("TK-3", &two()), ("TK-4", &cancel)] {
        assert_eq!(
            books.post_receivable(&storno(number, of)).unwrap_err().kind,
            RefusalKind::CancellationMismatch
        );
    }
}

#[test]
fn a_correction_of_its_own_is_a_credit() {
    let mut books = books();
    books
        .post_receivable(&invoice("TK-5", vec![item("telco/1", "-8.40", "-1.60")]))
        .unwrap();
    let items = books.items(&account()).unwrap();
    assert_eq!((items[0].side, items[0].open), (Side::Credit, d("10.00")));
}

#[test]
fn a_returned_debit_is_cancelled_too_but_the_banks_fee_stays() {
    let mut books = books();
    let invoice = invoice("TK-1", vec![item("telco/1", "33.61", "6.39")]);
    books.post_receivable(&invoice).unwrap();
    let cleared = collect(&mut books, "2026-12-05");
    books
        .return_debit(
            "L-1-0001",
            &account(),
            &cleared,
            (d("3.50"), "MD01"),
            day::parse("2026-12-08").unwrap(),
        )
        .unwrap();
    books.post_receivable(&storno("TK-2", &invoice)).unwrap();
    let items = books.items(&account()).unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].fee);
    assert_eq!(items[0].open, d("3.50"));
    books.audit().unwrap();
}
