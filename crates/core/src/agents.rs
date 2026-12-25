//! The link to the agents: enrolment with the install command's one time token, the call every
//! two seconds, downloads from the store, the agent's own program, and the install script.
//!
//! The core never sends a command such as "start this". It hands out the complete list, and the
//! agent compares it with reality and fixes the difference. It gives no list to an agent whose
//! link version it does not support.

use crate::app::{App, Seen};
use crate::auth::{new_token, token_hash};
use crate::game::Reported;
use crate::inventory;
use crate::lists::{self, NODE_COLUMNS, NodeRow};
use crate::web::{bad, unauthorized};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use messages::agent::{Facts, PROTOCOL, STATUS_UNSUPPORTED, Sync, SyncAnswer};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

pub fn routes() -> axum::Router<Arc<App>> {
    axum::Router::new()
        .route("/api/agent/enroll", post(enroll))
        .route("/api/agent/sync", post(sync))
        .route("/api/agent/store/{sha}", get(store_file))
        .route("/api/agent/binary/{arch}", get(binary))
        .route("/install-agent.sh", get(install_script))
}

/// The node a request's token belongs to.
async fn node_of(app: &App, headers: &HeaderMap) -> Option<NodeRow> {
    let token = headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
    let hash = token_hash(token)?;
    sqlx::query_as::<_, NodeRow>(sqlx::AssertSqlSafe(format!(
        "SELECT {NODE_COLUMNS} FROM nodes WHERE token_hash = $1"
    )))
    .bind(hash)
    .fetch_optional(&app.pool)
    .await
    .ok()?
}

#[derive(Deserialize)]
struct Enroll {
    token: String,
    #[serde(default)]
    protocol: u32,
    facts: Facts,
}

/// Trades the one time token from the install command for the node's own token. The token works
/// once, and only for a day.
async fn enroll(State(app): State<Arc<App>>, headers: HeaderMap, Json(e): Json<Enroll>) -> Response {
    if e.protocol != PROTOCOL {
        return (
            StatusCode::from_u16(STATUS_UNSUPPORTED).unwrap(),
            Json(serde_json::json!({"error": "this agent's link version is not supported by the core"})),
        )
            .into_response();
    }
    let Some(hash) = token_hash(&e.token) else {
        return unauthorized("that is not an install token");
    };
    let token = new_token();
    // On the core's own machine the install script calls the core directly. The node then keeps to that
    // address, so a single machine never depends on the public one.
    let origin = request_origin(&headers);
    let direct = if is_loopback(&origin) { origin } else { String::new() };
    let row: Result<Option<(Uuid, String)>, _> = sqlx::query_as(
        "UPDATE nodes SET token_hash = $1, enroll_hash = NULL, enroll_expires = NULL, arch = $2, facts = $3,          memory_mb = CASE WHEN memory_mb = 0 THEN $4 ELSE memory_mb END,          core_url = CASE WHEN core_url = '' THEN $5 ELSE core_url END          WHERE enroll_hash = $6 AND enroll_expires > now() RETURNING id, name",
    )
    .bind(token_hash(&token))
    .bind(&e.facts.arch)
    .bind(serde_json::to_value(&e.facts).expect("facts are plain data"))
    .bind(budget_for(e.facts.memory_mb))
    .bind(direct)
    .bind(hash)
    .fetch_optional(&app.pool)
    .await;
    let (id, name) = match row {
        Ok(Some(node)) => node,
        Ok(None) => {
            return unauthorized(
                "this install token is unknown, used already, or older than a day: make a new command on the Nodes page",
            );
        }
        Err(err) => return bad(StatusCode::INTERNAL_SERVER_ERROR, &format!("{err}")),
    };
    tracing::info!("node {name} ({id}) enrolled from {}", e.facts.hostname);
    app.resolve.notify_one();
    Json(serde_json::json!({"token": token})).into_response()
}

/// The memory a node's servers may take together, unless the owner says otherwise: all the machine has but
/// 1 GB, which the system and the agent keep, and at least half of it.
fn budget_for(memory_mb: u64) -> i64 {
    memory_mb.saturating_sub(1024).max(memory_mb / 2) as i64
}

