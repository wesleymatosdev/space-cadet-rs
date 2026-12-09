// SPDX-License-Identifier: MIT
//! DAT file parser, ported from the reference `partman.cpp` / `GroupData.cpp`.
//!
//! Parses `PINBALL.DAT` (and `CADET.DAT`/`DEMO.DAT`) into groups of typed
//! entries, decoding bitmap and z-map entries the way the reference loader
//! does (spliced bitmaps are split into an indexed bitmap plus a depth map;
//! z-maps are flipped horizontally on load). The crate does no I/O: callers
//! pass the raw file bytes.
//!
//! Entry types follow `FieldTypes`; per-type fixed field sizes follow
//! `partman::_field_size`. All integers in the file are little-endian.

use crate::embedded_font;

/// Entry type codes, port of `FieldTypes` (`GroupData.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i16)]
pub enum FieldTypes {
    ShortValue = 0,
    Bitmap8bit = 1,
    Unknown2 = 2,
    GroupName = 3,
    Unknown4 = 4,
    Palette = 5,
    Unknown6 = 6,
    Unknown7 = 7,
    Unknown8 = 8,
    String = 9,
    ShortArray = 10,
    FloatArray = 11,
    Bitmap16bit = 12,
}

impl TryFrom<i16> for FieldTypes {
    type Error = ();

    fn try_from(value: i16) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::ShortValue),
            1 => Ok(Self::Bitmap8bit),
            2 => Ok(Self::Unknown2),
            3 => Ok(Self::GroupName),
            4 => Ok(Self::Unknown4),
            5 => Ok(Self::Palette),
            6 => Ok(Self::Unknown6),
            7 => Ok(Self::Unknown7),
            8 => Ok(Self::Unknown8),
            9 => Ok(Self::String),
            10 => Ok(Self::ShortArray),
            11 => Ok(Self::FloatArray),
            12 => Ok(Self::Bitmap16bit),
            _ => Err(()),
        }
    }
}

/// Fixed field sizes per entry type (`partman::_field_size`); -1 = size is
/// stored in the file as a u32.
const FIELD_SIZES: [i32; 14] = [2, -1, 2, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 0];

/// `fullscrn::resolution_array[].TableWidth` for resolutions 0..=2; the
/// spliced-bitmap stride adjustment uses the source bitmap's resolution.
const TABLE_WIDTHS: [i32; 3] = [600, 752, 960];

/// 8-bit indexed bitmap, port of `gdrv_bitmap8` for the fields the loader
/// and the table dump consume. `stride`/`indexed_stride` equal the width for
/// spliced bitmaps and the reference's 4-byte-rounded stride otherwise.
#[derive(Debug, Clone)]
pub struct Bitmap8 {
    pub width: i32,
    pub height: i32,
    pub x_position: i32,
    pub y_position: i32,
    pub resolution: u32,
    pub stride: i32,
    pub indexed_stride: i32,
    /// Indexed pixel bytes (`IndexedBmpPtr`): `indexed_stride * height` for
    /// retained bitmaps.
    pub indexed: Vec<u8>,
}

/// 16-bit depth map, port of `zmap_header_type`. `data` holds
/// `stride * height` little-endian u16 depth values (post-flip).
#[derive(Debug, Clone)]
pub struct ZMap16 {
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub resolution: u32,
    pub data: Vec<u16>,
}

/// One typed group entry, port of `EntryData`. Media entries carry the
/// arena index of their decoded payload (the reference points at the same
/// object from both the entry and the per-resolution lookup).
#[derive(Debug, Clone)]
pub struct Entry {
    pub entry_type: FieldTypes,
    /// Field size as stored (`FieldSize`); font-injected and split entries
    /// use -1 like the reference's `EntryData(FieldTypes, char*)` constructor.
    pub field_size: i32,
    pub data: EntryData,
}

#[derive(Debug, Clone)]
pub enum EntryData {
    /// Raw bytes for every non-media type (shorts, strings, arrays, palette,
    /// unknown payloads).
    Bytes(Vec<u8>),
    /// Index into `DatFile::bitmaps`.
    Bitmap(u32),
    /// Index into `DatFile::zmaps`.
    ZMap(u32),
}

