//! The terrain mesh as the reference builds it (R2 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Reference: `HeightMapRenderObjClass::updateVB` and `BaseHeightMapRenderObjClass::doTheLight`
//! (`GameEngineDevice/Source/W3DDevice/GameClient/HeightMap.cpp`, `BaseHeightMap.cpp`) and the
//! texture-coordinate half of `WorldHeightMap` (`WorldHeightMap.cpp`: `updateTileTexturePositions`,
//! `getUVForNdx`, `getUVForTileIndex`, `getUVData`, `getAlphaUVData`). The constants are those of
//! the pinned `GeneralsX` tree: 256 pixel tiles in an 8192 pixel wide atlas.
//!
//! This is pure computation with no GPU types, so it lives here (zero external crates) and the
//! renderer in `zh_render` only uploads it. Golden test:
//! `crates/zh_client_core/tests/golden_terrain_mesh.rs` against `docs/golden_vectors/TerrainMesh.json`
//! (oracle `tests/cpp_harness/gen_terrain_mesh.cpp`).
//!
//! The mesh covers the whole map, which equals the reference with its draw window as large as the
//! map and the draw origin at zero. The reference draws a 129 by 129 vertex window that slides with
//! the camera; the cells and their vertices are the same.
//!
//! Not covered yet: the dynamic point lights of `doTheLight` (no lights at load time), the water
//! depth fade, the impassable-area debug colours, the extra-blend pass geometry and the custom
//! blend edge tiles. They do not change the base vertices.

use zh_assets::map::{BlendTileData, GlobalLighting, HeightMapData, MapVisual};
use zh_common::math::gm_sqrtf;

/// `MAP_XY_FACTOR`.
pub const MAP_XY_FACTOR: f32 = 10.0;
/// `MAP_HEIGHT_SCALE`.
pub const MAP_HEIGHT_SCALE: f32 = MAP_XY_FACTOR / 16.0;
/// `TILE_PIXEL_EXTENT` of the pinned tree.
pub const TILE_PIXEL_EXTENT: i32 = 256;
/// `TILE_OFFSET`.
pub const TILE_OFFSET: i32 = 8;
/// `TEXTURE_WIDTH` of the pinned tree.
pub const TEXTURE_WIDTH: i32 = 8192;
/// `VERTEX_BUFFER_TILE_LENGTH`: cells a side of one vertex buffer.
pub const VERTEX_BUFFER_TILE_LENGTH: usize = 32;
const TILES_PER_ROW: i32 = TEXTURE_WIDTH / (TILE_PIXEL_EXTENT + TILE_OFFSET);
const INVERTED_MASK: u8 = 0x1;
const FLIPPED_MASK: u8 = 0x2;
const MAX_GLOBAL_LIGHTS: usize = 3;

/// What the reference reads from `GlobalData` and the INI files.
#[derive(Clone, Copy, Debug)]
pub struct MeshOptions {
    /// `m_numGlobalLights` (the code default; retail `GameData.ini` does not set it).
    pub num_global_lights: usize,
    /// `m_adjustCliffTextures` (retail `GameData.ini`: `AdjustCliffTextures = Yes`).
    pub adjust_cliff_textures: bool,
}

impl Default for MeshOptions {
    fn default() -> Self {
        MeshOptions {
            num_global_lights: 3,
            adjust_cliff_textures: true,
        }
    }
}

/// `VertexFormatXYZDUV2`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `0xAARRGGBB`: lighting in the colour, the blend weight in alpha.
    pub diffuse: u32,
    pub u1: f32,
    pub v1: f32,
    pub u2: f32,
    pub v2: f32,
}

/// Where the tile classes sit in the base texture (`updateTileTexturePositions`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtlasLayout {
    /// `positionInTexture` of every texture class, in reference pixels.
    pub class_pos: Vec<(i32, i32)>,
    /// The same for the edge texture classes.
    pub edge_class_pos: Vec<(i32, i32)>,
    /// `m_tileLocationInTexture` of every source tile.
    pub tile_loc: Vec<(i32, i32)>,
    /// Whether the source tile exists (the reference reads it from the class's TGA).
    pub tile_present: Vec<bool>,
    /// The returned used height of the base texture.
    pub used_height: i32,
    /// `m_terrainTexHeight`: the used height rounded up to a power of two.
    pub tex_height: i32,
    /// The used height of the edge texture.
    pub edge_used_height: i32,
}

fn pow2_at_least(h: i32) -> i32 {
    let mut p = 1;
    while p < h {
        p *= 2;
    }
    p
}

/// The reference's first-fit search, including its early `break` after the first free cell of a
/// row. Returns `(row, column)`.
fn find_slot(grid: &[[bool; TILES_PER_ROW as usize]; TILES_PER_ROW as usize], width: i32) -> Option<(i32, i32)> {
    if width < 1 {
        return None;
    }
    let limit = TILES_PER_ROW - width + 1;
    let mut row = 0;
    let mut found = false;
    let mut column = 0;
    while row < limit && !found {
        column = 0;
        while column < limit && !found {
            if grid[row as usize][column as usize] {
                let mut open = true;
                'scan: for i in 0..width {
                    for j in 0..width {
                        if !grid[(row + j) as usize][(column + i) as usize] {
                            open = false;
                            break 'scan;
                        }
                    }
                }
                if open {
                    found = true;
                }
                break;
            }
            column += 1;
        }
        if found {
            break;
        }
        row += 1;
    }
    found.then_some((row, column))
}

impl AtlasLayout {
    /// The default for a retail map: every tile of every class exists.
    pub fn tiles_of_classes(bt: &BlendTileData) -> Vec<bool> {
        let mut present = vec![false; bt.num_bitmap_tiles.max(0) as usize];
        for c in &bt.texture_classes {
            for k in 0..c.width.max(0) * c.width.max(0) {
                let ndx = c.first_tile + k;
                if ndx >= 0 && (ndx as usize) < present.len() {
                    present[ndx as usize] = true;
                }
            }
        }
        present
    }

