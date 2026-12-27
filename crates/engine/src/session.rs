//! A running BlueSync session.
//!
//! Loopback capture of the source device → one lock-free ring per output → each output
//! held at its target delay by a resampler (±0.1%) → optional network sender.
//! Also handles: default-device switch and restore (also after a crash or Ctrl+C),
//! keeping our source as default when Windows changes it, rejoin of devices that
//! disconnect, hands-free detection, test clicks and mic latency measurement.

use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Once, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use net::resample::{Frame, Resampler};

use crate::platform::{self, Capture, Render};
use crate::sender::{self, Sender};

pub use crate::sender::ReceiverInfo;

pub const BASE_LATENCY_MS: f64 = 60.0; // capture→device buffering before per-device delay
const RENDER_PAD_MS: f64 = 30.0; // how far ahead we keep each WASAPI buffer filled
const SAFE_VOLUME: f32 = 0.5; // Windows volume cap per output at start (hearing safety)
const FADE_IN_S: f64 = 1.0;
/// Ring capacity, seconds: must exceed the largest network delay (1.5 s) + slider (0.5 s).
const RING_S: usize = 3;
pub const MAX_OUTPUTS: usize = 5;
const TICK: Duration = Duration::from_millis(5);
const SUPERVISE_EVERY: Duration = Duration::from_secs(1);
const SMOOTHING: f64 = 0.02; // latency EMA per tick (≈250 ms time constant)
const KP_PER_MS: f64 = 1e-4; // speed change per ms of latency error: 10 ms → 0.1%
const MAX_SPEED_DEV: f64 = 0.001; // ±0.1% (PLAN §4), inaudible
const SNAP_MS: f64 = 40.0; // errors above this are fixed by skipping input, not resampling
const HANDS_FREE_MAX_HZ: u32 = 16_000; // HFP "Headset" endpoints run at 8/16 kHz
const MEASURE_GAIN_MILLI: u32 = 500; // click level while measuring with the mic
const CLICK_HZ: f32 = 2000.0;
const CLICK_S: f64 = 0.005;
const QPC_PER_S: i64 = 10_000_000;

pub struct OutputCfg {
    pub id: String,
    pub name: String,
    /// Extra delay on top of the base buffering, to line this device up with the others.
    /// May be negative in Theater mode (device slower than the phones).
    pub delay_ms: f64,
    /// 0..1, applied digitally after the fade-in.
    pub volume: f32,
}

pub struct Config {
    /// Render endpoint captured by loopback; made the Windows default while running
    /// (S1: laptop speakers, S2: VB-Cable "CABLE Input").
    pub source_id: String,
    /// S1: mute the source so only the outputs are heard (loopback is pre-mute, s1).
    pub mute_source: bool,
    pub outputs: Vec<OutputCfg>,
    /// Theater mode: stream to network receivers, heard this long after capture.
    pub network_delay_ms: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OutState {
    /// Device not connected; rejoins automatically when it comes back.
    Waiting,
    Buffering,
    Playing,
}

pub struct OutStatus {
    pub name: String,
    pub state: OutState,
    pub latency_ms: f64,
    pub target_ms: f64,
    pub speed_ppm: i64,
    pub underruns: u64,
    /// Device is in Bluetooth hands-free mode (low quality, PLAN problem #6).
    pub hands_free: bool,
}

/// Shared between a session and one output thread. Atomics only: no locks in audio loops.
#[derive(Default)]
struct Ctl {
    target_us: AtomicI64,
    /// The user's per-device delay; target = base + this.
    delay_us: AtomicI64,
    gain_milli: AtomicU32,
    latency_us: AtomicI64,
    speed_ppm: AtomicI64,
    underruns: AtomicU64,
    state: AtomicU8, // OutState as u8
    hands_free: AtomicBool,
    running: AtomicBool,
}

struct Out {
    id: String,
    name: String,
    ctl: Arc<Ctl>,
}

/// Flags the capture thread reads every packet.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    clicks: AtomicBool,
    /// Send silence to the phones, so the mic only hears the device being measured.
    net_silent: AtomicBool,
    /// QPC (100 ns) at which some test click was emitted; clicks repeat every second.
    click_qpc: AtomicI64,
    error: Mutex<Option<String>>,
}

