//! NTP-style clock sync: estimates `sender_clock − local_clock` from ping/pong
//! round trips, trusting the lowest-latency recent samples (PLAN §4).

use std::collections::VecDeque;

const KEEP: usize = 32; // ≈8 s of samples at 4 pings/s

#[derive(Default)]
pub struct ClockSync {
    samples: VecDeque<(i64, i64)>, // (round-trip µs, offset µs)
}

impl ClockSync {
    /// `t0`/`t1`: local send/receive time of the ping; `sender_us`: sender's clock at reply.
    pub fn update(&mut self, t0: i64, sender_us: i64, t1: i64) {
        if self.samples.len() == KEEP {
            self.samples.pop_front();
        }
        self.samples.push_back((t1 - t0, sender_us - (t0 + t1) / 2));
    }

    /// Offset from the fastest round trip seen recently (least queueing error).
    pub fn offset_us(&self) -> Option<i64> {
        self.samples.iter().min_by_key(|s| s.0).map(|s| s.1)
    }
}

#[cfg(test)]
mod tests {
    use super::ClockSync;

    #[test]
    fn picks_fastest_round_trip() {
        let mut c = ClockSync::default();
        // true offset 1000 µs; symmetric 5 ms trip, then a slow asymmetric 80 ms one
        c.update(0, 1000 + 5000, 10_000);
        c.update(20_000, 20_000 + 1000 + 70_000, 100_000);
        assert_eq!(c.offset_us(), Some(1000));
    }
}
