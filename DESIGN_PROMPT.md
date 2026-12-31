# BlueSync: prompt for Claude Design

Paste the whole block into a new Claude Design project. What happens afterwards is in [DESIGN_PLAN.md](DESIGN_PLAN.md).

```text
Design the next version of BlueSync completely: Windows app, phone web pages, Android app and GitHub page. You are the lead designer. Explore at least three different directions privately, judge them by the criteria below, choose the best one and deliver only that, finished. Do not ask me to choose. Tell me in three sentences what you chose and why.

BlueSync is a free, open source app (MIT, version 0.1.0). It plays one computer's sound in sync on several Bluetooth devices, phones and PCs. It also shares a screen, controls a PC or Android phone with the owner's consent, and hosts an online listening room. Users are friends, families and students. Many are not technical or read English as a second language, so use short, plain sentences.

CHOOSE BY
1. A new user knows within a minute what it does, why to use it and what to press.
2. A regular user reaches Start as fast as today.
3. It is memorable and could only be BlueSync.
4. It can be built in Slint, plain HTML/CSS and native Android views.

IDENTITY
The logo is five vertical gold bars (heights 9, 17, 24, 17, 9). In the app, every device is one thick rounded bar whose fill is its volume. Build on this idea; layout and components are yours to decide.
Pine #0c4a3e ground, deep #08352c, glass #2b6156, mint #bfe8d6, leaf #3ecfa8 for playing, gold #ffc23d for the main action, paper #f3f6f4, ink #10211d, secondary text #51635d, lines #d5dfda, error #b3261e. Dark mode: the ground stays green, panels #10211d, cards #1c332d, lines #35524a, text #eef5f2, secondary #a9c0b8, error #ff8f87. System fonts. One gold button per screen.
Avoid: purple gradients, glass blur, neon, stock photos, emoji icons, grids of identical cards, invented numbers, reviews or logos.

INSPIRATION (the principle, never the look)
Spotify Jam: join by QR code or link, clear host controls. Sonos: all outputs and volumes at a glance. SoundSeeder and AmpMe: many phones, one speaker. Snapcast: delay shown as a plain number. Mixing desks: faders. Microsoft Fluent 2: motion with a purpose; help that is optional and easy to find again.

DELIVER: clickable artboards with real text, clearly named

1. WINDOWS APP, 1120 x 640, light and dark; fullest states also at 980 x 560
Tabs: Home (new), Earphones, Theater, Online room, Share screen; also Settings.

HOME is the dashboard. In this order:
a) What is happening now: nothing playing, devices playing, phones playing, room open, screen shared, or a problem with one helpful button. Two can be true at once.
b) What do you want to do, visible without scrolling, plus "Have a room code?":
- Listen together on earphones: up to 5 Bluetooth devices, laptop silent.
- Turn phones into speakers: phones and PCs on the same Wi-Fi scan a QR code; nothing to install.
- Listen with friends anywhere: they open a link, hear what you play, chat and ask for songs.
- Share a screen or help someone: the owner always decides first.
c) How it works: a guide for each, opening in place, with a small animated picture for each step. Every tab has a "How it works" link to its guide.
- Earphones: connect the devices in Windows; press "Use it" below each; press "Start" and play anything; if you hear an echo, use "Test clicks" with - and +, or "Align with the mic". Limits: more than 3 devices can crackle on some laptops; video runs 0.1 to 0.3 s ahead of the sound.
- Theater: same Wi-Fi or hotspot; press "Start"; scan the QR code on each phone and tap Start there; play anything. Limits: in a browser keep the page open and the screen on, the Android app also plays with the screen off; the laptop's own speakers need the free VB-CABLE; video runs 0.25 s or more ahead; not encrypted, so use a Wi-Fi you trust.
- Online room: press "Open a room" (the first time, install the free cloudflared); send the link or QR code; guests hear it about 3 s later, all together; press "Play" on a request under "Up next". Limits: everything the PC plays is sent, calls too; up to 30 guests, about 170 MB an hour each. An Android 10+ phone can host up to 10 guests, sound only, about 6 s later.
- Share screen: press "Share my screen"; enter its address and code on the other PC; the owner picks "Don't allow", "Only let them see" or "See and control"; "Stop" always stays on top. From another network it needs the free Tailscale on both devices. iPhones can control the PC but cannot be controlled.
d) Why BlueSync: works with almost any app; every device in one beat; guests need only a browser; free, open source, no BlueSync account.
e) If something is wrong: echo; crackling (fewer devices, 5 GHz Wi-Fi); phone cannot open the page (same Wi-Fi, or use a hotspot); laptop silent (normal while playing, press "Stop"); still silent after a crash (open BlueSync again); black picture (copy-protected video cannot be shown).
Footer: "BlueSync 0.1.0, early test version", source code, report a problem, licence.

EARPHONES and THEATER: per device volume with %, name, status, delay in ms with - and +, "Use it" / "Leave out"; "Start" / "Stop"; "Capture sound from"; "Test clicks"; "Align with the mic". Theater adds QR code, room code, address, connected phones, chat, "Show my screen on the phones", "Next monitor".
ONLINE ROOM: QR code, code, "Copy link", "Show my screen", "Let nobody new in", playing now, "Up next", chat, guests with remove, "Close the room", "Have a code?" with "Join".
SHARE SCREEN: share this PC, connect to another PC, access from anywhere with paired phones and "Remove"; one shared folder for paired devices: "Share a folder", its path and address, "Choose another folder", "Stop sharing".
SMALL WINDOWS: the allow-access question (calm, "Don't allow" as easy to press as the rest, scam warning), the bar with "Stop", the viewer, the message pop-up, Settings with "Start with Windows", "Calm mode", credits and a 90 px high space for the required Slint badge.
Show empty, waiting, active, full and error states.

2. PHONE WEB PAGES, 390 x 844; the room also at 1280 x 800
Theater page: name, room code, one big Start; then status, volume, delay, the laptop's screen, message, "Get the app". Room page: one sentence saying what this is, name, Join; then playing now, volume, delay, screen, "What should play next?", requests, chat, people, Leave. PC control page: large picture, key row, one-time gesture hint. Files page for the shared folder: folders and files with size and date, "Up", "Save", "Add files here"; states: empty, not paired ("Pair this device"), no folder shared, PC does not answer. Devices cannot change or delete files. Include wrong code, reconnecting and closed.

3. ANDROID APP, light and dark
Main action "Play along with a laptop". Then: message everyone, host an online room, play this phone's sound, my PC from anywhere, short guides. Keep warnings beside their buttons: everything the phone plays is sent; some apps, like Spotify, do not allow it; keep the phone unlocked while hosting. The app is 0.26 MB and must stay tiny: vector icons only.

4. GITHUB PAGE, 880 px wide, light and dark
Banner, social picture 1280 x 640, a short looping animation and a still version, four screenshots with sample names, one picture of how it works. Order: one sentence, download, early-test notice, features, quick start, needs, limits, privacy (Cloudflare, localhost.run, ntfy.sh, Tailscale), questions, build it yourself, licence.

MOTION
Signature, "Falling into step": bars moving out of time slide into one shared beat. Use it once at Start, about 1.2 s. Also design: a soft shared pulse while playing (not a level meter, the app does not measure loudness); a device joining and leaving; volume following the finger at once; guides opening step by step; two clicks merging as the delay is set; tab, hover, press, chat and new-request feedback. You choose durations and easing.
Only move, scale, fade, colour and size. No blur, particles, Lottie, video or WebGL. The QR code only fades, the consent question only fades, the "Stop" bar never moves. Nothing moves while the window is hidden. "Calm mode" stops the pulse. Show a version for people who switch on "reduce motion".

ACCESSIBILITY
Text contrast 4.5:1, controls 3:1, no gold text on light panels, visible keyboard focus, never colour alone, targets at least 42 px on Windows and 48 dp on phones, text up to 200 % on phones and the web.

FINISH WITH A HANDOFF ARTBOARD
Named colours, sizes and spacing; every component with all states; a motion table (trigger, change, duration, easing, reduce-motion version); all new texts; anything Slint or Android may not manage, with a simpler alternative.

Before you finish, check it as a first-time user, with only a keyboard, and with reduced motion. Keep every button label written in quotes here exactly, keep each limit beside its feature, and claim nothing this text does not say. If space or time runs short, finish in this order: Home, motion, Earphones and Theater, phone pages, the rest. Say what is missing.
```
