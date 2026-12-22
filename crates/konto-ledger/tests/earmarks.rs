//! A payment made for one contract settles that contract only, until somebody releases it;
//! and any payment can be taken back.

use std::collections::BTreeMap;

use konto_bill::{
    BillRequest, Charge, ChargeAmount, InvoiceNumber, PaymentReceived, Section, VatTreatment, seal,
};
use konto_core::{
    AccountId, ChargeId, ContractRef, CreditorId, Digest, PaymentId, Period, RefusalKind, ReviewId,
    ReviewKey, SectionKey, day,
};
use konto_ledger::{Books, Debtor, Payee, Purpose, SetOff, Side, bill_items};
use rust_decimal::Decimal;
use serde_json::Value;
use time::Date;

const HOUSEHOLD: &str = include_str!("../../konto-bill/tests/fixtures/household.json");
const MOBIL: &str = "telco:contract/PREPAID-1";
const STROM: &str = "mako:vertrag/V-1";

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn date(text: &str) -> Date {
    day::parse(text).unwrap()
}

fn account() -> AccountId {
    AccountId::new("VK-1").unwrap()
}

fn contract(text: &str) -> ContractRef {
    ContractRef::new(text).unwrap()
}

fn key() -> ReviewKey {
    ReviewKey::from_bytes([7; 32])
}

fn run(id: &str) -> ReviewId {
    ReviewId::new(id).unwrap()
}

/// 119,00 € for electricity and the mobile contract's end price.
fn request(
    period: (&str, &str),
    mobil: Option<&str>,
    payments: Vec<PaymentReceived>,
) -> BillRequest {
    let fixture: Value = serde_json::from_str(HOUSEHOLD).unwrap();
    let part = |name: &str| fixture["request"][name].clone();
    let mut sections = vec![];
    let mut charges = vec![];
    let mut add = |key: &str, of: &str, amount: &str, tax_included: bool| {
        sections.push(Section {
            key: SectionKey::new(key).unwrap(),
            producer: "test".into(),
            ordinal: 1,
            title: key.into(),
            blocks: vec![],
            facts: vec![],
            legal_basis: vec![],
        });
        charges.push(Charge {
            id: ChargeId::new(format!("{key}-{}", period.0)).unwrap(),
            account: account(),
            creditor: CreditorId::new("sw").unwrap(),
            contract: contract(of),
            currency: "EUR".into(),
            section: SectionKey::new(key).unwrap(),
            period: Period::new(date(period.0), date(period.1)).unwrap(),
            product: key.into(),
            description: key.into(),
            amount: ChargeAmount::Fixed { amount: d(amount) },
            tax_included,
            vat: VatTreatment::Standard { rate: d("19") },
            source: "test".into(),
            evidence: Digest::of(key.as_bytes()),
            corrects: None,
            position: None,
            reversal: false,
        });
    };
    add("strom", STROM, "100.00", false);
    if let Some(price) = mobil {
        add("mobil", MOBIL, price, true);
    }
    BillRequest {
        account: account(),
        creditor: CreditorId::new("sw").unwrap(),
        currency: "EUR".into(),
        period: Period::new(date(period.0), date(period.1)).unwrap(),
        charges_end: None,
        issue_date: date(period.1),
        due_date: date(period.1),
        seller: serde_json::from_value(part("seller")).unwrap(),
        buyer: serde_json::from_value(part("buyer")).unwrap(),
        sections,
        charges,
        payments,
        preceding: vec![],
        self_billing: None,
    }
}

fn payment(id: &str, amount: &str, of: Option<&str>) -> PaymentReceived {
    PaymentReceived {
        id: PaymentId::new(id).unwrap(),
        account: account(),
        creditor: CreditorId::new("sw").unwrap(),
        date: date("2027-01-10"),
        contract: of.map(contract),
        description: "Aufladung".into(),
        amount: d(amount),
        tax: None,
    }
}

