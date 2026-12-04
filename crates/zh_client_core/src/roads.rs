//! The map's roads as textured strips (slice R3 of `docs/CLIENT_ARCHITECTURE_PLAN.md`):
//! `W3DRoadBuffer` of `vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Source/W3DDevice/GameClient/W3DRoadBuffer.cpp`.
//!
//! No packet: device code. Checked by the unit tests below (geometry facts of the reference's
//! formulas on synthetic roads) and by images; `W3DRoadBuffer` writes DX8 vertex buffers that
//! need a device, so there is no C++ oracle of the vertices.
//!
//! Ported, in the order of `W3DRoadBuffer::loadRoads`:
//! - `addMapObjects` and `addMapObject`: each road point pair (`FLAG_ROAD_POINT1`, then
//!   `FLAG_ROAD_POINT2`) becomes a segment of its road type's width; identical segments are dropped
//!   and chained ones are put in order and flipped (`checkLinkBefore`, `checkLinkAfter`);
//! - `updateCountsAndFlags`;
//! - `insertCurveSegments` and `insertCurveSegmentAt`: a corner of two segments of one type, where
//!   nothing else meets, is rounded by curve pieces (or mitred when the turn is slight or the point
//!   is angled), with `miter` and `rotateAbout`;
//! - `preloadRoadSegment`, `loadCurve` and `loadFloat4PtSection`: the quad of each piece is cut into
//!   columns a map cell apart, flattened at the highest corner of the cells under it and floated
//!   `MAP_HEIGHT_SCALE / 8` above, with the reference's UVs (the alpha fades are in the texture);
//! - `updateLighting`: the terrain's static diffuse at each vertex.
//!
//! Not ported (the pieces are left as plain overlapping strips): `insertTeeIntersections` and the
//! `loadTee`, `loadY`, `loadH` and four way pieces, `insertCrossTypeJoins` with `loadAlphaJoin` and
//! the stacking order between road types, and the dynamic light pass. Bridges are not roads.

use zh_assets::map::MapObjectEntry;
use zh_common::io::map_object::{
    FLAG_ROAD_CORNER_ANGLED, FLAG_ROAD_CORNER_TIGHT, FLAG_ROAD_JOIN, FLAG_ROAD_POINT1,
    FLAG_ROAD_POINT2, MAP_HEIGHT_SCALE,
};
use zh_common::math::gamemath::{gm_acosf, gm_cosf, gm_sinf};

use crate::model_scene::{DrawGroup, DrawVertex, MeshDraw, ObjectDraw};
use crate::terrain_mesh::MAP_XY_FACTOR;

const TEE_WIDTH_ADJUSTMENT: f32 = 1.03;
const CORNER_RADIUS: f32 = 1.5;
const TIGHT_CORNER_RADIUS: f32 = 0.5;
const DEFAULT_ROAD_SCALE: f32 = 8.0;
const MAX_SEG_VERTEX: usize = 500;
const MAX_SEG_INDEX: usize = 2000;
const FLOAT_AMOUNT: f32 = MAP_HEIGHT_SCALE / 8.0;
const MAX_ERROR: f32 = MAP_HEIGHT_SCALE * 1.1;

type V2 = [f32; 2];

fn add(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: V2, k: f32) -> V2 {
    [a[0] * k, a[1] * k]
}
fn dot(a: V2, b: V2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: V2) -> f32 {
    zh_common::math::gm_sqrtf(a[0] * a[0] + a[1] * a[1])
}
/// `Vector2::Normalize`.
fn normalize(a: V2) -> V2 {
    let l2 = a[0] * a[0] + a[1] * a[1];
    if l2 != 0.0 {
        mul(a, 1.0 / zh_common::math::gm_sqrtf(l2))
    } else {
        a
    }
}
/// `Vector2::Rotate`.
fn rotate(a: V2, angle: f32) -> V2 {
    let (s, c) = (gm_sinf(angle), gm_cosf(angle));
    [a[0] * c - a[1] * s, a[0] * s + a[1] * c]
}
/// `W3DRoadBuffer::rotateAbout`.
fn rotate_about(p: V2, center: V2, angle: f32) -> V2 {
    let org = sub(p, center);
    let mut off = rotate(org, angle);
    off[1] -= org[1];
    off[0] -= org[0];
    add(p, off)
}

/// A line of the road plane with `LineSegClass`'s fields (z is zero throughout).
#[derive(Clone, Copy)]
struct Line {
    p0: V2,
    dir: V2,
}

impl Line {
    fn new(p0: V2, p1: V2) -> Self {
        let dp = sub(p1, p0);
        let length = len(dp);
        Self {
            p0,
            dir: if length != 0.0 {
                mul(dp, 1.0 / length)
            } else {
                [0.0, 0.0]
            },
        }
    }

    /// `LineSegClass::Find_Intersection`: the closest points of the two lines, `None` when parallel.
    fn intersect(&self, other: &Line) -> Option<(V2, V2)> {
        let cross = |a: V2, b: V2| a[0] * b[1] - a[1] * b[0];
        let c1 = cross(self.dir, other.dir);
        let c2 = cross(sub(other.p0, self.p0), other.dir);
        let top1 = c2 * c1;
        let bottom1 = c1 * c1;
        let c3 = cross(other.dir, self.dir);
        let c4 = cross(sub(self.p0, other.p0), self.dir);
        let top2 = c4 * c3;
        let bottom2 = c3 * c3;
        if bottom1 != 0.0 && bottom2 != 0.0 {
            let l1 = top1 / bottom1;
            let l2 = top2 / bottom2;
            Some((
                add(self.p0, mul(self.dir, l1)),
                add(other.p0, mul(other.dir, l2)),
            ))
        } else {
            None
        }
    }
}

