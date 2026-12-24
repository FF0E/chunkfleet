//! Nodes: the machines that run servers, their settings, and the command that installs an agent on one.

use super::{Out, refuse};
use crate::app::App;
use crate::auth;
use crate::db::{self, keys};
use crate::lists::{NODE_COLUMNS, NodeRow};
use crate::modules::{self, Manifest};
use crate::settings;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub async fn list(State(app): State<Arc<App>>) -> Out {
    let rows: Vec<NodeRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {NODE_COLUMNS} FROM nodes ORDER BY name"
    )))
    .fetch_all(&app.pool)
    .await?;
    let extra: HashMap<Uuid, (bool, Option<Value>)> =
        sqlx::query_as::<_, (Uuid, bool, Option<Value>)>("SELECT id, token_hash IS NOT NULL, facts FROM nodes")
            .fetch_all(&app.pool)
            .await?
            .into_iter()
            .map(|(id, e, f)| (id, (e, f)))
            .collect();
    let accepts: Vec<(Uuid, String)> = sqlx::query_as("SELECT node, module FROM accepted_modules ORDER BY module")
        .fetch_all(&app.pool)
        .await?;
    let budget = used_memory(&app).await?;
    let seen = app.seen.lock().unwrap();
    let list: Vec<Value> = rows
        .iter()
        .map(|n| {
            let s = seen.get(&n.id);
            let (enrolled, facts) = extra.get(&n.id).cloned().unwrap_or((false, None));
            json!({
                "id": n.id, "name": n.name, "enrolled": enrolled,
                "online": s.is_some_and(|s| s.at.elapsed() < crate::app::SILENT),
                "last_seen_seconds": s.map(|s| s.at.elapsed().as_secs()),
                "agent_version": s.map(|s| s.report.version.clone()),
                "core_used": s.map(|s| s.report.core.clone()),
                "facts": s.map(|s| serde_json::to_value(&s.report.facts).unwrap_or_default()).or(facts),
                "usage": s.map(|s| serde_json::to_value(&s.report.usage).unwrap_or_default()),
                "instances": s.map(|s| s.report.instances.len()).unwrap_or(0),
                "memory_mb": n.memory_mb, "memory_planned_mb": budget.get(&n.id).copied().unwrap_or(0),
                "game_address": n.game_address, "port_min": n.port_min, "port_max": n.port_max,
                "core_url": n.core_url, "compression": n.compression, "arch": n.arch,
                "accepts": accepts.iter().filter(|(id, _)| *id == n.id).map(|(_, m)| m.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Json(json!(list)))
}

/// The memory each node's switched on servers take from its budget.
async fn used_memory(app: &App) -> anyhow::Result<HashMap<Uuid, i64>> {
    let rows: Vec<(Uuid, Value, Value)> = sqlx::query_as(
        "SELECT m.persistent_node, v.manifest, m.setting_values FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE m.switched_on AND m.persistent_node IS NOT NULL",
    )
    .fetch_all(&app.pool)
    .await?;
    let mut out = HashMap::new();
    for (node, m, values) in rows {
        if let Ok(m) = serde_json::from_value::<Manifest>(m) {
            *out.entry(node).or_insert(0) += settings::applied(&m, &values).memory_mb() as i64;
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
pub struct NewNode {
    name: String,
}

pub async fn add(State(app): State<Arc<App>>, headers: HeaderMap, Json(n): Json<NewNode>) -> Out {
    let name = n.name.trim().to_lowercase();
    if !modules::valid_name(&name) {
        return Err(refuse(
            "a node's name is lowercase words joined by hyphens, such as node-1",
        ));
    }
    let id = Uuid::new_v4();
    // A machine of its own gets the machines address; the owner sets loopback for the core's own machine.
    let memory = 8192i64;
    sqlx::query("INSERT INTO nodes (id, name, memory_mb) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(&name)
        .bind(memory)
        .execute(&app.pool)
        .await
        .map_err(|_| refuse("a node of that name exists already"))?;
    let command = new_install(&app, id, &headers).await?;
    Ok(Json(json!({"id": id, "command": command})))
}

/// A fresh one time token and the command that uses it. The token works once, for a day.
async fn new_install(app: &App, id: Uuid, headers: &HeaderMap) -> anyhow::Result<String> {
    let token = auth::new_token();
    sqlx::query("UPDATE nodes SET enroll_hash = $1, enroll_expires = now() + interval '1 day' WHERE id = $2")
        .bind(auth::token_hash(&token))
        .bind(id)
        .execute(&app.pool)
        .await?;
    let core_url: String = sqlx::query_scalar("SELECT core_url FROM nodes WHERE id = $1")
        .bind(id)
        .fetch_one(&app.pool)
        .await?;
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
    name: Option<String>,
    memory_mb: Option<i64>,
    game_address: Option<String>,
    port_min: Option<i32>,
    port_max: Option<i32>,
    core_url: Option<String>,
    compression: Option<bool>,
    accepts: Option<Vec<String>>,
}

pub async fn edit(State(app): State<Arc<App>>, Path(id): Path<Uuid>, Json(e): Json<NodeEdit>) -> Out {
    let mut tx = app.pool.begin().await?;
    if let Some(name) = &e.name {
        if !modules::valid_name(name) {
            return Err(refuse("a node's name is lowercase words joined by hyphens"));
        }
        sqlx::query("UPDATE nodes SET name = $1 WHERE id = $2")
            .bind(name)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(m) = e.memory_mb {
        sqlx::query("UPDATE nodes SET memory_mb = $1 WHERE id = $2")
            .bind(m.max(0))
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(a) = &e.game_address {
        if a.parse::<std::net::IpAddr>().is_err() {
            return Err(refuse(
                "the game address must be an IP address of this node, such as 10.0.0.2 or 127.0.0.1",
            ));
        }
        sqlx::query("UPDATE nodes SET game_address = $1 WHERE id = $2")
            .bind(a)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if e.port_min.is_some() || e.port_max.is_some() {
        let (old_min, old_max): (i32, i32) = sqlx::query_as("SELECT port_min, port_max FROM nodes WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        let (min, max) = (e.port_min.unwrap_or(old_min), e.port_max.unwrap_or(old_max));
        if !(1024..=32767).contains(&min) || !(min..=32767).contains(&max) {
            return Err(refuse(
                "the port range must lie between 1024 and 32767, below the ports Linux hands out for outgoing connections",
            ));
        }
        sqlx::query("UPDATE nodes SET port_min = $1, port_max = $2 WHERE id = $3")
            .bind(min)
            .bind(max)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(u) = &e.core_url {
        let u = u.trim().trim_end_matches('/');
        if !u.is_empty() && !u.starts_with("http://") && !u.starts_with("https://") {
            return Err(refuse("the core address starts with https:// or http://"));
        }
        sqlx::query("UPDATE nodes SET core_url = $1 WHERE id = $2")
            .bind(u)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(c) = e.compression {
        sqlx::query("UPDATE nodes SET compression = $1 WHERE id = $2")
            .bind(c)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(list) = &e.accepts {
        sqlx::query("DELETE FROM accepted_modules WHERE node = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for m in list {
            sqlx::query("INSERT INTO accepted_modules (node, module) SELECT $1, name FROM modules WHERE name = $2 AND NOT layer").bind(id).bind(m).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    app.resolve.notify_one();
    Ok(Json(json!({"ok": true})))
}

/// Removing a node revokes its token: its agent stops its servers and keeps their folders.
pub async fn remove(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Out {
    sqlx::query("UPDATE modules SET switched_on = FALSE WHERE persistent_node = $1")
        .bind(id)
        .execute(&app.pool)
        .await?;
    sqlx::query("DELETE FROM nodes WHERE id = $1")
        .bind(id)
        .execute(&app.pool)
        .await?;
    app.seen.lock().unwrap().remove(&id);
    app.waiting.lock().unwrap().remove(&id);
    app.game.forget_node(id);
    Ok(Json(json!({"ok": true})))
}
