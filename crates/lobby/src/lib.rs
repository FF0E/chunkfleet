//! The lobby module's own plugin for Pumpkin: a void world with one small platform, and a compass
//! that opens a chest menu of the modules. The lobby module in chunkfleet-modules carries the built
//! file next to its settings.
//!
//! It never connects to the core. Velocity's bridge passes the list of modules as a plugin
//! message over the connection of a player standing here (channel `<name>:menu`), and a click
//! sends the standard connect request for that module (BungeeCord's `Connect`), which
//! Velocity's bridge turns into an instance. It needs no permissions from Pumpkin.
//!
//! Performance: it only handles rare events (join, a plugin message, right click with an item,
//! inventory click, drop, swap hands). There is no move or tick handler. Block breaking, PvP and
//! mob spawning are switched off by config and game rules instead of code.

use messages::menu::{Menu, MenuEntry};
use pumpkin_plugin_api::{
    Context, ItemStack, Player, Plugin, PluginMetadata, Result, Screen, Server,
    events::{
        EventData, EventHandler, EventPriority, InventoryClickEvent, PlayerCustomPayloadEvent, PlayerDropItemEvent,
        PlayerItemConsumeEvent, PlayerJoinEvent, PlayerSwapHandsEvent,
    },
    gui::Gui,
    text::TextComponent,
    wit::pumpkin::plugin::game_rules::{GameRule, GameRuleValue},
    world::resolve_block_state,
    worldgen::{ChunkBuffer, ChunkGenerator, GeneratorManager, PluginBiome},
};
use std::sync::Mutex;

/// The menu is one chest row, so it shows the first nine modules.
const ROW: usize = 9;
/// The platform is 17 by 17 blocks around the world spawn, at this height.
const FLOOR_Y: i32 = 64;
const HALF: i32 = 8;
/// Invisible barrier wall around the platform, too high to jump over.
const WALL: i32 = 2;
/// The standard connect request's channel.
const BUNGEE: &str = "bungeecord:main";

/// The latest list from Velocity. Every player in this lobby sees the same one.
static MENU: Mutex<Vec<MenuEntry>> = Mutex::new(Vec::new());

fn modules() -> Vec<MenuEntry> {
    MENU.lock().map(|m| m.clone()).unwrap_or_default()
}

/// The name shows above the hotbar while the compass is in hand, which is all a new player has to go by.
fn compass() -> ItemStack {
    let item = ItemStack::new("compass", 1);
    item.set_custom_name(Some(TextComponent::text("Servers (right click)")));
    item
}

/// What the menu says under a module's name.
fn status(module: &MenuEntry) -> String {
    match module.state.as_str() {
        "open" => format!("{} playing", module.players),
        "full" => format!("Full, {} playing", module.players),
        _ => "Not running right now".to_string(),
    }
}

/// Each module in the slot of its place in the list, which Velocity sorts by the modules' order.
fn open_menu(player: &Player) {
    let gui = Gui::new(Screen::Generic9x1, TextComponent::text("Servers"));
    for (slot, module) in modules().iter().take(ROW).enumerate() {
        let mut item = ItemStack::new(&module.icon, 1);
        // Pumpkin makes air of an empty or unknown item name, which would hide the module.
        if item.get_registry_key().trim_start_matches("minecraft:") == "air" {
            item = ItemStack::new("paper", 1);
        }
        item.set_custom_name(Some(TextComponent::text(&module.label)));
        item.set_lore(vec![TextComponent::text(&status(module))]);
        gui.set_item(slot as u32, item);
    }
    player.open_gui(gui);
}

/// Sends the player to a module by its server name in Velocity.
fn send(player: &Player, server: &str) {
    if let Some(java) = player.as_java() {
        java.send_custom_payload(BUNGEE, &connect(server));
    }
}

/// BungeeCord's Connect message: two Java `writeUTF` strings, each a big endian u16 length, then
/// its bytes.
fn connect(server: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(11 + server.len());
    for part in ["Connect", server] {
        data.extend_from_slice(&(part.len() as u16).to_be_bytes());
        data.extend_from_slice(part.as_bytes());
    }
    data
}

/// Velocity's list of modules, over a player's connection.
struct MenuUpdate {
    channel: String,
}
impl EventHandler<PlayerCustomPayloadEvent> for MenuUpdate {
    fn handle(&self, _: Server, event: EventData<PlayerCustomPayloadEvent>) -> EventData<PlayerCustomPayloadEvent> {
        if event.channel == self.channel
            && let Some(menu) = Menu::from_bytes(&event.data)
            && let Ok(mut m) = MENU.lock()
        {
            *m = menu.modules;
        }
        event
    }
}

/// Player data is not saved (pumpkin.toml), so every join starts with an empty inventory: put the
/// compass in the first hotbar slot.
struct Join;
impl EventHandler<PlayerJoinEvent> for Join {
    fn handle(&self, _: Server, event: EventData<PlayerJoinEvent>) -> EventData<PlayerJoinEvent> {
        event.player.set_inventory_item(0, Some(compass()));
        event
    }
}

/// Pumpkin fires this event once for every right click with an item in hand, so it is the
/// cheapest hook for the compass. Recheck on Pumpkin upgrades.
struct UseItem;
impl EventHandler<PlayerItemConsumeEvent> for UseItem {
    fn handle(&self, _: Server, mut event: EventData<PlayerItemConsumeEvent>) -> EventData<PlayerItemConsumeEvent> {
        if event.item_name == "compass" {
            open_menu(&event.player);
            event.cancelled = true;
        }
        event
    }
}

