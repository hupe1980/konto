//! What the Desk reads: accounts by a search key, and the sources of the worklist.

use sqlx::Row;

use super::Store;

/// A returned debit: `(id, account, amount, returned on, reason, updated)`.
pub type ReturnedDebit = (String, String, String, String, Option<String>, i64);

/// A payout account waiting for its verification: `(account, seq, name, entered by, entered)`.
pub type Unverified = (String, i64, String, String, i64);

/// A failed delivery: `(bill, account, reason, updated)`.
pub type Failed = (String, String, Option<String>, i64);

impl Store {
    /// The accounts whose folded key contains `pattern` (a `LIKE` pattern with `\` as
    /// escape), by account, at most `limit`: `(account, holder body)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn holders_like(
        &self,
        creditor: &str,
        pattern: &str,
        limit: i64,
    ) -> Result<Vec<(String, String)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT account, body FROM holders WHERE creditor = $1 AND folded LIKE $2 ESCAPE '\\' ORDER BY account LIMIT $3",
        )
        .bind(creditor)
        .bind(pattern)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
    }

    /// The account of the bill or the mandate named `text`, case ignored.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn account_named(
        &self,
        creditor: &str,
        text: &str,
    ) -> Result<Vec<(String, &'static str)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT account, 'bill' FROM bills WHERE creditor = $1 AND UPPER(number) = UPPER($2) UNION ALL SELECT account, 'bill' FROM receivables WHERE creditor = $1 AND UPPER(number) = UPPER($2) UNION ALL SELECT account, 'mandate' FROM mandates WHERE creditor = $1 AND UPPER(reference) = UPPER($2)",
        )
        .bind(creditor)
        .bind(text)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| {
                let kind: String = r.get(1);
                (r.get(0), if kind == "bill" { "bill" } else { "mandate" })
            })
            .collect())
    }

    /// The holder's body of `account`, when one is recorded.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn holder_body(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let row = sqlx::query("SELECT body FROM holders WHERE creditor = $1 AND account = $2")
            .bind(creditor)
            .bind(account)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// The returned debits, oldest return first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn returned_debits(&self, creditor: &str) -> Result<Vec<ReturnedDebit>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT id, account, amount, outcome_on, reason, updated FROM debits WHERE creditor = $1 AND state = 'returned' ORDER BY outcome_on, updated, id",
        )
        .bind(creditor)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| {
                let on: Option<String> = r.get(3);
                (
                    r.get(0),
                    r.get(1),
                    r.get(2),
                    on.unwrap_or_default(),
                    r.get(4),
                    r.get(5),
                )
            })
            .collect())
    }

    /// The current payout accounts not verified yet, oldest entry first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn unverified_payout_accounts(
        &self,
        creditor: &str,
    ) -> Result<Vec<Unverified>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT account, seq, name, entered_by, entered FROM payout_accounts WHERE creditor = $1 AND ended IS NULL AND verified IS NULL ORDER BY entered, account",
        )
        .bind(creditor)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
            .collect())
    }

    /// The deliveries that failed, oldest failure first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn failed_deliveries(&self, creditor: &str) -> Result<Vec<Failed>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT number, account, reason, updated FROM deliveries WHERE creditor = $1 AND status = 'failed' ORDER BY updated, number",
        )
        .bind(creditor)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
            .collect())
    }
}
