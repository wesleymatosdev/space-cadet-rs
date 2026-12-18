// SPDX-License-Identifier: MIT
//! Scenario runner library: reads a declarative scenario JSON
//! (tests/scenarios/*.json), drives the core simulation fixed-step and
//! produces a JSONL trace in the documented schema
//! (tools/reference/TRACE_SCHEMA.md). The output compares against the
//! reference golden traces via `sc-trace compare`.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use space_cadet_core::dat::{self, FieldTypes};
use space_cadet_core::sim;

/// Runner failure (usage, scenario validation, I/O or table build).
#[derive(Debug)]
pub struct RunnerError(pub String);

/// FNV-1a 64 of the exact scenario bytes (header `scenario_hash`).
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Selects the game data file the way `pb::SelectDatFile` does; returns
/// `(file name, full-tilt mode)`.
pub fn select_dat(dir: &str) -> Result<(String, bool), RunnerError> {
    let dat_names = ["CADET.DAT", "PINBALL.DAT", "DEMO.DAT"];
    for n in dat_names {
        if PathBuf::from(dir).join(n).exists() || PathBuf::from(dir).join(n.to_lowercase()).exists()
        {
            let full_tilt_mode = n == "CADET.DAT" || n == "DEMO.DAT";
            return Ok((n.to_owned(), full_tilt_mode));
        }
    }
    Err(RunnerError(format!("no .dat file in {dir}")))
}

/// Runs `scenario_path` against `game_files_dir` and returns the full JSONL
/// trace text (header + one line per tick).
pub fn run_scenario(scenario_path: &Path, game_files_dir: &str) -> Result<String, RunnerError> {
    // Scenario: bytes (for the FNV hash the trace header records) + parsed
    // value.
    let scenario_bytes = std::fs::read(scenario_path)
        .map_err(|e| RunnerError(format!("cannot open scenario file: {e}")))?;
    let scenario_hash = fnv1a64(&scenario_bytes);
    let root: Value = serde_json::from_slice(&scenario_bytes)
        .map_err(|e| RunnerError(format!("scenario JSON parse error: {e}")))?;
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let dt_ms_f64 = root.get("dt_ms").and_then(Value::as_f64).unwrap_or(16.666);
    let dt_ms = dt_ms_f64 as f32;
    let ticks = root.get("ticks").and_then(Value::as_i64).unwrap_or(0);
    if ticks <= 0 {
        return Err(RunnerError(
            "scenario needs a positive \"ticks\" count".to_owned(),
        ));
    }
    let rng_seed = root.get("rng_seed").and_then(Value::as_u64).unwrap_or(1) as u32;

    struct InputEvent {
        tick: i64,
        event: String,
    }
    let mut inputs: Vec<InputEvent> = Vec::new();
    if let Some(list) = root.get("inputs").and_then(Value::as_array) {
        for ev in list {
            let tick = ev.get("tick").and_then(Value::as_i64).unwrap_or(0);
            let event = ev
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            inputs.push(InputEvent { tick, event });
        }
    }
    let mut previous_tick = 0;
    for ev in &inputs {
        if ev.tick < 1 || ev.tick > ticks {
            return Err(RunnerError(format!(
                "scenario \"{name}\": input tick {} out of range [1, {ticks}] (event: {})",
                ev.tick, ev.event
            )));
        }
        if ev.tick < previous_tick {
            return Err(RunnerError(format!(
                "scenario \"{name}\": inputs must be sorted by non-decreasing tick"
            )));
        }
        previous_tick = ev.tick;
    }

    // Game data selection, mirroring pb::SelectDatFile order.
    let mut dir = game_files_dir.to_owned();
    if !dir.is_empty() && !dir.ends_with('/') && !dir.ends_with('\\') {
        dir.push('/');
    }
    let (dat_name, full_tilt_mode) = select_dat(&dir)?;
    let dat_path = PathBuf::from(&dir).join(&dat_name);
    let dat_bytes = std::fs::read(&dat_path)
        .map_err(|e| RunnerError(format!("cannot open {dat_path:?}: {e}")))?;
    let dat = dat::load_records(&dat_bytes, full_tilt_mode)
        .map_err(|e| RunnerError(format!("DAT parse error: {e}")))?;

    // Sound durations (loader::play_sound returns these; they feed timers).
    let sound_durations = wav_durations(&dat, &dir, full_tilt_mode);

    // Setup: pb::init -> reset_table -> replay_level(new game, 1 player).
    let mut sim = sim::build_sim(&dat, full_tilt_mode, rng_seed, sound_durations)
        .map_err(|e| RunnerError(format!("table build error: {e}")))?;
    sim.table_message(space_cadet_core::sim::codes::RESET, 0.0);
    sim.table_message(space_cadet_core::sim::codes::NEW_GAME, 1.0);
    // trace_hook::Init runs after replay_level in the reference, so the
    // new-game sound (and any setup noise) is not part of tick 1.
    sim.tick_sounds.clear();

    // Header.
    let mut out = String::new();
    let mut components = Vec::with_capacity(sim.comps.len());
    for c in &sim.comps {
        components.push(json!({
            "type": c.kind.as_str(),
            "group": c.group_index,
            "name": c.name,
        }));
    }
    let header = json!({
        "t": "header",
        "v": 1,
        "scenario": name,
        "scenario_hash": format!("{scenario_hash:016x}"),
        "rng_seed": rng_seed,
        "dt_ms": f64::from(dt_ms),
        "dat": dat_name,
        "components": components,
    });
    out.push_str(&header.to_string());
    out.push('\n');

    let mut prev = ComponentSnapshot::snapshot_all(&sim);

    let mut input_index = 0usize;
    for tick in 1..=ticks {
        while input_index < inputs.len() && inputs[input_index].tick == tick {
            apply_event(&mut sim, &inputs[input_index].event)?;
            input_index += 1;
        }
        sim.frame(dt_ms);
        let line = dump_tick(&sim, tick, f64::from(dt_ms), &prev);
        out.push_str(&line);
        out.push('\n');
        prev = ComponentSnapshot::snapshot_all(&sim);
        sim.tick_sounds.clear();
    }

    Ok(out)
}