/// `TRoadPt`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct RoadPt {
    loc: V2,
    top: V2,
    bottom: V2,
    count: i32,
    last: bool,
    multi: bool,
    is_angled: bool,
    is_join: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// `TCorner`, in the order the reference loads them in.
enum Kind {
    Segment,
    Curve,
    Tee,
    FourWay,
    ThreeWayY,
    ThreeWayH,
    ThreeWayHFlip,
    AlphaJoin,
}

mod junction;

/// `RoadSegment`.
#[derive(Clone, Debug)]
struct Road {
    pt1: RoadPt,
    pt2: RoadPt,
    curve_radius: f32,
    kind: Kind,
    scale: f32,
    width_in_texture: f32,
    unique_id: u32,
    vertices: Vec<([f32; 3], [f32; 2])>,
    indices: Vec<u32>,
}

impl Road {
    fn blank() -> Self {
        Self {
            pt1: RoadPt::default(),
            pt2: RoadPt::default(),
            curve_radius: 0.0,
            kind: Kind::Segment,
            scale: 1.0,
            width_in_texture: 1.0,
            unique_id: 0,
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }
}

/// What a road type of `Roads.ini` gives (`TerrainRoadType`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoadType {
    pub id: u32,
    pub texture: String,
    pub width: f32,
    pub width_in_texture: f32,
}

/// The terrain under the roads (`BaseHeightMapRenderObjClass`).
pub trait RoadTerrain {
    /// `getMaxCellHeight`.
    fn max_cell_height(&self, x: f32, y: f32) -> f32;
    /// `getMinHeightValue` and `getMaxHeightValue`, times `MAP_HEIGHT_SCALE`.
    fn height_range(&self) -> (f32, f32);
    /// `getStaticDiffuse` at a height map point (border included), `0xRRGGBB`.
    fn static_diffuse(&self, x: i32, y: i32) -> u32;
    /// `getBorderSizeInline`.
    fn border_size(&self) -> i32;
}

/// A map's height map and terrain mesh as the terrain under its roads.
pub struct MapTerrain<'a> {
    pub height_map: &'a zh_assets::map::HeightMapData,
    pub mesh: &'a crate::terrain_mesh::TerrainMesh,
}

impl RoadTerrain for MapTerrain<'_> {
    fn max_cell_height(&self, x: f32, y: f32) -> f32 {
        let hm = self.height_map;
        let (w, h) = (hm.width, hm.height);
        let mut ix = (x / MAP_XY_FACTOR) as i32 + hm.border_size;
        let mut iy = (y / MAP_XY_FACTOR) as i32 + hm.border_size;
        ix = ix.max(0);
        iy = iy.max(0);
        if ix >= w - 1 {
            ix = w - 2;
        }
        if iy >= h - 1 {
            iy = h - 2;
        }
        let at = |dx: i32, dy: i32| f32::from(hm.get_height(ix + dx, iy + dy)) * MAP_HEIGHT_SCALE;
        at(0, 0).max(at(1, 0)).max(at(1, 1)).max(at(0, 1))
    }

    fn height_range(&self) -> (f32, f32) {
        let d = &self.height_map.data;
        let min = d.iter().copied().min().unwrap_or(0);
        let max = d.iter().copied().max().unwrap_or(0);
        (
            f32::from(min) * MAP_HEIGHT_SCALE,
            f32::from(max) * MAP_HEIGHT_SCALE,
        )
    }

    /// The first vertex of the mesh cell, which `updateVB` lights from `getStaticDiffuse`.
    fn static_diffuse(&self, x: i32, y: i32) -> u32 {
        let m = self.mesh;
        let (cx, cy) = (m.cells_x as i32, m.cells_y as i32);
        let (x, y) = (x.clamp(0, cx - 1), y.clamp(0, cy - 1));
        m.vertices[4 * (y as usize * m.cells_x + x as usize)].diffuse & 0x00ff_ffff
    }

    fn border_size(&self) -> i32 {
        self.height_map.border_size
    }
}

/// The roads of a map, as one vertex and index list per road type.
#[derive(Clone, Debug, Default)]
pub struct RoadLayer {
    pub road_type: u32,
    pub texture: String,
    /// Position, UV and `0xAARRGGBB`.
    pub vertices: Vec<([f32; 3], [f32; 2], u32)>,
    pub indices: Vec<u32>,
}

struct Buffer {
    roads: Vec<Road>,
}

impl Buffer {
    /// `addMapObjects`.
    fn add_map_objects(
        &mut self,
        objects: &[MapObjectEntry],
        find: &dyn Fn(&str) -> Option<RoadType>,
        types: &mut Vec<RoadType>,
    ) {
        let mut i = 0;
        while i < objects.len() {
            let o = &objects[i];
            if o.flags & FLAG_ROAD_POINT1 != 0 {
                let Some(o2) = objects.get(i + 1) else { break };
                if o2.flags & FLAG_ROAD_POINT2 == 0 {
                    i += 1;
                    continue;
                }
                let loc1 = [o.location[0], o.location[1]];
                let mut loc2 = [o2.location[0], o2.location[1]];
                if loc1 == loc2 {
                    loc2[0] += 0.25;
                }
                let mut road = Road::blank();
                road.scale = DEFAULT_ROAD_SCALE;
                road.width_in_texture = 1.0;
                road.unique_id = 1;
                if let Some(t) = find(&o.name) {
                    road.width_in_texture = t.width_in_texture;
                    road.scale = t.width;
                    road.unique_id = t.id;
                    if !types.iter().any(|x| x.id == t.id) {
                        types.push(t);
                    }
                }
                road.pt1.loc = loc1;
                road.pt1.is_angled = o.flags & FLAG_ROAD_CORNER_ANGLED != 0;
                road.pt1.is_join = o.flags & FLAG_ROAD_JOIN != 0;
                road.pt2.loc = loc2;
                road.pt2.is_angled = o2.flags & FLAG_ROAD_CORNER_ANGLED != 0;
                road.pt2.is_join = o2.flags & FLAG_ROAD_JOIN != 0;
                road.kind = Kind::Segment;
                road.curve_radius = if o.flags & FLAG_ROAD_CORNER_TIGHT != 0 {
                    TIGHT_CORNER_RADIUS
                } else {
                    CORNER_RADIUS
                };
                self.add_map_object(road, true);
                i += 1;
            }
            i += 1;
        }
        let first = std::mem::take(&mut self.roads);
        for r in first {
            self.add_map_object(r, false);
        }
    }

