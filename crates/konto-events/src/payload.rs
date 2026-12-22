//! The typed data of each own type: ids, states and dates, nothing that names a person or
//! an amount. Readers are tolerant (unknown fields are ignored); the published schemas are
//! closed, so an additive change can be proven compatible.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::EventType;

/// The typed data of one event type.
pub trait Event: Serialize + DeserializeOwned {
    /// The type this payload is the data of.
    const TYPE: &'static EventType;
    /// The aggregate the event is about: its `subject`.
    fn subject(&self) -> &str;
    /// The key events are ordered by: the account, or the run for a payout run.
    fn partitionkey(&self) -> &str;
}

/// A calendar date on the wire: `YYYY-MM-DD`.
mod day {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;
    use time::macros::format_description;

    const FORMAT: &[time::format_description::BorrowedFormatItem<'static>] =
        format_description!("[year]-[month]-[day]");

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `with` passes a reference"
    )]
    pub(super) fn serialize<S: Serializer>(d: &Date, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&d.format(FORMAT).map_err(serde::ser::Error::custom)?)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Date, D::Error> {
        let s = String::deserialize(d)?;
        Date::parse(&s, FORMAT).map_err(serde::de::Error::custom)
    }
}

/// How a date appears in a schema.
#[cfg(feature = "schema")]
struct Day;

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Day {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Date".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "format": "date", "examples": ["2027-02-03"] })
    }
}

macro_rules! payload {
    (
        $(#[$doc:meta])* $name:ident: $ty:path, subject = $subject:ident, partition = $partition:ident {
            $( $(#[$fdoc:meta])* $field:ident: $fty:ty ),* $(,)?
        }
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
        pub struct $name {
            $( $(#[$fdoc])* pub $field: $fty, )*
        }

        impl Event for $name {
            const TYPE: &'static EventType = &$ty;
            fn subject(&self) -> &str {
                &self.$subject
            }
            fn partitionkey(&self) -> &str {
                &self.$partition
            }
        }
    };
}

/// How a bill reached its holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// By e-mail.
    Email,
    /// By post.
    Post,
    /// Over PEPPOL.
    Peppol,
}

/// A person's decision on a proposed suspension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// The suspension goes to the engine.
    Approved,
    /// It does not.
    Declined,
}

/// Why a suspension was lifted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Lift {
    /// The due claims were paid.
    Paid,
    /// A suspended site left the account.
    Revoked,
}

/// Which way the money of a site goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum Purpose {
    /// The creditor supplies the holder.
    Supply,
    /// The holder supplies the creditor and is credited.
    FeedIn,
}

/// A mandate's state after the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum MandateState {
    /// Granted and in use.
    Active,
    /// Ended.
    Ended,
}

payload! {
    /// `de.konto.payment.booked`
    Booked: crate::payment::BOOKED, subject = payment, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The payment's id.
        payment: String,
        /// Its value date.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        value_date: Date,
        /// The contract it was made for, when it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contract: Option<String>,
    }
}

payload! {
    /// `de.konto.payment.released`
    PaymentReleased: crate::payment::RELEASED, subject = payment, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The payment's id.
        payment: String,
        /// The contract it was made for.
        contract: String,
        /// The day it was released.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.payment.returned`
    PaymentReturned: crate::payment::RETURNED, subject = payment, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The payment's id.
        payment: String,
        /// The contract it was made for, when it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contract: Option<String>,
        /// The bank's ISO 20022 reason code, such as `FRAD`; `NARR` when a clerk took it back.
        reason: String,
        /// The day it was taken back.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.bill.delivered`
    Delivered: crate::bill::DELIVERED, subject = bill, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The bill's number.
        bill: String,
        /// How it went.
        channel: Channel,
        /// When.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.suspension.decided`
    Decided: crate::suspension::DECIDED, subject = suspension, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The suspension's id.
        suspension: String,
        /// The engine whose contract it concerns.
        engine: String,
        /// The engine's contract.
        contract: String,
        /// The decision.
        decision: Decision,
        /// The day it was decided.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.suspension.lifted`
    Lifted: crate::suspension::LIFTED, subject = suspension, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The suspension's id.
        suspension: String,
        /// The engine whose contract it concerns.
        engine: String,
        /// Why.
        reason: Lift,
        /// The engine's ids of the sites this lift resumes (their `component`).
        sites: Vec<String>,
        /// When.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.site.bound`
    Bound: crate::site::BOUND, subject = site, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The binding's id.
        site: String,
        /// The engine.
        engine: String,
        /// The engine's contract.
        contract: String,
        /// The engine's id of the site in the contract.
        component: String,
        /// Which way the money goes.
        purpose: Purpose,
    }
}

