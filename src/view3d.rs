// Milestone 8: the 3D view, drawn as SVG by Rust (no WebGL, no JavaScript).
//
// Three steps turn the model's 3D corner points into a picture:
//   1. Turn the world to the chosen view (one of four corners of the site) and
//      tilt it 30° so we look down on it: every 3D point becomes a 2D point on
//      the screen plus a depth (how far from the eye).
//   2. Keep only the faces that point towards the eye (back-face culling).
//   3. Draw far things first and near things last, so near faces cover far ones
//      (the painter's algorithm): block by block, the block's core, then its panels.
//
// Each panel is a link to its item page and has a tooltip, like the other charts.

use std::collections::BTreeMap;

use crate::chart::esc;
use crate::ifc::{cross, dot, Element, V3};

/// How one element is drawn: CSS class (its colour), tooltip and link.
pub struct Look {
    pub class: &'static str,
    pub tip: String,
    pub href: Option<String>,
}

/// The four views: (name, angle of the turn in degrees).
pub const VIEWS: [(&str, f64); 4] = [("South-west", 35.0), ("South-east", -35.0), ("North-east", -145.0), ("North-west", 145.0)];
const TILT_DEG: f64 = 30.0;
const WIDTH: f64 = 1300.0;
const MAX_HEIGHT: f64 = 560.0;
const MARGIN: f64 = 16.0;
const LABEL_SPACE: f64 = 28.0;

/// The camera for one view: screen right, screen up and the looking direction, in world axes.
struct Camera {
    right: V3,
    up: V3,
    look: V3,
}

impl Camera {
    fn new(view: usize) -> Camera {
        let t = VIEWS[view % VIEWS.len()].1.to_radians();
        let p = TILT_DEG.to_radians();
        let ahead = [t.sin(), t.cos(), 0.0]; // horizontal direction we look in
        Camera {
            right: [t.cos(), -t.sin(), 0.0],
            up: [ahead[0] * p.sin(), ahead[1] * p.sin(), p.cos()],
            look: [ahead[0] * p.cos(), ahead[1] * p.cos(), -p.sin()],
        }
    }
    /// (screen x, screen y going up, depth: bigger = further away)
    fn project(&self, p: V3) -> (f64, f64, f64) {
        (dot(p, self.right), dot(p, self.up), dot(p, self.look))
    }
}

