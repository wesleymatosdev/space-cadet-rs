// SPDX-License-Identifier: MIT
//! Table construction from a parsed DAT, ported from `TPinballTable`'s
//! constructor plus the component constructors it drives.
//!
//! P1 builds the table *graph*: the component registry (in construction
//! order, like the reference's `ComponentList`), each component's sprite
//! bindings and collision edges, and the table constants. Runtime behavior
//! (message handling, the edge grid, timers) lands in P2; the reference's
//! `place_in_grid` calls are therefore modeled as no-ops here — they only
//! populate the collision grid, which the dump does not observe.

use crate::components::ComponentKind;
use crate::dat::{DatFile, FieldTypes};
use crate::loader::{Loader, LoaderError, Visual, LOADER_RESOLUTION};
use crate::maths::{
    cross_z, dot_product, find_closest_edge, line_init, normalize_2d, LineType, RampPlaneCorner,
    Vec2, WallPoints,
};

/// Sprite binding from a `query_visual` state: arena indices of the
/// bitmap/z-map, resolved to DAT group indices by the dump.
#[derive(Debug, Clone)]
pub struct SpriteRef {
    pub bmp: Option<u32>,
    pub zmap: Option<u32>,
}

/// The four `TCollisionComponent` fields the dump prints.
#[derive(Debug, Clone, Copy)]
pub struct CollisionFields {
    pub elasticity: f32,
    pub smoothness: f32,
    pub boost: f32,
    pub threshold: f32,
}

/// A collision edge, port of `TEdgeSegment` subclasses (`TLine`, `TCircle`,
/// `TFlipperEdge`) for the fields the dump prints.
#[derive(Debug, Clone)]
pub enum Edge {
    Line {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        /// `line_type` derived by `maths::line_init` (and refreshed by
        /// `TLine::Offset`); the dump reads its min/max coordinates.
        line: LineType,
        collision_group: u32,
    },
    Circle {
        center: Vec2,
        /// `sqrt(Circle.RadiusSq)` — the dump's `r` value.
        radius: f32,
        collision_group: u32,
    },
    Flipper {
        origin: Vec2,
        t1_src: Vec2,
        t2_src: Vec2,
        angle_max: f32,
        extend_speed: f32,
        /// Uninitialized in the reference constructor; reads as 0 from the
        /// fresh heap the dump runs on (documented exception in `dump.rs`).
        move_speed: f32,
        retract_speed: f32,
        collision_mult: f32,
        elasticity: f32,
        smoothness: f32,
        collision_group: u32,
    },
}

impl Edge {
    pub fn collision_group(&self) -> u32 {
        match self {
            Edge::Line {
                collision_group, ..
            }
            | Edge::Circle {
                collision_group, ..
            }
            | Edge::Flipper {
                collision_group, ..
            } => *collision_group,
        }
    }

    /// Port of `TLine::Offset`: shifts the endpoints along the line's
    /// perpendicular and re-inits the line geometry.
    fn offset(&mut self, offset: f32) {
        let Edge::Line {
            x0,
            y0,
            x1,
            y1,
            line,
            ..
        } = self
        else {
            return;
        };
        let off_x = offset * line.perpendicular_c.x;
        let off_y = offset * line.perpendicular_c.y;
        *x0 += off_x;
        *y0 += off_y;
        *x1 += off_x;
        *y1 += off_y;
        line_init(line, *x0, *y0, *x1, *y1);
    }
}

fn line_edge(x0: f32, y0: f32, x1: f32, y1: f32, collision_group: u32) -> Edge {
    let mut line = LineType::default();
    line_init(&mut line, x0, y0, x1, y1);
    Edge::Line {
        x0,
        y0,
        x1,
        y1,
        line,
        collision_group,
    }
}

/// One component record; `sprites`/`edges` mirror `ListBitmap`/`EdgeList`.
#[derive(Debug, Clone)]
pub struct Component {
    pub kind: ComponentKind,
    /// `TPinballComponent::GroupIndex` (TBall overwrites it with the ball
    /// visual group, see `TBall::TBall`).
    pub group_index: i32,
    /// DAT group name; empty for group-less components. The reference reads
    /// a raw `char*` from the loader, which is `nullptr` for group index -1,
    /// so the dump prints `""` there (upstream reads a garbage pointer for
    /// `TTextBoxMessage`/`TTableLayer` — see the P0 report; we use "").
    pub name: Vec<u8>,
    pub message_field: i32,
    pub active_flag: i32,
    /// Present iff `kind.is_collision_component()`.
    pub collision: Option<CollisionFields>,
    /// `TFlipper::BmpIndex`.
    pub bmp_index: i32,
    pub edges: Vec<Edge>,
    pub sprites: Vec<SpriteRef>,
}

