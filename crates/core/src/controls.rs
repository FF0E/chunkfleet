//! Controls: what the owner can do with a running server, or with a player on it. The core describes the
//! controls of each server with the same fields as settings, the panel draws them, and one route runs
//! them, so neither the panel nor the route knows a module by name.
//!
//! Who does the work depends on what a control is about. Anything done to players goes through Velocity,
//! which knows where everyone is and works the same for every server program. What belongs to one server,
//! such as saving its world, goes through its management protocol, which Folia does not support. The
//! module's own controls, such as starting a match, come with the bridge for game servers in stage two
//! and join the same list.

use crate::app::App;
use crate::fields::{Field, Kind};
use crate::modules::Manifest;
use messages::agent::{Platform, RequestKind};
use messages::bridge::{Action, OnlinePlayer};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    /// The server as a whole.
    Instance,
    /// One player on it.
    Player,
}

#[derive(Debug, Clone, Serialize)]
pub struct Control {
    pub name: &'static str,
    pub label: &'static str,
    pub on: On,
    /// Controls of one group share a menu, under this name.
    pub group: Option<&'static str>,
    /// What it asks for first.
    pub fields: Vec<Field>,
    /// What the panel says before it goes ahead.
    pub confirm: Option<&'static str>,
    /// It takes something away, such as a player's connection.
    pub danger: bool,
}

/// How a server does, which decides what can be done with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runs {
    /// Switched off.
    Off,
    /// Switched on, and not ready: it starts, stops, or failed to start.
    NotReady,
    Ready,
}

/// The controls of a server that runs this module, for how it does right now. `lobby`: players join there.
pub fn of(m: &Manifest, lobby: bool, runs: Runs) -> Vec<Control> {
    let platform = m.platform();
    let velocity = platform == Some(Platform::Velocity);
    // Vanilla's management protocol; Pumpkin has a part of it, and Folia answers every call with an error.
    let vanilla = matches!(
        platform,
        Some(Platform::Paper | Platform::Fabric | Platform::Forge | Platform::Neoforge)
    );
    let control = |on, name, label, fields| Control {
        name,
        label,
        on,
        group: None,
        fields,
        confirm: None,
        danger: false,
    };
    let on_server = |name, label, fields| control(On::Instance, name, label, fields);
    let on_player = |name, label, fields| control(On::Player, name, label, fields);
    let message = || vec![Field::new("text", "Message", Kind::Text).required()];
    let someone = || vec![Field::new("name", "Player name", Kind::Text).required()];

    if runs == Runs::Off {
        return vec![on_server("start", "Switch on", vec![])];
    }
    let mut out = Vec::new();
    if runs == Runs::Ready {
        if !velocity {
            let players = Field::new("players", "Players", Kind::Players).required();
            out.push(on_server("bring", "Bring players here", vec![players]));
        }
        out.push(on_server("message", "Message everyone", message()));
        if velocity {
            let line = Field::new("line", "Command", Kind::Text).required();
            let help = "Velocity's own commands and its plugins', such as: lpv user Steve parent add admin";
            out.push(on_server("command", "Run a command", vec![line.help(help)]));
        }
        if vanilla || platform == Some(Platform::Pumpkin) {
            out.push(on_server("save", "Save the world", vec![]));
        }
        if vanilla {
            let allowlist = |name, label, fields| Control {
                group: Some("Allowlist"),
                ..on_server(name, label, fields)
            };
            out.push(allowlist("allowlist", "Show who is on it", vec![]));
            out.push(allowlist("allowlist_add", "Add a player", someone()));
            out.push(allowlist("allowlist_remove", "Remove a player", someone()));
        }
    }
    out.push(Control {
        confirm: Some(if velocity {
            "Every player is disconnected and can join again within seconds."
        } else {
            "Its players go to the lobby. It saves, stops, and starts again with the current settings and version."
        }),
        ..on_server("restart", "Restart", vec![])
    });
    out.push(Control {
        confirm: Some(if velocity {
            "Every player is disconnected, and nobody can join: Velocity is the one way in."
        } else {
            "Its players go to the lobby. It saves and stops, and its folder stays as it is."
        }),
        danger: true,
        ..on_server("stop", "Switch off", vec![])
    });
    if runs != Runs::Ready {
        return out;
    }

    out.push(on_player("tell", "Message", message()));
    if !lobby {
        out.push(on_player("lobby", "Send to the lobby", vec![]));
    }
    let server = Field::new("to", "Server", Kind::Instance).required();
    out.push(on_player("move", "Move to another server", vec![server]));
    if vanilla {
        out.push(on_player("op_add", "Make an operator", vec![]));
        out.push(on_player("op_remove", "Remove as operator", vec![]));
    }
    let reason = Field::new("reason", "Reason", Kind::Text).help("The player sees it. It may stay empty.");
    out.push(Control {
        danger: true,
        ..on_player("kick", "Kick from the network", vec![reason])
    });
    out
}

