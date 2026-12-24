//! The core: one program and one process with the web panel, the store, the link to the agents and
//! the link to the bridges. The panel side (api, agents, lists, resolve, cleanup, notices) and the game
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
mod cleanup;
mod controls;
mod db;
mod fields;
mod game;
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
use axum::extract::{State, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use db::keys;
use messages::bridge::ModuleEntry;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use uuid::Uuid;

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
    let pusher = app.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(std::time::Duration::from_secs(10));
        loop {
            every.tick().await;
            push_modules(&pusher).await;
        }
    });
    let router = axum::Router::new()
        .merge(api::routes(app.clone()))
        .merge(agents::routes())
        .route("/api/bridge", axum::routing::get(bridge))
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

/// A bridge's WebSocket, signed in with the token of its one instance.
async fn bridge(State(app): State<Arc<App>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let id: Option<Uuid> = if token.is_empty() {
        None
    } else {
        sqlx::query_scalar("SELECT id FROM instances WHERE bridge_token = $1 AND deleted_at IS NULL")
            .bind(token)
            .fetch_optional(&app.pool)
            .await
            .ok()
            .flatten()
    };
    match id {
        Some(id) => ws
            .on_upgrade(move |socket| async move { app.game.serve(id, socket).await })
            .into_response(),
        None => web::unauthorized("this bridge's token is not known: its instance has ended or was removed"),
    }
}

/// Hands the game side the modules for the registry: label, icon, order and whether one is
/// closing, the lobby, and the modules Velocity itself runs.
pub async fn push_modules(app: &App) {
    let rows: Result<Vec<(String, bool, bool, serde_json::Value, serde_json::Value)>, _> =
        sqlx::query_as("SELECT m.name, m.layer, m.closing, v.manifest, m.setting_values FROM modules m JOIN module_versions v ON v.sha256 = m.active").fetch_all(&app.pool).await;
    let Ok(rows) = rows else { return };
    let mut modules = Vec::new();
    let mut hidden = HashSet::new();
    for (name, layer, closing, manifest, values) in rows {
        if layer {
            continue;
        }
        let Ok(m) = serde_json::from_value::<modules::Manifest>(manifest) else {
            continue;
        };
        let m = settings::applied(&m, &values);
        if m.platform() == Some(messages::agent::Platform::Velocity) {
            hidden.insert(name.clone());
        }
        let label = if m.menu == Some(false) {
            None
        } else {
            m.label.or_else(|| m.menu.map(|_| name.clone()))
        };
        modules.push(ModuleEntry {
            name,
            label,
            icon: m.icon,
            order: m.order,
            closing,
            players: 0,
        });
    }
    let lobby = db::setting(&app.pool, keys::LOBBY).await.ok().flatten();
    app.game.modules(modules, lobby, hidden);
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
