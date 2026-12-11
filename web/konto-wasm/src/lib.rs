//! # konto-wasm
//!
//! Rechnung nachrechnen in the browser with the code that sealed the bill. Four exports, no
//! generated glue:
//!
//! 1. `input(len)` returns a buffer of `len` bytes; the page writes a JSON text into it.
//! 2. `recompute()` recomputes the bill in it; `explain()` follows one line of a bill through
//!    its evidence, given `{"bill": …, "charge": "…", "evidence": …}` with kontod's answer as
//!    `evidence`. Both return the length of the answer.
//! 3. `output()` returns the answer: `{"matches": bool, "message": "…"}` with the `verdict`,
//!    or the `explanation` of a line that holds.
//!
//! The buffers are ordinary `Vec`s owned here; the only `unsafe` is naming the exports.

// `deny`, not `forbid`: each export below allows it for its name, and nothing else may.
#![deny(unsafe_code)]

use std::cell::RefCell;

use konto_bill::{Bill, Evidence, Verdict, explain_line, recompute as recompute_bill};
use konto_core::ChargeId;
use serde::Deserialize;
use serde_json::json;

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// The answer for one bill JSON: the verdict, whether it matches, and the German message.
/// Input that is not a sealed bill never matches.
#[must_use]
pub fn answer(bill_json: &[u8]) -> String {
    match serde_json::from_slice::<Bill>(bill_json) {
        Ok(bill) => {
            let verdict = recompute_bill(&bill);
            json!({
                "matches": verdict == Verdict::Matches,
                "message": verdict.message_de(),
                "verdict": verdict,
            })
        }
        Err(_) => json!({
            "matches": false,
            "message": "Die Rechnung ließ sich nicht lesen; bitte die Rechnung neu laden.",
        }),
    }
    .to_string()
}

/// What `explain` is asked.
#[derive(Deserialize)]
struct Question {
    bill: Bill,
    charge: ChargeId,
    evidence: Evidence,
}

/// One line of a bill followed through its evidence: days and intervals when everything
/// holds, else why not.
#[must_use]
pub fn explanation(question_json: &[u8]) -> String {
    match serde_json::from_slice::<Question>(question_json) {
        Ok(q) => match explain_line(&q.bill, &q.charge, &q.evidence) {
            Ok(e) => json!({ "matches": true, "message": e.message, "explanation": e }),
            Err(r) => json!({ "matches": false, "message": r.message }),
        },
        Err(_) => json!({
            "matches": false,
            "message": "Der Nachweis ließ sich nicht lesen; bitte die Rechnung neu laden.",
        }),
    }
    .to_string()
}

/// Answer what is in the input buffer; the length of the answer in the output buffer.
fn respond(answer: fn(&[u8]) -> String) -> usize {
    let text = INPUT.with(|buffer| answer(&buffer.borrow()));
    OUTPUT.with(|out| {
        let mut out = out.borrow_mut();
        *out = text.into_bytes();
        out.len()
    })
}

/// A buffer of `len` bytes for the JSON text.
#[expect(unsafe_code, reason = "the exported name is the WebAssembly interface")]
#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> *mut u8 {
    INPUT.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        buffer.clear();
        buffer.resize(len, 0);
        buffer.as_mut_ptr()
    })
}

/// Recompute the bill in the input buffer; the length of the answer in the output buffer.
#[expect(unsafe_code, reason = "the exported name is the WebAssembly interface")]
#[unsafe(no_mangle)]
pub extern "C" fn recompute() -> usize {
    respond(answer)
}

/// Follow the line in the input buffer through its evidence; the length of the answer.
#[expect(unsafe_code, reason = "the exported name is the WebAssembly interface")]
#[unsafe(no_mangle)]
pub extern "C" fn explain() -> usize {
    respond(explanation)
}

/// The answer of the last `recompute` or `explain`.
#[expect(unsafe_code, reason = "the exported name is the WebAssembly interface")]
#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    OUTPUT.with(|out| out.borrow().as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;
    use konto_bill::{BillRequest, InvoiceNumber, seal};

    fn sealed() -> Bill {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../crates/konto-bill/tests/fixtures/household.json"
        ))
        .unwrap();
        let request: BillRequest = serde_json::from_value(fixture["request"].clone()).unwrap();
        seal(
            &request,
            InvoiceNumber {
                series: "R-2027".into(),
                sequence: 1,
            },
            None,
        )
        .unwrap()
    }

    fn through_the_interface(bytes: &[u8]) -> serde_json::Value {
        let ptr = input(bytes.len());
        // What the page does with the pointer: write the bill into the buffer.
        INPUT.with(|buffer| buffer.borrow_mut().copy_from_slice(bytes));
        assert!(!ptr.is_null());
        let len = recompute();
        let out = OUTPUT.with(|out| out.borrow().clone());
        assert_eq!(out.len(), len);
        assert_eq!(output(), OUTPUT.with(|out| out.borrow().as_ptr()));
        serde_json::from_slice(&out).unwrap()
    }

    #[test]
    fn the_sealed_bill_matches_as_on_the_server() {
        let bill = sealed();
        let answer = through_the_interface(&serde_json::to_vec(&bill).unwrap());
        assert_eq!(answer["matches"], true);
        assert_eq!(answer["message"], "Stimmt auf den Cent.");
        assert_eq!(
            answer["verdict"],
            serde_json::to_value(recompute_bill(&bill)).unwrap()
        );
    }

    #[test]
    fn an_altered_line_is_named() {
        let mut bill = serde_json::to_value(sealed()).unwrap();
        bill["computed"]["sections"][0]["lines"][0]["net"] = serde_json::json!("1.00");
        let answer = through_the_interface(&serde_json::to_vec(&bill).unwrap());
        assert_eq!(answer["matches"], false);
        let message = answer["message"].as_str().unwrap();
        assert!(message.starts_with("Abweichung bei"), "{message}");
    }

    #[test]
    fn what_is_not_a_bill_never_matches() {
        for bytes in [&b"not json"[..], b"{}", b"", &[0xff, 0xfe]] {
            let answer = through_the_interface(bytes);
            assert_eq!(answer["matches"], false);
            assert!(answer["message"].as_str().unwrap().contains("nicht lesen"));
        }
    }

    fn cases() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../../../crates/konto-bill/tests/fixtures/evidence.json"
        ))
        .unwrap()
    }

    fn explained(case: &serde_json::Value) -> serde_json::Value {
        serde_json::from_str(&explanation(&serde_json::to_vec(case).unwrap())).unwrap()
    }

    #[test]
    fn a_line_is_followed_and_a_changed_value_is_named() {
        let cases = cases();
        let answer = explained(&cases["first"]);
        assert_eq!(answer["matches"], true, "{answer}");
        let day = &answer["explanation"]["days"][0];
        assert_eq!(day["label"], "So, 25.10.2026");
        assert_eq!(day["intervals"][13]["time"], "02:15 (2B)");
        assert_eq!(answer["explanation"]["quantity"], "9.900");

        let answer = explained(&cases["correction"]);
        assert_eq!(answer["explanation"]["changed"], 1, "{answer}");

        let mut forged = cases["first"].clone();
        forged["evidence"]["document"]["trace"]["values"][3] = serde_json::json!("9");
        let answer = explained(&forged);
        assert_eq!(answer["matches"], false);
        assert!(answer["message"].as_str().unwrap().contains("solar-10"));
        assert_eq!(explained(&serde_json::json!({}))["matches"], false);
    }
}
