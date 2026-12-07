//! Payout accounts, payout runs and their transfers.

use konto_service::outbox::Outgoing;
use serde::Serialize;
use sqlx::Row;

use super::{CommitError, Store, Write, log};

/// Where an account's credit is paid out, as entered and verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PayoutAccount {
    /// Its revision: each change is a new row.
    pub seq: i64,
    /// The IBAN.
    pub iban: String,
    /// The account holder's name as the bank knows it.
    pub name: String,
    /// Who entered it.
    pub entered_by: String,
    /// When.
    pub entered: i64,
    /// Who verified it, a second person.
    pub verified_by: Option<String>,
    /// When.
    pub verified: Option<i64>,
}

/// A confirmed payout run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunRow {
    /// Its id, the review's and the file's `MsgId`.
    pub id: String,
    /// The booking date.
    pub on_date: String,
    /// The requested execution date.
    pub execution: String,
    /// The file's creation time, stored so the file can be rebuilt byte for byte.
    pub created: String,
    /// Who confirmed it.
    pub confirmed_by: String,
    /// The number of transfers.
    pub count: i64,
    /// Their sum.
    pub total: String,
    /// The pain.001 file.
    #[serde(skip)]
    pub file: String,
}

/// One transfer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PayoutRow {
    /// Its id, the transfer's end-to-end id.
    pub id: String,
    /// Its run.
    pub run: String,
    /// The account paid.
    pub account: String,
    /// The amount.
    pub amount: String,
    /// The IBAN paid to.
    pub iban: String,
    /// The name paid to.
    pub name: String,
    /// The Verwendungszweck.
    pub remittance: String,
    /// `booked`, `executed` or `returned`.
    pub state: String,
    /// The day of the bank's outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_on: Option<String>,
    /// Why it was returned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Who recorded the bank's outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_by: Option<String>,
}

const ACCOUNT_COLUMNS: &str = "seq, iban, name, entered_by, entered, verified_by, verified";
const PAYOUT_COLUMNS: &str =
    "id, run, account, amount, iban, name, remittance, state, outcome_on, reason, outcome_by";

fn payout_account(r: &sqlx::any::AnyRow) -> PayoutAccount {
    PayoutAccount {
        seq: r.get(0),
        iban: r.get(1),
        name: r.get(2),
        entered_by: r.get(3),
        entered: r.get(4),
        verified_by: r.get(5),
        verified: r.get(6),
    }
}

fn payout(r: &sqlx::any::AnyRow) -> PayoutRow {
    PayoutRow {
        id: r.get(0),
        run: r.get(1),
        account: r.get(2),
        amount: r.get(3),
        iban: r.get(4),
        name: r.get(5),
        remittance: r.get(6),
        state: r.get(7),
        outcome_on: r.get(8),
        reason: r.get(9),
        outcome_by: r.get(10),
    }
}

