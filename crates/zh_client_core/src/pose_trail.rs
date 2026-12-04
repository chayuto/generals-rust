//! Object interpolation (slice U6 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the poses of the last two
//! logic frames, so a frame drawn between two logic steps shows the objects part of the way
//! between them.
//!
//! No packet: presentation only (never part of the lockstep), unit tests below. The reference runs
//! the logic at 30 Hz and draws as often as the display allows, moving drawables only when the logic
//! does (`Drawable::reactToTransformChange` from `Object::setTransformMatrix`); this is the plan's
//! "fixed logic step plus visual interpolation" (the plan's runtime-architecture section): the
//! frame shows `previous + (current - previous) * phase` where `phase` is
//! `App::logic_frame_phase()`, the fraction of the logic step that has elapsed. The picture is one
//! logic step behind the simulation, as every fixed-step interpolation is.
//!
//! An object that appeared this frame, one that jumped (further than [`MAX_STEP`] in a step, or
//! turned further than a quarter circle), and any frame without a phase are drawn at the current
//! pose. Only the position and the heading are interpolated: animation frames, turret angles and
//! the like advance with the logic.

use std::collections::BTreeMap;

use zh_common::math::gamemath::{gm_cosf, gm_sinf};
use zh_common::types::{ObjectId, UnsignedInt};
use zh_logic::sim::SimContext;

use crate::model_scene::ObjectDraw;

/// A step of more than this many world units between two logic frames is a jump (a teleport or
/// a spawn), not movement to smooth.
pub const MAX_STEP: f32 = 60.0;

/// A position and a heading about z.
pub type Pose = ([f32; 3], f32);

#[derive(Clone, Copy, Debug)]
struct Pair {
    prev: Pose,
    cur: Pose,
}

/// The poses of the last two logic frames of every object.
#[derive(Clone, Debug, Default)]
pub struct PoseTrail {
    frame: Option<UnsignedInt>,
    poses: BTreeMap<ObjectId, Pair>,
}

impl PoseTrail {
    /// Reads the poses after logic frame `frame`. Reading the same frame again changes nothing,
    /// and an earlier one (a load) starts the trail over.
    pub fn observe(&mut self, sim: &SimContext, frame: UnsignedInt) {
        match self.frame {
            Some(f) if f == frame => return,
            Some(f) if f > frame => self.poses.clear(),
            _ => {}
        }
        self.frame = Some(frame);
        let world = &sim.world;
        let mut seen = BTreeMap::new();
        for raw in 1..world.next_object_id {
            let id = ObjectId(raw);
            let Some(rec) = world
                .objects
                .slot_by_id(id)
                .and_then(|s| world.objects.get(s))
            else {
                continue;
            };
            let p = rec.thing.get_position();
            let cur = ([p.x, p.y, p.z], rec.thing.get_orientation());
            let prev = self.poses.get(&id).map_or(cur, |old| old.cur);
            seen.insert(id, Pair { prev, cur });
        }
        self.poses = seen;
    }

    /// The pose of `id` at `phase` (`0` the previous frame's, `1` the current one's), or `None`
    /// when it has no history.
    pub fn at(&self, id: ObjectId, phase: f32) -> Option<Pose> {
        let pair = self.poses.get(&id)?;
        Some(blend(pair.prev, pair.cur, phase))
    }
}

/// `prev + (cur - prev) * phase`, keeping `cur` for a jump (see the module comment).
pub fn blend(prev: Pose, cur: Pose, phase: f32) -> Pose {
    let t = phase.clamp(0.0, 1.0);
    let d = [
        cur.0[0] - prev.0[0],
        cur.0[1] - prev.0[1],
        cur.0[2] - prev.0[2],
    ];
    if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > MAX_STEP * MAX_STEP {
        return cur;
    }
    // The shorter way round.
    let two_pi = std::f32::consts::TAU;
    let mut dyaw = cur.1 - prev.1;
    for _ in 0..4 {
        if dyaw > std::f32::consts::PI {
            dyaw -= two_pi;
        } else if dyaw < -std::f32::consts::PI {
            dyaw += two_pi;
        }
    }
    if dyaw.abs() > std::f32::consts::FRAC_PI_2 {
        return cur;
    }
    (
        [
            prev.0[0] + d[0] * t,
            prev.0[1] + d[1] * t,
            prev.0[2] + d[2] * t,
        ],
        prev.1 + dyaw * t,
    )
}