/// Runs a control after checking its inputs against its own description, and answers with what the panel
/// should say, if anything. `controls` are those the server offers right now, and `velocity` says that it is
/// the proxy itself.
pub async fn run(
    app: &App,
    instance: Uuid,
    velocity: bool,
    controls: &[Control],
    name: &str,
    player: Option<Uuid>,
    inputs: &BTreeMap<String, String>,
) -> Result<String, String> {
    let control = controls
        .iter()
        .find(|c| c.name == name)
        .ok_or("this cannot be done with the server right now")?;
    let mut values = BTreeMap::new();
    for f in &control.fields {
        let given = inputs.get(&f.name).map(String::as_str).unwrap_or("");
        values.insert(f.name.as_str(), f.check(given)?);
    }
    let input = |name: &str| values.get(name).cloned().unwrap_or_default();
    let ids = |name: &str| {
        input(name)
            .split(',')
            .filter_map(|id| id.parse::<Uuid>().ok())
            .collect::<Vec<_>>()
    };
    let online = app.game.snapshot().await.online;
    let target = match control.on {
        On::Instance => None,
        On::Player => Some(
            online
                .iter()
                .find(|p| Some(p.id) == player)
                .ok_or("that player is no longer online")?,
        ),
    };
    let them = target.map(|p| vec![p.id]).unwrap_or_default();
    let act = |action, players, to, text| app.game.act(action, players, to, text);
    let said = match name {
        "bring" => act(Action::Move, ids("players"), Some(instance), String::new()).await?,
        "message" => act(Action::Message, vec![], (!velocity).then_some(instance), input("text")).await?,
        "tell" => act(Action::Message, them, None, input("text")).await?,
        "lobby" => act(Action::Lobby, them, None, String::new()).await?,
        "move" => act(Action::Move, them, ids("to").first().copied(), String::new()).await?,
        "kick" => act(Action::Kick, them, None, input("reason")).await?,
        "command" => app.game.command(instance, input("line")).await?,
        "save" => manage(app, instance, "minecraft:server/save", json!([true])).await?,
        "allowlist" => on_the_allowlist(&ask(app, instance, "minecraft:allowlist", json!([])).await?),
        "allowlist_add" => {
            let who = account(app, &online, &input("name")).await?;
            manage(app, instance, "minecraft:allowlist/add", json!([[who]])).await?
        }
        "allowlist_remove" => {
            // An account that was renamed or deleted is still on the list under its old name.
            let who = account(app, &online, &input("name"))
                .await
                .unwrap_or_else(|_| json!({"name": input("name")}));
            manage(app, instance, "minecraft:allowlist/remove", json!([[who]])).await?
        }
        "op_add" => {
            let operator = json!({"player": profile(target), "permissionLevel": 4, "bypassesPlayerLimit": false});
            manage(app, instance, "minecraft:operators/add", json!([[operator]])).await?
        }
        "op_remove" => manage(app, instance, "minecraft:operators/remove", json!([[profile(target)]])).await?,
        // Part of the list, like every start and stop: the agent makes the node match it.
        "restart" => {
            change(
                app,
                "UPDATE modules SET restart = restart + 1 WHERE instance = $1",
                instance,
            )
            .await?
        }
        "stop" => {
            change(
                app,
                "UPDATE modules SET switched_on = FALSE WHERE instance = $1",
                instance,
            )
            .await?
        }
        "start" => {
            change(
                app,
                "UPDATE modules SET switched_on = TRUE WHERE instance = $1",
                instance,
            )
            .await?
        }
        other => return Err(format!("the control {other} does nothing yet")),
    };
    let who = target.map(|p| p.name.as_str()).unwrap_or("everyone");
    tracing::info!("control {name} on {instance} ({who})");
    Ok(said)
}

/// The names on a server's allowlist, as a sentence.
fn on_the_allowlist(players: &Value) -> String {
    let mut names: Vec<&str> = players
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["name"].as_str())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    match names.len() {
        0 => "Nobody is on the allowlist.".to_string(),
        n => format!("{n} on the allowlist: {}.", names.join(", ")),
    }
}

fn profile(player: Option<&OnlinePlayer>) -> Value {
    player
        .map(|p| json!({"id": p.id, "name": p.name}))
        .unwrap_or(Value::Null)
}

