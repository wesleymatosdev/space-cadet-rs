// SPDX-License-Identifier: MIT
//! `sc-runner` — Rust scenario runner CLI: reads a declarative scenario
//! JSON (tests/scenarios/*.json), drives the core simulation fixed-step and
//! writes a JSONL trace in the documented schema
//! (tools/reference/TRACE_SCHEMA.md). The output compares against the
//! reference golden traces via `sc-trace compare`.

use std::path::Path;
use std::process::ExitCode;

use space_cadet_trace::runner::{run_scenario, RunnerError};

const USAGE: &str = "\
usage: sc-runner --scenario <file.json> --out <trace.jsonl> [--game-files <dir>]

Drives the Rust core through a declarative scenario and writes a JSONL trace
comparable with the reference golden traces (sc-trace compare).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut scenario_path = None;
    let mut out_path = None;
    let mut game_files =
        std::env::var("SCP_GAME_FILES").unwrap_or_else(|_| "game_files/game_resources".to_owned());
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--scenario" if i + 1 < args.len() => {
                scenario_path = Some(args[i + 1].clone());
                i += 1;
            }
            "--out" if i + 1 < args.len() => {
                out_path = Some(args[i + 1].clone());
                i += 1;
            }
            "--game-files" if i + 1 < args.len() => {
                game_files = args[i + 1].clone();
                i += 1;
            }
            other => {
                eprintln!("{USAGE}\n\nerror: unknown argument {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let (Some(scenario_path), Some(out_path)) = (scenario_path, out_path) else {
        eprintln!("{USAGE}\n\nerror: --scenario and --out are required");
        return ExitCode::from(2);
    };

    let name = std::path::Path::new(&scenario_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scenario")
        .to_owned();
    match run_scenario(Path::new(&scenario_path), &game_files) {
        Ok(trace) => {
            if let Err(e) = std::fs::write(&out_path, trace) {
                eprintln!("error: cannot write {out_path:?}: {e}");
                return ExitCode::from(2);
            }
            println!("scenario {name} -> {out_path}");
            ExitCode::SUCCESS
        }
        Err(RunnerError(m)) => {
            eprintln!("{USAGE}\n\nerror: {m}");
            ExitCode::from(2)
        }
    }
}
