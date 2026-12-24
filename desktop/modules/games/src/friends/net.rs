//! The threads the friends' games talk on, started when the first one needs
//! them, and the way back to the interface's thread.

use std::future::Future;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::JoinHandle;

static RT: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();
static HANDLE: OnceLock<Handle> = OnceLock::new();

fn rt() -> &'static Handle {
    HANDLE.get_or_init(|| {
        let rt = Builder::new_multi_thread().worker_threads(2).thread_name("tubcal-games").enable_all().build().expect("threads for the games");
        let h = rt.handle().clone();
        let _ = RT.set(Mutex::new(Some(rt)));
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

/// Waits for something here, on the way out only.
pub fn wait(most: Duration, f: impl Future<Output = ()>) {
    rt().block_on(async {
        let _ = tokio::time::timeout(most, f).await;
    });
}

pub fn shutdown() {
    super::code::shutdown();
    if let Some(rt) = RT.get().and_then(|r| r.lock().ok().and_then(|mut r| r.take())) {
        rt.shutdown_timeout(Duration::from_millis(400));
    }
}
