// Milestone 8: IFC, the open file format for building models.
//
// An IFC file is a text file in the STEP format (ISO 10303-21). Every line is one
// numbered object, and objects point at each other by number:
//
//   #120=IFCCARTESIANPOINT((3.75,0.075,0.));
//   #121=IFCAXIS2PLACEMENT3D(#120,#3,#4);        where it is and which way it faces
//   #122=IFCLOCALPLACEMENT(#88,#121);            ... relative to its storey (#88)
//   #126=IFCPLATE('0dw...',$,'A-L05-0001',$,'Unitised panel',#122,#125,'1',.CURTAIN_PANEL.);
//
// This file does both directions for the façade dataset:
//   - `write_facade_model` writes a synthetic model: three blocks, a storey per
//     level, one panel (IfcPlate) per unit, each panel carrying its unit's GUID.
//   - `read_model` reads any IFC file back (a small STEP parser), follows the
//     placements and the spatial tree (site > building > storey > element) and
//     turns each element's shape into 3D corner points for the 3D view.
//
// The reader understands the shapes this tool writes (extruded rectangles, the
// usual shape of panels, walls and slabs). Other shapes are counted and skipped.
// Power BI equivalent: the 3D model visual, matched to the Units table by GUID.

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fs;
use std::path::Path;

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::model::Unit;

// ------------------------------------------------------------------ GUIDs

/// The 64 characters IFC uses to write a 128-bit GUID in 22 characters.
const GUID_CHARS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";

/// 128 bits -> 22 characters: 2 bits in the first character, then 21 × 6 bits.
pub fn guid_compress(n: u128) -> String {
    let mut s = String::with_capacity(22);
    s.push(GUID_CHARS[(n >> 126) as usize] as char);
    for i in (0..21).rev() {
        s.push(GUID_CHARS[((n >> (6 * i)) & 63) as usize] as char);
    }
    s
}

/// The reverse: 22 characters -> 128 bits. None if it isn't a valid IFC GUID.
pub fn guid_expand(s: &str) -> Option<u128> {
    if s.len() != 22 {
        return None;
    }
    let mut n: u128 = 0;
    for (i, b) in s.bytes().enumerate() {
        let v = GUID_CHARS.iter().position(|&c| c == b)? as u128;
        if i == 0 && v > 3 {
            return None;
        }
        n = (n << 6) | v;
    }
    Some(n)
}

/// A GUID as 32 lowercase hex digits, the form the units file uses.
pub fn guid_hex(n: u128) -> String {
    format!("{n:032x}")
}

/// "67E92D78-FD76-..." or "67e92d78fd76..." -> the same 32 lowercase hex digits.
/// Milestone 11: an items value as the key it matches elements by. A GlobalId
/// may be written as design tools show it (22 characters) or as 32 hex digits.
pub fn link_key(s: &str) -> String {
    let t = s.trim();
    if t.len() == 22 {
        if let Some(n) = guid_expand(t) {
            return guid_hex(n);
        }
    }
    normalise_hex(t)
}

pub fn normalise_hex(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_lowercase()
}

// ------------------------------------------------------------------ writing

/// Façade layout, in metres: every block has the same footprint, and the units
/// of one level share its perimeter (fewer units = wider panels).
pub const BLOCK_LONG: f64 = 15.0;
pub const BLOCK_SHORT: f64 = 9.0;
const BLOCK_GAP: f64 = 8.0;
const STOREY_HEIGHT: f64 = 3.4;
const PANEL_HEIGHT: f64 = 3.3;
const PANEL_THICKNESS: f64 = 0.15;
const PANEL_JOINT: f64 = 0.04;

// ------------------------------------------------------------------ panel shapes
//
// Each panel is built from parts the way a real curtain-wall unit is: an aluminium
// frame round the edge, glass set back inside it, and solid infill where the
// panel is not see-through. The panel type decides the layout.

const FRAME: f64 = 0.07; // width of the frame members
const SILL: f64 = 0.10; // the bottom member is a bit deeper
const GLASS: f64 = 0.024; // glass thickness
const GLASS_SET_BACK: f64 = 0.035; // how far the glass sits behind the outer face
const FIN: f64 = 0.22; // how far a corner unit's fins stand out from the face

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    Frame,
    Glass,
    Infill,
}

/// One part of a panel, as a box in the panel's own frame: x along the wall from the
/// panel's centre, y from the outer face (negative = outside) inwards, z up from the floor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub x: (f64, f64),
    pub y: (f64, f64),
    pub z: (f64, f64),
    pub material: Material,
}

/// The parts of a panel `w` wide (the panel thickness and height are fixed).
/// Unitised panel: frame, a transom at 1.0 m, glass above and below.
/// Spandrel panel: frame and solid infill (no glass).
/// Door unit: frame, a door in the middle (glass leaf in its own frame), glass above, infill beside.
/// Corner unit: frame, glass, and two fins standing out from the face.
pub fn panel_parts(panel_type: &str, w: f64) -> Vec<Part> {
    let (t, h) = (PANEL_THICKNESS, PANEL_HEIGHT);
    let (x0, x1) = (-w / 2.0, w / 2.0);
    let face = (-t / 2.0, t / 2.0);
    let glass_y = (-t / 2.0 + GLASS_SET_BACK, -t / 2.0 + GLASS_SET_BACK + GLASS);
    let infill_y = (-t / 2.0 + GLASS_SET_BACK / 2.0, -t / 2.0 + GLASS_SET_BACK / 2.0 + 0.06);
    let part = |x: (f64, f64), y: (f64, f64), z: (f64, f64), material| Part { x, y, z, material };
    let fr = |x: (f64, f64), z: (f64, f64)| part(x, face, z, Material::Frame);
    // the outer frame: two full-height posts, then sill and head between them
    let mut p = vec![
        fr((x0, x0 + FRAME), (0.0, h)),
        fr((x1 - FRAME, x1), (0.0, h)),
        fr((x0 + FRAME, x1 - FRAME), (0.0, SILL)),
        fr((x0 + FRAME, x1 - FRAME), (h - FRAME, h)),
    ];
    let (ix0, ix1) = (x0 + FRAME, x1 - FRAME); // inside the frame
    let glass = |x: (f64, f64), z: (f64, f64)| part(x, glass_y, z, Material::Glass);
    let infill = |x: (f64, f64), z: (f64, f64)| part(x, infill_y, z, Material::Infill);
    match panel_type {
        "Spandrel panel" => p.push(infill((ix0, ix1), (SILL, h - FRAME))),
        "Door unit" => {
            let head = 2.3; // top of the door
            let dw = (ix1 - ix0 - 2.0 * FRAME).min(1.0); // door leaf width
            let (d0, d1) = (-dw / 2.0, dw / 2.0);
            p.push(fr((ix0, ix1), (head, head + FRAME))); // transom over the door
            p.push(glass((ix0, ix1), (head + FRAME, h - FRAME))); // fanlight
            p.push(fr((d0 - FRAME, d0), (SILL, head))); // door frame
            p.push(fr((d1, d1 + FRAME), (SILL, head)));
            p.push(glass((d0, d1), (SILL, head))); // the door leaf
            if d0 - FRAME > ix0 + 1e-6 {
                p.push(infill((ix0, d0 - FRAME), (SILL, head)));
                p.push(infill((d1 + FRAME, ix1), (SILL, head)));
            }
        }
        "Corner unit" => {
            p.push(glass((ix0, ix1), (SILL, h - FRAME)));
            let out = (-t / 2.0 - FIN, -t / 2.0);
            p.push(part((x0, x0 + FRAME), out, (0.0, h), Material::Frame));
            p.push(part((x1 - FRAME, x1), out, (0.0, h), Material::Frame));
        }
        _ => {
            // unitised panel (and anything else): two lites split by a transom
            let tr = 1.0;
            p.push(fr((ix0, ix1), (tr, tr + FRAME)));
            p.push(glass((ix0, ix1), (SILL, tr)));
            p.push(glass((ix0, ix1), (tr + FRAME, h - FRAME)));
        }
    }
    p
}

/// A real number the STEP way: always with a decimal point ("15." not "15").
fn real(x: f64) -> String {
    let x = if x.abs() < 1e-9 { 0.0 } else { x };
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0');
    s.to_string()
}

/// A text value: quotes doubled, and letters beyond ASCII written as \X2\hhhh\X0\.
fn text(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii() => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                out.push_str("\\X2\\");
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("{u:04X}"));
                }
                out.push_str("\\X0\\");
            }
        }
    }
    out.push('\'');
    out
}

/// Collects numbered lines: `add` returns the new object's number.
struct Writer {
    lines: Vec<String>,
    rng: StdRng,
}

impl Writer {
    fn add(&mut self, entity: String) -> usize {
        self.lines.push(entity);
        self.lines.len()
    }
    fn point(&mut self, x: f64, y: f64, z: f64) -> usize {
        self.add(format!("IFCCARTESIANPOINT(({},{},{}))", real(x), real(y), real(z)))
    }
    fn dir(&mut self, x: f64, y: f64, z: f64) -> usize {
        self.add(format!("IFCDIRECTION(({},{},{}))", real(x), real(y), real(z)))
    }
    /// A new GUID for objects that are not units (project, storeys, relationships).
    fn guid(&mut self) -> String {
        text(&guid_compress(self.rng.random::<u128>()))
    }
}