/// Moves a drawable that was posed at `from` to `to`: turned about the vertical axis through
/// `from`'s position by the change of heading, then shifted by the change of position.
pub fn move_draw(draw: &mut ObjectDraw, from: Pose, to: Pose) {
    if from == to {
        return;
    }
    let angle = to.1 - from.1;
    let (sin, cos) = (gm_sinf(angle), gm_cosf(angle));
    for v in draw.meshes.iter_mut().flat_map(|m| m.vertices.iter_mut()) {
        let (x, y) = (v.pos[0] - from.0[0], v.pos[1] - from.0[1]);
        v.pos = [
            to.0[0] + x * cos - y * sin,
            to.0[1] + x * sin + y * cos,
            v.pos[2] + (to.0[2] - from.0[2]),
        ];
        let n = v.normal;
        v.normal = [n[0] * cos - n[1] * sin, n[0] * sin + n[1] * cos, n[2]];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_scene::{DrawVertex, MeshDraw};

    #[test]
    fn a_frame_between_two_steps_is_between_the_two_poses() {
        let (a, b) = (([0.0, 0.0, 0.0], 0.0), ([10.0, 4.0, 2.0], 0.4));
        assert_eq!(blend(a, b, 0.0), a);
        assert_eq!(blend(a, b, 1.0), b);
        let m = blend(a, b, 0.25);
        assert_eq!(m.0, [2.5, 1.0, 0.5]);
        assert!((m.1 - 0.1).abs() < 1e-6);
        // Phases outside the step are held at its ends.
        assert_eq!(blend(a, b, 1.7), b);
        assert_eq!(blend(a, b, -1.0), a);
    }

    #[test]
    fn a_turn_takes_the_short_way_and_a_jump_is_not_smoothed() {
        let tau = std::f32::consts::TAU;
        // From just under a full turn to just over: a small step, not nearly a full circle back.
        let m = blend(([0.0; 3], tau - 0.1), ([0.0; 3], 0.1), 0.5);
        assert!(((m.1 - tau).abs() < 1e-5) || m.1.abs() < 1e-5, "{}", m.1);
        // A teleport keeps the current pose.
        let far = ([500.0, 0.0, 0.0], 0.0);
        assert_eq!(blend(([0.0; 3], 0.0), far, 0.5), far);
        // So does a half turn in one step.
        let spun = ([0.0; 3], 3.0);
        assert_eq!(blend(([0.0; 3], 0.0), spun, 0.5), spun);
    }

    #[test]
    fn a_drawable_moves_and_turns_with_its_object() {
        let mut d = ObjectDraw {
            meshes: vec![MeshDraw {
                casts_shadow: false,
                vertices: vec![DrawVertex {
                    pos: [11.0, 5.0, 1.0],
                    normal: [1.0, 0.0, 0.0],
                    uv: [0.0; 2],
                    color: [1.0; 4],
                }],
                groups: Vec::new(),
            }],
            ..ObjectDraw::default()
        };
        // Posed at (10, 5) heading 0; moved to (20, 5) and a quarter turn left.
        move_draw(
            &mut d,
            ([10.0, 5.0, 0.0], 0.0),
            ([20.0, 5.0, 3.0], std::f32::consts::FRAC_PI_2),
        );
        let v = &d.meshes[0].vertices[0];
        // One unit ahead of the object is now one unit to its left.
        assert!(
            (v.pos[0] - 20.0).abs() < 1e-4 && (v.pos[1] - 6.0).abs() < 1e-4,
            "{:?}",
            v.pos
        );
        assert!((v.pos[2] - 4.0).abs() < 1e-5);
        assert!(v.normal[0].abs() < 1e-5 && (v.normal[1] - 1.0).abs() < 1e-5);
        // No change, no work.
        let before = d.meshes[0].vertices[0].pos;
        move_draw(&mut d, ([1.0; 3], 0.5), ([1.0; 3], 0.5));
        assert_eq!(d.meshes[0].vertices[0].pos, before);
    }
}
