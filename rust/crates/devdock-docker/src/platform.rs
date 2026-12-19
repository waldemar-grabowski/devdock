//! Everything that differs between macOS and Linux, in one place, so the rest of the core is
//! platform-neutral. Each item states what it does on each system.
use crate::ports::Listener;
use std::path::{Path, PathBuf};

/// Container runtime sockets to try, most specific first (after DOCKER_HOST).
/// macOS: Docker Desktop, OrbStack, Colima. Linux: rootless Docker and Podman under
/// $XDG_RUNTIME_DIR, Docker Desktop for Linux. Both: /var/run/docker.sock.
pub fn candidate_sockets() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    if let Ok(h) = std::env::var("DOCKER_HOST") { if let Some(p) = h.strip_prefix("unix://") { v.push(p.into()); } }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = &home {
        v.push(home.join(".docker/run/docker.sock"));      // Docker Desktop (macOS)
        v.push(home.join(".docker/desktop/docker.sock"));  // Docker Desktop (Linux)
        v.push(home.join(".orbstack/run/docker.sock"));
        v.push(home.join(".colima/default/docker.sock"));
    }
    if let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) {
        v.push(run.join("docker.sock"));                    // rootless Docker
        v.push(run.join("podman/podman.sock"));             // Podman's Docker-compatible API
    }
    v.push("/var/run/docker.sock".into());
    v.push("/run/podman/podman.sock".into());
    v
}

/// Where DevDock keeps its database. macOS: ~/Library/Application Support/DevDock.
/// Linux: $XDG_DATA_HOME/devdock, else ~/.local/share/devdock.
pub fn data_dir() -> PathBuf {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") { return home.join("Library/Application Support/DevDock"); }
    match std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(d) if d.is_absolute() => d.join("devdock"),
        _ => home.join(".local/share/devdock"),
    }
}

/// Listening TCP sockets on this machine. macOS: `lsof` (argv only). Linux: /proc/net/tcp{,6},
/// which needs no extra tool; owners are found through /proc/<pid>/fd where readable (other
/// users' processes show without a pid, like lsof without root).
pub async fn host_listeners() -> std::io::Result<Vec<Listener>> {
    if cfg!(target_os = "linux") {
        return tokio::task::spawn_blocking(|| linux_listeners(Path::new("/proc"))).await.map_err(std::io::Error::other);
    }
    let out = crate::runner::Cmd::new("/usr/sbin/lsof").args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"])
        .timeout(std::time::Duration::from_secs(10)).output().await?;
    // lsof exits 1 when nothing matched; that's an empty list, not an error.
    Ok(crate::ports::parse_lsof(&String::from_utf8_lossy(&out.stdout)))
}

/// Reads listeners from a /proc tree (a parameter so tests can use a fake one).
pub fn linux_listeners(proc_root: &Path) -> Vec<Listener> {
    let mut socks: Vec<(String, u16, u64)> = vec![];
    for (file, v6) in [("net/tcp", false), ("net/tcp6", true)] {
        if let Ok(t) = std::fs::read_to_string(proc_root.join(file)) { socks.extend(parse_proc_net_tcp(&t, v6)); }
    }
    let owners = socket_owners(proc_root);
    let mut v: Vec<Listener> = vec![];
    for (address, port, inode) in socks {
        let (pid, process) = owners.get(&inode).cloned().unwrap_or((0, String::new()));
        let l = Listener { pid, process, address, port };
        if !v.contains(&l) { v.push(l); }
    }
    v
}

/// LISTEN rows of /proc/net/tcp or tcp6 as (address, port, socket inode). Addresses are written
/// the way lsof writes them, so attribution treats both systems alike: `*`, `127.0.0.1`, `[::1]`.
pub fn parse_proc_net_tcp(text: &str, v6: bool) -> Vec<(String, u16, u64)> {
    let mut v = vec![];
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 || f[3] != "0A" { continue; }  // 0A = TCP_LISTEN
        let Some((addr_hex, port_hex)) = f[1].split_once(':') else { continue };
        let Ok(port @ 1..) = u16::from_str_radix(port_hex, 16) else { continue };
        let Ok(inode) = f[9].parse::<u64>() else { continue };
        let Some(address) = (if v6 { ipv6(addr_hex) } else { ipv4(addr_hex) }) else { continue };
        v.push((address, port, inode));
    }
    v
}

