//! The household bill end to end: received, posted, allocated, stated and dunned.

use std::collections::BTreeMap;

use konto_bill::{Bill, BillRequest, InvoiceNumber, PaymentReceived, preview, seal};
use konto_collect::{ClaimState, Step, assess};
use konto_core::{
    AccountId, ContractRef, Decimal, PaymentId, RefusalKind, ReviewId, ReviewKey, day,
};
use konto_ledger::{Books, Purpose, Side};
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

fn books() -> Books {
    let mut books = Books::new(&request().creditor, 2026..=2028).unwrap();
    for p in &request().payments {
        books.receive(p).unwrap();
    }
    books
}

fn account() -> AccountId {
    request().account
}

fn payment(id: &str, amount: &str, date: &str) -> PaymentReceived {
    PaymentReceived {
        id: PaymentId::new(id).unwrap(),
        account: account(),
        creditor: request().creditor,
        date: on(date),
        description: "Überweisung".into(),
        amount: d(amount),
        tax: None,
        contract: None,
    }
}

#[test]
fn a_sealed_bill_becomes_three_open_items() {
    let mut books = books();
    let posted = books.post_bill(&sealed()).unwrap().unwrap();
    assert!(!posted.replayed);
    let items = books.items(&account()).unwrap();
    let debits: Vec<_> = items.iter().filter(|i| i.side == Side::Debit).collect();
    assert_eq!(debits.len(), 3);
    assert_eq!(
        debits.iter().map(|i| i.original).sum::<Decimal>(),
        d("187.71")
    );
    assert_eq!(debits.iter().map(|i| i.open).sum::<Decimal>(), d("27.71"));
    assert!(
        items.iter().all(|i| i.side == Side::Debit),
        "both Abschläge are fully applied"
    );
    let contracts: Vec<_> = debits
        .iter()
        .map(|i| i.contract.clone().unwrap().to_string())
        .collect();
    assert_eq!(
        contracts,
        [
            "mako:vertrag/V-77",
            "telco:subscription/S-9",
            "mako:vertrag/V-78"
        ]
    );
    assert!(
        debits
            .iter()
            .all(|i| i.due == on("2027-02-17") && i.bill.as_deref() == Some("R-2027-000042"))
    );

    // the entry carries the bill number and digest
    let record = books.journal().entry(posted.entry).unwrap();
    let doc = &record.parts().documents[0];
    assert_eq!(doc.reference(), "R-2027-000042");
    assert_eq!(doc.sha256(), Some(sealed().digest.as_bytes()));
    books.audit().unwrap();

    // a retry books nothing
    let again = books.post_bill(&sealed()).unwrap().unwrap();
    assert!(again.replayed && again.entry == posted.entry);
    assert_eq!(books.items(&account()).unwrap(), items);
    books.audit().unwrap();
}

#[test]
fn previews_foreign_and_unbooked_inputs_are_refused() {
    let mut books = books();
    assert_eq!(
        books
            .post_bill(&preview(&request()).unwrap())
            .unwrap_err()
            .kind,
        RefusalKind::NotSealed
    );
    let mut fresh = Books::new(&request().creditor, 2027..=2027).unwrap();
    assert_eq!(
        fresh.post_bill(&sealed()).unwrap_err().kind,
        RefusalKind::NotBooked,
        "the Abschläge were not received"
    );
    let mut foreign = payment("x", "10.00", "2027-03-01");
    foreign.creditor = konto_core::CreditorId::new("andere-gmbh").unwrap();
    assert_eq!(
        books.receive(&foreign).unwrap_err().kind,
        RefusalKind::ForeignInput
    );
    assert_eq!(
        books
            .receive(&payment("y", "10.00", "2025-12-31"))
            .unwrap_err()
            .kind,
        RefusalKind::OutsideBooks
    );
    assert_eq!(
        books
            .receive(&payment("z", "0", "2027-03-01"))
            .unwrap_err()
            .kind,
        RefusalKind::InvalidAmount
    );
    books.audit().unwrap();
}

