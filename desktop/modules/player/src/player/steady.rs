//! Keeping the picture moving.
//!
//! mpv already reads far ahead (minutes, on a usual connection), so once a
//! video has been playing for a few seconds a slow moment upstream goes
//! unseen. What's left to watch is the picture stopping for data anyway:
//!
//! - Nothing arrives at all for a while (a connection hung somewhere between
//!   mpv, the backend and the source): open the stream again from the same
//!   place, on fresh connections, instead of waiting out a 25 s timeout. In
//!   Auto, a second hang within two minutes means a size down.
//! - Data arrives, but slower than the picture plays: in Auto, a size down.
//!   While mpv waits for data it isn't playing, so the cache's end moves only
//!   as fast as the connection brings the video in (1.0 = exactly real time).
//! - The picture keeps stopping, three times in two minutes: in Auto, one
//!   rung lower.
//!
//! A size isn't judged slow in its first seconds. An episode often opens on
//! its opening song, whose first segments run at twice the episode's average
//! bitrate: 720p measured 2.8 and 3.5 Mb/s there against 1.5 Mb/s over the
//! whole episode, so an early stop says little about the rest.
//!
//! This is the deciding part only; `mod.rs` feeds it ten times a second and
//! carries out what it says. Times are passed in so tests can run a clock.

use std::time::{Duration, Instant};

/// After a stream opens: buffering here is the start, not a stall.
const GRACE: Duration = Duration::from_secs(2);
/// A stop shorter than this isn't counted (a seek that refills at once).
const COUNTS_AFTER: Duration = Duration::from_secs(1);
/// Long enough to judge the connection by how fast the cache fills.
const JUDGE_AFTER: Duration = Duration::from_millis(2500);
/// A stream's first seconds: stops here aren't held against its size.
const SETTLE: Duration = Duration::from_secs(15);
/// Below this × real time while waiting, the picture can't keep going.
const TOO_SLOW: f64 = 1.2;
/// Nothing new in the cache for this long, while waiting: the stream hung.
const HUNG_AFTER: Duration = Duration::from_secs(5);
/// Reopen a hung stream at most this often.
const KICK_EVERY: Duration = Duration::from_secs(30);
/// Three stops this close together, or two hangs: one rung lower (Auto).
const REPEAT_WINDOW: Duration = Duration::from_secs(120);
const REPEATS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Fine,
    /// Open the same stream again, from where it is.
    Reopen,
    /// A size down. How fast the current one came in, × real time (None when
    /// there wasn't enough to measure).
    Smaller(Option<f64>),
}

pub struct Steady {
    opened: Instant,
    stall_from: Option<Instant>,
    counted: bool,
    stalls: Vec<Instant>,
    /// (when, where the cache ends in the video) since this stall began
    fill: Vec<(Instant, f64)>,
    last_new: Option<Instant>,
    kicked: Option<Instant>,
    hangs: Vec<Instant>,
}

/// What the player looks like this tenth of a second.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// A picture is up, the stream is loaded, and you haven't paused it.
    pub playing: bool,
    /// mpv stopped to wait for data.
    pub waiting: bool,
    /// Where the cache ends, in the video's seconds (0: mpv doesn't say).
    pub cache_end: f64,
    /// Auto quality, and a smaller rung below this one.
    pub can_step_down: bool,
}

impl Steady {
    pub fn new(now: Instant) -> Steady {
        Steady {
            opened: now,
            stall_from: None,
            counted: false,
            stalls: Vec::new(),
            fill: Vec::new(),
            last_new: None,
            kicked: None,
            hangs: Vec::new(),
        }
    }

    /// A stream (re)opened: its start is not a stall.
    pub fn opened(&mut self, now: Instant) {
        self.opened = now;
        self.stall_from = None;
        self.counted = false;
        self.fill.clear();
        self.last_new = None;
    }

    /// A new video: nothing carries over.
    pub fn reset(&mut self, now: Instant) {
        *self = Steady::new(now);
    }

    /// How fast the cache filled while waiting, × real time.
    fn ratio(&self) -> Option<f64> {
        let (t0, c0) = *self.fill.first()?;
        let (t1, c1) = *self.fill.last()?;
        let secs = (t1 - t0).as_secs_f64();
        (secs >= 1.5).then(|| ((c1 - c0) / secs).max(0.0))
    }

