//! The link between a bridge and the core: one WebSocket per bridge, at `/api/bridge`, signed
//! in with a token that belongs to the bridge's one instance. Every message is one JSON text
//! frame with a `type` field.
//!
//! Stage one needs only Velocity's bridge. The messages for stored game data (batches,
//! requests and their answers) come with stage two.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The version of this link. A bridge keeps running with a newer core until its server restarts: each side
/// ignores what it does not know, and the panel says that Velocity should restart.
pub const PROTOCOL: u32 = 3;

/// From a bridge to the core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromBridge {
    /// The first message after connecting.
    Hello {
        protocol: u32,
        instance: Uuid,
        version: String,
        /// A bridge of link version 2 calls it `game_mode`.
        #[serde(alias = "game_mode")]
        module: String,
        slots: u32,
    },
    /// Sent on every change and every few seconds, from the server's own tick, so a server that
    /// hangs goes quiet while its connection stays open.
    State {
        state: ServerState,
        /// False once a match has started: send nobody else.
        accepting: bool,
        players: u32,
    },
    /// Everyone who is online, and where: on connect, then at most once a second after a change.
    /// Only Velocity sends it.
    Online { players: Vec<OnlinePlayer> },
    /// Velocity cannot reach a server, or the server refused a login, which nearly always means
    /// a closed firewall or a wrong forwarding secret.
    Problem {
        server: Uuid,
        kind: ProblemKind,
        detail: String,
    },
    /// A problem reported earlier is gone.
    Recovered { server: Uuid, kind: ProblemKind },
    /// The result of a console command or an action on players.
    Result { id: u64, ok: bool, detail: String },
    /// The server shuts down.
    Goodbye,
    /// A message of another version of the link.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlinePlayer {
    pub id: Uuid,
    pub name: String,
    /// The instance the player is on. None while Velocity still connects them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerState {
    Starting,
    Ready,
    Ending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    Unreachable,
    LoginRefused,
}

/// From the core to a bridge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToBridge {
    /// The full list of live instances and of modules: on connect, then after every change.
    /// Sent to Velocity and to lobbies.
    Registry(Registry),
    /// Run this console command. Used for Velocity, which has no management interface.
    Command { id: u64, line: String },
    /// Do this to players, and answer with a result. Velocity knows where everyone is, so this works
    /// the same for every server program.
    Act {
        id: u64,
        action: Action,
        /// Whom, by UUID. A message to nobody in particular goes to everyone on `to`, or without
        /// `to` to everyone online.
        #[serde(default)]
        players: Vec<Uuid>,
        /// The instance to move them to, or whose players get the message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Uuid>,
        /// The message, or the reason for a kick.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
}

impl ToBridge {
    /// The message as it goes over the socket. A bridge of link version 2 runs on in Velocity until that
    /// restarts, and it knows modules as game modes, so the registry says everything under both names.
    /// The old names can go once no Velocity runs that was started before 22 December 2026.
    pub fn to_text(&self) -> String {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if matches!(self, ToBridge::Registry(_)) {
            v["modes"] = v["modules"].clone();
            for i in v["instances"].as_array_mut().into_iter().flatten() {
                i["game_mode"] = i["module"].clone();
            }
        }
        v.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// To an instance, whatever its rules for new players say; the server itself has the last word.
    Move,
    /// To a lobby, as /lobby does.
    Lobby,
    Message,
    /// Off the network.
    Kick,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    pub version: u64,
    /// False while the live list rebuilds after a start of the core. Until then a bridge
    /// removes nothing it already knows.
    pub settled: bool,
    /// The module players join in and return to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobby: Option<String>,
    #[serde(default)]
    pub modules: Vec<ModuleEntry>,
    #[serde(default)]
    pub instances: Vec<LiveInstance>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModuleEntry {
    pub name: String,
    /// How the lobby menu shows it. A module without a label is not in the menu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub order: i32,
    /// Closing: running matches finish, nobody else is sent to it.
    #[serde(default)]
    pub closing: bool,
    #[serde(default)]
    pub players: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveInstance {
    pub id: Uuid,
    pub module: String,
    /// host:port, where Velocity reaches it.
    pub address: String,
    pub slots: u32,
    /// Whether it reports its own state. Without a bridge, Velocity counts it as ready once it
    /// answers a status request.
    pub bridge: bool,
    pub state: LiveState,
    pub accepting: bool,
    /// Velocity sends nobody new; it is removed once empty.
    #[serde(default)]
    pub closing: bool,
    #[serde(default)]
    pub players: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveState {
    Starting,
    Ready,
    Ending,
    /// It went quiet. It keeps its last state, and Velocity keeps it: silence is not a stop.
    Unknown,
}
