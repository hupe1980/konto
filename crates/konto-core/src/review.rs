//! Review, then confirm.
//!
//! An action with a money or legal effect is two calls. **Review** computes the effect
//! without performing it and binds it, with HMAC-SHA-256 under the deployment's key, to
//! the actor, the action, the request, the revision of every input it read and the
//! result. **Confirm** recomputes and accepts only if the review was issued here, has not
//! been used, belongs to the same action and request, and every revision and the result
//! are unchanged. A changed input makes it stale; the caller reviews again.
//!
//! The same primitive backs a customer's check-your-answers page, a clerk's preview, an
//! agent's proposal and the receipt: the receipt is the confirmed review. konto keeps no
//! state here, so the caller records each used review id and passes `already_used`.

use core::fmt;

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::canon::{Canon, Digest};
use crate::id::ReviewId;
use crate::refusal::RefusalKind;

type HmacSha256 = Hmac<Sha256>;

/// The deployment's secret for issuing reviews. Never printed or serialised.
pub struct ReviewKey([u8; 32]);

impl ReviewKey {
    /// A key from 32 secret bytes (from the deployment's secret store).
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    fn mac(&self) -> HmacSha256 {
        // HMAC accepts a key of any length, so this cannot fail.
        <HmacSha256 as KeyInit>::new_from_slice(&self.0).unwrap_or_else(|_| unreachable!())
    }
}

impl fmt::Debug for ReviewKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReviewKey(<redacted>)")
    }
}

/// One input a review read, by its id and its revision (its canonical digest).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Read {
    /// The input's id, namespaced by kind (`charge:…`, `payment:…`).
    pub id: String,
    /// Its canonical digest when read.
    pub revision: Digest,
}

/// A review: an action's computed effect, bound to who asked and what was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// Unique per deployment; the caller records its use.
    pub id: ReviewId,
    /// Who reviewed.
    pub actor: String,
    /// What would be done, such as `seal`.
    pub action: String,
    /// The digest of the request's own parameters.
    pub request: Digest,
    /// Every input read, sorted by id.
    pub reads: Vec<Read>,
    /// The digest of the computed result.
    pub result: Digest,
    /// HMAC-SHA-256 over all of the above.
    pub tag: Digest,
}

fn binding(
    id: &ReviewId,
    actor: &str,
    action: &str,
    request: &Digest,
    reads: &[Read],
    result: &Digest,
) -> Vec<u8> {
    let mut canon = Canon::new("konto/review/v1");
    canon
        .text(id.as_str())
        .text(actor)
        .text(action)
        .digest_value(request);
    canon.len(reads.len());
    for read in reads {
        canon.text(&read.id).digest_value(&read.revision);
    }
    canon.digest_value(result);
    canon.into_bytes()
}

fn sorted(reads: &[Read]) -> Vec<Read> {
    let mut reads = reads.to_vec();
    reads.sort();
    reads
}

impl Review {
    /// Issue a review under `key`.
    #[must_use]
    pub fn issue(
        key: &ReviewKey,
        id: ReviewId,
        actor: &str,
        action: &str,
        request: Digest,
        reads: &[Read],
        result: Digest,
    ) -> Self {
        let reads = sorted(reads);
        let mut mac = key.mac();
        mac.update(&binding(&id, actor, action, &request, &reads, &result));
        let mut tag = [0u8; 32];
        tag.copy_from_slice(&mac.finalize().into_bytes());
        Self {
            id,
            actor: actor.to_owned(),
            action: action.to_owned(),
            request,
            reads,
            result,
            tag: Digest::from_bytes(tag),
        }
    }

    /// Whether this review was issued under `key` and is unaltered. Constant time.
    #[must_use]
    pub fn verify(&self, key: &ReviewKey) -> bool {
        let mut mac = key.mac();
        mac.update(&binding(
            &self.id,
            &self.actor,
            &self.action,
            &self.request,
            &self.reads,
            &self.result,
        ));
        mac.verify_slice(self.tag.as_bytes()).is_ok()
    }
}

/// The outcome of confirming a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", content = "kind", rename_all = "snake_case")]
pub enum Confirmation {
    /// Identical: perform the action and record the review id as used.
    Accepted,
    /// An input or the result changed since the review: review again.
    Stale,
    /// Never performable as sent.
    Refused(RefusalKind),
}

/// What confirm compares the review with: the current request, inputs and result.
#[derive(Debug, Clone, Copy)]
pub struct Current<'a> {
    /// Who confirms.
    pub actor: &'a str,
    /// The action being confirmed.
    pub action: &'a str,
    /// The digest of the request's parameters now.
    pub request: Digest,
    /// Every input, read now.
    pub reads: &'a [Read],
    /// The digest of the result, recomputed now.
    pub result: Digest,
}

