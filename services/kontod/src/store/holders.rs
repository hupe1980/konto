//! What engines stated about an account's holder, and which statement is in use.

use serde_json::Value;
use sqlx::Row;

use super::{Store, log};

/// An engine's statement as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementRow {
    /// The engine.
    pub engine: String,
    /// Its reference for the statement.
    pub reference: String,
    /// The contract account.
    pub account: String,
    /// The holder's id at the engine.
    pub holder: String,
    /// The day it applies from.
    pub valid_from: String,
    /// The digest of the document as received.
    pub digest: String,
    /// The buyer it makes, as JSON.
    pub body: String,
    /// The delivery it asks for, as JSON.
    pub delivery: String,
    /// The contracts it names, as a JSON list.
    pub contracts: String,
    /// The `account-holder@1` document as received, to send a change made in konto back.
    pub document: String,
}

/// What a statement means for the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Bills go to it.
    Now,
    /// Its day is ahead.
    Later,
    /// A later one is in use.
    Outdated,
    /// Another holder id leads the account.
    OtherHolder,
}

/// How a hand-over ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// Stored now, or known with the same content.
    Stored {
        /// What it means now.
        means: Use,
        /// Whether it was known.
        replayed: bool,
    },
    /// Its reference is known with other content.
    Changed,
    /// The account was erased.
    Erased,
}

/// How often a statement is stored anew when other instances store first.
const MAX_ATTEMPTS: u32 = 8;

type Tx<'a> = sqlx::Transaction<'a, sqlx::Any>;

/// The statement in use: the leading holder id, its day and its position.
struct InUse {
    lead: Option<String>,
    since: Option<String>,
    stated: i64,
}

async fn in_use(
    tx: &mut Tx<'_>,
    creditor: &str,
    account: &str,
) -> Result<Option<InUse>, sqlx::Error> {
    let row =
        sqlx::query("SELECT lead, since, stated FROM holders WHERE creditor = $1 AND account = $2")
            .bind(creditor)
            .bind(account)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(row.map(|r| InUse {
        lead: r.get(0),
        since: r.get(1),
        stated: r.get::<Option<i64>, _>(2).unwrap_or(0),
    }))
}

/// Put the account's due statement in use: the first one at once, then the leading holder
/// id's latest day that has come, and of one day the last received.
async fn settle(
    tx: &mut Tx<'_>,
    creditor: &str,
    account: &str,
    (today, at): (&str, i64),
) -> Result<(), sqlx::Error> {
    // Writing first takes the lock, so two instances settle one after the other.
    sqlx::query("UPDATE holders SET lead = lead WHERE creditor = $1 AND account = $2")
        .bind(creditor)
        .bind(account)
        .execute(&mut **tx)
        .await?;
    let Some(used) = in_use(tx, creditor, account).await? else {
        let Some(first) = sqlx::query(
            "SELECT engine, holder, valid_from, seq, body, delivery FROM holder_statements WHERE creditor = $1 AND account = $2 ORDER BY seq LIMIT 1"
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&mut **tx)
        .await?
        else {
            return Ok(());
        };
        let body: String = first.get(4);
        sqlx::query("INSERT INTO holders (creditor, account, body, delivery, folded, lead, since, stated) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)")
            .bind(creditor)
            .bind(account)
            .bind(&body)
            .bind(first.get::<String, _>(5))
            .bind(crate::desk::search_key(account, &body))
            .bind(first.get::<String, _>(1))
            .bind(first.get::<String, _>(2))
            .bind(first.get::<i64, _>(3))
            .execute(&mut **tx)
            .await?;
        let actor = format!("engine:{}", first.get::<String, _>(0));
        return log(tx, creditor, account, (&actor, at), "holder", &body).await;
    };
    // A holder a clerk entered is led by the first id an engine states.
    let lead: Option<String> = match used.lead {
        Some(lead) => Some(lead),
        None => sqlx::query(
            "SELECT holder FROM holder_statements WHERE creditor = $1 AND account = $2 ORDER BY seq LIMIT 1",
        )
        .bind(creditor)
        .bind(account)
        .fetch_optional(&mut **tx)
        .await?
        .map(|r| r.get(0)),
    };
    let Some(lead) = lead else { return Ok(()) };
    let due = sqlx::query(
        "SELECT engine, holder, valid_from, seq, body, delivery FROM holder_statements WHERE creditor = $1 AND account = $2 AND holder = $3 AND valid_from <= $4 ORDER BY valid_from DESC, seq DESC LIMIT 1"
    )
    .bind(creditor)
    .bind(account)
    .bind(&lead)
    .bind(today)
    .fetch_optional(&mut **tx)
    .await?;
    let newer = |on: &str, seq: i64| {
        used.since
            .as_deref()
            .is_none_or(|since| (on, seq) > (since, used.stated))
    };
    let Some(due) = due.filter(|r| newer(&r.get::<String, _>(2), r.get(3))) else {
        sqlx::query(
            "UPDATE holders SET lead = $1 WHERE creditor = $2 AND account = $3 AND lead IS NULL",
        )
        .bind(&lead)
        .bind(creditor)
        .bind(account)
        .execute(&mut **tx)
        .await?;
        return Ok(());
    };
    let (body, delivery) = merged(tx, creditor, account, (due.get(4), due.get(5))).await?;
    sqlx::query("UPDATE holders SET body = $1, delivery = $2, folded = $3, lead = $4, since = $5, stated = $6 WHERE creditor = $7 AND account = $8")
        .bind(&body)
        .bind(&delivery)
        .bind(crate::desk::search_key(account, &body))
        .bind(&lead)
        .bind(due.get::<String, _>(2))
        .bind(due.get::<i64, _>(3))
        .bind(creditor)
        .bind(account)
        .execute(&mut **tx)
        .await?;
    let actor = format!("engine:{}", due.get::<String, _>(0));
    log(tx, creditor, account, (&actor, at), "holder", &body).await
}

