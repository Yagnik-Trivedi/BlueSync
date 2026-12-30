# BlueSync

Play your laptop's audio in sync on several devices at once.

- **Earphone mode:** up to 5 Bluetooth earphones/headphones/speakers, laptop speakers silent.
- **Theater mode:** laptop speakers + up to 10 phones/laptops over Wi-Fi or the laptop's hotspot.
- **Online room:** anyone, anywhere, listens in a browser, chats and asks for songs.

Works with any app that plays sound: Netflix, Prime, YouTube (in any browser), WhatsApp, Instagram, games, media players.

**Status:** Windows app complete in code; hardware testing in progress. See [TESTING.md](TESTING.md) for what has been tried and [PLAN.md](PLAN.md) for the plan.

## Use

```powershell
cargo run -p ui --release
```

- **Earphone mode:** press "Use it" below each Bluetooth device (or "Leave out") and press Start. Drag a bar for its volume. Line them up with *Test clicks* and the – and + buttons, or with *Align with the mic*.
- **Theater mode:** press Start, scan the QR code on each phone (same Wi-Fi or hotspot) and tap Start there. Keep the page open and the screen on. The laptop speakers can join only with VB-CABLE; without it the laptop stays silent.
- **Android app:** the phone page offers it ("Get the app"). It keeps playing with the screen off and shows messages as notifications. Android asks to allow installing apps from the browser.
- **Laptop's screen on the phones:** in Theater mode, press "Show my screen on the phones". It appears on the phone page, and in the Android app under "The laptop's screen", timed to match the sound. A bar with Stop stays on top. View only; main screen only; copy-protected video (Netflix, Prime) stays black. It is sent unencrypted, so use a Wi-Fi you trust.
- **Screen sharing and remote control:** open the "Share screen" tab on both Windows PCs (same Wi-Fi). The one to be seen presses "Share my screen" and tells the other its address and one-time code. Its owner is then asked: don't allow, only see, or see and control. A red-edged bar with a Stop button stays on top while someone is connected. The connection is encrypted. Below the picture: next monitor, sound, and sending or getting what is copied (text or files; files arrive in Downloads\BlueSync). It cannot operate admin windows or the lock screen.
- **From anywhere, PC from phone:** install [Tailscale](https://tailscale.com/download) (free for personal use) on the PC and the phone and sign in to the same account. In BlueSync open "Share screen" and tick "Let my paired phones use this PC"; scan the QR code (Android or iPhone). The first time, check the number and press "Pair this phone" on the PC; later it connects without asking. One finger clicks and drags, hold for a right click, two fingers scroll or zoom; buttons for the next monitor, the PC's sound, the clipboard and files. A bar with Stop stays on top of the PC's screen; Stop switches the access off. The PC must be on, awake, unlocked and running BlueSync.
- **From anywhere, Android phone from PC:** same Tailscale setup. In the Android app enter the PC's address and press "Let the PC control this phone". Android asks every time before sharing; tapping and typing also needs "BlueSync: control from my PC" in its accessibility settings. Not possible with iPhones. Password fields cannot be typed into, and banking apps may show black.
- **Online room** (never tried yet): open the "Online room" tab and press "Open a room". Guests on any network scan the QR code or open the link; they need only a browser. With only the 6-digit code: open `ntfy.sh/bluesync-<code>` in a browser and tap the link, or type the code in BlueSync on another PC. They hear what this PC plays, chat, and ask for songs; Play in the app opens the link or a YouTube search. Your screen is shown only if you switch it on (copy-protected video stays black). You can remove a guest or let nobody new in.
  - **Needs once:** `cloudflared` on the PC that opens the room; the window has an install button (`winget install -e --id Cloudflare.cloudflared`). No account.
  - **How it works:** the room is a small server on your own PC. cloudflared gives it a new public https address for every room, and the code is looked up on ntfy.sh, a public service.
  - **Limits:** guests are about 3 s behind you, in sync with each other. At most 30, but your upload speed decides: about 0.4 Mbit/s for each guest's sound, many times that with the screen. A guest's sound uses about 170 MB an hour. Cloudflare offers these addresses for testing, without a guarantee; if one ends, the room gets a new address and guests must join again. Everything the PC plays is sent, calls too.
  - **Privacy:** whoever has the code can join. The traffic is https but passes through Cloudflare, and anyone who guesses a code can read or replace its address on ntfy.sh, so prefer the QR code or link.
- **Online room from an Android phone** (Android 10 or newer; never tried yet): in the app open "Host an online room" and press "Open a room". Guests join as above, with the QR code, the link or the 6 digits, and hear what the phone plays; no PC and nothing to install. Play on a request opens the link or a YouTube search on the phone.
  - **How it works:** the phone itself is the server. It gets its public https address from [localhost.run](https://localhost.run), a free service without an account, over an encrypted SSH connection.
  - **Limits:** guests are about 6 s behind the phone, in sync with each other; at most 10. Each guest needs about 0.3 Mbit/s of upload, about 120 MB an hour, so prefer Wi-Fi. All free users of localhost.run share its speed: when it is busy the sound may stop at times, and the app says so. The address can change; guests then need the new link. Sound only, not the phone's screen. Keep the phone unlocked: newer Androids (15 and later) end the capture, and so the room, when it locks. Apps that forbid capture, like Spotify, stay silent.
  - **Privacy:** as above, with localhost.run in place of Cloudflare.
- **Start with Windows:** tick it under Settings. BlueSync then starts in the tray, silent; with access from anywhere switched on, the PC can be reached once you have signed in to Windows.
- **Android phone as the source** (Android 10 or newer): in the app open "Play this phone's sound", press "Start from this phone" and enter its room code on the other phones' apps or PC receivers (not the browser page). Turn that phone's volume down. Apps that forbid capture, like Spotify, stay silent.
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
  crates/engine   capture, Bluetooth/speaker outputs, network sender, online room, web pages
  crates/net      packet format, clock sync, resampler, playout (shared with receivers)
  crates/receiver desktop receiver
  crates/ui       the BlueSync app (bluesync.exe), design in ui/app.slint
  android/        Android app: receiver, phone as source, room host (Java)
  scripts/        setup, packaging, installer, icon
  spikes/         Phase 0 feasibility test programs
```

## Credits

This software is based in part on the work of the Independent JPEG Group (via jpeg-encoder).

The Android app uses [JSch](https://github.com/mwiede/jsch) (© JCraft, Inc., BSD 3-clause; contains JZlib, BSD, and jBCrypt, ISC) and [ZXing](https://github.com/zxing/zxing) (Apache-2.0).

UI built with [Slint](https://slint.dev) (Royalty-free license, attribution shown in the app window).

## Security

BlueSync can share your screen and let another device control your PC, only after you allow it. Found a problem? See [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). Slint and the libraries above keep their own licenses.
