//! Cleanup executor (DD-045). Runs only a plan the user approved:
//! 1. `Approvals::approve(preview)` issues a one-time confirmation token for that plan id (the UI
//!    calls it when the user presses Confirm); tokens expire after `TOKEN_TTL`.
//! 2. `execute` consumes the token, re-plans from a fresh snapshot and refuses if the plan changed,
//!    refuses unless every volume in it was typed by name, then removes item by item (containers,
//!    images, volumes, build cache) without force. Failures don't stop the rest; every outcome is
//!    returned and written to the audit log.
use crate::cleanup::{ItemKind, OperationPreview, Options, PlanItem, Scope};
use devdock_store::{Store, audit::{NewEntry, Outcome}};
use std::{collections::HashMap, sync::Mutex, time::{Duration, Instant}};

pub const TOKEN_TTL: Duration = Duration::from_secs(300);

/// One-time confirmation tokens, in memory only (a restart forgets them, which is the safe side).
#[derive(Default)]
pub struct Approvals { tokens: Mutex<HashMap<String, (String, Instant)>> }

impl Approvals {
    /// Issues a token for exactly this plan.
    pub fn approve(&self, preview: &OperationPreview) -> String { self.approve_id(&preview.plan_id) }
    /// Same, by plan id (the FFI passes ids, not whole previews).
    pub fn approve_id(&self, plan_id: &str) -> String {
        let token = format!("{:016x}{:016x}", rand64(), rand64());
        let mut t = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        t.retain(|_, (_, at)| at.elapsed() < TOKEN_TTL);
        t.insert(token.clone(), (plan_id.to_string(), Instant::now()));
        token
    }
    /// Removes the token whatever happens; Ok only if it was issued for `plan_id` and is fresh.
    fn consume(&self, token: &str, plan_id: &str) -> Result<(), Refusal> {
        let mut t = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        match t.remove(token) {
            None => Err(Refusal::BadToken),
            Some((_, at)) if at.elapsed() >= TOKEN_TTL => Err(Refusal::BadToken),
            Some((p, _)) if p != plan_id => Err(Refusal::BadToken),
            Some(_) => Ok(()),
        }
    }
}

