//! Property: whatever is appended, in whatever interleaving of concurrent writers, a query returns
//! exactly those entries, newest first, ids strictly decreasing, timestamps non-increasing,
//! and each writer's own entries in the order it wrote them.
use devdock_store::{audit::{NewEntry, Outcome, Query}, Store};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]
    #[test]
    fn audit_order(writers in proptest::collection::vec(proptest::collection::vec("[a-z]{1,8}", 0..12), 1..5)) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let d = tempfile::tempdir().unwrap();
            let s = Store::open(d.path().join("p.sqlite")).await.unwrap();
            let tasks: Vec<_> = writers.iter().enumerate().map(|(w, targets)| {
                let s = s.clone(); let targets = targets.clone();
                tokio::spawn(async move {
                    for (i, t) in targets.into_iter().enumerate() {
                        s.audit_append(NewEntry { actor: format!("w{w}"), action: "test".into(), target: t, outcome: Outcome::Ok,
                            detail: serde_json::json!({"seq": i}) }).await.unwrap();
                    }
                })
            }).collect();
            for t in tasks { t.await.unwrap(); }
            let all = s.audit_query(Query { limit: Some(1000), ..Default::default() }).await.unwrap();
            let total: usize = writers.iter().map(Vec::len).sum();
            prop_assert_eq!(all.len(), total);
            for w in all.windows(2) { prop_assert!(w[0].id > w[1].id); prop_assert!(w[0].ts_ms >= w[1].ts_ms); }
            for (w, targets) in writers.iter().enumerate() {
                let mine: Vec<&NewEntry> = all.iter().rev().map(|e| &e.entry).filter(|e| e.actor == format!("w{w}")).collect();
                prop_assert_eq!(mine.iter().map(|e| e.target.clone()).collect::<Vec<_>>(), targets.clone());
                for (i, e) in mine.iter().enumerate() { prop_assert_eq!(&e.detail["seq"], &serde_json::json!(i)); }
            }
            Ok(())
        })?;
    }
}
