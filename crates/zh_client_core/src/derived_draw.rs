//! The state the draw modules derived from `W3DModelDraw` compute each frame, with
//! the rendering left out: tread scrolling (`W3DTankDraw`, also what
//! `W3DOverlordTankDraw` runs), cab, trailer and wheel angles (`W3DTruckDraw`), the
//! supply boxes shown (`W3DSupplyDraw`), the matrix a contained unit follows
//! (`W3DDependencyModelDraw`) and the debris animation states (`W3DDebrisDraw`).
//! Sources: `Core/GameEngineDevice/src/W3DDevice/GameClient/Drawable/Draw/` in
//! `vendor/GeneralsX`.
//!
//! The outputs (UV offsets, bone angles, bones to hide) are what the renderer would
//! apply. The inputs come from the object's physics and AI, which the caller reads.
//! There is no reference comparison: the reference classes need a live `Object`, its
//! physics and particle systems, which the headless harness does not have. Unit
//! tests cover the arithmetic, in the reference's operation order.

use zh_common::math::gm_floorf;
use zh_common::types::{Int, Real};

/// `WWMATH_PI` and `WWMATH_TWO_PI`.
const WWMATH_PI: Real = 3.141_592_654;
const WWMATH_TWO_PI: Real = 6.283_185_308;

/// `WWMath::Normalize_Angle`: the angle in -PI..PI.
pub fn normalize_angle(angle: Real) -> Real {
    angle - (WWMATH_TWO_PI * gm_floorf((angle + WWMATH_PI) / WWMATH_TWO_PI))
}

/// `PhysicsTurningType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turning {
    None,
    Negative,
    Positive,
}

/// `TreadObjectInfo::m_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreadType {
    Left,
    Right,
}

/// The `W3DTankDrawModuleData` fields the tread scrolling reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankDrawData {
    /// `TreadAnimationRate`, in UV per frame.
    pub tread_animation_rate: Real,
    /// `TreadPivotSpeedFraction`.
    pub tread_pivot_speed_fraction: Real,
    /// `TreadDriveSpeedFraction`.
    pub tread_drive_speed_fraction: Real,
}

impl Default for TankDrawData {
    fn default() -> Self {
        Self {
            tread_animation_rate: 0.0,
            tread_pivot_speed_fraction: 0.6,
            tread_drive_speed_fraction: 0.3,
        }
    }
}

/// What `W3DTankDraw::doDrawModule` reads of the object each frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TankInputs {
    pub turning: Turning,
    /// `physics->getVelocityMagnitude()`.
    pub speed: Real,
    /// `obj->getAIUpdateInterface()->getCurLocomotorSpeed()`.
    pub max_speed: Real,
    /// `physics->isMotive()`.
    pub motive: bool,
    /// `obj->getUnitDirectionVector2D`.
    pub direction: [Real; 2],
}

/// The treads of a tank and what `doDrawModule` does to their UV offsets.
#[derive(Debug, Clone, PartialEq)]
pub struct TankTreads {
    /// The type and `customUVOffset.X` of each tread.
    pub treads: Vec<(TreadType, Real)>,
    /// `m_lastDirection`.
    pub last_direction: [Real; 2],
}

impl TankTreads {
    pub fn new(treads: Vec<TreadType>) -> Self {
        Self {
            treads: treads.into_iter().map(|t| (t, 0.0)).collect(),
            last_direction: [1.0, 0.0],
        }
    }

    /// `updateTreadPositions`.
    pub fn update_positions(&mut self, uv_delta: Real) {
        for (kind, u) in &mut self.treads {
            let offset = match kind {
                TreadType::Left => *u + uv_delta,
                TreadType::Right => *u - uv_delta,
            };
            *u = offset - gm_floorf(offset);
        }
    }

    /// The tread part of `W3DTankDraw::doDrawModule`.
    pub fn update(&mut self, data: &TankDrawData, input: &TankInputs) {
        if self.treads.is_empty() {
            return;
        }
        let scroll = data.tread_animation_rate;
        let fraction = input.speed / input.max_speed;
        if input.turning != Turning::None && fraction < data.tread_pivot_speed_fraction {
            // Turning nearly on the spot: scroll only when the direction changed.
            let dir = input.direction;
            let angle_to_goal = dir[0] * self.last_direction[0] + dir[1] * self.last_direction[1];
            if (1.0 - angle_to_goal).abs() > 0.00001 {
                if input.turning == Turning::Negative {
                    self.update_positions(-scroll);
                } else {
                    self.update_positions(scroll);
                }
            }
            self.last_direction = dir;
        } else if input.motive && fraction >= data.tread_drive_speed_fraction {
            // Driving straight: both treads scroll the same way.
            for (_, u) in &mut self.treads {
                let offset = *u - scroll;
                *u = offset - gm_floorf(offset);
            }
        }
    }
}

