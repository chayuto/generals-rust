//! The tactical view's state and the camera it makes (`View`, `W3DView`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/View.cpp` (`init`, `zoom`,
//! `setAngle`, `setPitch`, `setHeightAboveGround`) and
//! `vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/W3DView.cpp`
//! (`buildCameraPosition`, `scrollBy`, `getCameraOffsetZ`, `getDesiredZoom`).
//!
//! The view is the client's: scrolling, rotating and zooming it never reaches the simulation.
//! Not ported here: the scripted camera (waypoint paths, shake, letterbox, `useRealZoomCam`), the
//! camera area constraints and the clip above the terrain.

use zh_client_core::camera::{screen_to_world_at_z, Camera, Intersection};
use zh_client_core::look_at::ViewLocation;
use zh_common::math::{Coord2D, Coord3D};
use zh_common::types::Real;

/// `ViewDefaultPitchRadians`: the pitch the camera offset is laid out for (37.5 degrees).
const VIEW_DEFAULT_PITCH: Real = 37.5 * std::f32::consts::PI / 180.0;
/// `SCROLL_RESOLUTION` of `W3DView::scrollBy`.
const SCROLL_RESOLUTION: Real = 250.0;
/// The far clip of the tactical camera.
pub const FAR_CLIP: Real = 8000.0;

/// What `GlobalData` gives `View::init`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSettings {
    /// `m_cameraPitch` and `m_cameraYaw`, in degrees.
    pub pitch_degrees: Real,
    pub yaw_degrees: Real,
    /// `m_maxCameraHeight` and `m_minCameraHeight`.
    pub max_camera_height: Real,
    pub min_camera_height: Real,
}

impl Default for ViewSettings {
    /// Retail `GameData.ini`.
    fn default() -> Self {
        Self {
            pitch_degrees: 37.5,
            yaw_degrees: 0.0,
            max_camera_height: 310.0,
            min_camera_height: 120.0,
        }
    }
}

/// `View`: where the camera looks, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct TacticalView {
    /// `m_pos`: the ground point the camera looks at.
    pub pos: Coord3D,
    pub angle: Real,
    pub pitch: Real,
    pub default_angle: Real,
    pub default_pitch: Real,
    /// `m_heightAboveGround`.
    pub height_above_ground: Real,
    pub max_height: Real,
    pub min_height: Real,
    /// The view's size in pixels (`getWidth`, `getHeight`).
    pub width: i32,
    pub height: i32,
    /// `m_scrollAmount`.
    pub scroll_amount: Coord2D,
    pub default_height: Real,
}

fn normalize_angle(a: Real) -> Real {
    // `WWMath::Normalize_Angle`: into (-pi, pi].
    let pi = std::f32::consts::PI;
    let mut a = a;
    while a > pi {
        a -= 2.0 * pi;
    }
    while a <= -pi {
        a += 2.0 * pi;
    }
    a
}

