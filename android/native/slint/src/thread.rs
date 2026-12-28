//! One thread that a room's whole work runs on, as it does on the window's thread on
//! a computer: what's asked of it, its timers, and the futures that wait on it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::task::{Context, Wake, Waker};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce() + Send>;

static DOOR: OnceLock<Sender<Job>> = OnceLock::new();

#[derive(Debug)]
pub struct EventLoopError;

impl std::fmt::Display for EventLoopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the room's thread isn't there")
    }
}

/// Starts the thread. `begin` runs first; `after` runs each time something was done.
pub fn run(name: &str, begin: impl FnOnce() + Send + 'static, after: fn()) -> std::io::Result<()> {
    let (tx, rx) = channel::<Job>();
    if DOOR.set(tx).is_err() {
        return Ok(());
    }
    std::thread::Builder::new().name(name.into()).stack_size(4 << 20).spawn(move || go(rx, begin, after)).map(drop)
}

fn go(rx: Receiver<Job>, begin: impl FnOnce(), after: fn()) {
    // one thing gone wrong doesn't end the rest
    let does = |f: Box<dyn FnOnce() + '_>| {
        let _ = catch_unwind(AssertUnwindSafe(f));
        let _ = catch_unwind(after);
    };
    does(Box::new(begin));
    loop {
        let job = match next() {
            None => match rx.recv() {
                Ok(j) => Some(j),
                Err(_) => return,
            },
            Some(wait) => match rx.recv_timeout(wait) {
                Ok(j) => Some(j),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        if let Some(j) = job {
            does(j);
        }
        while let Some(f) = due() {
            does(f);
        }
    }
}

pub fn invoke_from_event_loop(f: impl FnOnce() + Send + 'static) -> Result<(), EventLoopError> {
    DOOR.get().ok_or(EventLoopError)?.send(Box::new(f)).map_err(|_| EventLoopError)
}

/// Does something on that thread and waits for what it says, and until Kotlin was
/// told what came of it. Never from the thread itself.
pub fn ask<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    let (done, told) = channel();
    invoke_from_event_loop(move || {
        let _ = tx.send(f());
    })
    .ok()?;
    invoke_from_event_loop(move || {
        let _ = done.send(());
    })
    .ok()?;
    let _ = told.recv();
    rx.recv().ok()
}

// ── timers ───────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimerMode {
    SingleShot,
    Repeated,
}

enum What {
    Once(Box<dyn FnOnce()>),
    Again(std::rc::Rc<RefCell<dyn FnMut()>>, Duration),
}

struct Due {
    at: Instant,
    what: What,
}