/// The stated buyer and delivery with what stays of the holder in use: a delivery chosen in
/// konto with its e-mail address, and a Leitweg-ID the statement does not name.
async fn merged(
    tx: &mut Tx<'_>,
    creditor: &str,
    account: &str,
    (body, delivery): (String, String),
) -> Result<(String, String), sqlx::Error> {
    let json = |text: &str| {
        serde_json::from_str::<Value>(text).map_err(|e| sqlx::Error::Decode(Box::new(e)))
    };
    let row =
        sqlx::query("SELECT body, delivery FROM holders WHERE creditor = $1 AND account = $2")
            .bind(creditor)
            .bind(account)
            .fetch_one(&mut **tx)
            .await?;
    let chosen: i64 = sqlx::query(
        "SELECT COUNT(*) FROM account_changes WHERE creditor = $1 AND account = $2 AND kind = 'delivery'",
    )
    .bind(creditor)
    .bind(account)
    .fetch_one(&mut **tx)
    .await?
    .get(0);
    let (old, mut new) = (json(row.get(0))?, json(&body)?);
    let keep = |new: &mut Value, member: &str| {
        if let (Some(value), Some(new)) = (old.get(member), new.as_object_mut()) {
            new.insert(member.to_owned(), value.clone());
        }
    };
    if new.get("leitweg_id").is_none() {
        keep(&mut new, "leitweg_id");
    }
    if chosen == 0 {
        return Ok((new.to_string(), delivery));
    }
    if let Some(new) = new.as_object_mut() {
        new.remove("electronic_address");
    }
    keep(&mut new, "electronic_address");
    Ok((new.to_string(), row.get(1)))
}