impl Store {
    /// The account's current payout account.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payout_account(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<PayoutAccount>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {ACCOUNT_COLUMNS} FROM payout_accounts WHERE creditor = $1 AND account = $2 AND ended IS NULL"
        )))
        .bind(creditor)
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(payout_account))
    }

    /// Replace the payout account with a new, unverified one (`Some`) or end it (`None`),
    /// and log the change.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_payout_account(
        &self,
        creditor: &str,
        account: &str,
        next: Option<(&str, &str)>,
        (actor, at): (&str, i64),
        change: &str,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE payout_accounts SET ended = $1, ended_by = $2 WHERE creditor = $3 AND account = $4 AND ended IS NULL",
        )
        .bind(at)
        .bind(actor)
        .bind(creditor)
        .bind(account)
        .execute(&mut *tx)
        .await?;
        if let Some((iban, name)) = next {
            let last: Option<i64> = sqlx::query(
                "SELECT MAX(seq) FROM payout_accounts WHERE creditor = $1 AND account = $2",
            )
            .bind(creditor)
            .bind(account)
            .fetch_one(&mut *tx)
            .await?
            .get(0);
            sqlx::query(
                "INSERT INTO payout_accounts (creditor, account, seq, iban, name, entered_by, entered) VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(creditor)
            .bind(account)
            .bind(last.unwrap_or(0) + 1)
            .bind(iban)
            .bind(name)
            .bind(actor)
            .bind(at)
            .execute(&mut *tx)
            .await?;
        }
        log(&mut tx, creditor, account, (actor, at), "payout", change).await?;
        tx.commit().await
    }

    /// Verify revision `seq` of the payout account; false when it is no longer current or
    /// already verified.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn verify_payout_account(
        &self,
        creditor: &str,
        account: &str,
        seq: i64,
        (actor, at): (&str, i64),
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE payout_accounts SET verified = $1, verified_by = $2 WHERE creditor = $3 AND account = $4 AND seq = $5 AND ended IS NULL AND verified IS NULL",
        )
        .bind(at)
        .bind(actor)
        .bind(creditor)
        .bind(account)
        .bind(seq)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if done {
            let change = format!(r#"{{"verified":{seq}}}"#);
            log(&mut tx, creditor, account, (actor, at), "payout", &change).await?;
        }
        tx.commit().await?;
        Ok(done)
    }

    /// The accounts with a recorded holder, in id order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn holder_accounts(&self, creditor: &str) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query("SELECT account FROM holders WHERE creditor = $1 ORDER BY account")
            .bind(creditor)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.iter().map(|r| r.get(0)).collect())
    }

    /// A run.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payout_run(
        &self,
        creditor: &str,
        id: &str,
    ) -> Result<Option<RunRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, on_date, execution, created, confirmed_by, count, total, file FROM payout_runs WHERE creditor = $1 AND id = $2",
        )
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| RunRow {
            id: r.get(0),
            on_date: r.get(1),
            execution: r.get(2),
            created: r.get(3),
            confirmed_by: r.get(4),
            count: r.get(5),
            total: r.get(6),
            file: r.get(7),
        }))
    }

    /// The transfers of a run, or of an account, in id order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payouts(
        &self,
        creditor: &str,
        (run, account): (Option<&str>, Option<&str>),
    ) -> Result<Vec<PayoutRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {PAYOUT_COLUMNS} FROM payouts WHERE creditor = $1 AND ($2 IS NULL OR run = $2) AND ($3 IS NULL OR account = $3) ORDER BY id"
        )))
        .bind(creditor)
        .bind(run)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(payout).collect())
    }

    /// One transfer.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payout(&self, creditor: &str, id: &str) -> Result<Option<PayoutRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {PAYOUT_COLUMNS} FROM payouts WHERE creditor = $1 AND id = $2"
        )))
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(payout))
    }

    /// Record that the bank executed a transfer; false when it is not `booked`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payout_executed(
        &self,
        creditor: &str,
        id: &str,
        on: &str,
        (actor, at): (&str, i64),
        events: &[Outgoing],
    ) -> Result<bool, sqlx::Error> {
        let writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE payouts SET state = 'executed', outcome_on = $1, outcome_by = $2, updated = $3 WHERE creditor = $4 AND id = $5 AND state = 'booked'",
        )
        .bind(on)
        .bind(actor)
        .bind(at)
        .bind(creditor)
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if done != 1 {
            return Ok(false);
        }
        self.publish(tx, writer, events).await?;
        Ok(true)
    }
}

/// Write a confirmed run and its transfers in the command's transaction.
async fn keep_run(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    (run, payouts): &(RunRow, Vec<PayoutRow>),
    at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO payout_runs (creditor, id, on_date, execution, created, confirmed_by, count, total, file) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(creditor)
    .bind(&run.id)
    .bind(&run.on_date)
    .bind(&run.execution)
    .bind(&run.created)
    .bind(&run.confirmed_by)
    .bind(run.count)
    .bind(&run.total)
    .bind(&run.file)
    .execute(&mut **tx)
    .await?;
    for p in payouts {
        sqlx::query(
            "INSERT INTO payouts (creditor, id, run, account, amount, iban, name, remittance, state, updated) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'booked', $9)",
        )
        .bind(creditor)
        .bind(&p.id)
        .bind(&p.run)
        .bind(&p.account)
        .bind(&p.amount)
        .bind(&p.iban)
        .bind(&p.name)
        .bind(&p.remittance)
        .bind(at)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Mark a transfer returned in the command's transaction; false when it was returned already.
async fn keep_return(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    (id, on, reason): &(String, String, Option<String>),
    (actor, at): (&str, i64),
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE payouts SET state = 'returned', outcome_on = $1, reason = $2, outcome_by = $3, updated = $4 WHERE creditor = $5 AND id = $6 AND state <> 'returned'",
    )
    .bind(on)
    .bind(reason)
    .bind(actor)
    .bind(at)
    .bind(creditor)
    .bind(id)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1)
}

/// A command's payout rows, in its transaction.
pub(super) async fn keep(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    w: &Write,
) -> Result<(), CommitError> {
    if let Some(run) = &w.payout_run {
        keep_run(tx, &w.creditor, run, w.at)
            .await
            .map_err(|e| match e.as_database_error() {
                Some(d) if d.is_unique_violation() => CommitError::Conflict,
                _ => CommitError::Database(e),
            })?;
    }
    if let Some(returned) = &w.payout_return
        && !keep_return(tx, &w.creditor, returned, (&w.actor, w.at))
            .await
            .map_err(CommitError::Database)?
    {
        return Err(CommitError::Conflict);
    }
    Ok(())
}
