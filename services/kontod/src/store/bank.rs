//! The bank side: direct debit runs and their debits, bank files and their lines, and
//! ledger imports.

use serde::Serialize;
use sqlx::Row;

use super::{CommitError, Mandate, Store, Write};

/// A confirmed direct debit run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DebitRunRow {
    /// Its id, the review's and the file's `MsgId`.
    pub id: String,
    /// The booking date of the run.
    pub on_date: String,
    /// The collection day (`ReqdColltnDt`).
    pub collection: String,
    /// The file's creation time, stored so the file can be rebuilt byte for byte.
    pub created: String,
    /// Who confirmed it.
    pub confirmed_by: String,
    /// The number of debits.
    pub count: i64,
    /// Their sum.
    pub total: String,
    /// The pain.008 file.
    #[serde(skip)]
    pub file: String,
}

/// One direct debit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DebitRow {
    /// Its id, the debit's end-to-end id.
    pub id: String,
    /// Its run.
    pub run: String,
    /// The account debited.
    pub account: String,
    /// The mandate reference.
    pub mandate: String,
    /// The day the mandate was signed.
    pub signed: String,
    /// `FRST` or `RCUR`.
    pub sequence: String,
    /// The amount.
    pub amount: String,
    /// The IBAN debited.
    pub iban: String,
    /// The account holder's name.
    pub name: String,
    /// The Verwendungszweck.
    pub remittance: String,
    /// The items it cleared, as JSON.
    #[serde(skip)]
    pub cleared: String,
    /// `booked`, `rejected` or `returned`.
    pub state: String,
    /// The day of the bank's outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_on: Option<String>,
    /// The bank's reason code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The bank's return fee.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee: Option<String>,
}

/// What the bank did with a debit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebitOutcome {
    /// The debit.
    pub id: String,
    /// `rejected` (before settlement, pain.002) or `returned` (after, camt).
    pub state: &'static str,
    /// The day.
    pub on: String,
    /// The reason code.
    pub reason: String,
    /// The return fee booked.
    pub fee: String,
}

/// A mandate a return ended: the account pays by transfer from then on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MandateEnd {
    /// The account.
    pub account: String,
    /// The mandate's reference.
    pub reference: String,
    /// The returned debit.
    pub debit: String,
    /// The return's reason code.
    pub reason: String,
}

/// A bank file, once read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BankFile {
    /// The bank's message id.
    pub message: String,
    /// `camt.053`, `camt.054` or `pain.002`.
    pub kind: String,
    /// SHA-256 of the file.
    pub digest: String,
    /// How many lines it held.
    pub lines: i64,
}

/// One bank line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineRow {
    /// Its id, derived from the bank's reference.
    pub id: String,
    /// The file's message id.
    pub file: String,
    /// The booking day.
    pub booked: String,
    /// The signed amount: positive is money in.
    pub amount: String,
    /// The counterparty's IBAN.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iban: Option<String>,
    /// The counterparty's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The Verwendungszweck.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remittance: Option<String>,
    /// The end-to-end id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_to_end: Option<String>,
    /// The mandate reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mandate: Option<String>,
    /// The return or rejection reason code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The bank's charges on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee: Option<String>,
    /// `booked`, `open` or `dismissed`.
    pub state: String,
    /// What konto made of it: `payment:…`, `debit:…`, `debit-return:…`, `payout:…`,
    /// `payout-return:…` or `run:…`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The account it was booked to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The rule that matched it: `end_to_end`, `batch`, `mandate`, `remittance`, `iban` or
    /// `clerk`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// Why it is open, or why a clerk dismissed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Who decided an open line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
}

/// An import as written: its proof and the mandates it brings, each with the day the
/// earlier system first collected under it.
pub type Imported = (ImportRow, Vec<(Mandate, Option<String>)>);

/// A ledger import, as proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportRow {
    /// Its id.
    pub id: String,
    /// The booking day.
    pub on_date: String,
    /// How many accounts.
    pub accounts: i64,
    /// How many open items.
    pub items: i64,
    /// The proven total.
    pub total: String,
    /// SHA-256 of the import as sent.
    pub digest: String,
    /// Who imported it.
    pub imported_by: String,
}

const RUN_COLUMNS: &str = "id, on_date, collection, created, confirmed_by, count, total, file";
const DEBIT_COLUMNS: &str = "id, run, account, mandate, signed, sequence, amount, iban, name, remittance, cleared, state, outcome_on, reason, fee";
const LINE_COLUMNS: &str = "id, file, booked, amount, iban, name, remittance, end_to_end, mandate, reason, fee, state, target, account, rule, note, decided_by";

