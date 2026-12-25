//! Unpacking archives so that no entry can land outside its own folder.
//!
//! Writes go through a directory handle that cannot reach outside its folder (cap-std), and a
//! zip is checked whole before anything is written: a link or a name that leaves the folder
//! refuses the whole module. The zip library's own extract is not used, because an advisory
//! in 2026 showed that a chain of links could make it write outside the target folder.
//! A zip imported from a URL is not trusted just because it arrived through the panel.

use anyhow::{Context, Result, bail};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Permissions, PermissionsExt};
use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

const S_IFMT: u32 = 0o170000;
const S_IFLNK: u32 = 0o120000;

/// Unpacks a zip into `dest`, which must not exist yet.
pub fn unzip(archive: &Path, dest: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?).context("not a zip file")?;
    // Check every entry before writing anything.
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
        if entry.enclosed_name().is_none() {
            bail!("the zip entry {name:?} would land outside its folder");
        }
        if entry.is_symlink() || entry.unix_mode().is_some_and(|m| m & S_IFMT == S_IFLNK) {
            bail!("the zip entry {name:?} is a link, and links are refused");
        }
    }
    std::fs::create_dir(dest)?;
    let dir = Dir::open_ambient_dir(dest, ambient_authority())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let path = entry.enclosed_name().expect("checked above");
        if path.as_os_str().is_empty() {
            continue;
        }
        if entry.is_dir() {
            dir.create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            dir.create_dir_all(parent)?;
        }
        let mut out = dir
            .create(&path)
            .with_context(|| format!("cannot write {}", path.display()))?;
        io::copy(&mut entry, &mut out)?;
        let exec = entry.unix_mode().is_some_and(|m| m & 0o111 != 0);
        dir.set_permissions(&path, Permissions::from_mode(if exec { 0o755 } else { 0o644 }))?;
    }
    open_up(&dir, Path::new("."))
}

/// Unpacks a gzip compressed tar into `dest`, which must not exist yet. Java and the prepared
/// Paper and Folia folders come this way. Relative links that stay inside are kept, since
/// Java's own archive has some; anything else that is not a file or folder is refused.
pub fn untar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let gz = flate2::read::GzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(gz);
    std::fs::create_dir(dest)?;
    let dir = Dir::open_ambient_dir(dest, ambient_authority())?;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = clean(&entry.path()?)?;
        if path.as_os_str().is_empty() {
            continue;
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            dir.create_dir_all(parent)?;
        }
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            dir.create_dir_all(&path)?;
        } else if kind.is_file() {
            let mode = entry.header().mode().unwrap_or(0o644);
            let mut out = dir.create(&path)?;
            io::copy(&mut entry, &mut out)?;
            dir.set_permissions(
                &path,
                Permissions::from_mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 }),
            )?;
        } else if kind.is_symlink() {
            let target = entry.link_name()?.context("a link without a target")?.into_owned();
            if !stays_inside(&path, &target) {
                bail!("the link {} points outside its folder", path.display());
            }
            dir.symlink(&target, &path)?;
        } else if kind.is_pax_global_extensions()
            || kind.is_pax_local_extensions()
            || kind.is_gnu_longname()
            || kind.is_gnu_longlink()
        {
            continue;
        } else {
            bail!(
                "the archive entry {} is neither a file, a folder nor a link",
                path.display()
            );
        }
    }
    open_up(&dir, Path::new("."))
}

/// A relative path without `.` and refusing `..` and absolute paths.
fn clean(path: &Path) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => bail!("the archive entry {} would land outside its folder", path.display()),
        }
    }
    Ok(out)
}

/// Whether a link at `link` (relative to the folder) pointing to `target` stays inside the
/// folder, judged by its words alone.
fn stays_inside(link: &Path, target: &Path) -> bool {
    if target.is_absolute() {
        return false;
    }
    let mut depth: i32 = link.components().count() as i32 - 1;
    for c in target.components() {
        match c {
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

/// Makes every folder enterable and readable by others, since servers run as users of their own and
/// read the store in place.
fn open_up(dir: &Dir, path: &Path) -> Result<()> {
    dir.set_permissions(path, Permissions::from_mode(0o755))?;
    for entry in dir.read_dir(path)? {
        let entry = entry?;
        let child = path.join(entry.file_name());
        let ft = entry.file_type()?;
        if ft.is_dir() {
            open_up(dir, &child)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("agent-unpack-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8], Option<u32>)]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data, mode) in entries {
            let mut opts = zip::write::SimpleFileOptions::default();
            if let Some(m) = mode {
                opts = opts.unix_permissions(*m);
            }
            if mode.is_some_and(|m| m & S_IFMT == S_IFLNK) {
                w.add_symlink(*name, std::str::from_utf8(data).unwrap(), opts).unwrap();
            } else {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
        }
        w.finish().unwrap();
    }

    #[test]
    fn unzips_files_and_folders() {
        let t = tmp("ok");
        make_zip(
            &t.join("a.zip"),
            &[
                ("module.toml", b"name = \"x\"", None),
                ("plugins/x.jar", b"jar", None),
                ("start.sh", b"#!/bin/sh", Some(0o755)),
            ],
        );
        unzip(&t.join("a.zip"), &t.join("out")).unwrap();
        assert_eq!(std::fs::read(t.join("out/plugins/x.jar")).unwrap(), b"jar");
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(t.join("out/start.sh")).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[test]
    fn refuses_links_before_writing() {
        let t = tmp("link");
        make_zip(
            &t.join("a.zip"),
            &[
                ("first.txt", b"x", None),
                ("evil", b"/etc/passwd", Some(S_IFLNK | 0o777)),
            ],
        );
        let err = unzip(&t.join("a.zip"), &t.join("out")).unwrap_err();
        assert!(err.to_string().contains("link"), "{err}");
        assert!(!t.join("out").exists(), "nothing may be written before the check");
    }

    #[test]
    fn refuses_names_outside() {
        let t = tmp("slip");
        make_zip(&t.join("a.zip"), &[("../../evil.txt", b"x", None)]);
        assert!(unzip(&t.join("a.zip"), &t.join("out")).is_err());
        assert!(!t.join("evil.txt").exists());
    }

    #[test]
    fn links_in_tarballs() {
        assert!(stays_inside(
            Path::new("legal/java.base/LICENSE"),
            Path::new("../java.base/x")
        ));
        assert!(!stays_inside(Path::new("a"), Path::new("../x")));
        assert!(!stays_inside(Path::new("a/b"), Path::new("../../../etc/passwd")));
        assert!(!stays_inside(Path::new("a"), Path::new("/etc/passwd")));
    }

    #[test]
    fn untars() {
        let t = tmp("tar");
        let gz = flate2::write::GzEncoder::new(File::create(t.join("a.tar.gz")).unwrap(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(4);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, "jre/bin/java", &b"java"[..]).unwrap();
        let mut l = tar::Header::new_gnu();
        l.set_entry_type(tar::EntryType::Symlink);
        l.set_size(0);
        l.set_cksum();
        b.append_link(&mut l, "jre/legal/LICENSE", "../bin/java").unwrap();
        b.into_inner().unwrap().finish().unwrap();
        untar_gz(&t.join("a.tar.gz"), &t.join("out")).unwrap();
        assert_eq!(std::fs::read(t.join("out/jre/legal/LICENSE")).unwrap(), b"java");
    }
}
