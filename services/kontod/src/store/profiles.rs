//! What the umbrella's events bring and the orders konto hands out: received events, collection
//! terms, products, suspension decisions and orders; and the `Idempotency-Key` records.

use serde::Serialize;
use sqlx::Row;

use super::{Store, int};

/// A product as kept from `product-lifecycle@1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProductRow {
    /// The engine that holds it.
    pub engine: String,
    /// Its id at the engine.
    pub product: String,
    /// konto's account, where the engine named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The contract it is supplied under, where the engine named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// Its TMF637 state.
    pub state: String,
    /// Its sector.
    pub sector: String,
    /// The number a customer sees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    /// The zone of its business dates.
    #[serde(skip)]
    pub zone: String,
    /// The `energy` extension as JSON, unread.
    #[serde(skip)]
    pub energy: Option<String>,
}

/// One suspension decision, with its order when approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuspensionRow {
    /// konto's id of the decision.
    pub id: String,
    /// The contract account.
    pub account: String,
    /// The contract.
    pub contract: String,
    /// The engine.
    pub engine: String,
    /// `approved` or `declined`.
    pub decision: String,
    /// Who decided.
    pub reviewer: String,
    /// Why; kept in konto, never sent.
    pub reason: Option<String>,
    /// The day of the decision.
    pub decided_on: String,
    /// The evidence digest the decision stood on.
    pub evidence: String,
    /// The first day the engine may suspend.
    pub earliest: Option<String>,
    /// The order's reference, when approved.
    pub client_reference: Option<String>,
    /// The reference of the order that lifted it, once lifted.
    pub lifted: Option<String>,
    /// The claims of the contract the decision assessed, as JSON; shown to the engine.
    pub claims: Option<String>,
}

const SUSPENSION_COLUMNS: &str = "id, account, contract, engine, decision, reviewer, reason, decided_on, evidence, earliest, client_reference, lifted, claims";

fn suspension(r: &sqlx::any::AnyRow) -> SuspensionRow {
    SuspensionRow {
        id: r.get(0),
        account: r.get(1),
        contract: r.get(2),
        engine: r.get(3),
        decision: r.get(4),
        reviewer: r.get(5),
        reason: r.get(6),
        decided_on: r.get(7),
        evidence: r.get(8),
        earliest: r.get(9),
        client_reference: r.get(10),
        lifted: r.get(11),
        claims: r.get(12),
    }
}

/// An order konto handed out, and what the engine reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderRow {
    /// The hand-over's reference.
    pub client_reference: String,
    /// The suspension it belongs to.
    pub suspension: String,
    /// The account.
    pub account: String,
    /// The engine it is addressed to.
    pub engine: String,
    /// The `order@1` request as JSON.
    pub body: String,
    /// `issued` until the first outcome, then the profile's state.
    pub state: String,
    /// Whether the state is final.
    pub finished: bool,
    /// The order's reason code, where reported.
    pub reason_code: Option<String>,
    /// The items' outcomes as JSON.
    pub items: String,
    /// The event that last changed it.
    pub last_event: Option<String>,
}

/// What claiming an `Idempotency-Key` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// The key is new: the request runs.
    New,
    /// The same request ran: its stored answer `(status, content type, body)`.
    Done(u16, Option<String>, Option<String>),
    /// The same request is running now.
    Running,
    /// The key was used for another request.
    Other,
}

fn order(r: &sqlx::any::AnyRow) -> OrderRow {
    OrderRow {
        client_reference: r.get(0),
        suspension: r.get(1),
        account: r.get(2),
        engine: r.get(3),
        body: r.get(4),
        state: r.get(5),
        finished: r.get::<i64, _>(6) != 0,
        reason_code: r.get(7),
        items: r.get(8),
        last_event: r.get(9),
    }
}

const ORDER_COLUMNS: &str = "client_reference, suspension, account, engine, body, state, finished, reason_code, items, last_event";

