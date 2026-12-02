//! The camera as a view-projection matrix, built from `zh_client_core::camera::Camera`.

use zh_client_core::camera::{Camera, Vec3};

/// The matrix taking world points to clip space (wgpu depth range 0..1), row-major `m[row][col]`.
///
/// The camera's transform rows are a `Matrix3D`: its columns are the camera's right, up and back
/// axes (a W3D camera looks down its own -Z). `near` is the near clip distance.
pub fn view_projection(camera: &Camera, near: f32) -> [[f32; 4]; 4] {
    let t = &camera.transform;
    let col = |c: usize| [t[0][c], t[1][c], t[2][c]];
    let (right, up, back) = (col(0), col(1), col(2));
    let pos = camera.position();
    let dot = |a: Vec3, b: Vec3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // World to view: rows are the axes, translation is -axis . position.
    let view = [
        [right[0], right[1], right[2], -dot(right, pos)],
        [up[0], up[1], up[2], -dot(up, pos)],
        [back[0], back[1], back[2], -dot(back, pos)],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let far = camera.far_clip;
    let a = -far / (far - near);
    let b = -far * near / (far - near);
    let proj = [
        [1.0 / camera.view_max[0], 0.0, 0.0, 0.0],
        [0.0, 1.0 / camera.view_max[1], 0.0, 0.0],
        [0.0, 0.0, a, b],
        [0.0, 0.0, -1.0, 0.0],
    ];
    let mut m = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            m[r][c] = (0..4).map(|k| proj[r][k] * view[k][c]).sum();
        }
    }
    m
}

/// The `GlobalData` values the default view reads (`CameraPitch`, `CameraYaw`,
/// `MaxCameraHeight`; retail `GameData.ini` and the `Default` block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewDefaults {
    /// Degrees; `View::init` makes `m_defaultPitch` of it.
    pub pitch_degrees: f32,
    pub yaw_degrees: f32,
    pub max_camera_height: f32,
}

/// `ViewDefaultPitchRadians`: the pitch the camera offset is laid out for.
const VIEW_DEFAULT_PITCH_DEGREES: f32 = 37.5;

/// The camera a freshly started tactical view has over `target` (`W3DView::buildCameraPosition`
/// at the default zoom, then `buildCameraTransform`; `W3DView::init`, `View::init`,
/// `setCameraHeightAboveGroundLimitsToDefault`).
///
/// The offset starts at `(0, -Z / tan(37.5 degrees), Z)` with `Z = target.z + MaxCameraHeight`, is
/// scaled by the zoom, pitched about -X by `pitch - 37.5 degrees` and turned about Z by the angle,
/// then scaled by `1 - target.z / Z`, and added to the target. The default zoom is the maximum:
/// `(target.z + MaxCameraHeight * aspectRatioScale) / Z`, where the aspect ratio scale is the
/// excess of the window's aspect over 4:3 added to one (or the shortfall taken from one). The
/// horizontal field of view is 50 degrees. No camera shake, no clamping to the map.
pub fn default_view_camera(
    target: Vec3,
    defaults: ViewDefaults,
    aspect: f32,
    far_clip: f32,
) -> Camera {
    let base_aspect = 4.0f32 / 3.0;
    let aspect_scale = (1.0 + (aspect - base_aspect)).abs();
    let z = target[2] + defaults.max_camera_height;
    let zoom = (target[2] + defaults.max_camera_height * aspect_scale) / z;
    let default_pitch = VIEW_DEFAULT_PITCH_DEGREES.to_radians();
    let (mut y, mut h) = (-(z / default_pitch.tan()), z);
    y *= zoom;
    h *= zoom;
    let x = 0.0f32;
    let height_scale = 1.0 - target[2] / h;
    // Pitch about -X.
    let a = defaults.pitch_degrees.to_radians() - default_pitch;
    let (y, h) = (y * a.cos() + h * a.sin(), -y * a.sin() + h * a.cos());
    // Turn about Z.
    let angle = defaults.yaw_degrees.to_radians();
    let (sx, sy) = (
        x * angle.cos() - y * angle.sin(),
        x * angle.sin() + y * angle.cos(),
    );
    let source = [
        target[0] + sx * height_scale,
        target[1] + sy * height_scale,
        target[2] + h * height_scale,
    ];
    Camera::new(source, target, 50.0f32.to_radians(), aspect, far_clip)
}