/// Table-level constants the dump prints.
#[derive(Debug, Clone)]
pub struct TableConstants {
    pub player_count: i32,
    pub current_player: i32,
    pub ball_count: i32,
    pub max_ball_count: i32,
    pub plunger_position: Vec2,
    pub gravity_dir_vect_mult: f32,
    pub gravity_angle_x: f32,
    pub gravity_angle_y: f32,
    pub collision_comp_offset: f32,
    pub table_layer_gravity_mult: f32,
    pub gravity_dir_x: f32,
    pub gravity_dir_y: f32,
}

/// The built table graph.
pub struct Table {
    /// Components in construction order (`ComponentList` order).
    pub components: Vec<Component>,
    /// Component indices of the flippers (`FlipperList` order).
    pub flippers: Vec<usize>,
    pub constants: TableConstants,
    pub full_tilt_mode: bool,
}

#[derive(Debug)]
pub enum TableError {
    Dat(crate::dat::DatError),
    Loader(LoaderError),
    /// A required labeled group is missing (reference would message-box).
    MissingGroup(&'static [u8]),
    /// A required float/short attribute is missing (reference UB).
    MissingAttribute {
        group: i32,
        tag: i16,
    },
}

impl core::fmt::Display for TableError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TableError::Dat(e) => write!(f, "{e}"),
            TableError::Loader(e) => write!(f, "{e}"),
            TableError::MissingGroup(name) => {
                write!(
                    f,
                    "table can't find group {}",
                    String::from_utf8_lossy(name)
                )
            }
            TableError::MissingAttribute { group, tag } => {
                write!(f, "missing attribute {tag} in group {group}")
            }
        }
    }
}

impl std::error::Error for TableError {}

impl From<crate::dat::DatError> for TableError {
    fn from(e: crate::dat::DatError) -> Self {
        TableError::Dat(e)
    }
}

impl From<LoaderError> for TableError {
    fn from(e: LoaderError) -> Self {
        TableError::Loader(e)
    }
}

type BuildResult<T> = Result<T, TableError>;

/// Port of the construction-time writes into the loaded DAT buffer.
///
/// `TRamp`'s constructor computes `ramp_plane_type::FieldForce` in place:
/// its `RampPlane` pointer aliases the raw 1300 float array, so after table
/// construction the group's bytes hold the computed gravity field, and the
/// table dump observes those values instead of the raw file bytes. Call this
/// after [`build_table`] and before dumping.
pub fn apply_dat_mutations(dat: &mut DatFile, table: &Table) {
    let mult = table.constants.gravity_dir_vect_mult;
    for comp in &table.components {
        if comp.kind != ComponentKind::Ramp {
            continue;
        }
        let group = comp.group_index as usize;
        for entry_index in 0..dat.groups[group].entries.len() {
            let entry_type = dat.groups[group].entries[entry_index].entry_type;
            if entry_type == FieldTypes::FloatArray {
                if let Some(bytes) = dat.groups[group].entries[entry_index].data.bytes_mut() {
                    let arr = crate::dat::float_array(bytes);
                    if arr.first().map(|v| v.floor() as i16) == Some(1300) {
                        let plane_count = arr[1].floor() as usize;
                        for p in 0..plane_count {
                            // Raw array layout: [0] tag, [1] plane count,
                            // then 13 floats per plane (base = 2 + p*13):
                            // GravityAngle1 (base+9), GravityAngle2
                            // (base+10), FieldForce (base+11/12).
                            let base = 2 + p * 13;
                            let angle1 = arr[base + 9];
                            let angle2 = arr[base + 10];
                            let force_x = angle2.cos() * angle1.sin() * mult;
                            let force_y = angle2.sin() * angle1.sin() * mult;
                            let off = (base + 11) * 4;
                            bytes[off..off + 4].copy_from_slice(&force_x.to_le_bytes());
                            bytes[off + 4..off + 8].copy_from_slice(&force_y.to_le_bytes());
                        }
                        break;
                    }
                }
            }
            if entry_type > FieldTypes::FloatArray {
                break;
            }
        }
    }
}

