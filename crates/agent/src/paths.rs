//! The folders on a node.
//!
//! ```text
//! /opt/<name>/
//!   store/        files from the core: modules, Java, server software (root, read only for mc)
//!     files/      each file under its SHA-256
//!     unpacked/   archives unpacked once, under the SHA-256 of the archive
//!   instances/    one folder for each disposable instance, named by its UUID
//!   persistent/   one folder for each persistent server, named by its UUID
//!   trash/        removed persistent servers and crashed instances, kept for a while
//!   agent/        the agent, its configuration, the last complete list and its state (root only)
//! ```

use std::path::{Path, PathBuf};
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

/// Whether a relative path from a module or the core stays inside its folder: no absolute
/// path, no `..`, nothing empty.
pub fn is_local(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty()
        && !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
}

/// The SHA-256 becomes a file name, so it must be nothing else.
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_paths() {
        for ok in ["plugins/", "plugins/LuckPerms/config.yml", "server.properties", "./a"] {
            assert!(is_local(ok), "{ok}");
        }
        for bad in ["", "/etc/passwd", "../x", "plugins/../../x", "a/../b"] {
            assert!(!is_local(bad), "{bad}");
        }
    }

    #[test]
    fn sha256_names() {
        assert!(is_sha256(&"a".repeat(64)));
        assert!(!is_sha256(&"A".repeat(64)));
        assert!(!is_sha256("../../etc/passwd"));
        assert!(!is_sha256(&"a".repeat(63)));
    }
}
