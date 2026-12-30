//! Whether this computer keeps up with the shader an episode is enlarged by.
//!
//! The picture is drawn on the interface's thread, so a shader that's too much
//! for the graphics card slows every button down too, the one that turns it off
//! among them. Dropped frames alone don't say so: mpv drops all of them while
//! the window is hidden, and nothing is painted then. So a second counts as slow
//! when frames were dropped and the window still painted, and it takes several
//! in a row (a seek, or the shader's first frame, costs one).
//!
//! This is the deciding part only, as in `steady.rs`.

use std::time::{Duration, Instant};

const SECOND: Duration = Duration::from_secs(1);
/// A third of an episode's 24 frames.
const DROPPED: i64 = 8;
const IN_A_ROW: u32 = 4;

#[derive(Default)]
pub struct Pace {
    from: Option<(Instant, i64)>,
    painted: bool,
    slow: u32,
}

impl Pace {
    /// The window was painted, with the picture in it.
    pub fn painted(&mut self) {
        self.painted = true;
    }

    /// `working`: the shader has a moving picture to work on. `dropped`: mpv's
    /// count of frames that came too late. True once: it's too slow.
    pub fn look(&mut self, now: Instant, working: bool, dropped: i64) -> bool {
        if !working {
            *self = Pace::default();
            return false;
        }
        let Some((since, before)) = self.from else {
            self.from = Some((now, dropped));
            return false;
        };
        if now.duration_since(since) < SECOND {
            return false;
        }
        // a tick can come late: what counts is how many were lost a second
        let lost = (dropped - before) as f64 / now.duration_since(since).as_secs_f64();
        self.slow = if self.painted && lost >= DROPPED as f64 { self.slow + 1 } else { 0 };
        self.from = Some((now, dropped));
        self.painted = false;
        if self.slow < IN_A_ROW {
            return false;
        }
        *self = Pace::default();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `secs` seconds, a tick each tenth, losing `lost` frames a second.
    /// Says after how many seconds it was too slow.
    fn run(p: &mut Pace, t: &mut Instant, dropped: &mut f64, secs: u32, lost: f64, painting: bool) -> Option<f32> {
        for tick in 0..secs * 10 {
            *t += Duration::from_millis(100);
            *dropped += lost / 10.0;
            if painting {
                p.painted();
            }
            if p.look(*t, true, *dropped as i64) {
                return Some(tick as f32 / 10.0);
            }
        }
        None
    }

    #[test]
    fn a_card_that_cannot_keep_up_is_noticed_in_seconds() {
        let (mut p, mut t, mut d) = (Pace::default(), Instant::now(), 0.0);
        let after = run(&mut p, &mut t, &mut d, 20, 14.0, true).expect("too slow");
        assert!((3.0..6.0).contains(&after), "{after}");
    }

    #[test]
    fn a_hiccup_or_a_few_lost_frames_are_not_too_slow() {
        let (mut p, mut t, mut d) = (Pace::default(), Instant::now(), 0.0);
        for _ in 0..10 {
            assert_eq!(run(&mut p, &mut t, &mut d, 2, 24.0, true), None);
            assert_eq!(run(&mut p, &mut t, &mut d, 2, 1.0, true), None);
        }
        assert_eq!(run(&mut p, &mut t, &mut d, 60, 3.0, true), None);
    }

    #[test]
    fn a_hidden_window_is_not_slow() {
        let (mut p, mut t, mut d) = (Pace::default(), Instant::now(), 0.0);
        assert_eq!(run(&mut p, &mut t, &mut d, 5, 0.0, true), None);
        assert_eq!(run(&mut p, &mut t, &mut d, 60, 24.0, false), None);
        assert_eq!(run(&mut p, &mut t, &mut d, 5, 0.0, true), None);
    }

    #[test]
    fn a_pause_and_another_episode_start_over() {
        let (mut p, mut t, mut d) = (Pace::default(), Instant::now(), 0.0);
        assert_eq!(run(&mut p, &mut t, &mut d, 3, 20.0, true), None);
        p.look(t, false, d as i64);
        // mpv counts from zero again
        d = 0.0;
        assert_eq!(run(&mut p, &mut t, &mut d, 3, 20.0, true), None);
    }
}
