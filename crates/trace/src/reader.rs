// SPDX-License-Identifier: MIT
//! Reading and validating trace files.

use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::Value;

use crate::schema::{FORMAT_VERSION, HEADER_TYPE, TICK_TYPE};

/// One parsed, validated line of a trace file.
#[derive(Debug, Clone)]
pub struct TraceLine {
    /// 1-based line number in the file. Blank lines are skipped but still
    /// counted, so this is the real position in the file.
    pub line_no: usize,
    /// Parsed JSON object for this line.
    pub value: Value,
    /// The trimmed raw line, kept so tools can show context in reports.
    pub raw: String,
}

/// A format-level problem with a trace file, as opposed to a content
/// divergence between two otherwise valid traces.
#[derive(Debug)]
pub enum TraceError {
    /// Opening or reading the file failed.
    Io(std::io::Error),
    /// A line failed to parse as JSON.
    InvalidJson { line_no: usize, message: String },
    /// The first line is not a header object, or its format version is not
    /// supported.
    BadHeader { line_no: usize, message: String },
    /// A line after the header is not a tick object
    /// (`t == "tick"`, integer `n`).
    BadTickLine { line_no: usize, message: String },
    /// The file contains no lines at all.
    EmptyFile,
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TraceError::Io(e) => write!(f, "I/O error: {e}"),
            TraceError::InvalidJson { line_no, message } => {
                write!(f, "line {line_no}: invalid JSON ({message})")
            }
            TraceError::BadHeader { line_no, message } => {
                write!(f, "line {line_no}: bad header ({message})")
            }
            TraceError::BadTickLine { line_no, message } => {
                write!(f, "line {line_no}: bad tick line ({message})")
            }
            TraceError::EmptyFile => write!(f, "file is empty"),
        }
    }
}

impl std::error::Error for TraceError {}

/// Read a trace file, parse every non-blank line as JSON and validate the
/// structure (header first, then tick lines).
pub fn read_trace_lines(path: &Path) -> Result<Vec<TraceLine>, TraceError> {
    let file = File::open(path).map_err(TraceError::Io)?;
    let mut lines = Vec::new();
    for (idx, raw) in BufReader::new(file).lines().enumerate() {
        let line_no = idx + 1;
        let raw = raw.map_err(TraceError::Io)?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(trimmed).map_err(|e| TraceError::InvalidJson {
            line_no,
            message: e.to_string(),
        })?;
        lines.push(TraceLine {
            line_no,
            value,
            raw: trimmed.to_owned(),
        });
    }
    validate_trace(&lines)?;
    Ok(lines)
}

/// Validate in-memory trace lines: header first, then `t == "tick"` lines
/// with an integer `n`, strictly increasing so the comparator can align
/// ticks by number. Used by [`crate::compare`] and available on its own.
pub fn validate_trace(lines: &[TraceLine]) -> Result<(), TraceError> {
    let first = lines.first().ok_or(TraceError::EmptyFile)?;
    validate_header(first)?;
    let mut prev_n: Option<u64> = None;
    for line in &lines[1..] {
        validate_tick_line(line)?;
        let n = line
            .value
            .get("n")
            .and_then(Value::as_u64)
            .expect("validated as u64 above");
        if let Some(prev) = prev_n {
            if n <= prev {
                return Err(TraceError::BadTickLine {
                    line_no: line.line_no,
                    message: format!(
                        "tick numbers must be strictly increasing (found n={n} after n={prev})"
                    ),
                });
            }
        }
        prev_n = Some(n);
    }
    Ok(())
}

fn validate_header(line: &TraceLine) -> Result<(), TraceError> {
    let bad = |message: String| TraceError::BadHeader {
        line_no: line.line_no,
        message,
    };
    let obj = line
        .value
        .as_object()
        .ok_or_else(|| bad("not a JSON object".to_owned()))?;
    let t = obj
        .get("t")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("missing string field \"t\"".to_owned()))?;
    if t != HEADER_TYPE {
        return Err(bad(format!(
            "expected \"t\":\"{HEADER_TYPE}\", found \"t\":\"{t}\""
        )));
    }
    let v = obj
        .get("v")
        .and_then(Value::as_u64)
        .ok_or_else(|| bad("missing integer field \"v\"".to_owned()))?;
    if v != FORMAT_VERSION {
        return Err(bad(format!(
            "unsupported trace format version {v} (expected {FORMAT_VERSION})"
        )));
    }
    Ok(())
}

fn validate_tick_line(line: &TraceLine) -> Result<(), TraceError> {
    let bad = |message: String| TraceError::BadTickLine {
        line_no: line.line_no,
        message,
    };
    let obj = line
        .value
        .as_object()
        .ok_or_else(|| bad("not a JSON object".to_owned()))?;
    let t = obj
        .get("t")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("missing string field \"t\"".to_owned()))?;
    if t != TICK_TYPE {
        return Err(bad(format!(
            "expected \"t\":\"{TICK_TYPE}\", found \"t\":\"{t}\""
        )));
    }
    if !obj.get("n").map(Value::is_u64).unwrap_or(false) {
        return Err(bad("missing integer field \"n\"".to_owned()));
    }
    Ok(())
}
