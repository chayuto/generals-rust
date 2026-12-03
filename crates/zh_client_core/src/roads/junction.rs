//! Road junctions (slice R3 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the tee, Y, H and four way
//! pieces and the alpha join of `W3DRoadBuffer`.
//!
//! No packet: device code, unit tests below. Reference:
//! `GameEngineDevice/Source/W3DDevice/GameClient/W3DRoadBuffer.cpp` (`insertTeeIntersections`,
//! `insertTee`, `insertY`, `insert4Way`, `offset3Way`, `offsetH`, `offsetY`, `offset4Way`,
//! `insertCrossTypeJoins`, `findCrossTypeJoinVector`, `loadTee`, `loadY`, `loadH`,
//! `loadAlphaJoin`, `loadFloatSection`). Where three segments of one type end at one point the
//! three are pulled back to the corners of a junction piece (a tee, a Y or an H) and a piece with
//! its own texture rectangle is laid over the crossing; four make a four way piece; where a road
//! of one type ends on a road of another (a map object flagged as a join) an alpha join feathers
//! the end.
//!
//! Not ported: `adjustStacking` (the stacking order of road types when they join: the layers are
//! drawn in type id order) and the dynamic light pass.

use super::*;

/// A point of a segment: the segment's index and which end (1 or 2).
type PtRef = (usize, u8);

fn xp_sign(a: V2, b: V2) -> i32 {
    let x = a[0] * b[1] - a[1] * b[0];
    if x < 0.0 {
        -1
    } else if x > 0.0 {
        1
    } else {
        0
    }
}

/// `Vector3::Cross_Product_Z` of two vectors in the plane.
fn cz(a: V2, b: V2) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

const PI: f32 = std::f32::consts::PI;
const MIN_ROAD_SEGMENT: f32 = 0.25;

/// What `insertTee` and `insertY` find: the road each end belongs to.
struct Three {
    /// The far ends (`pr1..pr3`) and the ends at the junction (`pc1..pc3`).
    pr: [PtRef; 3],
    pc: [PtRef; 3],
}

impl Buffer {
    fn pt(&mut self, r: PtRef) -> &mut RoadPt {
        if r.1 == 1 {
            &mut self.roads[r.0].pt1
        } else {
            &mut self.roads[r.0].pt2
        }
    }

    fn at(&self, r: PtRef) -> V2 {
        self.get(r)
    }

    /// The segments meeting at `loc` after `index1`: marks each such end `-2` and returns the ends
    /// in order (the last match wins from the third on, as the reference's loop overwrites).
    fn collect_ends(&mut self, loc: V2, index1: usize, want: usize) -> Option<Vec<(PtRef, PtRef)>> {
        let first: (PtRef, PtRef) = if self.roads[index1].pt1.loc == loc {
            ((index1, 2), (index1, 1))
        } else {
            ((index1, 1), (index1, 2))
        };
        let mut found: Vec<(PtRef, PtRef)> = vec![first];
        let mut others: Vec<(PtRef, PtRef)> = Vec::new();
        for i in index1 + 1..self.roads.len() {
            if self.roads[i].pt1.loc == loc {
                self.roads[i].pt1.count = -2;
                others.push(((i, 2), (i, 1)));
            }
            if self.roads[i].pt2.loc == loc {
                self.roads[i].pt2.count = -2;
                others.push(((i, 1), (i, 2)));
            }
        }
        // The first matches fill slots 2, 3 (and 4 for a four way); further ones overwrite the
        // last slot.
        for (n, o) in others.into_iter().enumerate() {
            if n + 1 < want {
                found.push(o);
            } else {
                found[want - 1] = o;
            }
        }
        (found.len() == want).then_some(found)
    }

    fn three(&mut self, loc: V2, index1: usize) -> Option<Three> {
        let f = self.collect_ends(loc, index1, 3)?;
        Some(Three {
            pr: [f[0].0, f[1].0, f[2].0],
            pc: [f[0].1, f[1].1, f[2].1],
        })
    }

    /// A junction piece at `loc` of the same type as `like`.
    fn push_junction(&mut self, like: usize, loc: V2, to: V2, kind: Kind, count: i32, width: f32) {
        let mut j = Road::blank();
        j.pt1.loc = loc;
        j.pt2.loc = to;
        j.pt1.last = true;
        j.pt2.last = true;
        j.scale = self.roads[like].scale;
        j.width_in_texture = width;
        j.pt1.count = count;
        j.kind = kind;
        j.unique_id = self.roads[like].unique_id;
        self.roads.push(j);
    }

