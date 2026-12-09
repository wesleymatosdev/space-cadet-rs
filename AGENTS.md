# AGENTS.md — standing instructions for workers

You are working on a faithful Rust port of *3D Pinball for Windows – Space Cadet*. The decompiled C++ reference (k4zmu2a/SpaceCadetPinball, MIT) is the behavioral oracle. Read `PLAN.md` first.

## Ground rules

- The reference is read-only. Test-only instrumentation goes in `tools/reference/patches/` and is applied by `tools/reference/build.sh`. Never "fix" the reference.
- `game_files/` holds the original game data and is **git-ignored — never commit, copy or upload it**. Tests reference it via `SCP_GAME_FILES` (default `game_files/game_resources`); tests that need it skip gracefully when it is missing.
- Attribution: every source file starts with `// SPDX-License-Identifier: MIT` and `NOTICE.md` keeps the credits. Do not remove them.
- All user-visible text and all text you write (commits, PRs, reports) is **English**.
- Determinism: `f32` math in `core`, no `std::time`, no `HashMap` iteration order in traces.
- Proof over claims: every PR states what was run and pastes the real output (tests, compare results, pixel diffs). A passing `cargo build` is not a gate.

## Workflow

- One PR per work item, scoped to the phase allow-list in your brief. Small, reviewable diffs; `cargo fmt` + `cargo clippy -- -D warnings` clean.
- Golden traces under `tests/golden/` are the baseline: do not edit them to make a test pass. If a trace is wrong, say so in the PR with evidence from the reference.
- Use the `rust-compiler-quirks` mindset: when a trait/macro build error appears, check dependency versions first.
- Build for both targets when touching `core`: `cargo build` and `cargo build --target wasm32-unknown-unknown -p space-cadet-core`.
- If you are stuck >20 minutes on one error, stop and report in your PR instead of guessing.

## Reports

- Write your session report to `~/.ao/data/scratch/reports/space-cadet-rs/<work-item>.md` (plain text: what changed, what was run, output, open questions). Decision asks go there too.
