//! The shared base for our Pumpkin plugins: the server's link to the agent on its machine, through the agent's local
//! API as docs/local-api.md describes it. It reports the server's status, hands the plugin
//! the server's settings and the lobby's menu view live, and runs console lines from the panel as console commands.
//! On a drain it sends a game mode's players to the lobby, while the lobby itself reports no players at once, since it
//! has nowhere to send them.
//!
//! A game mode's plugin calls [`start`] in its `on_load`, the lobby's [`start_lobby`], and both list [`PERMISSIONS`]
//! in their metadata.
//!
//! The base never waits. Pumpkin's tick waits for a plugin that is busy when players click or use items, and a
//! plugin takes one call at a time, so a plugin that waits for an answer stalls the tick. The base starts each
//! request and looks at it once a tick from a task of its own, without blocking, and keeps one watch at a time, as
//! the Java base does.

mod http;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use pumpkin_plugin_api::events::{EventData, EventHandler, EventPriority, ServerLoadEvent};
use pumpkin_plugin_api::logging::{LogLevel, log};
use pumpkin_plugin_api::scheduler::SchedulerExt;
use pumpkin_plugin_api::server::CommandSender;
use pumpkin_plugin_api::{Context, Player, Result, Server};

use http::Request;

/// The permissions the base needs, for the plugin's metadata. The module's pumpkin.toml approves them in advance,
/// since Pumpkin started without a terminal skips a plugin whose permissions nobody approved.
pub const PERMISSIONS: [&str; 3] = ["http.outbound", "sys.env.AGENT_URL", "sys.env.AGENT_TOKEN"];

/// A server's settings by name. Secrets are in clear, so never log them.
pub type Settings = BTreeMap<String, String>;

/// The agent holds a watch for 15 s when nothing happens, so the base gives its answer 30 s once connected.
const WATCH: Duration = Duration::from_secs(30);
const POST: Duration = Duration::from_secs(5);
const STATUS_EVERY: Duration = Duration::from_secs(10);
/// The channel of BungeeCord's plugin messages, which Velocity takes while bungee-plugin-message-channel is on.
const CHANNEL: &str = "bungeecord:main";
/// Where a drain sends a game mode's players: the server name that stands for every lobby in Velocity.
const LOBBY: &str = "lobby";

thread_local! {
    // One thread runs the plugin, but Pumpkin may call into it again while it calls Pumpkin, so the state is never
    // borrowed across a call into Pumpkin.
    static BASE: RefCell<Base> = RefCell::new(Base::default());
}

/// Starts the base for a game mode, from its plugin's `on_load`: a drain sends the players to the lobby, as the base
/// does on Paper. A server started without AGENT_URL and AGENT_TOKEN, as outside the panel, runs as if the base were
/// not there.
pub fn start(context: &Context) -> Result<()> {
    begin(context, false)
}

/// Starts the base for the lobby, as [`start`] does for a game mode, except that a drain reports no players at once,
/// since the lobby has nowhere to send them, so the agent stops it without waiting.
pub fn start_lobby(context: &Context) -> Result<()> {
    begin(context, true)
}

fn begin(context: &Context, lobby: bool) -> Result<()> {
    let var = |name| std::env::var(name).ok().filter(|value: &String| !value.is_empty());
    let (Some(url), Some(token)) = (var("AGENT_URL"), var("AGENT_TOKEN")) else {
        log(LogLevel::Info, "No agent in the environment (AGENT_URL and AGENT_TOKEN), so the server runs without the panel.");
        return Ok(());
    };
    let Some((authority, prefix)) = address(&url) else {
        log(LogLevel::Warn, &format!("AGENT_URL is not an http:// address ({url}), so the server runs without the panel."));
        return Ok(());
    };
    BASE.with_borrow_mut(|base| {
        base.agent = Some(Rc::new(Agent { authority, prefix, token }));
        base.lobby = lobby;
    });
    context.register_event_handler(Loaded, EventPriority::Normal, false)?;
    context.schedule_repeating_task(1, 1, tick);
    Ok(())
}

/// Every setting of the server's component as the panel holds it now. They come with the agent's first answer, a
/// tick or two after the start, and there are none outside the panel.
pub fn settings() -> Settings {
    BASE.with_borrow(|base| base.settings.clone())
}

