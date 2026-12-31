# BlueSync: prompt for Claude Design

How to use this file: open a new project in Claude Design and paste **Prompt 1**. When you like the direction, paste Prompts 2 to 5 one at a time in the same project. If it can read the code, connect only `crates/ui/ui`, `crates/engine/src` and `android/app/src/main`, and attach `dist/phone-preview.png` if it takes pictures. The prompts work without either.

What happens afterwards is in [DESIGN_PLAN.md](DESIGN_PLAN.md).

---

## Prompt 1: direction, Home dashboard and motion

```text
Design the next version of BlueSync, a free, open source app (MIT, version 0.1.0). It plays one computer's sound in sync on several Bluetooth devices, phones and PCs. It also shares a screen, controls a PC or an Android phone with the owner's consent, and hosts an online listening room.

The app works but does not explain itself. A first-time user should understand within a minute what it does, why they would want it and which button to press. Someone who knows it should reach Start as fast as today.

WHO USES IT
Friends and families, students in a shared room, people watching a film together with their own earphones. Many are not technical, and many read English as a second language. Use short, plain sentences.

WHAT TO DELIVER
Clickable, high-fidelity artboards with real text, no lorem ipsum. Name every artboard and component clearly, because Claude Code will build them.
In this first step make:
A. Three directions for the Home dashboard as artboards side by side, 1120 x 640, light. Each needs a different layout idea, not just different colours. Say in one line what each does best.
B. A motion board that plays the signature animation and the six most important animations below.
Stop there and let me choose. The other screens follow in later prompts.

KEEP THIS IDENTITY
- The logo is five vertical bars with heights 9, 17, 24, 17, 9, in gold. In the app these bars become the controls: every device is one thick rounded vertical bar, and its fill is the volume. This is BlueSync's one memorable idea. Build on it.
- Colours: pine #0c4a3e (ground), deep #08352c, glass #2b6156, mint #bfe8d6, leaf #3ecfa8 (playing), gold #ffc23d (the main action, and warnings on green), paper #f3f6f4, ink #10211d, dim #51635d, line #d5dfda, error #b3261e.
- Dark mode: the green ground stays the same. Panels become #10211d, cards #1c332d, lines #35524a, text #eef5f2, secondary text #a9c0b8, errors #ff8f87.
- System fonts only: Segoe UI on Windows, Roboto on Android, system-ui on the web. Today: titles 38 px bold, headings 21, text 15, never below 14.
- Panels have a 26 px radius. Buttons are pills.
- Only one gold button on a screen.
You may improve spacing, hierarchy, layout and components. Do not replace the palette or the bars.

AVOID
Purple or blue gradients, glass blur, glowing neon, stock photos, 3D blobs, emoji as icons, a grid of identical icon cards, centred marketing heroes inside the app, invented numbers, ratings, logos or quotes. Do not copy another product's layout, artwork or name.

INSPIRATION: take the principle, not the look
- Spotify Jam (https://support.spotify.com/us/article/jam/): friends join by QR code or link, and the host decides what guests may change. Use for: joining a room and clear host controls.
- Sonos app (https://newsroom.sonos.com/256429-sonos-unveils-completely-reimagined-sonos-app-bringing-services-content-and-system-controls-to-one-customizable-home-screen): one home screen, with a quick overview of what plays where, grouping and volume. Use for: seeing all outputs at a glance. Also learn from the criticism of that redesign: volume numbers and accessibility were missed when they got worse, so keep both.
- SoundSeeder and AmpMe: phones that become one speaker. Use for: showing the idea of many devices with one sound.
- Snapcast (https://github.com/snapcast/snapcast): treats sync as something you can measure. Use for: showing delay as a plain number in ms.
- Microsoft Fluent 2, motion (https://fluent2.microsoft.design/motion): movement should be functional, natural, consistent and appealing; bigger things move for longer; stagger groups.
- Microsoft Fluent 2, onboarding (https://fluent2.microsoft.design/onboarding/): help is relevant, optional, easy to leave and easy to find again.
- Physical mixing desks: channel strips, faders, a master control.
- Audio visualisers that calm down when the music pauses, rather than stopping dead.

THE APP TODAY
One window, preferred 1120 x 640, smallest 980 x 560. The top row has the logo, four tabs (Earphones, Theater, Online room, Share screen) with a small dot on a tab that is in use, and Settings. The bottom bar on the two sound tabs has Start or Stop, a status line and "Capture sound from".

NEW: HOME
Add "Home" as the first tab. It opens the first time the app runs; later the app opens on the tab used last. Home answers, in this order:
1. What is happening now
2. What do I want to do
3. How do I do it, and what do I need
4. Why use it, and what can go wrong

Home must fit its first two parts in 1120 x 640 without scrolling. The rest may scroll or open in place. Do not put everything on screen at once: show the short form first and the details on request.

Part 1, Now
A live strip with these states. Design all of them:
- Nothing running: "Nothing is playing through BlueSync yet."
- Earphones: "Playing on 3 devices", their names, state and volume, and Stop.
- Theater: "Playing on 4 phones", room code, Stop.
- Online room open: code, number of guests, next request, Open.
- Screen shared, or access from anywhere switched on: say so clearly in gold, with Stop.
- Problem: what happened and one button that helps.
Sound can run together with an online room or screen sharing, so two states must fit at once.

Part 2, What do you want to do?
Four choices. They must not look like four equal template cards: Earphones and Theater are used most.
- "Listen together on earphones": Up to 5 Bluetooth earphones, headphones or speakers play the same sound. The laptop stays silent. Needs: Bluetooth. Button: "Set up earphones"
- "Turn phones into speakers": Phones and PCs on the same Wi-Fi play along. They scan a QR code; nothing to install. Needs: the same Wi-Fi or hotspot. Button: "Set up theater"
- "Listen with friends anywhere": They open a link in a browser, hear what you play, chat and ask for songs. Needs: internet, and one free helper program the first time. Button: "Open the room page"
- "Share a screen or help someone": Show your screen, or use another PC or your Android phone. The owner always decides first. Needs: BlueSync on both PCs, or Tailscale when you are far away. Button: "Go to Share screen"
Also a small "Have a room code?" field with "Join".

Part 3, How it works
Each choice has a guide that opens in place, with numbered steps, a small animated picture for each step, and the matching button.

Earphones
1. Connect your Bluetooth devices in Windows.
2. Press "Use it" below each one you want.
3. Press "Start" and play anything: a film, YouTube, a game.
4. Hear an echo? Press "Test clicks" and use - and + until you hear one click, or press "Align with the mic". BlueSync remembers it.
Good to know: More than 3 devices can crackle on some laptops. 5 GHz Wi-Fi helps. Video runs about 0.1 to 0.3 s ahead of the sound.

Theater
1. Put the phones on the same Wi-Fi or hotspot as the laptop.
2. Press "Start". A QR code and a 6-digit room code appear.
3. Scan the code on each phone and tap Start there.
4. Play anything. Messages you send pop up on every device.
Good to know: In a browser, keep the page open and the screen on. The Android app also plays with the screen off. The laptop's own speakers can join only with the free VB-CABLE. Video runs 0.25 s or more ahead of the sound. The sound and messages are not encrypted, so use a Wi-Fi you trust.

Online room
1. Press "Open a room". The first time, install cloudflared with the button shown. No account is needed.
2. Send the link, or let friends scan the QR code.
3. Play anything. Guests hear it about 3 seconds later, all together.
4. Requests appear under "Up next". Press "Play" to open one.
Good to know: Everything this PC plays is sent, calls and notifications too. Up to 30 guests, depending on your upload speed. Each guest uses about 170 MB an hour. An Android phone (Android 10 or newer) can host a room too: up to 10 guests, sound only, about 6 seconds later.

Share screen
1. On the PC to be seen, press "Share my screen". It shows an address and a one-time code.
2. On the other PC, enter both and press "Connect".
3. The owner chooses: "Don't allow", "Only let them see" or "See and control".
4. "Stop" stays on top of the shared screen the whole time.
Good to know: From another network, install Tailscale (free for personal use) on the PC and the phone, sign in to the same account, then pair the phone once. It cannot use admin windows or the lock screen. iPhones can control the PC but cannot be controlled.

Part 4, Why BlueSync
Four short points, no slogans:
- "Any app": It plays what Windows plays, so films, music, games and calls work. Exceptions: apps set to their own output device, and a few that take over the sound card.
- "One beat": Every device is lined up in time, and you can fine-tune each one.
- "Nothing for guests to install": A phone needs only a browser.
- "Yours": Free, open source, no BlueSync account. On your own Wi-Fi nothing goes through a server.

Then "If something is wrong", as questions that open:
- I hear an echo. -> Use "Test clicks" with - and +, or "Align with the mic". Do not open the phone page on the laptop itself.
- A device crackles. -> Try fewer devices, or a 5 GHz Wi-Fi.
- The phone cannot open the page. -> Check that both are on the same Wi-Fi. Guest, hotel and office Wi-Fi often block this; a hotspot helps.
- The laptop makes no sound. -> That is normal while BlueSync plays on other devices. Press "Stop" to get it back.
- The laptop is still silent after a crash. -> Open BlueSync once more. It restores your sound settings.
- The film's picture is black for others. -> Copy-protected video, like Netflix and Prime, cannot be shown. Its sound can still play.

Footer: "BlueSync 0.1.0, early test version", with links to the source code, Report a problem and the licence. State openly that this version is still being tested on real devices.

The guides must be easy to come back to: a "How it works" link on every tab opens the same guide next to the controls. Help never blocks the app and never opens by itself a second time.

MOTION
Signature: "Falling into step". Several bars rise and fall out of time with each other, then slide into one shared beat. It means exactly what the app does. Use it when playback starts, once per start, about 1.2 s. Do not loop it.

The six most important:
1. Start: the gold button becomes Stop (180 ms) while the bars fall into step.
2. Playing: each bar has a very soft pulse, the same moment on every device. The app does not measure live loudness, so it must look like a calm heartbeat, never like a real level meter.
3. Device joins: its bar grows from the bottom with a small overshoot (320 ms spring), then its name fades in. It leaves by sinking (200 ms). The others slide together.
4. Volume: the fill follows the finger or mouse directly with no delay. The number moves with it.
5. Guide opens: the height grows (240 ms), then the steps come in one after another (40 ms apart, at most 5).
6. Lining up: two clicks drawn as thin bars move closer as the delay changes and merge when they are equal. This is a teaching picture, not a measurement.

Others: tab change is a quick fade with an 8 px slide (160 ms); hover 100 ms; press scales to 0.97 (80 ms); a new guest or request slides in and is mint for one second; a new chat message rises 8 px (160 ms); the room code appears digit by digit (30 ms apart); the QR code only fades, so that it can be scanned at once; a problem never shakes or flashes.

Rules for motion:
- Show an end state for each animation and give its duration, easing and trigger in a table.
- With "reduce motion" on, use the end state at once or a short fade, and no pulse. Show this version too.
- Anything that moves for longer than 5 seconds must be possible to stop. Offer "Calm mode" in Settings, which switches the pulse off.
- Nothing moves while the window is hidden or in the tray. The app runs for hours next to a film, so keep it light on the processor: no blur, no particles, no large areas that redraw all the time.
- Use only moving, scaling, fading, colour and size changes, with standard easing curves or one simple spring. The Windows app is built with Slint, not a browser: no Lottie, no video, no CSS filters and no WebGL.

ACCESSIBILITY
Text contrast at least 4.5:1, controls 3:1. Gold is never text on a light panel. Every state has words or a shape as well as a colour. Show keyboard focus on everything. Targets are at least 42 px in the Windows app and 48 dp on phones. Text can grow to 200 % on phones and the web without being cut off.

Before you show the result, check that each button label is exactly as written here, that every limit is kept next to the feature it belongs to, and that nothing claims more than this text does.
```

