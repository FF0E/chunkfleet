//! Small, careful edits of the configuration files the platform profiles write: they change the
//! keys the profile owns and keep everything else, comments included.

use anyhow::{Result, anyhow};
use toml_edit::{DocumentMut, Item, Table, value};

/// Sets `key=value` lines in a Java properties file such as `server.properties`, and adds the
/// keys it lacks at the end.
pub fn set_properties(text: &str, pairs: &[(&str, String)]) -> String {
    let mut done = vec![false; pairs.len()];
    let mut out = String::with_capacity(text.len() + 256);
    for line in text.lines() {
        let trimmed = line.trim_start();
        // A line that is a comment has no key.
        let comment = trimmed.starts_with('#') || trimmed.starts_with('!');
        let key = if comment {
            ""
        } else {
            trimmed.split(['=', ':']).next().unwrap_or("").trim()
        };
        match pairs.iter().position(|(k, _)| *k == key && !key.is_empty()) {
            Some(i) => {
                out.push_str(&format!("{}={}\n", pairs[i].0, escape(&pairs[i].1)));
                done[i] = true;
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    for (i, (k, v)) in pairs.iter().enumerate() {
        if !done[i] {
            out.push_str(&format!("{k}={}\n", escape(v)));
        }
    }
    out
}

/// Escapes what a properties file would misread in a value.
fn escape(v: &str) -> String {
    v.replace('\\', "\\\\").replace('\n', "\\n")
}

/// Switches Velocity forwarding on in Paper's `config/paper-global.yml`: `proxies.velocity`
/// with `enabled` and `online-mode` true. The secret comes from the environment
/// (`PAPER_VELOCITY_SECRET`). Paper writes this file in one fixed layout, which this edit
/// relies on; a missing file gets just the proxy section, and Paper fills in the rest.
pub fn paper_velocity(text: Option<&str>) -> String {
    const BLOCK: &str = "proxies:\n  velocity:\n    enabled: true\n    online-mode: true\n";
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
        return BLOCK.to_string();
    };
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let content = |l: &str| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let Some(proxies) = lines.iter().position(|l| *l == "proxies:") else {
        let mut out = text.trim_end().to_string();
        out.push('\n');
        out.push_str(BLOCK);
        return out;
    };
    // The proxies block runs until the next line with content at the left edge.
    let block_end = (proxies + 1..lines.len())
        .find(|&i| content(lines[i]) && indent(lines[i]) == 0)
        .unwrap_or(lines.len());
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    match (proxies + 1..block_end).find(|&i| lines[i] == "  velocity:") {
        None => {
            out.splice(
                proxies + 1..proxies + 1,
                ["  velocity:", "    enabled: true", "    online-mode: true"].map(String::from),
            );
        }
        Some(velocity) => {
            let v_end = (velocity + 1..block_end)
                .find(|&i| content(lines[i]) && indent(lines[i]) <= 2)
                .unwrap_or(block_end);
            let mut missing = Vec::new();
            for key in ["enabled", "online-mode"] {
                let prefix = format!("    {key}:");
                match (velocity + 1..v_end).find(|&i| lines[i].starts_with(&prefix)) {
                    Some(i) => out[i] = format!("{prefix} true"),
                    None => missing.push(format!("{prefix} true")),
                }
            }
            out.splice(velocity + 1..velocity + 1, missing);
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// One edit of a TOML file: the dotted path of a key and its new value.
pub enum TomlValue {
    Str(String),
    Int(i64),
    Bool(bool),
    StrList(Vec<String>),
    /// An empty table, replacing whatever the key held.
    EmptyTable,
    /// Sets the key only when the file lacks it.
    StrIfMissing(String),
}

/// Sets keys in a TOML document, creating the tables on the way, and keeps everything else.
pub fn edit_toml(text: &str, edits: &[(&str, TomlValue)]) -> Result<String> {
    let mut doc: DocumentMut = text.parse().map_err(|e| anyhow!("the file is not valid TOML: {e}"))?;
    for (path, v) in edits {
        let mut parts: Vec<&str> = path.split('.').collect();
        let key = parts.pop().ok_or_else(|| anyhow!("empty key"))?;
        let mut table: &mut Table = doc.as_table_mut();
        for p in parts {
            if !table.contains_key(p) || !table[p].is_table() {
                let mut t = Table::new();
                t.set_implicit(true);
                table.insert(p, Item::Table(t));
            }
            table = table[p].as_table_mut().expect("just made a table");
        }
        if let TomlValue::StrIfMissing(_) = v
            && table.contains_key(key)
        {
            continue;
        }
        table.insert(
            key,
            match v {
                TomlValue::EmptyTable => Item::Table(Table::new()),
                TomlValue::StrIfMissing(s) => value(s.as_str()),
                TomlValue::Str(s) => value(s.as_str()),
                TomlValue::Int(i) => value(*i),
                TomlValue::Bool(b) => value(*b),
                TomlValue::StrList(l) => {
                    let mut a = toml_edit::Array::new();
                    for s in l {
                        a.push(s.as_str());
                    }
                    value(a)
                }
            },
        );
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties() {
        let text = "#Minecraft server properties\nserver-ip=\nserver-port=25565\nmotd=A server\nonline-mode=true\n";
        let out = set_properties(
            text,
            &[
                ("server-ip", "10.0.0.2".into()),
                ("server-port", "30001".into()),
                ("online-mode", "false".into()),
                ("management-server-port", "30002".into()),
            ],
        );
        assert_eq!(
            out,
            "#Minecraft server properties\nserver-ip=10.0.0.2\nserver-port=30001\nmotd=A server\nonline-mode=false\nmanagement-server-port=30002\n"
        );
        assert_eq!(set_properties("", &[("eula", "true".into())]), "eula=true\n");
    }

    #[test]
    fn paper_global_missing() {
        assert_eq!(
            paper_velocity(None),
            "proxies:\n  velocity:\n    enabled: true\n    online-mode: true\n"
        );
    }

    #[test]
    fn paper_global_as_paper_writes_it() {
        let text = "_version: 31\nproxies:\n  bungee-cord:\n    online-mode: true\n  proxy-protocol: false\n  velocity:\n    enabled: false\n    online-mode: false\n    secret: ''\nscoreboards:\n  save-empty-scoreboard-teams: true\n";
        let want = "_version: 31\nproxies:\n  bungee-cord:\n    online-mode: true\n  proxy-protocol: false\n  velocity:\n    enabled: true\n    online-mode: true\n    secret: ''\nscoreboards:\n  save-empty-scoreboard-teams: true\n";
        assert_eq!(paper_velocity(Some(text)), want);
        // Twice is the same as once.
        assert_eq!(paper_velocity(Some(want)), want);
    }

    #[test]
    fn paper_global_partial() {
        let no_velocity = "proxies:\n  proxy-protocol: false\nmisc:\n  x: 1\n";
        assert_eq!(
            paper_velocity(Some(no_velocity)),
            "proxies:\n  velocity:\n    enabled: true\n    online-mode: true\n  proxy-protocol: false\nmisc:\n  x: 1\n"
        );
        let no_proxies = "# header\nmisc:\n  x: 1\n";
        assert_eq!(
            paper_velocity(Some(no_proxies)),
            "# header\nmisc:\n  x: 1\nproxies:\n  velocity:\n    enabled: true\n    online-mode: true\n"
        );
        let no_enabled = "proxies:\n  velocity:\n    secret: ''\n";
        assert_eq!(
            paper_velocity(Some(no_enabled)),
            "proxies:\n  velocity:\n    enabled: true\n    online-mode: true\n    secret: ''\n"
        );
    }

    #[test]
    fn toml_edits_keep_the_rest() {
        let text =
            "# Pumpkin\nseed = \"0\"\n\n[networking.java]\naddress = \"0.0.0.0:25565\" # default\nmotd = \"hi\"\n";
        let out = edit_toml(
            text,
            &[
                ("networking.java.address", TomlValue::Str("10.0.0.2:30001".into())),
                ("networking.proxy.velocity.enabled", TomlValue::Bool(true)),
                ("networking.java.max_players", TomlValue::Int(50)),
            ],
        )
        .unwrap();
        let doc: DocumentMut = out.parse().unwrap();
        assert_eq!(doc["networking"]["java"]["address"].as_str(), Some("10.0.0.2:30001"));
        assert_eq!(doc["networking"]["java"]["motd"].as_str(), Some("hi"));
        assert_eq!(doc["networking"]["proxy"]["velocity"]["enabled"].as_bool(), Some(true));
        assert_eq!(doc["networking"]["java"]["max_players"].as_integer(), Some(50));
        assert!(out.starts_with("# Pumpkin\nseed = \"0\""));
        assert!(edit_toml("not = [valid", &[]).is_err());
    }
}
