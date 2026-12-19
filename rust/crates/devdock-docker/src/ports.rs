//! Port and process attribution: which host TCP ports are listening, which process holds each,
//! and which compose project/service publishes it. Host listeners come from `lsof` (no root, so
//! only the current user's processes are visible; Docker's forwarder runs as the user on macOS).
use crate::engine::{EngineError, Project};
use std::collections::{BTreeMap, BTreeSet};

/// One published port of a container (`host_port` -> `container_port`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PortBinding {
    pub host_ip: String,
    pub host_port: u16,
    pub container_port: u16,
    pub protocol: String,
}

/// A TCP listening socket on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub pid: u32,
    pub process: String,
    /// Listening address as lsof prints it without the port: `*`, `127.0.0.1`, `[::1]`.
    pub address: String,
    pub port: u16,
}

/// A host port with whoever holds it and, if a compose container publishes it, which one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortEntry {
    pub port: u16,
    pub pid: Option<u32>,
    pub process: Option<String>,
    /// Addresses the port listens on (deduplicated).
    pub addresses: Vec<String>,
    pub project: Option<String>,
    pub service: Option<String>,
    pub container_id: Option<String>,
    pub container_port: Option<u16>,
    /// The process is a container runtime's port forwarder (Docker Desktop, OrbStack, Colima).
    pub held_by_runtime: bool,
    /// A compose container wants this port but a non-runtime process holds it, or a published
    /// port has no listener at all (the container is not running or forwarding failed).
    pub conflict: bool,
}

/// Process names of container runtimes' port forwarders.
pub const RUNTIME_FORWARDERS: [&str; 7] =
    ["com.docker.backend", "com.docker.vpnkit", "vpnkit-bridge", "com.docker.supervisor", "OrbStack Helper", "limactl", "ssh"];

pub fn is_runtime_process(name: &str) -> bool {
    RUNTIME_FORWARDERS.iter().any(|f| name == *f || name.starts_with(f))
}

/// Published host ports from the API's port list, deduplicated (Docker lists IPv4 and IPv6 separately).
pub fn bindings(ports: &[bollard::models::PortSummary]) -> Vec<PortBinding> {
    let set: BTreeSet<PortBinding> = ports.iter().filter_map(|p| Some(PortBinding {
        host_ip: p.ip.clone().unwrap_or_default(),
        host_port: p.public_port?,
        container_port: p.private_port,
        protocol: p.typ.map(|t| t.to_string()).unwrap_or_else(|| "tcp".into()),
    })).collect();
    // keep one entry per (host_port, container_port, protocol), preferring the IPv4 address
    let mut seen = BTreeMap::new();
    for b in set {
        seen.entry((b.host_port, b.container_port, b.protocol.clone()))
            .and_modify(|e: &mut PortBinding| if e.host_ip.contains(':') && !b.host_ip.contains(':') { *e = b.clone() })
            .or_insert(b);
    }
    seen.into_values().collect()
}

/// Parses `lsof -nP -iTCP -sTCP:LISTEN -F pcn` output. Deduplicates (pid, address, port).
pub fn parse_lsof(out: &str) -> Vec<Listener> {
    let (mut pid, mut cmd) = (0u32, String::new());
    let mut v: Vec<Listener> = vec![];
    for line in out.lines() {
        let (tag, rest) = line.split_at(line.chars().next().map_or(0, char::len_utf8)); // not bytes: lsof names can be any UTF-8 (DD-082)
        match tag {
            "p" => { pid = rest.parse().unwrap_or(0); cmd.clear(); }
            "c" => cmd = rest.to_string(),
            "n" => {
                let Some((addr, port)) = rest.rsplit_once(':') else { continue };
                let Ok(port @ 1..) = port.parse::<u16>() else { continue };
                let l = Listener { pid, process: cmd.clone(), address: addr.to_string(), port };
                if !v.contains(&l) { v.push(l); }
            }
            _ => {}
        }
    }
    v
}

/// Lists listening TCP sockets with `/usr/sbin/lsof` (argv only, no shell).
pub async fn host_listeners() -> Result<Vec<Listener>, EngineError> {
    let out = crate::runner::Cmd::new("/usr/sbin/lsof").args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"])
        .timeout(std::time::Duration::from_secs(10)).output().await.map_err(EngineError::Io)?;
    // lsof exits 1 when nothing matched; that's an empty list, not an error.
    Ok(parse_lsof(&String::from_utf8_lossy(&out.stdout)))
}

