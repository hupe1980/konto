//! `payment-outcome@1`: what happened to money an engine billed or credited, told to that
//! engine only. One movement across two engines is two documents, each naming only its
//! engine's contract and charges. The documents carry references and amounts, never a name,
//! an IBAN or a clerk's words.

use konto_core::{ContractRef, day};
use konto_events::{EventType, PERSONAL};
use konto_ledger::Share;
use rust_decimal::Decimal;
use serde::Serialize;
use time::Date;

use konto_service::outbox::Outgoing;

use crate::emit::{Fact, engine};
use crate::problem::Problem;
use crate::state::AppState;

/// The profile name.
pub const PAYMENT_OUTCOME: &str = "payment-outcome@1";

/// An outcome for one engine: the `payment-outcome@1` document.
pub const PAYMENT_OUTCOME_EVENT: EventType = EventType {
    name: "de.konto.payment.outcome",
    dataschema: "urn:open-utility-stack:payment-outcome:1",
    classification: PERSONAL,
    summary: "What happened to a payment, a payout or a set-off, for the engine whose contract or charges it names.",
};

/// The movement's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Money from the customer is on the account.
    Booked,
    /// A payment made for one contract may now settle the whole account.
    Released,
    /// Money went to the customer.
    PaidOut,
    /// A credit and a debit were netted.
    SetOff,
    /// A booked payment or a payout was taken back.
    Returned,
}

impl State {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Booked => "booked",
            Self::Released => "released",
            Self::PaidOut => "paid_out",
            Self::SetOff => "set_off",
            Self::Returned => "returned",
        }
    }
}

/// Which way the money moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// From the customer.
    In,
    /// To the customer.
    Out,
}

/// One movement, before it is split per engine.
#[derive(Debug, Clone)]
pub struct Movement<'a> {
    /// The contract account.
    pub account: &'a str,
    /// The payment, payout or run entry.
    pub payment: &'a str,
    /// What happened.
    pub state: State,
    /// Which way; `None` for a set-off.
    pub direction: Option<Direction>,
    /// The value date, the bank's day or the day of the act.
    pub on: Date,
    /// The whole movement, or what a set-off netted.
    pub amount: Decimal,
    /// The contract the payment was made for.
    pub contract: Option<&'a ContractRef>,
    /// The RF reference that tied it to `contract`.
    pub rf_reference: Option<&'a str>,
    /// The ISO 20022 reason of a return.
    pub reason: Option<&'a str>,
    /// What it settled, or owes again, per charge.
    pub shares: &'a [Share],
}

#[derive(Serialize)]
struct Money {
    currency: &'static str,
    value: String,
    scale: u32,
}

fn money(amount: Decimal) -> Money {
    let mut value = amount;
    value.rescale(2);
    Money {
        currency: "EUR",
        value: value.to_string(),
        scale: 2,
    }
}

#[derive(Serialize)]
struct Settled {
    charge: String,
    contract: String,
    amount: Money,
}

/// The `payment-outcome@1` document for one engine.
#[derive(Serialize)]
struct Document {
    profile: &'static str,
    client_reference: String,
    account: String,
    payment: String,
    state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<Direction>,
    #[serde(with = "day")]
    on: Date,
    amount: Money,
    #[serde(skip_serializing_if = "Option::is_none")]
    contract: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rf_reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    settled: Vec<Settled>,
}

fn owner(contract: &ContractRef) -> Option<&str> {
    super::contract_owner(contract.as_str())
}

impl Movement<'_> {
    /// The engines it concerns: the contract's, then those whose charges it names.
    fn engines(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let named = self.contract.and_then(owner).into_iter();
        for e in named.chain(self.shares.iter().filter_map(|s| owner(&s.contract))) {
            if !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }

    /// The document for `engine`: its contract and its charges only.
    fn document(&self, engine: &str) -> Document {
        let contract = self.contract.filter(|c| owner(c) == Some(engine));
        let settled = self
            .shares
            .iter()
            .filter(|s| owner(&s.contract) == Some(engine))
            .map(|s| Settled {
                charge: super::own_reference(engine, s.charge.as_str()).to_owned(),
                contract: s.contract.to_string(),
                amount: money(s.amount),
            })
            .collect();
        Document {
            profile: PAYMENT_OUTCOME,
            client_reference: format!("{}:{}:{engine}", self.payment, self.state.as_str()),
            account: self.account.to_owned(),
            payment: self.payment.to_owned(),
            state: self.state,
            direction: self.direction,
            on: self.on,
            amount: money(self.amount),
            contract: contract.map(ToString::to_string),
            rf_reference: contract.and(self.rf_reference).map(str::to_owned),
            reason: self.reason.map(str::to_owned),
            settled,
        }
    }

    /// The documents, one per engine that has something in it: its contract or a charge. A
    /// payout or a set-off always names charges.
    ///
    /// # Errors
    ///
    /// A refusal when a document cannot be written as an event.
    pub(crate) fn emit(&self, state: &AppState, fact: &Fact<'_>) -> Result<Vec<Outgoing>, Problem> {
        let needs_charges = matches!(self.state, State::PaidOut | State::SetOff);
        self.engines()
            .into_iter()
            .map(|e| (e, self.document(e)))
            .filter(|(_, d)| !(needs_charges && d.settled.is_empty()))
            .filter(|(_, d)| d.contract.is_some() || !d.settled.is_empty())
            .map(|(e, d)| {
                fact.role(
                    state,
                    &PAYMENT_OUTCOME_EVENT,
                    &d,
                    (self.payment, Some(self.account)),
                    vec![engine(e)],
                )
            })
            .collect()
    }
}