fn rand64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    h.finish()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Missing, used, expired, or issued for another plan.
    BadToken,
    /// The runtime changed since the preview; preview again.
    PlanChanged,
    /// Volumes whose names were not typed.
    VolumesNotConfirmed(Vec<String>),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadToken => write!(f, "this cleanup was not confirmed, or the confirmation expired; preview and confirm again"),
            Self::PlanChanged => write!(f, "containers, images or volumes changed since the preview; nothing was removed, preview again"),
            Self::VolumesNotConfirmed(v) => write!(f, "type the name of each volume to delete it: {}", v.join(", ")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemResult { pub item: PlanItem, pub error: Option<String> }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionReport {
    pub plan_id: String,
    pub outcome: Outcome,
    pub results: Vec<ItemResult>,
    pub freed_bytes: u64,
    pub refused: Option<Refusal>,
    pub audit_id: Option<i64>,
}

/// The mutating calls, separate so tests can inject failures.
pub trait Remover: Sync {
    fn remove_container(&self, id: &str) -> impl Future<Output = Result<(), String>> + Send;
    fn remove_image(&self, id: &str) -> impl Future<Output = Result<(), String>> + Send;
    fn remove_volume(&self, name: &str) -> impl Future<Output = Result<(), String>> + Send;
    fn prune_build_cache(&self) -> impl Future<Output = Result<u64, String>> + Send;
}

impl Remover for bollard::Docker {
    async fn remove_container(&self, id: &str) -> Result<(), String> {
        use bollard::query_parameters::RemoveContainerOptionsBuilder;
        // no force: a container that started running since the preview fails instead of being killed
        bollard::Docker::remove_container(self, id, Some(RemoveContainerOptionsBuilder::default().force(false).v(false).build())).await.map_err(|e| e.to_string())
    }
    async fn remove_image(&self, id: &str) -> Result<(), String> {
        use bollard::query_parameters::RemoveImageOptionsBuilder;
        bollard::Docker::remove_image(self, id, Some(RemoveImageOptionsBuilder::default().force(false).noprune(false).build()), None).await.map(|_| ()).map_err(|e| e.to_string())
    }
    async fn remove_volume(&self, name: &str) -> Result<(), String> {
        use bollard::query_parameters::RemoveVolumeOptionsBuilder;
        bollard::Docker::remove_volume(self, name, Some(RemoveVolumeOptionsBuilder::default().force(false).build())).await.map_err(|e| e.to_string())
    }
    async fn prune_build_cache(&self) -> Result<u64, String> {
        use bollard::query_parameters::PruneBuildOptionsBuilder;
        bollard::Docker::prune_build(self, Some(PruneBuildOptionsBuilder::default().all(false).build())).await
            .map(|r| r.space_reclaimed.unwrap_or(0).max(0) as u64).map_err(|e| e.to_string())
    }
}

fn scope_target(s: &Scope) -> String { match s { Scope::Project(n) => n.clone(), Scope::Runtime => "runtime".into() } }

/// Checks and runs an approved plan. `fresh` is the plan rebuilt from a new snapshot right now.
pub async fn run(remover: &impl Remover, store: &Store, approvals: &Approvals, fresh: &OperationPreview,
                 approved_plan_id: &str, token: &str, typed_volume_names: &[String]) -> Result<ExecutionReport, devdock_store::StoreError> {
    let target = scope_target(&fresh.scope);
    let refuse = |r: Refusal| ExecutionReport { plan_id: approved_plan_id.into(), outcome: Outcome::Refused, results: vec![], freed_bytes: 0, refused: Some(r), audit_id: None };
    let check = approvals.consume(token, approved_plan_id)
        .and_then(|_| if fresh.plan_id == approved_plan_id { Ok(()) } else { Err(Refusal::PlanChanged) })
        .and_then(|_| {
            let missing: Vec<String> = fresh.items.iter().filter(|i| i.kind == ItemKind::Volume)
                .filter(|i| !typed_volume_names.iter().any(|t| t == &i.id)).map(|i| i.id.clone()).collect();
            if missing.is_empty() { Ok(()) } else { Err(Refusal::VolumesNotConfirmed(missing)) }
        });
    if let Err(r) = check {
        let mut rep = refuse(r.clone());
        rep.audit_id = Some(store.audit_append(NewEntry { actor: "user".into(), action: "cleanup.execute".into(), target, outcome: Outcome::Refused,
            detail: serde_json::json!({ "plan_id": approved_plan_id, "reason": r.to_string() }) }).await?);
        return Ok(rep);
    }

    let mut results = vec![];
    let mut freed = 0u64;
    // order matters: containers release images and volumes
    let mut items = fresh.items.clone();
    items.sort_by_key(|i| i.kind);
    for item in items {
        let r = match item.kind {
            ItemKind::Container => remover.remove_container(&item.id).await.map(|_| item.bytes),
            ItemKind::Image => remover.remove_image(&item.id).await.map(|_| item.bytes),
            ItemKind::Volume => remover.remove_volume(&item.id).await.map(|_| item.bytes),
            ItemKind::BuildCache => remover.prune_build_cache().await,
        };
        match r { Ok(b) => { freed += b; results.push(ItemResult { item, error: None }) }, Err(e) => results.push(ItemResult { item, error: Some(e) }) }
    }
    let failed = results.iter().filter(|r| r.error.is_some()).count();
    let outcome = if failed == 0 { Outcome::Ok } else if failed == results.len() { Outcome::Failed } else { Outcome::Partial };
    let detail = serde_json::json!({
        "plan_id": approved_plan_id, "freed_bytes": freed,
        "items": results.iter().map(|r| serde_json::json!({ "kind": format!("{:?}", r.item.kind), "id": r.item.id, "name": r.item.name,
            "bytes": r.item.bytes, "error": r.error })).collect::<Vec<_>>(),
    });
    let audit_id = store.audit_append(NewEntry { actor: "user".into(), action: "cleanup.execute".into(), target, outcome, detail }).await?;
    Ok(ExecutionReport { plan_id: approved_plan_id.into(), outcome, results, freed_bytes: freed, refused: None, audit_id: Some(audit_id) })
}

/// Fresh snapshot, re-plan with the same scope and options, then `run` against the runtime.
#[allow(clippy::too_many_arguments)]
pub async fn execute(d: &bollard::Docker, store: &Store, approvals: &Approvals, scope: &Scope, opt: Options,
                     approved_plan_id: &str, token: &str, typed_volume_names: &[String]) -> Result<ExecutionReport, crate::engine::EngineError> {
    let fresh = crate::cleanup::preview(d, scope, opt).await?;
    run(d, store, approvals, &fresh, approved_plan_id, token, typed_volume_names).await
        .map_err(|e| crate::engine::EngineError::Io(std::io::Error::other(e.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as M;

    #[derive(Default)]
    struct Fake { calls: M<Vec<String>>, fail: Vec<&'static str> }
    impl Fake {
        fn res(&self, what: &str, id: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("{what} {id}"));
            if self.fail.contains(&id) { Err(format!("{id} is busy")) } else { Ok(()) }
        }
    }
    impl Remover for Fake {
        async fn remove_container(&self, id: &str) -> Result<(), String> { self.res("container", id) }
        async fn remove_image(&self, id: &str) -> Result<(), String> { self.res("image", id) }
        async fn remove_volume(&self, id: &str) -> Result<(), String> { self.res("volume", id) }
        async fn prune_build_cache(&self) -> Result<u64, String> { self.res("cache", "all").map(|_| 50) }
    }

    fn item(kind: ItemKind, id: &str, bytes: u64) -> PlanItem { PlanItem { kind, id: id.into(), name: id.into(), bytes, project: Some("t".into()), reason: String::new() } }
    fn preview(id: &str) -> OperationPreview {
        OperationPreview { plan_id: id.into(), scope: Scope::Project("t".into()), total_bytes: 0, kept: vec![],
            items: vec![item(ItemKind::Volume, "t_data", 100), item(ItemKind::Image, "img", 10), item(ItemKind::Container, "c1", 1), item(ItemKind::Container, "c2", 2)] }
    }
    async fn store() -> (tempfile::TempDir, Store) { let d = tempfile::tempdir().unwrap(); let s = Store::open(d.path().join("s.sqlite")).await.unwrap(); (d, s) }
    fn typed() -> Vec<String> { vec!["t_data".into()] }

    #[tokio::test]
    async fn runs_in_order_and_audits() {
        let (_d, s) = store().await;
        let (a, f, p) = (Approvals::default(), Fake::default(), preview("p1"));
        let tok = a.approve(&p);
        let r = run(&f, &s, &a, &p, "p1", &tok, &typed()).await.unwrap();
        assert_eq!(*f.calls.lock().unwrap(), vec!["container c1", "container c2", "image img", "volume t_data"]);
        assert_eq!((r.outcome, r.freed_bytes), (Outcome::Ok, 113));
        let log = s.audit_query(Default::default()).await.unwrap();
        assert_eq!((log[0].entry.action.as_str(), log[0].entry.target.as_str(), log[0].entry.outcome), ("cleanup.execute", "t", Outcome::Ok));
        assert_eq!(log[0].entry.detail["items"].as_array().unwrap().len(), 4);
        // the token is single use
        let r = run(&f, &s, &a, &p, "p1", &tok, &typed()).await.unwrap();
        assert_eq!(r.refused, Some(Refusal::BadToken));
        assert_eq!(f.calls.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn partial_failure_continues_and_is_recorded() {
        let (_d, s) = store().await;
        let (a, p) = (Approvals::default(), preview("p1"));
        let f = Fake { fail: vec!["c1"], ..Default::default() };
        let r = run(&f, &s, &a, &p, "p1", &a.approve(&p), &typed()).await.unwrap();
        assert_eq!(r.outcome, Outcome::Partial);
        assert_eq!(r.results.iter().filter(|r| r.error.is_some()).map(|r| r.item.id.as_str()).collect::<Vec<_>>(), vec!["c1"]);
        assert_eq!(r.freed_bytes, 112);
        let log = s.audit_query(Default::default()).await.unwrap();
        assert_eq!(log[0].entry.outcome, Outcome::Partial);
        assert_eq!(log[0].entry.detail["items"][0]["error"], "c1 is busy");
        let all = Fake { fail: vec!["c1", "c2", "img", "t_data"], ..Default::default() };
        assert_eq!(run(&all, &s, &a, &p, "p1", &a.approve(&p), &typed()).await.unwrap().outcome, Outcome::Failed);
    }

    #[tokio::test]
    async fn refusals_remove_nothing_and_are_audited() {
        let (_d, s) = store().await;
        let (a, f, p) = (Approvals::default(), Fake::default(), preview("p1"));
        // no token / wrong token
        assert_eq!(run(&f, &s, &a, &p, "p1", "nope", &typed()).await.unwrap().refused, Some(Refusal::BadToken));
        // token for another plan
        let other = a.approve(&preview("p0"));
        assert_eq!(run(&f, &s, &a, &p, "p1", &other, &typed()).await.unwrap().refused, Some(Refusal::BadToken));
        // runtime changed: fresh plan id differs from the approved one
        let tok = a.approve(&preview("p0"));
        assert_eq!(run(&f, &s, &a, &p, "p0", &tok, &typed()).await.unwrap().refused, Some(Refusal::PlanChanged));
        // volume not typed (or typed wrong)
        let r = run(&f, &s, &a, &p, "p1", &a.approve(&p), &["t_dat".into()]).await.unwrap();
        assert_eq!(r.refused, Some(Refusal::VolumesNotConfirmed(vec!["t_data".into()])));
        assert!(f.calls.lock().unwrap().is_empty());
        let log = s.audit_query(Default::default()).await.unwrap();
        assert_eq!(log.len(), 4);
        assert!(log.iter().all(|e| e.entry.outcome == Outcome::Refused));
    }

    #[test]
    fn tokens_differ() {
        let a = Approvals::default();
        let p = preview("p");
        assert_ne!(a.approve(&p), a.approve(&p));
    }
}