payload! {
    /// `de.konto.site.revoked`
    Revoked: crate::site::REVOKED, subject = site, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The binding's id.
        site: String,
        /// The engine.
        engine: String,
    }
}

payload! {
    /// `de.konto.mandate.changed`
    MandateChanged: crate::mandate::CHANGED, subject = mandate, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The mandate reference.
        mandate: String,
        /// Its state now.
        state: MandateState,
    }
}

payload! {
    /// `de.konto.payout.confirmed`
    Confirmed: crate::payout::CONFIRMED, subject = run, partition = run {
        /// The creditor.
        creditor: String,
        /// The run's id.
        run: String,
        /// How many transfers it holds.
        count: u32,
        /// The requested execution date.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        execution: Date,
    }
}

payload! {
    /// `de.konto.payout.executed`
    Executed: crate::payout::EXECUTED, subject = payout, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The payout's id (its end-to-end reference).
        payout: String,
        /// Its run.
        run: String,
        /// The bank's booking day.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.payout.returned`
    Returned: crate::payout::RETURNED, subject = payout, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The payout's id (its end-to-end reference).
        payout: String,
        /// Its run.
        run: String,
        /// The day the bank returned it.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

payload! {
    /// `de.konto.debit.confirmed`
    DebitConfirmed: crate::debit::CONFIRMED, subject = run, partition = run {
        /// The creditor.
        creditor: String,
        /// The run's id.
        run: String,
        /// How many direct debits it holds.
        count: u32,
        /// The collection day.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        collection: Date,
    }
}

payload! {
    /// `de.konto.debit.returned`
    DebitReturned: crate::debit::RETURNED, subject = debit, partition = account {
        /// The creditor.
        creditor: String,
        /// The contract account.
        account: String,
        /// The direct debit's id (its end-to-end reference).
        debit: String,
        /// The bank's reason code (ISO 20022 external code, e.g. `AM04`).
        reason: String,
        /// The day the bank returned it.
        #[serde(with = "day")]
        #[cfg_attr(feature = "schema", schemars(with = "Day"))]
        on: Date,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn a_payload_round_trips_and_names_its_type() {
        let booked = Booked {
            creditor: "stadtwerke".into(),
            account: "VK-1".into(),
            payment: "p-1".into(),
            value_date: date!(2027 - 02 - 03),
            contract: None,
        };
        let json = serde_json::to_value(&booked).unwrap();
        assert_eq!(json["value_date"], "2027-02-03");
        assert_eq!(serde_json::from_value::<Booked>(json).unwrap(), booked);
        assert_eq!(Booked::TYPE.name, "de.konto.payment.booked");
        assert_eq!((booked.subject(), booked.partitionkey()), ("p-1", "VK-1"));
    }

    #[test]
    fn a_reader_ignores_a_field_it_does_not_know() {
        let read: Revoked = serde_json::from_value(serde_json::json!({
            "creditor": "c", "account": "a", "site": "s", "engine": "mako", "later": true
        }))
        .unwrap();
        assert_eq!(read.site, "s");
    }
}
