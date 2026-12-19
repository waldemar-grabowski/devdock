//! Cleanup planner (DD-044): turns a disk-usage snapshot into an `OperationPreview` that lists the
//! exact objects a cleanup would remove and the bytes it would free. It is a pure function of the
//! snapshot: it takes no runtime handle, so it cannot change anything. Executing a plan is DD-045.
use crate::disk::{DfSnapshot, ImageItem};
use crate::engine::PROJECT_LABEL;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKind { Container, Image, Volume, BuildCache }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// One compose project: its stopped containers, then what only they used.
    Project(String),
    /// The whole runtime: stopped compose containers excluded; dangling images, unused build cache.
    Runtime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub images: bool,
    /// Off by default: volumes hold data.
    pub volumes: bool,
    /// Runtime scope only (build cache isn't per project).
    pub build_cache: bool,
}
impl Default for Options { fn default() -> Self { Options { images: true, volumes: false, build_cache: false } } }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    pub kind: ItemKind,
    /// Exact id the executor will pass to the runtime (volume name for volumes).
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub project: Option<String>,
    /// Why it qualifies, for the preview.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationPreview {
    /// Stable digest of scope and items; the executor refuses a plan whose id no longer matches.
    pub plan_id: String,
    pub scope: Scope,
    pub items: Vec<PlanItem>,
    pub total_bytes: u64,
    /// Things left out on purpose (running containers, volumes in use), for the preview.
    pub kept: Vec<String>,
}

fn pos(n: i64) -> u64 { n.max(0) as u64 }
fn label(l: &Option<HashMap<String, String>>) -> Option<&str> { l.as_ref()?.get(PROJECT_LABEL).map(String::as_str) }
fn short(id: &str) -> String { id.trim_start_matches("sha256:").chars().take(12).collect() }
fn image_name(i: &ImageItem) -> String {
    i.repo_tags.as_ref().and_then(|t| t.iter().find(|t| *t != "<none>:<none>")).cloned().unwrap_or_else(|| format!("<untagged> {}", short(&i.id)))
}

/// FNV-1a over the plan's content: deterministic across runs and builds.
fn digest(scope: &Scope, items: &[PlanItem]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut feed = |s: &str| for b in s.bytes().chain([0u8]) { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); };
    feed(&format!("{scope:?}"));
    for i in items { feed(&format!("{:?}", i.kind)); feed(&i.id); feed(&i.bytes.to_string()); }
    format!("{h:016x}")
}

