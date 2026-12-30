//! What this device keeps in its memory for a source: pages it reads, pictures, answers from the web. Its own memory
//! has a limit (`Limits::memory_max`), and this is the one for everything it has made out here. Memory that runs out
//! can't be caught: it ends the whole program.
//!
//! Every source has a thread of its own, so the count is the thread's.

use std::cell::Cell;

/// The largest strips people read take some 400 MB while their pieces are put in order: the picture, the canvas and the result
pub const MAX: usize = if cfg!(target_os = "android") { 512 << 20 } else { 1024 << 20 };
/// What the smallest thing takes, with its place in the table: a request with nothing in it is some 470 bytes
const LEAST: usize = 512;

thread_local!(static ALL: Cell<usize> = const { Cell::new(0) });

/// Some of it. It's given back when this is dropped
#[derive(Debug)]
pub struct Held(usize);

impl Held {
	/// None when that would be too much
	pub fn take(bytes: usize) -> Option<Self> {
		let all = ALL.get().checked_add(bytes.max(LEAST)).filter(|all| *all <= MAX)?;
		ALL.set(all);
		Some(Self(bytes.max(LEAST)))
	}

	pub fn bytes(&self) -> usize {
		self.0
	}

	/// It has got larger. False, and nothing counted, when that would be too much
	pub fn grow(&mut self, bytes: usize) -> bool {
		let fits = room(bytes);
		if fits {
			ALL.set(ALL.get() + bytes);
			self.0 += bytes;
		}
		fits
	}

	/// For what was counted a moment ago and is only put back
	pub fn again(bytes: usize) -> Self {
		let bytes = bytes.max(LEAST);
		ALL.set(ALL.get().saturating_add(bytes));
		Self(bytes)
	}
}

impl Drop for Held {
	fn drop(&mut self) {
		// a thread that's ending may have no count any more
		let _ = ALL.try_with(|all| all.set(all.get().saturating_sub(self.0)));
	}
}

/// Whether there's room for that much more
pub fn room(bytes: usize) -> bool {
	ALL.get().checked_add(bytes).is_some_and(|all| all <= MAX)
}
