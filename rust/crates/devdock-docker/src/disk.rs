//! Disk usage per compose project from the runtime's disk-usage endpoint (`/system/df`).
//! Read-only: nothing here deletes anything.
use crate::engine::{EngineError, PROJECT_LABEL};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct ImageItem { pub id: String, #[serde(default)] pub repo_tags: Option<Vec<String>>, #[serde(default)] pub labels: Option<HashMap<String, String>>, #[serde(default)] pub size: i64, #[serde(default)] pub shared_size: i64 }

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct MountItem { #[serde(default)] pub r#type: String, #[serde(default)] pub name: Option<String> }

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct ContainerItem {
    pub id: String,
    #[serde(default)] pub names: Option<Vec<String>>,
    #[serde(default)] pub state: Option<String>,
    #[serde(rename = "ImageID", default)] pub image_id: String,
    #[serde(default)] pub size_rw: Option<i64>,
    #[serde(default)] pub labels: Option<HashMap<String, String>>,
    #[serde(default)] pub mounts: Option<Vec<MountItem>>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct VolumeUsageData { #[serde(default)] pub size: i64, #[serde(default)] pub ref_count: i64 }

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
pub struct VolumeItem { pub name: String, #[serde(default)] pub labels: Option<HashMap<String, String>>, #[serde(default)] pub usage_data: Option<VolumeUsageData> }

/// The parts of `/system/df?verbose=1` this module reads.
#[derive(Debug, Default)]
pub struct DfSnapshot {
    pub images: Vec<ImageItem>,
    pub containers: Vec<ContainerItem>,
    pub volumes: Vec<VolumeItem>,
    pub build_cache_bytes: u64,
    pub build_cache_reclaimable_bytes: u64,
    /// The runtime's own totals (layers shared between images counted once).
    pub images_total_bytes: u64,
    pub volumes_total_bytes: u64,
    pub containers_total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageUse { pub id: String, pub tag: String, pub bytes: u64, /// Also used by another project or a non-compose container.
    pub shared: bool }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeUse { pub name: String, /// None when the runtime has not measured it (-1).
    pub bytes: Option<u64>, pub in_use: bool }

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectDisk {
    pub project: String,
    /// Writable layers of the project's containers.
    pub containers_bytes: u64,
    pub images: Vec<ImageUse>,
    /// Images used only by this project (shared ones are left out so totals don't double count).
    pub images_exclusive_bytes: u64,
    pub volumes: Vec<VolumeUse>,
    pub volumes_bytes: u64,
}

impl ProjectDisk { pub fn total_bytes(&self) -> u64 { self.containers_bytes + self.images_exclusive_bytes + self.volumes_bytes } }

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiskReport {
    /// Sorted by total, largest first.
    pub projects: Vec<ProjectDisk>,
    pub images_total_bytes: u64,
    pub volumes_total_bytes: u64,
    pub containers_total_bytes: u64,
    /// Build cache can't be attributed to a project; reported for the whole runtime.
    pub build_cache_bytes: u64,
    pub build_cache_reclaimable_bytes: u64,
}

fn pos(n: i64) -> u64 { n.max(0) as u64 }

/// Groups a df snapshot by compose project. Pure, so it is unit-tested without Docker.
pub fn aggregate(s: &DfSnapshot) -> DiskReport {
    let project_of = |l: &Option<HashMap<String, String>>| l.as_ref().and_then(|l| l.get(PROJECT_LABEL)).cloned();
    let mut by: BTreeMap<String, ProjectDisk> = BTreeMap::new();
    // which projects (or None = non-compose) use each image / volume
    let mut image_users: HashMap<&str, BTreeSet<Option<String>>> = HashMap::new();
    let mut volume_users: HashMap<&str, BTreeSet<Option<String>>> = HashMap::new();
    for c in &s.containers {
        let p = project_of(&c.labels);
        image_users.entry(&c.image_id).or_default().insert(p.clone());
        for m in c.mounts.iter().flatten().filter(|m| m.r#type == "volume") {
            if let Some(n) = &m.name { volume_users.entry(n).or_default().insert(p.clone()); }
        }
        if let Some(p) = p { by.entry(p.clone()).or_insert_with(|| ProjectDisk { project: p, ..Default::default() }).containers_bytes += pos(c.size_rw.unwrap_or(0)); }
    }
    for i in &s.images {
        let Some(users) = image_users.get(i.id.as_str()) else { continue };
        let shared = users.len() > 1;
        for p in users.iter().flatten() {
            let d = by.get_mut(p).expect("project from a container");
            let tag = i.repo_tags.as_ref().and_then(|t| t.first()).cloned().unwrap_or_else(|| i.id.chars().take(19).collect());
            d.images.push(ImageUse { id: i.id.clone(), tag, bytes: pos(i.size), shared });
            // unique bytes = size minus layers shared with other images
            if !shared { d.images_exclusive_bytes += pos(i.size - i.shared_size.max(0)); }
        }
    }
    for v in &s.volumes {
        let users = volume_users.get(v.name.as_str());
        let owner = project_of(&v.labels)
            .or_else(|| users.filter(|u| u.len() == 1).and_then(|u| u.iter().next().cloned().flatten()));
        let Some(p) = owner else { continue };
        let size = v.usage_data.as_ref().map(|u| u.size).filter(|s| *s >= 0).map(|s| s as u64);
        let in_use = v.usage_data.as_ref().is_some_and(|u| u.ref_count > 0);
        let d = by.entry(p.clone()).or_insert_with(|| ProjectDisk { project: p, ..Default::default() });
        d.volumes.push(VolumeUse { name: v.name.clone(), bytes: size, in_use });
        d.volumes_bytes += size.unwrap_or(0);
    }
    let mut projects: Vec<ProjectDisk> = by.into_values().collect();
    for p in &mut projects {
        p.images.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        p.volumes.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    }
    projects.sort_by(|a, b| b.total_bytes().cmp(&a.total_bytes()).then(a.project.cmp(&b.project)));
    DiskReport {
        projects,
        images_total_bytes: s.images_total_bytes,
        volumes_total_bytes: s.volumes_total_bytes,
        containers_total_bytes: s.containers_total_bytes,
        build_cache_bytes: s.build_cache_bytes,
        build_cache_reclaimable_bytes: s.build_cache_reclaimable_bytes,
    }
}

fn items<T: for<'de> Deserialize<'de>>(v: Option<Vec<serde_json::Value>>) -> Vec<T> {
    v.unwrap_or_default().into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect()
}

/// Fetches `/system/df?verbose=1`. Slow on big runtimes (it measures volumes), so callers make it cancellable.
pub async fn snapshot(d: &bollard::Docker) -> Result<DfSnapshot, EngineError> {
    use bollard::query_parameters::DataUsageOptionsBuilder;
    // measuring volumes can take a while; the default 10 s client timeout is too short
    let d = d.clone().with_timeout(std::time::Duration::from_secs(120));
    let r = d.df(Some(DataUsageOptionsBuilder::new().verbose(true).build())).await?;
    let bc = r.build_cache_usage.unwrap_or_default();
    let (iu, cu, vu) = (r.image_usage.unwrap_or_default(), r.container_usage.unwrap_or_default(), r.volume_usage.unwrap_or_default());
    Ok(DfSnapshot {
        images_total_bytes: pos(iu.total_size.unwrap_or(0)),
        containers_total_bytes: pos(cu.total_size.unwrap_or(0)),
        volumes_total_bytes: pos(vu.total_size.unwrap_or(0)),
        images: items(iu.items),
        containers: items(cu.items),
        volumes: items(vu.items),
        build_cache_bytes: pos(bc.total_size.unwrap_or(0)),
        build_cache_reclaimable_bytes: pos(bc.reclaimable.unwrap_or(0)),
    })
}

pub async fn disk_report(d: &bollard::Docker) -> Result<DiskReport, EngineError> { Ok(aggregate(&snapshot(d).await?)) }

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(p: &str) -> Option<HashMap<String, String>> { Some(HashMap::from([(PROJECT_LABEL.to_string(), p.to_string())])) }
    fn c(id: &str, img: &str, p: Option<&str>, rw: i64, vols: &[&str]) -> ContainerItem {
        ContainerItem { id: id.into(), names: None, state: Some("running".into()), image_id: img.into(), size_rw: Some(rw), labels: p.and_then(labels),
            mounts: Some(vols.iter().map(|v| MountItem { r#type: "volume".into(), name: Some(v.to_string()) }).collect()) }
    }
    fn img(id: &str, size: i64, shared: i64) -> ImageItem { ImageItem { id: id.into(), repo_tags: Some(vec![format!("{id}:latest")]), labels: None, size, shared_size: shared } }
    fn vol(n: &str, p: Option<&str>, size: i64, refs: i64) -> VolumeItem {
        VolumeItem { name: n.into(), labels: p.and_then(labels), usage_data: Some(VolumeUsageData { size, ref_count: refs }) }
    }

    fn snap() -> DfSnapshot {
        DfSnapshot {
            images: vec![img("pg", 300, 0), img("web", 100, 40), img("redis", 50, 0), img("orphan", 999, 0)],
            containers: vec![
                c("a1", "pg", Some("shop"), 10, &["shop_db"]),
                c("a2", "web", Some("shop"), 5, &["anon1"]),
                c("b1", "pg", Some("blog"), 7, &[]),
                c("b2", "redis", Some("blog"), 1, &[]),
                c("x", "redis", None, 2, &[]),
            ],
            volumes: vec![vol("shop_db", Some("shop"), 1000, 1), vol("anon1", None, 20, 1), vol("blog_old", Some("blog"), -1, 0), vol("loose", None, 5, 0)],
            build_cache_bytes: 77, build_cache_reclaimable_bytes: 70,
            images_total_bytes: 1400, volumes_total_bytes: 1025, containers_total_bytes: 25,
        }
    }

    #[test]
    fn groups_by_project() {
        let r = aggregate(&snap());
        assert_eq!(r.projects.iter().map(|p| p.project.as_str()).collect::<Vec<_>>(), vec!["shop", "blog"]);
        let shop = &r.projects[0];
        assert_eq!(shop.containers_bytes, 15);
        // pg is shared with blog: listed but not counted; web counts its unique 60 bytes
        assert_eq!(shop.images_exclusive_bytes, 60);
        assert!(shop.images.iter().find(|i| i.id == "pg").unwrap().shared);
        // labelled volume plus the anonymous one only shop mounts
        assert_eq!(shop.volumes.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), vec!["shop_db", "anon1"]);
        assert_eq!(shop.volumes_bytes, 1020);
        assert_eq!(shop.total_bytes(), 15 + 60 + 1020);
    }

    #[test]
    fn non_compose_users_make_images_shared_and_unmeasured_volumes_are_none() {
        let r = aggregate(&snap());
        let blog = r.projects.iter().find(|p| p.project == "blog").unwrap();
        assert!(blog.images.iter().all(|i| i.shared)); // pg with shop, redis with a plain container
        assert_eq!(blog.images_exclusive_bytes, 0);
        let old = blog.volumes.iter().find(|v| v.name == "blog_old").unwrap();
        assert_eq!((old.bytes, old.in_use), (None, false));
    }

    #[test]
    fn totals_and_unattributed_objects() {
        let r = aggregate(&snap());
        assert!(r.projects.iter().all(|p| p.images.iter().all(|i| i.id != "orphan") && p.volumes.iter().all(|v| v.name != "loose")));
        assert_eq!((r.containers_total_bytes, r.volumes_total_bytes, r.images_total_bytes), (25, 1025, 1400));
        assert_eq!((r.build_cache_bytes, r.build_cache_reclaimable_bytes), (77, 70));
    }

    #[test]
    fn empty_snapshot() { assert_eq!(aggregate(&DfSnapshot::default()), DiskReport::default()); }

    #[test]
    fn parses_daemon_items() {
        let c: ContainerItem = serde_json::from_str(r#"{"Id":"x","ImageID":"sha256:1","SizeRw":16384,"Labels":{"com.docker.compose.project":"p"},"Mounts":[{"Type":"volume","Name":"p_data"},{"Type":"bind","Source":"/x"}]}"#).unwrap();
        assert_eq!((c.image_id.as_str(), c.size_rw, c.mounts.unwrap().len()), ("sha256:1", Some(16384), 2));
        let v: VolumeItem = serde_json::from_str(r#"{"Name":"v","Labels":null,"UsageData":{"RefCount":1,"Size":-1}}"#).unwrap();
        assert_eq!(v.usage_data.unwrap().size, -1);
    }
}