/// Builds the preview. Never mutates anything: it only reads `s`.
pub fn plan(s: &DfSnapshot, scope: &Scope, opt: Options) -> OperationPreview {
    let in_scope = |p: Option<&str>| match scope { Scope::Project(n) => p == Some(n.as_str()), Scope::Runtime => false };
    let mut items = vec![];
    let mut kept = vec![];

    // 1. containers: stopped ones of the project (runtime scope removes no containers)
    let mut removed: HashSet<&str> = HashSet::new();
    for c in &s.containers {
        let p = label(&c.labels);
        if !in_scope(p) { continue; }
        let name = c.names.as_ref().and_then(|n| n.first()).map(|n| n.trim_start_matches('/').to_string()).unwrap_or_else(|| short(&c.id));
        if c.state.as_deref() == Some("running") || c.state.as_deref() == Some("restarting") || c.state.as_deref() == Some("paused") {
            kept.push(format!("container {name} is {}", c.state.as_deref().unwrap_or("?")));
            continue;
        }
        removed.insert(&c.id);
        items.push(PlanItem { kind: ItemKind::Container, id: c.id.clone(), name, bytes: pos(c.size_rw.unwrap_or(0)),
            project: p.map(String::from), reason: format!("stopped ({})", c.state.as_deref().unwrap_or("unknown")) });
    }
    let survives = |ids: &[&str]| ids.iter().any(|id| !removed.contains(id));

    // 2. images: no container left using them after step 1
    if opt.images {
        let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
        for c in &s.containers { users.entry(&c.image_id).or_default().push(&c.id); }
        for i in &s.images {
            let u = users.get(i.id.as_str()).map(Vec::as_slice).unwrap_or(&[]);
            if survives(u) { continue; }
            let dangling = i.repo_tags.as_ref().is_none_or(|t| t.is_empty() || t.iter().all(|t| t == "<none>:<none>"));
            let (ok, reason) = match scope {
                // used only by containers this plan removes, or built for the project and unused
                Scope::Project(n) => (!u.is_empty() || label(&i.labels) == Some(n.as_str()),
                    if u.is_empty() { "built for this project, unused".to_string() } else { "used only by containers removed above".to_string() }),
                Scope::Runtime => (dangling && u.is_empty(), "dangling (untagged, unused)".to_string()),
            };
            if ok {
                items.push(PlanItem { kind: ItemKind::Image, id: i.id.clone(), name: image_name(i),
                    bytes: pos(i.size - i.shared_size.max(0)), project: label(&i.labels).map(String::from), reason });
            }
        }
    }

    // 3. volumes: the project's, mounted by no container that survives
    if opt.volumes {
        let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
        for c in &s.containers {
            for m in c.mounts.iter().flatten().filter(|m| m.r#type == "volume") {
                if let Some(n) = &m.name { users.entry(n).or_default().push(&c.id); }
            }
        }
        for v in &s.volumes {
            let u = users.get(v.name.as_str()).map(Vec::as_slice).unwrap_or(&[]);
            let mine = in_scope(label(&v.labels)) || (!u.is_empty() && u.iter().all(|id| removed.contains(id)));
            if !mine { continue; }
            if survives(u) { kept.push(format!("volume {} is used by a running container", v.name)); continue; }
            let bytes = v.usage_data.as_ref().map_or(0, |d| pos(d.size));
            items.push(PlanItem { kind: ItemKind::Volume, id: v.name.clone(), name: v.name.clone(), bytes,
                project: label(&v.labels).map(String::from), reason: "not mounted by any remaining container; its data is deleted".into() });
        }
    } else if matches!(scope, Scope::Project(_)) {
        let n = s.volumes.iter().filter(|v| in_scope(label(&v.labels))).count();
        if n > 0 { kept.push(format!("{n} volume(s) kept (volumes not selected)")); }
    }

    // 4. build cache: runtime-wide, so only in the runtime scope; reclaimable part only
    if opt.build_cache && *scope == Scope::Runtime && s.build_cache_reclaimable_bytes > 0 {
        items.push(PlanItem { kind: ItemKind::BuildCache, id: "build-cache".into(), name: "Unused build cache".into(),
            bytes: s.build_cache_reclaimable_bytes, project: None, reason: "not used by any build in progress".into() });
    }

    items.sort_by(|a, b| (a.kind, b.bytes, &a.id).cmp(&(b.kind, a.bytes, &b.id)));
    OperationPreview { plan_id: digest(scope, &items), total_bytes: items.iter().map(|i| i.bytes).sum(), scope: scope.clone(), items, kept }
}