    /// `addMapObject`.
    fn add_map_object(&mut self, mut cur: Road, update_counts: bool) {
        let (loc1, loc2) = (cur.pt1.loc, cur.pt2.loc);
        let road_vector = sub(loc2, loc1);
        let normal = [-road_vector[1], road_vector[0]];
        let normal = mul(normalize(normal), cur.scale * cur.width_in_texture / 2.0);
        cur.pt1.top = add(loc1, normal);
        cur.pt1.bottom = sub(loc1, normal);
        cur.pt2.top = add(loc2, normal);
        cur.pt2.bottom = sub(loc2, normal);
        if update_counts {
            self.update_counts(&mut cur);
        }
        let (mut flip, mut add_before, mut add_after, mut both_match) =
            (false, false, false, false);
        let mut i = 0;
        while i < self.roads.len() {
            both_match = false;
            let r = &self.roads[i];
            if (r.pt1.loc == loc1 && r.pt2.loc == loc2) || (r.pt1.loc == loc2 && r.pt2.loc == loc1)
            {
                both_match = true;
                break;
            }
            if cur.pt1.count == 1 {
                if r.pt1.loc == loc1 {
                    flip = true;
                    add_after = true;
                }
                if r.pt2.loc == loc1 {
                    flip = false;
                    add_before = true;
                }
            }
            if cur.pt2.count == 1 {
                if r.pt1.loc == loc2 {
                    flip = false;
                    add_after = true;
                }
                if r.pt2.loc == loc2 {
                    flip = true;
                    add_before = true;
                }
            }
            if add_before || add_after {
                break;
            }
            i += 1;
        }
        if both_match {
            return;
        }
        let mut add_index = i;
        if add_after {
            add_index += 1;
        }
        self.roads.insert(add_index.min(self.roads.len()), cur);
        if flip {
            let r = &mut self.roads[add_index];
            std::mem::swap(&mut r.pt1, &mut r.pt2);
        }
        if add_before {
            self.check_link_before(add_index);
        } else if add_after {
            self.check_link_after(add_index);
        }
    }

    /// `updateCounts`.
    fn update_counts(&mut self, road: &mut Road) {
        road.pt1.last = true;
        road.pt2.last = true;
        road.pt1.multi = false;
        road.pt2.multi = false;
        road.pt1.count = 0;
        road.pt2.count = 0;
        let (loc1, loc2) = (road.pt1.loc, road.pt2.loc);
        for r in &mut self.roads {
            if r.unique_id != road.unique_id {
                continue;
            }
            if r.pt1.loc == loc1 {
                r.pt1.count += 1;
                road.pt1.count += 1;
            }
            if r.pt1.loc == loc2 {
                r.pt1.count += 1;
                road.pt2.count += 1;
            }
            if r.pt2.loc == loc1 {
                r.pt2.count += 1;
                road.pt1.count += 1;
            }
            if r.pt2.loc == loc2 {
                r.pt2.count += 1;
                road.pt2.count += 1;
            }
            r.pt1.multi = r.pt1.count > 1;
            r.pt2.multi = r.pt2.count > 1;
        }
        road.pt1.multi = road.pt1.count > 1;
        road.pt2.multi = road.pt2.count > 1;
    }

    /// `updateCountsAndFlags`.
    fn update_counts_and_flags(&mut self) {
        for r in &mut self.roads {
            r.pt1.last = true;
            r.pt2.last = true;
            r.pt1.count = 0;
            r.pt2.count = 0;
        }
        for j in (1..self.roads.len()).rev() {
            let (loc1, loc2, id) = (
                self.roads[j].pt1.loc,
                self.roads[j].pt2.loc,
                self.roads[j].unique_id,
            );
            for i in 0..j {
                if self.roads[i].unique_id != id {
                    continue;
                }
                if self.roads[i].pt1.loc == loc1 {
                    self.roads[i].pt1.last = false;
                    self.roads[i].pt1.count += 1;
                    self.roads[j].pt1.count += 1;
                }
                if self.roads[i].pt1.loc == loc2 {
                    self.roads[i].pt1.last = false;
                    self.roads[i].pt1.count += 1;
                    self.roads[j].pt2.count += 1;
                }
                if self.roads[i].pt2.loc == loc1 {
                    self.roads[i].pt2.last = false;
                    self.roads[i].pt2.count += 1;
                    self.roads[j].pt1.count += 1;
                }
                if self.roads[i].pt2.loc == loc2 {
                    self.roads[i].pt2.last = false;
                    self.roads[i].pt2.count += 1;
                    self.roads[j].pt2.count += 1;
                }
            }
        }
    }

    /// `moveRoadSegTo`.
    fn move_road_seg_to(&mut self, from: usize, to: usize) {
        if from >= self.roads.len() || to >= self.roads.len() || from == to {
            return;
        }
        let r = self.roads.remove(from);
        self.roads.insert(to, r);
    }

    fn flip(&mut self, i: usize) {
        let r = &mut self.roads[i];
        std::mem::swap(&mut r.pt1, &mut r.pt2);
    }

