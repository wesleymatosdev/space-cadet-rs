// SPDX-License-Identifier: MIT
//! Trace file schema: JSON Lines — header first, one object per tick.

use serde::{Deserialize, Serialize};

/// Format version written by [`crate::TraceWriter`].
pub const FORMAT_VERSION: u64 = 1;

/// Value of the `"t"` field on the header line.
pub const HEADER_TYPE: &str = "header";

/// Value of the `"t"` field on tick lines.
pub const TICK_TYPE: &str = "tick";

/// Typed view of the mandatory header line:
/// `{"t":"header","v":1,"scenario":"...","dt_ms":<float>}`.
///
/// Producers use this to write the header; the comparator compares headers
/// generically (as plain JSON), so unknown extra header fields are fine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceHeader {
    pub t: String,
    pub v: u64,
    pub scenario: String,
    pub dt_ms: f64,
}

/// Typed view of a tick line: `{"t":"tick","n":<int>, ...payload}`.
///
/// Payload fields are free-form (whatever the trace hook dumps) and are
/// compared generically by [`crate::compare`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickRecord {
    pub t: String,
    pub n: u64,
    #[serde(flatten)]
    pub payload: serde_json::Map<String, serde_json::Value>,
}