pub use run_scenario as run;
// ---------------------------------------------------------------------------
// Input events, WAV durations and the tick dump (trace_hook::DumpTick port)
// ---------------------------------------------------------------------------

pub fn apply_event(sim: &mut sim::Sim, event: &str) -> Result<(), RunnerError> {
    use space_cadet_core::sim::codes;
    match event {
        "plunger_fire" => {
            let plunger = sim_comp_by_name(sim, "plunger");
            sim.comp_message(plunger, codes::PLUNGER_LAUNCH_BALL, 0.0);
        }
        // Space-key plunger events (options.cpp ControlOption defaults).
        "plunger_down" => sim.table_message(codes::PLUNGER_INPUT_PRESSED, sim_time(sim)),
        "plunger_up" => sim.table_message(codes::PLUNGER_INPUT_RELEASED, sim_time(sim)),
        "left_flipper_down" => sim.table_message(codes::LEFT_FLIPPER_INPUT_PRESSED, sim_time(sim)),
        "left_flipper_up" => sim.table_message(codes::LEFT_FLIPPER_INPUT_RELEASED, sim_time(sim)),
        "right_flipper_down" => {
            sim.table_message(codes::RIGHT_FLIPPER_INPUT_PRESSED, sim_time(sim))
        }
        "right_flipper_up" => sim.table_message(codes::RIGHT_FLIPPER_INPUT_RELEASED, sim_time(sim)),
        // Nudge keys (options.cpp ControlOption defaults) map to the
        // mirrored GameBindings: the left key (SDLK_X -> LeftTableBump)
        // fires nudge::nudge_right, per pb::InputDown/InputUp.
        "nudge_left_down" => sim.nudge_right(),
        "nudge_left_up" => sim.un_nudge_right(),
        "nudge_right_down" => sim.nudge_left(),
        "nudge_right_up" => sim.un_nudge_left(),
        "nudge_up_down" => sim.nudge_up(),
        "nudge_up_up" => sim.un_nudge_up(),
        other => return Err(RunnerError(format!("unknown input event: {other}"))),
    }
    Ok(())
}

fn sim_time(sim: &sim::Sim) -> f32 {
    sim.time_next
}

fn sim_comp_by_name(sim: &sim::Sim, name: &str) -> usize {
    sim.find_component(name)
        .unwrap_or_else(|| panic!("table can't find component {name}"))
}