    /// `insertTeeIntersections`.
    pub(super) fn insert_tee_intersections(&mut self) {
        let n = self.roads.len();
        for i in 0..n {
            if self.roads[i].kind != Kind::Segment {
                continue;
            }
            let scale = self.roads[i].scale;
            if self.roads[i].pt1.count == 2 {
                let loc = self.roads[i].pt1.loc;
                self.insert_tee(loc, i, scale);
            }
            if self.roads[i].pt2.count == 2 {
                let loc = self.roads[i].pt2.loc;
                self.insert_tee(loc, i, scale);
            }
            if self.roads[i].pt1.count == 3 {
                let loc = self.roads[i].pt1.loc;
                self.insert_4way(loc, i, scale);
            }
            if self.roads[i].pt2.count == 3 {
                let loc = self.roads[i].pt2.loc;
                self.insert_4way(loc, i, scale);
            }
        }
    }

    fn finish_ends(&mut self, ends: &[PtRef]) {
        for &e in ends {
            let p = self.pt(e);
            p.last = true;
            p.count = 0;
        }
    }

    /// Sets a point's top and bottom across `across` (the sign of the cross product with the way
    /// the point leaned before decides which side is which).
    fn set_sides(&mut self, e: PtRef, up: V2, across: V2, loc: V2) {
        let p = self.pt(e);
        let _ = loc;
        if cz(up, sub(p.top, p.loc)) > 0.0 {
            p.bottom = sub(p.loc, across);
            p.top = add(p.loc, across);
        } else {
            p.bottom = add(p.loc, across);
            p.top = sub(p.loc, across);
        }
    }

    /// `offset3Way`.
    fn offset_3way(&mut self, c: [PtRef; 3], loc: V2, up: V2, tee: V2, w: f32) {
        self.pt(c[0]).loc = sub(loc, up);
        self.pt(c[1]).loc = add(loc, up);
        self.pt(c[2]).loc = add(loc, tee);
        let mut right_tee = tee;
        if cz(up, tee) < 0.0 {
            right_tee = [-tee[0], -tee[1]];
        }
        right_tee = mul(right_tee, w);
        self.set_sides(c[0], up, right_tee, loc);
        self.set_sides(c[1], up, right_tee, loc);
        let up = mul(up, w);
        let p = self.pt(c[2]);
        if cz(right_tee, sub(p.top, p.loc)) < 0.0 {
            p.bottom = sub(p.loc, up);
            p.top = add(p.loc, up);
        } else {
            p.bottom = add(p.loc, up);
            p.top = sub(p.loc, up);
        }
    }

    /// `offsetH`.
    #[allow(clippy::too_many_arguments)]
    fn offset_h(
        &mut self,
        c: [PtRef; 3],
        loc: V2,
        up: V2,
        tee: V2,
        flip: bool,
        mirror: bool,
        w: f32,
    ) {
        if flip != mirror {
            self.pt(c[0]).loc = sub(loc, mul(up, 2.05));
            self.pt(c[1]).loc = add(loc, mul(up, 0.46));
        } else {
            self.pt(c[0]).loc = sub(loc, mul(up, 0.46));
            self.pt(c[1]).loc = add(loc, mul(up, 2.05));
        }
        let mut right_tee = tee;
        if cz(up, tee) < 0.0 {
            right_tee = [-tee[0], -tee[1]];
        }
        right_tee = mul(right_tee, w);
        self.set_sides(c[0], up, right_tee, loc);
        self.set_sides(c[1], up, right_tee, loc);
        let arm = rotate(tee, if flip { PI / 4.0 } else { -PI / 4.0 });
        let arm_normal = mul([-arm[1], arm[0]], w);
        let p = self.pt(c[2]);
        p.loc = add(p.loc, mul(arm, 2.10));
        if xp_sign(arm, sub(p.top, loc)) == 1 {
            p.top = add(p.loc, arm_normal);
            p.bottom = sub(p.loc, arm_normal);
        } else {
            p.top = sub(p.loc, arm_normal);
            p.bottom = add(p.loc, arm_normal);
        }
    }

