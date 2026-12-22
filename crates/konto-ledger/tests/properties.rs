//! Properties: allocation is exact and ordered; replays change nothing; items sum to gross.

use konto_bill::{
    Bill, BillRequest, Charge, ChargeAmount, InvoiceNumber, PaymentReceived, Section, VatTreatment,
    seal,
};
use konto_core::{
    AccountId, ChargeId, ContractRef, CreditorId, Decimal, Digest, PaymentId, Period, ReviewId,
    ReviewKey, SectionKey, day,
};
use konto_ledger::{Books, Payee, Purpose, SetOff, Target, allocate, bill_items};
use proptest::prelude::*;
use time::Date;

fn household() -> serde_json::Value {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../konto-bill/tests/fixtures/household.json"
    ))
    .unwrap();
    fixture["request"].clone()
}

fn date(offset: i32) -> Date {
    Date::from_julian_day(day::parse("2027-01-01").unwrap().to_julian_day() + offset).unwrap()
}

prop_compose! {
    fn targets()(raw in prop::collection::vec((1i64..50_000, 0i32..90), 1..12)) -> Vec<Target> {
        raw.into_iter().enumerate().map(|(i, (open, due))| Target {
            key: format!("t{i:02}"), bill: Some(format!("R-{}", i % 3)), contract: None, due: date(due), open: Decimal::new(open, 2),
        }).collect()
    }
}

