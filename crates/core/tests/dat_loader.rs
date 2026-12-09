// SPDX-License-Identifier: MIT
//! Tests for the DAT loader stack: partman parsing, the embedded font
//! decoder, the dump float formatter, and (when `game_files/` is present)
//! full table-graph parity with the reference dump counts.

use space_cadet_core::dat::{self, short_value, DatError, DatFile, EntryData, FieldTypes};
use space_cadet_core::dump::{fnv1a, format_g9};
use space_cadet_core::table::build_table;

/// Builds a minimal in-memory DAT file from raw group payloads.
fn make_dat(groups: &[Vec<Vec<u8>>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut signature = b"PARTOUT(4.0)RESOURCE".to_vec();
    signature.push(0);
    out.extend_from_slice(&signature); // 21 bytes
    out.resize(171, 0); // AppName[50] @21, Description[100] @71
    out[21..32].copy_from_slice(b"3D-Pinball\0");
    out[71..89].copy_from_slice(b"Space Cadet Table\0");
    out.extend_from_slice(&0i32.to_le_bytes()); // file size (unused)
    out.extend_from_slice(&(groups.len() as u16).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes()); // size of body (unused)
    out.extend_from_slice(&0u16.to_le_bytes()); // unknown trailing block
    for group in groups {
        out.push(group.len() as u8);
        for entry in group {
            out.extend_from_slice(entry);
        }
    }
    out
}

fn short_value_entry(value: i16) -> Vec<u8> {
    // Fixed-size entries (partman::_field_size >= 0) carry no size field.
    let mut e = vec![0u8]; // FieldTypes::ShortValue
    e.extend_from_slice(&value.to_le_bytes());
    e
}

fn group_name_entry(name: &[u8]) -> Vec<u8> {
    let mut e = vec![3u8]; // FieldTypes::GroupName
    e.extend_from_slice(&(name.len() as u32 + 1).to_le_bytes());
    e.extend_from_slice(name);
    e.push(0);
    e
}

fn string_entry(text: &[u8]) -> Vec<u8> {
    let mut e = vec![9u8]; // FieldTypes::String
    e.extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
    e.extend_from_slice(text);
    e.push(0);
    e
}

fn short_array_entry(values: &[i16]) -> Vec<u8> {
    let mut e = vec![10u8]; // FieldTypes::ShortArray
    e.extend_from_slice(&((values.len() as u32) * 2).to_le_bytes());
    for v in values {
        e.extend_from_slice(&v.to_le_bytes());
    }
    e
}

fn float_array_entry(values: &[f32]) -> Vec<u8> {
    let mut e = vec![11u8]; // FieldTypes::FloatArray
    e.extend_from_slice(&((values.len() as u32) * 4).to_le_bytes());
    for v in values {
        e.extend_from_slice(&v.to_le_bytes());
    }
    e
}

fn bitmap8_entry(
    resolution: u8,
    width: i16,
    height: i16,
    x: i16,
    y: i16,
    flags: u8,
    payload: &[u8],
) -> Vec<u8> {
    let mut e = vec![1u8]; // FieldTypes::Bitmap8bit
    e.extend_from_slice(&((payload.len() as u32) + 14).to_le_bytes());
    e.push(resolution);
    e.extend_from_slice(&width.to_le_bytes());
    e.extend_from_slice(&height.to_le_bytes());
    e.extend_from_slice(&x.to_le_bytes());
    e.extend_from_slice(&y.to_le_bytes());
    e.extend_from_slice(&(payload.len() as i32).to_le_bytes());
    e.push(flags);
    e.extend_from_slice(payload);
    e
}

fn zmap16_entry(width: i16, height: i16, stride: i16, data: &[u16], full_tilt: bool) -> Vec<u8> {
    let mut e = vec![12u8]; // FieldTypes::Bitmap16bit
    let byte_len = (stride as i32 * height as i32 * 2) as u32;
    let size = if full_tilt {
        byte_len + 1 + 14
    } else {
        byte_len + 14
    };
    e.extend_from_slice(&size.to_le_bytes());
    if full_tilt {
        e.push(0); // zMap resolution
    }
    e.extend_from_slice(&width.to_le_bytes());
    e.extend_from_slice(&height.to_le_bytes());
    e.extend_from_slice(&stride.to_le_bytes());
    e.extend_from_slice(&0i32.to_le_bytes()); // Unknown0
    e.extend_from_slice(&0i16.to_le_bytes()); // Unknown1_0
    e.extend_from_slice(&0i16.to_le_bytes()); // Unknown1_1
    for word in data {
        e.extend_from_slice(&word.to_le_bytes());
    }
    e
}

fn parse(bytes: &[u8], full_tilt: bool) -> Result<DatFile, DatError> {
    dat::load_records(bytes, full_tilt)
}

#[test]
fn parses_header_and_entries() {
    let bytes = make_dat(&[vec![
        short_value_entry(202),
        string_entry(b"SOUND1.WAV"),
        group_name_entry(b"sound1"),
    ]]);
    let dat = parse(&bytes, true).expect("parse");
    assert_eq!(dat.groups.len(), 1);
    assert_eq!(dat.app_name, b"3D-Pinball");
    assert_eq!(dat.description, b"Space Cadet Table");
    assert_eq!(dat.groups[0].group_name.as_deref(), Some(&b"sound1"[..]));
    // field() returns the raw entry buffer; C-string consumers stop at NUL.
    assert_eq!(dat.field(0, FieldTypes::String), Some(&b"SOUND1.WAV\0"[..]));
    assert_eq!(
        dat.field(0, FieldTypes::ShortValue).and_then(short_value),
        Some(202)
    );
    // Record lookup scans from the end and compares exact names.
    assert_eq!(dat.record_labeled(b"sound1"), 0);
    assert_eq!(dat.record_labeled(b"missing"), -1);
}

#[test]
fn sound_list_rule_and_dump_counts() {
    let groups: Vec<Vec<Vec<u8>>> = (0..3)
        .map(|i| {
            vec![
                short_value_entry(202),
                group_name_entry(format!("snd{i}").as_bytes()),
            ]
        })
        .collect();
    let bytes = make_dat(&groups);
    let dat = parse(&bytes, true).expect("parse");
    let loader = space_cadet_core::loader::Loader::new(&dat);
    assert_eq!(loader.sound_groups, vec![0, 0, 1, 2]);
    assert_eq!(loader.get_sound_id(0), 1);
    assert_eq!(loader.get_sound_id(2), 3);
    assert_eq!(loader.get_sound_id(99), -1);
}

#[test]
fn zmap_flip_mirrors_rows() {
    // zdrv::FlipZMapHorizontally mirrors ROWS (top <-> bottom), matching the
    // flipped non-indexed bitmaps: rows [1, 2] and [3, 4] -> [3, 4], [1, 2].
    let bytes = make_dat(&[vec![zmap16_entry(2, 2, 2, &[1, 2, 3, 4], false)]]);
    let dat = parse(&bytes, false).expect("parse");
    let zmap = dat.get_zmap(0, 0).expect("zmap");
    assert_eq!(zmap.data, vec![3, 4, 1, 2]);
}

#[test]
fn ft_mode_reads_zmap_resolution_byte() {
    // Full Tilt writes an extra resolution byte before the header.
    let bytes = make_dat(&[vec![zmap16_entry(2, 2, 2, &[1, 2, 3, 4], true)]]);
    let dat = parse(&bytes, true).expect("parse");
    assert_eq!(dat.groups.len(), 1);
    let zmap = dat.get_zmap(0, 0).expect("zmap");
    assert_eq!(zmap.resolution, 0);
    assert_eq!(zmap.data, vec![3, 4, 1, 2]); // rows mirrored, like all z-maps

    // The same payload parsed in 3DPB mode misreads the header (the
    // resolution byte shifts it) and hits the skip path, like the reference.
    let dat_3dpb = parse(&bytes, false).expect("parse");
    let zmap_3dpb = dat_3dpb.get_zmap(0, 0).expect("zmap");
    assert_eq!(
        (
            zmap_3dpb.width,
            zmap_3dpb.height,
            zmap_3dpb.stride,
            zmap_3dpb.data.len()
        ),
        (0, 0, 0, 0)
    );
}

#[test]
fn zero_header_zmap_is_skipped_like_groups_497_498() {
    // 3DPB zMap entries with zeroed headers: Stride*Height*2 != length ->
    // payload skipped, empty z-map retained.
    let mut e = vec![12u8];
    e.extend_from_slice(&64u32.to_le_bytes()); // size: 50 data bytes + 14 header
    e.extend_from_slice(&0i16.to_le_bytes()); // width 0
    e.extend_from_slice(&0i16.to_le_bytes()); // height 0
    e.extend_from_slice(&0i16.to_le_bytes()); // stride 0
    e.extend_from_slice(&[0u8; 8]); // unknowns
    e.extend_from_slice(&[0u8; 50]);
    let bytes = make_dat(&[vec![e]]);
    let dat = parse(&bytes, false).expect("parse");
    let zmap = dat.get_zmap(0, 0).expect("zmap");
    assert_eq!(
        (zmap.width, zmap.height, zmap.stride, zmap.data.len()),
        (0, 0, 0, 0)
    );
    // Dump hash over zero bytes is the bare FNV offset basis.
    assert_eq!(fnv1a(&[]), 0xcbf2_9ce4_8422_2325);
}

#[test]
fn dump_sound_list_is_uncapped() {
    // The dump's sounds section follows the reference DumpSounds (every
    // ShortValue == 202 group, unbounded); only the runtime Loader applies
    // the reference loader's fixed 64-entry table.
    let groups: Vec<Vec<Vec<u8>>> = (0..70)
        .map(|i| {
            vec![
                short_value_entry(202),
                group_name_entry(format!("snd{i}").as_bytes()),
            ]
        })
        .collect();
    let bytes = make_dat(&groups);
    let dat = parse(&bytes, true).expect("parse");
    let dump_sounds = space_cadet_core::dump::sound_groups(&dat);
    assert_eq!(dump_sounds.len(), 70);
    assert_eq!(dump_sounds[64], 64);
    // Runtime loader keeps the 64-entry cap (indices 0..64 -> 64 sounds).
    let loader = space_cadet_core::loader::Loader::new(&dat);
    assert_eq!(loader.sound_groups.len(), 65);
}

#[test]
fn fnv1a_known_vectors() {
    assert_eq!(fnv1a(b""), 0xcbf29ce484222325);
    assert_eq!(fnv1a(b"a"), 0xaf63dc4c8601ec8c);
    assert_eq!(fnv1a(b"foobar"), 0x85944171f73967e8);
}

#[test]
fn format_g9_matches_printf() {
    // Expected values produced with C printf("%.9g", (double)f32_value).
    let cases: [(f32, &str); 27] = [
        (f32::from_bits(0x00000000), "0"),
        (f32::from_bits(0x80000000), "-0"),
        (f32::from_bits(0x3f800000), "1"),
        (f32::from_bits(0x3f000000), "0.5"),
        (f32::from_bits(0x3e4ccccd), "0.200000003"),
        (f32::from_bits(0x41c80000), "25"),
        (f32::from_bits(0x41700000), "15"),
        (f32::from_bits(0x40a00000), "5"),
        (f32::from_bits(0x40400000), "3"),
        (f32::from_bits(0x367c7f13), "3.76248931e-06"),
        (f32::from_bits(0x3fc90fd8), "1.57079601"),
        (f32::from_bits(0x3f19999a), "0.600000024"),
        (f32::from_bits(0x3f733333), "0.949999988"),
        (f32::from_bits(0x51a7a358), "8.9999999e+10"),
        (f32::from_bits(0x4e6e6b28), "1e+09"),
        (f32::from_bits(0x3f9b8ca3), "1.21522939"),
        (f32::from_bits(0xc1f30bbf), "-30.3807354"),
        (f32::from_bits(0x00000001), "1.40129846e-45"),
        (f32::from_bits(0x7f7fc99e), "3.39999995e+38"),
        (f32::from_bits(0x51ba43b7), "9.9999998e+10"),
        (f32::from_bits(0x4ceb79a3), "123456792"),
        (f32::from_bits(0x38d1b717), "9.99999975e-05"),
        (f32::from_bits(0x3727c5ac), "9.99999975e-06"),
        (f32::from_bits(0xbde0ec35), "-0.109825529"),
        (f32::from_bits(0x401f48bf), "2.48881507"),
        (f32::from_bits(0x3e99c0ed), "0.300300032"),
        (f32::from_bits(0x4996b43e), "1234567.75"),
    ];
    for (value, expected) in cases {
        assert_eq!(
            format_g9(value),
            expected,
            "value bits {:#x}",
            value.to_bits()
        );
    }
}

#[test]
fn embedded_font_decodes() {
    let font = space_cadet_core::embedded_font::decompressed_msg_font().expect("font");
    // Header verified against the reference's PB_MSGFT.bin payload.
    assert_eq!(font.gap_width, 2);
    assert_eq!(font.height, 22);
    // Glyph walk must consume exactly the font data, with each glyph width
    // matching the CharWidths table (the reference asserts this too).
    let mut pos = 0usize;
    for char_ind in 32..128usize {
        let width = font.data[pos] as usize;
        assert_eq!(
            width, font.char_widths[char_ind] as usize,
            "char {char_ind}"
        );
        pos += width * font.height as usize + 1;
    }
    assert_eq!(pos, font.data.len());
}

#[test]
fn entry_scan_stops_at_greater_type() {
    let bytes = make_dat(&[vec![
        short_value_entry(200),
        group_name_entry(b"visual"),
        short_array_entry(&[100, 2]),
    ]]);
    let dat = parse(&bytes, true).expect("parse");
    // field() returns the first ShortArray; field_nth(1) misses (only one).
    assert!(dat.field(0, FieldTypes::ShortArray).is_some());
    assert!(dat.field_nth(0, FieldTypes::ShortArray, 1).is_none());
    assert_eq!(dat.field_size(0, FieldTypes::ShortArray), 4);
}

#[test]
fn bad_signature_rejected() {
    let mut bytes = make_dat(&[vec![]]);
    bytes[0] = b'X';
    assert!(matches!(parse(&bytes, false), Err(DatError::BadSignature)));
}

#[test]
fn truncated_file_rejected() {
    let bytes = make_dat(&[vec![short_value_entry(1)]]);
    assert!(matches!(
        parse(&bytes[..bytes.len() - 1], false),
        Err(DatError::Truncated)
    ));
}

/// Game-data tests: run against the Full Tilt! Cadet set under
/// `SCP_GAME_FILES` (default `game_files/game_resources`); skipped
/// gracefully when the data is absent, per the AGENTS.md convention.
fn game_files_dir() -> Option<std::path::PathBuf> {
    let dir =
        std::env::var("SCP_GAME_FILES").unwrap_or_else(|_| "game_files/game_resources".to_string());
    let path = std::path::PathBuf::from(dir);
    if path.join("PINBALL.DAT").is_file() {
        Some(path)
    } else {
        None
    }
}

#[test]
fn cadet_dat_parses_with_reference_counts() {
    let Some(dir) = game_files_dir() else {
        eprintln!("skip: SCP_GAME_FILES data not present");
        return;
    };
    let bytes = std::fs::read(dir.join("PINBALL.DAT")).expect("read PINBALL.DAT");
    // PINBALL.DAT by file name -> 3DPB mode, like pb::SelectDatFile.
    let dat = dat::load_records(&bytes, false).expect("parse");
    assert_eq!(dat.app_name, b"3D-Pinball");
    assert_eq!(dat.description, b"Space Cadet Table");
    // 637 = 541 file groups + 96 injected pbmsg_ft glyph groups.
    assert_eq!(dat.groups.len(), 637);
    assert_eq!(dat.record_labeled(b"pbmsg_ft") as usize, 637 - 96);
    assert_eq!(dat.record_labeled(b"char 65='A'"), 637 - 96 + 33);

    let loader = space_cadet_core::loader::Loader::new(&dat);
    assert_eq!(loader.sound_groups.len() - 1, 48, "48 sounds");

    let table = build_table(&dat, false).expect("table");
    assert_eq!(table.components.len(), 343, "343 components");
    let edges: usize = table.components.iter().map(|c| c.edges.len()).sum();
    assert_eq!(edges, 1229, "1229 edges");
    let sprites: usize = table
        .components
        .iter()
        .filter(|c| !c.sprites.is_empty())
        .count();
    assert_eq!(sprites, 195, "195 sprite bindings");
    assert_eq!(table.components[0].kind.as_str(), "TBall");
    assert_eq!(table.constants.max_ball_count, 3);
    assert!((table.constants.collision_comp_offset - 0.3).abs() < 1e-6);
}

#[test]
fn cadet_dat_dump_is_deterministic() {
    let Some(dir) = game_files_dir() else {
        eprintln!("skip: SCP_GAME_FILES data not present");
        return;
    };
    let bytes = std::fs::read(dir.join("PINBALL.DAT")).expect("read PINBALL.DAT");
    let mut dat = dat::load_records(&bytes, false).expect("parse");
    let table = build_table(&dat, false).expect("table");
    space_cadet_core::table::apply_dat_mutations(&mut dat, &table);
    let dump_a = space_cadet_core::dump::table_dump_json(&dat, &table, b"PINBALL.DAT", Some(3947));
    let dump_b = space_cadet_core::dump::table_dump_json(&dat, &table, b"PINBALL.DAT", Some(3947));
    assert_eq!(dump_a, dump_b);
    assert_eq!(
        dump_a.len(),
        439_888,
        "dump size matches the reference tool output"
    );
}

/// Windows XP data set (`CADET.DAT`, Full Tilt mode): parsed when present,
/// skipped otherwise — we only assert it loads in FT mode with the same
/// loader rules (no font injection).
#[test]
fn xp_dat_parses_in_full_tilt_mode_when_present() {
    let dir =
        std::env::var("SCP_GAME_FILES").unwrap_or_else(|_| "game_files/game_resources".to_string());
    let path = std::path::PathBuf::from(&dir).join("CADET.DAT");
    if !path.is_file() {
        eprintln!("skip: XP set (CADET.DAT) not present");
        return;
    }
    let bytes = std::fs::read(path).expect("read CADET.DAT");
    let dat = dat::load_records(&bytes, true).expect("parse FT mode");
    // Full Tilt data carries its own fonts: no injection happened.
    assert_eq!(dat.record_labeled(b"pbmsg_ft"), -1);
    let table = build_table(&dat, true).expect("table");
    assert!(!table.components.is_empty());
}

#[test]
fn font_entries_use_minus_one_field_size() {
    let Some(dir) = game_files_dir() else {
        eprintln!("skip: SCP_GAME_FILES data not present");
        return;
    };
    let bytes = std::fs::read(dir.join("PINBALL.DAT")).expect("read PINBALL.DAT");
    let dat = dat::load_records(&bytes, false).expect("parse");
    let font_group = &dat.groups[637 - 96];
    assert_eq!(font_group.group_name.as_deref(), Some(&b"pbmsg_ft"[..]));
    for entry in &font_group.entries {
        assert_eq!(entry.field_size, -1, "injected entries carry FieldSize -1");
    }
    assert_eq!(font_group.entries[0].entry_type, FieldTypes::Bitmap8bit);
    assert!(matches!(font_group.entries[0].data, EntryData::Bitmap(_)));
}