/// A stand-in for the game's default tactical view: looking north at `target` from the south,
/// 35 degrees down at `distance`, with a 50 degree horizontal field of view. Superseded by
/// [`default_view_camera`]; kept for the image regression's recorded scene.
pub fn default_tactical_camera(target: Vec3, distance: f32, aspect: f32, far_clip: f32) -> Camera {
    let pitch = 35.0f32.to_radians();
    let source = [
        target[0],
        target[1] - distance * pitch.cos(),
        target[2] + distance * pitch.sin(),
    ];
    Camera::new(source, target, 50.0f32.to_radians(), aspect, far_clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(m: &[[f32; 4]; 4], p: Vec3) -> [f32; 3] {
        let v = [p[0], p[1], p[2], 1.0];
        let o: Vec<f32> = (0..4)
            .map(|r| (0..4).map(|c| m[r][c] * v[c]).sum())
            .collect();
        [o[0] / o[3], o[1] / o[3], o[2] / o[3]]
    }

    #[test]
    fn the_target_projects_to_the_screen_centre_in_front_of_the_camera() {
        let cam = default_tactical_camera([100.0, 200.0, 0.0], 400.0, 1.5, 4000.0);
        let m = view_projection(&cam, 5.0);
        let c = project(&m, [100.0, 200.0, 0.0]);
        assert!(c[0].abs() < 1e-4 && c[1].abs() < 1e-4, "{c:?}");
        assert!(c[2] > 0.0 && c[2] < 1.0);
        // A point to the east lands right of centre, one to the north above it.
        assert!(project(&m, [160.0, 200.0, 0.0])[0] > 0.0);
        assert!(project(&m, [100.0, 260.0, 0.0])[1] > 0.0);
    }
}

#[cfg(test)]
mod default_view_tests {
    use super::*;

    const RETAIL: ViewDefaults = ViewDefaults {
        pitch_degrees: 37.5,
        yaw_degrees: 0.0,
        max_camera_height: 310.0,
    };

    #[test]
    fn the_default_view_looks_north_down_at_the_pitch_from_max_height() {
        // 4:3 and flat ground: zoom is 1 and the camera sits at (0, -Z / tan 37.5, Z).
        let cam = default_view_camera([100.0, 200.0, 0.0], RETAIL, 4.0 / 3.0, 5000.0);
        let p = cam.position();
        assert!((p[0] - 100.0).abs() < 1e-3);
        assert!((p[2] - 310.0).abs() < 1e-2, "{p:?}");
        let back = 200.0 - p[1];
        assert!((p[2] / back - 37.5f32.to_radians().tan()).abs() < 1e-4);
    }

    #[test]
    fn a_wider_window_raises_the_camera_and_a_steeper_pitch_moves_it_over_the_target() {
        let wide = default_view_camera([0.0, 0.0, 0.0], RETAIL, 16.0 / 9.0, 5000.0);
        let narrow = default_view_camera([0.0, 0.0, 0.0], RETAIL, 4.0 / 3.0, 5000.0);
        assert!(wide.position()[2] > narrow.position()[2]);
        let steep = ViewDefaults {
            pitch_degrees: 60.0,
            ..RETAIL
        };
        let s = default_view_camera([0.0, 0.0, 0.0], steep, 4.0 / 3.0, 5000.0);
        // The camera keeps its distance and rises over the target.
        let dist = |c: [f32; 3]| (c[1] * c[1] + c[2] * c[2]).sqrt();
        assert!((dist(s.position()) - dist(narrow.position())).abs() < 1e-2);
        assert!(s.position()[1].abs() < narrow.position()[1].abs());
    }
}
