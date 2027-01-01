//! How far another computer's clock is from this one's. Each time something's said,
//! it carries when it was sent and what was last heard, so the way there and back
//! can be measured; the quickest round trips tell the most.

use std::collections::VecDeque;

const KEPT: usize = 8;
/// Without a round trip yet: clocks this close are taken to be the same, since most
/// computers set theirs from the internet.
const SAME: i64 = 1500;
/// How long a message is taken to be on its way until it's been measured.
const ON_ITS_WAY: i64 = 150;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clock {
    trips: VecDeque<(i64, i64)>,
    rough: i64,
}

impl Clock {
    /// Something sent at `sent` by their clock arrived at `now` by ours. `echo`: when
    /// we'd sent the last thing they heard, and how long they'd had it.
    pub fn heard(&mut self, sent: i64, now: i64, echo: Option<(i64, i64)>) {
        let apart = sent + ON_ITS_WAY - now;
        self.rough = if apart.abs() < SAME { 0 } else { apart };
        let Some((ours, had)) = echo else { return };
        let trip = now - ours - had;
        if !(0..60_000).contains(&trip) || had < 0 {
            return;
        }
        let off = sent - (now - trip / 2);
        if let Some((best, was)) = self.best()
            && (off - was).abs() > (trip + best) / 2 + 100
        {
            // one of the clocks was set, or a computer slept
            self.trips.clear();
        }
        self.trips.push_back((trip, off));
        if self.trips.len() > KEPT {
            self.trips.pop_front();
        }
    }

    fn best(&self) -> Option<(i64, i64)> {
        self.trips.iter().min().copied()
    }

    /// Their clock less ours, in milliseconds.
    pub fn off(&self) -> i64 {
        self.best().map_or(self.rough, |(_, off)| off)
    }

    /// There and back.
    pub fn trip(&self) -> Option<i64> {
        self.best().map(|(trip, _)| trip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quickest_trip_says_how_far_apart_they_are() {
        let mut c = Clock::default();
        // theirs is 5 s ahead; 100 ms each way, then one that was slow on the way back
        c.heard(10_000 + 5_000, 10_100, Some((9_700, 200)));
        assert_eq!(c.off(), 5_000);
        c.heard(12_000 + 5_000, 12_900, Some((11_800, 100)));
        assert_eq!(c.off(), 5_000);
        assert_eq!(c.trip(), Some(200));
    }

    #[test]
    fn before_a_round_trip_clocks_that_are_close_are_the_same() {
        let mut c = Clock::default();
        c.heard(1_000, 1_400, None);
        assert_eq!(c.off(), 0);
        c.heard(61_000, 1_400, None);
        assert_eq!(c.off(), 59_750);
    }

    #[test]
    fn a_clock_that_was_set_is_measured_again() {
        let mut c = Clock::default();
        c.heard(10_000, 10_050, Some((9_950, 0)));
        assert_eq!(c.off(), 0);
        c.heard(20_000 - 3_000, 20_200, Some((19_800, 0)));
        assert_eq!(c.off(), -3_000);
    }

    #[test]
    fn what_cant_be_is_left_out() {
        let mut c = Clock::default();
        c.heard(10_000, 10_050, Some((99_000, 0)));
        c.heard(10_000, 10_050, Some((9_000, -50)));
        assert_eq!(c.trip(), None);
    }
}
