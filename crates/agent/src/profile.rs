//! Platform profiles: how each server program is started and what the agent writes into its
//! copy. This is the only place that knows the differences between platforms, so game modules
//! contain no network settings and no secrets.
//!
//! `command` and `environment` run in the agent as root. `apply` runs in the helper as the
//! server's own user, because it reads and writes inside the instance folder.

use crate::paths::Paths;
use crate::props::{self, TomlValue};
use anyhow::{Context, Result, bail};
use messages::agent::{InstanceSpec, NodeSettings, Platform};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file name of the Paper or Folia launcher inside a prepared folder.
pub const LAUNCHER: &str = "launcher.jar";
/// Where the bridge goes in a server's folder.
pub const BRIDGE_JAR: &str = "plugins/bridge.jar";

/// What the profile writes, handed to the helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Params {
    pub platform: Platform,
    /// The address the server binds to.
    pub address: String,
    pub port: u16,
    /// The management interface's port and secret, on loopback. Velocity has none.
    pub management: Option<(u16, String)>,
    pub slots: u32,
    pub compression: bool,
    /// Written into a file only for programs that cannot read it from the environment.
    pub forwarding_secret: String,
    pub heap_mb: u64,
    /// The bridge jar in the store, copied into the folder at every start.
    pub bridge_jar: Option<PathBuf>,
}

/// Velocity is the one public entry point and listens on every address. Everything else
/// listens on the node's game address only.
pub fn bind_address(spec: &InstanceSpec, node: &NodeSettings) -> String {
    if spec.platform == Platform::Velocity {
        "0.0.0.0".to_string()
    } else {
        node.game_address.clone()
    }
}

/// Whether the time a management call takes says how the world does. It does on Minecraft's own server and
/// what is built on it without changing that. Folia has no single thread that runs the world and answers
/// no call, Pumpkin answers beside its ticks, and Velocity has no world.
pub fn ticks_can_be_asked(platform: Platform) -> bool {
    matches!(
        platform,
        Platform::Paper | Platform::Fabric | Platform::Forge | Platform::Neoforge
    )
}

/// Java's program inside an unpacked Java archive: `bin/java`, at the top or one folder down.
pub fn java_binary(paths: &Paths, sha256: &str) -> Result<PathBuf> {
    let root = paths.unpacked(sha256);
    let direct = root.join("bin/java");
    if direct.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Ok(direct);
    }
    for entry in std::fs::read_dir(&root).with_context(|| format!("Java {sha256} is not unpacked"))? {
        let candidate = entry?.path().join("bin/java");
        if candidate.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Ok(candidate);
        }
    }
    bail!("the Java archive {sha256} holds no bin/java")
}

/// The command line that starts the server.
pub fn command(spec: &InstanceSpec, paths: &Paths) -> Result<Vec<String>> {
    let java = || -> Result<String> {
        let sha = spec
            .java
            .as_deref()
            .with_context(|| format!("{} needs Java, and the list names none", spec.platform.name()))?;
        Ok(java_binary(paths, sha)?.display().to_string())
    };
    let jvm = |extra: &[String]| -> Result<Vec<String>> {
        let mut c = vec![
            java()?,
            format!("-Xms{}M", spec.heap_mb),
            format!("-Xmx{}M", spec.heap_mb),
        ];
        c.extend(spec.flags.iter().cloned());
        c.extend(extra.iter().cloned());
        Ok(c)
    };
    if !spec.start.is_empty() {
        // A start command from the module, such as Forge's argument files. A first word of
        // "java" means the pooled Java.
        let mut c = spec.start.clone();
        if c[0] == "java" {
            c[0] = java()?;
        }
        return Ok(c);
    }
    let software = paths.store_file(&spec.software).display().to_string();
    Ok(match spec.platform {
        Platform::Paper | Platform::Folia => {
            let prepared = paths.unpacked(&spec.software);
            jvm(&[
                format!("-DbundlerRepoDir={}", prepared.display()),
                "-jar".into(),
                prepared.join(LAUNCHER).display().to_string(),
                "--nogui".into(),
            ])?
        }
        Platform::Velocity => jvm(&["-jar".into(), software])?,
        Platform::Fabric => jvm(&["-jar".into(), software, "nogui".into()])?,
        Platform::Forge | Platform::Neoforge => {
            bail!("Forge and NeoForge start from the files in their zip: the module must set start")
        }
        Platform::Pumpkin => vec![software],
    })
}

