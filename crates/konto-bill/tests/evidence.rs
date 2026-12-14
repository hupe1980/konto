//! A line explained down to the interval: what holds, and every way it may not.

mod common;

use common::*;
use konto_bill::{
    Bill, Charge, CorrectionKind, Evidence, Explanation, InvoiceNumber, MAX_INTERVALS,
    PrecedingInvoice, Previous, explain, explain_line, seal,
};
use konto_core::{ChargeId, Period, RefusalKind, jcs, local};
use proptest::prelude::*;
use rust_decimal::Decimal;
use serde_json::{Value, json};

fn intervals(period: Period, minutes: i64) -> usize {
    let seconds = local::day_start(period.end()) - local::day_start(period.start());
    usize::try_from(seconds / 60 / minutes).unwrap()
}

/// A document for `values` in watt hours, and the charge rated from it.
fn rated(id: &str, period: Period, values: &[i64]) -> (Charge, Value) {
    let texts: Vec<String> = values
        .iter()
        .map(|v| Decimal::new(*v, 3).to_string())
        .collect();
    let document = json!({
        "profile": "example.rating-evidence@1",
        "trace": {
            "from": local::utc_text(local::day_start(period.start())),
            "step_minutes": 15, "unit": "KWH", "values": texts,
            "factors": [{ "label": "Ihr Verbrauch", "unit": "KWH", "values": texts }],
            "rule": "Ihr Anteil an der Erzeugung, höchstens Ihr Verbrauch.",
        },
        "contract": "what else the producer keeps",
    });
    let total: i64 = values.iter().sum();
    let charge = charge(
        id,
        "strom",
        "arbeit",
        period,
        metered(Decimal::new(total, 3), d("0.28")),
        Decimal::from(19),
    );
    (bound(charge, &document), document)
}

/// The charge, carrying the document's digest.
fn bound(mut charge: Charge, document: &Value) -> Charge {
    charge.evidence = jcs::digest(document).unwrap();
    charge
}

fn october() -> (Charge, Value) {
    let p = period("2026-10-01", "2026-11-01");
    let values: Vec<i64> = (0..intervals(p, 15))
        .map(|i| i64::try_from(i % 97).unwrap())
        .collect();
    rated("c1", p, &values)
}

#[test]
fn a_month_with_the_long_day_is_followed_to_the_quarter_hour() {
    let (charge, document) = october();
    let e = explain(&charge, &document, None).unwrap();
    assert_eq!((e.intervals, e.days.len()), (31 * 96 + 4, 31));
    assert_eq!(
        e.days.iter().map(|d| d.quantity).sum::<Decimal>(),
        e.quantity
    );
    let sunday = &e.days[24];
    assert_eq!(
        (sunday.label.as_str(), sunday.intervals.len()),
        ("So, 25.10.2026", 100)
    );
    assert_eq!(sunday.intervals[9].time, "02:15 (2A)");
    assert_eq!(sunday.intervals[13].time, "02:15 (2B)");
    assert_eq!(e.factors[0].label, "Ihr Verbrauch");
    assert_eq!(
        e.message,
        "142,095 kWh aus 2.980 Viertelstunden: Nachweis unverändert, Zeitraum lückenlos, Summe stimmt."
    );
}

#[test]
fn a_changed_day_has_the_quarter_hours_it_had() {
    for (start, end, quarters) in [
        ("2027-03-28", "2027-03-29", 92),
        ("2026-10-25", "2026-10-26", 100),
    ] {
        let p = period(start, end);
        let (charge, document) = rated("c1", p, &vec![1; quarters]);
        assert_eq!(
            explain(&charge, &document, None).unwrap().intervals,
            quarters
        );
        let (charge, document) = rated("c1", p, &[1; 96]);
        let refusal = explain(&charge, &document, None).unwrap_err();
        assert_eq!(refusal.kind, RefusalKind::EvidenceInvalid, "{start}");
        assert!(refusal.message.contains(&quarters.to_string()));
    }
}

