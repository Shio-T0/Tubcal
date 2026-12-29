//! One of Android's thread keys for each library, however many thread-locals it has.
//!
//! Android gives a process about 130 keys. Rust's `thread_local!` takes one of them
//! each on Android, every room is a library with a runtime of its own, and the room
//! that asks when they're gone is aborted ("out of TLS keys"). So the linker sends a
//! library's own calls for keys here (`--wrap` in build.sh): they're numbers in a
//! table each thread has for this library, and that table hangs on the one real key.
//!
//! Nothing in here may use a thread-local itself, nor Rust's allocator.

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

type Key = u32;
type Last = unsafe extern "C" fn(*mut c_void);

/// More than any library asks for; a table grows as far as it's used.
const MOST: usize = 2048;
const AGAIN: c_int = 11;
/// How often POSIX goes round the values that are set again while a thread ends.
const ROUNDS: usize = 4;

mod real {
    use super::*;

    unsafe extern "C" {
        #[cfg_attr(target_os = "android", link_name = "__real_pthread_key_create")]
        pub fn pthread_key_create(key: *mut Key, last: Option<Last>) -> c_int;
        #[cfg_attr(target_os = "android", link_name = "__real_pthread_key_delete")]
        pub fn pthread_key_delete(key: Key) -> c_int;
        #[cfg_attr(target_os = "android", link_name = "__real_pthread_getspecific")]
        pub fn pthread_getspecific(key: Key) -> *mut c_void;
        #[cfg_attr(target_os = "android", link_name = "__real_pthread_setspecific")]
        pub fn pthread_setspecific(key: Key, value: *const c_void) -> c_int;
        pub fn realloc(p: *mut c_void, size: usize) -> *mut c_void;
        pub fn free(p: *mut c_void);
    }
}

/// The real key, plus one (a key may be 0). 0: there's none yet.
static DOOR: AtomicUsize = AtomicUsize::new(0);
/// The number the next key gets. Rust takes 0 for "none", so they begin at 1.
static NEXT: AtomicU32 = AtomicU32::new(1);
/// What's to be done with a key's value when a thread ends.
static LAST: [AtomicUsize; MOST] = [const { AtomicUsize::new(0) }; MOST];

fn door() -> Option<Key> {
    match DOOR.load(Ordering::Acquire) {
        0 => {}
        n => return Some((n - 1) as Key),
    }
    let mut key: Key = 0;
    // SAFETY: `key` is ours to write to, and `end` may be called on any thread
    if unsafe { real::pthread_key_create(&mut key, Some(end)) } != 0 {
        return None;
    }
    match DOOR.compare_exchange(0, key as usize + 1, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Some(key),
        Err(n) => {
            // SAFETY: nobody has seen this one
            unsafe { real::pthread_key_delete(key) };
            Some((n - 1) as Key)
        }
    }
}

/// A thread's table: how many it holds, then the values by number (0 is that count).
#[derive(Clone, Copy)]
struct Table(*mut usize);

impl Table {
    /// The one this thread has. None: it has set nothing yet.
    fn here(door: Key) -> Option<Table> {
        // SAFETY: only tables are put there
        let t = unsafe { real::pthread_getspecific(door) }.cast::<usize>();
        (!t.is_null()).then_some(Table(t))
    }

    fn len(self) -> usize {
        // SAFETY: the count is always written
        unsafe { *self.0 }
    }

    fn at(self, n: usize) -> *mut c_void {
        // SAFETY: within what was allocated and written
        if n < self.len() { unsafe { *self.0.add(n) as *mut c_void } } else { std::ptr::null_mut() }
    }

    /// Puts a value there, in a longer table when it has to be.
    fn put(door: Key, n: usize, value: *mut c_void) -> bool {
        let old = Table::here(door);
        let len = old.map_or(0, Table::len);
        let t = if n < len {
            old
        } else if value.is_null() {
            return true;
        } else {
            let new = (n + 1).next_power_of_two().max(64);
            // SAFETY: what's added is written before anybody reads it, and the thread's
            // key points to where the table is now
            unsafe {
                let p = real::realloc(old.map_or(std::ptr::null_mut(), |t| t.0.cast()), new * size_of::<usize>()).cast::<usize>();
                if p.is_null() {
                    return false;
                }
                p.add(len).write_bytes(0, new - len);
                *p = new;
                if real::pthread_setspecific(door, p.cast()) != 0 {
                    return false;
                }
                Some(Table(p))
            }
        };
        if let Some(t) = t {
            // SAFETY: n is within it
            unsafe { *t.0.add(n) = value as usize };
        }
        true
    }
}

