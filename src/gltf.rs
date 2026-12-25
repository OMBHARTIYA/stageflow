// Milestone 8c: glTF, the common file format for 3D models on the web
// (Sketchfab, Blender, three.js and many BIM exporters write it).
//
// A glTF model is a tree of nodes; a node can carry a mesh (triangles) and
// `extras` (free key/value data). There are no building elements as in IFC, so
// each node with a mesh becomes one element, and it links to an item through a
// key in its extras ("guid", "GlobalId" or "UniqueId") or else its name.
//
// A .glb file is one binary file: a 12-byte header, a JSON chunk that describes
// the model, and a BIN chunk with the numbers (positions, normals, indices).
// The JSON points into the numbers through "accessors" (what type, how many) and
// "bufferViews" (which bytes).
//
// glTF puts Y up; IFC and this tool put Z up. Writing turns (x, y, z) into
// (x, z, -y) and reading turns it back, a quarter turn about the x axis.

use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::ifc::{guid_compress, guid_expand, guid_hex, normalise_hex, Element, Model, V3};

/// Each element's triangles, in the same order as `Model::elements`:
/// solid ones and see-through ones (glass).
#[derive(Debug, Default, Clone)]
pub struct Meshes {
    pub solid: Vec<Vec<[V3; 3]>>,
    pub glass: Vec<Vec<[V3; 3]>>,
}

pub fn is_gltf(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("glb" | "gltf"))
}

fn to_y_up(p: V3) -> [f32; 3] {
    [p[0] as f32, p[2] as f32, -p[1] as f32]
}

fn to_z_up(p: V3) -> V3 {
    [p[0], -p[2], p[1]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

pub fn cuboid(lo: V3, hi: V3) -> [V3; 8] {
    [
        [lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]],
    ]
}

// ------------------------------------------------------------------ writing

/// The six faces of a box of 8 corners (0-3 bottom, 4-7 top).
const FACES: [[usize; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];

/// A box as 6 flat faces: 4 corners each (so each face has its own normal), wound
/// anticlockwise seen from outside, which is how glTF tells the front of a face.
fn add_box(b: &[V3; 8], pos: &mut Vec<[f32; 3]>, nor: &mut Vec<[f32; 3]>, idx: &mut Vec<u32>) {
    let centre = b.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / 8.0, a[1] + p[1] / 8.0, a[2] + p[2] / 8.0]);
    for f in FACES {
        let mut q = [b[f[0]], b[f[1]], b[f[2]], b[f[3]]];
        let mut n = unit(cross(sub(q[1], q[0]), sub(q[2], q[0])));
        let mid = [(q[0][0] + q[2][0]) / 2.0, (q[0][1] + q[2][1]) / 2.0, (q[0][2] + q[2][2]) / 2.0];
        let out = sub(mid, centre);
        if n[0] * out[0] + n[1] * out[1] + n[2] * out[2] < 0.0 {
            q = [q[0], q[3], q[2], q[1]];
            n = [-n[0], -n[1], -n[2]];
        }
        let base = pos.len() as u32;
        for p in q {
            pos.push(to_y_up(p));
            nor.push(to_y_up(n));
        }
        idx.extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
    }
}

