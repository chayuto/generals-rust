//! The tactical view's camera as plain math: the look-at transform
//! (`Matrix3D::Look_At`, `W3DView::buildCameraTransform` without shake or slaving),
//! the view plane of the field of view (`CameraClass::Set_View_Plane`), the
//! unprojection of a screen point (`CameraClass::Un_Project`) and the pick ray and
//! its intersection with a horizontal plane (`W3DView::getPickRay`,
//! `screenToWorldAtZ`, `PlaneClass::Compute_Intersection`).
//!
//! Sources in `vendor/GeneralsX`: `Core/GameEngineDevice/src/W3DDevice/GameClient/W3DView.cpp`,
//! `Core/GameEngineDevice/src/W3DDevice/Common/W3DConvert.cpp`,
//! `GeneralsMD/Code/Libraries/src/WWVegas/WW3D2/camera.cpp`,
//! `Core/Libraries/src/WWVegas/WWMath/matrix3d.h` and `plane.h`.
//!
//! No reference comparison: `W3DView` needs a display device and the scene, which
//! the headless harness has not. The unit tests below check the geometry (a ray
//! through the screen centre hits the target; corners hit symmetric points).
//! Terrain-height picking (`screenToTerrain`) is not here: it needs the height map
//! of the terrain reader and a ray march.

use zh_common::math::{gm_sqrtf, gm_tanf};
use zh_common::types::Real;

/// A 3D point or direction.
pub type Vec3 = [Real; 3];

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> Real {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `PixelScreenToW3DLogicalScreen`: pixels to -1..1, y up.
pub fn pixel_to_logical(x: i32, y: i32, width: i32, height: i32) -> (Real, Real) {
    (
        ((2.0 * x as Real) / width as Real) - 1.0,
        -(((2.0 * y as Real) / height as Real) - 1.0),
    )
}

/// The camera: its transform (rows of a 3x4 matrix, like `Matrix3D`) and view plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub transform: [[Real; 4]; 3],
    /// `ViewPlane.Min` and `.Max`.
    pub view_min: [Real; 2],
    pub view_max: [Real; 2],
    /// `Get_Depth`: the far clip distance.
    pub far_clip: Real,
}

impl Camera {
    /// `transform->Make_Identity(); transform->Look_At(source, target, 0)`.
    pub fn look_at(source: Vec3, target: Vec3) -> [[Real; 4]; 3] {
        let d = sub(target, source);
        let len1 = gm_sqrtf(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
        let len2 = gm_sqrtf(d[0] * d[0] + d[1] * d[1]);
        let (sinp, cosp) = if len1 != 0.0 {
            (d[2] / len1, len2 / len1)
        } else {
            (0.0, 1.0)
        };
        let (siny, cosy) = if len2 != 0.0 {
            (d[1] / len2, d[0] / len2)
        } else {
            (0.0, 1.0)
        };
        let mut m = [
            [0.0, 0.0, -1.0, source[0]],
            [-1.0, 0.0, 0.0, source[1]],
            [0.0, 1.0, 0.0, source[2]],
        ];
        // `Rotate_Y(siny, cosy)`, then `Rotate_X(sinp, cosp)` (the roll is zero).
        for row in &mut m {
            let (t1, t2) = (row[0], row[2]);
            row[0] = cosy * t1 - siny * t2;
            row[2] = siny * t1 + cosy * t2;
        }
        for row in &mut m {
            let (t1, t2) = (row[1], row[2]);
            row[1] = cosp * t1 + sinp * t2;
            row[2] = -sinp * t1 + cosp * t2;
        }
        m
    }

    /// A camera at `source` looking at `target`, with the horizontal field of view
    /// `hfov` (radians) and the aspect ratio `width / height`
    /// (`CameraClass::Set_View_Plane(hfov, -1)`).
    pub fn new(source: Vec3, target: Vec3, hfov: Real, aspect: Real, far_clip: Real) -> Self {
        let width_half = gm_tanf(hfov / 2.0);
        let height_half = (1.0 / aspect) * width_half;
        Self {
            transform: Self::look_at(source, target),
            view_min: [-width_half, -height_half],
            view_max: [width_half, height_half],
            far_clip,
        }
    }

    /// `Get_Position`.
    pub fn position(&self) -> Vec3 {
        [
            self.transform[0][3],
            self.transform[1][3],
            self.transform[2][3],
        ]
    }

    /// `Matrix3D::Transform_Vector`.
    fn transform_point(&self, p: Vec3) -> Vec3 {
        let m = &self.transform;
        [
            m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
            m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
            m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
        ]
    }

    /// `CameraClass::Un_Project`: the world point on the unit-distance view plane for
    /// a logical screen point (-1..1).
    pub fn un_project(&self, view_point: (Real, Real)) -> Vec3 {
        let vpdx = self.view_max[0] - self.view_min[0];
        let vpdy = self.view_max[1] - self.view_min[1];
        let point = [
            self.view_min[0] + vpdx * (view_point.0 + 1.0) * 0.5,
            self.view_min[1] + vpdy * (view_point.1 + 1.0) * 0.5,
            -1.0,
        ];
        self.transform_point(point)
    }

    /// `W3DView::getPickRay`: the camera position and a point beyond the far clip
    /// plane along the ray through the screen point. `origin` is the view's pixel
    /// origin and `size` its pixel size.
    pub fn pick_ray(
        &self,
        screen: (i32, i32),
        origin: (i32, i32),
        size: (i32, i32),
    ) -> (Vec3, Vec3) {
        let (lx, ly) = pixel_to_logical(screen.0 - origin.0, screen.1 - origin.1, size.0, size.1);
        let start = self.position();
        let mut end = self.un_project((lx, ly));
        end = sub(end, start);
        let len = gm_sqrtf(dot(end, end));
        // `Normalize`: a zero vector stays zero.
        if len != 0.0 {
            let inv = 1.0 / len;
            end = [end[0] * inv, end[1] * inv, end[2] * inv];
        }
        let reach = self.far_clip * 2.0;
        (
            start,
            [
                end[0] * reach + start[0],
                end[1] * reach + start[1],
                end[2] * reach + start[2],
            ],
        )
    }
}

/// `PlaneClass::IntersectionResType`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Intersection {
    NoIntersection,
    OutsideLine,
    InsideSegment,
}

