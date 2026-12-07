//! `PKT-338`: the logic side of `LaserUpdate` (`LaserUpdate.h`, `LaserUpdate.cpp`).
//!
//! `LaserUpdate` is a drawable's client module and is not simulated. Its width state,
//! `LaserRadiusUpdate`, also lives in `ParticleUplinkCannonUpdate`, which sizes its
//! damage from it.
//!
//! Golden test: `crates/zh_logic/tests/data/golden_laser_radius.rs`.

use zh_common::types::{Bool, Int, Real, UnsignedInt, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

/// `LaserRadiusUpdate`: how wide a growing or decaying beam is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaserRadiusUpdate {
    widening: Bool,
    decaying: Bool,
    widen_start_frame: UnsignedInt,
    widen_finish_frame: UnsignedInt,
    current_width_scalar: Real,
    decay_start_frame: UnsignedInt,
    decay_finish_frame: UnsignedInt,
}

impl Default for LaserRadiusUpdate {
    fn default() -> Self {
        Self {
            widening: FALSE,
            decaying: FALSE,
            widen_start_frame: 0,
            widen_finish_frame: 0,
            current_width_scalar: 1.0,
            decay_start_frame: 0,
            decay_finish_frame: 0,
        }
    }
}

impl LaserRadiusUpdate {
    /// `initRadius`: positive widens over that many frames, negative decays.
    pub fn init_radius(&mut self, size_delta_frames: Int, now: UnsignedInt) {
        if size_delta_frames > 0 {
            self.widening = TRUE;
            self.widen_start_frame = now;
            self.widen_finish_frame = now.wrapping_add(size_delta_frames as UnsignedInt);
            self.current_width_scalar = 0.0;
        } else if size_delta_frames < 0 {
            self.decaying = TRUE;
            self.decay_start_frame = now;
            self.decay_finish_frame = now.wrapping_sub(size_delta_frames as UnsignedInt);
            self.current_width_scalar = 1.0;
        }
    }

    /// `setDecayFrames`.
    pub fn set_decay_frames(&mut self, decay_frames: UnsignedInt, now: UnsignedInt) {
        if decay_frames > 0 {
            self.decaying = TRUE;
            self.decay_start_frame = now;
            self.decay_finish_frame = now.wrapping_add(decay_frames);
            self.current_width_scalar = 1.0;
        }
    }

    /// `updateRadius`: `TRUE` while the beam is changing. Decay wins over widening and
    /// never ends.
    pub fn update_radius(&mut self, now: UnsignedInt) -> Bool {
        if self.decaying != FALSE {
            let elapsed = now.wrapping_sub(self.decay_start_frame) as Real;
            let span = self.decay_finish_frame.wrapping_sub(self.decay_start_frame) as Real;
            self.current_width_scalar = 1.0 - elapsed / span;
            if self.current_width_scalar <= 0.0 {
                self.current_width_scalar = 0.0;
            }
            TRUE
        } else if self.widening != FALSE {
            let elapsed = now.wrapping_sub(self.widen_start_frame) as Real;
            let span = self.widen_finish_frame.wrapping_sub(self.widen_start_frame) as Real;
            self.current_width_scalar = elapsed / span;
            if self.current_width_scalar >= 1.0 {
                self.current_width_scalar = 1.0;
                self.widening = FALSE;
            }
            TRUE
        } else {
            FALSE
        }
    }

    /// `getWidthScale`.
    pub fn width_scale(&self) -> Real {
        self.current_width_scalar
    }

    /// `LaserRadiusUpdate::xfer`: the fields, with no version.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_bool(&mut self.widening)?;
        xfer.xfer_bool(&mut self.decaying)?;
        xfer.xfer_unsigned_int(&mut self.widen_start_frame)?;
        xfer.xfer_unsigned_int(&mut self.widen_finish_frame)?;
        xfer.xfer_real(&mut self.current_width_scalar)?;
        xfer.xfer_unsigned_int(&mut self.decay_start_frame)?;
        xfer.xfer_unsigned_int(&mut self.decay_finish_frame)
    }
}