#[test]
fn a_correction_lists_only_what_changed() {
    let (first, first_document) = october();
    let mut values: Vec<i64> = (0..2_980).map(|i| i % 97).collect();
    // Monday 12.10., 12:00 to 12:45: three quarter hours read too high.
    let at = 11 * 96 + 48;
    for v in &mut values[at..at + 3] {
        *v -= 1;
    }
    let (mut new, document) = rated("c2", first.period, &values);
    new.corrects = Some(first.id.clone());
    new.position = Some(1);
    new.amount = metered(d("-0.003"), d("0.28"));

    let e = explain(&new, &document, Some((&first, &first_document))).unwrap();
    assert_eq!((e.correction, e.changed, e.days.len()), (true, 3, 1));
    assert_eq!(e.days[0].label, "Mo, 12.10.2026");
    assert_eq!(e.days[0].quantity, d("-0.003"));
    let times: Vec<&str> = e.days[0]
        .intervals
        .iter()
        .map(|i| i.time.as_str())
        .collect();
    assert_eq!(times, ["12:00", "12:15", "12:30"]);
    let i = &e.days[0].intervals[0];
    assert_eq!(i.was.unwrap() - i.value, d("0.001"));
    assert_eq!(
        e.message,
        "−0,003 kWh Änderung in 3 Viertelstunden: Nachweise unverändert, Zeitraum lückenlos, Summe stimmt."
    );

    let kind = |r: Result<Explanation, konto_core::Refusal>| r.unwrap_err().kind;
    assert_eq!(
        kind(explain(&new, &document, None)),
        RefusalKind::EvidenceMissing
    );
    // Another charge's document is not the corrected one's.
    let mut other = first.clone();
    other.id = ChargeId::new("c9").unwrap();
    assert_eq!(
        kind(explain(&new, &document, Some((&other, &first_document)))),
        RefusalKind::EvidenceMissing
    );
    assert_eq!(
        kind(explain(&new, &document, Some((&first, &document)))),
        RefusalKind::EvidenceForeign
    );
}

/// October's Storno: the line's whole trace after it, every quarter hour at zero.
fn storno(first: &Charge) -> (Charge, Value) {
    let (mut storno, document) = rated("c2", first.period, &vec![0; 2_980]);
    storno.corrects = Some(first.id.clone());
    storno.position = Some(1);
    storno.reversal = true;
    storno.amount = metered(d("-142.095"), d("0.28"));
    (storno, document)
}

/// October rated again at 0,318 €/kWh instead of 0,28, with `values`, after its Storno.
fn rerated(first: &Charge, values: &[i64]) -> (Charge, Value) {
    let (mut new, document) = rated("c3", first.period, values);
    new.corrects = Some(first.id.clone());
    new.position = Some(2);
    let total: i64 = values.iter().sum();
    new.amount = metered(Decimal::new(total, 3), d("0.318"));
    (new, document)
}

#[test]
fn a_storno_brings_every_quarter_hour_to_zero() {
    let (first, first_document) = october();
    let (reversal, zeros) = storno(&first);
    let e = explain(&reversal, &zeros, Some((&first, &first_document))).unwrap();
    assert_eq!(
        (e.kind, e.quantity),
        (Some(CorrectionKind::Reversal), d("-142.095"))
    );
    assert_eq!(
        e.message,
        "−142,095 kWh: hebt die bisherige Berechnung auf; jedes Intervall steht auf null, Summe stimmt."
    );

    // A Storno whose trace is not at zero cancels what was never billed.
    let refusal = explain(&reversal, &first_document, Some((&first, &first_document))).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::EvidenceForeign);
    let mut values: Vec<i64> = vec![0; 2_980];
    values[0] = 1;
    let (_, other) = rated("c2", first.period, &values);
    let reversal = bound(reversal, &other);
    let refusal = explain(&reversal, &other, Some((&first, &first_document))).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::EvidenceInvalid);
    assert!(refusal.message.contains("ergeben"), "{}", refusal.message);
}