/// Builds the table graph, mirroring `TPinballTable::TPinballTable`.
pub fn build_table(dat: &DatFile, full_tilt_mode: bool) -> BuildResult<Table> {
    let mut b = Builder {
        loader: Loader::new(dat),
        full_tilt_mode,
        components: Vec::new(),
        flippers: Vec::new(),
        constants: TableConstants {
            player_count: 0,
            current_player: 0,
            ball_count: 0,
            max_ball_count: 3,
            plunger_position: Vec2::default(),
            gravity_dir_vect_mult: 0.0,
            gravity_angle_x: 0.0,
            gravity_angle_y: 0.0,
            collision_comp_offset: 0.0,
            table_layer_gravity_mult: 0.0,
            gravity_dir_x: 0.0,
            gravity_dir_y: 0.0,
        },
    };

    b.build_ball()?; // AddBall({0,0}) then Disable()
    b.build_table_layer()?;
    b.new_component(ComponentKind::LightGroup, 0, false)?; // LightGroup

    // score::create("score1")/ballcount1/player_number1 are not components.
    b.constants.max_ball_count = 3;

    let group_index_objects = b.loader.query_handle(b"table_objects");
    if group_index_objects < 0 {
        return Err(TableError::MissingGroup(b"table_objects"));
    }
    let objects = b.loader.query_iattribute(group_index_objects, 1025)?;
    for pair in objects.as_chunks::<2>().0 {
        let object_type = pair[0];
        let group_index = i32::from(pair[1]);
        match object_type {
            1000 | 1010 => {
                b.collision_component(ComponentKind::Wall, group_index, true)?;
            }
            1001 => {
                b.build_plunger(group_index)?;
            }
            1002 => {
                // TLight; the LightGroup list wiring is not observable in
                // the dump, so only the component is created.
                b.light_component(group_index)?;
            }
            1003 | 1004 => {
                b.build_flipper(group_index)?;
            }
            1005 => {
                let idx = b.collision_component(ComponentKind::Bumper, group_index, true)?;
                // TBumper: TimerTime = 407 attr (runtime constant, not dumped).
                b.float_attr(group_index, 407)?;
                b.components[idx].bmp_index = 0;
            }
            1006 => {
                b.collision_component(ComponentKind::PopupTarget, group_index, true)?;
                b.float_attr(group_index, 407)?;
            }
            1007 => {
                b.collision_component(ComponentKind::Drain, group_index, true)?;
                b.float_attr(group_index, 407)?;
            }
            1011 => {
                let idx = b.collision_component(ComponentKind::Blocker, group_index, true)?;
                let c = &mut b.components[idx];
                c.message_field = 0;
                c.active_flag = 0;
                c.collision.as_mut().expect("collision component").threshold = 1_000_000_000.0;
            }
            1012 => {
                b.build_kickout(group_index, true)?;
            }
            1013 => {
                let idx = b.collision_component(ComponentKind::Gate, group_index, true)?;
                b.components[idx].active_flag = 1;
                // SpriteSet(0) + control::handler(Reset): runtime only.
            }
            1014 => {
                let idx = b.collision_component(ComponentKind::Kickback, group_index, true)?;
                let c = &mut b.components[idx];
                c.message_field = 0;
                c.active_flag = 1;
                c.collision.as_mut().expect("collision component").threshold = 1_000_000_000.0;
            }
            1015 => {
                // TRollover(table, groupIndex): createWall=false, then
                // build_walls (600 and 603, both at offset 0).
                let idx = b.collision_component(ComponentKind::Rollover, group_index, false)?;
                let mut visual = Visual::default_vsi();
                b.loader.query_visual(group_index, 0, &mut visual)?;
                let collision_group = visual.collision_group;
                let arr1 = b.loader.query_float_attribute(group_index, 0, 600)?;
                b.install_wall(&arr1, idx, collision_group, 0.0, 600);
                let arr2 = b.loader.query_float_attribute(group_index, 0, 603)?;
                b.install_wall(&arr2, idx, collision_group, 0.0, 603);
            }
            1016 => {
                b.build_oneway(group_index)?;
            }
            1017 => {
                b.collision_component(ComponentKind::Sink, group_index, true)?;
                b.float_attr(group_index, 601)?;
                b.float_attr(group_index, 407)?;
            }
            1018 => {
                b.build_flag_spinner(group_index)?;
            }
            1019 => {
                let idx = b.collision_component(ComponentKind::SoloTarget, group_index, true)?;
                // TSoloTarget::Message(TSoloTargetEnable) flips ActiveFlag.
                b.components[idx].active_flag = 1;
            }
            1020 => {
                b.build_light_rollover(group_index)?;
            }
            1021 => {
                b.build_ramp(group_index)?;
            }
            1022 => {
                b.build_hole(group_index)?;
            }
            1023 => {
                b.build_demo(group_index)?;
            }
            1024 => {
                b.collision_component(ComponentKind::Tripwire, group_index, true)?;
            }
            1026 => {
                // TLightGroup: list building from the 1027 attribute is not
                // observable in the dump.
                b.new_component(ComponentKind::LightGroup, group_index, false)?;
                b.float_attr(group_index, 903)?;
            }
            1028 => {
                // TComponentGroup: its member list comes from find_component
                // lookups, also not observable in the dump.
                b.new_component(ComponentKind::ComponentGroup, group_index, false)?;
                b.short_attr(group_index, 1027)?;
            }
            1029 => {
                b.build_kickout(group_index, false)?;
            }
            1030 => {
                b.new_component(ComponentKind::LightBargraph, group_index, false)?;
                b.float_attr(group_index, 904)?;
            }
            1031 => {
                b.new_component(ComponentKind::Sound, group_index, true)?;
            }
            1032 => {
                b.new_component(ComponentKind::Timer, group_index, true)?;
            }
            1033 => {
                b.new_component(ComponentKind::TextBox, group_index, true)?;
                // Text box dimensions query `groupIndex + resolution` with
                // resolution 0 at dump time; runtime fields only.
            }
            _ => continue,
        }
    }

    Ok(Table {
        components: b.components,
        flippers: b.flippers,
        constants: b.constants,
        full_tilt_mode,
    })
}

