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
use crate::inventory::Module;
use crate::modules::Manifest;
use crate::resolve::software_key;
use crate::settings;
use anyhow::Result;
use messages::agent::{BridgeSpec, FileKind, InstanceSpec, List, NodeSettings, PinnedFile, Platform, StoreFile};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// What a node's list needs to know of the node.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct NodeRow {
    pub id: Uuid,
    pub name: String,
    pub game_address: String,
    pub port_min: i32,
    pub port_max: i32,
    pub core_url: String,
    pub compression: bool,
    pub arch: Option<String>,
}

pub const NODE_COLUMNS: &str = "id, name, game_address, port_min, port_max, core_url, compression, arch";

/// What the newest state of a switched on module still waits for, by module, for notices. Its server stays
/// as it is until then.
pub type Waiting = BTreeMap<String, String>;

/// What the entries of one node's list are made from.
struct Known<'a> {
    node: &'a NodeRow,
    /// The shared layers, by name.
    layers: HashMap<&'a str, &'a Module>,
    /// Server programs and Java in the store, by the software table's key.
    software: HashMap<String, String>,
    /// The Settings page's values for placeholders.
    network: BTreeMap<String, String>,
    forwarding_secret: String,
    bridge_jar: Option<String>,
    /// The bridges' tokens, by instance.
    tokens: HashMap<Uuid, String>,
}

/// This runs every two seconds for every node, and the database may be on another machine. So each question
/// is asked once for all servers, over one connection, since the pool tests a connection each time it hands
/// one out. The caller has read the modules already.
pub async fn for_node(app: &App, node: &NodeRow, modules: &[Module]) -> Result<(List, Waiting)> {
    let mut db = app.pool.acquire().await?;
    let chosen: HashMap<String, String> = pairs(&mut db, "SELECT name, value FROM settings")
        .await?
        .into_iter()
        .collect();
    // In a statement of its own: the lock must be gone before the next question waits for the database.
    let bridge_jar = app.bridge_jar.lock().unwrap().clone();
    let known = Known {
        node,
        layers: modules
            .iter()
            .filter(|m| m.layer)
            .map(|m| (m.name.as_str(), m))
            .collect(),
        software: pairs(&mut db, "SELECT key, sha256 FROM software WHERE sha256 IS NOT NULL")
            .await?
            .into_iter()
            .collect(),
        network: pairs(&mut db, "SELECT name, value FROM network_values")
            .await?
            .into_iter()
            .collect(),
        forwarding_secret: chosen.get(keys::FORWARDING_SECRET).cloned().unwrap_or_default(),
        bridge_jar,
        tokens: sqlx::query_as("SELECT id, bridge_token FROM instances WHERE node = $1 AND bridge_token IS NOT NULL")
            .bind(node.id)
            .fetch_all(&mut *db)
            .await?
            .into_iter()
            .collect(),
    };
    let mut waiting = Waiting::new();
    let mut hold = Vec::new();
    let mut specs = Vec::new();
    let mut used: BTreeMap<String, FileKind> = BTreeMap::new();
    for module in modules
        .iter()
        .filter(|m| !m.layer && m.switched_on && m.node == Some(node.id))
    {
        let Some(instance) = module.instance else { continue };
        match known.entry(module, instance) {
            Ok((spec, files)) => {
                used.extend(files);
                specs.push(spec);
            }
            Err(why) => {
                waiting.insert(module.name.clone(), why);
                hold.push(instance);
            }
        }
    }
    // Velocity first, then the lobby, then the rest: after a cold start the agent starts them in
    // this order.
    let lobby = chosen.get(keys::LOBBY);
    specs.sort_by_key(|s| {
        (
            s.platform != Platform::Velocity,
            Some(&s.module) != lobby,
            s.module.clone(),
        )
    });
    let sizes: HashMap<String, i64> = sqlx::query_as("SELECT sha256, size FROM files WHERE sha256 = ANY($1)")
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
    let machines = chosen.get(keys::MACHINES_URL).cloned().unwrap_or_default();
    let mut list = List {
        version: 0,
        node: NodeSettings {
            game_address: node.game_address.clone(),
            port_min: node.port_min as u16,
            port_max: node.port_max as u16,
            compression: node.compression,
            core: if node.core_url.is_empty() {
                machines
            } else {
                node.core_url.clone()
            },
        },
        files,
        instances: specs,
        hold,
        delete,
    };
    list.version = fingerprint(&list);
    Ok((list, waiting))
}

