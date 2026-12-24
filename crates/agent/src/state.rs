//! What the agent must remember across its own restarts, while instances keep running: the
//! ports it handed out, each server's management port and secret, and which disposable
//! instances have started before. Saved as JSON that only root can read.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    pub instances: BTreeMap<Uuid, Saved>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    pub persistent: bool,
    pub port: u16,
    /// The management interface's port and the secret of the current run.
    #[serde(default)]
    pub management: Option<(u16, String)>,
    /// Extra ports by name, such as one for voice chat.
    #[serde(default)]
    pub extra: BTreeMap<String, u16>,
    /// It has started at least once. A disposable UUID never starts again.
    #[serde(default)]
    pub started: bool,
    /// What it last started with, as a fingerprint: see `agent::identity`.
    #[serde(default)]
    pub launched: Option<String>,
    #[serde(default)]
    pub slots: Option<u32>,
    /// The store files it last started with, which stay as long as it runs.
    #[serde(default)]
    pub uses: Vec<String>,
}

impl State {
    pub fn load(path: &Path) -> State {
        std::fs::read(path)
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default()
    }

    /// Writes the state if it differs from what was saved last. The loop calls this every two seconds,
    /// and each write waits for the disk.
    pub fn save(&self, path: &Path, saved: &mut Vec<u8>) -> Result<()> {
        let now = serde_json::to_vec_pretty(self)?;
        if now != *saved {
            write_private(path, &now)?;
            *saved = now;
        }
        Ok(())
    }

    /// Every port held by an instance the agent remembers.
    pub fn ports(&self) -> BTreeSet<u16> {
        let mut out = BTreeSet::new();
        for s in self.instances.values() {
            out.insert(s.port);
            if let Some((p, _)) = &s.management {
                out.insert(*p);
            }
            out.extend(s.extra.values().copied());
        }
        out
    }
}

/// The lowest free port in the range. The agent never tests whether a port is in use, because a
/// server that is still booting has not opened its port yet; its own table decides.
pub fn free_port(taken: &BTreeSet<u16>, min: u16, max: u16) -> Option<u16> {
    (min..=max).find(|p| !taken.contains(p))
}

/// Writes a file that only root can read, in one step: a crash leaves the old file or the new
/// one, never half of either.
pub fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        let mut s = State::default();
        s.instances.insert(
            Uuid::nil(),
            Saved {
                persistent: true,
                port: 30000,
                management: Some((30001, "x".into())),
                extra: BTreeMap::new(),
                started: true,
                launched: None,
                slots: None,
                uses: vec![],
            },
        );
        let taken = s.ports();
        assert_eq!(free_port(&taken, 30000, 30999), Some(30002));
        assert_eq!(free_port(&taken, 30000, 30001), None);
    }

    #[test]
    fn saves_only_what_changed() {
        let path = std::env::temp_dir().join(format!("agent-state-{}.json", std::process::id()));
        let (mut s, mut saved) = (State::default(), Vec::new());
        s.save(&path, &mut saved).unwrap();
        std::fs::remove_file(&path).unwrap();
        s.save(&path, &mut saved).unwrap();
        assert!(!path.exists(), "nothing changed, so nothing is written");
        s.instances.insert(
            Uuid::nil(),
            Saved {
                persistent: true,
                port: 30000,
                management: None,
                extra: BTreeMap::new(),
                started: true,
                launched: None,
                slots: None,
                uses: vec![],
            },
        );
        s.save(&path, &mut saved).unwrap();
        assert_eq!(State::load(&path).instances.len(), 1);
        std::fs::remove_file(&path).unwrap();
    }
}