/// The share of `n` panels each side of the perimeter gets, by side length
/// (largest remainder, so the counts always add up to n).
fn panels_per_side(n: usize, sides: &[f64; 4]) -> [usize; 4] {
    let total: f64 = sides.iter().sum();
    let exact: Vec<f64> = sides.iter().map(|l| n as f64 * l / total).collect();
    let mut k: [usize; 4] = [0; 4];
    for i in 0..4 {
        k[i] = exact[i].floor() as usize;
    }
    let mut order: Vec<usize> = (0..4).collect();
    order.sort_by(|&a, &b| (exact[b] - exact[b].floor()).total_cmp(&(exact[a] - exact[a].floor())));
    let mut left = n - k.iter().sum::<usize>();
    for i in order {
        if left == 0 {
            break;
        }
        k[i] += 1;
        left -= 1;
    }
    k
}

/// Write the façade model for these units as an IFC4 file. Every unit becomes one
/// IfcPlate whose GlobalId is the unit's model_guid, which is how the dashboard
/// links a panel back to its row in panels.csv.
pub fn write_facade_model(units: &[Unit], project_name: &str, path: &Path) -> Result<usize, Box<dyn Error>> {
    let mut w = Writer { lines: Vec::new(), rng: StdRng::seed_from_u64(8) };

    // shared geometry and the project set-up
    let origin = w.point(0.0, 0.0, 0.0);
    let z_up = w.dir(0.0, 0.0, 1.0);
    let x_axis = w.dir(1.0, 0.0, 0.0);
    let world = w.add(format!("IFCAXIS2PLACEMENT3D(#{origin},#{z_up},#{x_axis})"));
    let context = w.add(format!("IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#{world},$)"));
    let body = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#{context},$,.MODEL_VIEW.,$)"));
    // surface styles, so other IFC viewers show the frame, the glass (see-through) and the infill
    let mut styles: HashMap<&'static str, usize> = HashMap::new();
    for (key, name, (r, g, b), transparency) in [
        ("frame", "Aluminium frame", (0.55, 0.57, 0.6), 0.0),
        ("glass", "Glass", (0.62, 0.76, 0.86), 0.6),
        ("infill", "Spandrel infill", (0.42, 0.44, 0.47), 0.0),
    ] {
        let c = w.add(format!("IFCCOLOURRGB($,{},{},{})", real(r), real(g), real(b)));
        let shading = w.add(format!("IFCSURFACESTYLESHADING(#{c},{})", real(transparency)));
        styles.insert(key, w.add(format!("IFCSURFACESTYLE({},.BOTH.,(#{shading}))", text(name))));
    }
    let metre = w.add("IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.)".into());
    let unit_set = w.add(format!("IFCUNITASSIGNMENT((#{metre}))"));
    let g = w.guid();
    let project = w.add(format!("IFCPROJECT({g},$,{},$,$,$,$,(#{context}),#{unit_set})", text(project_name)));
    let site_place = w.add(format!("IFCLOCALPLACEMENT($,#{world})"));
    let g = w.guid();
    let site = w.add(format!("IFCSITE({g},$,'Site',$,$,#{site_place},$,$,.ELEMENT.,$,$,$,$,$)"));
    let g = w.guid();
    w.add(format!("IFCRELAGGREGATES({g},$,$,$,#{project},(#{site}))"));

    // the four sides of a block, anticlockwise from the south-west corner: (start, direction, length)
    let sides = [
        ((0.0, 0.0), (1.0, 0.0), BLOCK_LONG),
        ((BLOCK_LONG, 0.0), (0.0, 1.0), BLOCK_SHORT),
        ((BLOCK_LONG, BLOCK_SHORT), (-1.0, 0.0), BLOCK_LONG),
        ((0.0, BLOCK_SHORT), (0.0, -1.0), BLOCK_SHORT),
    ];
    let lengths = [BLOCK_LONG, BLOCK_SHORT, BLOCK_LONG, BLOCK_SHORT];
    let mut dirs: HashMap<(i32, i32), usize> = HashMap::new();
    for (_, (dx, dy), _) in sides {
        let id = w.dir(dx, dy, 0.0);
        dirs.insert((dx as i32, dy as i32), id);
    }

    // block -> level -> units, in unit order
    let mut blocks: BTreeMap<&str, BTreeMap<u8, Vec<&Unit>>> = BTreeMap::new();
    for u in units {
        blocks.entry(&u.block).or_default().entry(u.level).or_default().push(u);
    }

    let mut buildings = Vec::new();
    let mut plates = 0;
    for (bi, (block, levels)) in blocks.iter().enumerate() {
        let x0 = bi as f64 * (BLOCK_LONG + BLOCK_GAP);
        let p = w.point(x0, 0.0, 0.0);
        let a = w.add(format!("IFCAXIS2PLACEMENT3D(#{p},$,$)"));
        let building_place = w.add(format!("IFCLOCALPLACEMENT(#{site_place},#{a})"));
        let g = w.guid();
        let building = w.add(format!(
            "IFCBUILDING({g},$,{},$,$,#{building_place},$,$,.ELEMENT.,$,$,$)",
            text(&format!("Block {block}"))
        ));
        buildings.push(building);

        let mut storeys = Vec::new();
        for (level, list) in levels {
            let z = *level as f64 * STOREY_HEIGHT;
            let p = w.point(0.0, 0.0, z);
            let a = w.add(format!("IFCAXIS2PLACEMENT3D(#{p},$,$)"));
            let storey_place = w.add(format!("IFCLOCALPLACEMENT(#{building_place},#{a})"));
            let g = w.guid();
            let storey = w.add(format!(
                "IFCBUILDINGSTOREY({g},$,{},$,$,#{storey_place},$,$,.ELEMENT.,{})",
                text(&format!("Level {level}")),
                real(z)
            ));
            storeys.push(storey);

            let mut in_storey = Vec::new();
            let counts = panels_per_side(list.len(), &lengths);
            let mut next = list.iter();
            for (s, ((sx, sy), (dx, dy), len)) in sides.iter().enumerate() {
                let k = counts[s];
                for j in 0..k {
                    let unit = next.next().expect("counts add up to the units");
                    let width = len / k as f64;
                    let t = (j as f64 + 0.5) * width;
                    // centre of the panel: along the side, then half a thickness inwards
                    let (ix, iy) = (-dy, *dx);
                    let cx = sx + dx * t + ix * PANEL_THICKNESS / 2.0;
                    let cy = sy + dy * t + iy * PANEL_THICKNESS / 2.0;
                    let p = w.point(cx, cy, 0.0);
                    let a = w.add(format!("IFCAXIS2PLACEMENT3D(#{p},#{z_up},#{})", dirs[&(*dx as i32, *dy as i32)]));
                    let place = w.add(format!("IFCLOCALPLACEMENT(#{storey_place},#{a})"));
                    // the parts: each a rectangle (placed inside the panel) pushed up from its bottom height
                    let mut solids = Vec::new();
                    for part in panel_parts(&unit.panel_type, width - PANEL_JOINT) {
                        let c2 = w.add(format!(
                            "IFCCARTESIANPOINT(({},{}))",
                            real((part.x.0 + part.x.1) / 2.0),
                            real((part.y.0 + part.y.1) / 2.0)
                        ));
                        let at2 = w.add(format!("IFCAXIS2PLACEMENT2D(#{c2},$)"));
                        let profile = w.add(format!(
                            "IFCRECTANGLEPROFILEDEF(.AREA.,$,#{at2},{},{})",
                            real(part.x.1 - part.x.0),
                            real(part.y.1 - part.y.0)
                        ));
                        let base = w.point(0.0, 0.0, part.z.0);
                        let at3 = w.add(format!("IFCAXIS2PLACEMENT3D(#{base},$,$)"));
                        let solid = w.add(format!("IFCEXTRUDEDAREASOLID(#{profile},#{at3},#{z_up},{})", real(part.z.1 - part.z.0)));
                        let style = styles[match part.material {
                            Material::Frame => "frame",
                            Material::Glass => "glass",
                            Material::Infill => "infill",
                        }];
                        w.add(format!("IFCSTYLEDITEM(#{solid},(#{style}),$)"));
                        solids.push(format!("#{solid}"));
                    }
                    let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{body},'Body','SweptSolid',({}))", solids.join(",")));
                    let shape = w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
                    let hex = u128::from_str_radix(&normalise_hex(&unit.model_guid), 16)
                        .map_err(|_| format!("unit {} has a model_guid that is not 32 hex digits", unit.panel_id))?;
                    let plate = w.add(format!(
                        "IFCPLATE({},$,{},$,{},#{place},#{shape},{},.CURTAIN_PANEL.)",
                        text(&guid_compress(hex)),
                        text(&unit.name),
                        text(&unit.panel_type),
                        text(&unit.panel_id.to_string())
                    ));
                    in_storey.push(format!("#{plate}"));
                    plates += 1;
                }
            }
            let g = w.guid();
            w.add(format!("IFCRELCONTAINEDINSPATIALSTRUCTURE({g},$,$,$,({}),#{storey})", in_storey.join(",")));
        }
        let list: Vec<String> = storeys.iter().map(|s| format!("#{s}")).collect();
        let g = w.guid();
        w.add(format!("IFCRELAGGREGATES({g},$,$,$,#{building},({}))", list.join(",")));
    }
    let list: Vec<String> = buildings.iter().map(|b| format!("#{b}")).collect();
    let g = w.guid();
    w.add(format!("IFCRELAGGREGATES({g},$,$,$,#{site},({}))", list.join(",")));

    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut out = String::from("ISO-10303-21;\nHEADER;\n");
    out += "FILE_DESCRIPTION(('ViewDefinition [ReferenceView]'),'2;1');\n";
    out += &format!("FILE_NAME({},'2026-12-18T00:00:00',('stageflow'),('synthetic data'),'stageflow','stageflow','');\n", text(&name));
    out += "FILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n";
    for (i, l) in w.lines.iter().enumerate() {
        out += &format!("#{}={l};\n", i + 1);
    }
    out += "ENDSEC;\nEND-ISO-10303-21;\n";
    fs::write(path, out)?;
    Ok(plates)
}

