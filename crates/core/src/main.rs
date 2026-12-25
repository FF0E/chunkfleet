//! The core: one program and one process with the web panel, the store, the link to the agents and
//! the link to the bridges. The panel side (api, agents, bridges, lists, resolve, cleanup, notices) and the game
//! side (game) are separate modules with a narrow interface, `game::Handle`, so they can be split
//! into two processes later if that is ever needed.
//!
//! ```text
//! core [serve] [--config FILE]                start the core
//! core init [--config FILE] [--value NAME=VALUE]... [--secret NAME=VALUE]...
//!                                             first set up: the forwarding secret, values for all modules,
//!                                             and the admin password, shown once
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .map(String::as_str)
        .unwrap_or("serve");
    // The core says what it does while it serves. The other commands only say what they are asked for.
    let level = if command == "serve" { "info" } else { "warn" };
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| level.into()))
        .with_target(false)
        .init();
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
        placeholders: Mutex::default(),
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
    ready();
    axum::serve(listener, router).await?;
    Ok(())
}

/// Tells systemd that the core answers now. The core's unit is of the type `notify`, so `systemctl start`
/// returns at this moment, or says why the core did not get here.
fn ready() {
    if let Some(socket) = std::env::var_os("NOTIFY_SOCKET")
        && let Ok(sender) = std::os::unix::net::UnixDatagram::unbound()
    {
        let _ = sender.send_to(b"READY=1", socket);
    }
}

/// The command that makes a new admin password, as the install script lays things out.
fn reset_command() -> String {
    format!("sudo -u {0} /opt/{0}/core/core reset-password", messages::NAME)
}

/// First set up, run by the install script: a forwarding secret, the values the script names for all
/// modules, such as where LuckPerms finds its database, and the admin password, shown once. What is there
/// already stays, so it is safe to run again.
async fn init(config: Config, args: &[String]) -> Result<()> {
    let pool = db::open(&config.database).await?;
    if db::setting(&pool, keys::FORWARDING_SECRET).await?.is_none() {
        db::set_setting(&pool, keys::FORWARDING_SECRET, &auth::new_token().replace('-', "")).await?;
    }
    for pair in args.windows(2) {
        let secret = match pair[0].as_str() {
            "--value" => false,
            "--secret" => true,
            _ => continue,
        };
        let (name, value) = pair[1]
            .split_once('=')
            .with_context(|| format!("{} {} is not NAME=VALUE", pair[0], pair[1]))?;
        sqlx::query(
            "INSERT INTO network_values (name, value, secret) VALUES ($1, $2, $3) \
             ON CONFLICT (name) DO UPDATE SET value = EXCLUDED.value, secret = EXCLUDED.secret",
        )
        .bind(name)
        .bind(value)
        .bind(secret)
        .execute(&pool)
        .await?;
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
