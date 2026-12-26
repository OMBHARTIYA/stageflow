// The 3D maths of the viewer: vectors, 4x4 matrices, the orbit camera and
// "which box does this mouse ray hit". No browser code here, so it is tested
// with plain `cargo test -p viewer`.

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub fn norm(a: V3) -> V3 {
    let l = length(a);
    if l < 1e-12 { a } else { scale(a, 1.0 / l) }
}

/// A 4x4 matrix in the column order WebGL expects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub fn mul(&self, b: &Mat4) -> Mat4 {
        let a = &self.0;
        let mut o = [0.0; 16];
        for c in 0..4 {
            for r in 0..4 {
                o[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b.0[c * 4 + k]).sum();
            }
        }
        Mat4(o)
    }
    /// Where a point lands on screen: x and y from -1 to 1 (y up), inside the picture if |x|,|y| <= 1.
    pub fn project(&self, p: V3) -> (f32, f32) {
        let m = &self.0;
        let x = m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12];
        let y = m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13];
        let w = m[3] * p[0] + m[7] * p[1] + m[11] * p[2] + m[15];
        (x / w, y / w)
    }
    /// Like `project`, and also whether the point is in front of the camera.
    pub fn project_front(&self, p: V3) -> Option<(f32, f32)> {
        let m = &self.0;
        let w = m[3] * p[0] + m[7] * p[1] + m[11] * p[2] + m[15];
        (w > 1e-6).then(|| self.project(p))
    }
}

pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y / 2.0).tan();
    let nf = 1.0 / (near - far);
    Mat4([f / aspect, 0.0, 0.0, 0.0, 0.0, f, 0.0, 0.0, 0.0, 0.0, (far + near) * nf, -1.0, 0.0, 0.0, 2.0 * far * near * nf, 0.0])
}

pub fn ortho(half_w: f32, half_h: f32, near: f32, far: f32) -> Mat4 {
    Mat4([1.0 / half_w, 0.0, 0.0, 0.0, 0.0, 1.0 / half_h, 0.0, 0.0, 0.0, 0.0, -2.0 / (far - near), 0.0, 0.0, 0.0, -(far + near) / (far - near), 1.0])
}

