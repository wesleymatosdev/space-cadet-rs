# Trace Schema (v1)

The reference scenario runner (`tools/reference/bin/sc-runner`) writes JSON
Lines: line 1 is a header object, every following line is one tick. The Rust
side (`crates/trace`) parses this format generically; new fields may be added,
but the envelope below is fixed.

All floats are written as decimal text with 9 significant digits (`printf
"%.9g"`), which round-trips f32 exactly. All arrays are ordered deterministically;
nothing in the output depends on hash-map iteration order.

## Header (line 1)

```json
{"t":"header","v":1,"scenario":"<name>","scenario_hash":"<16 hex digits>","rng_seed":<int>,"dt_ms":<float>,"dat":"<DAT file name>","components":[{"type":"<class>","group":<int>,"name":"<string>"}...]}
```

- `t` — literal `"header"`.
- `v` — schema version, `1`.
- `scenario` — the `name` field of the scenario JSON that produced the trace.
- `scenario_hash` — FNV-1a 64 of the exact scenario file bytes (16 hex
  digits). Compare against the hash of `tests/scenarios/<name>.json` to
  verify a golden trace was recorded from the current scenario content.
- `rng_seed` — the seed passed to `test_rand::Seed` before game setup (see
  the determinism notes below); `1` when the scenario has no `rng_seed`
  field.
- `dt_ms` — the fixed step passed to `pb::frame` each tick, in milliseconds.
- `dat` — the game data file the reference selected (`PINBALL.DAT` here).
- `components` — the component registry, in `MainTable->ComponentList` order
  (the order in which the reference constructs components from
  `table_objects`). Each entry: stable C++ class name (`type`, from a
  fixed most-derived-first `dynamic_cast` chain), `group` (DAT group index or
  `-1`), `name` (DAT group name, `""` if none). Tick lines reference
  components by their index in this array (as a string key).

## Tick lines

```json
{"t":"tick","n":<int>,"dt_ms":<float>,"tticks":<int>,"score":<int>,"ball":<int>,
 "balls":[...],"flippers":[...],"info_msg":"<string>","miss_msg":"<string>",
 "snd":[...],"components":{...}}
```

- `t` — literal `"tick"`.
- `n` — tick number, starting at 1. Tick N is the state dumped **after**
  `pb::frame(dt_ms)` for tick N.
- `dt_ms` — the step that was passed to `pb::frame` for this tick.
- `tticks` — `pb::time_ticks` after the frame (the game's integer
  millisecond clock, accumulated from the fractional steps). The Rust port
  must reproduce this accumulation exactly.
