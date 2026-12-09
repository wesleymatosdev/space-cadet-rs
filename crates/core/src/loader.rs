// SPDX-License-Identifier: MIT
//! Table data queries over a parsed [`DatFile`], ported from the reference
//! `loader.cpp`.
//!
//! This mirrors `loader::loadfrom` (sound list derivation) and the
//! `query_*` / `material` / `kicker` / `state_id` family used to build the
//! table components. Sound loading (`Sound::LoadWaveFile`) is deliberately
//! out of scope here — the shell owns audio; only the group-index mapping is
//! reproduced.

use crate::dat::{short_array, short_value, DatFile, FieldTypes};

/// The `fullscrn::GetResolution()` value at `pb::init` time: the reference
/// global defaults to 0 and is only updated later by the shell, so every
/// loader query in the dump path uses resolution 0.
pub const LOADER_RESOLUTION: u32 = 0;

/// Kicker attributes from a 400-tagged material block
/// (`visualStruct::Kicker`).
#[derive(Debug, Clone)]
pub struct VisualKicker {
    pub threshold: f32,
    pub boost: f32,
    pub throw_ball_mult: f32,
    pub throw_ball_direction: [f32; 3],
    pub throw_ball_angle_mult: f32,
    pub hard_hit_sound_id: i32,
}

impl Default for VisualKicker {
    fn default() -> Self {
        Self {
            threshold: 9.0e10, // 8.9999999e10f == 9e10f at f32 precision
            boost: 0.0,
            throw_ball_mult: 0.0,
            throw_ball_direction: [0.0; 3],
            throw_ball_angle_mult: 0.0,
            hard_hit_sound_id: 0,
        }
    }
}

/// Port of `visualStruct`.
#[derive(Debug, Clone, Default)]
pub struct Visual {
    pub collision_group: u32,
    pub kicker: VisualKicker,
    pub smoothness: f32,
    pub elasticity: f32,
    /// `FloatArr` contents: the 600-tagged float array minus its two header
    /// floats. Empty when the group has no such array.
    pub float_arr: Vec<f32>,
    /// `FloatArrCount` as computed by the reference.
    pub float_arr_count: i32,
    pub soft_hit_sound_id: i32,
    /// Bitmap arena index from `GetBitmap(stateId)` at the loader resolution.
    pub bmp: Option<u32>,
    /// Z-map arena index from `GetZMap(stateId)`.
    pub zmap: Option<u32>,
    pub sound_index3: i32,
    pub sound_index4: i32,
}

impl Visual {
    /// Port of `loader::default_vsi`.
    pub fn default_vsi() -> Self {
        Self {
            kicker: VisualKicker {
                threshold: 9.0e10, // 8.9999999e10f == 9e10f at f32 precision
                ..Default::default()
            },
            smoothness: 0.95,
            elasticity: 0.6,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoaderError {
    BadGroup(i32),
    NoTypeField(i32),
    WrongType { group: i32, expected: i16 },
    NoAttributesField(i32),
    UnrecognizedAttribute(i32),
    WallsMismatch(i32),
    StateIndexOutOfRange(i32),
    FloatAttributeNotFound(i32),
    MaterialFailure(i32),
    KickerFailure(i32),
    StateIdFailure(i32),
}

impl core::fmt::Display for LoaderError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            LoaderError::BadGroup(g) => write!(f, "bad handle: group {g}"),
            LoaderError::NoTypeField(g) => write!(f, "no type field in group {g}"),
            LoaderError::WrongType { group, expected } => {
                write!(f, "wrong type in group {group}: {expected} expected")
            }
            LoaderError::NoAttributesField(g) => write!(f, "no attributes field in group {g}"),
            LoaderError::UnrecognizedAttribute(v) => write!(f, "unrecognized attribute {v}"),
            LoaderError::WallsMismatch(g) => {
                write!(f, "# walls doesn't match data size (group {g})")
            }
            LoaderError::StateIndexOutOfRange(g) => write!(f, "state_index out of range ({g})"),
            LoaderError::FloatAttributeNotFound(g) => {
                write!(f, "float attribute not found (group {g})")
            }
            LoaderError::MaterialFailure(g) => write!(f, "loader_material() reports failure ({g})"),
            LoaderError::KickerFailure(g) => write!(f, "loader_kicker() reports failure ({g})"),
            LoaderError::StateIdFailure(g) => write!(f, "loader_state_id() reports failure ({g})"),
        }
    }
}