/// Joins host listeners with the ports compose containers publish. One entry per TCP port, sorted.
pub fn attribute(projects: &[Project], listeners: &[Listener]) -> Vec<PortEntry> {
    let mut by_port: BTreeMap<u16, PortEntry> = BTreeMap::new();
    for l in listeners {
        let e = by_port.entry(l.port).or_insert_with(|| PortEntry {
            port: l.port, pid: None, process: None, addresses: vec![], project: None, service: None,
            container_id: None, container_port: None, held_by_runtime: false, conflict: false,
        });
        if !e.addresses.contains(&l.address) { e.addresses.push(l.address.clone()); }
        // prefer a non-runtime holder: if anything else holds the port, that's what the user needs to see
        let runtime = is_runtime_process(&l.process);
        if e.pid.is_none() || (e.held_by_runtime && !runtime) {
            e.pid = Some(l.pid); e.process = Some(l.process.clone()); e.held_by_runtime = runtime;
        }
    }
    for p in projects {
        for c in &p.containers {
            for b in c.ports.iter().filter(|b| b.protocol == "tcp") {
                let e = by_port.entry(b.host_port).or_insert_with(|| PortEntry {
                    port: b.host_port, pid: None, process: None, addresses: vec![], project: None, service: None,
                    container_id: None, container_port: None, held_by_runtime: false, conflict: false,
                });
                e.project = Some(p.name.clone());
                e.service = Some(c.service.clone());
                e.container_id = Some(c.id.clone());
                e.container_port = Some(b.container_port);
            }
        }
    }
    for e in by_port.values_mut() {
        e.conflict = e.project.is_some() && (e.pid.is_none() || !e.held_by_runtime);
    }
    by_port.into_values().collect()
}

/// Compose projects plus host listeners, attributed.
pub async fn port_map(d: &bollard::Docker) -> Result<Vec<PortEntry>, EngineError> {
    let (projects, listeners) = tokio::try_join!(crate::engine::list_projects(d), host_listeners())?;
    let running: Vec<Project> = projects.into_iter().map(|mut p| { p.containers.retain(|c| c.state == "running"); p }).collect();
    Ok(attribute(&running, &listeners))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Container;

    const LSOF: &str = "p718\ncControlCenter\nf9\nn*:7000\nf10\nn*:7000\np60234\nccom.docker.backend\nf101\nn*:8084\nf102\nn[::]:8084\np900\ncnode\nf20\nn127.0.0.1:3000\n";

    fn project(port: u16) -> Project {
        Project { name: "shop".into(), working_dir: None, config_files: vec![], broken: None, containers: vec![Container {
            id: "c1".into(), name: "shop-web-1".into(), service: "web".into(), state: "running".into(), status: "Up".into(),
            ports: vec![PortBinding { host_ip: "0.0.0.0".into(), host_port: port, container_port: 80, protocol: "tcp".into() }],
        }] }
    }

    #[test]
    fn parses_lsof_and_dedups() {
        let mut l = parse_lsof(LSOF);
        l.sort_by_key(|x| (x.port, x.address.clone()));
        assert_eq!(l.len(), 4);
        assert_eq!(l[0], Listener { pid: 900, process: "node".into(), address: "127.0.0.1".into(), port: 3000 });
        assert_eq!(l[1].port, 7000);
        assert_eq!((l[2].process.as_str(), l[2].address.as_str()), ("com.docker.backend", "*"));
        assert_eq!(l[3].address, "[::]");
    }

    #[test]
    fn attributes_runtime_ports_to_projects() {
        let l = parse_lsof(LSOF);
        let e = attribute(&[project(8084)], &l);
        let p = e.iter().find(|e| e.port == 8084).unwrap();
        assert_eq!((p.project.as_deref(), p.service.as_deref(), p.container_port), (Some("shop"), Some("web"), Some(80)));
        assert!(p.held_by_runtime && !p.conflict);
        assert_eq!(p.addresses, vec!["*", "[::]"]);
        let n = e.iter().find(|e| e.port == 3000).unwrap();
        assert_eq!((n.process.as_deref(), n.project.as_deref(), n.conflict), (Some("node"), None, false));
        assert_eq!(e.iter().map(|e| e.port).collect::<Vec<_>>(), vec![3000, 7000, 8084]);
    }

    #[test]
    fn flags_conflicts() {
        let l = parse_lsof(LSOF);
        // published 3000 but node holds it
        let e = attribute(&[project(3000)], &l);
        let c = e.iter().find(|e| e.port == 3000).unwrap();
        assert!(c.conflict && !c.held_by_runtime);
        assert_eq!(c.process.as_deref(), Some("node"));
        // published 9999 with no listener at all
        let e = attribute(&[project(9999)], &l);
        assert!(e.iter().find(|e| e.port == 9999).unwrap().conflict);
    }

    #[test]
    fn non_runtime_holder_wins() {
        let l = vec![
            Listener { pid: 1, process: "com.docker.backend".into(), address: "*".into(), port: 80 },
            Listener { pid: 2, process: "nginx".into(), address: "127.0.0.1".into(), port: 80 },
        ];
        let e = attribute(&[], &l);
        assert_eq!((e[0].pid, e[0].held_by_runtime), (Some(2), false));
    }

    #[test]
    fn bindings_dedup_ipv6() {
        use bollard::models::{PortSummary, PortSummaryTypeEnum};
        let ps = vec![
            PortSummary { ip: Some("::".into()), private_port: 80, public_port: Some(8084), typ: Some(PortSummaryTypeEnum::TCP) },
            PortSummary { ip: Some("0.0.0.0".into()), private_port: 80, public_port: Some(8084), typ: Some(PortSummaryTypeEnum::TCP) },
            PortSummary { ip: None, private_port: 3306, public_port: None, typ: Some(PortSummaryTypeEnum::TCP) },
        ];
        assert_eq!(bindings(&ps), vec![PortBinding { host_ip: "0.0.0.0".into(), host_port: 8084, container_port: 80, protocol: "tcp".into() }]);
    }
}
