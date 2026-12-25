// Milestone 22: measuring between two points. The mouse snaps to the corners and
// edges of the part under it, as in a design tool, so a click gives the exact point
// and not one a few centimetres beside it.

use crate::math::{add, dot, length, scale, sub, Camera, V3};
use crate::scene::{Scene, State};

/// What the mouse has caught.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Snap {
    Corner,
    Edge,
    Face,
}

#[derive(Debug, Clone, Default)]
pub struct Measure {
    pub on: bool,
    /// The first point of the measure being taken.
    pub first: Option<V3>,
    pub hover: Option<(V3, Snap)>,
    pub done: Vec<(V3, V3)>,
}

impl Measure {
    /// A click on a point: the first one starts a measure, the second finishes it.
    pub fn click(&mut self, p: V3) {
        match self.first.take() {
            None => self.first = Some(p),
            Some(a) if length(sub(p, a)) > 1e-4 => self.done.push((a, p)),
            Some(a) => self.first = Some(a), // the same point twice is no distance
        }
    }

    /// The measure to spell out: the one being taken, or else the last one.
    pub fn shown(&self) -> Option<(V3, V3)> {
        match (self.first, self.hover) {
            (Some(a), Some((b, _))) => Some((a, b)),
            (Some(_), None) => None,
            _ => self.done.last().copied(),
        }
    }
}

/// The point under the mouse (`x`, `y` in pixels of a `w` by `h` picture): a corner within
/// 11 pixels, else an edge within 7, else the face itself.
pub fn snap(sc: &Scene, s: &State, cam: &Camera, (w, h): (f32, f32), (x, y): (f32, f32)) -> Option<(V3, Snap)> {
    let aspect = w / h;
    let hit = |x: f32, y: f32| {
        let (o, d) = cam.ray(2.0 * x / w - 1.0, 1.0 - 2.0 * y / h, aspect);
        sc.hit(s, o, d, true).map(|(t, i)| (o, d, t, i))
    };
    // just outside a part its corner should still be caught
    let near = [(0.0f32, 0.0f32), (5.0, 0.0), (-5.0, 0.0), (0.0, 5.0), (0.0, -5.0), (5.0, 5.0), (-5.0, 5.0), (5.0, -5.0), (-5.0, -5.0)];
    let (o, d, t, i) = near.iter().find_map(|(dx, dy)| hit(x + dx, y + dy))?;
    let vp = cam.view_proj(aspect);
    let away = |p: V3| vp.project_front(p).map(|(px, py)| (((px + 1.0) / 2.0 * w - x).powi(2) + ((1.0 - py) / 2.0 * h - y).powi(2)).sqrt());
    // of two equally near points the one at the front, not the one on the far side of the panel
    let behind = |p: V3| 6.0 * (dot(sub(p, o), d) - t).max(0.0);
    let shown = |p: V3| s.clip.is_none_or(|[lo, hi]| (0..3).all(|k| p[k] >= lo[k] - 0.002 && p[k] <= hi[k] + 0.002));
    let (mut corner, mut edge): (Option<(f32, V3)>, Option<(f32, V3)>) = (None, None);
    let keep = |best: &mut Option<(f32, V3)>, p: V3, reach: f32| {
        if let Some(px) = away(p).filter(|px| *px <= reach && shown(p)) {
            let score = px + behind(p);
            if best.is_none_or(|(b, _)| score < b) {
                *best = Some((score, p));
            }
        }
    };
    for (a, b) in sc.edges_of(i) {
        keep(&mut corner, a, 11.0);
        keep(&mut corner, b, 11.0);
        keep(&mut edge, nearest_on(a, b, o, d), 7.0);
    }
    if let Some((_, p)) = corner {
        return Some((p, Snap::Corner));
    }
    if let Some((_, p)) = edge {
        return Some((p, Snap::Edge));
    }
    Some((add(o, scale(d, t)), Snap::Face))
}

/// The point of the edge a-b that is nearest to a ray.
fn nearest_on(a: V3, b: V3, o: V3, d: V3) -> V3 {
    let (e, r) = (sub(b, a), sub(a, o));
    let (ee, ed, dd) = (dot(e, e), dot(e, d), dot(d, d));
    let det = ee * dd - ed * ed;
    if det.abs() < 1e-9 {
        return a;
    }
    let k = (ed * dot(d, r) - dd * dot(e, r)) / det;
    add(a, scale(e, k.clamp(0.0, 1.0)))
}

/// Metres to the millimetre.
fn metres(v: f32) -> String {
    format!("{:.3} m", v + 0.0)
}

/// The panel's text: what to do next, or the distance and its three directions.
pub fn readout(m: &Measure) -> String {
    let hint = match (m.first.is_some(), m.done.is_empty()) {
        (true, _) => "Click the second point.",
        (false, true) => "Click the first point. The mouse catches corners and edges.",
        (false, false) => "Click to start another one.",
    };
    let mut h = String::new();
    if let Some((a, b)) = m.shown() {
        let d = sub(b, a);
        h += &format!("<p class=\"v3dist\">{}</p><table>", metres(length(d)));
        for (what, v) in [("West – East", d[0]), ("South – North", d[1]), ("Height", d[2])] {
            h += &format!("<tr><th>{what}</th><td>{}</td></tr>", metres(v.abs()));
        }
        h += "</table>";
    }
    h + &format!("<p class=\"cs\">{hint}</p>")
}