pub struct Session {
    outs: Arc<Vec<Out>>,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    sender: Option<Sender>,
    restore: Option<Restore>,
}

/// Held for as long as this process may run sessions. A second copy of BlueSync would
/// "restore" the first one's audio settings while it is still playing.
pub struct InstanceLock(#[allow(dead_code)] std::fs::File);

/// `None` when another BlueSync is already running.
pub fn single_instance() -> Option<InstanceLock> {
    let p = restore_path().with_file_name("running.lock");
    std::fs::create_dir_all(p.parent()?).ok()?;
    let f = std::fs::File::create(p).ok()?;
    f.try_lock().ok()?; // released by Windows when the process ends, however it ends
    Some(InstanceLock(f))
}

/// What we changed in Windows and must put back (also persisted for crash recovery).
struct Restore {
    default_id: String,
    source_id: String,
    source_was_muted: bool,
}

fn restore_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into());
    PathBuf::from(base).join("BlueSync").join("restore.txt")
}

impl Restore {
    fn save(&self) -> std::io::Result<()> {
        let p = restore_path();
        std::fs::create_dir_all(p.parent().unwrap_or(&p))?;
        let muted = if self.source_was_muted { "1" } else { "0" };
        let text = format!("{}\n{}\n{muted}\n", self.default_id, self.source_id);
        std::fs::write(p, text)
    }

    fn apply(&self) {
        let _ = platform::set_default_output(&self.default_id);
        let _ = platform::set_mute(&self.source_id, self.source_was_muted);
        let _ = std::fs::remove_file(restore_path());
    }
}

/// Puts back the default output and source mute left by a session that did not stop
/// cleanly (crash, Ctrl+C, power cut). Safe to call any time; true if it restored.
pub fn restore_after_crash() -> bool {
    let Ok(text) = std::fs::read_to_string(restore_path()) else {
        return false;
    };
    let _ = platform::com_init();
    let mut l = text.lines();
    let (Some(default_id), Some(source_id)) = (l.next(), l.next()) else {
        let _ = std::fs::remove_file(restore_path());
        return false;
    };
    Restore {
        default_id: default_id.into(),
        source_id: source_id.into(),
        source_was_muted: l.next() == Some("1"),
    }
    .apply();
    true
}

fn install_crash_hooks() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_after_crash();
            prev(info);
        }));
        platform::on_ctrl_c(|| {
            restore_after_crash();
        });
    });
}

impl Session {
    pub fn start(cfg: Config) -> Result<Session, Box<dyn Error>> {
        if cfg.outputs.len() > MAX_OUTPUTS {
            return Err(format!("at most {MAX_OUTPUTS} devices").into());
        }
        platform::com_init()?;
        restore_after_crash();
        install_crash_hooks();
        let source = cfg.source_id.clone();

        let restore = Restore {
            default_id: platform::default_output_id()?,
            source_id: source.clone(),
            source_was_muted: platform::is_muted(&source)?,
        };
        restore.save()?;
        match Self::start_streams(cfg) {
            Ok(mut session) => {
                session.restore = Some(restore);
                Ok(session)
            }
            Err(e) => {
                restore.apply(); // never leave the laptop muted after a failed start
                Err(e)
            }
        }
    }

