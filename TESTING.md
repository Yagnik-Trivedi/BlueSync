# BlueSync hardware tests

Run the app with `cargo run -p ui --release`. After every test press **Stop**, then check
that the laptop speakers are unmuted and that your normal output device is selected again.
Only one receiver page per phone, and never open the receiver page on the laptop itself.

| # | Test | Needs | Steps | Pass when |
|---|------|-------|-------|-----------|
| T1 | Phone browser (Theater) | 1 phone, same Wi-Fi or hotspot | Theater mode, Capture from = laptop speakers, use no device, Start. Phone: open the QR address, tap Start, play a song on the laptop | Laptop silent, phone plays the song cleanly, no echo, status says Playing |
| T2 | Restore on Stop | — | After T1, press Stop | Speakers unmuted, default output back as before |
| T3 | Crash restore | — | Start, then end `bluesync.exe` in Task Manager; reopen the app | Speakers and default output restored |
| T4 | One Bluetooth device (Earphone) | 1 BT device | Earphone mode, Capture from = speakers, "Use it" on the device, Start, play a song | Laptop silent, device plays cleanly, status Playing, 0 dropouts after 5 min |
| T5 | Disconnect and rejoin | 1 BT device | During T4, turn the device off, wait 10 s, turn it on | Status goes Not connected, then Playing again by itself |
| T6 | 2–3 BT devices in sync | 2–3 BT devices | "Use it" on all, Start, Test clicks. Use – and + until the clicks sound like one click | Clicks line up; settings are kept after restarting the app |
| T7 | Mic auto-align | 2+ BT devices | During T6, press Auto-align with mic, hold each device near the laptop mic | Delays change, clicks line up within about 10 ms |
| T8 | Long run | 2–3 BT devices | Play music for 60 min | No growing drift, no cracks (with 2.4 GHz Wi-Fi off or on 5 GHz) |
| T1b | Auto delay for slow phones | 1 phone | As T1, wait 30 s | Phone line: "delay N ms" with no "waiting for the laptop"; app shows Audio delay of about N ms |
| T9 | Speakers + phones (Theater) | VB-Cable installed, 1 phone | Capture from = CABLE Input, "Use it" on the laptop speakers (delay 0, it follows the phones), phone as in T1 | Laptop speakers and phone play together without an echo |
| T10 | Desktop receiver | a 2nd PC | On it: `cargo run -p receiver --release`, during T1 | It plays in time with the phone; keeps playing after switching its output device |
| T11 | Volume keys | — | During T1 or T4, press the laptop's volume and mute keys | Laptop is silent again within about a second |
| T12 | Second copy | — | Start the app again while it runs | A box says it is already running; the first copy keeps playing |
| T13 | Phone interruption | 1 phone | During T1, switch to another app for 10 s, come back (tap the page if it asks) | Sound continues in sync; other devices had no gap |
| T14 | Late joiner | 2+ phones | Start one, then join another a minute later | In sync within a few seconds; at most one short gap on the others |
| T15 | Remembered choices | — | Pick mode, source, devices, delays; close and reopen the app | All still set, separately for each mode |
| T16 | Sleep and wake | 1 phone or BT device | Close and open the laptop lid during playback | Plays again by itself, or shows an error and Stop/Start fixes it |
| T17 | Package | another PC | Run `scripts\package.ps1`, unzip there, run `bluesync.exe` | App opens without installing anything |
| T18 | Shared Wi-Fi | router Wi-Fi, 1+ phone | Laptop and phones on the same router, all hotspots off; as T1 | As T1 |
| T19 | Messages | 2 phones or a 2nd PC | During T1, send one from the app and one from a phone | Each pops up on every phone and PC; the phone's also on the laptop, above other windows; music has no gap |
| T21 | Room code | 1 phone | Open the address without `#` and the digits; type a wrong code, then the right one. Then restart the app while the phone page is open | Wrong code: message and no sound. Right code: plays. After the restart the phone asks for the new code |
| T22 | App design | — | Open the app in light and dark Windows mode, both modes, small and large window | Everything readable, nothing cut off |
| T23 | Tray icon | — | Right-click the tray icon: Start, Stop, Open, Quit | Each works; Quit restores the sound |
| T24 | Android app | 1 Android phone, the packaged app | On the phone page tap "Get the app", install, go back, "Open it", Start | Plays in sync with a phone that uses the page |
| T25 | Screen off | 1 Android phone | During T24, lock the phone for 10 min; send a message | Keeps playing; the message pops up as a notification |
| T26 | Installer | — | Extract the zip, run `Install.cmd`, start from the Start menu, then uninstall in Windows settings | Installs, starts and uninstalls cleanly |
| T27 | See a screen | 2 Windows PCs, same Wi-Fi | A: Share screen, "Share my screen". B: enter address and code, untick control, Connect. A: "Only let them see" | A sees the question first and then the bar with Stop; B sees A's screen but its clicks do nothing |
| T28 | Control a PC | 2 Windows PCs | Like T27 with control allowed: click, right-click, drag, scroll, type, Ctrl+C / Ctrl+V, arrows | Everything arrives; no key stays held after B clicks elsewhere |
| T29 | Consent | 2 Windows PCs | A presses "Don't allow"; again with no answer for 60 s; again with 3 wrong codes; press Stop on the bar while B is connected | B never sees anything without consent; Stop cuts B off at once |
| T30 | Screen on phones | 1 phone, then more | Theater, Start, join, "Show my screen on the phones", play a video with speech | Picture appears; lips match the sound; full screen and Hide work; no new sound gaps |
| T31 | Screen off | 1 phone | During T30 press Stop on the bar; show again; press Stop in the app | The picture disappears at once each time |
| T32 | Screen in the Android app | 1 Android phone | During T30, in the app: "The laptop's screen" | Full-screen picture in time with the app's sound |
| T33 | Pair a phone | PC and phone with Tailscale, same account | Tick "Let my paired phones use this PC", scan the QR code, Connect | PC asks and shows the phone's number; nothing is visible before "Pair this phone" |
| T34 | PC from phone, far away | Phone on mobile data, Wi-Fi off | Open the page: click, drag, right click, scroll, zoom, type, Copy/Paste | Works without a question; the bar with Stop is on the PC's screen |
| T35 | Cut off | As T34 | Press Stop on the bar; switch on again; press Remove | Phone is cut off at once both times; after Remove it must be paired again |
| T36 | Phone from PC | Android phone with the app, Tailscale | "Let the PC control this phone", allow; tap, swipe, wheel, type, Back/Home/Apps, rotate | The window follows; Stop in the notification ends it at once |
| T38 | Several monitors | PC with 2 monitors | "Next monitor" in PC to PC sharing, on the phone page and while casting | The other monitor appears and clicks land where they should |
| T39 | Sound in remote control | As T34, then two PCs | Switch Sound on | The PC's sound is heard there and still on the PC; no growing delay |
| T40 | Clipboard and files | As T34, then two PCs | Copy text, then two files, get them; send text and a file back | Text can be pasted; files are complete in Downloads\BlueSync; an existing name gets a number |
| T41 | Start with Windows | PC only | Tick it under Settings, sign out and in | Only the tray icon appears, nothing plays; the icon opens the window; unticking removes it |
| T42 | Phone as source | Android 10+ phone, 1 other device | "Play this phone's sound", "Start", play YouTube, volume down | The other device plays; messages arrive; Stop ends it |
| T43 | Linux | Linux PC, 1 phone with the app | `bluesync-linux.sh build`, then `send`; Ctrl+C | Phone and the PC's own speakers play in sync; the normal output is back afterwards |
| T44 | Online room by QR | PC with cloudflared, 1 phone on mobile data (Wi-Fi off) | "Online room", "Open a room", wait for the QR code, scan it, Join, play a song | The phone plays it about 3 s later without gaps; the PC still plays normally |
| T45 | Room by code | 1 phone, 1 other PC | Phone: open `ntfy.sh/bluesync-<code>`, tap the link. PC: type the code under "Join a room". Also try a code nobody uses | Both reach the room; the unused code says no open room has it |
| T46 | Guests in sync | 2 phones on different networks, side by side | Both join, play music with clear beats for 10 min | They sound together; the delay slider can fix a small rest |
| T47 | Chat and requests | T44 | Guest writes and asks for a song by name, then with a link; host answers, Play, Remove | Messages appear on both sides and pop up on the PC; Play opens the right page |
| T48 | Screen in the room | T44 | "Show my screen", play a video with speech, then Stop on the bar | Lips match the sound; Stop removes the picture at once |
| T49 | Who may join | 2 guests | Wrong code; "Let nobody new in"; Remove a guest, who then tries again | None of them gets in; the others hear no gap |
| T50 | The room ends | T44 | Close the room; open one again and end `bluesync.exe` in Task Manager | The page says it is closed or lost; no `cloudflared.exe` is left; the old link is dead |
| T51 | Room hosted by a phone | Android 10+ phone on mobile data, 1 other phone on another network | App: "Host an online room", "Open a room", allow; play a YouTube song. Other phone: scan the QR code, Join | An address appears within about 15 s; the guest hears the song about 6 s later; note any gaps and whether the app says the tunnel is busy |
| T52 | Long phone room | T51, 2 guests | 30 min of music, at the end lock the host's phone | Both guests stay together; if the address changes, the app shows the new one; after locking, the room either goes on (older Androids) or closes properly |
| T53 | Phone host's controls | T51 | Guest chats, asks for a song by name and with a link; host answers, Play, ×; "Let nobody new in"; send a guest out, who then tries again | Same as T47 and T49; messages pop up on the host while the app is in the background |
| T54 | Phone room by code | T51, 1 PC | On the PC: "Online room", type the code | The room opens in the PC's browser |
| T55 | Phone room ends | T51 | Close the room; open one again and stop it from the notification | The page says the host closed it; the old link is dead |
| T56 | New design | PC, 1 phone | Open every tab and section, light and dark, small window, large text on the phone | Everything readable, nothing cut off |
| T37 | Without Tailscale | PC only | Tick the box with Tailscale off, then connect it | Says it is not connected, then continues by itself |
| T20 | Laptop changes Wi-Fi | 2 networks, 1 phone | During T18, move laptop and phone to the other network, scan the new QR code | QR code changes within about 6 s and the phone plays again |
| T57 | Motion | 1 BT device | Play for a minute; switch "Calm mode" on under Settings, then off again. Stop, switch off "Animation effects" in Windows (Settings, Accessibility, Visual effects), click the BlueSync window, Start | At Start the bars hop out of time, then once together, and turn green; the sound does not wait for them. Then they rise and sink softly, all together, with no new cracks in the sound; Calm mode stops it at once; with the Windows switch off nothing moves |
| T58 | Remembered tab | PC only | Open another tab, quit from the tray icon, start again; also with Calm mode ticked | Same tab, Calm mode still ticked, nothing starts by itself |
| T59 | Shared folder | PC and a paired phone, Tailscale | Share screen: "Share a folder". Phone: open the address with `/files`; open a photo, play a video and jump in it, save a file, add one with a name that exists | All work; the added file gets a number and the old one is unchanged; the PC's screen can be locked meanwhile |
| T60 | Shared folder ends | As T59 | While a large file is being saved, press "Stop sharing"; share again, then press "Remove" for the phone. Open `/files` on a device that is not paired | The download breaks off each time; the device that is not paired sees no names |
| T61 | Home and guides | PC only | Delete `last.txt` or use a new Windows user, start BlueSync. Open each guide, press "How it works" on each tab, use only Tab, Space and Return, then Start from Home | Opens on Home; each link opens the right guide; everything can be reached; Start does the same as on Earphones or Theater |
| T62 | New look on phones | 1 iPhone, 1 Android phone, also with 200 % text | Theater page, room page, control page, files page and the Android app: move the volume bar, turn the phone | Nothing cut off, the volume bar follows the finger and the page does not scroll with it |
| T63 | Test clicks, leaving, "New" | PC, 2 Bluetooth devices, 1 phone, a room with 1 guest | Start, "Test clicks": press + or − until you hear one click, press "I hear one click". Theater: let a phone leave. Room: let the guest ask for a song while you are on another tab, look, change the tab, come back | The two marks come closer, join, and the clicks stop; the phone's bar sinks; "New" shows until you have looked and left the tab |
| T64 | Finger hint | A phone paired with the PC | Open the control page, connect, press "Got it", connect again | The hint shows only the first time; each movement in it does what it says |
| T65 | Android app, page by page | 1 Android phone, the PC, light and dark, 200 % text, TalkBack | Open every line on the start page and go back with the arrow and with Android's own back. "Play along": "Open the camera", scan, "Open it", Start; slide the volume bar; −/+; Stop. Type a wrong code | Back leads to the start page, not out of the app; after Start the playing page opens by itself; the bar follows the finger; TalkBack can change the volume; a wrong code leads back with the reason in red |

