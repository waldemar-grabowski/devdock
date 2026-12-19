//! Static gate: the planner module must not contain a mutating runtime call.
#[test]
fn planner_source_has_no_mutating_calls() {
    let src = include_str!("../src/cleanup.rs");
    for banned in [".remove_", ".prune_", ".delete_", ".kill_", ".stop_container", ".create_", "Command::new", "Docker::connect"] {
        let hits: Vec<&str> = src.lines().filter(|l| l.contains(banned) && !l.trim_start().starts_with("//")).collect();
        assert!(hits.is_empty(), "cleanup.rs contains `{banned}`: {hits:?}");
    }
}