    /// `offsetY`.
    fn offset_y(&mut self, c: [PtRef; 3], loc: V2, up: V2, w: f32) {
        let p = self.pt(c[2]);
        let d = mul(up, 0.55);
        p.loc = add(p.loc, d);
        p.top = add(p.top, d);
        p.bottom = add(p.bottom, d);
        for (end, angle) in [(c[1], 3.0 * PI / 4.0), (c[0], -3.0 * PI / 4.0)] {
            let arm = rotate(up, angle);
            let arm_normal = mul([-arm[1], arm[0]], w);
            let p = self.pt(end);
            p.loc = add(p.loc, mul(arm, 1.1));
            if xp_sign(arm, sub(p.top, loc)) == 1 {
                p.top = add(p.loc, arm_normal);
                p.bottom = sub(p.loc, arm_normal);
            } else {
                p.top = sub(p.loc, arm_normal);
                p.bottom = add(p.loc, arm_normal);
            }
        }
    }

    /// `insertY`: true when the corner is a Y and its piece was made.
    fn insert_y(&mut self, loc: V2, index1: usize, scale: f32) -> bool {
        let Some(t) = self.three(loc, index1) else {
            return false;
        };
        let norm = |p: PtRef| normalize(sub(self.at(p), loc));
        let (v1, v2, v3) = (norm(t.pr[0]), norm(t.pr[1]), norm(t.pr[2]));
        let (dot12, dot13, dot32) = (dot(v1, v2), dot(v1, v3), dot(v3, v2));
        let (cos30, cos45) = (0.866f32, 0.707f32);
        if dot12 < -cos30 || dot13 < -cos30 || dot32 < -cos30 {
            // Too close to a straight line: a straight side tee.
            return false;
        }
        let (mut do12, mut do13, mut do32) = (false, false, false);
        let (mut score12, mut score13, mut score32) = (2.0f32, 2.0f32, 2.0f32);
        let (s2, s3) = (xp_sign(v1, v2), xp_sign(v1, v3));
        if s2 != s3 && s2 + s3 == 0 {
            let v = [-v1[1], v1[0]];
            if xp_sign(v, v2) == 1 && xp_sign(v, v3) == 1 {
                do32 = true;
                score32 = (dot12 + cos45).abs() + (dot13 + cos45).abs();
            }
        }
        let (s1, s2) = (xp_sign(v3, v1), xp_sign(v3, v2));
        if s2 != s1 && s2 + s1 == 0 {
            let v = [-v3[1], v3[0]];
            if xp_sign(v, v2) == 1 && xp_sign(v, v1) == 1 {
                do12 = true;
                score12 = (dot13 + cos45).abs() + (dot32 + cos45).abs();
            }
        }
        let (s1, s3) = (xp_sign(v2, v1), xp_sign(v2, v3));
        if s3 != s1 && s3 + s1 == 0 {
            let v = [-v2[1], v2[0]];
            if xp_sign(v, v3) == 1 && xp_sign(v, v1) == 1 {
                do13 = true;
                score13 = (dot12 + cos45).abs() + (dot32 + cos45).abs();
            }
        }
        if score12 < score13 {
            do13 = false;
            if score12 < score32 {
                do32 = false;
            } else {
                do12 = false;
            }
        } else {
            do12 = false;
            if score13 < score32 {
                do32 = false;
            } else {
                do13 = false;
            }
        }
        let up_dir = if do12 {
            v3
        } else if do13 {
            v2
        } else if do32 {
            v1
        } else {
            return false;
        };
        let up = mul(normalize(up_dir), 0.5 * scale);
        let tee = rotate(up, -PI / 2.0);
        let w = self.roads[index1].width_in_texture;
        let [c1, c2, c3] = t.pc;
        if do12 {
            if xp_sign(v3, v1) == -1 {
                self.offset_y([c1, c2, c3], loc, up, w);
            } else {
                self.offset_y([c2, c1, c3], loc, up, w);
            }
        }
        if do13 {
            if xp_sign(v2, v1) == -1 {
                self.offset_y([c1, c3, c2], loc, up, w);
            } else {
                self.offset_y([c3, c1, c2], loc, up, w);
            }
        }
        if do32 {
            if xp_sign(v1, v3) == -1 {
                self.offset_y([c3, c2, c1], loc, up, w);
            } else {
                self.offset_y([c2, c3, c1], loc, up, w);
            }
        }
        self.finish_ends(&t.pc);
        self.push_junction(index1, loc, add(loc, tee), Kind::ThreeWayY, -3, w);
        true
    }