/// Whether an address such as `http://127.0.0.1:8740` or `localhost` means the machine that uses it.
pub fn is_loopback(origin: &str) -> bool {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => rest.split(':').next().unwrap_or(""),
    };
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

async fn sync(State(app): State<Arc<App>>, headers: HeaderMap, Json(report): Json<Sync>) -> Response {
    let Some(node) = node_of(&app, &headers).await else {
        return unauthorized("this node's token is not known: the node was removed in the panel");
    };
    let theirs = report.protocol;
    match handle(&app, &node, report).await {
        Ok(Some(answer)) => Json(answer).into_response(),
        Ok(None) => {
            let error =
                format!("the core speaks link version {PROTOCOL}, the agent {theirs}: update the agent from this core");
            (
                StatusCode::from_u16(STATUS_UNSUPPORTED).unwrap(),
                Json(serde_json::json!({"error": error})),
            )
                .into_response()
        }
        Err(e) => {
            tracing::warn!("sync of node {}: {e:#}", node.name);
            bad(StatusCode::INTERNAL_SERVER_ERROR, &format!("{e:#}"))
        }
    }
}

/// None for an agent of another link version. Its report still counts, so the panel and Velocity know what
/// runs there. Only the list is held back, which it might misread.
async fn handle(app: &Arc<App>, node: &NodeRow, report: Sync) -> anyhow::Result<Option<SyncAnswer>> {
    if node.arch.as_deref() != Some(report.facts.arch.as_str()) {
        sqlx::query("UPDATE nodes SET arch = $1, facts = $2 WHERE id = $3")
            .bind(&report.facts.arch)
            .bind(serde_json::to_value(&report.facts)?)
            .bind(node.id)
            .execute(&app.pool)
            .await?;
        app.resolve.notify_one();
    }
    let previous = app.seen.lock().unwrap().get(&node.id).map(|s| s.report.clone());
    record_events(app, previous.as_ref(), &report).await?;
    app.deliver(report.answers.clone());

    // The game side learns what runs where. What the panel knows of each instance: its module,
    // slots and whether it carries a bridge. A running server keeps the player limit it started with.
    let modules = inventory::modules(&app.pool).await?;
    let reported = report
        .instances
        .iter()
        .filter_map(|i| {
            let module = modules.iter().find(|m| m.instance == Some(i.id))?;
            let m = module.applied();
            Some(Reported {
                id: i.id,
                module: module.name.clone(),
                slots: i.slots.unwrap_or(m.slots),
                bridge: m.bridge,
                port: i.port,
                state: i.state,
                ready: i.ready,
            })
        })
        .collect();
    app.game.agent(node.id, node.game_address.clone(), reported);

    let (held, supported) = (report.list, report.protocol == PROTOCOL);
    app.seen.lock().unwrap().insert(
        node.id,
        Seen {
            at: Instant::now(),
            report,
            unsupported: !supported,
        },
    );
    if !supported {
        return Ok(None);
    }
    let (list, waiting) = lists::for_node(app, node, &modules).await?;
    app.waiting.lock().unwrap().insert(node.id, waiting);
    Ok(Some(SyncAnswer {
        list: (held != list.version).then_some(list),
        requests: app.take_requests(node.id),
    }))
}

/// Keeps how runs ended in the history: a crash, or a kill for using too much memory, also when
/// systemd has restarted the server since.
async fn record_events(app: &App, previous: Option<&Sync>, report: &Sync) -> anyhow::Result<()> {
    for i in &report.instances {
        let Some(exit) = &i.last_exit else { continue };
        let before = previous
            .and_then(|p| p.instances.iter().find(|x| x.id == i.id))
            .and_then(|x| x.last_exit.as_ref());
        if before.is_some_and(|b| b.at == exit.at) {
            continue;
        }
        let kind = match exit.kind {
            messages::agent::ExitKind::Clean => "ended",
            messages::agent::ExitKind::Crash => "crash",
            messages::agent::ExitKind::OutOfMemory => "out_of_memory",
        };
        // The agent reports the last end with every call. After a restart of the core that is news again,
        // and the database keeps it once.
        sqlx::query(
            "INSERT INTO instance_events (instance, at, kind, detail) VALUES ($1, to_timestamp($2), $3, $4) \
             ON CONFLICT DO NOTHING",
        )
        .bind(i.id)
        .bind(exit.at as f64)
        .bind(kind)
        .bind(&exit.detail)
        .execute(&app.pool)
        .await?;
    }
    Ok(())
}

