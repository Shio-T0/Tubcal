//! When a call's key is new. Whoever comes in can't open what was said before, and
//! whoever leaves can't open what's said after: a new key goes to everybody. Only
//! when somebody comes within moments of the last new one do they get that same key.
//!
//! What to do is worked out here; `session` does it.

use std::collections::HashMap;

/// A key younger than this is shared with who comes, in milliseconds.
const YOUNG: i64 = 10_000;
/// Keys that wait for the one they belong to, at most.
const WAITING: usize = 256;

/// A device in the call. One that left and came again has another `since`, and may
/// have lost the key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Holder {
    pub user: String,
    pub device: String,
    pub since: i64,
}

#[derive(Debug, PartialEq)]
pub struct Share {
    pub index: u8,
    pub key: Vec<u8>,
    pub to: Vec<Holder>,
    /// It's another one than before: used once it has arrived everywhere.
    pub new: bool,
}

/// Your own key, and who has it.
pub struct Own {
    index: u8,
    key: Vec<u8>,
    made: i64,
    with: Vec<Holder>,
    fresh: fn() -> Vec<u8>,
}

/// 32 bytes nobody can guess.
pub fn fresh() -> Vec<u8> {
    let mut k = vec![0; 32];
    getrandom::fill(&mut k).expect("random bytes from the system");
    k
}

impl Own {
    pub fn new(now: i64, fresh: fn() -> Vec<u8>) -> Own {
        Own { index: 0, key: fresh(), made: now, with: vec![], fresh }
    }

    pub fn now(&self) -> (u8, &[u8]) {
        (self.index, &self.key)
    }

    /// What has to be sent, now that these are there.
    pub fn next(&mut self, there: &[Holder], now: i64) -> Option<Share> {
        let left = self.with.iter().any(|h| !there.contains(h));
        let come: Vec<Holder> = there.iter().filter(|h| !self.with.contains(h)).cloned().collect();
        if !left && come.is_empty() {
            return None;
        }
        let new = left || now - self.made >= YOUNG;
        if new {
            self.index = self.index.wrapping_add(1);
            self.key = (self.fresh)();
            self.made = now;
            self.with.clear();
        }
        let to = if new { there.to_vec() } else { come };
        self.with.extend(to.iter().cloned());
        Some(Share { index: self.index, key: self.key.clone(), to, new })
    }

    /// It didn't reach them: they're asked for again the next time.
    pub fn missed(&mut self, who: &[Holder]) {
        self.with.retain(|h| !who.contains(h));
    }
}

/// Whose a key is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Whose {
    pub user: String,
    pub device: String,
    pub member: String,
}

/// What the others sent. A key may be here before its owner is.
#[derive(Default)]
pub struct Heard {
    all: HashMap<(Whose, u8), (Vec<u8>, bool)>,
    order: Vec<(Whose, u8)>,
}

impl Heard {
    pub fn put(&mut self, whose: Whose, index: u8, key: Vec<u8>) {
        let at = (whose, index);
        if self.all.get(&at).is_some_and(|(k, _)| *k == key) {
            return;
        }
        self.order.retain(|o| *o != at);
        self.order.push(at.clone());
        self.all.insert(at, (key, false));
        while self.order.len() > WAITING {
            let old = self.order.remove(0);
            self.all.remove(&old);
        }
    }

    /// The ones of theirs that haven't been handed on.
    pub fn take(&mut self, whose: &Whose) -> Vec<(u8, Vec<u8>)> {
        self.order
            .iter()
            .filter(|(w, _)| w == whose)
            .filter_map(|at| {
                let (k, given) = self.all.get_mut(at)?;
                (!std::mem::replace(given, true)).then(|| (at.1, k.clone()))
            })
            .collect()
    }

    pub fn has(&self, whose: &Whose) -> bool {
        self.order.iter().any(|(w, _)| w == whose)
    }

