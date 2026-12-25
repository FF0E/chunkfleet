//! The agent's loop. Every two seconds it reads what systemd runs, calls the core with its
//! report and receives the complete list when it has changed, and then makes the node match the
//! list. It keeps no connection to the core open and is free of asynchronous code.
//!
//! While the core cannot be reached nothing is deleted. After the agent starts it waits a short
//! time for the core, and if the core does not answer, it starts the persistent servers from the
//! list it saved last, Velocity included, and never a disposable instance.

mod act;
mod clean;
mod observe;
mod sync;

use crate::decide::{Action, Have, Want, crash_delay, decide, retry_wait};
use crate::helper::{self, Job, Prepare};
use crate::link::{Config, Link, Outcome};
use crate::listen::{self, Placement};
use crate::metrics::{self, Cpu};
use crate::msmp;
use crate::paths::Paths;
use crate::profile;
use crate::state::{Saved, State, free_port, write_private};
use crate::store::Store;
use crate::systemd;
use crate::ticks::Ticks;
use crate::users;
use anyhow::{Context, Result, bail};
use messages::agent::{
    ACTIONS, Answer, Exit, ExitKind, Facts, InstanceReport, InstanceSpec, List, NodeSettings, PROTOCOL, Platform,
    Request, RequestKind, State as St, StoreFile, Sync,
};
use messages::placeholders;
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
    ticks: Ticks,
    started: Instant,
    trash_checked: Instant,
}

impl Agent {
    pub fn new(paths: Paths, config: Config) -> Result<Agent> {
        prepare_folders(&paths)?;
        let store = Store::open(&paths)?;
        // The list saved last. One this agent cannot read counts as none: the core hands out a new one.
        let list: Option<List> = std::fs::read(paths.list())
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok());
        let mut agent = Agent {
            state: State::load(&paths.state()),
            paths,
            config,
            link: Link::new(),
            store,
            list: None,
            reached: false,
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
            ticks: Ticks::default(),
            started: Instant::now(),
            trash_checked: Instant::now(),
        };
        // Units that run from before the agent started are adopted, never started twice.
        for id in systemd::list_instance_units()? {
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
            self.watch_ticks();
            self.sync();
            // What the core asked for goes back at once, not with the call two seconds later.
            if !self.answers.is_empty() {
                self.sync();
            }
            let waiting_for_core = !self.reached && self.started.elapsed() < STARTUP_WAIT;
            if !waiting_for_core {
                self.act();
                self.share_cpu();
            }
            if self.contact {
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

    fn adopt(&mut self, mut list: List, save: bool) {
        if let Some(last) = &self.list {
            keep_held(&mut list, last);
        }
        if save
            && let Err(e) = write_private(
                &self.paths.list(),
                &serde_json::to_vec(&list).expect("a list is plain data"),
            )
        {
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
}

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

/// The node's folders and their owners: the store is open to read, instance folders can be
/// entered only by the one that owns them, the agent's own files belong to root alone.
fn prepare_folders(paths: &Paths) -> Result<()> {
    for (dir, mode) in [
        (paths.root.clone(), 0o755),
        (paths.store(), 0o755),
        (paths.instances(), 0o711),
        (paths.persistent(), 0o711),
        (paths.trash(), 0o711),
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

/// Everything a running server only takes in at its next start, as a fingerprint. The agent keeps it across
/// its own restarts and updates, and a fingerprint that changed there would call for a restart that nothing
/// needs. So it is made of the values alone, in this order, and not of how the list happens to write them.
fn identity(spec: &InstanceSpec, node: &NodeSettings) -> String {
    use sha2::Digest;
    // Every field is named, so a new one cannot be forgotten: either it counts, or it reaches a running
    // server anyway (the restart number, the core limit, the priority, the start timeout).
    let InstanceSpec {
        id,
        module,
        platform,
        persistent,
        restart: _,
        memory_mb,
        heap_mb,
        cpu_weight: _,
        cpu_limit: _,
        java,
        software,
        layers,
        zip,
        files,
        render,
        managed,
        values,
        flags,
        start,
        port,
        ports,
        slots,
        forwarding_secret,
        bridge,
        start_timeout: _,
    } = spec;
    let files: Vec<(&String, &String)> = files.iter().map(|f| (&f.path, &f.sha256)).collect();
    let ports: Vec<(&String, bool)> = ports.iter().map(|p| (&p.name, p.udp)).collect();
    // The core's address matters only to a server that carries the bridge.
    let bridge = bridge.as_ref().map(|b| (&b.jar, &b.token, &node.core));
    let parts = json!([
        id,
        module,
        platform,
        persistent,
        memory_mb,
        heap_mb,
        java,
        software,
        layers,
        zip,
        files,
        render,
        managed,
        values,
        flags,
        start,
        port,
        ports,
        slots,
        forwarding_secret,
        bridge,
        node.game_address,
        node.compression
    ]);
    sha2::Sha256::digest(parts.to_string())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A fingerprint of an instance's settings.
fn fingerprint(spec: &InstanceSpec) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(spec).expect("a list is plain data").hash(&mut h);
    h.finish()
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
#[cfg(test)]
mod tests {
    use super::*;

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
        // The same for as long as the values are: a change here would ask every running server for a restart
        // after an update of the agent.
        assert_eq!(identity(&spec, &node), "7ee7509bab97311d63369f50c5b7d88e");
    }
}
