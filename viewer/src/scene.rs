// The model the viewer shows and what is switched on: which elements are hidden,
// which levels are cut away, what is selected, what they are coloured by and how
// they are drawn. `mesh` turns it into the triangles and lines WebGL draws.
// No browser code here either.

use std::collections::HashSet;
use std::rc::Rc;

use serde::Deserialize;

use crate::math::{add, cross, dot, scale, sub, V3};

/// The data the dashboard sends with the page (made by stageflow from the IFC file and
/// the items), unpacked: see pack.rs.
#[derive(Debug, Deserialize)]
#[serde(try_from = "crate::pack::Page")]
pub struct Data {
    pub elements: Vec<El>,
    /// An item ID to select when the viewer opens (the item page).
    pub select: Option<String>,
    /// How far inside the outer faces each building's grey core sits (the panel thickness).
    pub inset: f32,
    /// A property to colour the model by when it opens (the Issues page uses "open_issues").
    pub colour_by: Option<String>,
    /// Milestone 18: each stage with its colour ("#rrggbb"), "not started" first. With
    /// these the model is coloured by stage, and what has not started is a ghost.
    pub stages: Vec<(String, String)>,
}

/// Milestone 18: what is picked in the stage strip: only elements at these stages stay
/// solid, all in one colour if `paint` is given ("everything that got this far").
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Only {
    pub stages: Vec<String>,
    #[serde(default)]
    pub paint: Option<String>,
}

/// "#rrggbb" as red, green, blue from 0 to 1.
pub fn hex(s: &str) -> Option<[f32; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok().map(|b| b as f32 / 255.0);
    Some([v(0)?, v(2)?, v(4)?])
}

#[derive(Debug, Clone)]
pub struct El {
    /// The item ID ("" if no item has this element's GUID).
    pub id: String,
    pub name: String,
    pub building: String,
    pub storey: String,
    /// 0 not started, 1 in progress, 2 done, 3 outside the filter (shown as a ghost), 4 no item.
    pub group: u8,
    pub stage: String,
    pub href: Option<String>,
    /// The item's columns; each different text is there once, however many share it.
    pub props: Vec<(Rc<str>, Rc<str>)>,
    /// The element's parts (frame members, glass, infill), each a box of 8 corners.
    pub boxes: Vec<[V3; 8]>,
    /// For each box: true if it is glass. Missing = no glass.
    pub glass: Vec<bool>,
    /// A glTF element's triangles (loaded after the page, see `Scene::set_meshes`):
    /// position and normal, 6 numbers per corner. Empty: draw the boxes.
    pub tris: Vec<f32>,
    /// The first corner in `tris` that belongs to glass.
    pub glass_from: usize,
    /// The edges worth drawing (outlines and creases), 3 numbers per end.
    pub edges: Vec<f32>,
}

/// Where two faces meet at more than this angle (cosine of 30°), the edge is drawn.
const CREASE: f32 = 0.866;

/// A quick way to file numbers in a `HashMap`. The standard one also guards against
/// somebody choosing keys that collide on purpose, which takes most of the time here.
#[derive(Default)]
struct Quick(u64);

impl std::hash::Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(w)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
}

/// The edges of a triangle mesh that show its shape: where only one face has
/// the edge (an outline) or where two faces meet at an angle (a crease). The
/// diagonals that split flat faces into triangles are left out.
pub fn feature_edges(tris: &[[V3; 3]]) -> Vec<f32> {
    use std::collections::HashMap;
    use std::hash::BuildHasherDefault;
    let key = |p: V3| [(p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64, (p[2] * 1e4).round() as i64];
    let mut seen: HashMap<([i64; 3], [i64; 3]), (V3, V3, V3, bool, u32), BuildHasherDefault<Quick>> = HashMap::default();
    seen.reserve(tris.len() * 3 / 2);
    for t in tris {
        let n = crate::math::norm(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (ka, kb) = (key(a), key(b));
            if ka == kb {
                continue;
            }
            let k = if ka < kb { (ka, kb) } else { (kb, ka) };
            seen.entry(k)
                .and_modify(|e| {
                    e.4 += 1;
                    if dot(e.2, n).abs() < CREASE {
                        e.3 = true;
                    }
                })
                .or_insert((a, b, n, false, 1));
        }
    }
    let mut out = Vec::new();
    for (a, b, _, crease, count) in seen.into_values() {
        if count == 1 || crease {
            out.extend_from_slice(&a);
            out.extend_from_slice(&b);
        }
    }
    out
}

/// How far apart an element's drawn edges are, in metres: its surface divided by the length
/// of its edges. A wall has metres between them, a railing centimetres. The first is for all
/// its edges, the second for the outline box a ghost gets.
fn edge_gaps(e: &El) -> [f32; 2] {
    let len = |v: V3| dot(v, v).sqrt();
    let face = |b: &[V3; 8]| FACES.iter().map(|f| len(cross(sub(b[f[1]], b[f[0]]), sub(b[f[3]], b[f[0]])))).sum::<f32>();
    let edge = |b: &[V3; 8]| EDGES.iter().map(|&(a, z)| len(sub(b[z], b[a]))).sum::<f32>();
    let at = |v: &[f32], k: usize| [v[k], v[k + 1], v[k + 2]];
    let (area, long) = if e.tris.is_empty() {
        let drawn = |k: usize| e.boxes.len() == 1 || !e.glass.get(k).copied().unwrap_or(false);
        (e.boxes.iter().map(face).sum(), e.boxes.iter().enumerate().filter(|(k, _)| drawn(*k)).map(|(_, b)| edge(b)).sum())
    } else {
        let tri = |t: &[f32]| len(cross(sub(at(t, 6), at(t, 0)), sub(at(t, 12), at(t, 0)))) / 2.0;
        (e.tris.chunks_exact(18).map(tri).sum::<f32>(), e.edges.chunks_exact(6).map(|q| len(sub(at(q, 3), at(q, 0)))).sum::<f32>())
    };
    let (lo, hi) = bounds(&e.boxes);
    let around = cuboid(lo, hi);
    // never 0, which would mean "don't fade"
    [(area, long), (face(&around), edge(&around))].map(|(a, l)| (a / l.max(1e-6)).clamp(1e-4, 1e4))
}

pub const GHOST: u8 = 3;

/// Colours (red, green, blue, 0-1) read from the page's CSS, so light and dark mode match the dashboard.
#[derive(Debug, Clone)]
pub struct Palette {
    /// not started, in progress, done, ghost, no item
    pub groups: [[f32; 3]; 5],
    pub core: [f32; 3],
    pub select: [f32; 3],
    pub joint: [f32; 3],
    /// The first three categorical colours (blue, orange, aqua): on a model every
    /// colour sits next to every other, and only these three stay apart for
    /// colour-blind readers too. Further values share `other`.
    pub cat: [[f32; 3]; 3],
    pub other: [f32; 3],
    /// Light to dark steps of one blue, for values with an order (numbers such as levels).
    pub ramp: Vec<[f32; 3]>,
    /// The selection colour while the model is coloured by a column (orange is taken then).
    pub ink: [f32; 3],
    pub grid: [f32; 3],
}

/// How the elements are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// solid, lit faces with joint lines
    #[default]
    Shaded,
    /// edges only
    Wireframe,
    /// everything see-through except the selection
    XRay,
    /// Milestone 19: glowing lines on a dark background; parts fly in as they get done
    Hologram,
}

/// The hologram's three colours: done, on its way, still to come.
pub const HOLO_DONE: [f32; 3] = [0.25, 0.85, 1.0];
pub const HOLO_ACTIVE: [f32; 3] = [1.0, 0.52, 0.06];
pub const HOLO_COMING: [f32; 3] = [0.13, 0.45, 0.85];
/// "Changed long ago": nothing left to animate.
pub const LONG_AGO: f32 = -1000.0;

/// The same hue as light instead of paint: as bright as it gets, with a little white. A
/// grey has no hue: it becomes a calm steel blue, as white means "selected" here.
pub fn neon(c: [f32; 3]) -> [f32; 3] {
    let m = c[0].max(c[1]).max(c[2]).max(0.05);
    let hue = ((m - c[0].min(c[1]).min(c[2])) / m / 0.35).clamp(0.0, 1.0);
    let bright = lighten([c[0] / m, c[1] / m, c[2] / m], 0.15);
    [0, 1, 2].map(|k| bright[k] * hue + [0.50, 0.60, 0.69][k] * (1.0 - hue))
}

/// "Colour by" a column: each element gets the colour of its value.
#[derive(Debug, Clone)]
pub struct Colouring {
    pub column: String,
    /// The values in legend order, with how many elements have each.
    pub values: Vec<(String, usize)>,
    /// The colour of each value (same order as `values`).
    pub colours: Vec<[f32; 3]>,
    /// True when the values are numbers, coloured light to dark in order.
    pub ordered: bool,
    /// For each element: its value's place in `values` (None if it has no such column).
    pub of: Vec<Option<usize>>,
}

pub struct Building {
    pub name: String,
    pub lo: V3,
    pub hi: V3,
    /// The grey core: the inside of the wall of panels, so it never covers them,
    /// even where fins stand out from the face (None: fall back to `inset`).
    pub core: Option<(V3, V3)>,
    /// Milestone 15: false when the building is made of volumes (stacked modules, a
    /// steel frame) rather than a skin of thin panels; then it gets no grey core,
    /// which would only fight with the volumes' own faces.
    pub skin: bool,
}

/// True when most elements are thin plates: the thinnest side of the plan under a
/// quarter of the widest and standing at least that tall (façade panels), not
/// boxes, posts or beams (modules, columns, a roof frame).
fn is_skin(elements: &[&El]) -> bool {
    let thin = elements
        .iter()
        .filter(|e| {
            let (a, b) = bounds(&e.boxes);
            let (x, y, z) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
            // thin in plan and standing up: a wall panel, not a beam lying down
            x.min(y) < 0.25 * x.max(y) && z >= 0.25 * x.max(y)
        })
        .count();
    thin * 2 > elements.len()
}

/// The box inside a building's panels. Each panel's thinnest side tells which way
/// its wall faces; on the low side of the building the core starts at the panels'
/// inner face (their highest coordinate), on the high side it stops at their lowest.
fn core_box(elements: &[&El], lo: V3, hi: V3) -> Option<(V3, V3)> {
    let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let (mut clo, mut chi) = ([f32::MIN, f32::MIN], [f32::MAX, f32::MAX]);
    for e in elements {
        let (a, b) = bounds(&e.boxes);
        let size = [b[0] - a[0], b[1] - a[1]];
        let k = if size[0] < size[1] { 0 } else { 1 }; // the axis the wall faces along
        if (a[k] + b[k]) / 2.0 < mid[k] {
            clo[k] = clo[k].max(b[k]);
        } else {
            chi[k] = chi[k].min(a[k]);
        }
    }
    let ok = (0..2).all(|k| clo[k] > f32::MIN && chi[k] < f32::MAX && clo[k] < chi[k]);
    ok.then(|| ([clo[0], clo[1], lo[2]], [chi[0], chi[1], hi[2]]))
}

