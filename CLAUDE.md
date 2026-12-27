# CLAUDE.md — BlueSync

Instructions for AI coding assistants (Claude Code, etc.) working in this repo. Read PLAN.md first; it is the source of truth for scope, phases and decisions.

## What this is
Windows-first app that captures all system audio and plays it in sync on up to 5 Bluetooth devices (Earphone mode) or on laptop speakers + up to 10 network receivers (Theater mode). Rust engine, Slint UI.

## Coding rules (Karpathy guidelines, always on)
1. **Think before coding.** State assumptions. If there are several readings, list them. If unclear, stop and ask.
2. **Simplicity first.** Minimum code for the current phase. No speculative features, single-use abstractions or unrequested config.
3. **Surgical changes.** Touch only what the task needs. Match existing style. Mention dead code, don't delete it unless it's your own orphan.
4. **Goal-driven.** Every task gets a verify check (see PLAN.md phase gates). Bug fix = reproduce first, then fix.

## Project rules
- **Dependencies:** any crate/library is fine when it's the best tool. Record each new one in PLAN.md's decision log (what and why). Respect licences (e.g. GPL code can't go into a non-GPL app).
- **Real-time audio thread rules:** no allocation, no locks, no I/O, no logging inside audio callbacks/render loops. Use a lock-free SPSC ring buffer between threads.
- **Clock:** QPC (QueryPerformanceCounter) is the master clock everywhere on Windows. Never mix in wall-clock time for sync math.
- **Units in names:** `_ms`, `_frames`, `_qpc`, `_hz` suffixes on numeric variables.
- **Safety:** never start playback above the safe volume cap; fade in. Always restore the user's default audio device on exit/panic.
- `unsafe` only inside platform modules (WASAPI/COM), each block with a one-line `// SAFETY:` comment.
- Formatting/lint: `cargo fmt` and `cargo clippy -- -D warnings` must pass.

## Commands
```powershell
cargo build --release          # build
cargo run -p <crate>           # run a crate (e.g. a spike)
cargo test                     # tests
cargo fmt; cargo clippy -- -D warnings
```

## Layout (grows by phase; don't create folders before they're needed)
```
spikes/      Phase 0 feasibility programs, one small binary each
crates/      engine, platform, net, receiver, ui (from Phase 1 on)
scripts/     setup.ps1 and helpers
```

## Environment
- Windows 11 laptop, Rust 1.100 stable MSVC toolchain, Visual Studio Build Tools v18 (C++ + Windows SDK). Verified by setup.ps1 on 2026-12-09.
- Repo lives at `D:\projects\BlueSync`.
- Testing needs real hardware (Bluetooth devices, phones); CI can only build and run unit tests.