/// The environment: settings for the bridge and the forwarding secret travel here and never on
/// the command line, which systemd shows to every local user.
pub fn environment(spec: &InstanceSpec, dir: &Path, node: &NodeSettings) -> Vec<(String, String)> {
    let mut env = vec![("HOME".to_string(), dir.display().to_string())];
    if spec.platform.uses_java() {
        // The C library keeps a pool of memory for every few threads, which Java's many threads fill and
        // never give back. Two pools keep what a server uses besides its heap small.
        env.push(("MALLOC_ARENA_MAX".to_string(), "2".to_string()));
    }
    let secret = match spec.platform {
        Platform::Paper | Platform::Folia => Some("PAPER_VELOCITY_SECRET"),
        Platform::Fabric => Some("FABRIC_PROXY_SECRET"),
        Platform::Velocity => Some("VELOCITY_FORWARDING_SECRET"),
        Platform::Forge | Platform::Neoforge | Platform::Pumpkin => None,
    };
    if let Some(name) = secret {
        env.push((name.to_string(), spec.forwarding_secret.clone()));
    }
    if let Some(b) = &spec.bridge {
        env.extend([
            ("BRIDGE_CORE_URL".to_string(), node.core.clone()),
            ("BRIDGE_TOKEN".to_string(), b.token.clone()),
            ("BRIDGE_INSTANCE".to_string(), spec.id.to_string()),
            ("BRIDGE_MODULE".to_string(), spec.module.clone()),
            ("BRIDGE_SLOTS".to_string(), spec.slots.to_string()),
            ("BRIDGE_NETWORK".to_string(), messages::NAME.to_string()),
        ]);
    }
    env
}

/// Writes the network settings into the copy. Runs in the helper, as the server's own user.
pub fn apply(p: &Params, dir: &Path) -> Result<()> {
    match p.platform {
        Platform::Paper | Platform::Folia => {
            vanilla(p, dir)?;
            let path = dir.join("config/paper-global.yml");
            let old = std::fs::read_to_string(&path).ok();
            std::fs::create_dir_all(dir.join("config"))?;
            std::fs::write(&path, props::paper_velocity(old.as_deref()))?;
        }
        Platform::Fabric => vanilla(p, dir)?,
        Platform::Forge | Platform::Neoforge => {
            vanilla(p, dir)?;
            std::fs::write(
                dir.join("user_jvm_args.txt"),
                format!("-Xms{0}M\n-Xmx{0}M\n", p.heap_mb),
            )?;
            // Proxy Compatible Forge reads the secret from its own file.
            let path = dir.join("config/pcf-common.toml");
            let old = std::fs::read_to_string(&path).unwrap_or_default();
            std::fs::create_dir_all(dir.join("config"))?;
            std::fs::write(
                &path,
                props::edit_toml(
                    &old,
                    &[(
                        "modernForwarding.forwardingSecret",
                        TomlValue::Str(p.forwarding_secret.clone()),
                    )],
                )?,
            )?;
        }
        Platform::Pumpkin => pumpkin(p, dir)?,
        Platform::Velocity => velocity(p, dir)?,
    }
    if let Some(jar) = &p.bridge_jar {
        std::fs::create_dir_all(dir.join("plugins"))?;
        let dest = dir.join(BRIDGE_JAR);
        let _ = std::fs::remove_file(&dest);
        std::fs::copy(jar, &dest).context("cannot put the bridge in place")?;
    }
    Ok(())
}

/// `server.properties` and `eula.txt`, as Paper, Folia, Fabric, Forge and NeoForge read them.
fn vanilla(p: &Params, dir: &Path) -> Result<()> {
    let path = dir.join("server.properties");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut pairs = vec![
        ("server-ip", p.address.clone()),
        ("server-port", p.port.to_string()),
        // Velocity checks accounts; the server trusts the forwarding secret instead.
        ("online-mode", "false".to_string()),
        (
            "network-compression-threshold",
            if p.compression { "256" } else { "-1" }.to_string(),
        ),
        ("max-players", p.slots.to_string()),
        ("enable-status", "true".to_string()),
        ("enable-rcon", "false".to_string()),
        ("prevent-proxy-connections", "false".to_string()),
    ];
    match &p.management {
        Some((port, secret)) => pairs.extend([
            ("management-server-enabled", "true".to_string()),
            ("management-server-host", "127.0.0.1".to_string()),
            ("management-server-port", port.to_string()),
            ("management-server-secret", secret.clone()),
            // Loopback only, so no TLS: the secret guards it.
            ("management-server-tls-enabled", "false".to_string()),
        ]),
        None => pairs.push(("management-server-enabled", "false".to_string())),
    }
    std::fs::write(&path, props::set_properties(&old, &pairs))?;
    std::fs::write(dir.join("eula.txt"), "eula=true\n")?;
    Ok(())
}

