//! The folders on a node.
//!
//! ```text
//! /opt/<name>/
//!   store/        files from the core: modules, Java, server software (root, read only for the servers)
//!     files/      each file under its SHA-256
//!     unpacked/   archives unpacked once, under the SHA-256 of the archive
//!   instances/    one folder for each disposable instance, named by its UUID
//!   persistent/   one folder for each persistent server, named by its UUID, open to that server's user alone
//!   trash/        removed persistent servers and crashed instances, kept for a while
//!   agent/        the agent, its configuration, the last complete list and its state (root only)
//! ```

use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn default_root() -> PathBuf {
        PathBuf::from(format!("/opt/{}", messages::NAME))
    }

    pub fn new(root: impl Into<PathBuf>) -> Paths {
        Paths { root: root.into() }
    }

    pub fn store(&self) -> PathBuf {
        self.root.join("store")
    }
    pub fn store_file(&self, sha256: &str) -> PathBuf {
        self.store().join("files").join(sha256)
    }
    pub fn unpacked(&self, sha256: &str) -> PathBuf {
        self.store().join("unpacked").join(sha256)
    }
    pub fn instances(&self) -> PathBuf {
        self.root.join("instances")
    }
    pub fn persistent(&self) -> PathBuf {
        self.root.join("persistent")
    }
    pub fn trash(&self) -> PathBuf {
        self.root.join("trash")
    }
    pub fn agent(&self) -> PathBuf {
        self.root.join("agent")
    }
    pub fn config(&self) -> PathBuf {
        self.agent().join("config.json")
    }
    pub fn list(&self) -> PathBuf {
        self.agent().join("list.json")
    }
    pub fn state(&self) -> PathBuf {
        self.agent().join("state.json")
    }
    pub fn env_file(&self, id: Uuid) -> PathBuf {
        self.agent().join("env").join(format!("{id}.env"))
    }

    /// An instance's folder: persistent servers and disposable instances live apart, so a
    /// mistake in one never touches the other.
    pub fn instance_dir(&self, id: Uuid, persistent: bool) -> PathBuf {
        let parent = if persistent {
            self.persistent()
        } else {
            self.instances()
        };
        parent.join(id.to_string())
    }
}