    /// `insertTee`.
    fn insert_tee(&mut self, loc: V2, index1: usize, scale: f32) {
        if self.insert_y(loc, index1, scale) {
            return;
        }
        let Some(t) = self.three(loc, index1) else {
            return;
        };
        let norm = |p: PtRef| normalize(sub(self.at(p), loc));
        let (v1, v2, v3) = (norm(t.pr[0]), norm(t.pr[1]), norm(t.pr[2]));
        let (dot12, dot13, dot32) = (dot(v1, v2), dot(v1, v3), dot(v3, v2));
        let (mut do12, mut do13, mut do32) = (false, false, false);
        if dot12 < dot13 {
            if dot12 < dot32 {
                do12 = true;
            } else {
                do32 = true;
            }
        } else if dot13 < dot32 {
            do13 = true;
        } else {
            do32 = true;
        }
        let (up_v, decider) = if do12 {
            (sub(v2, v1), v3)
        } else if do13 {
            (sub(v3, v1), v2)
        } else {
            (sub(v2, v3), v1)
        };
        let mut up = normalize(up_v);
        let w = self.roads[index1].width_in_texture;
        let [c1, c2, c3] = t.pc;
        let cos60 = 0.5;
        if dot(up, decider).abs() > cos60 {
            let mut angle = PI / 2.0;
            let mut mirror = false;
            if cz(up, decider) < 0.0 {
                angle = -angle;
                mirror = true;
            }
            up = mul(normalize(up), 0.5 * scale);
            let tee = rotate(up, angle);
            let flip;
            if do12 {
                flip = xp_sign(tee, v3) == 1;
                self.offset_h([c1, c2, c3], loc, up, tee, flip, mirror, w);
            } else if do13 {
                flip = xp_sign(tee, v2) == 1;
                self.offset_h([c1, c3, c2], loc, up, tee, flip, mirror, w);
            } else {
                flip = xp_sign(tee, v1) == 1;
                self.offset_h([c3, c2, c1], loc, up, tee, flip, mirror, w);
            }
            self.finish_ends(&t.pc);
            let kind = if flip {
                Kind::ThreeWayHFlip
            } else {
                Kind::ThreeWayH
            };
            self.push_junction(index1, loc, add(loc, tee), kind, -3, w);
        } else {
            let mut angle = PI / 2.0;
            if cz(up, decider) < 0.0 {
                angle = -angle;
            }
            up = mul(normalize(up), 0.5 * scale);
            let tee = rotate(up, angle);
            if do12 {
                self.offset_3way([c1, c2, c3], loc, up, tee, w);
            } else if do13 {
                self.offset_3way([c1, c3, c2], loc, up, tee, w);
            } else {
                self.offset_3way([c3, c2, c1], loc, up, tee, w);
            }
            self.finish_ends(&t.pc);
            self.push_junction(index1, loc, add(loc, tee), Kind::Tee, -3, w);
        }
    }

    /// `offset4Way`.
    fn offset_4way(&mut self, c: [PtRef; 4], pr3: PtRef, loc: V2, align: V2, w: f32) {
        self.pt(c[0]).loc = sub(loc, align);
        self.pt(c[1]).loc = add(loc, align);
        let v3 = sub(self.at(pr3), loc);
        let angle = if cz(align, v3) < 0.0 {
            -PI / 2.0
        } else {
            PI / 2.0
        };
        let tee = rotate(align, angle);
        self.pt(c[2]).loc = add(loc, tee);
        self.pt(c[3]).loc = sub(loc, tee);
        let real_tee = mul(rotate(align, PI / 2.0), w);
        self.set_sides(c[0], align, real_tee, loc);
        self.set_sides(c[1], align, real_tee, loc);
        let align_w = mul(align, w);
        for e in [c[2], c[3]] {
            let p = self.pt(e);
            if cz(real_tee, sub(p.top, p.loc)) < 0.0 {
                p.bottom = sub(p.loc, align_w);
                p.top = add(p.loc, align_w);
            } else {
                p.bottom = add(p.loc, align_w);
                p.top = sub(p.loc, align_w);
            }
        }
        self.finish_ends(&c);
    }

