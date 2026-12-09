// SPDX-License-Identifier: MIT
//! Embedded 3DPB message font (`pbmsg_ft`).
//!
//! The 3DPB (`PINBALL.DAT` / Windows XP) data set ships no font groups, so
//! the reference loader appends a built-in font to the parsed DAT
//! (`DatFile::Finalize` -> `AddMsgFont`, `EmbeddedData.cpp`). The compressed
//! base85 blob below is vendored verbatim from the MIT-licensed reference
//! source (`SpaceCadetPinball/EmbeddedData.cpp`, ImGui
//! `binary_to_compressed_c.cpp` format); see `NOTICE.md`.
//!
//! The decompressor is a port of the reference's vendored `stb_decompress`
//! (`imgui_draw.cpp`), including its exact error/skip semantics: a match that
//! overruns the output buffer is skipped whole (the output pointer still
//! advances), which for this particular blob leaves the last 9 bytes of the
//! buffer — part of the final glyph — unwritten. The reference then reads
//! those bytes from fresh (zero-filled) heap memory; we model them as zeros.
//! The blob's stored Adler-32 checksum also does not match the decoded
//! output; like the reference (which ignores the decompressor's failure
//! return), we keep the successfully decoded prefix, which covers everything
//! `AddMsgFont` consumes.

/// The `PB_MSGFT.bin` compressed data, base85-encoded (5380 chars).
pub const PB_MSGFT_BASE85: &str = include_str!("dat_font/pbmsg_ft_base85.txt");

/// Decoded font wire format, port of `MsgFont` (`GroupData.h`, packed):
/// `GapWidth: i16, Unknown1: i16, Height: i16, CharWidths: [u8; 128], Data`.
pub struct MsgFont {
    pub gap_width: i16,
    pub height: i16,
    pub char_widths: [u8; 128],
    pub data: Vec<u8>,
}

fn decode85_byte(c: u8) -> u32 {
    if c >= b'\\' {
        u32::from(c) - 36
    } else {
        u32::from(c) - 35
    }
}

/// Base85 decode, port of ImGui `Decode85`: 5 chars -> 4 little-endian bytes.
fn decode85(src: &[u8]) -> Vec<u8> {
    let mut dst = Vec::with_capacity(src.len() / 5 * 4);
    for chunk in src.as_chunks::<5>().0 {
        let tmp = decode85_byte(chunk[0])
            + 85 * (decode85_byte(chunk[1])
                + 85 * (decode85_byte(chunk[2])
                    + 85 * (decode85_byte(chunk[3]) + 85 * decode85_byte(chunk[4]))));
        dst.extend_from_slice(&tmp.to_le_bytes());
    }
    dst
}

fn read_be32(input: &[u8], at: usize) -> u32 {
    (u32::from(input[at]) << 24)
        + (u32::from(input[at + 1]) << 16)
        + (u32::from(input[at + 2]) << 8)
        + u32::from(input[at + 3])
}

fn read_be16(input: &[u8], at: usize) -> u32 {
    (u32::from(input[at]) << 8) + u32::from(input[at + 1])
}

