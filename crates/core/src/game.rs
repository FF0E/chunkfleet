//! The game side of the core: the live instance list and the bridges' WebSockets. One task owns
//! the list, and everything else sends it messages, which keeps the tricky shared state in one
//! place. The panel side talks to it only through [`Handle`].
//!
//! The list lives in memory and is built from the agents' reports and the bridges' messages.
//! Silence is not a stop: an instance leaves the list only when something has seen it end (its
//! agent reports that it no longer runs, or its bridge says goodbye). One that merely goes quiet
//! becomes unknown, keeps its last state, and Velocity keeps it. Until the list has settled after
//! the core starts, bridges are told that it has not, and they remove nothing.
//!
//! Velocity also tells who is online and on which instance, and it is the one to ask for anything
//! that is done to players: it moves, messages and kicks them the same way whatever their server runs.

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use messages::agent::State as AgentState;
use messages::bridge::{
    self, Action, FromBridge, LiveInstance, LiveState, ModuleEntry, OnlinePlayer, ProblemKind, Registry, ServerState,
    ToBridge,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

/// How long the list takes to rebuild after the core starts: agents call every two seconds.
const SETTLE: Duration = Duration::from_secs(15);
/// An instance nothing has spoken for in this long is unknown.
const QUIET: Duration = Duration::from_secs(20);

/// An instance as an agent reports it, with what the panel side knows of it.
#[derive(Debug, Clone)]
pub struct Reported {
    pub id: Uuid,
    pub module: String,
    pub slots: u32,
    pub bridge: bool,
    pub port: Option<u16>,
    pub state: AgentState,
    pub ready: bool,
}

#[derive(Debug, Clone)]
pub struct Problem {
    pub server: Uuid,
    pub kind: ProblemKind,
    pub detail: String,
    pub since: SystemTime,
    /// The instance whose bridge reported it.
    pub by: Uuid,
}

/// What the panel shows of the live list.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub instances: Vec<(LiveInstance, Option<Uuid>)>,
    pub problems: Vec<Problem>,
    pub bridges: Vec<Uuid>,
    /// Connected bridges of another version, which their server loads anew when it restarts.
    pub old_bridges: Vec<Uuid>,
    pub online: Vec<OnlinePlayer>,
    pub settled: bool,
}

type Reply = oneshot::Sender<Result<String, String>>;

enum Msg {
    Agent {
        node: Uuid,
        address: String,
        instances: Vec<Reported>,
    },
    Modules {
        modules: Vec<ModuleEntry>,
        lobby: Option<String>,
        hidden: HashSet<String>,
    },
    Connect {
        instance: Uuid,
        tx: mpsc::UnboundedSender<ToBridge>,
        reply: oneshot::Sender<u64>,
    },
    Bridge {
        instance: Uuid,
        msg: FromBridge,
    },
    Disconnect {
        instance: Uuid,
        session: u64,
    },
    Snapshot {
        reply: oneshot::Sender<Snapshot>,
    },
    Command {
        instance: Uuid,
        line: String,
        reply: Reply,
    },
    Act {
        action: Action,
        players: Vec<Uuid>,
        to: Option<Uuid>,
        text: String,
        reply: Reply,
    },
    ForgetNode {
        node: Uuid,
    },
    Tick,
}

#[derive(Clone)]
pub struct Handle {
    tx: mpsc::UnboundedSender<Msg>,
}

