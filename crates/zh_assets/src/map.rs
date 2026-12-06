//! The visual chunks of a `.map` that the logic reader leaves alone: `HeightMapData`
//! with its size checks, `BlendTileData` (terrain textures, blends, cliffs, extra
//! blends), `WorldInfo`, `GlobalLighting` and the draw flags of `ObjectsList`
//! (`WorldHeightMap::ParseHeightMapData`, `ParseBlendTileData`, `ParseWorldDictDataChunk`,
//! `ParseLightingDataChunk`, `ParseObjectData` in
//! `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/WorldHeightMap.cpp`).
//!
//! The chunk container is `zh_common::io::data_chunk`. `SidesList`, `PolygonTriggers`
//! and `WaypointsList` belong to the logic readers and are only listed. The game's
//! `.map` files carry no `MPPositionList` or `PostEffects` chunk and the reference code
//! has no parser for either; starting positions are waypoints.
//!
//! Terrain texture images (`readTexClass`) are loaded by name from the terrain
//! archives and are not part of the map file.

use zh_common::core::dict::{Dict, DictDataType, DictValue};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::io::data_chunk::{CachedFileInputStream, DataChunkError, DataChunkInput};
use zh_common::io::map_object::{
    FLAG_BRIDGE_FLAGS, FLAG_DONT_RENDER, FLAG_DRAWS_IN_MIRROR, FLAG_ROAD_FLAGS, MAP_HEIGHT_SCALE,
};

use crate::inflate;

const K_HEIGHT_MAP_VERSION_1: u16 = 1;
const K_HEIGHT_MAP_VERSION_3: u16 = 3;
const K_HEIGHT_MAP_VERSION_4: u16 = 4;
const K_BLEND_TILE_VERSION_1: u16 = 1;
const K_BLEND_TILE_VERSION_3: u16 = 3;
const K_BLEND_TILE_VERSION_4: u16 = 4;
const K_BLEND_TILE_VERSION_5: u16 = 5;
const K_BLEND_TILE_VERSION_6: u16 = 6;
const K_BLEND_TILE_VERSION_7: u16 = 7;
const K_LIGHTING_VERSION_2: u16 = 2;
const K_LIGHTING_VERSION_3: u16 = 3;
const K_OBJECTS_VERSION_2: u16 = 2;
const MAX_MAP_DIMENSION: i32 = 8192;
const MAX_MAP_AREA: i32 = 4096 * 4096;
/// `FLAG_VAL`: the marker after each blended tile.
const FLAG_VAL: i32 = 0x7ADA_0000;
/// `FLIPPED_MASK` of `TileData.h`.
const FLIPPED_MASK: u8 = 0x2;
const NUM_BLEND_TILES: i32 = 16192;
const NUM_CLIFF_INFO: i32 = 32384;
const NUM_TEXTURE_CLASSES: i32 = 256;
/// `PATHFIND_CLIFF_SLOPE_LIMIT_F`.
const PATHFIND_CLIFF_SLOPE_LIMIT: f32 = 9.8;
const MAX_GLOBAL_LIGHTS: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapError(pub String);

impl std::fmt::Display for MapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<DataChunkError> for MapError {
    fn from(e: DataChunkError) -> Self {
        MapError(format!("{e:?}"))
    }
}

type Res<T> = Result<T, MapError>;

fn corrupt<T>(what: &str) -> Res<T> {
    Err(MapError(format!("corrupt file format: {what}")))
}

