// SPDX-License-Identifier: MIT
//! DAT file loader (`PINBALL.DAT`, `FONT.DAT`).
//!
//! P1 implements the block/record parser here, mirroring the data layout in
//! the reference (`fullscrn`/`gdrv`). The crate never touches the file
//! system: callers pass the raw bytes in and get parsed structures out.

/// Placeholder for the parsed DAT file contents.
pub struct DatFile {
    /// Raw bytes of the DAT file (owned by the caller for now).
    pub bytes: Vec<u8>,
}
