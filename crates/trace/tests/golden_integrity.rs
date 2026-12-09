// SPDX-License-Identifier: MIT
//! Golden-trace ↔ scenario integrity (P0 phase review S2).
//!
//! Each golden trace header records the scenario that produced it and the
//! FNV-1a 64 hash of the scenario file bytes, so an edited scenario cannot
//! silently orphan a golden trace recorded from different content (see
//! tools/reference/TRACE_SCHEMA.md and tools/reference/patches/trace_hook.h).
//! This test enforces that contract for every file in tests/golden/; it needs
//! no game data and runs in CI.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use space_cadet_trace::{read_trace_lines, HEADER_TYPE};

const GOLDEN_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden");
const SCENARIO_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/scenarios");

/// FNV-1a 64 of the exact scenario file bytes, matching the reference
/// implementation in tools/reference/patches/scenario_runner.cpp
/// (`scenarioHash = 0xcbf29ce484222325; hash ^= c; hash *= 0x100000001b3`).
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[test]
fn golden_traces_match_their_scenarios() {
    let mut golden_files: Vec<PathBuf> = fs::read_dir(GOLDEN_DIR)
        .expect("tests/golden must exist")
        .map(|entry| entry.expect("readable directory entry").path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("jsonl"))
        .collect();
    golden_files.sort();
    assert!(
        golden_files.len() >= 10,
        "expected the P0 golden set (10 traces), found {}",
        golden_files.len()
    );

    for path in &golden_files {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("golden file names are UTF-8")
            .to_owned();

        let lines = read_trace_lines(path).unwrap_or_else(|e| panic!("{stem}: format error: {e}"));
        let header = &lines[0].value;
        assert_eq!(
            header.get("t").and_then(Value::as_str),
            Some(HEADER_TYPE),
            "{stem}: first line is not a header"
        );

        // Header scenario must be both the file stem and the `name` field of
        // the scenario JSON.
        let scenario = header
            .get("scenario")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{stem}: header missing \"scenario\""))
            .to_owned();
        assert_eq!(
            scenario, stem,
            "{stem}: header scenario \"{scenario}\" does not match the file stem"
        );

        let scenario_path = Path::new(SCENARIO_DIR).join(format!("{scenario}.json"));
        let scenario_bytes = fs::read(&scenario_path)
            .unwrap_or_else(|e| panic!("{stem}: cannot read {scenario_path:?}: {e}"));
        let scenario_json: Value = serde_json::from_slice(&scenario_bytes)
            .unwrap_or_else(|e| panic!("{stem}: {scenario_path:?} is not valid JSON: {e}"));
        assert_eq!(
            scenario_json.get("name").and_then(Value::as_str),
            Some(stem.as_str()),
            "{stem}: scenario \"name\" field does not match the file stem"
        );

        // The hash ties the golden to the exact scenario bytes it was
        // recorded from; a mismatch means the scenario was edited after the
        // golden was recorded and the baseline is stale.
        let hash = header
            .get("scenario_hash")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{stem}: header missing \"scenario_hash\""));
        let expected_hash = format!("{:016x}", fnv1a64(&scenario_bytes));
        assert_eq!(
            hash, expected_hash,
            "{stem}: scenario_hash {hash} does not match {scenario}.json \
             (edited scenario? re-record the golden with sc-runner)"
        );

        // Tick-line count must equal the scenario's `ticks` field, and tick
        // numbers must run 1..=ticks (the reader already validated that they
        // strictly increase).
        let ticks = scenario_json
            .get("ticks")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| panic!("{stem}: scenario missing integer \"ticks\""));
        assert_eq!(
            (lines.len() - 1) as u64,
            ticks,
            "{stem}: {} tick lines but scenario says {ticks}",
            lines.len() - 1
        );
        assert_eq!(
            lines[1].value.get("n").and_then(Value::as_u64),
            Some(1),
            "{stem}: first tick is not n=1"
        );
        assert_eq!(
            lines
                .last()
                .and_then(|l| l.value.get("n"))
                .and_then(Value::as_u64),
            Some(ticks),
            "{stem}: last tick is not n={ticks}"
        );
    }
}

#[test]
fn fnv1a64_matches_reference_vectors() {
    // Standard FNV test vectors and the empty-input offset basis.
    assert_eq!(fnv1a64(b""), 0xcbf29ce484222325);
    assert_eq!(fnv1a64(b"a"), 0xaf63dc4c8601ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x85944171f73967e8);
}
