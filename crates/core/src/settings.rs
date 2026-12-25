//! The settings of a module: the standard ones, which every module has whatever it runs, and its own,
//! which its `module.toml` declares. What that file says is the default. What the owner sets in the panel
//! wins, stays when a new version comes, and can be taken back. A new standard setting is one entry in
//! `standard` and one line in `applied`; the panel needs no change for it.

use crate::fields::{Field, Kind};
use crate::modules::Manifest;
use messages::agent::Platform;
use serde::Serialize;
use serde_json::Value;

/// Seconds a start may take, unless the module or the owner says otherwise.
pub const START_TIMEOUT: u32 = 300;

#[derive(Debug, Clone, Serialize)]
pub struct Setting {
    /// The heading it stands under.
    pub group: &'static str,
    /// It reaches a running server within seconds. The others wait for its next start.
    pub live: bool,
    #[serde(flatten)]
    pub field: Field,
}

/// The settings every module that runs has.
pub fn standard(m: &Manifest) -> Vec<Setting> {
    if m.layer {
        return vec![];
    }
    let mut out = Vec::new();
    let mut add = |group, live, field| out.push(Setting { group, live, field });
    let memory = Field::new("memory", "Memory", Kind::Size)
        .range(256.0, 1_048_576.0)
        .default(m.memory.as_deref().unwrap_or_default());
    add("Resources", false, memory.help("The most memory one server may use, such as 4G or 1536M. It counts against the memory budget of its node. A server that needs more is ended by the system and starts again. Java gets this less a reserve as its heap, since Java needs memory beside the heap."));
    let mut cpus = Field::new("cpus", "Core limit", Kind::Number)
        .range(0.1, 1024.0)
        .step(0.1);
    cpus.default = m.cpus.map(|c| c.to_string());
    add("Resources", true, cpus.help("The most processor cores one server may use at once, such as 2 or 1.5. Empty is no limit. A server at its limit slows down, even while other cores are idle."));
    let weight = Field::new("cpu_weight", "Priority", Kind::Number)
        .range(1.0, 10_000.0)
        .default(m.cpu_weight.unwrap_or(100));
    add("Resources", true, weight.help("Its share while the processor is busy: a server with 200 gets twice as much as one with 100. It takes nothing away while there is time to spare."));
    let slots = Field::new("slots", "Player limit", Kind::Number)
        .range(1.0, 100_000.0)
        .default(m.slots);
    add(
        "Players",
        false,
        slots.help(if m.platform() == Some(Platform::Velocity) {
            "How many players the whole network takes at once. Velocity turns away whoever comes after."
        } else {
            "How many players this server takes at once. Velocity sends nobody to a server that is full."
        }),
    );
    if m.platform() != Some(Platform::Velocity) {
        add(
            "Lobby menu",
            true,
            Field::new("menu", "Show in the lobby menu", Kind::Switch)
                .default(m.menu.unwrap_or(m.label.is_some()))
                .help("Players find it in the menu that the lobby's compass opens. Off hides it from them; you can still move players there from this panel."),
        );
        let mut label = Field::new("label", "Name", Kind::Text);
        label.default = Some(m.label.clone().unwrap_or_else(|| m.name.clone()));
        add(
            "Lobby menu",
            true,
            label.help("The name players see in the lobby's menu, and the name this panel shows."),
        );
        let mut icon = Field::new("icon", "Icon", Kind::Text);
        icon.default = Some(m.icon.clone().unwrap_or_else(|| "paper".into()));
        add(
            "Lobby menu",
            true,
            icon.help(
                "The Minecraft item that stands for it in the lobby's menu, such as diamond_sword or grass_block.",
            ),
        );
        add(
            "Lobby menu",
            true,
            Field::new("order", "Place", Kind::Number)
                .range(-1000.0, 1000.0)
                .default(m.order)
                .help("Its place in the lobby's menu. Lower numbers come first."),
        );
    }
    let timeout = Field::new("start_timeout", "Start timeout in seconds", Kind::Number)
        .range(30.0, 3600.0)
        .default(m.start_timeout.unwrap_or(START_TIMEOUT));
    add(
        "Starting",
        true,
        timeout.help("How long a start may take. A server that is not ready by then is stopped, counts as failed, and is tried again after a pause. A large world may need more time."),
    );
    out
}

