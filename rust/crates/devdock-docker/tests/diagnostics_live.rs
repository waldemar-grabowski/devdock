//! DD-081 against a live runtime: the report builds, mentions the runtime, and has no home path.
//! cargo test -p devdock-docker --test diagnostics_live -- --include-ignored
#[tokio::test]
#[ignore]
async fn live_report_is_redacted() {
    let i = devdock_docker::diagnostics::collect("test", vec![]).await;
    let r = devdock_docker::diagnostics::render(&i);
    println!("{r}");
    assert!(r.contains("## Container runtime") && r.contains("## Projects"));
    let home = std::env::var("HOME").unwrap();
    assert!(!r.contains(&home), "home folder leaked");
}