fn number(sequence: u64) -> InvoiceNumber {
    InvoiceNumber {
        series: "R".into(),
        sequence,
    }
}

fn books() -> Books {
    Books::new(&CreditorId::new("sw").unwrap(), 2027..=2027).unwrap()
}

fn open(books: &Books, of: &str) -> Decimal {
    books
        .items(&account())
        .unwrap()
        .iter()
        .filter(|i| i.side == Side::Debit && i.contract == Some(contract(of)))
        .map(|i| i.open)
        .sum()
}

#[test]
fn an_end_price_is_what_its_contract_owes() {
    let bill = seal(
        &request(("2027-01-01", "2027-02-01"), Some("39.99"), vec![]),
        number(1),
        None,
    )
    .unwrap();
    let items = bill_items(&bill).unwrap();
    let gross: BTreeMap<&str, Decimal> = items
        .iter()
        .map(|i| (i.contract.as_str(), i.gross))
        .collect();
    assert_eq!(gross[MOBIL], d("39.99"));
    assert_eq!(gross[STROM], d("119.00"));
    assert_eq!(
        items.iter().map(|i| i.gross).sum::<Decimal>(),
        bill.computed.gross_total
    );
}

#[test]
fn a_bill_takes_a_top_up_for_its_contract_only() {
    let mut books = books();
    let top_up = payment("a-top-up", "20.00", Some(MOBIL));
    let free = payment("b-free", "30.00", None);
    books.receive(&top_up).unwrap();
    books.receive(&free).unwrap();
    // The free payment stands first by id order in neither case: the top-up is applied first.
    let bill = seal(
        &request(
            ("2027-01-01", "2027-02-01"),
            Some("9.99"),
            vec![payment("a-top-up", "9.99", Some(MOBIL)), free],
        ),
        number(1),
        None,
    )
    .unwrap();
    books.post_bill(&bill).unwrap();
    assert_eq!(open(&books, MOBIL), d("0"));
    assert_eq!(open(&books, STROM), d("89.00"));
    let standing = books.standing(&account()).unwrap();
    assert_eq!(standing.owed, d("89.00"));
    assert_eq!(standing.owed, bill.computed.payable);
    let [kept] = &standing.kept[..] else {
        panic!("{standing:?}")
    };
    assert_eq!(
        (kept.payment.as_str(), kept.amount, kept.contract.as_str()),
        ("a-top-up", d("10.01"), MOBIL)
    );
    books.audit().unwrap();
}

#[test]
fn a_debit_collects_what_other_contracts_owe_in_full() {
    let mut books = books();
    books
        .receive(&payment("top-up", "50.00", Some(MOBIL)))
        .unwrap();
    let bill = seal(
        &request(("2027-01-01", "2027-02-01"), Some("9.99"), vec![]),
        number(1),
        None,
    )
    .unwrap();
    books.post_bill(&bill).unwrap();
    let on = date("2027-02-01");
    let bills = vec!["R-000001".to_owned()];
    assert_eq!(
        books.collectable(&account(), &bills, on).unwrap(),
        Some(d("119.00"))
    );
    let debtors = [Debtor {
        account: account(),
        revision: Digest::of(b"m"),
        bills,
    }];
    let (review, debits) = books
        .review_collections(&key(), run("run-1"), "clerk", (on, on), &debtors)
        .unwrap();
    assert_eq!(debits[0].amount, d("119.00"));
    assert_eq!(debits[0].cleared.len(), 1);
    books
        .confirm_collections(&key(), &review, "clerk", (on, on), &debtors)
        .unwrap();
    let standing = books.standing(&account()).unwrap();
    assert_eq!(
        (standing.owed, standing.kept[0].amount),
        (d("0"), d("40.01"))
    );
    // Nothing of it is paid out either.
    assert_eq!(books.payable(&account()).unwrap(), None);
    books.audit().unwrap();
}

