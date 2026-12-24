//! Each node's complete list: everything the node should have, with every value resolved, so the
//! agent needs to know nothing about modules, settings or download services. The list's version
//! is a fingerprint of its content, so nothing has to track changes: a changed list has a new
//! version, and the agent receives it on its next call.
//!
//! Stage one runs persistent servers only: every module that is switched on runs exactly one
//! instance, on the node the owner chose. Disposable modules and the scheduler come with stage
//! two.

use crate::app::App;
use crate::db::keys;
use crate::modules::Manifest;
use crate::resolve::{Pin, software_key};
use crate::settings;
use anyhow::Result;
use messages::agent::{BridgeSpec, FileKind, InstanceSpec, List, NodeSettings, PinnedFile, Platform, StoreFile};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct NodeRow {
    pub id: Uuid,
    pub name: String,
    pub memory_mb: i64,
    pub game_address: String,
    pub port_min: i32,
    pub port_max: i32,
    pub core_url: String,
    pub compression: bool,
    pub arch: Option<String>,
}

pub const NODE_COLUMNS: &str = "id, name, memory_mb, game_address, port_min, port_max, core_url, compression, arch";

/// What the newest state of a switched on module still waits for, by module, for notices. Its server stays
/// as it is until then.
pub type Waiting = BTreeMap<String, String>;