    /// `WorldHeightMap::updateTileTexturePositions` and the power of two rounding of
    /// `getTerrainTexture`.
    pub fn compute(bt: &BlendTileData, tile_present: Vec<bool>) -> AtlasLayout {
        let n = tile_present.len();
        let mut tile_loc = vec![(0, 0); n];
        let mut class_pos = vec![(0, 0); bt.texture_classes.len()];
        let mut edge_class_pos = vec![(0, 0); bt.edge_texture_classes.len()];
        let mut grid = [[true; TILES_PER_ROW as usize]; TILES_PER_ROW as usize];
        let mut max_height = 0;
        for tile_width in (1..=TILES_PER_ROW).rev() {
            for (k, c) in bt.texture_classes.iter().enumerate() {
                if c.width != tile_width {
                    continue;
                }
                let Some((row, column)) = find_slot(&grid, c.width) else {
                    class_pos[k] = (0, 0);
                    continue;
                };
                let x_origin = TILE_OFFSET / 2 + column * (TILE_PIXEL_EXTENT + TILE_OFFSET);
                let y_origin = TILE_OFFSET / 2 + row * (TILE_PIXEL_EXTENT + TILE_OFFSET);
                class_pos[k] = (x_origin, y_origin);
                let class_height = y_origin + c.width * TILE_PIXEL_EXTENT + TILE_OFFSET / 2;
                max_height = max_height.max(class_height);
                for i in 0..c.width {
                    for j in 0..c.width {
                        grid[(row + j) as usize][(column + i) as usize] = false;
                        let base = c.first_tile + i + j * c.width;
                        if base < 0 || base as usize >= n || !tile_present[base as usize] {
                            continue;
                        }
                        tile_loc[base as usize] = (
                            x_origin + i * TILE_PIXEL_EXTENT,
                            y_origin + (c.width - j - 1) * TILE_PIXEL_EXTENT,
                        );
                    }
                }
            }
        }
        let mut grid = [[true; TILES_PER_ROW as usize]; TILES_PER_ROW as usize];
        let mut max_edge = 0;
        for (k, c) in bt.edge_texture_classes.iter().enumerate() {
            let Some((row, column)) = find_slot(&grid, c.width) else {
                edge_class_pos[k] = (0, 0);
                continue;
            };
            let x_origin = TILE_OFFSET / 2 + column * (TILE_PIXEL_EXTENT + TILE_OFFSET);
            let y_origin = TILE_OFFSET / 2 + row * (TILE_PIXEL_EXTENT + TILE_OFFSET);
            edge_class_pos[k] = (x_origin, y_origin);
            max_edge = max_edge.max(y_origin + c.width * TILE_PIXEL_EXTENT + TILE_OFFSET / 2);
            for i in 0..c.width {
                for j in 0..c.width {
                    grid[(row + j) as usize][(column + i) as usize] = false;
                }
            }
        }
        AtlasLayout {
            class_pos,
            edge_class_pos,
            tile_loc,
            tile_present,
            used_height: max_height,
            tex_height: pow2_at_least(max_height),
            edge_used_height: max_edge,
        }
    }
}

/// The map data the texture coordinate functions read: `WorldHeightMap`.
pub struct UvSource<'a> {
    pub hm: &'a HeightMapData,
    pub bt: &'a BlendTileData,
    pub atlas: &'a AtlasLayout,
    pub opts: MeshOptions,
}