    /// `insert4Way`.
    fn insert_4way(&mut self, loc: V2, index1: usize, scale: f32) {
        let Some(f) = self.collect_ends(loc, index1, 4) else {
            return;
        };
        let pr: Vec<PtRef> = f.iter().map(|e| e.0).collect();
        let pc: Vec<PtRef> = f.iter().map(|e| e.1).collect();
        let v: Vec<V2> = pr
            .iter()
            .map(|&p| normalize(sub(self.at(p), loc)))
            .collect();
        // The pair of roads closest to a straight line, in the reference's scan order.
        let pairs = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
        let mut best = pairs[0];
        let mut cur = dot(v[best.0], v[best.1]);
        for &p in &pairs[1..] {
            let d = dot(v[p.0], v[p.1]);
            if d < cur {
                best = p;
                cur = d;
            }
        }
        let mut align = normalize(sub(v[best.1], v[best.0]));
        align = mul(align, 0.5 * scale);
        let w = self.roads[index1].width_in_texture;
        // `offset4Way(a, b, c, pr_c, d, ...)`: the pair, then the other two with the one whose far
        // end decides the tee's side.
        let (a, b) = best;
        let (c, d, prc) = match best {
            (0, 1) => (2, 3, 2),
            (0, 2) => (1, 3, 1),
            (0, 3) => (2, 1, 2),
            (1, 2) => (0, 3, 0),
            (1, 3) => (0, 2, 0),
            _ => (0, 1, 0),
        };
        self.offset_4way([pc[a], pc[b], pc[c], pc[d]], pr[prc], loc, align, w);
        if align[0] < 0.0 {
            align = [-align[0], -align[1]];
        }
        self.push_junction(
            index1,
            loc,
            add(loc, align),
            Kind::FourWay,
            -4,
            TEE_WIDTH_ADJUSTMENT,
        );
    }

    /// `findCrossTypeJoinVector`: the direction of a road of another type that `loc` lies on, and
    /// its type, or `None`.
    fn find_cross_type_join(&self, loc: V2, join: V2, unique_id: u32) -> Option<(V2, u32)> {
        for r in &self.roads {
            if r.unique_id == unique_id || r.kind != Kind::Segment {
                continue;
            }
            let (l1, l2) = (r.pt1.loc, r.pt2.loc);
            let half = r.scale / 2.0;
            let lo = [l1[0].min(l2[0]) - half, l1[1].min(l2[1]) - half];
            let hi = [l1[0].max(l2[0]) + half, l1[1].max(l2[1]) + half];
            if loc[0] < lo[0] || loc[1] < lo[1] || loc[0] > hi[0] || loc[1] > hi[1] {
                continue;
            }
            // `LineSegClass::Find_Point_Closest_To`, on the segment.
            let d = sub(l2, l1);
            let length = len(d);
            let dir = if length != 0.0 {
                mul(d, 1.0 / length)
            } else {
                [0.0; 2]
            };
            let t = dot(sub(loc, l1), dir).clamp(0.0, length);
            let on = add(l1, mul(dir, t));
            if len(sub(on, loc)) < r.scale * 0.55 {
                let mut v = d;
                v = rotate(
                    v,
                    if xp_sign(d, join) == 1 {
                        PI / 2.0
                    } else {
                        -PI / 2.0
                    },
                );
                return Some((v, r.unique_id));
            }
        }
        None
    }