impl Known<'_> {
    /// One server's entry with the store files it uses, or what the newest state of its module still waits
    /// for.
    fn entry(&self, module: &Module, instance: Uuid) -> Result<(InstanceSpec, Vec<(String, FileKind)>), String> {
        let m = module.applied();
        let platform = m.platform().ok_or("its description names no server program")?;
        if !m.persistent() {
            return Err("modules that start fresh servers need the scheduler, which comes with stage two".into());
        }
        let pin = module
            .pin
            .as_ref()
            .ok_or("waiting for the core to pin its server software")?;
        let arch = self
            .node
            .arch
            .as_deref()
            .ok_or_else(|| format!("waiting for the agent on {} to report its processor", self.node.name))?;
        // Shared layers, copied first, with their own settings.
        let mut layers = Vec::new();
        for base in &m.base {
            let layer = self.layers.get(base.as_str());
            layers
                .push(*layer.ok_or_else(|| format!("it needs the shared layer {base}, which has not been uploaded"))?);
        }
        let software = match software_key(platform, pin, arch) {
            Some(key) => self
                .software
                .get(&key)
                .ok_or_else(|| format!("waiting for {} for {arch}", pin.build))?
                .clone(),
            // Forge and NeoForge start from the files in their own zip.
            None => module.sha256.clone(),
        };
        let java = match pin.java {
            Some(feature) => {
                let found = self.software.get(&format!("java/{feature}/{arch}"));
                Some(
                    found
                        .ok_or_else(|| format!("waiting for Java {feature} for {arch}"))?
                        .clone(),
                )
            }
            None => None,
        };
        let bridge = if m.bridge {
            match (&self.bridge_jar, self.tokens.get(&instance)) {
                (Some(jar), Some(token)) => Some(BridgeSpec {
                    jar: jar.clone(),
                    token: token.clone(),
                }),
                _ => return Err("waiting for the bridge jar and the instance's token".into()),
            }
        } else {
            None
        };
        // Values: the Settings page's, then each layer's settings, then the module's own.
        let mut values = self.network.clone();
        for layer in &layers {
            fill(&mut values, &layer.manifest, &layer.values);
        }
        fill(&mut values, &m, &module.values);
        // Layers bring their own pinned files, files with placeholders and managed paths.
        let mut files = Vec::new();
        let mut render = Vec::new();
        let mut managed = Vec::new();
        for part in layers.iter().map(|l| &l.manifest).chain([&m]) {
            files.extend(part.files.iter().map(|f| PinnedFile {
                path: f.path.clone(),
                sha256: f.sha256.clone(),
            }));
            render.extend(part.render.iter().cloned());
            managed.extend(part.managed.iter().cloned());
        }
        render.sort();
        render.dedup();
        managed.sort();
        managed.dedup();
        // Every store file the instance uses, with its kind.
        let software_kind = match platform {
            Platform::Paper | Platform::Folia => FileKind::TarGz,
            Platform::Pumpkin => FileKind::Program,
            Platform::Forge | Platform::Neoforge => FileKind::Zip,
            Platform::Velocity | Platform::Fabric => FileKind::File,
        };
        let mut used = vec![
            (software.clone(), software_kind),
            (module.sha256.clone(), FileKind::Zip),
        ];
        used.extend(java.iter().map(|j| (j.clone(), FileKind::TarGz)));
        used.extend(layers.iter().map(|l| (l.sha256.clone(), FileKind::Zip)));
        used.extend(files.iter().map(|f| (f.sha256.clone(), FileKind::File)));
        used.extend(bridge.iter().map(|b| (b.jar.clone(), FileKind::File)));
        let spec = InstanceSpec {
            id: instance,
            module: module.name.clone(),
            platform,
            persistent: true,
            restart: module.restart as u64,
            memory_mb: m.memory_mb(),
            heap_mb: m.heap_mb(),
            cpu_weight: m.cpu_weight,
            cpu_limit: m.cpus.map(|c| (c * 100.0).round() as u32),
            java,
            software,
            layers: layers.iter().map(|l| l.sha256.clone()).collect(),
            zip: module.sha256.clone(),
            files,
            render,
            managed,
            values,
            flags: pin.flags.clone(),
            start: m.start.clone(),
            port: m.port,
            ports: m.extra_ports(),
            slots: m.slots,
            forwarding_secret: self.forwarding_secret.clone(),
            bridge,
            start_timeout: m.start_timeout.unwrap_or(settings::START_TIMEOUT),
        };
        Ok((spec, used))
    }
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
    let digest = Sha256::digest(serde_json::to_vec(list).expect("a list is plain data"));
    (u64::from_le_bytes(digest[..8].try_into().unwrap()) >> 11).max(1)
}
