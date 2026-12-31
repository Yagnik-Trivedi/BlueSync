# BlueSync

![BlueSync. One computer's sound, many devices, one beat.](docs/banner.svg)

Play one computer's sound in sync on several Bluetooth devices, phones and PCs.

**Download the early test version 0.1.0:** [Windows and Android](https://github.com/Yagnik-Trivedi/BlueSync/releases/tag/v0.1.0)
(`BlueSync-win64.zip` for Windows 10 version 2004 or newer, `BlueSync.apk` for Android)

> **Early test version.** Playing on phones in a browser has worked on real devices. Most other features are built but not yet tried on real hardware, and some, like the online room, have never been used. [TESTING.md](TESTING.md) says what was tested.

![Five bars move out of time, then in one beat](docs/beat.svg)

## What you can do

- **Listen together on earphones.** Up to 5 Bluetooth earphones, headphones or speakers play the same sound. The laptop stays silent.
- **Turn phones into speakers (Theater).** Phones and PCs on the same Wi-Fi scan a QR code and play along. Nothing to install. Designed for up to 10.
- **Listen with friends anywhere (Online room).** They open a link in a browser, hear what you play, chat and ask for songs.
- **Share a screen or help someone.** Show your screen, or use another PC or your Android phone. The owner always decides first.

<table>
<tr><td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/earphones-dark.png"><img src="docs/earphones-light.png" alt="Three devices playing, each with its volume bar and delay"></picture><br><sub>Earphones: one bar for each device.</sub></td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/theater-dark.png"><img src="docs/theater-light.png" alt="Four phones and a speaker playing, with QR code and room code"></picture><br><sub>Theater: many phones, one sound.</sub></td></tr>
<tr><td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/room-dark.png"><img src="docs/room-light.png" alt="Song requests, chat and the room's code"></picture><br><sub>Online room: chat and song requests.</sub></td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/share-dark.png"><img src="docs/share-light.png" alt="Address and one-time code of this PC"></picture><br><sub>Share screen: the owner decides first.</sub></td></tr>
</table>

*Drawn with sample names, from the newest code. Version 0.1.0 still has the earlier look.*

![Your PC plays anything. The sound goes to earphones by Bluetooth, to phones and PCs on the same Wi-Fi, and to friends with a link](docs/how-it-works.svg)

It works with almost any app that plays sound: films, YouTube, music, games, calls. Exceptions: apps set to their own output device, and a few that take over the sound card.

## Quick start

**Windows:** extract the zip and run `Install.cmd` (no admin rights needed), or just run `bluesync.exe`. The app is not signed, so Windows may warn about an unknown publisher: More info > Run anyway. When the firewall asks, allow private and public networks.

From the version after 0.1.0, the first start opens **Home**: what is playing now, the four things BlueSync can do, and a short guide with pictures for each.

**Earphones**
1. Connect your Bluetooth devices in Windows and press "Use it" below each one you want.
2. Press "Start" and play anything.
3. Hear an echo? Press "Test clicks" and use – and + until you hear one click, or press "Align with the mic". BlueSync remembers it.

**Theater**
1. Put the phones on the same Wi-Fi or hotspot as the laptop.
2. Press "Start" and scan the QR code on each phone.
3. Tap Start on each phone and play anything.

**Online room**
1. Press "Open a room". The first time, install the free `cloudflared` with the button shown. No account is needed.
2. Send the link, or let friends scan the QR code.
3. Play anything. Requests appear under "Up next"; press "Play" to open one.

**Share screen**
1. On the PC to be seen, press "Share my screen". It shows an address and a one-time code.
2. On the other PC (same Wi-Fi), enter both and press "Connect".
3. The owner chooses "Don't allow", "Only let them see" or "See and control". A bar with "Stop" stays on top.

Press "Stop" or close the app to get your normal sound back. If the laptop is still silent after a crash, open BlueSync once more.

## What you need

| For | You need |
|---|---|
| The app | Windows 11, or Windows 10 version 2004 or newer |
| Earphones | Bluetooth, built in or a USB dongle |
| Theater | The same Wi-Fi or hotspot for all devices |
| The laptop's own speakers in Theater | [VB-CABLE](https://vb-audio.com/Cable/) (free donationware) |
| Online room | Internet and `cloudflared` on the PC that opens it; guests need only a browser |
| A PC or phone on another network | [Tailscale](https://tailscale.com/download) (free for personal use) on both, same account |

## More features

<details>
<summary>Theater: Android app, messages, the laptop's screen</summary>

- **Android app:** the phone page offers it ("Get the app"). It keeps playing with the screen off and shows messages as notifications. Android asks to allow installing apps from the browser.
- **Messages:** type one in the app or on a phone and it pops up on every connected device.
- **The laptop's screen:** press "Show my screen on the phones". It is timed to match the sound. View only, one monitor at a time.
- **Room code:** only devices with the 6-digit code can join. The QR code includes it. It changes each time the app is started.
- **Another PC** can open the same page or run `bluesync-receiver.exe`.
- **An Android phone as the source** (Android 10 or newer): in the app open "Play this phone's sound", press "Start" and enter its room code in the other phones' apps or PC receivers (not the browser page).

</details>

<details>
<summary>Screen sharing between two PCs</summary>

The connection is encrypted. Below the picture: next monitor, sound, and sending or getting what is copied (text or files; files arrive in `Downloads\BlueSync`).

</details>

<details>
<summary>From anywhere: use your PC from a phone, or an Android phone from the PC</summary>

Install Tailscale on both and sign in to the same account.

- **PC from a phone (Android or iPhone):** open "Share screen", switch on "Let my paired phones use this PC" and scan the QR code. The first time, compare the number and press "Pair this phone" on the PC; later that phone connects without asking. One finger clicks and drags, hold for a right click, two fingers scroll or zoom. "Stop" on the PC switches the access off. The PC must be on, awake, unlocked and running BlueSync.
- **Shared folder:** with that switch on, press "Share a folder" and choose one. On a paired phone, tablet or PC open the address shown, or "Open the shared folder" on the control page. Devices can open, save and add files (up to 4 GB each), but not change or delete any, and they see nothing outside the folder. It also works while the PC is locked, but not while it is off or asleep.
- **Android phone from the PC:** in the Android app open "My PC from anywhere", enter the PC's address and press "Let the PC control this phone". Android asks every time before sharing; tapping and typing also needs "BlueSync: control from my PC" in its accessibility settings. Password fields cannot be typed into, and banking apps may show black.

</details>

<details>
<summary>Online room: joining by code, hosting from an Android phone</summary>

- **With only the 6-digit code:** open `ntfy.sh/bluesync-<code>` in a browser and tap the link, or type the code in BlueSync on another PC.
- **As host** you can show your screen, remove a guest or let nobody new in.
- **An Android phone can host too** (Android 10 or newer), without a PC: in the app open "Host an online room" and press "Open a room".

</details>

**Start with Windows:** switch it on under Settings. BlueSync then starts in the tray, silent.

## Known limits

- **Video runs ahead of the sound:** about 0.1 to 0.3 s with earphones, 0.25 s or more in Theater, depending on the slowest phone.
- **More than 3 Bluetooth devices** can crackle on some laptops. 5 GHz Wi-Fi helps.
- **In a browser,** keep the page open and the screen on. The Android app also plays with the screen off.
- **Guest, hotel and office Wi-Fi** often block devices from reaching each other. Use another Wi-Fi or a hotspot.
- **Copy-protected video** (Netflix, Prime) stays black when you show your screen. Its sound can still play.
- **Remote control** cannot use admin windows or the lock screen. iPhones can control the PC but cannot be controlled.
- **Rooms:**

| | Hosted by a PC | Hosted by an Android phone |
|---|---|---|
| Guests | up to 30, depending on your upload speed | up to 10 |
| Behind the host | about 3 s | about 6 s |
| Data for each guest's sound | about 170 MB an hour | about 120 MB an hour |
| Screen | yes, uses many times more data | no, sound only |

- A room gets its public address from a free service without a guarantee. If the address ends, the room gets a new one and guests must join again.
- A phone that hosts must stay unlocked: Android 15 and later end the room when it locks. Apps that forbid capture, like Spotify, stay silent.

## Privacy

There is no BlueSync account and no BlueSync server. On your own Wi-Fi, Theater and Earphones send nothing to the internet.

- **Theater is not encrypted.** The room code keeps strangers out, but someone who can record the Wi-Fi traffic could get the sound, the messages and the screen you show. Use a Wi-Fi you trust.
- **An online room sends everything the PC or phone plays,** calls and notifications too. A PC's screen is sent only if you switch it on. Whoever has the code can join.
- Allow access only to people you know. If a caller you don't know asks you to share your screen, it is a scam.

These outside services are used only by the features named:

| Service | Used for | What it can see |
|---|---|---|
| [Cloudflare](https://www.cloudflare.com) (`cloudflared`) | Public address of a room hosted by a PC | The room's traffic passes through it |
| [localhost.run](https://localhost.run) | Public address of a room hosted by a phone | The room's traffic passes through it |
| [ntfy.sh](https://ntfy.sh) | Finding a room by its 6-digit code | The room's address. Anyone who guesses the code can read or replace it, so prefer the QR code or link |
| [Tailscale](https://tailscale.com) | Reaching your own devices on another network | See its own privacy policy |

## Questions

- **I hear an echo.** Use "Test clicks" with – and +, or "Align with the mic". Do not open the phone page on the laptop itself.
- **A device crackles.** Try fewer devices, or a 5 GHz Wi-Fi.
- **The phone cannot open the page.** Check that both are on the same Wi-Fi and that Windows Firewall allows BlueSync. A hotspot often helps.
- **The laptop makes no sound.** That is normal while BlueSync plays on other devices. Press "Stop" to get it back.
- **The laptop is still silent after a crash.** Open BlueSync once more. It restores your sound settings.

## Build it yourself

Double-click `setup.cmd` (approve the admin prompt), or run:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\setup.ps1
```

It installs or checks Git, Rust (MSVC toolchain) and Visual Studio Build Tools 2022 or newer (C++ and Windows SDK), then builds a test program. Output is saved to `setup.log`. Then:

```powershell
cargo run -p ui --release          # the app
cargo run -p receiver --release    # the PC receiver
powershell -ExecutionPolicy Bypass -File .\scripts\package.ps1   # dist\BlueSync-win64.zip
```

**Linux** (from source, never tried yet): `scripts/bluesync-linux.sh build`, then `listen`, or `send` to play that computer's sound on every device and its own speakers. No window, screen sharing or browser page there.

```
crates/engine    capture, Bluetooth and speaker outputs, network sender, online room, web pages
crates/net       packet format, clock sync, resampler, playout (shared with receivers)
crates/receiver  desktop receiver
crates/ui        the BlueSync app (bluesync.exe), design in ui/app.slint
android/         Android app: receiver, phone as source, room host (Java)
scripts/         setup, packaging, installer, icon
docs/            pictures for this page
spikes/          Phase 0 feasibility test programs
```

[PLAN.md](PLAN.md) has the plan and decisions, [DESIGN_PLAN.md](DESIGN_PLAN.md) the next design.

## How to help

Try a test from [TESTING.md](TESTING.md) on your own devices and [open an issue](https://github.com/Yagnik-Trivedi/BlueSync/issues) with what you heard. For a security problem, see [SECURITY.md](SECURITY.md) instead.

## Credits and licence

[MIT](LICENSE). The parts below keep their own licences.

- UI built with [Slint](https://slint.dev) (Royalty-free licence, attribution shown in the app window)
- This software is based in part on the work of the Independent JPEG Group (via jpeg-encoder).
- Works with [VB-CABLE](https://vb-audio.com/Cable/) by VB-Audio, which is donationware
- The Android app uses [JSch](https://github.com/mwiede/jsch) (© JCraft, Inc., BSD 3-clause; contains JZlib, BSD, and jBCrypt, ISC) and [ZXing](https://github.com/zxing/zxing) (Apache-2.0)