struct Builder<'a> {
    loader: Loader<'a>,
    full_tilt_mode: bool,
    components: Vec<Component>,
    flippers: Vec<usize>,
    constants: TableConstants,
}

impl<'a> Builder<'a> {
    /// Port of the `TPinballComponent` constructor.
    fn new_component(
        &mut self,
        kind: ComponentKind,
        group_index: i32,
        load_visuals: bool,
    ) -> BuildResult<usize> {
        let name = if group_index >= 0 {
            self.loader.query_name(group_index)?
        } else {
            Vec::new()
        };
        let mut sprites = Vec::new();
        if load_visuals && group_index >= 0 {
            let visual_count = self.loader.query_visual_states(group_index)?;
            for index in 0..i32::from(visual_count) {
                let mut visual = Visual::default_vsi();
                self.loader.query_visual(group_index, index, &mut visual)?;
                if visual.bmp.is_some() {
                    sprites.push(SpriteRef {
                        bmp: visual.bmp,
                        zmap: visual.zmap,
                    });
                }
            }
        }
        self.components.push(Component {
            kind,
            group_index,
            name,
            message_field: 0,
            active_flag: 0,
            collision: None,
            bmp_index: 0,
            edges: Vec::new(),
            sprites,
        });
        Ok(self.components.len() - 1)
    }

    /// Port of the `TCollisionComponent` constructor.
    fn collision_component(
        &mut self,
        kind: ComponentKind,
        group_index: i32,
        create_wall: bool,
    ) -> BuildResult<usize> {
        let idx = self.new_component(kind, group_index, true)?;
        self.components[idx].active_flag = 1;
        let mut visual = Visual::default_vsi();
        if group_index <= 0 {
            visual = Visual::default_vsi();
        } else {
            self.loader.query_visual(group_index, 0, &mut visual)?;
            if create_wall {
                let float_arr = self.loader.query_float_attribute(group_index, 0, 600)?;
                let offset = self.constants.collision_comp_offset;
                self.install_wall(&float_arr, idx, visual.collision_group, offset, 0);
            }
        }
        self.components[idx].collision = Some(CollisionFields {
            elasticity: visual.elasticity,
            smoothness: visual.smoothness,
            boost: visual.kicker.boost,
            threshold: visual.kicker.threshold,
        });
        Ok(idx)
    }

    /// Convenience for constructor-time attribute reads whose values only
    /// matter at runtime; validates presence like the reference's `*deref`.
    fn float_attr(&self, group_index: i32, tag: i16) -> BuildResult<Vec<f32>> {
        let arr = self.loader.query_float_attribute(group_index, 0, tag)?;
        if arr.is_empty() {
            return Err(TableError::MissingAttribute {
                group: group_index,
                tag,
            });
        }
        Ok(arr)
    }

    fn short_attr(&self, group_index: i32, tag: i16) -> BuildResult<Vec<i16>> {
        let arr = self.loader.query_iattribute(group_index, tag)?;
        if arr.is_empty() {
            return Err(TableError::MissingAttribute {
                group: group_index,
                tag,
            });
        }
        Ok(arr)
    }