impl EntryData {
    fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            EntryData::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn bytes_mut(&mut self) -> Option<&mut Vec<u8>> {
        match self {
            EntryData::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

/// A group of entries, port of `GroupData`. Bitmaps/z-maps are kept in a
/// per-resolution lookup that mirrors the reference's `Bitmaps[3]`/`ZMaps[3]`.
#[derive(Debug, Clone, Default)]
pub struct GroupData {
    pub group_id: i32,
    /// `GroupName` entry payload if the group has one.
    pub group_name: Option<Vec<u8>>,
    pub entries: Vec<Entry>,
    /// Arena indices into `DatFile::bitmaps`, per resolution.
    bitmaps: [Option<u32>; 3],
    /// Arena indices into `DatFile::zmaps`, per resolution.
    zmaps: [Option<u32>; 3],
    needs_sort: bool,
}

impl GroupData {
    fn new(group_id: i32) -> Self {
        Self {
            group_id,
            ..Default::default()
        }
    }

    /// Port of `GroupData::AddEntry`. Spliced bitmaps are split into a
    /// bitmap + z-map pair that is added recursively (and mark the group for
    /// type-sorting in `finalize_group`); z-maps are flipped on the way in
    /// (`SetZMap`), matching the reference.
    fn add_entry(&mut self, entry: Entry, media: &mut MediaArena) -> Result<(), DatError> {
        match &entry.data {
            EntryData::Bytes(bytes) if entry.entry_type == FieldTypes::GroupName => {
                self.group_name = Some(c_string(bytes));
                self.entries.push(entry);
            }
            EntryData::Bitmap(_) if entry.entry_type == FieldTypes::Bitmap8bit => {
                let EntryData::Bitmap(arena) = entry.data else {
                    return Ok(());
                };
                if media
                    .splice_flags
                    .get(arena as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    // Get rid of spliced bitmap early on, to simplify the
                    // render pipeline: split, then re-run AddEntry on both
                    // halves like the reference's recursive calls.
                    self.needs_sort = true;
                    let (bmp_index, zmap_index) = media.split_spliced(arena)?;
                    let bmp = media.bitmap(bmp_index);
                    self.set_bitmap(bmp_index, bmp)?;
                    self.entries.push(Entry {
                        entry_type: FieldTypes::Bitmap8bit,
                        field_size: -1,
                        data: EntryData::Bitmap(bmp_index),
                    });
                    let zmap = media.zmap(zmap_index).clone();
                    self.set_zmap(zmap_index, &zmap);
                    self.entries.push(Entry {
                        entry_type: FieldTypes::Bitmap16bit,
                        field_size: -1,
                        data: EntryData::ZMap(zmap_index),
                    });
                } else {
                    self.set_bitmap(arena, media.bitmap(arena))?;
                    self.entries.push(entry);
                }
            }
            EntryData::ZMap(_) if entry.entry_type == FieldTypes::Bitmap16bit => {
                let EntryData::ZMap(arena) = entry.data else {
                    return Ok(());
                };
                media.flip_zmap(arena);
                self.set_zmap(arena, media.zmap(arena));
                self.entries.push(entry);
            }
            _ => self.entries.push(entry),
        }
        Ok(())
    }

    /// Port of `GroupData::SetBitmap` (override is an error, like the
    /// reference's assert).
    fn set_bitmap(&mut self, index: u32, bmp: &Bitmap8) -> Result<(), DatError> {
        let resolution = bmp.resolution.min(2) as usize;
        if self.bitmaps[resolution].is_some() {
            return Err(DatError::MediaOverride(self.group_id));
        }
        self.bitmaps[resolution] = Some(index);
        Ok(())
    }

    /// Port of `GroupData::SetZMap` (the horizontal flip happens before this
    /// in `AddEntry`).
    fn set_zmap(&mut self, index: u32, zmap: &ZMap16) {
        let resolution = zmap.resolution.min(2) as usize;
        self.zmaps[resolution] = Some(index);
    }

    /// Port of `GroupData::FinalizeGroup`.
    fn finalize_group(&mut self) {
        if self.needs_sort {
            self.needs_sort = false;
            // The reference uses std::sort on EntryType; entries of equal
            // type are interchangeable, so a stable sort is equivalent.
            self.entries.sort_by_key(|e| e.entry_type);
        }
    }

    /// Arena index of the group's bitmap at `resolution` (`GetBitmap`).
    pub fn bitmap_arena(&self, resolution: u32) -> Option<u32> {
        self.bitmaps
            .get(resolution.min(2) as usize)
            .copied()
            .flatten()
    }

    /// Arena index of the group's z-map at `resolution` (`GetZMap`).
    pub fn zmap_arena(&self, resolution: u32) -> Option<u32> {
        self.zmaps
            .get(resolution.min(2) as usize)
            .copied()
            .flatten()
    }
}

/// Bitmap/z-map storage shared by all groups while parsing; the arena
/// indices become the identity the table dump maps back to group indices
/// (the reference maps by pointer identity).
#[derive(Default)]
struct MediaArena {
    bitmaps: Vec<Bitmap8>,
    zmaps: Vec<ZMap16>,
    /// Parse-time spliced flags per bitmap in `bitmaps`.
    splice_flags: Vec<bool>,
}

impl MediaArena {
    fn bitmap(&self, index: u32) -> &Bitmap8 {
        &self.bitmaps[index as usize]
    }

    fn zmap(&self, index: u32) -> &ZMap16 {
        &self.zmaps[index as usize]
    }

    fn flip_zmap(&mut self, index: u32) {
        let zmap = &mut self.zmaps[index as usize];
        flip_zmap_horizontally(zmap);
    }

    /// Port of `GroupData::SplitSplicedBitmap` plus the constructor pair the
    /// reference allocates: an all-0xff indexed bitmap and a 0xffff-filled
    /// z-map, both sized from the spliced source, then the RLE unpack.
    fn split_spliced(&mut self, arena: u32) -> Result<(u32, u32), DatError> {
        let src = &self.bitmaps[arena as usize];
        let table_width = TABLE_WIDTHS[src.resolution.min(2) as usize];
        let mut bmp = Bitmap8 {
            width: src.width,
            height: src.height,
            x_position: src.x_position,
            y_position: src.y_position,
            resolution: src.resolution,
            stride: src.width,
            indexed_stride: src.width,
            indexed: vec![0xff; (src.width * src.height) as usize],
        };
        let mut zmap = ZMap16 {
            width: src.width,
            height: src.height,
            stride: src.width,
            resolution: src.resolution,
            data: vec![0xffff; (src.width * src.height) as usize],
        };

        let payload = &src.indexed;
        let mut src_pos = 0usize;
        let mut dst_ind = 0usize;
        loop {
            if src_pos + 2 > payload.len() {
                return Err(DatError::TruncatedSpliced);
            }
            let stride = i16::from_le_bytes([payload[src_pos], payload[src_pos + 1]]);
            src_pos += 2;
            if stride < 0 {
                break;
            }
            // Stride is in terms of dst stride, hardcoded to match the
            // vScreen width in the current resolution.
            let mut stride = i32::from(stride);
            if stride > bmp.width {
                stride += bmp.width - table_width;
                if stride < 0 {
                    return Err(DatError::NegativeSplicedStride);
                }
            }
            dst_ind += stride as usize;
            if src_pos + 2 > payload.len() {
                return Err(DatError::TruncatedSpliced);
            }
            let count = u16::from_le_bytes([payload[src_pos], payload[src_pos + 1]]);
            src_pos += 2;
            for _ in 0..count {
                if src_pos + 3 > payload.len() || dst_ind >= bmp.indexed.len() {
                    return Err(DatError::TruncatedSpliced);
                }
                let depth = u16::from_le_bytes([payload[src_pos], payload[src_pos + 1]]);
                src_pos += 2;
                bmp.indexed[dst_ind] = payload[src_pos];
                src_pos += 1;
                zmap.data[dst_ind] = depth;
                dst_ind += 1;
            }
        }

        let bmp_index = self.bitmaps.len() as u32;
        self.bitmaps.push(bmp);
        self.splice_flags.push(false);
        let zmap_index = self.zmaps.len() as u32;
        self.zmaps.push(zmap);
        Ok((bmp_index, zmap_index))
    }
}

/// Port of `zdrv::FlipZMapHorizontally`: mirrors the map in place, swapping
/// row y with row `height - 1` for the top half of rows.
fn flip_zmap_horizontally(zmap: &mut ZMap16) {
    let (width, height, stride) = (zmap.width, zmap.height, zmap.stride);
    if width == 0 || height == 0 {
        return;
    }
    let (width, height, stride) = (width as usize, height as usize, stride as usize);
    let mut dst = 0usize;
    let mut src = stride * (height - 1);
    let mut y = height as i64 - 1;
    while y >= height as i64 / 2 {
        for x in 0..width {
            zmap.data.swap(dst + x, src + x);
        }
        dst += stride;
        src -= stride;
        y -= 1;
    }
}

/// Parsed DAT file, port of `DatFile`.
pub struct DatFile {
    pub app_name: Vec<u8>,
    pub description: Vec<u8>,
    pub groups: Vec<GroupData>,
    /// Bitmap arena; groups reference entries by index so the dump can map
    /// bitmap identity back to its group (the reference maps by pointer).
    pub bitmaps: Vec<Bitmap8>,
    /// Z-map arena, same identity rule as `bitmaps`.
    pub zmaps: Vec<ZMap16>,
    /// True when loaded from a Full Tilt data set (`CADET.DAT`/`DEMO.DAT`);
    /// selects the z-map resolution-byte format and disables the embedded
    /// 3DPB font injection in [`DatFile::finalize`].
    pub full_tilt_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatError {
    /// Not enough bytes for the header or an entry.
    Truncated,
    /// Signature is not `PARTOUT(4.0)RESOURCE`.
    BadSignature,
    /// Bitmap field size mismatch or resolution out of range.
    BadBitmap(&'static str),
    /// zMap resolution out of range.
    BadZMap,
    /// Bitmap or z-map override within one group/reference resolution.
    MediaOverride(i32),
    /// Spliced bitmap payload is malformed.
    TruncatedSpliced,
    NegativeSplicedStride,
    /// `pbmsg_ft` groups already present in a 3DPB data set.
    FontAlreadyPresent,
    /// Embedded font failed to decompress.
    FontDecompress,
}

impl core::fmt::Display for DatError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DatError::Truncated => write!(f, "dat file truncated"),
            DatError::BadSignature => write!(f, "bad dat signature"),
            DatError::BadBitmap(what) => write!(f, "bad bitmap entry: {what}"),
            DatError::BadZMap => write!(f, "zMap resolution out of bounds"),
            DatError::MediaOverride(group) => write!(f, "bitmap override in group {group}"),
            DatError::TruncatedSpliced => write!(f, "spliced bitmap payload truncated"),
            DatError::NegativeSplicedStride => {
                write!(f, "spliced bitmap: negative computed stride")
            }
            DatError::FontAlreadyPresent => write!(f, "pbmsg_ft is already in .dat"),
            DatError::FontDecompress => write!(f, "embedded font decompression failed"),
        }
    }
}

impl std::error::Error for DatError {}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DatError> {
        if self.pos + n > self.data.len() {
            return Err(DatError::Truncated);
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, DatError> {
        Ok(self.take(1)?[0])
    }

    fn i32(&mut self) -> Result<i32, DatError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn skip(&mut self, n: usize) -> Result<(), DatError> {
        self.take(n)?;
        Ok(())
    }
}

/// `dat8BitBmpHeader`: resolution byte, four i16s, size i32, flags byte
/// (`bmp8Flags`: bit 0 = raw-unaligned, bit 1 = DIB, bit 2 = spliced).
struct BmpHeader {
    resolution: u32,
    width: i32,
    height: i32,
    x_position: i32,
    y_position: i32,
    size: i32,
    spliced: bool,
}

fn parse_bitmap8_header(r: &mut Reader) -> Result<BmpHeader, DatError> {
    let b = r.take(14)?;
    let resolution = u32::from(b[0]);
    let width = i32::from(i16::from_le_bytes([b[1], b[2]]));
    let height = i32::from(i16::from_le_bytes([b[3], b[4]]));
    let x_position = i32::from(i16::from_le_bytes([b[5], b[6]]));
    let y_position = i32::from(i16::from_le_bytes([b[7], b[8]]));
    let size = i32::from_le_bytes([b[9], b[10], b[11], b[12]]);
    let flags = b[13];
    if width < 0 || height < 0 {
        return Err(DatError::BadBitmap("negative dimensions"));
    }
    if resolution > 2 {
        return Err(DatError::BadBitmap("resolution out of bounds"));
    }
    Ok(BmpHeader {
        resolution,
        width,
        height,
        x_position,
        y_position,
        size,
        spliced: flags & 0x04 != 0,
    })
}

/// Port of `partman::load_records`.
pub fn load_records(data: &[u8], full_tilt_mode: bool) -> Result<DatFile, DatError> {
    let mut r = Reader { data, pos: 0 };

    let header = r.take(183)?;
    if c_string(&header[..21]) != b"PARTOUT(4.0)RESOURCE" {
        return Err(DatError::BadSignature);
    }
    let app_name = c_string(&header[21..71]);
    let description = c_string(&header[71..171]);
    let number_of_groups = u16::from_le_bytes([header[175], header[176]]) as usize;
    let unknown = u16::from_le_bytes([header[181], header[182]]) as usize;
    if unknown != 0 {
        r.skip(unknown)?;
    }

    let mut groups = Vec::with_capacity(number_of_groups);
    let mut media = MediaArena::default();
    for group_index in 0..number_of_groups {
        let entry_count = r.u8()? as usize;
        let mut group = GroupData::new(group_index as i32);
        for _ in 0..entry_count {
            let entry_type_raw = r.u8()?;
            let entry_type =
                FieldTypes::try_from(i16::from(entry_type_raw)).map_err(|_| DatError::Truncated)?;
            let fixed = FIELD_SIZES
                .get(usize::from(entry_type_raw))
                .copied()
                .unwrap_or(-1);
            let mut field_size = if fixed >= 0 { fixed } else { r.i32()? };

            let data = match entry_type {
                FieldTypes::Bitmap8bit => {
                    let header = parse_bitmap8_header(&mut r)?;
                    // assertm(bmpHeader.Size + sizeof(header) == fieldSize)
                    if header.size + 14 != field_size {
                        return Err(DatError::BadBitmap("wrong field size"));
                    }
                    let mut indexed_stride = header.width;
                    if !header.spliced && header.width % 4 != 0 {
                        indexed_stride = header.width - header.width % 4 + 4;
                    }
                    if !header.spliced && header.size != header.height * indexed_stride {
                        return Err(DatError::BadBitmap("wrong bitmap8 size"));
                    }
                    let payload = r.take(header.size.max(0) as usize)?.to_vec();
                    let index = media.bitmaps.len() as u32;
                    media.splice_flags.push(header.spliced);
                    media.bitmaps.push(Bitmap8 {
                        width: header.width,
                        height: header.height,
                        x_position: header.x_position,
                        y_position: header.y_position,
                        resolution: header.resolution,
                        stride: header.width,
                        indexed_stride,
                        indexed: payload,
                    });
                    EntryData::Bitmap(index)
                }
                FieldTypes::Bitmap16bit => {
                    // Full tilt has extra byte (@0:resolution) in zMap
                    let mut zmap_resolution = 0u32;
                    if full_tilt_mode {
                        zmap_resolution = u32::from(r.u8()?);
                        field_size -= 1;
                        // -1 means universal resolution, maybe.
                        if zmap_resolution == 0xff {
                            zmap_resolution = 0;
                        }
                        if zmap_resolution > 2 {
                            return Err(DatError::BadZMap);
                        }
                    }
                    let zb = r.take(14)?;
                    let width = i32::from(i16::from_le_bytes([zb[0], zb[1]]));
                    let height = i32::from(i16::from_le_bytes([zb[2], zb[3]]));
                    let stride = i32::from(i16::from_le_bytes([zb[4], zb[5]]));
                    let length = field_size - 14;
                    if stride * height * 2 == length {
                        let bytes = r.take(length.max(0) as usize)?;
                        let mut data = Vec::with_capacity(bytes.len() / 2);
                        for pair in bytes.as_chunks::<2>().0 {
                            data.push(u16::from_le_bytes(*pair));
                        }
                        let index = media.zmaps.len() as u32;
                        media.zmaps.push(ZMap16 {
                            width,
                            height,
                            stride,
                            resolution: zmap_resolution,
                            data,
                        });
                        EntryData::ZMap(index)
                    } else {
                        // 3DPB .dat has zeroed zMap headers, in groups 497
                        // and 498; skip them.
                        r.skip(length.max(0) as usize)?;
                        let index = media.zmaps.len() as u32;
                        media.zmaps.push(ZMap16 {
                            width: 0,
                            height: 0,
                            stride: 0,
                            resolution: 0,
                            data: Vec::new(),
                        });
                        EntryData::ZMap(index)
                    }
                }
                _ => EntryData::Bytes(r.take(field_size.max(0) as usize)?.to_vec()),
            };

            group.add_entry(
                Entry {
                    entry_type,
                    field_size,
                    data,
                },
                &mut media,
            )?;
        }
        groups.push(group);
    }

    let mut dat = DatFile {
        app_name,
        description,
        groups,
        bitmaps: media.bitmaps,
        zmaps: media.zmaps,
        full_tilt_mode,
    };
    if dat.groups.len() == number_of_groups {
        dat.finalize()?;
        Ok(dat)
    } else {
        Err(DatError::Truncated)
    }
}

impl DatFile {
    /// Port of `DatFile::field`: first entry of the requested type, scanning
    /// until an entry of a greater type (entries are type-sorted).
    pub fn field(&self, group_index: usize, target: FieldTypes) -> Option<&[u8]> {
        for entry in &self.groups[group_index].entries {
            if entry.entry_type == target {
                return entry.data.as_bytes();
            }
            if entry.entry_type > target {
                break;
            }
        }
        None
    }

    /// Port of `DatFile::field_nth`.
    pub fn field_nth(&self, group_index: usize, target: FieldTypes, skip: usize) -> Option<&[u8]> {
        let mut skip_count = 0;
        for entry in &self.groups[group_index].entries {
            if entry.entry_type > target {
                break;
            }
            if entry.entry_type == target {
                if skip_count == skip {
                    return entry.data.as_bytes();
                }
                skip_count += 1;
            }
        }
        None
    }

    /// Port of `DatFile::field_size_nth`.
    pub fn field_size_nth(&self, group_index: usize, target: FieldTypes, skip: usize) -> i32 {
        let mut skip_count = 0;
        for entry in &self.groups[group_index].entries {
            if entry.entry_type > target {
                return 0;
            }
            if entry.entry_type == target {
                if skip_count == skip {
                    return entry.field_size;
                }
                skip_count += 1;
            }
        }
        0
    }

    pub fn field_size(&self, group_index: usize, target: FieldTypes) -> i32 {
        self.field_size_nth(group_index, target, 0)
    }

    /// Port of `DatFile::GetBitmap` at the loader resolution (0).
    pub fn get_bitmap(&self, group_index: usize, resolution: u32) -> Option<&Bitmap8> {
        self.groups[group_index]
            .bitmaps
            .get(resolution.min(2) as usize)
            .copied()
            .flatten()
            .map(|i| &self.bitmaps[i as usize])
    }

    /// Port of `DatFile::GetZMap` at the loader resolution (0).
    pub fn get_zmap(&self, group_index: usize, resolution: u32) -> Option<&ZMap16> {
        self.groups[group_index]
            .zmaps
            .get(resolution.min(2) as usize)
            .copied()
            .flatten()
            .map(|i| &self.zmaps[i as usize])
    }

    /// Port of `DatFile::record_labeled`: last group whose name equals
    /// `name` (exact C-string comparison), or -1.
    pub fn record_labeled(&self, name: &[u8]) -> i32 {
        for (group_index, group) in self.groups.iter().enumerate().rev() {
            if group.group_name.as_deref() == Some(name) {
                return group_index as i32;
            }
        }
        -1
    }

    /// Port of `DatFile::Finalize`: appends the embedded 3DPB font for
    /// non-Full-Tilt data sets, then type-sorts spliced-expanded groups.
    pub fn finalize(&mut self) -> Result<(), DatError> {
        if !self.full_tilt_mode {
            if self.record_labeled(b"pbmsg_ft") >= 0 {
                return Err(DatError::FontAlreadyPresent);
            }
            self.add_msg_font()?;
        }
        for group in &mut self.groups {
            group.finalize_group();
        }
        Ok(())
    }

    /// Port of `DatFile::AddMsgFont`: one group per glyph (chars 32..128);
    /// the first group also carries the font name and gap width. All font
    /// entries use `field_size = -1`, matching the reference constructor.
    fn add_msg_font(&mut self) -> Result<(), DatError> {
        let font = embedded_font::decompressed_msg_font().ok_or(DatError::FontDecompress)?;
        let height = font.height as usize;
        let mut pos = 0usize;
        for char_ind in 32..128i32 {
            let width = i32::from(font.data[pos]);
            if width != i32::from(font.char_widths[char_ind as usize]) {
                return Err(DatError::FontDecompress);
            }
            let glyph_len = width as usize * height;
            let glyph = &font.data[pos + 1..pos + 1 + glyph_len];
            pos += glyph_len + 1;

            // gdrv_bitmap8(width, height, indexed=true): rows are stored
            // bottom-up in the font and are copied last-row-first, which
            // places glyph row y at bitmap row (height - 1 - y).
            let stride = width as usize;
            let mut indexed = vec![0u8; stride * height];
            for y in 0..height {
                let dst = stride * (height - 1 - y);
                indexed[dst..dst + stride].copy_from_slice(&glyph[y * stride..(y + 1) * stride]);
            }
            let bmp_index = self.bitmaps.len() as u32;
            self.bitmaps.push(Bitmap8 {
                width,
                height: i32::from(font.height),
                x_position: 0,
                y_position: 0,
                resolution: 0,
                stride: width,
                indexed_stride: width,
                indexed,
            });

            let mut group = GroupData::new(self.groups.len() as i32);
            group.entries.push(Entry {
                entry_type: FieldTypes::Bitmap8bit,
                field_size: -1,
                data: EntryData::Bitmap(bmp_index),
            });
            group.bitmaps[0] = Some(bmp_index);
            let name: Vec<u8> = if char_ind == 32 {
                // First font group holds font name and gap width
                group.entries.push(Entry {
                    entry_type: FieldTypes::GroupName,
                    field_size: -1,
                    data: EntryData::Bytes(b"pbmsg_ft".to_vec()),
                });
                group.entries.push(Entry {
                    entry_type: FieldTypes::ShortArray,
                    field_size: -1,
                    data: EntryData::Bytes(font.gap_width.to_le_bytes().to_vec()),
                });
                b"pbmsg_ft".to_vec()
            } else {
                let name = format!(
                    "char {char_ind}='{}'",
                    char::from_u32(char_ind as u32).unwrap_or('?')
                )
                .into_bytes();
                group.entries.push(Entry {
                    entry_type: FieldTypes::GroupName,
                    field_size: -1,
                    data: EntryData::Bytes(name.clone()),
                });
                name
            };
            group.group_name = Some(name);
            self.groups.push(group);
        }
        Ok(())
    }
}

/// C-string semantics: bytes up to the first NUL.
pub fn c_string(bytes: &[u8]) -> Vec<u8> {
    match bytes.iter().position(|&b| b == 0) {
        Some(end) => bytes[..end].to_vec(),
        None => bytes.to_vec(),
    }
}

/// Reads the first little-endian i16 of a field payload (`ShortValue`).
pub fn short_value(bytes: &[u8]) -> Option<i16> {
    if bytes.len() < 2 {
        return None;
    }
    Some(i16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Splits an i16 field payload into its elements (`ShortArray`).
pub fn short_array(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect()
}

/// Splits an f32 field payload into its elements (`FloatArray`).
pub fn float_array(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}
