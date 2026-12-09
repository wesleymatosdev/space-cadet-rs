// SPDX-License-Identifier: MIT
//! Writing trace files (JSON Lines).

use std::io::{self, Write};

use serde_json::{Map, Value};

use crate::schema::{TraceHeader, FORMAT_VERSION, HEADER_TYPE, TICK_TYPE};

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

    /// Write the mandatory first line from a typed [`TraceHeader`].
    /// `TraceHeader::new` fills the envelope fields (`t`, `v`); optional
    /// fields (`scenario_hash`, `dat`, `components`) are emitted only when
    /// set, so both minimal and full reference-shaped headers serialize
    /// without filler.
    pub fn write_header(&mut self, header: &TraceHeader) -> io::Result<()> {
        if header.t != HEADER_TYPE || header.v != FORMAT_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "header must carry \"t\":\"{HEADER_TYPE}\" and \"v\":{FORMAT_VERSION} \
                     (use TraceHeader::new)"
                ),
            ));
        }
        if !header.dt_ms.is_finite() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dt_ms must be a finite number",
            ));
        }
        // Serialized through a JSON object so key order is alphabetical,
        // like every other line this writer produces.
        let value = serde_json::to_value(header)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("header: {e}")))?;
        let obj = value.as_object().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "header did not serialize to an object",
            )
        })?;
        self.write_line(&Value::Object(obj.clone()))?;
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
    use crate::schema::TraceComponent;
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
            writer
                .write_header(&TraceHeader::new("round-trip", 16.666))
                .unwrap();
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
        // Optional envelope fields stay out of a minimal header.
        assert!(lines[0].value.get("scenario_hash").is_none());
        assert!(lines[0].value.get("dat").is_none());
        assert!(lines[0].value.get("components").is_none());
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

    #[test]
    fn full_header_emits_the_documented_envelope() {
        let temp = std::env::temp_dir();
        let path = temp.join(format!("sc-trace-writer-full-{}.jsonl", std::process::id()));
        let mut header = TraceHeader::new("full", 16.666);
        header.scenario_hash = Some("0123456789abcdef".to_owned());
        header.dat = Some("PINBALL.DAT".to_owned());
        header.components = vec![TraceComponent {
            kind: "TBall".to_owned(),
            group: 108,
            name: String::new(),
        }];
        let mut writer = TraceWriter::new(std::fs::File::create(&path).unwrap());
        writer.write_header(&header).unwrap();
        writer.flush().unwrap();

        let lines = read_trace_lines(&path).expect("trace must validate");
        let h = &lines[0].value;
        assert_eq!(h["scenario_hash"], "0123456789abcdef");
        assert_eq!(h["dat"], "PINBALL.DAT");
        assert_eq!(h["components"][0]["type"], "TBall");
        assert_eq!(h["components"][0]["group"], 108);
        assert_eq!(h["components"][0]["name"], "");
        std::fs::remove_file(&path).unwrap();
    }
}
