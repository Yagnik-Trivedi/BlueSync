//! This PC's sound during remote control: mono, 24 kHz, 16 bit (48 kB/s, fine for mobile
//! data). It goes on playing here too. For music in sync there is Theater mode.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use net::resample::Resampler;

use crate::platform::{self, Capture, Render};

pub const RATE_HZ: u32 = 24_000;
const CHUNK_SAMPLES: usize = RATE_HZ as usize / 50;
const RING_SAMPLES: usize = RATE_HZ as usize;
/// The player starts with this much waiting, and skips ahead when far more piles up.
const START_SAMPLES: usize = RATE_HZ as usize / 8;
const TOO_MANY_SAMPLES: usize = RATE_HZ as usize / 2;
const PLAY_GAIN: f32 = 0.8;
const FADE_IN_S: f32 = 1.0;

/// Captures what this PC plays until dropped.
pub struct Tap(Arc<AtomicBool>);

impl Drop for Tap {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

impl Tap {
    /// Calls `f` with messages `8 | rate u32 | i16…`; stops when it returns false.
    pub fn start(mut f: impl FnMut(Vec<u8>) -> bool + Send + 'static) -> Tap {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            let _ = platform::com_init();
            while !stop2.load(Relaxed) {
                match capture(&stop2, &mut f) {
                    Ok(true) => {} // another default output: open that one
                    Ok(false) => return,
                    Err(_) => std::thread::sleep(Duration::from_secs(1)),
                }
            }
        });
        Tap(stop)
    }
}

/// False: the listener is gone.
fn capture(stop: &AtomicBool, f: &mut impl FnMut(Vec<u8>) -> bool) -> windows::core::Result<bool> {
    let id = platform::default_output_id()?;
    let mut cap = Capture::open_loopback(&id)?;
    let (channels, rate_hz) = (cap.format.channels, cap.format.rate_hz);
    cap.start()?;
    let new_msg = || {
        let mut m = Vec::with_capacity(5 + CHUNK_SAMPLES * 2);
        m.push(8);
        m.extend_from_slice(&RATE_HZ.to_le_bytes());
        m
    };
    let mut msg = new_msg();
    let (mut sum, mut count, mut phase) = (0f32, 0f32, 0u32);
    let mut checked = Instant::now();
    let mut heard = true;
    while !stop.load(Relaxed) {
        cap.drain(|samples, frames, _| {
            for i in 0..frames {
                sum += samples.map_or(0.0, |s| {
                    let frame = &s[i * channels..(i + 1) * channels];
                    frame.iter().take(2).sum::<f32>() / channels.min(2) as f32
                });
                count += 1.0;
                phase += RATE_HZ;
                if phase < rate_hz {
                    continue;
                }
                phase -= rate_hz;
                // the average of the frames since the last sample: a simple low-pass
                let v = (sum / count).clamp(-1.0, 1.0);
                msg.extend_from_slice(&((v * 32_767.0) as i16).to_le_bytes());
                (sum, count) = (0.0, 0.0);
                if msg.len() == 5 + CHUNK_SAMPLES * 2 {
                    heard &= f(std::mem::replace(&mut msg, new_msg()));
                }
            }
        })?;
        if !heard {
            return Ok(false);
        }
        if checked.elapsed() > Duration::from_secs(1) {
            checked = Instant::now();
            if platform::default_output_id()? != id {
                return Ok(true);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(false)
}

/// Plays `Tap` messages from another PC on this one's default output, until dropped.
pub struct Player {
    ring: rtrb::Producer<f32>,
    stop: Arc<AtomicBool>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

impl Player {
    pub fn start() -> Player {
        let (ring, mut from) = rtrb::RingBuffer::new(RING_SAMPLES);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            let _ = platform::com_init();
            platform::boost_audio_thread();
            while !stop2.load(Relaxed) {
                let _ = play(&stop2, &mut from); // fails when the device goes away
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        Player { ring, stop }
    }

    pub fn push(&mut self, msg: &[u8]) {
        for s in msg.get(5..).unwrap_or_default().as_chunks::<2>().0 {
            let _ = (self.ring).push(i16::from_le_bytes(*s) as f32 / 32_768.0); // full: drop
        }
    }
}

fn play(stop: &AtomicBool, from: &mut rtrb::Consumer<f32>) -> windows::core::Result<()> {
    let mut out = Render::open(&platform::default_output_id()?)?;
    let (channels, rate_hz) = (out.format.channels, out.format.rate_hz);
    let ahead_frames = rate_hz / 25; // 40 ms in the Windows buffer
    let step = RATE_HZ as f64 / rate_hz as f64;
    let mut resampler = Resampler::default();
    let (mut playing, mut gain) = (false, 0f32);
    out.start()?;
    while !stop.load(Relaxed) {
        if from.slots() > TOO_MANY_SAMPLES {
            while from.slots() > START_SAMPLES {
                let _ = from.pop();
            }
        }
        playing = playing && from.slots() > 0 || from.slots() >= START_SAMPLES;
        let frames = ahead_frames.saturating_sub(out.padding()?);
        out.write(frames, |buf| {
            for frame in buf.chunks_exact_mut(channels) {
                let v = if playing {
                    gain = (gain + PLAY_GAIN / (FADE_IN_S * rate_hz as f32)).min(PLAY_GAIN);
                    resampler.next(step, || [from.pop().unwrap_or(0.0); 2])[0] * gain
                } else {
                    0.0
                };
                frame.fill(v);
            }
        })?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