#[test]
fn a_new_price_after_the_storno_is_the_new_rating() {
    let (first, _) = october();
    let (reversal, zeros) = storno(&first);
    let values: Vec<i64> = (0..2_980).map(|i| i % 97).collect();
    let (new, document) = rerated(&first, &values);
    let e = explain(&new, &document, Some((&reversal, &zeros))).unwrap();
    assert_eq!(
        (e.kind, e.quantity),
        (Some(CorrectionKind::Rerating), d("142.095"))
    );
    let prices = e.prices.unwrap();
    assert_eq!((prices.before, prices.now), (d("0.28"), d("0.318")));
    assert_eq!(
        e.message,
        "142,095 kWh neu berechnet zu 0,318 statt bisher 0,28 €/kWh: Zeitraum lückenlos, Summe stimmt."
    );

    // Billing only the difference at the new price bills the rest twice.
    let mut half = new.clone();
    half.amount = metered(d("0.750"), d("0.318"));
    let refusal = explain(&half, &document, Some((&reversal, &zeros))).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::EvidenceInvalid);
    // A new rating is explained against the Storno, not against the line.
    let (_, first_document) = october();
    let refusal = explain(&new, &document, Some((&first, &first_document))).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::EvidenceMissing);
}

fn sealed(sequence: u64, charge: &Charge, corrects: Option<&Bill>) -> Bill {
    let mut r = request(
        period("2026-10-01", "2026-11-01"),
        vec![section("strom", 1, "Strom")],
        vec![charge.clone()],
        vec![],
    );
    r.preceding = corrects
        .iter()
        .map(|b| PrecedingInvoice {
            number: b.number().unwrap().clone(),
            issue_date: b.request.issue_date,
            charges: charge.corrects.iter().cloned().collect(),
        })
        .collect();
    let number = |sequence| InvoiceNumber {
        series: "R".into(),
        sequence,
    };
    let previous = (sequence > 1).then(|| number(sequence - 1));
    seal(&r, number(sequence), previous.as_ref()).unwrap()
}

#[test]
fn a_line_is_taken_from_the_sealed_bills_and_from_no_other() {
    let (first, first_document) = october();
    let (reversal, zeros) = storno(&first);
    let old = sealed(1, &first, None);
    let bill = sealed(2, &reversal, Some(&old));
    let evidence = Evidence {
        document: zeros.clone(),
        previous: Some(Previous {
            bill: old.clone(),
            document: first_document.clone(),
        }),
    };
    let e = explain_line(&bill, &reversal.id, &evidence).unwrap();
    assert_eq!(e.quantity, d("-142.095"));

    let refused = |bill: &Bill, id: &ChargeId, evidence: &Evidence| {
        explain_line(bill, id, evidence).unwrap_err().kind
    };
    assert_eq!(
        refused(&bill, &first.id, &evidence),
        RefusalKind::ForeignInput,
        "not on this bill"
    );
    // The bill does not say it corrects the other one.
    assert_eq!(
        refused(&sealed(2, &reversal, None), &reversal.id, &evidence),
        RefusalKind::EvidenceForeign
    );
    let mut altered = evidence.clone();
    altered.previous.as_mut().unwrap().bill.request.charges[0].description = "anders".into();
    assert_eq!(
        refused(&bill, &reversal.id, &altered),
        RefusalKind::EvidenceForeign
    );
    let mut alone = evidence;
    alone.previous = None;
    assert_eq!(
        refused(&bill, &reversal.id, &alone),
        RefusalKind::EvidenceMissing
    );

    // The new rating on a third bill follows the Storno on the second.
    let values: Vec<i64> = (0..2_980).map(|i| i % 97).collect();
    let (new, document) = rerated(&first, &values);
    let third = sealed(3, &new, Some(&old));
    let after_storno = Evidence {
        document,
        previous: Some(Previous {
            bill: bill.clone(),
            document: zeros,
        }),
    };
    assert_eq!(
        explain_line(&third, &new.id, &after_storno)
            .unwrap()
            .quantity,
        d("142.095")
    );
    // Against the line's own bill it would skip the Storno.
    let mut skipped = after_storno;
    skipped.previous = Some(Previous {
        bill: old,
        document: first_document,
    });
    assert_eq!(
        refused(&third, &new.id, &skipped),
        RefusalKind::EvidenceForeign
    );
}

