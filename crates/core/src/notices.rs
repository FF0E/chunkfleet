//! Notices: problems that are true right now. Ported from the earlier project's `notices.go`.
//! They are worked out afresh from the current state each time, so each disappears by itself when
//! its problem is gone.

use crate::app::{App, SILENT};
use crate::db::{self, keys};
use messages::agent::{ExitKind, State};
use messages::bridge::ProblemKind;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// A crash stays among the notices this long, also once the server runs again.
const CRASH_SHOWN: i64 = 600;

#[derive(Debug, Clone, Serialize)]
pub struct Notice {
    pub text: String,
    /// The page with the details.
    pub link: String,
}

fn n(text: String, link: &str) -> Notice {
    Notice {
        text,
        link: link.to_string(),
    }
}

pub async fn list(app: &App) -> anyhow::Result<Vec<Notice>> {
    let mut out = Vec::new();
    let nodes: Vec<(Uuid, String, bool)> =
        sqlx::query_as("SELECT id, name, token_hash IS NOT NULL FROM nodes ORDER BY name")
            .fetch_all(&app.pool)
            .await?;
    let names: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT instance, name FROM modules WHERE instance IS NOT NULL")
            .fetch_all(&app.pool)
            .await?
            .into_iter()
            .collect();
    let label = |id: &Uuid| {
        names
            .get(id)
            .map(|m| format!("{m} ({})", short(id)))
            .unwrap_or_else(|| short(id))
    };
    let now = unix_now();
    let machines = db::setting(&app.pool, keys::MACHINES_URL)
        .await?
        .unwrap_or_else(|| "CORE".into());
    {
        let seen = app.seen.lock().unwrap();
        for (id, name, enrolled) in &nodes {
            if !enrolled {
                continue;
            }
            match seen.get(id) {
                None if app.started.elapsed() > SILENT * 2 => out.push(n(
                    format!("Node {name} has not called since the core started."),
                    "/nodes",
                )),
                Some(s) if s.at.elapsed() >= SILENT => out.push(n(
                    format!("Node {name} has been silent for {}.", ago(s.at.elapsed())),
                    "/nodes",
                )),
                _ => {}
            }
            let Some(s) = seen.get(id) else { continue };
            if s.at.elapsed() >= SILENT {
                continue;
            }
            if s.unsupported {
                out.push(n(format!("The agent on node {name} is too old for this core. Its servers run on, but nothing changes there until you update it on that machine with: curl -fsSL {machines}/install-agent.sh | sudo bash"), "/nodes"));
            } else if s.report.version != messages::BUILD {
                out.push(n(format!("The agent on node {name} is build {}, and the core is {}. Update it on that machine with: curl -fsSL {machines}/install-agent.sh | sudo bash", s.report.version, messages::BUILD), "/nodes"));
            }
            for i in &s.report.instances {
                if i.state == State::Failed
                    && let Some(e) = &i.error
                {
                    out.push(n(
                        format!("{} on node {name} does not start: {e}", label(&i.id)),
                        "/instances",
                    ));
                }
                if let Some(exit) = &i.last_exit
                    && now - exit.at < CRASH_SHOWN
                {
                    match exit.kind {
                        ExitKind::OutOfMemory => out.push(n(
                            format!(
                                "{} on node {name} was killed for using more memory than its limit, {} ago.",
                                label(&i.id),
                                ago(Duration::from_secs((now - exit.at) as u64))
                            ),
                            "/instances",
                        )),
                        ExitKind::Crash => out.push(n(
                            format!(
                                "{} on node {name} crashed {} ago: {}.",
                                label(&i.id),
                                ago(Duration::from_secs((now - exit.at) as u64)),
                                exit.detail
                            ),
                            "/instances",
                        )),
                        ExitKind::Clean => {}
                    }
                }
            }
        }
    }
    let live = app.game.snapshot().await;
    for p in &live.problems {
        let since = p
            .since
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(now);
        let text = match p.kind {
            ProblemKind::Unreachable => format!(
                "Velocity cannot reach {}: {}. A closed firewall is the usual cause. Since {} ago.",
                label(&p.server),
                p.detail,
                ago(Duration::from_secs((now - since).max(0) as u64))
            ),
            ProblemKind::LoginRefused => format!(
                "{} refused a login through Velocity: {}. A wrong forwarding secret is the usual cause.",
                label(&p.server),
                p.detail
            ),
        };
        out.push(n(text, "/instances"));
    }
    for id in &live.old_bridges {
        out.push(n(format!("{} still runs the bridge of another version of the core. Players notice nothing, but the panel may not be able to do everything until you restart it.", label(id)), "/modules"));
    }
    for text in app.resolving.lock().unwrap().values() {
        out.push(n(text.clone(), "/modules"));
    }
    let running: HashSet<&String> = {
        let seen = app.seen.lock().unwrap();
        seen.values()
            .flat_map(|s| &s.report.instances)
            .filter(|i| matches!(i.state, State::Running | State::Starting))
            .filter_map(|i| names.get(&i.id))
            .collect()
    };
    for (module, why) in app.waiting.lock().unwrap().values().flatten() {
        let how = if running.contains(module) {
            "keeps running as it is until its new version is ready"
        } else {
            "is switched on but not running yet"
        };
        out.push(n(format!("{module} {how}: {why}."), "/modules"));
    }
    let modules: Vec<(String, bool, Option<Uuid>, bool)> =
        sqlx::query_as("SELECT name, switched_on, persistent_node, layer FROM modules ORDER BY name")
            .fetch_all(&app.pool)
            .await?;
    for (name, on, node, layer) in &modules {
        if *on && node.is_none() && !layer {
            out.push(n(
                format!("{name} is switched on, but no node is chosen for it."),
                "/modules",
            ));
        }
    }
    // A node's switched on servers against its memory budget.
    let planned: Vec<(String, i64, serde_json::Value, serde_json::Value)> = sqlx::query_as(
        "SELECT n.name, n.memory_mb, v.manifest, m.setting_values FROM modules m JOIN nodes n ON n.id = m.persistent_node JOIN module_versions v ON v.sha256 = m.active WHERE m.switched_on",
    )
    .fetch_all(&app.pool)
    .await?;
    let mut need: std::collections::BTreeMap<String, (i64, i64)> = Default::default();
    for (node, budget, m, values) in planned {
        let mb = serde_json::from_value(m)
            .map(|m| crate::settings::applied(&m, &values).memory_mb() as i64)
            .unwrap_or(0);
        let e = need.entry(node).or_insert((budget, 0));
        e.1 += mb;
    }
    for (node, (budget, used)) in need {
        if used > budget {
            out.push(n(format!("The servers switched on for node {node} need {used} MB, more than its memory budget of {budget} MB."), "/nodes"));
        }
    }
    if modules.iter().any(|m| !m.3) && db::setting(&app.pool, keys::LOBBY).await?.is_none() {
        out.push(n("No module is chosen as the lobby, so Velocity has nowhere to put players who join. Choose one on the Settings page.".into(), "/settings"));
    }
    if !live.settled {
        out.push(n(
            "The core started moments ago; the list of running servers is still rebuilding.".into(),
            "/instances",
        ));
    }
    Ok(out)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn short(id: &Uuid) -> String {
    id.to_string()[..8].to_string()
}

/// A duration in words, such as "3 minutes".
pub fn ago(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..=59 => format!("{s} seconds"),
        60..=3599 => format!("{} minutes", s / 60),
        3600..=86399 => format!("{} hours", s / 3600),
        _ => format!("{} days", s / 86400),
    }
}