/// This runs every two seconds for every node, and the database may be on another machine. So each question
/// is asked once for all servers, over one connection, since the pool tests a connection each time it hands
/// one out.
pub async fn for_node(app: &App, node: &NodeRow) -> Result<(List, Waiting)> {
    let mut db = app.pool.acquire().await?;
    let chosen: HashMap<String, String> = pairs(&mut db, "SELECT name, value FROM settings")
        .await?
        .into_iter()
        .collect();
    let forwarding = chosen.get(keys::FORWARDING_SECRET).cloned().unwrap_or_default();
    let lobby = chosen.get(keys::LOBBY);
    let machines = chosen.get(keys::MACHINES_URL).cloned().unwrap_or_default();
    let network: BTreeMap<String, String> = pairs(&mut db, "SELECT name, value FROM network_values")
        .await?
        .into_iter()
        .collect();
    let software_shas: HashMap<String, String> =
        pairs(&mut db, "SELECT key, sha256 FROM software WHERE sha256 IS NOT NULL")
            .await?
            .into_iter()
            .collect();
    let rows: Vec<(String, String, Value, Value)> =
        sqlx::query_as("SELECT m.name, v.sha256, v.manifest, m.setting_values FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE m.layer").fetch_all(&mut *db).await?;
    let mut known_layers: HashMap<String, (String, Manifest, Value)> = HashMap::new();
    for (name, sha, manifest, values) in rows {
        known_layers.insert(name, (sha, serde_json::from_value(manifest)?, values));
    }
    let modules: Vec<(String, String, Value, i64, Uuid, Value, Option<Value>, Option<String>)> = sqlx::query_as(
        "SELECT m.name, v.sha256, m.setting_values, m.restart, m.instance, v.manifest, v.pinned, i.bridge_token \
         FROM modules m JOIN module_versions v ON v.sha256 = m.active LEFT JOIN instances i ON i.id = m.instance \
         WHERE NOT m.layer AND m.switched_on AND m.persistent_node = $1 AND m.instance IS NOT NULL",
    )
    .bind(node.id)
    .fetch_all(&mut *db)
    .await?;
    let bridge_jar = app.bridge_jar.lock().unwrap().clone();
    let mut waiting = Waiting::new();
    let mut hold = Vec::new();
    let mut wait = |module: String, instance: Uuid, why: String| {
        waiting.insert(module, why);
        hold.push(instance);
    };
    let mut specs = Vec::new();
    let mut used: BTreeMap<String, FileKind> = BTreeMap::new();
    for (module, active, own_values, restart, instance, manifest, pinned, bridge_token) in modules {
        let m = settings::applied(&serde_json::from_value(manifest)?, &own_values);
        let Some(platform) = m.platform() else { continue };
        if !m.persistent() {
            wait(
                module,
                instance,
                "modules that start fresh servers need the scheduler, which comes with stage two".into(),
            );
            continue;
        }
        let Some(pin) = pinned.and_then(|p| serde_json::from_value::<Pin>(p).ok()) else {
            wait(
                module,
                instance,
                "waiting for the core to pin its server software".into(),
            );
            continue;
        };
        let Some(arch) = node.arch.clone() else {
            wait(
                module,
                instance,
                format!("waiting for the agent on {} to report its processor", node.name),
            );
            continue;
        };
        // Shared layers, copied first, with their own settings.
        if let Some(b) = m.base.iter().find(|b| !known_layers.contains_key(*b)) {
            wait(
                module,
                instance,
                format!("it needs the shared layer {b}, which has not been uploaded"),
            );
            continue;
        }
        let layers: Vec<&(String, Manifest, Value)> = m.base.iter().map(|b| &known_layers[b]).collect();
        let software = match software_key(platform, &pin, &arch) {
            Some(key) => match software_shas.get(&key) {
                Some(sha) => sha.clone(),
                None => {
                    wait(module, instance, format!("waiting for {} for {arch}", pin.build));
                    continue;
                }
            },
            None => active.clone(),
        };
        let java = match pin.java {
            Some(feature) => match software_shas.get(&format!("java/{feature}/{arch}")) {
                Some(sha) => Some(sha.clone()),
                None => {
                    wait(module, instance, format!("waiting for Java {feature} for {arch}"));
                    continue;
                }
            },
            None => None,
        };
        // Values: the Settings page's, then each layer's settings, then the module's own.
        let mut values = network.clone();
        for (_, lm, lv) in &layers {
            fill(&mut values, lm, lv);
        }
        fill(&mut values, &m, &own_values);
        // Layers bring their own pinned files, files with placeholders and managed paths.
        let mut files = Vec::new();
        let mut render = Vec::new();
        let mut managed = Vec::new();
        for lm in layers.iter().map(|(_, lm, _)| lm).chain(std::iter::once(&m)) {
            files.extend(lm.files.iter().map(|f| PinnedFile {
                path: f.path.clone(),
                sha256: f.sha256.clone(),
            }));
            render.extend(lm.render.iter().cloned());
            managed.extend(lm.managed.iter().cloned());
        }
        render.sort();
        render.dedup();
        managed.sort();
        managed.dedup();
        let bridge = if m.bridge {
            match (bridge_jar.clone(), bridge_token) {
                (Some(jar), Some(token)) => Some(BridgeSpec { jar, token }),
                _ => {
                    wait(
                        module,
                        instance,
                        "waiting for the bridge jar and the instance's token".into(),
                    );
                    continue;
                }
            }
        } else {
            None
        };
        // Every store file the instance uses, with its kind.
        if let Some(j) = &java {
            used.insert(j.clone(), FileKind::TarGz);
        }
        used.insert(
            software.clone(),
            match platform {
                Platform::Paper | Platform::Folia => FileKind::TarGz,
                Platform::Pumpkin => FileKind::Program,
                Platform::Forge | Platform::Neoforge => FileKind::Zip,
                Platform::Velocity | Platform::Fabric => FileKind::File,
            },
        );
        used.insert(active.clone(), FileKind::Zip);
        for (sha, _, _) in &layers {
            used.insert(sha.clone(), FileKind::Zip);
        }
        for f in &files {
            used.insert(f.sha256.clone(), FileKind::File);
        }
        if let Some(b) = &bridge {
            used.insert(b.jar.clone(), FileKind::File);
        }
        specs.push(InstanceSpec {
            id: instance,
            module: module.clone(),
            platform,
            persistent: true,
            restart: restart as u64,
            memory_mb: m.memory_mb(),
            heap_mb: m.heap_mb(),
            cpu_weight: m.cpu_weight,
            cpu_limit: m.cpus.map(|c| (c * 100.0).round() as u32),
            java,
            software,
            layers: layers.iter().map(|(sha, _, _)| sha.clone()).collect(),
            zip: active,
            files,
            render,
            managed,
            values,
            flags: pin.flags.clone(),
            start: m.start.clone(),
            port: m.port,
            ports: m.extra_ports(),
            slots: m.slots,
            forwarding_secret: forwarding.clone(),
            bridge,
            start_timeout: m.start_timeout.unwrap_or(settings::START_TIMEOUT),
        });
    }
    // Velocity first, then the lobby, then the rest: after a cold start the agent starts them in
    // this order.
    specs.sort_by_key(|s| {
        (
            s.platform != Platform::Velocity,
            Some(&s.module) != lobby,
            s.module.clone(),
        )
    });
    let sizes: HashMap<String, i64> =
        sqlx::query_as::<_, (String, i64)>("SELECT sha256, size FROM files WHERE sha256 = ANY($1)")
            .bind(used.keys().collect::<Vec<_>>())
            .fetch_all(&mut *db)
            .await?
            .into_iter()
            .collect();
    let files = used
        .into_iter()
        .map(|(sha, kind)| StoreFile {
            size: sizes.get(&sha).copied().unwrap_or(0) as u64,
            sha256: sha,
            kind,
        })
        .collect();
    // Named for a week, so an agent that was away for days hears of it too.
    let delete: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM instances WHERE node = $1 AND persistent AND deleted_at > now() - interval '7 days'",
    )
    .bind(node.id)
    .fetch_all(&mut *db)
    .await?;
    let node_settings = NodeSettings {
        game_address: node.game_address.clone(),
        port_min: node.port_min as u16,
        port_max: node.port_max as u16,
        compression: node.compression,
        core: if node.core_url.is_empty() {
            machines
        } else {
            node.core_url.clone()
        },
    };
    let mut list = List {
        version: 0,
        node: node_settings,
        files,
        instances: specs,
        hold,
        delete,
    };
    list.version = fingerprint(&list);
    Ok((list, waiting))
}

async fn pairs(db: &mut sqlx::PgConnection, sql: &'static str) -> Result<Vec<(String, String)>> {
    Ok(sqlx::query_as(sql).fetch_all(db).await?)
}

/// Settings declared by a module, with the owner's values or their defaults.
fn fill(values: &mut BTreeMap<String, String>, m: &Manifest, set: &Value) {
    for s in settings::own(m) {
        if let Some(v) = settings::value(set, &s.field).or(s.field.default) {
            values.insert(s.field.name, v);
        }
    }
}

/// The list's version: a fingerprint of its content, never 0, which means "no list", and small
/// enough to stay exact as a JavaScript number.
fn fingerprint(list: &List) -> u64 {
    let json = serde_json::to_vec(list).unwrap_or_default();
    let digest = Sha256::digest(&json);
    (u64::from_le_bytes(digest[..8].try_into().unwrap()) >> 11).max(1)
}