    fn start_streams(cfg: Config) -> Result<Session, Box<dyn Error>> {
        let (source, mute_source) = (cfg.source_id.clone(), cfg.mute_source);
        if platform::default_output_id()? != source {
            platform::set_default_output(&source)?;
        }
        if mute_source {
            platform::set_mute(&source, true)?;
            if !platform::is_muted(&source)? {
                return Err("could not mute the capture device; it would play along (echo)".into());
            }
        }
        // COM objects can't cross threads: read the rate here, open the stream in its thread.
        let in_rate = Capture::open_loopback(&source)?.format.rate_hz;

        let outs: Arc<Vec<Out>> = Arc::new(
            cfg.outputs
                .into_iter()
                .map(|o| {
                    let ctl = Ctl::default();
                    ctl.delay_us.store((o.delay_ms * 1000.0) as i64, Relaxed);
                    set_target(&ctl, cfg.network_delay_ms.unwrap_or(BASE_LATENCY_MS));
                    ctl.gain_milli
                        .store((o.volume.clamp(0.0, 1.0) * 1000.0) as u32, Relaxed);
                    Out {
                        id: o.id,
                        name: o.name,
                        ctl: Arc::new(ctl),
                    }
                })
                .collect(),
        );
        let shared = Arc::new(Shared::default());

        let (net_rings, sender) = match cfg.network_delay_ms {
            Some(delay_ms) => {
                let (fp, fc) = rtrb::RingBuffer::new(RING_S * 2 * in_rate as usize);
                let (ap, ac) = rtrb::RingBuffer::new(1024);
                let s = sender::start(fc, ac, in_rate, delay_ms)?;
                (Some((fp, ap)), Some(s))
            }
            None => (None, None),
        };

        let (ring_tx, ring_rx) = mpsc::channel();
        let mut threads = Vec::new();
        {
            let (shared, source) = (shared.clone(), source.clone());
            let feed = Feed {
                ring_rx,
                rings: outs.iter().map(|_| None).collect(),
                net: net_rings,
                pos: 0,
                net_pos: 0,
            };
            threads.push(std::thread::spawn(move || {
                capture_with_retry(&source, in_rate, feed, &shared)
            }));
        }
        {
            let (shared, outs) = (shared.clone(), outs.clone());
            let net_delay = sender.as_ref().map(|s| s.delay_ms.clone());
            threads.push(std::thread::spawn(move || {
                let source = Source {
                    id: source,
                    mute: mute_source,
                    rate_hz: in_rate,
                };
                supervise(&source, &outs, ring_tx, net_delay, &shared)
            }));
        }

        Ok(Session {
            outs,
            shared,
            threads,
            sender,
            restore: None, // set by start()
        })
    }

    pub fn status(&self) -> Vec<OutStatus> {
        self.outs
            .iter()
            .map(|o| {
                let c = &o.ctl;
                OutStatus {
                    name: o.name.clone(),
                    state: match c.state.load(Relaxed) {
                        1 => OutState::Buffering,
                        2 => OutState::Playing,
                        _ => OutState::Waiting,
                    },
                    latency_ms: c.latency_us.load(Relaxed) as f64 / 1000.0,
                    target_ms: c.target_us.load(Relaxed) as f64 / 1000.0,
                    speed_ppm: c.speed_ppm.load(Relaxed),
                    underruns: c.underruns.load(Relaxed),
                    hands_free: c.hands_free.load(Relaxed),
                }
            })
            .collect()
    }

    /// Live delay change for output `i` (calibration slider). In Theater mode it is a
    /// trim on top of the network delay, so 0 = in time with the phones.
    pub fn set_delay_ms(&self, i: usize, delay_ms: f64) {
        if let Some(o) = self.outs.get(i) {
            o.ctl.delay_us.store((delay_ms * 1000.0) as i64, Relaxed);
            let base_ms = self.network_delay_ms().map_or(BASE_LATENCY_MS, f64::from);
            set_target(&o.ctl, base_ms);
        }
    }

    /// Theater mode: the delay phones play at now (raised for slow phones).
    pub fn network_delay_ms(&self) -> Option<u32> {
        self.sender.as_ref().map(|s| s.delay_ms.load(Relaxed))
    }

    pub fn set_volume(&self, i: usize, volume: f32) {
        if let Some(o) = self.outs.get(i) {
            let milli = (volume.clamp(0.0, 1.0) * 1000.0) as u32;
            o.ctl.gain_milli.store(milli, Relaxed);
        }
    }

