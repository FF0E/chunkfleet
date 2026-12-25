//! The link between an agent and the core.
//!
//! Every two seconds the agent sends `POST /api/agent/sync` with its node token and a [`Sync`].
//! The core answers with a [`SyncAnswer`]: the complete list of what the node should have, when
//! it has a newer one than the agent holds, and any pending requests. The core never sends a
//! command such as "start this"; the agent compares the list with reality and fixes the
//! difference.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The version of this link. The core gives no list to an agent with another version, because
/// an agent that misreads a list could remove things it should keep.
pub const PROTOCOL: u32 = 2;

/// HTTP status with which the core refuses an agent whose [`PROTOCOL`] it does not support.
pub const STATUS_UNSUPPORTED: u16 = 426;

/// The agent's call: its report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sync {
    pub protocol: u32,
    /// The agent's build, shown on the Nodes page.
    pub version: String,
    /// The version of the list the agent holds, 0 for none.
    pub list: u64,
    /// The core address the agent called, as its configuration holds it.
    pub core: String,
    pub facts: Facts,
    pub usage: Usage,
    #[serde(default)]
    pub instances: Vec<InstanceReport>,
    /// Answers to requests the core sent with earlier answers.
    #[serde(default)]
    pub answers: Vec<Answer>,
}

/// What does not change while the agent runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    pub hostname: String,
    /// `x86_64` or `aarch64`.
    pub arch: String,
    pub cpus: u32,
    pub memory_mb: u64,
    /// The machine's own addresses, loopback and link local left out, for the owner to pick
    /// the game address from.
    #[serde(default)]
    pub addresses: Vec<String>,
}

/// The machine's use right now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Share of all CPUs in use since the last call, in percent.
    pub cpu: f32,
    pub memory_used_mb: u64,
    pub disk_free_mb: u64,
    pub disk_total_mb: u64,
}

/// One instance as the agent sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceReport {
    pub id: Uuid,
    pub state: State,
    /// The game port, once one is assigned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The restart number the running server started with.
    pub restart: u64,
    /// The server said it has finished starting: through the management protocol, or for
    /// Velocity, which has none, by listening on its port.
    pub ready: bool,
    /// It runs with earlier settings or an earlier version of its module than the list now holds. A
    /// restart brings the new ones.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    /// The player limit it started with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
    /// When the current run began, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// How the last run ended, also when systemd has restarted the server since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_exit: Option<Exit>,
    /// Why it does not run as wanted: a missing setting, a failed download, a server that did
    /// not listen where it was told to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u64>,
    /// The ticks a second its world manages: 20 when it keeps up, less when it is slow, near 0 when it is
    /// frozen. None for a server that does not run, and for a program that cannot be asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticks: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Files are being fetched or copied.
    Preparing,
    /// The process runs and has not said it is ready.
    Starting,
    Running,
    Stopping,
    /// Not running, as wanted (a persistent server that is off).
    Stopped,
    /// It should run but does not: see `error` and `last_exit`. The agent tries again after
    /// a growing wait.
    Failed,
    /// A disposable instance whose process has ended. It never starts again.
    Ended,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exit {
    /// In seconds since 1970.
    pub at: i64,
    pub kind: ExitKind,
    /// Such as "exit status 1" or "signal: killed (out of memory)".
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitKind {
    /// It stopped when asked to, or exited with success.
    Clean,
    /// It exited with an error or died from a signal.
    Crash,
    /// The kernel killed it for using more memory than its limit.
    OutOfMemory,
}

/// The core's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncAnswer {
    /// The complete list, when it is newer than the one the agent holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<List>,
    #[serde(default)]
    pub requests: Vec<Request>,
}