pub struct Scene {
    pub els: Vec<El>,
    pub buildings: Vec<Building>,
    /// The bottom height of each storey, lowest first.
    pub levels: Vec<f32>,
    /// For each element: which entry of `levels` it stands on.
    pub level_of: Vec<usize>,
    pub inset: f32,
    /// When each element last moved on a step, in the viewer's seconds, and whether it
    /// flies in (it got done) or only lights up (it was started).
    pub moved: Vec<(f32, bool)>,
    /// How far apart each element's edges are, see `edge_gaps`.
    gaps: Vec<[f32; 2]>,
    /// Each stage's colour; empty for a model on its own.
    pub stage_colours: std::collections::HashMap<String, [f32; 3]>,
    /// The box around the whole model (for the ground grid).
    pub lo: V3,
    pub hi: V3,
}

/// What the user has switched on and off.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub hidden: Vec<bool>,
    pub hidden_buildings: HashSet<String>,
    /// Show the lowest `cut` levels (levels.len() = all of them).
    pub cut: usize,
    pub hover: Option<usize>,
    /// How much of the hovered element's lighter colour to leave out: 0 = none of it, 1 = all.
    /// See `hover_calm`.
    pub hover_calm: f32,
    /// Selected elements; the last one is the "current" one (properties, label, focus).
    pub selected: Vec<usize>,
    pub colouring: Option<Colouring>,
    /// A legend entry under the mouse: only its elements stay solid.
    pub legend_hover: Option<usize>,
    /// Milestone 16: only elements at these stages stay solid (stages clicked in the
    /// strip above the model).
    pub only: Option<Only>,
    /// Milestone 22, the section: only what is inside this box (lowest, highest corner) shows.
    pub clip: Option<[V3; 2]>,
    pub mode: Mode,
    pub grid: bool,
}

impl State {
    pub fn is_selected(&self, i: usize) -> bool {
        self.selected.contains(&i)
    }
    pub fn current(&self) -> Option<usize> {
        self.selected.last().copied()
    }
    /// A click: just this one, or (with Ctrl) add it / take it out of the selection.
    pub fn click(&mut self, hit: Option<usize>, add: bool) {
        match (hit, add) {
            (None, false) => self.selected.clear(),
            (None, true) => {}
            (Some(i), false) => self.selected = vec![i],
            (Some(i), true) => {
                if let Some(k) = self.selected.iter().position(|&s| s == i) {
                    self.selected.remove(k);
                } else {
                    self.selected.push(i);
                }
            }
        }
    }
    /// Select a group (legend entry, property value); with `add`, keep what was selected.
    pub fn select_all(&mut self, items: Vec<usize>, add: bool) {
        if !add {
            self.selected.clear();
        }
        for i in items {
            if !self.selected.contains(&i) {
                self.selected.push(i);
            }
        }
    }
}

pub fn bounds(boxes: &[[V3; 8]]) -> (V3, V3) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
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

/// A small part under the mouse turns lighter. One that fills much of the picture (the ground,
/// a wall seen close up) must not: the whole view would flash each time the mouse crosses its
/// edge. From 0 (small on the screen, full effect) to 1 (large, only its lines change).
/// `to_screen` gives a point's place in the picture, -1 to 1; None = behind the camera.
pub fn hover_calm(boxes: &[[V3; 8]], to_screen: impl Fn(V3) -> Option<(f32, f32)>) -> f32 {
    let (lo, hi) = bounds(boxes);
    let (mut a, mut b) = ([1.0f32; 2], [-1.0f32; 2]);
    for p in cuboid(lo, hi) {
        let Some((x, y)) = to_screen(p) else { return 1.0 };
        for (k, v) in [x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)].into_iter().enumerate() {
            (a[k], b[k]) = (a[k].min(v), b[k].max(v));
        }
    }
    let share = (b[0] - a[0]).max(0.0) * (b[1] - a[1]).max(0.0) / 4.0;
    ((share - 0.05) / 0.10).clamp(0.0, 1.0)
}

impl Scene {
    pub fn new(data: Data) -> Scene {
        // Levels: the model's storeys when every element has one (a real model's
        // parts start at many heights), else the heights the elements start at.
        let by_storey = !data.elements.is_empty() && data.elements.iter().all(|e| !e.storey.is_empty());
        let (levels, level_of): (Vec<f32>, Vec<usize>) = if by_storey {
            let mut lowest: Vec<(String, f32)> = Vec::new();
            for e in &data.elements {
                let z = bounds(&e.boxes).0[2];
                match lowest.iter_mut().find(|(n, _)| *n == e.storey) {
                    Some(l) => l.1 = l.1.min(z),
                    None => lowest.push((e.storey.clone(), z)),
                }
            }
            lowest.sort_by(|a, b| a.1.total_cmp(&b.1));
            let level_of = data.elements.iter().map(|e| lowest.iter().position(|(n, _)| *n == e.storey).unwrap_or(0)).collect();
            (lowest.into_iter().map(|l| l.1).collect(), level_of)
        } else {
            let mut levels: Vec<f32> = Vec::new();
            for e in &data.elements {
                let z = bounds(&e.boxes).0[2];
                if !levels.iter().any(|l| (l - z).abs() < 0.05) {
                    levels.push(z);
                }
            }
            levels.sort_by(f32::total_cmp);
            let level_of = data
                .elements
                .iter()
                .map(|e| {
                    let z = bounds(&e.boxes).0[2];
                    levels.iter().position(|l| (l - z).abs() < 0.05).unwrap_or(0)
                })
                .collect();
            (levels, level_of)
        };
        let mut buildings: Vec<Building> = Vec::new();
        for e in &data.elements {
            let (lo, hi) = bounds(&e.boxes);
            match buildings.iter_mut().find(|b| b.name == e.building) {
                Some(b) => {
                    for k in 0..3 {
                        b.lo[k] = b.lo[k].min(lo[k]);
                        b.hi[k] = b.hi[k].max(hi[k]);
                    }
                }
                None => buildings.push(Building { name: e.building.clone(), lo, hi, core: None, skin: true }),
            }
        }
        buildings.sort_by(|a, b| a.name.cmp(&b.name));
        for b in &mut buildings {
            let list: Vec<&El> = data.elements.iter().filter(|e| e.building == b.name).collect();
            b.skin = is_skin(&list);
            b.core = core_box(&list, b.lo, b.hi);
        }
        let all: Vec<[V3; 8]> = data.elements.iter().flat_map(|e| e.boxes.clone()).collect();
        let (lo, hi) = if all.is_empty() { ([0.0; 3], [0.0; 3]) } else { bounds(&all) };
        let stage_colours = data.stages.iter().filter_map(|(n, c)| Some((n.clone(), hex(c)?))).collect();
        Scene { gaps: data.elements.iter().map(edge_gaps).collect(), moved: vec![(LONG_AGO, false); data.elements.len()], els: data.elements, buildings, levels, level_of, inset: data.inset, stage_colours, lo, hi }
    }

    /// Put in a glTF model's triangles, sent by the dashboard as "SFM1": the element
    /// count, then for each element its solid and its glass triangles (a count, then
    /// 9 numbers each). Returns how many triangles there are.
    /// Milestone 12: new groups and stages for every element (the timeline).
    pub fn set_states(&mut self, states: Vec<(u8, String)>) -> Result<(), String> {
        if states.len() != self.els.len() {
            return Err(format!("{} states for {} elements", states.len(), self.els.len()));
        }
        for (e, (g, st)) in self.els.iter_mut().zip(states) {
            e.group = g.min(4);
            e.stage = st;
        }
        Ok(())
    }

    /// Milestone 19: the same, remembering what moved on, for the hologram to show. The
    /// parts of one step start one after the other, within half a second.
    pub fn set_states_at(&mut self, states: Vec<(u8, String)>, now: f32) -> Result<(), String> {
        let before: Vec<u8> = self.els.iter().map(|e| e.group).collect();
        self.set_states(states)?;
        let step = |i: usize| match (before[i], self.els[i].group) {
            (0 | 1, 2) => Some(true),
            (0, 1) => Some(false),
            _ => None,
        };
        let on: Vec<(usize, bool)> = (0..self.els.len()).filter_map(|i| Some((i, step(i)?))).collect();
        for (i, b) in before.iter().enumerate() {
            if self.els[i].group < *b || self.els[i].group > 2 {
                self.moved[i] = (LONG_AGO, false); // back in time, or filtered out
            }
        }
        for (k, (i, fly)) in on.iter().enumerate() {
            self.moved[*i] = (now + 0.5 * k as f32 / on.len() as f32, *fly);
        }
        Ok(())
    }

    /// What the hologram's shader needs per element: when it moved on, and from where it
    /// flies to its place (outwards from the middle of its building).
    fn flight(&self, i: usize) -> [f32; 4] {
        let (at, fly) = self.moved[i];
        let Some(b) = self.buildings.iter().find(|b| fly && b.name == self.els[i].building) else { return [at, 0.0, 0.0, 0.0] };
        let (lo, hi) = bounds(&self.els[i].boxes);
        let from = |k: usize| (lo[k] + hi[k] - b.lo[k] - b.hi[k]) / 2.0;
        let (x, y) = (from(0), from(1));
        let len = (x * x + y * y).sqrt();
        let far = (0.35 * (b.hi[0] - b.lo[0]).max(b.hi[1] - b.lo[1])).clamp(1.5, 12.0);
        // right in the middle there is no outwards: it comes down from above
        if len < 0.1 { [at, 0.0, 0.0, far] } else { [at, x / len * far, y / len * far, far * 0.2] }
    }

    /// How many elements are still to come, on their way and done, without the ones a
    /// filter left out or that belong to no item.
    pub fn progress(&self) -> [usize; 3] {
        let mut n = [0; 3];
        for e in self.els.iter().filter(|e| e.group < 3) {
            n[e.group as usize] += 1;
        }
        n
    }

    /// Milestone 19b: how one element stands in the hologram: 0 a solid block (done,
    /// selected or asked for), 1 see-through light (on its way), 2 only an outline.
    fn holo_layer(&self, s: &State, i: usize) -> u8 {
        let e = &self.els[i];
        let asked = s.colouring.is_some() || s.only.is_some() || self.stage_colours.is_empty();
        match e.group {
            _ if s.is_selected(i) => 0,
            _ if self.ghosted(s, i) => 2,
            2 => 0,
            0..=3 if asked => 0,
            4 if self.stage_colours.is_empty() => 0,
            _ => 1,
        }
    }