/// The lines, end points and distances over the picture, as the inside of an <svg>.
/// `at`: where a point is on the picture, in pixels, if it is in front of the camera.
pub fn overlay(m: &Measure, at: impl Fn(V3) -> Option<(f32, f32)>) -> String {
    let mut h = String::new();
    let mut line = |a: V3, b: V3, class: &str| {
        let (Some(p), Some(q)) = (at(a), at(b)) else { return };
        h += &format!("<line class=\"halo\" x1=\"{0:.1}\" y1=\"{1:.1}\" x2=\"{2:.1}\" y2=\"{3:.1}\"/><line class=\"{class}\" x1=\"{0:.1}\" y1=\"{1:.1}\" x2=\"{2:.1}\" y2=\"{3:.1}\"/>", p.0, p.1, q.0, q.1);
        for (x, y) in [p, q] {
            h += &format!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"4\"/>");
        }
        h += &format!("<text x=\"{:.1}\" y=\"{:.1}\">{}</text>", (p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0 - 9.0, metres(length(sub(b, a))));
    };
    for &(a, b) in &m.done {
        line(a, b, "ml");
    }
    if let (Some(a), Some((b, _))) = (m.first, m.hover) {
        line(a, b, "ml now");
    }
    if let Some((x, y)) = m.first.filter(|_| m.hover.is_none()).and_then(&at) {
        h += &format!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"4\"/>");
    }
    // a square on a corner, a diamond on an edge, a ring on a face
    if let Some(((x, y), kind)) = m.hover.and_then(|(p, k)| Some((at(p)?, k))) {
        h += &match kind {
            Snap::Corner => format!("<rect class=\"catch\" x=\"{:.1}\" y=\"{:.1}\" width=\"13\" height=\"13\"/>", x - 6.5, y - 6.5),
            Snap::Edge => format!("<path class=\"catch\" d=\"M{x:.1} {:.1}l8 8-8 8-8-8z\"/>", y - 8.0),
            Snap::Face => format!("<circle class=\"catch\" cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"5\"/>"),
        };
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cuboid, Data, El};

    fn wall() -> Scene {
        let e = El {
            id: "1".into(), name: "P1".into(), building: "A".into(), storey: String::new(), group: 2, stage: "Fitted".into(),
            href: None, props: vec![], boxes: vec![cuboid([0.0, 0.0, 0.0], [3.0, 0.2, 3.4])], glass: vec![], tris: vec![], glass_from: 0, edges: vec![],
        };
        Scene::new(Data { elements: vec![e], select: None, inset: 0.0, colour_by: None, stages: vec![] })
    }
    const SIZE: (f32, f32) = (1200.0, 800.0);
    fn cam() -> Camera {
        Camera { target: [1.5, 0.0, 1.7], yaw: 0.0, pitch: 0.2, dist: 10.0, ortho: false }
    }
    fn pixel(p: V3) -> (f32, f32) {
        let (x, y) = cam().view_proj(1.5).project(p);
        ((x + 1.0) / 2.0 * SIZE.0, (1.0 - y) / 2.0 * SIZE.1)
    }

    #[test]
    fn the_mouse_catches_a_corner_then_an_edge_then_the_face() {
        let sc = wall();
        let s = sc.initial_state();
        let at = |p: V3, dx: f32, dy: f32| { let (x, y) = pixel(p); snap(&sc, &s, &cam(), SIZE, (x + dx, y + dy)) };
        // a few pixels outside the front corner, it is still caught, and it is the front one
        let (p, k) = at([3.0, 0.0, 0.0], 3.0, 2.0).unwrap();
        assert_eq!((p, k), ([3.0, 0.0, 0.0], Snap::Corner));
        let (p, k) = at([3.0, 0.0, 1.7], -3.0, 0.0).unwrap();
        assert!(k == Snap::Edge && (p[0] - 3.0).abs() < 1e-4 && (p[2] - 1.7).abs() < 0.05, "{p:?} {k:?}");
        let (p, k) = at([1.5, 0.0, 1.7], 0.0, 0.0).unwrap();
        assert!(k == Snap::Face && p[1].abs() < 1e-3, "{p:?} {k:?}");
        assert!(at([9.0, 0.0, 1.7], 0.0, 0.0).is_none());
    }

    #[test]
    fn two_clicks_make_a_measure_with_its_three_directions() {
        let mut m = Measure { on: true, ..Measure::default() };
        assert!(readout(&m).contains("first point"));
        m.click([0.0, 0.0, 0.0]);
        m.click([0.0, 0.0, 0.0]);
        assert!(m.done.is_empty() && m.first.is_some(), "the same point twice is no distance");
        m.click([3.0, 0.0, -4.0]);
        assert_eq!(m.done.len(), 1);
        let h = readout(&m);
        assert!(h.contains("5.000 m") && h.contains("3.000 m") && h.contains("0.000 m") && h.contains("4.000 m") && !h.contains('-'), "{h}");
        let svg = overlay(&m, |p| Some((p[0], p[2])));
        assert!(svg.contains("5.000 m") && svg.matches("<circle").count() == 2);
        assert!(overlay(&m, |_| None).is_empty(), "behind the camera nothing is drawn");
    }
}
