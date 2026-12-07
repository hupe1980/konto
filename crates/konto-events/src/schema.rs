//! The JSON Schema of each own type's data, as published at its `dataschema`.

use schemars::{JsonSchema, Schema, generate::SchemaSettings};

use crate::payload::{
    Booked, Bound, Confirmed, Decided, Delivered, Executed, Lifted, MandateChanged, Returned,
    Revoked,
};
use crate::{EventType, find};

fn of<T: JsonSchema>(kind: &EventType) -> Schema {
    let mut schema = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>();
    schema.insert("$id".into(), kind.dataschema.into());
    schema.insert("title".into(), kind.name.into());
    schema.insert("description".into(), kind.summary.into());
    schema
}

/// The schema of the data of the own type named `name`.
#[must_use]
pub fn schema(name: &str) -> Option<Schema> {
    let kind = find(name)?;
    Some(match name {
        "de.konto.payment.booked" => of::<Booked>(kind),
        "de.konto.bill.delivered" => of::<Delivered>(kind),
        "de.konto.suspension.decided" => of::<Decided>(kind),
        "de.konto.suspension.lifted" => of::<Lifted>(kind),
        "de.konto.site.bound" => of::<Bound>(kind),
        "de.konto.site.revoked" => of::<Revoked>(kind),
        "de.konto.mandate.changed" => of::<MandateChanged>(kind),
        "de.konto.payout.confirmed" => of::<Confirmed>(kind),
        "de.konto.payout.executed" => of::<Executed>(kind),
        "de.konto.payout.returned" => of::<Returned>(kind),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ALL;

    #[test]
    fn every_type_has_a_closed_schema_with_its_id() {
        for kind in ALL {
            let schema = schema(kind.name).unwrap();
            let value = serde_json::to_value(&schema).unwrap();
            assert_eq!(value["$id"], kind.dataschema);
            assert_eq!(value["additionalProperties"], false, "{}", kind.name);
            let properties = value["properties"].as_object().unwrap();
            for forbidden in ["name", "address", "iban", "amount", "total"] {
                assert!(
                    !properties.contains_key(forbidden),
                    "{} names {forbidden}",
                    kind.name
                );
            }
        }
    }
}