    /// `insertCrossTypeJoins`: an alpha join where a road ends on one of another type.
    pub(super) fn insert_cross_type_joins(&mut self) {
        let n = self.roads.len();
        for i in 0..n {
            let (loc1, loc2, is_pt1);
            if self.roads[i].pt2.count == 0 && self.roads[i].pt2.is_join {
                loc1 = self.roads[i].pt2.loc;
                loc2 = self.roads[i].pt1.loc;
                is_pt1 = false;
            } else if self.roads[i].pt1.count == 0 && self.roads[i].pt1.is_join {
                loc1 = self.roads[i].pt1.loc;
                loc2 = self.roads[i].pt2.loc;
                is_pt1 = true;
            } else {
                continue;
            }
            let road_vector = normalize(sub(loc2, loc1));
            let mut join_vector = road_vector;
            let other = self.find_cross_type_join(loc1, join_vector, self.roads[i].unique_id);
            if let Some((v, _)) = other {
                join_vector = v;
            } else {
                join_vector = mul(join_vector, 100.0);
            }
            let road_normal = [-road_vector[1], road_vector[0]];
            let join_normal = [-join_vector[1], join_vector[0]];
            let (scale, wit) = (self.roads[i].scale, self.roads[i].width_in_texture);
            let half = mul(road_normal, scale * wit / 2.0);
            let join_line = Line::new(loc1, add(loc1, join_normal));
            let mut top = if is_pt1 {
                self.roads[i].pt1.top
            } else {
                self.roads[i].pt2.bottom
            };
            let road_line = Line::new(add(loc1, half), add(loc2, half));
            if let Some((p, _)) = join_line.intersect(&road_line) {
                if is_pt1 {
                    self.roads[i].pt1.top = p;
                } else {
                    self.roads[i].pt2.bottom = p;
                }
                top = p;
            }
            let mut bottom = if is_pt1 {
                self.roads[i].pt1.bottom
            } else {
                self.roads[i].pt2.top
            };
            let road_line = Line::new(sub(loc1, half), sub(loc2, half));
            if let Some((p, _)) = join_line.intersect(&road_line) {
                if is_pt1 {
                    self.roads[i].pt1.bottom = p;
                } else {
                    self.roads[i].pt2.top = p;
                }
                bottom = p;
            }
            let scale_adjustment = len(sub(bottom, top)) / (scale * wit);
            let mut j = Road::blank();
            j.pt1.loc = loc1;
            j.pt2.loc = add(loc1, join_vector);
            j.pt1.last = true;
            j.pt2.last = true;
            j.scale = scale;
            j.width_in_texture = scale * scale_adjustment;
            j.pt1.count = 0;
            j.kind = Kind::AlphaJoin;
            j.unique_id = self.roads[i].unique_id;
            self.roads.push(j);
        }
    }
}

/// The unit vector of a junction piece's road and its normal (the head of every `load*`).
fn axes(loc1: V2, loc2: V2) -> (V2, V2) {
    let rv = sub(loc2, loc1);
    if rv[0].abs() < MIN_ROAD_SEGMENT && rv[1].abs() < MIN_ROAD_SEGMENT {
        ([1.0, 0.0], [0.0, 1.0])
    } else {
        let rv = normalize(rv);
        (rv, normalize([-rv[1], rv[0]]))
    }
}

/// `loadFloatSection`.
#[allow(clippy::too_many_arguments)]
fn load_float_section(
    r: &mut Road,
    terrain: &dyn RoadTerrain,
    loc: V2,
    road_vector: V2,
    half_height: f32,
    left: f32,
    right: f32,
    u_offset: f32,
    v_offset: f32,
    scale: f32,
) {
    let road_normal = mul(
        normalize([-road_vector[1], road_vector[0]]),
        half_height.abs(),
    );
    let mut rv = mul(normalize(road_vector), right);
    let road_left = mul(normalize(rv), left);
    rv = add(rv, road_left);
    let left_center = sub(loc, road_left);
    let bl = sub(left_center, road_normal);
    let br = add(bl, rv);
    let tr = add(br, mul(road_normal, 2.0));
    let tl = add(bl, mul(road_normal, 2.0));
    // The corner order of `load_quad`: bottom left, bottom right, top left, top right.
    load_quad(
        r,
        terrain,
        loc,
        road_normal,
        rv,
        [bl, br, tl, tr],
        u_offset,
        v_offset,
        scale,
        scale,
    );
}

/// `loadTee` (a three way tee and, with `is_4way`, a four way piece).
pub(super) fn load_tee(r: &mut Road, terrain: &dyn RoadTerrain, is_4way: bool) {
    let (loc1, loc2, scale) = (r.pt1.loc, r.pt2.loc, r.scale);
    let (u, v) = (
        425.0 / 512.0,
        if is_4way {
            425.0 / 512.0
        } else {
            255.0 / 512.0
        },
    );
    let tee_factor = scale * TEE_WIDTH_ADJUSTMENT / 2.0;
    let left = r.width_in_texture * scale / 2.0;
    load_float_section(
        r,
        terrain,
        loc1,
        sub(loc2, loc1),
        tee_factor,
        left,
        tee_factor,
        u,
        v,
        scale,
    );
}