/// The `W3DTruckDrawModuleData` fields the angles read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckDrawData {
    pub cab_rotation_factor: Real,
    pub trailer_rotation_factor: Real,
    pub rotation_damping_factor: Real,
    pub rotation_speed_multiplier: Real,
    pub powerslide_rotation_addition: Real,
}

/// `TWheelInfo`: what the drawable's wheel physics reports.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WheelInfo {
    pub wheel_angle: Real,
    pub front_left_height_offset: Real,
    pub front_right_height_offset: Real,
    pub rear_left_height_offset: Real,
    pub rear_right_height_offset: Real,
}

/// What `W3DTruckDraw::doDrawModule` reads of the object each frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckInputs {
    pub wheel: Option<WheelInfo>,
    /// `physics->getVelocityMagnitude()`.
    pub speed: Real,
    /// `loco->isMovingBackwards()`.
    pub moving_backwards: bool,
    /// The relative angle to the path's cached point, when the AI has a path.
    pub angle_to_path_goal: Option<Real>,
    pub has_cab_bone: bool,
    pub has_trailer_bone: bool,
    pub has_wheel_bones: bool,
}

/// The cab, trailer and wheel angles of a truck.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TruckAngles {
    pub cur_cab_rotation: Real,
    pub cur_trailer_rotation: Real,
    pub front_wheel_rotation: Real,
    pub rear_wheel_rotation: Real,
    /// `m_isPowersliding`.
    pub powersliding: bool,
}

impl TruckAngles {
    /// The angle parts of `W3DTruckDraw::doDrawModule`.
    pub fn update(&mut self, data: &TruckDrawData, input: &TruckInputs) {
        if let (true, Some(w)) = (input.has_cab_bone, input.wheel) {
            let mut desired = w.wheel_angle * data.cab_rotation_factor;
            if let Some(goal) = input.angle_to_path_goal {
                if goal < 0.0 {
                    if desired < goal {
                        desired = goal;
                    }
                    if desired > 0.0 {
                        desired = 0.0;
                    }
                } else {
                    if desired > goal {
                        desired = goal;
                    }
                    if desired < 0.0 {
                        desired = 0.0;
                    }
                }
            }
            let mut delta = desired - self.cur_cab_rotation;
            delta *= data.rotation_damping_factor;
            self.cur_cab_rotation += delta;
            if input.has_trailer_bone {
                let desired = -w.wheel_angle * data.trailer_rotation_factor;
                let mut delta = desired - self.cur_trailer_rotation;
                delta *= data.rotation_damping_factor;
                self.cur_trailer_rotation += delta;
            }
        }
        if input.has_wheel_bones {
            let factor = data.rotation_speed_multiplier;
            let mut slide =
                data.powerslide_rotation_addition * Real::from(u8::from(self.powersliding));
            let mut speed = input.speed;
            if input.moving_backwards {
                speed = -speed;
                slide = -slide;
            }
            self.front_wheel_rotation += factor * speed;
            self.rear_wheel_rotation += factor * (speed + slide);
            self.front_wheel_rotation = normalize_angle(self.front_wheel_rotation);
            self.rear_wheel_rotation = normalize_angle(self.rear_wheel_rotation);
        }
    }
}

/// `W3DSupplyDraw`: how many of the `<prefix>NN` boxes show.
#[derive(Debug, Clone, PartialEq)]
pub struct SupplyDraw {
    /// `m_totalBones`; -1 until counted.
    pub total_bones: Int,
    /// `m_lastNumberShown`.
    pub last_number_shown: Int,
}

impl Default for SupplyDraw {
    fn default() -> Self {
        Self {
            total_bones: -1,
            last_number_shown: 0,
        }
    }
}

/// A sub-object to show or hide: `HideShowSubObjInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HideShow {
    pub name: String,
    pub hide: bool,
}