    /// Port of `TEdgeSegment::install_wall` (grid placement omitted).
    fn install_wall(
        &mut self,
        float_arr: &[f32],
        comp: usize,
        collision_group: u32,
        offset: f32,
        _wall_value: usize,
    ) {
        let wall_type = float_arr[0].floor() as i32 - 1;
        match wall_type {
            0 => {
                // wall_type::Circle
                let center = Vec2::new(float_arr[1], float_arr[2]);
                let radius = offset + float_arr[3];
                let edge = Edge::Circle {
                    center,
                    radius: (radius * radius).sqrt(),
                    collision_group,
                };
                self.components[comp].edges.push(edge);
            }
            1 => {
                // wall_type::Line
                let mut edge = line_edge(
                    float_arr[1],
                    float_arr[2],
                    float_arr[3],
                    float_arr[4],
                    collision_group,
                );
                edge.offset(offset);
                self.components[comp].edges.push(edge);
            }
            _ => {
                let wall_type_i = wall_type;
                let mut prev_center = Vec2::new(
                    float_arr[2 * wall_type_i as usize - 1],
                    float_arr[2 * wall_type_i as usize],
                );
                for index in 0..wall_type_i as usize {
                    let base = 1 + 2 * index;
                    let (center_x2, center_y2) = if index as i32 >= wall_type_i - 1 {
                        (float_arr[1], float_arr[2])
                    } else {
                        (float_arr[base + 2], float_arr[base + 3])
                    };
                    let center = Vec2::new(float_arr[base], float_arr[base + 1]);
                    if offset != 0.0 {
                        let vec1 = Vec2::new(center.x - prev_center.x, center.y - prev_center.y);
                        let vec2 = Vec2::new(center_x2 - center.x, center_y2 - center.y);
                        let cross = cross_z(vec1, vec2);
                        if (cross > 0.0 && offset > 0.0) || (cross < 0.0 && offset < 0.0) {
                            let radius = offset * 1.001;
                            self.components[comp].edges.push(Edge::Circle {
                                center,
                                radius: (radius * radius).sqrt(),
                                collision_group,
                            });
                        }
                    }

                    let mut edge = line_edge(
                        float_arr[base],
                        float_arr[base + 1],
                        float_arr[base + 2],
                        float_arr[base + 3],
                        collision_group,
                    );
                    edge.offset(offset);
                    self.components[comp].edges.push(edge);
                    prev_center = center;
                }
            }
        }
    }

    /// Port of `TBall`'s constructor + `AddBall`/`Disable`.
    fn build_ball(&mut self) -> BuildResult<usize> {
        let idx = self.new_component(ComponentKind::Ball, -1, false)?;
        self.components[idx].active_flag = 1;

        // Full tilt: ball is ballN, where N[0,2] resolution
        let mut group_index = self.loader.query_handle(b"ball");
        if group_index < 0 {
            let name = format!("ball{}", LOADER_RESOLUTION);
            group_index = self.loader.query_handle(name.as_bytes());
        }
        if group_index < 0 {
            return Err(TableError::MissingGroup(b"ball"));
        }
        let radius = self.loader.query_float_attribute(group_index, 0, 500)?[0];

        // TBall pushes every visual state unconditionally (no null check).
        let visual_count = self.loader.query_visual_states(group_index)?;
        let mut sprites = Vec::new();
        for index in 0..i32::from(visual_count) {
            let mut visual = Visual::default_vsi();
            self.loader.query_visual(group_index, index, &mut visual)?;
            sprites.push(SpriteRef {
                bmp: visual.bmp,
                zmap: visual.zmap,
            });
        }
        let c = &mut self.components[idx];
        c.sprites = sprites;
        // TCollisionComponent(table, -1, false) -> default_vsi values.
        c.collision = Some(CollisionFields {
            elasticity: 0.6,
            smoothness: 0.95,
            boost: 0.0,
            threshold: 9.0e10,
        });
        self.constants.collision_comp_offset = radius;
        c.group_index = group_index;
        c.active_flag = 0; // AddBall() -> ball->Disable()
        Ok(idx)
    }