impl Handle {
    pub fn start() -> Handle {
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(run(rx));
        let ticker = tx.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(5));
            loop {
                every.tick().await;
                if ticker.send(Msg::Tick).is_err() {
                    return;
                }
            }
        });
        Handle { tx }
    }

    /// A node's agent reported its instances.
    pub fn agent(&self, node: Uuid, address: String, instances: Vec<Reported>) {
        let _ = self.tx.send(Msg::Agent {
            node,
            address,
            instances,
        });
    }

    /// The modules for the registry, the lobby, and the modules Velocity itself runs, which are
    /// not servers to send players to.
    pub fn modules(&self, modules: Vec<ModuleEntry>, lobby: Option<String>, hidden: HashSet<String>) {
        let _ = self.tx.send(Msg::Modules { modules, lobby, hidden });
    }

    pub async fn snapshot(&self) -> Snapshot {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Msg::Snapshot { reply });
        rx.await.unwrap_or_default()
    }

    /// Runs a console command through an instance's bridge: Velocity has no management interface.
    pub async fn command(&self, instance: Uuid, line: String) -> Result<String, String> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Msg::Command { instance, line, reply });
        answer(rx, 15).await
    }

    /// Does something to players through Velocity: see [`ToBridge::Act`].
    pub async fn act(
        &self,
        action: Action,
        players: Vec<Uuid>,
        to: Option<Uuid>,
        text: String,
    ) -> Result<String, String> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(Msg::Act {
            action,
            players,
            to,
            text,
            reply,
        });
        // Velocity itself gives a server up to 30 seconds to take a player in.
        answer(rx, 35).await
    }

    /// The owner removed a node: its servers are no longer part of the network.
    pub fn forget_node(&self, node: Uuid) {
        let _ = self.tx.send(Msg::ForgetNode { node });
    }

    /// Serves one bridge's WebSocket. The caller has already checked its token.
    pub async fn serve(&self, instance: Uuid, socket: WebSocket) {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ToBridge>();
        let (reply, rx) = oneshot::channel();
        if self
            .tx
            .send(Msg::Connect {
                instance,
                tx: out_tx,
                reply,
            })
            .is_err()
        {
            return;
        }
        let Ok(session) = rx.await else { return };
        let (mut sink, mut stream) = socket.split();
        let tx = self.tx.clone();
        let writer = tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if sink
                    .send(Message::Text(serde_json::to_string(&msg).unwrap_or_default().into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        while let Some(Ok(msg)) = stream.next().await {
            match msg {
                Message::Text(text) => match serde_json::from_str::<FromBridge>(&text) {
                    Ok(m) => {
                        let _ = tx.send(Msg::Bridge { instance, msg: m });
                    }
                    Err(e) => tracing::warn!("bridge {instance} sent an unreadable message: {e}"),
                },
                Message::Close(_) => break,
                _ => {}
            }
        }
        writer.abort();
        let _ = tx.send(Msg::Disconnect { instance, session });
    }
}

async fn answer(rx: oneshot::Receiver<Result<String, String>>, seconds: u64) -> Result<String, String> {
    match tokio::time::timeout(Duration::from_secs(seconds), rx).await {
        Ok(Ok(r)) => r,
        _ => Err(format!("Velocity did not answer within {seconds} seconds")),
    }
}

struct Entry {
    module: String,
    address: String,
    slots: u32,
    bridge: bool,
    node: Option<Uuid>,
    state: LiveState,
    accepting: bool,
    players: u32,
    heard: Instant,
    /// The bridge's own state, which wins over the agent's view while the bridge talks.
    bridge_state: Option<(LiveState, Instant)>,
}

struct Session {
    id: u64,
    tx: mpsc::UnboundedSender<ToBridge>,
    /// The version of the link its bridge speaks, once it has said hello.
    protocol: Option<u32>,
}

#[derive(Default)]
struct World {
    entries: BTreeMap<Uuid, Entry>,
    modules: Vec<ModuleEntry>,
    lobby: Option<String>,
    hidden: HashSet<String>,
    sessions: HashMap<Uuid, Session>,
    problems: BTreeMap<(Uuid, ProblemKind), Problem>,
    commands: HashMap<u64, Reply>,
    /// Who is online, as Velocity last said, and the instance Velocity itself runs as.
    online: Vec<OnlinePlayer>,
    proxy: Option<Uuid>,
    next: u64,
    version: u64,
    sent: Option<Registry>,
}

async fn run(mut rx: mpsc::UnboundedReceiver<Msg>) {
    let started = Instant::now();
    let mut w = World::default();
    let mut was_settled = false;
    while let Some(msg) = rx.recv().await {
        let now = Instant::now();
        match msg {
            Msg::Agent {
                node,
                address,
                instances,
            } => w.agent(node, &address, instances, now),
            Msg::Modules { modules, lobby, hidden } => {
                w.modules = modules;
                w.lobby = lobby;
                w.hidden = hidden;
            }
            Msg::Connect { instance, tx, reply } => {
                w.next += 1;
                let id = w.next;
                let _ = tx.send(ToBridge::Registry(w.registry(started.elapsed() >= SETTLE)));
                w.sessions.insert(instance, Session { id, tx, protocol: None });
                let _ = reply.send(id);
                tracing::info!("bridge of {instance} connected");
            }
            Msg::Bridge { instance, msg } => w.bridge(instance, msg, now),
            Msg::Disconnect { instance, session } => {
                if w.sessions.get(&instance).is_some_and(|s| s.id == session) {
                    w.sessions.remove(&instance);
                    tracing::info!("bridge of {instance} disconnected");
                }
            }
            Msg::Snapshot { reply } => {
                let _ = reply.send(w.snapshot(started.elapsed() >= SETTLE));
            }
            Msg::Command { instance, line, reply } => w.ask(Some(instance), reply, |id| ToBridge::Command { id, line }),
            Msg::Act {
                action,
                players,
                to,
                text,
                reply,
            } => w.ask(w.proxy, reply, |id| ToBridge::Act {
                id,
                action,
                players,
                to,
                text,
            }),
            Msg::ForgetNode { node } => {
                w.entries.retain(|_, e| e.node != Some(node));
            }
            Msg::Tick => {
                for e in w.entries.values_mut() {
                    if now - e.heard > QUIET && e.state != LiveState::Unknown {
                        e.state = LiveState::Unknown;
                    }
                }
                w.witnessed_ends();
                w.commands.retain(|_, reply| !reply.is_closed());
            }
        }
        let settled = started.elapsed() >= SETTLE;
        let registry = w.registry(settled);
        if w.sent.as_ref().is_none_or(|s| !same(s, &registry)) || settled != was_settled {
            w.version += 1;
            let mut r = registry;
            r.version = w.version;
            for s in w.sessions.values() {
                let _ = s.tx.send(ToBridge::Registry(r.clone()));
            }
            w.sent = Some(r);
            was_settled = settled;
        }
    }
}

/// Two registries say the same, apart from their versions and from how many players are where, which
/// Velocity knows before the core does.
fn same(a: &Registry, b: &Registry) -> bool {
    let plain = |r: &Registry| {
        let mut r = r.clone();
        r.version = 0;
        r.modules.iter_mut().for_each(|m| m.players = 0);
        r.instances.iter_mut().for_each(|i| i.players = 0);
        r
    };
    plain(a) == plain(b)
}

impl World {
    /// Sends a bridge something it answers with a result.
    fn ask(&mut self, instance: Option<Uuid>, reply: Reply, msg: impl FnOnce(u64) -> ToBridge) {
        let Some(session) = instance.and_then(|i| self.sessions.get(&i)) else {
            let _ = reply.send(Err("Velocity's bridge is not connected to the core".into()));
            return;
        };
        self.next += 1;
        if session.tx.send(msg(self.next)).is_ok() {
            self.commands.insert(self.next, reply);
        }
    }

    /// Something has seen the instance end.
    fn ended(&mut self, id: Uuid) {
        self.entries.remove(&id);
        if self.proxy == Some(id) {
            self.proxy = None;
            self.online.clear();
        }
    }

    fn agent(&mut self, node: Uuid, address: &str, instances: Vec<Reported>, now: Instant) {
        let mut listed = HashSet::new();
        for r in instances {
            listed.insert(r.id);
            let alive = matches!(
                r.state,
                AgentState::Starting | AgentState::Running | AgentState::Stopping
            );
            let Some(port) = r.port.filter(|_| alive) else {
                // The agent saw it end, or it never ran: an observed end.
                self.ended(r.id);
                continue;
            };
            let state = match r.state {
                AgentState::Stopping => LiveState::Ending,
                _ if r.ready => LiveState::Ready,
                _ => LiveState::Starting,
            };
            let e = self.entries.entry(r.id).or_insert_with(|| Entry {
                module: r.module.clone(),
                address: String::new(),
                slots: r.slots,
                bridge: r.bridge,
                node: Some(node),
                state,
                accepting: true,
                players: 0,
                heard: now,
                bridge_state: None,
            });
            e.address = format!("{address}:{port}");
            e.node = Some(node);
            e.slots = r.slots;
            e.bridge = r.bridge;
            e.module = r.module;
            e.heard = now;
            e.state = match e.bridge_state {
                Some((s, at)) if now - at < QUIET && state != LiveState::Ending => s,
                _ => state,
            };
        }
        // The agent knows its node: what it no longer lists does not run there.
        let gone: Vec<Uuid> = self
            .entries
            .iter()
            .filter(|(id, e)| e.node == Some(node) && !listed.contains(id))
            .map(|(id, _)| *id)
            .collect();
        gone.into_iter().for_each(|id| self.ended(id));
    }

    fn bridge(&mut self, instance: Uuid, msg: FromBridge, now: Instant) {
        match msg {
            FromBridge::Hello { module, protocol, .. } => {
                tracing::info!("bridge of {instance} ({module}) said hello, link version {protocol}");
                if let Some(s) = self.sessions.get_mut(&instance) {
                    s.protocol = Some(protocol);
                }
                // A bridge names the problems it still has right after its hello. What an earlier run of it
                // reported is forgotten: a Velocity that started again does not know those to take them back.
                self.problems.retain(|_, p| p.by != instance);
            }
            FromBridge::State {
                state,
                accepting,
                players,
            } => {
                if let Some(e) = self.entries.get_mut(&instance) {
                    let s = match state {
                        ServerState::Starting => LiveState::Starting,
                        ServerState::Ready => LiveState::Ready,
                        ServerState::Ending => LiveState::Ending,
                    };
                    e.state = s;
                    e.bridge_state = Some((s, now));
                    e.accepting = accepting;
                    e.players = players;
                    e.heard = now;
                }
            }
            FromBridge::Online { players } => {
                self.proxy = Some(instance);
                self.online = players;
            }
            FromBridge::Problem { server, kind, detail } => {
                let since = self
                    .problems
                    .get(&(server, kind))
                    .map(|p| p.since)
                    .unwrap_or_else(SystemTime::now);
                self.problems.insert(
                    (server, kind),
                    Problem {
                        server,
                        kind,
                        detail,
                        since,
                        by: instance,
                    },
                );
                self.witnessed_ends();
            }
            FromBridge::Recovered { server, kind } => {
                self.problems.remove(&(server, kind));
            }
            FromBridge::Result { id, ok, detail } => {
                if let Some(reply) = self.commands.remove(&id) {
                    let _ = reply.send(if ok {
                        Ok(detail)
                    } else {
                        Err(if detail.is_empty() {
                            "the command failed".into()
                        } else {
                            detail
                        })
                    });
                }
            }
            FromBridge::Goodbye => {
                // The server shuts down: an observed end for a game server. Velocity is not in
                // the list of servers, so nothing changes for it. What it reported goes with it.
                self.ended(instance);
                self.sessions.remove(&instance);
                self.problems.retain(|_, p| p.by != instance);
            }
            FromBridge::Unknown => {}
        }
    }

    /// How many players Velocity has on each instance, counted once for the whole list, since every message
    /// works the list out afresh.
    fn counts(&self) -> HashMap<Uuid, u32> {
        let mut out = HashMap::new();
        for id in self.online.iter().filter_map(|p| p.instance) {
            *out.entry(id).or_insert(0) += 1;
        }
        out
    }

    /// Velocity is the witness for a node that went quiet: a server it cannot reach, whose agent has
    /// said nothing for a while, has ended, as when its node died or was removed. A server whose agent
    /// still reports it running stays, and the problem stays a notice.
    fn witnessed_ends(&mut self) {
        let gone: Vec<Uuid> = self
            .entries
            .iter()
            .filter(|(id, e)| {
                e.state == LiveState::Unknown && self.problems.contains_key(&(**id, ProblemKind::Unreachable))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            tracing::info!("{id} is gone: its node is silent and Velocity cannot reach it");
            self.ended(id);
        }
    }

    fn registry(&self, settled: bool) -> Registry {
        let counts = self.counts();
        let instances: Vec<LiveInstance> = self
            .entries
            .iter()
            .filter(|(_, e)| !self.hidden.contains(&e.module))
            .map(|(id, e)| self.live(*id, e, &counts))
            .collect();
        let mut modules: Vec<ModuleEntry> = self
            .modules
            .iter()
            .filter(|m| !self.hidden.contains(&m.name))
            .cloned()
            .collect();
        for m in &mut modules {
            m.players = instances.iter().filter(|i| i.module == m.name).map(|i| i.players).sum();
        }
        Registry {
            version: 0,
            settled,
            lobby: self.lobby.clone(),
            modules,
            instances,
        }
    }

    fn closing(&self, module: &str) -> bool {
        self.modules
            .iter()
            .find(|m| m.name == module)
            .is_some_and(|m| m.closing)
    }

    fn snapshot(&self, settled: bool) -> Snapshot {
        let counts = self.counts();
        Snapshot {
            instances: self
                .entries
                .iter()
                .map(|(id, e)| (self.live(*id, e, &counts), e.node))
                .collect(),
            problems: self.problems.values().cloned().collect(),
            bridges: self.sessions.keys().copied().collect(),
            old_bridges: self
                .sessions
                .iter()
                .filter(|(_, s)| s.protocol.is_some_and(|p| p != bridge::PROTOCOL))
                .map(|(id, _)| *id)
                .collect(),
            online: self.online.clone(),
            settled,
        }
    }

    /// Its players are Velocity's word, or its own count for a server Velocity does not send players to, as
    /// Velocity itself.
    fn live(&self, id: Uuid, e: &Entry, counts: &HashMap<Uuid, u32>) -> LiveInstance {
        LiveInstance {
            id,
            module: e.module.clone(),
            address: e.address.clone(),
            slots: e.slots,
            bridge: e.bridge,
            state: e.state,
            accepting: e.accepting,
            closing: self.closing(&e.module),
            players: counts.get(&id).copied().unwrap_or(e.players),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reported(id: u128, state: AgentState, ready: bool) -> Reported {
        Reported {
            id: Uuid::from_u128(id),
            module: "smp".into(),
            slots: 50,
            bridge: false,
            port: Some(30000),
            state,
            ready,
        }
    }

    #[test]
    fn agents_build_the_list_and_silence_is_not_a_stop() {
        let mut w = World::default();
        let node = Uuid::from_u128(9);
        let t0 = Instant::now();
        w.agent(node, "10.0.0.2", vec![reported(1, AgentState::Starting, false)], t0);
        assert_eq!(w.registry(true).instances[0].state, LiveState::Starting);
        w.agent(node, "10.0.0.2", vec![reported(1, AgentState::Running, true)], t0);
        let r = w.registry(true);
        assert_eq!(
            (r.instances[0].state, r.instances[0].address.as_str()),
            (LiveState::Ready, "10.0.0.2:30000")
        );
        // Nothing heard: the entry stays, as unknown after the tick.
        let later = t0 + QUIET + Duration::from_secs(1);
        for e in w.entries.values_mut() {
            if later - e.heard > QUIET {
                e.state = LiveState::Unknown;
            }
        }
        assert_eq!(w.registry(true).instances[0].state, LiveState::Unknown);
        // An observed end removes it: the agent reports it stopped, or no longer lists it.
        w.agent(node, "10.0.0.2", vec![reported(1, AgentState::Stopped, false)], later);
        assert!(w.registry(true).instances.is_empty());
        w.agent(node, "10.0.0.2", vec![reported(2, AgentState::Running, true)], later);
        w.agent(node, "10.0.0.2", vec![], later);
        assert!(w.registry(true).instances.is_empty());
    }

    #[test]
    fn velocity_witnesses_the_end_of_a_silent_node() {
        let mut w = World::default();
        let node = Uuid::from_u128(9);
        let t0 = Instant::now();
        w.agent(node, "10.0.0.2", vec![reported(1, AgentState::Running, true)], t0);
        let problem = FromBridge::Problem {
            server: Uuid::from_u128(1),
            kind: ProblemKind::Unreachable,
            detail: "refused".into(),
        };
        // While its agent reports it running, Velocity's report is only a notice.
        w.bridge(Uuid::from_u128(5), problem.clone(), t0);
        w.witnessed_ends();
        assert_eq!(w.registry(true).instances.len(), 1);
        // Once its node has gone quiet, the report ends it.
        w.entries.values_mut().for_each(|e| e.state = LiveState::Unknown);
        w.witnessed_ends();
        assert!(w.registry(true).instances.is_empty());
    }

    #[test]
    fn a_velocity_that_starts_again_brings_its_own_problems() {
        let mut w = World::default();
        let velocity = Uuid::from_u128(5);
        let problem = FromBridge::Problem {
            server: Uuid::from_u128(1),
            kind: ProblemKind::Unreachable,
            detail: "refused".into(),
        };
        w.bridge(velocity, problem, Instant::now());
        assert_eq!(w.snapshot(true).problems.len(), 1);
        // The new Velocity never had this problem, so it would never report that it is over.
        let hello = FromBridge::Hello {
            protocol: 1,
            instance: velocity,
            version: "0".into(),
            module: "velocity".into(),
            slots: 1,
        };
        w.bridge(velocity, hello, Instant::now());
        assert!(w.snapshot(true).problems.is_empty());
    }

    #[test]
    fn velocity_is_not_a_server_and_players_come_from_velocity() {
        let mut w = World::default();
        let node = Uuid::from_u128(9);
        let mut v = reported(5, AgentState::Running, true);
        v.module = "velocity".into();
        w.agent(
            node,
            "127.0.0.1",
            vec![reported(1, AgentState::Running, true), v],
            Instant::now(),
        );
        w.hidden.insert("velocity".into());
        w.modules = vec![ModuleEntry {
            name: "smp".into(),
            label: Some("SMP".into()),
            icon: None,
            order: 1,
            closing: false,
            players: 0,
        }];
        let before = w.registry(true);
        let steve = |instance: Option<u128>| OnlinePlayer {
            id: Uuid::from_u128(77),
            name: "Steve".into(),
            instance: instance.map(Uuid::from_u128),
        };
        w.bridge(
            Uuid::from_u128(5),
            FromBridge::Online {
                players: vec![steve(Some(1))],
            },
            Instant::now(),
        );
        let r = w.registry(true);
        assert_eq!(r.instances.len(), 1);
        assert_eq!((r.instances[0].players, r.modules[0].players), (1, 1));
        assert!(
            same(&before, &r),
            "a player who joins is no reason to send Velocity the list again"
        );
        // Once Velocity is seen to end, nobody is online.
        w.agent(
            node,
            "127.0.0.1",
            vec![reported(1, AgentState::Running, true)],
            Instant::now(),
        );
        assert!(w.snapshot(true).online.is_empty() && w.proxy.is_none());
    }

    #[test]
    fn actions_on_players_go_to_velocitys_bridge() {
        let mut w = World::default();
        let ask = |w: &mut World| {
            let (reply, rx) = oneshot::channel();
            w.ask(w.proxy, reply, |id| ToBridge::Act {
                id,
                action: Action::Kick,
                players: vec![],
                to: None,
                text: "bye".into(),
            });
            rx
        };
        assert!(ask(&mut w).try_recv().unwrap().unwrap_err().contains("not connected"));
        let velocity = Uuid::from_u128(5);
        let (tx, mut out) = mpsc::unbounded_channel();
        w.sessions.insert(
            velocity,
            Session {
                id: 1,
                tx,
                protocol: None,
            },
        );
        w.bridge(
            velocity,
            FromBridge::Hello {
                protocol: 1,
                instance: velocity,
                version: "0".into(),
                module: "velocity".into(),
                slots: 1,
            },
            Instant::now(),
        );
        assert_eq!(w.snapshot(true).old_bridges, vec![velocity]);
        w.bridge(velocity, FromBridge::Online { players: vec![] }, Instant::now());
        let mut rx = ask(&mut w);
        let Some(ToBridge::Act { id, .. }) = out.blocking_recv() else {
            panic!("no action reached the bridge")
        };
        w.bridge(
            velocity,
            FromBridge::Result {
                id,
                ok: false,
                detail: "Steve left".into(),
            },
            Instant::now(),
        );
        assert_eq!(rx.try_recv().unwrap(), Err("Steve left".into()));
    }
}