impl TacticalView {
    /// A fresh view over `target`: `View::init`, at the default zoom (the same camera as
    /// `zh_render::default_view_camera`).
    pub fn new(settings: ViewSettings, width: i32, height: i32, target: Coord3D) -> Self {
        let aspect = width as Real / height.max(1) as Real;
        let aspect_scale = (1.0 + (aspect - 4.0 / 3.0)).abs();
        let angle = normalize_angle(settings.yaw_degrees.to_radians());
        let pitch = settings.pitch_degrees.to_radians();
        let default_height = settings.max_camera_height * aspect_scale;
        Self {
            pos: target,
            angle,
            pitch,
            default_angle: angle,
            default_pitch: pitch,
            height_above_ground: default_height,
            max_height: settings.max_camera_height,
            min_height: settings.min_camera_height,
            width,
            height,
            scroll_amount: Coord2D::new(0.0, 0.0),
            default_height,
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width.max(1);
        self.height = height.max(1);
    }

    /// `getCameraOffsetZ`.
    fn camera_offset_z(&self) -> Real {
        self.pos.z + self.max_height
    }

    /// `getZoom` as `getDesiredZoom` makes it: the camera height over its offset.
    pub fn zoom(&self) -> Real {
        (self.pos.z + self.height_above_ground) / self.camera_offset_z()
    }

    /// `View::setHeightAboveGround` with the zoom limit on.
    pub fn set_height_above_ground(&mut self, z: Real) {
        self.height_above_ground = z.clamp(self.min_height, self.max_height);
    }

    /// `View::zoom` (`userZoom`): the camera height changes by `height`.
    pub fn user_zoom(&mut self, height: Real) {
        self.set_height_above_ground(self.height_above_ground + height);
    }

    /// `View::setAngle`.
    pub fn set_angle(&mut self, radians: Real) {
        self.angle = normalize_angle(radians);
    }

    /// `View::setPitch`: clamped to 0.1..89.9 degrees.
    pub fn set_pitch(&mut self, radians: Real) {
        self.pitch = radians.clamp(0.1f32.to_radians(), 89.9f32.to_radians());
    }

    pub fn set_angle_to_default(&mut self) {
        self.angle = self.default_angle;
    }

    pub fn set_pitch_to_default(&mut self) {
        self.pitch = self.default_pitch;
    }

    pub fn set_zoom_to_default(&mut self) {
        self.height_above_ground = self.default_height;
    }

    /// `View::lookAt`.
    pub fn look_at(&mut self, pos: Coord3D) {
        self.pos.x = pos.x;
        self.pos.y = pos.y;
        self.pos.z = pos.z;
    }

    /// `getLocation`.
    pub fn location(&self) -> ViewLocation {
        ViewLocation {
            position: self.pos,
            angle: self.angle,
            pitch: self.pitch,
            zoom: self.zoom(),
        }
    }

    /// `View::setLocation`: position, angle, pitch, and the zoom as the height it implies.
    pub fn set_location(&mut self, l: &ViewLocation) {
        self.pos = l.position;
        self.set_angle(l.angle);
        self.set_pitch(l.pitch);
        self.height_above_ground = l.zoom * self.camera_offset_z() - self.pos.z;
    }

    /// `W3DView::buildCameraPosition`, then `buildCameraTransform` (look at): the camera.
    pub fn camera(&self) -> Camera {
        let zoom = self.zoom();
        let z = self.camera_offset_z() * zoom;
        let mut src = [0.0f32, -(z / VIEW_DEFAULT_PITCH.tan()), z];
        // `heightScale`, from the zoomed offset, applied after the rotations.
        let height_scale = 1.0 - self.pos.z / src[2];
        // Pitch about -X by `pitch - default pitch`, then about Z by the angle.
        let a = self.pitch - VIEW_DEFAULT_PITCH;
        let (y, h) = (
            src[1] * a.cos() + src[2] * a.sin(),
            -src[1] * a.sin() + src[2] * a.cos(),
        );
        src = [src[0], y, h];
        let (s, c) = (self.angle.sin(), self.angle.cos());
        let src = [
            (src[0] * c - src[1] * s) * height_scale + self.pos.x,
            (src[0] * s + src[1] * c) * height_scale + self.pos.y,
            src[2] * height_scale + self.pos.z,
        ];
        let aspect = self.width as Real / self.height.max(1) as Real;
        Camera::new(
            src,
            [self.pos.x, self.pos.y, self.pos.z],
            50.0f32.to_radians(),
            aspect,
            FAR_CLIP,
        )
    }

    /// `W3DView::scrollBy`: a scroll of `delta` (in the units of the translator) moves the look-at
    /// point over the ground, turned by the camera's rotation about Z.
    pub fn scroll_by(&mut self, delta: Coord2D) {
        if delta.x == 0.0 && delta.y == 0.0 {
            self.scroll_amount = Coord2D::new(0.0, 0.0);
            return;
        }
        self.scroll_amount = delta;
        let cam = self.camera();
        let range_x = cam.view_max[0] - cam.view_min[0];
        let range_y = cam.view_max[1] - cam.view_min[1];
        let dx = delta.x * SCROLL_RESOLUTION / self.width as Real * range_x;
        let dy = -(delta.y * SCROLL_RESOLUTION / self.height as Real) * range_y;
        let rot = cam.transform[1][0].atan2(cam.transform[0][0]);
        let (s, c) = (rot.sin(), rot.cos());
        self.pos.x += dx * c - dy * s;
        self.pos.y += dx * s + dy * c;
    }

    /// The ground point under a pixel, on the plane of the look-at point's height
    /// (`W3DView::screenToWorldAtZ`), or `None` when the ray misses it.
    pub fn screen_to_ground(&self, x: i32, y: i32, ground_z: Real) -> Option<Coord3D> {
        let cam = self.camera();
        let (kind, p) =
            screen_to_world_at_z(&cam, (x, y), (0, 0), (self.width, self.height), ground_z);
        match (kind, p) {
            (Intersection::InsideSegment, Some(p)) => Some(Coord3D::new(p[0], p[1], p[2])),
            _ => None,
        }
    }

    /// The pixel a world point lands on, or `None` behind the camera.
    pub fn world_to_screen(&self, p: Coord3D) -> Option<(i32, i32)> {
        let cam = self.camera();
        let t = &cam.transform;
        let d = [p.x - t[0][3], p.y - t[1][3], p.z - t[2][3]];
        // The camera looks down its own -Z.
        let (right, up, back) = (0..3).fold(([0.0; 3], [0.0; 3], [0.0; 3]), |mut acc, r| {
            acc.0[r] = t[r][0];
            acc.1[r] = t[r][1];
            acc.2[r] = t[r][2];
            acc
        });
        let dot = |a: [Real; 3]| a[0] * d[0] + a[1] * d[1] + a[2] * d[2];
        let depth = -dot(back);
        if depth <= 0.0 {
            return None;
        }
        let nx = dot(right) / depth / cam.view_max[0];
        let ny = dot(up) / depth / cam.view_max[1];
        Some((
            // A point close to the camera lands far off screen: keep it where arithmetic is safe.
            (((nx + 1.0) * 0.5 * self.width as Real).clamp(-1.0e6, 1.0e6)) as i32,
            (((1.0 - ny) * 0.5 * self.height as Real).clamp(-1.0e6, 1.0e6)) as i32,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_render::{default_view_camera, ViewDefaults};

    fn view() -> TacticalView {
        TacticalView::new(
            ViewSettings::default(),
            1280,
            720,
            Coord3D::new(500.0, 500.0, 0.0),
        )
    }

    #[test]
    fn a_new_view_has_the_camera_of_the_default_view() {
        let v = view();
        let reference = default_view_camera(
            [500.0, 500.0, 0.0],
            ViewDefaults {
                pitch_degrees: 37.5,
                yaw_degrees: 0.0,
                max_camera_height: 310.0,
            },
            1280.0 / 720.0,
            FAR_CLIP,
        );
        let (a, b) = (v.camera().position(), reference.position());
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 0.05, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn the_look_at_point_is_the_screen_centre_and_a_pixel_round_trips() {
        let v = view();
        let (x, y) = v.world_to_screen(v.pos).unwrap();
        assert!((x - 640).abs() <= 1 && (y - 360).abs() <= 1, "{x},{y}");
        let g = v.screen_to_ground(900, 200, 0.0).unwrap();
        let back = v.world_to_screen(g).unwrap();
        assert!(
            (back.0 - 900).abs() <= 1 && (back.1 - 200).abs() <= 1,
            "{back:?}"
        );
    }

    #[test]
    fn zoom_is_limited_to_the_camera_heights() {
        let mut v = view();
        v.user_zoom(-10_000.0);
        assert_eq!(v.height_above_ground, 120.0);
        v.user_zoom(10_000.0);
        assert_eq!(v.height_above_ground, 310.0);
        assert!((v.zoom() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn scrolling_right_moves_the_look_at_point_east_and_down_moves_it_south() {
        let mut v = view();
        v.scroll_by(Coord2D::new(10.0, 0.0));
        assert!(
            v.pos.x > 500.0 && (v.pos.y - 500.0).abs() < 1e-3,
            "{:?}",
            v.pos
        );
        let mut v = view();
        v.scroll_by(Coord2D::new(0.0, 10.0));
        assert!(v.pos.y < 500.0, "{:?}", v.pos);
    }

    #[test]
    fn rotating_turns_which_way_a_scroll_goes() {
        let mut v = view();
        v.set_angle(std::f32::consts::FRAC_PI_2);
        v.scroll_by(Coord2D::new(10.0, 0.0));
        // A quarter turn: the screen's right is along the map's y axis, not its x axis.
        assert!(
            (v.pos.x - 500.0).abs() < 1.0 && (v.pos.y - 500.0).abs() > 1.0,
            "{:?}",
            v.pos
        );
    }
}