    /// `checkLinkBefore`.
    fn check_link_before(&mut self, ndx: usize) {
        if self.roads[ndx].pt2.count != 1 {
            return;
        }
        let mut loc2 = self.roads[ndx].pt2.loc;
        let n = self.roads.len();
        let mut end_of_cur = ndx + 1;
        while end_of_cur + 1 < n {
            if self.roads[end_of_cur].pt1.loc != self.roads[end_of_cur + 1].pt2.loc {
                break;
            }
            end_of_cur += 1;
        }
        let mut check = end_of_cur + 1;
        while check < n {
            if self.roads[check].pt1.loc == loc2 {
                self.move_road_seg_to(check, ndx);
                loc2 = self.roads[ndx].pt2.loc;
                if self.roads[ndx].pt2.count != 1 {
                    return;
                }
                end_of_cur += 1;
            } else if self.roads[check].pt2.loc == loc2 {
                self.flip(check);
                self.move_road_seg_to(check, ndx);
                loc2 = self.roads[ndx].pt2.loc;
                if self.roads[ndx].pt2.count != 1 {
                    return;
                }
                end_of_cur += 1;
            } else {
                check += 1;
            }
            if check <= end_of_cur {
                check = end_of_cur + 1;
            }
        }
    }

    /// `checkLinkAfter`.
    fn check_link_after(&mut self, mut ndx: usize) {
        if self.roads[ndx].pt1.count != 1 || ndx + 1 >= self.roads.len() {
            return;
        }
        let mut loc1 = self.roads[ndx].pt1.loc;
        let mut check = ndx + 1;
        while check < self.roads.len() && ndx + 1 < self.roads.len() {
            if self.roads[check].pt2.loc == loc1 {
                ndx += 1;
                self.move_road_seg_to(check, ndx);
                loc1 = self.roads[ndx].pt1.loc;
                if self.roads[ndx].pt1.count != 1 {
                    return;
                }
            } else if self.roads[check].pt1.loc == loc1 {
                self.flip(check);
                ndx += 1;
                self.move_road_seg_to(check, ndx);
                loc1 = self.roads[ndx].pt1.loc;
                if self.roads[ndx].pt1.count != 1 {
                    return;
                }
            } else {
                check += 1;
            }
        }
    }

    /// `insertCurveSegments`.
    fn insert_curve_segments(&mut self) {
        let n = self.roads.len();
        let mut start: Option<usize> = None;
        for i in 0..n {
            if i + 1 < n && self.roads[i].pt1.loc == self.roads[i + 1].pt2.loc {
                if self.roads[i + 1].pt2.count == 1 && self.roads[i].pt1.count == 1 {
                    self.insert_curve_segment_at(i, i + 1);
                    if start.is_none() {
                        start = Some(i);
                    }
                }
            } else if let Some(s) = start {
                if self.roads[i].pt1.loc == self.roads[s].pt2.loc
                    && self.roads[s].pt2.count == 1
                    && self.roads[i].pt1.count == 1
                {
                    self.insert_curve_segment_at(i, s);
                }
                start = None;
            }
        }
    }

    /// `miter`.
    fn miter(&mut self, n1: usize, n2: usize) {
        let line = |a: V2, b: V2| Line::new(a, b);
        let (a, b) = (&self.roads[n1], &self.roads[n2]);
        let top = line(a.pt1.top, a.pt2.top).intersect(&line(b.pt1.top, b.pt2.top));
        let bottom = line(a.pt1.bottom, a.pt2.bottom).intersect(&line(b.pt1.bottom, b.pt2.bottom));
        if let Some((p, _)) = top {
            self.roads[n2].pt2.top = p;
            self.roads[n1].pt1.top = p;
        }
        if let Some((p, _)) = bottom {
            self.roads[n2].pt2.bottom = p;
            self.roads[n1].pt1.bottom = p;
        }
    }