---

## Prompt 2: the rest of the Windows app

```text
Use the Home direction I chose. Now design the other Windows screens at 1120 x 640 in light and dark, plus 980 x 560 for the fullest state of each tab. Keep every function and label. Add a small "How it works" link to each tab.

EARPHONES
States: no device found; devices found but none used; 3 used and ready; 5 playing; one not connected; one buffering; measuring with the mic ("Measuring, keep quiet…").
Each device: volume bar with %, or "Off"; name; status; delay in ms with - and +; "Use it" or "Leave out". Bottom bar: Start / Stop, status or error, "Capture sound from", and while running "Test clicks" and "Align with the mic".

THEATER
States: stopped; waiting for the first phone; 1 phone; 6 phones; the laptop's speakers included.
Running shows: the phones; a panel with the QR code, room code, web address, "Doesn't open? Try another address" and the chat; "Show my screen on the phones" with "Next monitor"; the notice that the screen is sent unencrypted. Without VB-CABLE: "Get VB-CABLE (free, opens the website)".

ONLINE ROOM
States: closed; cloudflared missing; getting an address; open and empty; open with 8 guests and 4 requests; problem.
Shows: QR code, code, "Copy link", "Show my screen" / "Stop showing", "Next monitor", "Let nobody new in", "Close the room", playing now, "Up next" with Play and remove, chat, guests with remove, and "Have a code?" with Join.

SHARE SCREEN
States: private; sharing and waiting, with code and address; someone connected; connecting to another PC; access from anywhere on, with QR code and paired phones with Remove; Tailscale missing.

SMALL WINDOWS
- The question "allow access?": who asks; "Don't allow", "Only let them see", "See and control". For pairing a phone: the number to compare, "Don't allow" and "Pair this phone". Include the warning about unknown callers. It must look calm and serious. No button may be made easier to press than "Don't allow", and nothing here is animated except a fade.
- The bar with "Stop" that stays on top while sharing. It is always visible and never animates away.
- The viewer window for a PC and for a phone (Back, Home, Apps, Notifications).
- The message pop-up.
- Settings: "Start with Windows", the new "Calm mode", version, credits. Leave a 90 px high space for the "Made with Slint" badge, which the licence requires.
```

