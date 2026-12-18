//! M0 spike S1 surface: one sync export, one async export, one callback
//! listener, one panicking export that must surface as `FfiError::Internal`.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("internal error: {message}")]
    Internal { message: String },
    #[error("cancelled")]
    Cancelled,
}

#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, seq: u64);
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime"))
}

fn guard<T>(f: impl FnOnce() -> T) -> Result<T, FfiError> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|p| FfiError::Internal {
        message: p.downcast_ref::<&str>().map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".into()),
    })
}

/// Cancellation handle for async exports. UniFFI's Swift side does not propagate
/// `Task` cancellation into Rust (D-001), so callers pass one of these and cancel it.
#[derive(uniffi::Object, Default)]
pub struct CancelToken {
    cancelled: std::sync::atomic::AtomicBool,
    notify: tokio::sync::Notify,
}

#[uniffi::export]
impl CancelToken {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> { Arc::new(Self::default()) }
    pub fn cancel(&self) -> Result<(), FfiError> {
        guard(|| { self.cancelled.store(true, std::sync::atomic::Ordering::SeqCst); self.notify.notify_waiters(); })
    }
    pub fn is_cancelled(&self) -> Result<bool, FfiError> { guard(|| self.flag()) }
}

impl CancelToken {
    fn flag(&self) -> bool { self.cancelled.load(std::sync::atomic::Ordering::SeqCst) }
    async fn cancelled(&self) {
        let n = self.notify.notified();
        if self.flag() { return; }
        n.await
    }
}

#[derive(uniffi::Object, Default)]
pub struct DevDockEngine {
    listener: Mutex<Option<Arc<dyn EventListener>>>,
}

#[uniffi::export]
impl DevDockEngine {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> { Arc::new(Self::default()) }

    pub fn version(&self) -> Result<String, FfiError> { guard(|| "0.0.0-spike".to_string()) }

    /// Async export; sleeps on the tokio runtime, then echoes.
    /// Cancelling `cancel` aborts the spawned task and returns `FfiError::Cancelled`.
    pub async fn slow_echo(&self, text: String, millis: u64, cancel: Option<Arc<CancelToken>>) -> Result<String, FfiError> {
        let mut task = runtime().spawn(async move { tokio::time::sleep(Duration::from_millis(millis)).await; text });
        let Some(c) = cancel else {
            return task.await.map_err(|e| FfiError::Internal { message: e.to_string() });
        };
        tokio::select! {
            r = &mut task => r.map_err(|e| FfiError::Internal { message: e.to_string() }),
            _ = c.cancelled() => { task.abort(); Err(FfiError::Cancelled) }
        }
    }

    pub fn subscribe(&self, listener: Arc<dyn EventListener>) -> Result<(), FfiError> {
        guard(|| *self.listener.lock().unwrap() = Some(listener))
    }

    /// Emits `count` events at `per_second` on a runtime task.
    pub fn start_events(&self, count: u64, per_second: u64) -> Result<(), FfiError> {
        let l = self.listener.lock().unwrap().clone().ok_or(FfiError::Internal { message: "no listener".into() })?;
        runtime().spawn(async move {
            let mut t = tokio::time::interval(Duration::from_micros(1_000_000 / per_second.max(1)));
            for i in 0..count { t.tick().await; l.on_event(i); }
        });
        Ok(())
    }

    pub fn panic_now(&self) -> Result<(), FfiError> { guard(|| panic!("spike panic")) }
}