    /// Colour, strength of the faces and strength of the edges of one element's light.
    fn glow(&self, s: &State, p: &Palette, i: usize) -> ([f32; 3], f32, f32) {
        let e = &self.els[i];
        if s.is_selected(i) {
            return ([1.0; 3], 0.95, 1.0);
        }
        let hovered = s.hover == Some(i);
        let k = if hovered { 2.0 - s.hover_calm } else { 1.0 };
        if self.ghosted(s, i) {
            let (fill, edge) = if e.group == 0 && s.only.is_none() { (0.24, 0.45) } else { (0.03, 0.08) };
            return (HOLO_COMING, fill * k, if hovered { edge * 2.0 } else { edge });
        }
        let c = if s.colouring.is_some() || s.only.is_some() {
            neon(self.colour_of(s, p, i))
        } else {
            match (self.stage_colours.is_empty(), e.group) {
                (true, _) | (_, 2) => HOLO_DONE,
                (_, 1) => HOLO_ACTIVE,
                (_, 0) => HOLO_COMING,
                _ => [0.25, 0.42, 0.55], // no item's: a machine, the ground
            }
        };
        (c, (0.62 * k).min(0.9), 0.85)
    }

    /// The model as light: thin bright edges and lit faces, with each corner's flight.
    fn holo_mesh(&self, s: &State, p: &Palette, just: Option<usize>, m: &mut Mesh) {
        if s.grid && just.is_none() {
            m.add_grid(self.lo, self.hi, [0.08, 0.36, 0.55, 0.30]);
        }
        m.cut(s, false, just.is_none().then_some([0.25, 0.85, 1.0, 0.45]));
        m.flights([LONG_AGO, 0.0, 0.0, 0.0]);
        m.gaps(0.0);
        m.solid_line_from = m.lines.len() / FLOATS_LINE;
        for layer in 0..3 {
            let (solid, pass) = (layer == 0, layer == 2);
            if layer == 1 {
                m.solid_tris = m.tris.len() / FLOATS_TRI;
                m.solid_line_to = m.lines.len() / FLOATS_LINE;
            }
            if pass {
                m.ghost_tri_start = m.tris.len() / FLOATS_TRI;
                m.ghost_line_start = m.lines.len() / FLOATS_LINE;
            }
            for i in just.map_or(0..self.els.len(), |i| i..i + 1).filter(|&i| self.visible(s, i) && self.holo_layer(s, i) == layer) {
                let e = &self.els[i];
                let from = [m.tris.len(), m.lines.len()];
                let (c, fill, edge) = self.glow(s, p, i);
                let with = |a: f32| [c[0], c[1], c[2], a];
                // on a block the edges are lighter than its faces, to stay readable
                let line_c = if solid { lighten(c, 0.22) } else { c };
                let line_c = [line_c[0], line_c[1], line_c[2], edge];
                // a block's faces cover what is behind them; its glass is darker
                let face = |glass: bool| {
                    let k = if s.hover == Some(i) { 1.0 - 0.32 * s.hover_calm } else { 0.68 } * if glass && !s.is_selected(i) { 0.8 } else { 1.0 };
                    if solid { [c[0] * k, c[1] * k, c[2] * k, 1.0] } else { with(fill) }
                };
                if !e.tris.is_empty() {
                    for (k, v) in e.tris.chunks_exact(6).enumerate() {
                        m.tris.extend_from_slice(v);
                        m.tris.extend_from_slice(&face(k >= e.glass_from));
                    }
                    if pass {
                        m.add_outline(&e.boxes, with(edge));
                    }
                    for q in e.edges.chunks_exact(3).filter(|_| !pass) {
                        m.lines.extend_from_slice(q);
                        m.lines.extend_from_slice(&line_c);
                    }
                } else {
                    if pass {
                        m.add_outline(&e.boxes, with(edge)); // what is still to come is only an outline
                    }
                    for (k, b) in e.boxes.iter().enumerate() {
                        let glass = e.glass.get(k).copied().unwrap_or(false);
                        let line = !pass && (!glass || e.boxes.len() == 1);
                        m.add_box(b, Some(face(glass)), line.then_some(line_c));
                    }
                }
                m.flights(self.flight(i));
                m.gaps(self.gaps[i][pass as usize]);
                m.span(i, from);
            }
        }
    }

    pub fn set_meshes(&mut self, b: &[u8]) -> Result<usize, String> {
        let mut at = 0usize;
        let word = |at: &mut usize| -> Result<[u8; 4], String> {
            let w = b.get(*at..*at + 4).ok_or("the model's triangles end early")?;
            *at += 4;
            Ok([w[0], w[1], w[2], w[3]])
        };
        if &word(&mut at)? != b"SFM1" {
            return Err("these are not the model's triangles".into());
        }
        let n = u32::from_le_bytes(word(&mut at)?) as usize;
        if n != self.els.len() {
            return Err(format!("the triangles are for {n} elements, the page has {}", self.els.len()));
        }
        let mut total = 0;
        for e in &mut self.els {
            let mut all: Vec<[V3; 3]> = Vec::new();
            e.tris.clear();
            for glass in [false, true] {
                if glass {
                    e.glass_from = e.tris.len() / 6;
                }
                let count = u32::from_le_bytes(word(&mut at)?) as usize;
                for _ in 0..count {
                    let mut t = [[0.0f32; 3]; 3];
                    for p in &mut t {
                        for v in p.iter_mut() {
                            *v = f32::from_le_bytes(word(&mut at)?);
                        }
                    }
                    let n = crate::math::norm(cross(sub(t[1], t[0]), sub(t[2], t[0])));
                    for p in t {
                        e.tris.extend_from_slice(&p);
                        e.tris.extend_from_slice(&n);
                    }
                    if !glass {
                        all.push(t);
                    }
                }
                total += count;
            }
            e.edges = feature_edges(&all);
        }
        self.gaps = self.els.iter().map(edge_gaps).collect();
        Ok(total)
    }

    pub fn initial_state(&self) -> State {
        State { hidden: vec![false; self.els.len()], cut: self.levels.len(), grid: true, ..State::default() }
    }

    fn value(&self, i: usize, column: &str) -> Option<&str> {
        self.els[i].props.iter().find(|(k, _)| **k == *column).map(|(_, v)| &**v)
    }

    /// Columns worth colouring by: more than one value and at most 30
    /// (an ID column, with a value per element, would only make noise).
    pub fn columns(&self) -> Vec<String> {
        // the different values of each column, in the order the columns are met
        let mut names: Vec<(&str, HashSet<&str>)> = Vec::new();
        for e in &self.els {
            for (place, (k, v)) in e.props.iter().enumerate() {
                // most elements have the same columns in the same places
                let at = Some(place).filter(|&i| names.get(i).is_some_and(|n| *n.0 == **k)).or_else(|| names.iter().position(|n| *n.0 == **k));
                let at = at.unwrap_or_else(|| {
                    names.push((k, HashSet::new()));
                    names.len() - 1
                });
                names[at].1.insert(v);
            }
        }
        names
            .into_iter()
            .filter(|(_, seen)| {
                // numbers of any count are grouped into ranges, unless every element has
                // its own whole number (a mark or a row number names, it doesn't measure)
                let ids = seen.len() == self.els.len() && seen.iter().all(|v| v.trim().parse::<i64>().is_ok());
                (2..=30).contains(&seen.len()) || (seen.len() > 30 && !ids && seen.iter().all(|v| v.trim().parse::<f64>().is_ok()))
            })
            .map(|(name, _)| name.to_string())
            .collect()
    }

    /// Work out the colours for "colour by `column`".
    /// Numbers (levels, heights) keep their order and go light to dark in one blue;
    /// other values are sorted by count, the first three get the categorical
    /// colours and the rest share "other".
    pub fn colouring(&self, column: &str, p: &Palette) -> Option<Colouring> {
        let mut values: Vec<(String, usize)> = Vec::new();
        for i in 0..self.els.len() {
            if let Some(v) = self.value(i, column) {
                match values.iter_mut().find(|(x, _)| x == v) {
                    Some(e) => e.1 += 1,
                    None => values.push((v.to_string(), 1)),
                }
            }
        }
        if values.is_empty() {
            return None;
        }
        let ordered = values.iter().all(|(v, _)| v.trim().parse::<f64>().is_ok());
        if ordered && values.len() > 8 {
            return Some(self.ranges(column, p));
        }
        let colours: Vec<[f32; 3]> = if ordered {
            values.sort_by(|a, b| a.0.trim().parse::<f64>().unwrap().total_cmp(&b.0.trim().parse::<f64>().unwrap()));
            let n = values.len();
            (0..n).map(|k| ramp_at(&p.ramp, if n == 1 { 0.5 } else { k as f32 / (n - 1) as f32 })).collect()
        } else {
            values.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            (0..values.len()).map(|k| if k < 3 { p.cat[k] } else { p.other }).collect()
        };
        let of = (0..self.els.len()).map(|i| self.value(i, column).and_then(|v| values.iter().position(|(x, _)| x == v))).collect();
        Some(Colouring { column: column.to_string(), values, colours, ordered, of })
    }

    /// Milestone 13: a number column with many values (minutes, a sum from another
    /// table), coloured in 5 equal ranges, light to dark.
    fn ranges(&self, column: &str, p: &Palette) -> Colouring {
        let num = |i: usize| self.value(i, column).and_then(|v| v.trim().parse::<f64>().ok());
        let xs: Vec<f64> = (0..self.els.len()).filter_map(num).collect();
        let (lo, hi) = xs.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let k = 5usize;
        let w = (hi - lo) / k as f64;
        let bin = |x: f64| if w <= 0.0 { 0 } else { (((x - lo) / w) as usize).min(k - 1) };
        let fmt = |x: f64| if (x.fract()).abs() < 1e-9 { format!("{x:.0}") } else { format!("{x:.1}") };
        let mut values: Vec<(String, usize)> = (0..k).map(|b| (format!("{} – {}", fmt(lo + w * b as f64), fmt(lo + w * (b + 1) as f64)), 0)).collect();
        for &x in &xs {
            values[bin(x)].1 += 1;
        }
        let colours = (0..k).map(|b| ramp_at(&p.ramp, b as f32 / (k - 1) as f32)).collect();
        let of = (0..self.els.len()).map(|i| num(i).map(bin)).collect();
        Colouring { column: column.to_string(), values, colours, ordered: true, of }
    }

    /// The pickable elements whose `column` is `value` (clicking a value in the properties).
    pub fn with_value(&self, s: &State, column: &str, value: &str) -> Vec<usize> {
        (0..self.els.len()).filter(|&i| self.pickable(s, i) && self.value(i, column) == Some(value)).collect()
    }

    /// The pickable elements of one legend entry.
    pub fn in_legend_entry(&self, s: &State, entry: usize) -> Vec<usize> {
        let Some(c) = &s.colouring else { return vec![] };
        (0..self.els.len()).filter(|&i| self.pickable(s, i) && c.of[i] == Some(entry)).collect()
    }

    /// The box around the selected elements.
    pub fn selection_bounds(&self, s: &State) -> Option<(V3, V3)> {
        let boxes: Vec<[V3; 8]> = s.selected.iter().flat_map(|&i| self.els[i].boxes.clone()).collect();
        (!boxes.is_empty()).then(|| bounds(&boxes))
    }

