//! The panel's API, which the pages use: sign in, nodes, modules, instances, settings and
//! notices. Every route but signing in needs the admin password, and writes sent from another
//! site's page are refused.

use crate::app::App;
use crate::auth;
use crate::controls;
use crate::db::{self, keys};
use crate::fields::Kind;
use crate::game::Snapshot;
use crate::lists::{NODE_COLUMNS, NodeRow};
use crate::modules::{self, Manifest};
use crate::notices;
use crate::resolve::Pin;
use crate::settings;
use crate::web::bad;
use axum::Json;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use messages::agent::{FileKind, InstanceReport, Platform, RequestKind};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

/// An error answer: `{"error": "..."}` with a status.
pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        bad(self.0, &self.1)
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        let e: anyhow::Error = e.into();
        tracing::warn!("{e:#}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

fn refuse(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

type Out = Result<Json<Value>, ApiError>;

pub fn routes(app: Arc<App>) -> axum::Router<Arc<App>> {
    let admin = axum::Router::new()
        .route("/api/nodes", get(nodes).post(add_node))
        .route("/api/nodes/{id}", axum::routing::patch(edit_node).delete(remove_node))
        .route("/api/nodes/{id}/install", post(install_command))
        .route("/api/modules", get(modules))
        .route(
            "/api/modules/upload",
            post(upload).layer(DefaultBodyLimit::max(1 << 30)),
        )
        .route("/api/modules/import", post(import))
        .route(
            "/api/modules/{name}",
            axum::routing::patch(edit_module).delete(remove_module),
        )
        .route("/api/modules/{name}/activate", post(activate))
        .route("/api/modules/{name}/switch", post(switch))
        .route("/api/modules/{name}/restart", post(restart))
        .route("/api/modules/{name}/close", post(close))
        .route("/api/instances", get(instances))
        .route("/api/instances/{id}", get(instance))
        .route("/api/instances/{id}/log", get(log))
        .route("/api/instances/{id}/controls/{control}", post(control))
        .route("/api/players", get(players))
        .route("/api/settings", get(settings).patch(edit_settings))
        .route("/api/notices", get(list_notices))
        .layer(middleware::from_fn_with_state(app, require_admin));
    axum::Router::new()
        .route("/api/session", get(session).post(sign_in).delete(sign_out))
        .merge(admin)
}

async fn require_admin(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    if !auth::same_origin(req.method(), req.headers()) {
        return bad(StatusCode::FORBIDDEN, "the request came from another site's page");
    }
    let ok = match auth::presented(req.headers()) {
        Some(p) => auth::is_admin(&app.pool, &p).await.unwrap_or(false),
        None => false,
    };
    if !ok {
        return bad(StatusCode::UNAUTHORIZED, "sign in with the admin password");
    }
    next.run(req).await
}

// ------------------------------------------------------------------------------------ session

async fn session(State(app): State<Arc<App>>, headers: HeaderMap) -> Out {
    let signed_in = match auth::presented(&headers) {
        Some(p) => auth::is_admin(&app.pool, &p).await?,
        None => false,
    };
    Ok(Json(json!({"signed_in": signed_in, "name": messages::NAME})))
}

#[derive(Deserialize)]
struct SignIn {
    password: String,
}

async fn sign_in(State(app): State<Arc<App>>, headers: HeaderMap, Json(s): Json<SignIn>) -> Response {
    if !auth::same_origin(&axum::http::Method::POST, &headers) {
        return bad(StatusCode::FORBIDDEN, "the request came from another site's page");
    }
    match auth::is_admin(&app.pool, s.password.trim()).await {
        Ok(true) => (
            StatusCode::NO_CONTENT,
            [(header::SET_COOKIE, auth::session_cookie(s.password.trim(), &headers))],
        )
            .into_response(),
        Ok(false) => bad(StatusCode::UNAUTHORIZED, "that is not the admin password"),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, &format!("{e:#}")),
    }
}

async fn sign_out() -> Response {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, auth::clear_cookie())]).into_response()
}

// ------------------------------------------------------------------------------------ nodes

