//! Tracers (slice R5 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the streaks of bullets that
//! `TracerFXNugget` makes and `W3DTracerDraw` draws.
//!
//! No packet: device code, unit tests below. Reference:
//! `GameEngineDevice/Source/W3DDevice/GameClient/Drawable/Draw/W3DTracerDraw.cpp`,
//! `WW3D2/line3d.cpp` (`Line3DClass`: an eight vertex box of the given width, `length` long along
//! the drawable's x axis, one flat colour, opaque while the opacity is one and alpha blended below
//! it) and `FXList.cpp` (`TracerFXNugget::doFXPos`: the drawable faces from the shooter to the
//! target and expires after the frames the bullet needs for the distance less the tracer's length,
//! scaled by `DecayAt`).
//!
//! Each frame the drawable moves `speed` along its x axis and its opacity falls by
//! `opacity / (expiration - frame)`, which makes it `(expiration - frame) / (expiration - born)`.
//! Both are computed from the logic frame here, so a frame between two logic frames is the same.
//!
//! Not ported: the tracer's `ThingTemplate` (it is always the plain line), `BoneName`, and the
//! shroud test of a drawable.

use zh_common::types::UnsignedInt;

use crate::fx_nuggets::TracerRequest;
use crate::model_scene::{DrawGroup, DrawVertex, MeshDraw, ObjectDraw};
use crate::water::ALPHA_SHADER_BITS;

/// A tracer in flight: its request and the logic frame it was made on.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveTracer {
    pub request: TracerRequest,
    pub born: UnsignedInt,
}

impl LiveTracer {
    /// Whether the drawable still exists on `frame` (`Drawable` expiry).
    pub fn alive(&self, frame: UnsignedInt) -> bool {
        frame < self.request.expiration_frame || self.request.expiration_frame == 0
    }

    /// `W3DTracerDraw`'s opacity on `frame`: one when made, falling to nothing at expiry.
    pub fn opacity(&self, frame: UnsignedInt) -> f32 {
        let exp = self.request.expiration_frame;
        if exp <= self.born {
            return 1.0;
        }
        (exp.saturating_sub(frame) as f32 / (exp - self.born) as f32).clamp(0.0, 1.0)
    }