#[test]
fn a_payout_leaves_the_top_up_until_it_is_released() {
    let mut books = books();
    books
        .receive(&payment("top-up", "20.00", Some(MOBIL)))
        .unwrap();
    books.receive(&payment("free", "5.00", None)).unwrap();
    assert_eq!(books.payable(&account()).unwrap(), Some(d("5.00")));
    let payees = [Payee {
        account: account(),
        revision: Digest::of(b"iban"),
    }];
    let on = date("2027-03-01");
    let (review, payouts) = books
        .review_payouts(&key(), run("p-1"), "clerk", on, &payees)
        .unwrap();
    assert_eq!(payouts[0].amount, d("5.00"));

    let id = PaymentId::new("top-up").unwrap();
    assert!(books.release(&id).unwrap());
    assert!(
        !books.release(&id).unwrap(),
        "a second release changes nothing"
    );
    let stale = books
        .confirm_payouts(&key(), &review, "clerk", on, &payees, false)
        .unwrap_err();
    assert_eq!(stale.kind, RefusalKind::StaleEvidence);

    let (review, payouts) = books
        .review_payouts(&key(), run("p-2"), "clerk", on, &payees)
        .unwrap();
    assert_eq!(payouts[0].amount, d("25.00"));
    books
        .confirm_payouts(&key(), &review, "clerk", on, &payees, false)
        .unwrap();
    assert_eq!(books.payable(&account()).unwrap(), None);
    assert!(books.payment(&id).unwrap().unwrap().open.is_zero());
    books.audit().unwrap();
}