/// One of the standard calls of a server's management protocol, through the agent on its node, with what the
/// server answered.
async fn ask(app: &App, instance: Uuid, method: &str, params: Value) -> Result<Value, String> {
    let node = app.node_of(instance).ok_or("no node reports this server")?;
    let kind = RequestKind::Action {
        method: method.into(),
        params,
    };
    let answer = app.ask(node, instance, kind).await?;
    if answer.ok {
        Ok(answer.result)
    } else {
        Err(answer.result.as_str().unwrap_or("the server refused it").to_string())
    }
}

/// A call that changes something on the server and has nothing to say back.
async fn manage(app: &App, instance: Uuid, method: &str, params: Value) -> Result<String, String> {
    ask(app, instance, method, params).await.map(|_| String::new())
}

async fn change(app: &App, sql: &'static str, instance: Uuid) -> Result<String, String> {
    let done = sqlx::query(sql)
        .bind(instance)
        .execute(&app.pool)
        .await
        .map_err(|e| e.to_string())?;
    if done.rows_affected() == 0 {
        Err("no module owns this server any more".into())
    } else {
        Ok(String::new())
    }
}

/// The account behind a name. A server behind Velocity trusts the proxy and asks nobody, so it would make
/// up an ID for a name it has not seen, and the real player would stay off its lists.
async fn account(app: &App, online: &[OnlinePlayer], name: &str) -> Result<Value, String> {
    if let Some(p) = online.iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
        return Ok(profile(Some(p)));
    }
    if name.len() > 16 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("{name:?} is not a Minecraft name"));
    }
    let url = format!("https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}");
    let answer = app
        .store
        .http()
        .get(url)
        .send()
        .await
        .map_err(|_| "Mojang's account service does not answer; try again later".to_string())?;
    match answer.status().as_u16() {
        200 => {}
        404 => return Err(format!("there is no Minecraft account called {name}")),
        other => return Err(format!("Mojang's account service answered {other}; try again later")),
    }
    #[derive(serde::Deserialize)]
    struct Profile {
        id: Uuid,
        name: String,
    }
    let p: Profile = answer
        .json()
        .await
        .map_err(|_| "Mojang's account service sent an answer that cannot be read".to_string())?;
    Ok(json!({"id": p.id, "name": p.name}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(platform: &str, lobby: bool, runs: Runs) -> Vec<&'static str> {
        let bridge = if platform == "velocity" { "bridge = true\n" } else { "" };
        let text = format!(
            "name = \"x\"\nplatform = \"{platform}\"\nversion = \"1\"\nmemory = \"1G\"\nslots = 1\npersistent = true\n{bridge}"
        );
        let m = crate::modules::parse(&text).unwrap();
        of(&m, lobby, runs).iter().map(|c| c.name).collect()
    }

    #[test]
    fn every_server_offers_what_it_can_do() {
        // Players can be moved, messaged and kicked whatever their server runs.
        for platform in ["paper", "folia", "fabric", "pumpkin"] {
            let n = names(platform, false, Runs::Ready);
            let common = ["bring", "message", "tell", "lobby", "move", "kick", "restart", "stop"];
            assert!(common.iter().all(|c| n.contains(c)), "{platform}: {n:?}");
            assert_eq!(n.contains(&"save"), platform != "folia");
            assert_eq!(n.contains(&"op_add"), platform == "paper" || platform == "fabric");
            assert_eq!(n.contains(&"allowlist"), platform == "paper" || platform == "fabric");
        }
        assert!(
            !names("pumpkin", true, Runs::Ready).contains(&"lobby"),
            "a lobby sends nobody to the lobby"
        );
        let v = names("velocity", false, Runs::Ready);
        assert!(v.contains(&"command") && !v.contains(&"bring") && !v.contains(&"save"));
    }

    #[test]
    fn what_can_be_done_follows_how_the_server_does() {
        assert_eq!(names("paper", false, Runs::Off), ["start"]);
        assert_eq!(names("paper", false, Runs::NotReady), ["restart", "stop"]);
        assert!(!names("paper", false, Runs::Ready).contains(&"start"));
    }

    #[test]
    fn the_allowlist_reads_as_a_sentence() {
        let list = json!([{"id": "1", "name": "steve"}, {"id": "2", "name": "Alex"}]);
        assert_eq!(on_the_allowlist(&list), "2 on the allowlist: Alex, steve.");
        assert_eq!(on_the_allowlist(&json!([])), "Nobody is on the allowlist.");
    }

    #[test]
    fn mojang_writes_ids_without_hyphens() {
        assert_eq!(
            serde_json::from_str::<Uuid>("\"069a79f444e94726a5befca90e38aaf5\"").unwrap(),
            "069a79f4-44e9-4726-a5be-fca90e38aaf5".parse::<Uuid>().unwrap()
        );
    }
}
