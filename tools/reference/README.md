# Reference tooling

Tooling around the behavioral oracle: the decompiled C++ reference
(k4zmu2a/SpaceCadetPinball) at a pinned commit, built headlessly, instrumented
for test-only tracing, plus tools to dump and replay against it.

The reference sources themselves are **never modified by hand**. All
instrumentation lives in `patches/` and is applied to the checkout by
`build.sh` (via `patches/apply.py`). The only gameplay-adjacent change is a
single observation-only call in `loader::play_sound` that records sound ids
for the trace; it does not alter simulation behavior.

## Layout

- `fetch.sh` — clones the reference at the pinned commit into `reference/`
  (git-ignored) and verifies the commit.
- `build.sh` — applies patches, configures CMake and builds the two test
  binaries into `bin/` with `SDL_VIDEODRIVER=dummy` / `SDL_AUDIODRIVER=dummy`
  and no audio output. Game data is taken from `SCP_GAME_FILES`
  (default: `<repo>/game_files/game_resources`).
- `patches/` — test-only sources copied into the reference tree
  (`trace_hook.h/cpp`, `scenario_runner.cpp`, `table_dump.cpp`) plus the
  anchored edits (`apply.py`).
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
pins the two test tool targets to arm64 (`OSX_ARCHITECTURES`) without
touching the game target. The CMake runtime output goes to
`reference/bin/`; `build.sh` copies the binaries to `bin/` (rm before cp:
macOS kills binaries whose signed pages are overwritten in place).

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
`TRACE_SCHEMA.md` for the output format and the determinism caveats
(libc `rand()` in gameplay, `time_ticks` accumulation, plunger release
window).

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
