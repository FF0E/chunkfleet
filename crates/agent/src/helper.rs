//! Everything inside an instance folder is done as `mc`, never as root. A server process
//! controls its own folder and could plant a link in it, and a root process that writes or reads
//! there could be steered to any file on the machine. The agent therefore runs itself again as
//! `mc` (`agent helper`) with a job on its standard input, and that process does the work with
//! nothing but `mc`'s rights.

use crate::profile;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Job {
    /// Fill an instance folder before a start.
    Prepare(Box<Prepare>),
    /// Remove everything inside a folder. Root removes the empty folder itself.
    Clear { dir: PathBuf },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prepare {
    pub dir: PathBuf,
    /// A new folder: copy everything. Otherwise only the managed paths and the files with
    /// placeholders are replaced, and nothing else in the folder is touched.
    pub fresh: bool,
    /// Unpacked shared layers, then the module, copied in this order.
    pub sources: Vec<PathBuf>,
    /// Pinned files: where they go, and the store file.
    pub files: Vec<(String, PathBuf)>,
    pub managed: Vec<String>,
    pub render: Vec<String>,
    pub values: BTreeMap<String, String>,
    pub profile: profile::Params,
}

/// The module's own description is not copied into the instance.
const SKIP: &str = "module.toml";

/// Starts the helper as `mc` with the job. The caller polls the child.
pub fn spawn(job: &Job, uid: u32, gid: u32) -> Result<Child> {
    let exe = std::env::current_exe().context("cannot find the agent's own program")?;
    let mut child = Command::new(exe)
        .arg("helper")
        .uid(uid)
        .gid(gid)
        .current_dir("/")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start the helper")?;
    let data = serde_json::to_vec(job)?;
    child.stdin.take().expect("piped").write_all(&data)?;
    Ok(child)
}

/// The helper's error output, once it has ended.
pub fn error_of(child: &mut Child) -> String {
    let mut s = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut s);
    }
    let s = s.trim();
    if s.is_empty() {
        "the helper failed without a word".to_string()
    } else {
        s.to_string()
    }
}

/// `agent helper`: reads one job and does it.
pub fn main() -> i32 {
    let mut input = Vec::new();
    if let Err(e) = std::io::stdin().read_to_end(&mut input) {
        eprintln!("cannot read the job: {e}");
        return 2;
    }
    let result = serde_json::from_slice::<Job>(&input)
        .context("cannot read the job")
        .and_then(|job| run(&job));
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e:#}");
            1
        }
    }
}

pub fn run(job: &Job) -> Result<()> {
    match job {
        Job::Prepare(p) => prepare(p),
        Job::Clear { dir } => clear(dir),
    }
}

fn prepare(p: &Prepare) -> Result<()> {
    if p.fresh {
        for source in &p.sources {
            copy_tree(source, &p.dir, true)?;
        }
        for (path, file) in &p.files {
            copy_file(file, &p.dir.join(path))?;
        }
    } else {
        let mut paths: Vec<&String> = p.managed.iter().chain(p.render.iter()).collect();
        paths.sort();
        paths.dedup();
        for rel in paths {
            if rel.contains('*') {
                replace_matching(p, rel)?;
                continue;
            }
            let rel_clean = rel.trim_end_matches('/');
            let target = p.dir.join(rel_clean);
            remove(&target)?;
            for source in &p.sources {
                let from = source.join(rel_clean);
                if from.is_dir() {
                    copy_tree(&from, &target, false)?;
                } else if from.is_file() {
                    copy_file(&from, &target)?;
                }
            }
            for (path, file) in &p.files {
                if path == rel_clean || path.starts_with(&format!("{rel_clean}/")) {
                    copy_file(file, &p.dir.join(path))?;
                }
            }
        }
    }
    for rel in &p.render {
        let path = p.dir.join(rel);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("the module names {rel} for placeholders, but has no such text file"))?;
        match messages::placeholders::fill(&text, &p.values) {
            Ok(filled) => std::fs::write(&path, filled)?,
            Err(missing) => bail!("{rel} needs values for {}", missing.join(", ")),
        }
    }
    profile::apply(&p.profile, &p.dir)
}

