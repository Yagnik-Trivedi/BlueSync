# BlueSync: design plan

Written 2026-12-31 at version 0.1.0 (commit `4b4a395`). **Built so far (2026-12-31):** steps 2 to 6 and most of step 7. Only the design's stylesheet, guide pictures and board "5 Motion" could be read, so the layouts of the other boards still have to be compared with the design. Missing: guides in the Android app, dark mode of the web pages, "New" on requests, the two clicks merging, the hint for finger movements on the control page. The prompt for Claude Design is in [DESIGN_PROMPT.md](DESIGN_PROMPT.md). [PLAN.md](PLAN.md) stays the source of truth for the app itself.

## Start the next session with this

```text
Read CLAUDE.md, DESIGN_PLAN.md and DESIGN_PROMPT.md. I made the design in Claude Design: <paste the link>.
Check the design against section 4, tell me what cannot be built as drawn, then build DESIGN_PLAN.md step by step, starting with step 1. Do not run hardware tests or open a room.
```

If there is no design yet, paste the prompt from DESIGN_PROMPT.md into Claude Design first.

## 1. Goal

- A new **Home** dashboard says what BlueSync does, why to use it, how, what each feature needs, and what is happening now.
- Animations that mean something: devices falling into step.
- The app, web pages, Android app, README and project files all say the same, and it is true.

Done when someone who has never seen BlueSync can say what the four features do and start Earphones or Theater without help.

## 2. What exists today

| Part | File | State |
|---|---|---|
| Windows app | `crates/ui/ui/app.slint`, `crates/ui/src/{main,room,share}.rs` | Four tabs, light and dark. No Home, no guides, almost no animation |
| Phone page (Theater) | `crates/engine/src/receiver.html` | Works in a browser |
| Room page (guests) | `crates/engine/src/room.html` | Also put into the Android app when that is built |
| PC control page | `crates/engine/src/remote.html` | Has its own look, does not use `shared.css` |
| Shared web style | `crates/engine/src/shared.css` | Colours match `app.slint` |
| Android app | `android/app/src/main/java/app/bluesync/MainActivity.java`, `res/values*/` | One page with sections |
| Quick start text | `scripts/package.ps1` | Goes into the zip |

Most features have never run on real devices. [TESTING.md](TESTING.md) says which have. Every text must respect that.

## 3. Decisions already made

| Question | Decision | Why |
|---|---|---|
| New look or build on the old one? | Build on it: pine, gold, volume bars | It is distinctive and already in all apps |
| Where does the information go? | Home tab, plus "How it works" on each tab | Found again easily, never in the way |
| First screen | Home on first run, later the last used tab | Regular users should not lose a click |
| Live loudness in the bars? | No, a calm pulse | The app does not measure loudness; faking it would mislead, measuring it costs processor time |
| New libraries? | None | Slint, CSS and Android can do all of it; the phone app stays about 0.26 MB |
| Language | English | Nothing else was asked for |

## 4. Limits a design must respect