/// `loader::get_sound_id` durations: parse each sound's WAV header the way
/// the reference does (44-byte header, double-precision intermediate).
pub fn wav_durations(dat: &dat::DatFile, dir: &str, full_tilt_mode: bool) -> Vec<f32> {
    let loader = space_cadet_core::loader::Loader::new(dat);
    let mut durations = Vec::with_capacity(loader.sound_groups.len());
    durations.push(0.0);
    for &group in loader.sound_groups.iter().skip(1) {
        let mut duration = 0.0;
        if group > 0 {
            let g = &dat.groups[group as usize];
            let file_name = g
                .entries
                .iter()
                .find(|e| e.entry_type == FieldTypes::String)
                .and_then(|e| match &e.data {
                    dat::EntryData::Bytes(b) => Some(b.clone()),
                    _ => None,
                });
            if let Some(name) = file_name {
                // loader::get_sound_id: duration starts at -1 for the 202
                // case and stays there when no candidate file opens.
                duration = -1.0;
                let name = String::from_utf8_lossy(&name)
                    .trim_end_matches('\0')
                    .to_owned();
                let full = if full_tilt_mode {
                    format!("sound/{name}")
                } else {
                    name.clone()
                };
                // The reference tries the path as-is, then upper-cases the
                // WHOLE path (so FT tries [sound/x, SOUND/X]).
                let candidates = [full.clone(), full.to_uppercase()];
                for cand in candidates {
                    let p = Path::new(dir).join(&cand);
                    if let Ok(mut f) = std::fs::File::open(&p) {
                        use std::io::Read;
                        let mut header = [0u8; 44];
                        if f.read_exact(&mut header).is_ok() {
                            let channels = u16::from_le_bytes([header[22], header[23]]);
                            let sample_rate = u32::from_le_bytes([
                                header[24], header[25], header[26], header[27],
                            ]);
                            let bits = u16::from_le_bytes([header[34], header[35]]);
                            let data_size = u32::from_le_bytes([
                                header[40], header[41], header[42], header[43],
                            ]);
                            let sample_count = f64::from(data_size)
                                / (f64::from(channels) * (f64::from(bits) / 8.0));
                            duration = (sample_count / f64::from(sample_rate)) as f32;
                            break;
                        }
                    }
                }
            }
        }
        durations.push(duration);
    }
    durations
}

// ---------------------------------------------------------------------------
// Tick dump (trace_hook::DumpTick port)
// ---------------------------------------------------------------------------

pub struct ComponentSnapshot {
    mf: i32,
    af: bool,
    on: bool,
    fl: bool,
    lbi: i32,
    bbi: i32,
    sp: f32,
    sd: i32,
    sbi: i32,
    bc: i32,
    b2: bool,
    kbc: i32,
    ka: i32,
    bo: f32,
    pbf: bool,
    mf2: i32,
}

impl ComponentSnapshot {
    pub fn snapshot_all(sim: &sim::Sim) -> Vec<Self> {
        sim.comps
            .iter()
            .map(|c| Self {
                mf: c.message_field,
                af: if c.kind == space_cadet_core::components::ComponentKind::Ball {
                    // TBall::ActiveFlag lives on the ball entity.
                    sim.balls.first().map(|b| b.active_flag).unwrap_or(false)
                } else {
                    c.active_flag
                },
                // The reference hook emits these via dynamic_cast gates
                // (TLight, TBumper, TFlagSpinner, THole, TKickout, TKickback,
                // TPlunger, TLightGroup); emit only for the matching kind so
                // the diff never adds fields the reference never writes.
                on: if c.kind == space_cadet_core::components::ComponentKind::Light {
                    c.st.light_on_flag
                } else {
                    false
                },
                fl: if c.kind == space_cadet_core::components::ComponentKind::Light {
                    c.st.flasher_on_flag
                } else {
                    false
                },
                lbi: if c.kind == space_cadet_core::components::ComponentKind::Light {
                    c.st.light_on_bmp_index
                } else {
                    0
                },
                bbi: if c.kind == space_cadet_core::components::ComponentKind::Bumper {
                    c.st.bmp_index
                } else {
                    0
                },
                sp: if c.kind == space_cadet_core::components::ComponentKind::FlagSpinner {
                    c.st.spinner_speed
                } else {
                    0.0
                },
                sd: if c.kind == space_cadet_core::components::ComponentKind::FlagSpinner {
                    c.st.spin_direction
                } else {
                    0
                },
                sbi: if c.kind == space_cadet_core::components::ComponentKind::FlagSpinner {
                    c.st.bmp_index
                } else {
                    0
                },
                bc: if c.kind == space_cadet_core::components::ComponentKind::Hole {
                    c.st.ball_captured_flag
                } else {
                    0
                },
                b2: if c.kind == space_cadet_core::components::ComponentKind::Hole {
                    c.st.ball_captured_second_stage
                } else {
                    false
                },
                kbc: if c.kind == space_cadet_core::components::ComponentKind::Kickout {
                    c.st.ball_captured_flag
                } else {
                    0
                },
                ka: if c.kind == space_cadet_core::components::ComponentKind::Kickback {
                    c.st.kick_active_flag
                } else {
                    0
                },
                bo: if c.kind == space_cadet_core::components::ComponentKind::Plunger {
                    c.st.plunger_boost
                } else {
                    0.0
                },
                pbf: if c.kind == space_cadet_core::components::ComponentKind::Plunger {
                    c.st.pullback_started_flag
                } else {
                    false
                },
                // TLightBargraph derives from TLightGroup, so the hook's
                // dynamic_cast<TLightGroup*> matches bargraphs too.
                mf2: if matches!(
                    c.kind,
                    space_cadet_core::components::ComponentKind::LightGroup
                        | space_cadet_core::components::ComponentKind::LightBargraph
                ) {
                    c.st.message_field2
                } else {
                    0
                },
            })
            .collect()
    }