/// The bytes of a map as `CachedFileInputStream` would hold them, including the
/// zlib-compressed maps it cannot unpack.
pub fn decompress(raw: &[u8]) -> Res<Vec<u8>> {
    if let Some(r) = inflate::decompress_zl(raw) {
        return r.map_err(|e| MapError(format!("zlib: {e:?}")));
    }
    Ok(CachedFileInputStream::from_bytes(raw).as_bytes().to_vec())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeightMapData {
    pub version: u16,
    pub width: i32,
    pub height: i32,
    pub border_size: i32,
    pub boundaries: Vec<(i32, i32)>,
    pub data_size: i32,
    /// One byte per cell, `height * width`.
    pub data: Vec<u8>,
}

impl HeightMapData {
    /// `WorldHeightMap::getHeight`.
    pub fn get_height(&self, x: i32, y: i32) -> u8 {
        let ndx = y * self.width + x;
        if ndx >= 0 && ndx < self.data_size {
            self.data[ndx as usize]
        } else {
            0
        }
    }
}

/// `TXTextureClass`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureClass {
    pub first_tile: i32,
    pub num_tiles: i32,
    pub width: i32,
    /// The `isGDF` integer the engine reads and drops (texture classes only).
    pub legacy: i32,
    pub name: String,
}

/// `TBlendTileInfo`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlendTileInfo {
    pub blend_ndx: i32,
    pub horiz: u8,
    pub vert: u8,
    pub right_diagonal: u8,
    pub left_diagonal: u8,
    pub inverted: u8,
    pub long_diagonal: u8,
    pub custom_blend_edge_class: i32,
}

/// `TCliffInfo`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CliffInfo {
    /// `Short`: the file's integer truncated.
    pub tile_index: i16,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub u2: f32,
    pub v2: f32,
    pub u3: f32,
    pub v3: f32,
    /// `Bool`: any non-zero byte.
    pub flip: bool,
    pub mutant: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlendTileData {
    pub version: u16,
    /// Cells; `width * height` after a version 1 file is halved.
    pub data_size: i32,
    pub width: i32,
    pub height: i32,
    pub tile_ndxes: Vec<i16>,
    pub blend_tile_ndxes: Vec<i16>,
    /// Zero for files older than version 6.
    pub extra_blend_tile_ndxes: Vec<i16>,
    /// Zero for files older than version 5.
    pub cliff_info_ndxes: Vec<i16>,
    /// One bit per cell, `(width + 7) / 8` bytes a row: `m_cellCliffState`.
    pub cell_cliff_state: Vec<u8>,
    /// `m_flipStateWidth`.
    pub flip_state_width: i32,
    pub num_bitmap_tiles: i32,
    pub num_blended_tiles: i32,
    pub num_cliff_info: i32,
    pub texture_classes: Vec<TextureClass>,
    pub num_edge_tiles: i32,
    pub edge_texture_classes: Vec<TextureClass>,
    /// `m_blendedTiles`: entry 0 is unused, the file's tiles start at 1.
    pub blended_tiles: Vec<BlendTileInfo>,
    /// `m_cliffInfo`: entry 0 is the default, the file's start at 1.
    pub cliff_info: Vec<CliffInfo>,
    /// Cells whose blend, extra blend or cliff index was out of range and was set to 0,
    /// as the engine's "patch bad maps" does.
    pub patched_indices: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightValues {
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    pub light_pos: [f32; 3],
}

impl LightValues {
    /// `{ {0,0,0},{0,0,0},{0,0,-1.0f} }`, what unread lights keep.
    const INIT: LightValues = LightValues {
        ambient: [0.0; 3],
        diffuse: [0.0; 3],
        light_pos: [0.0, 0.0, -1.0],
    };
}

/// `GlobalLighting`: four times of day (morning, afternoon, evening, night) of up
/// to three lights for the terrain and for objects.
#[derive(Clone, Debug, PartialEq)]
pub struct GlobalLighting {
    pub version: u16,
    pub time_of_day: i32,
    pub terrain_lighting: [[LightValues; MAX_GLOBAL_LIGHTS]; 4],
    pub terrain_objects_lighting: [[LightValues; MAX_GLOBAL_LIGHTS]; 4],
    /// Absent in older files.
    pub shadow_color: Option<u32>,
}

/// One entry of `ObjectsList`.
#[derive(Clone, Debug, PartialEq)]
pub struct MapObjectEntry {
    pub location: [f32; 3],
    pub angle: f32,
    /// `FLAG_*` of `MapObject`.
    pub flags: i32,
    pub name: String,
    pub properties: Vec<(String, DictValue)>,
}

impl MapObjectEntry {
    pub fn draws_in_mirror(&self) -> bool {
        self.flags & FLAG_DRAWS_IN_MIRROR != 0
    }
    pub fn dont_render(&self) -> bool {
        self.flags & FLAG_DONT_RENDER != 0
    }
    pub fn road_flags(&self) -> i32 {
        self.flags & FLAG_ROAD_FLAGS
    }
    pub fn bridge_flags(&self) -> i32 {
        self.flags & FLAG_BRIDGE_FLAGS
    }
}

/// A top-level chunk: label, version and size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChunkInfo {
    pub label: String,
    pub version: u16,
    pub size: u32,
}

