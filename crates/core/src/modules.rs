//! Modules as they arrive: a zip with everything a server needs and `module.toml` at its top. Ported in
//! spirit from the earlier project's `module.go`: the description is read strictly, unknown keys are
//! refused so a misspelt one does not go unnoticed, and `persistent` has no default, so a
//! forgotten line can never turn an SMP into a disposable server and cost its world.

use crate::fields::{Field, Kind};
use anyhow::{Context, Result, anyhow, bail};
use messages::agent::{ExtraPort, Platform};
use messages::files::{is_local, is_sha256};
use messages::placeholders::{self, AGENT_VALUES};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

pub const FILE: &str = "module.toml";
/// A zip may unpack to at most this much, against zip bombs.
const MAX_UNPACKED: u64 = 4 << 30;
const MAX_ENTRIES: usize = 200_000;

/// `module.toml` as written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    /// A shared layer: copied before a module, never run by itself.
    #[serde(default)]
    pub layer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub order: i32,
    /// Whether the lobby menu shows it; without this, it does when there is a label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<bool>,
    /// It is made to be a lobby. The network takes it as its lobby while it has none; the owner can choose
    /// another on the Settings page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lobby: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The exact build of that version: a number for Paper, Folia and Velocity, the versions of the loader
    /// and the installer for Fabric, what follows the plus sign for Pumpkin. Without it the core takes the
    /// newest stable one when this version of the module first becomes active.
    #[serde(
        default,
        deserialize_with = "text_or_number",
        skip_serializing_if = "Option::is_none"
    )]
    pub build: Option<String>,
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
    /// The names of the settings in the order `module.toml` has them, which is the order of the panel's
    /// form. `parse` fills it in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings_order: Vec<String>,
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
    /// The most cores one server may use at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<f64>,
    /// Seconds a start may take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_timeout: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Extra ports such as `"VOICE/udp"`; the agent assigns them and fills `${PORT_VOICE}`.
    #[serde(default)]
    pub ports: Vec<String>,
}

/// `build = 277` reads as well as `build = "277"`.
fn text_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Number(u64),
        Text(String),
    }
    Ok(Option::<Either>::deserialize(d)?.map(|e| match e {
        Either::Number(n) => n.to_string(),
        Either::Text(s) => s,
    }))
}

/// A setting of the module's own. What it is follows from what `module.toml` says: options make a choice,
/// a default of true or false a switch, a number or bounds a number, and anything else is text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub label: String,
    /// It reaches the files as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<toml::Value>,
    #[serde(default)]
    pub secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// How finely a number may be set, such as 0.5; whole numbers without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}