impl UvSource<'_> {
    fn height(&self, x: i32, y: i32) -> i32 {
        i32::from(self.hm.get_height(x, y))
    }

    /// `getUVForNdx`.
    fn uv_for_ndx(&self, tile_ndx: i32) -> (f32, f32, f32, f32) {
        let base = tile_ndx >> 2;
        if base < 0
            || base as usize >= self.atlas.tile_present.len()
            || !self.atlas.tile_present[base as usize]
        {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let (px, py) = self.atlas.tile_loc[base as usize];
        let mut min_u = px as f32;
        let mut min_v = py as f32;
        let mut max_u = min_u + TILE_PIXEL_EXTENT as f32;
        let mut max_v = min_v + TILE_PIXEL_EXTENT as f32;
        min_u /= TEXTURE_WIDTH as f32;
        min_v /= self.atlas.tex_height as f32;
        max_u /= TEXTURE_WIDTH as f32;
        max_v /= self.atlas.tex_height as f32;
        let mid_x = (min_u + max_u) / 2.0;
        let mid_y = (min_v + max_v) / 2.0;
        if tile_ndx & 2 != 0 {
            max_v = mid_y;
        } else {
            min_v = mid_y;
        }
        if tile_ndx & 1 != 0 {
            min_u = mid_x;
        } else {
            max_u = mid_x;
        }
        (min_u, min_v, max_u, max_v)
    }

    /// `getUVForTileIndex`: fills `u`, `v` and says whether the cell was stretched for a cliff.
    pub fn uv_for_tile_index(&self, ndx: i32, tile_ndx: i16, u: &mut [f32; 4], v: &mut [f32; 4]) -> bool {
        let data_size = self.hm.data_size;
        if !(ndx < data_size && !self.bt.tile_ndxes.is_empty()) {
            return false;
        }
        let (n_u, n_v, x_u, x_v) = self.uv_for_ndx(i32::from(tile_ndx));
        *u = [n_u, x_u, x_u, n_u];
        *v = [x_v, x_v, n_v, n_v];
        if !self.opts.adjust_cliff_textures {
            return false;
        }
        if n_u == 0.0 {
            return false;
        }
        let bt = self.bt;
        let cliff_ndx = bt.cliff_info_ndxes.get(ndx as usize).copied().unwrap_or(0);
        if cliff_ndx != 0 {
            let info = &bt.cliff_info[cliff_ndx as usize];
            let ndx1 = i32::from(tile_ndx) >> 2;
            let ndx2 = i32::from(info.tile_index) >> 2;
            let mut tiles_match = false;
            let mut hit = 0;
            for (i, c) in bt.texture_classes.iter().enumerate() {
                if ndx1 >= c.first_tile && ndx1 < c.first_tile + c.num_tiles {
                    tiles_match = ndx2 >= c.first_tile && ndx2 < c.first_tile + c.num_tiles;
                    hit = i;
                    break;
                }
            }
            if tiles_match {
                let c = &bt.texture_classes[hit];
                let (px, py) = self.atlas.class_pos[hit];
                let mut min_u = px as f32;
                let mut max_v = (py as f32) + (c.width * TILE_PIXEL_EXTENT) as f32;
                min_u /= TEXTURE_WIDTH as f32;
                max_v /= self.atlas.tex_height as f32;
                // `TEXTURE_WIDTH/m_terrainTexHeight` divides two integers.
                let v_factor = (TEXTURE_WIDTH / self.atlas.tex_height) as f32;
                *u = [info.u0 + min_u, info.u1 + min_u, info.u2 + min_u, info.u3 + min_u];
                *v = [
                    info.v0 * v_factor + max_v,
                    info.v1 * v_factor + max_v,
                    info.v2 * v_factor + max_v,
                    info.v3 * v_factor + max_v,
                ];
                return info.flip;
            }
        }
        self.stretch_uv(ndx, tile_ndx, (n_u, n_v, x_u, x_v), u, v)
    }

    /// The `DO_OLD_UV` block of `getUVForTileIndex`: stretching the texture over steep cells.
    fn stretch_uv(
        &self,
        ndx: i32,
        tile_ndx: i16,
        (n_u, n_v, x_u, x_v): (f32, f32, f32, f32),
        u: &mut [f32; 4],
        v: &mut [f32; 4],
    ) -> bool {
        const STRETCH_LIMIT: f32 = 1.5;
        const TILE_LIMIT: f32 = 4.0;
        const TALL_STRETCH_LIMIT: f32 = 2.0;
        const DIAMOND_STRETCH_LIMIT: f32 = 2.4;
        const HEIGHT_SCALE: f32 = MAP_HEIGHT_SCALE / MAP_XY_FACTOR;
        let w = self.hm.width;
        if !(ndx < self.hm.data_size - w - 1) {
            return true;
        }
        let d = |k: i32| i32::from(self.hm.data[k as usize]);
        let (h0, h1, h2, h3) = (d(ndx), d(ndx + 1), d(ndx + w + 1), d(ndx + w));
        let min_h = h0.min(h1).min(h2).min(h3);
        let max_h = h0.max(h1).max(h2).max(h3);
        let delta_h = max_h - min_h;
        let below_limit = min_h + (2 * delta_h + 1) / 3;
        let above_limit = min_h + (delta_h + 1) / 3;
        let below = [h0, h1, h2, h3].iter().filter(|&&h| h < below_limit).count();
        let above = [h0, h1, h2, h3].iter().filter(|&&h| h > above_limit).count();
        let stretch = delta_h as f32 * HEIGHT_SCALE;
        if stretch < STRETCH_LIMIT {
            return false;
        }
        let base_ndx = i32::from(tile_ndx >> 2);
        let classes = &self.bt.texture_classes;
        let mut tex_class = 0;
        while tex_class < classes.len() {
            let c = &classes[tex_class];
            if c.first_tile >= 0 && base_ndx >= c.first_tile && base_ndx < c.first_tile + c.num_tiles {
                break;
            }
            tex_class += 1;
        }
        if tex_class >= classes.len() {
            return false;
        }
        let (px, py) = self.atlas.class_pos[tex_class];
        let ext = (classes[tex_class].width * TILE_PIXEL_EXTENT) as f32;
        let n_ub = px as f32;
        let mut n_vb = py as f32;
        let mut x_ub = n_ub + ext;
        let mut x_vb = n_vb + ext;
        n_vb /= self.atlas.tex_height as f32;
        x_ub /= TEXTURE_WIDTH as f32;
        x_vb /= self.atlas.tex_height as f32;
        let mut divisor = TILE_LIMIT / stretch;
        if divisor > TILE_LIMIT {
            divisor = TILE_LIMIT;
        }
        if divisor < 1.0 {
            divisor = 1.0;
        }
        let delta_v = x_vb - n_vb;
        if above != 1 && below != 1 && (above != 2 || below != 2) && stretch < DIAMOND_STRETCH_LIMIT {
            return false;
        }
        if below == 1 || above > below {
            if h0 == min_h {
                v[0] = n_v + delta_v / divisor;
            } else if h1 == min_h {
                v[1] = n_v + delta_v / divisor;
            } else if h2 == min_h {
                v[2] = x_v - delta_v / divisor;
            } else if h3 == min_h {
                v[3] = x_v - delta_v / divisor;
            }
        } else if above == 1 || below > above {
            if h0 == max_h {
                v[0] = n_v + delta_v / divisor;
            } else if h1 == max_h {
                v[1] = n_v + delta_v / divisor;
            } else if h2 == max_h {
                v[2] = x_v - delta_v / divisor;
            } else if h3 == max_h {
                v[3] = x_v - delta_v / divisor;
            }
        } else {
            if stretch < TALL_STRETCH_LIMIT {
                return false;
            }
            let seam = |dh: i32| {
                let t = dh as f32 * HEIGHT_SCALE;
                let mut s = gm_sqrtf(1.0 + t * t);
                if s < STRETCH_LIMIT {
                    s = 1.0;
                }
                if s > TILE_LIMIT {
                    s = TILE_LIMIT;
                }
                s
            };
            let dx = seam(h3 - h2) * (x_u - n_u);
            let dy = seam(h3 - h0) * (x_v - n_v);
            *u = [n_u, n_u + dx, n_u + dx, n_u];
            *v = [n_v + dy, n_v + dy, n_v, n_v];
            let dx = seam(h1 - h0) * (x_u - n_u);
            let dy = seam(h2 - h1) * (x_v - n_v);
            u[1] = u[0] + dx;
            v[1] = v[3] + dy;
        }
        let mut adj_v = 0.0f32;
        for k in 0..4 {
            if n_vb - v[k] > adj_v {
                adj_v = n_vb - v[k];
            }
        }
        for k in 0..4 {
            v[k] += adj_v;
        }
        adj_v = 0.0;
        let mut adj_u = 0.0f32;
        for k in 0..4 {
            if u[k] - x_ub > adj_u {
                adj_u = u[k] - x_ub;
            }
            if v[k] - x_vb > adj_v {
                adj_v = v[k] - x_vb;
            }
        }
        for k in 0..4 {
            u[k] -= adj_u;
            v[k] -= adj_v;
        }
        true
    }

    /// `getUVData`: the base layer texture coordinates of the cell `(x, y)`.
    pub fn uv_data(&self, x: i32, y: i32, u: &mut [f32; 4], v: &mut [f32; 4]) {
        let ndx = y * self.hm.width + x;
        if ndx < self.hm.data_size && !self.bt.tile_ndxes.is_empty() {
            let tile = self.bt.tile_ndxes[ndx as usize];
            self.uv_for_tile_index(ndx, tile, u, v);
        }
    }

    /// `getAlphaUVData`: the blend layer coordinates, the corner alphas and whether the cell's
    /// triangles flip.
    pub fn alpha_uv_data(&self, x: i32, y: i32, u: &mut [f32; 4], v: &mut [f32; 4]) -> ([u8; 4], bool) {
        let ndx = y * self.hm.width + x;
        let mut alpha = [0u8; 4];
        let mut need_flip = false;
        let mut stretched = false;
        if ndx < self.hm.data_size && !self.bt.tile_ndxes.is_empty() {
            let blend_ndx = self.bt.blend_tile_ndxes[ndx as usize];
            if blend_ndx == 0 {
                stretched = self.uv_for_tile_index(ndx, self.bt.tile_ndxes[ndx as usize], u, v);
            } else {
                let b = &self.bt.blended_tiles[blend_ndx as usize];
                stretched = self.uv_for_tile_index(ndx, b.blend_ndx as i16, u, v);
                let inverted = b.inverted & INVERTED_MASK != 0;
                if b.horiz != 0 {
                    need_flip = b.inverted & FLIPPED_MASK != 0;
                    if inverted {
                        alpha[0] = 255;
                        alpha[3] = 255;
                    } else {
                        alpha[1] = 255;
                        alpha[2] = 255;
                    }
                }
                if b.vert != 0 {
                    need_flip = b.inverted & FLIPPED_MASK != 0;
                    if inverted {
                        alpha[0] = 255;
                        alpha[1] = 255;
                    } else {
                        alpha[2] = 255;
                        alpha[3] = 255;
                    }
                }
                if b.right_diagonal != 0 {
                    if inverted {
                        alpha[1] = 255;
                        if b.long_diagonal != 0 {
                            alpha[0] = 255;
                            alpha[2] = 255;
                        }
                    } else {
                        need_flip = true;
                        alpha[2] = 255;
                        if b.long_diagonal != 0 {
                            alpha[1] = 255;
                            alpha[3] = 255;
                        }
                    }
                }
                if b.left_diagonal != 0 {
                    if inverted {
                        need_flip = true;
                        alpha[0] = 255;
                        if b.long_diagonal != 0 {
                            alpha[1] = 255;
                            alpha[3] = 255;
                        }
                    } else {
                        alpha[3] = 255;
                        if b.long_diagonal != 0 {
                            alpha[0] = 255;
                            alpha[2] = 255;
                        }
                    }
                }
                if b.custom_blend_edge_class >= 0 {
                    alpha = [0; 4];
                    need_flip = false;
                }
            }
        }
        if stretched {
            let p0 = self.height(x, y);
            let p1 = self.height(x + 1, y);
            let p2 = self.height(x + 1, y + 1);
            let p3 = self.height(x, y + 1);
            need_flip = (p0 - p2).abs() > (p1 - p3).abs();
        }
        (alpha, need_flip)
    }
}

