//! The modules as the database holds them, each with its active version. Nearly every part of the core needs
//! this, so the question is asked in one place.

use crate::modules::Manifest;
use crate::resolve::Pin;
use crate::settings;
use anyhow::Result;
use serde_json::Value;
use uuid::Uuid;

/// One module with its active version.
#[derive(Debug, Clone)]
pub struct Module {
    pub name: String,
    /// A shared layer: copied before the modules that name it, never run by itself.
    pub layer: bool,
    /// The node its server runs on.
    pub node: Option<Uuid>,
    pub switched_on: bool,
    /// Raised by the restart button.
    pub restart: i64,
    /// Its server's UUID, from the first time it was switched on.
    pub instance: Option<Uuid>,
    /// What the owner set, by the setting's name.
    pub values: Value,
    /// The active version's zip, by SHA-256.
    pub sha256: String,
    /// `module.toml` as the active version wrote it. Its values are the defaults.
    pub manifest: Manifest,
    /// The exact build of the server program, once the resolver has chosen it.
    pub pin: Option<Pin>,
}

impl Module {
    /// What the module runs with: its description with the owner's settings in place of its own values.
    pub fn applied(&self) -> Manifest {
        settings::applied(&self.manifest, &self.values)
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    name: String,
    layer: bool,
    node: Option<Uuid>,
    switched_on: bool,
    restart: i64,
    instance: Option<Uuid>,
    setting_values: Value,
    sha256: String,
    manifest: Value,
    pinned: Option<Value>,
}

/// Every module, by name. One whose stored description this core can no longer read is left out, with a
/// line in the log, so that the others keep working.
pub async fn modules(db: impl sqlx::PgExecutor<'_>) -> Result<Vec<Module>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT m.name, m.layer, m.persistent_node AS node, m.switched_on, m.restart, m.instance, m.setting_values, \
         v.sha256, v.manifest, v.pinned \
         FROM modules m JOIN module_versions v ON v.sha256 = m.active ORDER BY m.name",
    )
    .fetch_all(db)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let manifest = match serde_json::from_value::<Manifest>(r.manifest) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("the stored description of {} cannot be read: {e}", r.name);
                continue;
            }
        };
        out.push(Module {
            name: r.name,
            layer: r.layer,
            node: r.node,
            switched_on: r.switched_on,
            restart: r.restart,
            instance: r.instance,
            values: r.setting_values,
            sha256: r.sha256,
            manifest,
            pin: r.pinned.and_then(|p| serde_json::from_value(p).ok()),
        });
    }
    Ok(out)
}

/// The module that owns an instance.
pub async fn of_instance(db: impl sqlx::PgExecutor<'_>, instance: Uuid) -> Result<Option<Module>> {
    Ok(modules(db).await?.into_iter().find(|m| m.instance == Some(instance)))
}
