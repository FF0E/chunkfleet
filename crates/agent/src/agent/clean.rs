//! Cleaning up: store files nothing needs any more, the folders of instances that ended, and the trash.

use super::*;

/// How long removed folders stay in the trash.
const TRASH_DISPOSABLE: u64 = 24 * 3600;
const TRASH_PERSISTENT: u64 = 7 * 24 * 3600;

impl Agent {
    /// Runs only while the core answers, because nothing is deleted while it cannot be reached.
    pub(super) fn clean(&mut self) {
        let Some(list) = self.list.clone() else { return };
        // Store files that the list no longer names and no running instance uses.
        let mut keep: HashSet<String> = list.files.iter().map(|f| f.sha256.clone()).collect();
        for (id, i) in self.insts.iter().filter(|(_, i)| i.running || i.preparing) {
            keep.extend(i.spec.iter().flat_map(spec_files));
            // Until it restarts, it runs on the files it started with, which may be of an earlier version.
            keep.extend(
                self.state
                    .instances
                    .get(id)
                    .into_iter()
                    .flat_map(|s| s.uses.iter().cloned()),
            );
        }
        self.store.clean(&keep);
        // Disposable instances that ended cleanly lose their folder; they are then forgotten.
        let done: Vec<Uuid> = self
            .insts
            .iter()
            .filter(|(_, i)| i.ended && !i.listed && !i.running)
            .map(|(id, _)| *id)
            .collect();
        for id in done {
            if self.insts[&id].drop_folder {
                let dir = self.paths.instance_dir(id, false);
                if dir.exists() && self.clear_as_mc(&dir).is_ok() {
                    let _ = std::fs::remove_dir(&dir);
                }
            }
            self.insts.remove(&id);
            self.state.instances.remove(&id);
            let _ = std::fs::remove_file(self.paths.env_file(id));
        }
        // Instances that are neither listed nor running are forgotten; a persistent server's
        // port stays reserved while its folder exists.
        let idle: Vec<Uuid> = self
            .insts
            .iter()
            .filter(|(id, i)| !i.listed && !i.running && !i.preparing && !i.ended && !self.deletes.contains(id))
            .map(|(id, _)| *id)
            .collect();
        for id in idle {
            self.insts.remove(&id);
        }
        // The trash: a day for crashed instances, a week for persistent servers. One per loop.
        let now = unix_now() as u64;
        if let Ok(entries) = std::fs::read_dir(self.paths.trash()) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let mut parts = name.splitn(3, '-');
                let (Some(at), Some(kind)) = (parts.next().and_then(|t| t.parse::<u64>().ok()), parts.next()) else {
                    continue;
                };
                let keep_for = if kind == "p" {
                    TRASH_PERSISTENT
                } else {
                    TRASH_DISPOSABLE
                };
                if now > at + keep_for {
                    if self.clear_as_mc(&e.path()).is_ok() {
                        let _ = std::fs::remove_dir(e.path());
                    }
                    break;
                }
            }
        }
    }

    /// Empties a folder as mc, waiting for the helper.
    pub(super) fn clear_as_mc(&self, dir: &std::path::Path) -> Result<()> {
        let mut child = helper::spawn(&Job::Clear { dir: dir.to_path_buf() }, self.mc.0, self.mc.1)?;
        if !child.wait()?.success() {
            bail!("{}", helper::error_of(&mut child));
        }
        Ok(())
    }
}
