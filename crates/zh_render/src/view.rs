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

/// A stand-in for the game's default tactical view: looking north at `target` from the south,
/// 35 degrees down at `distance`, with a 50 degree horizontal field of view. The exact
/// `W3DView` defaults (angle, pitch and zoom factors, `m_cameraOffset`) are a later slice.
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
