//! The core's configuration file and the state its parts share.

use crate::game;
use crate::store::Store;
use anyhow::{Context, Result};
use messages::agent::{Answer, Request, RequestKind, Sync};
use serde::Deserialize;
use sqlx::PgPool;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::{Notify, oneshot};
use uuid::Uuid;

/// The core's configuration file, which only the core's own user can read. Everything an owner
/// changes later lives in the database and on the Settings page.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Loopback only: the Cloudflare Tunnel publishes it, so the machine needs no open port.
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_data")]
    pub data: PathBuf,
    /// The panel database, as a PostgreSQL connection address.
    pub database: String,
}

fn default_listen() -> String {
    "127.0.0.1:8740".to_string()
}

fn default_data() -> PathBuf {
    PathBuf::from(format!("/var/lib/{}", messages::NAME))
}

impl Config {
    pub fn default_path() -> PathBuf {
        PathBuf::from(format!("/etc/{}/core.toml", messages::NAME))
    }

    pub fn load(path: &std::path::Path) -> Result<Config> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
    }
}

/// What a node's agent said last.
pub struct Seen {
    pub at: Instant,
    pub report: Sync,
    /// The agent's link version is not supported.
    pub unsupported: bool,
}

/// Requests waiting for the next call of a node's agent, and handlers waiting for the answers.
#[derive(Default)]
pub struct Requests {
    next: u64,
    pending: HashMap<Uuid, Vec<Request>>,
    waiting: HashMap<u64, oneshot::Sender<Answer>>,
}

pub struct App {
    pub pool: PgPool,
    pub config: Config,
    pub store: Store,
    pub started: Instant,
    pub seen: Mutex<HashMap<Uuid, Seen>>,
    pub requests: Mutex<Requests>,
    pub game: game::Handle,
    /// Wakes the resolver, which pins and fetches server software, Java and pinned files.
    pub resolve: Notify,
    /// What the resolver is waiting for or failed at, by key, for notices.
    pub resolving: Mutex<BTreeMap<String, String>>,
    /// Why switched on modules are not in their node's list yet, by node, for notices.
    pub waiting: Mutex<HashMap<Uuid, crate::lists::Waiting>>,
    /// The bridge jar shipped inside the core, by SHA-256 once stored.
    pub bridge_jar: Mutex<Option<String>>,
    /// The placeholders the files of a module's version use, by the version's SHA-256, read once from its zip.
    pub placeholders: Mutex<HashMap<String, std::collections::BTreeSet<String>>>,
}

/// After this long without a call, a node counts as silent.
pub const SILENT: Duration = Duration::from_secs(30);

impl App {
    /// Queues a request for a node's agent and waits for its answer: the agent calls every two
    /// seconds, picks the request up, and answers in its next call.
    pub async fn ask(&self, node: Uuid, instance: Uuid, kind: RequestKind) -> Result<Answer, String> {
        let (tx, rx) = oneshot::channel();
        let id = {
            let mut r = self.requests.lock().unwrap();
            r.next += 1;
            let id = r.next;
            r.pending.entry(node).or_default().push(Request { id, instance, kind });
            r.waiting.insert(id, tx);
            id
        };
        match tokio::time::timeout(Duration::from_secs(15), rx).await {
            Ok(Ok(answer)) => Ok(answer),
            _ => {
                let mut r = self.requests.lock().unwrap();
                r.waiting.remove(&id);
                if let Some(list) = r.pending.get_mut(&node) {
                    list.retain(|q| q.id != id);
                }
                Err("the node's agent did not answer within 15 seconds".to_string())
            }
        }
    }

    /// Takes the requests waiting for a node.
    pub fn take_requests(&self, node: Uuid) -> Vec<Request> {
        self.requests.lock().unwrap().pending.remove(&node).unwrap_or_default()
    }

    /// Hands answers to the handlers waiting for them.
    pub fn deliver(&self, answers: Vec<Answer>) {
        let mut r = self.requests.lock().unwrap();
        for a in answers {
            if let Some(tx) = r.waiting.remove(&a.id) {
                let _ = tx.send(a);
            }
        }
    }

    /// The node an instance runs on, by its agent's last report.
    pub fn node_of(&self, instance: Uuid) -> Option<Uuid> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .find(|(_, s)| s.report.instances.iter().any(|i| i.id == instance))
            .map(|(n, _)| *n)
    }
}