    /// `insertCurveSegmentAt`: `pr1..pr4` are the points of the two segments as the C++ names them.
    fn insert_curve_segment_at(&mut self, n1: usize, n2: usize) {
        const DOT_LIMIT: f32 = 0.5;
        let radius = self.roads[n1].curve_radius * self.roads[n1].scale;
        let original = self.roads[n1].pt1.loc;
        if self.roads[n1].unique_id != self.roads[n2].unique_id {
            return;
        }
        let l1 = Line::new(self.roads[n1].pt1.loc, self.roads[n1].pt2.loc);
        let l2 = Line::new(self.roads[n2].pt1.loc, self.roads[n2].pt2.loc);
        let cur_sin = dot(l1.dir, l2.dir);
        let xp = l1.dir[0] * l2.dir[1] - l1.dir[1] * l2.dir[0];
        // Which end of which segment each C++ pointer names: (segment, 1 or 2).
        let (pr1, pr2, pr3, pr4, line1, line2);
        if xp > 0.0 {
            (pr1, pr2, pr3, pr4) = ((n1, 1), (n1, 2), (n2, 1), (n2, 2));
            (line1, line2) = (l1, l2);
        } else {
            (pr4, pr3, pr2, pr1) = ((n1, 1), (n1, 2), (n2, 1), (n2, 2));
            let p = |r: (usize, u8), s: &Buffer| s.get(r);
            line1 = Line::new(p(pr1, self), p(pr2, self));
            line2 = Line::new(p(pr3, self), p(pr4, self));
        }
        let angle = gm_acosf(cur_sin);
        let count = angle / (std::f32::consts::PI / 6.0);
        if count < 0.9 || self.roads[n1].pt1.is_angled {
            self.miter(n1, n2);
            return;
        }
        let rot = |v: V2| rotate(v, -std::f32::consts::PI / 2.0);
        let offset1 = rot(mul(line1.dir, radius));
        let offset2 = rot(mul(line2.dir, radius));
        let o1 = Line::new(add(self.get(pr1), offset1), add(self.get(pr2), offset1));
        let o2 = Line::new(add(self.get(pr3), offset2), add(self.get(pr4), offset2));
        let Some((int1, _)) = o1.intersect(&o2) else {
            return;
        };
        self.roads[n2].pt2.last = true;
        let cross1 = Line::new(int1, sub(int1, offset2));
        let cross2 = Line::new(int1, sub(int1, offset1));
        let int1 = cross1.intersect(&line2).map_or(int1, |(p, _)| p);
        let int3 = cross2.intersect(&line1).map_or(int1, |(p, _)| p);
        if dot(line2.dir, sub(int1, self.get(pr3))) < DOT_LIMIT
            || dot(line1.dir, sub(self.get(pr2), int3)) < DOT_LIMIT
        {
            self.set(pr1, original);
            self.set(pr4, original);
            self.miter(n1, n2);
            return;
        }
        self.set(pr4, int1);
        let step = -std::f32::consts::PI / 6.0;
        let mut pt2 = self.get(pr4);
        let pt1 = self.get(pr3);
        let mut direction = sub(pt1, pt2);
        let mut center = normalize([-direction[1], direction[0]]);
        center = add(
            mul(center, self.roads[n1].curve_radius * self.roads[n1].scale),
            pt2,
        );
        pt2 = rotate_about(pt2, center, step);
        direction = rotate(direction, step);
        let mut pt1 = add(pt2, direction);
        self.push_curve(n1, pt2, pt1);
        if count > 2.0 {
            let mut i = 2;
            while (i as f32) < count {
                direction = rotate(direction, step);
                pt2 = rotate_about(pt2, center, step);
                pt1 = add(pt2, direction);
                self.push_curve(n1, pt2, pt1);
                i += 1;
            }
        }
        self.set(pr1, int3);
        self.roads[n1].pt1.last = true;
        if count > 1.0 {
            let p2 = self.get(pr1);
            let p1 = sub(add(p2, p2), self.get(pr2));
            let direction = sub(p1, p2);
            let p1 = add(p2, direction);
            self.push_curve(n1, p2, p1);
        }
        for (n, end2) in [(n1, false), (n2, true)] {
            let r = &self.roads[n];
            let v = sub(r.pt2.loc, r.pt1.loc);
            let nrm = mul(normalize([-v[1], v[0]]), r.scale * r.width_in_texture / 2.0);
            let r = &mut self.roads[n];
            let pt = if end2 { &mut r.pt2 } else { &mut r.pt1 };
            pt.top = add(pt.loc, nrm);
            pt.bottom = sub(pt.loc, nrm);
        }
    }

    fn get(&self, r: (usize, u8)) -> V2 {
        if r.1 == 1 {
            self.roads[r.0].pt1.loc
        } else {
            self.roads[r.0].pt2.loc
        }
    }

    fn set(&mut self, r: (usize, u8), v: V2) {
        if r.1 == 1 {
            self.roads[r.0].pt1.loc = v;
        } else {
            self.roads[r.0].pt2.loc = v;
        }
    }

    fn push_curve(&mut self, like: usize, p1: V2, p2: V2) {
        let mut c = Road::blank();
        c.pt1.loc = p1;
        c.pt2.loc = p2;
        c.pt1.last = true;
        c.pt2.last = true;
        c.scale = self.roads[like].scale;
        c.width_in_texture = self.roads[like].width_in_texture;
        c.kind = Kind::Curve;
        c.curve_radius = self.roads[like].curve_radius;
        c.unique_id = self.roads[like].unique_id;
        self.roads.push(c);
    }
}

/// One column of the strip a piece is cut into (`TColumn`): always collapsed, so the two edge
/// vertices at the height of the highest cell corner under it.
#[derive(Clone, Copy)]
struct Column {
    deleted: bool,
    vtx: [[f32; 3]; 2],
    u_index: f32,
    vertex_index: [usize; 2],
}