    /// They left: what they come back with is another.
    pub fn forget(&mut self, whose: &Whose) {
        self.order.retain(|(w, _)| w != whose);
        self.all.retain(|(w, _), _| w != whose);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn counted() -> Vec<u8> {
        thread_local!(static N: Cell<u8> = const { Cell::new(0) });
        N.with(|n| {
            n.set(n.get().wrapping_add(1));
            vec![n.get(); 32]
        })
    }

    fn h(user: &str, since: i64) -> Holder {
        Holder { user: user.into(), device: "D".into(), since }
    }

    #[test]
    fn the_first_key_goes_to_who_is_there() {
        let mut o = Own::new(0, counted);
        assert_eq!(o.next(&[], 0), None);
        let first = o.now().1.to_vec();
        let s = o.next(&[h("a", 1)], 100).unwrap();
        assert_eq!((s.index, s.new, s.to.len()), (0, false, 1));
        assert_eq!(s.key, first);
        assert_eq!(o.next(&[h("a", 1)], 60_000), None);
    }

    #[test]
    fn who_comes_soon_gets_the_same_and_who_comes_late_a_new_one() {
        let mut o = Own::new(0, counted);
        o.next(&[h("a", 1)], 0);
        let s = o.next(&[h("a", 1), h("b", 2)], 9_999).unwrap();
        assert_eq!((s.index, s.new, s.to), (0, false, vec![h("b", 2)]));
        let s = o.next(&[h("a", 1), h("b", 2), h("c", 3)], 10_000).unwrap();
        assert_eq!((s.index, s.new, s.to.len()), (1, true, 3));
    }

    #[test]
    fn who_leaves_never_keeps_the_key_that_is_used() {
        let mut o = Own::new(0, counted);
        o.next(&[h("a", 1), h("b", 2)], 0);
        let before = o.now().1.to_vec();
        let s = o.next(&[h("a", 1)], 5).unwrap();
        assert_eq!((s.index, s.new, s.to), (1, true, vec![h("a", 1)]));
        assert_ne!(s.key, before);
        // alone again: the one who left still doesn't have the next one
        let s = o.next(&[], 6).unwrap();
        assert_eq!((s.index, s.new, s.to.len()), (2, true, 0));
    }

    #[test]
    fn who_left_and_came_back_is_somebody_new() {
        let mut o = Own::new(0, counted);
        o.next(&[h("a", 1)], 0);
        let s = o.next(&[h("a", 7)], 5).unwrap();
        assert_eq!((s.index, s.new, s.to), (1, true, vec![h("a", 7)]));
    }

    #[test]
    fn who_missed_it_is_asked_for_again() {
        let mut o = Own::new(0, counted);
        o.next(&[h("a", 1), h("b", 1)], 0);
        o.missed(&[h("b", 1)]);
        assert_eq!(o.next(&[h("a", 1), h("b", 1)], 100).unwrap().to, vec![h("b", 1)]);
    }

    #[test]
    fn the_index_goes_round() {
        let mut o = Own::new(0, counted);
        for i in 1..=300u32 {
            let s = o.next(&[h("a", i64::from(i))], 0).unwrap();
            // the first only takes the key there is
            assert_eq!(u32::from(s.index), (i - 1) % 256);
        }
    }

    #[test]
    fn a_key_waits_for_its_owner_and_is_handed_on_once() {
        let w = Whose { user: "@a:x".into(), device: "D".into(), member: "m".into() };
        let mut heard = Heard::default();
        heard.put(w.clone(), 0, vec![1]);
        heard.put(w.clone(), 1, vec![2]);
        assert!(heard.has(&w));
        assert_eq!(heard.take(&Whose { member: "other".into(), ..w.clone() }), []);
        assert_eq!(heard.take(&w), [(0, vec![1]), (1, vec![2])]);
        assert_eq!(heard.take(&w), []);
        heard.put(w.clone(), 1, vec![2]);
        assert_eq!(heard.take(&w), []);
        // the same number, another key: they began again
        heard.put(w.clone(), 0, vec![9]);
        assert_eq!(heard.take(&w), [(0, vec![9])]);
        heard.forget(&w);
        assert!(!heard.has(&w));
    }

    #[test]
    fn a_flood_of_keys_does_not_fill_the_memory() {
        let mut heard = Heard::default();
        for i in 0..2000 {
            heard.put(Whose { user: format!("@{i}:x"), device: "D".into(), member: "m".into() }, 0, vec![1]);
        }
        assert_eq!((heard.order.len(), heard.all.len()), (WAITING, WAITING));
    }
}
