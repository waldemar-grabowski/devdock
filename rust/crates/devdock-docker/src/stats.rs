//! Resource usage per compose container, computed like `docker stats`.
use crate::engine::{list_projects, EngineError};
use bollard::{Docker, models::ContainerStatsResponse, query_parameters::StatsOptionsBuilder};
use futures_util::{StreamExt, future::join_all};
use std::{collections::HashMap, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usage {
    /// Percent of one CPU (200 = two full cores), like `docker stats`.
    pub cpu_percent: f64,
    /// Memory in use, excluding page cache (`usage - inactive_file`), like `docker stats`.
    pub memory_bytes: u64,
    pub memory_limit_bytes: u64,
}

/// CPU % and memory from one stats sample (which carries the previous CPU sample in `precpu_stats`).
pub fn usage(s: &ContainerStatsResponse) -> Option<Usage> {
    let cpu = s.cpu_stats.as_ref()?;
    let pre = s.precpu_stats.as_ref();
    let total = cpu.cpu_usage.as_ref()?.total_usage? as f64;
    let pre_total = pre.and_then(|p| p.cpu_usage.as_ref()?.total_usage).unwrap_or(0) as f64;
    let sys = cpu.system_cpu_usage.unwrap_or(0) as f64;
    let pre_sys = pre.and_then(|p| p.system_cpu_usage).unwrap_or(0) as f64;
    let cpus = cpu.online_cpus.filter(|n| *n > 0)
        .or_else(|| cpu.cpu_usage.as_ref()?.percpu_usage.as_ref().map(|v| v.len() as u32))
        .unwrap_or(1) as f64;
    let (dc, ds) = (total - pre_total, sys - pre_sys);
    let cpu_percent = if dc > 0.0 && ds > 0.0 { dc / ds * cpus * 100.0 } else { 0.0 };
    let mem = s.memory_stats.as_ref()?;
    let used = mem.usage.unwrap_or(0);
    let cache = mem.stats.as_ref().and_then(|m| m.get("inactive_file").or_else(|| m.get("total_inactive_file")).copied()).unwrap_or(0);
    Some(Usage { cpu_percent, memory_bytes: used.saturating_sub(cache), memory_limit_bytes: mem.limit.unwrap_or(0) })
}

/// One sample for every running compose container, fetched in parallel. Containers that
/// stop between listing and sampling are left out.
pub async fn sample(d: &Docker) -> Result<HashMap<String, Usage>, EngineError> {
    let ids: Vec<String> = list_projects(d).await?.into_iter().flat_map(|p| p.containers)
        .filter(|c| c.state == "running").map(|c| c.id).collect();
    let futs = ids.into_iter().map(|id| async move {
        let opts = StatsOptionsBuilder::default().stream(false).one_shot(false).build();
        let s = Box::pin(d.stats(&id, Some(opts))).next().await?.ok()?;
        Some((id, usage(&s)?))
    });
    Ok(join_all(futs).await.into_iter().flatten().collect())
}

pub trait StatsSink: Send + Sync + 'static {
    fn stats(&self, usage: HashMap<String, Usage>);
}

/// Samples every `interval` until dropped. Errors (Docker gone) skip a round silently:
/// the project watcher already reports the connection state.
pub async fn watch_stats(sink: impl StatsSink, interval: Duration) {
    let mut client: Option<Docker> = None;
    loop {
        if client.is_none() {
            if let Ok(sock) = crate::engine::socket() { client = crate::connect(&sock).await.ok(); }
        }
        if let Some(d) = &client {
            match sample(d).await { Ok(u) => sink.stats(u), Err(_) => client = None }  // reconnect next round
        }
        tokio::time::sleep(interval).await;
    }
}