Report for each: pass/fail, what you heard, and the status text shown in the app and on the phone.

## Results

- 2026-12-15 T1 pass: phone on its own hotspot, laptop silent, no echo, no gaps.
  Phone page: network 35 ms (worst 132 ms), phone output latency 304 ms, page added +262 ms
  on its own, 5 late packets of 15 538. Plays only while the page is open and in front (Android
  pauses background tabs).
- 2026-12-15 T2 pass: Stop unmuted the speakers and restored the default output.
- 2026-12-15 T1 with 4 phones + a 2nd laptop (browser page) on one phone hotspot: all played
  together. Devices that joined later were slightly off at first, and gaps came when the
  delay was raised. Fixes: raise in one step with 100 ms headroom; stronger drift steering
  (0.3%). Retest pending. Own laptop speakers silent as designed (no VB-Cable).
- 2026-12-22: many fixes for expected problems were written without devices at hand (PLAN.md §8,
  problems 19-31). Only the build and lint were run: **no unit tests and no hardware tests since
  these changes**, nor since shared Wi-Fi and messages were added the same day. First run `cargo test`, then repeat T1 and T2, then the rest.
- 2026-12-28: online room added and code simplified after an audit (screen tiles, PC to PC viewer, Android
  notifications, window closing). Only build and lint were run, no unit tests, and no room was ever
  opened. Do `cargo test` first, then T1, T2, T24, T27, T30, T36, then T44–T50.
  The whole room list needs 2 phones, one of them on mobile data, and a 2nd PC for part of T45.
