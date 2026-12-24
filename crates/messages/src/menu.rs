//! The list of modules that Velocity's bridge passes to the lobby, as a plugin message on
//! the channel from [`crate::menu_channel`], over the connection of a player standing there.
//! The payload is this structure as UTF-8 JSON.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Menu {
    /// In menu order.
    pub modules: Vec<MenuEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuEntry {
    /// The module's name, which is also its server name in Velocity. A click sends the
    /// standard connect request for it.
    pub name: String,
    pub label: String,
    /// A Minecraft item name, such as `grass_block`.
    pub icon: String,
    /// `open`, `full` or `offline`.
    pub state: String,
    pub players: u32,
}

impl Menu {
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// The bridge of a Velocity started before 22 December 2026 calls the modules `modes`.
    pub fn from_bytes(data: &[u8]) -> Option<Menu> {
        let mut v: serde_json::Value = serde_json::from_slice(data).ok()?;
        let name = if v.get("modules").is_some() { "modules" } else { "modes" };
        Some(Menu {
            modules: serde_json::from_value(v.get_mut(name)?.take()).ok()?,
        })
    }
}
