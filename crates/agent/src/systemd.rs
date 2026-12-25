//! Instances as transient systemd units, driven with `systemd-run` and `systemctl`.
//! Ported from the earlier project's `unit.go`.
//!
//! Instances belong to systemd and not to the agent, so the agent can crash, restart or be
//! updated without stopping a server. A unit that ends cleanly vanishes at once; one that
//! failed stays until `reset-failed`, so its result can still be read.

use anyhow::{Context, Result, anyhow, bail};
use messages::agent::{Exit, ExitKind};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use uuid::Uuid;

pub fn unit_name(id: Uuid) -> String {
    format!("mc-{id}.service")
}

/// The unit's description carries the restart number it started with, so an agent that
/// restarts can adopt the unit with it.
pub fn description(module: &str, id: Uuid, restart: u64) -> String {
    format!("{} instance {id} of {module} (restart {restart})", messages::NAME)
}

pub fn restart_from_description(description: &str) -> Option<u64> {
    let rest = description.rsplit_once("(restart ")?.1;
    rest.strip_suffix(')')?.parse().ok()
}

/// The unit ID back to the instance's UUID, for adoption.
pub fn id_from_unit(unit: &str) -> Option<Uuid> {
    unit.strip_prefix("mc-")?.strip_suffix(".service")?.parse().ok()
}

/// An instance's share of the processor: its weight while the processor is busy, against 100 for one
/// without, and the most it may ever use, in percent of one core.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cpu {
    pub weight: Option<u32>,
    pub limit: Option<u32>,
}

impl Cpu {
    /// As systemd's properties. An empty value takes a limit back.
    fn properties(self) -> [String; 3] {
        [
            format!("CPUWeight={}", self.weight.unwrap_or(100).clamp(1, 10000)),
            format!(
                "CPUQuota={}",
                self.limit.map(|l| format!("{}%", l.max(1))).unwrap_or_default()
            ),
            // A server at its limit pauses until the period ends. Systemd's 100 ms is two ticks, which
            // players feel; a fifth of that they do not.
            "CPUQuotaPeriodSec=20ms".to_string(),
        ]
    }
}

/// Changes the share of a running instance, which takes effect at once.
pub fn set_cpu(id: Uuid, cpu: Cpu) -> Result<()> {
    let mut args = vec!["set-property".to_string(), "--runtime".into(), unit_name(id)];
    args.extend(cpu.properties());
    run("systemctl", &args)
}

/// What `start` needs.
pub struct Start<'a> {
    pub id: Uuid,
    pub module: &'a str,
    pub restart: u64,
    /// The server's own user.
    pub user: &'a str,
    pub dir: &'a Path,
    pub env_file: &'a Path,
    pub memory_mb: u64,
    pub cpu: Cpu,
    pub persistent: bool,
    pub command: &'a [String],
}

/// The settings of an instance's unit. `MemoryMax` is the one necessary limit. Persistent
/// servers get restart settings, without which systemd would restart a server that crashes
/// during boot forever, and five minutes to save a large world before they are killed.
///
/// The fences keep a server to itself. It has its own user, so it cannot read what belongs to another
/// server. On top of that it can write nowhere but in its folder and a /tmp of its own, sees no process
/// of another user, sees nothing of /home and /root, and cannot become another user.
pub fn properties(s: &Start) -> Vec<String> {
    let mut props = vec![
        format!("MemoryMax={}M", s.memory_mb),
        "MemorySwapMax=0".to_string(),
        // A Java server that stops on SIGTERM exits with 143.
        "SuccessExitStatus=143".to_string(),
        format!("EnvironmentFile={}", s.env_file.display()),
        "ProtectSystem=strict".to_string(),
        format!("ReadWritePaths={}", s.dir.display()),
        "PrivateTmp=yes".to_string(),
        "ProtectProc=invisible".to_string(),
        "ProtectHome=yes".to_string(),
        "NoNewPrivileges=yes".to_string(),
    ];
    props.extend(s.cpu.properties());
    if s.persistent {
        props.extend(
            [
                "Restart=on-failure",
                "RestartSec=10",
                "StartLimitIntervalSec=600",
                "StartLimitBurst=5",
                "TimeoutStopSec=300",
            ]
            .map(String::from),
        );
    }
    props
}

/// Starts the server as a transient unit, as its own user, in its folder.
pub fn start(s: &Start) -> Result<()> {
    let name = unit_name(s.id);
    free_unit(&name)?;
    let mut args = vec![
        format!("--unit={name}"),
        format!("--description={}", description(s.module, s.id, s.restart)),
        "--service-type=exec".to_string(),
        "--quiet".to_string(),
        format!("--uid={}", s.user),
        format!("--gid={}", s.user),
        format!("--working-directory={}", s.dir.display()),
    ];
    for p in properties(s) {
        args.push(format!("--property={p}"));
    }
    args.push("--".to_string());
    // systemd would fill in $NAME from the environment.
    args.extend(s.command.iter().map(|a| a.replace('$', "$$")));
    run("systemd-run", &args)
}

