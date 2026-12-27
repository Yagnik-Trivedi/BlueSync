//! Phase 0 spike S2: play a quiet tone on several outputs (Bluetooth devices) at once
//! and report glitches per device. No args: list outputs. Args: output numbers to use.
//!
//! Glitch signals, per 10 s window:
//! - underruns: our 200 ms buffer ran empty (app-side starvation).
//! - jump: spread of (device clock - QPC) inside the window. A stall or skip in the
//!   device's playback shows as a step; steady playback stays within a few ms.
//!
//! Ears are the ground truth: each device gets its own pitch, listen for stutter.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IAudioClock, IAudioRenderClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ,
};
use windows::core::{HSTRING, Result};

const AMP_MAX: f32 = 0.05; // −26 dBFS hearing-safety cap for the test tone
const FADE_IN_S: f32 = 1.0;
const BUFFER_100NS: i64 = 2_000_000; // 200 ms WASAPI buffer
const SETTLE: Duration = Duration::from_secs(3); // ignore BT start-up before measuring
const REPORT_EVERY: Duration = Duration::from_secs(10);
const JUMP_WARN_MS: f64 = 20.0; // tune once we see this device's normal jitter

fn main() -> Result<()> {
    // SAFETY: COM init on the main thread.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let outputs = list_outputs()?;
    let picks: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse::<usize>().ok())
        .collect();
    if picks.is_empty() {
        println!("Active outputs (run again with the numbers to play on, e.g. `-- 2 3 4`):");
        for (i, (_, name)) in outputs.iter().enumerate() {
            println!("  {}: {name}", i + 1);
        }
        return Ok(());
    }

    let threads: Vec<_> = picks
        .into_iter()
        .enumerate()
        .filter_map(|(slot, pick)| {
            outputs
                .get(pick.wrapping_sub(1))
                .cloned()
                .map(|o| (slot, o))
        })
        .map(|(slot, (id, name))| {
            let freq_hz = 330.0 + 110.0 * slot as f32; // distinct pitch per device
            println!("[{name}] tone {freq_hz} Hz");
            std::thread::spawn(move || {
                if let Err(e) = play(&id, &name, freq_hz) {
                    println!("[{name}] FAILED: {e}");
                }
            })
        })
        .collect();
    println!("Playing on {} output(s). Ctrl+C to stop.", threads.len());
    for t in threads {
        let _ = t.join();
    }
    Ok(())
}

/// (device id, friendly name) for every active render endpoint.
fn list_outputs() -> Result<Vec<(String, String)>> {
    // SAFETY: plain MMDevice enumeration; returned strings are copied before use.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        (0..devices.GetCount()?)
            .map(|i| {
                let device = devices.Item(i)?;
                let id = device.GetId()?.to_string().unwrap_or_default();
                let props = device.OpenPropertyStore(STGM_READ)?;
                let name = props.GetValue(&PKEY_Device_FriendlyName)?;
                // ponytail: id/name buffers never CoTaskMemFree'd, one-shot spike
                let name = PropVariantToStringAlloc(&name)?
                    .to_string()
                    .unwrap_or_default();
                Ok((id, name))
            })
            .collect()
    }
}

fn play(id: &str, name: &str, freq_hz: f32) -> Result<()> {
    // SAFETY: COM init + WASAPI setup on this thread; pointers come from WASAPI itself.
    let (client, render, clock, clock_hz, channels, rate_hz, buffer_frames) = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDevice(&HSTRING::from(id))?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let fmt = client.GetMixFormat()?;
        let (bits, channels, rate_hz) = (
            (*fmt).wBitsPerSample,
            (*fmt).nChannels,
            (*fmt).nSamplesPerSec,
        );
        assert_eq!(bits, 32, "expected float32 mix format");
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_100NS, 0, fmt, None)?;
        let render: IAudioRenderClient = client.GetService()?;
        let clock: IAudioClock = client.GetService()?;
        let clock_hz = clock.GetFrequency()? as f64;
        let buffer_frames = client.GetBufferSize()?;
        (
            client,
            render,
            clock,
            clock_hz,
            channels as usize,
            rate_hz as f32,
            buffer_frames,
        )
    };

    let fade_frames = FADE_IN_S * rate_hz;
    let step = TAU * freq_hz / rate_hz;
    let mut phase = 0.0f32;
    let mut written_frames = 0u64;
    let started = Instant::now();
    let mut running = false;

    let mut window_start = Instant::now();
    let (mut underruns, mut glitch_windows) = (0u32, 0u32);
    let mut baseline_ms: Option<f64> = None;
    let (mut lo_ms, mut hi_ms) = (f64::MAX, f64::MIN);
    let mut offset_ms = 0.0;

    loop {
        // SAFETY: GetBuffer gives `free * channels` f32 samples valid until ReleaseBuffer.
        unsafe {
            let padding = client.GetCurrentPadding()?;
            if running && padding == 0 {
                underruns += 1;
            }
            let free = buffer_frames - padding;
            if free > 0 {
                let data = render.GetBuffer(free)? as *mut f32;
                let out = std::slice::from_raw_parts_mut(data, free as usize * channels);
                for frame in out.chunks_exact_mut(channels) {
                    let amp = AMP_MAX * (written_frames as f32 / fade_frames).min(1.0);
                    frame.fill(amp * phase.sin());
                    phase = (phase + step) % TAU;
                    written_frames += 1;
                }
                render.ReleaseBuffer(free, 0)?;
            }
            if !running {
                client.Start()?;
                running = true;
            }
            let (mut pos, mut qpc_100ns) = (0u64, 0u64);
            clock.GetPosition(&mut pos, Some(&mut qpc_100ns))?;
            if pos > 0 {
                offset_ms = pos as f64 / clock_hz * 1e3 - qpc_100ns as f64 * 1e-4;
            }
        }

        if started.elapsed() >= SETTLE {
            let rel_ms = offset_ms - *baseline_ms.get_or_insert(offset_ms);
            lo_ms = lo_ms.min(rel_ms);
            hi_ms = hi_ms.max(rel_ms);
        }
        if window_start.elapsed() >= REPORT_EVERY && baseline_ms.is_some() {
            let jump_ms = hi_ms - lo_ms;
            let flag = if jump_ms > JUMP_WARN_MS {
                glitch_windows += 1;
                "  <-- GLITCH"
            } else {
                ""
            };
            println!(
                "[{name}] t={:>5}s underruns={underruns} jump={jump_ms:>5.1}ms drift={hi_ms:>+7.1}ms glitch_windows={glitch_windows}{flag}",
                started.elapsed().as_secs()
            );
            (lo_ms, hi_ms) = (f64::MAX, f64::MIN);
            window_start = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
