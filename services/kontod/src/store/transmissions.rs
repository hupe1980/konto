//! The bank outbox: each run's way to the bank. A row changes only by a conditional update
//! from the states the step allows, so two callers never both move it.

use serde::Serialize;
use sqlx::Row;

use super::Store;

/// A run's transmission, with what the outbox shows of the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Transmission {
    /// The run.
    pub run: String,
    /// `pain.008` or `pain.001`.
    pub kind: String,
    /// The collection day of a debit run, the execution day of a payout run.
    pub due: String,
    /// The number of debits or transfers.
    pub count: i64,
    /// Their sum.
    pub total: String,
    /// SHA-256 of the run's stored file, hex.
    pub digest: String,
    /// `open`, `sending`, `sent`, `uncertain` or `refused`.
    pub state: String,
    /// The bank's order id.
    pub order_id: Option<String>,
    /// Why refused or uncertain, or a clerk's note.
    pub reason: Option<String>,
    /// Who made the last change.
    pub by: String,
    /// When, Unix seconds.
    pub updated: i64,
}

/// A transmission as it is opened with its run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// The run.
    pub run: String,
    /// `pain.008` or `pain.001`.
    pub kind: &'static str,
    /// SHA-256 of the run's file, hex.
    pub digest: String,
}

/// One step of a transmission.
#[derive(Debug, Clone, Copy)]
pub struct Step<'a> {
    /// The states it may start from.
    pub from: &'a [&'a str],
    /// The state it leads to.
    pub to: &'a str,
    /// The bank's order id, kept when `None`.
    pub order_id: Option<&'a str>,
    /// The reason, cleared when `None`.
    pub reason: Option<&'a str>,
    /// Who takes it.
    pub by: &'a str,
    /// When, Unix seconds.
    pub at: i64,
}

const SELECT: &str = "SELECT t.run, t.kind, COALESCE(d.collection, p.execution), COALESCE(d.count, p.count), COALESCE(d.total, p.total), t.digest, t.state, t.order_id, t.reason, t.actor, t.updated FROM transmissions t LEFT JOIN debit_runs d ON d.creditor = t.creditor AND d.id = t.run LEFT JOIN payout_runs p ON p.creditor = t.creditor AND p.id = t.run";

fn row(r: &sqlx::any::AnyRow) -> Transmission {
    Transmission {
        run: r.get(0),
        kind: r.get(1),
        due: r.get(2),
        count: r.get(3),
        total: r.get(4),
        digest: r.get(5),
        state: r.get(6),
        order_id: r.get(7),
        reason: r.get(8),
        by: r.get(9),
        updated: r.get(10),
    }
}

/// Write the transmission a run is confirmed with.
pub(super) async fn keep(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    opened: &Opened,
    (by, at): (&str, i64),
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO transmissions (creditor, run, kind, digest, state, actor, updated) VALUES ($1, $2, $3, $4, 'open', $5, $6)",
    )
    .bind(creditor)
    .bind(&opened.run)
    .bind(opened.kind)
    .bind(&opened.digest)
    .bind(by)
    .bind(at)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl Store {
    /// A run's transmission.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn transmission(
        &self,
        creditor: &str,
        run: &str,
    ) -> Result<Option<Transmission>, sqlx::Error> {
        let r = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SELECT} WHERE t.creditor = $1 AND t.run = $2"
        )))
        .bind(creditor)
        .bind(run)
        .fetch_optional(&self.pool)
        .await?;
        Ok(r.as_ref().map(row))
    }

    /// The transmissions in `state`, or all, the earliest due first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn transmissions(
        &self,
        creditor: &str,
        state: Option<&str>,
    ) -> Result<Vec<Transmission>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SELECT} WHERE t.creditor = $1 AND ($2 IS NULL OR t.state = $2) ORDER BY 3, t.run"
        )))
        .bind(creditor)
        .bind(state)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(row).collect())
    }

    /// Take `step` if the transmission is in one of its `from` states; `false` if it is not.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn step_transmission(
        &self,
        creditor: &str,
        run: &str,
        step: Step<'_>,
    ) -> Result<bool, sqlx::Error> {
        let from = (1..=step.from.len())
            .map(|i| format!("${}", i + 7))
            .collect::<Vec<_>>()
            .join(", ");
        let mut q = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE transmissions SET state = $1, order_id = COALESCE($2, order_id), reason = $3, actor = $4, updated = $5 WHERE creditor = $6 AND run = $7 AND state IN ({from})"
        )))
        .bind(step.to)
        .bind(step.order_id)
        .bind(step.reason)
        .bind(step.by)
        .bind(step.at)
        .bind(creditor)
        .bind(run);
        for state in step.from {
            q = q.bind(*state);
        }
        Ok(q.execute(&self.pool).await?.rows_affected() == 1)
    }

    /// Open a transmission for a run that has none, as `state`; `false` if it has one.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn open_transmission(
        &self,
        creditor: &str,
        opened: &Opened,
        step: Step<'_>,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "INSERT INTO transmissions (creditor, run, kind, digest, state, order_id, reason, actor, updated) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT DO NOTHING",
        )
        .bind(creditor)
        .bind(&opened.run)
        .bind(opened.kind)
        .bind(&opened.digest)
        .bind(step.to)
        .bind(step.order_id)
        .bind(step.reason)
        .bind(step.by)
        .bind(step.at)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }
}