    /// Replace the audio with a click every second on all outputs (calibration).
    pub fn set_clicks(&self, on: bool) {
        self.shared.clicks.store(on, Relaxed);
    }

    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().ok()?.clone()
    }

    pub fn receivers(&self) -> Vec<ReceiverInfo> {
        self.sender
            .as_ref()
            .map(Sender::receivers)
            .unwrap_or_default()
    }

    /// Receiver page addresses (Theater mode), most likely one first. The list follows
    /// the laptop to another Wi-Fi.
    pub fn urls(&self) -> Vec<String> {
        self.sender.as_ref().map(Sender::urls).unwrap_or_default()
    }

    /// Pops a message up on every connected receiver; returns how many there are.
    pub fn send_note(&self, name: &str, text: &str) -> usize {
        (self.sender.as_ref()).map_or(0, |s| s.send_note(name, text))
    }

    /// Shows the laptop's screen on the phones, or stops that. Theater mode only.
    pub fn set_cast(&self, on: bool) {
        if let Some(s) = &self.sender {
            s.cast().set_on(on);
        }
    }

    /// Shows the next monitor instead.
    pub fn cast_next_monitor(&self) {
        if let Some(s) = &self.sender {
            s.cast().monitor.next();
        }
    }

    /// How many phones have the screen connection open (they see it while it is on).
    pub fn cast_viewers(&self) -> u32 {
        self.sender.as_ref().map_or(0, |s| s.cast().viewers())
    }

    /// (name, text) of messages sent from receivers since the last call.
    pub fn take_notes(&self) -> Vec<(String, String)> {
        (self.sender.as_ref())
            .map(Sender::take_notes)
            .unwrap_or_default()
    }

    /// Measures capture→ear latency of output `i` with the default mic: plays test
    /// clicks on that output only for a few seconds. The mic's own input delay is in
    /// every result, so compare results between devices rather than using them alone.
    pub fn measure_latency_ms(&self, i: usize) -> Result<f64, Box<dyn Error>> {
        let gains: Vec<u32> = self
            .outs
            .iter()
            .map(|o| o.ctl.gain_milli.load(Relaxed))
            .collect();
        for (j, o) in self.outs.iter().enumerate() {
            o.ctl
                .gain_milli
                .store(if j == i { MEASURE_GAIN_MILLI } else { 0 }, Relaxed);
        }
        self.shared.net_silent.store(true, Relaxed);
        let clicks_were = self.shared.clicks.swap(true, Relaxed);
        std::thread::sleep(Duration::from_millis(1500)); // fade-in and old audio drain
        let heard = record_onsets(Duration::from_secs(5));
        self.shared.clicks.store(clicks_were, Relaxed);
        self.shared.net_silent.store(false, Relaxed);
        for (o, g) in self.outs.iter().zip(gains) {
            o.ctl.gain_milli.store(g, Relaxed);
        }

        let click = self.shared.click_qpc.load(Relaxed);
        click_latency_ms(&heard?, click).ok_or_else(|| {
            let name = self.outs.get(i).map_or("the device", |o| o.name.as_str());
            format!(
                "couldn't hear clear clicks from {name}: hold it against the laptop mic, \
                 keep the room quiet, and allow desktop apps to use the mic in Windows settings"
            )
            .into()
        })
    }

    /// Asks the threads to end without waiting (the app is closing).
    pub fn request_stop(&self) {
        self.shared.stop.store(true, Relaxed);
    }

    /// Stops everything and puts Windows back as it was. Also runs on drop.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while self.outs.iter().any(|o| o.ctl.running.load(Relaxed)) && Instant::now() < deadline {
            std::thread::sleep(TICK);
        }
        if let Some(s) = self.sender.take() {
            s.stop();
        }
        if let Some(r) = self.restore.take() {
            r.apply();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Median delay between clicks sent (one a second, `click` is one of them) and heard.
/// `None` unless at least 3 agree within 15 ms, so noise can't pass for a measurement.
fn click_latency_ms(heard: &[i64], click: i64) -> Option<f64> {
    let ms = |t: i64| (t - click).rem_euclid(QPC_PER_S) as f64 / 10_000.0;
    // distance on the 1 s circle: 999 ms and 1 ms are 2 ms apart
    let near = |a: f64, b: f64| (a - b + 500.0).rem_euclid(1000.0) - 500.0;
    heard.iter().map(|&t| ms(t)).find_map(|c| {
        let mut off: Vec<f64> = (heard.iter().map(|&t| near(ms(t), c)))
            .filter(|d| d.abs() <= 15.0)
            .collect();
        off.sort_by(f64::total_cmp);
        (off.len() >= 3).then(|| (c + off[off.len() / 2]).rem_euclid(1000.0))
    })
}

/// QPC times (100 ns) of click onsets heard by the default mic during `dur`.
fn record_onsets(dur: Duration) -> Result<Vec<i64>, Box<dyn Error>> {
    platform::com_init()?;
    let mut mic = Capture::open_mic()?;
    let (rate, ch) = (mic.format.rate_hz as i64, mic.format.channels);
    let mut samples: Vec<(i64, f32)> = Vec::new();
    mic.start()?;
    let end = Instant::now() + dur;
    while Instant::now() < end {
        mic.drain(|data, frames, qpc| {
            for k in 0..frames {
                let v = data.map_or(0.0, |d| d[k * ch].abs());
                samples.push((qpc + k as i64 * QPC_PER_S / rate, v));
            }
        })?;
        std::thread::sleep(Duration::from_millis(10));
    }
    let peak = samples.iter().map(|s| s.1).fold(0.0, f32::max);
    let threshold = peak * 0.3;
    let mut onsets: Vec<i64> = Vec::new();
    for &(t, v) in &samples {
        // a click, and the first sample of it: nothing loud in the previous half second
        if v > threshold && onsets.last().is_none_or(|&o| t - o > QPC_PER_S / 2) {
            onsets.push(t);
        }
    }
    Ok(onsets)
}

struct Source {
    id: String,
    mute: bool,
    rate_hz: u32,
}

/// Every second: (re)start outputs whose device is present, and keep our source as the
/// Windows default (Windows switches to newly connected headsets, PLAN problem #5).
/// Also keeps local outputs in time with phones when the network delay changes.
fn supervise(
    source: &Source,
    outs: &Arc<Vec<Out>>,
    ring_tx: mpsc::Sender<(usize, rtrb::Producer<f32>)>,
    net_delay: Option<Arc<AtomicU32>>,
    shared: &Arc<Shared>,
) {
    let _ = platform::com_init();
    platform::keep_awake();
    let in_rate = source.rate_hz;
    let mut volume_capped = vec![false; outs.len()];
    while !shared.stop.load(Relaxed) {
        if let Some(d) = &net_delay {
            for o in outs.iter() {
                set_target(&o.ctl, d.load(Relaxed) as f64);
            }
        }
        if let Ok(present) = platform::list_outputs() {
            for (i, o) in outs.iter().enumerate() {
                if o.ctl.running.load(Relaxed) || !present.iter().any(|p| p.id == o.id) {
                    continue;
                }
                if !volume_capped[i] {
                    volume_capped[i] = platform::cap_volume(&o.id, SAFE_VOLUME).is_ok();
                }
                let (producer, consumer) = rtrb::RingBuffer::new(RING_S * 2 * in_rate as usize);
                if ring_tx.send((i, producer)).is_err() {
                    return; // capture thread is gone
                }
                o.ctl.running.store(true, Relaxed);
                let (id, ctl, shared) = (o.id.clone(), o.ctl.clone(), shared.clone());
                std::thread::spawn(move || {
                    let _ = run_output(&id, consumer, in_rate, &ctl, &shared.stop);
                    ctl.state.store(OutState::Waiting as u8, Relaxed);
                    ctl.running.store(false, Relaxed);
                });
            }
        }
        if platform::default_output_id().is_ok_and(|d| d != source.id) {
            let _ = platform::set_default_output(&source.id);
        }
        // Volume keys unmute the laptop speakers, which would then play along (echo).
        if source.mute && platform::is_muted(&source.id).is_ok_and(|m| !m) {
            let _ = platform::set_mute(&source.id, true);
        }
        std::thread::sleep(SUPERVISE_EVERY);
    }
}

type NetRings = (rtrb::Producer<f32>, rtrb::Producer<(u64, i64)>);

/// Where captured audio goes; survives re-opening the capture device.
struct Feed {
    ring_rx: mpsc::Receiver<(usize, rtrb::Producer<f32>)>,
    rings: Vec<Option<rtrb::Producer<f32>>>,
    net: Option<NetRings>,
    /// Frames captured so far.
    pos: u64,
    /// Frames handed to the network ring (behind `pos` if a full ring dropped some).
    net_pos: u64,
}

/// Runs the capture; if its device goes away (sleep, driver restart), opens it again.
fn capture_with_retry(source: &str, in_rate: u32, mut feed: Feed, shared: &Shared) {
    platform::boost_audio_thread();
    let set_error = |e: Option<String>| *shared.error.lock().unwrap_or_else(|p| p.into_inner()) = e;
    while !shared.stop.load(Relaxed) {
        if let Err(e) = run_capture(source, in_rate, &mut feed, shared, || set_error(None)) {
            set_error(Some(format!("Capture interrupted, retrying: {e}")));
            std::thread::sleep(SUPERVISE_EVERY);
        }
    }
}

/// Loopback → every output's ring (+ network ring), as stereo frames at the capture rate.
fn run_capture(
    source: &str,
    in_rate: u32,
    feed: &mut Feed,
    shared: &Shared,
    on_running: impl FnOnce(),
) -> windows::core::Result<()> {
    platform::com_init()?;
    let mut capture = Capture::open_loopback(source)?;
    // Silence on the source keeps loopback delivering packets while nothing plays,
    // so the timeline never pauses (PLAN problem #18).
    let mut keepalive = Render::open(source)?;
    let (channels, rate) = (capture.format.channels, capture.format.rate_hz as u64);
    let keepalive_frames = (RENDER_PAD_MS * keepalive.format.rate_hz as f64 / 1000.0) as u32;
    let click_frames = (CLICK_S * rate as f64) as u64;
    if capture.format.rate_hz != in_rate {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_ABORT,
            "the capture device's sample rate changed; press Stop, then Start",
        ));
    }
    let Feed {
        ring_rx,
        rings,
        net,
        pos,
        net_pos,
    } = feed;
    keepalive.start()?;
    capture.start()?;
    on_running();

    while !shared.stop.load(Relaxed) {
        while let Ok((i, p)) = ring_rx.try_recv() {
            rings[i] = Some(p);
        }
        let free = keepalive_frames.saturating_sub(keepalive.padding()?);
        if free > 0 {
            keepalive.write(free, |buf| buf.fill(0.0))?;
        }
        capture.drain(|data, frames, qpc| {
            let clicks = shared.clicks.load(Relaxed);
            if clicks {
                let first_click = pos.div_ceil(rate) * rate;
                if first_click < *pos + frames as u64 {
                    let k = (first_click - *pos) as i64;
                    let at = qpc + k * QPC_PER_S / rate as i64;
                    shared.click_qpc.store(at, Relaxed);
                }
            }
            let frame = |k: usize| -> Frame {
                if clicks {
                    let t = (*pos + k as u64) % rate;
                    let v = if t < click_frames {
                        0.5 * (std::f32::consts::TAU * CLICK_HZ * t as f32 / rate as f32).sin()
                    } else {
                        0.0
                    };
                    return [v, v];
                }
                match data {
                    Some(d) => {
                        let f = &d[k * channels..];
                        [f[0], if channels > 1 { f[1] } else { f[0] }]
                    }
                    None => [0.0, 0.0],
                }
            };
            let samples = || (0..frames).flat_map(&frame);
            for p in rings.iter_mut().flatten().filter(|p| !p.is_abandoned()) {
                if let Ok(chunk) = p.write_chunk_uninit(frames * 2) {
                    chunk.fill_from_iter(samples());
                } // else: output stalled; it drops this packet and re-buffers
            }
            if let Some((fp, ap)) = net
                && let Ok(chunk) = fp.write_chunk_uninit(frames * 2)
            {
                if shared.net_silent.load(Relaxed) {
                    chunk.fill_from_iter(std::iter::repeat_n(0.0, frames * 2));
                } else {
                    chunk.fill_from_iter(samples());
                }
                let _ = ap.push((*net_pos, qpc / 10)); // anchor: frame pos ↔ capture time µs
                *net_pos += frames as u64;
            }
            *pos += frames as u64;
        })?;
        std::thread::sleep(TICK);
    }
    Ok(())
}