pub fn look_at(eye: V3, target: V3, up: V3) -> Mat4 {
    let f = norm(sub(target, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    Mat4([s[0], u[0], -f[0], 0.0, s[1], u[1], -f[1], 0.0, s[2], u[2], -f[2], 0.0, -dot(s, eye), -dot(u, eye), dot(f, eye), 1.0])
}

/// An orbit camera, like the ones in model viewers: it always looks at `target`
/// from `dist` metres away; `yaw` turns around the vertical axis, `pitch` tilts down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub target: V3,
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub ortho: bool,
}

pub const FOV: f32 = 0.70; // about 40 degrees
pub const MAX_PITCH: f32 = 1.5620; // just under straight down (89.5°), so "up" stays defined

impl Camera {
    /// The direction the camera looks in (yaw 0 = looking north).
    pub fn forward(&self) -> V3 {
        [self.pitch.cos() * self.yaw.sin(), self.pitch.cos() * self.yaw.cos(), -self.pitch.sin()]
    }
    pub fn eye(&self) -> V3 {
        sub(self.target, scale(self.forward(), self.dist))
    }
    /// Screen right and screen up, in world directions.
    pub fn basis(&self) -> (V3, V3, V3) {
        let f = self.forward();
        let r = norm(cross(f, [0.0, 0.0, 1.0]));
        (r, cross(r, f), f)
    }
    /// Half the height of what is seen at the target's distance (for panning and orthographic views).
    pub fn half_height(&self) -> f32 {
        self.dist * (FOV / 2.0).tan()
    }
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let near = (self.dist * 0.01).max(0.05);
        let far = self.dist * 20.0 + 5000.0; // close to one building, the rest of a wide site still shows
        let proj = if self.ortho {
            let h = self.half_height();
            ortho(h * aspect, h, near, far)
        } else {
            perspective(FOV, aspect, near, far)
        };
        proj.mul(&look_at(self.eye(), self.target, [0.0, 0.0, 1.0]))
    }
    /// How many pixels a metre takes, one metre from the camera (without perspective:
    /// anywhere), in a picture this many pixels high.
    pub fn px_per_m(&self, height: f32) -> f32 {
        height / 2.0 / if self.ortho { self.half_height() } else { (FOV / 2.0).tan() }
    }
    /// The ray under the mouse: (start, direction). `x`, `y` from -1 to 1, y up.
    pub fn ray(&self, x: f32, y: f32, aspect: f32) -> (V3, V3) {
        let (r, u, f) = self.basis();
        let h = self.half_height();
        if self.ortho {
            let o = add(add(self.eye(), scale(r, x * h * aspect)), scale(u, y * h));
            (o, f)
        } else {
            let t = (FOV / 2.0).tan();
            (self.eye(), norm(add(f, add(scale(r, x * t * aspect), scale(u, y * t)))))
        }
    }
    /// Turn around the target (dragging with the left button).
    pub fn orbit(&mut self, d_yaw: f32, d_pitch: f32) {
        self.yaw += d_yaw;
        self.pitch = (self.pitch + d_pitch).clamp(-0.35, MAX_PITCH);
    }
    /// Slide the target sideways and up/down by screen pixels (right-drag).
    pub fn pan(&mut self, dx_px: f32, dy_px: f32, height_px: f32) {
        let (r, u, _) = self.basis();
        let k = 2.0 * self.half_height() / height_px.max(1.0);
        self.target = add(self.target, add(scale(r, -dx_px * k), scale(u, dy_px * k)));
    }
    /// Zoom in (`k` below 1) or out, keeping the point `p` where it is in the picture: the
    /// camera moves towards what is under the mouse, and stops just before it. From then on
    /// it also turns around that depth, instead of a point that may hang in the air.
    pub fn zoom_at(&mut self, p: V3, k: f32, farthest: f32) {
        const NEAREST: f32 = 0.5;
        let f = self.forward();
        let depth = dot(sub(p, self.eye()), f);
        // the target slides along the line of sight to the depth of `p`: the picture stays the same
        if depth > 0.0 {
            self.target = add(self.target, scale(f, depth - self.dist));
            if !self.ortho {
                self.dist = depth;
            }
        }
        let now = self.dist * k;
        let now = if k < 1.0 { now.max(NEAREST.min(self.dist)) } else { now.min(farthest.max(self.dist)) };
        self.target = add(p, scale(sub(self.target, p), now / self.dist));
        self.dist = now;
    }
    /// Look at a box (min, max corner) so it fills most of the picture.
    /// Start from the sphere around the box, then move in until the box's
    /// corners reach about 90% of the picture's width or height.
    pub fn fit(&mut self, lo: V3, hi: V3, aspect: f32) {
        self.target = scale(add(lo, hi), 0.5);
        let radius = length(sub(hi, lo)) / 2.0;
        self.dist = (radius / (FOV / 2.0).sin()).max(2.0);
        let corners = [
            [lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]],
        ];
        for _ in 0..6 {
            let vp = self.view_proj(aspect);
            let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
            for &c in &corners {
                let (x, y) = vp.project(c);
                (a, b) = ([a[0].min(x), a[1].min(y)], [b[0].max(x), b[1].max(y)]);
            }
            let extent = (b[0] - a[0]).max(b[1] - a[1]) / 2.0;
            if extent <= 0.0 {
                break;
            }
            // near parts look bigger than far ones, so the box's middle is not the
            // picture's: slide until the empty space is the same on both sides
            let (r, u, _) = self.basis();
            let h = self.half_height();
            self.target = add(self.target, add(scale(r, (a[0] + b[0]) / 2.0 * h * aspect), scale(u, (a[1] + b[1]) / 2.0 * h)));
            self.dist = (self.dist * extent / 0.9).max(2.0);
        }
    }
}

/// How far along the ray it first meets the box, in front of the start.
pub fn ray_box(origin: V3, dir: V3, c: &[V3; 8]) -> Option<f32> {
    let (t_min, t_max) = ray_span(origin, dir, c)?;
    if t_max < 0.0 {
        None
    } else {
        Some(if t_min > 0.0 { t_min } else { t_max })
    }
}

/// Where along the ray it goes into the box (8 corners: 0-3 bottom, 4-7 top) and out of
/// it again. The box may be turned any way; its edges 0-1, 0-3 and 0-4 are its axes.
pub fn ray_span(origin: V3, dir: V3, c: &[V3; 8]) -> Option<(f32, f32)> {
    let mut t_min = f32::MIN;
    let mut t_max = f32::MAX;
    for edge in [sub(c[1], c[0]), sub(c[3], c[0]), sub(c[4], c[0])] {
        let len = length(edge);
        if len < 1e-9 {
            return None;
        }
        let axis = scale(edge, 1.0 / len);
        let o = dot(sub(origin, c[0]), axis);
        let d = dot(dir, axis);
        if d.abs() < 1e-9 {
            if o < 0.0 || o > len {
                return None;
            }
            continue;
        }
        let (a, b) = ((0.0 - o) / d, (len - o) / d);
        t_min = t_min.max(a.min(b));
        t_max = t_max.min(a.max(b));
    }
    (t_min <= t_max).then_some((t_min, t_max))
}

