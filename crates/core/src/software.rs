//! The one place that knows how to talk to outside services: PaperMC's download service (Paper,
//! Folia, Velocity), Adoptium (Java), Fabric's meta service, and Pumpkin's releases. Also the
//! preparing of Paper and Folia: the file from PaperMC is only a launcher that downloads Mojang's
//! server and patches it on its first start, so the core runs it once in its patch only mode and
//! stores the prepared folder, which instances then start from, read only.

use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use messages::agent::FileKind;
use serde_json::Value;
use std::path::{Path, PathBuf};

const FILL: &str = "https://fill.papermc.io/v3/projects";
/// Java for Minecraft 26.x, where no service states it (Fabric, Forge, NeoForge).
pub const DEFAULT_JAVA: u32 = 25;
const MAX_DOWNLOAD: u64 = 1 << 30;

async fn json(store: &Store, url: &str) -> Result<Value> {
    let resp = store
        .http()
        .get(url)
        .send()
        .await
        .with_context(|| format!("cannot reach {url}"))?;
    if !resp.status().is_success() {
        bail!("{url} answered {}", resp.status());
    }
    resp.json()
        .await
        .with_context(|| format!("{url} sent something other than JSON"))
}

/// A build from PaperMC's service, pinned when a version of a module is activated.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaperBuild {
    pub build: u64,
    pub url: String,
    pub sha256: String,
    pub java: u32,
    pub flags: Vec<String>,
}

/// One build of a PaperMC project version: the one a module names, or the newest stable one. Of its own
/// accord the core takes only builds marked as stable: Paper 26.4.1, for one, has only alpha builds.
pub async fn paper_build(store: &Store, project: &str, version: &str, build: Option<&str>) -> Result<PaperBuild> {
    let of_version = format!("{FILL}/{project}/versions/{version}");
    let found = match build {
        Some(b) => json(store, &format!("{of_version}/builds/{b}"))
            .await
            .with_context(|| format!("{project} {version} has no build {b}"))?,
        None => json(store, &format!("{of_version}/builds"))
            .await?
            .as_array()
            .with_context(|| format!("{project} {version}: no list of builds"))?
            .iter()
            .filter(|b| b["channel"] == "STABLE")
            .max_by_key(|b| b["id"].as_u64().unwrap_or(0))
            .cloned()
            .with_context(|| format!("{project} {version} has no stable build yet"))?,
    };
    let dl = &found["downloads"]["server:default"];
    let info = json(store, &of_version).await?;
    Ok(PaperBuild {
        build: found["id"].as_u64().unwrap_or(0),
        url: dl["url"]
            .as_str()
            .context("a build without a download address")?
            .to_string(),
        sha256: dl["checksums"]["sha256"]
            .as_str()
            .context("a build without a SHA-256")?
            .to_string(),
        java: info["version"]["java"]["version"]["minimum"]
            .as_u64()
            .map(|v| v as u32)
            .unwrap_or(DEFAULT_JAVA),
        flags: info["version"]["java"]["flags"]["recommended"]
            .as_array()
            .map(|a| a.iter().filter_map(|f| f.as_str().map(String::from)).collect())
            .unwrap_or_default(),
    })
}

/// Adoptium's name for a processor architecture.
fn adoptium_arch(arch: &str) -> Result<&'static str> {
    match arch {
        "x86_64" => Ok("x64"),
        "aarch64" => Ok("aarch64"),
        other => bail!("no Java for the architecture {other}"),
    }
}

/// Downloads the newest Java runtime of a feature version for one architecture. Adoptium's service says which
/// one that is and what its fingerprint must be. When that service does not answer, as on 24 December 2026,
/// the same file comes from Adoptium's releases on GitHub, so a first install does not wait for it.
pub async fn java(store: &Store, feature: u32, arch: &str) -> Result<String> {
    let arch = adoptium_arch(arch)?;
    let first = match java_from_adoptium(store, feature, arch).await {
        Ok(sha) => return Ok(sha),
        Err(e) => e,
    };
    java_from_github(store, feature, arch)
        .await
        .map_err(|second| anyhow!("{first:#}; and from GitHub: {second:#}"))
}

async fn java_from_adoptium(store: &Store, feature: u32, arch: &str) -> Result<String> {
    let url = format!(
        "https://api.adoptium.net/v3/assets/latest/{feature}/hotspot?architecture={arch}&image_type=jre&os=linux&vendor=eclipse"
    );
    let list = json(store, &url).await?;
    let pkg = &list
        .get(0)
        .with_context(|| format!("Adoptium has no Java {feature} for {arch}"))?["binary"]["package"];
    let link = pkg["link"].as_str().context("no download address")?;
    let sha = pkg["checksum"].as_str().context("no checksum")?;
    store.download(link, Some(sha), FileKind::TarGz, MAX_DOWNLOAD).await
}

