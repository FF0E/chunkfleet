//! The check after every start that a server listens exactly where it was told to. Pumpkin falls
//! back to port 25565 on every address with the proxy off when its configuration is wrong, and
//! says nothing; this cheap check catches that, and works for every server program.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::Duration;

/// Whether the server answers a Minecraft status request, which a server does only once it has
/// finished loading. This is the agent's readiness signal for every program: the management
/// protocol would serve on Paper, Fabric and Pumpkin, but on Folia every method fails.
pub fn answers_status(address: &str, port: u16) -> bool {
    let host = if address == "0.0.0.0" { "127.0.0.1" } else { address };
    let Ok(ip) = host.parse::<IpAddr>() else { return false };
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(2)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    // Handshake (protocol version, address, port, next state 1 = status), then the status request.
    let mut hs = vec![0x00];
    varint(&mut hs, 777);
    varint(&mut hs, host.len() as u32);
    hs.extend_from_slice(host.as_bytes());
    hs.extend_from_slice(&port.to_be_bytes());
    hs.push(0x01);
    let mut packet = Vec::new();
    varint(&mut packet, hs.len() as u32);
    packet.extend(hs);
    packet.extend([0x01, 0x00]);
    if s.write_all(&packet).is_err() {
        return false;
    }
    // A status answer starts with its length, then packet id 0 and the JSON's length.
    let mut head = [0u8; 8];
    let Ok(n) = s.read(&mut head) else { return false };
    n >= 3
        && head[..n]
            .iter()
            .position(|b| b & 0x80 == 0)
            .is_some_and(|end| head.get(end + 1) == Some(&0x00))
}

fn varint(out: &mut Vec<u8>, mut n: u32) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// The TCP addresses a process listens on, from /proc.
pub fn listening(pid: u32) -> Vec<SocketAddr> {
    let mut inodes = HashSet::new();
    if let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) {
        for fd in fds.flatten() {
            if let Ok(target) = std::fs::read_link(fd.path()) {
                let t = target.to_string_lossy();
                if let Some(n) = t.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')) {
                    inodes.insert(n.to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    for (file, v6) in [("/proc/net/tcp", false), ("/proc/net/tcp6", true)] {
        if let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/{}", file.trim_start_matches("/proc/"))) {
            out.extend(
                parse(&text, v6)
                    .into_iter()
                    .filter(|(_, inode)| inodes.contains(inode))
                    .map(|(a, _)| a),
            );
        }
    }
    out
}

/// The listening sockets in a /proc/net/tcp or tcp6 table, with their inodes.
pub fn parse(text: &str, v6: bool) -> Vec<(SocketAddr, String)> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 || f[3] != "0A" {
            continue; // 0A is LISTEN
        }
        let Some((ip, port)) = f[1].split_once(':') else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(port, 16) else {
            continue;
        };
        let ip = if v6 {
            parse_v6(ip)
        } else {
            u32::from_str_radix(ip, 16)
                .ok()
                .map(|n| IpAddr::V4(Ipv4Addr::from(n.swap_bytes())))
        };
        if let Some(ip) = ip {
            out.push((SocketAddr::new(ip, port), f[9].to_string()));
        }
    }
    out
}

/// /proc writes an IPv6 address as four 32 bit words, each in the machine's byte order.
fn parse_v6(hex: &str) -> Option<IpAddr> {
    if hex.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for w in 0..4 {
        let word = u32::from_str_radix(&hex[w * 8..w * 8 + 8], 16).ok()?;
        bytes[w * 4..w * 4 + 4].copy_from_slice(&word.swap_bytes().to_be_bytes());
    }
    Some(IpAddr::V6(Ipv6Addr::from(bytes)))
}

/// An IPv4 address mapped into IPv6 counts as the IPv4 address, and `::` as `0.0.0.0`.
fn normal(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Placement {
    /// It listens where it was told to.
    Right,
    /// It does not listen yet.
    NotYet,
    /// It listens somewhere else, and not where it was told to.
    Wrong(String),
}

/// Judges a server's sockets: `ignore` holds its other ports, such as the management port.
pub fn judge(sockets: &[SocketAddr], address: &str, port: u16, ignore: &[u16]) -> Placement {
    let want = address.parse::<IpAddr>().map(normal).ok();
    if sockets.iter().any(|s| s.port() == port && Some(normal(s.ip())) == want) {
        return Placement::Right;
    }
    let elsewhere: Vec<String> = sockets
        .iter()
        .filter(|s| !ignore.contains(&s.port()))
        .map(|s| SocketAddr::new(normal(s.ip()), s.port()).to_string())
        .collect();
    if elsewhere.is_empty() {
        Placement::NotYet
    } else {
        Placement::Wrong(format!(
            "it listens on {} instead of {address}:{port}",
            elsewhere.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:7531 00000000:0000 0A 00000000:00000000 00:00000000 00000000   996        0 1111 1 0000000000000000 100 0 0 10 0\n   1: 00000000:63DD 00000000:0000 0A 00000000:00000000 00:00000000 00000000   996        0 2222 1 0000000000000000 100 0 0 10 0\n   2: 0100007F:7531 0100007F:C000 01 00000000:00000000 00:00000000 00000000   996        0 3333 1 0000000000000000 100 0 0 10 0\n";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000000000000000000000000000:63DD 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000   996        0 4444 1 0000000000000000 100 0 0 10 0\n   1: 0000000000000000FFFF00000100007F:7532 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000   996        0 5555 1 0000000000000000 100 0 0 10 0\n";

    #[test]
    fn parses_proc_tables() {
        let v4 = parse(TCP, false);
        assert_eq!(
            v4,
            vec![
                ("127.0.0.1:30001".parse().unwrap(), "1111".into()),
                ("0.0.0.0:25565".parse().unwrap(), "2222".into())
            ]
        );
        let v6 = parse(TCP6, true);
        assert_eq!(v6[0].0, "[::]:25565".parse().unwrap());
        assert_eq!(normal(v6[1].0.ip()), "127.0.0.1".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn judges_placement() {
        let s = |list: &[&str]| list.iter().map(|a| a.parse().unwrap()).collect::<Vec<SocketAddr>>();
        assert_eq!(
            judge(
                &s(&["127.0.0.1:30001", "127.0.0.1:30002"]),
                "127.0.0.1",
                30001,
                &[30002]
            ),
            Placement::Right
        );
        assert_eq!(judge(&s(&["[::]:25565"]), "0.0.0.0", 25565, &[]), Placement::Right);
        assert_eq!(
            judge(&s(&["127.0.0.1:30002"]), "127.0.0.1", 30001, &[30002]),
            Placement::NotYet
        );
        assert_eq!(judge(&s(&[]), "10.0.0.2", 30001, &[]), Placement::NotYet);
        // Pumpkin's silent fallback.
        assert_eq!(
            judge(&s(&["0.0.0.0:25565"]), "10.0.0.2", 30001, &[30002]),
            Placement::Wrong("it listens on 0.0.0.0:25565 instead of 10.0.0.2:30001".into())
        );
        // Every address is not the game address.
        assert!(matches!(
            judge(&s(&["0.0.0.0:30001"]), "10.0.0.2", 30001, &[]),
            Placement::Wrong(_)
        ));
    }
}