/// Write the model as a .glb file: one node and mesh per element, a solid and a
/// glass material, and the element's GUID, type, building and storey in its extras.
/// Returns the number of triangles.
pub fn write_glb(model: &Model, path: &Path) -> Result<usize, Box<dyn Error>> {
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors, mut meshes, mut nodes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut triangles = 0;
    // adds a block of numbers to the BIN chunk and an accessor that reads it
    let mut put = |bin: &mut Vec<u8>, data: Vec<u8>, target: u32, mut accessor: Value| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        views.push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": data.len(), "target": target }));
        bin.extend_from_slice(&data);
        accessor["bufferView"] = json!(views.len() - 1);
        accessors.push(accessor);
        accessors.len() - 1
    };
    for e in &model.elements {
        let mut primitives = Vec::new();
        for (material, want_glass) in [(0, false), (1, true)] {
            let (mut pos, mut nor, mut idx) = (Vec::new(), Vec::new(), Vec::new());
            for (k, b) in e.boxes.iter().enumerate() {
                if e.glass.get(k).copied().unwrap_or(false) == want_glass {
                    add_box(b, &mut pos, &mut nor, &mut idx);
                }
            }
            if idx.is_empty() {
                continue;
            }
            triangles += idx.len() / 3;
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &pos {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            let floats = |v: &[[f32; 3]]| v.iter().flatten().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
            let n = pos.len();
            let a_pos = put(&mut bin, floats(&pos), 34962, json!({ "componentType": 5126, "count": n, "type": "VEC3", "min": lo, "max": hi }));
            let a_nor = put(&mut bin, floats(&nor), 34962, json!({ "componentType": 5126, "count": n, "type": "VEC3" }));
            let bytes: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
            let a_idx = put(&mut bin, bytes, 34963, json!({ "componentType": 5125, "count": idx.len(), "type": "SCALAR" }));
            primitives.push(json!({ "attributes": { "POSITION": a_pos, "NORMAL": a_nor }, "indices": a_idx, "material": material }));
        }
        if primitives.is_empty() {
            continue;
        }
        meshes.push(json!({ "name": e.name, "primitives": primitives }));
        let mut extras = json!({ "IfcType": e.kind, "building": e.building, "storey": e.storey });
        // no guid: a reader links the node by its name (test scenes, milestone 15)
        if !e.guid.is_empty() {
            extras["guid"] = json!(e.guid);
        }
        if let Ok(n) = u128::from_str_radix(&e.guid, 16) {
            extras["GlobalId"] = json!(guid_compress(n));
        }
        // the element's own properties travel too, as a design tool's export would carry them
        for (k, v) in &e.props {
            extras[k.as_str()] = json!(v);
        }
        nodes.push(json!({ "name": e.name, "mesh": meshes.len() - 1, "extras": extras }));
    }
    let doc = json!({
        "asset": { "version": "2.0", "generator": "stageflow (synthetic data)" },
        "scene": 0,
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": [
            { "name": "Panel", "pbrMetallicRoughness": { "baseColorFactor": [0.55, 0.57, 0.6, 1.0], "metallicFactor": 0.5, "roughnessFactor": 0.5 } },
            { "name": "Glass", "alphaMode": "BLEND", "doubleSided": true,
              "pbrMetallicRoughness": { "baseColorFactor": [0.62, 0.76, 0.86, 0.4], "metallicFactor": 0.0, "roughnessFactor": 0.1 } }
        ],
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    let mut text = serde_json::to_vec(&doc)?;
    while text.len() % 4 != 0 {
        text.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    fs::write(path, out)?;
    Ok(triangles)
}

// ------------------------------------------------------------------ reading

/// A 4x4 matrix stored column by column, as glTF stores it.
type M4 = [f64; 16];
const IDENTITY: M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut r = [0.0; 16];
    for c in 0..4 {
        for row in 0..4 {
            r[c * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[c * 4 + k]).sum();
        }
    }
    r
}

fn apply(m: &M4, p: V3) -> V3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

fn nums(v: Option<&Value>) -> Option<Vec<f64>> {
    v?.as_array()?.iter().map(Value::as_f64).collect()
}

/// A node's own placement: a matrix, or translation × rotation × scale.
fn local(node: &Value) -> M4 {
    if let Some(m) = nums(node.get("matrix")).filter(|m| m.len() == 16) {
        return m.try_into().unwrap_or(IDENTITY);
    }
    let t = nums(node.get("translation")).filter(|v| v.len() == 3).unwrap_or(vec![0.0; 3]);
    let q = nums(node.get("rotation")).filter(|v| v.len() == 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
    let s = nums(node.get("scale")).filter(|v| v.len() == 3).unwrap_or(vec![1.0; 3]);
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    // the rotation's three columns, each times its scale
    let c0 = [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)];
    let c1 = [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)];
    let c2 = [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)];
    [
        c0[0] * s[0], c0[1] * s[0], c0[2] * s[0], 0.0,
        c1[0] * s[1], c1[1] * s[1], c1[2] * s[1], 0.0,
        c2[0] * s[2], c2[1] * s[2], c2[2] * s[2], 0.0,
        t[0], t[1], t[2], 1.0,
    ]
}