    /// Drawn at all (ghosts count: they are drawn, see-through).
    pub fn visible(&self, s: &State, i: usize) -> bool {
        !s.hidden[i] && !s.hidden_buildings.contains(&self.els[i].building) && self.level_of[i] < s.cut && s.clip.is_none_or(|[lo, hi]| {
            let (a, b) = bounds(&self.els[i].boxes);
            (0..3).all(|k| a[k] < hi[k] && b[k] > lo[k])
        })
    }

    /// Can be hovered and clicked: visible and not a ghost.
    pub fn pickable(&self, s: &State, i: usize) -> bool {
        self.visible(s, i) && self.els[i].group != GHOST && s.only.as_ref().is_none_or(|o| o.stages.contains(&self.els[i].stage))
    }

    /// The box around everything drawn (for "fit").
    pub fn visible_bounds(&self, s: &State) -> Option<(V3, V3)> {
        let boxes: Vec<[V3; 8]> = (0..self.els.len()).filter(|&i| self.visible(s, i)).flat_map(|i| self.els[i].boxes.clone()).collect();
        let (mut lo, mut hi) = (!boxes.is_empty()).then(|| bounds(&boxes))?;
        if let Some([a, b]) = s.clip {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].max(a[k]), hi[k].min(b[k]));
            }
        }
        Some((lo, hi))
    }

    /// The nearest pickable element the ray hits.
    pub fn pick(&self, s: &State, origin: V3, dir: V3) -> Option<usize> {
        self.hit(s, origin, dir, false).map(|(_, i)| i)
    }

    /// The nearest element the ray hits, and how far along. `context`: the parts around the
    /// project (floors, the lift core) count too: they can be measured, not clicked.
    /// What the section cuts away is not hit, and a cut part is hit on its cut face.
    pub fn hit(&self, s: &State, origin: V3, dir: V3, context: bool) -> Option<(f32, usize)> {
        let (from, to) = match s.clip {
            Some([lo, hi]) => crate::math::ray_span(origin, dir, &cuboid(lo, hi)).filter(|(_, b)| *b > 0.0)?,
            None => (0.0, f32::MAX),
        };
        let from = from.max(0.0);
        let mut best: Option<(f32, usize)> = None;
        let mut take = |t: f32, i: usize| {
            if best.is_none_or(|(b, _)| t < b) {
                best = Some((t, i));
            }
        };
        for (i, e) in self.els.iter().enumerate() {
            let around = context && e.group == GHOST && e.stage.is_empty() && self.visible(s, i);
            if !around && !self.pickable(s, i) {
                continue;
            }
            if !e.tris.is_empty() {
                // a mesh: only if the ray meets its bounding box, then the nearest triangle
                if e.boxes.iter().all(|b| crate::math::ray_box(origin, dir, b).is_none()) {
                    continue;
                }
                for t in e.tris.chunks_exact(18) {
                    let p = |k: usize| [t[k * 6], t[k * 6 + 1], t[k * 6 + 2]];
                    if let Some(d) = crate::math::ray_tri(origin, dir, p(0), p(1), p(2)).filter(|d| (from..=to).contains(d)) {
                        take(d, i);
                    }
                }
                continue;
            }
            for b in &e.boxes {
                if let Some((a, z)) = crate::math::ray_span(origin, dir, b).filter(|(a, z)| z.min(to) >= a.max(from)) {
                    take(if a.max(from) > 0.0 { a.max(from) } else { z }, i);
                }
            }
        }
        best
    }

    /// The edges of an element, for catching its corners: each as its two ends.
    pub fn edges_of(&self, i: usize) -> Vec<(V3, V3)> {
        let e = &self.els[i];
        if !e.tris.is_empty() {
            return e.edges.chunks_exact(6).map(|q| ([q[0], q[1], q[2]], [q[3], q[4], q[5]])).collect();
        }
        e.boxes.iter().flat_map(|b| EDGES.map(|(a, z)| (b[a], b[z]))).collect()
    }

    /// Milestone 22: the part of the model a section keeps, from shares (0 to 1) of its
    /// length in the three directions. A side at its end lies a little outside the model,
    /// so nothing is cut there. A section is never thinner than a fiftieth.
    pub fn section(&self, from: [f32; 3], to: [f32; 3]) -> [V3; 2] {
        let (mut lo, mut hi) = (self.lo, self.hi);
        for k in 0..3 {
            let size = self.hi[k] - self.lo[k];
            let a = from[k].clamp(0.0, 0.98);
            let b = to[k].clamp(a + 0.02, 1.0);
            lo[k] = if a <= 0.0 { self.lo[k] - 0.05 } else { self.lo[k] + a * size };
            hi[k] = if b >= 1.0 { self.hi[k] + 0.05 } else { self.lo[k] + b * size };
        }
        [lo, hi]
    }

    /// The colour an element is drawn in, before hover and ghosting.
    fn colour_of(&self, s: &State, p: &Palette, i: usize) -> [f32; 3] {
        let e = &self.els[i];
        if s.is_selected(i) {
            // orange may be a stage's colour, so a selection is then dark
            return if s.colouring.is_some() || !self.stage_colours.is_empty() { p.ink } else { p.select };
        }
        match &s.colouring {
            Some(c) if e.group != GHOST => c.of[i].map(|k| c.colours[k]).unwrap_or(p.other),
            _ if e.group < GHOST => {
                let paint = s.only.as_ref().filter(|o| o.stages.contains(&e.stage)).and_then(|o| o.paint.as_deref()).and_then(hex);
                paint.or(self.stage_colours.get(&e.stage).copied()).unwrap_or(p.groups[e.group as usize])
            }
            _ => p.groups[e.group.min(4) as usize],
        }
    }

    /// Drawn see-through: outside the filter, everything but the selection in
    /// x-ray, and everything outside the legend entry under the mouse.
    fn ghosted(&self, s: &State, i: usize) -> bool {
        if self.els[i].group == GHOST {
            return true;
        }
        if let (Some(k), Some(c)) = (s.legend_hover, &s.colouring) {
            return c.of[i] != Some(k);
        }
        if let Some(o) = &s.only {
            return !o.stages.contains(&self.els[i].stage) && !s.is_selected(i);
        }
        // coloured by stage, the model shows what exists so far: the rest is a hint of it
        if self.els[i].group == 0 && s.colouring.is_none() && !self.stage_colours.is_empty() {
            return !s.is_selected(i);
        }
        s.mode == Mode::XRay && !s.is_selected(i)
    }

    /// The point the wheel zooms to: what is under the mouse (its ray); with the mouse beside
    /// the model, what is in the middle of the picture, so that zooming never leads into
    /// empty space.
    pub fn zoom_point(&self, s: &State, cam: &crate::math::Camera, mouse: (V3, V3)) -> V3 {
        [mouse, cam.ray(0.0, 0.0, 1.0)]
            .into_iter()
            .find_map(|(o, d)| self.hit(s, o, d, true).map(|(t, _)| add(o, scale(d, t))))
            .unwrap_or(cam.target)
    }

    /// How much stands in the way of looking at element `i`: solid elements in front of its
    /// middle, and ones so close to the camera that they fill a good part of the picture.
    fn in_the_way(&self, s: &State, cam: &crate::math::Camera, i: usize) -> usize {
        let rays = [(0.0, 0.0), (0.3, 0.0), (-0.3, 0.0), (0.0, 0.3), (0.0, -0.3)].map(|(x, y)| cam.ray(x, y, 1.0));
        let solid = (0..self.els.len()).filter(|&j| j != i && self.pickable(s, j) && !self.ghosted(s, j));
        solid
            .map(|j| {
                rays.iter()
                    .enumerate()
                    .filter(|(k, (o, d))| {
                        let far = if *k == 0 { cam.dist * 0.97 } else { cam.dist * 0.5 };
                        self.els[j].boxes.iter().any(|b| crate::math::ray_box(*o, *d, b).is_some_and(|t| t < far))
                    })
                    .count()
            })
            .sum()
    }

    /// Turn the camera round its target, as little as it takes, until element `i` can be
    /// seen; when it can't from any side, from the side with the least in front of it.
    pub fn turn_to_see(&self, s: &State, cam: &mut crate::math::Camera, i: usize) {
        if self.els.len() > 20_000 {
            return; // too many to look through between two pictures
        }
        let start = cam.yaw;
        let mut best = (usize::MAX, start);
        for step in [0.0f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 120.0, -120.0, 150.0, -150.0, 180.0] {
            cam.yaw = start + step.to_radians();
            let n = self.in_the_way(s, cam, i);
            if n < best.0 {
                best = (n, cam.yaw);
            }
            if n == 0 {
                break;
            }
        }
        cam.yaw = best.1;
    }

    /// Triangles and lines for WebGL. Opaque things first, then see-through ghosts,
    /// because see-through things must be drawn after what is behind them.
    pub fn mesh(&self, s: &State, p: &Palette) -> Mesh {
        self.mesh_of(s, p, None)
    }

    /// Milestone 24: one element alone, exactly as it is in the whole mesh. When only the
    /// element under the mouse changes its colour, just its place in the graphics card's
    /// memory (`Mesh::spans`) is written again: a large model is a hundred megabytes.
    pub fn mesh_of(&self, s: &State, p: &Palette, just: Option<usize>) -> Mesh {
        let mut m = Mesh { spans: vec![[0; 4]; if just.is_none() { self.els.len() } else { 0 }], ..Mesh::default() };
        if just.is_none() {
            // room for every triangle at once, so the list isn't copied each time it outgrows itself
            m.tris.reserve(self.els.iter().map(|e| e.tris.len()).sum::<usize>() / 6 * FLOATS_TRI);
            m.lines.reserve(self.els.iter().map(|e| e.edges.len()).sum::<usize>() / 3 * FLOATS_LINE);
        }
        if s.mode == Mode::Hologram {
            self.holo_mesh(s, p, just, &mut m);
            return m;
        }
        let wire = s.mode == Mode::Wireframe;
        // x-ray shows the rest of the model a little more than filter ghosts do, so it still reads as a building
        let (ghost_fill, ghost_edge) = if s.mode == Mode::XRay { (0.10, 0.45) } else { (0.045, 0.24) };
        let staged = !self.stage_colours.is_empty();
        if s.grid && just.is_none() {
            m.add_grid(self.lo, self.hi, [p.grid[0], p.grid[1], p.grid[2], 1.0]);
        }
        m.cut(s, wire, just.is_none().then_some([p.ink[0], p.ink[1], p.ink[2], 0.35]));
        // grey cores, cut at the highest level shown (left out while elements are hidden
        // one by one, in wireframe, in a section and in x-ray, where they would hide the panels behind)
        let individually_hidden = s.hidden.iter().any(|&h| h);
        if just.is_none() && !individually_hidden && s.clip.is_none() && !wire && !staged && s.mode != Mode::XRay && self.inset > 0.0 {
            for b in &self.buildings {
                if s.hidden_buildings.contains(&b.name) || !b.skin {
                    continue;
                }
                let top = (0..self.els.len())
                    .filter(|&i| self.els[i].building == b.name && self.visible(s, i))
                    .map(|i| bounds(&self.els[i].boxes).1[2])
                    .fold(f32::MIN, f32::max);
                if top <= b.lo[2] {
                    continue;
                }
                let (lo, hi) = match b.core {
                    Some((lo, hi)) => (lo, [hi[0], hi[1], top]),
                    None => ([b.lo[0] + self.inset, b.lo[1] + self.inset, b.lo[2]], [b.hi[0] - self.inset, b.hi[1] - self.inset, top]),
                };
                m.add_box(&cuboid(lo, hi), Some([p.core[0], p.core[1], p.core[2], 1.0]), None);
            }
        }
        for pass in [false, true] {
            if pass {
                m.ghost_tri_start = m.tris.len() / FLOATS_TRI;
                m.ghost_line_start = m.lines.len() / FLOATS_LINE;
            }
            for i in just.map_or(0..self.els.len(), |i| i..i + 1) {
                if !self.visible(s, i) || self.ghosted(s, i) != pass {
                    continue;
                }
                let from = [m.tris.len(), m.lines.len()];
                let mut base = self.colour_of(s, p, i);
                if pass && staged && s.mode != Mode::XRay && !s.is_selected(i) {
                    base = p.groups[GHOST as usize]; // a project's ghosts are grey: colour is for what is shown
                }
                // lighter while hovered: its lines always, its faces unless it fills the picture
                let (mut c, mut line_of) = (base, base);
                if s.hover == Some(i) && !s.is_selected(i) {
                    c = lighten(base, 0.4 * (1.0 - s.hover_calm));
                    line_of = lighten(base, 0.4);
                }
                // a project's ghosts are only a hint, so that the coloured parts stand out;
                // what has yet to start shows a little more than what is not looked at
                let (ghost_fill, ghost_edge) = match (staged && s.mode != Mode::XRay, self.els[i].group == 0 && s.only.is_none()) {
                    (true, true) => (0.05, 0.16),
                    (true, false) => (0.022, 0.07),
                    _ => (ghost_fill, ghost_edge),
                };
                let (lo, hi) = bounds(&self.els[i].boxes);
                // a part smaller than a metre and a half is mostly edges from afar: they fade out
                // there (the shader reads an alpha below zero that way)
                let small = (0..3).all(|k| hi[k] - lo[k] < 1.5);
                let line = match (staged, small) {
                    (true, false) => dark_edge(line_of),
                    (true, true) => { let d = dark_edge(line_of); [d[0], d[1], d[2], -d[3]] }
                    _ => soft_edge(line_of),
                };
                if !self.els[i].tris.is_empty() {
                    m.add_mesh(&self.els[i], c, pass, wire, ghost_fill, [base[0], base[1], base[2], ghost_edge], line);
                    m.span(i, from);
                    continue;
                }
                let parts = self.els[i].boxes.len();
                if pass && !wire {
                    m.add_outline(&self.els[i].boxes, [base[0], base[1], base[2], ghost_edge]);
                }
                for (k, b) in self.els[i].boxes.iter().enumerate() {
                    let glass = self.els[i].glass.get(k).copied().unwrap_or(false);
                    // glass carries the panel's colour too, lighter, so the stage still reads from afar;
                    // the frame keeps the full colour
                    let c = if glass { lighten(c, if staged { 0.22 } else { 0.42 }) } else { c };
                    let (fill, edge) = match (pass, wire) {
                        // a panel of one box gets light joint lines; a panel of parts gets soft light edges
                        (false, false) if parts == 1 && !staged => (Some([c[0], c[1], c[2], 1.0]), Some([p.joint[0], p.joint[1], p.joint[2], 1.0])),
                        (false, false) => (Some([c[0], c[1], c[2], 1.0]), (!glass).then_some(line)),
                        (false, true) => (None, Some([c[0], c[1], c[2], 1.0])),
                        (true, false) => (Some([c[0], c[1], c[2], ghost_fill]), None),
                        (true, true) => (None, Some([base[0], base[1], base[2], ghost_edge * 0.8])),
                    };
                    m.add_box(b, fill, edge);
                }
                m.span(i, from);
            }
        }
        m
    }
}

