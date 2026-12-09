// SPDX-License-Identifier: MIT
//! Generic recursive comparison of two traces.
//!
//! The compare is deliberately game-agnostic: it never interprets tick
//! payload fields, only the JSON structure (the envelope `t`/`n` values are
//! compared like any other field). Rules:
//!
//! - floats: relative tolerance `eps` (default `1e-4`)
//! - integers, strings, booleans, null: exact
//! - arrays: element-wise by index
//! - objects: by key, order-independent; a key present on one side only is a
//!   mismatch
//! - one JSON number that is an integer on both sides compares exactly; as
//!   soon as either side is a float, the tolerance applies
//!
//! Ticks are aligned by their tick number `n` (the reader validates that `n`
//! is strictly increasing), so a deleted or extra tick mid-trace is reported
//! as a missing/extra tick instead of a bogus value mismatch. The first
//! divergence is reported with the file line number and tick number; if all
//! common ticks match but one file has more ticks, the first extra/missing
//! tick is reported.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::reader::{read_trace_lines, TraceLine};

/// Default relative tolerance for float comparisons.
pub const DEFAULT_EPS: f64 = 1e-4;

/// Which side of a comparison a finding belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhichFile {
    A,
    B,
}

impl WhichFile {
    /// `A`/`B`, for report labels.
    pub fn label(self) -> &'static str {
        match self {
            WhichFile::A => "A",
            WhichFile::B => "B",
        }
    }
}

/// The first difference found between two traces, or the first extra/missing
/// tick when their line counts differ.
#[derive(Debug, Clone)]
pub enum Finding {
    /// A value or structure divergence at `path`, reported with each file's
    /// own line number (they can differ when one file has blank lines that
    /// the reader skips but still counts).
    Mismatch {
        /// Line number of the divergent line in file A.
        line_no_a: usize,
        /// Line number of the divergent line in file B.
        line_no_b: usize,
        /// Tick number `n` of the line, if it is a tick line (the header has
        /// no `n`).
        tick: Option<u64>,
        /// JSON path of the divergent value, e.g. `$.ball.x`.
        path: String,
        /// Display representation of the value in file A.
        a: String,
        /// Display representation of the value in file B.
        b: String,
    },
    /// A tick present in one trace is absent from the other (traces are
    /// aligned by tick number `n`).
    MissingTick {
        /// The file that has the extra tick.
        longer_file: WhichFile,
        /// Line number of the extra tick in the longer file.
        line_no: usize,
        /// Tick number `n` of the extra tick.
        tick: u64,
    },
}

/// Options controlling the comparison.
#[derive(Debug, Clone)]
pub struct CompareOptions {
    /// Relative tolerance for float values.
    pub eps: f64,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self { eps: DEFAULT_EPS }
    }
}

/// Outcome of comparing two traces.
#[derive(Debug)]
pub enum CompareOutcome {
    /// Both traces match within `eps`.
    Identical,
    /// The first difference found.
    Mismatched(Finding),
}

/// Read both files and compare them.
pub fn compare_files(
    a: &Path,
    b: &Path,
    opts: &CompareOptions,
) -> Result<CompareOutcome, crate::reader::TraceError> {
    let lines_a = read_trace_lines(a)?;
    let lines_b = read_trace_lines(b)?;
    Ok(compare_lines(&lines_a, &lines_b, opts))
}

/// Compare two validated trace line lists (as returned by
/// [`crate::reader::read_trace_lines`], which guarantees a non-empty list
/// with a valid header first). The header lines are compared first, then
/// ticks pairwise, aligned by tick number `n`.
pub fn compare_lines(a: &[TraceLine], b: &[TraceLine], opts: &CompareOptions) -> CompareOutcome {
    debug_assert!(
        !a.is_empty() && !b.is_empty(),
        "compare_lines requires non-empty validated trace lines (read_trace_lines)"
    );
    let (header_a, header_b) = (&a[0], &b[0]);
    if let Some((repr_a, repr_b, path)) = diff("$", &header_a.value, &header_b.value, opts.eps) {
        return CompareOutcome::Mismatched(Finding::Mismatch {
            line_no_a: header_a.line_no,
            line_no_b: header_b.line_no,
            tick: None,
            path,
            a: repr_a,
            b: repr_b,
        });
    }

    let ticks_a = tick_index(&a[1..]);
    let ticks_b = tick_index(&b[1..]);
    // Merged iteration over the union of tick numbers, ascending.
    let mut keys: Vec<u64> = ticks_a.keys().chain(ticks_b.keys()).copied().collect();
    keys.sort();
    keys.dedup();
    for n in keys {
        match (ticks_a.get(&n), ticks_b.get(&n)) {
            (Some(line_a), Some(line_b)) => {
                if let Some((repr_a, repr_b, path)) =
                    diff("$", &line_a.value, &line_b.value, opts.eps)
                {
                    return CompareOutcome::Mismatched(Finding::Mismatch {
                        line_no_a: line_a.line_no,
                        line_no_b: line_b.line_no,
                        tick: Some(n),
                        path,
                        a: repr_a,
                        b: repr_b,
                    });
                }
            }
            (Some(line_a), None) => {
                return CompareOutcome::Mismatched(Finding::MissingTick {
                    longer_file: WhichFile::A,
                    line_no: line_a.line_no,
                    tick: n,
                });
            }
            (None, Some(line_b)) => {
                return CompareOutcome::Mismatched(Finding::MissingTick {
                    longer_file: WhichFile::B,
                    line_no: line_b.line_no,
                    tick: n,
                });
            }
            (None, None) => unreachable!("n came from one of the two indexes"),
        }
    }
    CompareOutcome::Identical
}

