//! The schema, one migration at a time: each in its own transaction with the record of its
//! version, refused when the database belongs to another schema line or a newer version.
//! Portable SQL through `sqlx::AnyPool`, so one statement list runs on SQLite and PostgreSQL.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use sqlx::any::{AnyPoolOptions, install_default_drivers};
use sqlx::{AnyConnection, AnyPool, Row};

/// An opened database: its pool, and for an in-memory SQLite database the connection that
/// keeps it alive. Clones share both; drop the last one to drop an in-memory database.
#[derive(Clone)]
pub struct Database {
    /// The pool every query runs on.
    pub pool: AnyPool,
    // SQLite drops an in-memory database with its last connection, and a pool closes its
    // connections when they idle or a request is cancelled mid-query: this one never is.
    keeper: Option<Arc<Mutex<AnyConnection>>>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database")
            .field("pool", &self.pool)
            .field("in_memory", &self.keeper.is_some())
            .finish()
    }
}

/// Connect to `url` (`sqlite:` or `postgres:`) and bring it to the last of `migrations`.
///
/// # Errors
/// An [`OpenError`]: the database's error, a failed migration (rolled back), a database of
/// another schema line, or one a newer version has migrated.
pub async fn open(url: &str, migrations: &[Migration]) -> Result<Database, OpenError> {
    install_default_drivers();
    let sqlite = url.starts_with("sqlite:");
    // `:memory:` is a new database on every connection the pool opens. The `memdb` VFS
    // shares one named `/…` database among all connections of the process instead.
    let named;
    let url = if matches!(url, "sqlite::memory:" | "sqlite://:memory:") {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        named = format!(
            "sqlite:/konto-memory-{}-{}?vfs=memdb&mode=rwc",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        named.as_str()
    } else {
        url
    };
    let memory = sqlite && url.contains("vfs=memdb");
    // SQLite serialises writers anyway.
    let pool = AnyPoolOptions::new()
        .max_connections(if sqlite { 1 } else { 8 })
        .connect(url)
        .await?;
    migrate(&pool, migrations).await?;
    // A memdb database ends with its last connection: one taken out of the pool holds it.
    let keeper = if memory {
        Some(Arc::new(Mutex::new(pool.acquire().await?.detach())))
    } else {
        None
    };
    Ok(Database { pool, keeper })
}

/// One step of the schema: its statements, applied together in one transaction with the
/// record of its version.
pub struct Migration {
    /// What it does, recorded with it.
    pub name: &'static str,
    /// The statements, in order.
    pub statements: &'static [&'static str],
}

/// The record of applied migrations; never part of a migration itself.
const MIGRATIONS_TABLE: &str =
    "CREATE TABLE IF NOT EXISTS schema_migrations (version BIGINT PRIMARY KEY, name TEXT NOT NULL)";

