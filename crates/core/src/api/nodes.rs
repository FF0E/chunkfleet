//! Nodes: the machines that run servers, their settings, and the command that installs an agent on one.

use super::{ApiError, Out, refuse};
use crate::app::{App, SILENT};
use crate::auth;
use crate::db::{self, keys};
use crate::inventory;
use crate::modules;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    enrolled: bool,
    memory_mb: i64,
    game_address: String,
    port_min: i32,
    port_max: i32,
    core_url: String,
    compression: bool,
    arch: Option<String>,
    /// The machine as its agent described it when it enrolled, for a node that does not call right now.
    facts: Option<Value>,
}

pub async fn list(State(app): State<Arc<App>>) -> Out {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, token_hash IS NOT NULL AS enrolled, memory_mb, game_address, port_min, port_max, core_url, \
         compression, arch, facts FROM nodes ORDER BY name",
    )
    .fetch_all(&app.pool)
    .await?;
    // The memory each node's switched on servers take from its budget.
    let mut planned: HashMap<Uuid, u64> = HashMap::new();
    for m in inventory::modules(&app.pool)
        .await?
        .iter()
        .filter(|m| !m.layer && m.switched_on)
    {
        if let Some(node) = m.node {
            *planned.entry(node).or_default() += m.applied().memory_mb();
        }
    }
    let machines = db::setting(&app.pool, keys::MACHINES_URL).await?.unwrap_or_default();
    let seen = app.seen.lock().unwrap();
    let list: Vec<Value> = rows
        .into_iter()
        .map(|n| {
            let s = seen.get(&n.id);
            // An agent of another build is updated from the address it already uses.
            let update = s
                .filter(|s| s.unsupported || s.report.version != messages::BUILD)
                .map(|s| {
                    let core = if s.report.core.is_empty() {
                        &machines
                    } else {
                        &s.report.core
                    };
                    format!("curl -fsSL {core}/install-agent.sh | sudo bash")
                });
            json!({
                "id": n.id, "name": n.name, "enrolled": n.enrolled,
                "online": s.is_some_and(|s| s.at.elapsed() < SILENT),
                "last_seen_seconds": s.map(|s| s.at.elapsed().as_secs()),
                "agent_version": s.map(|s| &s.report.version),
                "update_command": update,
                "core_used": s.map(|s| &s.report.core),
                "facts": s.map(|s| json!(s.report.facts)).or(n.facts),
                "usage": s.map(|s| &s.report.usage),
                "instances": s.map_or(0, |s| s.report.instances.len()),
                "memory_mb": n.memory_mb, "memory_planned_mb": planned.get(&n.id).copied().unwrap_or(0),
                "game_address": n.game_address, "port_min": n.port_min, "port_max": n.port_max,
                "core_url": n.core_url, "compression": n.compression, "arch": n.arch,
            })
        })
        .collect();
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
pub struct NewNode {
    name: String,
}

