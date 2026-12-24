//! The core: one program and one process with the web panel, the store, the link to the agents and
//! the link to the bridges. The panel side (api, agents, bridges, lists, resolve, cleanup, notices) and the game
//! side (game) are separate modules with a narrow interface, `game::Handle`, so they can be split
//! into two processes later if that is ever needed.
//!
//! ```text
//! core [serve] [--config FILE]                start the core
//! core init [--config FILE] [options]         first set up: settings, and the admin password, shown once
//! core reset-password [--config FILE]         a new admin password, shown once
//! core version
//! ```

mod agents;
mod api;
mod app;
mod auth;
mod bridges;
mod cleanup;
mod controls;
mod db;
mod fields;
mod game;
mod inventory;
mod lists;
mod modules;
mod notices;
mod resolve;
mod settings;
mod software;
mod store;
mod web;

use anyhow::{Context, Result};
use app::{App, Config};
use db::keys;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_target(false)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .map(String::as_str)
        .unwrap_or("serve");
    let config = || {
        Config::load(
            &flag(&args, "--config")
                .map(Into::into)
                .unwrap_or_else(Config::default_path),
        )
    };
    let result = match command {
        "serve" => match config() {
            Ok(c) => serve(c).await,
            Err(e) => Err(e),
        },
        "init" => match config() {
            Ok(c) => init(c, &args).await,
            Err(e) => Err(e),
        },
        "reset-password" => match config() {
            Ok(c) => reset(c).await,
            Err(e) => Err(e),
        },
        "version" => {
            println!(
                "{} core {} (agent link {}, bridge link {})",
                messages::NAME,
                messages::BUILD,
                messages::agent::PROTOCOL,
                messages::bridge::PROTOCOL
            );
            Ok(())
        }
        other => Err(anyhow::anyhow!(
            "unknown command {other:?}; see the top of crates/core/src/main.rs"
        )),
    };
    if let Err(e) = result {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn serve(config: Config) -> Result<()> {
    let pool = db::open(&config.database).await?;
    if let Some(password) = auth::ensure_password(&pool).await? {
        // Only when there was none, as when `init` was skipped.
        tracing::warn!("made the admin password, shown only this once: {password}");
    }
    tokio::fs::create_dir_all(&config.data)
        .await
        .with_context(|| format!("cannot make {}", config.data.display()))?;
    let store = store::Store::open(&config.data, pool.clone()).await?;
    let app = Arc::new(App {
        pool,
        store,
        started: Instant::now(),
        seen: Mutex::default(),
        requests: Mutex::default(),
        game: game::Handle::start(),
        resolve: Default::default(),
        resolving: Mutex::default(),
        waiting: Mutex::default(),
        bridge_jar: Mutex::default(),
        config: config.clone(),
    });
    tokio::spawn(resolve::run(app.clone()));
    tokio::spawn(bridges::keep_pushing(app.clone()));
    let router = axum::Router::new()
        .merge(api::routes(app.clone()))
        .merge(agents::routes())
        .merge(bridges::routes())
        .fallback(web::pages)
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind(&config.listen)
        .await
        .with_context(|| format!("cannot listen on {}", config.listen))?;
    tracing::info!(
        "{} core {} listening on {}",
        messages::NAME,
        messages::BUILD,
        config.listen
    );
    axum::serve(listener, router).await?;
    Ok(())
}

/// The command that makes a new admin password, as the install script lays things out.
fn reset_command() -> String {
    format!("sudo -u {0} /opt/{0}/core/core reset-password", messages::NAME)
}

/// First set up, run by the install script: the database's tables, the addresses, a forwarding
/// secret, the values plugins need to reach PostgreSQL, and the admin password, shown once.
async fn init(config: Config, args: &[String]) -> Result<()> {
    let pool = db::open(&config.database).await?;
    for (flag_name, key) in [("--panel-url", keys::PANEL_URL), ("--machines-url", keys::MACHINES_URL)] {
        if let Some(v) = flag(args, flag_name) {
            db::set_setting(&pool, key, v.trim_end_matches('/')).await?;
        }
    }
    if db::setting(&pool, keys::FORWARDING_SECRET).await?.is_none() {
        db::set_setting(&pool, keys::FORWARDING_SECRET, &auth::new_token().replace('-', "")).await?;
    }
    for (flag_name, name, secret) in [
        ("--pg-host", "PG_HOST", false),
        ("--pg-port", "PG_PORT", false),
        ("--luckperms-db", "LUCKPERMS_DB", false),
        ("--luckperms-user", "LUCKPERMS_DB_USER", false),
        ("--luckperms-password", "LUCKPERMS_DB_PASSWORD", true),
    ] {
        if let Some(v) = flag(args, flag_name) {
            sqlx::query("INSERT INTO network_values (name, value, secret) VALUES ($1, $2, $3) ON CONFLICT (name) DO UPDATE SET value = EXCLUDED.value, secret = EXCLUDED.secret")
                .bind(name)
                .bind(v)
                .bind(secret)
                .execute(&pool)
                .await?;
        }
    }
    match auth::ensure_password(&pool).await? {
        Some(password) => println!(
            "The panel's admin password, shown only this once:\n\n    {password}\n\nKeep it somewhere safe. This makes a new one: {}",
            reset_command()
        ),
        None => println!(
            "The admin password stays as it was. This makes a new one: {}",
            reset_command()
        ),
    }
    Ok(())
}

async fn reset(config: Config) -> Result<()> {
    let pool = db::open(&config.database).await?;
    let password = auth::reset_password(&pool).await?;
    println!(
        "The new admin password, shown only this once:\n\n    {password}\n\nEvery browser that was signed in is signed out."
    );
    Ok(())
}
