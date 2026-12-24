//! The network's settings: the two public addresses, the lobby, the forwarding secret and the values every
//! module can use.

use super::{Out, refuse};
use crate::app::App;
use crate::auth;
use crate::db::{self, keys};
use crate::modules::{self};
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub async fn read(State(app): State<Arc<App>>) -> Out {
    let values: Vec<(String, String, bool)> =
        sqlx::query_as("SELECT name, value, secret FROM network_values ORDER BY name")
            .fetch_all(&app.pool)
            .await?;
    Ok(Json(json!({
        "panel_url": db::setting(&app.pool, keys::PANEL_URL).await?,
        "machines_url": db::setting(&app.pool, keys::MACHINES_URL).await?,
        "lobby": db::setting(&app.pool, keys::LOBBY).await?,
        "forwarding_secret_set": db::setting(&app.pool, keys::FORWARDING_SECRET).await?.is_some_and(|s| !s.is_empty()),
        "values": values.into_iter().map(|(n, v, s)| json!({"name": n, "value": if s { Value::Null } else { json!(v) }, "secret": s, "has_value": !v.is_empty()})).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct SettingsEdit {
    panel_url: Option<String>,
    machines_url: Option<String>,
    lobby: Option<Option<String>>,
    /// A new forwarding secret; "generate" makes a random one.
    forwarding_secret: Option<String>,
    values: Option<Vec<NetworkValue>>,
    remove_values: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct NetworkValue {
    name: String,
    /// None keeps a secret's value as it is.
    value: Option<String>,
    #[serde(default)]
    secret: bool,
}

pub async fn edit(State(app): State<Arc<App>>, Json(e): Json<SettingsEdit>) -> Out {
    for (key, v) in [(keys::PANEL_URL, &e.panel_url), (keys::MACHINES_URL, &e.machines_url)] {
        if let Some(v) = v {
            let v = v.trim().trim_end_matches('/');
            if !v.is_empty() && !v.starts_with("https://") && !v.starts_with("http://") {
                return Err(refuse("an address starts with https:// or http://"));
            }
            db::set_setting(&app.pool, key, v).await?;
        }
    }
    if let Some(lobby) = &e.lobby {
        match lobby {
            Some(l) => db::set_setting(&app.pool, keys::LOBBY, l).await?,
            None => {
                sqlx::query("DELETE FROM settings WHERE name = $1")
                    .bind(keys::LOBBY)
                    .execute(&app.pool)
                    .await?;
            }
        }
    }
    if let Some(s) = &e.forwarding_secret {
        let s = if s == "generate" {
            auth::new_token().replace('-', "")
        } else {
            s.trim().to_string()
        };
        if s.len() < 12 {
            return Err(refuse("the forwarding secret needs at least 12 characters"));
        }
        db::set_setting(&app.pool, keys::FORWARDING_SECRET, &s).await?;
    }
    for v in e.values.unwrap_or_default() {
        if !modules::valid_setting(&v.name) {
            return Err(refuse(format!(
                "{} must be capital letters, digits and underscores, as its placeholder is",
                v.name
            )));
        }
        match v.value {
            Some(value) => {
                sqlx::query("INSERT INTO network_values (name, value, secret) VALUES ($1, $2, $3) ON CONFLICT (name) DO UPDATE SET value = EXCLUDED.value, secret = EXCLUDED.secret")
                    .bind(&v.name)
                    .bind(value)
                    .bind(v.secret)
                    .execute(&app.pool)
                    .await?;
            }
            None => {
                sqlx::query("UPDATE network_values SET secret = $1 WHERE name = $2")
                    .bind(v.secret)
                    .bind(&v.name)
                    .execute(&app.pool)
                    .await?;
            }
        }
    }
    for name in e.remove_values.unwrap_or_default() {
        sqlx::query("DELETE FROM network_values WHERE name = $1")
            .bind(name)
            .execute(&app.pool)
            .await?;
    }
    crate::bridges::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}