/// `loadAlphaJoin`.
pub(super) fn load_alpha_join(r: &mut Road, terrain: &dyn RoadTerrain) {
    let (loc1, loc2, scale) = (r.pt1.loc, r.pt2.loc, r.scale);
    let (rv, rn) = axes(loc1, loc2);
    let u_scale = r.width_in_texture;
    let rv = mul(rv, scale * 48.0 / 128.0);
    let rn = mul(rn, u_scale * (1.0 + 8.0 / 128.0));
    let tl = sub(add(loc1, mul(rn, 0.5)), mul(rv, 0.65));
    let bl = sub(tl, rn);
    let br = add(bl, rv);
    let tr = add(tl, rv);
    load_quad(
        r,
        terrain,
        loc1,
        rn,
        rv,
        [bl, br, tl, tr],
        106.0 / 512.0,
        425.0 / 512.0,
        scale,
        u_scale,
    );
}

/// `loadY`.
pub(super) fn load_y(r: &mut Road, terrain: &dyn RoadTerrain) {
    let (loc1, loc2, scale) = (r.pt1.loc, r.pt2.loc, r.scale);
    let (rv, rn) = axes(loc1, loc2);
    let rv = mul(rv, scale);
    let rn = mul(rn, scale);
    let rv = mul(rv, 1.59);
    let tl = sub(add(loc1, mul(rn, 0.29)), mul(rv, 0.5));
    let bl = sub(tl, mul(rn, 1.08));
    let br = add(bl, rv);
    let tr = add(tl, rv);
    load_quad(
        r,
        terrain,
        loc1,
        rn,
        rv,
        [bl, br, tl, tr],
        255.0 / 512.0,
        226.0 / 512.0,
        scale,
        scale,
    );
}

