use devdock_ffi::*;
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
struct L(AtomicU64);
impl EventListener for L { fn on_event(&self, _: u64) { self.0.fetch_add(1, Ordering::SeqCst); } }

#[test] fn sync_ok() { assert_eq!(DevDockEngine::new().version().unwrap(), "0.0.0-spike"); }
#[test] fn panic_is_error() { assert!(matches!(DevDockEngine::new().panic_now(), Err(FfiError::Internal{..}))); }
#[tokio::test] async fn async_echo() { assert_eq!(DevDockEngine::new().slow_echo("x".into(), 10).await.unwrap(), "x"); }
#[tokio::test] async fn events() {
    let e = DevDockEngine::new(); let l = Arc::new(L(AtomicU64::new(0)));
    e.subscribe(l.clone()).unwrap(); e.start_events(1000, 1000).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
    assert_eq!(l.0.load(Ordering::SeqCst), 1000);
}