#[derive(Clone, Debug, Default)]
pub struct MapVisual {
    pub height_map: Option<HeightMapData>,
    pub blend_tile_data: Option<BlendTileData>,
    pub world_info: Vec<(String, DictValue)>,
    pub lighting: Option<GlobalLighting>,
    pub objects: Vec<MapObjectEntry>,
    /// Objects the engine removes for their height ("Removing object at z height").
    pub removed_objects: u32,
    /// Every top-level chunk, in file order.
    pub chunks: Vec<ChunkInfo>,
    /// Chunks this reader does not own: those of the logic readers, by label.
    pub logic_chunks: Vec<String>,
    /// Chunks no reader knows.
    pub unknown_chunks: Vec<String>,
    /// Chunks with bytes left after their parser, `label: n`.
    pub unread: Vec<String>,
}

/// Labels the logic readers parse.
const LOGIC_CHUNKS: [&str; 3] = ["SidesList", "PolygonTriggers", "WaypointsList"];

fn dict_pairs(dict: &Dict, keys: &NameKeyGenerator) -> Vec<(String, DictValue)> {
    (0..dict.get_pair_count())
        .map(|n| {
            let name = keys.key_to_name(dict.get_nth_key(n)).to_owned();
            let value = match dict.get_nth_type(n) {
                DictDataType::Bool => DictValue::Bool(dict.get_nth_bool(n)),
                DictDataType::Int => DictValue::Int(dict.get_nth_int(n)),
                DictDataType::Real => DictValue::Real(dict.get_nth_real(n)),
                DictDataType::AsciiString => DictValue::AsciiString(dict.get_nth_ascii_string(n)),
                DictDataType::UnicodeString => {
                    DictValue::UnicodeString(dict.get_nth_unicode_string(n))
                }
                DictDataType::None => DictValue::Int(0),
            };
            (name, value)
        })
        .collect()
}

type File<'a> = DataChunkInput<'a, ()>;

fn is_valid_total_map_size(width: i32, height: i32, border_size: i32) -> bool {
    if width <= 0 || width > MAX_MAP_DIMENSION || height <= 0 || height > MAX_MAP_DIMENSION {
        return false;
    }
    if border_size < 0 || border_size > (width - 1) / 2 || border_size > (height - 1) / 2 {
        return false;
    }
    (i64::from(width) * i64::from(height)) <= i64::from(MAX_MAP_AREA)
}

fn data_left(file: &File) -> u32 {
    file.get_chunk_data_size_left().unwrap_or(0)
}