/// Base64 (used for data built into a .gltf file as "data:...;base64,...").
fn base64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

struct Doc {
    j: Value,
    buffers: Vec<Vec<u8>>,
}

impl Doc {
    fn list(&self, key: &str) -> &[Value] {
        self.j.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
    /// The bytes an accessor reads: (buffer, first byte, step between items, count).
    fn view(&self, acc: &Value, item: usize) -> Option<(&[u8], usize, usize, usize)> {
        if acc.get("sparse").is_some() {
            return None;
        }
        let v = self.list("bufferViews").get(acc.get("bufferView")?.as_u64()? as usize)?;
        let buf = self.buffers.get(v.get("buffer")?.as_u64()? as usize)?;
        let at = |o: &Value| o.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let start = at(v) + at(acc);
        let stride = v.get("byteStride").and_then(Value::as_u64).map(|s| s as usize).unwrap_or(item);
        let count = acc.get("count")?.as_u64()? as usize;
        if count > 0 && start + stride * (count - 1) + item > buf.len() {
            return None;
        }
        Some((buf, start, stride, count))
    }
    fn positions(&self, i: usize) -> Option<Vec<V3>> {
        let acc = self.list("accessors").get(i)?;
        if acc.get("componentType")?.as_u64()? != 5126 || acc.get("type")?.as_str()? != "VEC3" {
            return None;
        }
        let (b, start, stride, n) = self.view(acc, 12)?;
        let f = |p: usize| f32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]) as f64;
        Some((0..n).map(|k| start + k * stride).map(|p| [f(p), f(p + 4), f(p + 8)]).collect())
    }
    fn indices(&self, i: usize) -> Option<Vec<u32>> {
        let acc = self.list("accessors").get(i)?;
        let size = match acc.get("componentType")?.as_u64()? {
            5121 => 1,
            5123 => 2,
            5125 => 4,
            _ => return None,
        };
        let (b, start, stride, n) = self.view(acc, size)?;
        Some(
            (0..n)
                .map(|k| start + k * stride)
                .map(|p| match size {
                    1 => b[p] as u32,
                    2 => u16::from_le_bytes([b[p], b[p + 1]]) as u32,
                    _ => u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]),
                })
                .collect(),
        )
    }
    /// See-through: blended with an alpha below 0.9, or using the transmission extension.
    fn is_glass(&self, material: Option<u64>) -> bool {
        let Some(m) = material.and_then(|m| self.list("materials").get(m as usize)) else { return false };
        let alpha = nums(m.pointer("/pbrMetallicRoughness/baseColorFactor")).and_then(|c| c.get(3).copied()).unwrap_or(1.0);
        (m.get("alphaMode").and_then(Value::as_str) == Some("BLEND") && alpha < 0.9) || m.pointer("/extensions/KHR_materials_transmission").is_some()
    }
}

/// Split a .glb file into its JSON and its BIN chunk.
fn split_glb(b: &[u8]) -> Result<(Value, Option<Vec<u8>>), Box<dyn Error>> {
    let u = |o: usize| -> Result<usize, String> {
        b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).ok_or_else(|| "the .glb file ends early".to_string())
    };
    if u(4)? != 2 {
        return Err("only glTF 2.0 files can be read".into());
    }
    let (mut json, mut bin, mut o) = (None, None, 12);
    while o + 8 <= b.len() {
        let (len, kind) = (u(o)?, u(o + 4)?);
        let data = b.get(o + 8..o + 8 + len).ok_or("a chunk of the .glb file ends early")?;
        match kind {
            0x4E4F_534A => json = Some(serde_json::from_slice(data)?),
            0x004E_4942 => bin = Some(data.to_vec()),
            _ => {} // unknown chunks are skipped, as the format asks
        }
        o += 8 + len;
    }
    Ok((json.ok_or("the .glb file has no JSON chunk")?, bin))
}

