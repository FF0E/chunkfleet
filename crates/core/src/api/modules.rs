//! Modules: the inventory with its versions, settings and uploads, and the switch that runs a server.

use super::{ApiError, Out, refuse};
use crate::app::App;
use crate::auth;
use crate::bridges::push_modules;
use crate::db::{self, keys};
use crate::fields::Kind;
use crate::inventory;
use crate::modules::{self, Manifest};
use crate::settings;
use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use messages::agent::FileKind;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

fn not_found(name: &str) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, format!("there is no module {name}"))
}

/// One upload of a module.
#[derive(sqlx::FromRow)]
struct Version {
    sha256: String,
    module: String,
    origin: String,
    uploaded_at: DateTime<Utc>,
    manifest: Value,
    pinned: Option<Value>,
    size: Option<i64>,
}

impl Version {
    /// The server program this version runs: the exact build once it is pinned, and what its description
    /// names until then.
    fn runs(&self) -> Option<String> {
        if let Some(build) = self.pinned.as_ref().and_then(|p| p["build"].as_str()) {
            return Some(build.to_string());
        }
        let m: Manifest = serde_json::from_value(self.manifest.clone()).ok()?;
        let build = m.build.map(|b| format!(" build {b}")).unwrap_or_default();
        Some(format!("{} {}{build}", m.platform?, m.version?))
    }
}