/// Everything the node should have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub version: u64,
    pub node: NodeSettings,
    /// Every store file the instances below need.
    #[serde(default)]
    pub files: Vec<StoreFile>,
    /// The instances that should run, in the order they should start.
    #[serde(default)]
    pub instances: Vec<InstanceSpec>,
    /// Switched on servers whose module got a new version that is not ready yet, since the core still
    /// fetches what it needs. The agent goes on with what the last list said about them.
    #[serde(default)]
    pub hold: Vec<Uuid>,
    /// Persistent servers removed in the panel. Their folders move to the trash. A persistent
    /// server that is merely missing from `instances` and `hold` only stops.
    #[serde(default)]
    pub delete: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeSettings {
    /// The address the instances listen on, and Velocity connects to.
    pub game_address: String,
    /// The range game ports come from, both ends included, below 32768.
    pub port_min: u16,
    pub port_max: u16,
    /// Compression between Velocity and the servers: off on a shared machine or a private
    /// network, on across the internet.
    pub compression: bool,
    /// The core address the agent and the bridges on this node use.
    pub core: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreFile {
    pub sha256: String,
    pub size: u64,
    pub kind: FileKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// Kept as it is, such as a jar.
    File,
    /// A program, such as Pumpkin, kept as it is with its executable bits set.
    Program,
    /// A module or shared layer, unpacked once on the node.
    Zip,
    /// Java, or a prepared Paper or Folia folder, unpacked once on the node.
    TarGz,
}

/// One instance, with everything resolved: the agent knows nothing about modules,
/// settings or download services.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceSpec {
    pub id: Uuid,
    /// The name of the module it runs.
    pub module: String,
    pub platform: Platform,
    pub persistent: bool,
    /// Raised by the restart button: the agent restarts a running server once when it sees
    /// a higher number.
    pub restart: u64,
    /// The memory limit, and the instance's cost in the node's budget.
    pub memory_mb: u64,
    /// Java's heap: the memory minus a reserve, unless the module sets it.
    pub heap_mb: u64,
    /// Its share when the processor is busy, against 100 for a server without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_weight: Option<u32>,
    /// The most processor time it may use, in percent of one core: 200 is two cores. None is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_limit: Option<u32>,
    /// Java's archive, by SHA-256. None for Pumpkin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<String>,
    /// The server software: a jar, a program, or a prepared Paper or Folia folder.
    pub software: String,
    /// Shared layers, copied first, in this order.
    #[serde(default)]
    pub layers: Vec<String>,
    /// The module's zip, copied after the layers.
    pub zip: String,
    /// Third party files the module names by address and fingerprint.
    #[serde(default)]
    pub files: Vec<PinnedFile>,
    /// Files in which placeholders are filled in.
    #[serde(default)]
    pub render: Vec<String>,
    /// Paths of a persistent server that are replaced at every start.
    #[serde(default)]
    pub managed: Vec<String>,
    /// Values for the placeholders.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// Java's start flags, as PaperMC recommends them or as the module sets them.
    #[serde(default)]
    pub flags: Vec<String>,
    /// A start command that replaces the platform's own.
    #[serde(default)]
    pub start: Vec<String>,
    /// A fixed game port, which Velocity needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Extra ports, such as one for voice chat.
    #[serde(default)]
    pub ports: Vec<ExtraPort>,
    /// Players one instance can take.
    pub slots: u32,
    /// Velocity's modern forwarding secret.
    pub forwarding_secret: String,
    /// The bridge, for Velocity and for modules that report about games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge: Option<BridgeSpec>,
    /// Seconds a start may take before it counts as failed.
    pub start_timeout: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Paper,
    Folia,
    Fabric,
    Forge,
    Neoforge,
    Pumpkin,
    Velocity,
}

impl Platform {
    pub fn uses_java(self) -> bool {
        self != Platform::Pumpkin
    }

    pub fn name(self) -> &'static str {
        match self {
            Platform::Paper => "paper",
            Platform::Folia => "folia",
            Platform::Fabric => "fabric",
            Platform::Forge => "forge",
            Platform::Neoforge => "neoforge",
            Platform::Pumpkin => "pumpkin",
            Platform::Velocity => "velocity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinnedFile {
    /// Where the file goes in the instance folder.
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtraPort {
    /// The placeholder `${PORT_<NAME>}` holds the port the agent assigned.
    pub name: String,
    pub udp: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeSpec {
    /// The bridge jar, by SHA-256.
    pub jar: String,
    /// The token the bridge signs in with. It belongs to this one instance.
    pub token: String,
}

/// A request the agent answers in a later call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    pub instance: Uuid,
    #[serde(flatten)]
    pub kind: RequestKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RequestKind {
    /// The end of the instance's log, from systemd's journal.
    Log { lines: u32 },
    /// One of the standard actions of the Minecraft Server Management Protocol, such as a
    /// message to everyone, a kick or a save. Never a free console command.
    Action {
        method: String,
        #[serde(default)]
        params: serde_json::Value,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub id: u64,
    pub ok: bool,
    /// The log lines, the action's result, or the error.
    pub result: serde_json::Value,
}

/// The standard actions the agent passes to a server's management interface. Anything else is
/// refused, so the panel can never run a free command.
pub const ACTIONS: &[&str] = &[
    "minecraft:server/system_message",
    "minecraft:server/save",
    "minecraft:server/stop",
    "minecraft:players",
    "minecraft:players/kick",
    "minecraft:allowlist",
    "minecraft:allowlist/add",
    "minecraft:allowlist/remove",
    "minecraft:bans",
    "minecraft:bans/add",
    "minecraft:bans/remove",
    "minecraft:operators",
    "minecraft:operators/add",
    "minecraft:operators/remove",
    "minecraft:gamerules",
    "minecraft:gamerules/update",
    "minecraft:server/status",
];
