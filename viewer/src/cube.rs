// The view cube in the corner of the viewer, like the one in BIM model viewers:
// a small cube that turns with the camera; clicking a face looks from that side.
//
// The faces are plain HTML squares. For each face this works out a CSS
// `matrix3d` that puts the square where the camera would see that side of a
// cube, and whether it faces the camera at all (faces turned away are hidden,
// so no depth sorting is needed for a box).

use crate::math::{dot, Camera, V3};

pub struct Face {
    /// The toolbar command clicking it runs ("top", "south", ...).
    pub cmd: &'static str,
    pub label: &'static str,
    /// Outward direction, then the face's own right and up directions (world axes, z up).
    pub normal: V3,
    pub right: V3,
    pub up: V3,
}

pub const FACES: [Face; 5] = [
    Face { cmd: "top", label: "TOP", normal: [0.0, 0.0, 1.0], right: [1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0] },
    Face { cmd: "south", label: "S", normal: [0.0, -1.0, 0.0], right: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] },
    Face { cmd: "north", label: "N", normal: [0.0, 1.0, 0.0], right: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] },
    Face { cmd: "east", label: "E", normal: [1.0, 0.0, 0.0], right: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] },
    Face { cmd: "west", label: "W", normal: [-1.0, 0.0, 0.0], right: [0.0, -1.0, 0.0], up: [0.0, 0.0, 1.0] },
];

/// The CSS transform for one face of a cube `size` pixels wide, and whether it is
/// visible. CSS has x to the right, y down and z towards the viewer, so a world
/// direction v lands at (v·right, -(v·up), -(v·forward)) of the camera.
pub fn face_transform(cam: &Camera, face: &Face, size: f32) -> (String, bool) {
    let (r, u, f) = cam.basis();
    let to_css = |v: V3| [dot(v, r), -dot(v, u), -dot(v, f)];
    let x = to_css(face.right);
    let y = to_css([-face.up[0], -face.up[1], -face.up[2]]); // a div's y runs down
    let z = to_css(face.normal);
    let h = size / 2.0;
    // CSS matrix3d lists the matrix column by column.
    let m = [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, z[0] * h, z[1] * h, z[2] * h, 1.0];
    let text: Vec<String> = m.iter().map(|v| format!("{v:.4}")).collect();
    (format!("matrix3d({})", text.join(",")), z[2] > 0.02)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(yaw: f32, pitch: f32) -> Camera {
        Camera { target: [0.0; 3], yaw, pitch, dist: 10.0, ortho: false }
    }

    fn visible(c: &Camera) -> Vec<&'static str> {
        FACES.iter().filter(|f| face_transform(c, f, 60.0).1).map(|f| f.label).collect()
    }

    #[test]
    fn from_the_south_west_above_you_see_top_south_and_west() {
        // yaw 35° looks north-east, so the camera stands south-west
        assert_eq!(visible(&cam(35f32.to_radians(), 0.5)), vec!["TOP", "S", "W"]);
        // looking straight from the south, level: only the south face
        assert_eq!(visible(&cam(0.0, 0.0)), vec!["S"]);
        // from above: only the top
        assert_eq!(visible(&cam(0.0, crate::math::MAX_PITCH)), vec!["TOP"]);
    }

    #[test]
    fn the_south_face_reads_the_right_way_up_from_the_south() {
        let (m, _) = face_transform(&cam(0.0, 0.0), &FACES[1], 60.0);
        let v: Vec<f32> = m.trim_start_matches("matrix3d(").trim_end_matches(')').split(',').map(|x| x.parse().unwrap()).collect();
        // its x runs to screen right, its y down the screen, and it sits 30 px towards the viewer
        assert!((v[0] - 1.0).abs() < 1e-3 && v[1].abs() < 1e-3, "{m}");
        assert!((v[5] - 1.0).abs() < 1e-3 && v[4].abs() < 1e-3, "{m}");
        assert!((v[14] - 30.0).abs() < 1e-2, "{m}");
    }
}