- `score` — `MainTable->CurScore` (current player's score).
- `ball` — `MainTable->BallCount` (remaining balls incl. the one in play for
  the current player; 3 at game start, decremented per drain).
- `balls` — one object per entry of `MainTable->BallList`, in list order:
  - `x`, `y`, `z` — `ball->Position` (game units, table coordinate space).
  - `vx`, `vy` — `ball->Direction.X * ball->Speed` and likewise for Y
    (the velocity vector; `Direction` is the unit direction and `Speed`
    its magnitude).
  - `speed` — `ball->Speed`.
  - `flags` — bit mask: bit 0 `ActiveFlag`, bit 1 `HasGroupFlag`
    (ball captured by a hole/ramp/kickout), bit 2 `CollisionComp != null`.
- `flippers` — one object per entry of `MainTable->FlipperList`, in list
  order (left flipper first, then right):
  - `angle` — `FlipperEdge->CurrentAngle` (0 = rest, `AngleMax` = fully
    extended).
  - `angvel` — `FlipperEdge->MoveSpeed` while the flipper is moving
    (`FlipperFlag != TFlipperNull`), else `0`. Extend speed is positive,
    retract speed negative.
  - `state` — `FlipperEdge->FlipperFlag` as int: `0` idle, `1` extending,
    `2` retracting.
- `info_msg` — current text of the info textbox (`pb::InfoTextBox`), `""`
  when empty.
- `miss_msg` — current text of the mission textbox (`pb::MissTextBox`), `""`
  when empty.
- `snd` — loader sound indices played during this tick (`loader::play_sound`
  calls observed between the previous tick dump and this one), in play order.
  These are indices into the loaded sound list, not DAT group indices; the
  table dump maps them (`sounds` section).
- `components` — state changes since the previous tick. Keys are component
  indices (as decimal strings, registry order). Each value contains only the
  changed fields:
  - `mf` — `MessageField`
  - `af` — `ActiveFlag` (0/1)
  - TLight only: `on` (LightOnFlag), `fl` (FlasherOnFlag), `lbi`
    (LightOnBmpIndex)
  - TBumper only: `bbi` (BmpIndex)
  - TFlagSpinner only: `sp` (Speed), `sd` (SpinDirection), `sbi` (BmpIndex)
  - THole only: `bc` (BallCapturedFlag), `b2` (BallCapturedSecondStage)
  - TKickout only: `kbc` (BallCaputeredFlag — sic, upstream spelling)
  - TKickback only: `ka` (KickActiveFlag)
  - TPlunger only: `bo` (Boost), `pbf` (PullbackStartedFlag)
  - TLightGroup/TLightBargraph only: `mf2` (MessageField2 as int)
  - A component created mid-run (e.g. a ball added for multiball) appears
    with `"new":1` plus its registry fields (`type`, `group`, `name`) and
    current state.

## Determinism notes (important for the port)

- **Gameplay randomness comes from the test RNG, not the host libc.** The
  stock reference consumes unseeded host libc `rand()` in gameplay paths
  (`RandFloat()` in `pch.h` and four raw `rand()` sites in `TLightGroup.cpp`);
  that sequence differs per platform, so the test instrumentation (applied by
  `tools/reference/build.sh` via `patches/apply.py`) replaces every call with
  a fixed-seed, machine-independent generator defined in
  `patches/test_rand.h`:
  - **Algorithm** (classic ANSI C suggested standard, K&R-style LCG):
    - state: unsigned 32-bit
    - step: `state = state * 1103515245 + 12345` (mod 2^32)
    - output: `Rand() = (state >> 16) & 0x7fff` — range `[0, 32767]`
  - **Seed**: `1` by default; a scenario may pin a different sequence with an
    optional top-level integer field `"rng_seed"` (accepted range
    `[0, 2^32)`). The runner seeds before any game setup and records the
    effective seed in the trace header (`rng_seed`).
  - **Call-site replacement policy** (consumers keep their original call
    shapes; `rand()%N` and `rand()/RAND_MAX` patterns are preserved):
    - `pch.h` `RandFloat()` body → `test_rand::Rand() /
      static_cast<double>(test_rand::kRandMax)` — covers every `RandFloat()`
      consumer: `TBall::throw_ball` (kickouts, sinks, plunger launch kick),
      `TPlunger::Collision`, `TTableLayer::FieldEffect` (per-step gravity
      noise), `TLightGroup` animations, `TDemo` flip scheduling and the
      `pb.cpp` cheat path.
    - `TLightGroup.cpp` raw `rand()` sites (lines 164, 181, 198, 224 at the
      pinned commit) → `test_rand::Rand()`, e.g. `rand() % 100` becomes
      `test_rand::Rand() % 100`.
  - **The Rust port must replicate this exact LCG** (same constants, mask,
    shift, and default seed) to reproduce these traces. The sequence no
    longer depends on the host libc at all.
- The fractional `dt_ms` accumulation into integer `pb::time_ticks`
  (`dtMilliSec += time_ticks_remainder; time_ticks += floor(dtMilliSec);
  remainder = dtMilliSec - floor(...)`) must be replicated exactly, since all
  timers fire off `time_ticks`.
- The plunger launch kick only applies when a ball–plunger-face collision
  occurs within the 25 ms release window (`PullbackDelay`). At rest the ball
  micro-bounces on the face on a deterministic cadence (~4 ticks at
  dt 16.666 ms), so scripted plunger releases are phase-aligned to those
  collision ticks in the scenario files.
