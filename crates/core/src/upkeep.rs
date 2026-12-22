//! Looking after Pumpkin's memory. Pumpkin 0.2.2, the last one for Minecraft 26.3, never frees a player
//! who left: its connection and its player hold each other. Each visit costs the lobby about 1 MB, so with
//! 1 GB it would be killed after some 900 visits, with everyone in it, and nobody could join meanwhile.
//! Pumpkin starts in a fraction of a second, so it is restarted before that, while nobody is on it.
//! Pumpkin 0.3.0, for Minecraft 26.4, no longer has the fault, and this file can go with 26.3.

use crate::app::{App, SILENT};
use crate::game::Snapshot;
use crate::packages::Manifest;
use crate::settings;
use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub async fn run(app: Arc<App>) {
    let mut every = tokio::time::interval(Duration::from_secs(30));
    loop {
        every.tick().await;
        if let Err(e) = once(&app).await {
            tracing::warn!("looking after Pumpkin's memory: {e:#}");
        }
    }
}

async fn once(app: &App) -> Result<()> {
    let rows: Vec<(String, Uuid, serde_json::Value, serde_json::Value)> = sqlx::query_as(
        "SELECT g.name, g.instance, v.manifest, g.setting_values FROM game_modes g JOIN package_versions v ON v.sha256 = g.active \
         WHERE g.switched_on AND g.instance IS NOT NULL AND v.manifest->>'platform' = 'pumpkin'",
    )
    .fetch_all(&app.pool)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let live = app.game.snapshot().await;
    for (name, id, manifest, values) in rows {
        let limit = settings::applied(&serde_json::from_value::<Manifest>(manifest)?, &values).memory_mb();
        let used = {
            let seen = app.seen.lock().unwrap();
            seen.values().filter(|s| s.at.elapsed() < SILENT).flat_map(|s| &s.report.instances).find(|i| i.id == id && i.ready).and_then(|i| i.memory_mb)
        };
        if let Some(used) = used.filter(|used| due(*used, limit, id, &live)) {
            tracing::info!("restarting {name}: it uses {used} of {limit} MB, which Pumpkin never frees, and nobody is on it");
            sqlx::query("UPDATE game_modes SET restart = restart + 1 WHERE name = $1").bind(&name).execute(&app.pool).await?;
        }
    }
    Ok(())
}

/// Half of its memory is used, and Velocity, which has to be there to know, says that nobody is on it.
fn due(used: u64, limit: u64, id: Uuid, live: &Snapshot) -> bool {
    used * 2 >= limit && live.settled && live.watched && live.instances.iter().any(|(i, _)| i.id == id && i.players == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use messages::bridge::{LiveInstance, LiveState};

    #[test]
    fn only_an_empty_server_that_used_half_its_memory() {
        let id = Uuid::from_u128(1);
        let live = |players, watched, settled| Snapshot {
            instances: vec![(LiveInstance { id, game_mode: "lobby".into(), address: String::new(), slots: 9, bridge: false, state: LiveState::Ready, accepting: true, closing: false, players }, None)],
            watched,
            settled,
            ..Default::default()
        };
        assert!(due(512, 1024, id, &live(0, true, true)));
        assert!(!due(511, 1024, id, &live(0, true, true)), "enough memory is left");
        assert!(!due(900, 1024, id, &live(1, true, true)), "somebody is on it");
        assert!(!due(900, 1024, id, &live(0, false, true)), "without Velocity nobody knows who is on it");
        assert!(!due(900, 1024, id, &live(0, true, false)), "the core started moments ago");
        assert!(!due(900, 1024, Uuid::from_u128(2), &live(0, true, true)));
    }
}