/// Cancels every inventory click so the compass stays put, and sends the player to the module they
/// click, through Velocity.
struct Click;
impl EventHandler<InventoryClickEvent> for Click {
    fn handle(&self, _: Server, mut event: EventData<InventoryClickEvent>) -> EventData<InventoryClickEvent> {
        event.cancelled = true;
        if event.window_type == Some(Screen::Generic9x1)
            && let Ok(slot) = usize::try_from(event.slot)
            && slot < ROW
            && let Some(module) = modules().get(slot)
        {
            send(&event.player, &module.name);
        }
        event
    }
}

/// Cancels dropping. The client already removed the compass, so send it again.
struct NoDrop;
impl EventHandler<PlayerDropItemEvent> for NoDrop {
    fn handle(&self, _: Server, mut event: EventData<PlayerDropItemEvent>) -> EventData<PlayerDropItemEvent> {
        event.cancelled = true;
        event.player.set_inventory_item(0, Some(compass()));
        event
    }
}

/// Cancels moving the compass to the off hand.
struct NoSwap;
impl EventHandler<PlayerSwapHandsEvent> for NoSwap {
    fn handle(&self, _: Server, mut event: EventData<PlayerSwapHandsEvent>) -> EventData<PlayerSwapHandsEvent> {
        event.cancelled = true;
        event
    }
}

/// Void world: every chunk is empty except the platform and its walls.
struct Platform {
    x: i32,
    z: i32,
    floor: u16,
    barrier: u16,
}

impl ChunkGenerator for Platform {
    fn generate_biomes(&self, chunk: &mut ChunkBuffer) {
        chunk.fill_biome(PluginBiome::TheVoid);
    }

    fn generate_noise(&self, chunk: &mut ChunkBuffer) {
        // The part of the block range lo..=hi that lies in this chunk, in chunk local coordinates.
        let local = |lo: i32, hi: i32, base: i32| {
            let (lo, hi) = ((lo - base).max(0), (hi - base).min(15));
            (lo <= hi).then_some((lo as u8, hi as u8))
        };
        let (bx, bz) = (chunk.x() * 16, chunk.z() * 16);
        // A barrier box one block wider than the platform, then the floor and air inside it,
        // leaves a floor walled by barriers.
        let (Some((x0, x1)), Some((z0, z1))) = (
            local(self.x - HALF - 1, self.x + HALF + 1, bx),
            local(self.z - HALF - 1, self.z + HALF + 1, bz),
        ) else {
            return;
        };
        chunk.fill_cuboid(x0, FLOOR_Y, z0, x1, FLOOR_Y + WALL, z1, self.barrier);
        if let (Some((x0, x1)), Some((z0, z1))) = (
            local(self.x - HALF, self.x + HALF, bx),
            local(self.z - HALF, self.z + HALF, bz),
        ) {
            chunk.fill_cuboid(x0, FLOOR_Y, z0, x1, FLOOR_Y, z1, self.floor);
            chunk.fill_cuboid(x0, FLOOR_Y + 1, z0, x1, FLOOR_Y + WALL, z1, 0);
        }
    }
}

struct Lobby;
impl Plugin for Lobby {
    fn new() -> Self {
        Lobby
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "lobby".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec![],
            description: "Void lobby with a compass menu of the modules".into(),
            dependencies: vec![],
            // None needed: plugin messages and events take no permission, and Pumpkin skips a
            // plugin whose permissions nobody approved, with no terminal under systemd to do it.
            permissions: vec![],
        }
    }

    fn on_load(&self, context: Context) -> Result<()> {
        let world = context
            .get_server()
            .get_world_by_name("minecraft:overworld")
            .ok_or("overworld not found")?;
        let spawn = world.get_spawn_location().pos;
        let state = |name| resolve_block_state(name, &[]).ok_or("unknown block");
        let platform = Platform {
            x: spawn.x,
            z: spawn.z,
            floor: state("minecraft:stone")?,
            barrier: state("minecraft:barrier")?,
        };
        world.set_chunk_generator(GeneratorManager::register(platform));
        world.set_game_rule(GameRule::SpawnMobs, GameRuleValue::Bool(false));

        context.register_event_handler(
            MenuUpdate {
                channel: messages::menu_channel(),
            },
            EventPriority::Normal,
            true,
        )?;
        context.register_event_handler(Join, EventPriority::Normal, false)?;
        context.register_event_handler(UseItem, EventPriority::Normal, true)?;
        context.register_event_handler(Click, EventPriority::Normal, true)?;
        context.register_event_handler(NoDrop, EventPriority::Normal, true)?;
        context.register_event_handler(NoSwap, EventPriority::Normal, true)?;
        Ok(())
    }
}

pumpkin_plugin_api::register_plugin!(Lobby);

#[cfg(test)]
mod tests {
    #[test]
    fn the_menu_says_how_a_module_does() {
        let entry = |state: &str| super::MenuEntry {
            name: "smp".into(),
            label: "SMP".into(),
            icon: "grass_block".into(),
            state: state.into(),
            players: 3,
        };
        assert_eq!(super::status(&entry("open")), "3 playing");
        assert_eq!(super::status(&entry("full")), "Full, 3 playing");
        assert_eq!(super::status(&entry("offline")), "Not running right now");
    }

    #[test]
    fn connect_is_two_java_strings() {
        assert_eq!(super::connect("smp"), b"\x00\x07Connect\x00\x03smp");
    }
}
