//! What changed here, and when, for the other side to hear of. The rooms only say
//! what they have; what's new, different or gone is worked out by comparing it with
//! what was there before. Of two changes to one record the later one stays, on both
//! sides alike.
//!
//! Each side reads the other's journal from where it stopped (`Want`), so nothing
//! has to arrive twice, and a side that lost its place gets everything again.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Records = Map<String, Value>;

/// As much as goes in one message, about.
const PAGE: usize = 1_500_000;
/// How long it's remembered that something was taken off.
const REMEMBERED: i64 = 200 * 86_400_000;
/// A list with this many that's empty from one look to the next wasn't emptied by
/// hand: its file was lost.
const LOST: usize = 5;

/// A record as it was last seen. Times are in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// When it changed.
    t: i64,
    /// Its contents, in a number.
    h: u64,
    /// The place of this change in the journal.
    n: u64,
    #[serde(default, skip_serializing_if = "is_no")]
    gone: bool,
    /// It came from the other side and the room here had no place for it (yet): that
    /// it isn't there doesn't mean somebody took it off.
    #[serde(default, skip_serializing_if = "is_no")]
    homeless: bool,
    /// Whose change it was, if not this side's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    from: String,
}

fn is_no(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Kind {
    /// Another one means: begin again.
    epoch: String,
    n: u64,
    all: BTreeMap<String, Entry>,
}

/// From where on the other side's journal is wanted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Want {
    pub kind: String,
    pub epoch: String,
    pub n: u64,
    /// Records there was no place for, asked for once more.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub t: i64,
    pub h: u64,
    /// Null: it's gone.
    pub v: Value,
}

/// Some of a kind's journal, in the order things happened.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub kind: String,
    pub epoch: String,
    /// The journal up to here.
    pub n: u64,
    pub more: bool,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    kinds: BTreeMap<String, Kind>,
    /// How far each other side's journal was read: by who, then by kind.
    read: BTreeMap<String, BTreeMap<String, (String, u64)>>,
}

impl Journal {
    /// This is what there is now. True: something's different.
    pub fn note(&mut self, kind: &str, all: &Records, now: i64) -> bool {
        let first = !self.kinds.contains_key(kind);
        let k = self.kinds.entry(kind.into()).or_insert_with(|| Kind { epoch: epoch(), ..Default::default() });
        let before = k.n;
        let there = k.all.values().filter(|e| !e.gone && !e.homeless).count();
        if all.is_empty() && there >= LOST && !kind.ends_with(".places") && !kind.ends_with(".read") {
            // it all comes back from the other side
            self.forget(kind);
            return true;
        }
        for (id, v) in all {
            let h = hash(v);
            let old = k.all.get(id);
            if old.is_some_and(|e| !e.gone && e.h == h) {
                if old.is_some_and(|e| e.homeless) {
                    k.all.get_mut(id).expect("just seen").homeless = false;
                }
                continue;
            }
            let own = said(v).min(now);
            let t = match old {
                // what was there at the very first look is as old as it says
                None if first => own.max(1),
                None => if own > 0 { own } else { now },
                Some(e) if own > e.t => own,
                Some(e) => now.max(e.t + 1),
            };
            k.n += 1;
            k.all.insert(id.clone(), Entry { t, h, n: k.n, ..Default::default() });
        }
        // read marks go as their stories do, and say nothing by that
        if kind.ends_with(".read") {
            k.all.iter_mut().filter(|(id, e)| !e.gone && !all.contains_key(*id)).for_each(|(_, e)| {
                e.homeless = true;
                e.from.clear();
            });
            return k.n != before;
        }
        let mut n = k.n;
        for (_, e) in k.all.iter_mut().filter(|(id, e)| !e.gone && !e.homeless && !all.contains_key(*id)) {
            n += 1;
            *e = Entry { t: now.max(e.t + 1), n, gone: true, ..Default::default() };
        }
        k.n = n;
        k.all.retain(|_, e| !e.gone || now - e.t < REMEMBERED);
        k.n != before
    }

    /// A room is gone from here, or began anew: nothing of it is remembered.
    pub fn forget(&mut self, kind: &str) {
        self.kinds.remove(kind);
        self.read.values_mut().for_each(|r| _ = r.remove(kind));
    }

