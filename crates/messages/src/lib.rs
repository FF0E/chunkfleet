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

    /// A Velocity, a lobby and an agent's saved list from before modules had one name everywhere.
    #[test]
    fn older_parts_understand_and_are_understood() {
        let example = |name: &str| {
            std::fs::read_to_string(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../examples/messages")
                    .join(name),
            )
            .unwrap()
        };
        let registry: crate::bridge::ToBridge = serde_json::from_str(&example("bridge-to.registry.json")).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&registry.to_text()).unwrap();
        assert_eq!(
            (&sent["modes"], &sent["instances"][0]["game_mode"]),
            (&sent["modules"], &sent["instances"][0]["module"])
        );
        assert_eq!(sent["modes"][1]["name"], "smp-paper");
        assert_eq!(
            serde_json::from_value::<crate::bridge::ToBridge>(sent).unwrap(),
            registry
        );

        let old =
            |name: &str, new: &str, old: &str| example(name).replace(&format!("\"{new}\""), &format!("\"{old}\""));
        assert_eq!(
            serde_json::from_str::<crate::bridge::FromBridge>(&old("bridge-from.hello.json", "module", "game_mode"))
                .unwrap(),
            serde_json::from_str(&example("bridge-from.hello.json")).unwrap()
        );
        assert_eq!(
            crate::menu::Menu::from_bytes(old("menu.json", "modules", "modes").as_bytes()),
            crate::menu::Menu::from_bytes(example("menu.json").as_bytes())
        );
        assert_eq!(
            crate::menu::Menu::from_bytes(example("menu.json").as_bytes())
                .unwrap()
                .modules
                .len(),
            2
        );
        let saved = example("agent-answer.json")
            .replace("\"module\"", "\"game_mode\"")
            .replace("\"zip\":", "\"package\":");
        assert_eq!(
            serde_json::from_str::<crate::agent::SyncAnswer>(&saved).unwrap(),
            serde_json::from_str(&example("agent-answer.json")).unwrap()
        );
    }

    #[test]
    fn name_is_set() {
        assert!(!super::NAME.is_empty());
        assert_eq!(super::menu_channel(), format!("{}:menu", super::NAME));
    }
}