/// How far along the ray it meets the triangle (either side), or None (Möller–Trumbore).
pub fn ray_tri(origin: V3, dir: V3, a: V3, b: V3, c: V3) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(dir, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None; // the ray runs along the triangle's plane
    }
    let s = sub(origin, a);
    let u = dot(s, p) / det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(dir, q) / det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) / det;
    (t > 0.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_meets_a_triangle_from_either_side_and_misses_beside_it() {
        let (a, b, c) = ([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]);
        assert_eq!(ray_tri([0.5, 0.5, 5.0], [0.0, 0.0, -1.0], a, b, c), Some(5.0));
        assert_eq!(ray_tri([0.5, 0.5, -3.0], [0.0, 0.0, 1.0], a, b, c), Some(3.0));
        assert_eq!(ray_tri([1.5, 1.5, 5.0], [0.0, 0.0, -1.0], a, b, c), None);
        assert_eq!(ray_tri([0.5, 0.5, 5.0], [0.0, 0.0, 1.0], a, b, c), None, "behind the start");
    }

    fn cube(lo: V3, hi: V3) -> [V3; 8] {
        [
            [lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]],
        ]
    }

    #[test]
    fn the_target_lands_in_the_middle_of_the_picture() {
        for ortho in [false, true] {
            let cam = Camera { target: [10.0, 5.0, 3.0], yaw: 0.6, pitch: 0.5, dist: 40.0, ortho };
            let (x, y) = cam.view_proj(1.6).project(cam.target);
            assert!(x.abs() < 1e-4 && y.abs() < 1e-4, "{x} {y}");
            // a point above the target is higher on screen
            assert!(cam.view_proj(1.6).project([10.0, 5.0, 8.0]).1 > 0.0);
        }
    }

    #[test]
    fn the_middle_ray_hits_the_box_at_the_target() {
        let b = cube([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);
        let cam = Camera { target: [0.0; 3], yaw: 0.3, pitch: 0.4, dist: 20.0, ortho: false };
        let (o, d) = cam.ray(0.0, 0.0, 1.5);
        let t = ray_box(o, d, &b).unwrap();
        assert!(t > 18.0 && t < 20.0, "{t}");
        // a ray far to the side misses
        let (o, d) = cam.ray(0.9, 0.0, 1.5);
        assert!(ray_box(o, d, &b).is_none());
    }

    #[test]
    fn zooming_keeps_the_point_under_the_mouse_and_never_passes_it() {
        for ortho in [false, true] {
            // the target hangs in the air above a wide site; the mouse is on the ground, off to the side
            let start = Camera { target: [0.0, 0.0, 40.0], yaw: 0.6, pitch: 0.5, dist: 300.0, ortho };
            let p = [60.0, 20.0, 0.0];
            let (x, y) = start.view_proj(1.6).project(p);
            let mut cam = start;
            for step in 0..80 {
                cam.zoom_at(p, 0.8, 2000.0);
                let (a, b) = cam.view_proj(1.6).project_front(p).expect("still in front of the camera");
                assert!((a - x).abs() < 0.01 && (b - y).abs() < 0.01, "{ortho} step {step}: {a},{b} for {x},{y}");
            }
            assert!((cam.dist - 0.5).abs() < 1e-3, "{}", cam.dist);
            for _ in 0..80 {
                cam.zoom_at(p, 1.25, 2000.0);
            }
            assert!((cam.dist - 2000.0).abs() < 1.0, "{}", cam.dist);
        }
    }

    #[test]
    fn a_turned_box_is_hit_only_inside_its_own_shape() {
        // a thin panel turned 90°: runs along y, 0.2 thick in x
        let p = [[0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.2, 3.0, 0.0], [0.2, 0.0, 0.0],
                 [0.0, 0.0, 3.0], [0.0, 3.0, 3.0], [0.2, 3.0, 3.0], [0.2, 0.0, 3.0]];
        assert!(ray_box([-5.0, 1.5, 1.5], [1.0, 0.0, 0.0], &p).is_some());
        assert!(ray_box([-5.0, 4.0, 1.5], [1.0, 0.0, 0.0], &p).is_none());
    }

    #[test]
    fn fit_shows_the_whole_box_and_pitch_stays_in_range() {
        let mut cam = Camera { target: [0.0; 3], yaw: 0.0, pitch: 0.5, dist: 1.0, ortho: false };
        cam.fit([0.0, 0.0, 0.0], [60.0, 9.0, 30.0], 1.0);
        let vp = cam.view_proj(1.0);
        for p in cube([0.0, 0.0, 0.0], [60.0, 9.0, 30.0]) {
            let (x, y) = vp.project(p);
            assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "corner {p:?} at {x},{y}");
        }
        // and it is not tiny: some corner reaches past 70% of the picture
        assert!(cube([0.0, 0.0, 0.0], [60.0, 9.0, 30.0]).iter().any(|&p| { let (x, y) = vp.project(p); x.abs().max(y.abs()) > 0.7 }));
        cam.orbit(0.0, 10.0);
        assert_eq!(cam.pitch, MAX_PITCH);
    }
}