    /// Where the near end of the line is on `frame`.
    pub fn start(&self, frame: UnsignedInt) -> [f32; 3] {
        let p = &self.request;
        let travelled = p.speed * frame.saturating_sub(self.born) as f32;
        [
            p.position.x + p.direction.x * travelled,
            p.position.y + p.direction.y * travelled,
            p.position.z + p.direction.z * travelled,
        ]
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = zh_common::math::gm_sqrtf(a[0] * a[0] + a[1] * a[1] + a[2] * a[2]);
    if l < 1e-6 {
        [1.0, 0.0, 0.0]
    } else {
        [a[0] / l, a[1] / l, a[2] / l]
    }
}

/// The tracer as a drawable on `frame`: the eight vertices and 36 indices of `Line3DClass`, in
/// world space, one flat colour (alpha is the opacity). `None` once it has expired.
pub fn tracer_draw(t: &LiveTracer, frame: UnsignedInt) -> Option<ObjectDraw> {
    if !t.alive(frame) {
        return None;
    }
    let r = &t.request;
    let x = normalize([r.direction.x, r.direction.y, r.direction.z]);
    // A frame with x along the line and z up as far as the line allows
    // (`Matrix3D::buildTransformMatrix`).
    let mut y = cross([0.0, 0.0, 1.0], x);
    if y[0] * y[0] + y[1] * y[1] + y[2] * y[2] < 1e-6 {
        y = [0.0, 1.0, 0.0];
    }
    let y = normalize(y);
    let z = cross(x, y);
    let o = t.start(frame);
    let half = r.width * 0.5;
    let opacity = t.opacity(frame);
    let color = [r.color.red, r.color.green, r.color.blue, opacity];
    // `Line3DClass`: vertices 0..4 at the start, 4..8 at `length`, each corner of the square.
    let mut vertices = Vec::with_capacity(8);
    for along in [0.0, r.length] {
        for (sy, sz) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let (dy, dz) = (sy * half, sz * half);
            vertices.push(DrawVertex {
                pos: [
                    o[0] + x[0] * along + y[0] * dy + z[0] * dz,
                    o[1] + x[1] * along + y[1] * dy + z[1] * dz,
                    o[2] + x[2] * along + y[2] * dy + z[2] * dz,
                ],
                normal: z,
                uv: [0.0; 2],
                color,
            });
        }
    }
    // The six faces of the box as 12 triangles.
    let indices: Vec<u32> = [
        [0, 1, 3, 0, 3, 2], // start cap
        [4, 7, 5, 4, 6, 7], // end cap
        [0, 4, 5, 0, 5, 1], // -z side
        [2, 3, 7, 2, 7, 6], // +z side
        [0, 2, 6, 0, 6, 4], // -y side
        [1, 5, 7, 1, 7, 3], // +y side
    ]
    .iter()
    .flatten()
    .copied()
    .collect();
    Some(ObjectDraw {
        meshes: vec![MeshDraw {
            casts_shadow: false,
            vertices,
            groups: vec![DrawGroup {
                texture: None,
                // `Set_Opacity`: `_PresetOpaqueSolidShader` at one, `_PresetAlphaSolidShader` below.
                shader: if opacity < 1.0 { ALPHA_SHADER_BITS } else { 0 },
                indices,
            }],
        }],
        unlit: true,
        ..ObjectDraw::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::math::{Coord3D, RGBColor};

    fn tracer(speed: f32, exp: u32) -> LiveTracer {
        LiveTracer {
            request: TracerRequest {
                template: "GenericTracer".into(),
                position: Coord3D::new(10.0, 20.0, 5.0),
                direction: Coord3D::new(1.0, 0.0, 0.0),
                speed,
                length: 10.0,
                width: 2.0,
                color: RGBColor {
                    red: 1.0,
                    green: 0.5,
                    blue: 0.25,
                },
                expiration_frame: exp,
            },
            born: 100,
        }
    }

    #[test]
    fn a_tracer_travels_at_its_speed_and_fades_to_nothing_at_expiry() {
        let t = tracer(4.0, 110);
        assert_eq!(t.start(100), [10.0, 20.0, 5.0]);
        assert_eq!(t.start(103), [22.0, 20.0, 5.0]);
        assert_eq!(t.opacity(100), 1.0);
        assert!((t.opacity(105) - 0.5).abs() < 1e-6);
        assert!(t.alive(109));
        assert!(!t.alive(110));
        assert!(tracer_draw(&t, 110).is_none());
    }

    #[test]
    fn the_drawn_line_is_a_box_of_the_requested_length_and_width() {
        let t = tracer(0.0, 120);
        let d = tracer_draw(&t, 100).unwrap();
        let m = &d.meshes[0];
        assert_eq!(m.vertices.len(), 8);
        assert_eq!(m.groups[0].indices.len(), 36);
        let xs: Vec<f32> = m.vertices.iter().map(|v| v.pos[0]).collect();
        let (lo, hi) = (
            xs.iter().cloned().fold(f32::MAX, f32::min),
            xs.iter().cloned().fold(f32::MIN, f32::max),
        );
        assert!((hi - lo - 10.0).abs() < 1e-4, "length {}", hi - lo);
        let ys: Vec<f32> = m.vertices.iter().map(|v| v.pos[1]).collect();
        let width = ys.iter().cloned().fold(f32::MIN, f32::max)
            - ys.iter().cloned().fold(f32::MAX, f32::min);
        assert!((width - 2.0).abs() < 1e-4, "width {width}");
        // Opaque at full opacity, alpha blended once it fades.
        assert_eq!(m.groups[0].shader, 0);
        let later = tracer_draw(&t, 110).unwrap();
        assert_eq!(later.meshes[0].groups[0].shader, ALPHA_SHADER_BITS);
        assert!((later.meshes[0].vertices[0].color[3] - 0.5).abs() < 1e-6);
        assert!(d.unlit);
    }

    #[test]
    fn a_tracer_straight_up_still_has_a_frame() {
        let mut t = tracer(0.0, 120);
        t.request.direction = Coord3D::new(0.0, 0.0, 1.0);
        let d = tracer_draw(&t, 100).unwrap();
        assert!(d.meshes[0].vertices.iter().all(|v| v.pos[2] >= 4.9));
    }
}