#[test]
fn a_document_that_is_not_the_charges_is_refused_before_it_is_read() {
    let (charge, mut document) = october();
    document["trace"]["values"][0] = json!("x");
    let refusal = explain(&charge, &document, None).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::EvidenceForeign);
    assert!(refusal.message.contains(&charge.evidence.to_string()));
}

/// Each planted fault: what is changed, and the words the refusal must say. The digest is
/// made to fit, so that the check beyond it is what speaks.
#[test]
fn every_planted_fault_is_named() {
    type Plant = fn(&mut Value);
    let faults: [(&str, Plant, &str); 16] = [
        ("no trace", |t| *t = json!(null), "invalid type"),
        (
            "a misspelt member",
            |t| t["factor"] = json!([]),
            "unknown field",
        ),
        (
            "another start",
            |t| t["from"] = json!("2026-10-01T00:00:00Z"),
            "2026-09-30T22:00:00Z",
        ),
        (
            "another step",
            |t| t["step_minutes"] = json!(10),
            "15, 30 oder 60",
        ),
        ("an hour's step", |t| t["step_minutes"] = json!(60), "745"),
        ("another unit", |t| t["unit"] = json!("MTQ"), "MTQ"),
        (
            "the winter day's count",
            |t| {
                t["values"].as_array_mut().unwrap().truncate(2_976);
            },
            "2976",
        ),
        (
            "a factor too short",
            |t| {
                t["factors"][0]["values"].as_array_mut().unwrap().pop();
            },
            "Ihr Verbrauch",
        ),
        ("a number", |t| t["values"][0] = json!(1), "invalid type"),
        (
            "an exponent",
            |t| t["values"][1] = json!("1e3"),
            "Wert 2 in „values“",
        ),
        ("a plus", |t| t["values"][1] = json!("+1"), "Wert 2"),
        ("a comma", |t| t["values"][1] = json!("0,1"), "Wert 2"),
        (
            "too many digits",
            |t| t["values"][1] = json!("0.0000000000000000000000000000009"),
            "Wert 2",
        ),
        (
            "one more",
            |t| t["values"][0] = json!("0.001"),
            "abgerechnet sind 142,095 kWh",
        ),
        (
            "a turned text",
            |t| t["rule"] = json!("\u{202e}redro"),
            "Steuerzeichen",
        ),
        (
            "five factors",
            |t| {
                let f = t["factors"][0].clone();
                t["factors"] = json!([f, f, f, f, f]);
            },
            "4 Faktoren",
        ),
    ];
    for (name, plant, says) in faults {
        let (charge, mut document) = october();
        plant(&mut document["trace"]);
        let charge = bound(charge, &document);
        let refusal = explain(&charge, &document, None).unwrap_err();
        assert_eq!(refusal.kind, RefusalKind::EvidenceInvalid, "{name}");
        assert!(
            refusal.message.contains(says),
            "{name}: {}",
            refusal.message
        );
        assert_eq!(refusal.subject.as_deref(), Some("c1"), "{name}");
    }
}