    pub fn look(&mut self, now: Instant, l: Look) -> Verdict {
        if !l.playing || !l.waiting || now.duration_since(self.opened) < GRACE {
            self.stall_from = None;
            self.counted = false;
            self.fill.clear();
            self.last_new = None;
            return Verdict::Fine;
        }
        let from = *self.stall_from.get_or_insert(now);
        let waited = now.duration_since(from);

        // the cache's end while waiting; a jump (a seek) starts the measure again
        let usable = l.cache_end > 0.0;
        match self.fill.last() {
            Some(&(_, prev)) if usable && (l.cache_end < prev - 0.5 || l.cache_end > prev + 30.0) => {
                self.fill.clear();
                self.fill.push((now, l.cache_end));
                self.last_new = Some(now);
            }
            Some(&(_, prev)) if usable => {
                if l.cache_end > prev + 0.01 {
                    self.last_new = Some(now);
                }
                self.fill.push((now, l.cache_end));
            }
            None if usable => {
                self.fill.push((now, l.cache_end));
                self.last_new = Some(now);
            }
            _ => {}
        }
        let still_since = self.last_new.unwrap_or(from);
        let settled = from.duration_since(self.opened) >= SETTLE;

        if waited >= COUNTS_AFTER && !self.counted {
            self.counted = true;
            if settled {
                self.stalls.retain(|t| now.duration_since(*t) < REPEAT_WINDOW);
                self.stalls.push(from);
            }
        }

        // hung: nothing new for a while
        if now.duration_since(still_since) >= HUNG_AFTER {
            self.hangs.retain(|t| now.duration_since(*t) < REPEAT_WINDOW);
            if l.can_step_down && !self.hangs.is_empty() {
                self.hangs.clear();
                self.stalls.clear();
                self.kicked = Some(now);
                return Verdict::Smaller(Some(0.0));
            }
            if self.kicked.is_none_or(|k| now.duration_since(k) >= KICK_EVERY) {
                self.kicked = Some(now);
                self.hangs.push(now);
                return Verdict::Reopen;
            }
        }
        if l.can_step_down && settled {
            // arriving, but slower than it plays (nothing at all is a hang, above)
            if waited >= JUDGE_AFTER {
                if let Some(r) = self.ratio().filter(|r| *r > 0.02 && *r < TOO_SLOW) {
                    self.stalls.clear();
                    return Verdict::Smaller(Some(r));
                }
            }
            // stopping again and again
            if self.stalls.len() >= REPEATS {
                self.stalls.clear();
                return Verdict::Smaller(self.ratio());
            }
        }
        Verdict::Fine
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock in tenths of a second.
    struct Run {
        s: Steady,
        t0: Instant,
        tick: u64,
    }

    impl Run {
        fn new() -> Run {
            let t0 = Instant::now();
            Run { s: Steady::new(t0), t0, tick: 0 }
        }
        fn now(&self) -> Instant {
            self.t0 + Duration::from_millis(self.tick * 100)
        }
        /// `secs` of ticks; `cache` gives the cache's end at each one.
        fn run(&mut self, secs: f64, waiting: bool, auto: bool, cache: impl Fn(f64) -> f64) -> Vec<Verdict> {
            let mut out = Vec::new();
            let n = (secs * 10.0).round() as u64;
            for i in 0..n {
                self.tick += 1;
                let v = self.s.look(self.now(), Look { playing: true, waiting, cache_end: cache(i as f64 / 10.0), can_step_down: auto });
                if v != Verdict::Fine {
                    // as the player does: the stream opens again
                    self.s.opened(self.now());
                    out.push(v);
                }
            }
            out
        }
    }

    #[test]
    fn playing_smoothly_is_fine() {
        let mut r = Run::new();
        assert!(r.run(60.0, false, true, |t| 100.0 + t).is_empty());
    }

    #[test]
    fn the_start_is_not_a_stall() {
        let mut r = Run::new();
        // waiting from the first tick, nothing arriving: still inside the grace
        assert!(r.run(1.9, true, true, |_| 0.0).is_empty());
    }

    #[test]
    fn a_quick_refill_after_a_seek_is_fine() {
        let mut r = Run::new();
        r.run(5.0, false, true, |t| 300.0 + t);
        // a seek: the cache restarts at 600 and fills at 20× real time
        assert!(r.run(0.6, true, true, |t| 600.0 + 20.0 * t).is_empty());
        assert!(r.run(30.0, false, true, |t| 700.0 + t).is_empty());
    }

    #[test]
    fn too_slow_in_auto_steps_down_with_the_rate() {
        let mut r = Run::new();
        r.run(20.0, false, true, |t| 100.0 + t);
        let v = r.run(3.0, true, true, |t| 110.0 + 0.6 * t);
        assert_eq!(v.len(), 1);
        match v[0] {
            Verdict::Smaller(Some(x)) => assert!((x - 0.6).abs() < 0.05, "{x}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_slow_start_is_not_held_against_the_size() {
        let mut r = Run::new();
        // the opening's heavy first segments: two slow stops in the first seconds
        r.run(3.0, false, true, |t| 100.0 + t);
        assert!(r.run(4.0, true, true, |t| 103.0 + 0.6 * t).is_empty());
        r.run(3.0, false, true, |t| 106.0 + t);
        assert!(r.run(4.0, true, true, |t| 109.0 + 0.6 * t).is_empty());
        // later, the same is a size down
        r.run(10.0, false, true, |t| 120.0 + t);
        assert!(matches!(r.run(3.0, true, true, |t| 130.0 + 0.6 * t)[..], [Verdict::Smaller(_)]));
    }

    #[test]
    fn too_slow_on_a_fixed_quality_waits() {
        let mut r = Run::new();
        r.run(20.0, false, false, |t| 100.0 + t);
        assert!(r.run(4.0, true, false, |t| 110.0 + 0.6 * t).is_empty());
    }

    #[test]
    fn a_hung_stream_is_reopened_once_in_a_while() {
        let mut r = Run::new();
        r.run(5.0, false, false, |t| 100.0 + t);
        let v = r.run(5.5, true, false, |_| 110.0);
        assert_eq!(v, vec![Verdict::Reopen]);
        // reopened, and still hung: not again before 30 s
        assert!(r.run(20.0, true, false, |_| 110.0).is_empty());
        assert_eq!(r.run(15.0, true, false, |_| 110.0), vec![Verdict::Reopen]);
    }

    #[test]
    fn hung_twice_in_auto_steps_down() {
        let mut r = Run::new();
        r.run(5.0, false, true, |t| 100.0 + t);
        // nothing arrives (and nothing to measure at the start): opened again
        assert_eq!(r.run(5.5, true, true, |_| 105.0), vec![Verdict::Reopen]);
        r.run(20.0, false, true, |t| 105.0 + t);
        // hung again within two minutes: a size down
        assert_eq!(r.run(6.0, true, true, |_| 130.0), vec![Verdict::Smaller(Some(0.0))]);
    }

    #[test]
    fn one_hang_in_auto_keeps_the_size() {
        let mut r = Run::new();
        r.run(20.0, false, true, |t| 100.0 + t);
        // a hang where the connection is fast otherwise
        assert_eq!(r.run(5.5, true, true, |_| 120.0), vec![Verdict::Reopen]);
        // the next hang is minutes later: opened again, still the same size
        r.run(150.0, false, true, |t| 200.0 + t);
        assert_eq!(r.run(5.5, true, true, |_| 400.0), vec![Verdict::Reopen]);
    }

    #[test]
    fn three_short_stops_step_down() {
        let mut r = Run::new();
        r.run(20.0, false, true, |t| 100.0 + t);
        let mut got = Vec::new();
        for k in 0..3 {
            // a stop of 1.3 s that fills at 3× real time: each fine by itself
            got.extend(r.run(1.3, true, true, move |t| 200.0 + k as f64 * 40.0 + 3.0 * t));
            got.extend(r.run(20.0, false, true, |t| 300.0 + t));
        }
        assert_eq!(got.len(), 1);
        assert!(matches!(got[0], Verdict::Smaller(_)));
    }

    #[test]
    fn stops_far_apart_are_fine() {
        let mut r = Run::new();
        r.run(20.0, false, true, |t| 100.0 + t);
        for k in 0..4 {
            assert!(r.run(1.3, true, true, move |t| 200.0 + k as f64 * 40.0 + 3.0 * t).is_empty());
            assert!(r.run(70.0, false, true, |t| 300.0 + t).is_empty());
        }
    }

    #[test]
    fn user_pause_is_not_a_stall() {
        let mut r = Run::new();
        r.run(5.0, false, true, |t| 100.0 + t);
        let n = (30.0 * 10.0) as u64;
        for _ in 0..n {
            r.tick += 1;
            let v = r.s.look(r.now(), Look { playing: false, waiting: true, cache_end: 110.0, can_step_down: true });
            assert_eq!(v, Verdict::Fine);
        }
    }
}