async fn java_from_github(store: &Store, feature: u32, arch: &str) -> Result<String> {
    // GitHub sends a download from "latest" on to the newest release, whose address names its tag. The file
    // asked for does not exist, and need not: the address it was sent to is the answer.
    let releases = format!("https://github.com/adoptium/temurin{feature}-binaries/releases");
    let probe = format!("{releases}/latest/download/tag");
    let sent_to = store
        .http()
        .get(&probe)
        .send()
        .await
        .with_context(|| format!("cannot reach {probe}"))?;
    let file = github_java(sent_to.url().as_str(), feature, arch)
        .with_context(|| format!("{probe} did not lead to a release of Java {feature}"))?;
    let sums = store
        .http()
        .get(format!("{file}.sha256.txt"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let sha = sums.split_whitespace().next().context("no checksum")?;
    store.download(&file, Some(sha), FileKind::TarGz, MAX_DOWNLOAD).await
}

/// The address of a Java runtime in the release an address such as `.../releases/download/jdk-25.0.1+8/tag`
/// lies in. Adoptium names the file after the tag, with an underscore for the plus.
fn github_java(sent_to: &str, feature: u32, arch: &str) -> Option<String> {
    let (release, _) = sent_to.rsplit_once('/')?;
    let tag = release.rsplit_once("/download/")?.1.replace("%2B", "+");
    let version = tag.strip_prefix("jdk-")?.replace('+', "_");
    let tag = tag.replace('+', "%2B");
    let releases = release.rsplit_once("/download/")?.0;
    Some(format!(
        "{releases}/download/{tag}/OpenJDK{feature}U-jre_{arch}_linux_hotspot_{version}.tar.gz"
    ))
}

/// The exact versions of Fabric for a Minecraft version, as the software's key `fabric/GAME/LOADER/INSTALLER`:
/// the loader and the installer the module names, or the newest stable ones.
pub async fn fabric_key(store: &Store, game: &str, build: Option<&str>) -> Result<String> {
    let mut named = build.unwrap_or_default().split_whitespace();
    let loader = match named.next() {
        Some(l) => l.to_string(),
        None => json(store, &format!("https://meta.fabricmc.net/v2/versions/loader/{game}"))
            .await?
            .as_array()
            .and_then(|a| a.iter().find(|l| l["loader"]["stable"] == true))
            .and_then(|l| l["loader"]["version"].as_str())
            .with_context(|| format!("Fabric has no stable loader for {game}"))?
            .to_string(),
    };
    let installer = match named.next() {
        Some(i) => i.to_string(),
        None => json(store, "https://meta.fabricmc.net/v2/versions/installer")
            .await?
            .as_array()
            .and_then(|a| a.iter().find(|i| i["stable"] == true))
            .and_then(|i| i["version"].as_str())
            .context("Fabric has no stable installer")?
            .to_string(),
    };
    Ok(format!("fabric/{game}/{loader}/{installer}"))
}

/// Fabric's server launcher by its key. Fabric publishes no fingerprint; the core keeps the one it computes.
pub async fn fabric(store: &Store, key: &str) -> Result<String> {
    let versions = key.strip_prefix("fabric/").context("not one of Fabric's keys")?;
    store
        .download(
            &format!("https://meta.fabricmc.net/v2/versions/loader/{versions}/server/jar"),
            None,
            FileKind::File,
            MAX_DOWNLOAD,
        )
        .await
}

/// Pumpkin's file name for a processor architecture.
fn pumpkin_asset(arch: &str) -> Result<&'static str> {
    match arch {
        "x86_64" => Ok("pumpkin-X64-Linux"),
        "aarch64" => Ok("pumpkin-ARM64-Linux"),
        other => bail!("Pumpkin has no build for {other}"),
    }
}

/// The full release tag of a Pumpkin version. A full tag such as `0.2.2+26.3-26.60` is used as it
/// is; a plain version is looked up in GitHub's release list, as Pumpkin's download page does.
pub async fn pumpkin_tag(store: &Store, version: &str) -> Result<String> {
    if version.contains('+') || version == "nightly" {
        return Ok(version.to_string());
    }
    let list = json(store, "https://api.github.com/repos/Pumpkin-MC/Pumpkin/releases?per_page=100").await.context("cannot read Pumpkin's releases from GitHub; a full release tag such as 0.2.2+26.3-26.60 in the module works without it")?;
    list.as_array()
        .and_then(|a| {
            a.iter()
                .filter_map(|r| r["tag_name"].as_str())
                .find(|t| t.split('+').next() == Some(version))
        })
        .map(String::from)
        .with_context(|| format!("Pumpkin has no release {version}"))
}

/// Downloads Pumpkin's program for one architecture.
pub async fn pumpkin(store: &Store, tag: &str, arch: &str) -> Result<String> {
    let url = format!(
        "https://github.com/Pumpkin-MC/Pumpkin/releases/download/{}/{}",
        tag.replace('+', "%2B"),
        pumpkin_asset(arch)?
    );
    store.download(&url, None, FileKind::Program, MAX_DOWNLOAD).await
}

/// Velocity's jar for a build.
pub async fn plain(store: &Store, b: &PaperBuild) -> Result<String> {
    store
        .download(&b.url, Some(&b.sha256), FileKind::File, MAX_DOWNLOAD)
        .await
}

/// Prepares Paper or Folia once: downloads the launcher, runs it in its patch only mode with the
/// core's own Java, and stores the folder as an archive. The launcher keeps the fixed name
/// `launcher.jar` inside it, which the agent's profile starts.
pub async fn prepare_paper(store: &Store, data: &Path, b: &PaperBuild, java_home: &Path) -> Result<String> {
    let launcher = store
        .download(&b.url, Some(&b.sha256), FileKind::File, MAX_DOWNLOAD)
        .await?;
    let work = data.join("work").join(format!("prepare-{}", b.sha256));
    let _ = tokio::fs::remove_dir_all(&work).await;
    tokio::fs::create_dir_all(&work).await?;
    tokio::fs::copy(store.path(&launcher), work.join("launcher.jar")).await?;
    let output = tokio::process::Command::new(java_home.join("bin/java"))
        .arg("-Dpaperclip.patchonly=true")
        .arg("-jar")
        .arg("launcher.jar")
        .current_dir(&work)
        .kill_on_drop(true)
        .output()
        .await
        .context("cannot run Java to prepare the server")?;
    if !output.status.success() {
        bail!("preparing failed: {}", reason(&output.stderr));
    }
    if !work.join("versions").is_dir() || !work.join("libraries").is_dir() {
        bail!("the launcher left no versions and libraries folders");
    }
    let archive = data.join("work").join(format!("prepared-{}.tar.gz", b.sha256));
    let (w, a) = (work.clone(), archive.clone());
    tokio::task::spawn_blocking(move || -> Result<()> {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(&a)?, flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        tar.follow_symlinks(false);
        tar.append_dir_all(".", &w)?;
        tar.into_inner()?.finish()?;
        Ok(())
    })
    .await??;
    let sha = store
        .put_file(&archive, FileKind::TarGz, &format!("prepared from {}", b.url))
        .await?;
    let _ = tokio::fs::remove_file(&archive).await;
    let _ = tokio::fs::remove_dir_all(&work).await;
    Ok(sha)
}

/// The line of a failed Java run that says what went wrong: its deepest "Caused by", else its first
/// exception, else its last line that is not part of a stack trace.
fn reason(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines
        .iter()
        .rev()
        .find(|l| l.starts_with("Caused by:"))
        .or_else(|| lines.iter().find(|l| l.contains("Exception") || l.contains("Error:")))
        .or_else(|| {
            lines
                .iter()
                .rev()
                .find(|l| !l.starts_with("at ") && !l.starts_with("..."))
        })
        .map(|l| l.to_string())
        .unwrap_or_else(|| "no message".to_string())
}

/// Unpacks a Java archive from the store for the core's own use, once, and returns its home.
pub async fn java_home(store: &Store, data: &Path, sha: &str) -> Result<PathBuf> {
    let dir = data.join("java").join(sha);
    if !dir.is_dir() {
        let tmp = data.join("java").join(format!(".part-{sha}"));
        let _ = tokio::fs::remove_dir_all(&tmp).await;
        tokio::fs::create_dir_all(&tmp).await?;
        let (src, t) = (store.path(sha), tmp.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(src)?));
            ar.set_preserve_permissions(true);
            ar.unpack(&t)?;
            Ok(())
        })
        .await??;
        tokio::fs::rename(&tmp, &dir).await?;
    }
    for entry in std::fs::read_dir(&dir)? {
        let p = entry?.path();
        if p.join("bin/java").is_file() {
            return Ok(p);
        }
    }
    if dir.join("bin/java").is_file() {
        return Ok(dir);
    }
    Err(anyhow!("the Java archive {sha} holds no bin/java"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn java_on_github_is_named_after_its_release() {
        let sent_to = "https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5.1+2/tag";
        let want = "https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5.1%2B2/OpenJDK25U-jre_x64_linux_hotspot_25.0.5.1_2.tar.gz";
        assert_eq!(super::github_java(sent_to, 25, "x64").as_deref(), Some(want));
        assert_eq!(
            super::github_java(&sent_to.replace('+', "%2B"), 25, "x64").as_deref(),
            Some(want)
        );
        let first = "https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25+36/tag";
        assert!(
            super::github_java(first, 25, "aarch64")
                .unwrap()
                .ends_with("/jdk-25%2B36/OpenJDK25U-jre_aarch64_linux_hotspot_25_36.tar.gz")
        );
        assert_eq!(
            super::github_java(
                "https://github.com/adoptium/temurin25-binaries/releases/latest",
                25,
                "x64"
            ),
            None
        );
    }

    #[test]
    fn reasons() {
        let trace = b"Exception in thread \"main\" java.lang.RuntimeException: x\n\tat a.b(c)\nCaused by: java.net.ConnectException: refused\n\tat d.e(f)\nCaused by: javax.net.ssl.SSLHandshakeException: PKIX path building failed\n\t... 29 more\n";
        assert_eq!(
            super::reason(trace),
            "Caused by: javax.net.ssl.SSLHandshakeException: PKIX path building failed"
        );
        assert_eq!(super::reason(b"plain failure\n"), "plain failure");
        assert_eq!(super::reason(b""), "no message");
    }
}