impl Store {
    /// A received event's `(digest, outcome)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn event(
        &self,
        sender: &str,
        source: &str,
        id: &str,
    ) -> Result<Option<(String, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT digest, outcome FROM events WHERE sender = $1 AND source = $2 AND id = $3",
        )
        .bind(sender)
        .bind(source)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }

    /// Record a received event: `(sender, source, id, creditor, type, dataschema, digest,
    /// outcome)`. `false` when another delivery recorded the same triple first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn record_event(&self, e: [&str; 8], received: i64) -> Result<bool, sqlx::Error> {
        let done = sqlx::query("INSERT INTO events (sender, source, id, creditor, type, dataschema, digest, outcome, received) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
            .bind(e[0])
            .bind(e[1])
            .bind(e[2])
            .bind(e[3])
            .bind(e[4])
            .bind(e[5])
            .bind(e[6])
            .bind(e[7])
            .bind(received)
            .execute(&self.pool)
            .await;
        match done {
            Ok(_) => Ok(true),
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Store a contract's collection terms, replacing earlier ones.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_terms(
        &self,
        creditor: &str,
        contract: &str,
        (producer, body, digest): (&str, &str, &str),
        received: i64,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM collection_terms WHERE creditor = $1 AND contract = $2")
            .bind(creditor)
            .bind(contract)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO collection_terms (creditor, contract, producer, body, digest, received) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(creditor)
            .bind(contract)
            .bind(producer)
            .bind(body)
            .bind(digest)
            .bind(received)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// A contract's stored terms: `(producer, body)`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn terms(
        &self,
        creditor: &str,
        contract: &str,
    ) -> Result<Option<(String, String)>, sqlx::Error> {
        let row = sqlx::query(
            "SELECT producer, body FROM collection_terms WHERE creditor = $1 AND contract = $2",
        )
        .bind(creditor)
        .bind(contract)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }

    /// Keep a product as of `updated` (an RFC 3339 instant, compared as text, which orders
    /// the umbrella's UTC instants). `false` when a newer state is already kept.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn put_product(
        &self,
        creditor: &str,
        p: &ProductRow,
        (updated, client_reference): (&str, Option<&str>),
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let stored: Option<String> = sqlx::query(
            "SELECT updated FROM products WHERE creditor = $1 AND engine = $2 AND product = $3",
        )
        .bind(creditor)
        .bind(&p.engine)
        .bind(&p.product)
        .fetch_optional(&mut *tx)
        .await?
        .map(|r| r.get(0));
        if stored.as_deref().is_some_and(|s| s > updated) {
            return Ok(false);
        }
        sqlx::query("DELETE FROM products WHERE creditor = $1 AND engine = $2 AND product = $3")
            .bind(creditor)
            .bind(&p.engine)
            .bind(&p.product)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO products (creditor, engine, product, account, contract, state, sector, number, zone, energy, updated, client_reference) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)")
            .bind(creditor)
            .bind(&p.engine)
            .bind(&p.product)
            .bind(&p.account)
            .bind(&p.contract)
            .bind(&p.state)
            .bind(&p.sector)
            .bind(&p.number)
            .bind(&p.zone)
            .bind(&p.energy)
            .bind(updated)
            .bind(client_reference)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// An account's products.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn products_of(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<ProductRow>, sqlx::Error> {
        let rows = sqlx::query("SELECT engine, product, account, contract, state, sector, number, zone, energy FROM products WHERE creditor = $1 AND account = $2 ORDER BY engine, product")
            .bind(creditor)
            .bind(account)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .iter()
            .map(|r| ProductRow {
                engine: r.get(0),
                product: r.get(1),
                account: r.get(2),
                contract: r.get(3),
                state: r.get(4),
                sector: r.get(5),
                number: r.get(6),
                zone: r.get(7),
                energy: r.get(8),
            })
            .collect())
    }

    /// How many suspensions of `account` were decided on `day`, for the next reference.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn suspensions_on(
        &self,
        creditor: &str,
        account: &str,
        day: &str,
    ) -> Result<i64, sqlx::Error> {
        let row = sqlx::query("SELECT COUNT(*) FROM suspensions WHERE creditor = $1 AND account = $2 AND decided_on = $3")
            .bind(creditor)
            .bind(account)
            .bind(day)
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get(0))
    }

    /// Record a decision and, when approved, its order, in one transaction. `false` when the
    /// id is taken (a concurrent decision): nothing is written.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn decide(
        &self,
        creditor: &str,
        s: &SuspensionRow,
        order: Option<&OrderRow>,
        now: i64,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let inserted = sqlx::query("INSERT INTO suspensions (creditor, id, account, contract, engine, decision, reviewer, reason, decided_on, evidence, earliest, client_reference, lifted, claims, created) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, NULL, $13, $14)")
            .bind(creditor)
            .bind(&s.id)
            .bind(&s.account)
            .bind(&s.contract)
            .bind(&s.engine)
            .bind(&s.decision)
            .bind(&s.reviewer)
            .bind(&s.reason)
            .bind(&s.decided_on)
            .bind(&s.evidence)
            .bind(&s.earliest)
            .bind(&s.client_reference)
            .bind(&s.claims)
            .bind(now)
            .execute(&mut *tx)
            .await;
        match inserted {
            Ok(_) => {}
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => return Ok(false),
            Err(e) => return Err(e),
        }
        if let Some(o) = order {
            insert_order(&mut tx, creditor, o, now).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// One suspension decision.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn suspension(
        &self,
        creditor: &str,
        id: &str,
    ) -> Result<Option<SuspensionRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {SUSPENSION_COLUMNS} FROM suspensions WHERE creditor = $1 AND id = $2"
        )))
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(suspension))
    }

    /// The items of the suspend order `suspend` some resume order already lifts.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn lifted_items(
        &self,
        creditor: &str,
        suspend: &str,
    ) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT item FROM order_lifts WHERE creditor = $1 AND suspend = $2 ORDER BY item",
        )
        .bind(creditor)
        .bind(suspend)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(|r| r.get(0)).collect())
    }

    /// Hand out a resume `order` lifting `items` of the suspend order `suspend`, each item once;
    /// with `closes`, the suspension is marked lifted by it in the same transaction. `false`
    /// when an item is already lifted or the suspension already closed: nothing is written.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn add_resume(
        &self,
        creditor: &str,
        order: &OrderRow,
        (suspend, items): (&str, &[String]),
        closes: bool,
        now: i64,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        for item in items {
            let claimed = sqlx::query("INSERT INTO order_lifts (creditor, suspend, item, resume) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING")
                .bind(creditor)
                .bind(suspend)
                .bind(item)
                .bind(&order.client_reference)
                .execute(&mut *tx)
                .await?;
            if claimed.rows_affected() != 1 {
                return Ok(false);
            }
        }
        if closes {
            let marked = sqlx::query("UPDATE suspensions SET lifted = $1 WHERE creditor = $2 AND id = $3 AND lifted IS NULL")
                .bind(&order.client_reference)
                .bind(creditor)
                .bind(&order.suspension)
                .execute(&mut *tx)
                .await?;
            if marked.rows_affected() != 1 {
                return Ok(false);
            }
        }
        if !items.is_empty() {
            insert_order(&mut tx, creditor, order, now).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The orders of a suspension, oldest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn orders_of(
        &self,
        creditor: &str,
        suspension: &str,
    ) -> Result<Vec<OrderRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {ORDER_COLUMNS} FROM orders WHERE creditor = $1 AND suspension = $2 ORDER BY created, CASE WHEN client_reference LIKE 'konto:suspend/%' THEN 0 ELSE 1 END, client_reference"
        )))
        .bind(creditor)
        .bind(suspension)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(order).collect())
    }

    /// An account's suspension decisions, newest first, each with its orders.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn suspensions_of(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<(SuspensionRow, Vec<OrderRow>)>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {SUSPENSION_COLUMNS} FROM suspensions WHERE creditor = $1 AND account = $2 ORDER BY created DESC, id DESC"
        )))
        .bind(creditor)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let s = suspension(&r);
            let orders = self.orders_of(creditor, &s.id).await?;
            out.push((s, orders));
        }
        Ok(out)
    }

    /// One order.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn order(
        &self,
        creditor: &str,
        client_reference: &str,
    ) -> Result<Option<OrderRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {ORDER_COLUMNS} FROM orders WHERE creditor = $1 AND client_reference = $2"
        )))
        .bind(creditor)
        .bind(client_reference)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(order))
    }

    /// An engine's orders without an outcome yet, oldest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn open_orders(
        &self,
        creditor: &str,
        engine: &str,
        limit: u64,
    ) -> Result<Vec<OrderRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {ORDER_COLUMNS} FROM orders WHERE creditor = $1 AND engine = $2 AND state = 'issued' ORDER BY created, client_reference LIMIT $3"
        )))
        .bind(creditor)
        .bind(engine)
        .bind(int(limit))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(order).collect())
    }

    /// Record an order's reported state, unless it is already finished.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn report_order(
        &self,
        creditor: &str,
        o: &OrderRow,
        now: i64,
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query("UPDATE orders SET state = $1, finished = $2, reason_code = $3, items = $4, updated = $5, last_event = $6 WHERE creditor = $7 AND client_reference = $8 AND finished = 0")
            .bind(&o.state)
            .bind(i64::from(o.finished))
            .bind(&o.reason_code)
            .bind(&o.items)
            .bind(now)
            .bind(&o.last_event)
            .bind(creditor)
            .bind(&o.client_reference)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Claim `(scope, key)` for a request with `fingerprint`; records older than `expired`
    /// are forgotten first, and so is a claim left running since `stale`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn claim(
        &self,
        (scope, key, fingerprint): (&str, &str, &str),
        now: i64,
        (expired, stale): (i64, i64),
    ) -> Result<Claim, sqlx::Error> {
        sqlx::query(
            "DELETE FROM idempotency WHERE created < $1 OR (state = 'running' AND created < $2)",
        )
        .bind(expired)
        .bind(stale)
        .execute(&self.pool)
        .await?;
        let inserted = sqlx::query("INSERT INTO idempotency (scope, key, fingerprint, state, created) VALUES ($1, $2, $3, 'running', $4)")
            .bind(scope)
            .bind(key)
            .bind(fingerprint)
            .bind(now)
            .execute(&self.pool)
            .await;
        match inserted {
            Ok(_) => return Ok(Claim::New),
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => {}
            Err(e) => return Err(e),
        }
        let Some(row) = sqlx::query("SELECT fingerprint, state, status, content_type, body FROM idempotency WHERE scope = $1 AND key = $2")
            .bind(scope)
            .bind(key)
            .fetch_optional(&self.pool)
            .await?
        else {
            // Released between the two statements: the caller may try again.
            return Ok(Claim::Running);
        };
        if row.get::<String, _>(0) != fingerprint {
            return Ok(Claim::Other);
        }
        if row.get::<String, _>(1) == "running" {
            return Ok(Claim::Running);
        }
        let status = u16::try_from(row.get::<i64, _>(2)).unwrap_or(500);
        Ok(Claim::Done(status, row.get(3), row.get(4)))
    }

    /// Keep the answer of a claimed request.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn keep_answer(
        &self,
        (scope, key): (&str, &str),
        status: u16,
        content_type: Option<&str>,
        body: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE idempotency SET state = 'done', status = $1, content_type = $2, body = $3 WHERE scope = $4 AND key = $5")
            .bind(i64::from(status))
            .bind(content_type)
            .bind(body)
            .bind(scope)
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Release a claim whose request failed on the server's side, so it may be sent again.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn release(&self, scope: &str, key: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM idempotency WHERE scope = $1 AND key = $2")
            .bind(scope)
            .bind(key)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