/// The game modes of the menu view, by order then name, as the agent last passed them: on a lobby only, and empty
/// until the first answer and outside the panel.
pub fn menu() -> Vec<Mode> {
    BASE.with_borrow(|base| base.menu.clone())
}

/// One game mode in the lobby's menu, from the menu view.
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    /// The component's name, the server name in Velocity that [`send`] takes.
    pub name: String,
    pub label: String,
    /// An item name such as grass_block; empty for none.
    pub icon: String,
    pub order: i64,
    /// open, starting, full or offline.
    pub state: String,
    pub players: u32,
}

/// Calls the listener with all settings when the agent's first answer brings them, and after every change.
pub fn on_settings(listener: impl Fn(&Settings) + 'static) {
    BASE.with_borrow_mut(|base| base.listeners.push(Rc::new(listener)));
}

/// Whether the server takes players now, by the plugin's rules; true at first. A full or draining server never does.
pub fn joinable(joinable: bool) {
    BASE.with_borrow_mut(|base| base.closed = !joinable);
}

/// Free text for the panel's instances page, such as "waiting" or "in game"; None for none.
pub fn phase(phase: Option<&str>) {
    BASE.with_borrow_mut(|base| base.phase = phase.map(str::to_owned));
}

/// Says the round is over: the phase becomes "done", and the server takes no one new. The panel then deletes an
/// instance of an on demand mode, once the drain has moved its players to the lobby.
pub fn done() {
    BASE.with_borrow_mut(|base| {
        base.phase = Some("done".into());
        base.closed = true;
    });
}

/// Sends the player to another server by its name in Velocity, such as "lobby" or a mode's component.
pub fn send(player: &Player, server: &str) {
    if let Some(java) = player.as_java() {
        java.send_custom_payload(CHANNEL, &connect(server));
    }
}

/// BungeeCord's Connect message: two Java `writeUTF` strings, each a big endian u16 length, then its bytes.
fn connect(server: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(11 + server.len());
    for part in ["Connect", server] {
        data.extend_from_slice(&(part.len() as u16).to_be_bytes());
        data.extend_from_slice(part.as_bytes());
    }
    data
}

struct Agent {
    authority: String,
    prefix: String,
    token: String,
}

impl Agent {
    fn request(&self, path: &str, json: Option<&[u8]>, first_byte: Duration) -> std::result::Result<Request, String> {
        Request::start(&self.authority, &format!("{}{path}", self.prefix), &self.token, json, first_byte)
    }
}

/// What the base reports, besides `ready`, which is true in every status it posts.
#[derive(PartialEq)]
struct Status {
    joinable: bool,
    players: u32,
    phase: Option<String>,
}

type Listener = Rc<dyn Fn(&Settings)>;

#[derive(Default)]
struct Base {
    agent: Option<Rc<Agent>>,
    settings: Settings,
    menu: Vec<Mode>,
    listeners: Vec<Listener>,
    ready: bool,
    closed: bool, // by the plugin's rules
    draining: bool,
    lobby: bool,                // started by start_lobby
    sent: BTreeSet<(u64, u64)>, // the players a drain sent to the lobby, by UUID
    phase: Option<String>,
    generation: u64,
    watch: Option<Request>,
    failures: u32,
    retry: Option<Instant>,
    post: Option<Request>,
    posted: Option<(Status, Instant)>,
}

/// What a step leaves to do once the state is no longer borrowed, since each of these calls into Pumpkin.
#[derive(Default)]
struct Work {
    log: Vec<(LogLevel, String)>,
    settings: Option<(Settings, Vec<Listener>)>,
    console: Vec<String>,
    drain: bool, // a game mode drains, so its players go to the lobby
}

/// The server has loaded and could take players, as Paper's ServerLoadEvent tells the Paper base.
struct Loaded;
impl EventHandler<ServerLoadEvent> for Loaded {
    fn handle(&self, _: Server, event: EventData<ServerLoadEvent>) -> EventData<ServerLoadEvent> {
        BASE.with_borrow_mut(|base| base.ready = true);
        event
    }
}