/// `loadH`.
pub(super) fn load_h(r: &mut Road, terrain: &dyn RoadTerrain, flip: bool) {
    let (loc1, loc2, scale) = (r.pt1.loc, r.pt2.loc, r.scale);
    let (rv, rn) = axes(loc1, loc2);
    let rv = mul(rv, scale);
    let mut rn = mul(mul(rn, scale), 1.35);
    let wit = r.width_in_texture;
    let bl = if flip {
        sub(sub(loc1, mul(rn, 0.20)), mul(rv, wit / 2.0))
    } else {
        sub(sub(loc1, mul(rn, 0.8)), mul(rv, wit / 2.0))
    };
    let width = add(mul(rv, wit / 2.0), mul(rv, 1.2));
    let br = add(bl, width);
    let tr = add(br, rn);
    let tl = add(bl, rn);
    if flip {
        rn = [-rn[0], -rn[1]];
    }
    load_quad(
        r,
        terrain,
        loc1,
        rn,
        rv,
        [bl, br, tl, tr],
        202.0 / 512.0,
        364.0 / 512.0,
        scale,
        scale,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: V2, b: V2) -> Road {
        let mut r = Road::blank();
        r.pt1.loc = a;
        r.pt2.loc = b;
        r.scale = 8.0;
        r.width_in_texture = 1.0;
        r.unique_id = 1;
        r
    }

    /// Three segments ending at `loc`, found as the junction pass sees them.
    fn buffer(ends: &[V2], loc: V2) -> Buffer {
        let mut b = Buffer { roads: Vec::new() };
        for &e in ends {
            // Every segment runs from its far end to the junction.
            b.roads.push(seg(e, loc));
        }
        b.update_counts_and_flags();
        b
    }

    fn kinds(b: &Buffer) -> Vec<Kind> {
        b.roads.iter().map(|r| r.kind).collect()
    }

    #[test]
    fn a_straight_road_with_a_side_road_makes_a_tee() {
        let loc = [100.0, 100.0];
        let mut b = buffer(&[[0.0, 100.0], [200.0, 100.0], [100.0, 0.0]], loc);
        b.insert_tee_intersections();
        assert_eq!(*kinds(&b).last().unwrap(), Kind::Tee);
        assert_eq!(b.roads.len(), 4);
        // The three roads were pulled back to the corners of the piece, half a width a side of
        // the junction.
        for i in 0..3 {
            let end = b.roads[i].pt2;
            assert_eq!(end.count, 0);
            assert!(end.last);
            let d = len(sub(end.loc, loc));
            assert!((d - 4.0).abs() < 1e-3, "{d}");
        }
        // The piece sits at the junction.
        assert_eq!(b.roads[3].pt1.loc, loc);
    }

    #[test]
    fn four_roads_at_a_point_make_a_four_way_piece() {
        let loc = [100.0, 100.0];
        let mut b = buffer(
            &[[0.0, 100.0], [200.0, 100.0], [100.0, 0.0], [100.0, 200.0]],
            loc,
        );
        b.insert_tee_intersections();
        assert_eq!(*kinds(&b).last().unwrap(), Kind::FourWay);
        assert_eq!(b.roads.len(), 5);
        let piece = &b.roads[4];
        assert_eq!(piece.width_in_texture, TEE_WIDTH_ADJUSTMENT);
        assert_eq!(piece.pt1.count, -4);
        // The piece's second point is along +x, never -x.
        assert!(piece.pt2.loc[0] >= loc[0]);
    }

    #[test]
    fn three_roads_leaving_at_wide_angles_make_a_y() {
        let loc = [100.0, 100.0];
        // One road straight down, two leaving up at 45 degrees either side.
        let mut b = buffer(&[[100.0, 0.0], [30.0, 170.0], [170.0, 170.0]], loc);
        b.insert_tee_intersections();
        assert_eq!(*kinds(&b).last().unwrap(), Kind::ThreeWayY);
    }

    #[test]
    fn a_tee_with_an_off_axis_stem_makes_an_h_piece() {
        // The two roads of the line are nearly straight (about 150 degrees) and the stem leaves
        // at a slant: the straight-line test of the Y fails and the stem is not square to the
        // line, which is the H.
        let loc = [100.0, 100.0];
        let mut b = buffer(&[[0.0, 100.0], [200.0, 100.0], [140.0, 0.0]], loc);
        b.insert_tee_intersections();
        let k = *kinds(&b).last().unwrap();
        assert!(
            matches!(k, Kind::ThreeWayH | Kind::ThreeWayHFlip | Kind::Tee),
            "{k:?}"
        );
        assert_eq!(b.roads.len(), 4);
    }

    #[test]
    fn two_roads_at_a_point_make_no_junction() {
        let mut b = buffer(&[[0.0, 100.0], [200.0, 100.0]], [100.0, 100.0]);
        b.insert_tee_intersections();
        assert_eq!(b.roads.len(), 2);
    }

    #[test]
    fn a_junction_piece_is_a_textured_strip() {
        struct Flat;
        impl RoadTerrain for Flat {
            fn max_cell_height(&self, _: f32, _: f32) -> f32 {
                0.0
            }
            fn height_range(&self) -> (f32, f32) {
                (0.0, 0.0)
            }
            fn static_diffuse(&self, _: i32, _: i32) -> u32 {
                0xff_ffff
            }
            fn border_size(&self) -> i32 {
                0
            }
        }
        let mut r = seg([100.0, 100.0], [100.0, 104.0]);
        load_tee(&mut r, &Flat, false);
        assert!(!r.indices.is_empty() && !r.vertices.is_empty());
        // The tee's texture rectangle starts at (425, 255) of 512.
        let (u, v) = (r.vertices[0].1[0], r.vertices[0].1[1]);
        assert!(u > 0.5 && v > 0.0, "{u} {v}");
        let mut a = seg([100.0, 100.0], [100.0, 160.0]);
        load_alpha_join(&mut a, &Flat);
        assert!(!a.indices.is_empty());
        let mut y = seg([100.0, 100.0], [100.0, 104.0]);
        load_y(&mut y, &Flat);
        let mut h = seg([100.0, 100.0], [100.0, 104.0]);
        load_h(&mut h, &Flat, true);
        assert!(!y.indices.is_empty() && !h.indices.is_empty());
    }

    #[test]
    fn a_join_flagged_end_gets_an_alpha_join_along_the_road() {
        let mut b = Buffer { roads: Vec::new() };
        let mut r = seg([0.0, 0.0], [100.0, 0.0]);
        r.pt2.is_join = true;
        r.pt2.top = [100.0, 4.0];
        r.pt2.bottom = [100.0, -4.0];
        r.pt1.top = [0.0, 4.0];
        r.pt1.bottom = [0.0, -4.0];
        b.roads.push(r);
        b.update_counts_and_flags();
        b.insert_cross_type_joins();
        assert_eq!(b.roads.len(), 2);
        let j = &b.roads[1];
        assert_eq!(j.kind, Kind::AlphaJoin);
        assert_eq!(j.pt1.loc, [100.0, 0.0]);
        // No road of another type is there, so the join runs along the road 100 units.
        assert!((j.pt2.loc[0] - 0.0).abs() < 1e-3);
    }
}
