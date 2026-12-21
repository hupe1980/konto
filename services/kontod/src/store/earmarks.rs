//! The payment references engines registered for their contracts.

use sqlx::Row;

use super::Store;

/// A reference and the contract its payments are for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceRow {
    /// The ISO 11649 reference in electronic format.
    pub reference: String,
    /// The contract account a payment is booked to.
    pub account: String,
    /// The contract it is for.
    pub contract: String,
}

impl Store {
    /// Register a reference; `false` when it is registered already, as whatever.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_payment_reference(
        &self,
        creditor: &str,
        row: &ReferenceRow,
        at: i64,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query(
            "INSERT INTO payment_references (creditor, reference, account, contract, created) VALUES ($1, $2, $3, $4, $5) ON CONFLICT DO NOTHING",
        )
        .bind(creditor)
        .bind(&row.reference)
        .bind(&row.account)
        .bind(&row.contract)
        .bind(at)
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// A registered reference.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn payment_reference(
        &self,
        creditor: &str,
        reference: &str,
    ) -> Result<Option<ReferenceRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT reference, account, contract FROM payment_references WHERE creditor = $1 AND reference = $2",
        )
        .bind(creditor)
        .bind(reference)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|r| ReferenceRow {
            reference: r.get(0),
            account: r.get(1),
            contract: r.get(2),
        }))
    }

    /// Remove a reference; `false` when there is none.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn delete_payment_reference(
        &self,
        creditor: &str,
        reference: &str,
    ) -> Result<bool, sqlx::Error> {
        let done =
            sqlx::query("DELETE FROM payment_references WHERE creditor = $1 AND reference = $2")
                .bind(creditor)
                .bind(reference)
                .execute(self.pool())
                .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The contracts of `account` that have a reference.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn referenced_contracts(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT DISTINCT contract FROM payment_references WHERE creditor = $1 AND account = $2",
        )
        .bind(creditor)
        .bind(account)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.iter().map(|r| r.get(0)).collect())
    }
}
