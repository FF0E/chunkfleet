//! The agent's calls to the core: the sync every two seconds, downloads from the store, and
//! enrolment with the one time token from the install command.

use anyhow::{Context, Result, anyhow, bail};
use messages::agent::{Facts, STATUS_UNSUPPORTED, Sync, SyncAnswer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::time::Duration;

/// The agent's configuration, written by the install script: the core address and the node's
/// own token. Root only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub core: String,
    pub token: String,
}

impl Config {
    pub fn load(path: &std::path::Path) -> Result<Config> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "cannot read {}: run the install command from the Nodes page first",
                path.display()
            )
        })?;
        serde_json::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        crate::state::write_private(path, &serde_json::to_vec_pretty(self)?)
    }
}

/// What a sync brought.
pub enum Outcome {
    Answer(SyncAnswer),
    /// The core refused the token: the node was removed in the panel.
    Refused,
    /// The core does not support this agent's link version.
    Unsupported(String),
}

pub struct Link {
    quick: ureq::Agent,
    slow: ureq::Agent,
}

impl Default for Link {
    fn default() -> Self {
        Self::new()
    }
}

impl Link {
    pub fn new() -> Link {
        let agent = |timeout: u64| -> ureq::Agent {
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(timeout)))
                .http_status_as_error(false)
                .user_agent(format!("{}-agent/{}", messages::NAME, env!("CARGO_PKG_VERSION")))
                .build()
                .into()
        };
        Link {
            quick: agent(10),
            slow: agent(30 * 60),
        }
    }

    pub fn sync(&self, config: &Config, report: &Sync) -> Result<Outcome> {
        let mut resp = self
            .quick
            .post(format!("{}/api/agent/sync", config.core.trim_end_matches('/')))
            .header("Authorization", format!("Bearer {}", config.token))
            .send_json(report)?;
        match resp.status().as_u16() {
            200 => Ok(Outcome::Answer(resp.body_mut().read_json()?)),
            401 | 403 => Ok(Outcome::Refused),
            STATUS_UNSUPPORTED => Ok(Outcome::Unsupported(error_text(&mut resp))),
            s => bail!("the core answered {s}: {}", error_text(&mut resp)),
        }
    }

    /// Downloads a store file into `out`, checking its SHA-256 on the way.
    pub fn download(&self, config: &Config, sha256: &str, out: &mut impl Write) -> Result<()> {
        let mut resp = self
            .slow
            .get(format!(
                "{}/api/agent/store/{sha256}",
                config.core.trim_end_matches('/')
            ))
            .header("Authorization", format!("Bearer {}", config.token))
            .call()?;
        if resp.status().as_u16() != 200 {
            bail!(
                "the core answered {} for the store file {sha256}: {}",
                resp.status(),
                error_text(&mut resp)
            );
        }
        let mut reader = resp.into_body().into_reader();
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        let got = hex::encode(hasher.finalize());
        if got != sha256 {
            bail!("the store file arrived with the SHA-256 {got}, not {sha256}");
        }
        Ok(())
    }

    /// Trades the one time token from the install command for the node's own token.
    pub fn enroll(&self, core: &str, token: &str, facts: &Facts) -> Result<String> {
        #[derive(Serialize)]
        struct Enroll<'a> {
            token: &'a str,
            protocol: u32,
            facts: &'a Facts,
        }
        #[derive(Deserialize)]
        struct Enrolled {
            token: String,
        }
        let mut resp = self
            .quick
            .post(format!("{}/api/agent/enroll", core.trim_end_matches('/')))
            .send_json(Enroll {
                token,
                protocol: messages::agent::PROTOCOL,
                facts,
            })?;
        if resp.status().as_u16() != 200 {
            bail!(
                "the core refused the install token ({}): {}",
                resp.status(),
                error_text(&mut resp)
            );
        }
        let e: Enrolled = resp
            .body_mut()
            .read_json()
            .map_err(|e| anyhow!("unreadable answer from the core: {e}"))?;
        Ok(e.token)
    }
}

/// The reason in an error answer from the core, which sends `{"error": "..."}`.
fn error_text(resp: &mut ureq::http::Response<ureq::Body>) -> String {
    let text = resp
        .body_mut()
        .with_config()
        .limit(4096)
        .read_to_string()
        .unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from))
        .unwrap_or_else(|| {
            if text.trim().is_empty() {
                "no reason given".into()
            } else {
                text.trim().chars().take(200).collect()
            }
        })
}