impl std::error::Error for LoaderError {}

pub type LoaderResult<T> = Result<T, LoaderError>;

/// Query layer over one loaded DAT (`loader_table` in the reference).
pub struct Loader<'a> {
    pub dat: &'a DatFile,
    /// Sound list derived by `loadfrom`: `sound_groups[i]` is the DAT group
    /// of loader sound `i`; index 0 is unused, sounds are 1-based.
    pub sound_groups: Vec<i32>,
}

impl<'a> Loader<'a> {
    /// Port of `loader::loadfrom`: groups whose first `ShortValue` entry is
    /// 202 become sounds, in group order (capped at 64 sounds).
    pub fn new(dat: &'a DatFile) -> Self {
        let mut sound_groups = Vec::with_capacity(65);
        sound_groups.push(0);
        for group_index in 0..dat.groups.len() {
            let is_sound = dat
                .field(group_index, FieldTypes::ShortValue)
                .and_then(short_value)
                .is_some_and(|value| value == 202);
            if is_sound && sound_groups.len() < 65 {
                sound_groups.push(group_index as i32);
            }
        }
        Self { dat, sound_groups }
    }

    /// Port of `loader::get_sound_id` (mapping only; no wave loading).
    pub fn get_sound_id(&self, group_index: i32) -> i16 {
        (1..self.sound_groups.len() as i16)
            .find(|&i| self.sound_groups[i as usize] == group_index)
            .unwrap_or(-1)
    }

    /// Port of `loader::query_handle`.
    pub fn query_handle(&self, name: &[u8]) -> i32 {
        self.dat.record_labeled(name)
    }

    /// Port of `loader::query_visual_states`.
    pub fn query_visual_states(&self, group_index: i32) -> LoaderResult<i16> {
        let group = self.group(group_index)?;
        let arr = self
            .dat
            .field(group, FieldTypes::ShortArray)
            .map(short_array)
            .unwrap_or_default();
        Ok(if arr.first() == Some(&100) {
            arr.get(1).copied().unwrap_or(1)
        } else {
            1
        })
    }

    /// Port of `loader::query_name`.
    pub fn query_name(&self, group_index: i32) -> LoaderResult<Vec<u8>> {
        let group = self.group(group_index)?;
        Ok(self
            .dat
            .field(group, FieldTypes::GroupName)
            .map(crate::dat::c_string)
            .unwrap_or_default())
    }

    fn group(&self, group_index: i32) -> LoaderResult<usize> {
        if group_index < 0 {
            return Err(LoaderError::BadGroup(group_index));
        }
        Ok(group_index as usize)
    }

    /// Port of `loader::query_iattribute`: the first `ShortArray` whose
    /// first value is `first_value`, minus its header element.
    pub fn query_iattribute(&self, group_index: i32, first_value: i16) -> LoaderResult<Vec<i16>> {
        let group = self.group(group_index)?;
        for skip in 0.. {
            let Some(bytes) = self.dat.field_nth(group, FieldTypes::ShortArray, skip) else {
                break;
            };
            let arr = short_array(bytes);
            if arr.first() == Some(&first_value) {
                return Ok(arr.into_iter().skip(1).collect());
            }
        }
        Err(LoaderError::NoAttributesField(group_index))
    }

    fn state_id(&self, group_index: i32, group_index_offset: i32) -> LoaderResult<i32> {
        let visual_state = self.query_visual_states(group_index)?;
        if visual_state <= 0 {
            return Err(LoaderError::StateIndexOutOfRange(group_index));
        }
        let group = self.group(group_index)?;
        let value = self
            .dat
            .field(group, FieldTypes::ShortValue)
            .and_then(short_value)
            .ok_or(LoaderError::NoTypeField(group_index))?;
        if value != 200 {
            return Err(LoaderError::WrongType {
                group: group_index,
                expected: 200,
            });
        }
        if group_index_offset > i32::from(visual_state) {
            return Err(LoaderError::StateIndexOutOfRange(group_index));
        }
        if group_index_offset == 0 {
            return Ok(group_index);
        }

        let state = group_index + group_index_offset;
        let value = self
            .dat
            .field(state as usize, FieldTypes::ShortValue)
            .and_then(short_value)
            .ok_or(LoaderError::NoTypeField(state))?;
        if value != 201 {
            return Err(LoaderError::WrongType {
                group: state,
                expected: 201,
            });
        }
        Ok(state)
    }