/// `loadFloat4PtSection`.
#[allow(clippy::too_many_arguments)]
fn load_quad(
    road: &mut Road,
    terrain: &dyn RoadTerrain,
    loc: V2,
    mut road_normal: V2,
    mut road_vector: V2,
    corners: [V2; 4],
    u_offset: f32,
    v_offset: f32,
    u_scale: f32,
    v_scale: f32,
) {
    const BL: usize = 0;
    const BR: usize = 1;
    const TL: usize = 2;
    const TR: usize = 3;
    let road_len = len(road_vector);
    let half_height = len(road_normal);
    road_normal = normalize(road_normal);
    road_vector = normalize(road_vector);
    let u_count = ((road_len / MAP_XY_FACTOR) as i32 + 1).max(2);
    let v_count = (((2.0 * half_height / MAP_XY_FACTOR) as i32 + 1).max(2)).min(100);
    let (map_min, map_max) = terrain.height_range();
    let v3 = |p: V2| [p[0], p[1], 0.0];
    let sub3 = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let origin = v3(corners[BL]);
    let u_vector1 = sub3(v3(corners[BR]), v3(corners[BL]));
    let mut u_vector2 = sub3(v3(corners[TR]), v3(corners[TL]));
    let v_vector1 = sub3(v3(corners[TL]), v3(corners[BL]));
    let v_vector2 = sub3(v3(corners[TR]), v3(corners[BR]));
    for k in 0..3 {
        u_vector2[k] += v_vector1[k] - v_vector2[k];
    }
    let mut vertices: Vec<([f32; 3], [f32; 2])> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let blank = Column {
        deleted: true,
        vtx: [[0.0; 3]; 2],
        u_index: 0.0,
        vertex_index: [0; 2],
    };
    let (mut prev, mut cur, mut next) = (blank, blank, blank);
    for i in 0..=u_count {
        let i_factor = i as f32 / (u_count - 1) as f32;
        let i_bar = 1.0 - i_factor;
        if i < u_count {
            next = Column {
                deleted: false,
                u_index: i as f32,
                ..blank
            };
            let mut min_h = map_max;
            let mut max_h = map_min;
            let mut edge = [[0.0f32; 3]; 2];
            for j in 0..v_count {
                let j_factor = j as f32 / (v_count - 1) as f32;
                let j_bar = 1.0 - j_factor;
                let mut p = [0.0f32; 3];
                for k in 0..3 {
                    p[k] = origin[k]
                        + (u_vector1[k] * j_bar * i_factor)
                        + (u_vector2[k] * j_factor * i_factor)
                        + (v_vector1[k] * i_bar * j_factor)
                        + (v_vector2[k] * i_factor * j_factor);
                }
                let z = terrain.max_cell_height(p[0], p[1]);
                min_h = min_h.min(z);
                max_h = max_h.max(z);
                p[2] = z;
                if j == 0 {
                    edge[0] = p;
                }
                if j == v_count - 1 {
                    edge[1] = p;
                }
            }
            let _ = min_h;
            next.vtx = edge;
            next.vtx[0][2] = max_h;
            next.vtx[1][2] = max_h;
            if i < 2 {
                cur = next;
            } else {
                let mut ok = false;
                let span = next.u_index - prev.u_index;
                let mut z = prev.vtx[0][2] * (cur.u_index - prev.u_index)
                    + next.vtx[0][2] * (next.u_index - cur.u_index);
                z /= span;
                if z >= cur.vtx[0][2] && z < cur.vtx[0][2] + MAX_ERROR {
                    z = prev.vtx[1][2] * (cur.u_index - prev.u_index)
                        + next.vtx[1][2] * (next.u_index - cur.u_index);
                    z /= span;
                    if z >= cur.vtx[1][2] && z < cur.vtx[1][2] + MAX_ERROR {
                        ok = true;
                    }
                }
                if ok {
                    cur.deleted = true;
                }
            }
        }
        if !cur.deleted && i != 1 {
            for j in 0..2 {
                if vertices.len() >= MAX_SEG_INDEX {
                    break;
                }
                let d = [cur.vtx[j][0] - loc[0], cur.vtx[j][1] - loc[1]];
                let v = dot(road_normal, d);
                let u = dot(road_vector, d);
                cur.vertex_index[j] = vertices.len();
                vertices.push((
                    [cur.vtx[j][0], cur.vtx[j][1], cur.vtx[j][2] + FLOAT_AMOUNT],
                    [
                        u_offset + u / (u_scale * 4.0),
                        v_offset - v / (v_scale * 4.0),
                    ],
                ));
            }
            if vertices.len() >= MAX_SEG_INDEX {
                break;
            }
            if i > 1 {
                if indices.len() >= MAX_SEG_INDEX {
                    break;
                }
                let p = prev.vertex_index;
                let c = cur.vertex_index;
                indices.extend([p[1], p[0], c[0], p[1], c[0], c[1]].map(|x| x as u32));
                prev = cur;
            } else if i == 0 {
                prev = cur;
            }
            if indices.len() >= MAX_SEG_INDEX {
                break;
            }
        }
        cur = next;
    }
    // `SetVertexBuffer` and `SetIndexBuffer` refuse a piece over their sizes.
    if vertices.len() > MAX_SEG_VERTEX || vertices.is_empty() {
        vertices.clear();
        indices.clear();
    }
    if indices.len() > MAX_SEG_INDEX {
        indices.clear();
    }
    road.vertices = vertices;
    road.indices = indices;
}

/// `preloadRoadSegment`.
fn preload_segment(r: &mut Road, terrain: &dyn RoadTerrain) {
    let road_vector = sub(r.pt2.loc, r.pt1.loc);
    let normal = [-road_vector[1], road_vector[0]];
    let road_height = r.width_in_texture * r.scale / 2.0;
    let normal = mul(normalize(normal), road_height);
    let corners = [r.pt1.bottom, r.pt2.bottom, r.pt1.top, r.pt2.top];
    let loc = r.pt1.loc;
    let scale = r.scale;
    load_quad(
        r,
        terrain,
        loc,
        normal,
        road_vector,
        corners,
        0.0,
        85.0 / 512.0,
        scale,
        scale,
    );
}

/// `loadCurve`.
fn load_curve(r: &mut Road, terrain: &dyn RoadTerrain) {
    let tight = r.curve_radius == TIGHT_CORNER_RADIUS;
    let u_offset = 4.0 / 512.0;
    let v_offset = if tight { 425.0 / 512.0 } else { 255.0 / 512.0 };
    let (loc1, loc2, scale) = (r.pt1.loc, r.pt2.loc, r.scale);
    let road_vector = sub(loc2, loc1);
    let road_normal = [-road_vector[1], road_vector[0]];
    let curve_height = r.width_in_texture * scale / 2.0;
    let road_vector = mul(normalize(road_vector), scale);
    let road_normal = mul(normalize(road_normal), curve_height.abs());
    let mut c = [[0.0; 2]; 4];
    c[0] = sub(loc1, road_normal);
    if tight {
        c[1] = add(c[0], mul(road_vector, 0.5));
        c[3] = add(c[1], mul(road_normal, 2.0));
        c[2] = add(c[0], mul(road_normal, 2.0));
        c[1] = add(c[1], mul(road_vector, 0.1));
        c[1] = add(c[1], mul(road_normal, 0.2));
        c[0] = sub(c[0], mul(road_normal, 0.1));
        c[0] = sub(c[0], mul(road_vector, 0.02));
        c[2] = sub(c[2], mul(road_vector, 0.02));
        c[3] = sub(c[3], mul(road_vector, 0.4));
        c[3] = add(c[3], mul(road_normal, 0.2));
    } else {
        c[1] = add(c[0], road_vector);
        c[3] = add(c[1], mul(road_normal, 2.0));
        c[2] = add(c[0], mul(road_normal, 2.0));
        c[1] = add(c[1], mul(road_vector, 0.1));
        c[1] = add(c[1], mul(road_normal, 0.4));
        c[0] = sub(c[0], mul(road_normal, 0.2));
        c[0] = sub(c[0], mul(road_vector, 0.02));
        c[2] = sub(c[2], mul(road_vector, 0.02));
        c[3] = sub(c[3], mul(road_vector, 0.4));
        c[3] = add(c[3], mul(road_normal, 0.4));
    }
    load_quad(
        r,
        terrain,
        loc1,
        road_normal,
        road_vector,
        c,
        u_offset,
        v_offset,
        scale,
        scale,
    );
}

