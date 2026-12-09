// SPDX-License-Identifier: MIT
//! `sc-table-dump` — Rust twin of the reference table-dump tool.
//!
//! Parses the selected DAT via `space-cadet-core` and writes the same JSON
//! document the reference `tools/reference/bin/sc-table-dump` emits, so the
//! two can be compared byte-for-byte (`cmp`/`diff`).
//!
//! usage: sc-table-dump --game-files <dir> --out <dump.json>

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use space_cadet_core::dat;
use space_cadet_core::dump;
use space_cadet_core::table;

const USAGE: &str = "usage: sc-table-dump --game-files <dir> --out <dump.json>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut game_files: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--game-files" if i + 1 < args.len() => {
                game_files = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let (Some(game_files), Some(out_path)) = (game_files, out_path) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };

    match run(&game_files, &out_path) {
        Ok(()) => {
            println!("table dump written to {}", out_path.display());
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(game_files: &Path, out_path: &Path) -> Result<(), String> {
    // pb::SelectDatFile: CADET.DAT, PINBALL.DAT, DEMO.DAT in that order,
    // each tried in upper and lower case; the file name sets the mode.
    let candidates: [(&[u8], bool); 3] = [
        (b"CADET.DAT", true),
        (b"PINBALL.DAT", false),
        (b"DEMO.DAT", true),
    ];
    let mut selected: Option<(PathBuf, bool, Vec<u8>)> = None;
    for (name, full_tilt) in candidates {
        let file_name = String::from_utf8_lossy(name).into_owned();
        for candidate in [file_name.clone(), file_name.to_lowercase()] {
            let path = game_files.join(&candidate);
            if let Ok(bytes) = fs::read(&path) {
                selected = Some((path, full_tilt, bytes));
                break;
            }
        }
        if selected.is_some() {
            break;
        }
    }
    let Some((dat_path, full_tilt_mode, bytes)) = selected else {
        return Err(format!(
            "no CADET.DAT/PINBALL.DAT/DEMO.DAT found in {}",
            game_files.display()
        ));
    };

    let mut dat = dat::load_records(&bytes, full_tilt_mode)
        .map_err(|e| format!("{}: {e}", dat_path.display()))?;
    let table = table::build_table(&dat, full_tilt_mode)
        .map_err(|e| format!("{}: {e}", dat_path.display()))?;
    table::apply_dat_mutations(&mut dat, &table);

    // FONT.DAT presence (not parsed by the reference loader; presence only).
    let font_dat = fs::metadata(game_files.join("FONT.DAT"))
        .ok()
        .map(|m| m.len());

    let json = dump::table_dump_json(
        &dat,
        &table,
        dat_path.file_name().expect("file name").as_encoded_bytes(),
        font_dat,
    );
    fs::write(out_path, json)
        .map_err(|e| format!("cannot open {} for writing: {e}", out_path.display()))
}