/// The lights `doTheLight` reads: `TheGlobalData->m_terrainAmbient[0]`, the diffuse colours and the
/// negated light positions of the first `n` lights at the map's time of day.
struct TerrainLights {
    ambient: [f32; 3],
    diffuse: [[f32; 3]; MAX_GLOBAL_LIGHTS],
    ray: [[f32; 3]; MAX_GLOBAL_LIGHTS],
    count: usize,
}

impl TerrainLights {
    fn new(lighting: Option<&GlobalLighting>, count: usize) -> TerrainLights {
        let mut l = TerrainLights {
            ambient: [0.0; 3],
            diffuse: [[0.0; 3]; MAX_GLOBAL_LIGHTS],
            ray: [[-0.0; 3]; MAX_GLOBAL_LIGHTS],
            count: count.min(MAX_GLOBAL_LIGHTS),
        };
        // `setTimeOfDay` rejects a time outside the four; the lights then stay zero.
        if let Some(g) = lighting {
            if (1..=4).contains(&g.time_of_day) {
                let set = &g.terrain_lighting[(g.time_of_day - 1) as usize];
                l.ambient = set[0].ambient;
                for i in 0..MAX_GLOBAL_LIGHTS {
                    l.diffuse[i] = set[i].diffuse;
                    let p = set[i].light_pos;
                    l.ray[i] = [-p[0], -p[1], -p[2]];
                }
            }
        }
        l
    }

    /// `doTheLight` without dynamic lights and depth fade.
    fn diffuse(&self, normal: [f32; 3], alpha: u8) -> u32 {
        let mut rgb = self.ambient;
        for li in 0..self.count {
            let r = self.ray[li];
            let mut shade = r[0] * normal[0] + r[1] * normal[1] + r[2] * normal[2];
            if shade > 1.0 {
                shade = 1.0;
            }
            if shade < 0.0 {
                shade = 0.0;
            }
            for c in 0..3 {
                rgb[c] += shade * self.diffuse[li][c];
            }
        }
        let mut out = [0i32; 3];
        for c in 0..3 {
            if rgb[c] > 1.0 {
                rgb[c] = 1.0;
            }
            if rgb[c] < 0.0 {
                rgb[c] = 0.0;
            }
            out[c] = (rgb[c] * 255.0) as i32;
        }
        (out[2] as u32) | ((out[1] as u32) << 8) | ((out[0] as u32) << 16) | (u32::from(alpha) << 24)
    }
}

/// `Vector3::Normalized_Cross_Product`.
fn normalized_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let mut r = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let len2 = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
    if len2 != 0.0 {
        let oolen = 1.0 / gm_sqrtf(len2);
        r[0] *= oolen;
        r[1] *= oolen;
        r[2] *= oolen;
    }
    r
}

/// The whole-map terrain mesh: four vertices a cell, cells in rows.
#[derive(Clone, Debug, Default)]
pub struct TerrainMesh {
    pub cells_x: usize,
    pub cells_y: usize,
    /// `cells_x * cells_y * 4` vertices, cell `(i, j)` at `4 * (j * cells_x + i)`.
    pub vertices: Vec<Vertex>,
    pub atlas: AtlasLayout,
    /// The cells of the extra-blend pass (three-way blends), which `zh_render` draws over the
    /// terrain with alpha blending.
    pub extra: Vec<ExtraCell>,
    /// Which cells the reference flips its triangles in (`m_cellFlipState`), one a cell in the
    /// order of `vertices`.
    pub flips: Vec<bool>,
}

impl TerrainMesh {
    /// `WorldHeightMap::getFlipState` for the cell at height map index `(x, y)`.
    pub fn flip_state(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x as usize >= self.cells_x || y as usize >= self.cells_y {
            return false;
        }
        self.flips[y as usize * self.cells_x + x as usize]
    }

    /// The indices of the whole mesh, in the reference's order a cell: `0 2 3  0 1 2`.
    pub fn indices(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.cells_x * self.cells_y * 6);
        for c in 0..(self.cells_x * self.cells_y) as u32 {
            let i = c * 4;
            out.extend_from_slice(&[i, i + 2, i + 3, i, i + 1, i + 2]);
        }
        out
    }
}