/// Makes the files a pattern such as `plugins/*.jar` names the module's own: those the server has go, the
/// module's come. A plugin that a new version updates, renames or drops never stays behind this way,
/// while what plugins keep in folders of their own is left alone.
fn replace_matching(p: &Prepare, pattern: &str) -> Result<()> {
    let (folder, name) = pattern.rsplit_once('/').unwrap_or(("", pattern));
    if folder.contains('*') {
        bail!("only the file name of a managed path may have a *, not {pattern:?}");
    }
    let named = |dir: &Path| -> Vec<std::ffi::OsString> {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries
            .filter(|e| e.file_type().is_ok_and(|t| !t.is_dir()))
            .map(|e| e.file_name())
            .filter(|n| n.to_str().is_some_and(|n| matches(name, n)))
            .collect()
    };
    let target = p.dir.join(folder);
    for old in named(&target) {
        remove(&target.join(old))?;
    }
    for source in &p.sources {
        for new in named(&source.join(folder)) {
            copy_file(&source.join(folder).join(&new), &target.join(&new))?;
        }
    }
    for (path, file) in &p.files {
        let (f, n) = path.rsplit_once('/').unwrap_or(("", path));
        if f == folder && matches(name, n) {
            copy_file(file, &p.dir.join(path))?;
        }
    }
    Ok(())
}

/// Whether a file name fits a pattern, in which every * stands for any text.
fn matches(pattern: &str, name: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else {
        return pattern == name;
    };
    let Some(mut left) = name.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let last = parts.pop().unwrap_or("");
    for part in parts {
        let Some(i) = left.find(part) else { return false };
        left = &left[i + part.len()..];
    }
    left.ends_with(last)
}

/// Copies a folder's contents into `to`, merging with what is there. Links are skipped: a
/// module holds none, and the helper never follows one out of a source.
fn copy_tree(from: &Path, to: &Path, top: bool) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from).with_context(|| format!("cannot read {}", from.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if top && name == SKIP {
            continue;
        }
        let ft = entry.file_type()?;
        let dest = to.join(&name);
        if ft.is_dir() {
            copy_tree(&entry.path(), &dest, false)?;
        } else if ft.is_file() {
            copy_file(&entry.path(), &dest)?;
        }
    }
    Ok(())
}

/// Copies one file, as a reflink where the file system supports it, which makes it nearly
/// instant, and as a plain copy otherwise. A file in the way is replaced, never written through.
fn copy_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    remove(to)?;
    let src = std::fs::File::open(from).with_context(|| format!("cannot read {}", from.display()))?;
    let mode = src.metadata()?.permissions().mode();
    let dst = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .with_context(|| format!("cannot write {}", to.display()))?;
    if rustix::fs::ioctl_ficlone(&dst, &src).is_err() {
        let mut src = src;
        let mut dst = &dst;
        std::io::copy(&mut src, &mut dst)?;
    }
    std::fs::set_permissions(
        to,
        std::fs::Permissions::from_mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 }),
    )?;
    Ok(())
}

/// Removes a file, link or folder at the path, if there is one.
fn remove(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path)?,
        Ok(_) => std::fs::remove_file(path)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

fn clear(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        remove(&entry?.path())?;
    }
    Ok(())
}