/// `PlaneClass::Compute_Intersection` for the plane `N . p = d` (normal `(0, 0, 1)`
/// for a horizontal one): the result and the parameter `t` along `p0..p1`.
pub fn compute_intersection(normal: Vec3, d: Real, p0: Vec3, p1: Vec3) -> (Intersection, Real) {
    let den = dot(normal, sub(p1, p0));
    if den == 0.0 {
        return (Intersection::NoIntersection, 0.0);
    }
    let num = -(dot(normal, p0) - d);
    let t = num / den;
    if !(0.0..=1.0).contains(&t) {
        return (Intersection::OutsideLine, t);
    }
    (Intersection::InsideSegment, t)
}

/// `W3DView::screenToWorldAtZ`: the world point at height `z` under a screen point,
/// when the ray reaches it. As in the reference, an `OutsideLine` result still
/// gives the point (the plane lies beyond the ray's end or behind the camera).
pub fn screen_to_world_at_z(
    camera: &Camera,
    screen: (i32, i32),
    origin: (i32, i32),
    size: (i32, i32),
    z: Real,
) -> (Intersection, Option<Vec3>) {
    let (start, end) = camera.pick_ray(screen, origin, size);
    let (kind, t) = compute_intersection([0.0, 0.0, 1.0], z, start, end);
    if kind == Intersection::NoIntersection {
        return (kind, None);
    }
    let p = [
        start[0] + (end[0] - start[0]) * t,
        start[1] + (end[1] - start[1]) * t,
        z,
    ];
    (kind, Some(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Real, b: Real) -> bool {
        (a - b).abs() < 1e-2
    }

    fn cam() -> Camera {
        // Above and south of the target, looking north-down.
        Camera::new(
            [100.0, -300.0, 400.0],
            [100.0, 100.0, 0.0],
            0.9,
            1.25,
            2000.0,
        )
    }

    #[test]
    fn the_look_at_transform_is_a_rotation_facing_the_target() {
        let c = cam();
        let m = c.transform;
        // The camera looks down its -Z axis.
        let look = [-m[0][2], -m[1][2], -m[2][2]];
        let to = sub([100.0, 100.0, 0.0], c.position());
        let n = gm_sqrtf(dot(to, to));
        for i in 0..3 {
            assert!(near(look[i], to[i] / n), "{i}: {look:?}");
        }
        for r in 0..3 {
            let len = m[r][0] * m[r][0] + m[r][1] * m[r][1] + m[r][2] * m[r][2];
            assert!(near(len, 1.0));
        }
    }

    #[test]
    fn the_screen_centre_picks_the_target_on_its_plane() {
        let c = cam();
        let (kind, p) = screen_to_world_at_z(&c, (400, 300), (0, 0), (800, 600), 0.0);
        assert_eq!(kind, Intersection::InsideSegment);
        let p = p.unwrap();
        assert!(
            near(p[0], 100.0) && near(p[1], 100.0) && p[2] == 0.0,
            "{p:?}"
        );
    }

    #[test]
    fn left_and_right_picks_mirror_about_the_view_axis() {
        let c = cam();
        let (_, l) = screen_to_world_at_z(&c, (100, 300), (0, 0), (800, 600), 0.0);
        let (_, r) = screen_to_world_at_z(&c, (700, 300), (0, 0), (800, 600), 0.0);
        let (l, r) = (l.unwrap(), r.unwrap());
        assert!(near(l[0] - 100.0, 100.0 - r[0]));
        assert!(near(l[1], r[1]));
        // Higher on screen is farther north.
        let (_, top) = screen_to_world_at_z(&c, (400, 100), (0, 0), (800, 600), 0.0);
        assert!(top.unwrap()[1] > 100.0);
    }

    #[test]
    fn a_ray_that_never_reaches_the_plane_is_reported() {
        let c = Camera::new([0.0, 0.0, 10.0], [100.0, 0.0, 10.0], 0.9, 1.0, 1000.0);
        let (kind, p) = screen_to_world_at_z(&c, (400, 300), (0, 0), (800, 600), 0.0);
        assert_eq!(kind, Intersection::NoIntersection);
        assert!(p.is_none());
    }

    #[test]
    fn pixels_map_to_the_logical_screen() {
        assert_eq!(pixel_to_logical(0, 0, 800, 600), (-1.0, 1.0));
        assert_eq!(pixel_to_logical(800, 600, 800, 600), (1.0, -1.0));
        assert_eq!(pixel_to_logical(400, 300, 800, 600), (0.0, 0.0));
    }
}