/// `pumpkin.toml`. Pumpkin falls back to its defaults without a word when this file is wrong:
/// port 25565 on every address with the proxy off. The agent therefore checks after every start
/// that the server listens where it was told to.
fn pumpkin(p: &Params, dir: &Path) -> Result<()> {
    let path = dir.join("pumpkin.toml");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    if p.forwarding_secret.is_empty() {
        bail!("Pumpkin refuses every login with an empty forwarding secret");
    }
    let mut edits = vec![
        (
            "networking.java.address",
            TomlValue::Str(format!("{}:{}", p.address, p.port)),
        ),
        ("networking.java.max_players", TomlValue::Int(i64::from(p.slots))),
        ("networking.java.compression.enabled", TomlValue::Bool(p.compression)),
        // Both switches must be on, or a join through Velocity fails. With them on, Pumpkin
        // ignores online_mode; it stays on in case the proxy is ever switched off by mistake.
        ("networking.proxy.enabled", TomlValue::Bool(true)),
        ("networking.proxy.velocity.enabled", TomlValue::Bool(true)),
        (
            "networking.proxy.velocity.secret",
            TomlValue::Str(p.forwarding_secret.clone()),
        ),
        ("networking.proxy.bungeecord.enabled", TomlValue::Bool(false)),
        // Bedrock is on by default and would let players in past Velocity.
        ("networking.bedrock.enabled", TomlValue::Bool(false)),
        ("networking.query.enabled", TomlValue::Bool(false)),
        ("networking.lan_broadcast.enabled", TomlValue::Bool(false)),
    ];
    match &p.management {
        Some((port, secret)) => edits.extend([
            ("networking.management.enabled", TomlValue::Bool(true)),
            (
                "networking.management.address",
                TomlValue::Str(format!("127.0.0.1:{port}")),
            ),
            ("networking.management.secret", TomlValue::Str(secret.clone())),
        ]),
        None => edits.push(("networking.management.enabled", TomlValue::Bool(false))),
    }
    std::fs::write(&path, props::edit_toml(&old, &edits)?)?;
    Ok(())
}