/// Read a .glb or .gltf file: one element per node with triangles, linked by a
/// key in its extras or its name. Elements carry their bounding box as their one
/// box (for the SVG views and the page); `Meshes` holds the triangles.
pub fn read_bytes(bytes: &[u8], folder: Option<&Path>) -> Result<(Model, Meshes), Box<dyn Error>> {
    let (j, bin) = if bytes.starts_with(b"glTF") { split_glb(bytes)? } else { (serde_json::from_slice(bytes).map_err(|_| "this is not a glTF file inside, whatever its name says")?, None) };
    if let Some(req) = j.get("extensionsRequired").and_then(Value::as_array).filter(|r| !r.is_empty()) {
        let names: Vec<&str> = req.iter().filter_map(Value::as_str).collect();
        return Err(format!("this glTF file needs {}, which stageflow can't read (export it again without compression)", names.join(", ")).into());
    }
    let mut buffers = Vec::new();
    let mut bin = bin;
    for b in j.get("buffers").and_then(Value::as_array).cloned().unwrap_or_default() {
        let data = match b.get("uri").and_then(Value::as_str) {
            None => bin.take().ok_or("a buffer has no data")?,
            Some(u) if u.starts_with("data:") => base64(u.split_once(',').map(|x| x.1).unwrap_or("")).ok_or("a built-in buffer is not valid base64")?,
            Some(u) => {
                // only files next to the model (no "..", no absolute paths)
                if u.contains("..") || u.contains(':') || u.starts_with('/') || u.starts_with('\\') {
                    return Err(format!("the buffer file {u} is outside the model's folder").into());
                }
                let dir = folder.ok_or_else(|| format!("its shapes are in another file, {u}: give the path of the .gltf on this computer instead, or export a .glb"))?;
                fs::read(dir.join(u)).map_err(|e| format!("cannot read the buffer file {u}: {e}"))?
            }
        };
        buffers.push(data);
    }
    let doc = Doc { j, buffers };

    // the nodes to start from: the scene's, or every node that is no other node's child
    let all = doc.list("nodes");
    let scene = doc.j.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = match doc.list("scenes").get(scene).and_then(|s| s.get("nodes")).and_then(Value::as_array) {
        Some(r) => r.iter().filter_map(Value::as_u64).map(|n| n as usize).collect(),
        None => {
            let children: std::collections::HashSet<u64> =
                all.iter().filter_map(|n| n.get("children").and_then(Value::as_array)).flatten().filter_map(Value::as_u64).collect();
            (0..all.len()).filter(|n| !children.contains(&(*n as u64))).collect()
        }
    };
    let mut model = Model::default();
    let mut meshes = Meshes::default();
    // depth first, in the file's order (a stack pops the last first, so push in reverse)
    let mut stack: Vec<(usize, M4, usize)> = roots.into_iter().rev().map(|n| (n, IDENTITY, 0)).collect();
    while let Some((n, parent, depth)) = stack.pop() {
        let Some(node) = all.get(n) else { continue };
        if depth > 64 {
            continue;
        }
        let world = mul(&parent, &local(node));
        let children: Vec<u64> = node.get("children").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect();
        for c in children.into_iter().rev() {
            stack.push((c as usize, world, depth + 1));
        }
        let Some(mesh) = node.get("mesh").and_then(Value::as_u64).and_then(|m| doc.list("meshes").get(m as usize)) else { continue };
        let (mut solid, mut glass) = (Vec::new(), Vec::new());
        let mut unreadable = false;
        for p in mesh.get("primitives").and_then(Value::as_array).into_iter().flatten() {
            let mode = p.get("mode").and_then(Value::as_u64).unwrap_or(4);
            let pos = p.pointer("/attributes/POSITION").and_then(Value::as_u64).and_then(|a| doc.positions(a as usize));
            let Some(pos) = pos else {
                unreadable = true;
                continue;
            };
            let idx: Vec<u32> = match p.get("indices").and_then(Value::as_u64) {
                Some(a) => match doc.indices(a as usize) {
                    Some(i) => i,
                    None => {
                        unreadable = true;
                        continue;
                    }
                },
                None => (0..pos.len() as u32).collect(),
            };
            // triangles (4), a strip (5) or a fan (6); points and lines are left out
            let tri: Vec<[u32; 3]> = match mode {
                4 => idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
                5 => (0..idx.len().saturating_sub(2)).map(|i| if i % 2 == 0 { [idx[i], idx[i + 1], idx[i + 2]] } else { [idx[i + 1], idx[i], idx[i + 2]] }).collect(),
                6 => (1..idx.len().saturating_sub(1)).map(|i| [idx[0], idx[i], idx[i + 1]]).collect(),
                _ => continue,
            };
            let into = if doc.is_glass(p.get("material").and_then(Value::as_u64)) { &mut glass } else { &mut solid };
            for t in tri {
                if t.iter().any(|&i| i as usize >= pos.len()) {
                    unreadable = true;
                    break;
                }
                into.push(t.map(|i| to_z_up(apply(&world, pos[i as usize]))));
            }
        }
        if solid.is_empty() && glass.is_empty() {
            if unreadable {
                model.skipped += 1;
            }
            continue;
        }
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in solid.iter().chain(&glass).flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let extra = |k: &str| node.pointer(&format!("/extras/{k}")).and_then(Value::as_str).map(str::to_string);
        let name = node.get("name").or(mesh.get("name")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("node {n}"));
        // the link key: a GUID in the extras (hex, or IFC's 22 characters), a Revit UniqueId, or else the name
        let guid = extra("guid")
            .or_else(|| extra("GlobalId").map(|g| guid_expand(&g).map(guid_hex).unwrap_or(g)))
            .or_else(|| extra("UniqueId"))
            .unwrap_or_else(|| name.clone());
        model.elements.push(Element {
            kind: extra("IfcType").unwrap_or_else(|| "glTF mesh".into()),
            guid: normalise_hex(&guid),
            name,
            building: extra("building").unwrap_or_default(),
            storey: extra("storey").unwrap_or_default(),
            boxes: vec![cuboid(lo, hi)],
            glass: vec![false],
            mesh: Some(meshes.solid.len()),
            // milestone 15: the node's other extras (a design tool's parameters) as properties
            props: node
                .get("extras")
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .filter(|(k, _)| !["guid", "GlobalId", "UniqueId", "IfcType", "building", "storey"].contains(&k.as_str()))
                        .filter_map(|(k, v)| match v {
                            Value::String(s) => Some((k.clone(), s.clone())),
                            Value::Number(n) => Some((k.clone(), n.to_string())),
                            Value::Bool(b) => Some((k.clone(), b.to_string())),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default(),
        });
        meshes.solid.push(solid);
        meshes.glass.push(glass);
    }
    Ok((model, meshes))
}

/// The triangles as the viewer reads them: "SFM1", the element count, then for each
/// element its solid triangles and its glass triangles (a count, then 9 numbers
/// each, Z up), all little-endian.
pub fn mesh_bin(model: &Model, meshes: &Meshes) -> Vec<u8> {
    let mut out = b"SFM1".to_vec();
    out.extend_from_slice(&(model.elements.len() as u32).to_le_bytes());
    let empty = Vec::new();
    for e in &model.elements {
        for list in [&meshes.solid, &meshes.glass] {
            let tris = e.mesh.and_then(|k| list.get(k)).unwrap_or(&empty);
            out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
            for p in tris.iter().flatten().flatten() {
                out.extend_from_slice(&(*p as f32).to_le_bytes());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> Result<(Model, Meshes), Box<dyn Error>> {
        read_bytes(&fs::read(path)?, path.parent())
    }

    fn element(name: &str, guid: &str, boxes: Vec<[V3; 8]>, glass: Vec<bool>) -> Element {
        Element { kind: "IFCPLATE".into(), guid: guid.into(), name: name.into(), building: "Block A".into(), storey: "Level 2".into(), boxes, glass, mesh: None, props: vec![] }
    }

    #[test]
    fn a_written_glb_reads_back_with_the_same_elements_and_shapes() {
        let frame = cuboid([0.0, 0.0, 6.8], [0.07, 0.15, 10.1]);
        let pane = cuboid([0.07, 0.03, 6.9], [2.9, 0.06, 10.0]);
        let m = Model {
            elements: vec![
                element("A-L02-0001", "00000000000000000000000000000abc", vec![frame, pane], vec![false, true]),
                element("A-L02-0002", "0000000000000000000000000000beef", vec![cuboid([3.0, 0.0, 6.8], [6.0, 0.15, 10.1])], vec![false]),
            ],
            skipped: 0,
            ..Default::default()
        };
        let path = std::env::temp_dir().join(format!("stageflow_8c_{}.glb", std::process::id()));
        assert_eq!(write_glb(&m, &path).unwrap(), 36);
        let (r, meshes) = read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(r.elements.len(), 2);
        let e = &r.elements[0];
        assert_eq!((e.name.as_str(), e.guid.as_str(), e.kind.as_str()), ("A-L02-0001", "00000000000000000000000000000abc", "IFCPLATE"));
        assert_eq!((e.building.as_str(), e.storey.as_str()), ("Block A", "Level 2"));
        assert_eq!((meshes.solid[0].len(), meshes.glass[0].len()), (12, 12), "the frame is solid, the pane is glass");
        // the bounding box comes back in Z-up metres
        let b = &e.boxes[0];
        assert!((b[0][0] - 0.0).abs() < 1e-5 && (b[0][2] - 6.8).abs() < 1e-5 && (b[6][0] - 2.9).abs() < 1e-5 && (b[6][2] - 10.1).abs() < 1e-5);
        // every face points outwards: its normal (from the winding) points away from the box centre
        for t in &meshes.solid[1] {
            let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            let mid = [(t[0][0] + t[1][0] + t[2][0]) / 3.0 - 4.5, (t[0][1] + t[1][1] + t[2][1]) / 3.0 - 0.075, (t[0][2] + t[1][2] + t[2][2]) / 3.0 - 8.45];
            assert!(n[0] * mid[0] + n[1] * mid[1] + n[2] * mid[2] > 0.0);
        }
        let bin = mesh_bin(&r, &meshes);
        assert_eq!(&bin[..4], b"SFM1");
        assert_eq!(bin.len(), 8 + 2 * 8 + (12 + 12 + 12) * 36);
    }

    #[test]
    fn a_gltf_with_placed_nodes_and_built_in_data() {
        // one triangle, in a node moved 10 up (glTF's y) under a parent moved 5 along x;
        // the data is base64 in the file; no extras, so the name is the link key
        let floats: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0].iter().flat_map(|f| f.to_le_bytes()).collect();
        let b64 = {
            const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut s = String::new();
            for c in floats.chunks(3) {
                let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
                for k in 0..4 {
                    s.push(if k <= c.len() { A[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
                }
            }
            s
        };
        let doc = json!({
            "asset": {"version": "2.0"},
            "nodes": [{"name": "parent", "translation": [5, 0, 0], "children": [1]}, {"name": "B-L01-0007", "mesh": 0, "translation": [0, 10, 0]}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}],
            "bufferViews": [{"buffer": 0, "byteLength": 36}],
            "buffers": [{"byteLength": 36, "uri": format!("data:application/octet-stream;base64,{b64}")}]
        });
        let path = std::env::temp_dir().join(format!("stageflow_8c_{}.gltf", std::process::id()));
        fs::write(&path, doc.to_string()).unwrap();
        let (m, meshes) = read(&path).unwrap();
        assert_eq!(m.elements.len(), 1);
        assert_eq!(m.elements[0].name, "B-L01-0007");
        assert_eq!(m.elements[0].guid, normalise_hex("B-L01-0007"));
        let t = meshes.solid[0][0];
        // (0,0,0) moved to (5,10,0) in glTF = (5,0,10) with Z up; glTF's -z (0,0,-1) is +y here
        assert!(t.iter().zip([[5.0, 0.0, 10.0], [6.0, 0.0, 10.0], [5.0, 1.0, 10.0]]).all(|(a, b)| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9)), "{t:?}");

        // a file that needs compression stageflow does not read is refused with a reason
        let mut d2 = doc.clone();
        d2["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
        fs::write(&path, d2.to_string()).unwrap();
        let err = read(&path).unwrap_err().to_string();
        fs::remove_file(&path).unwrap();
        assert!(err.contains("KHR_draco_mesh_compression"), "{err}");
    }

    #[test]
    fn base64_and_matrices() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGk").unwrap(), b"hi");
        // a quarter turn about z (quaternion) moves x to y
        let m = local(&json!({"rotation": [0.0, 0.0, std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2]}));
        let p = apply(&m, [1.0, 0.0, 0.0]);
        assert!((p[0]).abs() < 1e-9 && (p[1] - 1.0).abs() < 1e-9);
    }
}