fn ipv4(hex: &str) -> Option<String> {
    if hex.len() != 8 { return None; }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let ip = std::net::Ipv4Addr::from(n.swap_bytes());  // kernel writes it in host (little-endian) order
    Some(if ip.is_unspecified() { "*".into() } else { ip.to_string() })
}

fn ipv6(hex: &str) -> Option<String> {
    if hex.len() != 32 { return None; }
    let mut b = [0u8; 16];
    for w in 0..4 {
        let n = u32::from_str_radix(&hex[w * 8..w * 8 + 8], 16).ok()?.swap_bytes();
        b[w * 4..w * 4 + 4].copy_from_slice(&n.to_be_bytes());
    }
    let ip = std::net::Ipv6Addr::from(b);
    Some(if ip.is_unspecified() { "*".into() } else if let Some(v4) = ip.to_ipv4_mapped() { v4.to_string() } else { format!("[{ip}]") })
}

/// socket inode → (pid, command) for every process whose fds we may read.
fn socket_owners(proc_root: &Path) -> std::collections::HashMap<u64, (u32, String)> {
    let mut m = std::collections::HashMap::new();
    let Ok(dir) = std::fs::read_dir(proc_root) else { return m };
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(fds) = std::fs::read_dir(e.path().join("fd")) else { continue };
        let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string();
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else { continue };
            let t = target.to_string_lossy();
            if let Some(inode) = t.strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse().ok()) {
                m.entry(inode).or_insert((pid, comm.clone()));
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0000 100 0 0 10 0
   1: 0100007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4343 1 0000 100 0 0 10 0
   2: 0100007F:9C40 0100007F:1538 01 00000000:00000000 00:00000000 00000000  1000        0 4444 1 0000 100 0 0 10 0
   3: 0100007F:0000 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4545 1 0000 100 0 0 10 0
";
    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5000 1 0000 100 0 0 10 0
   1: 00000000000000000000000001000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 5001 1 0000 100 0 0 10 0
   2: 0000000000000000FFFF00000100007F:0050 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 5002 1 0000 100 0 0 10 0
";

    #[test]
    fn parses_ipv4_listeners_only() {
        let v = parse_proc_net_tcp(TCP, false);
        assert_eq!(v, vec![("*".into(), 8080, 4242), ("127.0.0.1".into(), 5432, 4343)]);  // ESTABLISHED and port 0 skipped
    }

    #[test]
    fn parses_ipv6_like_lsof() {
        let v = parse_proc_net_tcp(TCP6, true);
        assert_eq!(v, vec![("*".into(), 8080, 5000), ("[::1]".into(), 22, 5001), ("127.0.0.1".into(), 80, 5002)]);
    }

    #[test]
    fn garbage_is_skipped() {
        assert!(parse_proc_net_tcp("header\nnot a row\n 0: zz:zz 0 0A a b c d e f\n", false).is_empty());
    }

    #[test]
    fn owners_from_fake_proc() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("net")).unwrap();
        std::fs::write(p.join("net/tcp"), TCP).unwrap();
        std::fs::create_dir_all(p.join("77/fd")).unwrap();
        std::fs::write(p.join("77/comm"), "nginx\n").unwrap();
        std::os::unix::fs::symlink("socket:[4242]", p.join("77/fd/3")).unwrap();
        let v = linux_listeners(p);
        assert!(v.contains(&Listener { pid: 77, process: "nginx".into(), address: "*".into(), port: 8080 }));
        assert!(v.contains(&Listener { pid: 0, process: String::new(), address: "127.0.0.1".into(), port: 5432 }));
    }

    #[test]
    fn data_dir_is_absolute_and_named() {
        let d = data_dir();
        assert!(d.to_string_lossy().to_lowercase().ends_with("devdock"));
    }
}
