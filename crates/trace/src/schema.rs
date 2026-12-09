// SPDX-License-Identifier: MIT
//! Trace file schema: JSON Lines — header first, one object per tick.

use serde::{Deserialize, Serialize};

/// Format version written by [`crate::TraceWriter`].
pub const FORMAT_VERSION: u64 = 1;

/// Value of the `"t"` field on the header line.
pub const HEADER_TYPE: &str = "header";

/// Value of the `"t"` field on tick lines.
pub const TICK_TYPE: &str = "tick";

/// One entry of the header `components` registry: the component list in the
/// order the reference constructs them (see tools/reference/TRACE_SCHEMA.md).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceComponent {
    /// Stable C++ class name (from a fixed most-derived-first
    /// `dynamic_cast` chain).
    #[serde(rename = "type")]
    pub kind: String,
    /// DAT group index, or `-1` when the component has no DAT group.
    pub group: i64,
    /// DAT group name, `""` when none.
    pub name: String,
}

/// Typed view of the mandatory header line:
/// `{"t":"header","v":1,"scenario":"...","scenario_hash":"...","dt_ms":<float>,
/// "dat":"...","components":[...]}`.
///
/// `scenario_hash`, `dat` and `components` are part of the documented
/// envelope (tools/reference/TRACE_SCHEMA.md) but are optional in this type:
/// a minimal trace can omit them, while a full reference-produced trace
/// carries the FNV-1a 64 hash of the scenario file bytes, the game data file
/// and the component registry. Producers use this to write the header; the
/// comparator compares headers generically (as plain JSON), so unknown extra
/// header fields are fine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceHeader {
    pub t: String,
    pub v: u64,
    pub scenario: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario_hash: Option<String>,
    pub dt_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dat: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<TraceComponent>,
}

impl TraceHeader {
    /// A minimal header with the envelope fields (`t`, `v`) set to the
    /// schema constants. Fill the optional fields directly when producing
    /// a full reference-shaped trace.
    pub fn new(scenario: &str, dt_ms: f64) -> Self {
        Self {
            t: HEADER_TYPE.to_owned(),
            v: FORMAT_VERSION,
            scenario: scenario.to_owned(),
            scenario_hash: None,
            dt_ms,
            dat: None,
            components: Vec::new(),
        }
    }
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