thread_local! {
    static TIMERS: RefCell<HashMap<u64, Due>> = RefCell::default();
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn number() -> u64 {
    COUNT.with(|c| {
        c.set(c.get() + 1);
        c.get()
    })
}

/// How long until one is due.
fn next() -> Option<Duration> {
    TIMERS.with(|t| t.borrow().values().map(|d| d.at).min()).map(|at| at.saturating_duration_since(Instant::now()))
}

/// The one that's been due the longest.
fn due() -> Option<Box<dyn FnOnce()>> {
    let now = Instant::now();
    TIMERS.with(|t| {
        let mut t = t.borrow_mut();
        let id = *t.iter().filter(|(_, d)| d.at <= now).min_by_key(|(id, d)| (d.at, **id))?.0;
        let d = t.remove(&id)?;
        Some(match d.what {
            What::Once(f) => f,
            What::Again(f, every) => {
                // not made up for: after a sleep it goes on from now
                t.insert(id, Due { at: now + every, what: What::Again(f.clone(), every) });
                Box::new(move || (f.borrow_mut())())
            }
        })
    })
}

/// Stops when it's dropped, as Slint's does.
#[derive(Default)]
pub struct Timer(Cell<u64>);

impl Timer {
    pub fn single_shot(after: Duration, f: impl FnOnce() + 'static) {
        TIMERS.with(|t| t.borrow_mut().insert(number(), Due { at: Instant::now() + after, what: What::Once(Box::new(f)) }));
    }
    pub fn start(&self, mode: TimerMode, every: Duration, mut f: impl FnMut() + 'static) {
        self.stop();
        let id = number();
        self.0.set(id);
        let what = match mode {
            TimerMode::SingleShot => What::Once(Box::new(move || f())),
            // at least a moment, or nothing else gets a turn
            TimerMode::Repeated => What::Again(std::rc::Rc::new(RefCell::new(f)), every.max(Duration::from_millis(5))),
        };
        TIMERS.with(|t| t.borrow_mut().insert(id, Due { at: Instant::now() + every, what }));
    }
    pub fn stop(&self) {
        // dropped as the thread ends: the timers may be gone already
        let _ = TIMERS.try_with(|t| t.borrow_mut().remove(&self.0.get()));
    }
    pub fn running(&self) -> bool {
        TIMERS.with(|t| t.borrow().contains_key(&self.0.get()))
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.stop();
    }
}

// ── futures ──────────────────────────────────────────────────────────────────

type Task = Pin<Box<dyn Future<Output = ()>>>;

thread_local! {
    static TASKS: RefCell<HashMap<u64, Task>> = RefCell::default();
}

struct Again(u64);

impl Wake for Again {
    fn wake(self: Arc<Self>) {
        let id = self.0;
        let _ = invoke_from_event_loop(move || poll(id));
    }
}

fn poll(id: u64) {
    let Some(mut task) = TASKS.with(|t| t.borrow_mut().remove(&id)) else { return };
    let waker = Waker::from(Arc::new(Again(id)));
    if task.as_mut().poll(&mut Context::from_waker(&waker)).is_pending() {
        TASKS.with(|t| t.borrow_mut().insert(id, task));
    }
}

/// Goes on with a future on this thread. Only from it.
pub fn spawn_local(f: impl Future<Output = ()> + 'static) -> Result<(), EventLoopError> {
    let id = number();
    TASKS.with(|t| t.borrow_mut().insert(id, Box::pin(f)));
    poll(id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn it_all_happens_on_one_thread_in_order() {
        static SAID: Mutex<Vec<&str>> = Mutex::new(vec![]);
        static AFTER: Mutex<usize> = Mutex::new(0);
        let say = |w| SAID.lock().unwrap().push(w);
        run("test", move || say("begin"), || *AFTER.lock().unwrap() += 1).unwrap();
        ask(move || {
            Timer::single_shot(Duration::from_millis(40), move || say("later"));
            Timer::single_shot(Duration::from_millis(5), move || say("soon"));
            say("now");
        })
        .unwrap();
        // a future that waits for another thread
        let (tx, rx) = channel::<Waker>();
        invoke_from_event_loop(move || {
            let mut first = Some(tx);
            let f = std::future::poll_fn(move |c| match first.take() {
                Some(tx) => {
                    tx.send(c.waker().clone()).unwrap();
                    std::task::Poll::Pending
                }
                None => std::task::Poll::Ready(()),
            });
            spawn_local(async move {
                f.await;
                say("woken");
            })
            .unwrap();
        })
        .unwrap();
        rx.recv().unwrap().wake();
        ask(|| ()).unwrap();
        // what goes wrong doesn't end it
        assert_eq!(ask(|| if true { panic!("on purpose") }), None);
        std::thread::sleep(Duration::from_millis(90));
        assert_eq!(ask(|| SAID.lock().unwrap().clone()).unwrap(), ["begin", "now", "woken", "soon", "later"]);
        assert!(*AFTER.lock().unwrap() >= 8);
        // a repeated one stops when it's told to
        ask(|| {
            thread_local!(static T: Timer = Timer::default());
            T.with(|t| {
                t.start(TimerMode::Repeated, Duration::from_millis(5), move || {
                    SAID.lock().unwrap().push("tick");
                    T.with(|t| t.stop());
                });
                assert!(t.running());
            });
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(SAID.lock().unwrap().iter().filter(|w| **w == "tick").count(), 1);
    }
}