/// Asks systemd to stop the unit: SIGTERM, on which servers save and exit, and SIGKILL after
/// the unit's stop timeout.
pub fn stop(id: Uuid) -> Result<()> {
    run("systemctl", &["stop".into(), "--no-block".into(), unit_name(id)])
}

pub fn reset_failed(id: Uuid) {
    let _ = run("systemctl", &["reset-failed".into(), unit_name(id)]);
}

/// The properties the agent reads for each instance on every loop.
pub const WATCH: &[&str] = &[
    "Id",
    "LoadState",
    "ActiveState",
    "SubState",
    "Result",
    "ExecMainCode",
    "ExecMainStatus",
    "ExecMainStartTimestamp",
    "NRestarts",
    "MainPID",
    "Description",
];

/// Reads properties of several units in one call. Units systemd does not know come back with
/// `LoadState=not-found`.
pub fn show(units: &[String], props: &[&str]) -> Result<HashMap<String, HashMap<String, String>>> {
    let mut out = HashMap::new();
    if units.is_empty() {
        return Ok(out);
    }
    let mut args = vec![
        "show".to_string(),
        "--timestamp=unix".to_string(),
        format!("--property={}", props.join(",")),
    ];
    args.extend(units.iter().cloned());
    let output = Command::new("systemctl")
        .args(&args)
        .output()
        .context("systemctl show")?;
    if !output.status.success() {
        bail!("systemctl show: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    for (i, block) in String::from_utf8_lossy(&output.stdout).split("\n\n").enumerate() {
        let mut st = HashMap::new();
        for line in block.lines() {
            if let Some((k, v)) = line.split_once('=') {
                st.insert(k.to_string(), v.to_string());
            }
        }
        if st.is_empty() {
            continue;
        }
        // systemctl answers in the order asked; Id names the unit for a loaded one.
        let key = units
            .get(i)
            .cloned()
            .unwrap_or_else(|| st.get("Id").cloned().unwrap_or_default());
        out.insert(key, st);
    }
    Ok(out)
}

/// Every instance unit systemd knows, for adoption after the agent restarted.
pub fn list_instance_units() -> Result<Vec<Uuid>> {
    let output = Command::new("systemctl")
        .args([
            "list-units",
            "--all",
            "--plain",
            "--no-legend",
            "--type=service",
            "mc-*",
        ])
        .output()
        .context("systemctl list-units")?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter_map(id_from_unit)
        .collect())
}

