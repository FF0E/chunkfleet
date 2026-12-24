//! The link to the bridges: the address a bridge's WebSocket connects to, and what the panel side tells the
//! game side about the modules, which the registry passes on to Velocity.

use crate::app::App;
use crate::db::{self, keys};
use crate::modules::Manifest;
use crate::settings;
use crate::web::unauthorized;
use axum::extract::{State, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use messages::agent::Platform;
use messages::bridge::ModuleEntry;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub fn routes() -> axum::Router<Arc<App>> {
    axum::Router::new().route("/api/bridge", get(connect))
}

/// A bridge's WebSocket, signed in with the token of its one instance.
async fn connect(State(app): State<Arc<App>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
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
        None => unauthorized("this bridge's token is not known: its instance has ended or was removed"),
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
        let Ok(m) = serde_json::from_value::<Manifest>(manifest) else {
            continue;
        };
        let m = settings::applied(&m, &values);
        if m.platform() == Some(Platform::Velocity) {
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

/// Pushes the modules when the core starts and every ten seconds after, so the game side also catches up
/// when a push after a change could not read the database.
pub async fn keep_pushing(app: Arc<App>) {
    let mut every = tokio::time::interval(Duration::from_secs(10));
    loop {
        every.tick().await;
        push_modules(&app).await;
    }
}