/// Confirm `review` against what is current. `already_used` is the caller's record of
/// whether this review id was confirmed before.
#[must_use]
pub fn confirm(
    key: &ReviewKey,
    review: &Review,
    current: &Current<'_>,
    already_used: bool,
) -> Confirmation {
    if !review.verify(key) {
        return Confirmation::Refused(RefusalKind::ReviewNotIssuedHere);
    }
    if already_used {
        return Confirmation::Refused(RefusalKind::ReviewAlreadyUsed);
    }
    if review.action != current.action
        || review.actor != current.actor
        || review.request != current.request
    {
        return Confirmation::Refused(RefusalKind::ReviewForOtherRequest);
    }
    if review.reads != sorted(current.reads) || review.result != current.result {
        return Confirmation::Stale;
    }
    Confirmation::Accepted
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn key(b: u8) -> ReviewKey {
        ReviewKey::from_bytes([b; 32])
    }

    fn fixture() -> (Review, Vec<Read>) {
        let reads = vec![
            Read {
                id: "charge:b".into(),
                revision: Digest::of(b"b"),
            },
            Read {
                id: "charge:a".into(),
                revision: Digest::of(b"a"),
            },
        ];
        let review = Review::issue(
            &key(7),
            ReviewId::new("r-1").unwrap(),
            "clerk:anna",
            "seal",
            Digest::of(b"request"),
            &reads,
            Digest::of(b"result"),
        );
        (review, reads)
    }

    fn current<'a>(reads: &'a [Read], result: &[u8]) -> Current<'a> {
        Current {
            actor: "clerk:anna",
            action: "seal",
            request: Digest::of(b"request"),
            reads,
            result: Digest::of(result),
        }
    }

    #[test]
    fn unchanged_is_accepted_in_any_read_order() {
        let (review, mut reads) = fixture();
        reads.reverse();
        assert_eq!(
            confirm(&key(7), &review, &current(&reads, b"result"), false),
            Confirmation::Accepted
        );
    }

    #[test]
    fn changed_input_or_result_is_stale() {
        let (review, mut reads) = fixture();
        assert_eq!(
            confirm(&key(7), &review, &current(&reads, b"other"), false),
            Confirmation::Stale
        );
        reads[0].revision = Digest::of(b"changed");
        assert_eq!(
            confirm(&key(7), &review, &current(&reads, b"result"), false),
            Confirmation::Stale
        );
    }

    #[test]
    fn other_key_altered_or_used_is_refused() {
        let (review, reads) = fixture();
        let c = current(&reads, b"result");
        assert_eq!(
            confirm(&key(8), &review, &c, false),
            Confirmation::Refused(RefusalKind::ReviewNotIssuedHere)
        );
        let mut altered = review.clone();
        altered.actor = "clerk:mallory".into();
        assert_eq!(
            confirm(&key(7), &altered, &c, false),
            Confirmation::Refused(RefusalKind::ReviewNotIssuedHere)
        );
        assert_eq!(
            confirm(&key(7), &review, &c, true),
            Confirmation::Refused(RefusalKind::ReviewAlreadyUsed)
        );
        let other = Current {
            action: "credit",
            ..c
        };
        assert_eq!(
            confirm(&key(7), &review, &other, false),
            Confirmation::Refused(RefusalKind::ReviewForOtherRequest)
        );
    }

    #[test]
    fn key_is_never_printed() {
        let text = format!("{:?}", ReviewKey::from_bytes([0xAB; 32]));
        assert!(
            !text.contains("171")
                && !text.to_lowercase().contains("ab, ")
                && text.contains("redacted")
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(10_000))]
        // No single-byte tampering of the tag or a bound field is ever accepted.
        #[test]
        fn tampering_is_never_accepted(field in 0usize..6, byte in 0usize..32, flip in 1u8..=255) {
            let (mut review, reads) = fixture();
            let bytes = |d: &mut Digest| { let mut b = *d.as_bytes(); b[byte] ^= flip; *d = Digest::from_bytes(b); };
            match field {
                0 => bytes(&mut review.tag),
                1 => bytes(&mut review.request),
                2 => bytes(&mut review.result),
                3 => bytes(&mut review.reads[0].revision),
                4 => review.action.push('x'),
                _ => review.id = ReviewId::new(format!("r-{byte}-{flip}")).unwrap(),
            }
            prop_assert_ne!(confirm(&key(7), &review, &current(&reads, b"result"), false), Confirmation::Accepted);
        }
    }
}