/// Milestone 15 (test scenes): write any elements made of upright boxes as IFC4,
/// with buildings and storeys from their names, the `Tag` from a "Tag" property,
/// and the other properties as property sets ("Set.Name"). An element whose `guid`
/// is 32 hex digits keeps it as its GlobalId; the rest get a seeded random one.
pub fn write_elements(project_name: &str, elements: &[Element], path: &Path, seed: u64) -> Result<usize, Box<dyn Error>> {
    let mut w = Writer { lines: Vec::new(), rng: StdRng::seed_from_u64(seed) };
    let origin = w.point(0.0, 0.0, 0.0);
    let z_up = w.dir(0.0, 0.0, 1.0);
    let x_axis = w.dir(1.0, 0.0, 0.0);
    let world = w.add(format!("IFCAXIS2PLACEMENT3D(#{origin},#{z_up},#{x_axis})"));
    let context = w.add(format!("IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#{world},$)"));
    let body = w.add(format!("IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#{context},$,.MODEL_VIEW.,$)"));
    let style = |w: &mut Writer, name: &str, (r, g, b): (f64, f64, f64), t: f64| {
        let c = w.add(format!("IFCCOLOURRGB($,{},{},{})", real(r), real(g), real(b)));
        let shading = w.add(format!("IFCSURFACESTYLESHADING(#{c},{})", real(t)));
        w.add(format!("IFCSURFACESTYLE({},.BOTH.,(#{shading}))", text(name)))
    };
    let solid_style = style(&mut w, "Body", (0.6, 0.6, 0.62), 0.0);
    let glass_style = style(&mut w, "Glass", (0.62, 0.76, 0.86), 0.6);
    let metre = w.add("IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.)".into());
    let unit_set = w.add(format!("IFCUNITASSIGNMENT((#{metre}))"));
    let g = w.guid();
    let project = w.add(format!("IFCPROJECT({g},$,{},$,$,$,$,(#{context}),#{unit_set})", text(project_name)));
    let site_place = w.add(format!("IFCLOCALPLACEMENT($,#{world})"));
    let g = w.guid();
    let site = w.add(format!("IFCSITE({g},$,'Site',$,$,#{site_place},$,$,.ELEMENT.,$,$,$,$,$)"));
    let g = w.guid();
    w.add(format!("IFCRELAGGREGATES({g},$,$,$,#{project},(#{site}))"));

    // building -> storey -> elements, in order of first appearance; a storey sits at its lowest element
    let mut tree: Vec<(String, Vec<(String, Vec<usize>)>)> = Vec::new();
    for (i, e) in elements.iter().enumerate() {
        let b = match tree.iter().position(|(n, _)| *n == e.building) {
            Some(b) => b,
            None => {
                tree.push((e.building.clone(), vec![]));
                tree.len() - 1
            }
        };
        let storeys = &mut tree[b].1;
        match storeys.iter_mut().find(|(n, _)| *n == e.storey) {
            Some(s) => s.1.push(i),
            None => storeys.push((e.storey.clone(), vec![i])),
        }
    }
    let low = |e: &Element| e.boxes.iter().flatten().map(|p| p[2]).fold(f64::MAX, f64::min);
    let mut buildings = vec![];
    for (bname, storeys) in &tree {
        let a = w.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
        let bplace = w.add(format!("IFCLOCALPLACEMENT(#{site_place},#{a})"));
        let g = w.guid();
        let building = w.add(format!("IFCBUILDING({g},$,{},$,$,#{bplace},$,$,.ELEMENT.,$,$,$)", text(bname)));
        buildings.push(format!("#{building}"));
        let mut sids = vec![];
        for (sname, list) in storeys {
            let z = list.iter().map(|&i| low(&elements[i])).fold(f64::MAX, f64::min);
            let p = w.point(0.0, 0.0, z);
            let a = w.add(format!("IFCAXIS2PLACEMENT3D(#{p},$,$)"));
            let splace = w.add(format!("IFCLOCALPLACEMENT(#{bplace},#{a})"));
            let g = w.guid();
            let storey = w.add(format!("IFCBUILDINGSTOREY({g},$,{},$,$,#{splace},$,$,.ELEMENT.,{})", text(sname), real(z)));
            sids.push(format!("#{storey}"));
            let mut inside = vec![];
            for &i in list {
                let e = &elements[i];
                let mut solids = vec![];
                for (k, b) in e.boxes.iter().enumerate() {
                    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
                    for p in b {
                        for d in 0..3 {
                            lo[d] = lo[d].min(p[d]);
                            hi[d] = hi[d].max(p[d]);
                        }
                    }
                    let c2 = w.add(format!("IFCCARTESIANPOINT(({},{}))", real((lo[0] + hi[0]) / 2.0), real((lo[1] + hi[1]) / 2.0)));
                    let at2 = w.add(format!("IFCAXIS2PLACEMENT2D(#{c2},$)"));
                    let profile = w.add(format!("IFCRECTANGLEPROFILEDEF(.AREA.,$,#{at2},{},{})", real(hi[0] - lo[0]), real(hi[1] - lo[1])));
                    let base = w.point(0.0, 0.0, lo[2] - z);
                    let at3 = w.add(format!("IFCAXIS2PLACEMENT3D(#{base},$,$)"));
                    let solid = w.add(format!("IFCEXTRUDEDAREASOLID(#{profile},#{at3},#{z_up},{})", real(hi[2] - lo[2])));
                    let st = if e.glass.get(k).copied().unwrap_or(false) { glass_style } else { solid_style };
                    w.add(format!("IFCSTYLEDITEM(#{solid},(#{st}),$)"));
                    solids.push(format!("#{solid}"));
                }
                let rep = w.add(format!("IFCSHAPEREPRESENTATION(#{body},'Body','SweptSolid',({}))", solids.join(",")));
                let shape = w.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
                let a = w.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
                let place = w.add(format!("IFCLOCALPLACEMENT(#{splace},#{a})"));
                let gid = match u128::from_str_radix(&e.guid, 16) {
                    Ok(n) if e.guid.len() == 32 => text(&guid_compress(n)),
                    _ => w.guid(),
                };
                let tag = e.props.iter().find(|(k, _)| k == "Tag").map(|(_, v)| text(v)).unwrap_or("$".into());
                let kind = if e.kind.is_empty() { "IFCBUILDINGELEMENTPROXY" } else { e.kind.as_str() };
                let tail = if kind == "IFCBUILDINGELEMENTPROXY" { ",.ELEMENT." } else { ",$" };
                let el = w.add(format!("{kind}({gid},$,{},$,$,#{place},#{shape},{tag}{tail})", text(&e.name)));
                inside.push(format!("#{el}"));
                // property sets: "Set.Name" = value
                let mut sets: BTreeMap<&str, Vec<String>> = BTreeMap::new();
                for (k, v) in &e.props {
                    if let Some((set, name)) = k.split_once('.') {
                        let pv = w.add(format!("IFCPROPERTYSINGLEVALUE({},$,IFCLABEL({}),$)", text(name), text(v)));
                        sets.entry(set).or_default().push(format!("#{pv}"));
                    }
                }
                for (set, props) in sets {
                    let g = w.guid();
                    let ps = w.add(format!("IFCPROPERTYSET({g},$,{},$,({}))", text(set), props.join(",")));
                    let g = w.guid();
                    w.add(format!("IFCRELDEFINESBYPROPERTIES({g},$,$,$,(#{el}),#{ps})"));
                }
            }
            let g = w.guid();
            w.add(format!("IFCRELCONTAINEDINSPATIALSTRUCTURE({g},$,$,$,({}),#{storey})", inside.join(",")));
        }
        let g = w.guid();
        w.add(format!("IFCRELAGGREGATES({g},$,$,$,#{building},({}))", sids.join(",")));
    }
    let g = w.guid();
    w.add(format!("IFCRELAGGREGATES({g},$,$,$,#{site},({}))", buildings.join(",")));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut out = String::from("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('ViewDefinition [ReferenceView]'),'2;1');\n");
    out += &format!("FILE_NAME({},'2026-12-18T00:00:00',('stageflow'),('synthetic data'),'stageflow','stageflow','');\n", text(&name));
    out += "FILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n";
    for (i, l) in w.lines.iter().enumerate() {
        out += &format!("#{}={l};\n", i + 1);
    }
    out += "ENDSEC;\nEND-ISO-10303-21;\n";
    fs::write(path, out)?;
    Ok(elements.len())
}

