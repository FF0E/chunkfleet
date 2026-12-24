//! Message formats shared by the core, the agent and the lobby plugin, and the few rules that the core and
//! the agent must read alike.
//!
//! The same formats exist once more in Java, in the bridge. The folder `examples/messages`
//! holds one example of each message, and the tests on both sides read it, so the two
//! definitions cannot drift apart.

/// The project's name, from the file `NAME` at the repository root. Folders, service names,
/// users and the plugin channel derive from it, so a rename is one edit.
pub const NAME: &str = env!("PROJECT_NAME");

/// Which build this is: a release's version such as v1.0.0, a test build such as test-1a2b3c4, or local.
pub const BUILD: &str = env!("PROJECT_BUILD");

pub mod agent;
pub mod bridge;
pub mod files;
pub mod menu;
pub mod placeholders;

/// The plugin channel on which Velocity's bridge passes the list of modules to the lobby.
pub fn menu_channel() -> String {
    format!("{NAME}:menu")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    /// Every example message must read and write back unchanged, so the Rust definitions match
    /// the examples that the Java tests read as well.
    #[test]
    fn examples_round_trip() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/messages");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let original: serde_json::Value = serde_json::from_str(&text).unwrap();
            let again = match name.split('.').next().unwrap() {
                "agent-sync" => round::<crate::agent::Sync>(&text),
                "agent-answer" => round::<crate::agent::SyncAnswer>(&text),
                "bridge-from" => round::<crate::bridge::FromBridge>(&text),
                "bridge-to" => round::<crate::bridge::ToBridge>(&text),
                "menu" => round::<crate::menu::Menu>(&text),
                other => panic!("no message type for the example {name} ({other})"),
            };
            assert_eq!(original, again, "{name} changed on its way through Rust");
            seen += 1;
        }
        assert!(seen >= 5, "only {seen} examples in {}", dir.display());
    }

    fn round<T: serde::de::DeserializeOwned + serde::Serialize>(text: &str) -> serde_json::Value {
        let value: T = serde_json::from_str(text).unwrap();
        serde_json::to_value(&value).unwrap()
    }

    #[test]
    fn name_is_set() {
        assert!(!super::NAME.is_empty());
        assert_eq!(super::menu_channel(), format!("{}:menu", super::NAME));
    }
}