/// The `set_off` outcomes of a run's `(account, id)` entries under `kind` (`payout`, `debit`).
///
/// # Errors
///
/// A refusal when a document cannot be written as an event.
pub(crate) fn set_offs<'a>(
    state: &AppState,
    fact: &Fact<'_>,
    books: &konto_ledger::Books,
    (kind, runs): (&str, impl IntoIterator<Item = (&'a str, &'a str)>),
    on: Date,
) -> Result<Vec<Outgoing>, Problem> {
    let runs: Vec<(&str, &str)> = runs.into_iter().collect();
    let keys: Vec<String> = runs.iter().map(|(_, id)| format!("{kind}/{id}")).collect();
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for ((account, id), (amount, shares)) in runs.into_iter().zip(books.set_offs_of(&keys)) {
        if amount.is_zero() {
            continue;
        }
        out.extend(
            Movement {
                account,
                payment: id,
                state: State::SetOff,
                direction: None,
                on,
                amount,
                contract: None,
                rf_reference: None,
                reason: None,
                shares: &shares,
            }
            .emit(state, fact)?,
        );
    }
    Ok(out)
}

/// The engines' documents as JSON.
#[cfg(test)]
fn documents(m: &Movement<'_>) -> Vec<serde_json::Value> {
    m.engines()
        .into_iter()
        .map(|e| serde_json::to_value(m.document(e)).unwrap_or_default())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use konto_core::ChargeId;

    fn share(charge: &str, contract: &str, cents: i64) -> Share {
        Share {
            charge: ChargeId::new(charge).unwrap(),
            contract: ContractRef::new(contract).unwrap(),
            amount: Decimal::new(cents, 2),
        }
    }

    #[test]
    fn a_set_off_tells_each_engine_its_own_charges_only() {
        let shares = [
            share("mako:feed-2027-01", "mako:feed-in/A-7", 3000),
            share("telco:tv-2027-01", "telco:contract/C-1", 3000),
        ];
        let m = Movement {
            account: "VK-1",
            payment: "p-1-0001",
            state: State::SetOff,
            direction: None,
            on: day::parse("2027-03-01").unwrap(),
            amount: Decimal::new(3000, 2),
            contract: None,
            rf_reference: None,
            reason: None,
            shares: &shares,
        };
        let docs = documents(&m);
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0]["client_reference"], "p-1-0001:set_off:mako");
        assert_eq!(docs[0]["settled"][0]["charge"], "feed-2027-01");
        assert_eq!(docs[0]["settled"].as_array().unwrap().len(), 1);
        assert_eq!(docs[1]["settled"][0]["contract"], "telco:contract/C-1");
        assert!(docs[0].get("direction").is_none());
        assert_eq!(docs[0]["amount"]["value"], "30.00");
    }

    #[test]
    fn a_top_up_names_its_contract_and_reference_only_to_its_engine() {
        let contract = ContractRef::new("telco:prepaid/B-1").unwrap();
        let m = Movement {
            account: "VK-1",
            payment: "bank-1",
            state: State::Booked,
            direction: Some(Direction::In),
            on: day::parse("2027-02-03").unwrap(),
            amount: Decimal::new(2500, 2),
            contract: Some(&contract),
            rf_reference: Some("RF18539007547034"),
            reason: None,
            shares: &[],
        };
        let docs = documents(&m);
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0]["contract"], "telco:prepaid/B-1");
        assert_eq!(docs[0]["rf_reference"], "RF18539007547034");
        assert_eq!(docs[0]["direction"], "in");
        assert!(docs[0].get("settled").is_none());
    }
}