/// The line between two parts of one colour: a little lighter than they are, so it
/// also shows on the darkest stage.
fn soft_edge(c: [f32; 3]) -> [f32; 4] {
    let e = lighten(c, 0.3);
    [e[0], e[1], e[2], 0.9]
}

/// The same between parts of many colours: darker, so each panel can be counted.
fn dark_edge(c: [f32; 3]) -> [f32; 4] {
    [c[0] * 0.42, c[1] * 0.42, c[2] * 0.42, 0.9]
}

/// Part-way (0 to 1) from a colour to white.
pub fn lighten(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] + (1.0 - c[0]) * k, c[1] + (1.0 - c[1]) * k, c[2] + (1.0 - c[2]) * k]
}

/// A colour part-way (0 to 1) along a list of steps.
pub fn ramp_at(steps: &[[f32; 3]], t: f32) -> [f32; 3] {
    if steps.is_empty() {
        return [0.5; 3];
    }
    let x = t.clamp(0.0, 1.0) * (steps.len() - 1) as f32;
    let (k, f) = (x.floor() as usize, x.fract());
    let (a, b) = (steps[k], steps[(k + 1).min(steps.len() - 1)]);
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

pub fn cuboid(lo: V3, hi: V3) -> [V3; 8] {
    [
        [lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]],
    ]
}

/// position (3) + normal (3) + colour (4)
pub const FLOATS_TRI: usize = 10;
/// position (3) + colour (4)
pub const FLOATS_LINE: usize = 7;

const FACES: [[usize; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];
const EDGES: [(usize, usize); 12] = [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)];

#[derive(Debug, Default)]
pub struct Mesh {
    pub tris: Vec<f32>,
    pub lines: Vec<f32>,
    /// The first ghost vertex in `tris` and `lines`.
    pub ghost_tri_start: usize,
    pub ghost_line_start: usize,
    /// Only for the hologram, beside each corner of `tris` and `lines`: when its element
    /// moved on, and the way it flies in.
    pub tri_flight: Vec<f32>,
    /// Only for the hologram: how many of the first corners in `tris` belong to solid
    /// blocks, and which line ends are theirs (the grid comes before them).
    pub solid_tris: usize,
    pub solid_line_from: usize,
    pub solid_line_to: usize,
    pub line_flight: Vec<f32>,
    /// Only for the hologram, one per line end: how far apart its element's edges are, in
    /// metres (0 = never fade). The shader dims edges that lie closer than the screen shows.
    pub line_gap: Vec<f32>,
    /// Where each element is in `tris` and in `lines` (from, to; from, to).
    pub spans: Vec<[usize; 4]>,
    /// The section: boxes through its sides get a face there, so they look solid and not hollow.
    clip: Option<[V3; 2]>,
    wire: bool,
}

impl Mesh {
    /// Cut everything added from now on by the section, and draw the section's own box.
    fn cut(&mut self, s: &State, wire: bool, frame: Option<[f32; 4]>) {
        if let (Some([lo, hi]), Some(frame)) = (s.clip, frame) {
            self.add_box(&cuboid(lo, hi), None, Some(frame));
        }
        (self.clip, self.wire) = (s.clip, wire);
    }

    /// Remember where element `i` is: from here to the end.
    fn span(&mut self, i: usize, from: [usize; 2]) {
        let to = [self.tris.len(), self.lines.len()];
        if let Some(s) = self.spans.get_mut(i) {
            *s = [from[0], to[0], from[1], to[1]];
        }
    }

    /// The faces where the section goes through a box. (The shader leaves out what is
    /// outside the section, so a face may reach past its other sides.)
    fn add_cuts(&mut self, b: &[V3; 8], fill: Option<[f32; 4]>, edge: Option<[f32; 4]>) {
        let Some(sides) = self.clip.filter(|_| fill.is_some() || self.wire) else { return };
        for (side, corner) in sides.iter().enumerate() {
            for k in 0..3 {
                let at = corner[k];
                let mut q: Vec<V3> = Vec::new();
                for (a, z) in EDGES {
                    let (a, z) = (b[a], b[z]);
                    if (a[k] < at) != (z[k] < at) {
                        let mut p = add(a, scale(sub(z, a), (at - a[k]) / (z[k] - a[k])));
                        p[k] = at;
                        q.push(p);
                    }
                }
                if q.len() < 3 {
                    continue;
                }
                // in order round their middle
                let mid = scale(q.iter().fold([0.0; 3], |m, p| add(m, *p)), 1.0 / q.len() as f32);
                let (u, v) = ((k + 1) % 3, (k + 2) % 3);
                let turn = |p: &V3| (p[v] - mid[v]).atan2(p[u] - mid[u]);
                q.sort_by(|a, b| turn(a).total_cmp(&turn(b)));
                let mut n = [0.0; 3];
                n[k] = if side == 0 { -1.0 } else { 1.0 };
                let mut line = edge;
                if let Some(f) = fill {
                    // a cut face is darker than the part; of a ghost it shows better than the rest,
                    // which is how floors are seen in a section
                    let ghost = f[3] < 1.0;
                    let c = if ghost { [f[0], f[1], f[2], (f[3] * 5.0).clamp(0.24, 0.40).max(f[3])] } else { [f[0] * 0.62, f[1] * 0.62, f[2] * 0.62, 1.0] };
                    if ghost && line.is_none() {
                        line = Some([f[0], f[1], f[2], 0.85]);
                    }
                    for t in 1..q.len() - 1 {
                        for p in [q[0], q[t], q[t + 1]] {
                            self.tris.extend_from_slice(&p);
                            self.tris.extend_from_slice(&n);
                            self.tris.extend_from_slice(&c);
                        }
                    }
                }
                if let Some(c) = line {
                    for t in 0..q.len() {
                        for p in [q[t], q[(t + 1) % q.len()]] {
                            self.lines.extend_from_slice(&p);
                            self.lines.extend_from_slice(&c);
                        }
                    }
                }
            }
        }
    }

    /// Give the corners added since the last call this flight.
    fn flights(&mut self, f: [f32; 4]) {
        for (to, corners) in [(&mut self.tri_flight, self.tris.len() / FLOATS_TRI), (&mut self.line_flight, self.lines.len() / FLOATS_LINE)] {
            for _ in to.len() / 4..corners {
                to.extend_from_slice(&f);
            }
        }
    }

    /// Give the line ends added since the last call this gap.
    fn gaps(&mut self, gap: f32) {
        self.line_gap.resize(self.lines.len() / FLOATS_LINE, gap);
    }

    /// Ground lines every 5 m under the model, 10 m past its edges.
    fn add_grid(&mut self, lo: V3, hi: V3, c: [f32; 4]) {
        let step = 5.0;
        let (x0, x1) = (((lo[0] - 10.0) / step).floor() * step, ((hi[0] + 10.0) / step).ceil() * step);
        let (y0, y1) = (((lo[1] - 10.0) / step).floor() * step, ((hi[1] + 10.0) / step).ceil() * step);
        let z = lo[2] - 0.02;
        let mut line = |a: V3, b: V3| {
            for p in [a, b] {
                self.lines.extend_from_slice(&p);
                self.lines.extend_from_slice(&c);
            }
        };
        let mut x = x0;
        while x <= x1 + 1e-3 {
            line([x, y0, z], [x, y1, z]);
            x += step;
        }
        let mut y = y0;
        while y <= y1 + 1e-3 {
            line([x0, y, z], [x1, y, z]);
            y += step;
        }
    }