    /// Port of `TTableLayer`'s constructor.
    fn build_table_layer(&mut self) -> BuildResult<usize> {
        let idx = self.new_component(ComponentKind::TableLayer, -1, false)?;
        self.components[idx].active_flag = 1;

        let group_index = self.loader.query_handle(b"table");
        if group_index < 0 {
            return Err(TableError::MissingGroup(b"table"));
        }
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;

        // proj::recenter / render::set_background_zmap: runtime only.

        let table_angle_arr = self.loader.query_float_attribute(group_index, 0, 305);
        let table_angle_arr = table_angle_arr.ok().filter(|arr| arr.len() >= 3);
        if let Some(arr) = table_angle_arr {
            self.constants.gravity_dir_vect_mult = arr[0];
            self.constants.gravity_angle_x = arr[1];
            self.constants.gravity_angle_y = arr[2];
        } else {
            self.constants.gravity_dir_vect_mult = 25.0;
            self.constants.gravity_angle_x = 0.5;
            // f32 1.570796f from the reference source (not FRAC_PI_2)
            self.constants.gravity_angle_y = f32::from_bits(0x3fc9_0fd8);
        }

        self.constants.gravity_dir_x = self.constants.gravity_angle_y.cos()
            * self.constants.gravity_angle_x.sin()
            * self.constants.gravity_dir_vect_mult;
        self.constants.gravity_dir_y = self.constants.gravity_angle_y.sin()
            * self.constants.gravity_angle_x.sin()
            * self.constants.gravity_dir_vect_mult;

        // Full tilt hack - GraityMult should be 0.2
        if !self.full_tilt_mode {
            self.constants.table_layer_gravity_mult =
                self.loader.query_float_attribute(group_index, 0, 701)?[0];
        } else {
            self.constants.table_layer_gravity_mult = 0.2;
        }

        let threshold = visual.kicker.threshold;
        let collision_group = visual.collision_group;
        let edge_points = visual.float_arr.clone();
        let count = visual.float_arr_count;
        {
            let c = &mut self.components[idx];
            c.collision = Some(CollisionFields {
                elasticity: 0.6,
                smoothness: 0.95,
                boost: 15.0,
                threshold,
            });
            // Boundary lines from the 600 float array: edgePoints[i+1] ->
            // edgePoints[i], no offset.
            for i in 0..count as usize {
                let (x0, y0) = (edge_points[2 * (i + 1)], edge_points[2 * (i + 1) + 1]);
                let (x1, y1) = (edge_points[2 * i], edge_points[2 * i + 1]);
                let edge = line_edge(x0, y0, x1, y1, collision_group);
                c.edges.push(edge);
            }
        }
        Ok(idx)
    }

    /// Port of `TLight`'s constructor (light list wiring omitted).
    fn light_component(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.new_component(ComponentKind::Light, group_index, true)?;
        // TLight::Reset + the 900/901 flash delays: runtime only.
        self.float_attr(group_index, 900)?;
        self.float_attr(group_index, 901)?;
        Ok(idx)
    }

