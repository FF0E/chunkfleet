//! Cleaning up the store, so that it does not fill the disk: files no module uses any more are deleted.
//! What counts is worked out afresh each time, as the agents do for their own stores.
//!
//! The zip of every version the panel lists stays, with the files it pins by address, so going back to one
//! always works. They go with their module. Server programs and Java stay for the versions that are active.
//! An older version has its exact build pinned, and the resolver fetches that again when it becomes active.
//! Anything younger than an hour stays: an upload is in the store a moment before its version is known.

use crate::app::App;
use crate::modules::Manifest;
use crate::resolve::{Pin, software_key};
use anyhow::Result;
use messages::agent::Platform;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

/// The resolver calls this between its own rounds, so nothing is being fetched or prepared meanwhile.
pub async fn once(app: &App) -> Result<()> {
    let archs: Vec<String> = sqlx::query_scalar("SELECT DISTINCT arch FROM nodes WHERE arch IS NOT NULL")
        .fetch_all(&app.pool)
        .await?;
    let active: Vec<(Value, Value)> =
        sqlx::query_as("SELECT v.manifest, v.pinned FROM modules m JOIN module_versions v ON v.sha256 = m.active WHERE NOT m.layer AND v.pinned IS NOT NULL").fetch_all(&app.pool).await?;
    let mut pins = Vec::new();
    for (manifest, pin) in active {
        if let Some(platform) = serde_json::from_value::<Manifest>(manifest)?.platform() {
            pins.push((platform, serde_json::from_value::<Pin>(pin)?));
        }
    }
    let keys: Vec<String> = in_use(&pins, &archs, std::env::consts::ARCH).into_iter().collect();
    sqlx::query("DELETE FROM software WHERE key <> ALL($1)")
        .bind(&keys)
        .execute(&app.pool)
        .await?;
    let bridge = app.bridge_jar.lock().unwrap().clone();
    let unused: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT sha256, size, origin FROM files WHERE created_at < now() - interval '1 hour' AND sha256 IS DISTINCT FROM $1 \
         AND sha256 NOT IN (SELECT sha256 FROM software WHERE sha256 IS NOT NULL) AND sha256 NOT IN (SELECT sha256 FROM module_versions) \
         AND sha256 NOT IN (SELECT f->>'sha256' FROM module_versions, jsonb_array_elements(COALESCE(manifest->'files', '[]')) f WHERE f->>'sha256' IS NOT NULL)",
    )
    .bind(bridge)
    .fetch_all(&app.pool)
    .await?;
    for (sha, size, origin) in unused {
        app.store.delete(&sha).await?;
        tracing::info!("deleted {origin} ({} MB): no module uses it any more", size >> 20);
    }
    // Java as the core unpacked it for preparing Paper, what a broken off preparation left, and downloads and
    // uploads that ended half way.
    let kept: Vec<String> = sqlx::query_scalar("SELECT sha256 FROM software WHERE sha256 IS NOT NULL")
        .fetch_all(&app.pool)
        .await?;
    sweep(&app.config.data.join("java"), |name, _| {
        !kept.iter().any(|sha| sha == name)
    })
    .await;
    sweep(&app.config.data.join("work"), |_, _| true).await;
    sweep(&app.store.tmp_dir(), |_, age| age > Duration::from_secs(24 * 3600)).await;
    Ok(())
}

/// The keys of the server programs and Java versions these pins need. The core prepares Paper with Java for
/// its own architecture.
fn in_use(pins: &[(Platform, Pin)], archs: &[String], own: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (platform, pin) in pins {
        out.extend(archs.iter().filter_map(|a| software_key(*platform, pin, a)));
        if let Some(java) = pin.java {
            out.extend(
                archs
                    .iter()
                    .map(String::as_str)
                    .chain([own])
                    .map(|a| format!("java/{java}/{a}")),
            );
        }
    }
    out
}

/// Removes what a folder holds, judged by name and age.
async fn sweep(dir: &Path, unused: impl Fn(&str, Duration) -> bool) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(e)) = entries.next_entry().await {
        let Ok(meta) = e.metadata().await else { continue };
        let age = meta.modified().ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        if unused(&e.file_name().to_string_lossy(), age) {
            let _ = if meta.is_dir() {
                tokio::fs::remove_dir_all(e.path()).await
            } else {
                tokio::fs::remove_file(e.path()).await
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_and_java_of_active_versions_stay() {
        let pin = |key: &str, java: Option<u32>| Pin {
            key: key.into(),
            java,
            flags: vec![],
            build: String::new(),
            paper: None,
            tag: None,
        };
        let pins = [
            (Platform::Paper, pin("paper/26.3/277", Some(25))),
            (Platform::Pumpkin, pin("pumpkin/0.2.2+26.3-26.60", None)),
            (Platform::Forge, pin("", Some(21))),
        ];
        let keys = in_use(&pins, &["x86_64".into(), "aarch64".into()], "x86_64");
        let want = [
            "java/21/aarch64",
            "java/21/x86_64",
            "java/25/aarch64",
            "java/25/x86_64",
            "paper/26.3/277",
            "pumpkin/0.2.2+26.3-26.60/aarch64",
            "pumpkin/0.2.2+26.3-26.60/x86_64",
        ];
        assert_eq!(keys.iter().map(String::as_str).collect::<Vec<_>>(), want);
        // A core on ARM prepares Paper for a node on x86 with its own Java.
        assert!(in_use(&pins[..1], &["x86_64".into()], "aarch64").contains("java/25/aarch64"));
        assert!(in_use(&[], &["x86_64".into()], "x86_64").is_empty());
    }
}