/// Why the database cannot be used.
#[derive(Debug)]
pub enum OpenError {
    /// The database refused or could not be reached.
    Database(sqlx::Error),
    /// The database holds a schema this service does not continue, such as an older
    /// baseline. It is recreated.
    Foreign {
        /// The recorded migration that is not this service's.
        found: String,
    },
    /// A newer version has migrated the database; this one does not know its schema.
    Newer {
        /// The database's schema version.
        found: i64,
        /// The newest this service knows.
        known: i64,
    },
    /// A migration failed; it was rolled back and the database is at the version before.
    Migration {
        /// The version that failed.
        version: i64,
        /// The database's error.
        error: sqlx::Error,
    },
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(e) => write!(f, "Datenbank nicht erreichbar: {e}"),
            Self::Foreign { found } => write!(
                f,
                "Die Datenbank stammt von einer älteren Version dieses Dienstes (Schema „{found}“); bitte neu anlegen."
            ),
            Self::Newer { found, known } => write!(
                f,
                "Die Datenbank hat das Schema {found}, dieser Dienst kennt höchstens {known}: bitte die neuere Version verwenden."
            ),
            Self::Migration { version, error } => write!(
                f,
                "Schema-Migration {version} ist fehlgeschlagen und wurde zurückgenommen: {error}"
            ),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<sqlx::Error> for OpenError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

/// The database's schema version: 0 before the first migration.
///
/// # Errors
/// The database's error, also when no migration ever ran.
pub async fn version(pool: &AnyPool) -> Result<i64, sqlx::Error> {
    let row = sqlx::query("SELECT COALESCE(MAX(version), 0) FROM schema_migrations")
        .fetch_one(pool)
        .await?;
    Ok(row.get(0))
}

/// Bring the database to the last of `migrations`, each in its own transaction. Another
/// instance migrating at the same moment records the same version first; this one then
/// finds it applied and goes on. A database ahead of `migrations` is refused untouched.
///
/// # Errors
/// An [`OpenError`]: the database's error, a failed migration, another schema line or a
/// newer version.
pub async fn migrate(pool: &AnyPool, migrations: &[Migration]) -> Result<i64, OpenError> {
    sqlx::query(MIGRATIONS_TABLE).execute(pool).await?;
    let known = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    let found = version(pool).await?;
    if found > known {
        return Err(OpenError::Newer { found, known });
    }
    let recorded = sqlx::query("SELECT version, name FROM schema_migrations ORDER BY version")
        .fetch_all(pool)
        .await?;
    for row in recorded {
        let (number, name): (i64, String) = (row.get(0), row.get(1));
        let ours = usize::try_from(number - 1)
            .ok()
            .and_then(|i| migrations.get(i))
            .is_some_and(|m| m.name == name);
        if !ours {
            return Err(OpenError::Foreign { found: name });
        }
    }
    for (version_number, migration) in (1..)
        .zip(migrations)
        .skip(usize::try_from(found).unwrap_or(0))
    {
        let applied = async {
            let mut tx = pool.begin().await?;
            // The record first: a concurrent instance waits on it, then fails on the key.
            sqlx::query("INSERT INTO schema_migrations (version, name) VALUES ($1, $2)")
                .bind(version_number)
                .bind(migration.name)
                .execute(&mut *tx)
                .await?;
            for statement in migration.statements {
                sqlx::query(*statement).execute(&mut *tx).await?;
            }
            tx.commit().await
        }
        .await;
        if let Err(error) = applied {
            if version(pool).await? >= version_number {
                continue;
            }
            return Err(OpenError::Migration {
                version: version_number,
                error,
            });
        }
    }
    Ok(version(pool).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_in_memory_database_outlives_its_pooled_connection() {
        let db = open("sqlite::memory:", TWO).await.unwrap();
        sqlx::query("INSERT INTO a (x) VALUES (1)")
            .execute(&db.pool)
            .await
            .unwrap();
        // What a cancelled request or the idle timeout does to the pool's one connection.
        db.pool.acquire().await.unwrap().close().await.unwrap();
        let rows: i64 = sqlx::query("SELECT COUNT(*) FROM a")
            .fetch_one(&db.pool)
            .await
            .unwrap()
            .get(0);
        assert_eq!(rows, 1);
    }

    const TWO: &[Migration] = &[
        Migration {
            name: "first",
            statements: &["CREATE TABLE a (x BIGINT NOT NULL)"],
        },
        Migration {
            name: "second",
            statements: &["ALTER TABLE a ADD COLUMN y TEXT", "CREATE TABLE b (z TEXT)"],
        },
    ];

    async fn pool(dir: &tempfile::TempDir) -> AnyPool {
        install_default_drivers();
        let url = format!("sqlite://{}?mode=rwc", dir.path().join("m.db").display());
        AnyPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap()
    }

    async fn names(pool: &AnyPool) -> Vec<String> {
        sqlx::query("SELECT name FROM schema_migrations ORDER BY version")
            .fetch_all(pool)
            .await
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect()
    }

    #[tokio::test]
    async fn a_database_is_brought_forward_one_migration_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        assert_eq!(migrate(&pool, &TWO[..1]).await.unwrap(), 1);
        sqlx::query("INSERT INTO a (x) VALUES (7)")
            .execute(&pool)
            .await
            .unwrap();
        // A newer version finds version 1 and applies only the second; the data stays.
        assert_eq!(migrate(&pool, TWO).await.unwrap(), 2);
        assert_eq!(
            migrate(&pool, TWO).await.unwrap(),
            2,
            "again is nothing to do"
        );
        let row = sqlx::query("SELECT x, y FROM a")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            (row.get::<i64, _>(0), row.get::<Option<String>, _>(1)),
            (7, None)
        );
        assert_eq!(names(&pool).await, ["first", "second"]);
    }

    #[tokio::test]
    async fn an_older_version_refuses_a_newer_database_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        migrate(&pool, TWO).await.unwrap();
        let refused = migrate(&pool, &TWO[..1]).await.unwrap_err();
        assert!(
            matches!(refused, OpenError::Newer { found: 2, known: 1 }),
            "{refused}"
        );
        assert!(refused.to_string().contains("Schema 2"), "{refused}");
        assert_eq!(names(&pool).await, ["first", "second"]);
    }

    #[tokio::test]
    async fn a_database_of_another_schema_line_is_refused_untouched() {
        const OLD: &[Migration] = &[Migration {
            name: "the tables of an older line",
            statements: &["CREATE TABLE a (x BIGINT NOT NULL)"],
        }];
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        migrate(&pool, OLD).await.unwrap();
        let refused = migrate(&pool, TWO).await.unwrap_err();
        assert!(matches!(refused, OpenError::Foreign { .. }), "{refused}");
        assert!(
            refused.to_string().contains("bitte neu anlegen"),
            "{refused}"
        );
        assert_eq!(names(&pool).await, ["the tables of an older line"]);
    }

    #[tokio::test]
    async fn a_failed_migration_is_rolled_back_whole() {
        const BROKEN: &[Migration] = &[
            Migration {
                name: "first",
                statements: &["CREATE TABLE a (x BIGINT NOT NULL)"],
            },
            Migration {
                name: "broken",
                statements: &["CREATE TABLE half (x TEXT)", "THIS IS NOT SQL"],
            },
        ];
        let dir = tempfile::tempdir().unwrap();
        let pool = pool(&dir).await;
        let failed = migrate(&pool, BROKEN).await.unwrap_err();
        assert!(
            matches!(failed, OpenError::Migration { version: 2, .. }),
            "{failed}"
        );
        assert_eq!(version(&pool).await.unwrap(), 1);
        let half = sqlx::query("SELECT name FROM sqlite_master WHERE name = 'half'")
            .fetch_optional(&pool)
            .await
            .unwrap();
        assert!(half.is_none(), "nothing of the failed migration remains");
    }
}
