//! Making the node match the list: what to start, stop or remove, and the steps of a start, which are the
//! files from the core, the ports, the folder, the helper that fills it as `mc`, and the unit in systemd.

use super::*;

/// An agent starts at most two instances at the same time, because booting is the most CPU
/// hungry moment in an instance's life.
const MAX_STARTING: usize = 2;

impl Agent {
    pub(super) fn persistent(&self, id: Uuid) -> bool {
        self.insts
            .get(&id)
            .and_then(|i| i.spec.as_ref())
            .map(|s| s.persistent)
            .or_else(|| self.state.instances.get(&id).map(|s| s.persistent))
            .unwrap_or(true)
    }

    pub(super) fn act(&mut self) {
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
    pub(super) fn advance(&mut self, id: Uuid) {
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
    pub(super) fn missing(&self, spec: &InstanceSpec, list: &List) -> Result<Vec<StoreFile>> {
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

    pub(super) fn fetch_error(&self, spec: &InstanceSpec) -> Option<String> {
        spec_files(spec)
            .iter()
            .find_map(|sha| self.store.error(sha))
            .map(|e| format!("cannot fetch a file from the core: {e}"))
    }

    /// Ports, the folder, the environment file, and the helper that fills the folder.
    pub(super) fn setup(&mut self, spec: &InstanceSpec, node: &NodeSettings) -> Result<Child> {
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
            if !messages::files::is_local(p) {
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
            missing.extend(
                placeholders::names(&text)
                    .into_iter()
                    .filter(|n| !values.contains_key(n)),
            );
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

    pub(super) fn launch(&mut self, spec: &InstanceSpec) -> Result<()> {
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

    pub(super) fn fail(&mut self, id: Uuid, why: String) {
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
    pub(super) fn to_trash(&self, id: Uuid, persistent: bool) -> Result<()> {
        let dir = self.paths.instance_dir(id, persistent);
        if !dir.exists() {
            return Ok(());
        }
        let name = format!("{}-{}-{id}", unix_now(), if persistent { "p" } else { "d" });
        std::fs::rename(&dir, self.paths.trash().join(name))?;
        Ok(())
    }
}