fn bill(lines: &[(usize, i64, bool)], sequence: u64) -> Bill {
    let p = Period::new(
        day::parse("2027-01-01").unwrap(),
        day::parse("2027-02-01").unwrap(),
    )
    .unwrap();
    let keys = ["strom", "glasfaser", "wasser"];
    let charges: Vec<Charge> = lines
        .iter()
        .enumerate()
        .map(|(i, (k, net, reduced))| Charge {
            id: ChargeId::new(format!("c{i}")).unwrap(),
            account: AccountId::new("VK-1").unwrap(),
            creditor: CreditorId::new("sw").unwrap(),
            contract: ContractRef::new(format!("vertrag/{}", keys[*k])).unwrap(),
            currency: "EUR".into(),
            section: SectionKey::new(keys[*k]).unwrap(),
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
    let sections = keys
        .iter()
        .enumerate()
        .filter(|(i, _)| lines.iter().any(|l| l.0 == *i))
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
    let request = BillRequest {
        account: AccountId::new("VK-1").unwrap(),
        creditor: CreditorId::new("sw").unwrap(),
        currency: "EUR".into(),
        period: p,
        charges_end: None,
        issue_date: p.end(),
        due_date: date(45),
        seller: serde_json::from_value(household()["seller"].clone()).unwrap(),
        buyer: serde_json::from_value(household()["buyer"].clone()).unwrap(),
        sections,
        charges,
        payments: vec![],
        preceding: vec![],
        self_billing: None,
    };
    let previous = InvoiceNumber {
        series: "R".into(),
        sequence: sequence - 1,
    };
    let previous = (sequence > 1).then_some(&previous);
    seal(
        &request,
        InvoiceNumber {
            series: "R".into(),
            sequence,
        },
        previous,
    )
    .unwrap()
}

fn lines() -> impl Strategy<Value = Vec<(usize, i64, bool)>> {
    prop::collection::vec((0usize..3, -5_000i64..60_000, prop::bool::ANY), 1..10)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn allocation_is_exact_and_in_statutory_order(ts in targets(), cents in 1i64..400_000, today in 0i32..90, named in prop::option::of(0usize..3)) {
        let purpose = named.map_or(Purpose::None, |i| Purpose::Bill(format!("R-{i}")));
        let amount = Decimal::new(cents, 2);
        let a = allocate(amount, &purpose, &ts, date(today)).unwrap();
        let applied: Decimal = a.applied.iter().map(|(_, x)| *x).sum();
        prop_assert_eq!(applied + a.rest, amount);
        for (key, x) in &a.applied {
            let t = ts.iter().find(|t| &t.key == key).unwrap();
            prop_assert!(*x > Decimal::ZERO && *x <= t.open);
        }
        let got = |t: &Target| a.applied.iter().filter(|(k, _)| k == &t.key).map(|(_, x)| *x).sum::<Decimal>();
        if !a.rest.is_zero() {
            prop_assert!(ts.iter().all(|t| got(t) == t.open), "a rest only when everything is settled");
        }
        // within the unnamed group: an item with a later rank gets money only if every earlier-ranked one is full
        let rank = |t: &Target| (t.due > date(today), t.due);
        for t in ts.iter().filter(|t| !matches!(&purpose, Purpose::Bill(b) if t.bill.as_deref() == Some(b.as_str()))) {
            if got(t) > Decimal::ZERO {
                for earlier in ts.iter().filter(|e| rank(e) < rank(t) && !matches!(&purpose, Purpose::Bill(b) if e.bill.as_deref() == Some(b.as_str()))) {
                    prop_assert_eq!(got(earlier), earlier.open);
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn items_sum_to_gross_and_replays_change_nothing(lines in lines()) {
        let bill = bill(&lines, 1);
        let items = bill_items(&bill).unwrap();
        prop_assert_eq!(items.iter().map(|i| i.gross).sum::<Decimal>(), bill.computed.gross_total);
        prop_assert_eq!(items.iter().map(|i| i.vat).sum::<Decimal>(), bill.computed.vat_total);

        let mut books = Books::new(&CreditorId::new("sw").unwrap(), 2027..=2027).unwrap();
        books.post_bill(&bill).unwrap();
        let pay = PaymentReceived { id: PaymentId::new("p").unwrap(), account: AccountId::new("VK-1").unwrap(), creditor: CreditorId::new("sw").unwrap(), date: date(40), description: "x".into(), amount: Decimal::new(1_000, 2), tax: None, contract: None };
        books.receive(&pay).unwrap();
        let before = (books.items(&AccountId::new("VK-1").unwrap()).unwrap(), books.statement(&AccountId::new("VK-1").unwrap()).unwrap());
        prop_assert!(books.post_bill(&bill).unwrap().unwrap().replayed);
        prop_assert!(books.receive(&pay).unwrap().replayed);
        let after = (books.items(&AccountId::new("VK-1").unwrap()).unwrap(), books.statement(&AccountId::new("VK-1").unwrap()).unwrap());
        prop_assert_eq!(before, after);
        books.audit().unwrap();
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn a_payout_settles_the_account_and_never_pays_twice(lines in lines(), paid in 0i64..200_000) {
        let account = AccountId::new("VK-1").unwrap();
        let bill = bill(&lines, 1);
        let mut books = Books::new(&CreditorId::new("sw").unwrap(), 2027..=2027).unwrap();
        // Every credit may settle every debit, so the account nets to one figure.
        for k in ["strom", "glasfaser", "wasser"] {
            books.set_off(&ContractRef::new(format!("vertrag/{k}")).unwrap(), SetOff::Any);
        }
        books.post_bill(&bill).unwrap();
        if paid > 0 {
            let pay = PaymentReceived { id: PaymentId::new("p").unwrap(), account: account.clone(), creditor: CreditorId::new("sw").unwrap(), date: date(40), description: "x".into(), amount: Decimal::new(paid, 2), tax: None, contract: None };
            books.receive(&pay).unwrap();
        }
        let key = ReviewKey::from_bytes([7; 32]);
        let payees = [Payee { account: account.clone(), revision: Digest::of(b"DE02120300000000202051") }];
        let open = books.statement(&account).unwrap().closing;
        let Some(net) = books.payable(&account).unwrap() else {
            prop_assert!(open > Decimal::new(-1, 2));
            return Ok(());
        };
        prop_assert_eq!(net, -open);
        let run = ReviewId::new("PO1").unwrap();
        let (review, planned) = books.review_payouts(&key, run, "clerk:a", date(50), &payees).unwrap();
        let paid_out = books.confirm_payouts(&key, &review, "clerk:a", date(50), &payees, false).unwrap();
        prop_assert_eq!(&planned, &paid_out);
        prop_assert_eq!(paid_out[0].amount, net);
        prop_assert!(books.items(&account).unwrap().is_empty(), "every item cleared");
        prop_assert_eq!(books.statement(&account).unwrap().closing, Decimal::ZERO);
        prop_assert!(books.payable(&account).unwrap().is_none());
        prop_assert!(books.confirm_payouts(&key, &review, "clerk:a", date(50), &payees, true).is_err());
        prop_assert!(books.review_payouts(&key, ReviewId::new("PO2").unwrap(), "clerk:a", date(51), &payees).is_err());
        books.return_payout(&paid_out[0].id, &account, net, date(55)).unwrap();
        prop_assert!(books.return_payout(&paid_out[0].id, &account, net, date(55)).unwrap().replayed);
        prop_assert_eq!(books.payable(&account).unwrap(), Some(net));
        books.audit().unwrap();
    }
}

#[cfg_attr(
    debug_assertions,
    ignore = "a time budget holds for optimised code: just perf"
)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures its own duration"
)]
fn a_thousand_charges_and_a_hundred_payments_are_fast() {
    let lines: Vec<_> = (0..1_000)
        .map(|i| (i % 3, 1_000 + i64::try_from(i).unwrap(), i % 2 == 0))
        .collect();
    let bill = bill(&lines, 1);
    let account = AccountId::new("VK-1").unwrap();
    let key = ReviewKey::from_bytes([1; 32]);
    let start = std::time::Instant::now();
    let mut books = Books::new(&CreditorId::new("sw").unwrap(), 2027..=2027).unwrap();
    books.post_bill(&bill).unwrap();
    for i in 0..100 {
        let id = PaymentId::new(format!("p{i}")).unwrap();
        books
            .receive(&PaymentReceived {
                id: id.clone(),
                account: account.clone(),
                creditor: CreditorId::new("sw").unwrap(),
                date: date(40),
                description: "x".into(),
                amount: Decimal::new(500, 2),
                tax: None,
                contract: None,
            })
            .unwrap();
        let (review, _) = books
            .review_allocation(
                &key,
                ReviewId::new(format!("r{i}")).unwrap(),
                "c",
                &account,
                &id,
                &Purpose::None,
                date(40),
            )
            .unwrap();
        books
            .confirm_allocation(
                &key,
                &review,
                "c",
                &account,
                &id,
                &Purpose::None,
                date(40),
                false,
            )
            .unwrap();
    }
    let elapsed = start.elapsed();
    assert!(elapsed.as_millis() < 200, "{elapsed:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn parts_per_charge_are_exact_and_a_return_names_what_its_payment_took(
        lines in lines(), first in 1i64..80_000, second in 1i64..80_000,
    ) {
        let account = AccountId::new("VK-1").unwrap();
        let bill = bill(&lines, 1);
        for item in bill_items(&bill).unwrap() {
            prop_assert_eq!(item.charges.iter().map(|(_, v)| *v).sum::<Decimal>(), item.gross.abs());
            prop_assert!(item.charges.iter().all(|(_, v)| *v > Decimal::ZERO));
        }
        let mut books = Books::new(&CreditorId::new("sw").unwrap(), 2027..=2027).unwrap();
        books.post_bill(&bill).unwrap();
        let key = ReviewKey::from_bytes([7; 32]);
        let pay = |books: &mut Books, id: &str, cents: i64, day: i32| {
            let id = PaymentId::new(id).unwrap();
            let p = PaymentReceived { id: id.clone(), account: account.clone(), creditor: CreditorId::new("sw").unwrap(), date: date(day), description: "x".into(), amount: Decimal::new(cents, 2), tax: None, contract: None };
            books.receive(&p).unwrap();
            let review = ReviewId::new(format!("a-{id}")).unwrap();
            if let Ok((r, _)) = books.review_allocation(&key, review, "clerk:a", &account, &id, &Purpose::None, date(day)) {
                books.confirm_allocation(&key, &r, "clerk:a", &account, &id, &Purpose::None, date(day), false).unwrap();
            }
            id
        };
        let settled = |books: &Books, id: &PaymentId| {
            let p = books.payment(id).unwrap().unwrap();
            p.amount - p.open
        };
        let a = pay(&mut books, "a", first, 40);
        let taken = books.payment_shares(&a);
        prop_assert_eq!(taken.iter().map(|s| s.amount).sum::<Decimal>(), settled(&books, &a));
        books.return_payment(&a, ("FRAD", None), date(45)).unwrap();
        prop_assert_eq!(books.returned_shares(&a), taken);
        prop_assert!(books.payment_shares(&a).is_empty());
        let b = pay(&mut books, "b", second, 50);
        prop_assert_eq!(books.payment_shares(&b).iter().map(|s| s.amount).sum::<Decimal>(), settled(&books, &b));
        books.audit().unwrap();
    }
}
