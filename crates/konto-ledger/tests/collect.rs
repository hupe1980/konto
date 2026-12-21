//! A direct debit of the household bill: reviewed, confirmed, returned with a fee, and dunned
//! with the bank's reason.

use std::collections::BTreeMap;

use konto_bill::{Bill, BillRequest, InvoiceNumber, PaymentReceived, seal};
use konto_core::{AccountId, Decimal, Digest, PaymentId, RefusalKind, ReviewId, ReviewKey, day};
use konto_ledger::{Books, Debtor};
use time::Date;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn on(text: &str) -> Date {
    day::parse(text).unwrap()
}

fn request() -> BillRequest {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap();
    serde_json::from_value(fixture["request"].clone()).unwrap()
}

fn sealed() -> Bill {
    seal(
        &request(),
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 42,
        },
        Some(&InvoiceNumber {
            series: "R-2027".into(),
            sequence: 41,
        }),
    )
    .unwrap()
}

fn account() -> AccountId {
    request().account
}

fn books() -> Books {
    let mut books = Books::new(&request().creditor, 2026..=2028).unwrap();
    for p in &request().payments {
        books.receive(p).unwrap();
    }
    books.post_bill(&sealed()).unwrap();
    books
}

fn debtor() -> Debtor {
    Debtor {
        account: account(),
        revision: Digest::of(b"mandate VK-1-01"),
        bills: vec!["R-2027-000042".into()],
    }
}

const KEY: &[u8; 32] = b"0123456789abcdef0123456789abcdef";

fn run() -> ReviewId {
    ReviewId::new("DD20270217abc").unwrap()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one debit from review to its dunning"
)]
fn a_run_collects_the_announced_items_and_a_return_reopens_them() {
    let key = ReviewKey::from_bytes(*KEY);
    let mut books = books();
    let dates = (on("2027-02-10"), on("2027-02-17"));
    assert_eq!(
        books
            .collectable(&account(), &debtor().bills, dates.1)
            .unwrap(),
        Some(d("27.71"))
    );
    assert_eq!(
        books
            .collectable(&account(), &debtor().bills, on("2027-02-16"))
            .unwrap(),
        None,
        "not due before the bill's due day"
    );
    assert_eq!(
        books.collectable(&account(), &[], dates.1).unwrap(),
        None,
        "nothing announced"
    );

    let (review, planned) = books
        .review_collections(&key, run(), "clerk", dates, &[debtor()])
        .unwrap();
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].id, "DD20270217abc-0001");
    assert_eq!(planned[0].amount, d("27.71"));
    let debits = books
        .confirm_collections(&key, &review, "clerk", dates, &[debtor()])
        .unwrap();
    assert_eq!(debits, planned);
    assert!(
        books.items(&account()).unwrap().is_empty(),
        "every item is cleared"
    );
    books.audit().unwrap();

    // The bank returns it with 3,00 € fee: the items are open again, the fee is its own.
    let cleared = &debits[0].cleared;
    assert_eq!(
        cleared.iter().map(|c| c.amount).sum::<Decimal>(),
        d("27.71")
    );
    let returned = books
        .return_debit(
            &debits[0].id,
            &account(),
            cleared,
            (d("3.00"), "AM04"),
            on("2027-02-22"),
        )
        .unwrap();
    assert!(!returned.replayed);
    let again = books
        .return_debit(
            &debits[0].id,
            &account(),
            cleared,
            (d("3.00"), "AM04"),
            on("2027-02-22"),
        )
        .unwrap();
    assert!(
        again.replayed,
        "a second report of the same return books nothing"
    );
    let items = books.items(&account()).unwrap();
    assert_eq!(items.iter().map(|i| i.open).sum::<Decimal>(), d("30.71"));
    assert_eq!(items.iter().filter(|i| i.fee).count(), 1);
    assert!(
        items
            .iter()
            .all(|i| i.returned.as_ref().unwrap().code == "AM04")
    );
    assert!(books.has_returned(&account()).unwrap());
    assert_eq!(
        books
            .collectable(&account(), &debtor().bills, on("2027-03-01"))
            .unwrap(),
        None,
        "a returned item is never collected again by the same run logic"
    );

    // Dunning sees the claims with the reason; each keeps its contract and due day.
    let claims = books.claims(&account(), &BTreeMap::new()).unwrap();
    assert_eq!(claims.len(), 4);
    assert!(
        claims
            .iter()
            .all(|c| c.returned.as_ref().unwrap().code == "AM04")
    );
    assert_eq!(
        claims.iter().filter(|c| c.due == on("2027-02-17")).count(),
        3
    );
    assert_eq!(
        claims[0].returned.as_ref().unwrap().text_de(),
        "Lastschrift DD20270217abc-0001 am 22.02.2027 zurückgegeben: Deckung unzureichend (AM04)."
    );

    let statement = books.statement(&account()).unwrap();
    let texts: Vec<&str> = statement.lines.iter().map(|l| l.text_de.as_str()).collect();
    assert!(texts.contains(&"Lastschrift DD20270217abc-0001"));
    assert!(texts.contains(&"Rücklastschrift DD20270217abc-0001: Deckung unzureichend (AM04)"));
    assert_eq!(statement.closing, d("30.71"));
    books.audit().unwrap();
}

#[test]
fn a_credit_is_collected_first_and_a_changed_item_makes_the_run_stale() {
    let key = ReviewKey::from_bytes(*KEY);
    let mut books = books();
    books
        .receive(&PaymentReceived {
            id: PaymentId::new("p-early").unwrap(),
            account: account(),
            creditor: request().creditor,
            date: on("2027-02-05"),
            description: "Überweisung".into(),
            amount: d("10.00"),
            tax: None,
            contract: None,
        })
        .unwrap();
    let dates = (on("2027-02-10"), on("2027-02-17"));
    let (review, planned) = books
        .review_collections(&key, run(), "clerk", dates, &[debtor()])
        .unwrap();
    assert_eq!(planned[0].amount, d("17.71"), "the open credit is netted");
    assert_eq!(
        planned[0].cleared.iter().map(|c| c.amount).sum::<Decimal>(),
        d("17.71"),
        "a return reopens only what the debit took"
    );

    books
        .receive(&PaymentReceived {
            id: PaymentId::new("p-late").unwrap(),
            account: account(),
            creditor: request().creditor,
            date: on("2027-02-11"),
            description: "Überweisung".into(),
            amount: d("1.00"),
            tax: None,
            contract: None,
        })
        .unwrap();
    let refusal = books
        .confirm_collections(&key, &review, "clerk", dates, &[debtor()])
        .unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::StaleEvidence);

    let other = Debtor {
        revision: Digest::of(b"mandate VK-1-02"),
        ..debtor()
    };
    let (review, _) = books
        .review_collections(&key, run(), "clerk", dates, &[debtor()])
        .unwrap();
    let refusal = books
        .confirm_collections(&key, &review, "clerk", dates, &[other])
        .unwrap_err();
    assert_eq!(
        refusal.kind,
        RefusalKind::ReviewForOtherRequest,
        "a changed mandate is another request: the review never covers it"
    );
    books.audit().unwrap();
}