/// The roads of `objects` (a map's object list) as one layer per road type, ordered by type id:
/// `W3DRoadBuffer::loadRoads` without the tee, join and cross type pieces. `find` is
/// `TheTerrainRoads->findRoad`.
pub fn build_roads(
    objects: &[MapObjectEntry],
    find: &dyn Fn(&str) -> Option<RoadType>,
    terrain: &dyn RoadTerrain,
) -> Vec<RoadLayer> {
    let mut buffer = Buffer { roads: Vec::new() };
    let mut types = Vec::new();
    buffer.add_map_objects(objects, find, &mut types);
    buffer.update_counts_and_flags();
    buffer.insert_tee_intersections();
    buffer.insert_curve_segments();
    buffer.insert_cross_type_joins();
    let n = buffer.roads.len();
    for i in 0..n {
        if buffer.roads[i].kind == Kind::Segment {
            preload_segment(&mut buffer.roads[i], terrain);
        }
    }
    for i in 0..n {
        if buffer.roads[i].kind == Kind::Curve {
            load_curve(&mut buffer.roads[i], terrain);
        }
    }
    // The junction pieces (`preloadRoadsInVertexAndIndexBuffers`).
    for i in 0..buffer.roads.len() {
        let r = &mut buffer.roads[i];
        match r.kind {
            Kind::ThreeWayY => junction::load_y(r, terrain),
            Kind::ThreeWayH => junction::load_h(r, terrain, false),
            Kind::ThreeWayHFlip => junction::load_h(r, terrain, true),
            Kind::Tee => junction::load_tee(r, terrain, false),
            Kind::FourWay => junction::load_tee(r, terrain, true),
            Kind::AlphaJoin => junction::load_alpha_join(r, terrain),
            Kind::Segment | Kind::Curve => {}
        }
    }
    // `loadRoadsInVertexAndIndexBuffers`: per type, segments then curves.
    types.sort_by_key(|t| t.id);
    let border = terrain.border_size();
    let mut layers = Vec::new();
    for t in &types {
        let mut layer = RoadLayer {
            road_type: t.id,
            texture: t.texture.clone(),
            ..RoadLayer::default()
        };
        for kind in [
            Kind::Segment,
            Kind::Curve,
            Kind::Tee,
            Kind::FourWay,
            Kind::ThreeWayY,
            Kind::ThreeWayH,
            Kind::ThreeWayHFlip,
            Kind::AlphaJoin,
        ] {
            for r in buffer
                .roads
                .iter()
                .filter(|r| r.unique_id == t.id && r.kind == kind)
            {
                let base = layer.vertices.len() as u32;
                for &(p, uv) in &r.vertices {
                    // `RoadSegment::updateSegLighting`.
                    let x = (p[0] / MAP_XY_FACTOR + 0.5) as i32 + border;
                    let y = (p[1] / MAP_XY_FACTOR + 0.5) as i32 + border;
                    layer
                        .vertices
                        .push((p, uv, (255 << 24) | terrain.static_diffuse(x, y)));
                }
                layer.indices.extend(r.indices.iter().map(|i| i + base));
            }
        }
        if !layer.indices.is_empty() {
            layers.push(layer);
        }
    }
    layers
}