#[test]
fn a_payment_is_reviewed_confirmed_and_stated() {
    let key = ReviewKey::from_bytes([3; 32]);
    let mut books = books();
    books.post_bill(&sealed()).unwrap();
    books
        .receive(&payment("p-3", "30.00", "2027-02-20"))
        .unwrap();
    let pid = PaymentId::new("p-3").unwrap();
    let (review, planned) = books
        .review_allocation(
            &key,
            ReviewId::new("rv-1").unwrap(),
            "clerk:anna",
            &account(),
            &pid,
            &Purpose::None,
            on("2027-02-20"),
        )
        .unwrap();
    assert_eq!(planned.rest, d("2.29"));
    assert_eq!(
        planned.summary_de(),
        "27,71 € auf 3 offene Posten verteilt, 2,29 € bleiben als Guthaben."
    );
    let done = books
        .confirm_allocation(
            &key,
            &review,
            "clerk:anna",
            &account(),
            &pid,
            &Purpose::None,
            on("2027-02-20"),
            false,
        )
        .unwrap();
    assert_eq!(done, planned);
    assert!(
        books
            .items(&account())
            .unwrap()
            .iter()
            .all(|i| i.side == Side::Credit),
        "only the credit remains"
    );
    books.audit().unwrap();

    // confirming the same review again: the items changed, so it is stale
    let stale = books
        .confirm_allocation(
            &key,
            &review,
            "clerk:anna",
            &account(),
            &pid,
            &Purpose::None,
            on("2027-02-20"),
            false,
        )
        .unwrap_err();
    assert_eq!(stale.kind, RefusalKind::StaleEvidence);

    statement_names_and_links(&books, pid.as_str());
    let statement = books.statement(&account()).unwrap();
    assert_eq!(statement.closing, d("-2.29"));
    assert_eq!(statement.closing_de, "Guthaben 2,29 €");
    assert!(
        statement
            .render_de()
            .contains("03.02.2027  Rechnung R-2027-000042  +187,71 €  27,71 €"),
        "{}",
        statement.render_de()
    );
}

#[test]
fn the_named_contract_comes_first() {
    let key = ReviewKey::from_bytes([3; 32]);
    let mut books = books();
    books.post_bill(&sealed()).unwrap();
    books
        .receive(&payment("p-4", "10.00", "2027-02-20"))
        .unwrap();
    let pid = PaymentId::new("p-4").unwrap();
    let fibre = Purpose::Contract(ContractRef::new("telco:subscription/S-9").unwrap());
    let (_, a) = books
        .review_allocation(
            &key,
            ReviewId::new("rv-2").unwrap(),
            "c",
            &account(),
            &pid,
            &fibre,
            on("2027-02-20"),
        )
        .unwrap();
    let items = books.items(&account()).unwrap();
    let fibre_item = items
        .iter()
        .find(|i| {
            i.contract
                .as_ref()
                .is_some_and(|c| c.as_str() == "telco:subscription/S-9")
        })
        .unwrap();
    assert_eq!(a.applied[0].0, fibre_item.key);
    assert_eq!(
        a.applied.iter().map(|(_, x)| *x).sum::<Decimal>(),
        d("10.00")
    );

    let nothing = Purpose::Bill("R-1999-000001".into());
    let (_, fallback) = books
        .review_allocation(
            &key,
            ReviewId::new("rv-3").unwrap(),
            "c",
            &account(),
            &pid,
            &nothing,
            on("2027-02-20"),
        )
        .unwrap();
    assert_eq!(
        fallback.applied.iter().map(|(_, x)| *x).sum::<Decimal>(),
        d("10.00"),
        "an empty purpose falls back to the default order"
    );
    books.audit().unwrap();
}

#[test]
fn open_items_are_dunned_on_booked_facts() {
    let mut books = books();
    books.post_bill(&sealed()).unwrap();
    let items = books.items(&account()).unwrap();
    let fibre_key = items
        .iter()
        .find(|i| {
            i.contract
                .as_ref()
                .is_some_and(|c| c.as_str().starts_with("telco"))
        })
        .unwrap()
        .key
        .clone();
    let states = BTreeMap::from([(fibre_key.clone(), ClaimState::Disputed)]);
    let claims = books.claims(&account(), &states).unwrap();
    assert_eq!(claims.len(), 3);
    assert_eq!(claims.iter().map(|c| c.amount).sum::<Decimal>(), d("27.71"));
    assert_eq!(
        claims
            .iter()
            .find(|c| c.id.as_str() == fibre_key)
            .unwrap()
            .state,
        ClaimState::Disputed
    );

    // the collections fixture's terms over these booked claims
    let mut case: konto_collect::AccountCase = serde_json::from_str(include_str!(
        "../../konto-collect/tests/fixtures/account.json"
    ))
    .unwrap();
    case.claims = claims;
    case.contracts
        .iter_mut()
        .for_each(|c| c.letters = konto_collect::Letters::default());
    let a = assess(&case, on("2027-03-01")).unwrap();
    assert_eq!(
        a.total_arrears,
        a.contracts.iter().map(|c| c.arrears).sum::<Decimal>()
    );
    assert!(
        a.contracts
            .iter()
            .all(|c| c.next == Step::Reminder || c.next == Step::None)
    );
    books.audit().unwrap();
}

