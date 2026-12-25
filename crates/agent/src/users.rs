//! One Linux user for each server, so that the system itself keeps servers apart: a server can read and
//! change its own folder and nothing of another server's, and it cannot see another server's processes.
//!
//! The user is named after the first part of the server's ID, as its folder and its unit are: the server
//! `2c34617c-…` runs as `mc-2c34617c`. The agent makes the user with `useradd` when the server first
//! starts and removes it with `userdel` when the server's folder is gone for good.

use anyhow::{Context, Result, bail};
use rustix::fs::{AtFlags, CWD, Dir, FileType, Gid, Mode, OFlags, Uid, chownat, fstat, openat, statat};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::process::Command;
use uuid::Uuid;

pub fn name(id: Uuid) -> String {
    format!("mc-{}", &id.simple().to_string()[..8])
}

/// The user and group IDs of a user, from /etc/passwd.
fn ids(name: &str) -> Option<(u32, u32)> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    passwd.lines().find_map(|line| {
        let mut f = line.split(':');
        (f.next()? == name).then_some(())?;
        Some((f.nth(1)?.parse().ok()?, f.next()?.parse().ok()?))
    })
}

/// The server's user, made now if it is not there yet. Its home is the server's folder.
pub fn ensure(id: Uuid, home: &Path) -> Result<(u32, u32)> {
    let name = name(id);
    if let Some(found) = ids(&name) {
        return Ok(found);
    }
    let made = Command::new("useradd")
        .args([
            "--system",
            "--user-group",
            "--no-create-home",
            "--shell",
            "/usr/sbin/nologin",
        ])
        .arg("--home-dir")
        .arg(home)
        .arg(&name)
        .output()
        .context("cannot run useradd")?;
    if !made.status.success() {
        bail!("useradd {name}: {}", String::from_utf8_lossy(&made.stderr).trim());
    }
    ids(&name).with_context(|| format!("useradd made no user {name}"))
}

/// Removes the user of a server whose folder is gone.
pub fn remove(id: Uuid) {
    let name = name(id);
    if ids(&name).is_none() {
        return;
    }
    match Command::new("userdel").arg(&name).output() {
        Ok(out) if out.status.success() => {}
        Ok(out) => eprintln!("userdel {name}: {}", String::from_utf8_lossy(&out.stderr).trim()),
        Err(e) => eprintln!("cannot run userdel: {e}"),
    }
}

/// Hands a server's folder and everything in it to the server's user. The agent does this before every
/// start, so files that somebody copied into the folder by hand belong to the server too.
///
/// This is the one thing root does inside a server's folder. It follows no link: every step is taken from
/// the folder it is in, and a link is handed over as a link. No server is running in the folder meanwhile.
pub fn own(dir: &Path, uid: u32, gid: u32) -> Result<()> {
    let open = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let top = openat(CWD, dir, open, Mode::empty()).with_context(|| format!("cannot open {}", dir.display()))?;
    let owner = fstat(&top)?;
    if (owner.st_uid, owner.st_gid) != (uid, gid) {
        rustix::fs::fchown(&top, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid)))?;
    }
    own_inside(top.as_fd(), uid, gid, open)
}

fn own_inside(dir: BorrowedFd, uid: u32, gid: u32, open: OFlags) -> Result<()> {
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == c"." || name == c".." {
            continue;
        }
        let st = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let folder = FileType::from_raw_mode(st.st_mode) == FileType::Directory;
        // A file with a second name may also lie outside the folder, so it stays as it is.
        if (st.st_uid, st.st_gid) != (uid, gid) && (folder || st.st_nlink == 1) {
            chownat(
                dir,
                name,
                Some(Uid::from_raw(uid)),
                Some(Gid::from_raw(gid)),
                AtFlags::SYMLINK_NOFOLLOW,
            )?;
        }
        if folder {
            let inner = openat(dir, name, open, Mode::empty())?;
            own_inside(inner.as_fd(), uid, gid, open)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn a_user_is_named_after_its_server() {
        let id: Uuid = "2c34617c-d6b0-40db-a9db-8e5a551dde1a".parse().unwrap();
        assert_eq!(name(id), "mc-2c34617c");
    }

    #[test]
    fn owning_follows_no_link_out_of_the_folder() {
        let t = std::env::temp_dir().join(format!("agent-users-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("server/world/region")).unwrap();
        std::fs::create_dir_all(t.join("outside")).unwrap();
        std::fs::write(t.join("server/world/region/r.0.0.mca"), "x").unwrap();
        std::fs::write(t.join("outside/secret"), "x").unwrap();
        std::os::unix::fs::symlink(t.join("outside"), t.join("server/way-out")).unwrap();
        // The test runs as whoever runs it, so the owner stays: what counts is that the walk ends well,
        // reaches the file deep inside, and never enters the folder behind the link.
        let me = std::fs::metadata(&t).unwrap();
        own(&t.join("server"), me.uid(), me.gid()).unwrap();
        assert_eq!(
            std::fs::metadata(t.join("server/world/region/r.0.0.mca"))
                .unwrap()
                .uid(),
            me.uid()
        );
        assert!(
            own(&t.join("server/way-out"), me.uid(), me.gid()).is_err(),
            "a link is no folder to hand over"
        );
        std::fs::remove_dir_all(&t).unwrap();
    }
}
