//! Each node's complete list: everything the node should have, with every value resolved, so the
//! agent needs to know nothing about packages, settings or download services. The list's version
//! is a fingerprint of its content, so nothing has to track changes: a changed list has a new
//! version, and the agent receives it on its next call.
//!
//! Stage one runs persistent servers only: every game mode that is switched on runs exactly one
//! instance, on the node the owner chose. Disposable game modes and the scheduler come with stage
//! two.

use crate::app::App;
use crate::db::{self, keys};
use crate::packages::Manifest;
use crate::resolve::{Pin, software_key, software_sha};
use crate::settings;
use anyhow::Result;
use messages::agent::{BridgeSpec, FileKind, InstanceSpec, List, NodeSettings, PinnedFile, Platform, StoreFile};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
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

/// Why a switched on game mode is not in its node's list yet, by game mode, for notices.
pub type Waiting = BTreeMap<String, String>;

pub async fn for_node(app: &App, node: &NodeRow) -> Result<(List, Waiting)> {
    let pool = &app.pool;
    let forwarding = db::setting(pool, keys::FORWARDING_SECRET).await?.unwrap_or_default();
    let lobby = db::setting(pool, keys::LOBBY).await?;
    let machines = db::setting(pool, keys::MACHINES_URL).await?.unwrap_or_default();
    let network: BTreeMap<String, String> = sqlx::query_as::<_, (String, String)>("SELECT name, value FROM network_values").fetch_all(pool).await?.into_iter().collect();
    let modes: Vec<(String, String, Value, i64, Uuid)> = sqlx::query_as(
        "SELECT name, active, setting_values, restart, instance FROM game_modes \
         WHERE NOT layer AND switched_on AND persistent_node = $1 AND active IS NOT NULL AND instance IS NOT NULL",
    )
    .bind(node.id)
    .fetch_all(pool)
    .await?;
    let bridge_jar = app.bridge_jar.lock().unwrap().clone();
    let mut waiting = Waiting::new();
    let mut specs = Vec::new();
    let mut used: BTreeMap<String, FileKind> = BTreeMap::new();
    for (mode, active, mode_values, restart, instance) in modes {
        let Some((manifest, pinned)): Option<(Value, Option<Value>)> = sqlx::query_as("SELECT manifest, pinned FROM package_versions WHERE sha256 = $1").bind(&active).fetch_optional(pool).await? else {
            continue;
        };
        let m = settings::applied(&serde_json::from_value(manifest)?, &mode_values);
        let Some(platform) = m.platform() else { continue };
        if !m.persistent() {
            waiting.insert(mode, "disposable game modes run once the scheduler of stage two exists".into());
            continue;
        }
        let Some(pin) = pinned.and_then(|p| serde_json::from_value::<Pin>(p).ok()) else {
            waiting.insert(mode, "waiting for the core to pin its server software".into());
            continue;
        };
        let Some(arch) = node.arch.clone() else {
            waiting.insert(mode, format!("waiting for the agent on {} to report its processor", node.name));
            continue;
        };
        // Shared layers, copied first, with their own settings.
        let mut layers: Vec<(String, Manifest, Value)> = Vec::new();
        let mut missing_layer = None;
        for b in &m.base {
            let row: Option<(Option<String>, Option<Value>, Value)> = sqlx::query_as(
                "SELECT g.active, v.manifest, g.setting_values FROM game_modes g LEFT JOIN package_versions v ON v.sha256 = g.active WHERE g.name = $1 AND g.layer",
            )
            .bind(b)
            .fetch_optional(pool)
            .await?;
            match row {
                Some((Some(sha), Some(lm), values)) => layers.push((sha, serde_json::from_value(lm)?, values)),
                _ => missing_layer = Some(b.clone()),
            }
        }
        if let Some(b) = missing_layer {
            waiting.insert(mode, format!("it needs the shared layer {b}, which has not been uploaded"));
            continue;
        }
        let software = match software_key(platform, &pin, &arch) {
            Some(key) => match software_sha(app, &key).await? {
                Some(sha) => sha,
                None => {
                    waiting.insert(mode, format!("waiting for {} for {arch}", pin.build));
                    continue;
                }
            },
            None => active.clone(),
        };
        let java = match pin.java {
            Some(feature) => match software_sha(app, &format!("java/{feature}/{arch}")).await? {
                Some(sha) => Some(sha),
                None => {
                    waiting.insert(mode, format!("waiting for Java {feature} for {arch}"));
                    continue;
                }
            },
            None => None,
        };
        // Values: the Settings page's, then each layer's settings, then the game mode's own.
        let mut values = network.clone();
        for (_, lm, lv) in &layers {
            fill(&mut values, lm, lv);
        }
        fill(&mut values, &m, &mode_values);
        // Layers bring their own pinned files, files with placeholders and managed paths.
        let mut files = Vec::new();
        let mut render = Vec::new();
        let mut managed = Vec::new();
        for lm in layers.iter().map(|(_, lm, _)| lm).chain(std::iter::once(&m)) {
            files.extend(lm.files.iter().map(|f| PinnedFile { path: f.path.clone(), sha256: f.sha256.clone() }));
            render.extend(lm.render.iter().cloned());
            managed.extend(lm.managed.iter().cloned());
        }
        render.sort();
        render.dedup();
        managed.sort();
        managed.dedup();
        let bridge = if m.bridge {
            let token: Option<String> = sqlx::query_scalar("SELECT bridge_token FROM instances WHERE id = $1").bind(instance).fetch_optional(pool).await?.flatten();
            match (bridge_jar.clone(), token) {
                (Some(jar), Some(token)) => Some(BridgeSpec { jar, token }),
                _ => {
                    waiting.insert(mode, "waiting for the bridge jar and the instance's token".into());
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
            game_mode: mode.clone(),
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
            package: active,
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
    specs.sort_by_key(|s| (s.platform != Platform::Velocity, Some(&s.game_mode) != lobby.as_ref(), s.game_mode.clone()));
    let mut files = Vec::new();
    for (sha, kind) in used {
        let size: Option<i64> = sqlx::query_scalar("SELECT size FROM files WHERE sha256 = $1").bind(&sha).fetch_optional(pool).await?;
        files.push(StoreFile { sha256: sha, size: size.unwrap_or(0) as u64, kind });
    }
    let delete: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM instances WHERE node = $1 AND persistent AND deleted_at > now() - interval '7 days'").bind(node.id).fetch_all(pool).await?;
    let node_settings = NodeSettings {
        game_address: node.game_address.clone(),
        port_min: node.port_min as u16,
        port_max: node.port_max as u16,
        compression: node.compression,
        core: if node.core_url.is_empty() { machines } else { node.core_url.clone() },
    };
    let mut list = List { version: 0, node: node_settings, files, instances: specs, delete };
    list.version = fingerprint(&list);
    Ok((list, waiting))
}

/// Settings declared by a package, with the owner's values or their defaults.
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