// ------------------------------------------------------------------ reading

/// One value inside an object's brackets.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Ref(u32),
    Str(String),
    Num(f64),
    Enum(String),
    Null,    // $  (not set)
    Derived, // *  (worked out from other values)
    List(Vec<Val>),
    Typed(String, Box<Val>), // e.g. IFCLABEL('x')
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub kind: String,
    pub args: Vec<Val>,
}

/// Reads the DATA section of a STEP file into numbered objects.
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn err<T>(&self, what: &str) -> Result<T, String> {
        let line = self.s[..self.i.min(self.s.len())].iter().filter(|&&b| b == b'\n').count() + 1;
        Err(format!("IFC file, line {line}: {what}"))
    }
    fn skip_space(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"/*") {
                match self.s[self.i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(p) => self.i += p + 4,
                    None => self.i = self.s.len(),
                }
            } else {
                return;
            }
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.s.get(self.i).copied()
    }
    fn expect(&mut self, b: u8) -> Result<(), String> {
        if self.peek() == Some(b) {
            self.i += 1;
            Ok(())
        } else {
            self.err(&format!("expected '{}'", b as char))
        }
    }
    fn word(&mut self) -> String {
        self.skip_space();
        let start = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i]).to_uppercase()
    }
    fn number(&mut self) -> Result<f64, String> {
        let start = self.i;
        while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'-' | b'+' | b'E' | b'e') {
            self.i += 1;
        }
        let t = String::from_utf8_lossy(&self.s[start..self.i]);
        t.parse::<f64>().or_else(|_| self.err(&format!("bad number {t}")))
    }
    fn string(&mut self) -> Result<String, String> {
        self.i += 1; // opening quote
        let mut raw = Vec::new();
        loop {
            match self.s.get(self.i) {
                None => return self.err("text not closed"),
                Some(b'\'') if self.s.get(self.i + 1) == Some(&b'\'') => {
                    raw.push(b'\'');
                    self.i += 2;
                }
                Some(b'\'') => {
                    self.i += 1;
                    break;
                }
                Some(&b) => {
                    raw.push(b);
                    self.i += 1;
                }
            }
        }
        Ok(decode_text(&String::from_utf8_lossy(&raw)))
    }
    fn value(&mut self) -> Result<Val, String> {
        match self.peek() {
            Some(b'#') => {
                self.i += 1;
                Ok(Val::Ref(self.number()? as u32))
            }
            Some(b'\'') => Ok(Val::Str(self.string()?)),
            Some(b'$') => {
                self.i += 1;
                Ok(Val::Null)
            }
            Some(b'*') => {
                self.i += 1;
                Ok(Val::Derived)
            }
            Some(b'.') => {
                self.i += 1;
                let w = self.word();
                if w.is_empty() {
                    // ".5" style number
                    self.i -= 1;
                    return Ok(Val::Num(self.number()?));
                }
                self.expect(b'.')?;
                Ok(Val::Enum(w))
            }
            Some(b'(') => Ok(Val::List(self.list()?)),
            Some(b'0'..=b'9' | b'-' | b'+') => Ok(Val::Num(self.number()?)),
            Some(b) if b.is_ascii_alphabetic() => {
                let w = self.word();
                self.expect(b'(')?;
                let v = self.value()?;
                self.expect(b')')?;
                Ok(Val::Typed(w, Box::new(v)))
            }
            _ => self.err("unexpected character"),
        }
    }
    fn list(&mut self) -> Result<Vec<Val>, String> {
        self.expect(b'(')?;
        let mut out = Vec::new();
        if self.peek() == Some(b')') {
            self.i += 1;
            return Ok(out);
        }
        loop {
            out.push(self.value()?);
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b')') => {
                    self.i += 1;
                    return Ok(out);
                }
                _ => return self.err("expected ',' or ')'"),
            }
        }
    }
    /// Skip to the ';' that ends this statement (for kinds of line we don't read).
    fn skip_statement(&mut self) {
        let mut in_text = false;
        while self.i < self.s.len() {
            let b = self.s[self.i];
            self.i += 1;
            if b == b'\'' {
                in_text = !in_text;
            } else if b == b';' && !in_text {
                return;
            }
        }
    }
}

/// STEP text escapes: \X2\00E7\X0\ (UTF-16 hex) and \\ (a backslash).
fn decode_text(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(p) = rest.find('\\') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        if let Some(after) = rest.strip_prefix("\\X2\\") {
            let end = after.find("\\X0\\").unwrap_or(after.len());
            let units: Vec<u16> = after[..end]
                .as_bytes()
                .chunks(4)
                .filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
                .collect();
            out.push_str(&String::from_utf16_lossy(&units));
            rest = after.get(end + 4..).unwrap_or("");
        } else if let Some(after) = rest.strip_prefix("\\\\") {
            out.push('\\');
            rest = after;
        } else {
            out.push('\\');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Every numbered object in the file's DATA section.
pub fn parse(text: &str) -> Result<HashMap<u32, Entity>, String> {
    let start = text.find("DATA;").ok_or("IFC file: no DATA; section (is this an IFC file?)")? + 5;
    let mut p = Parser { s: text.as_bytes(), i: start };
    let mut out = HashMap::new();
    loop {
        match p.peek() {
            None => break,
            Some(b'#') => {}
            Some(_) if p.s[p.i..].starts_with(b"ENDSEC") => break,
            Some(_) => return p.err("expected #number= at the start of a line"),
        }
        p.i += 1;
        let id = p.number()? as u32;
        p.expect(b'=')?;
        if p.peek() == Some(b'(') {
            p.skip_statement(); // a "complex" object made of several parts: not needed here
            continue;
        }
        let kind = p.word();
        let args = p.list()?;
        p.expect(b';')?;
        out.insert(id, Entity { kind, args });
    }
    Ok(out)
}

// ------------------------------------------------------------------ 3D geometry

pub type V3 = [f64; 3];

pub(crate) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub(crate) fn unit_vec(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l < 1e-12 { a } else { scale(a, 1.0 / l) }
}

/// A coordinate frame: an origin and three axes (what IfcAxis2Placement3D describes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frame {
    pub(crate) o: V3,
    pub(crate) x: V3,
    pub(crate) y: V3,
    pub(crate) z: V3,
}

impl Frame {
    pub(crate) const WORLD: Frame = Frame { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], z: [0.0, 0.0, 1.0] };
    /// A point given in this frame, in the parent's coordinates.
    pub(crate) fn point(&self, p: V3) -> V3 {
        add(self.o, self.vector(p))
    }
    fn vector(&self, v: V3) -> V3 {
        add(add(scale(self.x, v[0]), scale(self.y, v[1])), scale(self.z, v[2]))
    }
    /// A frame given in this frame, in the parent's coordinates.
    pub(crate) fn then(&self, child: &Frame) -> Frame {
        Frame { o: self.point(child.o), x: self.vector(child.x), y: self.vector(child.y), z: self.vector(child.z) }
    }
    /// The same frame with every length times k (for files in millimetres, say).
    fn scaled(&self, k: f64) -> Frame {
        Frame { o: scale(self.o, k), x: scale(self.x, k), y: scale(self.y, k), z: scale(self.z, k) }
    }
}

/// One element of the model with its shape as boxes of 8 corners
/// (corners 0-3 the bottom rectangle, 4-7 the top, in the same order).
#[derive(Debug, Clone, Default)]
pub struct Element {
    pub kind: String,
    /// The GlobalId as 32 hex digits (for matching the items file).
    pub guid: String,
    pub name: String,
    pub building: String,
    pub storey: String,
    pub boxes: Vec<[V3; 8]>,
    /// For each box: true if it is glass (its surface style is see-through).
    pub glass: Vec<bool>,
    /// Which entry of `Model::meshes` holds the triangles, for shapes that are not
    /// boxes (glTF, and IFC from design tools); the boxes then hold just the bounding box.
    pub mesh: Option<usize>,
    /// Milestone 10: the element's own data from the model (property sets,
    /// quantities, type), as "Set.Name" and value.
    pub props: Vec<(String, String)>,
}

#[derive(Debug, Default)]
pub struct Model {
    pub elements: Vec<Element>,
    /// Elements with no shape this reader can draw.
    pub skipped: usize,
    /// Shape items left out of elements that were drawn (kinds of shape it can't read).
    pub parts_skipped: usize,
    /// The triangles of elements that are not boxes (see `Element::mesh`).
    pub meshes: crate::gltf::Meshes,
    /// How many elements at the end of the list only show where things are (see
    /// `ModelSettings::context`): they are drawn as ghosts and belong to no item.
    pub context: usize,
}