impl Store {
    /// Keep an engine's statement and put it in use when it is due.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn keep_statement(
        &self,
        creditor: &str,
        s: &StatementRow,
        now: (&str, i64),
    ) -> Result<Kept, sqlx::Error> {
        // The writer lock orders this against an erasure, which holds it while it deletes.
        let _writer = self.outbox.writer().await;
        let mut attempt = 1;
        loop {
            match self.try_keep(creditor, s, now).await {
                // Another instance took the next position first.
                Err(sqlx::Error::Database(e))
                    if e.is_unique_violation() && attempt < MAX_ATTEMPTS =>
                {
                    attempt += 1;
                }
                done => return done,
            }
        }
    }

    async fn try_keep(
        &self,
        creditor: &str,
        s: &StatementRow,
        now: (&str, i64),
    ) -> Result<Kept, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let new = sqlx::query("INSERT INTO holder_statements (creditor, engine, reference, account, seq, holder, valid_from, digest, body, delivery, contracts, document) SELECT $1, $2, $3, $4, COALESCE(MAX(seq), 0) + 1, $5, $6, $7, $8, $9, $10, $11 FROM holder_statements WHERE creditor = $1 AND account = $4 ON CONFLICT (creditor, engine, reference) DO NOTHING")
            .bind(creditor)
            .bind(&s.engine)
            .bind(&s.reference)
            .bind(&s.account)
            .bind(&s.holder)
            .bind(&s.valid_from)
            .bind(&s.digest)
            .bind(&s.body)
            .bind(&s.delivery)
            .bind(&s.contracts)
            .bind(&s.document)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        let erased: i64 =
            sqlx::query("SELECT COUNT(*) FROM erasures WHERE creditor = $1 AND account = $2")
                .bind(creditor)
                .bind(&s.account)
                .fetch_one(&mut *tx)
                .await?
                .get(0);
        if erased > 0 {
            return Ok(Kept::Erased);
        }
        let known = sqlx::query("SELECT digest, account, seq FROM holder_statements WHERE creditor = $1 AND engine = $2 AND reference = $3")
            .bind(creditor)
            .bind(&s.engine)
            .bind(&s.reference)
            .fetch_one(&mut *tx)
            .await?;
        if known.get::<String, _>(0) != s.digest || known.get::<String, _>(1) != s.account {
            return Ok(Kept::Changed);
        }
        settle(&mut tx, creditor, &s.account, now).await?;
        let used = in_use(&mut tx, creditor, &s.account).await?;
        tx.commit().await?;
        let seq: i64 = known.get(2);
        let means = match used {
            Some(u) if u.lead.as_deref() != Some(&s.holder) => Use::OtherHolder,
            Some(u) if u.stated == seq => Use::Now,
            Some(u)
                if u.since
                    .as_deref()
                    .is_some_and(|since| (since, u.stated) > (s.valid_from.as_str(), seq)) =>
            {
                Use::Outdated
            }
            _ => Use::Later,
        };
        Ok(Kept::Stored {
            means,
            replayed: new == 0,
        })
    }

    /// Put the account's due statement in use, when there is one that is not.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn settle_holder(
        &self,
        creditor: &str,
        account: &str,
        (today, at): (&str, i64),
    ) -> Result<(), sqlx::Error> {
        let due = sqlx::query("SELECT 1 FROM holder_statements s JOIN holders h ON h.creditor = s.creditor AND h.account = s.account WHERE s.creditor = $1 AND s.account = $2 AND s.holder = h.lead AND s.valid_from <= $3 AND (h.since IS NULL OR s.valid_from > h.since OR (s.valid_from = h.since AND s.seq > h.stated)) LIMIT 1")
            .bind(creditor)
            .bind(account)
            .bind(today)
            .fetch_optional(&self.pool)
            .await?;
        if due.is_none() {
            return Ok(());
        }
        let _writer = self.outbox.writer().await;
        let mut tx = self.pool.begin().await?;
        settle(&mut tx, creditor, account, (today, at)).await?;
        tx.commit().await
    }

    /// The statement in use, `(holder id, valid from)`, unless a clerk has corrected it since,
    /// and the leading holder's next one, `(valid from, buyer)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn stated(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<(Option<(String, String)>, Option<(String, String)>), sqlx::Error> {
        let used = sqlx::query("SELECT lead, since, stated FROM holders WHERE creditor = $1 AND account = $2 AND lead IS NOT NULL")
            .bind(creditor)
            .bind(account)
            .fetch_optional(&self.pool)
            .await?;
        let Some(used) = used else {
            return Ok((None, None));
        };
        let (lead, since): (String, Option<String>) = (used.get(0), used.get(1));
        // Of one day the last received counts, so it is the one announced.
        let next = sqlx::query("SELECT valid_from, body FROM holder_statements WHERE creditor = $1 AND account = $2 AND holder = $3 AND valid_from > $4 ORDER BY valid_from, seq DESC LIMIT 1")
            .bind(creditor)
            .bind(account)
            .bind(&lead)
            .bind(since.clone().unwrap_or_default())
            .fetch_optional(&self.pool)
            .await?
            .map(|r| (r.get(0), r.get(1)));
        let engine_last = sqlx::query("SELECT actor FROM account_changes WHERE creditor = $1 AND account = $2 AND kind = 'holder' ORDER BY seq DESC LIMIT 1")
            .bind(creditor)
            .bind(account)
            .fetch_optional(&self.pool)
            .await?
            .is_some_and(|r| r.get::<String, _>(0).starts_with("engine:"));
        let used = since.filter(|_| engine_last).map(|on| (lead, on));
        Ok((used, next))
    }

    /// The contracts of every statement about the account, each a JSON list.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn stated_contracts(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        Self::bodies(
            sqlx::query(
                "SELECT contracts FROM holder_statements WHERE creditor = $1 AND account = $2",
            )
            .bind(creditor)
            .bind(account)
            .fetch_all(&self.pool)
            .await?,
        )
    }
}