- **Slint 1.19.1** can do: `animate` with duration, delay and easing, `cubic-bezier`, `spring(…)`, `transform-scale`, `transform-rotation`, `animation-tick()`. The version's code also contains support for the Windows reduce-motion setting; check in step 2 that it really covers `animate`, and handle `animation-tick()` separately.
- No blur, Lottie, video or web effects in the Windows app. A software renderer is included as well as the graphics card one, so large moving areas are expensive.
- The audio threads must not be touched. Animations live only in the UI.
- The pulse runs only while something plays **and** the window is visible.
- Must stay: the `AboutSlint` badge, the VB-CABLE and Independent JPEG Group credits, all consent questions, the Stop bar, and every warning about what is sent or not encrypted.
- Web pages remain single files without libraries, because phones load them from the laptop.
- Moving content that lasts over 5 seconds needs a way to stop it ([WCAG 2.2.2](https://www.w3.org/WAI/WCAG22/Understanding/pause-stop-hide.html)): "Calm mode".

## 5. Steps

Each step can be committed on its own. Checks are build, `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `node --check` for page scripts, Android build and lint, and pictures of the screens. Sound, phones and rooms wait for real devices.

1. **Design.** Paste the prompt into Claude Design; it picks the best direction itself. Check: every state in the prompt has an artboard, and labels match the app.
2. **Motion base in the Windows app.** *(Built 2026-12-31 with the values of the design's board "5 Motion", in `Motion` in `app.slint`. Still missing: devices leaving, the two clicks.)* Durations and easings in one place in `app.slint`; hover, press and tab change; "Calm mode" in Settings, saved like the other settings. Check: with Windows animations off, nothing moves.
3. **Home.** New tab, live strip from values the app already has (`running`, `devices`, `phones`, `RoomUi`, `ShareUi`), four choices, join field, guides, why, problems, footer. Its buttons only change the tab; they never start sound or sharing. Remember the last tab. Check: pictures at 1120 x 640 and 980 x 560, light and dark; keyboard only.
4. **The other tabs.** New layout, "How it works", falling into step, joining and leaving. Check: pictures of every state in the prompt; processor use while the window plays and is hidden, compared with today.
5. **Web pages.** `shared.css`, `receiver.html`, `room.html`; bring `remote.html` into the same style; `prefers-reduced-motion`. Check: pictures at 360, 390 and 1280 px, and 200 % text.
6. **Android.** Same look, guides, native animations that follow the system setting. Check: build, lint, light and dark, large text, size of the APK before and after.
7. **README and other texts.** *(Texts done 2026-12-31. Still open: pictures in the README, Home in the README, `package.ps1` and TESTING.md.)* See section 6. Check: every claim compared with the code or TESTING.md, all links open.
8. **Version 0.2.0.** Version numbers in `crates/ui/Cargo.toml` and `android/app/build.gradle` (`versionCode` 2 as well), build the zip, new tests in TESTING.md. Publish only when asked.

## 6. Texts that are out of date

| File | What to change |
|---|---|
| `README.md` | No download link: add the [0.1.0 release](https://github.com/Yagnik-Trivedi/BlueSync/releases/tag/v0.1.0) at the top. It starts with commands for developers and has no pictures. Split the very long "Use" list into quick start, limits and privacy, as in the prompt |
| `PLAN.md` | "Last updated" and status are from 2026-12-28 and miss the new design, rooms hosted by a phone, the MIT licence and the release. The tech table says the Android app uses Rust and Slint; it is written in Java. Link to this file |
| `CLAUDE.md` | The layout list has no `android/` |
| `TESTING.md` | Add tests for Home, guides, motion, reduce motion and Calm mode, and an entry in the results |
| `scripts/package.ps1` | Mention Home in the quick start text |

One source for the texts: the guides in the prompt. README, Home, Android and the quick start use the same steps and the same numbers:

| Fact | Value |
|---|---|
| Bluetooth devices | up to 5 |
| Phones and PCs in Theater | designed for up to 10 (not enforced) |
| Room hosted by a PC | up to 30 guests, about 3 s behind, about 170 MB an hour each |
| Room hosted by Android 10+ | up to 10 guests, about 6 s behind, about 120 MB an hour each, sound only |
| Video ahead of sound | about 0.1 to 0.3 s with earphones, 0.25 s or more in Theater |
| Windows | 10 (2004) or newer |

## 7. Sources

Read directly on 2026-12-31:
- [Claude: using Claude Design for prototypes](https://claude.com/resources/tutorials/using-claude-design-for-prototypes-and-ux): describe the screen, its parts and behaviour; name artboards clearly; write decisions in notes
- [Spotify Jam](https://support.spotify.com/us/article/jam/): QR code and link, host controls
- [Fluent 2 motion](https://fluent2.microsoft.design/motion) and [onboarding](https://fluent2.microsoft.design/onboarding/)
- [Slint animations](https://docs.slint.dev/latest/docs/slint/guide/language/coding/animation/) (this page describes a newer version; section 4 was checked against the code of 1.19.1)
- [WCAG 2.2: Pause, Stop, Hide](https://www.w3.org/WAI/WCAG22/Understanding/pause-stop-hide.html)

Seen only as search results: [Sonos redesign](https://newsroom.sonos.com/256429-sonos-unveils-completely-reimagined-sonos-app-bringing-services-content-and-system-controls-to-one-customizable-home-screen), [Digital Trends on Sonos](https://www.digitaltrends.com/?p=5990967), [Snapcast](https://github.com/snapcast/snapcast), [SoundSeeder](https://alternativeto.net/software/soundseeder), [awesome-readme](https://github.com/matiassingers/awesome-readme). Claude Design chooses the durations, except the 1.2 s of the main animation, which is our own choice.
