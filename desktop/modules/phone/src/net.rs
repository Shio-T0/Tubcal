//! The threads the link lives on, and the way back to the interface's thread.

use std::future::Future;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::JoinHandle;

static RT: Mutex<Option<Runtime>> = Mutex::new(None);
static HANDLE: OnceLock<Handle> = OnceLock::new();

fn rt() -> &'static Handle {
    HANDLE.get_or_init(|| {
        let rt = Builder::new_multi_thread().worker_threads(2).thread_name("tubcal-phone").enable_all().build().expect("threads for the link");
        let h = rt.handle().clone();
        *RT.lock().unwrap_or_else(|e| e.into_inner()) = Some(rt);
        h
    })
}

pub fn go(f: impl Future<Output = ()> + Send + 'static) -> JoinHandle<()> {
    rt().spawn(f)
}

/// Runs something on the interface's thread and waits for what it says.
pub async fn on_ui<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    slint::invoke_from_event_loop(move || {
        let _ = tx.send(f());
    })
    .ok()?;
    rx.await.ok()
}

/// Reads and writes what the rooms keep, off both.
pub async fn aside<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

pub fn shutdown() {
    let end = super::line::hang_up();
    if let Some(rt) = RT.lock().unwrap_or_else(|e| e.into_inner()).take() {
        // the goodbye needs a moment to leave
        if let Some(e) = end {
            rt.block_on(async { _ = tokio::time::timeout(Duration::from_millis(700), e.close()).await });
        }
        rt.shutdown_timeout(Duration::from_millis(400));
    }
}
