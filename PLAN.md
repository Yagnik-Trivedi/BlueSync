# BlueSync — Plan

Last updated: 2026-12-31. The new design (Home, guides, motion) is described in [DESIGN_PLAN.md](DESIGN_PLAN.md).
Status: **Windows app code-complete (Phases 1–5), gates open.** On hardware so far: phones in the browser (T1) and restore on Stop (T2) passed on 2026-12-15; everything else, including all fixes of 2026-12-22, is untested. See TESTING.md. Also built on 2026-12-22, untested: new design, tray icon, installer, Android app. Also built, untested: Android as the source, start with Windows, all monitors, sound/clipboard/files in remote control; Linux listener and sender as source, never compiled on Linux. Not built: own driver (v2, needs the driver kit and paid signing), Linux window. Built, untested: screen share PC to PC with remote control, and the laptop's screen on phones. Also built, untested: control from anywhere over Tailscale, PC from phone and Android phone from PC. Built 2026-12-28, untested: online room over the internet; code simplified after an over-engineering audit. Built 2026-12-29, untested: new design in all apps, online rooms hosted by an Android phone. Open source under MIT since 2026-12-30; [0.1.0](https://github.com/Yagnik-Trivedi/BlueSync/releases/tag/v0.1.0) is out as an early test version. Version 0.2.0 was prepared on 2026-12-31. New in it, untested on devices: the design "One line" with Home and guides, Calm mode, "Falling into step" and a pulse while playing, the last tab is remembered, a shared folder for paired devices.

---

## 1. Goal

One laptop plays any audio (Netflix, Prime, YouTube in a browser, WhatsApp voice notes, Instagram/Facebook, games, media players: anything that makes sound), and BlueSync plays it **in sync** on:

- **Earphone mode:** up to **5 Bluetooth devices** at once (any mix of earphones, headphones, speakers). Laptop speakers stay silent.
- **Theater mode:** the **laptop speakers + 5–10 phones/laptops** over Wi-Fi or the laptop's hotspot, all in sync, like a theater.

Must be: light on CPU/RAM/battery, safe for the devices and for ears, free to build and run (only optional cost: a ~₹500–600 Bluetooth dongle).

Platform order: **Windows first** → Linux → Android.

## 2. Modes

| | Earphone mode | Theater mode |
|---|---|---|
| Outputs | 1–5 Bluetooth devices | Laptop speakers + network receivers (cap 10) |
| Laptop speakers | Silent | Playing, delayed to match receivers |
| Needs VB-Cable? | No (works with muted speakers), but better with it | **Yes** (v1) |
| Receivers | — | Android app, Windows/Linux app, browser page (iPhone/any) |

Toggle in the UI switches mode. Same engine for both; the mode only picks which outputs are on.

## 3. Architecture

```
 Any app (browser, WhatsApp, game...)
        │ plays to Windows default output
        ▼
 ┌──────────────────────────────┐
 │ Capture source (one of):      │
 │  S1 muted laptop speakers     │  ← no install, Earphone mode only
 │  S2 VB-Cable (virtual device) │  ← both modes
 │  S3 own driver (v2)           │
 └──────────────┬───────────────┘
                │ WASAPI loopback, 48 kHz float stereo
                ▼
        Ring buffer (timestamped with QPC master clock)
                │
   ┌────────────┼──────────────────────────────┐
   ▼            ▼                              ▼
 BT out 1 … BT out 5            Laptop speakers   Network sender (UDP PCM)
 (per-device delay +            (Theater mode)          │
  drift-correcting resampler)                          ▼
                                       Receivers: Android app / desktop app /
                                       browser page — each clock-synced to laptop
```

### 3.1 Capture: "any app" coverage
WASAPI system loopback records the final mix of the chosen endpoint, so **every app that plays to the default output is captured**: browsers (all OTT + YouTube), WhatsApp/Instagram/Facebook (app or web), games, VLC, etc. No per-app support needed.

Exceptions (shown as a hint in the UI):
- Apps that use **WASAPI exclusive mode** (some games, pro-audio apps) bypass the mixer and can't be captured.
- Apps set to a **specific output device** in their own settings (e.g. Discord/Zoom output set to a headset) must be set to "Default".

