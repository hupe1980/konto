//! kontod as ebicsd sees it: the bank outbox and the bank file import, with a token of role
//! `bank`.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

/// The largest answer read from kontod: a run's file of 10,000 debits is far below it.
const MAX_ANSWER: u64 = 64 << 20;

/// A run waiting in the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Waiting {
    /// The run.
    pub run: String,
    /// `pain.008` or `pain.001`.
    pub kind: String,
    /// SHA-256 of its file, hex.
    pub digest: String,
    /// The bank's order id, if an answer named one.
    #[serde(default)]
    pub order_id: Option<String>,
}

/// kontod's answer to a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Done.
    Done(Value),
    /// kontod refused it: a 4xx problem, which the same request again would get too.
    Refused {
        /// The HTTP status.
        status: u16,
        /// The RFC 9457 problem.
        problem: Value,
    },
}

/// kontod could not be asked: unreachable, a server error, or ebicsd's token not accepted.
/// Nothing is decided on it; the pass tries again later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable(pub String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "kontod unavailable: {}", self.0)
    }
}

impl std::error::Error for Unavailable {}

/// The kontod client.
#[derive(Debug, Clone)]
pub struct Konto {
    agent: ureq::Agent,
    base: String,
    token: String,
}

/// The parts of a problem a log line needs: its type and detail.
#[must_use]
pub fn summary(problem: &Value) -> String {
    let code = problem["type"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("urn:konto:refusal:");
    match problem["detail"].as_str() {
        Some(detail) => format!("{code}: {detail}"),
        None => code.to_owned(),
    }
}

impl Konto {
    /// A client for kontod at `base`, calling with `token`.
    #[must_use]
    pub fn new(base: &str, token: &str) -> Self {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent(concat!("ebicsd/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            agent,
            base: base.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
        }
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<(u16, Vec<u8>), Unavailable> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {}", self.token);
        let answer = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("Authorization", &auth).call(),
            (_, Some((kind, bytes))) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .header("Content-Type", kind)
                .send(bytes),
            (_, None) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .send_empty(),
        };
        let mut answer = answer.map_err(|e| Unavailable(format!("{method} {path}: {e}")))?;
        let status = answer.status().as_u16();
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER)
            .read_to_vec()
            .map_err(|e| Unavailable(format!("{method} {path}: {e}")))?;
        // A token kontod does not accept, or a server error, is not an answer about the
        // request: nothing may be decided on it. A 403 about the file itself (another
        // account's statement) is one.
        let problem = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
        let about_the_caller = status == 403
            && problem["type"]
                .as_str()
                .is_none_or(|t| t == "urn:konto:refusal:role_forbidden");
        if matches!(status, 401 | 408 | 429) || about_the_caller || status >= 500 {
            return Err(Unavailable(format!(
                "{method} {path}: {status} {}",
                summary(&problem)
            )));
        }
        Ok((status, bytes))
    }

    fn answer(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<Answer, Unavailable> {
        let (status, bytes) = self.call(method, path, body)?;
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(if (200..300).contains(&status) {
            Answer::Done(value)
        } else {
            Answer::Refused {
                status,
                problem: value,
            }
        })
    }

    fn json(&self, path: &str, body: &Value) -> Result<Answer, Unavailable> {
        self.answer(
            "POST",
            path,
            Some(("application/json", body.to_string().as_bytes())),
        )
    }

    /// The runs in `state` (`open`, `sending`, …).
    ///
    /// # Errors
    ///
    /// kontod unavailable, or an answer that is not the outbox.
    pub fn outbox(&self, state: &str) -> Result<Vec<Waiting>, Unavailable> {
        match self.answer("GET", &format!("/v1/bank/outbox?state={state}"), None)? {
            Answer::Done(v) => serde_json::from_value(v["transmissions"].clone())
                .map_err(|e| Unavailable(format!("the outbox is not readable: {e}"))),
            Answer::Refused { status, problem } => Err(Unavailable(format!(
                "the outbox: {status} {}",
                summary(&problem)
            ))),
        }
    }

    /// A run's file.
    ///
    /// # Errors
    ///
    /// kontod unavailable, or the run is gone.
    pub fn file(&self, run: &str) -> Result<Vec<u8>, Unavailable> {
        let (status, bytes) = self.call("GET", &format!("/v1/bank/outbox/{run}"), None)?;
        if status == 200 {
            Ok(bytes)
        } else {
            Err(Unavailable(format!("the file of {run}: {status}")))
        }
    }

    /// Take `run` for sending, for the file with `digest`.
    ///
    /// # Errors
    ///
    /// kontod unavailable.
    pub fn claim(&self, run: &str, digest: &str) -> Result<Answer, Unavailable> {
        self.json(
            &format!("/v1/bank/outbox/{run}/claim"),
            &json!({ "digest": digest }),
        )
    }

    /// The bank holds `run` as `order_id`; `note` says how ebicsd knows, if not from the
    /// upload's answer.
    ///
    /// # Errors
    ///
    /// kontod unavailable.
    pub fn sent(
        &self,
        run: &str,
        order_id: &str,
        note: Option<&str>,
    ) -> Result<Answer, Unavailable> {
        self.json(
            &format!("/v1/bank/outbox/{run}/sent"),
            &json!({ "order_id": order_id, "reason": note }),
        )
    }

    /// `run` did not reach the bank as it should: `refused`, `uncertain` or `unsent`.
    ///
    /// # Errors
    ///
    /// kontod unavailable.
    pub fn failed(
        &self,
        run: &str,
        outcome: &str,
        order_id: Option<&str>,
        reason: &str,
    ) -> Result<Answer, Unavailable> {
        self.json(
            &format!("/v1/bank/outbox/{run}/failed"),
            &json!({ "outcome": outcome, "order_id": order_id, "reason": reason }),
        )
    }

    /// Hand a bank file (camt.053, camt.054, pain.002) to kontod.
    ///
    /// # Errors
    ///
    /// kontod unavailable.
    pub fn deliver(&self, xml: &[u8]) -> Result<Answer, Unavailable> {
        self.answer("POST", "/v1/bank/files", Some(("application/xml", xml)))
    }
}
