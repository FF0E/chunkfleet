//! How many ticks a second a world manages, measured through the server's management interface.
//!
//! Minecraft's own server answers a management call from the thread that runs the world, between two ticks.
//! How long an answer takes is therefore how long that thread was busy. A watch sends two calls in a row: a
//! world that keeps up answers both at once, and a world that cannot lets the second one wait for a whole
//! tick. A tick of up to 50 ms gives the full 20 ticks a second, one of 200 ms gives 5, and a world that
//! does not answer at all goes towards 0. Measured from outside like this, the value is an estimate: next to
//! players who counted the ticks themselves it was right about a world's state and a little low while a world
//! stumbled.
//!
//! Every watched server has one connection that stays open, held by a thread of its own, because the server
//! writes a line into its log for every new connection. The agent's loop only reads the last value.

use crate::msmp::{self, Connection};
use anyhow::Result;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// A world is asked this often, and an answer is waited for this long before the wait is counted.
const EVERY: Duration = Duration::from_secs(1);
/// The value is the average of this many measurements, so of the last ten seconds.
const AVERAGE_OF: usize = 10;
/// What a world makes when it keeps up.
pub const FULL: f32 = 20.0;

struct Watch {
    port: u16,
    secret: String,
    stop: Arc<AtomicBool>,
    rate: Arc<Mutex<Option<f32>>>,
}

#[derive(Default)]
pub struct Ticks {
    watches: HashMap<Uuid, Watch>,
}

impl Ticks {
    /// Watches exactly these servers, each by its management port and secret. A server that started again
    /// has a new secret and gets a new watch.
    pub fn keep(&mut self, wanted: &[(Uuid, u16, String)]) {
        self.watches.retain(|id, w| {
            let stays = wanted
                .iter()
                .any(|(i, port, secret)| i == id && *port == w.port && *secret == w.secret);
            if !stays {
                w.stop.store(true, Ordering::Relaxed);
            }
            stays
        });
        for (id, port, secret) in wanted {
            if self.watches.contains_key(id) {
                continue;
            }
            let watch = Watch {
                port: *port,
                secret: secret.clone(),
                stop: Arc::default(),
                rate: Arc::default(),
            };
            let (port, secret, stop, rate) = (*port, secret.clone(), watch.stop.clone(), watch.rate.clone());
            std::thread::spawn(move || run(port, &secret, &stop, &rate));
            self.watches.insert(*id, watch);
        }
    }

    /// The ticks a second of a watched server, once it has answered.
    pub fn rate(&self, id: Uuid) -> Option<f32> {
        *self.watches.get(&id)?.rate.lock().unwrap()
    }
}

/// The ticks a second of a world whose thread was busy this long.
fn rate_of(busy: Duration) -> f32 {
    (1.0 / busy.as_secs_f32()).min(FULL)
}

fn run(port: u16, secret: &str, stop: &AtomicBool, rate: &Mutex<Option<f32>>) {
    let mut last = VecDeque::new();
    while !stop.load(Ordering::Relaxed) {
        if let Ok(mut ws) = msmp::open(port, secret, EVERY) {
            let _ = watch(&mut ws, stop, rate, &mut last);
            let _ = ws.close(None);
        }
        // Without a connection there is nothing to say.
        *rate.lock().unwrap() = None;
        last.clear();
        pause(stop, EVERY);
    }
}

fn watch(ws: &mut Connection, stop: &AtomicBool, rate: &Mutex<Option<f32>>, last: &mut VecDeque<f32>) -> Result<()> {
    let mut note = |measured: f32| {
        if last.len() == AVERAGE_OF {
            last.pop_front();
        }
        last.push_back(measured);
        *rate.lock().unwrap() = Some(last.iter().sum::<f32>() / last.len() as f32);
    };
    let mut id = 0;
    loop {
        let began = Instant::now();
        let mut slowest = Duration::ZERO;
        for _ in 0..2 {
            id += 1;
            let asked = Instant::now();
            msmp::ask(ws, id, "minecraft:server/status", Value::Null)?;
            while msmp::answer(ws, id)?.is_none() {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                // Still waiting: the world cannot be faster than this wait allows.
                note(rate_of(asked.elapsed()));
            }
            slowest = slowest.max(asked.elapsed());
        }
        note(rate_of(slowest));
        pause(stop, EVERY.saturating_sub(began.elapsed()));
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
    }
}

/// Sleeps, but not past the moment the watch is told to stop.
fn pause(stop: &AtomicBool, time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_thread_means_fewer_ticks() {
        assert_eq!(rate_of(Duration::from_millis(1)), 20.0);
        assert_eq!(rate_of(Duration::from_millis(50)), 20.0);
        assert_eq!(rate_of(Duration::from_millis(200)), 5.0);
        assert!(rate_of(Duration::from_secs(30)) < 0.1);
    }
}