    pub fn kinds(&self) -> Vec<String> {
        self.kinds.keys().cloned().collect()
    }

    /// The other side isn't linked any more.
    pub fn unlink(&mut self, who: &str) {
        self.read.remove(who);
    }

    /// From where on `who`'s journal is wanted.
    pub fn want(&self, kind: &str, who: &str) -> Want {
        let (epoch, n) = self.read.get(who).and_then(|r| r.get(kind)).cloned().unwrap_or_default();
        let again = self.kinds.get(kind).into_iter().flat_map(|k| &k.all).filter(|(_, e)| e.homeless && e.from == who).map(|(id, _)| id.clone()).take(500).collect();
        Want { kind: kind.into(), epoch, n, again }
    }

    /// What `who` hasn't heard of yet. `all` is what `note` was just told.
    pub fn since(&self, want: &Want, who: &str, all: &Records) -> Page {
        let Some(k) = self.kinds.get(&want.kind) else { return Page { kind: want.kind.clone(), ..Default::default() } };
        let from = if want.epoch == k.epoch { want.n.min(k.n) } else { 0 };
        let mut new: Vec<(&String, &Entry)> = k.all.iter().filter(|(id, e)| (e.n > from && e.from != who) || (!e.gone && want.again.contains(id))).filter(|(_, e)| !e.homeless).collect();
        new.sort_by_key(|(_, e)| e.n);
        let mut page = Page { kind: want.kind.clone(), epoch: k.epoch.clone(), n: k.n, ..Default::default() };
        let mut size = 0;
        for (id, e) in new {
            let v = if e.gone { Value::Null } else { all.get(id).cloned().unwrap_or_default() };
            // it went away since it was noted: that's for the next time
            if v.is_null() && !e.gone {
                continue;
            }
            size += id.len() + v.to_string().len() + 60;
            if size > PAGE && !page.changes.is_empty() {
                page.more = true;
                page.n = page.changes.iter().map(|c| k.all[&c.id].n).max().unwrap_or(from).max(from);
                break;
            }
            page.changes.push(Change { id: id.clone(), t: e.t, h: e.h, v });
        }
        page
    }

    /// Of what the other side sent, what's newer than what's here.
    pub fn sift(&self, page: &Page, now: i64) -> Records {
        let none = BTreeMap::new();
        let here = self.kinds.get(&page.kind).map_or(&none, |k| &k.all);
        page.changes
            .iter()
            .filter(|c| match here.get(&c.id) {
                None => !c.v.is_null(),
                Some(e) if e.gone && c.v.is_null() => false,
                Some(e) if !e.gone && !e.homeless && !c.v.is_null() && e.h == hash(&c.v) => false,
                Some(e) => e.homeless || (c.t.min(now + 1), c.h) > (e.t, e.h),
            })
            .map(|c| (c.id.clone(), c.v.clone()))
            .collect()
    }

    /// The rooms were given what `sift` left, and `after` is what they have now.
    pub fn took(&mut self, page: &Page, who: &str, taken: &Records, after: &Records, now: i64) {
        if page.epoch.is_empty() {
            return;
        }
        let k = self.kinds.entry(page.kind.clone()).or_insert_with(|| Kind { epoch: epoch(), ..Default::default() });
        for c in &page.changes {
            let t = c.t.min(now + 1);
            if !taken.contains_key(&c.id) {
                match k.all.get_mut(&c.id) {
                    // the same on both sides: both take it for as new
                    Some(e) if e.gone == c.v.is_null() && (e.gone || e.h == hash(&c.v)) => e.t = e.t.max(t),
                    Some(_) => {}
                    // gone there, and never here: a third side may still have it
                    None => {
                        k.n += 1;
                        k.all.insert(c.id.clone(), Entry { t, n: k.n, gone: true, from: who.into(), ..Default::default() });
                    }
                }
                continue;
            }
            k.n += 1;
            let new = Entry { t, n: k.n, from: who.into(), ..Default::default() };
            let e = match after.get(&c.id) {
                // as it's written here: a room may keep a little less of it
                Some(v) => Entry { h: hash(v), ..new },
                None if c.v.is_null() => Entry { gone: true, ..new },
                None => Entry { h: c.h, homeless: true, ..new },
            };
            k.all.insert(c.id.clone(), e);
        }
        self.read.entry(who.into()).or_default().insert(page.kind.clone(), (page.epoch.clone(), page.n));
    }
}