    /// Port of `loader::query_float_attribute(groupIndex, offset, firstValue)`:
    /// returns the matched float array minus its header element.
    pub fn query_float_attribute(
        &self,
        group_index: i32,
        group_index_offset: i32,
        first_value: i16,
    ) -> LoaderResult<Vec<f32>> {
        let state_id = self.state_id(group_index, group_index_offset)?;
        for skip in 0.. {
            let Some(bytes) = self
                .dat
                .field_nth(state_id as usize, FieldTypes::FloatArray, skip)
            else {
                break;
            };
            let arr = crate::dat::float_array(bytes);
            if arr.first().map(|v| v.floor() as i16) == Some(first_value) {
                return Ok(arr.into_iter().skip(1).collect());
            }
        }
        Err(LoaderError::FloatAttributeNotFound(group_index))
    }

    /// Port of the defaulted `loader::query_float_attribute` overload:
    /// returns `default_value` when the attribute is missing.
    pub fn query_float_attribute_or(
        &self,
        group_index: i32,
        group_index_offset: i32,
        first_value: i16,
        default_value: f32,
    ) -> LoaderResult<f32> {
        let state_id = self.state_id(group_index, group_index_offset)?;
        for skip in 0.. {
            let Some(bytes) = self
                .dat
                .field_nth(state_id as usize, FieldTypes::FloatArray, skip)
            else {
                break;
            };
            let arr = crate::dat::float_array(bytes);
            if arr.first().map(|v| v.floor() as i16) == Some(first_value) {
                return Ok(arr[1]);
            }
        }
        Ok(default_value)
    }

    /// Port of `loader::material`.
    fn material(&self, group_index: i32, visual: &mut Visual) -> LoaderResult<()> {
        let group = self.group(group_index)?;
        let value = self
            .dat
            .field(group, FieldTypes::ShortValue)
            .and_then(short_value)
            .ok_or(LoaderError::NoTypeField(group_index))?;
        if value != 300 {
            return Err(LoaderError::WrongType {
                group: group_index,
                expected: 300,
            });
        }
        let Some(bytes) = self.dat.field(group, FieldTypes::FloatArray) else {
            return Err(LoaderError::NoAttributesField(group_index));
        };
        let float_arr = crate::dat::float_array(bytes);
        let mut index = 0usize;
        while index < float_arr.len() {
            match float_arr[index].floor() as i32 {
                301 => visual.smoothness = float_arr[index + 1],
                302 => visual.elasticity = float_arr[index + 1],
                304 => {
                    visual.soft_hit_sound_id =
                        i32::from(self.get_sound_id(float_arr[index + 1].floor() as i32))
                }
                _ => return Err(LoaderError::UnrecognizedAttribute(group_index)),
            }
            index += 2;
        }
        Ok(())
    }

    /// Port of `loader::kicker`.
    fn kicker(&self, group_index: i32, kicker: &mut VisualKicker) -> LoaderResult<()> {
        let group = self.group(group_index)?;
        let value = self
            .dat
            .field(group, FieldTypes::ShortValue)
            .and_then(short_value)
            .ok_or(LoaderError::NoTypeField(group_index))?;
        if value != 400 {
            return Err(LoaderError::WrongType {
                group: group_index,
                expected: 400,
            });
        }
        let Some(bytes) = self.dat.field(group, FieldTypes::FloatArray) else {
            return Err(LoaderError::NoAttributesField(group_index));
        };
        let float_arr = crate::dat::float_array(bytes);
        let mut index = 0usize;
        if float_arr.is_empty() {
            return Ok(());
        }
        while index < float_arr.len() {
            let floor_val = float_arr[index].floor() as i32;
            match floor_val {
                401 => kicker.threshold = float_arr[index + 1],
                402 => kicker.boost = float_arr[index + 1],
                403 => kicker.throw_ball_mult = float_arr[index + 1],
                404 => {
                    kicker.throw_ball_direction = [
                        float_arr[index + 1],
                        float_arr[index + 2],
                        float_arr[index + 3],
                    ];
                    index += 4;
                    continue;
                }
                405 => kicker.throw_ball_angle_mult = float_arr[index + 1],
                406 => {
                    kicker.hard_hit_sound_id =
                        i32::from(self.get_sound_id(float_arr[index + 1].floor() as i32))
                }
                _ => return Err(LoaderError::KickerFailure(group_index)),
            }
            index += 2;
        }
        Ok(())
    }

