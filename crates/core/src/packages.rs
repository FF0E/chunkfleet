//! Game mode packages: a zip with a game module and `gamemode.toml` at its top. Ported in spirit
//! from the earlier project's `module.go`: the description is read strictly, unknown keys are
//! refused so a misspelt one does not go unnoticed, and `persistent` has no default, so a
//! forgotten line can never turn an SMP into a disposable server and cost its world.

use anyhow::{Context, Result, anyhow, bail};
use messages::agent::{ExtraPort, Platform};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

pub const FILE: &str = "gamemode.toml";
/// A zip may unpack to at most this much, against zip bombs.
const MAX_UNPACKED: u64 = 4 << 30;
const MAX_ENTRIES: usize = 200_000;
/// Placeholders the agent fills itself.
pub const AGENT_VALUES: &[&str] = &["PORT", "ADDRESS", "INSTANCE_ID", "GAME_MODE", "SLOTS"];

/// `gamemode.toml` as written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    /// A shared layer: copied before a game module, never run by itself.
    #[serde(default)]
    pub layer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub order: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    #[serde(default)]
    pub slots: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistent: Option<bool>,
    #[serde(default)]
    pub bridge: bool,
    #[serde(default)]
    pub base: Vec<String>,
    #[serde(default)]
    pub render: Vec<String>,
    #[serde(default)]
    pub managed: Vec<String>,
    #[serde(default)]
    pub settings: BTreeMap<String, Setting>,
    #[serde(default)]
    pub files: Vec<Pinned>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap: Option<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub start: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_weight: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Extra ports such as `"VOICE/udp"`; the agent assigns them and fills `${PORT_VOICE}`.
    #[serde(default)]
    pub ports: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub label: String,
    /// A string, a whole number, or true or false, as in the config files; it reaches them as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<toml::Value>,
    #[serde(default)]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

impl Setting {
    pub fn default_text(&self) -> Option<String> {
        self.default.as_ref().map(|v| match v {
            toml::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }
}

/// A third party file the core fetches, so it need not be in the zip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pinned {
    pub path: String,
    pub url: String,
    pub sha256: String,
}

impl Manifest {
    pub fn platform(&self) -> Option<Platform> {
        self.platform.as_deref().and_then(platform_of)
    }

    pub fn persistent(&self) -> bool {
        self.persistent.unwrap_or(false)
    }

    pub fn memory_mb(&self) -> u64 {
        self.memory.as_deref().and_then(size_mb).unwrap_or(0)
    }

    /// Java's heap: the memory minus a reserve of a quarter, at least 512 MB, unless the package
    /// sets it. A 4 GB instance gets 3 GB, a 1 GB Velocity 512 MB.
    pub fn heap_mb(&self) -> u64 {
        if let Some(h) = self.heap.as_deref().and_then(size_mb) {
            return h;
        }
        let m = self.memory_mb();
        m.saturating_sub((m / 4).max(512)).max(128)
    }

