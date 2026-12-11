//! The Übergaben to the general ledger.

use sqlx::Row;

use super::Store;

/// One stored Übergabe and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverRow {
    /// Its number.
    pub number: i64,
    /// The first journal position it covers.
    pub start: i64,
    /// The journal size at the cut.
    pub end: i64,
    /// The journal root at the cut.
    pub root: String,
    /// The Übergabe as JSON.
    pub body: String,
    /// Its digest.
    pub digest: String,
    /// The booking dates it covers, comma-separated.
    pub days: String,
    /// Its postings.
    pub postings: i64,
    /// Its documents.
    pub documents: i64,
    /// The sum of its debit postings.
    pub total: String,
    /// `open`, `posted`, `reconciled`, `difference`, `rejected` or `superseded`.
    pub status: String,
    /// The general ledger's document id.
    pub reference: Option<String>,
    /// The general ledger's rejection.
    pub message: Option<String>,
    /// The last reported turnover, as JSON.
    pub turnover: Option<String>,
    /// konto's comparison with it, as JSON.
    pub comparison: Option<String>,
    /// Who cut it.
    pub cut_by: String,
    /// When, RFC 3339.
    pub cut_at: String,
    /// Who reported last.
    pub reported_by: Option<String>,
    /// When, RFC 3339.
    pub reported_at: Option<String>,
    /// The Übergabe that covers it again.
    pub superseded_by: Option<i64>,
}

/// An outcome to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The new status.
    pub status: String,
    /// The general ledger's document id.
    pub reference: Option<String>,
    /// The general ledger's rejection.
    pub message: Option<String>,
    /// The reported turnover, as JSON.
    pub turnover: Option<String>,
    /// The comparison, as JSON.
    pub comparison: Option<String>,
    /// Who reported.
    pub by: String,
    /// When, RFC 3339.
    pub at: String,
}

const COLUMNS: &str = "number, start_pos, end_pos, root, body, digest, days, postings, documents, total, status, reference, message, turnover, comparison, cut_by, cut_at, reported_by, reported_at, superseded_by";
/// The columns a list needs: everything but the body.
const SUMMARY: &str = "number, start_pos, end_pos, root, '' AS body, digest, days, postings, documents, total, status, reference, message, turnover, comparison, cut_by, cut_at, reported_by, reported_at, superseded_by";

fn row(r: &sqlx::any::AnyRow) -> HandoverRow {
    HandoverRow {
        number: r.get(0),
        start: r.get(1),
        end: r.get(2),
        root: r.get(3),
        body: r.get(4),
        digest: r.get(5),
        days: r.get(6),
        postings: r.get(7),
        documents: r.get(8),
        total: r.get(9),
        status: r.get(10),
        reference: r.get(11),
        message: r.get(12),
        turnover: r.get(13),
        comparison: r.get(14),
        cut_by: r.get(15),
        cut_at: r.get(16),
        reported_by: r.get(17),
        reported_at: r.get(18),
        superseded_by: r.get(19),
    }
}

impl Store {
    /// The creditor's latest Übergabe.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn latest_handover(
        &self,
        creditor: &str,
    ) -> Result<Option<HandoverRow>, sqlx::Error> {
        let found = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM handovers WHERE creditor = $1 ORDER BY number DESC LIMIT 1"
        )))
        .bind(creditor)
        .fetch_optional(&self.pool)
        .await?;
        Ok(found.as_ref().map(row))
    }

    /// One Übergabe of the creditor.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn handover(
        &self,
        creditor: &str,
        number: i64,
    ) -> Result<Option<HandoverRow>, sqlx::Error> {
        let found = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM handovers WHERE creditor = $1 AND number = $2"
        )))
        .bind(creditor)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?;
        Ok(found.as_ref().map(row))
    }

    /// The creditor's Übergaben below `before`, newest first, without their bodies.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn handovers(
        &self,
        creditor: &str,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<HandoverRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {SUMMARY} FROM handovers WHERE creditor = $1 AND number < $2 ORDER BY number DESC LIMIT $3"
        )))
        .bind(creditor)
        .bind(before.unwrap_or(i64::MAX))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(row).collect())
    }

    /// Every Übergabe that is not superseded, without its body: what a month reads.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn current_handovers(&self, creditor: &str) -> Result<Vec<HandoverRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {SUMMARY} FROM handovers WHERE creditor = $1 AND status <> 'superseded' ORDER BY number"
        )))
        .bind(creditor)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(row).collect())
    }

    /// Store a new, open Übergabe and mark the rejected one it covers again as superseded,
    /// in one transaction. A second open one, or a number taken, is refused by the database.
    ///
    /// # Errors
    ///
    /// The database's error, a unique violation included.
    pub async fn insert_handover(
        &self,
        creditor: &str,
        new: &HandoverRow,
        supersedes: Option<i64>,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        if let Some(old) = supersedes {
            let done = sqlx::query(
                "UPDATE handovers SET status = 'superseded', superseded_by = $1 WHERE creditor = $2 AND number = $3 AND status = 'rejected'",
            )
            .bind(new.number)
            .bind(creditor)
            .bind(old)
            .execute(&mut *tx)
            .await?;
            if done.rows_affected() != 1 {
                return Err(sqlx::Error::RowNotFound);
            }
        }
        sqlx::query(
            "INSERT INTO handovers (creditor, number, start_pos, end_pos, root, body, digest, days, postings, documents, total, status, cut_by, cut_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'open', $12, $13)",
        )
        .bind(creditor)
        .bind(new.number)
        .bind(new.start)
        .bind(new.end)
        .bind(&new.root)
        .bind(&new.body)
        .bind(&new.digest)
        .bind(&new.days)
        .bind(new.postings)
        .bind(new.documents)
        .bind(&new.total)
        .bind(&new.cut_by)
        .bind(&new.cut_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// Store an outcome, if the Übergabe still has status `from`. `false` when another
    /// report came first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn report_handover(
        &self,
        creditor: &str,
        number: i64,
        from: &str,
        report: &Report,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "UPDATE handovers SET status = $1, reference = $2, message = $3, turnover = $4, comparison = $5, reported_by = $6, reported_at = $7 WHERE creditor = $8 AND number = $9 AND status = $10",
        )
        .bind(&report.status)
        .bind(&report.reference)
        .bind(&report.message)
        .bind(&report.turnover)
        .bind(&report.comparison)
        .bind(&report.by)
        .bind(&report.at)
        .bind(creditor)
        .bind(number)
        .bind(from)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }
}
