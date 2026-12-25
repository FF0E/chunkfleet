//! The panel database in PostgreSQL. Ported from the earlier project's `db.go`: embedded,
//! numbered migrations run once each, in order, each in its own transaction. Migration files are
//! only ever added, never edited.

use anyhow::{Context, Result};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

/// The embedded migrations, in order.
const MIGRATIONS: &[(i32, &str)] = &[
    (1, include_str!("migrations/0001_panel.sql")),
    (2, include_str!("migrations/0002_settings.sql")),
    (3, include_str!("migrations/0003_history.sql")),
    (4, include_str!("migrations/0004_modules.sql")),
    (5, include_str!("migrations/0005_once.sql")),
    (6, include_str!("migrations/0006_addresses.sql")),
];

pub async fn open(url: &str) -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect(url)
        .await
        .context("cannot connect to the panel database")?;
    migrate(&pool).await?;
    Ok(pool)
}

/// Runs the migrations the database has not had yet.
pub async fn migrate(pool: &PgPool) -> Result<()> {
    sqlx::raw_sql("CREATE TABLE IF NOT EXISTS migrations (version INTEGER PRIMARY KEY, applied_at TIMESTAMPTZ NOT NULL DEFAULT now())")
        .execute(pool)
        .await?;
    for (version, body) in MIGRATIONS {
        let done: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM migrations WHERE version = $1)")
            .bind(version)
            .fetch_one(pool)
            .await?;
        if done {
            continue;
        }
        let mut tx = pool.begin().await?;
        sqlx::raw_sql(*body)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("migration {version}"))?;
        sqlx::query("INSERT INTO migrations (version) VALUES ($1)")
            .bind(version)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!("applied migration {version}");
    }
    Ok(())
}

/// One setting from the settings table.
pub async fn setting(db: impl sqlx::PgExecutor<'_>, name: &str) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT value FROM settings WHERE name = $1")
        .bind(name)
        .fetch_optional(db)
        .await?)
}

pub async fn set_setting(db: impl sqlx::PgExecutor<'_>, name: &str, value: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO settings (name, value) VALUES ($1, $2) ON CONFLICT (name) DO UPDATE SET value = EXCLUDED.value",
    )
    .bind(name)
    .bind(value)
    .execute(db)
    .await?;
    Ok(())
}

/// The names of the settings.
pub mod keys {
    pub const ADMIN_HASH: &str = "admin-password-hash";
    pub const FORWARDING_SECRET: &str = "forwarding-secret";
    pub const LOBBY: &str = "lobby";
    pub const MACHINES_URL: &str = "machines-url";
}
