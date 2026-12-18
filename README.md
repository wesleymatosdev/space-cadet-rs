# space-cadet-rs

Rust port of **3D Pinball for Windows – Space Cadet** (Cinematronics / Maxis, 1995) — the real game, as a native macOS app and as a WASM web page, verified against the decompiled reference.

- Behavior oracle: [k4zmu2a/SpaceCadetPinball](https://github.com/k4zmu2a/SpaceCadetPinball) (MIT) — decompilation of the original `pinball.exe`.
- Every tick is compared against the reference: same ball trajectory, same scoring, same missions. See `PLAN.md`.

## Status

| Phase | Scope | State |
|---|---|---|
| P0 | Baseline harness + workspace | **done** — headless reference build + trace hook + scenario runner + table dump; 10 golden traces (`tests/golden/`), re-record byte-identical; `sc-trace compare` with self-tests; CI green; workspace builds native + wasm32 |
| P1 | Core physics | **done** — DAT loader (dump byte-identical to reference), full sim core (ball, edges, field, timers, control subset, exact LCG); 5 scenarios match within eps through full traces (4 bit-identical); dump parity + 32 tests + wasm32 green |
| P2 | Components & input | **done** — control/light layer, nudge plumbing, flipper-construction FMA parity, ramp bounds, textbox timers; all 11 scenarios tick-identical at eps 1e-4 with identical score sequences (4 f32-bit-identical end-to-end); independent review: no blockers |
| P3 | Rules / missions | — |
| P4 | Graphics, audio, Mac app, web | — |
| P5 | Release & deploy | — |

## Run

Requires the original game files in `game_files/game_resources/` (not included; see `NOTICE.md`).

```sh
cargo run --release -p sc-macos          # native app
wasm-pack build apps/web --target web --release --out-dir ../../dist/web
```

## License

MIT for the Rust code. The original game and its data files are © Cinematronics / Maxis / Microsoft; the decompilation is MIT by its authors. See `NOTICE.md`.