/// The user and group IDs of a system user, from /etc/passwd.
pub fn user_ids(name: &str) -> Result<(u32, u32)> {
    let passwd = std::fs::read_to_string("/etc/passwd")?;
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() > 3 && f[0] == name {
            return Ok((f[2].parse()?, f[3].parse()?));
        }
    }
    bail!("there is no user {name}: the install script creates it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use messages::agent::Platform;

    #[test]
    fn prepares_fresh_then_replaces_managed_paths_only() {
        let t = std::env::temp_dir().join(format!("agent-helper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let layer = t.join("layer");
        let module = t.join("module");
        let dir = t.join("instance");
        for (p, text) in [
            (layer.join("plugins/LuckPerms/config.yml"), "address: '${PG_HOST}'"),
            (layer.join("plugins/LuckPerms.jar"), "lp1"),
            (module.join("module.toml"), "name = 'smp'"),
            (module.join("server.properties"), "motd=Hello\n"),
            (t.join("store/pinned"), "pinned"),
        ] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        let mut job = Prepare {
            dir: dir.clone(),
            fresh: true,
            sources: vec![layer.clone(), module.clone()],
            files: vec![("plugins/Extra.jar".into(), t.join("store/pinned"))],
            managed: vec!["plugins/".into()],
            render: vec!["plugins/LuckPerms/config.yml".into()],
            values: [("PG_HOST".to_string(), "10.0.0.5".to_string())].into(),
            profile: profile::Params {
                platform: Platform::Paper,
                address: "127.0.0.1".into(),
                port: 30001,
                management: None,
                slots: 10,
                compression: false,
                forwarding_secret: "s".into(),
                heap_mb: 512,
                bridge_jar: None,
            },
        };
        prepare(&job).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("plugins/LuckPerms/config.yml")).unwrap(),
            "address: '10.0.0.5'"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("plugins/Extra.jar")).unwrap(),
            "pinned"
        );
        assert!(!dir.join("module.toml").exists());
        assert!(
            std::fs::read_to_string(dir.join("server.properties"))
                .unwrap()
                .contains("motd=Hello")
        );
        // The server makes a world and a stray plugin file; a later start keeps the world and
        // replaces plugins/ whole.
        std::fs::create_dir_all(dir.join("world")).unwrap();
        std::fs::write(dir.join("world/level.dat"), "world").unwrap();
        std::fs::write(dir.join("plugins/stray.jar"), "x").unwrap();
        std::fs::write(layer.join("plugins/LuckPerms.jar"), "lp2").unwrap();
        job.fresh = false;
        job.values.insert("PG_HOST".into(), "10.0.0.6".into());
        prepare(&job).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("world/level.dat")).unwrap(), "world");
        assert!(!dir.join("plugins/stray.jar").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("plugins/LuckPerms.jar")).unwrap(),
            "lp2"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("plugins/LuckPerms/config.yml")).unwrap(),
            "address: '10.0.0.6'"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("plugins/Extra.jar")).unwrap(),
            "pinned"
        );
        // With a pattern only the jars are the module's own. An old one goes, also under another name,
        // and what a plugin keeps in its folder stays.
        std::fs::rename(
            layer.join("plugins/LuckPerms.jar"),
            layer.join("plugins/LuckPerms-5.6.jar"),
        )
        .unwrap();
        std::fs::write(dir.join("plugins/LuckPerms/data.db"), "kept").unwrap();
        std::fs::write(dir.join("plugins/stray.jar"), "x").unwrap();
        job.managed = vec!["plugins/*.jar".into()];
        prepare(&job).unwrap();
        let mut jars: Vec<_> = std::fs::read_dir(dir.join("plugins"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        jars.sort();
        assert_eq!(jars, ["Extra.jar", "LuckPerms", "LuckPerms-5.6.jar"]);
        assert_eq!(
            std::fs::read_to_string(dir.join("plugins/LuckPerms/data.db")).unwrap(),
            "kept"
        );
        assert!(
            matches("*", "a.jar")
                && matches("a*b*.jar", "axxbyy.jar")
                && !matches("*.jar", "a.jar.bak")
                && !matches("ab*bc", "abc")
        );
        // A missing value names the setting.
        job.values.clear();
        let err = prepare(&job).unwrap_err().to_string();
        assert!(err.contains("PG_HOST"), "{err}");
        clear(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