    /// Port of `TPlunger`'s constructor.
    fn build_plunger(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Plunger, group_index, true)?;
        {
            let collision = self.components[idx]
                .collision
                .as_mut()
                .expect("collision component");
            collision.boost = 0.0;
            collision.threshold = 1_000_000_000.0;
            collision.elasticity = 0.5;
            collision.smoothness = 0.5;
        }
        // MaxPullback/PullbackIncrement: 50 (FT) vs 100 with floored increment
        // (3DPB); PullbackDelay = 0.025 — runtime constants.
        let plunger_pos = self.loader.query_float_attribute(group_index, 0, 601)?;
        self.constants.plunger_position = Vec2::new(plunger_pos[0], plunger_pos[1]);
        Ok(idx)
    }

    /// Port of `TFlipper`'s constructor (and `TFlipperEdge`).
    fn build_flipper(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Flipper, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;

        let coll_mult = self.loader.query_float_attribute(group_index, 0, 803)?[0];
        let retract_speed = self.loader.query_float_attribute(group_index, 0, 805)?[0];
        let extend_speed = self.loader.query_float_attribute(group_index, 0, 804)?[0];
        let vec_t2 = self.loader.query_float_attribute(group_index, 0, 802)?;
        let vec_t1 = self.loader.query_float_attribute(group_index, 0, 801)?;
        let origin_v = self.loader.query_float_attribute(group_index, 0, 800)?;
        let origin = Vec2::new(origin_v[0], origin_v[1]);

        let elasticity = visual.elasticity;
        let smoothness = visual.smoothness;
        let collision_group = visual.collision_group;

        // TFlipperEdge constructor
        let t1_src = Vec2::new(vec_t1[0], vec_t1[1]);
        let t2_src = Vec2::new(vec_t2[0], vec_t2[1]);
        let mut vec_origin_t1 = Vec2::new(vec_t1[0] - origin.x, vec_t1[1] - origin.y);
        normalize_2d(&mut vec_origin_t1);
        let mut vec_origin_t2 = Vec2::new(vec_t2[0] - origin.x, vec_t2[1] - origin.y);
        normalize_2d(&mut vec_origin_t2);
        let _circlebase_radius = origin_v[2] + self.constants.collision_comp_offset;
        let _circle_t1_radius = vec_t1[2] + self.constants.collision_comp_offset;

        let mut angle_max = dot_product(vec_origin_t1, vec_origin_t2).acos();
        if cross_z(vec_origin_t1, vec_origin_t2) < 0.0 {
            angle_max = -angle_max;
        }

        // 3DPB: flipper speed is source-to-destination time in seconds; FT:
        // radians per second.
        let mut extend_speed = extend_speed;
        let mut retract_speed = retract_speed;
        if !self.full_tilt_mode {
            let angle_abs = angle_max.abs();
            retract_speed = angle_abs / retract_speed;
            extend_speed = angle_abs / extend_speed;
        }

        // The A1/A2/B1/B2 control points and DistanceDiv derived from the
        // perpendicular vectors only affect runtime behavior, which the dump
        // does not observe; they are ported with the P2 flipper physics.

        if angle_max <= 0.0 {
            extend_speed = -extend_speed;
        } else {
            retract_speed = -retract_speed;
        }

        let c = &mut self.components[idx];
        c.edges.push(Edge::Flipper {
            origin,
            t1_src,
            t2_src,
            angle_max,
            extend_speed,
            move_speed: 0.0,
            retract_speed,
            collision_mult: coll_mult,
            elasticity,
            smoothness,
            collision_group,
        });
        c.bmp_index = 0;
        self.flippers.push(idx);
        Ok(idx)
    }

    /// Port of `TKickout`'s constructor.
    fn build_kickout(&mut self, group_index: i32, some_flag: bool) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Kickout, group_index, false)?;
        if !some_flag {
            self.components[idx].active_flag = 0;
        }
        self.components[idx].message_field = 0;

        let field_mult = self.loader.query_float_attribute(group_index, 0, 305)?[0];
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;

        let mut radius_sq =
            self.loader.query_float_attribute(group_index, 0, 306)?[0] * visual.float_arr[2];
        if radius_sq == 0.0 {
            radius_sq = 0.001;
        }
        let center = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
        let edge = Edge::Circle {
            center,
            radius: (radius_sq * radius_sq).sqrt(),
            collision_group: visual.collision_group,
        };
        self.components[idx].edges.push(edge);
        // Field circle + throw parameters: runtime only.
        let _ = field_mult;
        Ok(idx)
    }

    /// Port of `TOneway`'s constructor.
    fn build_oneway(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Oneway, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let offset = self.constants.collision_comp_offset;
        if visual.float_arr_count == 2 {
            let line_pt2 = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
            let line_pt1 = Vec2::new(visual.float_arr[2], visual.float_arr[3]);

            let mut edge = line_edge(
                line_pt2.x,
                line_pt2.y,
                line_pt1.x,
                line_pt1.y,
                visual.collision_group,
            );
            edge.offset(offset);
            self.components[idx].edges.push(edge);

            let mut edge = line_edge(
                line_pt1.x,
                line_pt1.y,
                line_pt2.x,
                line_pt2.y,
                visual.collision_group,
            );
            edge.offset(-offset * 0.8);
            self.components[idx].edges.push(edge);
        }
        Ok(idx)
    }

    /// Port of `TFlagSpinner`'s constructor.
    fn build_flag_spinner(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::FlagSpinner, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let end = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
        let start = Vec2::new(visual.float_arr[2], visual.float_arr[3]);
        let cg = visual.collision_group;
        {
            let c = &mut self.components[idx];
            c.edges.push(line_edge(start.x, start.y, end.x, end.y, cg));
            c.edges.push(line_edge(end.x, end.y, start.x, start.y, cg));
        }
        // Speed constants (1200/1201/1202): runtime only.
        Ok(idx)
    }

    /// Port of `THole`'s constructor.
    fn build_hole(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Hole, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;

        let mut radius_sq =
            self.loader.query_float_attribute(group_index, 0, 306)?[0] * visual.float_arr[2];
        if radius_sq == 0.0 {
            radius_sq = 0.001;
        }
        let center = Vec2::new(visual.float_arr[0], visual.float_arr[1]);
        let edge = Edge::Circle {
            center,
            radius: (radius_sq * radius_sq).sqrt(),
            collision_group: visual.collision_group,
        };
        self.components[idx].edges.push(edge);
        // ZSetValue, CollisionMask (FT: 1 << value), field circle: runtime.
        Ok(idx)
    }

    /// Port of `TDemo`'s constructor.
    fn build_demo(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Demo, group_index, false)?;
        self.components[idx].active_flag = 0;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let collision_group = visual.collision_group;
        let offset = self.constants.collision_comp_offset;
        for tag in [1400, 1401, 1402, 1403] {
            let arr = self.loader.query_float_attribute(group_index, 0, tag)?;
            self.install_wall(&arr, idx, collision_group, 0.0, tag as usize);
        }
        let arr = self.loader.query_float_attribute(group_index, 0, 1404)?;
        self.install_wall(&arr, idx, collision_group, offset, 1404);
        Ok(idx)
    }

    /// Port of `TLightRollover`'s constructor (base `TRollover` without a
    /// wall, then `build_walls`).
    fn build_light_rollover(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::LightRollover, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let collision_group = visual.collision_group;
        let arr1 = self.loader.query_float_attribute(group_index, 0, 600)?;
        self.install_wall(&arr1, idx, collision_group, 0.0, 600);
        let arr2 = self.loader.query_float_attribute(group_index, 0, 603)?;
        self.install_wall(&arr2, idx, collision_group, 0.0, 603);
        self.float_attr(group_index, 407)?;
        Ok(idx)
    }

    /// Port of `TRamp`'s constructor.
    fn build_ramp(&mut self, group_index: i32) -> BuildResult<usize> {
        let idx = self.collision_component(ComponentKind::Ramp, group_index, false)?;
        let mut visual = Visual::default_vsi();
        self.loader.query_visual(group_index, 0, &mut visual)?;
        let ramp_collision_group = visual.collision_group;

        let planes_arr = self.loader.query_float_attribute(group_index, 0, 1300)?;
        let plane_count = planes_arr[0].floor() as usize;
        // ramp_plane_type: BallCollisionOffset (3 floats), V1, V2, V3
        // (2 each), GravityAngle1, GravityAngle2, FieldForce (2) = 13 floats.
        let planes: Vec<RampPlaneCorner> = (0..plane_count)
            .map(|p| {
                let base = 1 + p * 13;
                RampPlaneCorner {
                    v1: Vec2::new(planes_arr[base + 3], planes_arr[base + 4]),
                    v2: Vec2::new(planes_arr[base + 5], planes_arr[base + 6]),
                    v3: Vec2::new(planes_arr[base + 7], planes_arr[base + 8]),
                }
            })
            .collect();

        // Wall 0 (1303): [0] = collision group bits; points follow.
        let wall0_arr = self.loader.query_float_attribute(group_index, 0, 1303)?;
        let wall0_collision_group = 1u32.wrapping_shl(wall0_arr[0].floor() as u32);
        let wall0_pts = WallPoints {
            pt0: Vec2::new(wall0_arr[2], wall0_arr[3]),
            pt1: Vec2::new(wall0_arr[4], wall0_arr[5]),
        };
        {
            let edge = line_edge(
                wall0_pts.pt1.x,
                wall0_pts.pt1.y,
                wall0_pts.pt0.x,
                wall0_pts.pt0.y,
                wall0_collision_group,
            );
            self.components[idx].edges.push(edge);
        }

        // Walls 1/2 (1301/1302): [0] group bits, [1] enabled, [2..6] wall
        // points, [7] ball offset.
        let mut wall_ends = [Vec2::default(); 2];
        let mut wall_starts = [Vec2::default(); 2];
        let mut wall_groups = [0u32; 2];
        for (w, tag) in [1301, 1302].into_iter().enumerate() {
            let arr = self.loader.query_float_attribute(group_index, 0, tag)?;
            // arr[1]: wall enabled flag — a disabled wall's plane edges get
            // collision group 0 and are skipped; arr[7] (ball offset) is a
            // runtime field.
            let enabled = arr[1].floor() as i32 != 0;
            wall_groups[w] = if enabled {
                1u32.wrapping_shl(arr[0].floor() as u32)
            } else {
                0
            };
            let pts = WallPoints {
                pt0: Vec2::new(arr[3], arr[4]),
                pt1: Vec2::new(arr[5], arr[6]),
            };
            let mut wall_end = Vec2::default();
            let mut wall_start = Vec2::default();
            find_closest_edge(&planes, &pts, &mut wall_end, &mut wall_start);
            wall_ends[w] = wall_end;
            wall_starts[w] = wall_start;
            let edge = line_edge(
                wall_start.x,
                wall_start.y,
                wall_end.x,
                wall_end.y,
                ramp_collision_group,
            );
            self.components[idx].edges.push(edge);
        }

        // Plane edges: 3 lines per plane, collision group by endpoint match.
        for plane in &planes {
            let corners = [plane.v1, plane.v2, plane.v3];
            let order = [corners[0], corners[1], corners[2], corners[0]];
            for pt in 0..3 {
                let point1 = order[pt];
                let point2 = order[pt + 1];
                let collision_group = if point1 == wall_ends[0] && point2 == wall_starts[0] {
                    wall_groups[0]
                } else if point1 == wall_ends[1] && point2 == wall_starts[1] {
                    wall_groups[1]
                } else {
                    ramp_collision_group
                };
                if collision_group != 0 {
                    let edge = line_edge(point1.x, point1.y, point2.x, point2.y, collision_group);
                    self.components[idx].edges.push(edge);
                }
            }
            // plane.FieldForce: runtime only.
        }
        Ok(idx)
    }
}