async fn store_file(State(app): State<Arc<App>>, headers: HeaderMap, Path(sha): Path<String>) -> Response {
    if node_of(&app, &headers).await.is_none() {
        return unauthorized("this node's token is not known");
    }
    if !app.store.has(&sha) {
        return bad(StatusCode::NOT_FOUND, "the store has no such file");
    }
    match tokio::fs::File::open(app.store.path(&sha)).await {
        Ok(f) => {
            let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
            (
                [
                    (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                    (header::CONTENT_LENGTH, len.to_string()),
                ],
                Body::from_stream(tokio_util::io::ReaderStream::new(f)),
            )
                .into_response()
        }
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// The agent for one processor architecture, shipped inside the core, so their versions can
/// never drift apart. It holds no secret.
async fn binary(Path(arch): Path<String>) -> Response {
    let data: &'static [u8] = match arch.as_str() {
        "x86_64" => crate::web::AGENT_X86_64,
        "aarch64" => crate::web::AGENT_AARCH64,
        _ => &[],
    };
    if data.is_empty() {
        return bad(
            StatusCode::NOT_FOUND,
            &format!("this core was built without the agent for {arch}"),
        );
    }
    ([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response()
}

/// The install script, with the address it was fetched from as the core's address, so a node
/// uses the same way to the core that its install command used.
async fn install_script(headers: HeaderMap) -> Response {
    let core = request_origin(&headers);
    let script = include_str!("../../../scripts/install-agent.sh")
        .replace("{{CORE}}", &core)
        .replace("{{NAME}}", messages::NAME);
    ([(header::CONTENT_TYPE, "text/x-shellscript; charset=utf-8")], script).into_response()
}

/// The scheme and host a request came in by, as Cloudflare passes them on. The host ends up in the install
/// script, which runs as root, so only what a host name can hold is taken from the request.
pub fn request_origin(headers: &HeaderMap) -> String {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c)))
        .unwrap_or("127.0.0.1");
    let proto = match headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) {
        Some("https") => "https",
        _ => "http",
    };
    format!("{proto}://{host}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn a_node_on_the_cores_machine_is_told_apart() {
        for own in [
            "http://127.0.0.1:8740",
            "http://localhost:8740",
            "http://[::1]:8740",
            "127.0.0.1",
        ] {
            assert!(is_loopback(own), "{own}");
        }
        for other in [
            "https://machines.example.net",
            "http://10.0.0.2:8740",
            "http://[fd00::2]:8740",
            "",
        ] {
            assert!(!is_loopback(other), "{other}");
        }
    }

    #[test]
    fn the_budget_leaves_the_system_its_share() {
        assert_eq!([1024, 2048, 16087, 65536].map(budget_for), [512, 1024, 15063, 64512]);
    }

    #[test]
    fn the_install_script_gets_a_host_name_only() {
        let origin = |host: &str, proto: Option<&str>| {
            let mut h = HeaderMap::new();
            h.insert("host", HeaderValue::from_str(host).unwrap());
            if let Some(p) = proto {
                h.insert("x-forwarded-proto", HeaderValue::from_str(p).unwrap());
            }
            request_origin(&h)
        };
        assert_eq!(
            origin("machines.example.net", Some("https")),
            "https://machines.example.net"
        );
        assert_eq!(origin("127.0.0.1:8740", None), "http://127.0.0.1:8740");
        assert_eq!(origin("x\"; reboot; \"", Some("javascript")), "http://127.0.0.1");
    }
}