#[test]
fn a_fixed_amount_and_more_than_a_year_have_no_trace() {
    let (mut fixed_charge, document) = october();
    fixed_charge.amount = fixed(d("9.90"));
    let refusal = explain(&fixed_charge, &document, None).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::EvidenceInvalid);

    let (mut long, mut document) = october();
    long.period = period("2026-01-01", "2028-01-01");
    document["trace"]["from"] = json!("2025-12-31T23:00:00Z");
    let long = bound(long, &document);
    let refusal = explain(&long, &document, None).unwrap_err();
    assert_eq!(refusal.kind, RefusalKind::TooLarge);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    // Whatever the values, the days add up to the quantity, and one changed value is caught.
    #[test]
    fn the_days_add_up_and_any_change_is_caught(
        start in 0i64..1_000, days in 1i64..5,
        seed in prop::collection::vec(-5_000i64..5_000, 1..50),
        pick in any::<prop::sample::Index>(), by in 1i64..9,
    ) {
        let first = konto_core::day::parse("2026-01-01").unwrap() + time::Duration::days(start);
        let p = Period::new(first, first + time::Duration::days(days)).unwrap();
        let values: Vec<i64> = seed.iter().copied().cycle().take(intervals(p, 15)).collect();
        let (charge, mut document) = rated("c1", p, &values);
        let e = explain(&charge, &document, None).unwrap();
        prop_assert_eq!(e.days.iter().map(|d| d.quantity).sum::<Decimal>(), e.quantity);
        prop_assert_eq!(e.changed, values.len());

        let i = pick.index(values.len());
        document["trace"]["values"][i] = json!(Decimal::new(values[i] + by, 3).to_string());
        prop_assert_eq!(explain(&charge, &document, None).unwrap_err().kind, RefusalKind::EvidenceForeign);
        let forged = bound(charge, &document);
        prop_assert_eq!(explain(&forged, &document, None).unwrap_err().kind, RefusalKind::EvidenceInvalid);
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "a test measures the time budget")]
fn a_leap_year_of_quarter_hours_is_checked_quickly() {
    let p = period("2028-01-01", "2029-01-01");
    let (charge, document) = rated("c1", p, &vec![7; MAX_INTERVALS]);
    let start = std::time::Instant::now();
    let e = explain(&charge, &document, None).unwrap();
    assert_eq!((e.intervals, e.days.len()), (MAX_INTERVALS, 366));
    // Only optimised code says anything about the budget (`just perf`).
    if !cfg!(debug_assertions) {
        assert!(start.elapsed().as_millis() < 200, "{:?}", start.elapsed());
    }
}

/// One day, the one with 25 hours, billed and then corrected in one quarter hour: the cases
/// the command line, the browser module and the portal are tested with.
fn the_long_sunday() -> Value {
    let p = period("2026-10-25", "2026-10-26");
    let line = |id: &str, values: &[i64], quantity: i64| {
        let (mut charge, document) = rated(id, p, values);
        charge.description = "Solarstrom aus der Gemeinschaft".into();
        charge.amount = metered(Decimal::new(quantity, 3), d("0.28"));
        (charge, document)
    };
    let mut values: Vec<i64> = (0..100).map(|i| i % 9 * 25).collect();
    let (first, first_document) = line("solar-10", &values, values.iter().sum());
    values[13] -= 60;
    let (mut second, second_document) = line("solar-10-korrektur", &values, -60);
    second.corrects = Some(first.id.clone());
    second.position = Some(1);
    let old = sealed(1, &first, None);
    let new = sealed(2, &second, Some(&old));
    json!({
        "first": { "bill": old, "charge": first.id, "evidence": { "document": first_document } },
        "correction": {
            "bill": new, "charge": second.id,
            "evidence": { "document": second_document, "previous": { "bill": old, "document": first_document } },
        },
    })
}

#[test]
fn the_shared_cases_are_what_this_code_seals_and_hold() {
    let cases = the_long_sunday();
    let kept: Value = serde_json::from_str(include_str!("fixtures/evidence.json")).unwrap();
    assert!(
        kept == cases,
        "fixtures/evidence.json is not current; it should be:\n{cases}"
    );
    for (case, changed) in [("first", 100), ("correction", 1)] {
        let case = &cases[case];
        let bill: Bill = serde_json::from_value(case["bill"].clone()).unwrap();
        let charge: ChargeId = serde_json::from_value(case["charge"].clone()).unwrap();
        let evidence: Evidence = serde_json::from_value(case["evidence"].clone()).unwrap();
        let e = explain_line(&bill, &charge, &evidence).unwrap();
        assert_eq!(e.changed, changed, "{}", e.message);
    }
}
