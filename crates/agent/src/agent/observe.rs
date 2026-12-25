//! What systemd runs: the agent reads it at every loop, notices starts, crashes and ends, checks that a new
//! server listens where it was told to and when it is ready, and passes a changed share of the processor on.

use super::*;

/// A run this long forgets the crashes before it.
const STABLE_RUN: Duration = Duration::from_secs(600);

impl Agent {
    pub(super) fn observe(&mut self) {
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

    /// The tick rate is watched on every server that is ready and can be asked.
    pub(super) fn watch_ticks(&mut self) {
        let wanted: Vec<(Uuid, u16, String)> = self
            .insts
            .iter()
            .filter(|(_, i)| i.running && i.ready && !i.stopping)
            .filter(|(_, i)| i.spec.as_ref().is_some_and(|s| profile::ticks_can_be_asked(s.platform)))
            .filter_map(|(id, _)| {
                let (port, secret) = self.state.instances.get(id)?.management.clone()?;
                Some((*id, port, secret))
            })
            .collect();
        self.ticks.keep(&wanted);
    }

    /// A changed core limit or priority reaches a running server at once, without a restart.
    pub(super) fn share_cpu(&mut self) {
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

    pub(super) fn usage_of(&mut self, id: Uuid, now: Instant) {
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
    pub(super) fn check_ready(&mut self, now: Instant) {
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
    pub(super) fn stop_failed(&mut self, id: Uuid, why: String) {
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
}