impl SupplyDraw {
    /// `updateDrawModuleSupplyStatus`: `count_bones` is `getPristineBonePositions`
    /// for the prefix, called once. Returns the boxes to hide or show.
    pub fn update(
        &mut self,
        prefix: &str,
        max_supply: Int,
        current_supply: Int,
        count_bones: impl FnOnce() -> Int,
    ) -> Vec<HideShow> {
        if self.total_bones == -1 {
            self.total_bones = count_bones();
            self.last_number_shown = self.total_bones;
        }
        // `ceil(m_totalBones * (currentSupply / (float)maxSupply))`: a double ceil of a float product.
        let ratio = current_supply as Real / max_supply as Real;
        let mut show = (self.total_bones as Real * ratio).ceil_exact();
        if show > self.total_bones {
            show = self.total_bones;
        }
        let mut out = Vec::new();
        if show != self.last_number_shown {
            let low = show.min(self.last_number_shown);
            let high = show.max(self.last_number_shown);
            let hide = show < self.last_number_shown;
            for i in (low + 1)..=high {
                out.push(HideShow {
                    name: format!("{prefix}{i:02}"),
                    hide,
                });
            }
            self.last_number_shown = show;
        }
        out
    }
}

/// `ceil` of a float as an `Int` (the reference converts the double result).
trait CeilExact {
    fn ceil_exact(self) -> Int;
}

impl CeilExact for Real {
    fn ceil_exact(self) -> Int {
        let f = gm_floorf(self);
        (if f == self { f } else { f + 1.0 }) as Int
    }
}

/// The matrix `W3DDependencyModelDraw::adjustTransformMtx` ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyAttach {
    /// The base class's matrix stands.
    Own,
    /// The container drawable's bone `AttachToDrawableBoneInContainer`.
    ContainerBone,
    /// The bone was not found: the container's own transform matrix.
    ContainerTransform,
}

/// `W3DDependencyModelDraw::adjustTransformMtx`: which matrix the draw follows.
pub fn dependency_attach(
    bone_name_given: bool,
    contained_and_not_enclosed: bool,
    container_has_drawable: bool,
    bone_found: bool,
) -> DependencyAttach {
    if bone_name_given && contained_and_not_enclosed && container_has_drawable {
        if bone_found {
            DependencyAttach::ContainerBone
        } else {
            DependencyAttach::ContainerTransform
        }
    } else {
        DependencyAttach::Own
    }
}

/// `W3DDebrisDraw::m_state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebrisState {
    Initial = 0,
    Flying = 1,
    Final = 2,
}

/// What `W3DDebrisDraw::doDrawModule` decides: the state, and whether the
/// animation of that state is (re)started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebrisDraw {
    pub state: DebrisState,
    /// `m_frames`.
    pub frames: Int,
}

/// The result of one debris frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DebrisStep {
    /// The state changed, so the animation of the new state starts.
    pub state_changed: bool,
    /// The final state was entered: its FX plays (and the animation stops when
    /// `FinalStop`).
    pub entered_final: bool,
}

impl DebrisDraw {
    pub fn new() -> Self {
        Self {
            state: DebrisState::Initial,
            frames: 0,
        }
    }

    /// One frame with a render object. `above_terrain` is `obj->isAboveTerrain()`
    /// (`None` without an object); `animation_complete` is `isAnimationComplete`.
    pub fn step(&mut self, above_terrain: Option<bool>, animation_complete: bool) -> DebrisStep {
        const MIN_FINAL_FRAMES: Int = 3;
        let old = self.state;
        if self.state != DebrisState::Final
            && above_terrain == Some(false)
            && self.frames > MIN_FINAL_FRAMES
        {
            self.state = DebrisState::Final;
        } else if self.state != DebrisState::Final && animation_complete {
            self.state = match self.state {
                DebrisState::Initial => DebrisState::Flying,
                _ => DebrisState::Final,
            };
        }
        self.frames += 1;
        DebrisStep {
            state_changed: old != self.state,
            entered_final: old != self.state && self.state == DebrisState::Final,
        }
    }
}

impl Default for DebrisDraw {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(turning: Turning, speed: Real, motive: bool, dir: [Real; 2]) -> TankInputs {
        TankInputs {
            turning,
            speed,
            max_speed: 10.0,
            motive,
            direction: dir,
        }
    }

