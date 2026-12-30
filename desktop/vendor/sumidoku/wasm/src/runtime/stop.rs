use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Said to a source nobody waits for any more: one that took too long, or was removed. A program can't be stopped from
/// outside, and one that sleeps and asks the web in a loop hardly uses its fuel, so everything it's given to call looks here
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

thread_local!(static HERE: RefCell<Option<Stop>> = const { RefCell::new(None) });

impl Stop {
	pub fn set(&self) {
		self.0.store(true, Ordering::Relaxed);
	}

	pub fn is_set(&self) -> bool {
		self.0.load(Ordering::Relaxed)
	}

	/// This thread is that source's from now on
	pub fn listen(&self) {
		HERE.set(Some(self.clone()));
	}
}

/// Whether the source this thread is for should end
pub fn stopped() -> bool {
	HERE.with_borrow(|stop| stop.as_ref().is_some_and(Stop::is_set))
}

/// A sleep that's over at once when it should
pub fn sleep(time: Duration) {
	const STEP: Duration = Duration::from_millis(100);
	let from = Instant::now();
	while !stopped() {
		let Some(left) = time.checked_sub(from.elapsed()).filter(|left| !left.is_zero()) else { return };
		std::thread::sleep(left.min(STEP));
	}
}

/// Stops it when the last one who has this lets go
#[derive(Default)]
pub struct StopOnDrop(pub Stop);

impl Drop for StopOnDrop {
	fn drop(&mut self) {
		self.0.set();
	}
}