/// Makes a node and the command that installs its agent. Its memory budget is worked out from the machine
/// when the agent first calls.
pub async fn add(State(app): State<Arc<App>>, headers: HeaderMap, Json(n): Json<NewNode>) -> Out {
    let name = n.name.trim().to_lowercase();
    if !modules::valid_name(&name) {
        return Err(refuse(
            "a node's name is lowercase words joined by hyphens, such as node-1",
        ));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO nodes (id, name) VALUES ($1, $2)")
        .bind(id)
        .bind(&name)
        .execute(&app.pool)
        .await
        .map_err(|_| refuse("a node of that name exists already"))?;
    let command = new_install(&app, id, &headers).await?;
    Ok(Json(json!({"id": id, "command": command})))
}

/// A fresh one time token and the command that uses it. The token works once, for a day.
async fn new_install(app: &App, id: Uuid, headers: &HeaderMap) -> Result<String, ApiError> {
    let token = auth::new_token();
    let core_url: Option<String> = sqlx::query_scalar(
        "UPDATE nodes SET enroll_hash = $1, enroll_expires = now() + interval '1 day' WHERE id = $2 RETURNING core_url",
    )
    .bind(auth::token_hash(&token))
    .bind(id)
    .fetch_optional(&app.pool)
    .await?;
    let Some(core_url) = core_url else {
        return Err(ApiError(StatusCode::NOT_FOUND, "there is no such node".into()));
    };
    let machines = db::setting(&app.pool, keys::MACHINES_URL).await?.unwrap_or_default();
    let core = [core_url, machines]
        .into_iter()
        .find(|u| !u.is_empty())
        .unwrap_or_else(|| crate::agents::request_origin(headers));
    Ok(format!(
        "curl -fsSL {core}/install-agent.sh | sudo bash -s -- --token {token}"
    ))
}

pub async fn install_command(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Out {
    Ok(Json(json!({"command": new_install(&app, id, &headers).await?})))
}

#[derive(Deserialize)]
pub struct NodeEdit {
    memory_mb: Option<i64>,
    game_address: Option<String>,
    port_min: Option<i32>,
    port_max: Option<i32>,
    core_url: Option<String>,
    compression: Option<bool>,
}

/// Changes a node's settings. What is left out stays as it is.
pub async fn edit(State(app): State<Arc<App>>, Path(id): Path<Uuid>, Json(e): Json<NodeEdit>) -> Out {
    let ports: Option<(i32, i32)> = sqlx::query_as("SELECT port_min, port_max FROM nodes WHERE id = $1")
        .bind(id)
        .fetch_optional(&app.pool)
        .await?;
    let Some((old_min, old_max)) = ports else {
        return Err(ApiError(StatusCode::NOT_FOUND, "there is no such node".into()));
    };
    if e.memory_mb.is_some_and(|m| m < 0) {
        return Err(refuse("the memory budget cannot be below zero"));
    }
    if e.game_address
        .as_ref()
        .is_some_and(|a| a.parse::<std::net::IpAddr>().is_err())
    {
        return Err(refuse(
            "the game address must be an IP address of this node, such as 10.0.0.2 or 127.0.0.1",
        ));
    }
    let (min, max) = (e.port_min.unwrap_or(old_min), e.port_max.unwrap_or(old_max));
    if !(1024..=32767).contains(&min) || !(min..=32767).contains(&max) {
        return Err(refuse(
            "the port range must lie between 1024 and 32767, below the ports Linux hands out for outgoing connections",
        ));
    }
    let core_url = e.core_url.as_deref().map(|u| u.trim().trim_end_matches('/'));
    if core_url.is_some_and(|u| !u.is_empty() && !u.starts_with("http://") && !u.starts_with("https://")) {
        return Err(refuse("the core address starts with https:// or http://"));
    }
    sqlx::query(
        "UPDATE nodes SET memory_mb = COALESCE($2, memory_mb), game_address = COALESCE($3, game_address), port_min = $4, \
         port_max = $5, core_url = COALESCE($6, core_url), compression = COALESCE($7, compression) WHERE id = $1",
    )
    .bind(id)
    .bind(e.memory_mb)
    .bind(e.game_address)
    .bind(min)
    .bind(max)
    .bind(core_url)
    .bind(e.compression)
    .execute(&app.pool)
    .await?;
    app.resolve.notify_one();
    Ok(Json(json!({"ok": true})))
}

/// Removing a node revokes its token: its agent stops its servers and keeps their folders.
pub async fn remove(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Out {
    let mut tx = app.pool.begin().await?;
    // Its servers end with it, and their bridges lose their way into the core. The folders stay on the
    // machine. A module begins anew on the node it gets next.
    sqlx::query(
        "UPDATE instances SET ended_at = now(), bridge_token = NULL, end_reason = 'its node was removed' \
         WHERE node = $1 AND ended_at IS NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE modules SET switched_on = FALSE, instance = NULL WHERE persistent_node = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM nodes WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    app.seen.lock().unwrap().remove(&id);
    app.waiting.lock().unwrap().remove(&id);
    app.game.forget_node(id);
    Ok(Json(json!({"ok": true})))
}
