//! Modules: the inventory with its versions, settings and uploads, and the switch that runs a server.

use super::{ApiError, Out, refuse};
use crate::app::App;
use crate::auth;
use crate::fields::Kind;
use crate::modules::{self, Manifest};
use crate::resolve::Pin;
use crate::settings;
use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use messages::agent::FileKind;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

pub async fn list(State(app): State<Arc<App>>) -> Out {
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
    crate::bridges::push_modules(app).await;
    tracing::info!("module {} version {sha} added from {origin}", m.name);
    Ok(Json(json!({"name": m.name, "sha256": sha})))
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
pub struct ModuleEdit {
    /// Settings by name. One without a value goes back to the module's default.
    values: Option<BTreeMap<String, Option<String>>>,
    nodes: Option<Vec<Uuid>>,
    /// The node a persistent server runs on. Changing it leaves the old world where it is.
    node: Option<Option<Uuid>>,
}

pub async fn edit(State(app): State<Arc<App>>, Path(name): Path<String>, Json(e): Json<ModuleEdit>) -> Out {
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
    crate::bridges::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct Activate {
    version: String,
}

/// Switches the active version. A persistent server takes it at its next restart.
pub async fn activate(State(app): State<Arc<App>>, Path(name): Path<String>, Json(a): Json<Activate>) -> Out {
    let r = sqlx::query("UPDATE modules SET active = $1 WHERE name = $2 AND EXISTS (SELECT 1 FROM module_versions WHERE sha256 = $1 AND module = $2)")
        .bind(&a.version)
        .bind(&name)
        .execute(&app.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(refuse("that version does not belong to this module"));
    }
    app.resolve.notify_one();
    crate::bridges::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct Switch {
    on: bool,
}

/// Switches a persistent server on or off. On the first switch on it gets its UUID, which it
/// keeps for good. Off stops it and leaves its folder alone.
pub async fn switch(State(app): State<Arc<App>>, Path(name): Path<String>, Json(s): Json<Switch>) -> Out {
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
    crate::bridges::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

/// Restarting is part of the list too: the agent restarts a server once when it sees a higher
/// restart number.
pub async fn restart(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    sqlx::query("UPDATE modules SET restart = restart + 1 WHERE name = $1")
        .bind(&name)
        .execute(&app.pool)
        .await?;
    Ok(Json(json!({"ok": true})))
}

/// Closing a module: running matches finish, no new instance starts, nobody is sent to it.
pub async fn close(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
    sqlx::query("UPDATE modules SET closing = NOT closing WHERE name = $1")
        .bind(&name)
        .execute(&app.pool)
        .await?;
    crate::bridges::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}

/// Removes a module. A persistent server's folder moves to the trash on its node and stays
/// there for a week; its files leave the nodes.
pub async fn remove(State(app): State<Arc<App>>, Path(name): Path<String>) -> Out {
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
    crate::bridges::push_modules(&app).await;
    Ok(Json(json!({"ok": true})))
}
