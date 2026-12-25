//! The agent: one program on every node, run by systemd as root. It calls the core every two
//! seconds and makes the node match the complete list it receives: files, Java, instances.
//!
//! ```text
//! agent [run] [--root DIR]                run
//! agent enroll --core URL --token TOKEN   trade the install command's one time token for the node's own
//! agent version
//! ```

mod agent;
mod decide;
mod helper;
mod link;
mod listen;
mod metrics;
mod msmp;
mod paths;
mod profile;
mod props;
mod state;
mod store;
mod systemd;
mod ticks;
mod unpack;
mod users;

use anyhow::{Context, Result, bail};
use paths::Paths;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("run");
    if command == "helper" {
        std::process::exit(helper::main());
    }
    // ring rather than aws-lc-rs, which needs a C toolchain with cmake and would complicate the
    // static builds. rustls marks it deprecated for lacking post-quantum key exchange.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let result = match command {
        "run" | "--root" => run(&args),
        "enroll" => enroll(&args),
        "version" | "--version" => {
            println!(
                "{} agent {} (link version {})",
                messages::NAME,
                messages::BUILD,
                messages::agent::PROTOCOL
            );
            Ok(())
        }
        other => Err(anyhow::anyhow!(
            "unknown command {other:?}; see the top of crates/agent/src/main.rs"
        )),
    };
    if let Err(e) = result {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn run(args: &[String]) -> Result<()> {
    if !rustix::process::geteuid().is_root() {
        bail!("the agent runs as root, so it can start every server as a user of its own");
    }
    let paths = Paths::new(flag(args, "--root").map(Into::into).unwrap_or_else(Paths::default_root));
    let config = link::Config::load(&paths.config())?;
    agent::Agent::new(paths, config)?.run()
}

fn enroll(args: &[String]) -> Result<()> {
    let core = flag(args, "--core").context("--core URL is missing")?;
    let token = flag(args, "--token").context("--token is missing")?;
    let paths = Paths::new(flag(args, "--root").map(Into::into).unwrap_or_else(Paths::default_root));
    std::fs::create_dir_all(paths.agent())?;
    let node_token = link::Link::new().enroll(&core, &token, &metrics::facts())?;
    link::Config {
        core: core.trim_end_matches('/').to_string(),
        token: node_token,
    }
    .save(&paths.config())?;
    println!("This node is now known to the core at {core}.");
    Ok(())
}