- 2026-12-29: new design everywhere, and rooms hosted by an Android phone. Only build and lint were run;
  the screens were looked at as pictures with sample data. No unit tests, and no phone has run
  this app version or hosted a room. Do T1, T2, the Android app tests and T56 first, then T51: it decides whether the free
  tunnel is good enough. T51-T55 need 2 phones (one Android 10+), 2 guests for T52 and T53, and a PC for T54.
- 2026-12-31: Falling into step, pulse, Calm mode, the remembered tab and the shared folder added. Build, lint and all unit tests pass (29).
  In a preview with sample data, without sound: the pulse takes 3 to 5 % of one core, and nothing when
  minimised, hidden, in Calm mode or with reduced motion. (An earlier note here said 3 % for a version that
  really took 17 %: its window was not being drawn.) The folder was tested with requests on this PC only, no
  phone and no Tailscale. Not run on devices: do T57 to T60.
- 2026-12-31: new design "One line" with Home and guides (Windows, web pages, Android). Build, lint and all unit tests pass (30).
  Pictures with sample data looked at: every tab at 1120 x 640 and 980 x 560, light and dark; web pages at 500 and
  1280 px. By keyboard, Start is the 7th stop, after Settings, and the access question opens on "Don't allow".
  Not looked at: the Android app on a screen, 200 % text, 360 px. Not run on devices: do T57 to T62.
- 2026-12-31: the design's missing parts added: guides on Android, dark web pages, "New", the two clicks, leaving devices,
  dashes, finger hint, README pictures. Looked at with sample data: the new Windows states, and all four web pages at 360 px,
  light, dark and with 200 % text (which was cut off in places before; repaired). The Android app was only built and
  linted, not seen on a screen. Not run on devices: do T57 to T64.
- 2026-12-31: all layouts rebuilt after the design's boards (Windows, web pages, Android as separate pages, GitHub pictures).
  Build, lint and all unit tests pass (30). Looked at with sample data: every Windows tab, light and dark, and the web pages at
  360, 390 and 1280 px, also with 200 % text. Processor use of the window while playing: 5.6 % of one core, 0 when stopped
  or minimised. The Android app was only built and linted (277 KB), not seen on a screen. Not run on devices: do T56 to T65.
