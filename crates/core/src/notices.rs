//! Notices: problems that are true right now. Ported from the earlier project's `notices.go`.
//! They are worked out afresh from the current state each time, so each disappears by itself when
//! its problem is gone. Each one leads to the page where the problem can be seen or solved.

use crate::agents::is_loopback;
use crate::app::{App, SILENT};
use crate::db::{self, keys};
use crate::inventory::{self, Module};
use messages::agent::{ExitKind, Platform, State};
use messages::bridge::ProblemKind;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::IpAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// A crash stays among the notices this long, also once the server runs again.
const CRASH_SHOWN: i64 = 600;

/// How a world does, by the ticks a second its agent measures. Players begin to feel it below 15.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Normal,
    Slow,
    Frozen,
}

pub fn pace(ticks: f32) -> Pace {
    match ticks {
        t if t < 1.0 => Pace::Frozen,
        t if t < 15.0 => Pace::Slow,
        _ => Pace::Normal,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Notice {
    pub text: String,
    /// The page with the details.
    pub link: String,
    /// A command for the owner to copy and run on a machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

fn n(text: String, link: impl Into<String>) -> Notice {
    Notice {
        text,
        link: link.into(),
        command: None,
    }
}

#[derive(sqlx::FromRow)]
struct Node {
    id: Uuid,
    name: String,
    enrolled: bool,
    memory_mb: i64,
    game_address: String,
}

pub async fn list(app: &App) -> anyhow::Result<Vec<Notice>> {
    let mut out = Vec::new();
    let nodes: Vec<Node> = sqlx::query_as(
        "SELECT id, name, token_hash IS NOT NULL AS enrolled, memory_mb, game_address FROM nodes ORDER BY name",
    )
    .fetch_all(&app.pool)
    .await?;
    let modules = inventory::modules(&app.pool).await?;
    let owner = |id: &Uuid| modules.iter().find(|m| m.instance == Some(*id));
    let label = |id: &Uuid| owner(id).map_or_else(|| short(id), |m| format!("{} ({})", m.name, short(id)));
    let page = |id: &Uuid| format!("/instances/{id}");
    let now = unix_now();
    let machines = db::setting(&app.pool, keys::MACHINES_URL).await?.unwrap_or_default();
    // What each instance does, by the word of an agent that still calls.
    let mut states: HashMap<Uuid, State> = HashMap::new();
    // The servers that still run with earlier settings.
    let mut stale: HashSet<Uuid> = HashSet::new();
    // The nodes on other machines than the core's: their agent calls the core on an address that is not a
    // local one, and the machine has another name than the core's.
    let mut elsewhere: HashSet<Uuid> = HashSet::new();
    let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    {
        let seen = app.seen.lock().unwrap();
        for node in nodes.iter().filter(|n| n.enrolled) {
            let name = &node.name;
            let Some(s) = seen.get(&node.id) else {
                if app.started.elapsed() > SILENT * 2 {
                    out.push(n(
                        format!("Node {name} has not called since the core started."),
                        "/nodes",
                    ));
                }
                continue;
            };
            if !is_loopback(&s.report.core) && s.report.facts.hostname != hostname.trim() {
                elsewhere.insert(node.id);
            }
            if s.at.elapsed() >= SILENT {
                out.push(n(
                    format!("Node {name} has been silent for {}.", ago(s.at.elapsed())),
                    "/nodes",
                ));
                continue;
            }
            // The agent is updated from the address it already uses, which that machine can reach.
            let core = [s.report.core.as_str(), machines.as_str()]
                .into_iter()
                .find(|c| !c.is_empty())
                .unwrap_or("CORE");
            let update = Some(format!("curl -fsSL {core}/install-agent.sh | sudo bash"));
            if s.unsupported {
                let text = format!(
                    "The agent on node {name} is too old for this core. Its servers run on, but nothing changes there \
                     until it is updated with this command on that machine:"
                );
                out.push(Notice {
                    command: update,
                    ..n(text, "/nodes")
                });
            } else if s.report.version != messages::BUILD {
                let text = format!(
                    "The agent on node {name} is build {}, and the core is {}. This command on that machine updates it:",
                    s.report.version,
                    messages::BUILD
                );
                out.push(Notice {
                    command: update,
                    ..n(text, "/nodes")
                });
            }
            let usage = &s.report.usage;
            if usage.disk_total_mb > 0 && usage.disk_free_mb < (usage.disk_total_mb / 10).min(3072) {
                let text = format!(
                    "Node {name} has only {} MB of disk left. A world can be damaged when the disk fills up.",
                    usage.disk_free_mb
                );
                out.push(n(text, "/nodes"));
            }
            for i in &s.report.instances {
                states.insert(i.id, i.state);
                if i.stale {
                    stale.insert(i.id);
                }
                if i.state == State::Failed
                    && let Some(e) = &i.error
                {
                    out.push(n(
                        format!("{} on node {name} does not start: {e}", label(&i.id)),
                        page(&i.id),
                    ));
                }
                match i.ticks.map(pace) {
                    Some(Pace::Frozen) => out.push(n(
                        format!(
                            "The world of {} on node {name} is frozen: it has not moved for some seconds, and its \
                             players are stuck. If it does not come back by itself, restart it.",
                            label(&i.id)
                        ),
                        page(&i.id),
                    )),
                    Some(Pace::Slow) => out.push(n(
                        format!(
                            "The world of {} on node {name} is slow: it makes {:.0} ticks a second, where 20 are \
                             normal, and its players feel that as lag. The usual causes are many players in new \
                             land, too little memory, or a processor that is busy.",
                            label(&i.id),
                            i.ticks.unwrap_or_default()
                        ),
                        page(&i.id),
                    )),
                    Some(Pace::Normal) | None => {}
                }
                let Some(exit) = i.last_exit.as_ref().filter(|e| now - e.at < CRASH_SHOWN) else {
                    continue;
                };
                let when = ago(Duration::from_secs((now - exit.at).max(0) as u64));
                let who = label(&i.id);
                match exit.kind {
                    ExitKind::OutOfMemory => out.push(n(
                        format!("{who} on node {name} was killed for using more memory than its limit, {when} ago."),
                        page(&i.id),
                    )),
                    ExitKind::Crash => out.push(n(
                        format!("{who} on node {name} crashed {when} ago: {}.", exit.detail),
                        page(&i.id),
                    )),
                    ExitKind::Clean => {}
                }
            }
        }
    }
    let live = app.game.snapshot().await;
    for p in &live.problems {
        let text = match p.kind {
            // A server that still starts, or is switched off, cannot answer, and its agent says so. Velocity's
            // word counts for one that should answer, and for one whose node has gone silent.
            ProblemKind::Unreachable if states.get(&p.server).is_some_and(|s| *s != State::Running) => continue,
            ProblemKind::Unreachable => {
                let since = p.since.duration_since(UNIX_EPOCH).map_or(now, |d| d.as_secs() as i64);
                // A server takes a new game address or port only when it starts, and Velocity looks for it at
                // the new one at once.
                let cause = if stale.contains(&p.server) {
                    "It still runs with earlier settings, as after a change of its node's game address or ports: \
                     restart it"
                } else {
                    "A closed firewall or a wrong game address is the usual cause"
                };
                format!(
                    "Velocity cannot reach {}: {}. {cause}. Since {} ago.",
                    label(&p.server),
                    p.detail,
                    ago(Duration::from_secs((now - since).max(0) as u64))
                )
            }
            ProblemKind::LoginRefused => format!(
                "{} refused a login through Velocity: {}. A wrong forwarding secret is the usual cause.",
                label(&p.server),
                p.detail
            ),
        };
        out.push(n(text, page(&p.server)));
    }
    for id in &live.old_bridges {
        let text = format!(
            "{} still runs the bridge of another version of the core. Players notice nothing, but the panel may \
             not be able to do everything until you restart it.",
            label(id)
        );
        out.push(n(text, page(id)));
    }
    // What the resolver could not fetch, under keys that begin with the module's name.
    for (key, text) in app.resolving.lock().unwrap().iter() {
        let module = modules.iter().find(|m| key.split('/').next() == Some(m.name.as_str()));
        out.push(n(
            text.clone(),
            module.map_or("/modules".to_string(), |m| format!("/modules/{}", m.name)),
        ));
    }
    for (module, why) in app.waiting.lock().unwrap().values().flatten() {
        let runs = modules
            .iter()
            .find(|m| &m.name == module)
            .and_then(|m| states.get(&m.instance?))
            .is_some_and(|s| matches!(s, State::Running | State::Starting));
        let how = if runs {
            "keeps running as it is until its new version is ready"
        } else {
            "is switched on but not running yet"
        };
        out.push(n(format!("{module} {how}: {why}."), format!("/modules/{module}")));
    }
    let servers: Vec<_> = modules.iter().filter(|m| !m.layer && m.switched_on).collect();
    for m in servers.iter().filter(|m| m.node.is_none()) {
        let text = format!("{} is switched on, but no node is chosen for it.", m.name);
        out.push(n(text, format!("/modules/{}", m.name)));
    }
    // A node's switched on servers against its memory budget.
    let mut planned: BTreeMap<Uuid, i64> = BTreeMap::new();
    for m in &servers {
        if let Some(node) = m.node {
            *planned.entry(node).or_default() += m.applied().memory_mb() as i64;
        }
    }
    for node in nodes.iter().filter(|n| n.memory_mb > 0) {
        let used = planned.get(&node.id).copied().unwrap_or(0);
        if used > node.memory_mb {
            let text = format!(
                "The servers switched on for node {} need {used} MB, more than its memory budget of {} MB.",
                node.name, node.memory_mb
            );
            out.push(n(text, "/nodes"));
        }
    }
    // Velocity reaches every server at its node's game address. Loopback only works on Velocity's own node.
    let velocity = servers
        .iter()
        .find(|m| m.manifest.platform() == Some(Platform::Velocity))
        .and_then(|m| m.node);
    if let Some(home) = velocity.and_then(|id| nodes.iter().find(|n| n.id == id)) {
        for node in nodes.iter().filter(|n| n.id != home.id && planned.contains_key(&n.id)) {
            if node.game_address.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
                let text = format!(
                    "The servers on node {} listen on {}, where Velocity on node {} cannot reach them. Give node {} \
                     a game address that node {} can reach.",
                    node.name, node.game_address, home.name, node.name, home.name
                );
                out.push(n(text, "/nodes"));
            }
        }
    }
    // A value such as the database's address is set once for all servers. One that means "this machine" leads
    // each server to its own machine, which is right only on the machine the value was written for.
    let local: Vec<(String, String)> = sqlx::query_as("SELECT name, value FROM network_values WHERE NOT secret")
        .fetch_all(&app.pool)
        .await?
        .into_iter()
        .filter(|(_, value): &(String, String)| is_loopback(value))
        .collect();
    for node in nodes.iter().filter(|n| elsewhere.contains(&n.id)) {
        for (value, address) in &local {
            let mut users = Vec::new();
            for m in servers.iter().filter(|m| m.node == Some(node.id)) {
                if placeholders(app, m, &modules).await.contains(value) {
                    users.push(m.name.as_str());
                }
            }
            if !users.is_empty() {
                let text = format!(
                    "{} on node {} {} {value}, which is {address}. On every machine that address means the \
                     machine itself, and node {} is not the core's machine, so {} in the wrong place. On the \
                     Settings page, give {value} an address that every node can reach.",
                    users.join(" and "),
                    node.name,
                    if users.len() == 1 { "uses" } else { "use" },
                    node.name,
                    if users.len() == 1 { "it looks" } else { "they look" },
                );
                out.push(n(text, "/settings"));
            }
        }
    }
    if modules.iter().any(|m| !m.layer) && db::setting(&app.pool, keys::LOBBY).await?.is_none() {
        let text = "No module is chosen as the lobby, so Velocity has nowhere to put players who join. Choose one on \
                    the Settings page.";
        out.push(n(text.into(), "/settings"));
    }
    // Of no interest while there is no node whose servers the list could be missing.
    if !live.settled && nodes.iter().any(|n| n.enrolled) {
        let text = "The core started moments ago; the list of running servers is still rebuilding.";
        out.push(n(text.into(), "/instances"));
    }
    Ok(out)
}

/// The placeholders that the files of a module and of its shared layers use, read from their zips once.
async fn placeholders(app: &App, module: &Module, all: &[Module]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let layers = all.iter().filter(|l| l.layer && module.manifest.base.contains(&l.name));
    for m in std::iter::once(module).chain(layers) {
        if let Some(known) = app.placeholders.lock().unwrap().get(&m.sha256) {
            out.extend(known.iter().cloned());
            continue;
        }
        let (zip, render) = (app.store.path(&m.sha256), m.manifest.render.clone());
        let found = tokio::task::spawn_blocking(move || crate::modules::placeholders_of(&zip, &render)).await;
        if let Ok(Ok(found)) = found {
            out.extend(found.iter().cloned());
            app.placeholders.lock().unwrap().insert(m.sha256.clone(), found);
        }
    }
    out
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
