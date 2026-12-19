//! What waits at the Desk: a transfer no rule places, a payout account to verify, a bill
//! the courier could not deliver; and a colleague's invitation.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{ACCOUNT, TOKEN_A, TOKEN_C, call};

/// A statement with one credit no rule places: 42,00 € from a stranger.
pub fn stranger() -> String {
    let entry = r#"<Ntry><Amt Ccy="EUR">42.00</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts><BookgDt><Dt>2027-03-04</Dt></BookgDt><ValDt><Dt>2027-03-04</Dt></ValDt><AcctSvcrRef>X-1</AcctSvcrRef><BkTxCd><Domn><Cd>PMNT</Cd><Fmly><Cd>RCDT</Cd><SubFmlyCd>ESCT</SubFmlyCd></Fmly></Domn></BkTxCd><NtryDtls><TxDtls><Amt Ccy="EUR">42.00</Amt><CdtDbtInd>CRDT</CdtDbtInd><RltdPties><Dbtr><Pty><Nm>Max Fremd</Nm></Pty></Dbtr><DbtrAcct><Id><IBAN>DE75512108001245126199</IBAN></Id></DbtrAcct></RltdPties><RmtInf><Ustrd>Spende</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>"#;
    let balance = |code: &str, amount: &str| {
        format!(
            r#"<Bal><Tp><CdOrPrtry><Cd>{code}</Cd></CdOrPrtry></Tp><Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>CRDT</CdtDbtInd><Dt><Dt>2027-03-04</Dt></Dt></Bal>"#
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08"><BkToCstmrStmt><GrpHdr><MsgId>STMT-DESK</MsgId><CreDtTm>2027-03-05T06:00:00</CreDtTm></GrpHdr><Stmt><Id>STMT-DESK-1</Id><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>{}{}{entry}</Stmt></BkToCstmrStmt></Document>"#,
        balance("OPBD", "0.00"),
        balance("CLBD", "42.00"),
    )
}

pub async fn upload(app: &Router, file: &str) {
    let req = Request::post("/v1/bank/files")
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN_A}"))
        .header(header::CONTENT_TYPE, "application/xml")
        .body(Body::from(file.to_owned()))
        .unwrap();
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
}

/// A clerk token invites a colleague to the Desk: the code, shown once.
pub async fn staff_invitation(app: &Router, name: &str) -> Value {
    let (status, issued, _) = call(
        app,
        "POST",
        "/v1/staff/invitations",
        Some(TOKEN_A),
        Some(&json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    issued
}

/// One item of each kind a sealed household can show without a debit run: the stranger's
/// transfer, a payout account entered by one clerk, and its first bill undelivered.
pub async fn worklist(app: &Router) {
    upload(app, &stranger()).await;
    let (status, body, _) = call(
        app,
        "PUT",
        &format!("/v1/accounts/{ACCOUNT}/payout-account"),
        Some(TOKEN_A),
        Some(&json!({ "iban": "DE02120300000000202051", "name": "Erika Mustermann" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, pending, _) = call(app, "GET", "/v1/deliveries", Some(TOKEN_C), None).await;
    if let Some(number) = pending["deliveries"][0]["number"].as_str() {
        let (status, body, _) = call(
            app,
            "POST",
            &format!("/v1/deliveries/{number}/failed"),
            Some(TOKEN_C),
            Some(&json!({ "reason": "Postfach existiert nicht" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
}