/// `velocity.toml`: the bind address and modern forwarding. The secret comes from the
/// environment. Servers are registered by the bridge, not in this file.
fn velocity(p: &Params, dir: &Path) -> Result<()> {
    let path = dir.join("velocity.toml");
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let edits = vec![
        // The version Velocity 4.4.1 writes. Without one, Velocity takes the file for an old one
        // and migrates it.
        ("config-version", TomlValue::StrIfMissing("2.9".into())),
        ("bind", TomlValue::Str(format!("{}:{}", p.address, p.port))),
        ("player-info-forwarding-mode", TomlValue::Str("modern".into())),
        ("show-max-players", TomlValue::Int(i64::from(p.slots))),
        // The bridge registers every server. Static servers would clash with it, and forced
        // hosts are checked against [servers] before the bridge runs, so Velocity would refuse
        // to start; without an explicit empty table it fills in its sample forced hosts.
        ("servers", TomlValue::EmptyTable),
        ("servers.try", TomlValue::StrList(vec![])),
        ("forced-hosts", TomlValue::EmptyTable),
    ];
    std::fs::write(&path, props::edit_toml(&old, &edits)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use messages::agent::BridgeSpec;
    use std::collections::BTreeMap;
    use uuid::Uuid;

    fn spec(platform: Platform) -> InstanceSpec {
        InstanceSpec {
            id: Uuid::nil(),
            module: "smp".into(),
            platform,
            persistent: true,
            restart: 0,
            memory_mb: 4096,
            heap_mb: 3072,
            cpu_weight: None,
            cpu_limit: None,
            java: None,
            software: "b".repeat(64),
            layers: vec![],
            zip: "c".repeat(64),
            files: vec![],
            render: vec![],
            managed: vec![],
            values: BTreeMap::new(),
            flags: vec!["-XX:+UseG1GC".into()],
            start: vec![],
            port: None,
            ports: vec![],
            slots: 50,
            forwarding_secret: "s3cr3t".into(),
            bridge: None,
            start_timeout: 300,
        }
    }

    fn node() -> NodeSettings {
        NodeSettings {
            game_address: "10.0.0.2".into(),
            port_min: 30000,
            port_max: 30999,
            compression: false,
            core: "https://core".into(),
        }
    }

    #[test]
    fn commands() {
        let paths = Paths::new("/tmp/agent-profile-test-none");
        assert_eq!(
            command(&spec(Platform::Pumpkin), &paths).unwrap(),
            vec![format!("/tmp/agent-profile-test-none/store/files/{}", "b".repeat(64))]
        );
        assert!(command(&spec(Platform::Paper), &paths).is_err(), "Paper without Java");
        assert!(command(&spec(Platform::Forge), &paths).is_err());
    }

    #[test]
    fn environments() {
        let mut s = spec(Platform::Velocity);
        s.bridge = Some(BridgeSpec {
            jar: "d".repeat(64),
            token: "t".into(),
        });
        let env = environment(&s, Path::new("/d"), &node());
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("VELOCITY_FORWARDING_SECRET"), Some("s3cr3t"));
        assert_eq!(get("BRIDGE_TOKEN"), Some("t"));
        assert_eq!(get("HOME"), Some("/d"));
        let pumpkin = environment(&spec(Platform::Pumpkin), Path::new("/d"), &node());
        assert!(
            !pumpkin.iter().any(|(_, v)| v == "s3cr3t"),
            "Pumpkin reads its secret from pumpkin.toml"
        );
        assert_eq!(bind_address(&spec(Platform::Velocity), &node()), "0.0.0.0");
        assert_eq!(bind_address(&spec(Platform::Paper), &node()), "10.0.0.2");
    }

    #[test]
    fn writes_files() {
        let dir = std::env::temp_dir().join(format!("agent-profile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = Params {
            platform: Platform::Paper,
            address: "10.0.0.2".into(),
            port: 30001,
            management: Some((30002, "x".repeat(40))),
            slots: 50,
            compression: false,
            forwarding_secret: "s".into(),
            heap_mb: 1024,
            bridge_jar: None,
        };
        apply(&p, &dir).unwrap();
        let props = std::fs::read_to_string(dir.join("server.properties")).unwrap();
        for line in [
            "server-ip=10.0.0.2",
            "server-port=30001",
            "online-mode=false",
            "network-compression-threshold=-1",
            "management-server-port=30002",
            "management-server-tls-enabled=false",
        ] {
            assert!(props.contains(line), "{line} missing in {props}");
        }
        assert!(
            std::fs::read_to_string(dir.join("config/paper-global.yml"))
                .unwrap()
                .contains("    enabled: true")
        );
        let pumpkin = Params {
            platform: Platform::Pumpkin,
            ..p.clone()
        };
        apply(&pumpkin, &dir).unwrap();
        let toml: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("pumpkin.toml"))
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(toml["networking"]["java"]["address"].as_str(), Some("10.0.0.2:30001"));
        assert_eq!(toml["networking"]["bedrock"]["enabled"].as_bool(), Some(false));
        assert_eq!(
            toml["networking"]["management"]["address"].as_str(),
            Some("127.0.0.1:30002")
        );
        let no_secret = Params {
            forwarding_secret: String::new(),
            ..pumpkin.clone()
        };
        assert!(apply(&no_secret, &dir).is_err());
        std::fs::write(dir.join("velocity.toml"), "online-mode = false\n[servers]\nlobby = \"127.0.0.1:1\"\ntry = [\"lobby\"]\n[forced-hosts]\n\"lobby.example.com\" = [\"lobby\"]\n").unwrap();
        apply(
            &Params {
                platform: Platform::Velocity,
                address: "0.0.0.0".into(),
                port: 25565,
                management: None,
                ..pumpkin
            },
            &dir,
        )
        .unwrap();
        let v: toml_edit::DocumentMut = std::fs::read_to_string(dir.join("velocity.toml"))
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(v["bind"].as_str(), Some("0.0.0.0:25565"));
        assert_eq!(v["online-mode"].as_bool(), Some(false), "the module's own keys stay");
        assert_eq!(v["config-version"].as_str(), Some("2.9"));
        assert_eq!(
            v["servers"].as_table().unwrap().len(),
            1,
            "only try is left in [servers]"
        );
        assert!(v["forced-hosts"].as_table().unwrap().is_empty());
    }
}