/// The index buffer of one vertex buffer tile (`initHeightData`): 32 by 32 cells of
/// `i, i+2, i+3, i, i+1, i+2`.
pub fn tile_indices() -> Vec<u16> {
    let mut ib = Vec::with_capacity(VERTEX_BUFFER_TILE_LENGTH * VERTEX_BUFFER_TILE_LENGTH * 6);
    for c in 0..(VERTEX_BUFFER_TILE_LENGTH * VERTEX_BUFFER_TILE_LENGTH) as u16 {
        let i = c * 4;
        ib.extend_from_slice(&[i, i + 2, i + 3, i, i + 1, i + 2]);
    }
    ib
}

/// Builds the mesh of a parsed map, or `None` when it lacks height or blend data.
pub fn build_terrain_mesh(map: &MapVisual, opts: MeshOptions) -> Option<TerrainMesh> {
    let hm = map.height_map.as_ref()?;
    let bt = map.blend_tile_data.as_ref()?;
    let atlas = AtlasLayout::compute(bt, AtlasLayout::tiles_of_classes(bt));
    Some(build_with_atlas(hm, bt, map.lighting.as_ref(), atlas, opts))
}

/// `HeightMapRenderObjClass::updateVB` over every cell, with a given atlas.
pub fn build_with_atlas(
    hm: &HeightMapData,
    bt: &BlendTileData,
    lighting: Option<&GlobalLighting>,
    atlas: AtlasLayout,
    opts: MeshOptions,
) -> TerrainMesh {
    let uv = UvSource { hm, bt, atlas: &atlas, opts };
    let lights = TerrainLights::new(lighting, opts.num_global_lights);
    let (mx, my) = (hm.width, hm.height);
    let border = hm.border_size;
    let cells_x = (mx - 1).max(0) as usize;
    let cells_y = (my - 1).max(0) as usize;
    let mut vertices = Vec::with_capacity(cells_x * cells_y * 4);
    let mut flips = Vec::with_capacity(cells_x * cells_y);
    let h = |x: i32, y: i32| i32::from(hm.data[(x + mx * y) as usize]);
    // `getXWithOrigin` with the origin at zero.
    let wrap = |v: i32, extent: i32| {
        let max = extent - 1;
        let mut v = v;
        if v < 0 {
            v += max;
        }
        if v >= max {
            v -= max;
        }
        v.clamp(0, max)
    };
    let s = MAP_HEIGHT_SCALE;
    for j in 0..(my - 1) {
        let map_y = wrap(j, my);
        let vn0 = (map_y - 1).max(0);
        let mut vp1 = wrap(j + 1, my) + 1;
        if vp1 >= my {
            vp1 = my - 1;
        }
        for i in 0..(mx - 1) {
            let map_x = wrap(i, mx);
            let un0 = (map_x - 1).max(0);
            let mut up1 = wrap(i + 1, mx) + 1;
            if up1 >= mx {
                up1 = mx - 1;
            }
            let (mut u, mut v) = ([0.0f32; 4], [0.0f32; 4]);
            let (mut ua, mut va) = ([0.0f32; 4], [0.0f32; 4]);
            uv.uv_data(map_x, map_y, &mut u, &mut v);
            let (alpha, flip) = uv.alpha_uv_data(map_x, map_y, &mut ua, &mut va);
            let two = 2.0 * MAP_XY_FACTOR;
            let f = |a: i32, b: i32| s * (a - b) as f32;
            let normals = [
                normalized_cross(
                    [two, 0.0, f(h(map_x + 1, map_y), h(un0, map_y))],
                    [0.0, two, f(h(map_x, map_y + 1), h(map_x, vn0))],
                ),
                normalized_cross(
                    [two, 0.0, f(h(up1, map_y), h(map_x, map_y))],
                    [0.0, two, f(h(map_x + 1, map_y + 1), h(map_x + 1, vn0))],
                ),
                normalized_cross(
                    [two, 0.0, f(h(up1, map_y + 1), h(map_x, map_y + 1))],
                    [0.0, two, f(h(map_x + 1, vp1), h(map_x + 1, map_y))],
                ),
                normalized_cross(
                    [two, 0.0, f(h(map_x + 1, map_y + 1), h(un0, map_y + 1))],
                    [0.0, two, f(h(map_x, vp1), h(map_x, map_y))],
                ),
            ];
            let corners = [(0, 0), (1, 0), (1, 1), (0, 1)];
            let mut quad = [Vertex::default(); 4];
            for k in 0..4 {
                let (dx, dy) = corners[k];
                quad[k] = Vertex {
                    x: ((map_x + dx) as f32 - border as f32) * MAP_XY_FACTOR,
                    y: ((map_y + dy) as f32 - border as f32) * MAP_XY_FACTOR,
                    z: h(map_x + dx, map_y + dy) as f32 * s,
                    diffuse: lights.diffuse(normals[k], alpha[k]),
                    u1: u[k],
                    v1: v[k],
                    u2: ua[k],
                    v2: va[k],
                };
            }
            flips.push(flip);
            if flip {
                quad.rotate_left(1);
            }
            vertices.extend_from_slice(&quad);
        }
    }
    // The extra-blend pass reads the corner light the cells were given (`getStaticDiffuse`); the
    // first vertex of a cell stands for its corner (it is the next corner in a flipped cell).
    let static_diffuse = |x: i32, y: i32| -> u32 {
        if cells_x == 0 || cells_y == 0 {
            return 0;
        }
        let (x, y) = (
            x.clamp(0, cells_x as i32 - 1) as usize,
            y.clamp(0, cells_y as i32 - 1) as usize,
        );
        vertices[4 * (y * cells_x + x)].diffuse
    };
    let extra = uv.extra_cells(&static_diffuse);
    TerrainMesh {
        cells_x,
        cells_y,
        vertices,
        atlas,
        extra,
        flips,
    }
}