    pub fn extra_ports(&self) -> Vec<ExtraPort> {
        self.ports
            .iter()
            .filter_map(|p| {
                let (name, proto) = p.split_once('/').unwrap_or((p, "tcp"));
                Some(ExtraPort { name: name.to_uppercase(), udp: proto.eq_ignore_ascii_case("udp") })
            })
            .collect()
    }
}

pub fn platform_of(s: &str) -> Option<Platform> {
    Some(match s {
        "paper" => Platform::Paper,
        "folia" => Platform::Folia,
        "fabric" => Platform::Fabric,
        "forge" => Platform::Forge,
        "neoforge" => Platform::Neoforge,
        "pumpkin" => Platform::Pumpkin,
        "velocity" => Platform::Velocity,
        _ => return None,
    })
}

/// "4G", "512M" or "2048" (MB) to MB.
pub fn size_mb(s: &str) -> Option<u64> {
    let s = s.trim();
    let (num, mult) = match s.chars().last()? {
        'G' | 'g' => (&s[..s.len() - 1], 1024),
        'M' | 'm' => (&s[..s.len() - 1], 1),
        _ => (s, 1),
    };
    num.trim().parse::<u64>().ok().map(|n| n * mult)
}

/// Names are lowercase words joined by hyphens.
pub fn valid_name(s: &str) -> bool {
    let ok_word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    s.len() <= 32 && s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && s.split('-').all(ok_word)
}

/// Settings are placeholders, so they are capital letters, digits and underscores.
pub fn valid_setting(s: &str) -> bool {
    s.len() <= 64 && s.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

pub fn is_local(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
}

pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Reads and checks a description.
pub fn parse(text: &str) -> Result<Manifest> {
    let m: Manifest = toml::from_str(text).map_err(|e| anyhow!("{FILE}: {e}"))?;
    check(&m)?;
    Ok(m)
}

fn check(m: &Manifest) -> Result<()> {
    if !valid_name(&m.name) {
        bail!("{FILE}: the name {:?} must be lowercase words joined by hyphens, at most 32 characters", m.name);
    }
    for p in m.render.iter().chain(&m.managed).chain(m.files.iter().map(|f| &f.path)) {
        if !is_local(p) {
            bail!("{FILE}: the path {p:?} would leave the instance folder");
        }
    }
    for f in &m.files {
        if !f.url.starts_with("https://") && !f.url.starts_with("http://") {
            bail!("{FILE}: the file {} needs an http or https address", f.path);
        }
        if !is_sha256(&f.sha256) {
            bail!("{FILE}: the file {} needs its SHA-256 as 64 lowercase hexadecimal digits", f.path);
        }
    }
    for (name, s) in &m.settings {
        if !valid_setting(name) {
            bail!("{FILE}: the setting {name} must be capital letters, digits and underscores, as its placeholder ${{{name}}} is");
        }
        if let Some(d) = &s.default
            && !matches!(d, toml::Value::String(_) | toml::Value::Integer(_) | toml::Value::Boolean(_))
        {
            bail!("{FILE}: the default of {name} must be a string, a whole number, true or false");
        }
    }
    for b in &m.base {
        if !valid_name(b) {
            bail!("{FILE}: the shared layer {b:?} is not a valid name");
        }
    }
    if m.layer {
        for (what, set) in [("platform", m.platform.is_some()), ("version", m.version.is_some()), ("memory", m.memory.is_some()), ("persistent", m.persistent.is_some())] {
            if set {
                bail!("{FILE}: a shared layer cannot run by itself, so it has no {what}");
            }
        }
        return Ok(());
    }
    let platform = m.platform.as_deref().context(format!("{FILE}: platform is missing: paper, folia, fabric, forge, neoforge, pumpkin or velocity"))?;
    let platform = platform_of(platform).with_context(|| format!("{FILE}: unknown platform {platform:?}: paper, folia, fabric, forge, neoforge, pumpkin or velocity"))?;
    if m.version.as_deref().is_none_or(|v| v.trim().is_empty()) {
        bail!("{FILE}: version is missing: Minecraft's version for the Java servers, the program's own for Velocity and Pumpkin");
    }
    if m.persistent.is_none() {
        bail!("{FILE}: persistent is missing: true keeps one folder for good, false starts every instance from a fresh copy");
    }
    let memory = m.memory.as_deref().context(format!("{FILE}: memory is missing, such as \"4G\""))?;
    match size_mb(memory) {
        Some(mb) if mb >= 256 => {}
        _ => bail!("{FILE}: memory {memory:?} must be at least 256M, written like \"4G\" or \"512M\""),
    }
    if let Some(h) = &m.heap
        && size_mb(h).is_none_or(|h| h >= m.memory_mb())
    {
        bail!("{FILE}: heap {h:?} must be below the memory");
    }
    if m.slots == 0 {
        bail!("{FILE}: slots is missing: how many players one instance can take");
    }
    if platform == Platform::Velocity && !m.bridge {
        bail!("{FILE}: Velocity always carries the bridge: set bridge = true");
    }
    if m.bridge && platform != Platform::Velocity {
        bail!("{FILE}: only Velocity has a bridge in stage one; the Paper bridge comes with the first minigame");
    }
    if matches!(platform, Platform::Forge | Platform::Neoforge) && m.start.is_empty() {
        bail!("{FILE}: Forge and NeoForge start from the files in their zip: set start, such as [\"java\", \"@user_jvm_args.txt\", \"@libraries/.../unix_args.txt\", \"nogui\"]");
    }
    for p in &m.ports {
        let (name, proto) = p.split_once('/').unwrap_or((p, "tcp"));
        if !valid_setting(&name.to_uppercase()) || !matches!(proto.to_lowercase().as_str(), "tcp" | "udp") {
            bail!("{FILE}: the extra port {p:?} must be written like \"VOICE/udp\"");
        }
    }
    Ok(())
}

/// What the core learns from an uploaded zip.
pub struct Inspected {
    pub manifest: Manifest,
    /// Placeholder names used in the files this zip holds and names in render.
    pub placeholders: BTreeSet<String>,
}

/// Checks a zip whole: the description at the top, no links, no entry outside its folder, a
/// bounded size, and the placeholders in the files it names.
pub fn inspect(path: &Path) -> Result<Inspected> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?).context("the file is not a zip")?;
    if zip.len() > MAX_ENTRIES {
        bail!("the zip holds more than {MAX_ENTRIES} entries");
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i)?;
        let name = e.name().map(|n| n.into_owned()).unwrap_or_default();
        if e.enclosed_name().is_none() {
            bail!("the zip entry {name:?} would land outside its folder");
        }
        if e.is_symlink() {
            bail!("the zip entry {name:?} is a link, and links are refused");
        }
        total += e.size();
    }
    if total > MAX_UNPACKED {
        bail!("the zip would unpack to more than {} GB", MAX_UNPACKED >> 30);
    }
    let text = read_entry(&mut zip, FILE).with_context(|| format!("the zip has no {FILE} at its top"))?;
    let manifest = parse(&text)?;
    let mut placeholders = BTreeSet::new();
    for rel in &manifest.render {
        if let Ok(text) = read_entry(&mut zip, rel) {
            placeholders.extend(names(&text));
        }
    }
    Ok(Inspected { manifest, placeholders })
}

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut e = zip.by_name(name.trim_start_matches("./"))?;
    let mut s = String::new();
    e.read_to_string(&mut s).with_context(|| format!("{name} is not a text file"))?;
    Ok(s)
}