async fn insert_order(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    creditor: &str,
    o: &OrderRow,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO orders (creditor, client_reference, suspension, account, engine, body, state, finished, reason_code, items, created, updated, last_event) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11, $12)")
        .bind(creditor)
        .bind(&o.client_reference)
        .bind(&o.suspension)
        .bind(&o.account)
        .bind(&o.engine)
        .bind(&o.body)
        .bind(&o.state)
        .bind(i64::from(o.finished))
        .bind(&o.reason_code)
        .bind(&o.items)
        .bind(now)
        .bind(&o.last_event)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// A site bound to an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BindingRow {
    /// konto's id of the binding.
    pub id: String,
    /// The account the site belongs to.
    pub account: String,
    /// The engine whose site it is.
    pub engine: String,
    /// The contract, `<producer>:<kind>/<id>`.
    pub contract: String,
    /// The engine's id of the site within the contract.
    pub component: String,
    /// The engine's product an order names.
    pub product: String,
    /// `supply` (the creditor supplies the holder) or `feed-in` (the holder supplies the
    /// creditor, who pays them).
    pub purpose: String,
    /// The site's sector detail, as an object of namespaces, unread.
    #[serde(skip)]
    pub extensions: Option<String>,
    /// When and by whom it was bound.
    pub bound_at: i64,
    /// Who bound it.
    pub bound_by: String,
    /// When it was revoked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<i64>,
    /// Who revoked it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_by: Option<String>,
}