/// The inventory: every module with what it runs with, its settings as the panel draws them, and its versions.
pub async fn list(State(app): State<Arc<App>>) -> Out {
    let modules = inventory::modules(&app.pool).await?;
    let versions: Vec<Version> = sqlx::query_as(
        "SELECT v.sha256, v.module, v.origin, v.uploaded_at, v.manifest, v.pinned, f.size \
         FROM module_versions v LEFT JOIN files f ON f.sha256 = v.sha256 ORDER BY v.uploaded_at DESC",
    )
    .fetch_all(&app.pool)
    .await?;
    let network: BTreeSet<String> = sqlx::query_scalar("SELECT name FROM network_values")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect();
    let lobby = db::setting(&app.pool, keys::LOBBY).await?;
    let mut out = Vec::new();
    for module in &modules {
        let (values, described_by) = (&module.values, &module.manifest);
        let mut described = Vec::new();
        let mut missing = Vec::new();
        for s in settings::all(described_by) {
            let set = values.get(&s.field.name).and_then(Value::as_str).unwrap_or("");
            // One of the module's own settings without a value anywhere keeps its server from starting.
            if settings::value(values, &s.field).is_none()
                && s.field.default.is_none()
                && described_by.settings.contains_key(&s.field.name)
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
        let mine: Vec<Value> = versions
            .iter()
            .filter(|v| v.module == module.name)
            .map(|v| {
                json!({
                    "sha256": v.sha256, "origin": v.origin, "uploaded_at": v.uploaded_at, "runs": v.runs(),
                    "size": v.size, "active": v.sha256 == module.sha256,
                })
            })
            .collect();
        // What it runs with: its own description with the owner's settings.
        let m = module.applied();
        out.push(json!({
            "name": module.name, "layer": module.layer, "active": module.sha256,
            "label": m.label, "icon": m.icon, "order": m.order, "platform": m.platform, "version": m.version,
            "persistent": m.persistent(), "bridge": m.bridge, "memory_mb": m.memory_mb(), "slots": m.slots,
            "base": m.base, "build": module.pin.as_ref().map(|p| &p.build),
            // The port a module asks for, as Velocity does for the players' way in.
            "port": m.port,
            "lobby": lobby.as_ref() == Some(&module.name),
            "versions": mine, "settings": described, "missing": missing,
            "node": module.node, "switched_on": module.switched_on, "restart": module.restart,
            "instance": module.instance,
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
    let known = inventory::modules(&app.pool).await?;
    if known.iter().any(|k| k.name == m.name && k.layer != m.layer) {
        let was = if m.layer { "module that runs" } else { "shared layer" };
        return Err(refuse(format!(
            "{} exists already as a {was}, and a new version cannot change that",
            m.name
        )));
    }
    // Every placeholder needs a setting, an address or a value the agent fills behind it.
    let mut declared: BTreeSet<String> = m.settings.keys().cloned().collect();
    for base in &m.base {
        match known.iter().find(|k| k.layer && &k.name == base) {
            Some(layer) => declared.extend(layer.manifest.settings.keys().cloned()),
            None => {
                return Err(refuse(format!(
                    "{} names the shared layer {base}, which has not been uploaded yet: upload the layer first",
                    m.name
                )));
            }
        }
    }
    let network: BTreeSet<String> = sqlx::query_scalar("SELECT name FROM network_values")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .collect();
    let unbacked = modules::unbacked(&inspected.placeholders, &declared, &network, &m.extra_ports());
    if !unbacked.is_empty() {
        let names: Vec<String> = unbacked.iter().map(|n| format!("${{{n}}}")).collect();
        return Err(refuse(format!(
            "these placeholders have no setting or address behind them: {}. Declare them under [settings] or add \
             them on the Settings page.",
            names.join(", ")
        )));
    }
    let (sha, size) = crate::store::hash_file(tmp).await?;
    app.store.adopt(tmp, &sha, size, FileKind::Zip, origin).await?;
    let mut tx = app.pool.begin().await?;
    // A new module that runs takes the only node there is, so that a single machine needs no choice.
    let created = sqlx::query(
        "INSERT INTO modules (name, layer, persistent_node) \
         SELECT $1, $2, (SELECT id FROM nodes WHERE NOT $2 AND (SELECT count(*) FROM nodes) = 1) \
         ON CONFLICT (name) DO NOTHING",
    )
    .bind(&m.name)
    .bind(m.layer)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    let added = sqlx::query(
        "INSERT INTO module_versions (sha256, module, manifest, origin) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (sha256) DO NOTHING",
    )
    .bind(&sha)
    .bind(&m.name)
    .bind(serde_json::to_value(m)?)
    .bind(origin)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    sqlx::query("UPDATE modules SET active = $1 WHERE name = $2 AND active IS NULL")
        .bind(&sha)
        .bind(&m.name)
        .execute(&mut *tx)
        .await?;
    // A module that is made to be a lobby becomes the network's lobby while there is none.
    if m.lobby {
        sqlx::query("INSERT INTO settings (name, value) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING")
            .bind(keys::LOBBY)
            .bind(&m.name)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    app.resolve.notify_one();
    push_modules(app).await;
    if added {
        tracing::info!("module {} version {sha} added from {origin}", m.name);
    }
    // `created`: the module is new. `added`: this zip was not among its versions yet.
    Ok(Json(
        json!({"name": m.name, "sha256": sha, "created": created, "added": added}),
    ))
}

pub async fn upload(State(app): State<Arc<App>>, mut form: Multipart) -> Out {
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
pub struct Import {
    url: String,
}

/// Imports a module from an address, for zips beyond Cloudflare's upload limit. The core
/// downloads it itself; it is checked as strictly as an upload.
pub async fn import(State(app): State<Arc<App>>, Json(i): Json<Import>) -> Out {
    let url = i.url.trim();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(refuse("the address must start with https:// or http://"));
    }
    let (tmp, _, _) = app
        .store
        .fetch(url, 4 << 30)
        .await
        .map_err(|e| refuse(format!("{e:#}")))?;
    let result = add_version(&app, &tmp, url).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    result
}

#[derive(Deserialize)]
pub struct ModuleEdit {
    /// Settings by name. One without a value goes back to the module's default.
    values: Option<BTreeMap<String, Option<String>>>,
    /// The node a persistent server runs on. Changing it leaves the old world where it is.
    node: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Editable {
    setting_values: Value,
    persistent_node: Option<Uuid>,
    instance: Option<Uuid>,
    switched_on: bool,
    manifest: Value,
}

pub async fn edit(State(app): State<Arc<App>>, Path(name): Path<String>, Json(e): Json<ModuleEdit>) -> Out {
    let mut tx = app.pool.begin().await?;
    let row: Option<Editable> = sqlx::query_as(
        "SELECT m.setting_values, m.persistent_node, m.instance, m.switched_on, v.manifest \
         FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE m.name = $1 FOR UPDATE OF m",
    )
    .bind(&name)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(Editable {
        setting_values: mut values,
        persistent_node: old_node,
        instance,
        switched_on,
        manifest,
    }) = row
    else {
        return Err(not_found(&name));
    };
    if let Some(changes) = e.values {
        let known = settings::all(&serde_json::from_value::<Manifest>(manifest)?);
        let set = values
            .as_object_mut()
            .ok_or_else(|| refuse("the stored settings are not a table"))?;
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
    if let Some(node) = e.node
        && Some(node) != old_node
    {
        if switched_on {
            return Err(refuse("switch the server off before choosing another node"));
        }
        if let Some(old) = instance {
            // Moving a world between nodes is left out: the old folder stays on its node, and the
            // new node starts a fresh one under a new UUID.
            sqlx::query(
                "UPDATE instances SET ended_at = now(), bridge_token = NULL, \
                 end_reason = 'moved to another node; its folder stays on the old node' WHERE id = $1",
            )
            .bind(old)
            .execute(&mut *tx)
            .await?;
        }
        let moved = sqlx::query(
            "UPDATE modules SET persistent_node = $1, instance = NULL WHERE name = $2 AND EXISTS (SELECT 1 FROM nodes WHERE id = $1)",
        )
        .bind(node)
        .bind(&name)
        .execute(&mut *tx)
        .await?;
        if moved.rows_affected() == 0 {
            return Err(refuse("there is no such node"));
        }
    }
    tx.commit().await?;
    app.resolve.notify_one();
    push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct Activate {
    version: String,
}

/// Switches the active version. A persistent server takes it at its next restart.
pub async fn activate(State(app): State<Arc<App>>, Path(name): Path<String>, Json(a): Json<Activate>) -> Out {
    let r = sqlx::query(
        "UPDATE modules SET active = $1 WHERE name = $2 AND EXISTS (SELECT 1 FROM module_versions WHERE sha256 = $1 AND module = $2)",
    )
    .bind(&a.version)
    .bind(&name)
    .execute(&app.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(refuse("that version does not belong to this module"));
    }
    app.resolve.notify_one();
    push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

/// Removes a version that is not the active one. Its zip leaves the store with the next cleanup.
pub async fn remove_version(State(app): State<Arc<App>>, Path((name, version)): Path<(String, String)>) -> Out {
    let r = sqlx::query(
        "DELETE FROM module_versions v USING modules m WHERE v.sha256 = $1 AND v.module = $2 AND m.name = $2 \
         AND m.active IS DISTINCT FROM $1",
    )
    .bind(&version)
    .bind(&name)
    .execute(&app.pool)
    .await?;
    if r.rows_affected() == 0 {
        return Err(refuse("that is the active version, or not a version of this module"));
    }
    app.resolve.notify_one();
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct Switch {
    on: bool,
}

#[derive(sqlx::FromRow)]
struct Switchable {
    layer: bool,
    persistent_node: Option<Uuid>,
    instance: Option<Uuid>,
    sha256: String,
    manifest: Value,
}

/// Switches a persistent server on or off. On the first switch on it gets its UUID, which it
/// keeps for good. Off stops it and leaves its folder alone.
pub async fn switch(State(app): State<Arc<App>>, Path(name): Path<String>, Json(s): Json<Switch>) -> Out {
    let mut tx = app.pool.begin().await?;
    let row: Option<Switchable> = sqlx::query_as(
        "SELECT m.layer, m.persistent_node, m.instance, v.sha256, v.manifest \
         FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE m.name = $1 FOR UPDATE OF m",
    )
    .bind(&name)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(module) = row else {
        return Err(not_found(&name));
    };
    if module.layer {
        return Err(refuse("a shared layer cannot run by itself"));
    }
    if s.on {
        let m: Manifest = serde_json::from_value(module.manifest)?;
        if !m.persistent() {
            return Err(refuse(
                "modules that start fresh servers need the scheduler, which comes with stage two",
            ));
        }
        // Without a choice it takes the only node there is.
        let node = match module.persistent_node {
            Some(node) => node,
            None => {
                let nodes: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM nodes LIMIT 2")
                    .fetch_all(&mut *tx)
                    .await?;
                match nodes[..] {
                    [only] => only,
                    [] => return Err(refuse("add a node on the Nodes page first")),
                    _ => return Err(refuse("choose the node it runs on first")),
                }
            }
        };
        if module.instance.is_none() {
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO instances (id, module, node, version, persistent, bridge_token) VALUES ($1, $2, $3, $4, TRUE, $5)",
            )
            .bind(id)
            .bind(&name)
            .bind(node)
            .bind(&module.sha256)
            .bind(m.bridge.then(auth::new_token))
            .execute(&mut *tx)
            .await?;
            sqlx::query("UPDATE modules SET instance = $1, persistent_node = $2 WHERE name = $3")
                .bind(id)
                .bind(node)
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
    push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

/// Restarting is part of the list too: the agent restarts a server once when it sees a higher
/// restart number.
pub async fn restart(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    let r = sqlx::query("UPDATE modules SET restart = restart + 1 WHERE name = $1")
        .bind(&name)
        .execute(&app.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(not_found(&name));
    }
    Ok(Json(json!({"ok": true})))
}

/// Removes a module. A persistent server's folder moves to the trash on its node and stays
/// there for a week; its files leave the nodes.
pub async fn remove(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    let users: Vec<String> = inventory::modules(&app.pool)
        .await?
        .into_iter()
        .filter(|m| m.manifest.base.contains(&name))
        .map(|m| m.name)
        .collect();
    if !users.is_empty() {
        return Err(refuse(format!("{} still use this shared layer", users.join(", "))));
    }
    let mut tx = app.pool.begin().await?;
    sqlx::query(
        "UPDATE instances SET deleted_at = now(), ended_at = COALESCE(ended_at, now()), bridge_token = NULL, \
         end_reason = COALESCE(end_reason, 'removed in the panel') \
         WHERE id = (SELECT instance FROM modules WHERE name = $1)",
    )
    .bind(&name)
    .execute(&mut *tx)
    .await?;
    let removed = sqlx::query("DELETE FROM modules WHERE name = $1")
        .bind(&name)
        .execute(&mut *tx)
        .await?;
    if removed.rows_affected() == 0 {
        return Err(not_found(&name));
    }
    tx.commit().await?;
    // The lobby's setting does not outlive its module.
    sqlx::query("DELETE FROM settings WHERE name = $1 AND value = $2")
        .bind(keys::LOBBY)
        .bind(&name)
        .execute(&app.pool)
        .await?;
    // The resolver's next round also deletes the files only this module used.
    app.resolve.notify_one();
    push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}