---

## Prompt 3: phone and web pages

```text
Same design system. Now the pages that open in a browser, and the Android app. Design phones at 390 x 844 and 360 x 640, in light. Also show the room page at 1280 x 800. Android in light and dark.

THE THEATER PAGE ON A PHONE (from the QR code)
Before Start: one sentence about what will happen, name of this phone, room code if it is not in the link, one big Start. While playing: status, volume, delay ("Move the delay if you hear an echo"), message to everyone, the laptop's screen with Full screen and Hide, "Get the app" on Android, connection details folded away.
States: ready, connecting, playing, wrong code, laptop lost, tap to continue.

THE ONLINE ROOM PAGE FOR GUESTS
Many guests have never heard of BlueSync. Before Join: who it is for, in one sentence, room code if needed, your name, Join. Then: what is playing, volume, delay, the host's screen if shown, "What should play next?" with Ask, the list of requests with who asked, chat, people in the room, Leave.
States: ready, joining, playing, reconnecting, room closed, not let in, room full.

CONTROL A PC FROM A PHONE
Start page with the pairing number; then the PC's picture as large as possible with a row of keys: Keyboard, Right click, Esc, Tab, Win, Copy, Paste, Undo, Del, arrows, Next monitor, Sound, "Clipboard, files", Disconnect. Add a one-time hint for the gestures: one finger clicks and drags, hold for a right click, two fingers scroll or zoom.

ANDROID APP
Today it is one long page with sections that open. Keep it to one main action: "Play along with a laptop". Below it: "Message everyone", "Host an online room", "Play this phone's sound", "My PC, from anywhere", "Sound stops with the screen off?". Add "How BlueSync works" with short guides like on the PC.
Room hosting shows: QR code, code, "Send the link", "Let nobody new in", playing now, "Up next", chat, guests, "Close the room".
Keep these warnings next to the button they belong to: everything the phone plays is sent; some apps, like Spotify, do not allow it; keep the phone unlocked, because newer Androids close the room when it locks.

The Android app is only 0.26 MB and must stay tiny: native Android views, simple vector icons, no picture or animation files, no extra fonts. The web pages are single files without libraries: CSS animations only, and they must respect prefers-reduced-motion.
```