    /// A glTF element: its triangles (glass lighter) and its outline and crease edges.
    fn add_mesh(&mut self, e: &El, c: [f32; 3], ghost: bool, wire: bool, ghost_fill: f32, ghost_edge: [f32; 4], line: [f32; 4]) {
        if !wire {
            let glass_c = lighten(c, 0.42);
            for (k, v) in e.tris.chunks_exact(6).enumerate() {
                let c = if k >= e.glass_from { glass_c } else { c };
                self.tris.extend_from_slice(v);
                self.tris.extend_from_slice(&[c[0], c[1], c[2], if ghost { ghost_fill } else { 1.0 }]);
            }
        }
        if ghost && !wire {
            // a ghost shows only its outline box, as an IFC panel does
            if let Some(b) = e.boxes.first() {
                self.add_box(b, None, Some(ghost_edge));
            }
            return;
        }
        let edge = match (ghost, wire) {
            (true, _) => [ghost_edge[0], ghost_edge[1], ghost_edge[2], ghost_edge[3] * 0.8],
            (false, true) => [c[0], c[1], c[2], 1.0],
            (false, false) => line,
        };
        for p in e.edges.chunks_exact(3) {
            self.lines.extend_from_slice(p);
            self.lines.extend_from_slice(&edge);
        }
    }

    /// The edges of one box around all of an element's parts.
    fn add_outline(&mut self, boxes: &[[V3; 8]], edge: [f32; 4]) {
        let (lo, hi) = bounds(boxes);
        self.add_box(&cuboid(lo, hi), None, Some(edge));
    }

