pub mod entities;
pub mod seed;
pub mod settings_store;

use std::time::Duration;

use anyhow::{Context, Result};
use migration::{Migrator, MigratorTrait};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseBackend, DatabaseConnection, Statement,
};
use serde::Serialize;

use crate::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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

    if is_sqlite && !url.contains(":memory:") {
        std::fs::create_dir_all(&config.config_dir).with_context(|| {
            format!(
                "Failed to create CONFIG_DIR at {}",
                config.config_dir.display()
            )
        })?;
    }

    let mut opts = ConnectOptions::new(url.clone());
    opts.connect_timeout(Duration::from_secs(10))
        .acquire_timeout(Duration::from_secs(10))
        .sqlx_logging(false);

    if is_sqlite {
        opts.max_connections(5).min_connections(1);
    } else {
        opts.max_connections(20).min_connections(1);
    }

    let db = Database::connect(opts)
        .await
        .context("Failed to connect to database")?;

    if db.get_database_backend() == DatabaseBackend::Sqlite {
        configure_sqlite(&db).await?;
    }

    Migrator::up(&db, None)
        .await
        .context("Failed to run database migrations")?;

    seed::seed_builtin_roles(&db)
        .await
        .context("Failed to seed built-in roles")?;

    crate::quality::seed_defaults(&db)
        .await
        .context("Failed to seed built-in quality profiles")?;

    tracing::info!(
        engine = ?DbEngine::from_backend(db.get_database_backend()),
        "database connected, migrations applied, and built-in roles seeded"
    );

    Ok(db)
}

async fn configure_sqlite(db: &DatabaseConnection) -> Result<()> {
    let backend = db.get_database_backend();
    for pragma in [
        "PRAGMA journal_mode = WAL;",
        "PRAGMA foreign_keys = ON;",
        "PRAGMA synchronous = NORMAL;",
        "PRAGMA busy_timeout = 5000;",
    ] {
        db.execute(Statement::from_string(backend, pragma))
            .await
            .with_context(|| format!("Failed to apply SQLite pragma: {pragma}"))?;
    }
    Ok(())
}

pub async fn health_check(db: &DatabaseConnection) -> Result<DbEngine> {
    let backend = db.get_database_backend();
    db.execute(Statement::from_string(backend, "SELECT 1"))
        .await
        .context("Database health check query failed")?;
    Ok(DbEngine::from_backend(backend))
}
