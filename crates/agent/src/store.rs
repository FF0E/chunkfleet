//! The node's store: every file the core hands out, under its SHA-256, fetched from the core and
//! checked against its fingerprint. Archives (modules, Java, prepared Paper folders) are
//! unpacked once and then read in place. The store belongs to root and is read only for the
//! servers, so no instance can alter a blueprint, a Java version or the server software.
//!
//! Downloads run in one thread of their own, so a long download never stalls the agent's loop.

use crate::decide::crash_delay;
use crate::link::{Config, Link};
use crate::paths::Paths;
use crate::unpack;
use anyhow::{Context, Result};
use messages::agent::{FileKind, StoreFile};
use messages::files::is_sha256;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

const PART: &str = ".part-";

#[derive(Default)]
struct Shared {
    queue: VecDeque<(StoreFile, Config)>,
    busy: Option<String>,
    /// Failed downloads: the error, when to try again, and how many failed in a row.
    failed: HashMap<String, (String, Instant, u32)>,
}

pub struct Store {
    paths: Paths,
    shared: Arc<(Mutex<Shared>, Condvar)>,
}

impl Store {
    pub fn open(paths: &Paths) -> Result<Store> {
        for dir in [paths.store().join("files"), paths.store().join("unpacked")] {
            std::fs::create_dir_all(&dir)?;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))?;
            // Downloads and unpacking that an interrupted agent left half done.
            for entry in std::fs::read_dir(&dir)?.flatten() {
                if entry.file_name().to_string_lossy().starts_with(PART) {
                    let p = entry.path();
                    let _ = if p.is_dir() {
                        std::fs::remove_dir_all(&p)
                    } else {
                        std::fs::remove_file(&p)
                    };
                }
            }
        }
        std::fs::set_permissions(paths.store(), std::fs::Permissions::from_mode(0o755))?;
        let shared: Arc<(Mutex<Shared>, Condvar)> = Arc::default();
        let worker = (paths.clone(), shared.clone());
        std::thread::Builder::new()
            .name("downloads".into())
            .spawn(move || download_loop(worker.0, worker.1))?;
        Ok(Store {
            paths: paths.clone(),
            shared,
        })
    }

    pub fn present(&self, f: &StoreFile) -> bool {
        is_sha256(&f.sha256)
            && match f.kind {
                FileKind::Zip | FileKind::TarGz => self.paths.unpacked(&f.sha256).is_dir(),
                FileKind::File | FileKind::Program => self.paths.store_file(&f.sha256).is_file(),
            }
    }

    /// Queues the files that are missing, unless one waits after a failed try.
    pub fn want(&self, files: &[StoreFile], config: &Config) {
        let (lock, wake) = &*self.shared;
        let mut s = lock.lock().unwrap();
        let now = Instant::now();
        for f in files {
            if self.present(f)
                || s.busy.as_deref() == Some(&f.sha256)
                || s.queue.iter().any(|(q, _)| q.sha256 == f.sha256)
            {
                continue;
            }
            if s.failed.get(&f.sha256).is_some_and(|(_, at, _)| now < *at) {
                continue;
            }
            s.queue.push_back((f.clone(), config.clone()));
        }
        wake.notify_one();
    }

    /// Why the last try to fetch a file failed, if it did.
    pub fn error(&self, sha256: &str) -> Option<String> {
        self.shared
            .0
            .lock()
            .unwrap()
            .failed
            .get(sha256)
            .map(|(e, _, _)| e.clone())
    }

    /// Every file the store holds, by SHA-256.
    pub fn held(&self) -> Vec<String> {
        let mut out = Vec::new();
        for dir in [self.paths.store().join("files"), self.paths.store().join("unpacked")] {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if is_sha256(&name) {
                    out.push(name);
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Removes what nothing needs any more. The caller passes every file the list names and
    /// every file a running instance uses, worked out afresh each time, with no counters.
    pub fn clean(&self, keep: &HashSet<String>) {
        let busy = self.shared.0.lock().unwrap().busy.clone();
        for sha in self.held() {
            if keep.contains(&sha) || busy.as_deref() == Some(&sha) {
                continue;
            }
            let _ = std::fs::remove_file(self.paths.store_file(&sha));
            let _ = std::fs::remove_dir_all(self.paths.unpacked(&sha));
        }
    }
}

fn download_loop(paths: Paths, shared: Arc<(Mutex<Shared>, Condvar)>) {
    let link = Link::new();
    let (lock, wake) = &*shared;
    loop {
        let (file, config) = {
            let mut s = lock.lock().unwrap();
            loop {
                if let Some(job) = s.queue.pop_front() {
                    s.busy = Some(job.0.sha256.clone());
                    break job;
                }
                s = wake.wait(s).unwrap();
            }
        };
        let result = fetch(&paths, &link, &config, &file);
        let mut s = lock.lock().unwrap();
        s.busy = None;
        match result {
            Ok(()) => {
                s.failed.remove(&file.sha256);
            }
            Err(e) => {
                let n = s.failed.get(&file.sha256).map(|(_, _, n)| n + 1).unwrap_or(1);
                eprintln!("cannot fetch the store file {}: {e:#}", file.sha256);
                s.failed.insert(
                    file.sha256.clone(),
                    (format!("{e:#}"), Instant::now() + crash_delay(n), n),
                );
            }
        }
    }
}

fn fetch(paths: &Paths, link: &Link, config: &Config, f: &StoreFile) -> Result<()> {
    anyhow::ensure!(is_sha256(&f.sha256), "{:?} is not a SHA-256", f.sha256);
    let files = paths.store().join("files");
    let part = files.join(format!("{PART}{}", f.sha256));
    let result = (|| -> Result<()> {
        let mut out = std::fs::File::create(&part)?;
        link.download(config, &f.sha256, &mut out)?;
        out.sync_all()?;
        match f.kind {
            FileKind::File | FileKind::Program => {
                let mode = if f.kind == FileKind::Program { 0o755 } else { 0o644 };
                std::fs::set_permissions(&part, std::fs::Permissions::from_mode(mode))?;
                std::fs::rename(&part, paths.store_file(&f.sha256))?;
            }
            FileKind::Zip | FileKind::TarGz => {
                let tmp = paths.store().join("unpacked").join(format!("{PART}{}", f.sha256));
                let _ = std::fs::remove_dir_all(&tmp);
                let unpacked = if f.kind == FileKind::Zip {
                    unpack::unzip(&part, &tmp)
                } else {
                    unpack::untar_gz(&part, &tmp)
                };
                if let Err(e) = unpacked {
                    let _ = std::fs::remove_dir_all(&tmp);
                    return Err(e).context("cannot unpack it");
                }
                std::fs::rename(&tmp, paths.unpacked(&f.sha256))?;
                // The unpacked copy is all that is needed from now on.
                std::fs::remove_file(&part)?;
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}