const BINDING_COLUMNS: &str = "id, account, engine, contract, component, product, purpose, extensions, bound_at, bound_by, revoked_at, revoked_by";

fn binding(r: &sqlx::any::AnyRow) -> BindingRow {
    BindingRow {
        id: r.get(0),
        account: r.get(1),
        engine: r.get(2),
        contract: r.get(3),
        component: r.get(4),
        product: r.get(5),
        purpose: r.get(6),
        extensions: r.get(7),
        bound_at: r.get(8),
        bound_by: r.get(9),
        revoked_at: r.get(10),
        revoked_by: r.get(11),
    }
}

/// What binding a site found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bound {
    /// Bound now.
    New(BindingRow),
    /// The same binding was already active.
    Replayed(BindingRow),
    /// The site is actively bound with other content.
    Taken(BindingRow),
}

impl Store {
    /// The active binding of a site, if any.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn active_binding(
        &self,
        creditor: &str,
        engine: &str,
        component: &str,
    ) -> Result<Option<BindingRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {BINDING_COLUMNS} FROM site_bindings WHERE creditor = $1 AND engine = $2 AND component = $3 AND revoked_at IS NULL"
        )))
        .bind(creditor)
        .bind(engine)
        .bind(component)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(binding))
    }

    /// One binding by id, active or revoked.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn binding(
        &self,
        creditor: &str,
        id: &str,
    ) -> Result<Option<BindingRow>, sqlx::Error> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {BINDING_COLUMNS} FROM site_bindings WHERE creditor = $1 AND id = $2"
        )))
        .bind(creditor)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(binding))
    }

    /// An account's bindings, active first, then revoked, newest first.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bindings_of(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<BindingRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {BINDING_COLUMNS} FROM site_bindings WHERE creditor = $1 AND account = $2 ORDER BY (revoked_at IS NULL) DESC, bound_at DESC, component, id"
        )))
        .bind(creditor)
        .bind(account)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(binding).collect())
    }

    /// Bind a site: a replay when the same binding is active, taken when another is.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bind_site(&self, creditor: &str, b: &BindingRow) -> Result<Bound, sqlx::Error> {
        let same = |a: &BindingRow| {
            a.account == b.account
                && a.contract == b.contract
                && a.product == b.product
                && a.purpose == b.purpose
                && a.extensions == b.extensions
        };
        if let Some(active) = self
            .active_binding(creditor, &b.engine, &b.component)
            .await?
        {
            return Ok(if same(&active) {
                Bound::Replayed(active)
            } else {
                Bound::Taken(active)
            });
        }
        let inserted = sqlx::query("INSERT INTO site_bindings (id, creditor, account, engine, contract, component, product, purpose, extensions, bound_at, bound_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)")
            .bind(&b.id)
            .bind(creditor)
            .bind(&b.account)
            .bind(&b.engine)
            .bind(&b.contract)
            .bind(&b.component)
            .bind(&b.product)
            .bind(&b.purpose)
            .bind(&b.extensions)
            .bind(b.bound_at)
            .bind(&b.bound_by)
            .execute(&self.pool)
            .await;
        match inserted {
            Ok(_) => Ok(Bound::New(b.clone())),
            // Bound by a concurrent request between the read and the write.
            Err(sqlx::Error::Database(d)) if d.is_unique_violation() => {
                match self
                    .active_binding(creditor, &b.engine, &b.component)
                    .await?
                {
                    Some(active) if same(&active) => Ok(Bound::Replayed(active)),
                    Some(active) => Ok(Bound::Taken(active)),
                    None => Err(sqlx::Error::Database(d)),
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Revoke a binding; `false` when it was already revoked or does not exist.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn revoke_site(
        &self,
        creditor: &str,
        id: &str,
        (by, at): (&str, i64),
    ) -> Result<bool, sqlx::Error> {
        let done = sqlx::query("UPDATE site_bindings SET revoked_at = $1, revoked_by = $2 WHERE creditor = $3 AND id = $4 AND revoked_at IS NULL")
            .bind(at)
            .bind(by)
            .bind(creditor)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The active bindings of `engine` at `creditor` whose contract or component is
    /// `reference`.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn bindings_matching(
        &self,
        creditor: &str,
        engine: &str,
        reference: &str,
    ) -> Result<Vec<BindingRow>, sqlx::Error> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {BINDING_COLUMNS} FROM site_bindings WHERE creditor = $1 AND engine = $2 AND (contract = $3 OR component = $3) AND revoked_at IS NULL ORDER BY account, component"
        )))
        .bind(creditor)
        .bind(engine)
        .bind(reference)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(binding).collect())
    }

    /// The account's suspensions that are approved and not lifted.
    ///
    /// # Errors
    ///
    /// The database's error.
    pub async fn open_suspensions(
        &self,
        creditor: &str,
        account: &str,
    ) -> Result<Vec<SuspensionRow>, sqlx::Error> {
        Ok(self
            .suspensions_of(creditor, account)
            .await?
            .into_iter()
            .map(|(s, _)| s)
            .filter(|s| s.decision == "approved" && s.lifted.is_none())
            .collect())
    }
}