/// The settings the module declares for itself, each a placeholder in its files, in the order its
/// description has them. A version stored before that order was kept has them by name.
pub fn own(m: &Manifest) -> Vec<Setting> {
    let ordered = m
        .settings_order
        .iter()
        .filter_map(|name| m.settings.get_key_value(name));
    let others = m.settings.iter().filter(|(name, _)| !m.settings_order.contains(name));
    ordered
        .chain(others)
        .map(|(name, s)| Setting {
            group: if m.layer { "Settings" } else { "This module" },
            live: false,
            field: s.field(name),
        })
        .collect()
}

/// All of them, in the order the panel shows them.
pub fn all(m: &Manifest) -> Vec<Setting> {
    let mut out = own(m);
    out.extend(standard(m));
    out
}

/// The owner's value of a field, if one is set and the module still allows it.
pub fn value(values: &Value, field: &Field) -> Option<String> {
    field
        .check(values.get(&field.name)?.as_str()?)
        .ok()
        .filter(|v| !v.is_empty())
}

/// The module as `module.toml` describes it, with the owner's standard settings in place of its own.
pub fn applied(m: &Manifest, values: &Value) -> Manifest {
    let mut out = m.clone();
    for s in standard(m) {
        let Some(v) = value(values, &s.field) else { continue };
        match s.field.name.as_str() {
            "memory" => {
                out.memory = Some(v);
                // A heap the module chose belongs to the memory it chose.
                out.heap = None;
            }
            "cpus" => out.cpus = v.parse().ok(),
            "cpu_weight" => out.cpu_weight = v.parse().ok(),
            "slots" => out.slots = v.parse().unwrap_or(m.slots),
            "menu" => out.menu = Some(v == "true"),
            "label" => out.label = Some(v),
            "icon" => out.icon = Some(v),
            "order" => out.order = v.parse().unwrap_or(m.order),
            "start_timeout" => out.start_timeout = v.parse().ok(),
            other => unreachable!("the standard setting {other} is not applied"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::parse;
    use serde_json::json;

    const PVP: &str = r#"
name = "pvp"
label = "PvP"
platform = "paper"
version = "26.3"
memory = "1G"
heap = "600M"
slots = 16
persistent = true
[settings.MAP]
label = "Map"
options = ["desert", "castle"]
default = "desert"
"#;

    #[test]
    fn the_owners_values_win_and_the_modules_are_the_defaults() {
        let m = parse(PVP).unwrap();
        let same = applied(&m, &json!({}));
        assert_eq!(
            (
                same.memory_mb(),
                same.heap_mb(),
                same.slots,
                same.cpus,
                same.start_timeout
            ),
            (1024, 600, 16, None, None)
        );
        // A value that no longer fits, and an empty one, count as not set.
        let set = applied(
            &m,
            &json!({"memory": "4G", "slots": "64", "cpus": "1.5", "cpu_weight": "", "order": "many", "label": "Duels", "menu": "false"}),
        );
        assert_eq!(
            (
                set.memory_mb(),
                set.heap_mb(),
                set.slots,
                set.cpus,
                set.cpu_weight,
                set.order
            ),
            (4096, 3072, 64, Some(1.5), None, 0)
        );
        assert_eq!((set.label.as_deref(), set.menu), (Some("Duels"), Some(false)));
    }

    #[test]
    fn every_standard_setting_is_applied_and_its_default_is_valid() {
        let m = parse(PVP).unwrap();
        for s in all(&m) {
            let default = s.field.default.clone().unwrap_or_default();
            assert!(
                s.field.check(&default).is_ok(),
                "{} with its default {default:?}",
                s.field.name
            );
        }
        let values: serde_json::Map<_, _> = standard(&m)
            .into_iter()
            .map(|s| {
                (
                    s.field.name.clone(),
                    json!(if s.field.name == "cpus" {
                        "2".into()
                    } else {
                        s.field.default.unwrap()
                    }),
                )
            })
            .collect();
        applied(&m, &values.into());
        let map = &all(&m)[0];
        assert_eq!(
            (map.field.name.as_str(), map.group, map.field.kind),
            ("MAP", "This module", Kind::Choice)
        );
    }
}