#[test]
fn a_contract_credit_is_an_open_credit() {
    let mut r = request();
    r.payments.clear();
    let wasser = r
        .charges
        .iter_mut()
        .find(|c| c.section.as_str() == "wasser")
        .unwrap();
    wasser.amount = konto_bill::ChargeAmount::Fixed {
        amount: d("-50.00"),
    };
    let bill = seal(
        &r,
        InvoiceNumber {
            series: "R-2027".into(),
            sequence: 1,
        },
        None,
    )
    .unwrap();
    let mut books = Books::new(&r.creditor, 2027..=2027).unwrap();
    books.post_bill(&bill).unwrap();
    let credit = books
        .items(&account())
        .unwrap()
        .into_iter()
        .find(|i| i.side == Side::Credit)
        .unwrap();
    assert_eq!(credit.contract.unwrap().as_str(), "mako:vertrag/V-78");
    assert_eq!(credit.open, d("53.50"), "50,00 € net plus 7 % VAT");
    books.audit().unwrap();
}

/// The Kontoauszug after the household's month: texts, amounts and what each line links to.
fn statement_names_and_links(books: &konto_ledger::Books, pid: &str) {
    let statement = books.statement(&account()).unwrap();
    let texts: Vec<_> = statement
        .lines
        .iter()
        .map(|l| (l.text_de.as_str(), l.amount.to_string()))
        .collect();
    assert_eq!(
        texts,
        [
            ("Zahlung: Abschlag Januar Strom", "-80.00".to_owned()),
            (
                "Zahlung: Abschlag Januar Glasfaser und Wasser",
                "-80.00".to_owned()
            ),
            ("Rechnung R-2027-000042", "187.71".to_owned()),
            ("Zahlung: Überweisung", "-30.00".to_owned()),
        ]
    );
    let links: Vec<_> = statement
        .lines
        .iter()
        .map(|l| (l.kind, l.reference.as_deref()))
        .collect();
    assert_eq!(
        links,
        [
            (
                konto_ledger::EntryKind::Payment,
                Some("abschlag-2027-01-02")
            ),
            (
                konto_ledger::EntryKind::Payment,
                Some("abschlag-2027-01-15")
            ),
            (konto_ledger::EntryKind::Bill, Some("R-2027-000042")),
            (konto_ledger::EntryKind::Payment, Some(pid)),
        ]
    );
}

/// A claim's key names its bill and the receivable posting the ledger reports, one per
/// contract, and keeps it while it is partly paid.
#[test]
fn every_claim_key_reads_back_to_its_bill_posting() {
    let mut books = books();
    books.post_bill(&sealed()).unwrap();
    // an unapplied payment is a credit of the account, never a claim
    books
        .receive(&payment("p-late", "5.00", "2027-02-20"))
        .unwrap();
    let items = books.items(&account()).unwrap();
    let claims = books.claims(&account(), &BTreeMap::new()).unwrap();
    assert_eq!(claims.len(), 3, "one per contract, the payment is none");
    let mut postings = Vec::new();
    for claim in &claims {
        let (bill, posting) = konto_ledger::bill_posting(claim.id.as_str()).unwrap();
        assert_eq!(bill, "R-2027-000042");
        let item = items.iter().find(|i| i.key == claim.id.as_str()).unwrap();
        assert_eq!(item.contract.as_ref(), Some(&claim.contract));
        postings.push(posting);
    }
    postings.sort_unstable();
    assert_eq!(postings, [0, 1, 2], "each contract its own receivable");
    assert!(
        items
            .iter()
            .any(|i| i.bill.is_some() && i.open > Decimal::ZERO && i.open < i.original),
        "the Abschläge cleared part of a claim, which kept its key"
    );
    let credit = items.iter().find(|i| i.payment.is_some()).unwrap();
    assert_eq!(konto_ledger::bill_posting(&credit.key), None);
}
