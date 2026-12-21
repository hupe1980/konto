//! Shared fixture loading for the integration tests.

#![allow(dead_code, reason = "each test binary uses a different part")]

use konto_bill::{BillRequest, InvoiceNumber};
use serde_json::Value;

pub const HOUSEHOLD: &str = include_str!("../fixtures/household.json");

pub fn fixture() -> Value {
    serde_json::from_str(HOUSEHOLD).unwrap()
}

pub fn household() -> BillRequest {
    serde_json::from_value(fixture()["request"].clone()).unwrap()
}

pub fn number() -> InvoiceNumber {
    serde_json::from_value(fixture()["number"].clone()).unwrap()
}

pub fn previous() -> InvoiceNumber {
    serde_json::from_value(fixture()["previous"].clone()).unwrap()
}

use konto_bill::{Charge, ChargeAmount, PaymentReceived, Section, VatTreatment};
use konto_core::{
    AccountId, ChargeId, ContractRef, CreditorId, Digest, PaymentId, Period, SectionKey, day,
};
use rust_decimal::Decimal;

pub fn period(start: &str, end: &str) -> Period {
    Period::new(day::parse(start).unwrap(), day::parse(end).unwrap()).unwrap()
}

pub fn section(key: &str, ordinal: u32, title: &str) -> Section {
    Section {
        key: SectionKey::new(key).unwrap(),
        producer: "test".into(),
        ordinal,
        title: title.into(),
        blocks: vec![],
        facts: vec![],
        legal_basis: vec![],
    }
}

pub fn charge(
    id: &str,
    section: &str,
    product: &str,
    period: Period,
    amount: ChargeAmount,
    rate: Decimal,
) -> Charge {
    Charge {
        id: ChargeId::new(id).unwrap(),
        account: AccountId::new("VK-1").unwrap(),
        creditor: CreditorId::new("sw").unwrap(),
        contract: ContractRef::new(format!("vertrag/{section}")).unwrap(),
        currency: "EUR".into(),
        section: SectionKey::new(section).unwrap(),
        period,
        product: product.into(),
        description: format!("{product} {id}"),
        amount,
        vat: VatTreatment::Standard { rate },
        source: "test".into(),
        evidence: Digest::of(id.as_bytes()),
        corrects: None,
        position: None,
        reversal: false,
        tax_included: false,
    }
}

pub fn metered(quantity: Decimal, unit_price: Decimal) -> ChargeAmount {
    ChargeAmount::Metered {
        quantity,
        unit: "KWH".into(),
        unit_price,
    }
}

pub fn fixed(amount: Decimal) -> ChargeAmount {
    ChargeAmount::Fixed { amount }
}

pub fn payment(id: &str, amount: Decimal) -> PaymentReceived {
    PaymentReceived {
        id: PaymentId::new(id).unwrap(),
        account: AccountId::new("VK-1").unwrap(),
        creditor: CreditorId::new("sw").unwrap(),
        date: day::parse("2027-01-02").unwrap(),
        description: "Abschlag".into(),
        amount,
        tax: None,
        contract: None,
    }
}

pub fn request(
    period: Period,
    sections: Vec<Section>,
    charges: Vec<Charge>,
    payments: Vec<PaymentReceived>,
) -> BillRequest {
    BillRequest {
        account: AccountId::new("VK-1").unwrap(),
        creditor: CreditorId::new("sw").unwrap(),
        currency: "EUR".into(),
        period,
        charges_end: None,
        issue_date: period.end(),
        due_date: period.end(),
        seller: seller(),
        buyer: buyer(),
        sections,
        charges,
        payments,
        preceding: vec![],
        self_billing: None,
    }
}

pub fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

pub fn seller() -> konto_bill::Seller {
    serde_json::from_value(fixture()["request"]["seller"].clone()).unwrap()
}

pub fn buyer() -> konto_bill::Buyer {
    serde_json::from_value(fixture()["request"]["buyer"].clone()).unwrap()
}
