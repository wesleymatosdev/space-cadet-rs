# Plan — Space Cadet (Rust port)

Faithful Rust port of *3D Pinball for Windows – Space Cadet*: a native **macOS app** and a **WASM web page**, fully functional (physics, rules/missions, scoring, high scores, sound and music, menus), verified against the decompiled C++ reference with **differential tests**. The reference is the oracle; the Rust code is ours.

## Reference (oracle)

- `k4zmu2a/SpaceCadetPinball` at commit `cb9b7b886244a27773f66b0b19fdc2998392565e` (MIT) — the decompilation of the original `pinball.exe`. `tools/reference/fetch.sh` clones it at that commit into `reference/` (git-ignored).
- **Never change reference behavior.** Test-only instrumentation (trace hook, fixed-step driver) lives in `tools/reference/patches/` and is applied by `tools/reference/build.sh`.
- Entry points: `pb::init()`, `pb::frame(dtMilliSec)` (simulation step, capped at 100 ms), `pb::keydown/keyup(input mask)`, `pb::MainTable`, `pb::game_mode`, `pb::InfoTextBox/MissTextBox`. Rendering is separate (`pb::render` / gdrv), so a headless build can run the whole game with `SDL_VIDEODRIVER=dummy` and audio disabled.
- Game data (git-ignored, `game_files/game_resources/`): the Full Tilt! Cadet set used by the Emscripten build — `PINBALL.DAT`, `FONT.DAT`, `PINBALL.MID`, `PINBALL2.MID`, `SOUND*.WAV` (60), `table.bmp`, `wavemix.inf`. The loader must also accept the Windows XP set (`PINBALL.DAT` + `PINBALL.MID`), as the reference does.

## Determinism facts (why this is testable)

- **RNG (corrected during P0):** unseeded `std::rand()` **is gameplay-relevant** — it feeds `TBall::throw_ball` (kickouts/sinks/plunger launch), `TPlunger::Collision`, the per-step gravity field noise (`TTableLayer::FieldEffect`), and `TLightGroup` cosmetics. Because it is never seeded, the stock game still plays out a fixed sequence per process — but that sequence is the host libc's. The test patches therefore replace every gameplay `rand()` call site with a **fixed-seed PRNG defined in `tools/reference/patches/`** (applied only by `build.sh`), documented in `tools/reference/TRACE_SCHEMA.md`; golden traces are recorded from the patched reference and the Rust port replicates that exact PRNG. Physics and rules remain deterministic given inputs, time steps, and the PRNG state.
- Math is `float` (f32). The Rust port uses `f32` everywhere in `core`, never fast-math, never `std::time` (the shell passes `dt` in).
- Traces are compared with a tolerance (`--eps`, default `1e-4`, relative) and the compare tool reports the **first divergent tick** with context. Bit-exactness (porting libm functions) is a stretch goal, not a gate.

## Architecture (Cargo workspace)

| Crate / dir | Responsibility |
|---|---|
| `crates/core` | No I/O, deterministic: DAT loader, maths/edge collisions, 38 table components, table, physics step, control (missions/rules), scoring, high scores, cosmetic RNG |
| `crates/trace` | Trace schema (JSON Lines), writer/reader, scenario runner (drives `core` headlessly), `sc-trace compare` CLI |
| `crates/gfx` | Bitmap/group decode from the DAT, palettes, z-ordered blit list → RGBA framebuffer (software renderer), `FONT.DAT` text, textbox |
| `crates/audio` | WAV decode/playback + MIDI file player/synth behind a backend trait; native and web backends live in the apps |
| `apps/macos` | `winit` + `softbuffer` window (the game renders into a framebuffer), keyboard/mouse mapping, native audio, `.app` bundle script + icon |
| `apps/web` | `wasm-bindgen` + `web-sys` canvas + Web Audio, Win95-style shell page; `wasm-pack build --target web` → `dist/web/` |
| `tools/reference` | `fetch.sh`, `build.sh` (headless), `patches/`, the reference scenario-runner CLI |
| `tests/scenarios` | Shared declarative scenarios (JSON) used by both implementations |
| `tests/golden` | Reference traces (JSONL, compacted) — the baseline |

## Test strategy (the baseline)

1. **Data dump** — parse `PINBALL.DAT` → dump the table graph (components, edges, sprites, sounds, z-order) to JSON. Rust must produce an identical dump.
2. **Component tests** — place the ball, set velocity, step N ticks: flipper angle/impulse curves, bumper kicks, plunger, one-way gates, spinner, drop targets, kickouts, multiball.
3. **Full-game replays** — scripted inputs (plunge power at tick t, flips, nudges) compared tick by tick: ball x/y/vx/vy, flipper angles, every component's state/messages, score, ball number, textbox messages, sound events.
4. **Differential fuzz** — random input scripts run against both; first divergent tick pinpoints bugs.
5. **Rendering** — pixel diff vs the reference renderer on golden frames.

## Phases and acceptance gates

**P0 — Baseline & scaffolding.** Reference builds headless; trace hook dumps per-tick state; table-graph dump produced; Rust workspace builds native **and** `wasm32-unknown-unknown`; CI (fmt, clippy, test, build). *Gate:* ≥10 golden scenarios recorded; `sc-trace compare` self-test (identical → 0 diffs; perturbed → reports the tick).

**P1 — Core physics.** DAT parse → identical table dump; ball motion and edge collisions; plunge + free-play scenarios match within eps. *Gate:* all P0 "no-input" scenarios match through drain; drain tick within ±1.

**P2 — Components & input.** Flippers, bumpers, plunger, targets, kickouts, rollovers, gates, spinner. *Gate:* all scripted flip scenarios match; score sequence identical.

**P3 — Rules.** `control.cpp`: missions, ranks, bonus, multiball, high scores, new-game flow, textbox. *Gate:* multi-ball traces match score/ball/message sequences; ≥200 fuzz scenarios with ≥95 % identical outcomes and every divergence explained.

**P4 — Presentation.** Graphics, audio (WAV + MIDI music), macOS `.app` (launches with `open`), web build (loads, playable). *Gate:* pixel diff ≤0.5 % on 50 golden frames; Playwright test: F2 → launch → flip → score > 0.

**P5 — Delivery.** GitHub release with the `.app`; `dist/web/`; PR to the `sites` monorepo for `pinball.wmatos.dev` (deployment done by the coordinator).

## Conventions

- `f32` only in `core`; fixed-step simulation from the shell; no `HashMap` iteration order in traces (use `Vec`/`BTreeMap` in reference order).
- Commit `Cargo.lock`; pin `wasm-bindgen` to the CLI version on the machine (`0.2.104`); `wasm-pack 0.13`.
- License headers on every file; attribution kept (see `NOTICE.md`); **never commit game data** (`game_files/` is git-ignored).
