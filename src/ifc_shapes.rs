// Milestone 10: shapes in IFC models from design tools.
//
// stageflow's own model is made of rectangles pushed into 3D, and the first
// reader only read those. Models from Revit, ArchiCAD, Tekla and the like use
// many more kinds of shape. This file turns the common ones into triangles:
// - extrusions of any outline: rectangles, circles, steel sections (I, L, U, T,
//   C, Z), and free outlines made of lines and arcs, with holes
// - shared shapes: a shape stored once (IfcRepresentationMap) and placed many
//   times (IfcMappedItem), each time with its own position and scale
// - faceted solids and surface models (faces with holes)
// - IFC4 triangle and polygon meshes (IfcTriangulatedFaceSet, IfcPolygonalFaceSet)
// - outlines turned around an axis (IfcRevolvedAreaSolid)
// - a solid cut by another (IfcBooleanClippingResult): drawn uncut
// Openings are not cut out of walls, and curved (NURBS) surfaces are not read:
// an item it can't read is counted, never guessed.

use std::collections::HashMap;
use std::f64::consts::TAU;

use crate::ifc::{add, cross, dot, scale, unit_vec, Entity, Frame, Reader, Val, V3};

pub type Tri = [V3; 3];
type P2 = [f64; 2];
/// An outline with its holes: the first ring is the outside.
pub type Poly = Vec<Vec<P2>>;

/// Triangles of one shape: solid ones and see-through ones (glass).
#[derive(Debug, Default, Clone)]
pub struct Shape {
    pub solid: Vec<Tri>,
    pub glass: Vec<Tri>,
}

impl Shape {
    /// Add another shape, moved by `f`.
    pub fn add(&mut self, other: &Shape, f: &Frame) {
        let t = |tri: &Tri| [f.point(tri[0]), f.point(tri[1]), f.point(tri[2])];
        self.solid.extend(other.solid.iter().map(t));
        self.glass.extend(other.glass.iter().map(t));
    }
    pub fn is_empty(&self) -> bool {
        self.solid.is_empty() && self.glass.is_empty()
    }
}

/// Cache of shared shapes: each IfcRepresentationMap is read once (None: unreadable).
pub type MapCache = HashMap<u32, Option<Shape>>;

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn num(v: &Val) -> Option<f64> {
    match v {
        Val::Num(n) => Some(*n),
        Val::Typed(_, b) => num(b),
        _ => None,
    }
}
fn list(v: Option<&Val>) -> &[Val] {
    match v {
        Some(Val::List(l)) => l,
        _ => &[],
    }
}
fn id(v: &Val) -> Option<u32> {
    if let Val::Ref(i) = v { Some(*i) } else { None }
}
/// A STEP boolean: .F. is false, anything else (.T., unset) true.
fn truth(v: Option<&Val>) -> bool {
    !matches!(v, Some(Val::Enum(e)) if e == "F")
}
fn text(v: Option<&Val>) -> &str {
    match v {
        Some(Val::Str(s)) => s,
        _ => "",
    }
}

/// Points along a full circle or ellipse.
fn ellipse(a: f64, b: f64) -> Vec<P2> {
    let n = 32;
    (0..n).map(|k| {
        let t = TAU * k as f64 / n as f64;
        [a * t.cos(), b * t.sin()]
    }).collect()
}
fn rect(hx: f64, hy: f64) -> Vec<P2> {
    vec![[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]]
}

/// Remove repeated points and a closing point equal to the first.
fn clean(mut pts: Vec<P2>) -> Vec<P2> {
    let close = |a: P2, b: P2| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    pts.dedup_by(|b, a| close(*a, *b));
    while pts.len() > 1 && close(pts[0], *pts.last().unwrap()) {
        pts.pop();
    }
    pts
}

fn area2(ring: &[usize], p: &[P2]) -> f64 {
    let mut s = 0.0;
    for i in 0..ring.len() {
        let (a, b) = (p[ring[i]], p[ring[(i + 1) % ring.len()]]);
        s += a[0] * b[1] - b[0] * a[1];
    }
    s
}

