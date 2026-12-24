//! Two rules about names of files that the core checks when it takes a module in, and the agent checks
//! again before it writes, since the agent is the one that writes as root.

use std::path::{Component, Path};

/// Whether a relative path from a module stays inside its folder: no absolute path, no `..`,
/// nothing empty.
pub fn is_local(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty()
        && !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// A SHA-256 becomes a file name in both stores, so it must be nothing else.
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