    /// Port of `loader::query_visual`.
    pub fn query_visual(
        &self,
        group_index: i32,
        group_index_offset: i32,
        visual: &mut Visual,
    ) -> LoaderResult<()> {
        *visual = Visual::default_vsi();
        let state_id = self.state_id(group_index, group_index_offset)?;

        visual.bmp = self.bitmap_arena(state_id as usize);
        visual.zmap = self.zmap_arena(state_id as usize);

        if let Some(bytes) = self.dat.field(state_id as usize, FieldTypes::ShortArray) {
            let short_arr = short_array(bytes);
            let mut index = 0usize;
            while index < short_arr.len() {
                match short_arr[index] {
                    100 => {
                        if group_index_offset != 0 {
                            return Err(LoaderError::StateIndexOutOfRange(group_index));
                        }
                    }
                    300 => self.material(i32::from(short_arr[index + 1]), visual)?,
                    304 => {
                        visual.soft_hit_sound_id =
                            i32::from(self.get_sound_id(i32::from(short_arr[index + 1])))
                    }
                    400 => self.kicker(i32::from(short_arr[index + 1]), &mut visual.kicker)?,
                    406 => {
                        visual.kicker.hard_hit_sound_id =
                            i32::from(self.get_sound_id(i32::from(short_arr[index + 1])))
                    }
                    602 => visual.collision_group |= 1u32.wrapping_shl(short_arr[index + 1] as u32),
                    1100 => {
                        visual.sound_index4 =
                            i32::from(self.get_sound_id(i32::from(short_arr[index + 1])))
                    }
                    1101 => {
                        visual.sound_index3 =
                            i32::from(self.get_sound_id(i32::from(short_arr[index + 1])))
                    }
                    1500 => {
                        index += 7;
                    }
                    _ => {
                        return Err(LoaderError::UnrecognizedAttribute(i32::from(
                            short_arr[index],
                        )))
                    }
                }
                index += 2;
            }
        }

        if visual.collision_group == 0 {
            visual.collision_group = 1;
        }
        let Some(bytes) = self.dat.field(state_id as usize, FieldTypes::FloatArray) else {
            return Ok(());
        };
        let float_arr = crate::dat::float_array(bytes);
        if float_arr.first().copied() != Some(600.0) {
            return Ok(());
        }

        let mut float_arr_count = self
            .dat
            .field_size(state_id as usize, FieldTypes::FloatArray)
            / 4
            / 2
            - 2;
        let float_val = float_arr[1].floor() as i32 - 1;
        match float_val {
            0 => float_arr_count = 1,
            1 => float_arr_count = 2,
            _ => {
                if float_val != float_arr_count {
                    return Err(LoaderError::WallsMismatch(group_index));
                }
            }
        }

        visual.float_arr_count = float_arr_count;
        visual.float_arr = float_arr.into_iter().skip(2).collect();
        Ok(())
    }

    /// Arena index of the group's resolution-0 bitmap (identity used by the
    /// dump's sprite mapping).
    fn bitmap_arena(&self, group_index: usize) -> Option<u32> {
        self.dat.groups[group_index].bitmap_arena(LOADER_RESOLUTION)
    }

    fn zmap_arena(&self, group_index: usize) -> Option<u32> {
        self.dat.groups[group_index].zmap_arena(LOADER_RESOLUTION)
    }
}
