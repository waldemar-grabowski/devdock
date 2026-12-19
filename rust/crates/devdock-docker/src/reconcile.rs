//! State reconciliation (DD-080): one place that turns every source of truth (the initial list
//! after a connect, debounced events, periodic drift checks, wake-from-sleep nudges) into the
//! single snapshot the UI shows. Each source ends in a full relist, so the snapshot always
//! replaces the previous one: containers can't be duplicated or left behind as ghosts.
use crate::engine::Project;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// First list after (re)connecting.
    Connect,
    /// Container events arrived.
    Events,
    /// Periodic check with no events since the last list.
    DriftCheck,
    /// Asked to resync now (wake from sleep, user refresh).
    Nudge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resync {
    pub source: Source,
    /// The snapshot differs from the previous one.
    pub changed: bool,
    /// A change that no event announced (missed events, or the runtime changed while we slept).
    pub drift: bool,
}

#[derive(Debug, Default)]
pub struct Reconciler { last: Option<Vec<Project>>, pub drift_count: u64 }

impl Reconciler {
    /// Feeds a fresh full list. Returns the snapshot to publish (None when nothing changed and the
    /// sink already has it) and what happened.
    pub fn apply(&mut self, source: Source, list: Vec<Project>) -> (Option<Vec<Project>>, Resync) {
        let list = normalize(list);
        let changed = self.last.as_ref() != Some(&list);
        let drift = changed && self.last.is_some() && matches!(source, Source::DriftCheck | Source::Nudge);
        if drift { self.drift_count += 1; }
        // after a (re)connect always publish, so a consumer that marked its state stale gets a fresh one
        let publish = changed || source == Source::Connect;
        if changed { self.last = Some(list.clone()); }
        (publish.then_some(list), Resync { source, changed, drift })
    }

    pub fn last(&self) -> Option<&Vec<Project>> { self.last.as_ref() }
}

/// Sorted projects, containers sorted, and each container id at most once (first wins): even if
/// a runtime returns a container twice, the UI never shows it twice.
pub fn normalize(mut list: Vec<Project>) -> Vec<Project> {
    let mut seen = HashSet::new();
    for p in &mut list {
        p.containers.retain(|c| seen.insert(c.id.clone()));
        p.containers.sort_by(|a, b| (&a.service, &a.name, &a.id).cmp(&(&b.service, &b.name, &b.id)));
    }
    list.retain(|p| !p.containers.is_empty());
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Container;
    use proptest::prelude::*;

    fn c(id: &str, svc: &str, state: &str) -> Container {
        Container { id: id.into(), name: format!("n-{id}"), service: svc.into(), state: state.into(), status: String::new(), ports: vec![] }
    }
    fn p(name: &str, cs: Vec<Container>) -> Project { Project { name: name.into(), working_dir: None, config_files: vec![], broken: None, containers: cs } }

    #[test]
    fn publishes_on_connect_and_changes_only() {
        let mut r = Reconciler::default();
        let a = vec![p("shop", vec![c("1", "web", "running")])];
        let (out, rs) = r.apply(Source::Connect, a.clone());
        assert!(out.is_some() && rs.changed && !rs.drift);
        assert!(r.apply(Source::Events, a.clone()).0.is_none());
        assert!(r.apply(Source::DriftCheck, a.clone()).0.is_none());
        // a reconnect republishes even if equal (consumers clear their stale mark)
        assert!(r.apply(Source::Connect, a.clone()).0.is_some());
        assert_eq!(r.drift_count, 0);
    }

    #[test]
    fn unannounced_change_is_drift() {
        let mut r = Reconciler::default();
        r.apply(Source::Connect, vec![p("shop", vec![c("1", "web", "running")])]);
        let (out, rs) = r.apply(Source::DriftCheck, vec![p("shop", vec![c("1", "web", "exited")])]);
        assert!(out.is_some() && rs.drift);
        let (_, rs) = r.apply(Source::Nudge, vec![]);
        assert!(rs.drift && rs.changed);
        let (_, rs) = r.apply(Source::Events, vec![p("blog", vec![c("2", "db", "running")])]);
        assert!(rs.changed && !rs.drift);
        assert_eq!(r.drift_count, 2);
    }

    #[test]
    fn duplicates_and_empty_projects_are_dropped() {
        let n = normalize(vec![p("b", vec![c("1", "web", "running"), c("1", "web", "running")]), p("a", vec![c("1", "x", "running")]), p("c", vec![])]);
        assert_eq!(n.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(n[0].containers.len(), 1);
    }

    fn arb_list() -> impl Strategy<Value = Vec<Project>> {
        proptest::collection::vec((0u8..4, 0u8..12, prop_oneof![Just("running"), Just("exited")]), 0..20).prop_map(|v| {
            let mut ps: Vec<Project> = (0..4).map(|i| p(&format!("p{i}"), vec![])).collect();
            for (pi, id, st) in v { ps[pi as usize].containers.push(c(&id.to_string(), "s", st)); }
            ps
        })
    }

    proptest! {
        /// Whatever order and sources the lists arrive in, the published state always equals the
        /// normalized latest list: no ghost from an older list, no duplicate id.
        #[test]
        fn published_state_is_latest(lists in proptest::collection::vec((arb_list(), 0u8..4), 1..25)) {
            let mut r = Reconciler::default();
            let mut shown: Option<Vec<Project>> = None;
            for (l, s) in lists {
                let src = [Source::Connect, Source::Events, Source::DriftCheck, Source::Nudge][s as usize];
                if let (Some(out), _) = r.apply(src, l.clone()) { shown = Some(out); }
                let expect = normalize(l);
                if shown.is_some() || !expect.is_empty() { prop_assert_eq!(shown.as_ref().unwrap(), &expect); }
                let ids: Vec<&String> = shown.iter().flatten().flat_map(|p| p.containers.iter().map(|c| &c.id)).collect();
                let uniq: HashSet<&String> = ids.iter().copied().collect();
                prop_assert_eq!(ids.len(), uniq.len());
            }
        }
    }
}