/// A small generated map for tests and the image regression test: rolling heights, three tile
/// classes in bands, blended cells and the afternoon light. It holds no retail content.
pub fn synthetic_map(width: i32, height: i32) -> MapVisual {
    use zh_assets::map::{BlendTileInfo, CliffInfo, LightValues, TextureClass};
    let cells = (width * height) as usize;
    let mut data = vec![0u8; cells];
    for y in 0..height {
        for x in 0..width {
            // Integer-only hills with one steep ridge so the cliff stretch path runs.
            let a = ((x * 7 + y * 3) % 23) as u8;
            let b = ((x * 5 + y * 11) % 17) as u8;
            let ridge = if (width / 2..width / 2 + 2).contains(&x) { 40 } else { 0 };
            data[(y * width + x) as usize] = 40 + a + b + ridge;
        }
    }
    let hm = HeightMapData {
        version: 4,
        width,
        height,
        border_size: 0,
        boundaries: Vec::new(),
        data_size: width * height,
        data,
    };
    let class = |first: i32, name: &str| TextureClass {
        first_tile: first,
        num_tiles: 4,
        width: 2,
        legacy: 0,
        name: name.to_string(),
    };
    let mut tile_ndxes = vec![0i16; cells];
    let mut blend_tile_ndxes = vec![0i16; cells];
    for y in 0..height {
        for x in 0..width {
            let band = ((x * 3) / width).min(2);
            let tile = band * 4 + (x % 2) + 2 * (y % 2);
            tile_ndxes[(y * width + x) as usize] = (tile * 4 + ((x / 2) % 2) + 2 * ((y / 2) % 2)) as i16;
            if x % 5 == 0 && y % 3 == 0 {
                blend_tile_ndxes[(y * width + x) as usize] = 1 + ((x + y) % 3) as i16;
            }
        }
    }
    // Blends toward the second class (its tile 4, so tile index 16).
    let blended = |dir: u8, inverted: u8| BlendTileInfo {
        blend_ndx: 16,
        horiz: u8::from(dir == 0),
        vert: u8::from(dir == 1),
        right_diagonal: u8::from(dir == 2),
        left_diagonal: 0,
        inverted,
        long_diagonal: 0,
        custom_blend_edge_class: -1,
    };
    let bt = BlendTileData {
        version: 8,
        data_size: width * height,
        width,
        height,
        tile_ndxes,
        blend_tile_ndxes,
        extra_blend_tile_ndxes: vec![0; cells],
        cliff_info_ndxes: vec![0; cells],
        cell_cliff_state: vec![0; ((width + 7) / 8 * height) as usize],
        flip_state_width: (width + 7) / 8,
        num_bitmap_tiles: 12,
        num_blended_tiles: 4,
        num_cliff_info: 1,
        texture_classes: vec![class(0, "grass"), class(4, "rock"), class(8, "sand")],
        num_edge_tiles: 0,
        edge_texture_classes: Vec::new(),
        blended_tiles: vec![BlendTileInfo::default(), blended(0, 0), blended(1, 1), blended(2, 0)],
        cliff_info: vec![CliffInfo::default()],
        patched_indices: 0,
    };
    let light = |ambient: f32, diffuse: f32| LightValues {
        ambient: [ambient; 3],
        diffuse: [diffuse, diffuse, diffuse * 0.9],
        light_pos: [-0.6, 0.4, -0.7],
    };
    let off = LightValues { ambient: [0.0; 3], diffuse: [0.0; 3], light_pos: [0.0, 0.0, -1.0] };
    let mut terrain = [[off; MAX_GLOBAL_LIGHTS]; 4];
    terrain[1][0] = light(0.35, 0.65);
    let lighting = GlobalLighting {
        version: 3,
        time_of_day: 2,
        terrain_lighting: terrain,
        terrain_objects_lighting: terrain,
        shadow_color: None,
    };
    MapVisual {
        height_map: Some(hm),
        blend_tile_data: Some(bt),
        lighting: Some(lighting),
        ..MapVisual::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_index_buffer_is_the_reference_pattern() {
        let ib = tile_indices();
        assert_eq!(ib.len(), 32 * 32 * 6);
        assert_eq!(&ib[..12], &[0, 2, 3, 0, 1, 2, 4, 6, 7, 4, 5, 6]);
        assert_eq!(*ib.last().unwrap(), 32 * 32 * 4 - 2);
    }

    #[test]
    fn atlas_places_classes_in_reading_order() {
        let map = synthetic_map(16, 16);
        let bt = map.blend_tile_data.as_ref().unwrap();
        let a = AtlasLayout::compute(bt, AtlasLayout::tiles_of_classes(bt));
        // Three classes of width 2 go to the first free cell of the first row, then the next free.
        assert_eq!(a.class_pos[0], (4, 4));
        assert_eq!(a.class_pos[1], (4 + 2 * 264, 4));
        assert_eq!(a.class_pos[2], (4 + 4 * 264, 4));
        assert_eq!(a.used_height, 4 + 2 * 256 + 4);
        assert_eq!(a.tex_height, 1024);
        // Row j of a class sits at y = origin + (width - j - 1) * extent.
        assert_eq!(a.tile_loc[0], (4, 4 + 256));
        assert_eq!(a.tile_loc[2], (4, 4));
    }

    #[test]
    fn the_mesh_is_four_vertices_a_cell_and_deterministic() {
        let map = synthetic_map(24, 20);
        let m = build_terrain_mesh(&map, MeshOptions::default()).unwrap();
        assert_eq!((m.cells_x, m.cells_y), (23, 19));
        assert_eq!(m.vertices.len(), 23 * 19 * 4);
        assert_eq!(m.indices().len(), 23 * 19 * 6);
        let again = build_terrain_mesh(&map, MeshOptions::default()).unwrap();
        assert_eq!(m.vertices, again.vertices);
        let xs: Vec<f32> = m.vertices[..4].iter().map(|v| v.x).collect();
        assert!(xs.iter().all(|&x| x == 0.0 || x == 10.0));
        assert!(m.vertices.iter().all(|v| (v.diffuse >> 24) == 0 || (v.diffuse >> 24) == 255));
        assert!(m.vertices.iter().any(|v| (v.diffuse & 0x00ff_ffff) != 0));
    }
}

// ---- the extra-blend pass and the alpha ramp tiles ----

/// The corner alphas of a blended tile and whether the cell's triangles flip: the common body of
/// `getAlphaUVData` and `getExtraAlphaUVData`.
fn blend_corner_alpha(b: &zh_assets::map::BlendTileInfo) -> ([u8; 4], bool) {
    let mut alpha = [0u8; 4];
    let mut need_flip = false;
    let inverted = b.inverted & INVERTED_MASK != 0;
    let long = b.long_diagonal != 0;
    if b.horiz != 0 {
        need_flip = b.inverted & FLIPPED_MASK != 0;
        if inverted {
            alpha[0] = 255;
            alpha[3] = 255;
        } else {
            alpha[1] = 255;
            alpha[2] = 255;
        }
    }
    if b.vert != 0 {
        need_flip = b.inverted & FLIPPED_MASK != 0;
        if inverted {
            alpha[0] = 255;
            alpha[1] = 255;
        } else {
            alpha[2] = 255;
            alpha[3] = 255;
        }
    }
    if b.right_diagonal != 0 {
        if inverted {
            alpha[1] = 255;
            if long {
                alpha[0] = 255;
                alpha[2] = 255;
            }
        } else {
            need_flip = true;
            alpha[2] = 255;
            if long {
                alpha[1] = 255;
                alpha[3] = 255;
            }
        }
    }
    if b.left_diagonal != 0 {
        if inverted {
            need_flip = true;
            alpha[0] = 255;
            if long {
                alpha[1] = 255;
                alpha[3] = 255;
            }
        } else {
            alpha[3] = 255;
            if long {
                alpha[0] = 255;
                alpha[2] = 255;
            }
        }
    }
    if b.custom_blend_edge_class >= 0 {
        // The pinned tree draws no custom edge: it clears the alpha (nothing reads the edge texture).
        alpha = [0; 4];
        need_flip = false;
    }
    (alpha, need_flip)
}

/// One cell of the extra-blend pass (`HeightMapRenderObjClass::renderExtraBlendTiles`): the third
/// tile of a three-way blend, drawn over the cell after the terrain with alpha blending.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtraCell {
    /// The cell's four vertices (`diffuse` alpha is the blend weight, the colour is the static
    /// light of the corner; `u1`, `v1` address the tile, `u2`, `v2` are zero).
    pub vertices: [Vertex; 4],
    /// The triangles run `1 3 0  1 2 3` instead of `0 2 3  0 1 2`.
    pub flip: bool,
}

