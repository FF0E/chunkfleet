//! The call to the core every two seconds: the report goes up, and the list and requests come down. A request
//! is for the end of a log or for one of the standard actions on a server, and its answer goes up with the
//! next call.

use super::*;

impl Agent {
    pub(super) fn sync(&mut self) {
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

    pub(super) fn report(&mut self) -> Sync {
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

    pub(super) fn report_of(&self, id: Uuid, i: &Inst) -> InstanceReport {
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
            ticks: self.ticks.rate(id),
        }
    }

    pub(super) fn answer(&mut self, r: Request) -> Answer {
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

    pub(super) fn action(&self, id: Uuid, method: &str, params: Value) -> Result<Value> {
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
    pub(super) fn log_lines_lose_what_repeats() {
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
}