fn cross2(o: P2, a: P2, b: P2) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// True if segments ab and cd cross (touching at an end does not count).
fn segments_cross(a: P2, b: P2, c: P2, d: P2) -> bool {
    let (d1, d2) = (cross2(a, b, c), cross2(a, b, d));
    let (d3, d4) = (cross2(c, d, a), cross2(c, d, b));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Cut an outline with holes into triangles. Returns indexes into the rings
/// joined end to end. Each hole is joined to the outside by a thin cut (a
/// "bridge"), then triangles are clipped off the corners one by one ("ear clipping").
pub fn triangulate(poly: &Poly) -> Vec<[usize; 3]> {
    let flat: Vec<P2> = poly.concat();
    if poly.is_empty() || poly[0].len() < 3 {
        return vec![];
    }
    let mut start = 0;
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for r in poly {
        rings.push((start..start + r.len()).collect());
        start += r.len();
    }
    let mut outer = rings[0].clone();
    if area2(&outer, &flat) < 0.0 {
        outer.reverse(); // outside counter-clockwise
    }
    let mut holes: Vec<Vec<usize>> = rings[1..]
        .iter()
        .filter(|h| h.len() >= 3)
        .map(|h| {
            let mut h = h.clone();
            if area2(&h, &flat) > 0.0 {
                h.reverse(); // holes clockwise
            }
            h
        })
        .collect();
    let max_x = |h: &Vec<usize>| h.iter().map(|&i| flat[i][0]).fold(f64::MIN, f64::max);
    holes.sort_by(|a, b| max_x(b).total_cmp(&max_x(a)));
    for h in holes {
        outer = bridge(outer, &h, &flat);
    }
    ear_clip(outer, &flat)
}

/// Join a hole to the outline: from the hole's rightmost point to the nearest
/// outline point that can be reached without crossing an edge.
fn bridge(outer: Vec<usize>, hole: &[usize], p: &[P2]) -> Vec<usize> {
    let hi = (0..hole.len()).max_by(|&a, &b| p[hole[a]][0].total_cmp(&p[hole[b]][0])).unwrap();
    let hv = p[hole[hi]];
    let mut order: Vec<usize> = (0..outer.len()).collect();
    let d = |i: usize| {
        let q = p[outer[i]];
        (q[0] - hv[0]).powi(2) + (q[1] - hv[1]).powi(2)
    };
    order.sort_by(|&a, &b| d(a).total_cmp(&d(b)));
    let edges = |ring: &[usize]| -> Vec<(P2, P2)> { (0..ring.len()).map(|i| (p[ring[i]], p[ring[(i + 1) % ring.len()]])).collect() };
    let all: Vec<(P2, P2)> = edges(&outer).into_iter().chain(edges(hole)).collect();
    let oi = order
        .iter()
        .copied()
        .find(|&i| !all.iter().any(|&(a, b)| segments_cross(hv, p[outer[i]], a, b)))
        .unwrap_or(order[0]);
    let mut out = outer[..=oi].to_vec();
    for k in 0..=hole.len() {
        out.push(hole[(hi + k) % hole.len()]);
    }
    out.push(outer[oi]);
    out.extend_from_slice(&outer[oi + 1..]);
    out
}

fn ear_clip(mut v: Vec<usize>, p: &[P2]) -> Vec<[usize; 3]> {
    let mut out = Vec::new();
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for &i in &v {
        for k in 0..2 {
            lo[k] = lo[k].min(p[i][k]);
            hi[k] = hi[k].max(p[i][k]);
        }
    }
    let eps = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2)) * 1e-12;
    let same = |a: P2, b: P2| (a[0] - b[0]).abs() <= 1e-12 && (a[1] - b[1]).abs() <= 1e-12;
    let mut i = 0;
    let mut misses = 0;
    while v.len() > 3 {
        let n = v.len();
        let (ia, ib, ic) = (v[(i + n - 1) % n], v[i % n], v[(i + 1) % n]);
        let (a, b, c) = (p[ia], p[ib], p[ic]);
        let turn = cross2(a, b, c);
        if turn.abs() <= eps {
            // a straight-through or doubled point: drop it, no triangle needed
            v.remove(i % n);
            misses = 0;
            continue;
        }
        let ear = turn > 0.0
            && !v.iter().any(|&j| {
                let q = p[j];
                if same(q, a) || same(q, b) || same(q, c) {
                    return false;
                }
                cross2(a, b, q) > eps && cross2(b, c, q) > eps && cross2(c, a, q) > eps
            });
        if ear || misses > n {
            // with no ear left (a twisted outline) clip anyway, so it always ends
            out.push([ia, ib, ic]);
            v.remove(i % n);
            misses = 0;
        } else {
            i = (i + 1) % n;
            misses += 1;
        }
    }
    if v.len() == 3 && cross2(p[v[0]], p[v[1]], p[v[2]]).abs() > eps {
        out.push([v[0], v[1], v[2]]);
    }
    out
}