#[test]
fn by_hand_it_reaches_its_contract_only() {
    let mut books = books();
    books
        .receive(&payment("top-up", "20.00", Some(MOBIL)))
        .unwrap();
    books
        .post_bill(
            &seal(
                &request(("2027-01-01", "2027-02-01"), Some("9.99"), vec![]),
                number(1),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    let id = PaymentId::new("top-up").unwrap();
    let on = date("2027-02-02");
    let review = |books: &Books| {
        books
            .review_allocation(
                &key(),
                run("a-1"),
                "clerk",
                &account(),
                &id,
                &Purpose::Contract(contract(STROM)),
                on,
            )
            .unwrap()
            .1
    };
    let allocation = review(&books);
    assert_eq!((allocation.applied.len(), allocation.rest), (1, d("10.01")));
    books.release(&id).unwrap();
    assert_eq!(review(&books).rest, d("0"));
}

#[test]
fn a_payment_reads_as_booked() {
    let mut books = books();
    books
        .receive(&payment("top-up", "20.00", Some(MOBIL)))
        .unwrap();
    books.receive(&payment("free", "5.00", None)).unwrap();
    let read = |id: &str| books.payment(&PaymentId::new(id).unwrap()).unwrap();
    let top_up = read("top-up").unwrap();
    assert_eq!(top_up.account, account());
    assert_eq!(top_up.date, date("2027-01-10"));
    assert_eq!((top_up.amount, top_up.open), (d("20.00"), d("20.00")));
    assert_eq!(top_up.contract, Some(contract(MOBIL)));
    assert!(!top_up.released);
    assert_eq!(read("none"), None);
    for id in ["free", "none"] {
        let refused = books.release(&PaymentId::new(id).unwrap()).unwrap_err();
        assert_eq!(refused.kind, RefusalKind::NotBooked);
    }
    // The same payment for another contract is another payment.
    assert!(
        books
            .receive(&payment("top-up", "20.00", Some(STROM)))
            .is_err()
    );
}

fn statement_text(books: &Books) -> String {
    books
        .statement(&account())
        .unwrap()
        .lines
        .last()
        .unwrap()
        .text_de
        .clone()
}

#[test]
fn a_returned_payment_owes_the_bill_again() {
    let mut books = books();
    let paid = payment("p-1", "119.00", None);
    books.receive(&paid).unwrap();
    let bill = seal(
        &request(("2027-01-01", "2027-02-01"), None, vec![paid]),
        number(1),
        None,
    )
    .unwrap();
    books.post_bill(&bill).unwrap();
    assert_eq!(open(&books, STROM), d("0"));

    let id = PaymentId::new("p-1").unwrap();
    let on = date("2027-02-10");
    let first = books.return_payment(&id, ("FRAD", None), on).unwrap();
    assert!(!first.replayed);
    assert_eq!(open(&books, STROM), d("119.00"));
    assert_eq!(books.standing(&account()).unwrap().owed, d("119.00"));
    let item = books
        .items(&account())
        .unwrap()
        .into_iter()
        .find(|i| i.side == Side::Debit)
        .unwrap();
    assert_eq!(item.due, date("2027-02-01"), "the bill's own due day");

    let read = books.payment(&id).unwrap().unwrap();
    assert_eq!(read.open, d("0"));
    let returned = read.returned.unwrap();
    assert_eq!((returned.code.as_str(), returned.on), ("FRAD", on));
    assert_eq!(
        statement_text(&books),
        "Zahlung p-1 zurückgebucht: Betrugsverdacht (FRAD)"
    );

    let again = books.return_payment(&id, ("FRAD", None), on).unwrap();
    assert_eq!((again.entry, again.replayed), (first.entry, true));
    books.audit().unwrap();
}

#[test]
fn a_returned_top_up_keeps_nothing() {
    let mut books = books();
    books
        .receive(&payment("top-up", "20.00", Some(MOBIL)))
        .unwrap();
    assert_eq!(books.standing(&account()).unwrap().kept.len(), 1);
    let id = PaymentId::new("top-up").unwrap();
    books
        .return_payment(&id, ("NARR", Some("falsches Konto")), date("2027-01-11"))
        .unwrap();
    let standing = books.standing(&account()).unwrap();
    assert_eq!((standing.owed, standing.kept.len()), (d("0.00"), 0));
    assert_eq!(
        statement_text(&books),
        "Zahlung top-up zurückgebucht: falsches Konto"
    );
    let returned = books.payment(&id).unwrap().unwrap().returned.unwrap();
    assert_eq!(returned.text.as_deref(), Some("falsches Konto"));
    books.audit().unwrap();
}

#[test]
fn a_paid_out_credit_is_owed_again() {
    let mut books = books();
    books.receive(&payment("free", "5.00", None)).unwrap();
    let payees = [Payee {
        account: account(),
        revision: Digest::of(b"iban"),
    }];
    let on = date("2027-03-01");
    let (review, _) = books
        .review_payouts(&key(), run("p-1"), "clerk", on, &payees)
        .unwrap();
    books
        .confirm_payouts(&key(), &review, "clerk", on, &payees, false)
        .unwrap();
    assert_eq!(books.standing(&account()).unwrap().owed, d("0.00"));
    books
        .return_payment(&PaymentId::new("free").unwrap(), ("DUPL", None), on)
        .unwrap();
    assert_eq!(books.standing(&account()).unwrap().owed, d("5.00"));
    books.audit().unwrap();
}

#[test]
fn only_a_booked_payment_comes_back() {
    let mut books = books();
    let refused = books
        .return_payment(
            &PaymentId::new("none").unwrap(),
            ("FRAD", None),
            date("2027-01-11"),
        )
        .unwrap_err();
    assert_eq!(refused.kind, RefusalKind::NotBooked);
}

const EEG: &str = "mako:feed-in/A-7";

/// Strom 119,00 € owed beside a feed-in credit of 95,20 € (80,00 € net) on another contract,
/// or on the same one.
fn feed_in(books: &mut Books, credit_contract: &str) -> String {
    let mut r = request(("2027-01-01", "2027-02-01"), None, vec![]);
    let mut credit = r.charges[0].clone();
    credit.id = ChargeId::new("einspeisung").unwrap();
    credit.contract = contract(credit_contract);
    credit.section = SectionKey::new("einspeisung").unwrap();
    credit.amount = ChargeAmount::Fixed {
        amount: d("-80.00"),
    };
    let mut section = r.sections[0].clone();
    section.key = SectionKey::new("einspeisung").unwrap();
    section.ordinal = 2;
    r.sections.push(section);
    r.charges.push(credit);
    let bill = seal(&r, number(1), None).unwrap();
    books.post_bill(&bill).unwrap();
    bill.number().unwrap().to_string()
}

fn paid_out(books: &mut Books) -> Decimal {
    let payees = [Payee {
        account: account(),
        revision: Digest::of(b"iban"),
    }];
    let on = date("2027-03-01");
    let (review, planned) = books
        .review_payouts(&key(), run("p-1"), "clerk", on, &payees)
        .unwrap();
    books
        .confirm_payouts(&key(), &review, "clerk", on, &payees, false)
        .unwrap();
    planned[0].amount
}

#[test]
fn a_credit_under_none_is_paid_in_full_beside_an_open_debit() {
    let mut books = books();
    books.set_off(&contract(EEG), SetOff::None);
    let bill = feed_in(&mut books, EEG);
    let standing = books.standing(&account()).unwrap();
    assert_eq!((standing.owed, standing.credit), (d("119.00"), d("95.20")));
    assert_eq!(
        books
            .collectable(&account(), &[bill], date("2027-03-01"))
            .unwrap(),
        Some(d("119.00"))
    );
    assert_eq!(paid_out(&mut books), d("95.20"));
    assert_eq!(open(&books, STROM), d("119.00"));
    assert_eq!(books.set_off_shares("payout/p-1-0001").1.len(), 0);
    let paid = books.payout_shares("p-1-0001");
    assert_eq!(paid.len(), 1);
    assert_eq!(
        (paid[0].charge.as_str(), paid[0].amount),
        ("einspeisung", d("95.20"))
    );
    books.audit().unwrap();
}

#[test]
fn without_a_rule_a_credit_settles_its_own_contract_only() {
    let mut ledger = books();
    feed_in(&mut ledger, EEG);
    assert_eq!(paid_out(&mut ledger), d("95.20"));
    assert_eq!(open(&ledger, STROM), d("119.00"));

    let mut same = books();
    feed_in(&mut same, STROM);
    assert!(same.payable(&account()).unwrap().is_none());
    assert_eq!(same.standing(&account()).unwrap().owed, d("23.80"));
}

#[test]
fn under_any_a_credit_settles_every_debit_and_the_run_names_both_sides() {
    let mut books = books();
    books.set_off(&contract(EEG), SetOff::Any);
    books.set_off(&contract(STROM), SetOff::Any);
    let bill = feed_in(&mut books, EEG);
    let standing = books.standing(&account()).unwrap();
    assert_eq!(
        (standing.owed, standing.credit, standing.balance()),
        (d("23.80"), d("0.00"), d("23.80"))
    );
    assert!(books.payable(&account()).unwrap().is_none());
    assert_eq!(
        books
            .collectable(&account(), &[bill], date("2027-03-01"))
            .unwrap(),
        Some(d("23.80"))
    );
}

#[test]
fn a_changed_rule_makes_a_reviewed_run_stale() {
    let mut books = books();
    books.set_off(&contract(EEG), SetOff::None);
    feed_in(&mut books, EEG);
    let payees = [Payee {
        account: account(),
        revision: Digest::of(b"iban"),
    }];
    let on = date("2027-03-01");
    let (review, _) = books
        .review_payouts(&key(), run("p-1"), "clerk", on, &payees)
        .unwrap();
    assert!(books.set_off(&contract(EEG), SetOff::Any));
    assert!(
        !books.set_off(&contract(EEG), SetOff::Any),
        "the same rule again changes nothing"
    );
    let refused = books
        .confirm_payouts(&key(), &review, "clerk", on, &payees, false)
        .unwrap_err();
    assert_eq!(refused.kind, RefusalKind::StaleEvidence);
}