/// Runs every tick. It gathers the status inside Pumpkin's tick, so a server whose tick hangs falls silent, and the
/// agent reports it as not responding.
fn tick(server: Server) {
    let (players, max) = (server.get_player_count(), server.get_max_players());
    let work = BASE.with_borrow_mut(|base| base.step(players, max));
    for (level, message) in &work.log {
        log(*level, message);
    }
    if let Some((settings, listeners)) = &work.settings {
        listeners.iter().for_each(|listener| listener(settings));
    }
    for line in &work.console {
        server.execute_command(line, CommandSender::Console);
    }
    // Each player once, also one who joins during the drain. The agent stops the server once they are gone.
    if work.drain {
        for player in server.get_all_players() {
            let id = player.get_id();
            if BASE.with_borrow_mut(|base| base.sent.insert((id.high, id.low))) {
                send(&player, LOBBY);
            }
        }
    }
}

impl Base {
    fn step(&mut self, players: u32, max: u32) -> Work {
        let mut work = Work::default();
        let Some(agent) = self.agent.clone() else { return work };

        // The watch: asked again at once after an answer, and after a failure with the same gen once a wait is over.
        if let Some(result) = self.watch.as_mut().and_then(Request::poll) {
            self.watch = None;
            let news = result.and_then(|(code, body)| match code {
                200 => answer(&body).map(Some),
                204 => Ok(None), // nothing happened for 15 s
                _ => Err(format!("the agent answered {code}")),
            });
            match news {
                Ok(news) => {
                    if self.failures > 0 {
                        work.log.push((LogLevel::Info, "The agent's local API answers again.".into()));
                    }
                    self.failures = 0;
                    if let Some(news) = news {
                        self.take(news, &mut work);
                    }
                }
                Err(error) => self.failed(&error, &mut work),
            }
        }
        if self.watch.is_none() && self.retry.is_none_or(|at| Instant::now() >= at) {
            self.retry = None;
            match agent.request(&format!("/v1/watch?gen={}", self.generation), None, WATCH) {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => self.failed(&error, &mut work),
            }
        }

        // The status: every 10 s and at once when it changes, one post at a time, from the moment the server has
        // loaded. A lost one needs no retry, since the next follows within 10 s.
        if self.post.as_mut().and_then(Request::poll).is_some() {
            self.post = None;
        }
        if self.ready && self.post.is_none() {
            let now = Status {
                joinable: !self.closed && !self.draining && players < max,
                players: if self.draining && self.lobby { 0 } else { players },
                phase: self.phase.clone(),
            };
            if self.posted.as_ref().is_none_or(|(last, at)| *last != now || at.elapsed() >= STATUS_EVERY) {
                self.post = agent.request("/v1/status", Some(status_json(&now).as_bytes()), POST).ok();
                self.posted = Some((now, Instant::now()));
            }
        }
        work.drain = self.draining && !self.lobby;
        work
    }

    /// Takes an answer's news: the settings when they changed, console lines to run, and the drain.
    fn take(&mut self, news: Answer, work: &mut Work) {
        if news.settings != self.settings {
            self.settings = news.settings;
            work.settings = Some((self.settings.clone(), self.listeners.clone()));
        }
        if let Some(menu) = news.menu {
            self.menu = menu;
        }
        work.console = news.console;
        // On the lobby the players stay, but the status says none, so the agent stops it without waiting for them.
        self.draining |= news.drain;
        self.generation = news.generation;
    }

    /// After a failed watch (no connection, a timeout, a 401 or a 5xx) the server runs on with its last settings.
    fn failed(&mut self, error: &str, work: &mut Work) {
        self.failures += 1;
        let random = (wasip2::random::insecure::get_insecure_random_u64() >> 11) as f64 / (1u64 << 53) as f64;
        let wait = backoff(self.failures, random);
        self.retry = Some(Instant::now() + wait);
        let message = format!("The agent's local API did not answer the watch ({error}); asking again in {} ms.", wait.as_millis());
        work.log.push((LogLevel::Warn, message));
    }
}

/// The wait after the nth failed watch in a row: a random time between half and all of a span that doubles from 1 s
/// up to 60 s, so bases never come back all at once. `random` is between 0 and 1.
fn backoff(failures: u32, random: f64) -> Duration {
    let span = (1000u64 << (failures.clamp(1, 7) - 1)).min(60_000);
    Duration::from_millis(span / 2 + (random * (span / 2) as f64) as u64)
}

