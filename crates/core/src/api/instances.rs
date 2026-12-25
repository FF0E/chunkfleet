//! Instances: what runs right now, the history, one server with its players and controls, and its log.

use super::{ApiError, Out, refuse};
use crate::app::{App, SILENT};
use crate::controls::{self, Control, Runs};
use crate::db::{self, keys};
use crate::game::Snapshot;
use crate::inventory::{self, Module};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use messages::agent::{InstanceReport, Platform, RequestKind, State as AgentState};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use uuid::Uuid;

/// What an agent last said about one instance.
struct Reported {
    report: InstanceReport,
    node: Uuid,
    /// The node has not called for a while, so the report is its last word.
    silent: bool,
}

fn reported(app: &App, id: Uuid) -> Option<Reported> {
    let seen = app.seen.lock().unwrap();
    seen.iter().find_map(|(node, s)| {
        let report = s.report.instances.iter().find(|i| i.id == id)?.clone();
        Some(Reported {
            report,
            node: *node,
            silent: s.at.elapsed() >= SILENT,
        })
    })
}

async fn node_names(app: &App) -> Result<HashMap<Uuid, String>, ApiError> {
    Ok(sqlx::query_as("SELECT id, name FROM nodes")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect())
}

/// One running server as the panel shows it: its agent's report with what its module and the live list add.
fn running(r: &Reported, module: Option<&Module>, node_name: Option<&String>, live: &Snapshot) -> Value {
    let i = &r.report;
    let l = live.instances.iter().find(|(x, _)| x.id == i.id).map(|(x, _)| x);
    let m = module.map(Module::applied);
    json!({
        "id": i.id, "module": module.map(|m| &m.name), "label": m.as_ref().and_then(|m| m.label.as_ref()),
        "platform": m.as_ref().and_then(|m| m.platform.as_ref()),
        "node": r.node, "node_name": node_name,
        "state": i.state, "ready": i.ready, "port": i.port, "since": i.since, "restart": i.restart, "stale": i.stale,
        "last_exit": i.last_exit, "error": i.error, "cpu": i.cpu,
        "memory_mb": i.memory_mb, "memory_limit_mb": m.as_ref().map(|m| m.memory_mb()),
        "ticks": i.ticks, "pace": i.ticks.map(crate::notices::pace),
        "players": l.map(|l| l.players), "slots": l.map(|l| l.slots).or(m.as_ref().map(|m| m.slots)),
        "live_state": l.map(|l| l.state), "address": l.map(|l| &l.address),
        "bridge_connected": live.bridges.contains(&i.id), "silent": r.silent,
    })
}

