# BlueSync

Play your laptop's audio in sync on several devices at once.

- **Earphone mode:** up to 5 Bluetooth earphones/headphones/speakers, laptop speakers silent.
- **Theater mode:** laptop speakers + up to 10 phones/laptops over Wi-Fi or the laptop's hotspot.

Works with any app that plays sound: Netflix, Prime, YouTube (in any browser), WhatsApp, Instagram, games, media players.

**Status:** Windows app complete in code; hardware testing in progress. See [TESTING.md](TESTING.md) for what has been tried and [PLAN.md](PLAN.md) for the plan.

## Use

```powershell
cargo run -p ui --release
```

- **Earphone mode:** tick your Bluetooth devices and press Start. Line them up with *Test clicks* and the delay sliders, or with *Auto-align with mic*.
- **Theater mode:** press Start, scan the QR code on each phone (same Wi-Fi or hotspot) and tap Start there. Keep the page open and the screen on. The laptop speakers can join only with VB-CABLE; without it the laptop stays silent.
- **Android app:** the phone page offers it ("Get the app"). It keeps playing with the screen off and shows messages as notifications. Android asks to allow installing apps from the browser.
- **Laptop's screen on the phones:** in Theater mode, press "Show my screen on the phones". It appears on the phone page, and in the Android app under "See the laptop's screen", timed to match the sound. A bar with Stop stays on top. View only; main screen only; copy-protected video (Netflix, Prime) stays black. It is sent unencrypted, so use a Wi-Fi you trust.
- **Screen sharing and remote control:** press "Share screen" on both Windows PCs (same Wi-Fi). The one to be seen presses "Share my screen" and tells the other its address and one-time code. Its owner is then asked: don't allow, only see, or see and control. A red-edged bar with a Stop button stays on top while someone is connected. The connection is encrypted. Below the picture: next monitor, sound, and sending or getting what is copied (text or files; files arrive in Downloads\BlueSync). It cannot operate admin windows or the lock screen.
- **From anywhere, PC from phone:** install [Tailscale](https://tailscale.com/download) (free for personal use) on the PC and the phone and sign in to the same account. In BlueSync press "Share screen" and tick "Let my paired phones use this PC"; scan the QR code (Android or iPhone). The first time, check the number and press "Pair this phone" on the PC; later it connects without asking. One finger clicks and drags, hold for a right click, two fingers scroll or zoom; buttons for the next monitor, the PC's sound, the clipboard and files. A bar with Stop stays on top of the PC's screen; Stop switches the access off. The PC must be on, awake, unlocked and running BlueSync.
- **From anywhere, Android phone from PC:** same Tailscale setup. In the Android app enter the PC's address and press "Let the PC control this phone". Android asks every time before sharing; tapping and typing also needs "BlueSync: control from my PC" in its accessibility settings. Not possible with iPhones. Password fields cannot be typed into, and banking apps may show black.
- **Start with Windows:** tick it in the app. BlueSync then starts in the tray, silent; with access from anywhere switched on, the PC can be reached once you have signed in to Windows.
- **Android phone as the source** (Android 10 or newer): in the app press "Start from this phone" and enter its room code on the other phones' apps or PC receivers (not the browser page). Turn that phone's volume down. Apps that forbid capture, like Spotify, stay silent.
- **Linux** (from source, never tried yet): `scripts/bluesync-linux.sh build`, then `listen`, or `send` to play that computer's sound on every device and its own speakers. No window, screen sharing or browser page there.
- **Room code:** only devices with the 6-digit code can join. The QR code includes it; otherwise type it in. It changes each time the app is started.
- **Any shared Wi-Fi works:** home router, laptop hotspot or phone hotspot, as long as the laptop and phones are on the same one. Guest, hotel and office Wi-Fi often block devices from reaching each other.
- **Messages:** in Theater mode, type a message in the app or on a phone and it pops up on every connected device. Earphones can't show messages.
- Another PC can use the same page or `cargo run -p receiver --release`.

Known limits: videos run ahead of the sound (about 0.1-0.3 s in Earphone mode, 0.25 s or more in Theater mode, depending on the slowest phone); in the browser, phones play and show messages only while the page is in front (the Android app has no such limit). The room code keeps strangers on the same Wi-Fi out, but the sound and messages are not encrypted.

To make a zip for other PCs (`dist\BlueSync-win64.zip`, with `Install.cmd` and the Android app):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package.ps1
```

## Requirements (Windows, v1)

- Windows 10 2004+ or Windows 11
- Bluetooth (built-in or a USB dongle such as TP-Link UB500)
- To include the laptop speakers in Theater mode: [VB-CABLE](https://vb-audio.com/Cable/) (free donationware, install once)

## Developer setup

Double-click `setup.cmd` (approve the admin prompt for the Visual Studio Build Tools install). Or in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

Output is saved to `setup.log`.

It installs/checks Git, Rust (MSVC toolchain) and Visual Studio Build Tools 2022 or newer (C++ + Windows SDK), then builds a test program to confirm everything works.

## Project layout

```
BlueSync/
  PLAN.md         plan, phases, problems/fixes, decision log
  CLAUDE.md       rules for AI coding assistants working on this repo
  TESTING.md      hardware tests and their results
  crates/engine   capture, Bluetooth/speaker outputs, network sender, phone page, CLI
  crates/net      packet format, clock sync, resampler, playout (shared with receivers)
  crates/receiver desktop receiver
  crates/ui       the BlueSync app (bluesync.exe), design in ui/app.slint
  android/        Android receiver app (Java, no libraries)
  scripts/        setup, packaging, installer, icon
  spikes/         Phase 0 feasibility test programs
```

## Credits

This software is based in part on the work of the Independent JPEG Group (via jpeg-encoder).

UI built with [Slint](https://slint.dev) (Royalty-free license, attribution shown in the app window).