/// Port of `stb_decompress` (reference `imgui_draw.cpp`).
///
/// Returns the output buffer; unwritten bytes are zero (see module docs).
/// Returns `None` if the stream header is invalid (the reference returns 0).
pub fn stb_decompress(input: &[u8]) -> Option<Vec<u8>> {
    if read_be32(input, 0) != 0x57bc_0000 {
        return None;
    }
    if read_be32(input, 4) != 0 {
        return None; // error! stream is > 4GB
    }
    let out_len = read_be32(input, 8) as usize;
    let mut output = vec![0u8; out_len];
    let mut i = 16usize;
    let mut dout = 0usize;

    // Reads a u16/u24 at `input[i + at]`; local copy of the stb__inN macros.
    let in2 = |i: usize, at: usize| -> u32 { read_be16(input, i + at) };
    let in3 = |i: usize, at: usize| -> u32 {
        (u32::from(input[i + at]) << 16) + read_be16(input, i + at + 1)
    };

    loop {
        let old_i = i;
        let v = input[i];
        if v >= 0x20 {
            if v >= 0x80 {
                let length = usize::from(v) - 0x80 + 1;
                match_from(
                    &mut output,
                    dout,
                    dout.wrapping_sub(usize::from(input[i + 1]) + 1),
                    length,
                );
                dout += length;
                i += 2;
            } else if v >= 0x40 {
                let length = usize::from(input[i + 2]) + 1;
                let off =
                    usize::try_from(in2(i, 0).wrapping_sub(0x4000).wrapping_add(1)).unwrap_or(0);
                match_from(&mut output, dout, dout.wrapping_sub(off), length);
                dout += length;
                i += 3;
            } else {
                let length = usize::from(v) - 0x20 + 1;
                lit(&mut output, dout, &input[i + 1..i + 1 + length]);
                dout += length;
                i += 1 + length;
            }
        } else if v >= 0x18 {
            let length = usize::from(input[i + 3]) + 1;
            let off =
                usize::try_from(in3(i, 0).wrapping_sub(0x18_0000).wrapping_add(1)).unwrap_or(0);
            match_from(&mut output, dout, dout.wrapping_sub(off), length);
            dout += length;
            i += 4;
        } else if v >= 0x10 {
            let length = in2(i, 3) as usize + 1;
            let off =
                usize::try_from(in3(i, 0).wrapping_sub(0x10_0000).wrapping_add(1)).unwrap_or(0);
            match_from(&mut output, dout, dout.wrapping_sub(off), length);
            dout += length;
            i += 5;
        } else if v >= 0x08 {
            let length = usize::from(in2(i, 0) as u16) - 0x0800 + 1;
            lit(&mut output, dout, &input[i + 2..i + 2 + length]);
            dout += length;
            i += 2 + length;
        } else if v == 0x07 {
            let length = in2(i, 1) as usize + 1;
            lit(&mut output, dout, &input[i + 3..i + 3 + length]);
            dout += length;
            i += 3 + length;
        } else if v == 0x06 {
            let length = usize::from(input[i + 4]) + 1;
            let off = usize::try_from(in3(i, 1).wrapping_add(1)).unwrap_or(0);
            match_from(&mut output, dout, dout.wrapping_sub(off), length);
            dout += length;
            i += 5;
        } else if v == 0x04 {
            let length = in2(i, 4) as usize + 1;
            let off = usize::try_from(in3(i, 1).wrapping_add(1)).unwrap_or(0);
            match_from(&mut output, dout, dout.wrapping_sub(off), length);
            dout += length;
            i += 6;
        }
        if i == old_i {
            // No token consumed: only the 0x05 0xfa terminator is legal here.
            // The reference checks `dout == out_len` and the Adler-32 checksum
            // and returns 0 on failure — but its caller ignores that return
            // and uses the buffer anyway, so we do the same: the decoded
            // prefix is everything `AddMsgFont` consumes. (For this blob the
            // final match token overruns and is skipped, leaving a zeroed
            // 9-byte tail that mirrors the reference's fresh-heap zeros.)
            if input[i] == 0x05 && input[i + 1] == 0xfa {
                return Some(output);
            }
            return None;
        }
    }
}

/// Port of `stb__match`: copy `length` bytes forward from `src` (relative to
/// the output start), replicating on overlap. Writes that would overrun the
/// buffer are skipped, exactly like the reference's barrier check. A source
/// before the buffer start never occurs in the vendored blob (the reference
/// treats it as a hard error); it is treated as a no-op here.
fn match_from(output: &mut [u8], dout: usize, src: usize, length: usize) {
    if dout + length > output.len() || src >= dout {
        return; // overrun barrier (reference advances dout without writing)
    }
    for k in 0..length {
        output[dout + k] = output[src + k];
    }
}

/// Port of `stb__lit`.
fn lit(output: &mut [u8], dout: usize, data: &[u8]) {
    if dout + data.len() > output.len() {
        return;
    }
    output[dout..dout + data.len()].copy_from_slice(data);
}

/// Decompresses and parses the embedded `pbmsg_ft` font.
pub fn decompressed_msg_font() -> Option<MsgFont> {
    // The vendored blob file carries no trailing newline; trim any trailing
    // whitespace defensively so a future edit can't turn the final base85
    // group into a silently dropped `chunks_exact` remainder (ImGui's
    // decoder instead reads past the NUL — undefined behavior).
    let compressed = decode85(PB_MSGFT_BASE85.trim_end().as_bytes());
    let raw = stb_decompress(&compressed)?;
    if raw.len() < 134 {
        return None;
    }
    let gap_width = i16::from_le_bytes([raw[0], raw[1]]);
    let height = i16::from_le_bytes([raw[4], raw[5]]);
    let mut char_widths = [0u8; 128];
    char_widths.copy_from_slice(&raw[6..134]);
    Some(MsgFont {
        gap_width,
        height,
        char_widths,
        data: raw[134..].to_vec(),
    })
}