fn debit(r: &sqlx::any::AnyRow) -> DebitRow {
    DebitRow {
        id: r.get(0),
        run: r.get(1),
        account: r.get(2),
        mandate: r.get(3),
        signed: r.get(4),
        sequence: r.get(5),
        amount: r.get(6),
        iban: r.get(7),
        name: r.get(8),
        remittance: r.get(9),
        cleared: r.get(10),
        state: r.get(11),
        outcome_on: r.get(12),
        reason: r.get(13),
        fee: r.get(14),
    }
}

fn line(r: &sqlx::any::AnyRow) -> LineRow {
    LineRow {
        id: r.get(0),
        file: r.get(1),
        booked: r.get(2),
        amount: r.get(3),
        iban: r.get(4),
        name: r.get(5),
        remittance: r.get(6),
        end_to_end: r.get(7),
        mandate: r.get(8),
        reason: r.get(9),
        fee: r.get(10),
        state: r.get(11),
        target: r.get(12),
        account: r.get(13),
        rule: r.get(14),
        note: r.get(15),
        decided_by: r.get(16),
    }
}

impl Store {
    /// A debit run.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn debit_run(
        &self,
        creditor: &str,
        id: &str,
    ) -> Result<Option<DebitRunRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {RUN_COLUMNS} FROM debit_runs WHERE creditor = $1 AND id = $2"
        )))
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| DebitRunRow {
            id: r.get(0),
            on_date: r.get(1),
            collection: r.get(2),
            created: r.get(3),
            confirmed_by: r.get(4),
            count: r.get(5),
            total: r.get(6),
            file: r.get(7),
        }))
    }

    /// Whether a payout run of this id exists.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn is_payout_run(&self, creditor: &str, id: &str) -> Result<bool, sqlx::Error> {
        Ok(
            sqlx::query("SELECT 1 FROM payout_runs WHERE creditor = $1 AND id = $2")
                .bind(creditor)
                .bind(id)
                .fetch_optional(&self.pool)
                .await?
                .is_some(),
        )
    }

    /// The debits of a run, or of an account, in id order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn debits(
        &self,
        creditor: &str,
        (run, account): (Option<&str>, Option<&str>),
    ) -> Result<Vec<DebitRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {DEBIT_COLUMNS} FROM debits WHERE creditor = $1 AND ($2 IS NULL OR run = $2) AND ($3 IS NULL OR account = $3) ORDER BY id"
        )))
        .bind(creditor)
        .bind(run)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(debit).collect())
    }

    /// One debit.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn debit(&self, creditor: &str, id: &str) -> Result<Option<DebitRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {DEBIT_COLUMNS} FROM debits WHERE creditor = $1 AND id = $2"
        )))
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(debit))
    }

    /// The account's next announced debit: confirmed, not rejected or returned, its
    /// collection day not passed. `(collection day, amount, IBAN)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn announced_debit(
        &self,
        creditor: &str,
        account: &str,
        today: &str,
    ) -> Result<Option<(String, String, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT r.collection, d.amount, d.iban FROM debits d JOIN debit_runs r ON r.creditor = d.creditor AND r.id = d.run WHERE d.creditor = $1 AND d.account = $2 AND d.state = 'booked' AND r.collection >= $3 ORDER BY r.collection, d.id LIMIT 1",
        )
        .bind(creditor)
        .bind(account)
        .bind(today)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1), r.get(2))))
    }

    /// The account's latest debit the bank rejected or returned:
    /// `(debit, day, reason, fee)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn last_return(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<(String, String, String, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, outcome_on, reason, fee FROM debits WHERE creditor = $1 AND account = $2 AND state IN ('returned', 'rejected') ORDER BY outcome_on DESC, updated DESC, id DESC LIMIT 1",
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1), r.get(2), r.get(3))))
    }

    /// The account's mandate a return ended last: `(reference, ended at, reason)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn ended_by_return(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Option<(String, i64, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT reference, ended, end_reason FROM mandates WHERE creditor = $1 AND account = $2 AND end_reason IS NOT NULL ORDER BY ended DESC LIMIT 1",
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1), r.get(2))))
    }

    /// Whether a mandate was used: a debit under it the bank did not reject, or the
    /// earlier system's word at import. An unused mandate collects with `FRST`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn mandate_used(&self, creditor: &str, reference: &str) -> Result<bool, sqlx::Error> {
        let row = sqlx::query(
            "SELECT 1 FROM mandates WHERE creditor = $1 AND reference = $2 AND used IS NOT NULL UNION ALL SELECT 1 FROM debits WHERE creditor = $1 AND mandate = $2 AND state <> 'rejected'",
        )
        .bind(creditor)
        .bind(reference)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// The current mandates, in account order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn current_mandates(&self, creditor: &str) -> Result<Vec<Mandate>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT reference, account, iban, account_holder, signed, channel, text, issued_by, issued FROM mandates WHERE creditor = $1 AND ended IS NULL ORDER BY account",
        )
        .bind(creditor)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| Mandate {
                reference: r.get(0),
                account: r.get(1),
                iban: r.get(2),
                account_holder: r.get(3),
                signed: r.get(4),
                channel: r.get(5),
                text: r.get(6),
                issued_by: r.get(7),
                issued: r.get(8),
            })
            .collect())
    }

    /// The account of a mandate, current or ended.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn mandate_account(
        &self,
        creditor: &str,
        reference: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let row =
            sqlx::query("SELECT account FROM mandates WHERE creditor = $1 AND reference = $2")
                .bind(creditor)
                .bind(reference)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// The accounts that pay from or are paid to `iban`: by a current mandate or payout
    /// account.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn accounts_of_iban(
        &self,
        creditor: &str,
        iban: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT account FROM mandates WHERE creditor = $1 AND iban = $2 AND ended IS NULL UNION SELECT account FROM payout_accounts WHERE creditor = $1 AND iban = $2 AND ended IS NULL ORDER BY 1",
        )
        .bind(creditor)
        .bind(iban)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| r.get(0)).collect())
    }

    /// The account of a bill, whoever sealed it.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bill_account(
        &self,
        creditor: &str,
        number: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let row = sqlx::query("SELECT account FROM bills WHERE creditor = $1 AND number = $2 UNION ALL SELECT account FROM receivables WHERE creditor = $1 AND number = $2")
            .bind(creditor)
            .bind(number)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get(0)))
    }

    /// Whether `account` is known: it has a holder or a bill.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn account_known(&self, creditor: &str, account: &str) -> Result<bool, sqlx::Error> {
        let row = sqlx::query(
            "SELECT 1 FROM holders WHERE creditor = $1 AND account = $2 UNION ALL SELECT 1 FROM bills WHERE creditor = $1 AND account = $2",
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// A bank file read before, by its message id.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bank_file(
        &self,
        creditor: &str,
        message: &str,
    ) -> Result<Option<BankFile>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT message, kind, digest, lines FROM bank_files WHERE creditor = $1 AND message = $2",
        )
        .bind(creditor)
        .bind(message)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| BankFile {
            message: r.get(0),
            kind: r.get(1),
            digest: r.get(2),
            lines: r.get(3),
        }))
    }

    /// Record a file as read, once all its lines are.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_bank_file(
        &self,
        creditor: &str,
        file: &BankFile,
        (actor, at): (&str, i64),
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO bank_files (creditor, message, kind, digest, lines, received_by, received) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING",
        )
        .bind(creditor)
        .bind(&file.message)
        .bind(&file.kind)
        .bind(&file.digest)
        .bind(file.lines)
        .bind(actor)
        .bind(at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// One bank line.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bank_line(
        &self,
        creditor: &str,
        id: &str,
    ) -> Result<Option<LineRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {LINE_COLUMNS} FROM bank_lines WHERE creditor = $1 AND id = $2"
        )))
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(line))
    }

    /// The booked line that `target` names, such as `payment:bank-…`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn line_of(
        &self,
        creditor: &str,
        target: &str,
    ) -> Result<Option<LineRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {LINE_COLUMNS} FROM bank_lines WHERE creditor = $1 AND target = $2 AND state = 'booked'"
        )))
        .bind(creditor)
        .bind(target)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(line))
    }

    /// The transfers booked as payments that a return of `amount` (negative) may take back:
    /// by the transfer's end-to-end id, or else from `iban`. At most five, newest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn returnable(
        &self,
        creditor: &str,
        (end_to_end, iban): (Option<&str>, Option<&str>),
        amount: &str,
    ) -> Result<Vec<LineRow>, sqlx::Error> {
        let paid = amount.strip_prefix('-').unwrap_or(amount);
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {LINE_COLUMNS} FROM bank_lines WHERE creditor = $1 AND state = 'booked' AND target LIKE 'payment:%' AND amount = $2 AND (end_to_end = $3 OR iban = $4) ORDER BY booked DESC, id LIMIT 5"
        )))
        .bind(creditor)
        .bind(paid)
        .bind(end_to_end)
        .bind(iban)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(line).collect())
    }

    /// The bank lines in `state`, or all, newest booking day first, at most `limit`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bank_lines(
        &self,
        creditor: &str,
        state: Option<&str>,
        limit: i64,
    ) -> Result<Vec<LineRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {LINE_COLUMNS} FROM bank_lines WHERE creditor = $1 AND ($2 IS NULL OR state = $2) ORDER BY booked DESC, id LIMIT $3"
        )))
        .bind(creditor)
        .bind(state)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(line).collect())
    }

    /// The booking days of the bank lines naming debit run `run`: as a batch (`run:`) or as
    /// one of its debits (`debit:`), with the debits named.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn run_lines(
        &self,
        creditor: &str,
        run: &str,
    ) -> Result<Vec<(String, String)>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT target, booked FROM bank_lines WHERE creditor = $1 AND state = 'booked' AND (target = $2 OR target LIKE $3) ORDER BY booked",
        )
        .bind(creditor)
        .bind(format!("run:{run}"))
        .bind(format!("debit:{run}-%"))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
    }

    /// Store a line that books nothing; false when a line of this id is stored already.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_bank_line(
        &self,
        creditor: &str,
        row: &LineRow,
        at: i64,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let done = insert_line(&mut tx, creditor, row, at).await?;
        tx.commit().await?;
        Ok(done)
    }

    /// Dismiss an open line with the clerk's reason; false when it is not open.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn dismiss_bank_line(
        &self,
        creditor: &str,
        id: &str,
        note: &str,
        (actor, at): (&str, i64),
    ) -> Result<bool, sqlx::Error> {
        Ok(sqlx::query(
            "UPDATE bank_lines SET state = 'dismissed', note = $1, decided_by = $2, updated = $3 WHERE creditor = $4 AND id = $5 AND state = 'open'",
        )
        .bind(note)
        .bind(actor)
        .bind(at)
        .bind(creditor)
        .bind(id)
        .execute(&self.pool)
        .await?
        .rows_affected()
            == 1)
    }

    /// An import, by id.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn import(&self, creditor: &str, id: &str) -> Result<Option<ImportRow>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT id, on_date, accounts, items, total, digest, imported_by FROM imports WHERE creditor = $1 AND id = $2",
        )
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| ImportRow {
            id: r.get(0),
            on_date: r.get(1),
            accounts: r.get(2),
            items: r.get(3),
            total: r.get(4),
            digest: r.get(5),
            imported_by: r.get(6),
        }))
    }
}

