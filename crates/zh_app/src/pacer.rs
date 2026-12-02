//! `FramePacer` and the logic time accumulator of `GameEngine::canUpdateRegularGameLogic`.
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/Common/FramePacer.cpp` and
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/Common/GameEngine.cpp`
//! (`canUpdateGameLogic`). The logic runs at `LOGICFRAMES_PER_SECOND` (30, `WWSyncPerSecond`)
//! however fast the client and the renderer run: each client frame adds its length (capped at one
//! logic step) to an accumulator, and a logic frame runs when the accumulator holds a whole step.
//! The wall clock is a parameter (`update(dt)`) so a test or an offscreen run drives it with any
//! render rate.
//!
//! The pacer is presentation: nothing here reaches the simulation but the decision to step it.

/// `LOGICFRAMES_PER_SECOND` (`WWSyncPerSecond`).
pub const LOGICFRAMES_PER_SECOND: u32 = 30;
/// `FramePacer::BaseFps`.
pub const BASE_FPS: u32 = 30;
/// `RenderFpsPreset::UncappedFpsValue`.
pub const UNCAPPED_FPS: u32 = 1_000_000;

/// `FramePacer`'s state, plus `GameEngine::m_logicTimeAccumulator`.
#[derive(Debug, Clone)]
pub struct FramePacer {
    /// `m_maxFPS`.
    pub max_fps: u32,
    /// `m_enableFpsLimit`.
    pub fps_limit_enabled: bool,
    /// `m_logicTimeScaleFPS`.
    pub logic_time_scale_fps: u32,
    /// `m_enableLogicTimeScale`: on by default in this build.
    pub logic_time_scale_enabled: bool,
    pub time_frozen: bool,
    pub game_halted: bool,
    /// `TheGlobalData->m_TiVOFastMode` while in a replay: the logic runs every client frame.
    pub fast_mode: bool,
    update_time: f32,
    logic_frame_phase: f32,
    logic_time_accumulator: f32,
    has_updated: bool,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl FramePacer {
    pub fn new() -> Self {
        Self {
            max_fps: BASE_FPS,
            fps_limit_enabled: false,
            logic_time_scale_fps: LOGICFRAMES_PER_SECOND,
            logic_time_scale_enabled: true,
            time_frozen: false,
            game_halted: false,
            fast_mode: false,
            update_time: 1.0 / BASE_FPS as f32,
            logic_frame_phase: 1.0,
            logic_time_accumulator: 0.0,
            has_updated: false,
        }
    }

    /// `getActualFramesPerSecondLimit`.
    pub fn actual_fps_limit(&self) -> u32 {
        if self.fps_limit_enabled && !self.fast_mode {
            self.max_fps
        } else {
            UNCAPPED_FPS
        }
    }

    /// `getActualLogicTimeScaleFps` for a game without a network.
    pub fn actual_logic_fps(&self, ignore_frozen_time: bool) -> u32 {
        if (self.time_frozen && !ignore_frozen_time) || self.game_halted {
            return 0;
        }
        if self.logic_time_scale_enabled {
            self.logic_time_scale_fps
        } else {
            UNCAPPED_FPS
        }
    }

    /// `FramePacer::update`: the client frame that is about to be drawn took `dt` seconds. Sets
    /// the update time and advances the logic frame phase by the render step.
    pub fn update(&mut self, dt: f32) {
        self.update_time = dt.max(1e-6);
        let ratio = self.logic_over_fps_ratio();
        // `TheGameLogic->hasUpdated()`: a logic frame ran since the last client frame.
        self.logic_frame_phase = if self.has_updated {
            ratio
        } else {
            (self.logic_frame_phase + ratio).min(1.0)
        };
        self.has_updated = false;
    }

    /// `getUpdateTime`.
    pub fn update_time(&self) -> f32 {
        self.update_time
    }

    /// `getUpdateFps`.
    pub fn update_fps(&self) -> f32 {
        1.0 / self.update_time
    }

    /// `getBaseOverUpdateFpsRatio(minUpdateFps = 5)`: how long this client frame is in units of the
    /// historic 30 fps one, floored so a stall does not make a huge ratio.
    pub fn base_over_update_fps_ratio(&self) -> f32 {
        BASE_FPS as f32 / self.update_fps().max(5.0)
    }

    /// `getActualLogicTimeScaleOverFpsRatio`: clamped to at most 1.
    pub fn logic_over_fps_ratio(&self) -> f32 {
        (self.actual_logic_fps(false) as f32 / self.update_fps()).min(1.0)
    }

    /// `getLogicFramePhase`: how far this client frame is between the last logic frame and the
    /// next, in `0..=1`. A renderer interpolates by it and never extrapolates.
    pub fn logic_frame_phase(&self) -> f32 {
        self.logic_frame_phase
    }

    /// `GameEngine::canUpdateRegularGameLogic`: whether a logic frame runs after this client frame.
    pub fn can_update_logic(&mut self, ignore_frozen_time: bool) -> bool {
        let fps = self.actual_logic_fps(ignore_frozen_time);
        if fps == 0 {
            return false;
        }
        let max_render_fps = self.actual_fps_limit();
        if self.fast_mode || !self.logic_time_scale_enabled || fps >= max_render_fps {
            self.has_updated = true;
            return true;
        }
        let target = 1.0 / fps as f32;
        self.logic_time_accumulator += self.update_time.min(target);
        if self.logic_time_accumulator >= target {
            self.logic_time_accumulator -= target;
            self.has_updated = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The logic frames that run in `seconds` of client frames `dt` apart.
    fn logic_frames(pacer: &mut FramePacer, dt: f32, seconds: f32) -> u32 {
        let mut frames = 0;
        let mut t = 0.0;
        while t < seconds {
            pacer.update(dt);
            if pacer.can_update_logic(false) {
                frames += 1;
            }
            t += dt;
        }
        frames
    }

    #[test]
    fn the_logic_runs_at_thirty_a_second_at_any_render_rate() {
        for fps in [30.0f32, 60.0, 144.0, 240.0] {
            let mut p = FramePacer::new();
            let n = logic_frames(&mut p, 1.0 / fps, 10.0);
            assert!(
                (298..=301).contains(&n),
                "{fps} fps gave {n} logic frames in 10 s"
            );
        }
    }

    #[test]
    fn a_slow_client_cannot_run_the_logic_faster_than_one_frame_per_client_frame() {
        // 10 client fps: each client frame is capped at one logic step, so the logic is slowed
        // to the client rate rather than catching up.
        let mut p = FramePacer::new();
        let n = logic_frames(&mut p, 0.1, 10.0);
        assert!((99..=101).contains(&n), "{n}");
    }

    #[test]
    fn frozen_time_stops_the_logic_unless_the_caller_ignores_it() {
        let mut p = FramePacer::new();
        p.time_frozen = true;
        p.update(1.0 / 30.0);
        assert!(!p.can_update_logic(false));
        assert!(p.can_update_logic(true));
        p.game_halted = true;
        assert!(!p.can_update_logic(true));
    }

    #[test]
    fn fast_mode_runs_a_logic_frame_every_client_frame() {
        let mut p = FramePacer::new();
        p.fast_mode = true;
        let n = logic_frames(&mut p, 1.0 / 240.0, 1.0);
        assert!(n >= 239, "{n}");
    }

    #[test]
    fn the_logic_frame_phase_rises_between_logic_frames_and_never_passes_one() {
        let mut p = FramePacer::new();
        let mut max = 0.0f32;
        for _ in 0..200 {
            p.update(1.0 / 120.0);
            assert!(p.logic_frame_phase() <= 1.0);
            max = max.max(p.logic_frame_phase());
            p.can_update_logic(false);
        }
        // 120 fps over 30: the phase steps a quarter at a time, so it spans most of the range.
        assert!(max >= 0.75, "{max}");
    }
}
