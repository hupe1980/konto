//! The inbox money path on PostgreSQL, when `KONTO_TEST_POSTGRES` names a database.
//! The test drops and recreates konto's tables in it.

mod common;

use common::*;
use kontod::store::TABLES;
use serde_json::json;

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "the database for this test comes from the environment"
)]
async fn the_money_path_on_postgres() {
    let Ok(url) = std::env::var("KONTO_TEST_POSTGRES") else {
        eprintln!("KONTO_TEST_POSTGRES not set: skipped");
        return;
    };
    sqlx::any::install_default_drivers();
    let raw = sqlx::AnyPool::connect(&url).await.unwrap();
    for table in TABLES {
        // `table` comes from the constant list of konto's own tables, never from input.
        sqlx::query(sqlx::AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&raw)
            .await
            .unwrap();
    }
    raw.close().await;

    let (app, store) = service(&url).await;
    let confirm = money_path(&app).await;
    assert_eq!(store.billed(A, "R-2027-000001").await.unwrap().len(), 5);
    let statement = ok(
        &app,
        "GET",
        &format!("/v1/accounts/{ACCOUNT}/statement"),
        None,
    )
    .await;
    assert_eq!(statement["statement"]["closing_de"], "Guthaben 2,29 €");
    drop(app);

    // restart on the same database: the same clerk gets the bill back, another is refused
    let (restarted, _) = service(&url).await;
    assert_eq!(
        ok(
            &restarted,
            "GET",
            &format!("/v1/accounts/{ACCOUNT}/statement"),
            None
        )
        .await,
        statement
    );
    let confirm_path = format!("/v1/accounts/{ACCOUNT}/bills/confirm");
    let (status, _, _) = call(
        &restarted,
        "POST",
        &confirm_path,
        Some(TOKEN_A),
        Some(&confirm),
    )
    .await;
    assert_eq!(status.as_u16(), 200);
    let (status, problem, _) = call(
        &restarted,
        "POST",
        &confirm_path,
        Some(TOKEN_D),
        Some(&confirm),
    )
    .await;
    assert_eq!(
        (status.as_u16(), problem["type"].clone()),
        (409, json!("urn:konto:refusal:review_already_used"))
    );
}
