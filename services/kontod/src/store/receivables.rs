//! Invoices other systems sealed, as they were handed over.

use sqlx::Row;

use super::{Store, Write, int};

/// An invoice from elsewhere as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivableRow {
    /// Its number.
    pub number: String,
    /// The contract account.
    pub account: String,
    /// Its issue date.
    pub issued: String,
    /// The mandate it announced its debit under.
    pub mandate: Option<String>,
    /// The invoice it cancels.
    pub cancels: Option<String>,
    /// The engine that handed it over; none for a clerk.
    pub engine: Option<String>,
}

pub(super) async fn keep(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    w: &Write,
    row: &ReceivableRow,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO receivables (creditor, number, account, seq, issued, mandate, cancels, engine) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&w.creditor)
    .bind(&row.number)
    .bind(&row.account)
    .bind(int(w.seq))
    .bind(&row.issued)
    .bind(&row.mandate)
    .bind(&row.cancels)
    .bind(&row.engine)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl Store {
    /// The invoices from elsewhere of `account` that announced a debit under `mandate`:
    /// `(number, issued)`, in the order they were booked.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn receivables_naming(
        &self,
        creditor: &str,
        account: &str,
        mandate: &str,
    ) -> Result<Vec<(String, String)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT number, issued FROM receivables WHERE creditor = $1 AND account = $2 AND mandate = $3 ORDER BY seq",
        )
        .bind(creditor)
        .bind(account)
        .bind(mandate)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
    }

    /// Whether `number` is an invoice another system sealed.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn is_receivable(&self, creditor: &str, number: &str) -> Result<bool, sqlx::Error> {
        let row = sqlx::query("SELECT 1 FROM receivables WHERE creditor = $1 AND number = $2")
            .bind(creditor)
            .bind(number)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.is_some())
    }
}
