//! The resolver: a background task that pins and fetches what the active modules need. When a
//! version of a module is activated it resolves the platform version to one exact build and pins it;
//! then it fetches the server software and Java for every processor architecture of the nodes
//! that run the module, prepares Paper and Folia once, and fetches the files modules pin by
//! address and fingerprint. What it waits for or fails at becomes a notice.

use crate::app::App;
use crate::modules::{Manifest, platform_of};
use crate::software::{self, DEFAULT_JAVA, PaperBuild};
use anyhow::{Context, Result};
use messages::agent::{FileKind, Platform};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

/// The exact build a version of a module runs, chosen once when it is first activated.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pin {
    /// The software row's key; for Pumpkin the key without the architecture.
    pub key: String,
    /// Java's feature version; None for Pumpkin.
    pub java: Option<u32>,
    pub flags: Vec<String>,
    /// How the panel names the build, such as "paper 26.3 build 277".
    pub build: String,
    #[serde(default)]
    pub paper: Option<PaperBuild>,
    #[serde(default)]
    pub tag: Option<String>,
}

pub async fn run(app: Arc<App>) {
    loop {
        match once(&app).await {
            // While something is missing nothing is deleted, so that going back to the version before works at once.
            Ok(()) if app.resolving.lock().unwrap().is_empty() => {
                if let Err(e) = crate::cleanup::once(&app).await {
                    tracing::warn!("cleaning up the store: {e:#}");
                }
            }
            Ok(()) => {}
            Err(e) => tracing::warn!("resolver: {e:#}"),
        }
        tokio::select! {
            _ = app.resolve.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(60)) => {}
        }
    }
}

async fn once(app: &App) -> Result<()> {
    ensure_bridge(app).await?;
    let rows: Vec<(String, bool, String, serde_json::Value, Option<serde_json::Value>)> = sqlx::query_as(
        "SELECT m.name, m.layer, v.sha256, v.manifest, v.pinned FROM modules m JOIN module_versions v ON v.sha256 = m.active",
    )
    .fetch_all(&app.pool)
    .await?;
    let mut problems = BTreeMap::new();
    for (module, layer, sha, manifest, pinned) in rows {
        let m: Manifest = serde_json::from_value(manifest)?;
        for f in &m.files {
            if let Err(e) = app
                .store
                .download(&f.url, Some(&f.sha256), FileKind::File, 1 << 30)
                .await
            {
                problems.insert(
                    format!("{module}/{}", f.path),
                    format!("Cannot fetch {} for {module}: {e:#}", f.path),
                );
            }
        }
        if layer {
            continue;
        }
        let pin = match pinned.and_then(|p| serde_json::from_value::<Pin>(p).ok()) {
            Some(p) => p,
            None => match resolve_pin(app, &m).await {
                Ok(p) => {
                    sqlx::query("UPDATE module_versions SET pinned = $1 WHERE sha256 = $2")
                        .bind(serde_json::to_value(&p)?)
                        .bind(&sha)
                        .execute(&app.pool)
                        .await?;
                    tracing::info!("{module}: pinned {}", p.build);
                    p
                }
                Err(e) => {
                    problems.insert(
                        format!("{module}/pin"),
                        format!("Cannot find the server software for {module}: {e:#}"),
                    );
                    continue;
                }
            },
        };
        let archs: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT n.arch FROM nodes n WHERE n.arch IS NOT NULL AND (n.id IN (SELECT node FROM accepted_modules WHERE module = $1) OR n.id = (SELECT persistent_node FROM modules WHERE name = $1))",
        )
        .bind(&module)
        .fetch_all(&app.pool)
        .await?;
        for arch in archs {
            if let Err(e) = ensure_software(app, &m, &pin, &arch).await {
                problems.insert(
                    format!("{module}/{arch}"),
                    format!("Cannot fetch or prepare {} for {module} on {arch}: {e:#}", pin.build),
                );
            }
            if let Some(feature) = pin.java
                && let Err(e) = ensure_java(app, feature, &arch).await
            {
                problems.insert(
                    format!("java/{feature}/{arch}"),
                    format!("Cannot fetch Java {feature} for {arch}: {e:#}"),
                );
            }
        }
    }
    *app.resolving.lock().unwrap() = problems;
    Ok(())
}

/// Stores the bridge jar shipped inside the core, so agents fetch it like any other file.
async fn ensure_bridge(app: &App) -> Result<()> {
    if app.bridge_jar.lock().unwrap().is_some() {
        return Ok(());
    }
    let jar = crate::web::BRIDGE_JAR;
    if jar.is_empty() {
        app.resolving.lock().unwrap().insert(
            "bridge".into(),
            "This core was built without the bridge jar; build it with scripts/build.sh.".into(),
        );
        return Ok(());
    }
    let sha = app
        .store
        .put_bytes(jar, FileKind::File, "shipped with the core")
        .await?;
    *app.bridge_jar.lock().unwrap() = Some(sha);
    Ok(())
}

