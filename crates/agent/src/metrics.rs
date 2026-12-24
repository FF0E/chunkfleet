//! The machine's facts and use, and each server's use. Ported from the earlier project's
//! `linux.go`. A server is one process (Java or Pumpkin), so its main process stands for it.

use messages::agent::{Facts, Usage};
use std::path::Path;

pub fn facts() -> Facts {
    Facts {
        hostname: rustix::system::uname().nodename().to_string_lossy().into_owned(),
        arch: std::env::consts::ARCH.to_string(),
        cpus: std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(1),
        memory_mb: meminfo("MemTotal"),
        addresses: addresses(),
    }
}

/// The machine's own addresses, for the owner to pick the game address from. Loopback and link
/// local addresses never serve for that.
pub fn addresses() -> Vec<String> {
    let mut out: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.ip())
        .filter(|ip| {
            !ip.is_loopback()
                && match ip {
                    std::net::IpAddr::V4(v4) => !v4.is_link_local(),
                    std::net::IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) != 0xfe80,
                }
        })
        .map(|ip| ip.to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Keeps the CPU counters between calls, for the share used since the last one.
#[derive(Default)]
pub struct Cpu {
    last: Option<(u64, u64)>,
}

impl Cpu {
    pub fn usage(&mut self, dir: &Path) -> Usage {
        let now = cpu_times();
        let cpu = match (self.last, now) {
            (Some((busy0, total0)), Some((busy1, total1))) if total1 > total0 => {
                (busy1.saturating_sub(busy0)) as f32 * 100.0 / (total1 - total0) as f32
            }
            _ => 0.0,
        };
        self.last = now;
        let total = meminfo("MemTotal");
        let (free, size) = disk(dir);
        Usage {
            cpu: (cpu * 10.0).round() / 10.0,
            memory_used_mb: total.saturating_sub(meminfo("MemAvailable")),
            disk_free_mb: free,
            disk_total_mb: size,
        }
    }
}

/// Busy and total jiffies of all CPUs, from /proc/stat.
fn cpu_times() -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().next()?;
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|n| n.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let total: u64 = v.iter().sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

/// One value of /proc/meminfo, in MB.
fn meminfo(key: &str) -> u64 {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    text.lines()
        .find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix(':')))
        .and_then(|v| v.trim().trim_end_matches(" kB").trim().parse::<u64>().ok())
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

/// Free and total space of the file system holding the folder, in MB.
fn disk(dir: &Path) -> (u64, u64) {
    match rustix::fs::statvfs(dir) {
        Ok(st) => (
            st.f_bavail * st.f_frsize / (1 << 20),
            st.f_blocks * st.f_frsize / (1 << 20),
        ),
        Err(_) => (0, 0),
    }
}

/// A process's CPU time in clock ticks and its resident memory in MB.
pub fn process(pid: u32) -> Option<(u64, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, in parentheses, may hold spaces, so fields are counted after it.
    let rest = &stat[stat.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    let pages: u64 = f.get(21)?.parse().ok()?;
    Some((ticks, pages * rustix::param::page_size() as u64 / (1 << 20)))
}

/// USER_HZ, which is 100 on every Linux the agent is built for.
pub const TICKS: u64 = 100;

#[cfg(test)]
mod tests {
    #[test]
    fn reads_this_machine() {
        let f = super::facts();
        assert!(f.cpus >= 1 && f.memory_mb > 0);
        let mut cpu = super::Cpu::default();
        let u = cpu.usage(std::path::Path::new("/"));
        assert!(u.disk_total_mb > 0);
        assert!(super::process(std::process::id()).is_some());
    }
}