impl UvSource<'_> {
    /// `getExtraAlphaUVData`: the corner alphas, the flip and whether the cell was stretched for a
    /// cliff, or `None` when the cell has no extra blend.
    pub fn extra_alpha_uv_data(
        &self,
        x: i32,
        y: i32,
        u: &mut [f32; 4],
        v: &mut [f32; 4],
    ) -> Option<([u8; 4], bool, bool)> {
        let ndx = y * self.hm.width + x;
        if ndx < 0 || ndx >= self.hm.data_size || self.bt.tile_ndxes.is_empty() {
            return None;
        }
        let blend_ndx = *self.bt.extra_blend_tile_ndxes.get(ndx as usize)?;
        if blend_ndx == 0 {
            return None;
        }
        let b = self.bt.blended_tiles.get(blend_ndx as usize)?;
        let cliff = self.uv_for_tile_index(ndx, b.blend_ndx as i16, u, v);
        let (alpha, flip) = blend_corner_alpha(b);
        Some((alpha, flip, cliff))
    }

    /// The cells of the extra-blend pass, in cell order. `static_diffuse(x, y)` is the light of a
    /// cell corner (`getStaticDiffuse`).
    pub fn extra_cells(&self, static_diffuse: &dyn Fn(i32, i32) -> u32) -> Vec<ExtraCell> {
        let (mx, my) = (self.hm.width, self.hm.height);
        let border = self.hm.border_size;
        let s = MAP_HEIGHT_SCALE;
        let mut out = Vec::new();
        for y in 0..(my - 1).max(0) {
            for x in 0..(mx - 1).max(0) {
                let (mut u, mut v) = ([0.0f32; 4], [0.0f32; 4]);
                let Some((alpha, mut flip, cliff)) = self.extra_alpha_uv_data(x, y, &mut u, &mut v)
                else {
                    continue;
                };
                let h = |dx: i32, dy: i32| f32::from(self.hm.data[((x + dx) + mx * (y + dy)) as usize]);
                let (p0, p1, p2, p3) = (h(0, 0) * s, h(1, 0) * s, h(1, 1) * s, h(0, 1) * s);
                // Cliffs sometimes force a flip.
                if cliff && (p0 - p2).abs() > (p1 - p3).abs() {
                    flip = true;
                }
                let corner = |k: usize, dx: i32, dy: i32, z: f32| Vertex {
                    x: (x + dx - border) as f32 * MAP_XY_FACTOR,
                    y: (y + dy - border) as f32 * MAP_XY_FACTOR,
                    z,
                    diffuse: (u32::from(alpha[k]) << 24)
                        | (static_diffuse(x + dx, y + dy) & 0x00ff_ffff),
                    u1: u[k],
                    v1: v[k],
                    u2: 0.0,
                    v2: 0.0,
                };
                out.push(ExtraCell {
                    vertices: [
                        corner(0, 0, 0, p0),
                        corner(1, 1, 0, p1),
                        corner(2, 1, 1, p2),
                        corner(3, 0, 1, p3),
                    ],
                    flip,
                });
            }
        }
        out
    }
}

/// The indices of the extra-blend cells, six a cell as `renderExtraBlendTiles` writes them.
pub fn extra_indices(cells: &[ExtraCell]) -> Vec<u32> {
    let mut out = Vec::with_capacity(cells.len() * 6);
    for (n, c) in cells.iter().enumerate() {
        let i = n as u32 * 4;
        if c.flip {
            out.extend_from_slice(&[i + 1, i + 3, i, i + 1, i + 2, i + 3]);
        } else {
            out.extend_from_slice(&[i, i + 2, i + 3, i, i + 1, i + 2]);
        }
    }
    out
}

/// `NUM_ALPHA_TILES`.
pub const NUM_ALPHA_TILES: usize = 12;
const K_HORIZ: usize = 0;
const K_VERT: usize = 1;
const K_LDIAG: usize = 2;
const K_RDIAG: usize = 3;
const K_LLDIAG: usize = 4;
const K_LRDIAG: usize = 5;
const K_INV: usize = 6;

/// Which of the twelve alpha ramp tiles a blend uses (`getRGBAlphaDataForWidth`).
pub fn alpha_tile_index(b: &zh_assets::map::BlendTileInfo) -> usize {
    let mut k = 0;
    if b.horiz != 0 {
        k = K_HORIZ;
    } else if b.vert != 0 {
        k = K_VERT;
    } else if b.right_diagonal != 0 {
        k = if b.long_diagonal != 0 { K_LRDIAG } else { K_RDIAG };
    } else if b.left_diagonal != 0 {
        k = if b.long_diagonal != 0 { K_LLDIAG } else { K_LDIAG };
    }
    if b.inverted != 0 {
        k += K_INV;
    }
    k
}