/// One answer of the watch.
struct Answer {
    generation: u64,
    settings: Settings,
    drain: bool,
    console: Vec<String>,
    menu: Option<Vec<Mode>>,
}

/// Reads an answer of the watch. Fields the base does not know are skipped, and those left out are empty.
fn answer(body: &[u8]) -> std::result::Result<Answer, String> {
    let json: serde_json::Value = serde_json::from_slice(body).map_err(|e| format!("an answer that is not JSON: {e}"))?;
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    Ok(Answer {
        generation: json["gen"].as_u64().ok_or("an answer without a gen")?,
        settings: json["settings"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), text(v)?))).collect(),
        drain: json["drain"].as_bool().unwrap_or(false),
        console: json["console"].as_array().into_iter().flatten().filter_map(text).collect(),
        menu: json["menu"]["modes"].as_array().map(|modes| modes.iter().map(mode).collect()),
    })
}

fn mode(json: &serde_json::Value) -> Mode {
    let text = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
    Mode {
        name: text("name"),
        label: text("label"),
        icon: text("icon"),
        order: json["order"].as_i64().unwrap_or(0),
        state: text("state"),
        players: json["players"].as_u64().unwrap_or(0) as u32,
    }
}

fn status_json(status: &Status) -> String {
    let mut json = serde_json::json!({"ready": true, "joinable": status.joinable, "players": status.players});
    if let Some(phase) = &status.phase {
        json["phase"] = phase.as_str().into();
    }
    json.to_string()
}

/// The address and path of AGENT_URL, such as http://127.0.0.1:30065, which has no path.
fn address(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
    (!authority.is_empty()).then(|| (authority.to_owned(), path.trim_end_matches('/').to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_from_one_second_up_to_a_minute() {
        let spans = [1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000];
        for (n, span) in (1..).zip(spans) {
            assert_eq!(backoff(n, 0.0), Duration::from_millis(span / 2), "shortest wait after failure {n}");
            let longest = backoff(n, 0.999_999).as_millis() as u64;
            assert!(longest < span && longest > span * 99 / 100, "longest wait after failure {n}: {longest}");
        }
        assert_eq!(backoff(500, 0.0), Duration::from_secs(30), "many failures in a row");
    }

    #[test]
    fn answers_keep_what_the_base_needs() {
        let news = answer(br#"{"gen":7,"settings":{"motd":"Hello","max-players":"20"},"drain":false,"console":["list","say hi"],"later":1}"#).unwrap();
        assert_eq!(news.generation, 7);
        assert_eq!(news.settings, Settings::from([("max-players".into(), "20".into()), ("motd".into(), "Hello".into())]));
        assert!(!news.drain);
        assert_eq!(news.console, ["list", "say hi"]);
        assert_eq!(news.menu, None);
        let news = answer(br#"{"gen":8,"settings":{},"drain":true,"menu":{"modes":[{"name":"smp","label":"SMP","icon":"grass_block","order":-2,"state":"open","players":3}]}}"#).unwrap();
        assert!(news.drain && news.settings.is_empty() && news.console.is_empty());
        let smp = Mode { name: "smp".into(), label: "SMP".into(), icon: "grass_block".into(), order: -2, state: "open".into(), players: 3 };
        assert_eq!(news.menu, Some(vec![smp]));
        assert!(answer(br#"{"settings":{}}"#).is_err(), "an answer without a gen");
        assert!(answer(b"<html>").is_err());
    }

    #[test]
    fn statuses_have_the_agents_field_names() {
        let status = Status { joinable: false, players: 3, phase: None };
        assert_eq!(status_json(&status), r#"{"joinable":false,"players":3,"ready":true}"#);
        let status = Status { joinable: true, players: 0, phase: Some("waiting".into()) };
        assert_eq!(status_json(&status), r#"{"joinable":true,"phase":"waiting","players":0,"ready":true}"#);
    }

    #[test]
    fn agent_url_gives_the_address_and_path() {
        assert_eq!(address("http://127.0.0.1:30065"), Some(("127.0.0.1:30065".into(), "".into())));
        assert_eq!(address("http://127.0.0.1:30065/agent/"), Some(("127.0.0.1:30065".into(), "/agent".into())));
        assert_eq!(address("https://127.0.0.1:30065"), None);
        assert_eq!(address("http://"), None);
    }
}