impl Setting {
    pub fn default_text(&self) -> Option<String> {
        self.default.as_ref().map(|v| match v {
            toml::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    pub fn field(&self, name: &str) -> Field {
        let decimal = matches!(self.default, Some(toml::Value::Float(_)));
        let kind = if self.secret {
            Kind::Secret
        } else if !self.options.is_empty() {
            Kind::Choice
        } else if matches!(self.default, Some(toml::Value::Boolean(_))) {
            Kind::Switch
        } else if decimal
            || matches!(self.default, Some(toml::Value::Integer(_)))
            || self.min.is_some()
            || self.max.is_some()
            || self.step.is_some()
        {
            Kind::Number
        } else {
            Kind::Text
        };
        Field {
            help: self.help.clone(),
            default: self.default_text(),
            min: self.min,
            max: self.max,
            step: self.step.or(decimal.then_some(0.1)),
            options: self.options.clone(),
            ..Field::new(name, &self.label, kind)
        }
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

    /// Java's heap: the memory minus a reserve of a quarter, unless the module sets it. The reserve is
    /// at least 512 MB, and 640 MB from 2 GB on: Paper with a heap of 1.5 GB used 400 MB beside it with
    /// two players online. A 4 GB instance gets 3 GB, a 1 GB Velocity 512 MB.
    pub fn heap_mb(&self) -> u64 {
        if let Some(h) = self.heap.as_deref().and_then(size_mb) {
            return h;
        }
        let m = self.memory_mb();
        m.saturating_sub((m / 4).max(if m < 2048 { 512 } else { 640 })).max(128)
    }

    pub fn extra_ports(&self) -> Vec<ExtraPort> {
        self.ports
            .iter()
            .map(|p| {
                let (name, proto) = p.split_once('/').unwrap_or((p, "tcp"));
                ExtraPort {
                    name: name.to_uppercase(),
                    udp: proto.eq_ignore_ascii_case("udp"),
                }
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
    num.trim().parse::<u64>().ok()?.checked_mul(mult)
}

/// Names are lowercase words joined by hyphens.
pub fn valid_name(s: &str) -> bool {
    let ok_word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    s.len() <= 32 && s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && s.split('-').all(ok_word)
}

/// Settings are placeholders, so they are capital letters, digits and underscores.
pub fn valid_setting(s: &str) -> bool {
    s.len() <= 64 && placeholders::is_name(s)
}

/// Reads and checks a description.
pub fn parse(text: &str) -> Result<Manifest> {
    let mut m: Manifest = toml::from_str(text).map_err(|e| anyhow!("{FILE}: {e}"))?;
    // A second reading as a plain table, which keeps the order the file has.
    let table: toml::Table = toml::from_str(text).map_err(|e| anyhow!("{FILE}: {e}"))?;
    m.settings_order = match table.get("settings").and_then(|s| s.as_table()) {
        Some(settings) => settings.keys().cloned().collect(),
        None => vec![],
    };
    check(&m)?;
    Ok(m)
}

fn check(m: &Manifest) -> Result<()> {
    if !valid_name(&m.name) {
        bail!(
            "{FILE}: the name {:?} must be lowercase words joined by hyphens, at most 32 characters",
            m.name
        );
    }
    if m.lobby && (m.layer || m.platform() == Some(Platform::Velocity)) {
        bail!("{FILE}: only a module that runs a game server can be a lobby");
    }
    for p in m.render.iter().chain(&m.managed).chain(m.files.iter().map(|f| &f.path)) {
        if !is_local(p) {
            bail!("{FILE}: the path {p:?} would leave the instance folder");
        }
    }
    for p in &m.managed {
        if p.trim_end_matches('/')
            .rsplit_once('/')
            .is_some_and(|(folder, _)| folder.contains('*'))
        {
            bail!("{FILE}: in the managed path {p:?} only the file name may have a *, as in \"plugins/*.jar\"");
        }
    }
    for f in &m.files {
        if !f.url.starts_with("https://") && !f.url.starts_with("http://") {
            bail!("{FILE}: the file {} needs an http or https address", f.path);
        }
        if !is_sha256(&f.sha256) {
            bail!(
                "{FILE}: the file {} needs its SHA-256 as 64 lowercase hexadecimal digits",
                f.path
            );
        }
    }
    for (name, s) in &m.settings {
        if !valid_setting(name) {
            bail!(
                "{FILE}: the setting {name} must be capital letters, digits and underscores, as its placeholder ${{{name}}} is"
            );
        }
        if let Some(d) = &s.default
            && !matches!(
                d,
                toml::Value::String(_) | toml::Value::Integer(_) | toml::Value::Float(_) | toml::Value::Boolean(_)
            )
        {
            bail!("{FILE}: the default of {name} must be a string, a number, true or false");
        }
        if let (Some(min), Some(max)) = (s.min, s.max)
            && min > max
        {
            bail!("{FILE}: the setting {name} has a min above its max");
        }
        let field = s.field(name);
        if let Some(Err(e)) = field.default.as_deref().map(|d| field.check(d)) {
            bail!("{FILE}: the default of {name} does not fit its own rules. {e}");
        }
    }
    for b in &m.base {
        if !valid_name(b) {
            bail!("{FILE}: the shared layer {b:?} is not a valid name");
        }
    }
    if m.layer {
        for (what, set) in [
            ("platform", m.platform.is_some()),
            ("version", m.version.is_some()),
            ("memory", m.memory.is_some()),
            ("persistent", m.persistent.is_some()),
        ] {
            if set {
                bail!("{FILE}: a shared layer cannot run by itself, so it has no {what}");
            }
        }
        return Ok(());
    }
    let platform = m.platform.as_deref().context(format!(
        "{FILE}: platform is missing: paper, folia, fabric, forge, neoforge, pumpkin or velocity"
    ))?;
    let platform = platform_of(platform).with_context(|| {
        format!("{FILE}: unknown platform {platform:?}: paper, folia, fabric, forge, neoforge, pumpkin or velocity")
    })?;
    if m.version.as_deref().is_none_or(|v| v.trim().is_empty()) {
        bail!(
            "{FILE}: version is missing: Minecraft's version for the Java servers, the program's own for Velocity and Pumpkin"
        );
    }
    if let Some(build) = &m.build {
        if matches!(platform, Platform::Forge | Platform::Neoforge) {
            bail!("{FILE}: Forge and NeoForge come with the zip, so there is no build to name");
        }
        let most = if platform == Platform::Fabric { 2 } else { 1 };
        let versions: Vec<&str> = build.split(' ').collect();
        if versions.len() > most
            || versions
                .iter()
                .any(|v| v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)))
        {
            bail!(
                "{FILE}: the build {build:?} must be a build's number or version, such as 277, or Fabric's loader and installer, such as \"0.20.1 2.0.1\""
            );
        }
    }
    if m.persistent.is_none() {
        bail!(
            "{FILE}: persistent is missing: true keeps one folder for good, false starts every instance from a fresh copy"
        );
    }
    let memory = m
        .memory
        .as_deref()
        .context(format!("{FILE}: memory is missing, such as \"4G\""))?;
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
    // The module's own values are the defaults of the standard settings, so they follow the same rules.
    for s in crate::settings::standard(m) {
        if let Some(Err(e)) = s.field.default.as_deref().map(|d| s.field.check(d)) {
            bail!("{FILE}: {}. {e}", s.field.name);
        }
    }
    if platform == Platform::Velocity && !m.bridge {
        bail!("{FILE}: Velocity always carries the bridge: set bridge = true");
    }
    if m.bridge && platform != Platform::Velocity {
        bail!("{FILE}: only Velocity has a bridge in stage one; the Paper bridge comes with the first minigame");
    }
    if matches!(platform, Platform::Forge | Platform::Neoforge) && m.start.is_empty() {
        bail!(
            "{FILE}: Forge and NeoForge start from the files in their zip: set start, such as [\"java\", \"@user_jvm_args.txt\", \"@libraries/.../unix_args.txt\", \"nogui\"]"
        );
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
    let placeholders = placeholders_in(&mut zip, &manifest.render);
    Ok(Inspected { manifest, placeholders })
}

/// The placeholder names in the files a module names in `render`.
fn placeholders_in(zip: &mut zip::ZipArchive<std::fs::File>, render: &[String]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for rel in render {
        if let Ok(text) = read_entry(zip, rel) {
            found.extend(placeholders::names(&text));
        }
    }
    found
}

/// The same for a zip that is in the store already.
pub fn placeholders_of(path: &Path, render: &[String]) -> Result<BTreeSet<String>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    Ok(placeholders_in(&mut zip, render))
}

fn read_entry(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<String> {
    let mut e = zip.by_name(name.trim_start_matches("./"))?;
    let mut s = String::new();
    e.read_to_string(&mut s)
        .with_context(|| format!("{name} is not a text file"))?;
    Ok(s)
}

/// The placeholders that have no setting, address or agent value behind them.
pub fn unbacked(
    placeholders: &BTreeSet<String>,
    declared: &BTreeSet<String>,
    network: &BTreeSet<String>,
    extra_ports: &[ExtraPort],
) -> Vec<String> {
    placeholders
        .iter()
        .filter(|n| {
            !declared.contains(*n)
                && !network.contains(*n)
                && !AGENT_VALUES.contains(&n.as_str())
                && !extra_ports.iter().any(|p| format!("PORT_{}", p.name) == **n)
        })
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
        assert_eq!(
            (m.memory_mb(), m.heap_mb(), m.platform()),
            (8192, 6144, Some(Platform::Paper))
        );
        assert_eq!(
            (
                &m.build,
                parse(&format!("{SMP}build = 277\n")).unwrap().build.as_deref()
            ),
            (&None, Some("277"))
        );
        assert_eq!(
            ["1536M", "2G", "4G"].map(|size| parse(&SMP.replace("8G", size)).unwrap().heap_mb()),
            [1024, 1408, 3072]
        );
        assert!(parse(&format!("{SMP}build = \"0.20.1 2.0.1\"\n").replace("\"paper\"", "\"fabric\"")).is_ok());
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
        assert_eq!(
            m.extra_ports(),
            vec![ExtraPort {
                name: "VOICE".into(),
                udp: true
            }]
        );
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
            (SMP.replace("plugins/\"]", "*/x.jar\"]"), "only the file name"),
            (format!("{SMP}build = \"../277\"\n"), "must be a build's number"),
            (format!("{SMP}build = \"0.20.1 2.0.1\"\n"), "must be a build's number"),
            (format!("{SMP}cpus = 0\n"), "Core limit: use a number from 0.1"),
            (
                format!("{SMP}cpu_weight = 20000\n"),
                "Priority: use a number from 1 to 10000",
            ),
            (
                format!("{SMP}[settings.MAP]\nlabel = \"Map\"\noptions = [\"desert\"]\ndefault = \"castle\"\n"),
                "choose one of desert",
            ),
            (
                format!("{SMP}[settings.VIEW]\nlabel = \"View\"\ndefault = 40\nmin = 3\nmax = 32\n"),
                "from 3 to 32",
            ),
        ];
        for (text, want) in cases {
            let err = parse(&text).unwrap_err().to_string();
            assert!(err.contains(want), "{want:?} not in {err:?}");
        }
        assert!(parse("name = \"velocity\"\nplatform = \"velocity\"\nversion = \"4.4.1\"\nmemory = \"1G\"\nslots = 500\npersistent = true\n").unwrap_err().to_string().contains("always carries the bridge"));
        assert!(
            parse("name = \"common-paper\"\nlayer = true\npersistent = true\n")
                .unwrap_err()
                .to_string()
                .contains("cannot run by itself")
        );
        assert!(parse("name = \"common-paper\"\nlayer = true\nrender = [\"plugins/LuckPerms/config.yml\"]\n[settings.LUCKPERMS_DB_PASSWORD]\nlabel = \"Password\"\nsecret = true\n").is_ok());
    }

    #[test]
    fn a_settings_kind_follows_from_what_the_module_says() {
        let text = format!(
            "{SMP}[settings]\nTEXT = {{ label = \"A\" }}\nNUM = {{ label = \"B\", default = 10, min = 3, max = 32 }}\nDEC = {{ label = \"C\", default = 1.5 }}\nON = {{ label = \"D\", default = false }}\nONE = {{ label = \"E\", options = [\"x\", \"y\"] }}\nKEY = {{ label = \"F\", secret = true }}\n"
        );
        let m = parse(&text).unwrap();
        let kinds: Vec<Kind> = ["TEXT", "NUM", "DEC", "ON", "ONE", "KEY"]
            .iter()
            .map(|n| m.settings[*n].field(n).kind)
            .collect();
        assert_eq!(
            kinds,
            [
                Kind::Text,
                Kind::Number,
                Kind::Number,
                Kind::Switch,
                Kind::Choice,
                Kind::Secret
            ]
        );
        // The panel's form has them in the order the file does, not by name.
        let shown: Vec<String> = crate::settings::own(&m).into_iter().map(|s| s.field.name).collect();
        assert_eq!(shown, ["TEXT", "NUM", "DEC", "ON", "ONE", "KEY"]);
        assert_eq!(m.settings["DEC"].field("DEC").check("2.25").as_deref(), Ok("2.25"));
        assert!(m.settings["NUM"].field("NUM").check("2.5").is_err());
    }

    #[test]
    fn placeholders() {
        let found = placeholders::names("a ${PG_HOST} b ${lower} ${PORT} ${PORT_VOICE} ${TEAM_SIZE} ${MISSING}");
        let declared = BTreeSet::from(["TEAM_SIZE".to_string()]);
        let network = BTreeSet::from(["PG_HOST".to_string()]);
        let ports = vec![ExtraPort {
            name: "VOICE".into(),
            udp: true,
        }];
        assert_eq!(
            unbacked(&found, &declared, &network, &ports),
            vec!["MISSING".to_string()]
        );
    }

    #[test]
    fn sizes() {
        assert_eq!(size_mb("4G"), Some(4096));
        assert_eq!(size_mb("512M"), Some(512));
        assert_eq!(size_mb("2048"), Some(2048));
        assert_eq!(size_mb("lots"), None);
        assert_eq!(size_mb("99999999999999999G"), None);
    }
}
