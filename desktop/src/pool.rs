//! Work off the interface thread. Backend calls run on a small pool; pictures on
//! their own, newest request first (what you're looking at now beats what you
//! scrolled past). Results come back to the interface thread.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send + 'static>;

struct Pool {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
    lifo: bool,
}

impl Pool {
    fn start(threads: usize, lifo: bool, name: &str) -> Arc<Pool> {
        let pool = Arc::new(Pool { jobs: Mutex::new(Vec::new()), ready: Condvar::new(), lifo });
        for n in 0..threads {
            let p = pool.clone();
            std::thread::Builder::new()
                .name(format!("{name}-{n}"))
                .spawn(move || p.work())
                .expect("a worker thread");
        }
        pool
    }

    fn work(&self) {
        loop {
            let job = {
                let mut jobs = self.jobs.lock().unwrap();
                loop {
                    if !jobs.is_empty() {
                        break if self.lifo { jobs.pop().unwrap() } else { jobs.remove(0) };
                    }
                    jobs = self.ready.wait(jobs).unwrap();
                }
            };
            // a panicking job takes only itself down
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        }
    }

    fn push(&self, job: Job) {
        self.jobs.lock().unwrap().push(job);
        self.ready.notify_one();
    }
}

static CALLS: OnceLock<Arc<Pool>> = OnceLock::new();
static PICTURES: OnceLock<Arc<Pool>> = OnceLock::new();

fn calls() -> &'static Arc<Pool> {
    CALLS.get_or_init(|| Pool::start(8, false, "tubcal-call"))
}

fn pictures() -> &'static Arc<Pool> {
    PICTURES.get_or_init(|| Pool::start(6, true, "tubcal-pic"))
}

thread_local! {
    // what to do with each answer, kept on the interface thread (it needn't be Send)
    static WAITING: RefCell<HashMap<u64, Box<dyn FnOnce(Box<dyn Any + Send>)>>> = RefCell::new(HashMap::new());
}
static NEXT: AtomicU64 = AtomicU64::new(1);

fn hand_back<T: Send + 'static>(done: impl FnOnce(T) + 'static) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    WAITING.with(|w| {
        w.borrow_mut().insert(
            id,
            Box::new(move |out: Box<dyn Any + Send>| {
                if let Ok(v) = out.downcast::<T>() {
                    done(*v);
                }
            }),
        )
    });
    id
}

fn answer<T: Send + 'static>(id: u64, out: T) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(f) = WAITING.with(|w| w.borrow_mut().remove(&id)) {
            f(Box::new(out));
        }
    });
}

/// Run `job` on the pool, then `done` with its result on the interface thread.
/// Call it from the interface thread.
pub fn bg<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let id = hand_back(done);
    calls().push(Box::new(move || answer(id, job())));
}

/// Keep foreground reads moving even when every background worker is busy.
pub fn interactive<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    static READS: OnceLock<Arc<Pool>> = OnceLock::new();
    let id = hand_back(done);
    READS.get_or_init(|| Pool::start(2, false, "tubcal-read")).push(Box::new(move || answer(id, job())));
}

/// Fire and forget (progress posts and the like).
pub fn spawn(job: impl FnOnce() + Send + 'static) {
    calls().push(Box::new(job));
}

pub fn picture<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let id = hand_back(done);
    pictures().push(Box::new(move || answer(id, job())));
}