/// Index tick lines by tick number `n` (validated strictly increasing).
fn tick_index(lines: &[TraceLine]) -> BTreeMap<u64, &TraceLine> {
    lines
        .iter()
        .filter_map(|line| {
            let n = line.value.get("n").and_then(Value::as_u64)?;
            Some((n, line))
        })
        .collect()
}

/// Recursively compare two JSON values. Returns the first divergence as
/// `(repr_a, repr_b, path)`.
fn diff(path: &str, a: &Value, b: &Value, eps: f64) -> Option<(String, String, String)> {
    match (a, b) {
        (Value::Object(map_a), Value::Object(map_b)) => {
            // Union of keys in sorted order keeps the report deterministic.
            let mut keys: Vec<&String> = map_a.keys().chain(map_b.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let child = format!("{path}.{key}");
                match (map_a.get(key), map_b.get(key)) {
                    (Some(value_a), Some(value_b)) => {
                        if let Some(found) = diff(&child, value_a, value_b, eps) {
                            return Some(found);
                        }
                    }
                    (Some(value_a), None) => {
                        return Some((value_repr(value_a), "<missing>".to_owned(), child));
                    }
                    (None, Some(value_b)) => {
                        return Some(("<missing>".to_owned(), value_repr(value_b), child));
                    }
                    (None, None) => unreachable!("key came from one of the two maps"),
                }
            }
            None
        }
        (Value::Array(items_a), Value::Array(items_b)) => {
            if items_a.len() != items_b.len() {
                return Some((
                    format!("[{} items]", items_a.len()),
                    format!("[{} items]", items_b.len()),
                    path.to_owned(),
                ));
            }
            for (idx, (value_a, value_b)) in items_a.iter().zip(items_b.iter()).enumerate() {
                if let Some(found) = diff(&format!("{path}[{idx}]"), value_a, value_b, eps) {
                    return Some(found);
                }
            }
            None
        }
        (Value::Number(num_a), Value::Number(num_b)) => {
            if number_eq(num_a, num_b, eps) {
                None
            } else {
                Some((num_a.to_string(), num_b.to_string(), path.to_owned()))
            }
        }
        _ => {
            if a == b {
                None
            } else {
                Some((value_repr(a), value_repr(b), path.to_owned()))
            }
        }
    }
}

/// Exact equality for JSON numbers that are integers on both sides;
/// relative-tolerance comparison as soon as either side is a float.
fn number_eq(a: &serde_json::Number, b: &serde_json::Number, eps: f64) -> bool {
    if let (Some(int_a), Some(int_b)) = (a.as_i64(), b.as_i64()) {
        return int_a == int_b;
    }
    if let (Some(uint_a), Some(uint_b)) = (a.as_u64(), b.as_u64()) {
        return uint_a == uint_b;
    }
    match (a.as_f64(), b.as_f64()) {
        (Some(float_a), Some(float_b)) => close(float_a, float_b, eps),
        _ => false,
    }
}

/// Relative-tolerance float comparison: `|a - b| <= eps * max(|a|, |b|)`.
/// A tiny absolute floor covers denormal-scale pairs, where the relative
/// form degenerates.
fn close(a: f64, b: f64, eps: f64) -> bool {
    if a == b {
        return true;
    }
    let diff = (a - b).abs();
    let scale = a.abs().max(b.abs());
    diff <= eps * scale || diff <= eps * 1e-12
}

fn value_repr(value: &Value) -> String {
    match value {
        Value::String(s) => format!("\"{s}\""),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Number;

    fn int(n: i64) -> Number {
        Number::from(n)
    }

    fn float(n: f64) -> Number {
        Number::from_f64(n).unwrap()
    }

    #[test]
    fn floats_compare_with_relative_tolerance() {
        assert!(close(1000.0, 1000.05, 1e-4));
        assert!(!close(1000.0, 1000.2, 1e-4));
        assert!(close(0.0, 0.0, 1e-4));
        // Exact equality always passes, even outside tolerance rules.
        assert!(close(7.25, 7.25, 0.0));
    }

    #[test]
    fn integer_numbers_are_exact() {
        assert!(number_eq(&int(1000), &int(1000), 1e-4));
        assert!(!number_eq(&int(1000), &int(1001), 1e-4));
        // Once either side is a float, the tolerance applies even against an
        // integer value: 1 vs 1.000001 is within 1e-4 relative.
        assert!(number_eq(&int(1), &float(1.0 + 1e-6), 1e-4));
        assert!(!number_eq(&int(1), &float(1.1), 1e-4));
    }
}
