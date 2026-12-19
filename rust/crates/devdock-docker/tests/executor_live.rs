//! Executor against a real runtime, on spikes/cleanup-compose only.
//! cargo test -p devdock-docker --test executor_live -- --include-ignored --nocapture
use devdock_docker::{cleanup::{self, ItemKind, Options, Scope}, disk, engine, executor::{self, Approvals, Refusal}};
use devdock_store::{Store, audit::Outcome};
use std::path::Path;

const P: &str = "devdock-cleanup-test";

/// Everything that is not the test project's.
async fn others(d: &bollard::Docker) -> (Vec<String>, Vec<String>) {
    let s = disk::snapshot(d).await.unwrap();
    let lab = |l: &Option<std::collections::HashMap<String, String>>| l.as_ref().and_then(|l| l.get(engine::PROJECT_LABEL)).cloned();
    let mut c: Vec<String> = s.containers.iter().filter(|c| lab(&c.labels).as_deref() != Some(P)).map(|c| format!("{} {:?}", c.id, c.state)).collect();
    let mut v: Vec<String> = s.volumes.iter().filter(|v| !v.name.starts_with(P)).map(|v| v.name.clone()).collect();
    c.sort(); v.sort();
    (c, v)
}

#[tokio::test] #[ignore]
async fn removes_only_the_approved_plan() {
    let bin = devdock_docker::resolve_docker_bin().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spikes/cleanup-compose");
    let compose = |a: &[&str]| assert!(devdock_docker::compose(&bin, &dir, a).unwrap().status.success());
    compose(&["up", "-d"]);
    let d = devdock_docker::connect(&engine::socket().unwrap()).await.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path().join("t.sqlite")).await.unwrap();
    let approvals = Approvals::default();
    let scope = Scope::Project(P.into());
    let opt = Options { images: true, volumes: true, build_cache: false };

    // running: the plan has no container and keeps the volume
    let p = cleanup::preview(&d, &scope, opt).await.unwrap();
    assert!(p.items.is_empty(), "{:?}", p.items);

    compose(&["stop"]);
    let before = others(&d).await;
    let p = cleanup::preview(&d, &scope, opt).await.unwrap();
    assert!(p.items.iter().any(|i| i.kind == ItemKind::Volume));

    // a stale plan is refused: approve, then change the project, then execute
    let tok = approvals.approve(&p);
    compose(&["start"]);
    let r = executor::execute(&d, &store, &approvals, &scope, opt, &p.plan_id, &tok, &[format!("{P}_data")]).await.unwrap();
    assert_eq!(r.refused, Some(Refusal::PlanChanged));
    compose(&["stop"]);

    // volume name not typed: refused
    let p = cleanup::preview(&d, &scope, opt).await.unwrap();
    let r = executor::execute(&d, &store, &approvals, &scope, opt, &p.plan_id, &approvals.approve(&p), &[]).await.unwrap();
    assert!(matches!(r.refused, Some(Refusal::VolumesNotConfirmed(_))));

    // confirmed
    let r = executor::execute(&d, &store, &approvals, &scope, opt, &p.plan_id, &approvals.approve(&p), &[format!("{P}_data")]).await.unwrap();
    for i in &r.results { println!("  {:?} {} -> {:?}", i.item.kind, i.item.name, i.error); }
    assert_eq!(r.outcome, Outcome::Ok);
    let after = cleanup::preview(&d, &scope, opt).await.unwrap();
    assert!(after.items.is_empty());
    assert!(engine::list_projects(&d).await.unwrap().iter().all(|x| x.name != P));
    assert_eq!(others(&d).await, before, "something outside the test project changed");
    let log = store.audit_query(Default::default()).await.unwrap();
    assert_eq!(log.iter().map(|e| e.entry.outcome).collect::<Vec<_>>(), vec![Outcome::Ok, Outcome::Refused, Outcome::Refused]);
    compose(&["down", "-v"]);
}
