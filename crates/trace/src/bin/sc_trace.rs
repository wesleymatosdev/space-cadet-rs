// SPDX-License-Identifier: MIT
//! `sc-trace` — compare two JSON Lines traces (reference vs port).
//!
//! Exit codes: 0 = identical within eps, 1 = differences, 2 = usage/IO/format
//! error.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use space_cadet_trace::compare::{
    compare_files, CompareOptions, CompareOutcome, Finding, WhichFile, DEFAULT_EPS,
};
use space_cadet_trace::reader::TraceError;

const USAGE: &str = "\
usage:
  sc-trace compare <a.jsonl> <b.jsonl> [--eps <eps>]

Compare two JSON Lines traces (line 1 header, then one tick object per line).
Floats are compared with relative tolerance eps (default 1e-4); integers,
strings and booleans are exact. The first divergence is reported with file
line number, tick number, JSON path and both values.

Exit codes: 0 = identical within eps, 1 = differences, 2 = usage/IO/format error.";

/// Raw material for printing a finding (offending lines and line counts).
struct ReportContext {
    raw_a: Option<String>,
    raw_b: Option<String>,
    lines_a: usize,
    lines_b: usize,
}

enum CliError {
    Usage(String),
    Trace(TraceError),
    /// Boxed so `Result<(), CliError>` stays small (clippy result_large_err).
    Mismatch(Box<Finding>, ReportContext),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage(message)) => {
            eprintln!("{USAGE}\n\nerror: {message}");
            ExitCode::from(2)
        }
        Err(CliError::Trace(e)) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
        Err(CliError::Mismatch(finding, context)) => {
            print_finding(&finding, &context);
            ExitCode::from(1)
        }
    }
}

fn run(args: &[String]) -> Result<(), CliError> {
    match args.first().map(String::as_str) {
        Some("compare") => {}
        Some(other) => return Err(CliError::Usage(format!("unknown command \"{other}\""))),
        None => return Err(CliError::Usage("missing command".to_owned())),
    }

    let mut positional = Vec::new();
    let mut eps = DEFAULT_EPS;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--eps" => {
                idx += 1;
                let raw = args
                    .get(idx)
                    .ok_or_else(|| CliError::Usage("--eps needs a value".to_owned()))?;
                eps = raw
                    .parse::<f64>()
                    .map_err(|_| CliError::Usage(format!("invalid --eps value \"{raw}\"")))?;
                if !eps.is_finite() || eps < 0.0 {
                    return Err(CliError::Usage(format!(
                        "--eps must be a finite value >= 0, got {eps}"
                    )));
                }
            }
            other => positional.push(other.to_owned()),
        }
        idx += 1;
    }
    if positional.len() != 2 {
        return Err(CliError::Usage(format!(
            "compare needs exactly 2 files, got {}",
            positional.len()
        )));
    }
    let path_a = PathBuf::from(&positional[0]);
    let path_b = PathBuf::from(&positional[1]);

    match compare_files(&path_a, &path_b, &CompareOptions { eps }) {
        Ok(CompareOutcome::Identical) => {
            println!("OK: traces match within eps={eps}");
            Ok(())
        }
        Ok(CompareOutcome::Mismatched(finding)) => {
            let context = match &finding {
                Finding::Mismatch {
                    line_no_a,
                    line_no_b,
                    ..
                } => ReportContext {
                    raw_a: raw_line(&path_a, *line_no_a),
                    raw_b: raw_line(&path_b, *line_no_b),
                    lines_a: 0,
                    lines_b: 0,
                },
                Finding::MissingTick { .. } => {
                    let (lines_a, lines_b) = count_lines(&path_a, &path_b);
                    ReportContext {
                        raw_a: None,
                        raw_b: None,
                        lines_a,
                        lines_b,
                    }
                }
            };
            Err(CliError::Mismatch(Box::new(finding), context))
        }
        Err(e) => Err(CliError::Trace(e)),
    }
}

fn print_finding(finding: &Finding, context: &ReportContext) {
    match finding {
        Finding::Mismatch {
            line_no_a,
            line_no_b,
            tick,
            path,
            a,
            b,
        } => {
            let tick_label = tick
                .map(|t| format!(", tick {t}"))
                .unwrap_or_else(|| ", header".to_owned());
            println!(
                "MISMATCH at line {line_no_a}{line_b_label}{tick_label}, path {path}",
                line_b_label = if line_no_a == line_no_b {
                    String::new()
                } else {
                    format!(" (B: line {line_no_b})")
                }
            );
            println!("  A: {a}");
            println!("  B: {b}");
            if let Some(raw) = &context.raw_a {
                println!("  context A line {line_no_a}: {}", truncate(raw));
            }
            if let Some(raw) = &context.raw_b {
                println!("  context B line {line_no_b}: {}", truncate(raw));
            }
        }
        Finding::MissingTick {
            longer_file,
            line_no,
            tick,
        } => {
            let (present_in, missing_in) = match longer_file {
                WhichFile::A => ("A", "B"),
                WhichFile::B => ("B", "A"),
            };
            println!(
                "MISMATCH: tick {tick} is missing in file {missing_in} (present in {present_in} at line {line_no})"
            );
            println!(
                "  A has {} lines, B has {} lines",
                context.lines_a, context.lines_b
            );
        }
    }
}

fn raw_line(path: &Path, line_no: usize) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    content
        .lines()
        .nth(line_no.checked_sub(1)?)
        .map(str::trim)
        .map(str::to_owned)
}

fn count_lines(path_a: &Path, path_b: &Path) -> (usize, usize) {
    let count = |path: &Path| {
        std::fs::read_to_string(path)
            .map(|content| content.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0)
    };
    (count(path_a), count(path_b))
}

fn truncate(raw: &str) -> String {
    const MAX: usize = 160;
    if raw.len() <= MAX {
        raw.to_owned()
    } else {
        let mut cut = MAX;
        while !raw.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}…", &raw[..cut])
    }
}
