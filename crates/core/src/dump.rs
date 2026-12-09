// SPDX-License-Identifier: MIT
//! Table-graph dump writer, byte-compatible with the reference tool
//! `tools/reference/patches/table_dump.cpp`.
//!
//! Field names, order and formatting follow the C++ source exactly: floats
//! via `printf("%.9g")` on the f64-widened f32 value, strings escaped like
//! its `JsonString`, pixel data as FNV-1a-64 hashes (`%016llx`). The output
//! is one JSON line terminated by `\n`, returned as raw bytes so group names
//! with non-UTF-8 bytes pass through unchanged.

use crate::components::ComponentKind;
use crate::dat::{c_string, short_value, DatFile, FieldTypes};
use crate::loader::LOADER_RESOLUTION;
use crate::maths::LineType;
use crate::table::{Edge, Table};

/// FNV-1a 64 (`Fnv1a` in table_dump.cpp).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

/// Formats a float like `snprintf("%.9g", (double)v)`: up to 9 significant
/// digits, scientific notation when the exponent is < -4 or >= 9, trailing
/// zeros trimmed, exponent at least two digits with an explicit sign.
pub fn format_g9(value: f32) -> String {
    let v = f64::from(value);
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    // Non-finite values never occur in the dumped data (all floats come from
    // the DAT or f32 arithmetic that stays finite), but match printf's
    // spellings rather than panicking if one ever does (glibc: inf/-inf/
    // nan/-nan).
    if v.is_infinite() {
        return if v < 0.0 {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    if v.is_nan() {
        return if v.is_sign_negative() {
            "-nan".to_string()
        } else {
            "nan".to_string()
        };
    }
    // `{:.8e}` gives one leading digit plus 8 fraction digits = 9
    // significant digits, correctly rounded, with any carry normalized into
    // the exponent — matching glibc's correctly-rounded %.9g.
    let sci = format!("{v:.8e}");
    let (mantissa, exp_str) = sci.split_once('e').expect("scientific form");
    let exp: i32 = exp_str.parse().expect("decimal exponent");
    let neg = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(|&c| c != '-' && c != '.').collect();
    let sig = digits.trim_end_matches('0');
    let sig = if sig.is_empty() { "0" } else { sig };

    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if !(-4..9).contains(&exp) {
        out.push_str(&sig[..1]);
        if sig.len() > 1 {
            out.push('.');
            out.push_str(&sig[1..]);
        }
        out.push('e');
        let magnitude = exp.abs();
        out.push(if exp < 0 { '-' } else { '+' });
        if magnitude < 10 {
            out.push('0');
        }
        out.push_str(&magnitude.to_string());
    } else if exp >= 0 {
        let int_len = (exp + 1) as usize;
        out.push_str(&sig[..sig.len().min(int_len)]);
        if sig.len() > int_len {
            out.push('.');
            out.push_str(&sig[int_len..]);
        } else {
            for _ in 0..(int_len - sig.len()) {
                out.push('0');
            }
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exp - 1) {
            out.push('0');
        }
        out.push_str(sig);
    }
    out
}

/// Port of `JsonString`: escapes quotes, backslashes and control bytes; all
/// other bytes (including >= 0x80) pass through raw.
fn json_string(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(b'"');
    for &b in bytes {
        match b {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x00..=0x1f => {
                out.extend_from_slice(format!("\\u{b:04x}").as_bytes());
            }
            _ => out.push(b),
        }
    }
    out.push(b'"');
}

fn f32_field(value: f32, out: &mut Vec<u8>) {
    out.extend_from_slice(format_g9(value).as_bytes());
}

/// Line fields embedded inline in an edge entry (the caller closes the
/// object, like `DumpBitmap8`'s inline style).
fn line_fields(x0: f32, y0: f32, x1: f32, y1: f32, line: &LineType, out: &mut Vec<u8>) {
    out.extend_from_slice(
        format!(
            "\"x0\":{},\"y0\":{},\"x1\":{},\"y1\":{},\"min_coord\":{},\"max_coord\":{}",
            format_g9(x0),
            format_g9(y0),
            format_g9(x1),
            format_g9(y1),
            format_g9(line.min_coord),
            format_g9(line.max_coord)
        )
        .as_bytes(),
    );
}

/// Bitmap fields embedded inline in an entry object (`DumpBitmap8`).
fn bitmap_fields(dat: &DatFile, arena: u32, out: &mut Vec<u8>) {
    let bmp = &dat.bitmaps[arena as usize];
    out.extend_from_slice(
        format!(
            "\"width\":{},\"height\":{},\"x\":{},\"y\":{},\"resolution\":{},\"stride\":{},\"indexed_stride\":{}",
            bmp.width, bmp.height, bmp.x_position, bmp.y_position, bmp.resolution, bmp.stride,
            bmp.indexed_stride
        )
        .as_bytes(),
    );
    // IndexedBmpPtr is always allocated for retained bitmaps; hash over
    // IndexedStride * Height bytes.
    let hash_len = (bmp.indexed_stride * bmp.height).max(0) as usize;
    out.extend_from_slice(
        format!(
            ",\"data_hash\":\"{:016x}\"",
            fnv1a(&bmp.indexed[..hash_len])
        )
        .as_bytes(),
    );
}

/// Z-map fields embedded inline in an entry object (`DumpZMap`).
fn zmap_fields(dat: &DatFile, arena: u32, out: &mut Vec<u8>) {
    let zmap = &dat.zmaps[arena as usize];
    let byte_len = (zmap.stride * zmap.height).max(0) as usize * 2;
    let mut bytes = Vec::with_capacity(byte_len);
    for &word in zmap.data.iter().take(byte_len / 2) {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(
        format!(
            "\"width\":{},\"height\":{},\"stride\":{},\"resolution\":{},\"data_hash\":\"{:016x}\"",
            zmap.width,
            zmap.height,
            zmap.stride,
            zmap.resolution,
            fnv1a(&bytes)
        )
        .as_bytes(),
    );
}

/// Identity maps from bitmap/z-map arena index to owning group index
/// (`BuildMediaIndexMaps`: first group wins).
fn media_index_maps(dat: &DatFile) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let mut bmp_map = vec![None; dat.bitmaps.len()];
    let mut zmap_map = vec![None; dat.zmaps.len()];
    for (g, group) in dat.groups.iter().enumerate() {
        if let Some(arena) = group.bitmap_arena(LOADER_RESOLUTION) {
            if bmp_map[arena as usize].is_none() {
                bmp_map[arena as usize] = Some(g);
            }
        }
        if let Some(arena) = group.zmap_arena(LOADER_RESOLUTION) {
            if zmap_map[arena as usize].is_none() {
                zmap_map[arena as usize] = Some(g);
            }
        }
    }
    (bmp_map, zmap_map)
}

/// The dump's sound list: every `ShortValue == 202` group in group order,
/// 1-based, uncapped — exactly what the reference `DumpSounds` emits
/// (unlike [`crate::loader::Loader`], whose fixed 64-entry sound table
/// mirrors the reference *runtime* cap).
pub fn sound_groups(dat: &DatFile) -> Vec<usize> {
    let mut out = Vec::new();
    for group_index in 0..dat.groups.len() {
        let is_sound = dat
            .field(group_index, FieldTypes::ShortValue)
            .and_then(short_value)
            .is_some_and(|value| value == 202);
        if is_sound {
            out.push(group_index);
        }
    }
    out
}

/// Renders the full dump document (one JSON line + `\n`).
pub fn table_dump_json(
    dat: &DatFile,
    table: &Table,
    dat_file_name: &[u8],
    font_dat_size: Option<u64>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(512 * 1024);
    out.extend_from_slice(b"{\"dat_file\":");
    json_string(dat_file_name, &mut out);

    match font_dat_size {
        Some(size) => out.extend_from_slice(
            format!(",\"font_dat\":{{\"present\":true,\"size\":{size}}}").as_bytes(),
        ),
        None => out.extend_from_slice(b",\"font_dat\":{\"present\":false}"),
    }

    // --- dat groups --------------------------------------------------------
    out.extend_from_slice(b",\"dat\":{\"app_name\":");
    json_string(&dat.app_name, &mut out);
    out.extend_from_slice(b",\"description\":");
    json_string(&dat.description, &mut out);
    out.extend_from_slice(format!(",\"group_count\":{},\"groups\":[", dat.groups.len()).as_bytes());

    for (g, group) in dat.groups.iter().enumerate() {
        if g > 0 {
            out.push(b',');
        }
        out.extend_from_slice(format!("{{\"index\":{g},\"name\":").as_bytes());
        let empty = Vec::new();
        json_string(group.group_name.as_ref().unwrap_or(&empty), &mut out);
        out.extend_from_slice(b",\"entries\":[");
        for (e, entry) in group.entries.iter().enumerate() {
            if e > 0 {
                out.push(b',');
            }
            out.extend_from_slice(
                format!(
                    "{{\"type\":{},\"size\":{}",
                    entry.entry_type as i16, entry.field_size
                )
                .as_bytes(),
            );
            match &entry.data {
                crate::dat::EntryData::Bytes(bytes) => match entry.entry_type {
                    FieldTypes::ShortValue => {
                        let value = short_value(bytes).unwrap_or(0);
                        out.extend_from_slice(format!(",\"value\":{value}").as_bytes());
                    }
                    FieldTypes::GroupName | FieldTypes::String => {
                        out.extend_from_slice(b",\"value\":");
                        json_string(&c_string(bytes), &mut out);
                    }
                    FieldTypes::Palette => {
                        // Fnv1a(entry->Buffer, 256 * 4)
                        let len = bytes.len().min(1024);
                        out.extend_from_slice(
                            format!(",\"data_hash\":\"{:016x}\"", fnv1a(&bytes[..len])).as_bytes(),
                        );
                    }
                    FieldTypes::ShortArray => {
                        out.extend_from_slice(b",\"values\":[");
                        let count = (entry.field_size / 2).max(0) as usize;
                        for i in 0..count {
                            if i > 0 {
                                out.push(b',');
                            }
                            let v = bytes
                                .get(2 * i..2 * i + 2)
                                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                                .unwrap_or(0);
                            out.extend_from_slice(format!("{v}").as_bytes());
                        }
                        out.push(b']');
                    }
                    FieldTypes::FloatArray => {
                        out.extend_from_slice(b",\"values\":[");
                        let count = (entry.field_size / 4).max(0) as usize;
                        for i in 0..count {
                            if i > 0 {
                                out.push(b',');
                            }
                            let v = bytes
                                .get(4 * i..4 * i + 4)
                                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                                .unwrap_or(0.0);
                            f32_field(v, &mut out);
                        }
                        out.push(b']');
                    }
                    _ => {
                        // default: data_hash over FieldSize bytes
                        let len = (entry.field_size.max(0) as usize).min(bytes.len());
                        out.extend_from_slice(
                            format!(",\"data_hash\":\"{:016x}\"", fnv1a(&bytes[..len])).as_bytes(),
                        );
                    }
                },
                crate::dat::EntryData::Bitmap(arena) => {
                    out.push(b',');
                    bitmap_fields(dat, *arena, &mut out);
                }
                crate::dat::EntryData::ZMap(arena) => {
                    out.push(b',');
                    zmap_fields(dat, *arena, &mut out);
                }
            }
            out.push(b'}');
        }
        out.extend_from_slice(b"]}");
    }
    out.extend_from_slice(b"]}");

    // --- sounds ------------------------------------------------------------
    // Sound list per the reference DumpSounds: every ShortValue == 202 group
    // in group order, 1-based, uncapped (unlike Loader's fixed 64-entry
    // sound table, which mirrors loader::loadfrom's runtime cap).
    out.extend_from_slice(b",\"sounds\":[");
    let mut first = true;
    for (index, group_index) in sound_groups(dat).iter().enumerate() {
        if !first {
            out.push(b',');
        }
        first = false;
        out.extend_from_slice(
            format!("{{\"index\":{},\"group\":{}}}", index + 1, group_index).as_bytes(),
        );
    }
    out.push(b']');

    // --- sprites -----------------------------------------------------------
    let (bmp_map, zmap_map) = media_index_maps(dat);
    out.extend_from_slice(b",\"sprites\":[");
    let mut first = true;
    for (i, comp) in table.components.iter().enumerate() {
        if comp.sprites.is_empty() {
            continue;
        }
        if !first {
            out.push(b',');
        }
        first = false;
        out.extend_from_slice(format!("{{\"comp\":{i},\"list\":[").as_bytes());
        for (s, sprite) in comp.sprites.iter().enumerate() {
            if s > 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"bmp\":");
            match sprite.bmp.map(|a| bmp_map[a as usize]) {
                Some(Some(group)) => out.extend_from_slice(format!("{group}").as_bytes()),
                _ => out.extend_from_slice(b"null"),
            }
            out.extend_from_slice(b",\"zmap\":");
            match sprite.zmap.map(|a| zmap_map[a as usize]) {
                Some(Some(group)) => out.extend_from_slice(format!("{group}").as_bytes()),
                _ => out.extend_from_slice(b"null"),
            }
            out.push(b'}');
        }
        out.extend_from_slice(b"],\"z_order\":[");
        let mut z_first = true;
        for sprite in &comp.sprites {
            if let Some(Some(group)) = sprite.zmap.map(|a| zmap_map[a as usize]) {
                if !z_first {
                    out.push(b',');
                }
                z_first = false;
                out.extend_from_slice(format!("{group}").as_bytes());
            }
        }
        out.extend_from_slice(b"]}");
    }
    out.push(b']');

    // --- edges -------------------------------------------------------------
    out.extend_from_slice(b",\"edges\":[");
    let mut first = true;
    for (i, comp) in table.components.iter().enumerate() {
        for (e, edge) in comp.edges.iter().enumerate() {
            if !first {
                out.push(b',');
            }
            first = false;
            let group = edge.collision_group();
            match edge {
                Edge::Line {
                    x0,
                    y0,
                    x1,
                    y1,
                    line,
                    ..
                } => {
                    out.extend_from_slice(
                        format!("{{\"comp\":{i},\"edge\":{e},\"group\":{group},\"type\":\"line\",")
                            .as_bytes(),
                    );
                    line_fields(*x0, *y0, *x1, *y1, line, &mut out);
                    out.push(b'}');
                }
                Edge::Circle { center, radius, .. } => {
                    out.extend_from_slice(
                        format!(
                            "{{\"comp\":{i},\"edge\":{e},\"group\":{group},\"type\":\"circle\",\"cx\":{},\"cy\":{},\"r\":{}}}",
                            format_g9(center.x),
                            format_g9(center.y),
                            format_g9(*radius)
                        )
                        .as_bytes(),
                    );
                }
                Edge::Flipper {
                    origin,
                    t1_src,
                    t2_src,
                    angle_max,
                    extend_speed,
                    move_speed,
                    retract_speed,
                    collision_mult,
                    elasticity,
                    smoothness,
                    ..
                } => {
                    out.extend_from_slice(
                        format!(
                            "{{\"comp\":{i},\"edge\":0,\"group\":{group},\"type\":\"flipper\",\"origin_x\":{},\"origin_y\":{},\"t1_x\":{},\"t1_y\":{},\"t2_x\":{},\"t2_y\":{},\"angle_max\":{},\"extend_speed\":{},\"retract_speed\":{},\"move_speed\":{},\"collision_mult\":{},\"elasticity\":{},\"smoothness\":{}}}",
                            format_g9(origin.x),
                            format_g9(origin.y),
                            format_g9(t1_src.x),
                            format_g9(t1_src.y),
                            format_g9(t2_src.x),
                            format_g9(t2_src.y),
                            format_g9(*angle_max),
                            format_g9(*extend_speed),
                            format_g9(*retract_speed),
                            format_g9(*move_speed),
                            format_g9(*collision_mult),
                            format_g9(*elasticity),
                            format_g9(*smoothness)
                        )
                        .as_bytes(),
                    );
                }
            }
        }
    }
    out.push(b']');

    // --- components --------------------------------------------------------
    out.extend_from_slice(b",\"components\":[");
    for (i, comp) in table.components.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(format!("{{\"index\":{i},\"type\":").as_bytes());
        json_string(comp.kind.as_str().as_bytes(), &mut out);
        out.extend_from_slice(format!(",\"group\":{},\"name\":", comp.group_index).as_bytes());
        json_string(&comp.name, &mut out);
        out.extend_from_slice(
            format!(
                ",\"message_field\":{},\"active_flag\":{}",
                comp.message_field, comp.active_flag
            )
            .as_bytes(),
        );
        if let Some(collision) = &comp.collision {
            out.extend_from_slice(
                format!(
                    ",\"elasticity\":{},\"smoothness\":{},\"boost\":{},\"threshold\":{}",
                    format_g9(collision.elasticity),
                    format_g9(collision.smoothness),
                    format_g9(collision.boost),
                    format_g9(collision.threshold)
                )
                .as_bytes(),
            );
        }
        if comp.kind == ComponentKind::Flipper {
            out.extend_from_slice(format!(",\"bmp_index\":{}", comp.bmp_index).as_bytes());
        }
        out.push(b'}');
    }
    out.push(b']');

    // --- table -------------------------------------------------------------
    let c = &table.constants;
    out.extend_from_slice(
        format!(
            ",\"table\":{{\"player_count\":{},\"current_player\":{},\"ball_count\":{},\"max_ball_count\":{}",
            c.player_count, c.current_player, c.ball_count, c.max_ball_count
        )
        .as_bytes(),
    );
    out.extend_from_slice(
        format!(
            ",\"plunger_x\":{},\"plunger_y\":{},\"gravity_dir_mult\":{},\"gravity_angle_x\":{},\"gravity_angle_y\":{},\"collision_comp_offset\":{}",
            format_g9(c.plunger_position.x),
            format_g9(c.plunger_position.y),
            format_g9(c.gravity_dir_vect_mult),
            format_g9(c.gravity_angle_x),
            format_g9(c.gravity_angle_y),
            format_g9(c.collision_comp_offset)
        )
        .as_bytes(),
    );
    out.extend_from_slice(
        format!(
            ",\"table_layer_gravity_mult\":{},\"gravity_dir_x\":{},\"gravity_dir_y\":{}}}",
            format_g9(c.table_layer_gravity_mult),
            format_g9(c.gravity_dir_x),
            format_g9(c.gravity_dir_y)
        )
        .as_bytes(),
    );

    out.extend_from_slice(b"}\n");
    out
}