/// Ring → one device, holding capture→device latency at the output's target.
fn run_output(
    id: &str,
    mut ring: rtrb::Consumer<f32>,
    in_rate: u32,
    ctl: &Ctl,
    stop: &AtomicBool,
) -> windows::core::Result<()> {
    platform::com_init()?;
    platform::boost_audio_thread();
    let mut out = Render::open(id)?;
    let (out_rate, channels) = (out.format.rate_hz as f64, out.format.channels);
    ctl.hands_free
        .store(out.format.rate_hz <= HANDS_FREE_MAX_HZ, Relaxed);
    let in_rate = in_rate as f64;
    let nominal_step = in_rate / out_rate;
    let pad_frames = (RENDER_PAD_MS * out_rate / 1000.0) as u32;
    let fade_frames = FADE_IN_S * out_rate;

    let mut rs = Resampler::default();
    let mut priming = true;
    let mut smoothed_ms: Option<f64> = None;
    let mut played_frames = 0.0f64;
    ctl.state.store(OutState::Buffering as u8, Relaxed);
    out.start()?;

    while !stop.load(Relaxed) {
        std::thread::sleep(TICK);
        let target_ms = ctl.target_us.load(Relaxed) as f64 / 1000.0;
        let padding = out.padding()?;
        let ring_frames = ring.slots() / 2;
        let latency_ms = ring_frames as f64 * 1000.0 / in_rate + padding as f64 * 1000.0 / out_rate;
        let sm = smoothed_ms.get_or_insert(latency_ms);
        *sm += (latency_ms - *sm) * SMOOTHING;
        ctl.latency_us.store((*sm * 1000.0) as i64, Relaxed);

        let frames = pad_frames.saturating_sub(padding);
        if frames == 0 {
            continue;
        }
        if priming {
            if latency_ms < target_ms {
                out.write(frames, |buf| buf.fill(0.0))?;
                continue;
            }
            priming = false;
            *sm = latency_ms;
            ctl.state.store(OutState::Playing as u8, Relaxed);
        }
        if target_ms - *sm > SNAP_MS {
            // Delay raised a lot (slow phone joined): rebuild the buffer with silence.
            priming = true;
            ctl.state.store(OutState::Buffering as u8, Relaxed);
            out.write(frames, |buf| buf.fill(0.0))?;
            continue;
        }
        if *sm - target_ms > SNAP_MS {
            // Far too much buffered (stall, or delay lowered): skip input instead of racing.
            let skip = (((*sm - target_ms) * in_rate / 1000.0) as usize * 2).min(ring.slots());
            if let Ok(chunk) = ring.read_chunk(skip & !1) {
                chunk.commit_all();
            }
            smoothed_ms = None;
            continue;
        }

        let err_ms = *sm - target_ms;
        let speed = 1.0 + (err_ms * KP_PER_MS).clamp(-MAX_SPEED_DEV, MAX_SPEED_DEV);
        ctl.speed_ppm.store(((speed - 1.0) * 1e6) as i64, Relaxed);
        let step = nominal_step * speed;
        if (ring_frames as f64) < frames as f64 * step + 2.0 {
            // Starved (or delay raised): silence, then rebuild the buffer to target.
            ctl.underruns.fetch_add(1, Relaxed);
            ctl.state.store(OutState::Buffering as u8, Relaxed);
            priming = true;
            out.write(frames, |buf| buf.fill(0.0))?;
            continue;
        }

        let volume = ctl.gain_milli.load(Relaxed) as f32 / 1000.0;
        out.write(frames, |buf| {
            for frame in buf.chunks_exact_mut(channels) {
                let [l, r] = rs.next(step, || pop_frame(&mut ring));
                let gain = (played_frames / fade_frames).min(1.0) as f32 * volume;
                played_frames += 1.0;
                frame.fill(0.0);
                if channels == 1 {
                    frame[0] = (l + r) * 0.5 * gain;
                } else {
                    frame[0] = l * gain;
                    frame[1] = r * gain;
                }
            }
        })?;
    }
    Ok(())
}