/// The six faces of a box, as corner numbers (0-3 bottom, 4-7 top).
const FACES: [[usize; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];

fn centre(points: &[V3]) -> V3 {
    let n = points.len() as f64;
    let s = points.iter().fold([0.0; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
    [s[0] / n, s[1] / n, s[2] / n]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// A face's outward direction: the polygon's normal, turned to point away from the box centre.
fn outward(face: &[V3; 4], box_centre: V3) -> V3 {
    let n = cross(sub(face[1], face[0]), sub(face[2], face[0]));
    if dot(n, sub(centre(face), box_centre)) < 0.0 { [-n[0], -n[1], -n[2]] } else { n }
}

/// A face ready to draw.
struct Face {
    pts: Vec<(f64, f64)>,
    depth: f64,
    class: &'static str,
}

/// The faces of one box that the eye can see. With `skip_inner`, faces turned
/// towards the building centre are left out too (the inside of a façade panel,
/// which the core hides anyway).
fn visible_faces(b: &[V3; 8], cam: &Camera, building_centre: V3, skip_inner: bool, shade: bool) -> Vec<Face> {
    let bc = centre(b);
    let mut out = Vec::new();
    for f in FACES {
        let quad = [b[f[0]], b[f[1]], b[f[2]], b[f[3]]];
        let n = outward(&quad, bc);
        if dot(n, cam.look) >= -1e-9 {
            continue; // facing away from the eye
        }
        let c = centre(&quad);
        let towards_middle = n[0] * (c[0] - building_centre[0]) + n[1] * (c[1] - building_centre[1]);
        if skip_inner && towards_middle < -1e-9 {
            continue;
        }
        let horizontal = n[2].abs() < 0.5 * (n[0].abs() + n[1].abs());
        let class = match (shade, horizontal) {
            (_, false) => "fz",                                  // top faces
            (true, true) if n[0].abs() > n[1].abs() => "fx",     // east/west faces a little darker
            _ => "fy",
        };
        out.push(Face {
            pts: quad.iter().map(|p| { let (x, y, _) = cam.project(*p); (x, y) }).collect(),
            depth: cam.project(c).2,
            class,
        });
    }
    out.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    out
}

/// The smallest box around a set of boxes: (min corner, max corner).
fn bounds<'a>(boxes: impl Iterator<Item = &'a [V3; 8]>) -> (V3, V3) {
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for b in boxes {
        for p in b {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    (lo, hi)
}

fn cuboid(lo: V3, hi: V3) -> [V3; 8] {
    [
        [lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]],
    ]
}

/// Draw the model. `look` says how each element is coloured; `inset` is how far
/// inside the outer faces the grey core of each building sits (the panel thickness).
pub fn model_svg(elements: &[Element], look: &dyn Fn(&Element) -> Look, view: usize, inset: f64) -> String {
    if elements.is_empty() {
        return "<p>The model has no elements to draw.</p>".into();
    }
    let cam = Camera::new(view);

    // group by building; each building gets a core box
    let mut buildings: BTreeMap<&str, Vec<&Element>> = BTreeMap::new();
    for e in elements {
        buildings.entry(e.building.as_str()).or_default().push(e);
    }
    struct Part<'a> {
        name: &'a str,
        depth: f64,
        top: V3,
        core: Vec<Face>,
        items: Vec<(f64, &'a Element, Vec<Face>)>,
    }
    let mut parts = Vec::new();
    for (name, list) in &buildings {
        let (lo, hi) = bounds(list.iter().flat_map(|e| e.boxes.iter()));
        let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let core_box = cuboid([lo[0] + inset, lo[1] + inset, lo[2]], [hi[0] - inset, hi[1] - inset, hi[2]]);
        let core = visible_faces(&core_box, &cam, mid, false, true)
            .into_iter()
            .map(|mut f| {
                f.class = match f.class { "fz" => "core-z", "fx" => "core-x", _ => "core-y" };
                f
            })
            .collect();
        let mut items: Vec<(f64, &Element, Vec<Face>)> = list
            .iter()
            .map(|e| {
                // the SVG views draw each panel as its outline box; the parts (frame, glass) are for the 3D viewer
                let (elo, ehi) = bounds(e.boxes.iter());
                let outline = [cuboid(elo, ehi)];
                let faces: Vec<Face> = outline.iter().flat_map(|b| visible_faces(b, &cam, mid, true, true)).collect();
                let all: Vec<V3> = outline.iter().flat_map(|b| b.iter().copied()).collect();
                (cam.project(centre(&all)).2, *e, faces)
            })
            .collect();
        items.sort_by(|a, b| b.0.total_cmp(&a.0));
        parts.push(Part { name, depth: cam.project(mid).2, top: [mid[0], mid[1], hi[2]], core, items });
    }
    parts.sort_by(|a, b| b.depth.total_cmp(&a.depth));

    // fit everything into the picture
    let mut xs = (f64::MAX, f64::MIN);
    let mut ys = (f64::MAX, f64::MIN);
    for p in &parts {
        for f in p.core.iter().chain(p.items.iter().flat_map(|i| i.2.iter())) {
            for &(x, y) in &f.pts {
                xs = (xs.0.min(x), xs.1.max(x));
                ys = (ys.0.min(y), ys.1.max(y));
            }
        }
    }
    let span_x = (xs.1 - xs.0).max(1e-6);
    let span_y = (ys.1 - ys.0).max(1e-6);
    let k = ((WIDTH - 2.0 * MARGIN) / span_x).min((MAX_HEIGHT - 2.0 * MARGIN - LABEL_SPACE) / span_y);
    let height = span_y * k + 2.0 * MARGIN + LABEL_SPACE;
    let off_x = (WIDTH - span_x * k) / 2.0;
    // screen y grows downwards, so flip "up"
    let to_px = |(x, y): (f64, f64)| (off_x + (x - xs.0) * k, MARGIN + LABEL_SPACE + (ys.1 - y) * k);
    let poly = |f: &Face| {
        let pts: Vec<String> = f.pts.iter().map(|&p| { let (x, y) = to_px(p); format!("{x:.1},{y:.1}") }).collect();
        format!("<polygon class=\"{}\" points=\"{}\"/>", f.class, pts.join(" "))
    };

    let mut s = format!(
        "<svg class=\"m3\" viewBox=\"0 0 {WIDTH} {height:.0}\" role=\"img\" aria-label=\"3D view of the model from the {}\">",
        VIEWS[view % VIEWS.len()].0.to_lowercase()
    );
    for p in &parts {
        s += "<g class=\"core\">";
        for f in &p.core {
            s += &poly(f);
        }
        s += "</g>";
        for (_, e, faces) in &p.items {
            let l = look(e);
            let mut g = format!("<g class=\"pnl {}\"><title>{}</title>", l.class, esc(&l.tip));
            for f in faces {
                g += &poly(f);
            }
            g += "</g>";
            s += &match &l.href {
                Some(h) => format!("<a href=\"{}\">{g}</a>", esc(h)),
                None => g,
            };
        }
        // the building's name just above its highest point on screen (direct label, text colour)
        let (x, _, _) = cam.project(p.top);
        let highest = p.core.iter().chain(p.items.iter().flat_map(|i| i.2.iter()))
            .flat_map(|f| f.pts.iter().map(|q| q.1)).fold(f64::MIN, f64::max);
        let (px, py) = to_px((x, highest));
        s += &format!("<text class=\"val\" x=\"{px:.1}\" y=\"{:.1}\" text-anchor=\"middle\">{}</text>", py - 8.0, esc(p.name));
    }
    s + "</svg>"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(name: &str, building: &str, lo: V3, hi: V3) -> Element {
        Element {
            kind: "IFCPLATE".into(),
            guid: String::new(),
            name: name.into(),
            building: building.into(),
            storey: String::new(),
            boxes: vec![cuboid(lo, hi)],
            glass: vec![false],
            mesh: None,
            props: vec![],
        }
    }

    fn plain(e: &Element) -> Look {
        Look { class: "seg-1", tip: e.name.clone(), href: Some(format!("/item?id={}", e.name)) }
    }

    #[test]
    fn a_box_shows_three_faces_from_above_a_corner() {
        let b = cuboid([0.0; 3], [1.0, 1.0, 1.0]);
        for v in 0..4 {
            let faces = visible_faces(&b, &Camera::new(v), [0.5, 0.5, 0.5], false, true);
            assert_eq!(faces.len(), 3, "view {v}");
            assert_eq!(faces.iter().filter(|f| f.class == "fz").count(), 1, "the top is always seen");
        }
    }

    #[test]
    fn the_south_west_view_sees_the_south_and_west_sides() {
        let cam = Camera::new(0);
        // looking north-east: depth grows towards the north and the east
        assert!(cam.project([0.0, 10.0, 0.0]).2 > cam.project([0.0, 0.0, 0.0]).2);
        assert!(cam.project([10.0, 0.0, 0.0]).2 > cam.project([0.0, 0.0, 0.0]).2);
        // and higher points are higher on the screen
        assert!(cam.project([0.0, 0.0, 5.0]).1 > cam.project([0.0, 0.0, 0.0]).1);
    }

    #[test]
    fn inner_faces_of_a_panel_are_left_out() {
        // a thin panel on the north side of a building, seen from the south-west:
        // its outer face points away from the eye and its inner face points at the centre
        let panel = cuboid([0.0, 8.85, 0.0], [3.0, 9.0, 3.0]);
        let faces = visible_faces(&panel, &Camera::new(0), [7.5, 4.5, 1.5], true, true);
        assert!(faces.iter().all(|f| f.class != "fy"), "neither big face is drawn");
    }

    #[test]
    fn far_buildings_are_drawn_before_near_ones() {
        let els = vec![
            element("near", "Block A", [0.0, 0.0, 0.0], [2.0, 0.2, 3.0]),
            element("far", "Block B", [30.0, 0.0, 0.0], [32.0, 0.2, 3.0]),
        ];
        let svg = model_svg(&els, &plain, 0, 0.15);
        let (near, far) = (svg.find("<title>near").unwrap(), svg.find("<title>far").unwrap());
        assert!(far < near, "seen from the south-west, block B (east) is further away");
        assert!(svg.contains("href=\"/item?id=near\""));
        assert!(svg.contains(">Block A</text>") && svg.contains(">Block B</text>"));
        // from the north-east it is the other way round
        let svg = model_svg(&els, &plain, 2, 0.15);
        assert!(svg.find("<title>near").unwrap() < svg.find("<title>far").unwrap());
    }
}
