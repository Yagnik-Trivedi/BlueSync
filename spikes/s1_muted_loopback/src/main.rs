//! Phase 0 spike S1: does WASAPI loopback still capture the mix while the
//! default render endpoint is muted? Prints mute state + peak level once a second.

use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};

const BUFFER_100NS: i64 = 10_000_000; // 1 s WASAPI buffer, in 100 ns units

fn main() -> windows::core::Result<()> {
    // SAFETY: COM init + plain WASAPI calls on this thread; every pointer comes from WASAPI itself.
    let (volume, client, capture, channels, rate_hz) = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let fmt = client.GetMixFormat()?; // ponytail: never CoTaskMemFree'd, one-shot spike
        let (bits, channels, rate_hz) = (
            (*fmt).wBitsPerSample,
            (*fmt).nChannels,
            (*fmt).nSamplesPerSec,
        );
        // Shared-mode mix format is 32-bit float on every Windows 10/11 driver we care about.
        assert_eq!(bits, 32, "expected float32 mix format");
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            BUFFER_100NS,
            0,
            fmt,
            None,
        )?;
        let capture: IAudioCaptureClient = client.GetService()?;
        (volume, client, capture, channels as usize, rate_hz)
    };
    println!("loopback on default render endpoint: {channels} ch @ {rate_hz} Hz. Ctrl+C to stop.");

    // SAFETY: client was initialised above.
    unsafe { client.Start()? };

    let mut peak = 0.0f32;
    let mut frames_total = 0u64;
    let mut last = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(10));
        // SAFETY: GetBuffer gives `frames * channels` f32 samples valid until ReleaseBuffer.
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                    let samples =
                        std::slice::from_raw_parts(data as *const f32, frames as usize * channels);
                    peak = samples.iter().fold(peak, |p, s| p.max(s.abs()));
                }
                frames_total += frames as u64;
                capture.ReleaseBuffer(frames)?;
            }
        }
        if last.elapsed() >= Duration::from_secs(1) {
            // SAFETY: plain getters on a live endpoint-volume interface.
            let (muted, vol) = unsafe {
                (
                    volume.GetMute()?.as_bool(),
                    volume.GetMasterVolumeLevelScalar()?,
                )
            };
            let peak_dbfs = 20.0 * peak.max(1e-9).log10();
            println!(
                "muted={muted:<5} vol={:>3.0}%  peak={peak:.4} ({peak_dbfs:>6.1} dBFS)  frames={frames_total}",
                vol * 100.0
            );
            peak = 0.0;
            frames_total = 0;
            last = Instant::now();
        }
    }
}