async fn insert_line(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    l: &LineRow,
    at: i64,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "INSERT INTO bank_lines (creditor, id, file, booked, amount, iban, name, remittance, end_to_end, mandate, reason, fee, state, target, account, rule, note, decided_by, updated) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19) ON CONFLICT DO NOTHING",
    )
    .bind(creditor)
    .bind(&l.id)
    .bind(&l.file)
    .bind(&l.booked)
    .bind(&l.amount)
    .bind(&l.iban)
    .bind(&l.name)
    .bind(&l.remittance)
    .bind(&l.end_to_end)
    .bind(&l.mandate)
    .bind(&l.reason)
    .bind(&l.fee)
    .bind(&l.state)
    .bind(&l.target)
    .bind(&l.account)
    .bind(&l.rule)
    .bind(&l.note)
    .bind(&l.decided_by)
    .bind(at)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1)
}

async fn keep_run(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    (run, debits): &(DebitRunRow, Vec<DebitRow>),
    at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO debit_runs (creditor, id, on_date, collection, created, confirmed_by, count, total, file) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(creditor)
    .bind(&run.id)
    .bind(&run.on_date)
    .bind(&run.collection)
    .bind(&run.created)
    .bind(&run.confirmed_by)
    .bind(run.count)
    .bind(&run.total)
    .bind(&run.file)
    .execute(&mut **tx)
    .await?;
    for d in debits {
        sqlx::query(
            "INSERT INTO debits (creditor, id, run, account, mandate, signed, sequence, amount, iban, name, remittance, cleared, state, updated) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, 'booked', $13)",
        )
        .bind(creditor)
        .bind(&d.id)
        .bind(&d.run)
        .bind(&d.account)
        .bind(&d.mandate)
        .bind(&d.signed)
        .bind(&d.sequence)
        .bind(&d.amount)
        .bind(&d.iban)
        .bind(&d.name)
        .bind(&d.remittance)
        .bind(&d.cleared)
        .bind(at)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn keep_import(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    (import, mandates): &Imported,
    at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO imports (creditor, id, on_date, accounts, items, total, digest, imported_by, imported) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(creditor)
    .bind(&import.id)
    .bind(&import.on_date)
    .bind(import.accounts)
    .bind(import.items)
    .bind(&import.total)
    .bind(&import.digest)
    .bind(&import.imported_by)
    .bind(at)
    .execute(&mut **tx)
    .await?;
    for (m, used) in mandates {
        sqlx::query(
            "INSERT INTO mandates (creditor, reference, account, iban, account_holder, signed, channel, text, issued_by, issued, used) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(creditor)
        .bind(&m.reference)
        .bind(&m.account)
        .bind(&m.iban)
        .bind(&m.account_holder)
        .bind(&m.signed)
        .bind(&m.channel)
        .bind(&m.text)
        .bind(&m.issued_by)
        .bind(m.issued)
        .bind(used)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// A command's bank-side rows, in its transaction.
pub(super) async fn keep(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    w: &Write,
) -> Result<(), CommitError> {
    let unique = |e: sqlx::Error| match e.as_database_error() {
        Some(d) if d.is_unique_violation() => CommitError::Conflict,
        _ => CommitError::Database(e),
    };
    if let Some(run) = &w.debit_run {
        keep_run(tx, &w.creditor, run, w.at).await.map_err(unique)?;
    }
    if let Some(o) = &w.debit_outcome {
        let done = sqlx::query(
            "UPDATE debits SET state = $1, outcome_on = $2, reason = $3, fee = $4, updated = $5 WHERE creditor = $6 AND id = $7 AND state = 'booked'",
        )
        .bind(o.state)
        .bind(&o.on)
        .bind(&o.reason)
        .bind(&o.fee)
        .bind(w.at)
        .bind(&w.creditor)
        .bind(&o.id)
        .execute(&mut **tx)
        .await
        .map_err(CommitError::Database)?
        .rows_affected();
        if done != 1 {
            return Err(CommitError::Conflict);
        }
    }
    if let Some(l) = &w.bank_line {
        // A line a clerk decides was stored open, one a clerk reopens was booked; any other is
        // new.
        let stored = if l.state == "open" && l.decided_by.is_some() {
            sqlx::query(
                "UPDATE bank_lines SET state = 'open', target = NULL, account = NULL, rule = NULL, note = $1, decided_by = $2, updated = $3 WHERE creditor = $4 AND id = $5 AND state = 'booked'",
            )
            .bind(&l.note)
            .bind(&l.decided_by)
            .bind(w.at)
            .bind(&w.creditor)
            .bind(&l.id)
            .execute(&mut **tx)
            .await
            .map_err(CommitError::Database)?
            .rows_affected()
                == 1
        } else if l.decided_by.is_some() {
            sqlx::query(
                "UPDATE bank_lines SET state = $1, target = $2, account = $3, rule = $4, decided_by = $5, updated = $6 WHERE creditor = $7 AND id = $8 AND state = 'open'",
            )
            .bind(&l.state)
            .bind(&l.target)
            .bind(&l.account)
            .bind(&l.rule)
            .bind(&l.decided_by)
            .bind(w.at)
            .bind(&w.creditor)
            .bind(&l.id)
            .execute(&mut **tx)
            .await
            .map_err(CommitError::Database)?
            .rows_affected()
                == 1
        } else {
            insert_line(tx, &w.creditor, l, w.at)
                .await
                .map_err(CommitError::Database)?
        };
        if !stored {
            return Err(CommitError::Conflict);
        }
    }
    if let Some(import) = &w.import {
        keep_import(tx, &w.creditor, import, w.at)
            .await
            .map_err(unique)?;
    }
    if let Some(end) = &w.mandate_end {
        end_mandate(tx, w, end).await?;
    }
    Ok(())
}

/// End a mandate a return proved unusable. The caller saw it current; if another change
/// ended it meanwhile, the booking is a conflict and is decided again.
async fn end_mandate(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    w: &Write,
    end: &MandateEnd,
) -> Result<(), CommitError> {
    let done = sqlx::query(
        "UPDATE mandates SET ended = $1, ended_by = $2, end_reason = $3 WHERE creditor = $4 AND account = $5 AND reference = $6 AND ended IS NULL",
    )
    .bind(w.at)
    .bind(&w.actor)
    .bind(&end.reason)
    .bind(&w.creditor)
    .bind(&end.account)
    .bind(&end.reference)
    .execute(&mut **tx)
    .await
    .map_err(CommitError::Database)?
    .rows_affected();
    if done != 1 {
        return Err(CommitError::Conflict);
    }
    let change = serde_json::json!({
        "method": "transfer",
        "ended": end.reference,
        "debit": end.debit,
        "reason": end.reason,
    });
    super::log(
        tx,
        &w.creditor,
        &end.account,
        (&w.actor, w.at),
        "payment",
        &change.to_string(),
    )
    .await
    .map_err(CommitError::Database)
}