fn set_target(ctl: &Ctl, base_ms: f64) {
    let us = (base_ms * 1000.0) as i64 + ctl.delay_us.load(Relaxed);
    // Less buffering than the base would run dry.
    ctl.target_us
        .store(us.max((BASE_LATENCY_MS * 1000.0) as i64), Relaxed);
}

fn pop_frame(ring: &mut rtrb::Consumer<f32>) -> Frame {
    [ring.pop().unwrap_or(0.0), ring.pop().unwrap_or(0.0)]
}

#[cfg(test)]
mod tests {
    use super::{QPC_PER_S, click_latency_ms};

    #[test]
    fn measures_clicks_and_rejects_noise() {
        let ms = QPC_PER_S / 1000;
        // clicks at 0 s, 1 s, 2 s heard 998..1002 ms later: wraps around the 1 s period
        let heard = [998 * ms, QPC_PER_S + 1002 * ms, 2 * QPC_PER_S + 1000 * ms];
        let got = click_latency_ms(&heard, 0).unwrap();
        assert!(!(1.0..=999.0).contains(&got), "{got}");
        let noise = [100 * ms, QPC_PER_S + 400 * ms, 2 * QPC_PER_S + 700 * ms];
        assert_eq!(click_latency_ms(&noise, 0), None);
    }
}
