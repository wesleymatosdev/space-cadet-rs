// SPDX-License-Identifier: MIT
//! The pinball table: layout, z-order and per-component wiring.
//!
//! P1/P2 build the table graph from the parsed DAT here (reference:
//! `TPinballTable`, `pb::MainTable`).

/// Placeholder table.
pub struct Table {
    /// Table display name, e.g. "Space Cadet".
    pub name: String,
}