impl Model {
    /// The model's own elements, without the context around them.
    pub fn own(&self) -> &[Element] {
        &self.elements[..self.elements.len() - self.context]
    }
}

pub(crate) struct Reader<'a> {
    pub(crate) e: &'a HashMap<u32, Entity>,
    placements: HashMap<u32, Frame>,
    /// Shape items whose surface style is see-through (IfcStyledItem -> IfcSurfaceStyle -> transparency).
    pub(crate) glass: std::collections::HashSet<u32>,
    /// Radians in one of the file's angle units (curves are often cut at angles in degrees).
    pub(crate) angle: f64,
    pub(crate) parts_skipped: usize,
}

impl Reader<'_> {
    pub(crate) fn get(&self, v: &Val) -> Option<&Entity> {
        match v {
            Val::Ref(id) => self.e.get(id),
            _ => None,
        }
    }
    pub(crate) fn nums(v: &Val) -> Option<Vec<f64>> {
        match v {
            Val::List(l) => l.iter().map(|x| if let Val::Num(n) = x { Some(*n) } else { None }).collect(),
            _ => None,
        }
    }
    /// IfcCartesianPoint / IfcDirection -> x, y, z (2D values get z = 0).
    pub(crate) fn xyz(&self, v: &Val) -> Option<V3> {
        let e = self.get(v)?;
        let n = Self::nums(e.args.first()?)?;
        Some([*n.first()?, *n.get(1).unwrap_or(&0.0), *n.get(2).unwrap_or(&0.0)])
    }
    /// IfcAxis2Placement3D (location, z axis, x axis) or IfcAxis2Placement2D (location, x axis).
    pub(crate) fn axis(&self, v: &Val) -> Option<Frame> {
        let e = self.get(v)?;
        let o = self.xyz(e.args.first()?)?;
        let (z, xref) = match e.kind.as_str() {
            "IFCAXIS2PLACEMENT3D" => (
                e.args.get(1).and_then(|a| self.xyz(a)).unwrap_or([0.0, 0.0, 1.0]),
                e.args.get(2).and_then(|a| self.xyz(a)).unwrap_or([1.0, 0.0, 0.0]),
            ),
            "IFCAXIS2PLACEMENT2D" => ([0.0, 0.0, 1.0], e.args.get(1).and_then(|a| self.xyz(a)).unwrap_or([1.0, 0.0, 0.0])),
            _ => return None,
        };
        let z = unit_vec(z);
        let x = unit_vec(add(xref, scale(z, -dot(xref, z))));
        Some(Frame { o, x, y: cross(z, x), z })
    }
    /// IfcLocalPlacement: its axis placed inside its parent placement, all the way up.
    fn placement(&mut self, id: u32, depth: usize) -> Option<Frame> {
        if let Some(f) = self.placements.get(&id) {
            return Some(*f);
        }
        let e = self.e.get(&id)?;
        if e.kind != "IFCLOCALPLACEMENT" || depth > 50 {
            return None;
        }
        let parent = match e.args.first()? {
            Val::Ref(p) => self.placement(*p, depth + 1)?,
            _ => Frame::WORLD,
        };
        let f = parent.then(&self.axis(e.args.get(1)?)?);
        self.placements.insert(id, f);
        Some(f)
    }
    /// The boxes of one IfcProductDefinitionShape, or None if any part is a shape we can't read.
    fn boxes(&self, shape: &Val, at: &Frame) -> Option<Vec<([V3; 8], bool)>> {
        let mut out = Vec::new();
        let Val::List(reps) = self.get(shape)?.args.get(2)? else { return None };
        for rep in reps {
            let Val::List(items) = self.get(rep)?.args.get(3)? else { return None };
            for item in items {
                let solid = self.get(item)?;
                if solid.kind != "IFCEXTRUDEDAREASOLID" {
                    return None;
                }
                let profile = self.get(solid.args.first()?)?;
                if profile.kind != "IFCRECTANGLEPROFILEDEF" {
                    return None;
                }
                let (Val::Num(xd), Val::Num(yd)) = (profile.args.get(3)?, profile.args.get(4)?) else { return None };
                let p2 = match profile.args.get(2)? {
                    Val::Null => Frame::WORLD,
                    v => self.axis(v)?,
                };
                let pos = match solid.args.get(1)? {
                    Val::Null => Frame::WORLD,
                    v => self.axis(v)?,
                };
                let dir = self.xyz(solid.args.get(2)?)?;
                let Val::Num(depth) = solid.args.get(3)? else { return None };
                let frame = at.then(&pos);
                let (hx, hy) = (xd / 2.0, yd / 2.0);
                let mut c = [[0.0; 3]; 8];
                for (k, (sx, sy)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].iter().enumerate() {
                    let base = p2.point([sx * hx, sy * hy, 0.0]);
                    c[k] = frame.point(base);
                    c[k + 4] = frame.point(add(base, scale(unit_vec(dir), *depth)));
                }
                out.push((c, matches!(item, Val::Ref(id) if self.glass.contains(id))));
            }
        }
        Some(out)
    }
}

