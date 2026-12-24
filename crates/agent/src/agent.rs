//! The agent's loop. Every two seconds it reads what systemd runs, calls the core with its
//! report and receives the complete list when it has changed, and then makes the node match the
//! list. It keeps no connection open and is free of asynchronous code.
//!
//! While the core cannot be reached nothing is deleted. After the agent starts it waits a short
//! time for the core, and if the core does not answer, it starts the persistent servers from the
//! list it saved last, Velocity included, and never a disposable instance.

use crate::decide::{Action, Have, Want, crash_delay, decide, retry_wait};
use crate::helper::{self, Job, Prepare};
use crate::link::{Config, Link, Outcome};
use crate::listen::{self, Placement};
use crate::metrics::{self, Cpu};
use crate::paths::Paths;
use crate::profile;
use crate::state::{Saved, State, free_port, write_private};
use crate::store::Store;
use crate::systemd;
use crate::{msmp, render};
use anyhow::{Context, Result, bail};
use messages::agent::{
    ACTIONS, Answer, Exit, ExitKind, Facts, InstanceReport, InstanceSpec, List, NodeSettings, PROTOCOL, Platform,
    Request, RequestKind, State as St, StoreFile, Sync,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Child;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const TICK: Duration = Duration::from_secs(2);
/// How long the agent waits for the core after it starts before it uses the saved list.
const STARTUP_WAIT: Duration = Duration::from_secs(15);
/// An agent starts at most two instances at the same time, because booting is the most CPU
/// hungry moment in an instance's life.
const MAX_STARTING: usize = 2;
/// A run this long forgets the crashes before it.
const STABLE_RUN: Duration = Duration::from_secs(600);
/// How long removed folders stay in the trash.
const TRASH_DISPOSABLE: u64 = 24 * 3600;
const TRASH_PERSISTENT: u64 = 7 * 24 * 3600;

/// One instance as the agent tracks it.
#[derive(Default)]
struct Inst {
    /// What the list wants. None for a unit adopted after a restart that no list names.
    spec: Option<InstanceSpec>,
    listed: bool,
    running: bool,
    stopping: bool,
    /// Waiting for files or for the helper.
    preparing: bool,
    helper: Option<Child>,
    restart: u64,
    failed: bool,
    failures: u32,
    retry_at: Option<Instant>,
    tried: u64,
    error: Option<String>,
    last_exit: Option<Exit>,
    ready: bool,
    run_started: Option<Instant>,
    since: Option<i64>,
    main_start: String,
    main_pid: u32,
    /// systemd's SubState: `auto-restart` while it waits to restart a crashed server.
    sub_state: String,
    noted_crash: Option<String>,
    /// A disposable instance whose process ended; it never starts again.
    ended: bool,
    /// Its folder should go at the next cleanup (a disposable that ended cleanly).
    drop_folder: bool,
    cpu_sample: Option<(u64, Instant)>,
    cpu: Option<f32>,
    memory_mb: Option<u64>,
    /// The share of the processor systemd was last told to give it. None after the agent restarted.
    share: Option<systemd::Cpu>,
}

pub struct Agent {
    paths: Paths,
    config: Config,
    link: Link,
    store: Store,
    list: Option<List>,
    /// The list came from a file given on the command line: never call the core.
    fixed: bool,
    /// The core has answered since the agent started.
    reached: bool,
    /// The last call got through.
    contact: bool,
    fails: u32,
    next_try: Option<Instant>,
    refused: bool,
    unsupported: bool,
    tried_core: Option<String>,
    insts: BTreeMap<Uuid, Inst>,
    deletes: Vec<Uuid>,
    state: State,
    /// The state as it was last written to the disk.
    saved: Vec<u8>,
    answers: Vec<Answer>,
    cpu: Cpu,
    mc: (u32, u32),
    started: Instant,
}

impl Agent {
    pub fn new(paths: Paths, config: Config, fixed_list: Option<List>) -> Result<Agent> {
        prepare_folders(&paths)?;
        let store = Store::open(&paths)?;
        let mc = helper::user_ids(systemd::INSTANCE_USER)?;
        let fixed = fixed_list.is_some();
        let list = fixed_list.or_else(|| {
            std::fs::read(paths.list())
                .ok()
                .and_then(|d| serde_json::from_slice(&d).ok())
        });
        let mut agent = Agent {
            state: State::load(&paths.state()),
            paths,
            config,
            link: Link::new(),
            store,
            list: None,
            fixed,
            reached: fixed,
            contact: false,
            fails: 0,
            next_try: None,
            refused: false,
            unsupported: false,
            tried_core: None,
            insts: BTreeMap::new(),
            deletes: Vec::new(),
            saved: Vec::new(),
            answers: Vec::new(),
            cpu: Cpu::default(),
            mc,
            started: Instant::now(),
        };
        // Units that run from before the agent started are adopted, never started twice.
        for id in systemd::list_instance_units().unwrap_or_default() {
            agent.insts.entry(id).or_default();
        }
        if let Some(list) = list {
            agent.adopt(list, false);
        }
        Ok(agent)
    }

    pub fn run(mut self) -> ! {
        eprintln!(
            "{} agent {} starting, core {}",
            messages::NAME,
            messages::BUILD,
            self.config.core
        );
        let mut next = Instant::now();
        loop {
            self.observe();
            if !self.fixed {
                self.sync();
            }
            let waiting_for_core = !self.reached && self.started.elapsed() < STARTUP_WAIT;
            if !waiting_for_core {
                self.act();
                self.share_cpu();
            }
            if self.contact && !self.fixed {
                self.clean();
            }
            if let Err(e) = self.state.save(&self.paths.state(), &mut self.saved) {
                eprintln!("cannot save the agent's state: {e:#}");
            }
            next += TICK;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else {
                next = now;
            }
        }
    }

    /// Whether the list is the saved one because the core has not answered yet.
    fn offline(&self) -> bool {
        !self.reached
    }

    fn adopt(&mut self, mut list: List, save: bool) {
        if let Some(last) = &self.list {
            keep_held(&mut list, last);
        }
        if save && let Err(e) = write_private(&self.paths.list(), &serde_json::to_vec(&list).unwrap_or_default()) {
            eprintln!("cannot save the list: {e:#}");
        }
        let listed: HashSet<Uuid> = list
            .instances
            .iter()
            .map(|s| s.id)
            .chain(list.hold.iter().copied())
            .collect();
        for (id, inst) in self.insts.iter_mut() {
            inst.listed = listed.contains(id);
        }
        for spec in &list.instances {
            let inst = self.insts.entry(spec.id).or_default();
            inst.listed = true;
            inst.spec = Some(spec.clone());
            // Started by an agent that did not keep this: it runs with the list that agent left behind.
            if let Some(saved) = self.state.instances.get_mut(&spec.id).filter(|s| s.launched.is_none()) {
                saved.launched = Some(identity(spec, &list.node));
                saved.slots = Some(spec.slots);
            }
            if let Some(saved) = self.state.instances.get_mut(&spec.id).filter(|s| s.uses.is_empty()) {
                saved.uses = spec_files(spec);
            }
        }
        self.deletes = list.delete.clone();
        for id in &self.deletes {
            self.insts.entry(*id).or_default();
        }
        if list.node.core != self.config.core
            && !list.node.core.is_empty()
            && self.tried_core.as_deref() != Some(&list.node.core)
        {
            self.tried_core = None;
        }
        self.list = Some(list);
    }

    // ---------------------------------------------------------------- what systemd runs

    fn observe(&mut self) {
        let names: Vec<String> = self.insts.keys().map(|id| systemd::unit_name(*id)).collect();
        let props = match systemd::show(&names, systemd::WATCH) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("cannot ask systemd about the instances: {e:#}");
                return;
            }
        };
        let now = Instant::now();
        let unix = unix_now();
        let ids: Vec<Uuid> = self.insts.keys().copied().collect();
        for id in ids {
            let empty = Default::default();
            let st = props.get(&systemd::unit_name(id)).unwrap_or(&empty);
            let get = |k: &str| st.get(k).map(String::as_str).unwrap_or("");
            let alive =
                get("LoadState") != "not-found" && !get("LoadState").is_empty() && !systemd::ended(get("ActiveState"));
            let persistent = self.persistent(id);
            let inst = self.insts.get_mut(&id).unwrap();
            if alive {
                if !inst.running {
                    inst.running = true;
                    inst.preparing = false;
                    if inst.run_started.is_none() {
                        // Adopted: it runs from before the agent started.
                        inst.restart = systemd::restart_from_description(get("Description")).unwrap_or(inst.restart);
                        inst.run_started = Some(now);
                    }
                }
                inst.main_pid = get("MainPID").parse().unwrap_or(0);
                inst.sub_state = get("SubState").to_string();
                let main_start = get("ExecMainStartTimestamp").to_string();
                if !main_start.is_empty() && main_start != inst.main_start {
                    // A new run: the first, or systemd restarted it after a crash.
                    if !inst.main_start.is_empty() {
                        inst.ready = false;
                        inst.run_started = Some(now);
                    }
                    inst.since = main_start.trim_start_matches('@').parse().ok();
                    inst.main_start = main_start;
                }
                if get("SubState") == "auto-restart" {
                    // It crashed and systemd restarts it after RestartSec; this is the moment
                    // its result can still be read.
                    let n = get("NRestarts").to_string();
                    if inst.noted_crash.as_deref() != Some(&n) {
                        inst.noted_crash = Some(n);
                        inst.last_exit = Some(systemd::exit_of(st, unix));
                        inst.ready = false;
                        // The start timeout counts from now, for the run systemd is about to start.
                        inst.run_started = Some(now);
                        eprintln!(
                            "instance {id} crashed ({}); systemd restarts it",
                            inst.last_exit.as_ref().unwrap().detail
                        );
                    }
                }
                self.usage_of(id, now);
            } else if inst.running {
                inst.running = false;
                inst.ready = false;
                inst.main_start.clear();
                inst.main_pid = 0;
                let exit = if get("LoadState") == "not-found" || get("LoadState").is_empty() {
                    Exit {
                        at: unix,
                        kind: ExitKind::Clean,
                        detail: "exit status 0".into(),
                    }
                } else {
                    systemd::exit_of(st, unix)
                };
                if get("ActiveState") == "failed" {
                    systemd::reset_failed(id);
                }
                let by_us = std::mem::take(&mut inst.stopping);
                let ran_for = inst.run_started.take().map(|t| now - t).unwrap_or_default();
                if !by_us || exit.kind != ExitKind::Clean {
                    inst.last_exit = Some(exit.clone());
                }
                eprintln!(
                    "instance {id} ended: {}{}",
                    exit.detail,
                    if by_us { ", as asked" } else { "" }
                );
                if persistent {
                    if !by_us {
                        if ran_for >= STABLE_RUN {
                            inst.failures = 0;
                        }
                        inst.failures += 1;
                        inst.failed = true;
                        inst.retry_at = Some(now + crash_delay(inst.failures));
                    }
                } else {
                    inst.ended = true;
                    if exit.kind == ExitKind::Clean {
                        inst.drop_folder = true;
                    } else {
                        // Crash reports are needed exactly now: the folder goes to the trash.
                        let _ = self.to_trash(id, false);
                    }
                }
            }
        }
        self.check_ready(now);
    }

    /// A changed core limit or priority reaches a running server at once, without a restart.
    fn share_cpu(&mut self) {
        for (id, inst) in self.insts.iter_mut().filter(|(_, i)| i.running && !i.stopping) {
            let Some(want) = inst.spec.as_ref().map(share) else {
                continue;
            };
            if inst.share == Some(want) {
                continue;
            }
            // Once is enough, also when it fails: the next start brings it.
            inst.share = Some(want);
            if let Err(e) = systemd::set_cpu(*id, want) {
                eprintln!("cannot change the share of the processor of {id}: {e:#}");
            }
        }
    }

    fn usage_of(&mut self, id: Uuid, now: Instant) {
        let inst = self.insts.get_mut(&id).unwrap();
        if inst.main_pid == 0 {
            return;
        }
        if let Some((ticks, rss)) = metrics::process(inst.main_pid) {
            if let Some((t0, at)) = inst.cpu_sample {
                let secs = (now - at).as_secs_f32();
                if secs > 0.0 && ticks >= t0 {
                    inst.cpu = Some((((ticks - t0) as f32 / metrics::TICKS as f32) / secs * 1000.0).round() / 10.0);
                }
            }
            inst.cpu_sample = Some((ticks, now));
            inst.memory_mb = Some(rss);
        }
    }

    /// Readiness, and the check that a server listens exactly where it was told to.
    fn check_ready(&mut self, now: Instant) {
        let node = self.list.as_ref().map(|l| l.node.clone());
        // A unit waiting for systemd to restart its crashed server has no server to check.
        let ids: Vec<Uuid> = self
            .insts
            .iter()
            .filter(|(_, i)| {
                i.running
                    && !i.ready
                    && !i.stopping
                    && i.spec.is_some()
                    && i.main_pid != 0
                    && i.sub_state != "auto-restart"
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let (Some(node), Some(saved)) = (node.as_ref(), self.state.instances.get(&id).cloned()) else {
                continue;
            };
            let inst = self.insts.get_mut(&id).unwrap();
            let spec = inst.spec.clone().unwrap();
            let address = profile::bind_address(&spec, node);
            let mut ignore: Vec<u16> = saved.extra.values().copied().collect();
            if let Some((p, _)) = &saved.management {
                ignore.push(*p);
            }
            let placement = listen::judge(&listen::listening(inst.main_pid), &address, saved.port, &ignore);
            let started = placement == Placement::Right && listen::answers_status(&address, saved.port);
            let elapsed = inst.run_started.map(|t| now - t).unwrap_or_default();
            match placement {
                Placement::Wrong(why) => self.stop_failed(id, format!("stopped: {why}")),
                Placement::NotYet | Placement::Right
                    if !started && elapsed > Duration::from_secs(u64::from(spec.start_timeout.max(30))) =>
                {
                    self.stop_failed(id, format!("stopped: not ready within {} seconds", spec.start_timeout))
                }
                _ if started => {
                    inst.ready = true;
                    eprintln!("instance {id} ({}) is ready", spec.module);
                }
                _ => {}
            }
        }
    }

    /// Stops a server that misbehaves, and counts it as a failed start.
    fn stop_failed(&mut self, id: Uuid, why: String) {
        eprintln!("instance {id}: {why}");
        let inst = self.insts.get_mut(&id).unwrap();
        inst.error = Some(why);
        inst.failed = true;
        inst.failures += 1;
        inst.retry_at = Some(Instant::now() + crash_delay(inst.failures));
        inst.stopping = true;
        if let Err(e) = systemd::stop(id) {
            eprintln!("cannot stop {id}: {e:#}");
        }
    }

    // ---------------------------------------------------------------- the call to the core

    fn sync(&mut self) {
        if self.next_try.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let report = self.report();
        // A new core address from the panel is tried before it replaces the one in the config.
        let mut config = self.config.clone();
        let switching = self
            .list
            .as_ref()
            .map(|l| l.node.core.clone())
            .filter(|c| !c.is_empty() && *c != self.config.core && self.tried_core.as_deref() != Some(c));
        if let Some(core) = &switching {
            config.core = core.clone();
        }
        match self.link.sync(&config, &report) {
            Ok(Outcome::Answer(answer)) => {
                if let Some(core) = switching {
                    eprintln!("the core answers at {core}, which the panel set for this node; using it from now on");
                    self.config.core = core;
                    if let Err(e) = self.config.save(&self.paths.config()) {
                        eprintln!("cannot save the new core address: {e:#}");
                    }
                }
                if self.fails > 0 || !self.reached {
                    eprintln!("the core answers");
                }
                self.answers.clear();
                self.fails = 0;
                self.contact = true;
                self.reached = true;
                self.refused = false;
                self.unsupported = false;
                self.next_try = None;
                if let Some(list) = answer.list {
                    self.adopt(list, true);
                }
                for r in answer.requests {
                    let a = self.answer(r);
                    self.answers.push(a);
                }
            }
            Ok(Outcome::Refused) => {
                self.contact = false;
                self.next_try = Some(Instant::now() + retry_wait(self.fails.max(1)));
                if !self.refused {
                    // The node was removed in the panel: its servers stop and keep their folders.
                    eprintln!(
                        "the core refuses this node's token, as after the node was removed; stopping every server, whose folders stay"
                    );
                    self.refused = true;
                    self.reached = true;
                    if let Some(old) = self.list.clone() {
                        self.adopt(
                            List {
                                version: 0,
                                node: old.node,
                                files: vec![],
                                instances: vec![],
                                hold: vec![],
                                delete: vec![],
                            },
                            true,
                        );
                    }
                }
            }
            Ok(Outcome::Unsupported(why)) => {
                self.contact = false;
                self.fails += 1;
                self.next_try = Some(Instant::now() + retry_wait(self.fails));
                if !self.unsupported {
                    eprintln!("the core does not support this agent ({why}); the servers carry on as they are");
                    self.unsupported = true;
                }
            }
            Err(e) => {
                if switching.is_some() {
                    eprintln!(
                        "the core does not answer at the new address {}: {e:#}; keeping {}",
                        config.core, self.config.core
                    );
                    self.tried_core = Some(config.core);
                    return;
                }
                self.contact = false;
                self.fails += 1;
                self.next_try = Some(Instant::now() + retry_wait(self.fails));
                if self.fails == 1 {
                    eprintln!("cannot reach the core: {e:#}; the servers carry on, and the agent keeps trying");
                }
            }
        }
    }

    fn report(&mut self) -> Sync {
        // A server that was removed in the panel is of no interest once it has stopped.
        let instances = self
            .insts
            .iter()
            .filter(|(id, i)| i.running || i.spec.is_some() && !self.deletes.contains(id))
            .map(|(id, i)| self.report_of(*id, i))
            .collect();
        let facts: Facts = metrics::facts();
        Sync {
            protocol: PROTOCOL,
            version: messages::BUILD.to_string(),
            list: self.list.as_ref().map(|l| l.version).unwrap_or(0),
            core: self.config.core.clone(),
            facts,
            usage: self.cpu.usage(&self.paths.root),
            instances,
            answers: self.answers.clone(),
        }
    }

    fn report_of(&self, id: Uuid, i: &Inst) -> InstanceReport {
        let state = if i.preparing {
            St::Preparing
        } else if i.running && i.stopping {
            St::Stopping
        } else if i.running && i.ready {
            St::Running
        } else if i.running {
            St::Starting
        } else if i.ended {
            St::Ended
        } else if i.failed && i.listed {
            St::Failed
        } else {
            St::Stopped
        };
        let saved = self.state.instances.get(&id);
        // An agent from before this was kept knows nothing to compare with.
        let started_with = saved.filter(|_| i.running).and_then(|s| s.launched.as_ref());
        let now = i
            .spec
            .as_ref()
            .zip(self.list.as_ref())
            .map(|(spec, list)| identity(spec, &list.node));
        InstanceReport {
            id,
            state,
            port: saved.map(|s| s.port),
            restart: i.restart,
            ready: i.ready,
            stale: started_with.zip(now.as_ref()).is_some_and(|(then, now)| then != now),
            slots: saved.filter(|_| i.running).and_then(|s| s.slots),
            since: i.since.filter(|_| i.running),
            last_exit: i.last_exit.clone(),
            error: i
                .error
                .clone()
                .or_else(|| i.spec.as_ref().and_then(|s| self.fetch_error(s))),
            cpu: i.cpu.filter(|_| i.running),
            memory_mb: i.memory_mb.filter(|_| i.running),
        }
    }

    fn answer(&mut self, r: Request) -> Answer {
        let result = match &r.kind {
            RequestKind::Log { lines } => log_tail(r.instance, (*lines).clamp(1, 2000)),
            RequestKind::Action { method, params } => self.action(r.instance, method, params.clone()),
        };
        match result {
            Ok(v) => Answer {
                id: r.id,
                ok: true,
                result: v,
            },
            Err(e) => Answer {
                id: r.id,
                ok: false,
                result: Value::String(format!("{e:#}")),
            },
        }
    }

    fn action(&self, id: Uuid, method: &str, params: Value) -> Result<Value> {
        if !ACTIONS.contains(&method) {
            bail!("{method} is not one of the standard actions");
        }
        let Some((port, secret)) = self.state.instances.get(&id).and_then(|s| s.management.clone()) else {
            bail!("this server has no management interface: Velocity takes commands through its bridge");
        };
        if !self.insts.get(&id).is_some_and(|i| i.running) {
            bail!("the server does not run");
        }
        msmp::call(port, &secret, method, params, Duration::from_secs(5))
    }

    // ---------------------------------------------------------------- making the node match

    fn persistent(&self, id: Uuid) -> bool {
        self.insts
            .get(&id)
            .and_then(|i| i.spec.as_ref())
            .map(|s| s.persistent)
            .or_else(|| self.state.instances.get(&id).map(|s| s.persistent))
            .unwrap_or(true)
    }

    fn act(&mut self) {
        let now = Instant::now();
        let offline = self.offline();
        // What the list names is fetched at once, and a running server is not stopped for it before it is here.
        let mut incomplete = HashSet::new();
        for (spec, list) in self.list.iter().flat_map(|l| l.instances.iter().map(move |s| (s, l))) {
            let missing = self.missing(spec, list).unwrap_or_default();
            if !missing.is_empty() {
                incomplete.insert(spec.id);
                if !offline {
                    self.store.want(&missing, &self.config);
                }
            }
        }
        // The list's order first, as the core orders it: Velocity, then the lobby, then the rest
        // by name.
        let mut order: Vec<Uuid> = self
            .list
            .as_ref()
            .map(|l| l.instances.iter().map(|s| s.id).collect())
            .unwrap_or_default();
        order.extend(
            self.insts
                .keys()
                .filter(|id| !order.contains(id))
                .copied()
                .collect::<Vec<_>>(),
        );
        let mut starting = self
            .insts
            .values()
            .filter(|i| i.preparing || (i.running && !i.ready && !i.stopping))
            .count();
        for id in order {
            let Some(inst) = self.insts.get(&id) else { continue };
            if inst.preparing {
                self.advance(id);
                continue;
            }
            let persistent = self.persistent(id);
            let inst = self.insts.get(&id).unwrap();
            let want = Want {
                listed: inst.listed,
                delete: self.deletes.contains(&id),
                persistent,
                restart: inst.spec.as_ref().map(|s| s.restart).unwrap_or(0),
                spec: inst.spec.as_ref().map(fingerprint).unwrap_or(0),
                complete: !incomplete.contains(&id),
                offline,
            };
            let have = Have {
                running: inst.running,
                stopping: inst.stopping,
                busy: inst.preparing,
                restart: inst.restart,
                failed: inst.failed,
                retry_at: inst.retry_at,
                tried: inst.tried,
                started_once: !persistent && (inst.ended || self.state.instances.get(&id).is_some_and(|s| s.started)),
                removed: !self.paths.instance_dir(id, true).exists(),
            };
            match decide(&want, &have, now) {
                Action::Start if starting < MAX_STARTING && inst.spec.is_some() => {
                    starting += 1;
                    let inst = self.insts.get_mut(&id).unwrap();
                    inst.preparing = true;
                    inst.error = None;
                    inst.tried = want.spec;
                    self.advance(id);
                }
                Action::Stop => {
                    eprintln!("stopping instance {id}");
                    if let Err(e) = systemd::stop(id) {
                        eprintln!("cannot stop {id}: {e:#}");
                    }
                    self.insts.get_mut(&id).unwrap().stopping = true;
                }
                Action::Remove => {
                    eprintln!("instance {id} was removed in the panel; its folder goes to the trash for a week");
                    if let Err(e) = self.to_trash(id, true) {
                        eprintln!("cannot move {id} to the trash: {e:#}");
                    }
                    self.state.instances.remove(&id);
                    let _ = std::fs::remove_file(self.paths.env_file(id));
                }
                _ => {}
            }
        }
    }

    /// Moves a preparing instance one step on: files from the core, then the helper, then the
    /// start.
    fn advance(&mut self, id: Uuid) {
        let Some(spec) = self.insts.get(&id).and_then(|i| i.spec.clone()) else {
            return;
        };
        let Some(list) = self.list.clone() else { return };
        match self.missing(&spec, &list) {
            Err(e) => return self.fail(id, format!("{e:#}")),
            Ok(missing) if missing.is_empty() => {}
            Ok(_) => {
                if let Some(err) = self.fetch_error(&spec) {
                    self.fail(id, err);
                }
                return;
            }
        }
        let inst = self.insts.get_mut(&id).unwrap();
        match inst.helper.as_mut() {
            None => match self.setup(&spec, &list.node) {
                Ok(child) => self.insts.get_mut(&id).unwrap().helper = Some(child),
                Err(e) => self.fail(id, format!("{e:#}")),
            },
            Some(child) => match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    let mut child = inst.helper.take().unwrap();
                    if status.success() {
                        if let Err(e) = self.launch(&spec) {
                            self.fail(id, format!("{e:#}"));
                        }
                    } else {
                        let err = helper::error_of(&mut child);
                        self.fail(id, err);
                    }
                }
                Err(e) => {
                    inst.helper = None;
                    self.fail(id, format!("the helper: {e}"));
                }
            },
        }
    }

    /// The store files an instance needs and this node does not have yet.
    fn missing(&self, spec: &InstanceSpec, list: &List) -> Result<Vec<StoreFile>> {
        let mut out = Vec::new();
        for sha in spec_files(spec) {
            let f = list.files.iter().find(|f| f.sha256 == sha).with_context(|| {
                format!(
                    "the list names the store file {sha} for {}, but not among its files",
                    spec.module
                )
            })?;
            if !self.store.present(f) {
                out.push(f.clone());
            }
        }
        Ok(out)
    }

    fn fetch_error(&self, spec: &InstanceSpec) -> Option<String> {
        spec_files(spec)
            .iter()
            .find_map(|sha| self.store.error(sha))
            .map(|e| format!("cannot fetch a file from the core: {e}"))
    }

    /// Ports, the folder, the environment file, and the helper that fills the folder.
    fn setup(&mut self, spec: &InstanceSpec, node: &NodeSettings) -> Result<Child> {
        let id = spec.id;
        let dir = self.paths.instance_dir(id, spec.persistent);
        // The core checks these paths too, but the agent is the one that writes.
        for p in spec
            .files
            .iter()
            .map(|f| &f.path)
            .chain(&spec.render)
            .chain(&spec.managed)
        {
            if !crate::paths::is_local(p) {
                bail!("the path {p:?} would leave the instance folder");
            }
        }
        // Ports from the agent's own table.
        let mut taken = self.state.ports();
        let old = self.state.instances.get(&id).cloned();
        let take = |taken: &mut std::collections::BTreeSet<u16>| -> Result<u16> {
            let p =
                free_port(taken, node.port_min, node.port_max).context("no free port left in the node's port range")?;
            taken.insert(p);
            Ok(p)
        };
        let port = match (spec.port, &old) {
            (Some(fixed), _) => fixed,
            (None, Some(o)) if o.port >= node.port_min && o.port <= node.port_max => o.port,
            _ => take(&mut taken)?,
        };
        // A fixed or remembered port is taken too, before anything else gets a port.
        taken.insert(port);
        let management = if spec.platform == Platform::Velocity {
            None
        } else {
            let p = match old.as_ref().and_then(|o| o.management.as_ref()) {
                Some((p, _)) if *p != port => *p,
                _ => take(&mut taken)?,
            };
            // A new secret at every start.
            Some((p, msmp::new_secret()))
        };
        let mut extra = BTreeMap::new();
        for x in &spec.ports {
            let p = match old.as_ref().and_then(|o| o.extra.get(&x.name)) {
                Some(p) => *p,
                None => take(&mut taken)?,
            };
            extra.insert(x.name.clone(), p);
        }
        let started = old.as_ref().is_some_and(|o| o.started);
        let launched = Some(identity(spec, node));
        self.state.instances.insert(
            id,
            Saved {
                persistent: spec.persistent,
                port,
                management: management.clone(),
                extra: extra.clone(),
                started,
                launched,
                slots: Some(spec.slots),
                uses: spec_files(spec),
            },
        );

        // Values: the list's, then what only the agent knows, which wins.
        let mut values = spec.values.clone();
        values.insert("PORT".into(), port.to_string());
        values.insert("ADDRESS".into(), node.game_address.clone());
        values.insert("INSTANCE_ID".into(), id.to_string());
        values.insert("MODULE".into(), spec.module.clone());
        // Its name before 22 December 2026, which older versions of modules still use.
        values.insert("GAME_MODE".into(), spec.module.clone());
        values.insert("SLOTS".into(), spec.slots.to_string());
        for (name, p) in &extra {
            values.insert(format!("PORT_{}", name.to_uppercase()), p.to_string());
        }
        let sources: Vec<PathBuf> = spec
            .layers
            .iter()
            .chain(std::iter::once(&spec.zip))
            .map(|s| self.paths.unpacked(s))
            .collect();
        // A missing value stops the start before anything in the folder changes.
        let mut missing = std::collections::BTreeSet::new();
        for rel in &spec.render {
            let Some(text) = sources
                .iter()
                .rev()
                .find_map(|s| std::fs::read_to_string(s.join(rel)).ok())
            else {
                bail!("the module names {rel} for placeholders, but holds no such text file");
            };
            missing.extend(render::names(&text).into_iter().filter(|n| !values.contains_key(n)));
        }
        if !missing.is_empty() {
            bail!(
                "no value for {}: fill it in on the module's page",
                missing
                    .into_iter()
                    .map(|n| format!("${{{n}}}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        // The folder: made by root, empty, handed to mc, and open to mc alone.
        let mut fresh = !dir.exists();
        if !spec.persistent && dir.exists() && !started {
            // Left over from a start that never happened.
            self.to_trash(id, false)?;
            fresh = true;
        }
        if fresh {
            std::fs::create_dir(&dir).with_context(|| format!("cannot make {}", dir.display()))?;
            rustix::fs::chown(
                &dir,
                Some(rustix::fs::Uid::from_raw(self.mc.0)),
                Some(rustix::fs::Gid::from_raw(self.mc.1)),
            )?;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        }
        let env = profile::environment(spec, &dir, node);
        write_private(&self.paths.env_file(id), systemd::environment_file(&env)?.as_bytes())?;

        let job = Job::Prepare(Prepare {
            dir: dir.clone(),
            fresh,
            sources,
            files: spec
                .files
                .iter()
                .map(|f| (f.path.clone(), self.paths.store_file(&f.sha256)))
                .collect(),
            managed: spec.managed.clone(),
            render: spec.render.clone(),
            values,
            profile: profile::Params {
                platform: spec.platform,
                address: profile::bind_address(spec, node),
                port,
                management,
                slots: spec.slots,
                compression: node.compression,
                forwarding_secret: spec.forwarding_secret.clone(),
                heap_mb: spec.heap_mb,
                bridge_jar: spec.bridge.as_ref().map(|b| self.paths.store_file(&b.jar)),
            },
        });
        eprintln!(
            "preparing instance {id} of {} ({})",
            spec.module,
            if fresh { "new folder" } else { "managed paths only" }
        );
        helper::spawn(&job, self.mc.0, self.mc.1)
    }

    fn launch(&mut self, spec: &InstanceSpec) -> Result<()> {
        let id = spec.id;
        let dir = self.paths.instance_dir(id, spec.persistent);
        let command = profile::command(spec, &self.paths)?;
        let env_file = self.paths.env_file(id);
        systemd::start(&systemd::Start {
            id,
            module: &spec.module,
            restart: spec.restart,
            dir: &dir,
            env_file: &env_file,
            memory_mb: spec.memory_mb,
            cpu: share(spec),
            persistent: spec.persistent,
            command: &command,
        })?;
        eprintln!("started instance {id} of {} with {} MB", spec.module, spec.memory_mb);
        if let Some(s) = self.state.instances.get_mut(&id) {
            s.started = true;
            s.uses = spec_files(spec);
        }
        let inst = self.insts.get_mut(&id).unwrap();
        inst.preparing = false;
        inst.running = true;
        inst.ready = false;
        inst.restart = spec.restart;
        inst.run_started = Some(Instant::now());
        inst.main_start.clear();
        // A new unit counts its restarts from zero again.
        inst.noted_crash = None;
        inst.share = Some(share(spec));
        inst.failed = false;
        inst.error = None;
        Ok(())
    }

    fn fail(&mut self, id: Uuid, why: String) {
        eprintln!("instance {id} cannot start: {why}");
        let inst = self.insts.get_mut(&id).unwrap();
        inst.preparing = false;
        inst.helper = None;
        inst.failed = true;
        inst.failures += 1;
        inst.retry_at = Some(Instant::now() + crash_delay(inst.failures));
        inst.restart = inst.spec.as_ref().map(|s| s.restart).unwrap_or(inst.restart);
        inst.error = Some(why);
    }

    /// Moves a folder to the trash. A rename by root of a folder it made is safe: it follows no
    /// link inside.
    fn to_trash(&self, id: Uuid, persistent: bool) -> Result<()> {
        let dir = self.paths.instance_dir(id, persistent);
        if !dir.exists() {
            return Ok(());
        }
        let name = format!("{}-{}-{id}", unix_now(), if persistent { "p" } else { "d" });
        std::fs::rename(&dir, self.paths.trash().join(name))?;
        Ok(())
    }

    // ---------------------------------------------------------------- cleaning up

    /// Runs only while the core answers, because nothing is deleted while it cannot be reached.
    fn clean(&mut self) {
        let Some(list) = self.list.clone() else { return };
        // Store files that the list no longer names and no running instance uses.
        let mut keep: HashSet<String> = list.files.iter().map(|f| f.sha256.clone()).collect();
        for (id, i) in self.insts.iter().filter(|(_, i)| i.running || i.preparing) {
            keep.extend(i.spec.iter().flat_map(spec_files));
            // Until it restarts, it runs on the files it started with, which may be of an earlier version.
            keep.extend(
                self.state
                    .instances
                    .get(id)
                    .into_iter()
                    .flat_map(|s| s.uses.iter().cloned()),
            );
        }
        self.store.clean(&keep);
        // Disposable instances that ended cleanly lose their folder; they are then forgotten.
        let done: Vec<Uuid> = self
            .insts
            .iter()
            .filter(|(_, i)| i.ended && !i.listed && !i.running)
            .map(|(id, _)| *id)
            .collect();
        for id in done {
            if self.insts[&id].drop_folder {
                let dir = self.paths.instance_dir(id, false);
                if dir.exists() && self.clear_as_mc(&dir).is_ok() {
                    let _ = std::fs::remove_dir(&dir);
                }
            }
            self.insts.remove(&id);
            self.state.instances.remove(&id);
            let _ = std::fs::remove_file(self.paths.env_file(id));
        }
        // Instances that are neither listed nor running are forgotten; a persistent server's
        // port stays reserved while its folder exists.
        let idle: Vec<Uuid> = self
            .insts
            .iter()
            .filter(|(id, i)| !i.listed && !i.running && !i.preparing && !i.ended && !self.deletes.contains(id))
            .map(|(id, _)| *id)
            .collect();
        for id in idle {
            self.insts.remove(&id);
        }
        // The trash: a day for crashed instances, a week for persistent servers. One per loop.
        let now = unix_now() as u64;
        if let Ok(entries) = std::fs::read_dir(self.paths.trash()) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let mut parts = name.splitn(3, '-');
                let (Some(at), Some(kind)) = (parts.next().and_then(|t| t.parse::<u64>().ok()), parts.next()) else {
                    continue;
                };
                let keep_for = if kind == "p" {
                    TRASH_PERSISTENT
                } else {
                    TRASH_DISPOSABLE
                };
                if now > at + keep_for {
                    if self.clear_as_mc(&e.path()).is_ok() {
                        let _ = std::fs::remove_dir(e.path());
                    }
                    break;
                }
            }
        }
    }

    /// Empties a folder as mc, waiting for the helper.
    fn clear_as_mc(&self, dir: &std::path::Path) -> Result<()> {
        let mut child = helper::spawn(&Job::Clear { dir: dir.to_path_buf() }, self.mc.0, self.mc.1)?;
        if !child.wait()?.success() {
            bail!("{}", helper::error_of(&mut child));
        }
        Ok(())
    }
}

/// The node's folders and their owners: the store is open to read, instance folders can be
/// entered only by the one that owns them, the agent's own files belong to root alone.
/// Servers whose new version is not ready yet go on with what the last list said about them.
fn keep_held(list: &mut List, last: &List) {
    for spec in last.instances.iter().filter(|s| list.hold.contains(&s.id)) {
        let needed = spec_files(spec);
        let files: Vec<StoreFile> = last
            .files
            .iter()
            .filter(|f| needed.contains(&f.sha256) && !list.files.iter().any(|l| l.sha256 == f.sha256))
            .cloned()
            .collect();
        list.files.extend(files);
        list.instances.push(spec.clone());
    }
}

fn prepare_folders(paths: &Paths) -> Result<()> {
    for (dir, mode) in [
        (paths.root.clone(), 0o755),
        (paths.store(), 0o755),
        (paths.instances(), 0o711),
        (paths.persistent(), 0o711),
        (paths.trash(), 0o700),
        (paths.agent(), 0o711),
        (paths.agent().join("env"), 0o700),
    ] {
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot make {}", dir.display()))?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

/// Every store file an instance uses, by SHA-256.
fn spec_files(spec: &InstanceSpec) -> Vec<String> {
    let mut v = vec![spec.software.clone(), spec.zip.clone()];
    v.extend(spec.java.clone());
    v.extend(spec.layers.clone());
    v.extend(spec.files.iter().map(|f| f.sha256.clone()));
    v.extend(spec.bridge.as_ref().map(|b| b.jar.clone()));
    v
}

fn share(spec: &InstanceSpec) -> systemd::Cpu {
    systemd::Cpu {
        weight: spec.cpu_weight,
        limit: spec.cpu_limit,
    }
}

/// Everything a running server only takes in at its next start, as a fingerprint. It is kept across the
/// agent's restarts and updates, so it is a SHA-256 of plain JSON.
fn identity(spec: &InstanceSpec, node: &NodeSettings) -> String {
    use sha2::Digest;
    let later = InstanceSpec {
        restart: 0,
        cpu_weight: None,
        cpu_limit: None,
        start_timeout: 0,
        ..spec.clone()
    };
    let core = spec.bridge.as_ref().map(|_| &node.core);
    let json = serde_json::to_string(&(later, &node.game_address, node.compression, core)).unwrap_or_default();
    // Under the names these two had before 22 December 2026: a fingerprint only has to stay the same, and a
    // server started before that day has not changed.
    let json = json
        .replace("\"module\":", "\"game_mode\":")
        .replace("\"zip\":", "\"package\":");
    sha2::Sha256::digest(&json)
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A fingerprint of an instance's settings.
fn fingerprint(spec: &InstanceSpec) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(spec).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The end of an instance's console output, from systemd's journal.
fn log_tail(id: Uuid, lines: u32) -> Result<Value> {
    let out = std::process::Command::new("journalctl")
        .args([
            "-u",
            &systemd::unit_name(id),
            "-n",
            &lines.to_string(),
            "--no-pager",
            "-o",
            "short-iso",
            "-q",
        ])
        .output()
        .context("cannot run journalctl")?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(json!(text.lines().map(log_line).collect::<Vec<_>>()))
}

/// A line of the journal without the machine and the program, which are the same on every one. Servers
/// write their own times; systemd's lines, such as how a server ended, keep the journal's.
fn log_line(line: &str) -> String {
    let mut parts = line.splitn(4, ' ');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(time), Some(_), Some(who), Some(text)) if who.starts_with("systemd[") => {
            format!("{time} systemd: {text}")
        }
        (Some(_), Some(_), Some(who), Some(text)) if who.ends_with("]:") => text.to_string(),
        _ => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_lines_lose_what_repeats() {
        assert_eq!(
            log_line("2026-12-22T01:09:12+00:00 vm java[1124]: [01:09:12 INFO]: Steve joined the game"),
            "[01:09:12 INFO]: Steve joined the game"
        );
        assert_eq!(
            log_line(
                "2026-12-22T01:09:12+00:00 vm systemd[1]: mc-1.service: Main process exited, code=killed, status=9/KILL"
            ),
            "2026-12-22T01:09:12+00:00 systemd: mc-1.service: Main process exited, code=killed, status=9/KILL"
        );
        assert_eq!(log_line("-- Boot 1 --"), "-- Boot 1 --");
    }

    fn example() -> List {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/messages/agent-answer.json"
        ))
        .unwrap();
        serde_json::from_str::<messages::agent::SyncAnswer>(&text)
            .unwrap()
            .list
            .unwrap()
    }

    #[test]
    fn a_server_on_hold_goes_on_with_its_last_entry() {
        let last = example();
        let next = |hold: Vec<Uuid>| {
            let mut list = List {
                version: 9,
                files: vec![last.files[0].clone()],
                instances: vec![],
                hold,
                ..last.clone()
            };
            keep_held(&mut list, &last);
            list
        };
        let held = next(vec![last.instances[0].id]);
        assert_eq!((held.version, &held.instances), (9, &last.instances));
        // Its own files come along, once each. The third file of the last list belongs to nobody.
        assert_eq!(
            held.files,
            [last.files[0].clone(), last.files[1].clone(), last.files[3].clone()]
        );
        assert!(next(vec![]).instances.is_empty());
    }

    #[test]
    fn a_restart_is_due_for_what_a_running_server_cannot_take_in() {
        let list = example();
        let (spec, node) = (list.instances[0].clone(), list.node);
        let same = |other: InstanceSpec| identity(&spec, &node) == identity(&other, &node);
        // These reach it while it runs, or matter only to the agent.
        assert!(same(InstanceSpec {
            cpu_limit: Some(50),
            cpu_weight: None,
            start_timeout: 900,
            restart: 9,
            ..spec.clone()
        }));
        assert!(!same(InstanceSpec {
            memory_mb: 9000,
            ..spec.clone()
        }));
        assert!(!same(InstanceSpec {
            slots: 1,
            ..spec.clone()
        }));
        assert!(!same(InstanceSpec {
            values: BTreeMap::from([("ONLINE_MODE".into(), "false".into())]),
            ..spec.clone()
        }));
        assert_ne!(
            identity(&spec, &node),
            identity(
                &spec,
                &NodeSettings {
                    game_address: "10.9.9.9".into(),
                    ..node.clone()
                }
            )
        );
        // As the agents before 22 December 2026 worked it out, so their servers count as unchanged.
        assert_eq!(identity(&spec, &node), "095eeead7f7a5f06b8ae1b1ef64adc3b");
    }
}