    pub fn diff(&self, prev: &Self) -> Map<String, Value> {
        let mut m = Map::new();
        if prev.mf != self.mf {
            m.insert("mf".to_owned(), json!(self.mf));
        }
        if prev.af != self.af {
            m.insert("af".to_owned(), json!(i32::from(self.af)));
        }
        if prev.on != self.on {
            m.insert("on".to_owned(), json!(i32::from(self.on)));
        }
        if prev.fl != self.fl {
            m.insert("fl".to_owned(), json!(i32::from(self.fl)));
        }
        if prev.lbi != self.lbi {
            m.insert("lbi".to_owned(), json!(self.lbi));
        }
        if prev.bbi != self.bbi {
            m.insert("bbi".to_owned(), json!(self.bbi));
        }
        if prev.sp != self.sp {
            m.insert("sp".to_owned(), json!(f64::from(self.sp)));
        }
        if prev.sd != self.sd {
            m.insert("sd".to_owned(), json!(self.sd));
        }
        if prev.sbi != self.sbi {
            m.insert("sbi".to_owned(), json!(self.sbi));
        }
        if prev.bc != self.bc {
            m.insert("bc".to_owned(), json!(self.bc));
        }
        if prev.b2 != self.b2 {
            m.insert("b2".to_owned(), json!(i32::from(self.b2)));
        }
        if prev.kbc != self.kbc {
            m.insert("kbc".to_owned(), json!(self.kbc));
        }
        if prev.ka != self.ka {
            m.insert("ka".to_owned(), json!(self.ka));
        }
        if prev.bo != self.bo {
            m.insert("bo".to_owned(), json!(f64::from(self.bo)));
        }
        if prev.pbf != self.pbf {
            m.insert("pbf".to_owned(), json!(i32::from(self.pbf)));
        }
        if prev.mf2 != self.mf2 {
            m.insert("mf2".to_owned(), json!(self.mf2));
        }
        m
    }
}

pub fn dump_tick(sim: &sim::Sim, tick: i64, dt_ms: f64, prev: &[ComponentSnapshot]) -> String {
    let balls: Vec<Value> = sim
        .balls
        .iter()
        .map(|b| {
            json!({
                "x": f64::from(b.position.x),
                "y": f64::from(b.position.y),
                "z": f64::from(b.position.z),
                "vx": f64::from(b.direction.x * b.speed),
                "vy": f64::from(b.direction.y * b.speed),
                "speed": f64::from(b.speed),
                "flags": (i32::from(b.active_flag))
                    | (i32::from(b.has_group_flag) << 1)
                    | (i32::from(b.collision_comp.is_some()) << 2),
            })
        })
        .collect();

    let flippers: Vec<Value> = sim
        .flippers
        .iter()
        .map(|&c| {
            let edge = sim.comps[c].edges[0];
            if let space_cadet_core::sim::EdgeKind::Flipper(fe) = &sim.edges[edge].kind {
                json!({
                    "angle": f64::from(fe.current_angle),
                    "angvel": if fe.flipper_flag != 0 { f64::from(fe.move_speed) } else { 0.0 },
                    "state": fe.flipper_flag,
                })
            } else {
                unreachable!("flipper component without flipper edge")
            }
        })
        .collect();

    let info = sim.text_box_text(sim.info_text_box);
    let miss = sim.text_box_text(sim.miss_text_box);

    let cur = ComponentSnapshot::snapshot_all(sim);
    let mut components = Map::new();
    for (i, (c, p)) in cur.iter().zip(prev.iter()).enumerate() {
        let d = c.diff(p);
        if !d.is_empty() {
            components.insert(i.to_string(), Value::Object(d));
        }
    }

    let tick_obj = json!({
        "t": "tick",
        "n": tick,
        "dt_ms": dt_ms,
        "tticks": sim.time_ticks,
        "score": sim.cur_score,
        "ball": sim.ball_count,
        "balls": balls,
        "flippers": flippers,
        "info_msg": info,
        "miss_msg": miss,
        "snd": sim.tick_sounds.iter().collect::<Vec<_>>(),
        "components": Value::Object(components),
    });
    tick_obj.to_string()
}
