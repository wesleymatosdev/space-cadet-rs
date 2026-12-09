// SPDX-License-Identifier: MIT
//! End-to-end self-tests for `sc-trace compare`: exit codes and the reported
//! location (file line, tick number, JSON path) for each divergence class.

use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_sc-trace");

/// Three ticks of made-up payload (the compare is game-agnostic, so any
/// shape works).
fn base_trace() -> Vec<String> {
    vec![
        r#"{"t":"header","v":1,"scenario":"self-test","dt_ms":16.666}"#.to_owned(),
        r#"{"t":"tick","n":0,"ball":{"x":100.0,"y":200.0},"score":0}"#.to_owned(),
        r#"{"t":"tick","n":1,"ball":{"x":102.5,"y":199.2},"score":0}"#.to_owned(),
        r#"{"t":"tick","n":2,"ball":{"x":105.1,"y":197.8},"score":10}"#.to_owned(),
    ]
}

fn write_temp(name: &str, lines: &[String]) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "sc-trace-selftest-{}-{name}.jsonl",
        std::process::id()
    ));
    std::fs::write(&path, lines.join("\n") + "\n").expect("write temp trace");
    path
}

fn run_compare(a: &PathBuf, b: &PathBuf, extra: &[&str]) -> Output {
    Command::new(BIN)
        .arg("compare")
        .arg(a)
        .arg(b)
        .args(extra)
        .output()
        .expect("run sc-trace binary")
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn identical_files_exit_0() {
    let a = write_temp("identical-a", &base_trace());
    let b = write_temp("identical-b", &base_trace());
    let out = run_compare(&a, &b, &[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout_of(&out).contains("OK"),
        "stdout: {}",
        stdout_of(&out)
    );
}

#[test]
fn float_divergence_reports_line_tick_and_path() {
    let mut b = base_trace();
    // Tick n=1 sits on file line 3; move ball.x far beyond eps.
    b[2] = r#"{"t":"tick","n":1,"ball":{"x":103.5,"y":199.2},"score":0}"#.to_owned();
    let b = write_temp("perturbed", &b);
    let a = write_temp("perturbed-base", &base_trace());

    let out = run_compare(&a, &b, &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = stdout_of(&out);
    assert!(stdout.contains("line 3"), "stdout: {stdout}");
    assert!(stdout.contains("tick 1"), "stdout: {stdout}");
    assert!(stdout.contains("$.ball.x"), "stdout: {stdout}");
    assert!(stdout.contains("102.5"), "stdout: {stdout}");
    assert!(stdout.contains("103.5"), "stdout: {stdout}");
}

#[test]
fn blank_lines_do_not_misalign_context_lookup() {
    // A blank line shifts B's physical line numbers (the reader skips blank
    // lines but keeps counting), so each side must report its own line.
    let mut b = base_trace();
    b.insert(1, String::new()); // tick n=1 now sits on line 4 in B
    b[3] = r#"{"t":"tick","n":1,"ball":{"x":103.5,"y":199.2},"score":0}"#.to_owned();
    let b = write_temp("blank-lines", &b);
    let a = write_temp("blank-lines-base", &base_trace());

    let out = run_compare(&a, &b, &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = stdout_of(&out);
    assert!(stdout.contains("context A line 3"), "stdout: {stdout}");
    assert!(stdout.contains("context B line 4"), "stdout: {stdout}");
    assert!(stdout.contains("$.ball.x"), "stdout: {stdout}");
}

#[test]
fn deleted_tick_is_reported_as_missing() {
    let mut b = base_trace();
    b.remove(2); // drop tick n=1
    let b = write_temp("deleted-tick", &b);
    let a = write_temp("deleted-tick-base", &base_trace());

    let out = run_compare(&a, &b, &[]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = stdout_of(&out);
    assert!(stdout.contains("missing in file B"), "stdout: {stdout}");
    assert!(stdout.contains("tick 1"), "stdout: {stdout}");
    assert!(stdout.contains("line 3"), "stdout: {stdout}");
}

#[test]
fn eps_boundary_within_passes_beyond_fails() {
    // Base value 5000.0 on tick n=1. Perturb by 0.4 (rel 8e-5, inside 1e-4)
    // and by 0.6 (rel 1.2e-4, outside).
    let with_value = |x: &str| {
        vec![
            r#"{"t":"header","v":1,"scenario":"eps","dt_ms":16.666}"#.to_owned(),
            r#"{"t":"tick","n":0,"ball":{"x":100.0}}"#.to_owned(),
            format!(r#"{{"t":"tick","n":1,"ball":{{"x":{x}}}}}"#),
        ]
    };
    let a = write_temp("eps-base", &with_value("5000.0"));
    let within = write_temp("eps-within", &with_value("5000.4"));
    let beyond = write_temp("eps-beyond", &with_value("5000.6"));

    let out = run_compare(&a, &within, &[]);
    assert_eq!(out.status.code(), Some(0), "stdout: {}", stdout_of(&out));

    let out = run_compare(&a, &beyond, &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stdout_of(&out).contains("$.ball.x"),
        "stdout: {}",
        stdout_of(&out)
    );

    // The flag shifts the boundary: with --eps 5e-5 the 0.4 diff now fails.
    let out = run_compare(&a, &within, &["--eps", "5e-5"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn format_and_io_errors_exit_2() {
    let no_header = write_temp(
        "no-header",
        &[r#"{"t":"tick","n":0,"ball":{"x":1.0}}"#.to_owned()],
    );
    let a = write_temp("err-base", &base_trace());
    let out = run_compare(&no_header, &a, &[]);
    assert_eq!(out.status.code(), Some(2));

    let missing = std::env::temp_dir().join("sc-trace-selftest-does-not-exist.jsonl");
    let out = run_compare(&missing, &a, &[]);
    assert_eq!(out.status.code(), Some(2));

    // Bad usage also exits 2.
    let out = Command::new(BIN).output().expect("run sc-trace");
    assert_eq!(out.status.code(), Some(2));
}