/// `ParseHeightMapData`.
fn parse_height_map_data(file: &mut File, version: u16) -> Res<HeightMapData> {
    let width = file.read_int()?;
    let height = file.read_int()?;
    let border_size = if version >= K_HEIGHT_MAP_VERSION_3 {
        file.read_int()?
    } else {
        0
    };
    if !is_valid_total_map_size(width, height, border_size) {
        return corrupt("map size");
    }
    let boundaries = if version >= K_HEIGHT_MAP_VERSION_4 {
        let n = file.read_int()?;
        if n < 0 || n as u32 > data_left(file) / 8 {
            return corrupt("boundary count");
        }
        let mut v = Vec::with_capacity(n as usize);
        for _ in 0..n {
            v.push((file.read_int()?, file.read_int()?));
        }
        v
    } else {
        vec![(width - 2 * border_size, height - 2 * border_size)]
    };
    let data_size = file.read_int()?;
    if !(data_size > 0
        && i64::from(data_size) == i64::from(width) * i64::from(height)
        && data_size as u32 <= data_left(file))
    {
        return corrupt("height data size");
    }
    let mut data = vec![0u8; data_size as usize];
    file.read_array_of_bytes(&mut data)?;
    if version == K_HEIGHT_MAP_VERSION_1 {
        // Halved in place; the width stays until the blend tile chunk halves it.
        let (new_width, new_height) = ((width + 1) / 2, (height + 1) / 2);
        for i in 0..new_height {
            for j in 0..new_width {
                data[(i * new_width + j) as usize] = data[(2 * i * width + 2 * j) as usize];
            }
        }
    }
    Ok(HeightMapData {
        version,
        width,
        height,
        border_size,
        boundaries,
        data_size,
        data,
    })
}

