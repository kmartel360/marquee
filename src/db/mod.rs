pub mod entities;
pub mod seed;
pub mod settings_store;

use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use migration::{Migrator, MigratorTrait};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection,
    SqlxSqliteConnector, Statement,
    sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use serde::Serialize;
use utoipa::ToSchema;

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum DbEngine {
    Sqlite,
    Postgres,
}

impl DbEngine {
    pub fn from_backend(backend: DatabaseBackend) -> Self {
        match backend {
            DatabaseBackend::Postgres => Self::Postgres,
            _ => Self::Sqlite,
        }
    }
}

pub async fn connect_and_migrate(config: &Config) -> Result<DatabaseConnection> {
    let url = config.resolved_database_url();
    let is_sqlite = url.starts_with("sqlite:");

    let db = if is_sqlite {
        if !url.contains(":memory:") {
            std::fs::create_dir_all(&config.config_dir).with_context(|| {
                format!(
                    "Failed to create CONFIG_DIR at {}",
                    config.config_dir.display()
                )
            })?;
        }

        // Apply WAL, foreign_keys, synchronous, busy_timeout, and read-performance pragmas
        // to EVERY pooled SQLite connection.
        let sqlite_opts = SqliteConnectOptions::from_str(&url)
            .context("Invalid SQLite database URL")?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(10))
            .pragma("cache_size", "-32000")
            .pragma("temp_store", "MEMORY")
            .pragma("mmap_size", "134217728");

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .min_connections(1)
            .acquire_timeout(Duration::from_secs(15))
            .connect_with(sqlite_opts)
            .await
            .context("Failed to connect to SQLite database")?;

        SqlxSqliteConnector::from_sqlx_sqlite_pool(pool)
    } else {
        let mut opts = ConnectOptions::new(url.clone());
        opts.connect_timeout(Duration::from_secs(10))
            .acquire_timeout(Duration::from_secs(10))
            .sqlx_logging(false)
            .max_connections(20)
            .min_connections(1);

        Database::connect(opts)
            .await
            .context("Failed to connect to database")?
    };

    Migrator::up(&db, None)
        .await
        .context("Failed to run database migrations")?;

    seed::seed_builtin_roles(&db)
        .await
        .context("Failed to seed built-in roles")?;

    seed::seed_default_delay_profile(&db)
        .await
        .context("Failed to seed default delay profile")?;

    crate::quality::seed_defaults(&db)
        .await
        .context("Failed to seed built-in quality profiles")?;

    if let Ok(pruned) = crate::library::lifecycle::prune_orphaned_media_items(&db).await
        && pruned > 0
    {
        tracing::info!(pruned, "pruned orphaned media items with no version targets");
    }

    tracing::info!(
        engine = ?DbEngine::from_backend(db.get_database_backend()),
        "database connected, migrations applied, and built-in roles seeded"
    );

    Ok(db)
}

pub async fn health_check(db: &DatabaseConnection) -> Result<DbEngine> {
    let backend = db.get_database_backend();
    db.execute_raw(Statement::from_string(backend, "SELECT 1"))
        .await
        .context("Database health check query failed")?;
    Ok(DbEngine::from_backend(backend))
}
