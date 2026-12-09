// SPDX-License-Identifier: MIT
//! Trace schema, reader/writer and the generic comparator behind `sc-trace`.
//!
//! A trace is JSON Lines: line 1 is a header
//! `{"t":"header","v":1,"scenario":"...","scenario_hash":"...","dt_ms":<float>,
//! "dat":"...","components":[...]}` (optional fields may be omitted), then
//! one JSON object per tick starting with `{"t":"tick","n":<int>, ...}`.
//!
//! The comparator is deliberately game-agnostic: it never interprets tick
//! payload fields, it only walks JSON structure. See [`compare`] for the
//! exact matching rules and [`crate::reader`] for what counts as a format
//! error versus a content divergence.

#![forbid(unsafe_code)]

pub mod compare;
pub mod reader;
pub mod runner;
pub mod schema;
pub mod writer;

pub use compare::{compare_lines, CompareOptions, CompareOutcome, Finding, WhichFile, DEFAULT_EPS};
pub use reader::{read_trace_lines, TraceError, TraceLine};
pub use runner::run_scenario;
pub use schema::{TickRecord, TraceComponent, TraceHeader, FORMAT_VERSION, HEADER_TYPE, TICK_TYPE};
pub use writer::TraceWriter;
