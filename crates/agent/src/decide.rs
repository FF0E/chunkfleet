//! What to do with one instance: a plain function of what the list wants and what the agent
//! sees, tested with a table of cases. Ported from `decide` in the earlier project's
//! `instance.go`; moving worlds and draining are gone, and crash restarts of persistent
//! servers are left to systemd.

use std::time::{Duration, Instant};

/// What the list wants of one instance.
#[derive(Debug, Clone, Default)]
pub struct Want {
    /// The instance is in the current list, so it should run.
    pub listed: bool,
    /// A persistent server removed in the panel: its folder goes to the trash.
    pub delete: bool,
    pub persistent: bool,
    pub restart: u64,
    /// A fingerprint of the instance's settings, so a change can skip the wait after a failure.
    pub spec: u64,
    /// Every file its start needs is on this node. A running server is not stopped for a restart before that.
    pub complete: bool,
    /// The list is the stored one, because the core has not answered since the agent started.
    /// Then only persistent servers start, and nothing stops or goes away.
    pub offline: bool,
}

/// What the agent sees of it.
#[derive(Debug, Clone, Default)]
pub struct Have {
    /// A unit runs, perhaps waiting for systemd to restart it after a crash.
    pub running: bool,
    /// The agent asked it to stop.
    pub stopping: bool,
    /// Its files are being fetched or copied.
    pub busy: bool,
    /// The restart number of the last start.
    pub restart: u64,
    /// The last start or run went wrong, and nothing started it since.
    pub failed: bool,
    pub retry_at: Option<Instant>,
    /// The settings fingerprint of the last start.
    pub tried: u64,
    /// A disposable instance that has run before. Its UUID never starts again.
    pub started_once: bool,
    /// A deleted persistent server's folder is in the trash.
    pub removed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Wait,
    Start,
    Stop,
    Remove,
}

pub fn decide(w: &Want, h: &Have, now: Instant) -> Action {
    if h.stopping || h.busy {
        return Action::Wait;
    }
    let waiting = h.failed && w.restart <= h.restart && h.retry_at.is_some_and(|at| now < at) && w.spec == h.tried;
    if w.offline {
        let start = w.listed && w.persistent && !w.delete && !h.running && !waiting;
        return if start { Action::Start } else { Action::Wait };
    }
    if w.delete {
        return if h.running {
            Action::Stop
        } else if !h.removed {
            Action::Remove
        } else {
            Action::Wait
        };
    }
    if !w.listed {
        return if h.running { Action::Stop } else { Action::Wait };
    }
    if h.running {
        // A higher restart number restarts it once: stop now, start again once it is gone.
        return if w.persistent && w.restart > h.restart && w.complete {
            Action::Stop
        } else {
            Action::Wait
        };
    }
    if !w.persistent && h.started_once {
        return Action::Wait;
    }
    // After a failure, a restart from the panel skips the wait, and so does a change of its
    // settings, which may cure it, such as a missing setting saved.
    if waiting {
        return Action::Wait;
    }
    Action::Start
}

/// The wait before the nth start in a row after a crash or a failed start: 1 s, doubling up
/// to 5 minutes.
pub fn crash_delay(n: u32) -> Duration {
    let max = Duration::from_secs(300);
    let mut d = Duration::from_secs(1);
    for _ in 1..n.max(1) {
        d *= 2;
        if d >= max {
            return max;
        }
    }
    d
}