fn text_arg(e: &Entity, i: usize) -> String {
    match e.args.get(i) {
        Some(Val::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

/// Read an IFC file: every element that has a placement and a shape, with its
/// building and storey from the spatial tree.
pub fn read_model(path: &Path) -> Result<Model, Box<dyn Error>> {
    if crate::gltf::is_gltf(path) {
        let (mut model, meshes) = crate::gltf::read(path)?;
        model.meshes = meshes;
        return Ok(model);
    }
    // IFC files should be plain ASCII, but some tools write accented letters as
    // they are: read them rather than refuse the file
    let bytes = fs::read(path).map_err(|e| format!("cannot read model {}: {e}", path.display()))?;
    model_from_text(&String::from_utf8_lossy(&bytes))
}

pub fn model_from_text(text: &str) -> Result<Model, Box<dyn Error>> {
    let entities = parse(text)?;
    // the spatial tree: element -> storey (contained in), storey -> building (aggregates)
    let mut container: HashMap<u32, u32> = HashMap::new();
    let mut parent: HashMap<u32, u32> = HashMap::new();
    for e in entities.values() {
        let pairs = match e.kind.as_str() {
            "IFCRELCONTAINEDINSPATIALSTRUCTURE" => (e.args.get(4), e.args.get(5), &mut container),
            "IFCRELAGGREGATES" => (e.args.get(5), e.args.get(4), &mut parent),
            _ => continue,
        };
        if let (Some(Val::List(children)), Some(Val::Ref(whole))) = (pairs.0, pairs.1) {
            for c in children {
                if let Val::Ref(c) = c {
                    pairs.2.insert(*c, *whole);
                }
            }
        }
    }
    let name_of = |id: Option<&u32>| id.and_then(|i| entities.get(i)).map(|e| text_arg(e, 2)).unwrap_or_default();
    let (length, angle) = units(&entities);
    let props = properties(&entities);

    // see-through surface styles mark glass
    let transparency = |style: &Val| -> f64 {
        let Some(Val::Ref(sid)) = Some(style) else { return 0.0 };
        let Some(st) = entities.get(sid) else { return 0.0 };
        // IFC2X3 wraps the styles in an IfcPresentationStyleAssignment
        let st = match (st.kind.as_str(), st.args.first()) {
            ("IFCPRESENTATIONSTYLEASSIGNMENT", Some(Val::List(l))) => match l.iter().find_map(|v| if let Val::Ref(i) = v { entities.get(i).filter(|e| e.kind == "IFCSURFACESTYLE") } else { None }) {
                Some(s) => s,
                None => return 0.0,
            },
            ("IFCSURFACESTYLE", _) => st,
            _ => return 0.0,
        };
        let Some(Val::List(parts)) = st.args.get(2) else { return 0.0 };
        parts
            .iter()
            .filter_map(|p| if let Val::Ref(id) = p { entities.get(id) } else { None })
            .filter(|e| matches!(e.kind.as_str(), "IFCSURFACESTYLESHADING" | "IFCSURFACESTYLERENDERING"))
            .filter_map(|e| if let Some(Val::Num(t)) = e.args.get(1) { Some(*t) } else { None })
            .fold(0.0, f64::max)
    };
    let mut glass = std::collections::HashSet::new();
    for e in entities.values().filter(|e| e.kind == "IFCSTYLEDITEM") {
        if let (Some(Val::Ref(item)), Some(Val::List(st))) = (e.args.first(), e.args.get(1)) {
            if st.iter().map(transparency).fold(0.0, f64::max) > 0.3 {
                glass.insert(*item);
            }
        }
    }
    let mut r = Reader { e: &entities, placements: HashMap::new(), glass, angle, parts_skipped: 0 };
    let mut cache = crate::ifc_shapes::MapCache::new();
    let mut model = Model::default();
    let mut ids: Vec<&u32> = entities.keys().collect();
    ids.sort();
    for id in ids {
        let e = &entities[id];
        // the spatial tree, holes cut out of walls, and helpers that are not building parts
        if matches!(
            e.kind.as_str(),
            "IFCSITE" | "IFCBUILDING" | "IFCBUILDINGSTOREY" | "IFCSPACE" | "IFCPROJECT" | "IFCOPENINGELEMENT" | "IFCOPENINGSTANDARDCASE"
                | "IFCANNOTATION" | "IFCGRID" | "IFCVIRTUALELEMENT" | "IFCSPATIALZONE" | "IFCEXTERNALSPATIALELEMENT"
        ) {
            continue;
        }
        let (Some(Val::Ref(place)), Some(shape @ Val::Ref(_))) = (e.args.get(5), e.args.get(6)) else { continue };
        if entities.get(place).map(|p| p.kind.as_str()) != Some("IFCLOCALPLACEMENT") {
            continue;
        }
        let Some(at) = r.placement(*place, 0).map(|f| f.scaled(length)) else {
            model.skipped += 1;
            continue;
        };
        // stageflow's own panels (rectangles) as boxes; any other shape as triangles
        let (boxes, glass, mesh) = match r.boxes(shape, &at) {
            Some(parts) if !parts.is_empty() => {
                let (boxes, glass): (Vec<[V3; 8]>, Vec<bool>) = parts.into_iter().unzip();
                (boxes, glass, None)
            }
            _ => match r.shape(shape, &mut cache) {
                Some(local) => {
                    let mut s = crate::ifc_shapes::Shape::default();
                    s.add(&local, &at);
                    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
                    for p in s.solid.iter().chain(&s.glass).flatten() {
                        for k in 0..3 {
                            lo[k] = lo[k].min(p[k]);
                            hi[k] = hi[k].max(p[k]);
                        }
                    }
                    let bbox = [
                        [lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]],
                        [lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]],
                    ];
                    let k = model.meshes.solid.len();
                    model.meshes.solid.push(s.solid);
                    model.meshes.glass.push(s.glass);
                    (vec![bbox], vec![false], Some(k))
                }
                None => {
                    model.skipped += 1;
                    continue;
                }
            },
        };
        // a part of an assembly takes the assembly's storey
        let storey = container.get(id).or_else(|| parent.get(id).and_then(|a| container.get(a)));
        let building = storey.and_then(|s| parent.get(s));
        let mut own = vec![];
        // milestone 13: the Tag (argument 8 of an IfcElement: often the mark or
        // number a design tool gives a part), so items can link by it
        if !text_arg(e, 7).is_empty() && !text_arg(e, 7).starts_with('.') {
            own.push(("Tag".to_string(), text_arg(e, 7)));
        }
        if !text_arg(e, 4).is_empty() {
            own.push(("Object type".to_string(), text_arg(e, 4)));
        }
        own.extend(props.get(id).cloned().unwrap_or_default());
        model.elements.push(Element {
            kind: e.kind.clone(),
            guid: guid_expand(&text_arg(e, 0)).map(guid_hex).unwrap_or_default(),
            name: text_arg(e, 2),
            building: name_of(building),
            storey: name_of(storey),
            boxes,
            glass,
            mesh,
            props: own,
        });
    }
    model.parts_skipped = r.parts_skipped;
    Ok(model)
}

/// Metres in one of the file's length units, and radians in one of its angle units.
fn units(entities: &HashMap<u32, Entity>) -> (f64, f64) {
    let (mut length, mut angle) = (1.0, 1.0);
    let get = |v: &Val| if let Val::Ref(i) = v { entities.get(i) } else { None };
    let si = |u: &Entity| -> f64 {
        let prefix = match u.args.get(2) {
            Some(Val::Enum(p)) => match p.as_str() {
                "MILLI" => 1e-3,
                "CENTI" => 1e-2,
                "DECI" => 1e-1,
                "KILO" => 1e3,
                _ => 1.0,
            },
            _ => 1.0,
        };
        prefix
    };
    for ua in entities.values().filter(|e| e.kind == "IFCUNITASSIGNMENT") {
        let Some(Val::List(us)) = ua.args.first() else { continue };
        for u in us.iter().filter_map(get) {
            let kind = match u.args.get(1) {
                Some(Val::Enum(k)) => k.as_str(),
                _ => continue,
            };
            let factor = match u.kind.as_str() {
                "IFCSIUNIT" => si(u),
                // e.g. FOOT = 0.3048 METRE, DEGREE = 0.01745 RADIAN
                "IFCCONVERSIONBASEDUNIT" => {
                    let Some(m) = u.args.get(3).and_then(get) else { continue };
                    let v = match m.args.first() {
                        Some(Val::Typed(_, b)) => match **b {
                            Val::Num(n) => n,
                            _ => continue,
                        },
                        Some(Val::Num(n)) => *n,
                        _ => continue,
                    };
                    v * m.args.get(1).and_then(get).filter(|b| b.kind == "IFCSIUNIT").map(si).unwrap_or(1.0)
                }
                _ => continue,
            };
            match kind {
                "LENGTHUNIT" => length = factor,
                "PLANEANGLEUNIT" => angle = factor,
                _ => {}
            }
        }
    }
    (length, angle)
}

/// A property's value as text.
fn value_text(v: &Val) -> String {
    match v {
        Val::Typed(_, b) => value_text(b),
        Val::Str(s) => s.clone(),
        Val::Enum(e) if e == "T" => "true".into(),
        Val::Enum(e) if e == "F" => "false".into(),
        Val::Enum(e) => e.clone(),
        Val::Num(n) => {
            let t = format!("{:.4}", n);
            t.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        Val::List(l) => l.iter().map(value_text).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// Each object's properties: its property sets and quantities, and those of its type.
fn properties(entities: &HashMap<u32, Entity>) -> HashMap<u32, Vec<(String, String)>> {
    let get = |v: &Val| if let Val::Ref(i) = v { entities.get(i) } else { None };
    let set_values = |set: &Entity| -> Vec<(String, String)> {
        let name = text_arg(set, 2);
        let (list_at, value_at) = match set.kind.as_str() {
            "IFCPROPERTYSET" => (4, 2),
            "IFCELEMENTQUANTITY" => (5, 3),
            _ => return vec![],
        };
        let Some(Val::List(items)) = set.args.get(list_at) else { return vec![] };
        items
            .iter()
            .filter_map(get)
            .filter_map(|p| {
                let v = value_text(p.args.get(value_at)?);
                (!v.is_empty()).then(|| (format!("{name}.{}", text_arg(p, 0)), v))
            })
            .collect()
    };
    let mut out: HashMap<u32, Vec<(String, String)>> = HashMap::new();
    let mut ids: Vec<&u32> = entities.keys().collect();
    ids.sort();
    for rid in ids {
        let rel = &entities[rid];
        let (Some(Val::List(objects)), Some(def)) = (rel.args.get(4), rel.args.get(5).and_then(get)) else { continue };
        let values = match rel.kind.as_str() {
            "IFCRELDEFINESBYPROPERTIES" => set_values(def),
            "IFCRELDEFINESBYTYPE" => {
                let mut v = vec![("Type".to_string(), text_arg(def, 2))];
                if let Some(Val::List(sets)) = def.args.get(5) {
                    for s in sets.iter().filter_map(get) {
                        v.extend(set_values(s));
                    }
                }
                v
            }
            _ => continue,
        };
        for o in objects {
            if let Val::Ref(o) = o {
                out.entry(*o).or_default().extend(values.iter().cloned());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small model written the way design tools write them: IFC2X3, millimetres,
    /// angles in degrees, a shared shape used twice, an outline with a hole, an
    /// arc, a faceted solid, glass, a property set, an opening and an axis line.
    const DESIGN_TOOL_IFC: &str = "ISO-10303-21;HEADER;FILE_SCHEMA(('IFC2X3'));ENDSEC;DATA;
#1=IFCSIUNIT(*,.LENGTHUNIT.,.MILLI.,.METRE.);
#2=IFCSIUNIT(*,.PLANEANGLEUNIT.,$,.RADIAN.);
#3=IFCMEASUREWITHUNIT(IFCPLANEANGLEMEASURE(0.017453292519943295),#2);
#4=IFCDIMENSIONALEXPONENTS(0,0,0,0,0,0,0);
#5=IFCCONVERSIONBASEDUNIT(#4,.PLANEANGLEUNIT.,'DEGREE',#3);
#6=IFCUNITASSIGNMENT((#1,#5));
#10=IFCCARTESIANPOINT((0.,0.,0.));
#11=IFCAXIS2PLACEMENT3D(#10,$,$);
#12=IFCLOCALPLACEMENT($,#11);
#13=IFCBUILDINGSTOREY('0sssssssssssssssssssss',$,'Level 1',$,$,#12,$,$,.ELEMENT.,0.);
#20=IFCCARTESIANPOINT((0.,0.));
#21=IFCCARTESIANPOINT((1000.,0.));
#22=IFCCARTESIANPOINT((1000.,500.));
#23=IFCCARTESIANPOINT((0.,500.));
#24=IFCPOLYLINE((#20,#21,#22,#23,#20));
#25=IFCCARTESIANPOINT((400.,150.));
#26=IFCCARTESIANPOINT((600.,150.));
#27=IFCCARTESIANPOINT((600.,350.));
#28=IFCCARTESIANPOINT((400.,350.));
#29=IFCPOLYLINE((#25,#26,#27,#28,#25));
#30=IFCARBITRARYPROFILEDEFWITHVOIDS(.AREA.,$,#24,(#29));
#31=IFCDIRECTION((0.,0.,1.));
#32=IFCEXTRUDEDAREASOLID(#30,#11,#31,3000.);
#33=IFCSHAPEREPRESENTATION(#99,'Body','SweptSolid',(#32));
#34=IFCREPRESENTATIONMAP(#11,#33);
#40=IFCCARTESIANTRANSFORMATIONOPERATOR3D($,$,#10,$,$);
#41=IFCMAPPEDITEM(#34,#40);
#42=IFCSHAPEREPRESENTATION(#99,'Body','MappedRepresentation',(#41));
#43=IFCPRODUCTDEFINITIONSHAPE($,$,(#42));
#44=IFCLOCALPLACEMENT(#12,#11);
#45=IFCWALL('0aaaaaaaaaaaaaaaaaaaaa',$,'W1',$,'Panel type A',#44,#43,$);
#50=IFCCARTESIANPOINT((2000.,0.,0.));
#51=IFCCARTESIANTRANSFORMATIONOPERATOR3D($,$,#50,$,$);
#52=IFCMAPPEDITEM(#34,#51);
#53=IFCSHAPEREPRESENTATION(#99,'Body','MappedRepresentation',(#52));
#54=IFCPRODUCTDEFINITIONSHAPE($,$,(#53));
#55=IFCWALL('0bbbbbbbbbbbbbbbbbbbbb',$,'W2',$,$,#44,#54,$);
#60=IFCCARTESIANPOINT((0.,0.,0.));
#61=IFCCARTESIANPOINT((100.,0.,0.));
#62=IFCCARTESIANPOINT((100.,100.,0.));
#63=IFCCARTESIANPOINT((0.,100.,0.));
#64=IFCCARTESIANPOINT((0.,0.,100.));
#65=IFCCARTESIANPOINT((100.,0.,100.));
#66=IFCCARTESIANPOINT((100.,100.,100.));
#67=IFCCARTESIANPOINT((0.,100.,100.));
#70=IFCPOLYLOOP((#60,#63,#62,#61));
#71=IFCPOLYLOOP((#64,#65,#66,#67));
#72=IFCPOLYLOOP((#60,#61,#65,#64));
#73=IFCPOLYLOOP((#61,#62,#66,#65));
#74=IFCPOLYLOOP((#62,#63,#67,#66));
#75=IFCPOLYLOOP((#63,#60,#64,#67));
#76=IFCFACEOUTERBOUND(#70,.T.);
#77=IFCFACEOUTERBOUND(#71,.T.);
#78=IFCFACEOUTERBOUND(#72,.T.);
#79=IFCFACEOUTERBOUND(#73,.T.);
#100=IFCFACEOUTERBOUND(#74,.T.);
#101=IFCFACEOUTERBOUND(#75,.T.);
#103=IFCFACE((#76));
#104=IFCFACE((#77));
#105=IFCFACE((#78));
#106=IFCFACE((#79));
#107=IFCFACE((#100));
#108=IFCFACE((#101));
#109=IFCCLOSEDSHELL((#103,#104,#105,#106,#107,#108));
#110=IFCFACETEDBREP(#109);
#111=IFCSHAPEREPRESENTATION(#99,'Body','Brep',(#110));
#112=IFCPRODUCTDEFINITIONSHAPE($,$,(#111));
#115=IFCCOLUMN('0ddddddddddddddddddddd',$,'Cube',$,$,#44,#112,$);
#80=IFCAXIS2PLACEMENT2D(#20,$);
#81=IFCCIRCLE(#80,100.);
#82=IFCTRIMMEDCURVE(#81,(IFCPARAMETERVALUE(0.)),(IFCPARAMETERVALUE(180.)),.T.,.PARAMETER.);
#83=IFCCARTESIANPOINT((-100.,0.));
#84=IFCCARTESIANPOINT((100.,0.));
#85=IFCPOLYLINE((#83,#84));
#86=IFCCOMPOSITECURVESEGMENT(.CONTINUOUS.,.T.,#82);
#87=IFCCOMPOSITECURVESEGMENT(.CONTINUOUS.,.T.,#85);
#88=IFCCOMPOSITECURVE((#86,#87),.F.);
#89=IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#88);
#90=IFCEXTRUDEDAREASOLID(#89,#11,#31,10.);
#94=IFCCOLOURRGB($,0.5,0.7,0.9);
#92=IFCSURFACESTYLERENDERING(#94,0.7,$,$,$,$,$,$,.FLAT.);
#95=IFCSURFACESTYLE('Glass',.BOTH.,(#92));
#93=IFCPRESENTATIONSTYLEASSIGNMENT((#95));
#91=IFCSTYLEDITEM(#90,(#93),$);
#96=IFCSHAPEREPRESENTATION(#99,'Body','SweptSolid',(#90));
#97=IFCSHAPEREPRESENTATION(#99,'Axis','Curve2D',(#85));
#98=IFCPRODUCTDEFINITIONSHAPE($,$,(#97,#96));
#102=IFCBUILDINGELEMENTPROXY('0cccccccccccccccccccccc',$,'Disc',$,$,#44,#98,$,$);
#99=IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#11,$);
#116=IFCOPENINGELEMENT('0ooooooooooooooooooooo',$,'Hole',$,$,#44,#112,$);
#120=IFCRELCONTAINEDINSPATIALSTRUCTURE('0eeeeeeeeeeeeeeeeeeeee',$,$,$,(#45,#55,#102,#115),#13);
#121=IFCPROPERTYSINGLEVALUE('FireRating',$,IFCLABEL('EI60'),$);
#122=IFCPROPERTYSET('0fffffffffffffffffffff',$,'Pset_WallCommon',$,(#121));
#123=IFCRELDEFINESBYPROPERTIES('0ggggggggggggggggggggg',$,$,$,(#45),#122);
ENDSEC;END-ISO-10303-21;";

    #[test]
    fn a_design_tool_model_is_read_in_metres_with_shared_shapes_holes_arcs_and_properties() {
        let m = model_from_text(DESIGN_TOOL_IFC).unwrap();
        let names: Vec<&str> = m.elements.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["W1", "W2", "Disc", "Cube"], "the opening is not a building part");
        assert_eq!((m.skipped, m.parts_skipped), (0, 0));
        assert!(m.elements.iter().all(|e| e.storey == "Level 1"));
        let tris = |name: &str| {
            let e = m.elements.iter().find(|e| e.name == name).unwrap();
            let k = e.mesh.expect("drawn as triangles");
            (&m.meshes.solid[k], &m.meshes.glass[k], e.boxes[0])
        };
        let near = |a: V3, b: V3| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);

        // the shared shape: 2 caps of 8 triangles around the hole, 8 sides of 2; in metres
        let (w1, _, b1) = tris("W1");
        assert_eq!(w1.len(), 32);
        assert!(near(b1[0], [0.0, 0.0, 0.0]) && near(b1[6], [1.0, 0.5, 3.0]), "{b1:?}");
        // the same shape used again, 2 m along
        let (w2, _, b2) = tris("W2");
        assert_eq!(w2.len(), 32);
        assert!(near(b2[0], [2.0, 0.0, 0.0]) && near(b2[6], [3.0, 0.5, 3.0]), "{b2:?}");

        // a half disc from an arc cut at 0 and 180 degrees; its style makes it glass
        let (solid, glass, b3) = tris("Disc");
        assert!(solid.is_empty() && !glass.is_empty());
        assert!(near(b3[0], [-0.1, 0.0, 0.0]) && near(b3[6], [0.1, 0.1, 0.01]), "the upper half: {b3:?}");

        // a faceted solid: 6 square faces, 2 triangles each
        let (cube, _, b4) = tris("Cube");
        assert_eq!(cube.len(), 12);
        assert!(near(b4[6], [0.1, 0.1, 0.1]));

        let w1e = &m.elements[0];
        assert!(w1e.props.contains(&("Pset_WallCommon.FireRating".into(), "EI60".into())));
        assert!(w1e.props.contains(&("Object type".into(), "Panel type A".into())));
    }

    #[test]
    fn ifc4_meshes_and_a_scaled_shared_shape_are_read() {
        let text = "ISO-10303-21;HEADER;FILE_SCHEMA(('IFC4'));ENDSEC;DATA;
#1=IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.);
#2=IFCUNITASSIGNMENT((#1));
#10=IFCCARTESIANPOINT((0.,0.,0.));
#11=IFCAXIS2PLACEMENT3D(#10,$,$);
#12=IFCLOCALPLACEMENT($,#11);
#20=IFCCARTESIANPOINTLIST3D(((0.,0.,0.),(1.,0.,0.),(1.,1.,0.),(0.,1.,0.)),$);
#21=IFCTRIANGULATEDFACESET(#20,$,.F.,((1,2,3)),$);
#22=IFCINDEXEDPOLYGONALFACE((1,2,3,4));
#23=IFCPOLYGONALFACESET(#20,.F.,(#22),$);
#24=IFCSHAPEREPRESENTATION($,'Body','Tessellation',(#21,#23));
#25=IFCREPRESENTATIONMAP(#11,#24);
#26=IFCCARTESIANTRANSFORMATIONOPERATOR3D($,$,#10,2.,$);
#27=IFCMAPPEDITEM(#25,#26);
#28=IFCSHAPEREPRESENTATION($,'Body','MappedRepresentation',(#27));
#29=IFCPRODUCTDEFINITIONSHAPE($,$,(#28));
#30=IFCPLATE('0aaaaaaaaaaaaaaaaaaaaa',$,'Mesh',$,$,#12,#29,$,$);
#31=IFCSWEPTDISKSOLID($,0.1,$,$,$);
#32=IFCSHAPEREPRESENTATION($,'Body','AdvancedSweptSolid',(#31,#21));
#33=IFCPRODUCTDEFINITIONSHAPE($,$,(#32));
#34=IFCMEMBER('0bbbbbbbbbbbbbbbbbbbbb',$,'Rail',$,$,#12,#33,$,$);
ENDSEC;END-ISO-10303-21;";
        let m = model_from_text(text).unwrap();
        let mesh = &m.elements[0];
        let k = mesh.mesh.unwrap();
        assert_eq!(m.meshes.solid[k].len(), 3, "1 triangle + a square face cut in 2");
        assert_eq!(mesh.boxes[0][6], [2.0, 2.0, 0.0], "scaled by 2");
        // a shape kind it can't read is counted, and the rest of the element is still drawn
        assert_eq!(m.elements.len(), 2);
        assert_eq!(m.parts_skipped, 1);
    }

    #[test]
    fn guids_go_to_22_characters_and_back() {
        assert_eq!(guid_compress(0), "0000000000000000000000");
        assert_eq!(guid_compress(u128::MAX), "3$$$$$$$$$$$$$$$$$$$$$");
        let n = 0x67e92d78fd7630b2a2ef6071de5134d1u128;
        let s = guid_compress(n);
        assert_eq!(s.len(), 22);
        assert_eq!(guid_expand(&s), Some(n));
        assert_eq!(guid_hex(n), "67e92d78fd7630b2a2ef6071de5134d1");
        assert_eq!(guid_expand("4$$$$$$$$$$$$$$$$$$$$$"), None); // first character holds only 2 bits
        assert_eq!(normalise_hex("67E92D78-FD76-30B2-A2EF-6071DE5134D1"), "67e92d78fd7630b2a2ef6071de5134d1");
    }

    #[test]
    fn step_values_are_read_with_their_types() {
        let t = "DATA;\n#1=IFCWALL('a''b',$,*,(#2,3.5,-1.E-05),.T.,IFCLABEL('Fa\\X2\\00E7\\X0\\ade'));\n/* note */\n#2=IFCX(());\nENDSEC;";
        let e = parse(t).unwrap();
        assert_eq!(e[&1].kind, "IFCWALL");
        assert_eq!(e[&1].args[0], Val::Str("a'b".into()));
        assert_eq!(e[&1].args[1], Val::Null);
        assert_eq!(e[&1].args[2], Val::Derived);
        assert_eq!(e[&1].args[3], Val::List(vec![Val::Ref(2), Val::Num(3.5), Val::Num(-1e-5)]));
        assert_eq!(e[&1].args[4], Val::Enum("T".into()));
        assert_eq!(e[&1].args[5], Val::Typed("IFCLABEL".into(), Box::new(Val::Str("Façade".into()))));
        assert_eq!(e[&2].args, vec![Val::List(vec![])]);
        assert!(parse("DATA;\n#1=IFCWALL('open);").is_err());
    }

    #[test]
    fn reals_always_have_a_decimal_point() {
        assert_eq!(real(15.0), "15.");
        assert_eq!(real(3.4), "3.4");
        assert_eq!(real(-0.0), "0.");
        assert_eq!(real(0.075), "0.075");
        assert_eq!(text("Façade 'A'"), "'Fa\\X2\\00E7\\X0\\ade ''A'''");
    }

    #[test]
    fn panel_counts_follow_side_lengths_and_add_up() {
        let l = [BLOCK_LONG, BLOCK_SHORT, BLOCK_LONG, BLOCK_SHORT];
        for n in 0..30 {
            assert_eq!(panels_per_side(n, &l).iter().sum::<usize>(), n);
        }
        assert_eq!(panels_per_side(16, &l), [5, 3, 5, 3]);
    }

    fn unit(id: u32, block: &str, level: u8) -> Unit {
        Unit {
            panel_id: id,
            name: format!("{block}-L{level:02}-{id:04}"),
            block: block.into(),
            level,
            height_m: level as f32 * 3.4,
            panel_type: "Unitised panel".into(),
            rack: "R001".into(),
            kit: "KIT-100".into(),
            model_guid: format!("{:032x}", id as u128 * 0x1234_5678_9abc_def1),
        }
    }

    #[test]
    fn a_written_model_reads_back_with_the_same_guids_and_places() {
        let units: Vec<Unit> = (1..=10).map(|i| unit(i, if i <= 6 { "A" } else { "B" }, if i % 2 == 0 { 2 } else { 3 })).collect();
        let path = std::env::temp_dir().join(format!("stageflow_m8_{}.ifc", std::process::id()));
        assert_eq!(write_facade_model(&units, "Façade test", &path).unwrap(), 10);
        let m = read_model(&path).unwrap();
        fs::remove_file(&path).unwrap();

        assert_eq!((m.elements.len(), m.skipped), (10, 0));
        for u in &units {
            let e = m.elements.iter().find(|e| e.name == u.name).unwrap();
            assert_eq!(e.guid, u.model_guid);
            assert_eq!(e.building, format!("Block {}", u.block));
            assert_eq!(e.storey, format!("Level {}", u.level));
            // bottom at the storey height, top one panel height above, inside the block's footprint
            let b = &e.boxes[0];
            let z0 = b.iter().map(|c| c[2]).fold(f64::MAX, f64::min);
            let z1 = b.iter().map(|c| c[2]).fold(f64::MIN, f64::max);
            assert!((z0 - u.level as f64 * STOREY_HEIGHT).abs() < 1e-6);
            assert!((z1 - z0 - PANEL_HEIGHT).abs() < 1e-6);
            let x0 = if u.block == "A" { 0.0 } else { BLOCK_LONG + BLOCK_GAP };
            assert!(b.iter().all(|c| c[0] >= x0 - 1e-6 && c[0] <= x0 + BLOCK_LONG + 1e-6));
            assert!(b.iter().all(|c| c[1] >= -1e-6 && c[1] <= BLOCK_SHORT + 1e-6));
            // a unitised panel: 4 frame members, a transom and 2 glass lites, and the glass reads back as glass
            assert_eq!(e.boxes.len(), 7);
            assert_eq!(e.glass.iter().filter(|g| **g).count(), 2);
        }
    }

    #[test]
    fn each_panel_type_has_its_own_parts_inside_the_panel() {
        let w = 3.0;
        for kind in ["Unitised panel", "Spandrel panel", "Door unit", "Corner unit"] {
            let parts = panel_parts(kind, w);
            let glass = parts.iter().filter(|p| p.material == Material::Glass).count();
            match kind {
                "Spandrel panel" => assert_eq!(glass, 0, "a spandrel is solid"),
                "Door unit" => assert_eq!(glass, 2, "fanlight and door leaf"),
                "Corner unit" => assert!(parts.iter().any(|p| p.y.0 < -PANEL_THICKNESS / 2.0 - 0.1), "fins stand out"),
                _ => assert_eq!(glass, 2),
            }
            for p in &parts {
                assert!(p.x.0 >= -w / 2.0 - 1e-9 && p.x.1 <= w / 2.0 + 1e-9 && p.x.0 < p.x.1, "{kind} {p:?}");
                assert!(p.z.0 >= 0.0 && p.z.1 <= PANEL_HEIGHT + 1e-9 && p.z.0 < p.z.1, "{kind} {p:?}");
                assert!(p.y.0 < p.y.1 && p.y.1 <= PANEL_THICKNESS / 2.0 + 1e-9, "{kind} {p:?}");
            }
        }
        // a narrow door unit leaves no room for infill beside the door, and still has no gaps or overlaps that break
        assert!(panel_parts("Door unit", 1.2).iter().all(|p| p.material != Material::Infill));
    }

    #[test]
    fn shapes_it_cannot_draw_are_counted_not_guessed() {
        let t = "DATA;\n#1=IFCCARTESIANPOINT((0.,0.,0.));\n#2=IFCAXIS2PLACEMENT3D(#1,$,$);\n#3=IFCLOCALPLACEMENT($,#2);\n\
                 #4=IFCFACETEDBREP(#9);\n#5=IFCSHAPEREPRESENTATION($,'Body','Brep',(#4));\n#6=IFCPRODUCTDEFINITIONSHAPE($,$,(#5));\n\
                 #7=IFCWALL('0000000000000000000000',$,'W',$,$,#3,#6,$,$);\nENDSEC;";
        let m = model_from_text(t).unwrap();
        assert_eq!((m.elements.len(), m.skipped), (0, 1));
    }
}
