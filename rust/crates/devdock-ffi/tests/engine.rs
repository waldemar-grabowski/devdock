use devdock_ffi::*;
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
struct L(AtomicU64);
impl EventListener for L { fn on_event(&self, _: u64) { self.0.fetch_add(1, Ordering::SeqCst); } }

#[test] fn sync_ok() { assert_eq!(DevDockEngine::new().version().unwrap(), "0.0.0-spike"); }
#[test] fn panic_is_error() { assert!(matches!(DevDockEngine::new().panic_now(), Err(FfiError::Internal{..}))); }
#[tokio::test] async fn async_echo() { assert_eq!(DevDockEngine::new().slow_echo("x".into(), 10, None).await.unwrap(), "x"); }
#[tokio::test] async fn events() {
    let e = DevDockEngine::new(); let l = Arc::new(L(AtomicU64::new(0)));
    e.subscribe(l.clone()).unwrap(); e.start_events(1000, 1000).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
    assert_eq!(l.0.load(Ordering::SeqCst), 1000);
}
#[tokio::test] async fn async_cancel() {
    let e = DevDockEngine::new(); let c = CancelToken::new(); let c2 = c.clone();
    tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_millis(50)).await; c2.cancel().unwrap(); });
    let t = std::time::Instant::now();
    assert!(matches!(e.slow_echo("x".into(), 2000, Some(c)).await, Err(FfiError::Cancelled)));
    assert!(t.elapsed() < std::time::Duration::from_millis(500));
}
#[tokio::test] async fn cancel_before_start() {
    let c = CancelToken::new(); c.cancel().unwrap();
    assert!(matches!(DevDockEngine::new().slow_echo("x".into(), 2000, Some(c)).await, Err(FfiError::Cancelled)));
}