/// Snapshot (read-only `/system/df`) then plan.
pub async fn preview(d: &bollard::Docker, scope: &Scope, opt: Options) -> Result<OperationPreview, crate::engine::EngineError> {
    Ok(plan(&crate::disk::snapshot(d).await?, scope, opt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::*;

    fn l(p: &str) -> Option<HashMap<String, String>> { Some(HashMap::from([(PROJECT_LABEL.into(), p.into())])) }
    fn c(id: &str, p: Option<&str>, state: &str, img: &str, vols: &[&str]) -> ContainerItem {
        ContainerItem { id: id.into(), names: Some(vec![format!("/{id}")]), state: Some(state.into()), image_id: img.into(), size_rw: Some(10),
            labels: p.and_then(l), mounts: Some(vols.iter().map(|v| MountItem { r#type: "volume".into(), name: Some(v.to_string()) }).collect()) }
    }
    fn i(id: &str, tag: Option<&str>, p: Option<&str>) -> ImageItem {
        ImageItem { id: id.into(), repo_tags: tag.map(|t| vec![t.into()]), labels: p.and_then(l), size: 100, shared_size: 30 }
    }
    fn v(n: &str, p: Option<&str>, refs: i64) -> VolumeItem { VolumeItem { name: n.into(), labels: p.and_then(l), usage_data: Some(VolumeUsageData { size: 500, ref_count: refs }) } }

    fn snap() -> DfSnapshot {
        DfSnapshot {
            containers: vec![
                c("web", Some("shop"), "exited", "img-web", &["anon"]),
                c("db", Some("shop"), "running", "img-pg", &["shop_db"]),
                c("worker", Some("shop"), "exited", "img-pg", &[]),
                c("blog1", Some("blog"), "exited", "img-shared", &[]),
                c("shop-old", Some("shop"), "created", "img-shared", &[]),
            ],
            images: vec![i("img-web", Some("shop-web:latest"), None), i("img-pg", Some("postgres:16"), None),
                i("img-shared", Some("nginx:1"), None), i("img-built", Some("shop-api:latest"), Some("shop")),
                i("img-dangling", None, None), i("img-other", Some("redis:7"), None)],
            volumes: vec![v("shop_db", Some("shop"), 1), v("shop_cache", Some("shop"), 0), v("anon", None, 1), v("blog_data", Some("blog"), 0)],
            build_cache_bytes: 900, build_cache_reclaimable_bytes: 800, ..Default::default()
        }
    }
    fn ids(p: &OperationPreview, k: ItemKind) -> Vec<&str> { let mut v: Vec<&str> = p.items.iter().filter(|i| i.kind == k).map(|i| i.id.as_str()).collect(); v.sort(); v }

    #[test]
    fn project_plan_lists_exact_objects() {
        let p = plan(&snap(), &Scope::Project("shop".into()), Options { images: true, volumes: true, build_cache: false });
        assert_eq!(ids(&p, ItemKind::Container), vec!["shop-old", "web", "worker"]);
        // img-pg still used by running db; img-shared still used by blog1
        assert_eq!(ids(&p, ItemKind::Image), vec!["img-built", "img-web"]);
        // shop_db used by running db; anon only mounted by removed web
        assert_eq!(ids(&p, ItemKind::Volume), vec!["anon", "shop_cache"]);
        assert!(p.kept.iter().any(|k| k.contains("db is running")));
        assert!(p.kept.iter().any(|k| k.contains("shop_db")));
        assert_eq!(p.total_bytes, 3 * 10 + 2 * 70 + 2 * 500);
        assert!(ids(&p, ItemKind::BuildCache).is_empty());
    }

    #[test]
    fn volumes_and_images_are_opt_in() {
        let p = plan(&snap(), &Scope::Project("shop".into()), Options { images: false, volumes: false, build_cache: false });
        assert!(ids(&p, ItemKind::Image).is_empty() && ids(&p, ItemKind::Volume).is_empty());
        assert!(p.kept.iter().any(|k| k.contains("volume(s) kept")));
        assert_eq!(Options::default(), Options { images: true, volumes: false, build_cache: false });
    }

    #[test]
    fn never_touches_other_projects() {
        let p = plan(&snap(), &Scope::Project("shop".into()), Options { images: true, volumes: true, build_cache: true });
        assert!(p.items.iter().all(|i| !["blog1", "blog_data", "img-shared", "img-other", "img-dangling"].contains(&i.id.as_str())));
    }

    #[test]
    fn runtime_plan_only_dangling_and_cache() {
        let p = plan(&snap(), &Scope::Runtime, Options { images: true, volumes: true, build_cache: true });
        assert_eq!(p.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["img-dangling", "build-cache"]);
        assert_eq!(p.total_bytes, 70 + 800);
    }

    #[test]
    fn plan_id_is_stable_and_changes_with_content() {
        let s = snap();
        let o = Options::default();
        let a = plan(&s, &Scope::Project("shop".into()), o);
        assert_eq!(a.plan_id, plan(&s, &Scope::Project("shop".into()), o).plan_id);
        let mut s2 = snap(); s2.containers[0].size_rw = Some(11);
        assert_ne!(a.plan_id, plan(&s2, &Scope::Project("shop".into()), o).plan_id);
        assert_ne!(a.plan_id, plan(&s, &Scope::Project("blog".into()), o).plan_id);
    }

    #[test]
    fn empty_and_unknown_project() {
        let p = plan(&DfSnapshot::default(), &Scope::Runtime, Options::default());
        assert!(p.items.is_empty() && p.total_bytes == 0);
        assert!(plan(&snap(), &Scope::Project("nope".into()), Options { images: true, volumes: true, build_cache: false }).items.is_empty());
    }
}