    #[test]
    fn treads_scroll_opposite_ways_when_pivoting_and_together_when_driving() {
        let data = TankDrawData {
            tread_animation_rate: 0.25,
            ..Default::default()
        };
        let mut t = TankTreads::new(vec![TreadType::Left, TreadType::Right]);
        // Turning on the spot, the direction changed: left forwards, right backwards.
        t.update(&data, &input(Turning::Positive, 0.0, false, [0.0, 1.0]));
        assert_eq!(t.treads[0].1, 0.25);
        assert_eq!(t.treads[1].1, 0.75);
        assert_eq!(t.last_direction, [0.0, 1.0]);
        // Same direction: no scrolling.
        t.update(&data, &input(Turning::Positive, 0.0, false, [0.0, 1.0]));
        assert_eq!(t.treads[0].1, 0.25);
        // Driving at 50% of top speed: both scroll back by the rate.
        t.update(&data, &input(Turning::None, 5.0, true, [0.0, 1.0]));
        assert_eq!((t.treads[0].1, t.treads[1].1), (0.0, 0.5));
        // Too slow to drive-scroll.
        t.update(&data, &input(Turning::None, 2.0, true, [0.0, 1.0]));
        assert_eq!((t.treads[0].1, t.treads[1].1), (0.0, 0.5));
    }

    #[test]
    fn the_cab_follows_the_wheels_damped_and_limited_by_the_path() {
        let data = TruckDrawData {
            cab_rotation_factor: 0.5,
            trailer_rotation_factor: 1.0,
            rotation_damping_factor: 0.5,
            rotation_speed_multiplier: 0.1,
            powerslide_rotation_addition: 0.0,
        };
        let mut a = TruckAngles::default();
        let mut i = TruckInputs {
            wheel: Some(WheelInfo {
                wheel_angle: 0.4,
                ..Default::default()
            }),
            speed: 2.0,
            moving_backwards: false,
            angle_to_path_goal: None,
            has_cab_bone: true,
            has_trailer_bone: true,
            has_wheel_bones: true,
        };
        a.update(&data, &i);
        assert!((a.cur_cab_rotation - 0.1).abs() < 1e-6);
        assert!((a.cur_trailer_rotation + 0.2).abs() < 1e-6);
        assert!((a.front_wheel_rotation - 0.2).abs() < 1e-6);
        // The path turns the other way: the cab does not turn toward the wheels.
        i.angle_to_path_goal = Some(-0.3);
        a.update(&data, &i);
        assert!(a.cur_cab_rotation < 0.1);
        // Backwards spins the wheels the other way.
        i.moving_backwards = true;
        let before = a.front_wheel_rotation;
        a.update(&data, &i);
        assert!(a.front_wheel_rotation < before);
    }

    #[test]
    fn wheel_angles_stay_within_pi() {
        assert!((normalize_angle(3.5) - (3.5 - WWMATH_TWO_PI)).abs() < 1e-5);
        assert_eq!(normalize_angle(0.5), 0.5);
        assert!((normalize_angle(-4.0) - (-4.0 + WWMATH_TWO_PI)).abs() < 1e-5);
    }

    #[test]
    fn supply_boxes_show_in_proportion_to_the_load() {
        let mut s = SupplyDraw::default();
        // Ten boxes, full: nothing changes at first.
        assert!(s.update("Box", 100, 100, || 10).is_empty());
        // 35%: four boxes show, boxes 5..=10 hide.
        let hidden = s.update("Box", 100, 35, || 10);
        assert_eq!(hidden.len(), 6);
        assert_eq!(
            hidden[0],
            HideShow {
                name: "Box05".into(),
                hide: true
            }
        );
        assert_eq!(hidden[5].name, "Box10");
        // Back to 50%: boxes 5 shows.
        let shown = s.update("Box", 100, 50, || unreachable!());
        assert_eq!(
            shown,
            vec![HideShow {
                name: "Box05".into(),
                hide: false
            }]
        );
    }

    #[test]
    fn debris_goes_initial_flying_final_and_lands_after_a_few_frames() {
        let mut d = DebrisDraw::new();
        assert!(!d.step(Some(true), false).state_changed);
        assert!(d.step(Some(true), true).state_changed);
        assert_eq!(d.state, DebrisState::Flying);
        // On the ground, but not for long enough yet.
        assert!(!d.step(Some(false), false).state_changed);
        assert!(!d.step(Some(false), false).state_changed);
        let landed = d.step(Some(false), false);
        assert!(landed.entered_final);
        assert_eq!(d.state, DebrisState::Final);
        assert!(!d.step(Some(false), true).state_changed);
    }

    #[test]
    fn a_contained_unit_follows_its_container_bone_or_transform() {
        assert_eq!(
            dependency_attach(true, true, true, true),
            DependencyAttach::ContainerBone
        );
        assert_eq!(
            dependency_attach(true, true, true, false),
            DependencyAttach::ContainerTransform
        );
        assert_eq!(
            dependency_attach(true, false, true, true),
            DependencyAttach::Own
        );
        assert_eq!(
            dependency_attach(false, true, true, true),
            DependencyAttach::Own
        );
    }
}