fn read_shorts(file: &mut File, n: usize) -> Res<Vec<i16>> {
    let mut bytes = vec![0u8; n * 2];
    file.read_array_of_bytes(&mut bytes)?;
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

/// `ParseBlendTileData`; the texture images of `readTexClass` load by name elsewhere.
fn parse_blend_tile_data(
    file: &mut File,
    version: u16,
    hm: &HeightMapData,
    use_3way_terrain_blends: i32,
) -> Res<BlendTileData> {
    let len = file.read_int()?;
    if hm.data_size != len {
        return corrupt("blend tile data size");
    }
    let n = hm.data_size as usize;
    let mut width = hm.width;
    let mut height = hm.height;
    let flip_state_width = (width + 7) / 8;
    let mut cell_cliff_state = vec![0u8; (flip_state_width * height) as usize];
    let mut tile_ndxes = read_shorts(file, n)?;
    let mut blend_tile_ndxes = read_shorts(file, n)?;
    let mut extra_blend_tile_ndxes = vec![0i16; n];
    let mut cliff_info_ndxes = vec![0i16; n];
    if version >= K_BLEND_TILE_VERSION_6 {
        extra_blend_tile_ndxes = read_shorts(file, n)?;
        if use_3way_terrain_blends == 0 {
            extra_blend_tile_ndxes.fill(0);
        }
    }
    if version >= K_BLEND_TILE_VERSION_5 {
        cliff_info_ndxes = read_shorts(file, n)?;
    }
    if version >= K_BLEND_TILE_VERSION_7 {
        if version == K_BLEND_TILE_VERSION_7 {
            // The width the file was saved with was one byte short for most maps.
            let byte_width = ((width + 1) / 8) as usize;
            let mut data = vec![0u8; height as usize * byte_width];
            file.read_array_of_bytes(&mut data)?;
            for j in 0..height as usize {
                for i in 0..byte_width {
                    cell_cliff_state[j * flip_state_width as usize + i] = data[j * byte_width + i];
                }
            }
        } else {
            file.read_array_of_bytes(&mut cell_cliff_state)?;
        }
    } else {
        // `initCliffFlagsFromHeights`.
        for x in 0..width - 1 {
            for y in 0..height - 1 {
                let h = |dx, dy| f32::from(hm.get_height(x + dx, y + dy)) * MAP_HEIGHT_SCALE;
                let (h1, h2, h3, h4) = (h(0, 0), h(1, 0), h(0, 1), h(1, 1));
                // As WorldHeightMap.cpp:2443-2450 compares them.
                let mut min_z = h1;
                let mut max_z = h1;
                for h in [h2, h3, h4] {
                    if min_z > h {
                        min_z = h;
                    }
                    if max_z < h {
                        max_z = h;
                    }
                }
                if max_z - min_z > PATHFIND_CLIFF_SLOPE_LIMIT {
                    cell_cliff_state[(y * flip_state_width + (x >> 3)) as usize] |= 1 << (x & 7);
                }
            }
        }
    }
    let num_bitmap_tiles = file.read_int()?;
    let mut num_blended_tiles = file.read_int()?;
    if num_blended_tiles <= 0 || num_blended_tiles >= NUM_BLEND_TILES + 1 {
        return corrupt("blended tile count");
    }
    let mut num_cliff_info = if version >= K_BLEND_TILE_VERSION_5 {
        file.read_int()?
    } else {
        1
    };
    if !(0..=NUM_CLIFF_INFO).contains(&num_cliff_info) {
        return corrupt("cliff info count");
    }
    let n_classes = file.read_int()?;
    if !(0..NUM_TEXTURE_CLASSES).contains(&n_classes) {
        return corrupt("texture class count");
    }
    let mut texture_classes = Vec::new();
    for _ in 0..n_classes {
        texture_classes.push(TextureClass {
            first_tile: file.read_int()?,
            num_tiles: file.read_int()?,
            width: file.read_int()?,
            legacy: file.read_int()?,
            name: file.read_ascii_string()?,
        });
    }
    let mut num_edge_tiles = 0;
    let mut edge_texture_classes = Vec::new();
    if version >= K_BLEND_TILE_VERSION_4 {
        num_edge_tiles = file.read_int()?;
        let n = file.read_int()?;
        if !(0..NUM_TEXTURE_CLASSES).contains(&n) {
            return corrupt("edge texture class count");
        }
        for _ in 0..n {
            edge_texture_classes.push(TextureClass {
                first_tile: file.read_int()?,
                num_tiles: file.read_int()?,
                width: file.read_int()?,
                legacy: 0,
                name: file.read_ascii_string()?,
            });
        }
    }
    let mut blended_tiles = vec![BlendTileInfo::default()];
    for _ in 1..num_blended_tiles {
        let mut t = BlendTileInfo {
            blend_ndx: file.read_int()?,
            horiz: file.read_byte()? as u8,
            vert: file.read_byte()? as u8,
            right_diagonal: file.read_byte()? as u8,
            left_diagonal: file.read_byte()? as u8,
            inverted: file.read_byte()? as u8,
            long_diagonal: 0,
            custom_blend_edge_class: -1,
        };
        if use_3way_terrain_blends == 0 {
            t.inverted &= !FLIPPED_MASK;
        }
        if version >= K_BLEND_TILE_VERSION_3 {
            t.long_diagonal = file.read_byte()? as u8;
        }
        if version >= K_BLEND_TILE_VERSION_4 {
            t.custom_blend_edge_class = file.read_int()?;
        }
        if file.read_int()? != FLAG_VAL {
            return corrupt("blended tile marker");
        }
        blended_tiles.push(t);
    }
    let mut cliff_info = vec![CliffInfo::default()];
    if version >= K_BLEND_TILE_VERSION_5 {
        for _ in 1..num_cliff_info {
            cliff_info.push(CliffInfo {
                tile_index: file.read_int()? as i16,
                u0: file.read_real()?,
                v0: file.read_real()?,
                u1: file.read_real()?,
                v1: file.read_real()?,
                u2: file.read_real()?,
                v2: file.read_real()?,
                u3: file.read_real()?,
                v3: file.read_real()?,
                flip: file.read_byte()? != 0,
                mutant: file.read_byte()? != 0,
            });
        }
    }
    let mut data_size = hm.data_size;
    if version == K_BLEND_TILE_VERSION_1 {
        let (new_width, new_height) = ((width + 1) / 2, (height + 1) / 2);
        for i in 0..new_height {
            for j in 0..new_width {
                let (dst, src) = (
                    (i * new_width + j) as usize,
                    (2 * i * width + 2 * j) as usize,
                );
                tile_ndxes[dst] = tile_ndxes[src];
                blend_tile_ndxes[dst] = 0;
                extra_blend_tile_ndxes[dst] = 0;
                cliff_info_ndxes[dst] = 0;
            }
        }
        num_blended_tiles = 1;
        num_cliff_info = 1;
        width = new_width;
        height = new_height;
        data_size = width * height;
    }

    // The constructor's "patch bad maps".
    let mut patched = 0;
    for i in 0..n {
        for (v, limit) in [
            (&mut cliff_info_ndxes[i], num_cliff_info),
            (&mut blend_tile_ndxes[i], num_blended_tiles),
            (&mut extra_blend_tile_ndxes[i], num_blended_tiles),
        ] {
            if *v < 0 || i32::from(*v) >= limit {
                patched += u32::from(*v != 0);
                *v = 0;
            }
        }
    }
    Ok(BlendTileData {
        version,
        data_size,
        width,
        height,
        tile_ndxes,
        blend_tile_ndxes,
        extra_blend_tile_ndxes,
        cliff_info_ndxes,
        cell_cliff_state,
        flip_state_width,
        num_bitmap_tiles,
        num_blended_tiles,
        num_cliff_info,
        texture_classes,
        num_edge_tiles,
        edge_texture_classes,
        blended_tiles,
        cliff_info,
        patched_indices: patched,
    })
}

fn read_light(file: &mut File) -> Res<LightValues> {
    let mut l = LightValues::INIT;
    for v in l
        .ambient
        .iter_mut()
        .chain(l.diffuse.iter_mut())
        .chain(l.light_pos.iter_mut())
    {
        *v = file.read_real()?;
    }
    Ok(l)
}

/// `ParseLightingDataChunk`.
fn parse_lighting(file: &mut File, version: u16) -> Res<GlobalLighting> {
    let mut g = GlobalLighting {
        version,
        time_of_day: file.read_int()?,
        terrain_lighting: [[LightValues::INIT; MAX_GLOBAL_LIGHTS]; 4],
        terrain_objects_lighting: [[LightValues::INIT; MAX_GLOBAL_LIGHTS]; 4],
        shadow_color: None,
    };
    for i in 0..4 {
        g.terrain_lighting[i][0] = read_light(file)?;
        g.terrain_objects_lighting[i][0] = read_light(file)?;
        if version >= K_LIGHTING_VERSION_2 {
            for j in 1..3 {
                g.terrain_objects_lighting[i][j] = read_light(file)?;
            }
        }
        if version >= K_LIGHTING_VERSION_3 {
            for j in 1..3 {
                g.terrain_lighting[i][j] = read_light(file)?;
            }
        }
    }
    if data_left(file) != 0 {
        g.shadow_color = Some(file.read_int()? as u32);
    }
    Ok(g)
}

/// `ParseObjectsDataChunk`: the `Object` chunks inside `ObjectsList`.
fn parse_objects(file: &mut File, keys: &mut NameKeyGenerator, out: &mut MapVisual) -> Res<()> {
    loop {
        let left = data_left(file);
        if left < 10 {
            if left != 0 {
                return corrupt("bytes after the last object");
            }
            return Ok(());
        }
        let (label, version) = file.open_data_chunk()?;
        if label == "Object" {
            let location = [file.read_real()?, file.read_real()?, file.read_real()?];
            let mut location = location;
            let min_z = -100.0 * zh_common::io::map_object::MAP_XY_FACTOR;
            let max_z = (255.0 * 10.0) * MAP_HEIGHT_SCALE;
            if version <= K_OBJECTS_VERSION_2 {
                location[2] = 0.0;
            }
            let angle = file.read_real()?;
            let flags = file.read_int()?;
            let name = file.read_ascii_string()?;
            let properties = if version >= K_OBJECTS_VERSION_2 {
                dict_pairs(&file.read_dict(keys)?, keys)
            } else {
                Vec::new()
            };
            if location[2] < min_z || location[2] > max_z {
                out.removed_objects += 1;
            } else {
                out.objects.push(MapObjectEntry {
                    location,
                    angle,
                    flags,
                    name,
                    properties,
                });
            }
            if data_left(file) != 0 {
                out.unread
                    .push(format!("ObjectsList/Object: {}", data_left(file)));
            }
        } else {
            out.unknown_chunks.push(format!("ObjectsList/{label}"));
        }
        file.close_data_chunk()?;
    }
}

/// Reads the visual chunks of an uncompressed `.map` (see [`decompress`]).
pub fn parse(bytes: &[u8]) -> Res<MapVisual> {
    parse_with(bytes, 1)
}

/// [`parse`] with `GlobalData::m_use3WayTerrainBlends` (default 1): at 0 the extra
/// blend layer and the flip bit of the blended tiles are cleared as they load.
pub fn parse_with(bytes: &[u8], use_3way_terrain_blends: i32) -> Res<MapVisual> {
    let mut stream = CachedFileInputStream::from_bytes(bytes);
    let mut file: DataChunkInput<'_, ()> = DataChunkInput::new(&mut stream);
    if !file.is_valid_file_type() {
        return corrupt("not a chunk file");
    }
    let mut keys = NameKeyGenerator::new();
    let mut out = MapVisual::default();
    while !file.at_end_of_file() {
        let (label, version) = file.open_data_chunk()?;
        out.chunks.push(ChunkInfo {
            label: label.clone(),
            version,
            size: data_left(&file),
        });
        match label.as_str() {
            "HeightMapData" => out.height_map = Some(parse_height_map_data(&mut file, version)?),
            "BlendTileData" => {
                let Some(hm) = out.height_map.as_ref() else {
                    return corrupt("BlendTileData before HeightMapData");
                };
                let b = parse_blend_tile_data(&mut file, version, hm, use_3way_terrain_blends)?;
                out.blend_tile_data = Some(b);
            }
            "WorldInfo" => out.world_info = dict_pairs(&file.read_dict(&mut keys)?, &keys),
            "GlobalLighting" => out.lighting = Some(parse_lighting(&mut file, version)?),
            "ObjectsList" => parse_objects(&mut file, &mut keys, &mut out)?,
            l if LOGIC_CHUNKS.contains(&l) => out.logic_chunks.push(label.clone()),
            _ => out.unknown_chunks.push(label.clone()),
        }
        let left = data_left(&file);
        if left != 0 && !LOGIC_CHUNKS.contains(&label.as_str()) {
            out.unread.push(format!("{label}: {left}"));
        }
        file.close_data_chunk()?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::io::data_chunk::DataChunkOutput;

    /// A 3 x 2 map of version 8 blend tiles: one custom blend, one cliff info.
    fn sample() -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut w = DataChunkOutput::new(&mut out);
        w.open_data_chunk("HeightMapData", 4).unwrap();
        for v in [3, 2, 0, 1, 1, 3, 6] {
            w.write_int(v).unwrap();
        }
        w.write_array_of_bytes(&[1, 2, 3, 4, 5, 6]).unwrap();
        w.close_data_chunk().unwrap();

        w.open_data_chunk("BlendTileData", 8).unwrap();
        w.write_int(6).unwrap();
        let shorts = |v: [i16; 6]| v.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>();
        w.write_array_of_bytes(&shorts([0, 1, 2, 3, 4, 5])).unwrap(); // tiles
        w.write_array_of_bytes(&shorts([0, 1, 0, 0, 9, 0])).unwrap(); // blend: 9 is out of range
        w.write_array_of_bytes(&shorts([0, 0, 1, 0, 0, 0])).unwrap(); // extra blend
        w.write_array_of_bytes(&shorts([0, 0, 0, 1, 0, 0])).unwrap(); // cliff info
        w.write_array_of_bytes(&[0b101, 0b010]).unwrap(); // cliff state: 1 byte a row
        for v in [4, 2, 2] {
            w.write_int(v).unwrap(); // bitmap tiles, blended tiles, cliff info
        }
        w.write_int(1).unwrap(); // texture classes
        for v in [0, 4, 2, 7] {
            w.write_int(v).unwrap();
        }
        w.write_ascii_string("Dirt").unwrap();
        w.write_int(0).unwrap(); // edge tiles
        w.write_int(0).unwrap(); // edge texture classes
        w.write_int(5).unwrap(); // blended tile 1
        for v in [1, 0, 0, 0, 2, 1] {
            w.write_byte(v).unwrap();
        }
        w.write_int(-1).unwrap();
        w.write_int(FLAG_VAL).unwrap();
        w.write_int(3).unwrap(); // cliff info 1
        for v in [0.5f32, 0.25, 1.0, 0.25, 1.0, 0.75, 0.5, 0.75] {
            w.write_real(v).unwrap();
        }
        w.write_byte(1).unwrap();
        w.write_byte(0).unwrap();
        w.close_data_chunk().unwrap();

        w.open_data_chunk("GlobalLighting", 3).unwrap();
        w.write_int(2).unwrap();
        for i in 0..4 {
            for _ in 0..(9 + 9 + 18 + 18) {
                w.write_real(i as f32).unwrap();
            }
        }
        w.write_int(0x80ff_0000u32 as i32).unwrap();
        w.close_data_chunk().unwrap();
        w.finish().unwrap();
        out
    }

    #[test]
    fn height_blend_and_lighting() {
        let m = parse(&sample()).unwrap();
        assert!(
            m.unread.is_empty() && m.unknown_chunks.is_empty(),
            "{:?}",
            m.unread
        );
        let hm = m.height_map.unwrap();
        assert_eq!((hm.width, hm.height, hm.border_size), (3, 2, 0));
        assert_eq!(hm.boundaries, vec![(1, 3)]);
        assert_eq!(hm.get_height(2, 1), 6);
        let b = m.blend_tile_data.unwrap();
        assert_eq!(b.tile_ndxes, [0, 1, 2, 3, 4, 5]);
        assert_eq!(b.blend_tile_ndxes, [0, 1, 0, 0, 0, 0]);
        assert_eq!(b.patched_indices, 1);
        assert_eq!(b.extra_blend_tile_ndxes[2], 1);
        assert_eq!(b.cliff_info_ndxes[3], 1);
        assert_eq!(b.cell_cliff_state, [0b101, 0b010]);
        assert_eq!(b.texture_classes[0].name, "Dirt");
        assert_eq!(b.texture_classes[0].legacy, 7);
        assert_eq!(b.blended_tiles[1].blend_ndx, 5);
        assert_eq!(b.blended_tiles[1].inverted, 2);
        assert_eq!(b.blended_tiles[1].custom_blend_edge_class, -1);
        assert_eq!(b.cliff_info[1].tile_index, 3);
        assert_eq!(b.cliff_info[1].v3, 0.75);
        assert!(b.cliff_info[1].flip && !b.cliff_info[1].mutant);
        let l = m.lighting.unwrap();
        assert_eq!(l.time_of_day, 2);
        assert_eq!(l.terrain_lighting[3][2].light_pos, [3.0; 3]);
        assert_eq!(l.shadow_color, Some(0x80ff_0000));
        // Without 3-way blends the extra layer is cleared.
        let m = parse_with(&sample(), 0).unwrap();
        assert!(m
            .blend_tile_data
            .unwrap()
            .extra_blend_tile_ndxes
            .iter()
            .all(|&v| v == 0));
    }

    #[test]
    fn a_bad_size_is_corrupt() {
        let mut bytes = sample();
        // The HeightMapData chunk's data size field says 6 cells: make the width 4.
        let at = bytes.windows(4).position(|w| w == [3, 0, 0, 0]).unwrap();
        bytes[at] = 4;
        assert!(parse(&bytes).is_err());
    }
}