async fn nodes(State(app): State<Arc<App>>) -> Out {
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
struct NewNode {
    name: String,
}

async fn add_node(State(app): State<Arc<App>>, headers: HeaderMap, Json(n): Json<NewNode>) -> Out {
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

async fn install_command(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<Uuid>) -> Out {
    Ok(Json(json!({"command": new_install(&app, id, &headers).await?})))
}

#[derive(Deserialize)]
struct NodeEdit {
    name: Option<String>,
    memory_mb: Option<i64>,
    game_address: Option<String>,
    port_min: Option<i32>,
    port_max: Option<i32>,
    core_url: Option<String>,
    compression: Option<bool>,
    accepts: Option<Vec<String>>,
}

async fn edit_node(State(app): State<Arc<App>>, Path(id): Path<Uuid>, Json(e): Json<NodeEdit>) -> Out {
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
async fn remove_node(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Out {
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

// ------------------------------------------------------------------------------------ modules

async fn modules(State(app): State<Arc<App>>) -> Out {
    let rows: Vec<(String, bool, Option<String>, Value, bool, Option<Uuid>, bool, i64, Option<Uuid>)> =
        sqlx::query_as("SELECT name, layer, active, setting_values, closing, persistent_node, switched_on, restart, instance FROM modules ORDER BY layer, name").fetch_all(&app.pool).await?;
    let versions: Vec<(
        String,
        String,
        Value,
        Option<Value>,
        String,
        chrono::DateTime<chrono::Utc>,
    )> = sqlx::query_as(
        "SELECT sha256, module, manifest, pinned, origin, uploaded_at FROM module_versions ORDER BY uploaded_at DESC",
    )
    .fetch_all(&app.pool)
    .await?;
    let accepts: Vec<(Uuid, String)> = sqlx::query_as("SELECT node, module FROM accepted_modules")
        .fetch_all(&app.pool)
        .await?;
    let network: BTreeSet<String> = sqlx::query_scalar::<_, String>("SELECT name FROM network_values")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect();
    let mut out = Vec::new();
    for (name, layer, active, values, closing, node, on, restart, instance) in rows {
        let mine: Vec<&(
            String,
            String,
            Value,
            Option<Value>,
            String,
            chrono::DateTime<chrono::Utc>,
        )> = versions.iter().filter(|v| v.1 == name).collect();
        let current = mine.iter().find(|v| Some(&v.0) == active.as_ref());
        let described_by: Option<Manifest> = current.and_then(|v| serde_json::from_value(v.2.clone()).ok());
        let pin: Option<Pin> = current
            .and_then(|v| v.3.clone())
            .and_then(|p| serde_json::from_value(p).ok());
        let mut described = Vec::new();
        let mut missing = Vec::new();
        for s in described_by.iter().flat_map(settings::all) {
            let set = values.get(&s.field.name).and_then(Value::as_str).unwrap_or("");
            if settings::value(&values, &s.field).is_none()
                && s.field.default.is_none()
                && described_by
                    .as_ref()
                    .is_some_and(|m| m.settings.contains_key(&s.field.name))
                && !network.contains(&s.field.name)
            {
                missing.push(s.field.name.clone());
            }
            let secret = s.field.kind == Kind::Secret;
            let mut d = serde_json::to_value(&s)?;
            d["value"] = if secret || set.is_empty() {
                Value::Null
            } else {
                json!(set)
            };
            d["has_value"] = json!(!set.is_empty());
            // A new version may no longer allow what is set; its default counts then.
            d["problem"] = json!(s.field.check(set).err());
            described.push(d);
        }
        // What it runs with: its own description with the owner's settings.
        let manifest = described_by.map(|m| settings::applied(&m, &values));
        out.push(json!({
            "name": name, "layer": layer, "active": active,
            "label": manifest.as_ref().and_then(|m| m.label.clone()), "icon": manifest.as_ref().and_then(|m| m.icon.clone()),
            "order": manifest.as_ref().map(|m| m.order), "platform": manifest.as_ref().and_then(|m| m.platform.clone()),
            "version": manifest.as_ref().and_then(|m| m.version.clone()), "persistent": manifest.as_ref().map(|m| m.persistent()),
            "bridge": manifest.as_ref().map(|m| m.bridge), "memory_mb": manifest.as_ref().map(|m| m.memory_mb()),
            "slots": manifest.as_ref().map(|m| m.slots), "base": manifest.as_ref().map(|m| m.base.clone()).unwrap_or_default(),
            "build": pin.map(|p| p.build),
            "versions": mine.iter().map(|v| json!({"sha256": v.0, "origin": v.4, "uploaded_at": v.5, "active": Some(&v.0) == active.as_ref()})).collect::<Vec<_>>(),
            "settings": described, "missing": missing, "closing": closing,
            "nodes": accepts.iter().filter(|(_, m)| *m == name).map(|(n, _)| n).collect::<Vec<_>>(),
            "node": node, "switched_on": on, "restart": restart, "instance": instance,
        }));
    }
    Ok(Json(json!(out)))
}

/// Takes a module's zip from the store's temporary folder: checks it, stores it, and adds it as a new
/// version of its module. The first version of a module becomes its active one.
async fn add_version(app: &Arc<App>, tmp: &std::path::Path, origin: &str) -> Out {
    let path = tmp.to_path_buf();
    let inspected = tokio::task::spawn_blocking(move || modules::inspect(&path))
        .await?
        .map_err(|e| refuse(format!("{e:#}")))?;
    let m = &inspected.manifest;
    // Every placeholder needs a setting, an address or a value the agent fills behind it.
    let mut declared: BTreeSet<String> = m.settings.keys().cloned().collect();
    for b in &m.base {
        let lm: Option<Value> = sqlx::query_scalar("SELECT v.manifest FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE m.name = $1 AND m.layer").bind(b).fetch_optional(&app.pool).await?;
        match lm.and_then(|v| serde_json::from_value::<Manifest>(v).ok()) {
            Some(lm) => declared.extend(lm.settings.keys().cloned()),
            None => {
                return Err(refuse(format!(
                    "{} names the shared layer {b}, which has not been uploaded yet: upload the layer first",
                    m.name
                )));
            }
        }
    }
    let network: BTreeSet<String> = sqlx::query_scalar::<_, String>("SELECT name FROM network_values")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect();
    let unbacked = modules::unbacked(&inspected.placeholders, &declared, &network, &m.extra_ports());
    if !unbacked.is_empty() {
        return Err(refuse(format!(
            "these placeholders have no setting or address behind them: {}. Declare them under [settings] or add them on the Settings page.",
            unbacked
                .iter()
                .map(|n| format!("${{{n}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    let (sha, size) = crate::store::hash_file(tmp).await?;
    app.store.adopt(tmp, &sha, size, FileKind::Zip, origin).await?;
    let existing: Option<bool> = sqlx::query_scalar("SELECT layer FROM modules WHERE name = $1")
        .bind(&m.name)
        .fetch_optional(&app.pool)
        .await?;
    if existing.is_some_and(|l| l != m.layer) {
        return Err(refuse(format!(
            "{} exists already as a {}, and a new version cannot change that",
            m.name,
            if m.layer { "module that runs" } else { "shared layer" }
        )));
    }
    let mut tx = app.pool.begin().await?;
    sqlx::query("INSERT INTO modules (name, layer) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING")
        .bind(&m.name)
        .bind(m.layer)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO module_versions (sha256, module, manifest, origin) VALUES ($1, $2, $3, $4) ON CONFLICT (sha256) DO NOTHING")
        .bind(&sha)
        .bind(&m.name)
        .bind(serde_json::to_value(m)?)
        .bind(origin)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE modules SET active = $1 WHERE name = $2 AND active IS NULL")
        .bind(&sha)
        .bind(&m.name)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    app.resolve.notify_one();
    crate::push_modules(app).await;
    tracing::info!("module {} version {sha} added from {origin}", m.name);
    Ok(Json(json!({"name": m.name, "sha256": sha})))
}

async fn upload(State(app): State<Arc<App>>, mut form: Multipart) -> Out {
    while let Some(mut field) = form.next_field().await.map_err(|e| refuse(e.to_string()))? {
        if field.name() != Some("file") {
            continue;
        }
        let tmp = app.store.tmp_dir().join(format!("upload-{}", Uuid::new_v4()));
        let name = field.file_name().unwrap_or("upload.zip").to_string();
        let result = async {
            let mut out = tokio::fs::File::create(&tmp).await?;
            while let Some(chunk) = field.chunk().await.map_err(|e| refuse(e.to_string()))? {
                out.write_all(&chunk).await?;
            }
            out.sync_all().await?;
            add_version(&app, &tmp, &format!("upload {name}")).await
        }
        .await;
        // Also when the upload broke off half way.
        let _ = tokio::fs::remove_file(&tmp).await;
        return result;
    }
    Err(refuse("no file in the upload"))
}

#[derive(Deserialize)]
struct Import {
    url: String,
}

/// Imports a module from an address, for zips beyond Cloudflare's upload limit. The core
/// downloads it itself; it is checked as strictly as an upload.
async fn import(State(app): State<Arc<App>>, Json(i): Json<Import>) -> Out {
    if !i.url.starts_with("https://") && !i.url.starts_with("http://") {
        return Err(refuse("the address must start with https:// or http://"));
    }
    let sha = app
        .store
        .download(&i.url, None, FileKind::Zip, 4 << 30)
        .await
        .map_err(|e| refuse(format!("{e:#}")))?;
    let tmp = app.store.tmp_dir().join(format!("import-{}", Uuid::new_v4()));
    tokio::fs::copy(app.store.path(&sha), &tmp).await?;
    let result = add_version(&app, &tmp, &i.url).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    result
}

#[derive(Deserialize)]
struct ModuleEdit {
    /// Settings by name. One without a value goes back to the module's default.
    values: Option<BTreeMap<String, Option<String>>>,
    nodes: Option<Vec<Uuid>>,
    /// The node a persistent server runs on. Changing it leaves the old world where it is.
    node: Option<Option<Uuid>>,
}

async fn edit_module(State(app): State<Arc<App>>, Path(name): Path<String>, Json(e): Json<ModuleEdit>) -> Out {
    let mut tx = app.pool.begin().await?;
    let row: Option<(Value, Option<Uuid>, Option<Uuid>, bool, Option<Value>)> = sqlx::query_as(
        "SELECT m.setting_values, m.persistent_node, m.instance, m.switched_on, v.manifest FROM modules m LEFT JOIN module_versions v ON v.sha256 = m.active WHERE m.name = $1 FOR UPDATE OF m",
    )
    .bind(&name)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((mut values, old_node, instance, on, manifest)) = row else {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("there is no module {name}")));
    };
    if let Some(changes) = e.values {
        let known = manifest
            .and_then(|m| serde_json::from_value::<Manifest>(m).ok())
            .map(|m| settings::all(&m))
            .unwrap_or_default();
        let set = values.as_object_mut().expect("an object");
        for (k, v) in changes {
            let Some(s) = known.iter().find(|s| s.field.name == k) else {
                return Err(refuse(format!("{name} has no setting {k}")));
            };
            match s.field.check(v.as_deref().unwrap_or("")).map_err(refuse)? {
                v if v.is_empty() => set.remove(&k),
                v => set.insert(k, json!(v)),
            };
        }
        sqlx::query("UPDATE modules SET setting_values = $1 WHERE name = $2")
            .bind(&values)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(nodes) = e.nodes {
        sqlx::query("DELETE FROM accepted_modules WHERE module = $1")
            .bind(&name)
            .execute(&mut *tx)
            .await?;
        for n in nodes {
            sqlx::query("INSERT INTO accepted_modules (node, module) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                .bind(n)
                .bind(&name)
                .execute(&mut *tx)
                .await?;
        }
    }
    if let Some(node) = e.node
        && node != old_node
    {
        if on {
            return Err(refuse("switch the server off before choosing another node"));
        }
        if let Some(old) = instance {
            // Moving a world between nodes is left out: the old folder stays on its node, and the
            // new node starts a fresh one under a new UUID.
            sqlx::query("UPDATE instances SET ended_at = now(), end_reason = 'moved to another node; its folder stays on the old node' WHERE id = $1").bind(old).execute(&mut *tx).await?;
            sqlx::query("UPDATE modules SET instance = NULL WHERE name = $1")
                .bind(&name)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE modules SET persistent_node = $1 WHERE name = $2")
            .bind(node)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
        if let Some(n) = node {
            sqlx::query("INSERT INTO accepted_modules (node, module) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                .bind(n)
                .bind(&name)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    app.resolve.notify_one();
    crate::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct Activate {
    version: String,
}

/// Switches the active version. A persistent server takes it at its next restart.
async fn activate(State(app): State<Arc<App>>, Path(name): Path<String>, Json(a): Json<Activate>) -> Out {
    let r = sqlx::query("UPDATE modules SET active = $1 WHERE name = $2 AND EXISTS (SELECT 1 FROM module_versions WHERE sha256 = $1 AND module = $2)")
        .bind(&a.version)
        .bind(&name)
        .execute(&app.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(refuse("that version does not belong to this module"));
    }
    app.resolve.notify_one();
    crate::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

/// Switches a persistent server on or off. On the first switch on it gets its UUID, which it
/// keeps for good. Off stops it and leaves its folder alone.
async fn switch(State(app): State<Arc<App>>, Path(name): Path<String>, Json(s): Json<Switch>) -> Out {
    let mut tx = app.pool.begin().await?;
    let row: Option<(bool, Option<String>, Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("SELECT layer, active, persistent_node, instance FROM modules WHERE name = $1 FOR UPDATE")
            .bind(&name)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((layer, active, node, instance)) = row else {
        return Err(ApiError(StatusCode::NOT_FOUND, format!("there is no module {name}")));
    };
    if layer {
        return Err(refuse("a shared layer cannot run by itself"));
    }
    if s.on {
        let Some(active) = active else {
            return Err(refuse("upload the module's zip first"));
        };
        let manifest: Value = sqlx::query_scalar("SELECT manifest FROM module_versions WHERE sha256 = $1")
            .bind(&active)
            .fetch_one(&mut *tx)
            .await?;
        let m: Manifest = serde_json::from_value(manifest)?;
        if !m.persistent() {
            return Err(refuse(
                "modules that start fresh servers need the scheduler, which comes with stage two",
            ));
        }
        let Some(node) = node else {
            return Err(refuse("choose the node it runs on first"));
        };
        if instance.is_none() {
            let id = Uuid::new_v4();
            let token = m.bridge.then(auth::new_token);
            sqlx::query("INSERT INTO instances (id, module, node, version, persistent, bridge_token) VALUES ($1, $2, $3, $4, TRUE, $5)")
                .bind(id)
                .bind(&name)
                .bind(node)
                .bind(&active)
                .bind(token)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE modules SET instance = $1 WHERE name = $2")
                .bind(id)
                .bind(&name)
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query("UPDATE modules SET switched_on = $1 WHERE name = $2")
        .bind(s.on)
        .bind(&name)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    app.resolve.notify_one();
    crate::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

/// Restarting is part of the list too: the agent restarts a server once when it sees a higher
/// restart number.
async fn restart(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    sqlx::query("UPDATE modules SET restart = restart + 1 WHERE name = $1")
        .bind(&name)
        .execute(&app.pool)
        .await?;
    Ok(Json(json!({"ok": true})))
}

/// Closing a module: running matches finish, no new instance starts, nobody is sent to it.
async fn close(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    sqlx::query("UPDATE modules SET closing = NOT closing WHERE name = $1")
        .bind(&name)
        .execute(&app.pool)
        .await?;
    crate::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

/// Removes a module. A persistent server's folder moves to the trash on its node and stays
/// there for a week; its files leave the nodes.
async fn remove_module(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    let used_by: Vec<String> = sqlx::query_scalar(
        "SELECT m.name FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE v.manifest->'base' ? $1",
    )
    .bind(&name)
    .fetch_all(&app.pool)
    .await?;
    if !used_by.is_empty() {
        return Err(refuse(format!("{} still use this shared layer", used_by.join(", "))));
    }
    let mut tx = app.pool.begin().await?;
    if let Some(Some(instance)) = sqlx::query_scalar::<_, Option<Uuid>>("SELECT instance FROM modules WHERE name = $1")
        .bind(&name)
        .fetch_optional(&mut *tx)
        .await?
    {
        sqlx::query("UPDATE instances SET deleted_at = now(), ended_at = COALESCE(ended_at, now()), end_reason = COALESCE(end_reason, 'removed in the panel'), bridge_token = NULL WHERE id = $1")
            .bind(instance)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM modules WHERE name = $1")
        .bind(&name)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // The resolver's next round also deletes the files only this module used.
    app.resolve.notify_one();
    crate::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------------------------------ instances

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

async fn instances(State(app): State<Arc<App>>) -> Out {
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
async fn instance(State(app): State<Arc<App>>, Path(id): Path<Uuid>) -> Out {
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
async fn players(State(app): State<Arc<App>>) -> Out {
    let mut online = app.game.snapshot().await.online;
    online.sort_by_key(|p| p.name.to_lowercase());
    Ok(Json(json!(online)))
}

#[derive(Deserialize)]
struct Run {
    /// For a control on a player.
    player: Option<Uuid>,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

async fn control(State(app): State<Arc<App>>, Path((id, control)): Path<(Uuid, String)>, Json(r): Json<Run>) -> Out {
    let (_, _, controls) = controls_of(&app, id).await?;
    controls::run(&app, id, &controls, &control, r.player, &r.values)
        .await
        .map_err(refuse)?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct LogQuery {
    lines: Option<u32>,
}

/// The end of an instance's log, from systemd's journal on its node.
async fn log(State(app): State<Arc<App>>, Path(id): Path<Uuid>, Query(q): Query<LogQuery>) -> Out {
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

// ------------------------------------------------------------------------------------ settings

async fn settings(State(app): State<Arc<App>>) -> Out {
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
struct SettingsEdit {
    panel_url: Option<String>,
    machines_url: Option<String>,
    lobby: Option<Option<String>>,
    /// A new forwarding secret; "generate" makes a random one.
    forwarding_secret: Option<String>,
    values: Option<Vec<NetworkValue>>,
    remove_values: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct NetworkValue {
    name: String,
    /// None keeps a secret's value as it is.
    value: Option<String>,
    #[serde(default)]
    secret: bool,
}

async fn edit_settings(State(app): State<Arc<App>>, Json(e): Json<SettingsEdit>) -> Out {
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
    crate::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

async fn list_notices(State(app): State<Arc<App>>) -> Out {
    Ok(Json(json!(notices::list(&app).await?)))
}
