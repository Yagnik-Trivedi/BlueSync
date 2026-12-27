//! Receiver side: jitter buffer + timed playout.
//!
//! The network thread writes packets into `Jitter`; the audio callback calls
//! `Playout::fill`, which plays sender time `play_time + offset − delay` and steers
//! its resampler (±0.1%) to stay on that time. Lock-free and allocation-free on the
//! callback side (atomics + a seqlock for the pos↔time anchor).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

use crate::proto::FRAMES_PER_PACKET as FPP;
use crate::resample::{Frame, Resampler};

const CAP_PACKETS: usize = 1600; // 8 s at 48 kHz, 2 s at 192 kHz (longest delay: 1.5 s)
const JUMP_S: f64 = 0.02; // further off than this: jump instead of steering
const KP_PER_MS: f64 = 1e-4; // 10 ms error → 0.1% speed change
const MAX_SPEED_DEV: f64 = 0.001;

pub struct Jitter {
    samples: Box<[AtomicU32]>, // f32 bits, stereo interleaved
    stamps: Box<[AtomicU64]>,  // per packet slot: pos + 1 of the packet held, 0 = empty
    seq: AtomicU64,            // seqlock version for the anchor below
    anchor: [AtomicU64; 3],    // pos, time_us, rate of the latest packet
}

impl Default for Jitter {
    fn default() -> Self {
        fn zeros<T: Default>(n: usize) -> Box<[T]> {
            (0..n).map(|_| T::default()).collect()
        }
        Self {
            samples: zeros(CAP_PACKETS * FPP * 2),
            stamps: zeros(CAP_PACKETS),
            seq: AtomicU64::new(0),
            anchor: Default::default(),
        }
    }
}

impl Jitter {
    /// Network thread only (single writer): store one Audio packet.
    pub fn write(&self, pos: u64, time_us: i64, rate: u32, frames: impl Iterator<Item = Frame>) {
        let slot = (pos as usize / FPP) % CAP_PACKETS;
        self.stamps[slot].store(0, Ordering::Release);
        let base = slot * FPP * 2;
        for (i, [l, r]) in frames.take(FPP).enumerate() {
            self.samples[base + 2 * i].store(l.to_bits(), Ordering::Relaxed);
            self.samples[base + 2 * i + 1].store(r.to_bits(), Ordering::Relaxed);
        }
        self.stamps[slot].store(pos + 1, Ordering::Release);

        self.seq.fetch_add(1, Ordering::AcqRel);
        self.anchor[0].store(pos, Ordering::Relaxed);
        self.anchor[1].store(time_us as u64, Ordering::Relaxed);
        self.anchor[2].store(rate as u64, Ordering::Relaxed);
        self.seq.fetch_add(1, Ordering::Release);
    }

    fn frame(&self, pos: u64) -> Option<Frame> {
        let slot = (pos as usize / FPP) % CAP_PACKETS;
        if self.stamps[slot].load(Ordering::Acquire) != pos - pos % FPP as u64 + 1 {
            return None; // lost or not arrived yet
        }
        let i = (slot * FPP + pos as usize % FPP) * 2;
        Some([
            f32::from_bits(self.samples[i].load(Ordering::Relaxed)),
            f32::from_bits(self.samples[i + 1].load(Ordering::Relaxed)),
        ])
    }

    /// Latest (pos, time_us, rate), or None before the first packet.
    fn anchor(&self) -> Option<(u64, i64, u32)> {
        for _ in 0..4 {
            let v = self.seq.load(Ordering::Acquire);
            if v % 2 == 1 {
                continue;
            }
            let a = self.anchor.each_ref().map(|x| x.load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == v {
                return (a[2] != 0).then_some((a[0], a[1] as i64, a[2] as u32));
            }
        }
        None
    }
}

#[derive(Default)]
pub struct Playout {
    rs: Resampler,
    pulled: u64,
    started: bool,
}

impl Playout {
    /// Fills `out` (interleaved, `channels` per frame at `out_rate`) whose first frame
    /// reaches the ear at local time `play_us`. `offset_us` = sender clock − local clock.
    #[allow(clippy::too_many_arguments)]
    pub fn fill(
        &mut self,
        jitter: &Jitter,
        out: &mut [f32],
        channels: usize,
        out_rate: f64,
        play_us: i64,
        offset_us: i64,
        delay_us: i64,
        gain: f32,
    ) {
        let Some((apos, atime, rate)) = jitter.anchor() else {
            out.fill(0.0);
            return;
        };
        let rate = rate as f64;
        let sender_us = play_us + offset_us - delay_us;
        let desired = apos as f64 + (sender_us - atime) as f64 * rate / 1e6;
        if desired < 0.0 {
            out.fill(0.0);
            return;
        }
        let err = self.pulled as f64 - self.rs.lag() - desired; // frames ahead of target
        if !self.started || err.abs() > rate * JUMP_S {
            self.rs = Resampler::default();
            self.pulled = desired as u64 + 3; // lag() is 3 after a reset
            self.started = true;
        }
        let err_ms = err * 1000.0 / rate;
        let speed = 1.0 - (err_ms * KP_PER_MS).clamp(-MAX_SPEED_DEV, MAX_SPEED_DEV);
        let step = rate / out_rate * speed;

        let pulled = &mut self.pulled;
        for frame in out.chunks_exact_mut(channels) {
            let [l, r] = self.rs.next(step, || {
                let f = jitter.frame(*pulled).unwrap_or([0.0; 2]);
                *pulled += 1;
                f
            });
            frame.fill(0.0);
            if channels == 1 {
                frame[0] = (l + r) * 0.5 * gain;
            } else {
                frame[0] = l * gain;
                frame[1] = r * gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_the_frame_due_now() {
        let j = Jitter::default();
        // sender time of frame p is p / 48 kHz; sample value encodes p
        for k in 0..40u64 {
            let pos = k * FPP as u64;
            let frames = (pos..pos + FPP as u64).map(|p| [p as f32 / 1e4, 0.0]);
            j.write(pos, (pos * 1_000_000 / 48_000) as i64, 48_000, frames);
        }
        let mut p = Playout::default();
        let mut out = vec![0.0; 64 * 2];
        // play at local 100 ms, clocks equal, 50 ms delay → sender 50 ms → frame 2400
        p.fill(&j, &mut out, 2, 48_000.0, 100_000, 0, 50_000, 1.0);
        let got = out[2 * 20] * 1e4;
        assert!((got - 2420.0).abs() < 1.5, "{got}");
    }
}