    fn add_box(&mut self, b: &[V3; 8], fill: Option<[f32; 4]>, edge: Option<[f32; 4]>) {
        self.add_cuts(b, fill, edge);
        let centre = b.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / 8.0, a[1] + p[1] / 8.0, a[2] + p[2] / 8.0]);
        for f in FACES.iter().filter(|_| fill.is_some()) {
            let fill = fill.unwrap();
            let q = [b[f[0]], b[f[1]], b[f[2]], b[f[3]]];
            let mut n = crate::math::norm(cross(sub(q[1], q[0]), sub(q[2], q[0])));
            let mid = [(q[0][0] + q[2][0]) / 2.0, (q[0][1] + q[2][1]) / 2.0, (q[0][2] + q[2][2]) / 2.0];
            if dot(n, sub(mid, centre)) < 0.0 {
                n = [-n[0], -n[1], -n[2]];
            }
            for k in [0, 1, 2, 0, 2, 3] {
                self.tris.extend_from_slice(&q[k]);
                self.tris.extend_from_slice(&n);
                self.tris.extend_from_slice(&fill);
            }
        }
        if let Some(c) = edge {
            for (a, z) in EDGES {
                for p in [b[a], b[z]] {
                    self.lines.extend_from_slice(&p);
                    self.lines.extend_from_slice(&c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(id: &str, building: &str, z: f32, group: u8) -> El {
        El {
            id: id.into(),
            name: format!("P{id}"),
            building: building.into(),
            storey: String::new(),
            group,
            stage: String::new(),
            href: None,
            props: vec![],
            boxes: vec![cuboid([0.0, 0.0, z], [3.0, 0.2, z + 3.0])],
            glass: vec![],
            tris: vec![],
            glass_from: 0,
            edges: vec![],
        }
    }

    fn palette() -> Palette {
        Palette {
            groups: [[0.1; 3], [0.2; 3], [0.3; 3], [0.5; 3], [0.9, 0.1, 0.1]],
            core: [0.8; 3],
            select: [1.0, 0.5, 0.0],
            joint: [1.0; 3],
            cat: [[0.0, 0.0, 1.0], [1.0, 0.5, 0.0], [0.0, 0.8, 0.6]],
            other: [0.6; 3],
            ramp: vec![[0.8; 3], [0.0; 3]],
            ink: [0.1; 3],
            grid: [0.9; 3],
        }
    }

    fn no_grid(sc: &Scene) -> State {
        State { grid: false, ..sc.initial_state() }
    }

    fn scene() -> Scene {
        Scene::new(Data {
            elements: vec![el("1", "A", 3.4, 2), el("2", "A", 6.8, 1), el("3", "B", 3.4, GHOST)],
            select: None,
            inset: 0.15,
            colour_by: None,
            stages: vec![],
        })
    }

    #[test]
    fn a_timeline_frame_changes_the_groups_and_must_cover_every_element() {
        let mut sc = Scene::new(Data { elements: vec![el("1", "A", 0.0, 0), el("2", "A", 3.0, 0)], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        sc.set_states(vec![(2, "Fitted".into()), (9, "x".into())]).unwrap();
        assert_eq!((sc.els[0].group, sc.els[0].stage.as_str(), sc.els[1].group), (2, "Fitted", 4));
        assert!(sc.set_states(vec![(0, String::new())]).is_err());
    }

    #[test]
    fn levels_follow_the_storeys_when_every_element_has_one() {
        // a real model: parts of one storey start at different heights
        let mut els = vec![el("1", "A", 0.0, 0), el("2", "A", 0.4, 0), el("3", "A", 3.2, 0)];
        for (e, st) in els.iter_mut().zip(["Level 0", "Level 0", "Level 1"]) {
            e.storey = st.into();
        }
        let sc = Scene::new(Data { elements: els, select: None, inset: 0.0, colour_by: None, stages: vec![] });
        assert_eq!(sc.levels.len(), 2);
        assert_eq!(sc.level_of, vec![0, 0, 1]);
    }

    #[test]
    fn levels_come_from_the_element_heights() {
        let s = scene();
        assert_eq!(s.levels, vec![3.4, 6.8]);
        assert_eq!(s.level_of, vec![0, 1, 0]);
        assert_eq!(s.buildings.len(), 2);
    }

    #[test]
    fn hiding_cutting_and_ghosts_decide_what_is_drawn_and_clicked() {
        let sc = scene();
        let mut st = sc.initial_state();
        assert!((0..3).all(|i| sc.visible(&st, i)));
        assert!(!sc.pickable(&st, 2), "ghosts are not clicked");
        st.cut = 1;
        assert!(!sc.visible(&st, 1), "level 2 is cut away");
        st.hidden_buildings.insert("A".into());
        assert!(!sc.visible(&st, 0) && sc.visible(&st, 2));
    }

    #[test]
    fn the_mesh_puts_ghosts_last_and_counts_add_up() {
        let sc = scene();
        let st = no_grid(&sc);
        let m = sc.mesh(&st, &palette());
        // 2 cores + 3 elements, 36 corners each; 3 elements x 24 line ends
        assert_eq!(m.tris.len() / FLOATS_TRI, 5 * 36);
        assert_eq!(m.lines.len() / FLOATS_LINE, 3 * 24);
        assert_eq!(m.ghost_tri_start, 4 * 36);
        // the ghost is see-through
        assert!((m.tris[m.ghost_tri_start * FLOATS_TRI + 9] - 0.045).abs() < 1e-6);
    }

    #[test]
    fn clicking_picks_the_nearest_element_in_front() {
        let sc = Scene::new(Data { elements: vec![el("near", "A", 0.0, 2), { let mut e = el("far", "A", 0.0, 2); e.boxes = vec![cuboid([0.0, 5.0, 0.0], [3.0, 5.2, 3.0])]; e }], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let st = sc.initial_state();
        assert_eq!(sc.pick(&st, [1.5, -10.0, 1.5], [0.0, 1.0, 0.0]), Some(0));
        assert_eq!(sc.pick(&st, [1.5, 20.0, 1.5], [0.0, -1.0, 0.0]), Some(1));
        assert_eq!(sc.pick(&st, [10.0, -10.0, 1.5], [0.0, 1.0, 0.0]), None);
    }

    #[test]
    fn a_section_cuts_what_is_drawn_and_clicked_and_closes_the_cut() {
        let mut sc = scene(); // panels 1 (z 3.4 to 6.4) and 2 (z 6.8 to 9.8), 3 m wide
        sc.inset = 0.0;
        let mut s = no_grid(&sc);
        let whole = sc.mesh(&s, &palette());
        s.clip = Some(sc.section([0.0; 3], [1.0; 3]));
        assert_eq!(sc.mesh(&s, &palette()).tris.len(), whole.tris.len(), "at its ends a section cuts nothing");
        // the west half: each of the two panels and the ghost gets one more face
        s.clip = Some(sc.section([0.0; 3], [0.5, 1.0, 1.0]));
        assert_eq!(s.clip.unwrap()[1][0], 1.5);
        let m = sc.mesh(&s, &palette());
        let faces = |m: &Mesh| m.tris.chunks_exact(FLOATS_TRI).filter(|v| v[0] == 1.5 && v[3] == 1.0).count();
        assert_eq!((faces(&whole), faces(&m)), (0, 3 * 6));
        // from the south: the kept half is hit, the other is not; from the east the cut face is
        assert_eq!(sc.pick(&s, [1.0, -9.0, 5.0], [0.0, 1.0, 0.0]), Some(0));
        assert_eq!(sc.pick(&s, [2.0, -9.0, 5.0], [0.0, 1.0, 0.0]), None);
        assert_eq!(sc.hit(&s, [9.0, 0.1, 5.0], [-1.0, 0.0, 0.0], false), Some((7.5, 0)));
        // cut at 5 m height: the upper panel is gone, and "fit" looks at what is left
        s.clip = Some([[-1.0; 3], [9.0, 9.0, 5.0]]);
        assert!(sc.visible(&s, 0) && !sc.visible(&s, 1));
        assert_eq!(sc.visible_bounds(&s).unwrap().1[2], 5.0);
        // never thinner than a fiftieth, even with its sides pushed past each other
        let [lo, hi] = sc.section([0.9; 3], [0.1; 3]);
        assert!((0..3).all(|k| hi[k] > lo[k]));
    }

    #[test]
    fn the_wheel_zooms_to_the_part_under_the_mouse_or_else_to_the_middle() {
        let sc = Scene::new(Data { elements: vec![el("1", "A", 0.0, 2), el("2", "A", 6.0, 2)], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let s = sc.initial_state();
        let mid = |i: usize| { let (lo, hi) = bounds(&sc.els[i].boxes); scale(add(lo, hi), 0.5) };
        let cam = crate::math::Camera { target: mid(0), yaw: 0.0, pitch: 0.0, dist: 30.0, ortho: false };
        let (x, y) = cam.view_proj(1.0).project(mid(1));
        let y1 = |p: V3| p[1]; // looking north: how deep the point lies
        // the second part, on its near face
        let p = sc.zoom_point(&s, &cam, cam.ray(x, y, 1.0));
        assert!((p[0] - mid(1)[0]).abs() < 0.1 && y1(p) < y1(mid(1)), "{p:?}");
        // beside both: the part in the middle of the picture
        let sky = cam.ray(0.0, 0.95, 1.0);
        let p = sc.zoom_point(&s, &cam, sky);
        assert!((p[0] - mid(0)[0]).abs() < 1e-3 && y1(p) < y1(mid(0)), "{p:?}");
        // nothing there either: what the camera looks at
        let away = crate::math::Camera { target: [500.0, 0.0, 0.0], ..cam };
        assert_eq!(sc.zoom_point(&s, &away, away.ray(0.0, 0.0, 1.0)), away.target);
    }

    #[test]
    fn a_part_that_fills_the_picture_does_not_flash_when_hovered() {
        let flat = |p: V3| Some((p[0], p[2])); // seen from the south, 2 units wide and high
        let calm = |w: f32, h: f32| hover_calm(&[cuboid([0.0; 3], [w, 0.1, h])], flat);
        assert_eq!((calm(0.2, 0.3), calm(1.0, 1.0)), (0.0, 1.0));
        assert!(calm(0.4, 1.0) > 0.4 && calm(0.4, 1.0) < 0.6, "between the two it fades");
        assert_eq!(calm(0.4, 90.0), calm(0.4, 1.0), "what is outside the picture does not count");
        assert_eq!(hover_calm(&[cuboid([0.0; 3], [0.1; 3])], |_| None), 1.0);
        // the large one keeps its colour; a small one turns lighter
        let sc = Scene::new(Data { elements: vec![el("1", "A", 0.0, 2)], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        for mode in [Mode::Shaded, Mode::Hologram] {
            let still = State { mode, ..sc.initial_state() };
            let at = |hover_calm: f32| sc.mesh(&State { hover: Some(0), hover_calm, ..still.clone() }, &palette()).tris;
            assert!(at(1.0) == sc.mesh(&still, &palette()).tris && at(0.0) != at(1.0), "{mode:?}");
        }
    }

    #[test]
    fn a_hovered_element_alone_is_the_same_as_in_the_whole_model() {
        let mut tri = el("3", "A", 0.0, 1);
        tri.tris = [[0.0f32, 0.0, 0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.0, 0.0, 1.0]].concat();
        tri.edges = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let sc = Scene::new(Data { elements: vec![el("1", "A", 0.0, 2), el("2", "A", 3.0, 0), tri, el("4", "B", 0.0, 3)], select: None, inset: 0.15, colour_by: None, stages: vec![] });
        for mode in [Mode::Shaded, Mode::Wireframe, Mode::XRay, Mode::Hologram] {
            for clip in [None, Some([[-1.0; 3], [9.0, 0.1, 5.0]])] {
                let calm = State { mode, clip, ..sc.initial_state() };
                let before = sc.mesh(&calm, &palette());
                for i in 0..4 {
                    let s = State { hover: Some(i), ..calm.clone() };
                    let (whole, one) = (sc.mesh(&s, &palette()), sc.mesh_of(&s, &palette(), Some(i)));
                    assert_eq!(whole.spans, before.spans, "hovering moves nothing");
                    // writing just that element into the old mesh gives the new one
                    let (mut tris, mut lines, [a, b, c, d]) = (before.tris.clone(), before.lines.clone(), before.spans[i]);
                    assert!(b > a || d > c, "{mode:?} element {i} is drawn");
                    tris[a..b].copy_from_slice(&one.tris);
                    lines[c..d].copy_from_slice(&one.lines);
                    assert!(tris == whole.tris && lines == whole.lines, "{mode:?} element {i}");
                }
            }
        }
    }

    fn with_props(id: &str, props: &[(&str, &str)]) -> El {
        let mut e = el(id, "A", 3.4, 2);
        e.props = props.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        e
    }

    #[test]
    fn colour_by_a_column_sorts_counts_and_folds_past_three_into_other() {
        let types = ["Door", "Door", "Door", "Corner", "Corner", "Spandrel", "Glass", "Roof"];
        let els: Vec<El> = types.iter().enumerate().map(|(i, t)| with_props(&i.to_string(), &[("type", t), ("id", &i.to_string())])).collect();
        let sc = Scene::new(Data { elements: els, select: None, inset: 0.0, colour_by: None, stages: vec![] });
        assert_eq!(sc.columns(), vec!["type".to_string(), "id".to_string()]);
        let c = sc.colouring("type", &palette()).unwrap();
        assert!(!c.ordered);
        assert_eq!(c.values[0], ("Door".to_string(), 3));
        assert_eq!(c.values[1], ("Corner".to_string(), 2));
        assert_eq!(c.colours[0], palette().cat[0]);
        assert_eq!(c.colours[3], palette().other, "the fourth value shares the 'other' grey");
        assert_eq!(c.of[0], Some(0));
    }

    #[test]
    fn many_numbers_are_coloured_in_five_ranges() {
        let mut els: Vec<El> = (0..40).map(|i| with_props(&i.to_string(), &[("minutes", &(i * 2).to_string()), ("Tag", &i.to_string())])).collect();
        els.push(with_props("40", &[("minutes", "78"), ("Tag", "40")]));
        let sc = Scene::new(Data { elements: els, select: None, inset: 0.0, colour_by: None, stages: vec![] });
        assert!(sc.columns().contains(&"minutes".to_string()), "40 different numbers can still colour the model");
        assert!(!sc.columns().contains(&"Tag".to_string()), "one whole number per element is a mark");
        let c = sc.colouring("minutes", &palette()).unwrap();
        assert_eq!(c.values.len(), 5);
        assert_eq!(c.values[0].0, "0 – 15.6");
        assert_eq!(c.values.iter().map(|v| v.1).sum::<usize>(), 41);
        assert_eq!((c.of[0], c.of[39]), (Some(0), Some(4)), "the top value falls in the last range");
    }

    #[test]
    fn numbers_keep_their_order_light_to_dark() {
        let els: Vec<El> = ["10", "2", "2", "1"].iter().enumerate().map(|(i, l)| with_props(&i.to_string(), &[("level", l)])).collect();
        let sc = Scene::new(Data { elements: els, select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let c = sc.colouring("level", &palette()).unwrap();
        assert!(c.ordered);
        let order: Vec<&str> = c.values.iter().map(|(v, _)| v.as_str()).collect();
        assert_eq!(order, vec!["1", "2", "10"], "as numbers, not as text");
        assert_eq!(c.colours[0], [0.8; 3]);
        assert_eq!(c.colours[2], [0.0; 3]);
    }

    #[test]
    fn ctrl_click_adds_and_removes_and_a_value_selects_its_group() {
        let els: Vec<El> = ["A", "B", "A"].iter().enumerate().map(|(i, b)| with_props(&i.to_string(), &[("block", b)])).collect();
        let sc = Scene::new(Data { elements: els, select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let mut st = sc.initial_state();
        st.click(Some(0), false);
        st.click(Some(1), true);
        assert_eq!(st.selected, vec![0, 1]);
        st.click(Some(0), true);
        assert_eq!(st.selected, vec![1]);
        st.click(None, false);
        assert!(st.selected.is_empty());
        st.select_all(sc.with_value(&st, "block", "A"), false);
        assert_eq!(st.selected, vec![0, 2]);
        assert_eq!(st.current(), Some(2));
    }

    #[test]
    fn x_ray_and_wireframe_change_what_is_solid() {
        let sc = scene();
        let mut st = no_grid(&sc);
        st.selected = vec![0];
        st.mode = Mode::XRay;
        let m = sc.mesh(&st, &palette());
        assert_eq!(m.ghost_tri_start, 36, "only the selected element is solid, no cores");
        st.mode = Mode::Wireframe;
        let m = sc.mesh(&st, &palette());
        assert!(m.tris.is_empty(), "wireframe draws no faces");
        assert_eq!(m.lines.len() / FLOATS_LINE, 3 * 24);
        st.grid = true;
        assert!(sc.mesh(&st, &palette()).lines.len() / FLOATS_LINE > 3 * 24, "the grid adds lines");
    }

    #[test]
    fn a_stage_picked_in_the_charts_leaves_the_rest_as_ghosts() {
        let mut a = el("1", "A", 0.0, 1);
        a.stage = "Cut".into();
        let mut b = el("2", "A", 3.0, 2);
        b.stage = "Ship".into();
        let sc = Scene::new(Data { elements: vec![a, b], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let mut s = sc.initial_state();
        assert!(sc.pickable(&s, 1) && !sc.ghosted(&s, 1));
        s.only = Some(Only { stages: vec!["Cut".into()], paint: None });
        assert!(!sc.ghosted(&s, 0) && sc.ghosted(&s, 1));
        assert!(sc.pickable(&s, 0) && !sc.pickable(&s, 1), "a ghost is not in the way of a click");
    }

    #[test]
    fn stages_have_their_own_colours_and_what_has_not_started_is_a_ghost() {
        let mk = |id: &str, x: f32, g: u8, st: &str| { let mut e = el(id, "A", x, g); e.stage = st.into(); e };
        let stages = vec![("Waiting".to_string(), "#cccccc".to_string()), ("Cut".into(), "#ff0000".into()), ("Ship".into(), "#00ff00".into())];
        let sc = Scene::new(Data { elements: vec![mk("1", 0.0, 0, "Waiting"), mk("2", 3.0, 1, "Cut"), mk("3", 6.0, 2, "Ship")], select: None, inset: 0.15, colour_by: None, stages });
        let (p, mut s) = (palette(), sc.initial_state());
        assert_eq!((sc.colour_of(&s, &p, 1), sc.colour_of(&s, &p, 2)), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        assert!(sc.ghosted(&s, 0) && sc.pickable(&s, 0), "a ghost, but it can still be clicked");
        assert!(!sc.ghosted(&s, 1));
        // everything that got at least as far as Cut, in Cut's colour
        s.only = Some(Only { stages: vec!["Cut".into(), "Ship".into()], paint: Some("#ff0000".into()) });
        assert_eq!(sc.colour_of(&s, &p, 2), [1.0, 0.0, 0.0]);
        assert!(sc.ghosted(&s, 0) && !sc.pickable(&s, 0));
        s.only = None;
        s.selected = vec![0];
        assert!(!sc.ghosted(&s, 0), "a selected one is solid");
        assert_eq!(hex("#0e8f55").map(|c| (c[1] * 255.0).round()), Some(143.0));
        assert_eq!((hex("red"), hex("#12é45")), (None, None));
    }

    #[test]
    fn a_hologram_lights_what_moved_on_and_flies_in_what_got_done() {
        let stages = vec![("Waiting".to_string(), "#cccccc".to_string()), ("Cut".into(), "#ff0000".into()), ("Ship".into(), "#00ff00".into())];
        let mut parts: Vec<El> = (0..4).map(|i| el(&i.to_string(), "A", i as f32 * 3.0, 0)).collect();
        parts[1].boxes = vec![cuboid([20.0, 0.0, 0.0], [21.0, 0.2, 3.0])]; // stands to one side
        let mut sc = Scene::new(Data { elements: parts, select: None, inset: 0.0, colour_by: None, stages });
        let to = |g: [u8; 4]| g.map(|g| (g, ["Waiting", "Cut", "Ship", "", ""][g as usize].to_string())).to_vec();
        sc.set_states_at(to([1, 2, 0, 3]), 10.0).unwrap();
        assert_eq!(sc.progress(), [1, 1, 1], "a filtered one is not counted");
        assert_eq!((sc.moved[0], sc.moved[2]), ((10.0, false), (LONG_AGO, false)));
        assert_eq!(sc.moved[1], (10.25, true), "the second of the step starts later");
        assert_eq!(sc.flight(0)[1..], [0.0; 3], "started: lights up in its place");
        let f = sc.flight(1);
        assert!(f[1] > 1.0 && f[2].abs() < 0.5, "done: comes from outside, {f:?}");

        let (p, mut s) = (palette(), sc.initial_state());
        s.mode = Mode::Hologram;
        s.grid = true;
        let m = sc.mesh(&s, &p);
        assert_eq!((m.tri_flight.len() / 4, m.line_flight.len() / 4), (m.tris.len() / FLOATS_TRI, m.lines.len() / FLOATS_LINE), "one flight a corner");
        assert_eq!(m.line_flight[0], LONG_AGO, "the grid stays put");
        assert_eq!((sc.glow(&s, &p, 0).0, sc.glow(&s, &p, 1).0, sc.glow(&s, &p, 2).0), (HOLO_ACTIVE, HOLO_DONE, HOLO_COMING));
        // done is a solid block, on its way see-through, to come an outline
        assert_eq!([0, 1, 2, 3].map(|i| sc.holo_layer(&s, i)), [1, 0, 2, 2]);
        assert_eq!((m.solid_tris, m.ghost_tri_start), (36, 72), "the solid ones come first");
        s.selected = vec![0];
        assert_eq!(sc.holo_layer(&s, 0), 0, "selected: solid whatever its stage");
        s.selected.clear();
        // a stage picked in the strip shows in its own colour
        s.only = Some(Only { stages: vec!["Cut".into()], paint: None });
        assert_eq!(sc.glow(&s, &p, 0).0, neon([1.0, 0.0, 0.0]));
        // back in time nothing flies
        sc.set_states_at(to([0, 1, 0, 3]), 20.0).unwrap();
        assert!(sc.moved.iter().all(|m| *m == (LONG_AGO, false)));
    }

    #[test]
    fn a_railing_has_its_edges_closer_together_than_a_wall_and_grey_stays_calm() {
        let mut parts = vec![el("wall", "A", 0.0, 2), el("railing", "A", 4.0, 2)];
        parts[0].boxes = vec![cuboid([0.0; 3], [10.0, 0.3, 3.0])];
        parts[1].boxes = (0..100).map(|i| cuboid([i as f32 * 0.1, 0.0, 4.0], [i as f32 * 0.1 + 0.02, 0.02, 5.0])).collect();
        let sc = Scene::new(Data { elements: parts, select: None, inset: 0.0, colour_by: None, stages: vec![] });
        assert!(sc.gaps[0][0] > 1.0 && sc.gaps[1][0] < 0.03, "metres against centimetres: {:?}", sc.gaps);
        assert!(sc.gaps[1][1] > 0.15, "a ghost of the railing is only its outline: {:?}", sc.gaps[1]);
        let mut s = sc.initial_state();
        (s.mode, s.grid) = (Mode::Hologram, true);
        let m = sc.mesh(&s, &palette());
        assert_eq!(m.line_gap.len(), m.lines.len() / FLOATS_LINE, "one gap a line end");
        assert_eq!(m.line_gap[0], 0.0, "the grid never fades");
        // white is for the selection: neither a light nor a dark grey may look like it
        for g in [0.2, 0.55, 0.95] {
            assert!(neon([g; 3]).iter().all(|v| *v < 0.75), "grey {g}: {:?}", neon([g; 3]));
        }
        assert_eq!(neon([1.0, 0.0, 0.0])[0], 1.0, "a real colour stays as bright as before");
    }

    #[test]
    fn flying_to_a_part_turns_until_nothing_is_in_front_of_it() {
        // 1 stands at 0; the camera looks along the x axis at it and 2 is in between
        let mut wall = el("2", "A", 0.0, 2);
        wall.boxes = vec![cuboid([-8.2, -1.0, 0.0], [-8.0, 1.2, 3.0])];
        let sc = Scene::new(Data { elements: vec![el("1", "A", 0.0, 2), wall], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let mut s = sc.initial_state();
        s.selected = vec![0];
        let (lo, hi) = sc.selection_bounds(&s).unwrap();
        let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let along = std::f32::consts::FRAC_PI_2;
        let mut cam = crate::math::Camera { target: mid, yaw: along, pitch: 0.0, dist: 20.0, ortho: false };
        assert!(sc.in_the_way(&s, &cam, 0) > 0);
        sc.turn_to_see(&s, &mut cam, 0);
        assert!((cam.yaw - along).abs() > 0.1 && sc.in_the_way(&s, &cam, 0) == 0);
        // a ghost hides nothing, so the view then stays as it is
        s.only = Some(Only { stages: vec!["none".into()], paint: None });
        cam.yaw = along;
        sc.turn_to_see(&s, &mut cam, 0);
        assert_eq!(cam.yaw, along);
    }

    #[test]
    fn stacked_volumes_get_no_grey_core_but_a_skin_of_panels_does() {
        let module = |x: f32| {
            let mut e = el(&format!("m{x}"), "T1", 0.0, 0);
            e.boxes = vec![cuboid([x, 0.0, 0.0], [x + 3.6, 7.2, 3.1])];
            e
        };
        let sc = Scene::new(Data { elements: vec![module(0.0), module(3.6)], select: None, inset: 0.15, colour_by: None, stages: vec![] });
        assert!(!sc.buildings[0].skin);
        let beam = |y: f32| {
            let mut e = el(&format!("b{y}"), "H", 0.0, 0);
            e.boxes = vec![cuboid([0.0, y, 8.6], [7.2, y + 0.18, 9.0])];
            e
        };
        let frame = Scene::new(Data { elements: vec![beam(0.0), beam(6.0)], select: None, inset: 0.15, colour_by: None, stages: vec![] });
        assert!(!frame.buildings[0].skin, "beams are thin but lie down");
        let panels = Scene::new(Data { elements: vec![el("1", "A", 0.0, 0), el("2", "A", 3.0, 0)], select: None, inset: 0.15, colour_by: None, stages: vec![] });
        assert!(panels.buildings[0].skin);
    }

    #[test]
    fn glass_parts_are_lighter_and_have_no_edges() {
        let mut e = el("1", "A", 0.0, 2);
        e.boxes = vec![cuboid([0.0; 3], [0.1, 0.2, 3.0]), cuboid([0.1, 0.05, 0.1], [2.9, 0.08, 2.9])];
        e.glass = vec![false, true];
        let sc = Scene::new(Data { elements: vec![e], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let m = sc.mesh(&no_grid(&sc), &palette());
        assert_eq!(m.tris.len() / FLOATS_TRI, 2 * 36);
        assert_eq!(m.lines.len() / FLOATS_LINE, 24, "edges only on the frame");
        let frame_red = m.tris[6];
        let glass_red = m.tris[36 * FLOATS_TRI + 6];
        assert!(glass_red > frame_red, "glass is the lighter shade of the panel colour");
    }

    #[test]
    fn the_core_sits_inside_the_panels_even_with_fins() {
        // a 10 x 6 block: a south panel with a fin standing 0.3 out, a north, an east and a west panel
        let mut els = Vec::new();
        for (id, lo, hi) in [
            ("s", [0.0, -0.3, 0.0], [10.0, 0.15, 3.0]),
            ("n", [0.0, 5.85, 0.0], [10.0, 6.0, 3.0]),
            ("w", [0.0, 0.0, 0.0], [0.15, 6.0, 3.0]),
            ("e", [9.85, 0.0, 0.0], [10.0, 6.0, 3.0]),
        ] {
            let mut e = el(id, "A", 0.0, 2);
            e.boxes = vec![cuboid(lo, hi)];
            els.push(e);
        }
        let sc = Scene::new(Data { elements: els, select: None, inset: 0.15, colour_by: None, stages: vec![] });
        let (lo, hi) = sc.buildings[0].core.unwrap();
        assert_eq!((lo[0], lo[1]), (0.15, 0.15), "behind the panels' inner faces, not the fin");
        assert_eq!((hi[0], hi[1]), (9.85, 5.85));
    }

    /// The "SFM1" triangles for some elements: each a list of solid and glass triangles.
    fn sfm(elements: &[(Vec<[V3; 3]>, Vec<[V3; 3]>)]) -> Vec<u8> {
        let mut b = b"SFM1".to_vec();
        b.extend_from_slice(&(elements.len() as u32).to_le_bytes());
        for (solid, glass) in elements {
            for list in [solid, glass] {
                b.extend_from_slice(&(list.len() as u32).to_le_bytes());
                for v in list.iter().flatten().flatten() {
                    b.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        b
    }

    /// A box as 12 triangles.
    fn box_tris(lo: V3, hi: V3) -> Vec<[V3; 3]> {
        let c = cuboid(lo, hi);
        FACES.iter().flat_map(|f| [[c[f[0]], c[f[1]], c[f[2]]], [c[f[0]], c[f[2]], c[f[3]]]]).collect()
    }

    #[test]
    fn a_gltf_mesh_is_drawn_picked_and_outlined() {
        let mut sc = Scene::new(Data { elements: vec![el("1", "A", 0.0, 2), el("2", "A", 0.0, 1)], select: None, inset: 0.0, colour_by: None, stages: vec![] });
        let glass = vec![[[0.5, 0.1, 0.5], [2.5, 0.1, 0.5], [2.5, 0.1, 2.5]]];
        assert_eq!(sc.set_meshes(&sfm(&[(box_tris([0.0, 0.0, 0.0], [3.0, 0.2, 3.0]), glass), (vec![], vec![])])), Ok(13));
        let e = &sc.els[0];
        assert_eq!((e.tris.len() / 6, e.glass_from), (39, 36));
        assert_eq!(e.edges.len() / 6, 12, "a box shows its 12 edges, not the face diagonals");
        // drawn as triangles, glass the lighter shade
        let st = no_grid(&sc);
        let m = sc.mesh(&st, &palette());
        assert!(m.tris.len() / FLOATS_TRI >= 39);
        assert!(m.tris[36 * FLOATS_TRI + 6] > m.tris[6]);
        // a ray from the front hits it; one beside the box misses
        assert_eq!(sc.pick(&st, [1.5, -10.0, 1.5], [0.0, 1.0, 0.0]), Some(0));
        let mut only_first = st.clone();
        only_first.hidden[1] = true;
        assert_eq!(sc.pick(&only_first, [4.0, -10.0, 1.5], [0.0, 1.0, 0.0]), None);
        // the wrong count is refused
        assert!(sc.set_meshes(&sfm(&[(vec![], vec![])])).is_err());
    }
}