### 3.2 Capture sources
- **S1 — Muted speakers (no install).** Laptop speakers stay default output but muted; loopback still records the mix on most drivers. Earphone mode only (we can't then play delayed audio to the same muted speakers). Some Intel SST drivers mute before loopback → Phase 0 test decides.
- **S2 — VB-Cable (free donationware, user installs it once from vb-audio.com).** Windows output goes to "CABLE Input"; BlueSync records it and plays to the real outputs. Enables Theater mode. Licence (readme.txt in the package): free for users; the unmodified package may be shared as-is (credit www.vb-cable.com, mention it's donationware), but it may **not be built into our installer** without the author's agreement. So the app detects it and offers the official download.
- **S3 — Own virtual driver (v2).** Removes VB-Cable and fixes lip-sync by reporting real latency to Windows. Needs paid signing or Test Mode → deferred.

BlueSync switches the Windows default output to the source device when a session starts and **restores the previous default on stop or crash**.

## 4. Sync design

- **Master clock:** Windows QPC (QueryPerformanceCounter) on the laptop. Every captured chunk is stamped with capture time.
- **Per-output delay:** each output i has a device latency `L_i` (from calibration). Global playout delay `D = max(L_i) + margin (≈40 ms)`. Output i plays a sample at `capture_time + D − L_i`, so all devices emit it at the same moment.
- **Drift correction (problem #3):** each device's clock runs slightly fast/slow. Per output, compare its consumed position (IAudioClock) against the master clock; a small controller nudges the resampler ratio (max ±0.1%) to keep the error near zero. Inaudible, keeps sync over a 2-hour film.
- **Calibration (problem #2):** click track on all outputs + a delay slider per device; for speakers, optional auto-measure with the laptop mic. Values saved per device (by Bluetooth address), so each device is calibrated once.
- **Network receivers:** NTP-style clock sync (ping/pong timestamps, take the lowest-RTT samples) so each receiver knows laptop time; receiver plays at `capture_time + D_net − own_output_latency`. Receiver has its own delay slider.

### 4.1 Lip-sync (honest limit for v1)
With S1/S2, browsers think the audio device has almost no delay, so **video runs ahead of sound by ≈ slowest device latency + buffer (≈0.2–0.3 s)**. VLC can compensate for local files (audio sync setting). Real fix = S3 own driver (v2).

## 5. Theater-mode network protocol

- **Transport:** UDP on the LAN / hotspot (laptop hotspot is usually 192.168.137.1). Uncompressed 48 kHz 16-bit stereo PCM ≈ 1.5 Mbps per receiver → 10 receivers ≈ 15 Mbps; fine on 5 GHz. No codec library, lowest CPU and latency.
- **As built:** ports 49400 (audio + ping, UDP), 49401 (beacon), 49402 (page + WebSocket). Packets of at most 240 frames `[pos | capture_time | rate | frames | samples]`. Lost packet → silence (no retransmit).
- **No control channel:** the receiver's ping carries its name and the smallest delay it can play at; the pong carries laptop time and the delay everyone uses (250 ms, raised to the slowest receiver, at most 1.5 s, never lowered during a session). Volume and fine delay are set on the receiver itself.
- **Room code:** every ping carries it; without the right one the laptop answers only "denied". New at each app start.
- **Messages:** a note packet from any receiver goes to the laptop, which adds the sender's name and passes it to all (WebSocket, or 3 UDP copies).
- **Discovery:** UDP broadcast "BlueSync here" + a **QR code** in the laptop UI containing the IP/port.
- **Browser receiver (iPhone and anything else):** laptop serves a tiny web page over HTTP + WebSocket. Audio scheduled with Web Audio `AudioBufferSourceNode` (works over plain HTTP; AudioWorklet would need HTTPS). Sync is looser than native apps; page must stay open with screen on.

## 6. Tech stack and dependency policy

| Part | Choice | Notes |
|---|---|---|
| Engine, PC receiver | **Rust** (stable, MSVC toolchain) | One codebase for Windows/Linux; no GC; tiny footprint |
| Windows APIs | `windows` crate (Microsoft's official Rust bindings) | WASAPI, MMDevice, Bluetooth, QPC |
| UI | **Slint** | Native, low RAM. Windows app only. Free under the Royalty-free license **if we show attribution** (the `AboutSlint` widget in an About screen) |
| Driver (v2 only) | C++ + Windows Driver Kit | |
| Android app | **Java**, plain Android views, `AudioTrack` | Tiny (about 265 KB); see the decision log, 2026-12-22 |

**Dependencies:** any crate or library is fine when it's the best tool for the job. Note each one in the decision log below (what and why) and check its licence fits.

## 7. Hardware notes

- **Windows uses only one Bluetooth radio at a time.** A dongle *replaces* the built-in radio; it does not add one. All 5 devices share one radio (~345 kbps each for SBC).
- Why a dongle can still help: built-in Bluetooth usually shares its antenna with Wi-Fi; a USB dongle has its own.
- Candidate: **TP-Link UB500** (≈₹490–600). Buy **only if** the Phase 0 test fails on the built-in radio. Plug it into a USB 2.0 port or use a short extension (USB 3.0 ports emit 2.4 GHz noise).
- Linux can use two radios at once → on Linux, 5 devices can be split across two dongles.

## 8. Problems and fixes (all in v1)

| # | Problem | Fix |
|---|---|---|
| 1 | One shared radio, 5 devices may stutter (s2: 3 devices cracked with Wi-Fi on 2.4 GHz) | Handled for every cause, since software can't detect BT stutter (s2): **(a) Wi-Fi/hotspot on 2.4 GHz** shares the band and often the antenna → engine warns at start when Wi-Fi is on 2.4 GHz (Phase 1) and when the hotspot is on 2.4 GHz (Phase 4, set hotspot band to 5 GHz where the adapter allows); advise 5 GHz or a USB dongle (own antenna). **(b) BT airtime limit** (cracks even with Wi-Fi off) → warn above 3 devices; per-device "stutter?" report button in UI suggests dropping a device or the dongle. **(c) Range/body blocking** → onboarding tip: keep devices within a few metres. **(d) Weak/old earbuds** → per-device test tone in calibration lets the user spot the bad one |
| 16 | BT device clock is invisible to Windows (IAudioClock tracks QPC exactly, s2) | Drift control steers each output's buffer level (PC side, measurable). Acoustic drift inside earbuds can't be seen → manual nudge per device (Phase 1 CLI `N+ms`, Phase 5 slider) + optional mic re-check (Phase 3). Phase 1 gate measures how much is left |
| 17 | Device disconnects mid-playback (s2: battery died, `AUDCLNT_E_DEVICE_INVALIDATED`) | Others keep playing (confirmed s2); Phase 2 re-opens it on reconnect, in sync |
| 18 | Loopback delivers no packets while nothing plays → timeline gaps | Engine plays silence to the capture device so loopback never pauses |
| 2 | Each device has different delay | Calibration screen, per-device saved delay, mic auto-measure for speakers |
| 3 | Clock drift over long films | Per-output drift controller + resampler |
| 4 | Lip-sync | v1: documented lag, VLC tip; v2: own driver reports latency |
| 5 | Windows makes a newly connected headset the default output | Watch device events; restore our source as default |
| 6 | Mic use flips BT headset to low-quality hands-free mode | Detect, warn, guide user to disable "Hands-free Telephony" for that device |
| 7 | Xiaomi/Oppo/Vivo kill background apps | Receiver runs as foreground service; onboarding guides battery-optimisation whitelist |
| 8 | iPhone can't install our app for free | Browser receiver page |
| 9 | DRM audio capture uncertainty | Phase 0 test with Netflix/Prime/YouTube on S1 and S2 |
| 10 | Hearing safety | Volume cap, fade-in on start, per-device volume |
| 11 | Setting the default device has no documented Windows API | Use the widely used `IPolicyConfig` interface; fallback: guide user to pick output manually |
| 12 | Exclusive-mode apps / apps pinned to a device aren't captured | UI hint (see 3.1) |
| 13 | VB-Cable can't be built into our installer without the author's agreement | Detect + offer official download; ask VB-Audio for a bundling agreement if we ever want one-click install |
| 14 | Crash leaves Windows output on VB-Cable (no sound) | Restore default on exit, on panic, and on next launch |
| 15 | Sample-rate mismatch (BT at 44.1 kHz vs 48 kHz) | Same resampler handles it |
| 19 | Phone's audio output is slower than the network delay (T1: 304 ms) → every packet late | Phone asks for more delay, laptop delays everyone to match; costs lip-sync on video |
| 20 | Each delay raise is a gap on all devices | Raise only when it helps: late without a break for 0.7 s, or 4 stalls in 30 s; one step with headroom |
| 21 | Echo: receiver page opened on the laptop itself | Laptop serves a notice instead of the player to its own addresses |
| 22 | Echo: volume keys unmute the laptop | Mute is re-applied every second |
| 23 | Start fails halfway (port in use, device gone) and leaves the laptop muted | Settings are put back on any failed start |
| 24 | A second copy "restores" the first one's settings | Single-instance lock |
| 25 | Capture device resets (sleep, driver restart) | Capture reopens by itself; a changed sample rate asks for Stop/Start |
| 26 | A stalled phone fills laptop memory or blocks others | Bounded queue per phone, 3 s write timeout |
| 27 | Wrong address in the QR code (VPN, several networks) | Hotspot first, then default route; other addresses are listed until a phone connects |
| 28 | Laptop sleeps, or a busy CPU starves the audio | Keep-awake while running; "Pro Audio" thread priority |
| 29 | Phone call or app switch pauses the page | Resumes when the page is back; "tap to continue" if the phone insists |
| 30 | Mic alignment fooled by room noise | At least 3 clicks must agree within 15 ms, phones are silent meanwhile |
| 31 | Default output is itself a Bluetooth device | App suggests a non-Bluetooth capture source |
| 32 | Shared Wi-Fi: address changes, several networks | Addresses are re-read every 5 s and the QR code follows; "Show another address" button; desktop receiver looks for the sender again |
| 33 | Shared Wi-Fi: strangers can open the page | Messages are plain text, at most 200 characters and about 3 a second; incoming data is size-limited. A 6-digit room code (in the QR code) is needed to join; a wrong one blocks that address for 1 s. **Not solved:** traffic is not encrypted, so someone who can record the Wi-Fi traffic could read it |
| 34 | Guest/office Wi-Fi blocks devices from reaching each other | Can't be fixed in software; the app says so while no phone is connected |

## 9. Phases (each ends with a verify gate)

### Phase 0 — Feasibility tests (small Rust programs in `spikes/`)
1. `s1_muted_loopback`: mute speakers, capture loopback → **verify:** non-silent audio captured while speakers are silent.
   **✅ Passed 2026-12-09.** Muted and 0% volume both capture at full level (≈−0.1 dBFS, same as unmuted): loopback is taken before endpoint volume/mute. So the capture level ignores the laptop volume slider; BlueSync owns output volume (safety cap). Mix rate varied between runs (44.1k, then 48k): always read the mix format, never assume.
2. `s2_multi_bt`: play a tone to 2, 3, 4, 5 BT devices at once while YouTube streams on Wi-Fi → **verify:** highest N with zero dropouts over 30 min. Decides the dongle.
   2026-12-09: N=3 (Airdopes 71, Leaf Bass Pro, Airdopes 131 Gen 2) ran 52 min with YouTube streaming; Leaf then dropped (battery, `AUDCLNT_E_DEVICE_INVALIDATED`) and the other two kept going to 70 min. By ear: Airdopes 71 + Leaf clean; **Airdopes 131 Gen 2 had a faint crack every 1–2 s** the whole run. Counters (underruns, clock jumps) stayed 0, so stutter is only detectable by ear. Airdopes 131 alone: clean. **So built-in radio: N=2 clean, N=3 cracks.** Laptop Wi-Fi was on 2.4 GHz (ch 1, 802.11n), same band as BT. One N=3 rerun had no cracks, but the Wi-Fi setup during it is unclear (laptop↔phone link on 2.4 GHz), so it doesn't settle anything yet. **Closed 2026-12-14 (user decision):** instead of pinning the exact cause, every cause has a fix in §8 problem #1. Optional later: N=3 with Wi-Fi known on 2.4 GHz vs off, and N=4–5 when more devices are on hand.
   **Finding:** on both BT endpoints IAudioClock − QPC is exactly 0.0 ms (Realtek wobbles 0.3–1 ms), so Windows derives the BT clock from the PC clock. IAudioClock can't see BT stutter or BT drift; §4's drift controller can't measure BT devices this way. s3 must measure acoustically (mic/phone).
3. `s3_drift`: folded into the Phase 1 gate (2-hour click test on the real engine measures the same thing, problem #16).
4. `s4_drm_capture`: no new code: run s1 while Netflix/Prime/YouTube play in Chrome and Edge → **verify:** peak stays above −60 dBFS for all. Can be done any time.

### Phase 1 — Engine (Earphone mode, CLI)
Capture → ring buffer → up to 5 outputs with delay + drift correction.
CLI (removed 2026-12-28, the app does all of it): `cargo run -p engine --release -- 2 4+35 5+10` (output numbers, optional `+ms` extra delay each). Capture = default device loopback (S1: laptop speakers as default, muted). Each output keeps capture→speaker buffering at `60 ms + extra`, steered by a resampler (±0.1%); larger errors are fixed by skipping. Warns on 2.4 GHz Wi-Fi and above 3 outputs; caps each output's Windows volume at 50% and fades in.
**Verify:** click track sounds like one clap at minute 0 and minute 120; CPU < 2% on this laptop.

### Phase 2 — Device handling
Default-device switch/restore, BT connect/disconnect, hot-plug mid-film, hands-free detection, crash restore.
**Verify:** unplug/re-pair a device mid-playback, it rejoins in sync; kill the process, sound returns to speakers on next launch.

### Phase 3 — Calibration
Click-track + sliders; mic auto-measure for speakers; per-device storage.
**Verify:** a new pair of earphones syncs in under 1 minute.

### Phase 4 — Theater mode
Laptop speakers output, UDP sender, clock sync, desktop receiver, browser receiver, Android receiver app.
**Verify:** laptop + 5 phones in one room, no audible echo for 30 min; a Xiaomi/Oppo/Vivo phone survives screen-off.

### Phase 5 — UI and packaging
Slint UI: mode toggle, device list (cap 5 / 10), per-device volume + delay, QR code, About (Slint attribution), tray icon, installer.
**Verify:** a family member sets up Earphone mode and Theater mode without help.

### Phase 6 — Linux host (PipeWire), then Android host (Theater source only; Android blocks multi-BT for apps)

### v2
Own virtual driver (S3): no VB-Cable, real latency reported → lip-sync fixed. Needs signing decision.

### Screen share and remote control, PC to PC (built 2026-12-22, untested)
`crates/engine/src/remote.rs` (connection, consent, picture), `screen.rs` (capture, input), `crates/ui/src/share.rs` (windows). TCP 49403, open only while waiting for one helper. One-time code → SPAKE2 → Noise NNpsk0 encryption; 3 wrong codes end it. The person at the shared PC must press an allow button (60 s, then no), and a bar with Stop stays on top. Changed 128 px tiles go out as JPEG, the next picture only after the last was shown. Limits: main screen only, no sound, no clipboard or files, Windows blocks input to admin windows and the lock screen. **Verify:** T27–T29.

### Laptop's screen on phones (built 2026-12-22, untested)
`crates/engine/src/cast.rs` (capture), `sender.rs` `serve_screen` (WebSocket `/screen`, same room code), `receiver.html` (canvas), Android `ScreenActivity` (WebView on `/?screen=<delay>`). Whole JPEG pictures, at most 1280 px wide and 20 a second, fewer with more phones; captured only while on and watched. Shown at capture time + audio delay, so lip-sync holds on the phone. **Limits:** view only; plain HTTP, so readable by others on an open Wi-Fi (browsers offer no encryption without a certificate). **Verify:** T30–T32.

### Control from anywhere (built 2026-12-22, untested)
`crates/engine/src/access.rs` + `remote.html` (PC from a phone's browser), Android `PhoneShare` + `Touch` (phone from PC), windows in `crates/ui/src/share.rs`. TCP 49404, bound only to the Tailscale adapter's address and only while switched on (off by default). Pairing once at the PC with a compared number → 256-bit token bound to the device's Tailscale address, removable in the app. No picture or input without the bar with Stop; Stop switches the access off. Phones: Android's own capture question each time, accessibility service switched on by the user. Limits: PC on, awake and unlocked; JPEG pictures, so mobile data use is high; no sound over it; Theater phones on far networks not tried. **Verify:** T33–T37.

### The rest of the wish list (built 2026-12-22, untested)
Monitors, partial pictures (only changed 192 px squares are sent, up to 25 a second), `sound.rs` (mono 24 kHz), `clip.rs` (clipboard, files to Downloads\BlueSync, never opened), start with Windows (`--background`), Android `PhoneSource`, `receiver --send` + `scripts/bluesync-linux.sh`, signing in `package.ps1` when `BLUESYNC_CERT` is set. **Verify:** T38–T43.

### Online room (built 2026-12-28, untested)
`crates/engine/src/room.rs` (server, tunnel, sound), `room.html` (guest page), `shared.js` (picture code of all three pages), `crates/ui/src/room.rs` (window). The server listens on 127.0.0.1 with a random port; `cloudflared tunnel --url` makes it public under a new `*.trycloudflare.com` address and ends with BlueSync (job object). QR code = address + `#code`; the address is also posted to `ntfy.sh/bluesync-<code>` for people who only have the code, and only `*.trycloudflare.com` is accepted from there. Sound: own loopback capture → IMA ADPCM in 0.1 s pieces, played 3 s after capture by the PC's clock, so all guests are in sync. Screen through `cast.rs`. Wrong codes are slowed per address. Requests can open only http(s) links or a YouTube search, and only when the host presses Play. **Known risk:** ntfy topics are public, so someone who guesses a code could post another tunnel address there. **Verify:** T44–T50.

### v3 — Smoother screen share to phones (future)
Laptop screen + audio to phones in sync over the laptop hotspot. Plan: Windows Graphics Capture → hardware H.264 (Media Foundation) → our protocol → Android MediaCodec. **Known limit:** DRM video (Netflix/Prime) is blacked out by Windows in screen capture, so this works for YouTube, local files, games, presentations, not OTT.

## 10. Open decisions (add your notes here)

- [ ] Receiver cap in Theater mode: 10? (not enforced now; more than 10 depends on the Wi-Fi)
- [ ] App icon / branding
- [x] Open source, MIT (2026-12-30), Slint Royalty-free with attribution. Was: open source (GPL/MIT) or closed? Affects Slint license choice (GPLv3 or Royalty-free with attribution) — both free.
- [ ] _your notes…_

## 11. Decision log

| Date | Decision | Why |
|---|---|---|
| 2026-12-09 | Name: BlueSync; Windows first | User choice |
| 2026-12-09 | Rust + Slint; C++ only for v2 driver | Lightest, one codebase across OSes |
| 2026-12-09 | VB-Cable as v1 source; muted-speaker loopback as no-install fallback; no Test Mode | Avoid Secure Boot/BitLocker risk |
| 2026-12-09 | Raw PCM over UDP for Theater mode | No codec dependency, lowest CPU/latency |
| 2026-12-09 | Max 5 BT outputs, ~10 network receivers | User scope; one-radio limit on Windows |
| 2026-12-09 | Dropped the "own code only" rule; any suitable dependency is OK | User decision |
| 2026-12-09 | Dependency: `windows` 0.101 (MIT/Apache-2.0) | Microsoft's official bindings for WASAPI/COM; first used in spike s1 |
| 2026-12-14 | Handle every s2 outcome instead of pinning the cause; s3 folded into Phase 1 gate | User decision; drift can only be measured acoustically anyway |
| 2026-12-14 | Dependency: `rtrb` 0.4 (MIT/Apache-2.0) | Lock-free SPSC ring buffer, realtime-safe; required by the audio-thread rules |
| 2026-12-14 | Own cubic (Catmull-Rom) resampler, no crate | ~30 lines, variable ratio for drift control, allocation-free; swap for `rubato` if quality falls short |
| 2026-12-15 | Everyone waits for the slowest phone automatically | User decision; accepts about 0.5 s lip-sync lag on video |
| 2026-12-15 | Dependency: `tungstenite` 0.30 (MIT/Apache-2.0) | WebSocket for the browser receiver; blocking, no async runtime |
| 2026-12-15 | Dependency: `windows-core` 0.101 (MIT/Apache-2.0) | Needed by the `interface` macro for `IPolicyConfig` |
| 2026-12-15 | Dependency: `cpal` 0.18 (Apache-2.0) | Desktop receiver output, also covers Linux later |
| 2026-12-15 | Dependency: `slint` 1.19 (Royalty-free licence, `AboutSlint` shown) | The UI, as planned |
| 2026-12-15 | Dependency: `qrcode` 0.15 (MIT/Apache-2.0) | QR code of the phone address |
| 2026-12-15 | Own `net` crate | Packet format, clock sync and playout shared by engine and receiver |
| 2026-12-22 | Finish the code without devices and handle expected problems up front | User decision; hardware tests follow later |
| 2026-12-22 | Zip instead of an installer; no tray icon | Nothing needs installing; minimising the window does the tray's job. Revisit after real use |
| 2026-12-22 | Android app deferred; phones use the browser page | Page already works on Android and iPhone; an app is needed only for playing with the screen off |
| 2026-12-22 | Any shared Wi-Fi, not only hotspots | User request |
| 2026-12-22 | Pop-up messages to all devices, from the laptop or any receiver | User request; Theater mode only, Bluetooth audio devices have no screen |
| 2026-12-22 | `windows` crate also in the desktop receiver | Message box for the pop-ups |
| 2026-12-22 | Room code, new at each app start (not at each Stop/Start) | User request; phones rejoin by themselves after Stop/Start |
| 2026-12-22 | Android app, tray icon and installer built after all (replaces the two rows above that deferred them) | User asked for the complete app |
| 2026-12-22 | Android app in plain Java instead of Rust + Slint + AAudio | About 28 KB, no libraries or NDK; `AudioTrack` timestamps give the timing we need |
| 2026-12-22 | Installer is a per-user script, not an .exe | No extra tool, no admin rights; revisit together with code signing |
| 2026-12-22 | Build dependencies: `slint-build` 1.19, `winresource` 0.1 (MIT) | Design in its own .slint file; icon in the exe |
| 2026-12-22 | Screen share and remote control between Windows PCs, only with consent on the shared PC | User request |
| 2026-12-22 | `spake2` 0.4 and `snow` 0.10 (both MIT/Apache-2.0) | A 6-digit code alone could be guessed offline from recorded traffic; SPAKE2 prevents that, Noise encrypts. Never write our own crypto |
| 2026-12-22 | `jpeg-encoder` 0.7 (MIT/Apache-2.0 and IJG: needs the credit line in README) and `zune-jpeg` 0.5 (MIT/Apache-2.0/Zlib) | Small, pure Rust. H.264 through Media Foundation if video over the share is too slow |
| 2026-12-22 | Laptop's screen on phones as JPEG over a second WebSocket, off by default, bar with Stop | User request; works in every browser and reuses capture, room code and page. H.264 only if this is not smooth enough |
| 2026-12-22 | Control from anywhere through Tailscale, not our own server | User left the choice to us. Free for personal use, end-to-end encrypted, no server to run, pay for or secure |
| 2026-12-22 | A paired phone connects without a new question; pairing itself, the bar and Stop stay | User request ("once connected") |
| 2026-12-22 | `getrandom` 0.4 (MIT/Apache-2.0) | Unguessable tokens; was already in the tree through Slint |
| 2026-12-22 | Send only the changed parts of the screen instead of H.264 | Much less data for desktop work, no codec, works in every browser on plain http. A full-screen film still costs a whole picture each time |
| 2026-12-22 | Linux as command line sender/listener with a silent PulseAudio/PipeWire output, no window | Reuses the receiver; cannot be built or tried on the development laptop |
| 2026-12-22 | Release build for size (`opt-level = "s"`, LTO), speed (3) for engine, net and the JPEG code | User request: small and fast. Unwinding kept: Drop restores the sound settings |
| 2026-12-28 | Online room is served by the creator's PC, public through a free Cloudflare quick tunnel; no relay server of ours | User decision (local server on the creator's device). No account, no cost, https; works behind mobile and home routers. Cloudflare gives no uptime guarantee: a named tunnel with an own domain if rooms must be reliable |
| 2026-12-28 | External program `cloudflared` (Apache-2.0), installed by the user through winget, not bundled | Keeps the download small and lets winget update it |
| 2026-12-28 | External service ntfy.sh to find a room by its 6-digit code, called with Windows' own `curl.exe` | A new address every time needs a lookup somewhere; free, no account, no https library in the app |
| 2026-12-28 | IMA ADPCM for the room's sound instead of Opus | About 60 lines, no library, every browser; 384 kbit/s per guest. Opus if uploads are too slow |
| 2026-12-28 | Engine command line program removed | The app replaced it; it is in the git history |
| 2026-12-29 | New design for PC app, web pages and Android app: one window with tabs, volume bars, green ground with light panels. Colours in `Theme` (app.slint), `shared.css`, `colors.xml`; drafts: https://claude.ai/artifact/TChhGrxjxYJi8Sdxz69tb3 (private) | User request. System fonts, no pictures: nothing added to the size |
| 2026-12-29 | Online room can also be hosted by an Android phone: `Room.java` speaks the messages of `room.rs` and serves the same `room.html` (copied into the APK at build time). Sound only | User request. 32 kHz (256 kbit/s), 6 s delay and 10 guests, because the free tunnel and mobile uploads are less steady than a PC's |
| 2026-12-29 | External service localhost.run for the phone's public address, its SSH host key fixed in `Tunnel.java` | cloudflared would add about 35 MB to the app. Free, no account; shared speed and changing addresses. If it is too slow in real use: a paid plan there, or cloudflared as a separate download |
| 2026-12-29 | Android dependencies: `com.github.mwiede:jsch` 2.28.0 (BSD) and `com.google.zxing:core` 3.5.3 (Apache-2.0), shrunk with R8 | SSH and QR codes; never write our own crypto. The app grows from 43 KB to about 265 KB |
| 2026-12-31 | The pulse while playing runs on a 50 ms timer, not on an endless Slint `animate` | An endless `animate` draws as often as the screen can: at 240 Hz it took 17 % of one core. The timer takes 3 to 5 % (release build, sample data) and nothing when minimised or hidden. All other movements are `animate`, which follows Windows' "Animation effects" switch; the timer checks that switch at each start |
| 2026-12-31 | One shared folder for paired devices, in their browser, over Tailscale (`folder.rs`, `files.html`, served by `access.rs`) | User request ("like a shared folder"). They can open, save and add, not change or delete. Not offered with the Theater room code: that connection is not encrypted. No new crate, no Windows network share |
| 2026-12-31 | Using the PC while it is off: not possible in software | Nothing runs on it. Waking it from sleep over Wi-Fi may work on this laptop (S3 sleep, Wi-Fi card allowed to wake it), but only from its own network; to be tried with a ready-made app before building anything |
| 2026-12-31 | New design "One line" in the Windows app, web pages and Android app; Home tab with guides | From Claude Design. Only its stylesheet, guide pictures and motion board could be read; the layout of the other boards is our own, made from these parts and DESIGN_PROMPT.md. The guide pictures (`pics.slint`) were converted from the design's SVG drawings. Dashed outlines are drawn dash by dash, as Slint has no dashed borders |
| 2026-12-31 | Layouts rebuilt after the design's ten boards; replaces "our own layout" in the line above | Different on purpose, because the board shows something the app cannot do: codes have 6 digits; the PC does not know a phone's volume or delay; joining a room as a guest opens the browser; Windows reconnects devices itself, so the button opens its Bluetooth settings; the Android app has no QR scanner of its own (it opens the camera app); phones keep retrying when the laptop stops |
