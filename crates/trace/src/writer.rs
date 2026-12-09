// SPDX-License-Identifier: MIT
//! Writing trace files (JSON Lines).

use std::io::{self, Write};

use serde_json::{Map, Value};

use crate::schema::{FORMAT_VERSION, HEADER_TYPE, TICK_TYPE};

/// Writes a trace as JSON Lines: one header line, then one compact JSON
/// object per tick.
///
/// Key order inside each line is alphabetical (`serde_json::Map` default),
/// so output is byte-for-byte deterministic for the same data.
pub struct TraceWriter<W: Write> {
    inner: W,
    ticks_written: u64,
    header_written: bool,
}

impl<W: Write> TraceWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            ticks_written: 0,
            header_written: false,
        }
    }

    /// Write the mandatory first line.
    pub fn write_header(&mut self, scenario: &str, dt_ms: f64) -> io::Result<()> {
        let dt_ms = serde_json::Number::from_f64(dt_ms).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "dt_ms must be a finite number")
        })?;
        let mut header = Map::new();
        header.insert("t".to_owned(), Value::String(HEADER_TYPE.to_owned()));
        header.insert("v".to_owned(), Value::from(FORMAT_VERSION));
        header.insert("scenario".to_owned(), Value::String(scenario.to_owned()));
        header.insert("dt_ms".to_owned(), Value::Number(dt_ms));
        self.write_line(&Value::Object(header))?;
        self.header_written = true;
        Ok(())
    }

    /// Write one tick line: `{"t":"tick","n":n, ...fields}`.
    pub fn write_tick(&mut self, n: u64, fields: &Map<String, Value>) -> io::Result<()> {
        if !self.header_written {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "write_header must be called before write_tick",
            ));
        }
        for reserved in ["t", "n"] {
            if fields.contains_key(reserved) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("field \"{reserved}\" is reserved for the tick envelope"),
                ));
            }
        }
        let mut line = Map::new();
        line.insert("t".to_owned(), Value::String(TICK_TYPE.to_owned()));
        line.insert("n".to_owned(), Value::from(n));
        line.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.write_line(&Value::Object(line))?;
        self.ticks_written += 1;
        Ok(())
    }

    /// Number of tick lines written so far.
    pub fn ticks_written(&self) -> u64 {
        self.ticks_written
    }

    /// Flush the underlying writer.
    pub fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }

    /// Consume the writer and return the underlying writer.
    pub fn into_inner(self) -> W {
        self.inner
    }

    fn write_line(&mut self, value: &Value) -> io::Result<()> {
        // `Value`'s Display is compact JSON, so each line is one object.
        writeln!(self.inner, "{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::read_trace_lines;
    use std::path::PathBuf;

    #[test]
    fn written_trace_round_trips_and_validates() {
        let temp = std::env::temp_dir();
        let path = temp.join(format!("sc-trace-writer-test-{}.jsonl", std::process::id()));
        let rewritten = temp.join(format!(
            "sc-trace-writer-test-{}-2.jsonl",
            std::process::id()
        ));
        let write_trace = |path: &PathBuf| {
            let mut writer = TraceWriter::new(std::fs::File::create(path).unwrap());
            writer.write_header("round-trip", 16.666).unwrap();
            let mut fields = Map::new();
            fields.insert(
                "ball".to_owned(),
                serde_json::json!({ "x": 1.5, "y": -2.0 }),
            );
            writer.write_tick(0, &fields).unwrap();
            writer.write_tick(1, &fields).unwrap();
            writer.flush().unwrap();
        };
        write_trace(&path);

        let lines = read_trace_lines(&path).expect("trace must validate");
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].value["n"], 0);
        assert_eq!(lines[2].value["n"], 1);
        assert_eq!(lines[2].value["ball"]["x"], 1.5);

        // Re-serializing the same data is byte-for-byte stable.
        write_trace(&rewritten);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            std::fs::read(&rewritten).unwrap(),
            "serialization must be deterministic"
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&rewritten).unwrap();
    }
}