fn epoch() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("the system's random numbers");
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// When a record says it's from, in milliseconds; 0 when it doesn't.
fn said(v: &Value) -> i64 {
    let times = ["at", "saved_at", "done_at", "played", "heard", "added"].iter().map(|k| &v[*k]).chain([&v["place"]["at"]]).chain(v["times"].as_array().into_iter().flatten());
    // in whole seconds since 1970; a moment in an episode is called `at` too
    times.filter_map(|t| t.as_i64()).filter(|t| (1_000_000_000..100_000_000_000).contains(t)).max().unwrap_or(0) * 1000
}

/// The same for the same contents, however a side writes its numbers and in whatever
/// order it keeps its words. What's null or empty is as good as not there.
fn hash(v: &Value) -> u64 {
    fn put(v: &Value, h: &mut Sha256) {
        match v {
            Value::Null => h.update(b"n"),
            Value::Bool(b) => h.update(if *b { b"t" } else { b"f" }),
            Value::Number(x) => {
                let x = x.as_f64().unwrap_or(0.0);
                h.update(b"#");
                h.update((if x == 0.0 { 0.0 } else { x }).to_bits().to_be_bytes());
            }
            Value::String(s) => {
                h.update(b"s");
                h.update((s.len() as u64).to_be_bytes());
                h.update(s.as_bytes());
            }
            Value::Array(a) => {
                h.update(b"[");
                a.iter().for_each(|x| put(x, h));
                h.update(b"]");
            }
            Value::Object(o) => {
                h.update(b"{");
                let mut all: Vec<_> = o.iter().filter(|(_, x)| !bare(x)).collect();
                all.sort_by_key(|(k, _)| *k);
                for (k, x) in all {
                    put(&Value::String(k.clone()), h);
                    put(x, h);
                }
                h.update(b"}");
            }
        }
    }
    fn bare(v: &Value) -> bool {
        match v {
            Value::Null => true,
            Value::String(s) => s.is_empty(),
            Value::Array(a) => a.is_empty(),
            Value::Object(o) => o.values().all(bare),
            _ => false,
        }
    }
    let mut h = Sha256::new();
    put(v, &mut h);
    let b = h.finalize();
    // the top bit stays free: some readers of JSON know no larger numbers
    u64::from_be_bytes(b[..8].try_into().expect("eight of them")) >> 11
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T: i64 = 1_790_000_000_000;

    /// One side: what its room has, and its journal. `odd`: the room keeps less.
    #[derive(Default)]
    struct Side {
        name: &'static str,
        all: Records,
        j: Journal,
        refuses: Vec<&'static str>,
        rounds: bool,
    }

    impl Side {
        fn new(name: &'static str) -> Side {
            Side { name, ..Default::default() }
        }
        fn put(&mut self, id: &str, v: Value) {
            self.all.insert(id.into(), v);
        }
        fn take(&mut self, changes: &Records) {
            for (id, v) in changes {
                if v.is_null() {
                    self.all.remove(id);
                } else if !self.refuses.contains(&id.as_str()) {
                    let mut v = v.clone();
                    if self.rounds {
                        v["pos"] = json!(v["pos"].as_f64().unwrap_or(0.0).round());
                    }
                    self.all.insert(id.clone(), v);
                }
            }
        }
    }

    /// Everything `a` knows goes to `b`. How many changes went over.
    fn over(a: &mut Side, b: &mut Side, kind: &str, now: i64) -> usize {
        let mut sent = 0;
        loop {
            a.j.note(kind, &a.all, now);
            b.j.note(kind, &b.all, now);
            // as it goes over the wire
            let want: Want = serde_json::from_value(serde_json::to_value(b.j.want(kind, a.name)).unwrap()).unwrap();
            let page = a.j.since(&want, b.name, &a.all);
            let page: Page = serde_json::from_value(serde_json::to_value(page).unwrap()).unwrap();
            sent += page.changes.len();
            let new = b.j.sift(&page, now);
            b.take(&new);
            let after = b.all.clone();
            b.j.took(&page, a.name, &new, &after, now);
            if !page.more {
                return sent;
            }
        }
    }

    fn both(a: &mut Side, b: &mut Side, kind: &str, now: i64) -> usize {
        over(a, b, kind, now) + over(b, a, kind, now)
    }

    #[test]
    fn two_that_never_met_have_all_of_both() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        a.put("1", json!({ "x": 1 }));
        b.put("2", json!({ "x": 2 }));
        a.put("3", json!({ "at": 1_700_000_000, "x": "older" }));
        b.put("3", json!({ "at": 1_700_000_500, "x": "newer" }));
        both(&mut a, &mut b, "k", T);
        assert_eq!(a.all, b.all);
        assert_eq!(a.all.len(), 3);
        assert_eq!(a.all["3"]["x"], "newer");
        assert_eq!(both(&mut a, &mut b, "k", T + 5), 0, "nothing goes twice");
    }

    #[test]
    fn the_later_change_stays_and_what_is_taken_off_is_gone() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        for i in 0..9 {
            a.put(&i.to_string(), json!({ "x": i }));
        }
        both(&mut a, &mut b, "k", T);
        a.all.remove("1");
        a.put("2", json!({ "x": "from a" }));
        a.j.note("k", &a.all, T + 100);
        b.put("2", json!({ "x": "from b" }));
        b.put("1", json!({ "x": "changed before it was gone" }));
        b.j.note("k", &b.all, T + 50);
        both(&mut a, &mut b, "k", T + 200);
        assert_eq!(a.all, b.all);
        assert_eq!(a.all["2"]["x"], "from a");
        assert!(!a.all.contains_key("1"));
        // and back again
        b.put("1", json!({ "x": 1 }));
        both(&mut a, &mut b, "k", T + 300);
        assert_eq!(a.all["1"]["x"], 1);
        assert_eq!(a.all, b.all);
    }

    #[test]
    fn a_change_is_as_old_as_it_says_not_as_when_it_was_seen() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        a.put("ep", json!({ "pos": 1, "at": T / 1000 }));
        both(&mut a, &mut b, "x.places", T);
        // watched on the phone in the morning, on the computer at noon; the phone tells in the evening
        a.put("ep", json!({ "pos": 100, "at": T / 1000 + 100 }));
        b.put("ep", json!({ "pos": 500, "at": T / 1000 + 500 }));
        b.j.note("x.places", &b.all, T + 500_000);
        both(&mut a, &mut b, "x.places", T + 900_000);
        assert_eq!((&a.all["ep"]["pos"], &b.all["ep"]["pos"]), (&json!(500), &json!(500)));
    }

    #[test]
    fn a_room_that_writes_it_differently_starts_no_echo() {
        let (mut a, mut b) = (Side::new("a"), Side { rounds: true, ..Side::new("b") });
        a.put("1", json!({ "pos": 10.4 }));
        both(&mut a, &mut b, "k", T);
        assert_eq!(b.all["1"]["pos"], 10.0);
        assert_eq!(a.all["1"]["pos"], 10.4, "the copy doesn't come back as news");
        assert_eq!(both(&mut a, &mut b, "k", T + 10), 0);
    }

    #[test]
    fn what_has_no_place_is_not_taken_off_and_comes_again() {
        let (mut a, mut b) = (Side::new("a"), Side { refuses: vec!["1"], ..Side::new("b") });
        a.put("1", json!({ "x": 1 }));
        a.put("2", json!({ "x": 2 }));
        both(&mut a, &mut b, "k", T);
        both(&mut a, &mut b, "k", T + 10);
        assert!(a.all.contains_key("1") && !b.all.contains_key("1"));
        b.refuses.clear();
        both(&mut a, &mut b, "k", T + 20);
        assert_eq!(a.all, b.all);
        assert_eq!(both(&mut a, &mut b, "k", T + 30), 0);
        // now it's there, taking it off counts
        b.all.remove("1");
        both(&mut a, &mut b, "k", T + 40);
        assert!(!a.all.contains_key("1"));
    }

    #[test]
    fn a_lost_file_takes_nothing_from_the_other_side() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        for i in 0..20 {
            a.put(&i.to_string(), json!({ "x": i }));
        }
        both(&mut a, &mut b, "news.feeds", T);
        b.all.clear();
        both(&mut a, &mut b, "news.feeds", T + 10);
        assert_eq!((a.all.len(), b.all.len()), (20, 20));
        // the same with the journal gone too, or a room put on again
        b.all.clear();
        b.j = Journal::default();
        both(&mut a, &mut b, "news.feeds", T + 20);
        assert_eq!((a.all.len(), b.all.len()), (20, 20));
        // a history that's cleared is cleared
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        for i in 0..20 {
            a.put(&i.to_string(), json!({ "x": i }));
        }
        both(&mut a, &mut b, "videos.places", T);
        b.all.clear();
        both(&mut a, &mut b, "videos.places", T + 10);
        assert_eq!((a.all.len(), b.all.len()), (0, 0));
    }

    #[test]
    fn a_read_mark_that_goes_with_its_story_takes_none_away() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        a.put("s1", json!({ "at": T / 1000 }));
        both(&mut a, &mut b, "news.read", T);
        b.all.clear();
        both(&mut a, &mut b, "news.read", T + 10);
        assert_eq!((a.all.len(), b.all.len()), (1, 0), "nor does it come back");
        b.put("s1", json!({ "at": T / 1000 + 50 }));
        both(&mut a, &mut b, "news.read", T + 60_000);
        assert_eq!(a.all, b.all);
    }

    #[test]
    fn a_second_phone_hears_what_the_first_one_said() {
        let (mut p, mut c, mut q) = (Side::new("p"), Side::new("c"), Side::new("q"));
        p.put("1", json!({ "x": 1 }));
        c.put("2", json!({ "x": 2 }));
        both(&mut c, &mut p, "k", T);
        both(&mut c, &mut q, "k", T);
        assert_eq!(q.all.len(), 2);
        q.all.remove("1");
        both(&mut c, &mut q, "k", T + 10);
        both(&mut c, &mut p, "k", T + 20);
        assert_eq!((p.all.len(), c.all.len(), q.all.len()), (1, 1, 1));
    }

    #[test]
    fn much_goes_in_parts() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        let long = "x".repeat(4000);
        for i in 0..1200 {
            a.put(&i.to_string(), json!({ "x": long, "i": i }));
        }
        a.j.note("k", &a.all, T);
        assert!(a.j.since(&Want { kind: "k".into(), ..Default::default() }, "b", &a.all).more);
        assert_eq!(over(&mut a, &mut b, "k", T), 1200);
        assert_eq!(a.all, b.all);
    }

    #[test]
    fn clocks_that_differ_do_no_harm() {
        let (mut a, mut b) = (Side::new("a"), Side::new("b"));
        a.put("1", json!({ "x": 1 }));
        both(&mut a, &mut b, "k", T);
        // a's clock is a day ahead: what it writes counts as now
        a.put("1", json!({ "x": "a" }));
        a.j.note("k", &a.all, T + 86_400_000);
        let page = a.j.since(&b.j.want("k", "a"), "b", &a.all);
        let new = b.j.sift(&page, T + 10);
        b.take(&new);
        let after = b.all.clone();
        b.j.took(&page, "a", &new, &after, T + 10);
        assert_eq!(b.all["1"]["x"], "a");
        b.put("1", json!({ "x": "b" }));
        b.j.note("k", &b.all, T + 20);
        assert_eq!(b.j.kinds["k"].all["1"].t, T + 20);
    }

    #[test]
    fn the_same_is_the_same_however_it_is_written() {
        assert_eq!(hash(&json!({ "a": 1, "b": [1.0, null], "c": "" })), hash(&json!({ "b": [1, null], "a": 1.0 })));
        assert_eq!(hash(&json!({ "a": { "b": null } })), hash(&json!({})));
        assert_ne!(hash(&json!({ "a": 1 })), hash(&json!({ "a": 2 })));
        assert_ne!(hash(&json!({ "a": false })), hash(&json!({})));
        assert_eq!(said(&json!({ "at": 512.3 })), 0);
        assert_eq!(said(&json!({ "place": { "at": 1_700_000_000 } })), 1_700_000_000_000);
    }
}