#[derive(sqlx::FromRow)]
struct Past {
    id: Uuid,
    module: String,
    node: Option<Uuid>,
    persistent: bool,
    created_at: DateTime<Utc>,
    ended_at: Option<DateTime<Utc>>,
    end_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Event {
    instance: Uuid,
    at: DateTime<Utc>,
    kind: String,
    detail: String,
}

pub async fn list(State(app): State<Arc<App>>) -> Out {
    let live = app.game.snapshot().await;
    let node_names = node_names(&app).await?;
    let modules = inventory::modules(&app.pool).await?;
    let reports: Vec<Reported> = {
        let seen = app.seen.lock().unwrap();
        seen.iter()
            .flat_map(|(node, s)| {
                s.report.instances.iter().map(|i| Reported {
                    report: i.clone(),
                    node: *node,
                    silent: s.at.elapsed() >= SILENT,
                })
            })
            .collect()
    };
    let running: Vec<Value> = reports
        .iter()
        .map(|r| {
            let module = modules.iter().find(|m| m.instance == Some(r.report.id));
            running(r, module, node_names.get(&r.node), &live)
        })
        .collect();
    // The newest of every instance there ever was, with what happened to each.
    let history: Vec<Past> = sqlx::query_as(
        "SELECT id, module, node, persistent, created_at, ended_at, end_reason FROM instances \
         ORDER BY created_at DESC LIMIT 100",
    )
    .fetch_all(&app.pool)
    .await?;
    let events: Vec<Event> = sqlx::query_as(
        "SELECT instance, at, kind, detail FROM instance_events WHERE instance = ANY($1) ORDER BY at DESC LIMIT 500",
    )
    .bind(history.iter().map(|h| h.id).collect::<Vec<_>>())
    .fetch_all(&app.pool)
    .await?;
    let history: Vec<Value> = history
        .into_iter()
        .map(|h| {
            let mine: Vec<Value> = events
                .iter()
                .filter(|e| e.instance == h.id)
                .take(20)
                .map(|e| json!({"at": e.at, "kind": e.kind, "detail": e.detail}))
                .collect();
            json!({
                "id": h.id, "module": h.module, "node_name": h.node.and_then(|n| node_names.get(&n)),
                "persistent": h.persistent, "created_at": h.created_at, "ended_at": h.ended_at,
                "end_reason": h.end_reason, "events": mine,
            })
        })
        .collect();
    Ok(Json(
        json!({"running": running, "history": history, "settled": live.settled}),
    ))
}

/// The module that owns an instance, what its agent last said about it, and what can be done with it right now.
async fn server(app: &App, id: Uuid) -> Result<(Module, Option<Reported>, Vec<Control>), ApiError> {
    let Some(module) = inventory::of_instance(&app.pool, id).await? else {
        return Err(ApiError(StatusCode::NOT_FOUND, "no module runs this server".into()));
    };
    let report = reported(app, id);
    let runs = match report.as_ref().map(|r| r.report.state) {
        _ if !module.switched_on => Runs::Off,
        Some(AgentState::Running) => Runs::Ready,
        _ => Runs::NotReady,
    };
    let lobby = db::setting(&app.pool, keys::LOBBY).await?.as_ref() == Some(&module.name);
    let controls = controls::of(&module.applied(), lobby, runs);
    Ok((module, report, controls))
}

/// One server: how it runs, what it may use, who is on it, and its controls. Velocity's own page shows
/// everyone who is online.
pub async fn one(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Out {
    let (module, report, controls) = server(&app, id).await?;
    let m = module.applied();
    let live = app.game.snapshot().await;
    let node_names = node_names(&app).await?;
    // A server that is switched off is on no agent's report, and still lives on its module's node.
    let node = report.as_ref().map(|r| r.node).or(module.node);
    let running = report
        .as_ref()
        .map(|r| running(r, Some(&module), node_names.get(&r.node), &live));
    let velocity = m.platform() == Some(Platform::Velocity);
    let mut here: Vec<_> = live
        .online
        .iter()
        .filter(|p| velocity || p.instance == Some(id))
        .collect();
    here.sort_by_key(|p| p.name.to_lowercase());
    // The machine's own addresses, which is where players reach a Velocity on it.
    let addresses: Vec<String> = node
        .and_then(|n| {
            let seen = app.seen.lock().unwrap();
            seen.get(&n).map(|s| s.report.facts.addresses.clone())
        })
        .unwrap_or_default();
    Ok(Json(json!({
        "id": id, "module": module.name, "label": m.label, "platform": m.platform,
        "node": node, "node_name": node.and_then(|n| node_names.get(&n)), "node_addresses": addresses,
        "switched_on": module.switched_on,
        // Where its world lies on that node, as the agent lays its folders out.
        "folder": format!("/opt/{}/persistent/{id}", messages::NAME),
        "running": running,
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

/// Runs one of the controls the server offers right now. `message` is what the panel should say, when the
/// control has something to say.
pub async fn control(
    State(app): State<Arc<App>>,
    Path((id, control)): Path<(Uuid, String)>,
    Json(r): Json<Run>,
) -> Out {
    let (module, _, controls) = server(&app, id).await?;
    let velocity = module.manifest.platform() == Some(Platform::Velocity);
    let message = controls::run(&app, id, velocity, &controls, &control, r.player, &r.values)
        .await
        .map_err(refuse)?;
    if control == "start" {
        app.resolve.notify_one();
    }
    Ok(Json(json!({"ok": true, "message": message})))
}

#[derive(Deserialize)]
pub struct LogQuery {
    lines: Option<u32>,
}

/// The end of an instance's log, from systemd's journal on its node, also for a server that has stopped.
pub async fn log(State(app): State<Arc<App>>, Path(id): Path<Uuid>, Query(q): Query<LogQuery>) -> Out {
    let node = match app.node_of(id) {
        Some(node) => Some(node),
        None => inventory::of_instance(&app.pool, id).await?.and_then(|m| m.node),
    };
    let Some(node) = node else {
        return Err(refuse("no node knows this instance"));
    };
    let lines = q.lines.unwrap_or(200).clamp(1, 2000);
    let answer = app
        .ask(node, id, RequestKind::Log { lines })
        .await
        .map_err(|e| ApiError(StatusCode::GATEWAY_TIMEOUT, e))?;
    if !answer.ok {
        let why = answer.result.as_str().unwrap_or("the agent could not read the log");
        return Err(refuse(why.to_string()));
    }
    Ok(Json(json!({"lines": answer.result})))
}