async fn resolve_pin(app: &App, m: &Manifest) -> Result<Pin> {
    let platform = m.platform().context("no platform")?;
    let version = m.version.clone().unwrap_or_default();
    let build = m.build.as_deref();
    let store = &app.store;
    Ok(match platform {
        Platform::Paper | Platform::Folia | Platform::Velocity => {
            let project = platform.name();
            let b = software::paper_build(store, project, &version, build).await?;
            Pin {
                key: format!("{project}/{version}/{}", b.build),
                java: Some(m.java.unwrap_or(b.java)),
                flags: if m.flags.is_empty() {
                    b.flags.clone()
                } else {
                    m.flags.clone()
                },
                build: format!("{project} {version} build {}", b.build),
                paper: Some(b),
                tag: None,
            }
        }
        Platform::Fabric => {
            let key = software::fabric_key(store, &version, build).await?;
            Pin {
                build: key.replace('/', " "),
                key,
                java: Some(m.java.unwrap_or(DEFAULT_JAVA)),
                flags: m.flags.clone(),
                paper: None,
                tag: None,
            }
        }
        Platform::Pumpkin => {
            // Pumpkin writes a build behind the version, as in 0.2.2+26.3-26.60.
            let version = build.map_or(version.clone(), |b| format!("{version}+{b}"));
            let tag = software::pumpkin_tag(store, &version).await?;
            Pin {
                key: format!("pumpkin/{tag}"),
                java: None,
                flags: vec![],
                build: format!("pumpkin {tag}"),
                paper: None,
                tag: Some(tag),
            }
        }
        Platform::Forge | Platform::Neoforge => Pin {
            key: String::new(),
            java: Some(m.java.unwrap_or(DEFAULT_JAVA)),
            flags: m.flags.clone(),
            build: format!("{} from the module's zip", platform.name()),
            paper: None,
            tag: None,
        },
    })
}

/// The software row's key for one architecture.
pub fn software_key(platform: Platform, pin: &Pin, arch: &str) -> Option<String> {
    match platform {
        Platform::Pumpkin => Some(format!("{}/{arch}", pin.key)),
        Platform::Forge | Platform::Neoforge => None,
        _ => Some(pin.key.clone()),
    }
}

pub async fn software_sha(app: &App, key: &str) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar::<_, Option<String>>("SELECT sha256 FROM software WHERE key = $1")
            .bind(key)
            .fetch_optional(&app.pool)
            .await?
            .flatten(),
    )
}

async fn set_software(app: &App, key: &str, sha: &str) -> Result<()> {
    sqlx::query("INSERT INTO software (key, sha256) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET sha256 = EXCLUDED.sha256, error = NULL, updated_at = now()")
        .bind(key)
        .bind(sha)
        .execute(&app.pool)
        .await?;
    Ok(())
}

async fn ensure_software(app: &App, m: &Manifest, pin: &Pin, arch: &str) -> Result<()> {
    let platform = m.platform.as_deref().and_then(platform_of).context("no platform")?;
    let Some(key) = software_key(platform, pin, arch) else {
        return Ok(());
    };
    if let Some(sha) = software_sha(app, &key).await?
        && app.store.has(&sha)
    {
        return Ok(());
    }
    let sha = match platform {
        Platform::Paper | Platform::Folia => {
            let b = pin.paper.as_ref().context("no pinned build")?;
            // The core runs the launcher with its own Java, for its own architecture.
            let java = ensure_java(app, pin.java.unwrap_or(DEFAULT_JAVA), std::env::consts::ARCH).await?;
            let home = software::java_home(&app.store, &app.config.data, &java).await?;
            tracing::info!("preparing {}", pin.build);
            software::prepare_paper(&app.store, &app.config.data, b, &home).await?
        }
        Platform::Velocity => software::plain(&app.store, pin.paper.as_ref().context("no pinned build")?).await?,
        Platform::Fabric => software::fabric(&app.store, &key).await?,
        Platform::Pumpkin => software::pumpkin(&app.store, pin.tag.as_deref().context("no tag")?, arch).await?,
        Platform::Forge | Platform::Neoforge => return Ok(()),
    };
    set_software(app, &key, &sha).await
}

async fn ensure_java(app: &App, feature: u32, arch: &str) -> Result<String> {
    let key = format!("java/{feature}/{arch}");
    if let Some(sha) = software_sha(app, &key).await?
        && app.store.has(&sha)
    {
        return Ok(sha);
    }
    let sha = software::java(&app.store, feature, arch).await?;
    set_software(app, &key, &sha).await?;
    Ok(sha)
}