/// A layer as a drawable: alpha blended with the road texture, unlit (the terrain's lighting is in
/// the vertex colours), as `ST_ROAD_BASE` draws it.
pub fn road_draw(layer: &RoadLayer) -> ObjectDraw {
    let vertices = layer
        .vertices
        .iter()
        .map(|&(pos, uv, diffuse)| DrawVertex {
            pos,
            normal: [0.0, 0.0, 1.0],
            uv,
            color: [
                ((diffuse >> 16) & 255) as f32 / 255.0,
                ((diffuse >> 8) & 255) as f32 / 255.0,
                (diffuse & 255) as f32 / 255.0,
                1.0,
            ],
        })
        .collect();
    ObjectDraw {
        meshes: vec![MeshDraw {
            casts_shadow: false,
            vertices,
            groups: vec![DrawGroup {
                texture: Some(layer.texture.to_ascii_lowercase()),
                shader: crate::water::ALPHA_SHADER_BITS,
                indices: layer.indices.clone(),
            }],
        }],
        house_color: 0,
        shrouded: true,
        unlit: true,
        terrain_noise: true,
        ..ObjectDraw::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(f32);
    impl RoadTerrain for Flat {
        fn max_cell_height(&self, _: f32, _: f32) -> f32 {
            self.0
        }
        fn height_range(&self) -> (f32, f32) {
            (self.0, self.0)
        }
        fn static_diffuse(&self, _: i32, _: i32) -> u32 {
            0x80_8080
        }
        fn border_size(&self) -> i32 {
            0
        }
    }

    fn point(x: f32, y: f32, flag: i32) -> MapObjectEntry {
        MapObjectEntry {
            location: [x, y, 0.0],
            angle: 0.0,
            flags: flag,
            name: "TestRoad".into(),
            properties: Vec::new(),
        }
    }

    fn pair(a: V2, b: V2) -> Vec<MapObjectEntry> {
        vec![
            point(a[0], a[1], FLAG_ROAD_POINT1),
            point(b[0], b[1], FLAG_ROAD_POINT2),
        ]
    }

    fn find(name: &str) -> Option<RoadType> {
        (name == "TestRoad").then(|| RoadType {
            id: 3,
            texture: "TRTest.tga".into(),
            width: 8.0,
            width_in_texture: 1.0,
        })
    }

    #[test]
    fn a_straight_segment_on_flat_ground_is_one_quad_with_the_reference_uvs() {
        let layers = build_roads(&pair([0.0, 0.0], [100.0, 0.0]), &find, &Flat(5.0));
        assert_eq!(layers.len(), 1);
        let l = &layers[0];
        // Every column in between lies on the line of its neighbours and is dropped.
        assert_eq!(l.vertices.len(), 4);
        assert_eq!(l.indices.len(), 6);
        // The strip is 8 wide (RoadWidth) and floats MAP_HEIGHT_SCALE / 8 above the cell height.
        let ys: Vec<f32> = l.vertices.iter().map(|v| v.0[1]).collect();
        assert!(ys.iter().all(|&y| (y.abs() - 4.0).abs() < 1e-4), "{ys:?}");
        assert!((l.vertices[0].0[2] - (5.0 + MAP_HEIGHT_SCALE / 8.0)).abs() < 1e-5);
        // u runs from 0 at the first point over the length / (scale * 4); v is 85/512 either side
        // of the middle by half the width / (scale * 4).
        let us: Vec<f32> = l.vertices.iter().map(|v| v.1[0]).collect();
        assert!(
            us.iter().any(|u| u.abs() < 1e-5) && us.iter().any(|u| (u - 100.0 / 32.0).abs() < 1e-4)
        );
        let vs: Vec<f32> = l.vertices.iter().map(|v| v.1[1]).collect();
        let base = 85.0 / 512.0;
        assert!(vs.iter().any(|v| (v - (base + 0.125)).abs() < 1e-4));
        assert!(vs.iter().any(|v| (v - (base - 0.125)).abs() < 1e-4));
        // The vertex colour is the terrain's diffuse with full alpha.
        assert_eq!(l.vertices[0].2, 0xff80_8080);
    }

    #[test]
    fn a_hill_keeps_the_columns_it_needs() {
        struct Hill;
        impl RoadTerrain for Hill {
            fn max_cell_height(&self, x: f32, _: f32) -> f32 {
                if (40.0..60.0).contains(&x) {
                    20.0
                } else {
                    0.0
                }
            }
            fn height_range(&self) -> (f32, f32) {
                (0.0, 20.0)
            }
            fn static_diffuse(&self, _: i32, _: i32) -> u32 {
                0
            }
            fn border_size(&self) -> i32 {
                0
            }
        }
        let flat = build_roads(&pair([0.0, 0.0], [100.0, 0.0]), &find, &Flat(0.0));
        let hill = build_roads(&pair([0.0, 0.0], [100.0, 0.0]), &find, &Hill);
        assert!(hill[0].vertices.len() > flat[0].vertices.len());
    }

    #[test]
    fn identical_segments_are_dropped_and_chained_ones_are_ordered() {
        let mut objs = pair([0.0, 0.0], [100.0, 0.0]);
        objs.extend(pair([100.0, 0.0], [0.0, 0.0]));
        let one = build_roads(&pair([0.0, 0.0], [100.0, 0.0]), &find, &Flat(0.0));
        let dup = build_roads(&objs, &find, &Flat(0.0));
        assert_eq!(one[0].indices.len(), dup[0].indices.len());
    }

    #[test]
    fn a_right_angle_corner_is_rounded_by_curve_pieces() {
        let mut objs = pair([0.0, 0.0], [100.0, 0.0]);
        objs.extend(pair([100.0, 0.0], [100.0, 100.0]));
        let straight_only = build_roads(&objs[..2], &find, &Flat(0.0))[0].indices.len() * 2;
        let corner = build_roads(&objs, &find, &Flat(0.0));
        // Two shortened segments and three curve pieces (90 degrees is three 30 degree steps,
        // one for each end and one between).
        let mut buffer = Buffer { roads: Vec::new() };
        let mut types = Vec::new();
        buffer.add_map_objects(&objs, &find, &mut types);
        buffer.update_counts_and_flags();
        buffer.insert_curve_segments();
        let curves = buffer
            .roads
            .iter()
            .filter(|r| r.kind == Kind::Curve)
            .count();
        assert_eq!(curves, 3);
        assert!(corner[0].indices.len() > straight_only);
        // The segments were cut back from the corner point by the curve radius's reach.
        let s = buffer.roads.iter().filter(|r| r.kind == Kind::Segment);
        for r in s {
            let ends = [r.pt1.loc, r.pt2.loc];
            assert!(ends
                .iter()
                .any(|e| (e[0] - 100.0).abs() > 1.0 || e[1].abs() > 1.0));
        }
        // A slight bend is mitred, not curved.
        let mut slight = pair([0.0, 0.0], [100.0, 0.0]);
        slight.extend(pair([100.0, 0.0], [200.0, 5.0]));
        let mut b = Buffer { roads: Vec::new() };
        b.add_map_objects(&slight, &find, &mut Vec::new());
        b.update_counts_and_flags();
        b.insert_curve_segments();
        assert_eq!(b.roads.iter().filter(|r| r.kind == Kind::Curve).count(), 0);
    }

    #[test]
    fn road_draws_are_unlit_alpha_blended_strips() {
        let layers = build_roads(&pair([0.0, 0.0], [100.0, 0.0]), &find, &Flat(0.0));
        let d = road_draw(&layers[0]);
        assert!(d.unlit && d.shrouded);
        assert_eq!(d.meshes[0].groups[0].texture.as_deref(), Some("trtest.tga"));
        assert_eq!(
            d.meshes[0].groups[0].shader,
            crate::water::ALPHA_SHADER_BITS
        );
    }
}