/// The wait before the nth retry in a row to reach the core: a random time between half and
/// all of a span that doubles from 1 s up to 60 s, so agents that lost the core together do not
/// all return in the same second.
pub fn retry_wait(n: u32) -> Duration {
    let max = 60_000u64;
    let span = (1000u64 << (n.max(1) - 1).min(10)).min(max);
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    Duration::from_millis(span / 2 + u64::from_le_bytes(b) % (span / 2 + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table() {
        let now = Instant::now();
        let later = Some(now + Duration::from_secs(60));
        let earlier = Some(now - Duration::from_secs(1));
        let persistent = Want {
            listed: true,
            persistent: true,
            restart: 2,
            spec: 5,
            complete: true,
            ..Default::default()
        };
        let disposable = Want {
            persistent: false,
            ..persistent.clone()
        };
        let changed = |w: &Want| Want { spec: 6, ..w.clone() };
        let off = |w: &Want| Want {
            offline: true,
            ..w.clone()
        };
        let h = Have::default;
        let cases: Vec<(&str, Want, Have, Action)> = vec![
            ("wanted and not running", persistent.clone(), h(), Action::Start),
            (
                "wanted and running",
                persistent.clone(),
                Have {
                    running: true,
                    restart: 2,
                    ..h()
                },
                Action::Wait,
            ),
            (
                "a restart while running",
                persistent.clone(),
                Have {
                    running: true,
                    restart: 1,
                    ..h()
                },
                Action::Stop,
            ),
            (
                "a restart whose files are on the way",
                Want {
                    complete: false,
                    ..persistent.clone()
                },
                Have {
                    running: true,
                    restart: 1,
                    ..h()
                },
                Action::Wait,
            ),
            (
                "anything while stopping",
                persistent.clone(),
                Have {
                    running: true,
                    stopping: true,
                    ..h()
                },
                Action::Wait,
            ),
            (
                "anything while preparing",
                persistent.clone(),
                Have { busy: true, ..h() },
                Action::Wait,
            ),
            (
                "switched off while running",
                Want {
                    listed: false,
                    ..persistent.clone()
                },
                Have {
                    running: true,
                    restart: 2,
                    ..h()
                },
                Action::Stop,
            ),
            (
                "switched off and stopped",
                Want {
                    listed: false,
                    ..persistent.clone()
                },
                h(),
                Action::Wait,
            ),
            (
                "deleted while running",
                Want {
                    delete: true,
                    listed: false,
                    ..persistent.clone()
                },
                Have { running: true, ..h() },
                Action::Stop,
            ),
            (
                "deleted and stopped",
                Want {
                    delete: true,
                    listed: false,
                    ..persistent.clone()
                },
                h(),
                Action::Remove,
            ),
            (
                "deleted and removed",
                Want {
                    delete: true,
                    listed: false,
                    ..persistent.clone()
                },
                Have { removed: true, ..h() },
                Action::Wait,
            ),
            (
                "failed, waiting",
                persistent.clone(),
                Have {
                    failed: true,
                    restart: 2,
                    retry_at: later,
                    tried: 5,
                    ..h()
                },
                Action::Wait,
            ),
            (
                "failed, wait over",
                persistent.clone(),
                Have {
                    failed: true,
                    restart: 2,
                    retry_at: earlier,
                    tried: 5,
                    ..h()
                },
                Action::Start,
            ),
            (
                "failed, then restarted from the panel",
                Want {
                    restart: 3,
                    ..persistent.clone()
                },
                Have {
                    failed: true,
                    restart: 2,
                    retry_at: later,
                    tried: 5,
                    ..h()
                },
                Action::Start,
            ),
            (
                "failed, waiting, then a change",
                changed(&persistent),
                Have {
                    failed: true,
                    restart: 2,
                    retry_at: later,
                    tried: 5,
                    ..h()
                },
                Action::Start,
            ),
            (
                "started after a restart",
                Want {
                    restart: 3,
                    ..persistent.clone()
                },
                Have { restart: 3, ..h() },
                Action::Start,
            ),
            // A disposable UUID is started exactly once.
            ("disposable, first start", disposable.clone(), h(), Action::Start),
            (
                "disposable, ended",
                disposable.clone(),
                Have {
                    started_once: true,
                    ..h()
                },
                Action::Wait,
            ),
            (
                "disposable, ended, then a change",
                changed(&disposable),
                Have {
                    started_once: true,
                    ..h()
                },
                Action::Wait,
            ),
            (
                "disposable, no longer listed while running",
                Want {
                    listed: false,
                    ..disposable.clone()
                },
                Have { running: true, ..h() },
                Action::Stop,
            ),
            // While the core is unreachable, the stored list starts persistent servers only and
            // never stops or removes anything.
            ("offline, persistent", off(&persistent), h(), Action::Start),
            (
                "offline, persistent, running",
                off(&persistent),
                Have {
                    running: true,
                    restart: 1,
                    ..h()
                },
                Action::Wait,
            ),
            ("offline, disposable", off(&disposable), h(), Action::Wait),
            (
                "offline, not listed but running",
                off(&Want {
                    listed: false,
                    ..persistent.clone()
                }),
                Have { running: true, ..h() },
                Action::Wait,
            ),
            (
                "offline, deleted",
                off(&Want {
                    delete: true,
                    ..persistent.clone()
                }),
                h(),
                Action::Wait,
            ),
            (
                "offline, failed, waiting",
                off(&persistent),
                Have {
                    failed: true,
                    restart: 2,
                    retry_at: later,
                    tried: 5,
                    ..h()
                },
                Action::Wait,
            ),
        ];
        for (name, w, h, want) in cases {
            assert_eq!(decide(&w, &h, now), want, "{name}");
        }
    }

    #[test]
    fn backoff() {
        let s = Duration::from_secs;
        for (n, want) in [
            (1, s(1)),
            (2, s(2)),
            (3, s(4)),
            (9, s(256)),
            (10, s(300)),
            (1000, s(300)),
        ] {
            assert_eq!(crash_delay(n), want, "crash_delay({n})");
        }
        for n in 1..=100u32 {
            let span = Duration::from_millis((1000u64 << (n - 1).min(10)).min(60_000));
            for _ in 0..50 {
                let got = retry_wait(n);
                assert!(got >= span / 2 && got <= span, "retry_wait({n}) = {got:?}");
            }
        }
    }
}
