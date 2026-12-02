//! The pose of a skeleton at an animation frame, and the frame an animation has
//! reached: `HTreeClass::Anim_Update` and `Animatable3DObjClass::Compute_Current_Frame`
//! (`htree.cpp`, `animobj.cpp`).
//!
//! The channel readers (`HRawAnimClass`, `HCompressedAnimClass` time coded channels)
//! and the per-pivot evaluation are in `zh_assets`
//! ([`zh_assets::w3d::anim::BoundAnimation`], [`zh_assets::model::Skeleton`]); this
//! module is what a drawable holds. Adaptive delta channels, which no retail file
//! has, are read too (`zh_assets/tests/adaptive_delta.rs` checks them).
//!
//! Golden test: `tests/golden_model_pose.rs`.

pub use zh_assets::model::{Pose, Skeleton};
pub use zh_assets::w3d::anim::{Animation, BoundAnimation, Hierarchy};
pub use zh_assets::wwmath::Matrix3D;

use zh_assets::w3d::anim::{Animation as Anim, BoundAnimation as Bound};

/// A skeleton with the animation it plays: what `HLodClass` evaluates when its
/// transforms are out of date.
pub struct AnimatedSkeleton<'a> {
    skeleton: &'a Skeleton,
    animation: Option<Bound<'a>>,
}

impl<'a> AnimatedSkeleton<'a> {
    /// `Set_Animation(motion, ..)` on a render object of `skeleton`. An animation
    /// with fewer nodes than the skeleton has pivots leaves the rest at rest.
    pub fn new(skeleton: &'a Skeleton, animation: Option<&'a Anim>) -> Self {
        let animation = animation.map(|a| Bound::new(a, skeleton.num_bones()));
        Self {
            skeleton,
            animation,
        }
    }

    pub fn num_frames(&self) -> Option<u32> {
        self.animation.as_ref().map(Bound::num_frames)
    }

    /// `Base_Update` or `Anim_Update`: the world matrix and visibility of every
    /// bone, the root at `root`.
    pub fn evaluate(&self, root: &Matrix3D, frame: f32) -> Vec<Pose> {
        self.evaluate_controlled(root, frame, &[])
    }

    /// As [`Self::evaluate`] with `(bone, transform)` controls on captured bones.
    pub fn evaluate_controlled(
        &self,
        root: &Matrix3D,
        frame: f32,
        controls: &[(usize, Matrix3D)],
    ) -> Vec<Pose> {
        self.skeleton
            .pose_controlled(root, self.animation.as_ref().map(|a| (a, frame)), controls)
    }
}

/// `RenderObjClass::AnimMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimMode {
    Manual = 0,
    Loop = 1,
    Once = 2,
    LoopPingPong = 3,
    LoopBackwards = 4,
    OnceBackwards = 5,
}

impl AnimMode {
    /// Modes from `ANIM_MODE_LOOP_BACKWARDS` on play backwards.
    pub fn direction(self) -> f32 {
        if (self as i32) < AnimMode::LoopBackwards as i32 {
            1.0
        } else {
            -1.0
        }
    }
}

/// `ModeAnim` of `Animatable3DObjClass`, in the `SINGLE_ANIM` motion mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimClock {
    pub mode: AnimMode,
    /// `ModeAnim.Frame`, where the animation was when it was last synced.
    pub frame: f32,
    pub frame_rate_multiplier: f32,
    pub direction: f32,
    /// `LastSyncTime`, in milliseconds of `WW3D::Get_Logic_Time_Milliseconds`.
    pub last_sync_ms: u32,
}

impl AnimClock {
    /// `Set_Animation(motion, frame, mode)`.
    pub fn new(frame: f32, mode: AnimMode, now_ms: u32) -> Self {
        Self {
            mode,
            frame,
            frame_rate_multiplier: 1.0,
            direction: mode.direction(),
            last_sync_ms: now_ms,
        }
    }

    /// `Compute_Current_Frame`: the frame and the direction of play at `now_ms`,
    /// for an animation of `num_frames` at `frame_rate` frames per second.
    pub fn current_frame(&self, num_frames: u32, frame_rate: f32, now_ms: u32) -> (f32, f32) {
        let mut frame = self.frame;
        let mut direction = self.direction;
        if self.mode != AnimMode::Manual {
            // `unsigned - int`, then the float conversion.
            let sync_ms = now_ms.wrapping_sub(self.last_sync_ms) as f32;
            let anim_ms = frame_rate * self.frame_rate_multiplier * self.direction * sync_ms;
            let anim_seconds = anim_ms * 0.001f32;
            frame += anim_seconds;
            let last = num_frames as i32 - 1;
            let n = last as f32;
            match self.mode {
                AnimMode::Once => {
                    if frame >= n {
                        frame = n;
                    }
                }
                AnimMode::Loop => {
                    if frame >= n {
                        frame -= n;
                        if frame >= n {
                            frame = 0.0;
                        }
                    }
                }
                AnimMode::OnceBackwards => {
                    if frame < 0.0 {
                        frame = 0.0;
                    }
                }
                AnimMode::LoopBackwards => {
                    if frame < 0.0 {
                        frame += n;
                        if frame < 0.0 {
                            frame = n;
                        }
                    }
                }
                AnimMode::LoopPingPong => {
                    if self.direction >= 1.0 {
                        if frame >= n {
                            frame = n * 2.0 - frame;
                            if frame >= n - 1.0 {
                                frame = n;
                            }
                            direction = self.direction * -1.0;
                        }
                    } else if frame < 0.0 {
                        frame = -frame;
                        if frame >= n {
                            frame = 0.0;
                        }
                        direction = self.direction * -1.0;
                    }
                }
                AnimMode::Manual => {}
            }
        }
        (frame, direction)
    }

    /// `Is_Animation_Complete`: only ONCE animations ever are, on their last frame
    /// (first for backwards).
    pub fn is_complete(&self, num_frames: u32) -> bool {
        match self.mode {
            AnimMode::Once => self.frame == (num_frames as i32 - 1) as f32,
            AnimMode::OnceBackwards => self.frame == 0.0,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn once_stops_on_the_last_frame() {
        let c = AnimClock::new(0.0, AnimMode::Once, 0);
        let (f, d) = c.current_frame(11, 30.0, 100);
        assert!(near(f, 3.0) && d == 1.0);
        assert_eq!(c.current_frame(11, 30.0, 5000).0, 10.0);
    }

    #[test]
    fn loop_wraps_and_pingpong_turns() {
        let c = AnimClock::new(0.0, AnimMode::Loop, 0);
        assert!(near(c.current_frame(11, 30.0, 500).0, 5.0));
        let p = AnimClock::new(0.0, AnimMode::LoopPingPong, 0);
        let (f, d) = p.current_frame(11, 30.0, 400);
        assert!(near(f, 8.0) && d == -1.0);
    }

    #[test]
    fn backwards_modes_run_down() {
        let mut c = AnimClock::new(10.0, AnimMode::OnceBackwards, 0);
        assert_eq!(c.direction, -1.0);
        assert!(near(c.current_frame(11, 30.0, 100).0, 7.0));
        assert_eq!(c.current_frame(11, 30.0, 9000).0, 0.0);
        c.mode = AnimMode::LoopBackwards;
        assert!(near(c.current_frame(11, 30.0, 400).0, 8.0));
    }
}
