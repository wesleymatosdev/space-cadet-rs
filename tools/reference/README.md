# Reference tooling

Tooling around the behavioral oracle: the decompiled C++ reference
(k4zmu2a/SpaceCadetPinball) at a pinned commit, built headlessly, instrumented
for test-only tracing, plus tools to dump and replay against it.

The reference sources themselves are **never modified by hand**. All
instrumentation lives in `patches/` and is applied to the checkout by
`build.sh` (via `patches/apply.py`). Two gameplay-adjacent changes exist:

- a single observation-only call in `loader::play_sound` that records sound
  ids for the trace; it does not alter simulation behavior;
- the **test RNG**: every gameplay `rand()` consumer is rewired to a
  fixed-seed, machine-independent generator (`patches/test_rand.h`), so
  traces are reproducible on any machine instead of depending on the host
  libc's `rand()` sequence. See `TRACE_SCHEMA.md` for the exact algorithm
  and the call-site list. Each patch step is marker-guarded: re-running
  `apply.py` skips already-applied edits, and a tree patched by an older
  `apply.py` version is rejected loudly instead of being patched twice.

## Layout

- `fetch.sh` — clones the reference at the pinned commit into `reference/`
  (git-ignored) and verifies the commit.
- `build.sh` — applies patches, configures CMake and builds the two test
  binaries into `bin/` with `SDL_VIDEODRIVER=dummy` / `SDL_AUDIODRIVER=dummy`
  and no audio output. Game data is taken from `SCP_GAME_FILES`
  (default: `<repo>/game_files/game_resources`).
- `patches/` — test-only sources copied into the reference tree
  (`trace_hook.h/cpp`, `scenario_runner.cpp`, `table_dump.cpp`,
  `test_rand.h`) plus the anchored edits (`apply.py`).
- `bin/` — `sc-runner`, `sc-table-dump`.
- `TRACE_SCHEMA.md` — the trace format contract.
- `reference/`, `build/` — working directories (git-ignored).

## Prerequisites

- CMake >= 3.16, clang (Xcode CLT), SDL2 (sdl2-compat on this machine),
  SDL2_mixer (`brew install sdl2_mixer`).
- Game data at `game_files/game_resources/` (git-ignored, never committed).

## Usage

```sh
tools/reference/fetch.sh
SDL_VIDEODRIVER=dummy tools/reference/build.sh
```

Build notes: the reference's CMakeLists targets both arm64 and x86_64 on
Apple, but the locally installed SDL libraries are arm64-only, so the patch
pins every target to arm64 (`OSX_ARCHITECTURES`) — the x86_64 slice cannot
link (undefined SDL symbols). The game target also compiles
`trace_hook.cpp` (the patched `loader.cpp` references it); the hook is
inert there — every entry point no-ops unless `trace_hook::Init` opens the
output file, and only the test tools' mains call it, so plain
`cmake --build` (all targets) keeps working on a patched tree. The CMake
runtime output goes to `reference/bin/`; `build.sh` copies the binaries to
`bin/` (rm before cp: macOS kills binaries whose signed pages were
overwritten in place).

### Scenario runner

```sh
bin/sc-runner --scenario tests/scenarios/<name>.json --out <trace.jsonl> \
              [--game-files <dir>]
```

Runs the game exactly like `winmain` does (SDL window + software renderer
under the dummy video driver, ImGui context, `options::InitPrimary` defaults:
1 player, music off, no audio device), then executes a fixed-step loop:
for each tick, apply the scripted inputs, call `pb::frame(dt_ms)`, dump one
trace line. It never writes a high-score file (it skips `pb::uninit`).

Scenario JSON:

```json
{
  "name": "plunge-full",
  "dt_ms": 16.666,
  "ticks": 3000,
  "inputs": [
    {"tick": 500, "event": "plunger_down"},
    {"tick": 702, "event": "plunger_up"}
  ]
}
```

Optional top-level field: `"rng_seed"` — integer in `[0, 2^32)` pinning the
test-RNG sequence for this scenario (default seed `1` when absent; the
effective seed is recorded in the trace header). Intended for fuzz scenarios
that need reproducible divergent sequences; the golden scenarios all use the
default.

Events (mapped to the default keyboard bindings from `options.cpp`, sent
through `pb::InputDown` / `pb::InputUp`):

| event              | key          | note                          |
|--------------------|--------------|-------------------------------|
| `left_flipper_down/up`  | `Z`      |                               |
| `right_flipper_down/up` | `/`      |                               |
| `plunger_down/up`  | Space        | hold to charge the plunger    |
| `plunger_fire`     | —            | `pb::launch_ball()` (full-power launch) |
| `nudge_left_down/up` | `X`        |                               |
| `nudge_right_down/up` | `.`       |                               |
| `nudge_up_down/up` | Up arrow     |                               |

Inputs with `tick == N` are applied immediately before tick N's
`pb::frame`. The runner validates the inputs array and refuses to run on
violations (loud error, exit 1): every input tick must be within
`[1, ticks]` and ticks must be non-decreasing, because the apply cursor
only moves forward and an unsorted array would silently strand later
events. The trace header records a FNV-1a hash of the scenario file
(`scenario_hash`) so an edited-but-unrenamed scenario can't silently
orphan a golden trace recorded from different content. See
`TRACE_SCHEMA.md` for the output format and the determinism notes (the
fixed-seed test RNG that replaces host libc `rand()` in gameplay,
`time_ticks` accumulation, plunger release window).

### Plunger release timing (why scripted plunges need phase-aligned ticks)

The release kick only reaches the ball when a ball–plunger-face collision
lands inside the 25 ms `PullbackDelay` window that opens on release. At
rest the ball micro-bounces on the face on a deterministic cadence: at
`dt_ms` 16.666 the face contacts land on ticks ≡ 3 (mod 4) (e.g. 503,
507, 511), so a release at tick ≡ 2 or 3 (mod 4) catches one and a
release at ≡ 0 or 1 misses. Kick strength is set by the hold length
(Boost grows ~1 per 2 ticks held); a 2-tick hold kicks with speed ≈ 2 —
not enough to leave the plunger lane no matter the phase.

Two scenarios pin this behavior from both sides:

- `plunge-min` — minimum-power launch: pull at tick 500, release at 526
  (phase-aligned, ~26-tick hold → kick speed ≈ 15). The ball leaves the
  plunger lane, takes the 15000-point rollover at tick 641, drains and
  re-deploys; final score 15000.
- `plunge-nokick` — negative control: release at tick 504, deliberately
  between two face contacts, so the window expires with no collision and
  the ball is never kicked (trace shows only the plunger pull/release
  sounds, speed stays at micro-bounce level, score 0). This keeps the
  no-kick path covered explicitly.

### Table-graph dump

```sh
bin/sc-table-dump --out table.json [--game-files <dir>]
```

Parses the DAT with the reference's own `partman`/`loader` and writes stable,
deterministic JSON: the parsed DAT groups (`dat`, including FNV-1a hashes for
pixel/palette data instead of raw bytes), the loaded sound list (`sounds`,
derived exactly like `loader::loadfrom`), per-component sprite and z-order
bindings (`sprites`), collision edges (`edges`, lines/circles with geometry,
flipper edges with speeds and angles), the component list
(`components`), and table constants (`table`). This dump is the P1 baseline:
the Rust DAT loader must produce an identical file.
