// SPDX-License-Identifier: MIT
//! High-score table (loaded from the DAT / player data; P3 wires the flow).

/// One high-score entry.
pub struct HighScoreEntry {
    pub score: u64,
    pub name: String,
}