/// A thread ends: what it had goes the way each key says, as often as that puts
/// something there again, and then the table.
unsafe extern "C" fn end(table: *mut c_void) {
    let Some(door) = door() else { return };
    // while they go they may still look at each other
    // SAFETY: it's this thread's own table, which the system has just taken off its key
    unsafe { real::pthread_setspecific(door, table) };
    for _ in 0..ROUNDS {
        let mut any = false;
        let mut n = 1;
        // looked up again each time: one of them may have made the table longer
        while let Some(t) = Table::here(door)
            && n < t.len()
        {
            let value = t.at(n);
            let last = LAST[n].load(Ordering::Acquire);
            if !value.is_null() && last != 0 {
                any = true;
                Table::put(door, n, std::ptr::null_mut());
                // SAFETY: only such functions are written there (`create`), and the value is that key's
                unsafe { std::mem::transmute::<usize, Last>(last)(value) };
            }
            n += 1;
        }
        if !any {
            break;
        }
    }
    if let Some(t) = Table::here(door) {
        // SAFETY: nothing points to it once it's off the key
        unsafe {
            real::pthread_setspecific(door, std::ptr::null());
            real::free(t.0.cast());
        }
    }
}

/// # Safety
/// As `pthread_key_create`.
#[cfg_attr(target_os = "android", unsafe(export_name = "__wrap_pthread_key_create"))]
pub unsafe extern "C" fn create(key: *mut Key, last: Option<Last>) -> c_int {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    if n as usize >= MOST || door().is_none() {
        return AGAIN;
    }
    LAST[n as usize].store(last.map_or(0, |f| f as usize), Ordering::Release);
    // SAFETY: the caller's
    unsafe { *key = n };
    0
}

/// # Safety
/// As `pthread_key_delete`. A number isn't given out again: a new key would find old values.
#[cfg_attr(target_os = "android", unsafe(export_name = "__wrap_pthread_key_delete"))]
pub unsafe extern "C" fn delete(key: Key) -> c_int {
    if let Some(l) = LAST.get(key as usize) {
        l.store(0, Ordering::Release);
    }
    0
}

/// # Safety
/// As `pthread_getspecific`.
#[cfg_attr(target_os = "android", unsafe(export_name = "__wrap_pthread_getspecific"))]
pub unsafe extern "C" fn get(key: Key) -> *mut c_void {
    door().and_then(Table::here).map_or(std::ptr::null_mut(), |t| if key == 0 { std::ptr::null_mut() } else { t.at(key as usize) })
}

/// # Safety
/// As `pthread_setspecific`.
#[cfg_attr(target_os = "android", unsafe(export_name = "__wrap_pthread_setspecific"))]
pub unsafe extern "C" fn set(key: Key, value: *const c_void) -> c_int {
    match door() {
        Some(d) if key != 0 && (key as usize) < MOST => if Table::put(d, key as usize, value.cast_mut()) { 0 } else { 12 },
        _ => 22,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static GONE: AtomicUsize = AtomicUsize::new(0);
    static ROUND: AtomicUsize = AtomicUsize::new(0);
    static TWICE: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn gone(v: *mut c_void) {
        GONE.fetch_add(v as usize, Ordering::Relaxed);
    }

    /// As Rust's own runtime does: it waits for the second round.
    unsafe extern "C" fn twice(v: *mut c_void) {
        ROUND.fetch_add(1, Ordering::Relaxed);
        if v as usize == 1 {
            unsafe { set(TWICE.load(Ordering::Relaxed), 2 as *const c_void) };
        }
    }

    #[test]
    fn a_thousand_keys_on_one() {
        let keys: Vec<Key> = (0..1000)
            .map(|_| {
                let mut k = 0;
                assert_eq!(unsafe { create(&mut k, Some(gone)) }, 0);
                assert_ne!(k, 0);
                k
            })
            .collect();
        let mut k = 0;
        assert_eq!(unsafe { create(&mut k, Some(twice)) }, 0);
        TWICE.store(k, Ordering::Relaxed);
        let threads: Vec<_> = (1..=8usize)
            .map(|t| {
                let keys = keys.clone();
                std::thread::spawn(move || unsafe {
                    assert!(get(keys[5]).is_null());
                    for (i, k) in keys.iter().enumerate() {
                        assert_eq!(set(*k, (i * t) as *const c_void), 0);
                    }
                    for (i, k) in keys.iter().enumerate() {
                        assert_eq!(get(*k) as usize, i * t);
                    }
                    if t == 1 {
                        set(TWICE.load(Ordering::Relaxed), 1 as *const c_void);
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        // every value of every thread came by once
        assert_eq!(GONE.load(Ordering::Relaxed), (0..1000).sum::<usize>() * (1..=8).sum::<usize>());
        assert_eq!(ROUND.load(Ordering::Relaxed), 2);
        assert!(unsafe { get(keys[3]) }.is_null());
        assert_eq!(unsafe { delete(keys[3]) }, 0);
    }
}