/// systemd refuses a transient unit whose name it still knows. A failed unit needs
/// reset-failed, after which systemd forgets it within moments.
fn free_unit(name: &str) -> Result<()> {
    let _ = run("systemctl", &["reset-failed".into(), name.into()]);
    for n in 0.. {
        let st = show(&[name.to_string()], &["LoadState", "ActiveState"])?;
        let st = st.get(name).cloned().unwrap_or_default();
        if st.get("LoadState").map(String::as_str) == Some("not-found") {
            return Ok(());
        }
        if !ended(st.get("ActiveState").map(String::as_str).unwrap_or("")) {
            bail!("{name} runs already");
        }
        if n == 50 {
            bail!("systemd still knows the unit {name}, so it cannot start again");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    unreachable!()
}

/// Whether a unit in this ActiveState runs no more.
pub fn ended(state: &str) -> bool {
    matches!(state, "inactive" | "failed" | "")
}

/// How a unit's server ended, from its properties.
pub fn exit_of(st: &HashMap<String, String>, at: i64) -> Exit {
    let status: i32 = st.get("ExecMainStatus").and_then(|s| s.parse().ok()).unwrap_or(0);
    let code = st.get("ExecMainCode").map(String::as_str).unwrap_or("0");
    let result = st.get("Result").map(String::as_str).unwrap_or("success");
    // How the main process ended, as waitid tells it: 1 exited, 2 killed, 3 dumped core.
    let mut detail = match code {
        "2" => format!("signal: {}", signal_name(status)),
        "3" => format!("signal: {} (core dumped)", signal_name(status)),
        _ => format!("exit status {status}"),
    };
    let kind = if result == "oom-kill" {
        detail.push_str(" (out of memory)");
        ExitKind::OutOfMemory
    } else if result == "success" {
        // systemd counts exit 0, the 143 of SuccessExitStatus and death by SIGTERM, SIGINT,
        // SIGHUP or SIGPIPE as success.
        ExitKind::Clean
    } else {
        ExitKind::Crash
    };
    Exit { at, kind, detail }
}

fn signal_name(n: i32) -> String {
    match n {
        1 => "hangup",
        2 => "interrupt",
        3 => "quit",
        4 => "illegal instruction",
        6 => "aborted",
        7 => "bus error",
        8 => "floating point exception",
        9 => "killed",
        11 => "segmentation fault",
        13 => "broken pipe",
        15 => "terminated",
        _ => return format!("signal {n}"),
    }
    .to_string()
}

/// Writes NAME=value lines the way systemd reads an EnvironmentFile=: in double quotes, with
/// \, ", ` and $ escaped. A line break cannot be passed that way, so it stops the start.
pub fn environment_file(env: &[(String, String)]) -> Result<String> {
    let mut out = String::new();
    for (name, value) in env {
        if value.contains(['\r', '\n']) {
            bail!("the environment variable {name} holds a line break, which systemd cannot pass on");
        }
        let escaped = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$");
        out.push_str(&format!("{name}=\"{escaped}\"\n"));
    }
    Ok(out)
}

fn run(program: &str, args: &[String]) -> Result<()> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("cannot run {program}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(anyhow!(
        "{program} {}: {}",
        args.first().map(String::as_str).unwrap_or(""),
        if said.is_empty() {
            output.status.to_string()
        } else {
            said
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_file_escapes() {
        let env = vec![
            ("HOME".to_string(), "/var/lib/x".to_string()),
            ("ODD".to_string(), r#"a "b" \c $HOME `d`"#.to_string()),
            ("EMPTY".to_string(), String::new()),
        ];
        let want = "HOME=\"/var/lib/x\"\nODD=\"a \\\"b\\\" \\\\c \\$HOME \\`d\\`\"\nEMPTY=\"\"\n";
        assert_eq!(environment_file(&env).unwrap(), want);
        assert!(environment_file(&[("A".into(), "one\ntwo".into())]).is_err());
    }

    #[test]
    fn exit_texts() {
        let st = |r: &str, c: &str, s: &str| -> HashMap<String, String> {
            [("Result", r), ("ExecMainCode", c), ("ExecMainStatus", s)]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let cases = [
            (st("exit-code", "1", "1"), "exit status 1", ExitKind::Crash),
            (st("signal", "2", "9"), "signal: killed", ExitKind::Crash),
            (
                st("oom-kill", "2", "9"),
                "signal: killed (out of memory)",
                ExitKind::OutOfMemory,
            ),
            (
                st("core-dump", "3", "6"),
                "signal: aborted (core dumped)",
                ExitKind::Crash,
            ),
            // A unit that ended cleanly is gone at once, and systemd answers with defaults.
            (st("success", "0", "0"), "exit status 0", ExitKind::Clean),
            (st("success", "1", "143"), "exit status 143", ExitKind::Clean),
        ];
        for (props, detail, kind) in cases {
            let e = exit_of(&props, 5);
            assert_eq!((e.detail.as_str(), e.kind), (detail, kind), "{props:?}");
        }
    }

    #[test]
    fn description_round_trip() {
        let id = Uuid::parse_str("3f9a1c2e-7b4d-4c1e-9a52-0d6e8f1b2a47").unwrap();
        let d = description("smp-paper", id, 7);
        assert_eq!(restart_from_description(&d), Some(7));
        assert_eq!(id_from_unit(&unit_name(id)), Some(id));
        assert_eq!(id_from_unit("mc-nonsense.service"), None);
    }

    #[test]
    fn unit_properties() {
        let id = Uuid::nil();
        let s = Start {
            id,
            module: "smp",
            restart: 0,
            user: "mc-00000000",
            dir: Path::new("/d"),
            env_file: Path::new("/e.env"),
            memory_mb: 4096,
            cpu: Cpu {
                weight: Some(50_000),
                limit: Some(150),
            },
            persistent: true,
            command: &[],
        };
        let p = properties(&s);
        for want in [
            "MemoryMax=4096M",
            "MemorySwapMax=0",
            "CPUWeight=10000",
            "CPUQuota=150%",
            "Restart=on-failure",
            "StartLimitBurst=5",
            "TimeoutStopSec=300",
            "EnvironmentFile=/e.env",
            "ProtectSystem=strict",
            "ReadWritePaths=/d",
        ] {
            assert!(p.contains(&want.to_string()), "no {want} in {p:?}");
        }
        let disposable = properties(&Start {
            persistent: false,
            cpu: Cpu::default(),
            ..s
        });
        assert!(!disposable.iter().any(|p| p.starts_with("Restart=")));
        // Without settings of its own a server has the normal weight, and an empty quota is no limit.
        assert!(disposable.contains(&"CPUWeight=100".to_string()) && disposable.contains(&"CPUQuota=".to_string()));
    }
}
