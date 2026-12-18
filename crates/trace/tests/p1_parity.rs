// SPDX-License-Identifier: MIT
//! P1 differential gate: the Rust scenario runner's traces must match the
//! reference golden traces (recorded from the patched C++ oracle) within
//! eps. Needs the original game data (`SCP_GAME_FILES`, default
//! `game_files/game_resources`); skips gracefully when it is missing, so CI
//! machines without the data still pass.

use std::path::{Path, PathBuf};

use space_cadet_trace::runner::run_scenario;
use space_cadet_trace::{compare_lines, read_trace_lines, CompareOptions, CompareOutcome};

const GOLDEN_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden");
const SCENARIO_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/scenarios");
const GAME_FILES_ENV: &str = "SCP_GAME_FILES";
const GAME_FILES_DEFAULT: &str = "game_files/game_resources";

/// Scenarios verified tick-by-tick against the golden traces: the full
/// P1+P2 set — drain, plungers, nudge, and all six flip scenarios
/// (both flippers' full extend/retract cycles and the full-power plunge
/// with its ramp ride, wall graze, ramp hole and drain sequence).
const GATED_SCENARIOS: &[&str] = &[
    "drain-no-input",
    "plunge-nokick",
    "plunge-min",
    "flip-early-left",
    "nudge-left",
    "flip-late-left",
    "flipper-flutter",
    "plunge-then-flip",
    "plunge-mid",
    "both-flippers",
    "plunge-full",
];

fn game_files_dir() -> Option<PathBuf> {
    let dir = std::env::var(GAME_FILES_ENV).unwrap_or_else(|_| GAME_FILES_DEFAULT.to_owned());
    let path = PathBuf::from(&dir);
    let has_dat = ["CADET.DAT", "PINBALL.DAT", "DEMO.DAT"]
        .iter()
        .any(|n| path.join(n).exists() || path.join(n.to_lowercase()).exists());
    has_dat.then_some(path)
}

fn compare_golden(scenario: &str, trace_text: &str) {
    let golden_path = Path::new(GOLDEN_DIR).join(format!("{scenario}.jsonl"));
    let golden = read_trace_lines(&golden_path)
        .unwrap_or_else(|e| panic!("{scenario}: golden format error: {e}"));
    let tmp = std::env::temp_dir().join(format!("p1-parity-{scenario}.jsonl"));
    std::fs::write(&tmp, trace_text).expect("write temp trace");
    let ours =
        read_trace_lines(&tmp).unwrap_or_else(|e| panic!("{scenario}: trace format error: {e}"));
    match compare_lines(&ours, &golden, &CompareOptions::default()) {
        CompareOutcome::Identical => {}
        CompareOutcome::Mismatched(finding) => {
            panic!("{scenario}: divergence: {finding:?}");
        }
    }
}

#[test]
fn p1_gate_traces_match_the_reference() {
    let Some(game_files) = game_files_dir() else {
        eprintln!(
            "skip: no game data in {GAME_FILES_DEFAULT} (set {GAME_FILES_ENV}); \
             the P1 differential gate needs the original game files"
        );
        return;
    };

    for scenario in GATED_SCENARIOS {
        let scenario_path = Path::new(SCENARIO_DIR).join(format!("{scenario}.json"));
        let trace = run_scenario(&scenario_path, game_files.to_str().unwrap())
            .unwrap_or_else(|e| panic!("{scenario}: runner error: {}", e.0));
        compare_golden(scenario, &trace);
    }
}
