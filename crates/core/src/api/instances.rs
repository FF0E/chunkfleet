//! Instances: what runs right now, the history, one server with its players and controls, and its log.

use super::{ApiError, Out, refuse};
use crate::app::App;
use crate::controls;
use crate::db::{self, keys};
use crate::game::Snapshot;
use crate::modules::Manifest;
use crate::settings;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use messages::agent::{InstanceReport, Platform, RequestKind};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use uuid::Uuid;

/// One running server as the panel shows it: its agent's report with what the live list adds.
fn running(
    i: &InstanceReport,
    module: Option<&String>,
    node: (Uuid, Option<&String>),
    silent: bool,
    live: &Snapshot,
) -> Value {
    let l = live.instances.iter().find(|(x, _)| x.id == i.id).map(|(x, _)| x);
    json!({
        "id": i.id, "module": module, "node": node.0, "node_name": node.1,
        "state": i.state, "ready": i.ready, "port": i.port, "since": i.since, "restart": i.restart, "stale": i.stale,
        "last_exit": i.last_exit, "error": i.error, "cpu": i.cpu, "memory_mb": i.memory_mb,
        "players": l.map(|l| l.players), "slots": l.map(|l| l.slots), "live_state": l.map(|l| l.state), "address": l.map(|l| l.address.clone()),
        "bridge_connected": live.bridges.contains(&i.id), "silent": silent,
    })
}

pub async fn list(State(app): State<Arc<App>>) -> Out {
    let live = app.game.snapshot().await;
    let node_names: HashMap<Uuid, String> = sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM nodes")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect();
    // Only the ones that run: the table keeps every instance there ever was.
    let ids: Vec<Uuid> = app
        .seen
        .lock()
        .unwrap()
        .values()
        .flat_map(|s| s.report.instances.iter().map(|i| i.id))
        .collect();
    let modules: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, module FROM instances WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(&app.pool)
            .await?
            .into_iter()
            .collect();
    let running: Vec<Value> = {
        let seen = app.seen.lock().unwrap();
        seen.iter()
            .flat_map(|(node, s)| s.report.instances.iter().map(move |i| (node, s, i)))
            .map(|(node, s, i)| {
                running(
                    i,
                    modules.get(&i.id),
                    (*node, node_names.get(node)),
                    s.at.elapsed() >= crate::app::SILENT,
                    &live,
                )
            })
            .collect()
    };
    let history: Vec<(Uuid, String, Option<Uuid>, bool, chrono::DateTime<chrono::Utc>, Option<chrono::DateTime<chrono::Utc>>, Option<String>)> =
        sqlx::query_as("SELECT id, module, node, persistent, created_at, ended_at, end_reason FROM instances ORDER BY created_at DESC LIMIT 200").fetch_all(&app.pool).await?;
    let events: Vec<(Uuid, chrono::DateTime<chrono::Utc>, String, String)> = sqlx::query_as(
        "SELECT instance, at, kind, detail FROM instance_events WHERE instance = ANY($1) ORDER BY at DESC LIMIT 500",
    )
    .bind(history.iter().map(|h| h.0).collect::<Vec<_>>())
    .fetch_all(&app.pool)
    .await?;
    let history: Vec<Value> = history
        .into_iter()
        .map(|(id, module, node, persistent, created, ended, reason)| {
            json!({
                "id": id, "module": module, "node_name": node.and_then(|n| node_names.get(&n).cloned()), "persistent": persistent,
                "created_at": created, "ended_at": ended, "end_reason": reason,
                "events": events.iter().filter(|e| e.0 == id).take(20).map(|e| json!({"at": e.1, "kind": e.2, "detail": e.3})).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Json(
        json!({"running": running, "history": history, "settled": live.settled}),
    ))
}

/// The module an instance runs, with the owner's settings.
async fn module_of(app: &App, instance: Uuid) -> anyhow::Result<Option<(String, Manifest)>> {
    let row: Option<(String, Value, Value)> =
        sqlx::query_as("SELECT m.name, v.manifest, m.setting_values FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE m.instance = $1").bind(instance).fetch_optional(&app.pool).await?;
    Ok(match row {
        Some((name, m, values)) => Some((name, settings::applied(&serde_json::from_value(m)?, &values))),
        None => None,
    })
}

async fn controls_of(app: &App, instance: Uuid) -> Result<(String, Manifest, Vec<controls::Control>), ApiError> {
    let Some((name, m)) = module_of(app, instance).await? else {
        return Err(ApiError(StatusCode::NOT_FOUND, "no module runs this server".into()));
    };
    let lobby = db::setting(&app.pool, keys::LOBBY).await?.as_ref() == Some(&name);
    let controls = controls::of(&m, lobby);
    Ok((name, m, controls))
}

/// One server: how it runs, what it may use, who is on it, and its controls. Velocity's own page shows
/// everyone who is online.
pub async fn one(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Out {
    let (name, m, controls) = controls_of(&app, id).await?;
    let live = app.game.snapshot().await;
    let node_names: HashMap<Uuid, String> = sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM nodes")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect();
    let report = {
        let seen = app.seen.lock().unwrap();
        seen.iter().find_map(|(node, s)| {
            let i = s.report.instances.iter().find(|i| i.id == id)?;
            Some(running(
                i,
                Some(&name),
                (*node, node_names.get(node)),
                s.at.elapsed() >= crate::app::SILENT,
                &live,
            ))
        })
    };
    let velocity = m.platform() == Some(Platform::Velocity);
    let mut here: Vec<_> = live
        .online
        .iter()
        .filter(|p| velocity || p.instance == Some(id))
        .collect();
    here.sort_by_key(|p| p.name.to_lowercase());
    Ok(Json(json!({
        "id": id, "module": name, "label": m.label, "platform": m.platform, "running": report,
        "limits": {"memory_mb": m.memory_mb(), "cpus": m.cpus, "cpu_weight": m.cpu_weight.unwrap_or(100), "slots": m.slots},
        "players": here, "controls": controls,
    })))
}

/// Everyone who is online, and where.
pub async fn players(State(app): State<Arc<App>>) -> Out {
    let mut online = app.game.snapshot().await.online;
    online.sort_by_key(|p| p.name.to_lowercase());
    Ok(Json(json!(online)))
}

#[derive(Deserialize)]
pub struct Run {
    /// For a control on a player.
    player: Option<Uuid>,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

pub async fn control(
    State(app): State<Arc<App>>,
    Path((id, control)): Path<(Uuid, String)>,
    Json(r): Json<Run>,
) -> Out {
    let (_, _, controls) = controls_of(&app, id).await?;
    controls::run(&app, id, &controls, &control, r.player, &r.values)
        .await
        .map_err(refuse)?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct LogQuery {
    lines: Option<u32>,
}

/// The end of an instance's log, from systemd's journal on its node.
pub async fn log(State(app): State<Arc<App>>, Path(id): Path<Uuid>, Query(q): Query<LogQuery>) -> Out {
    let Some(node) = app.node_of(id) else {
        return Err(refuse("no node reports this instance"));
    };
    let answer = app
        .ask(
            node,
            id,
            RequestKind::Log {
                lines: q.lines.unwrap_or(200).clamp(1, 2000),
            },
        )
        .await
        .map_err(|e| ApiError(StatusCode::GATEWAY_TIMEOUT, e))?;
    if !answer.ok {
        return Err(refuse(
            answer
                .result
                .as_str()
                .unwrap_or("the agent could not read the log")
                .to_string(),
        ));
    }
    Ok(Json(json!({"lines": answer.result})))
}