---

## Prompt 4: GitHub page

```text
Same design system. Design the pictures for the GitHub README and lay out the page as it will look on github.com, in light and dark, 880 px wide.

1. Banner, 1760 x 640 px: the five bars, "BlueSync" and "One laptop. Every speaker in step." Quiet, no device photos.
2. Social preview, 1280 x 640 px, readable when small.
3. Animation, at most 8 seconds, for a GIF below 3 MB: bars out of time fall into step. Also a still version for people who prefer less motion.
4. Four screenshots in one style: Earphones, Theater, Online room, Share screen. Use sample names only (Asha, Ravi, Living room, Kitchen) and mark nothing as a real result.
5. One simple picture of how it works: any app, then BlueSync, then Bluetooth devices, phones and PCs, friends online.

Order of the page: banner; one sentence; Download for Windows and Android; "Early test version" notice; animation; what you can do (four short rows with a picture); quick start in 3 steps for each; what you need; known limits; privacy, including the outside services (Cloudflare, localhost.run, ntfy.sh, Tailscale); questions and answers; build it yourself; how to help; credits and licence.
Do not add badges that do not exist, star counts, ratings or test claims.
```

---

## Prompt 5: final check and handoff

```text
Go through every artboard as a first-time user, as someone who uses only a keyboard, and as someone who has "reduce motion" on. Fix what fails, then add one handoff artboard with:
- colours, text sizes, spacing, corner sizes and icons as named values, for light and dark
- each component with all its states: normal, hover, pressed, focus, disabled, busy, error
- the motion table: name, trigger, what changes, duration, easing, reduce-motion version
- what is new or changed on each screen compared with today
- all new texts in one list
- anything that Slint or plain Android views may not be able to do, with a simpler alternative
Write notes for decisions that a developer could misread.
```