/// Placeholder names (`${NAME}` with capital letters, digits and underscores) in a text.
pub fn names(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find("${") {
        rest = &rest[i + 2..];
        if let Some(end) = rest.find('}')
            && valid_setting(&rest[..end])
        {
            out.insert(rest[..end].to_string());
        }
    }
    out
}

/// The placeholders that have no setting, address or agent value behind them.
pub fn unbacked(placeholders: &BTreeSet<String>, declared: &BTreeSet<String>, network: &BTreeSet<String>, extra_ports: &[ExtraPort]) -> Vec<String> {
    placeholders
        .iter()
        .filter(|n| !declared.contains(*n) && !network.contains(*n) && !AGENT_VALUES.contains(&n.as_str()) && !extra_ports.iter().any(|p| format!("PORT_{}", p.name) == **n))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMP: &str = r#"
name       = "smp-paper"
label      = "SMP on Paper"
icon       = "grass_block"
order      = 1
platform   = "paper"
version    = "26.3"
memory     = "8G"
slots      = 50
persistent = true
bridge     = false
base       = ["common-paper"]
managed    = ["plugins/"]
"#;

    #[test]
    fn reads_the_designs_examples() {
        let m = parse(SMP).unwrap();
        assert_eq!((m.memory_mb(), m.heap_mb(), m.platform()), (8192, 6144, Some(Platform::Paper)));
        let v = parse("name = \"velocity\"\nplatform = \"velocity\"\nversion = \"4.4.1\"\nmemory = \"1G\"\nslots = 500\npersistent = true\nbridge = true\nport = 25565\ncpu_weight = 400\n").unwrap();
        assert_eq!(v.heap_mb(), 512);
        let bw = r#"
name = "bedwars"
platform = "paper"
version = "26.3"
memory = "4G"
slots = 16
persistent = false
render = ["plugins/BedWars/config.yml"]
ports = ["VOICE/udp"]
[settings.TEAM_SIZE]
label   = "Players per team"
default = "4"
[[files]]
path   = "plugins/WorldEdit.jar"
url    = "https://example.com/WorldEdit.jar"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
"#;
        let m = parse(bw).unwrap();
        assert_eq!(m.settings["TEAM_SIZE"].default_text().as_deref(), Some("4"));
        assert_eq!(m.extra_ports(), vec![ExtraPort { name: "VOICE".into(), udp: true }]);
    }

    #[test]
    fn refuses_mistakes() {
        let cases = [
            (SMP.replace("persistent = true", ""), "persistent is missing"),
            (SMP.replace("order      = 1", "ordre = 1"), "unknown field"),
            (SMP.replace("\"paper\"", "\"spigot\""), "unknown platform"),
            (SMP.replace("8G", "100M"), "at least 256M"),
            (SMP.replace("plugins/\"]", "../plugins/\"]"), "would leave"),
            (SMP.replace("bridge     = false", "bridge = true"), "only Velocity"),
            (SMP.replace("smp-paper", "SMP Paper"), "lowercase words"),
        ];
        for (text, want) in cases {
            let err = parse(&text).unwrap_err().to_string();
            assert!(err.contains(want), "{want:?} not in {err:?}");
        }
        assert!(parse("name = \"velocity\"\nplatform = \"velocity\"\nversion = \"4.4.1\"\nmemory = \"1G\"\nslots = 500\npersistent = true\n").unwrap_err().to_string().contains("always carries the bridge"));
        assert!(parse("name = \"common-paper\"\nlayer = true\npersistent = true\n").unwrap_err().to_string().contains("cannot run by itself"));
        assert!(parse("name = \"common-paper\"\nlayer = true\nrender = [\"plugins/LuckPerms/config.yml\"]\n[settings.LUCKPERMS_DB_PASSWORD]\nlabel = \"Password\"\nsecret = true\n").is_ok());
    }

    #[test]
    fn placeholders() {
        let found = names("a ${PG_HOST} b ${lower} ${PORT} ${PORT_VOICE} ${TEAM_SIZE} ${MISSING}");
        let declared = BTreeSet::from(["TEAM_SIZE".to_string()]);
        let network = BTreeSet::from(["PG_HOST".to_string()]);
        let ports = vec![ExtraPort { name: "VOICE".into(), udp: true }];
        assert_eq!(unbacked(&found, &declared, &network, &ports), vec!["MISSING".to_string()]);
    }

    #[test]
    fn sizes() {
        assert_eq!(size_mb("4G"), Some(4096));
        assert_eq!(size_mb("512M"), Some(512));
        assert_eq!(size_mb("2048"), Some(2048));
        assert_eq!(size_mb("lots"), None);
    }
}