/// `setupAlphaTiles`: the alpha of the ramp tile `k` (`0..NUM_ALPHA_TILES`) for a square of
/// `extent` pixels, row by row. `255 - ramp`, where the ramp rises across the tile in the
/// blend's direction (horizontal, vertical, a diagonal or a long diagonal, inverted from `K_INV`).
/// The reference makes these for its flat terrain texture (`getFlatTexture`); the terrain mesh's
/// per-vertex alpha (`blend_corner_alpha`) is the same ramp interpolated over the cell.
pub fn alpha_ramp_tile(k: usize, extent: i32) -> Vec<u8> {
    let inverted = k >= K_INV;
    let base = if inverted { k - K_INV } else { k };
    let mut out = Vec::with_capacity((extent * extent).max(0) as usize);
    for j in 0..extent {
        for i in 0..extent {
            let (mut h, mut v) = (i, j);
            let mut alpha = 255;
            match base {
                K_HORIZ => {
                    if !inverted {
                        h = extent - h - 1;
                    }
                    alpha = alpha * h / (extent - 1);
                }
                K_VERT => {
                    if !inverted {
                        v = extent - v - 1;
                    }
                    alpha = alpha * v / (extent - 1);
                }
                K_RDIAG | K_LRDIAG => {
                    h = extent - h - 1;
                    if !inverted {
                        v = extent - v - 1;
                    }
                    v += h;
                    if base == K_LRDIAG {
                        v -= extent;
                    }
                    alpha = alpha * v / (extent - 1);
                }
                K_LDIAG | K_LLDIAG => {
                    if !inverted {
                        v = extent - v - 1;
                    }
                    v += h;
                    if base == K_LLDIAG {
                        v -= extent;
                    }
                    alpha = alpha * v / (extent - 1);
                }
                _ => {}
            }
            out.push((255 - alpha.clamp(0, 255)) as u8);
        }
    }
    out
}

#[cfg(test)]
mod extra_blend_tests {
    use super::*;
    use zh_assets::map::BlendTileInfo;

    fn info(f: impl FnOnce(&mut BlendTileInfo)) -> BlendTileInfo {
        let mut b = BlendTileInfo {
            blend_ndx: 0,
            horiz: 0,
            vert: 0,
            right_diagonal: 0,
            left_diagonal: 0,
            inverted: 0,
            long_diagonal: 0,
            custom_blend_edge_class: -1,
        };
        f(&mut b);
        b
    }

    #[test]
    fn corner_alphas_follow_the_blend_direction() {
        let (a, f) = blend_corner_alpha(&info(|b| b.horiz = 1));
        assert_eq!((a, f), ([0, 255, 255, 0], false));
        let (a, _) = blend_corner_alpha(&info(|b| {
            b.horiz = 1;
            b.inverted = 1;
        }));
        assert_eq!(a, [255, 0, 0, 255]);
        let (a, _) = blend_corner_alpha(&info(|b| b.vert = 1));
        assert_eq!(a, [0, 0, 255, 255]);
        // A right diagonal that is not inverted has to flip the cell's triangles.
        let (a, f) = blend_corner_alpha(&info(|b| b.right_diagonal = 1));
        assert_eq!((a, f), ([0, 0, 255, 0], true));
        let (a, f) = blend_corner_alpha(&info(|b| {
            b.left_diagonal = 1;
            b.long_diagonal = 1;
        }));
        assert_eq!((a, f), ([255, 0, 255, 255], false));
        // A forced flip bit on a straight blend.
        let (_, f) = blend_corner_alpha(&info(|b| {
            b.vert = 1;
            b.inverted = 2;
        }));
        assert!(f);
    }

    #[test]
    fn a_custom_edge_blend_draws_nothing() {
        let (a, f) = blend_corner_alpha(&info(|b| {
            b.right_diagonal = 1;
            b.custom_blend_edge_class = 3;
        }));
        assert_eq!((a, f), ([0; 4], false));
    }

    #[test]
    fn the_alpha_tile_is_chosen_by_direction_and_inversion() {
        assert_eq!(alpha_tile_index(&info(|b| b.horiz = 1)), 0);
        assert_eq!(alpha_tile_index(&info(|b| b.vert = 1)), 1);
        assert_eq!(alpha_tile_index(&info(|b| b.left_diagonal = 1)), 2);
        assert_eq!(alpha_tile_index(&info(|b| b.right_diagonal = 1)), 3);
        assert_eq!(
            alpha_tile_index(&info(|b| {
                b.left_diagonal = 1;
                b.long_diagonal = 1;
            })),
            4
        );
        assert_eq!(
            alpha_tile_index(&info(|b| {
                b.right_diagonal = 1;
                b.long_diagonal = 1;
            })),
            5
        );
        assert_eq!(
            alpha_tile_index(&info(|b| {
                b.vert = 1;
                b.inverted = 1;
            })),
            7
        );
        assert_eq!(NUM_ALPHA_TILES, K_INV * 2);
    }

    #[test]
    fn the_ramp_tiles_run_across_their_square() {
        let n = 8;
        let t = alpha_ramp_tile(K_HORIZ, n);
        let at = |t: &[u8], x: i32, y: i32| t[(y * n + x) as usize];
        // Uninverted horizontal: the weight (255 - ramp) is full on the left edge, empty on the
        // right, and the same on every row.
        assert_eq!(at(&t, 0, 3), 0);
        assert_eq!(at(&t, n - 1, 3), 255);
        assert_eq!(at(&t, 0, 0), at(&t, 0, 7));
        let inv = alpha_ramp_tile(K_HORIZ + K_INV, n);
        assert_eq!(at(&inv, 0, 0), 255);
        assert_eq!(at(&inv, n - 1, 0), 0);
        // A vertical one runs down the rows.
        let v = alpha_ramp_tile(K_VERT, n);
        assert_eq!((at(&v, 2, 0), at(&v, 2, n - 1)), (0, 255));
        // The ramp is monotonic along its direction.
        let row: Vec<u8> = (0..n).map(|x| at(&t, x, 0)).collect();
        assert!(row.windows(2).all(|w| w[0] <= w[1]), "{row:?}");
        // A diagonal ramp reaches both ends.
        let d = alpha_ramp_tile(K_RDIAG, n);
        assert!(d.contains(&0) && d.contains(&255));
        assert_eq!(d.len(), (n * n) as usize);
    }
}
