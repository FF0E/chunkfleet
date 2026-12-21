//! The link between a bridge and the core: one WebSocket per bridge, at `/api/bridge`, signed
//! in with a token that belongs to the bridge's one instance. Every message is one JSON text
//! frame with a `type` field.
//!
//! Stage one needs only Velocity's bridge. The messages for stored game data (batches,
//! requests and their answers) come with stage two.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The version of this link.
pub const PROTOCOL: u32 = 1;

/// From a bridge to the core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromBridge {
    /// The first message after connecting.
    Hello {
        protocol: u32,
        instance: Uuid,
        version: String,
        game_mode: String,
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
    /// Velocity's own count of players on each server it knows, by server name.
    Players { servers: BTreeMap<String, u32> },
    /// Velocity cannot reach a server, or the server refused a login, which nearly always means
    /// a closed firewall or a wrong forwarding secret.
    Problem {
        server: Uuid,
        kind: ProblemKind,
        detail: String,
    },
    /// A problem reported earlier is gone.
    Recovered { server: Uuid, kind: ProblemKind },
    /// The result of a console command.
    Result { id: u64, ok: bool, detail: String },
    /// The server shuts down.
    Goodbye,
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
    /// The full list of live instances and of game modes: on connect, then after every change.
    /// Sent to Velocity and to lobbies.
    Registry(Registry),
    /// Run this console command. Used for Velocity, which has no management interface.
    Command { id: u64, line: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    pub version: u64,
    /// False while the live list rebuilds after a start of the core. Until then a bridge
    /// removes nothing it already knows.
    pub settled: bool,
    /// The game mode players join in and return to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobby: Option<String>,
    #[serde(default)]
    pub modes: Vec<ModeEntry>,
    #[serde(default)]
    pub instances: Vec<LiveInstance>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeEntry {
    pub name: String,
    /// How the lobby menu shows it. A mode without a label is not in the menu.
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
    pub game_mode: String,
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