/// Triangles of a flat outline in 3D (a face): projected onto its own plane,
/// cut into triangles there, then put back.
pub fn face(rings: &[Vec<V3>]) -> Vec<Tri> {
    let Some(outer) = rings.first().filter(|r| r.len() >= 3) else { return vec![] };
    // Newell's method: the normal of a polygon that may have dents
    let mut n = [0.0; 3];
    for i in 0..outer.len() {
        let (a, b) = (outer[i], outer[(i + 1) % outer.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    if dot(n, n) < 1e-24 {
        return vec![];
    }
    let n = unit_vec(n);
    if outer.len() == 3 && rings.len() == 1 {
        return vec![[outer[0], outer[1], outer[2]]];
    }
    let helper = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = unit_vec(cross(n, helper));
    let w = cross(n, u);
    let poly: Poly = rings.iter().map(|r| r.iter().map(|&q| [dot(q, u), dot(q, w)]).collect()).collect();
    let flat: Vec<V3> = rings.concat();
    triangulate(&poly).into_iter().map(|[a, b, c]| [flat[a], flat[b], flat[c]]).collect()
}

/// An outline pushed along `d`: both caps and the sides.
fn prism(poly: &Poly, d: V3, out: &mut Vec<Tri>) {
    let flat: Vec<P2> = poly.concat();
    let p = |i: usize| [flat[i][0], flat[i][1], 0.0];
    for [a, b, c] in triangulate(poly) {
        out.push([p(a), p(b), p(c)]);
        out.push([add(p(a), d), add(p(c), d), add(p(b), d)]);
    }
    for ring in poly {
        for i in 0..ring.len() {
            let a = [ring[i][0], ring[i][1], 0.0];
            let j = (i + 1) % ring.len();
            let b = [ring[j][0], ring[j][1], 0.0];
            out.push([a, b, add(b, d)]);
            out.push([a, add(b, d), add(a, d)]);
        }
    }
}

/// The 12 triangles of a box from its lowest corner and its sizes.
pub fn cuboid(o: V3, size: V3) -> Vec<Tri> {
    let mut out = Vec::new();
    prism(&vec![vec![[o[0], o[1]], [o[0] + size[0], o[1]], [o[0] + size[0], o[1] + size[1]], [o[0], o[1] + size[1]]]], [0.0, 0.0, size[2]], &mut out);
    out.into_iter().map(|t| t.map(|q| [q[0], q[1], q[2] + o[2]])).collect()
}

impl Reader<'_> {
    /// The triangles of a product's shape, in the product's own coordinates.
    /// Uses the "Body" representations when there are any (not the 2D plan
    /// symbols or axis lines that often sit next to them).
    pub fn shape(&mut self, product_shape: &Val, cache: &mut MapCache) -> Option<Shape> {
        let ents = self.e;
        let reps: Vec<u32> = list(ents.get(&id(product_shape)?)?.args.get(2)).iter().filter_map(id).collect();
        let body: Vec<u32> = reps.iter().copied().filter(|r| ents.get(r).is_some_and(|e| text(e.args.get(1)).eq_ignore_ascii_case("body"))).collect();
        let mut out = Shape::default();
        for r in if body.is_empty() { reps } else { body } {
            if let Some(s) = self.representation(r, 0, cache) {
                out.solid.extend(s.solid);
                out.glass.extend(s.glass);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn representation(&mut self, rep: u32, depth: usize, cache: &mut MapCache) -> Option<Shape> {
        let ents = self.e;
        let e = ents.get(&rep)?;
        let kind = text(e.args.get(2)).to_ascii_lowercase();
        if matches!(kind.as_str(), "curve" | "curve2d" | "curve3d" | "geometricset" | "geometriccurveset" | "annotation2d" | "point" | "pointcloud") {
            return None; // lines and symbols, not solids
        }
        let mut out = Shape::default();
        for item in list(e.args.get(3)).iter().filter_map(id) {
            match self.item(item, depth, cache) {
                Some(s) => {
                    out.solid.extend(s.solid);
                    out.glass.extend(s.glass);
                }
                None => self.parts_skipped += 1,
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// One shape item, in its representation's coordinates.
    fn item(&mut self, item: u32, depth: usize, cache: &mut MapCache) -> Option<Shape> {
        if depth > 8 {
            return None;
        }
        let ents = self.e;
        let e = ents.get(&item)?;
        let tris: Vec<Tri> = match e.kind.as_str() {
            "IFCMAPPEDITEM" => return self.mapped(e, depth, cache),
            "IFCBOOLEANRESULT" | "IFCBOOLEANCLIPPINGRESULT" => return self.item(id(e.args.get(1)?)?, depth + 1, cache),
            "IFCEXTRUDEDAREASOLID" | "IFCEXTRUDEDAREASOLIDTAPERED" => self.extrusion(e)?,
            "IFCREVOLVEDAREASOLID" => self.revolution(e)?,
            "IFCFACETEDBREP" | "IFCFACETEDBREPWITHVOIDS" => self.shell(e.args.first()?)?,
            "IFCSHELLBASEDSURFACEMODEL" | "IFCFACEBASEDSURFACEMODEL" => list(e.args.first()).iter().filter_map(|s| self.shell(s)).flatten().collect(),
            "IFCTRIANGULATEDFACESET" => self.triangle_set(e)?,
            "IFCPOLYGONALFACESET" => self.polygon_set(e)?,
            "IFCBOUNDINGBOX" => {
                let n = |i: usize| e.args.get(i).and_then(num);
                cuboid(self.xyz(e.args.first()?)?, [n(1)?, n(2)?, n(3)?])
            }
            _ => return None,
        };
        if tris.is_empty() {
            return None;
        }
        Some(if self.glass.contains(&item) { Shape { solid: vec![], glass: tris } } else { Shape { solid: tris, glass: vec![] } })
    }

    /// A shared shape placed here: read once, then moved for each use.
    fn mapped(&mut self, e: &Entity, depth: usize, cache: &mut MapCache) -> Option<Shape> {
        let ents = self.e;
        let map_id = id(e.args.first()?)?;
        let map = ents.get(&map_id)?;
        let origin = self.axis(map.args.first()?).unwrap_or(Frame::WORLD);
        let target = self.operator(e.args.get(1)?)?;
        if !cache.contains_key(&map_id) {
            let s = self.representation(id(map.args.get(1)?)?, depth + 1, cache);
            cache.insert(map_id, s);
        }
        let local = cache.get(&map_id)?.as_ref()?;
        let mut out = Shape::default();
        out.add(local, &target.then(&origin));
        Some(out)
    }

    /// IfcCartesianTransformationOperator (2D or 3D, uniform or not): a frame
    /// whose axes are scaled.
    fn operator(&self, v: &Val) -> Option<Frame> {
        let e = self.get(v)?;
        let d = |i: usize| e.args.get(i).and_then(|a| self.xyz(a));
        let o = d(2)?;
        let s = e.args.get(3).and_then(num).unwrap_or(1.0);
        let three = e.kind.contains("3D");
        let z = unit_vec(if three { d(4).unwrap_or([0.0, 0.0, 1.0]) } else { [0.0, 0.0, 1.0] });
        let x0 = d(0).unwrap_or([1.0, 0.0, 0.0]);
        let x = unit_vec(sub(x0, scale(z, dot(x0, z))));
        let mut y = cross(z, x);
        if d(1).is_some_and(|a2| dot(a2, y) < 0.0) {
            y = scale(y, -1.0); // a mirrored copy
        }
        let (s2, s3) = if e.kind.ends_with("NONUNIFORM") {
            let n = |i: usize| e.args.get(i).and_then(num).unwrap_or(s);
            if three { (n(5), n(6)) } else { (n(4), s) }
        } else {
            (s, s)
        };
        Some(Frame { o, x: scale(x, s), y: scale(y, s2), z: scale(z, s3) })
    }

    fn extrusion(&self, e: &Entity) -> Option<Vec<Tri>> {
        let polys = self.profile(e.args.first()?, 0)?;
        let pos = match e.args.get(1) {
            None | Some(Val::Null) => Frame::WORLD,
            Some(v) => self.axis(v)?,
        };
        let d = scale(unit_vec(self.xyz(e.args.get(2)?)?), num(e.args.get(3)?)?);
        let mut out = Vec::new();
        for poly in &polys {
            prism(poly, d, &mut out);
        }
        Some(out.into_iter().map(|t| t.map(|q| pos.point(q))).collect())
    }

    /// An outline turned around an axis, in steps of 15° or less.
    fn revolution(&self, e: &Entity) -> Option<Vec<Tri>> {
        let polys = self.profile(e.args.first()?, 0)?;
        let pos = match e.args.get(1) {
            None | Some(Val::Null) => Frame::WORLD,
            Some(v) => self.axis(v)?,
        };
        let ax = self.get(e.args.get(2)?)?;
        let c = self.xyz(ax.args.first()?)?;
        let k = unit_vec(ax.args.get(1).and_then(|a| self.xyz(a)).unwrap_or([0.0, 0.0, 1.0]));
        let angle = num(e.args.get(3)?)? * self.angle;
        let steps = ((angle.abs() / (TAU / 24.0)).ceil() as usize).max(1);
        // Rodrigues' formula: turn point q by t around the axis through c along k
        let turn = |q: V3, t: f64| {
            let v = sub(q, c);
            let r = add(add(scale(v, t.cos()), scale(cross(k, v), t.sin())), scale(k, dot(k, v) * (1.0 - t.cos())));
            add(c, r)
        };
        let mut out = Vec::new();
        for poly in &polys {
            for ring in poly {
                for s in 0..steps {
                    let (t0, t1) = (angle * s as f64 / steps as f64, angle * (s + 1) as f64 / steps as f64);
                    for i in 0..ring.len() {
                        let (a, b) = ([ring[i][0], ring[i][1], 0.0], [ring[(i + 1) % ring.len()][0], ring[(i + 1) % ring.len()][1], 0.0]);
                        let (a0, b0, a1, b1) = (turn(a, t0), turn(b, t0), turn(a, t1), turn(b, t1));
                        out.push([a0, b0, b1]);
                        out.push([a0, b1, a1]);
                    }
                }
            }
            if angle.abs() < TAU - 1e-6 {
                let flat: Vec<P2> = poly.concat();
                for [a, b, cc] in triangulate(poly) {
                    let p = |i: usize| [flat[i][0], flat[i][1], 0.0];
                    out.push([p(a), p(b), p(cc)]);
                    out.push([turn(p(a), angle), turn(p(cc), angle), turn(p(b), angle)]);
                }
            }
        }
        Some(out.into_iter().map(|t| t.map(|q| pos.point(q))).collect())
    }

    /// The faces of a shell (IfcClosedShell, IfcOpenShell, IfcConnectedFaceSet).
    fn shell(&self, v: &Val) -> Option<Vec<Tri>> {
        let sh = self.get(v)?;
        let mut out = Vec::new();
        for f in list(sh.args.first()) {
            let Some(face_e) = self.get(f) else { continue };
            let mut outer: Option<Vec<V3>> = None;
            let mut holes = Vec::new();
            for (k, b) in list(face_e.args.first()).iter().enumerate() {
                let Some(bound) = self.get(b) else { continue };
                let Some(lp) = bound.args.first().and_then(|l| self.get(l)) else { continue };
                if lp.kind != "IFCPOLYLOOP" {
                    continue;
                }
                let pts: Vec<V3> = list(lp.args.first()).iter().filter_map(|q| self.xyz(q)).collect();
                if bound.kind == "IFCFACEOUTERBOUND" || (k == 0 && outer.is_none() && list(face_e.args.first()).len() == 1) {
                    outer = Some(pts);
                } else {
                    holes.push(pts);
                }
            }
            // a face with only plain bounds: the first is the outside
            let outer = match outer {
                Some(o) => o,
                None if !holes.is_empty() => holes.remove(0),
                None => continue,
            };
            let mut rings = vec![outer];
            rings.extend(holes);
            out.extend(face(&rings));
        }
        Some(out)
    }

    fn point_list(&self, v: &Val) -> Option<Vec<V3>> {
        let e = self.get(v)?;
        list(e.args.first())
            .iter()
            .map(|p| {
                let n = Self::nums(p)?;
                Some([*n.first()?, *n.get(1)?, *n.get(2).unwrap_or(&0.0)])
            })
            .collect()
    }

    fn triangle_set(&self, e: &Entity) -> Option<Vec<Tri>> {
        let pts = self.point_list(e.args.first()?)?;
        let pn: Vec<usize> = Self::nums(e.args.get(4).unwrap_or(&Val::Null)).unwrap_or_default().iter().map(|&x| x as usize).collect();
        let at = |i: f64| -> Option<V3> {
            let i = i as usize;
            let i = if pn.is_empty() { i } else { *pn.get(i.checked_sub(1)?)? };
            pts.get(i.checked_sub(1)?).copied()
        };
        let mut out = Vec::new();
        for t in list(e.args.get(3)) {
            let n = Self::nums(t)?;
            if n.len() == 3 {
                out.push([at(n[0])?, at(n[1])?, at(n[2])?]);
            }
        }
        Some(out)
    }

    fn polygon_set(&self, e: &Entity) -> Option<Vec<Tri>> {
        let pts = self.point_list(e.args.first()?)?;
        let pn: Vec<usize> = Self::nums(e.args.get(3).unwrap_or(&Val::Null)).unwrap_or_default().iter().map(|&x| x as usize).collect();
        let ring = |v: &Val| -> Option<Vec<V3>> {
            Self::nums(v)?
                .iter()
                .map(|&i| {
                    let i = i as usize;
                    let i = if pn.is_empty() { i } else { *pn.get(i.checked_sub(1)?)? };
                    pts.get(i.checked_sub(1)?).copied()
                })
                .collect()
        };
        let mut out = Vec::new();
        for f in list(e.args.get(2)) {
            let Some(fe) = self.get(f) else { continue };
            let mut rings = vec![ring(fe.args.first()?)?];
            for h in list(fe.args.get(1)) {
                if let Some(r) = ring(h) {
                    rings.push(r);
                }
            }
            out.extend(face(&rings));
        }
        Some(out)
    }

    /// A profile (the outline that is pushed or turned) as one or more outlines
    /// with holes, in the solid's coordinates.
    fn profile(&self, v: &Val, depth: usize) -> Option<Vec<Poly>> {
        if depth > 4 {
            return None;
        }
        let e = self.get(v)?;
        let n = |i: usize| e.args.get(i).and_then(num);
        let ring = |v: &Val| -> Option<Vec<P2>> { Some(clean(self.curve(v, 0)?)).filter(|r| r.len() >= 3) };
        // the parameterised shapes, centred on (0,0) before their position is applied
        let shape: Vec<Vec<P2>> = match e.kind.as_str() {
            "IFCARBITRARYCLOSEDPROFILEDEF" => return Some(vec![vec![ring(e.args.get(2)?)?]]),
            "IFCARBITRARYPROFILEDEFWITHVOIDS" => {
                let mut p = vec![ring(e.args.get(2)?)?];
                p.extend(list(e.args.get(3)).iter().filter_map(ring));
                return Some(vec![p]);
            }
            "IFCDERIVEDPROFILEDEF" => {
                let parent = self.profile(e.args.get(2)?, depth + 1)?;
                let op = self.operator(e.args.get(3)?)?;
                return Some(parent.into_iter().map(|poly| poly.into_iter().map(|r| r.into_iter().map(|q| { let t = op.point([q[0], q[1], 0.0]); [t[0], t[1]] }).collect()).collect()).collect());
            }
            "IFCCOMPOSITEPROFILEDEF" => return Some(list(e.args.get(2)).iter().filter_map(|p| self.profile(p, depth + 1)).flatten().collect()),
            "IFCRECTANGLEPROFILEDEF" | "IFCROUNDEDRECTANGLEPROFILEDEF" => vec![rect(n(3)? / 2.0, n(4)? / 2.0)],
            "IFCRECTANGLEHOLLOWPROFILEDEF" => {
                let (hx, hy, t) = (n(3)? / 2.0, n(4)? / 2.0, n(5)?);
                vec![rect(hx, hy), rect(hx - t, hy - t)]
            }
            "IFCCIRCLEPROFILEDEF" => vec![ellipse(n(3)?, n(3)?)],
            "IFCCIRCLEHOLLOWPROFILEDEF" => vec![ellipse(n(3)?, n(3)?), ellipse(n(3)? - n(4)?, n(3)? - n(4)?)],
            "IFCELLIPSEPROFILEDEF" => vec![ellipse(n(3)?, n(4)?)],
            "IFCISHAPEPROFILEDEF" => {
                let (w, d, tw, tf) = (n(3)? / 2.0, n(4)? / 2.0, n(5)? / 2.0, n(6)?);
                vec![vec![[-w, -d], [w, -d], [w, -d + tf], [tw, -d + tf], [tw, d - tf], [w, d - tf], [w, d], [-w, d], [-w, d - tf], [-tw, d - tf], [-tw, -d + tf], [-w, -d + tf]]]
            }
            "IFCLSHAPEPROFILEDEF" => {
                let (d, w, t) = (n(3)?, n(4).unwrap_or(n(3)?), n(5)?);
                let (x, y) = (-w / 2.0, -d / 2.0);
                vec![vec![[x, y], [x + w, y], [x + w, y + t], [x + t, y + t], [x + t, y + d], [x, y + d]]]
            }
            "IFCUSHAPEPROFILEDEF" => {
                let (d, w, tw, tf) = (n(3)? / 2.0, n(4)? / 2.0, n(5)?, n(6)?);
                vec![vec![[-w, -d], [w, -d], [w, -d + tf], [-w + tw, -d + tf], [-w + tw, d - tf], [w, d - tf], [w, d], [-w, d]]]
            }
            "IFCTSHAPEPROFILEDEF" => {
                let (d, w, tw, tf) = (n(3)? / 2.0, n(4)? / 2.0, n(5)? / 2.0, n(6)?);
                vec![vec![[-tw, -d], [tw, -d], [tw, d - tf], [w, d - tf], [w, d], [-w, d], [-w, d - tf], [-tw, d - tf]]]
            }
            "IFCCSHAPEPROFILEDEF" => {
                let (d, w, t, g) = (n(3)? / 2.0, n(4)? / 2.0, n(5)?, n(6).unwrap_or(0.0));
                vec![vec![[-w, -d], [w, -d], [w, -d + g], [w - t, -d + g], [w - t, -d + t], [-w + t, -d + t], [-w + t, d - t], [w - t, d - t], [w - t, d - g], [w, d - g], [w, d], [-w, d]]]
            }
            "IFCZSHAPEPROFILEDEF" => {
                let (d, w, tw, tf) = (n(3)? / 2.0, n(4)?, n(5)? / 2.0, n(6)?);
                vec![vec![[-tw, -d], [w - tw, -d], [w - tw, -d + tf], [tw, -d + tf], [tw, d], [-w + tw, d], [-w + tw, d - tf], [-tw, d - tf]]]
            }
            _ => return None,
        };
        let place = match e.args.get(2) {
            None | Some(Val::Null) => Frame::WORLD,
            Some(v) => self.axis(v)?,
        };
        Some(vec![shape.into_iter().map(|r| r.into_iter().map(|q| { let t = place.point([q[0], q[1], 0.0]); [t[0], t[1]] }).collect()).collect()])
    }

    /// The points along a 2D curve (lines and arcs).
    fn curve(&self, v: &Val, depth: usize) -> Option<Vec<P2>> {
        if depth > 6 {
            return None;
        }
        let e = self.get(v)?;
        let xy = |p: V3| [p[0], p[1]];
        match e.kind.as_str() {
            "IFCPOLYLINE" => Some(list(e.args.first()).iter().filter_map(|q| self.xyz(q)).map(xy).collect()),
            "IFCCOMPOSITECURVE" => {
                let mut out: Vec<P2> = Vec::new();
                for seg in list(e.args.first()) {
                    let s = self.get(seg)?;
                    let mut pts = self.curve(s.args.get(2)?, depth + 1)?;
                    if !truth(s.args.get(1)) {
                        pts.reverse();
                    }
                    out.extend(pts);
                }
                Some(out)
            }
            "IFCTRIMMEDCURVE" => self.trimmed(e),
            "IFCCIRCLE" | "IFCELLIPSE" => {
                let f = self.axis(e.args.first()?)?;
                let a = num(e.args.get(1)?)?;
                let b = if e.kind == "IFCELLIPSE" { num(e.args.get(2)?)? } else { a };
                Some(ellipse(a, b).into_iter().map(|q| xy(f.point([q[0], q[1], 0.0]))).collect())
            }
            "IFCINDEXEDPOLYCURVE" => {
                let pts: Vec<P2> = self.point_list(e.args.first()?)?.into_iter().map(xy).collect();
                let segs = list(e.args.get(1));
                if segs.is_empty() {
                    return Some(pts);
                }
                let mut out = Vec::new();
                for s in segs {
                    let Val::Typed(kind, inner) = s else { continue };
                    let idx: Vec<P2> = Self::nums(inner)?.iter().filter_map(|&i| pts.get((i as usize).checked_sub(1)?).copied()).collect();
                    if kind == "IFCARCINDEX" && idx.len() == 3 {
                        out.extend(arc3(idx[0], idx[1], idx[2]));
                    } else {
                        out.extend(idx);
                    }
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// Part of a circle, ellipse or line, cut at two points or two parameters.
    fn trimmed(&self, e: &Entity) -> Option<Vec<P2>> {
        let basis = self.get(e.args.first()?)?;
        let sense = truth(e.args.get(3));
        let cartesian_first = matches!(e.args.get(4), Some(Val::Enum(m)) if m == "CARTESIAN");
        let trims = |i: usize| list(e.args.get(i));
        match basis.kind.as_str() {
            "IFCCIRCLE" | "IFCELLIPSE" => {
                let f = self.axis(basis.args.first()?)?;
                let ra = num(basis.args.get(1)?)?;
                let rb = if basis.kind == "IFCELLIPSE" { num(basis.args.get(2)?)? } else { ra };
                let from_param = |t: &[Val]| t.iter().find_map(|v| match v {
                    Val::Typed(k, inner) if k == "IFCPARAMETERVALUE" => Some(num(inner)? * self.angle),
                    _ => None,
                });
                let from_point = |t: &[Val]| t.iter().find_map(|v| {
                    let q = sub(self.xyz(v)?, f.o);
                    Some((dot(q, f.y) / rb).atan2(dot(q, f.x) / ra))
                });
                let angle = |t: &[Val]| if cartesian_first { from_point(t).or_else(|| from_param(t)) } else { from_param(t).or_else(|| from_point(t)) };
                let (a1, a2) = (angle(trims(1))?, angle(trims(2))?);
                let mut sweep = if sense { a2 - a1 } else { a1 - a2 };
                while sweep <= 1e-9 {
                    sweep += TAU;
                }
                while sweep > TAU + 1e-9 {
                    sweep -= TAU;
                }
                let n = ((sweep / (TAU / 36.0)).ceil() as usize).max(2);
                Some((0..=n).map(|k| {
                    let t = if sense { a1 + sweep * k as f64 / n as f64 } else { a1 - sweep * k as f64 / n as f64 };
                    let q = f.point([ra * t.cos(), rb * t.sin(), 0.0]);
                    [q[0], q[1]]
                }).collect())
            }
            _ => {
                // a straight line or a polyline: the two trim points if given, else the whole basis
                let p = |t: &[Val]| t.iter().find_map(|v| self.xyz(v)).map(|q| [q[0], q[1]]);
                match (p(trims(1)), p(trims(2))) {
                    (Some(a), Some(b)) => Some(if sense { vec![a, b] } else { vec![b, a] }),
                    _ => self.curve(e.args.first()?, 1),
                }
            }
        }
    }
}

/// Points along the arc that runs from a through b to c.
fn arc3(a: P2, b: P2, c: P2) -> Vec<P2> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-12 {
        return vec![a, b, c];
    }
    let sq = |p: P2| p[0] * p[0] + p[1] * p[1];
    let ux = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
    let uy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
    let r = ((a[0] - ux).powi(2) + (a[1] - uy).powi(2)).sqrt();
    let ang = |p: P2| (p[1] - uy).atan2(p[0] - ux);
    let (t0, tb, t2) = (ang(a), ang(b), ang(c));
    let ccw = cross2(a, b, c) > 0.0;
    let norm = |x: f64| x.rem_euclid(TAU);
    let sweep = if ccw { norm(t2 - t0) } else { -norm(t0 - t2) };
    let _ = tb;
    let n = ((sweep.abs() / (TAU / 36.0)).ceil() as usize).max(2);
    (0..=n).map(|k| {
        let t = t0 + sweep * k as f64 / n as f64;
        [ux + r * t.cos(), uy + r * t.sin()]
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(tris: &[[usize; 3]], p: &[P2]) -> f64 {
        tris.iter().map(|t| cross2(p[t[0]], p[t[1]], p[t[2]]).abs() / 2.0).sum()
    }

    #[test]
    fn a_square_with_a_square_hole_keeps_its_area() {
        let poly: Poly = vec![rect(2.0, 2.0), rect(1.0, 1.0)];
        let flat = poly.concat();
        let t = triangulate(&poly);
        assert!((area(&t, &flat) - 12.0).abs() < 1e-9, "16 - 4 = 12, got {}", area(&t, &flat));
        assert_eq!(t.len(), 8);
    }

    #[test]
    fn an_outline_with_a_dent_is_cut_without_covering_the_dent() {
        // a U shape: 3 x 3 with a 1 x 2 notch from the top
        let poly: Poly = vec![vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [2.0, 3.0], [2.0, 1.0], [1.0, 1.0], [1.0, 3.0], [0.0, 3.0]]];
        let t = triangulate(&poly);
        assert!((area(&t, &poly.concat()) - 7.0).abs() < 1e-9);
        // either way round
        let mut rev = poly.clone();
        rev[0].reverse();
        assert!((area(&triangulate(&rev), &rev.concat()) - 7.0).abs() < 1e-9);
    }

    #[test]
    fn two_holes_and_a_profile_detail_keep_their_area() {
        let mut outer = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 4.0]];
        // a small step in the top edge, like an aluminium profile
        outer.extend([[6.0, 4.0], [6.0, 4.5], [5.0, 4.5], [5.0, 4.0], [0.0, 4.0]]);
        let h1 = vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]];
        let h2 = vec![[7.0, 1.0], [9.0, 1.0], [9.0, 2.0], [7.0, 2.0]];
        let poly: Poly = vec![outer, h1, h2];
        let t = triangulate(&poly);
        assert!((area(&t, &poly.concat()) - (40.0 + 0.5 - 4.0 - 2.0)).abs() < 1e-9, "{}", area(&t, &poly.concat()));
    }

    #[test]
    fn a_three_point_arc_bends_the_right_way() {
        let pts = arc3([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]);
        assert!(pts.iter().all(|p| (p[0].hypot(p[1]) - 1.0).abs() < 1e-9));
        assert!(pts.iter().all(|p| p[1] >= -1e-9), "the upper half");
    }

    #[test]
    fn a_face_in_3d_is_cut_in_its_own_plane() {
        // a 2 x 2 wall face standing up, with a 1 x 1 window hole
        let outer = vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 2.0], [0.0, 0.0, 2.0]];
        let hole = vec![[0.5, 0.0, 0.5], [0.5, 0.0, 1.5], [1.5, 0.0, 1.5], [1.5, 0.0, 0.5]];
        let tris = face(&[outer, hole]);
        let a: f64 = tris.iter().map(|t| { let c = cross(sub(t[1], t[0]), sub(t[2], t[0])); dot(c, c).sqrt() / 2.0 }).sum();
        assert!((a - 3.0).abs() < 1e-9, "{a}");
        assert!(tris.iter().flatten().all(|p| p[1] == 0.0));
    }
}
