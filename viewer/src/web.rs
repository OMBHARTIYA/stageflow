// The browser part of the viewer: WebGL drawing, mouse and keyboard, and the
// HTML controls around the picture. Everything it decides comes from scene.rs,
// math.rs, cube.rs and panels.rs, which are tested without a browser.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{
    AddEventListenerOptions, Document, Element, Event, HtmlCanvasElement, HtmlElement, HtmlInputElement, HtmlSelectElement,
    KeyboardEvent, MouseEvent, PointerEvent, WebGl2RenderingContext as GL, WebGlBuffer, WebGlProgram, WebGlUniformLocation,
    WebGlVertexArrayObject, WheelEvent,
};

use crate::cube;
use crate::touch::{Fingers, Gesture};
use crate::math::{self, Camera, V3};
use crate::measure::{self, Measure};
use crate::panels::{self, esc};
use crate::scene::{self, bounds, hex, Data, Mode, Palette, Scene, State, FLOATS_LINE, FLOATS_TRI};

const VERTEX: &str = "#version 300 es
in vec3 aPos; in vec3 aNrm; in vec4 aCol; in vec4 aFly; in float aGap;
uniform mat4 uMVP; uniform float uFar; uniform float uHolo; uniform float uTime; uniform vec2 uOff;
uniform float uPx;   // how many pixels a metre takes, one metre from the camera
uniform vec3 uFade;  // edges this many pixels apart are at their least, at their full strength; and that least
out vec3 vN; out vec4 vC; out vec3 vP; out float vHot;
void main() {
  vec3 p = aPos; vN = aNrm; vC = aCol; vHot = 0.0;
  if (uHolo > 0.5) {
    // aFly: when this part moved on a step, and from where it flies to its place
    float t = uTime - aFly.x, land = dot(aFly.yzw, aFly.yzw) > 0.0 ? 0.85 : 0.15;
    float left = pow(1.0 - clamp(t / 0.85, 0.0, 1.0), 3.0);
    p += aFly.yzw * left;
    vHot = t < 0.0 ? 0.0 : exp(-3.2 * abs(t - land)); // white hot as it clicks in
    vC.a *= smoothstep(0.0, 0.25, t);
  }
  gl_Position = uMVP * vec4(p, 1.0); vP = p;
  // edges closer together than the screen can show would pile up into one bright patch
  if (aGap > 0.0) vC.a *= mix(uFade.z, 1.0, smoothstep(uFade.x, uFade.y, aGap * uPx / max(gl_Position.w, 0.01)));
  gl_Position.xy += uOff * gl_Position.w;
  // an alpha below zero marks the edges of small parts: full from close by, gone from afar,
  // where the edges would otherwise be all there is to see of the part
  if (aCol.a < 0.0) vC.a = -aCol.a * clamp(30.0 / max(gl_Position.w, uFar) - 0.3, 0.0, 1.0);
  if (uHolo > 0.5 && vC.a < 0.004) gl_Position = vec4(2.0, 2.0, 2.0, 1.0); // nothing to see: outside the picture, so not painted
}";

// Two fixed lights, so each side of a block gets its own shade (flat shading).
const FRAGMENT: &str = "#version 300 es
precision highp float;
in vec3 vN; in vec4 vC; in vec3 vP; in float vHot;
uniform float uLit; uniform float uHolo; uniform float uGain;
uniform vec3 uEye;  // the way the camera looks
uniform vec3 uLo; uniform vec3 uHi; uniform float uFloor; // the section, and the height the ground grid is under
uniform vec4 uScan; // height of the scan line and of the building-up edge, and how wide they are
out vec4 outColor;
void main() {
  if (vP.z > uFloor && (any(lessThan(vP, uLo)) || any(greaterThan(vP, uHi)))) discard;
  vec3 n = normalize(vN);
  if (uHolo > 0.5) {
    if (vP.z > uScan.y) discard;
    float band = exp(-abs(vP.z - uScan.x) / uScan.z), rise = exp(-abs(vP.z - uScan.y) / uScan.z);
    float a = vC.a;
    // faces are lit like an object, with a brighter rim, so shapes stay readable from close by
    if (uLit > 0.5) {
      if (dot(n, uEye) > 0.0) n = -n;
      float rim = 1.0 - abs(dot(n, uEye));
      float k = 0.42 + 0.48 * max(dot(n, normalize(vec3(-0.45, -0.75, 0.55))), 0.0) + 0.20 * max(dot(n, normalize(vec3(0.6, 0.35, 0.25))), 0.0) + 0.18 * rim * rim;
      outColor = vec4(mix(vC.rgb * k, vec3(1.0), clamp(0.85 * vHot + 0.6 * rise + 0.12 * band, 0.0, 1.0)), a);
      return;
    }
    a *= 1.0 + 1.6 * band + 3.0 * vHot + 3.0 * rise;
    outColor = vec4(mix(vC.rgb, vec3(1.0), clamp(0.9 * vHot + 0.7 * rise + 0.25 * band, 0.0, 1.0)), min(a, 1.0) * uGain);
    return;
  }
  if (!gl_FrontFacing) n = -n; // lit from both sides: models from other tools don't always face their triangles outwards
  float k = 0.70 + 0.26 * max(dot(n, normalize(vec3(-0.45, -0.75, 0.55))), 0.0)
                 + 0.10 * max(dot(n, normalize(vec3(0.6, 0.35, 0.25))), 0.0);
  outColor = vec4(vC.rgb * mix(1.0, k, uLit), vC.a);
}";

#[wasm_bindgen]
extern "C" {
    /// The browser's clock, in milliseconds since the page opened.
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn clock() -> f64;
}

/// Seconds since the page opened.
fn now() -> f32 {
    (clock() / 1000.0) as f32
}

/// Milestone 19: what the hologram adds to the drawing.
struct Holo {
    on: WebGlUniformLocation,
    time: WebGlUniformLocation,
    off: WebGlUniformLocation,
    gain: WebGlUniformLocation,
    px: WebGlUniformLocation,
    fade: WebGlUniformLocation,
    /// (corners of solid blocks, their first line end, the line end after their last)
    blocks: (i32, i32, i32),
    eye: WebGlUniformLocation,
    scan: WebGlUniformLocation,
    a_fly: u32,
    a_gap: u32,
    tri_buf: WebGlBuffer,
    line_buf: WebGlBuffer,
    gap_buf: WebGlBuffer,
    /// The system asks for less motion: a still hologram.
    still: bool,
    /// When it was switched on: the model builds up from the ground.
    since: f32,
    last: f32,
    /// A next picture has been asked for.
    running: bool,
    /// The timeline plays: the model turns slowly.
    playing: bool,
}

/// Size of the view cube in CSS pixels.
const CUBE: f32 = 64.0;

struct Drag {
    x: i32,
    y: i32,
    pan: bool,
    add: bool,
    moved: bool,
    /// When it began, in the browser's milliseconds: a finger held still adds to the selection.
    since: f64,
}

/// How far a finger may wander and still be a tap, and how long until it is a hold.
const TAP_PX: i32 = 10;
const HOLD_MS: f64 = 450.0;

struct App {
    doc: Document,
    canvas: HtmlCanvasElement,
    gl: GL,
    u_mvp: WebGlUniformLocation,
    u_lit: WebGlUniformLocation,
    u_far: WebGlUniformLocation,
    /// The section: lowest and highest corner, and the height the ground grid is under.
    u_section: (WebGlUniformLocation, WebGlUniformLocation, WebGlUniformLocation),
    tri_vao: WebGlVertexArrayObject,
    line_vao: WebGlVertexArrayObject,
    tri_buf: WebGlBuffer,
    line_buf: WebGlBuffer,
    /// (triangle corners, first ghost corner, line ends, first ghost line end)
    counts: (i32, i32, i32, i32),
    /// Where each element is in the two buffers (`Mesh::spans`).
    spans: Vec<[usize; 4]>,
    scene: Scene,
    state: State,
    cam: Camera,
    palette: Palette,
    background: [f32; 3],
    /// Columns that can be coloured by.
    columns: Vec<String>,
    drag: Option<Drag>,
    fingers: Fingers,
    /// The last tap (when, x, y): a second one soon after, on the same spot, flies there.
    tap: Option<(f64, i32, i32)>,
    holo: Holo,
    measure: Measure,
}

fn compile(gl: &GL, kind: u32, src: &str) -> Result<web_sys::WebGlShader, JsValue> {
    let sh = gl.create_shader(kind).ok_or("cannot create a shader")?;
    gl.shader_source(&sh, src);
    gl.compile_shader(&sh);
    if gl.get_shader_parameter(&sh, GL::COMPILE_STATUS).as_bool() == Some(true) {
        Ok(sh)
    } else {
        Err(gl.get_shader_info_log(&sh).unwrap_or_default().into())
    }
}

fn program(gl: &GL) -> Result<WebGlProgram, JsValue> {
    let p = gl.create_program().ok_or("cannot create a program")?;
    gl.attach_shader(&p, &compile(gl, GL::VERTEX_SHADER, VERTEX)?);
    gl.attach_shader(&p, &compile(gl, GL::FRAGMENT_SHADER, FRAGMENT)?);
    gl.link_program(&p);
    if gl.get_program_parameter(&p, GL::LINK_STATUS).as_bool() == Some(true) {
        Ok(p)
    } else {
        Err(gl.get_program_info_log(&p).unwrap_or_default().into())
    }
}

/// Numbers as the graphics card takes them. WebAssembly keeps them in the same order, so
/// they are looked at where they are: a copy of a large model would take a while.
fn bytes(v: &[f32]) -> &[u8] {
    // safe: every f32 is four valid bytes, and bytes may start anywhere
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

/// The nearest element at or above the event's target that has `attr`.
fn closest(e: &Event, attr: &str) -> Option<Element> {
    e.target()?.dyn_into::<Element>().ok()?.closest(&format!("[{attr}]")).ok()?
}

impl App {
    fn new(doc: Document, root: &Element, data: Data) -> Result<App, JsValue> {
        let canvas: HtmlCanvasElement = doc.get_element_by_id("v3c").ok_or("no canvas #v3c")?.dyn_into()?;
        let gl: GL = canvas.get_context("webgl2")?.ok_or("this browser has no WebGL2")?.dyn_into()?;
        let prog = program(&gl)?;
        gl.use_program(Some(&prog));
        let attr = |name: &str| gl.get_attrib_location(&prog, name) as u32;
        let (a_pos, a_nrm, a_col) = (attr("aPos"), attr("aNrm"), attr("aCol"));
        let u_mvp = gl.get_uniform_location(&prog, "uMVP").ok_or("no uMVP")?;
        let u_lit = gl.get_uniform_location(&prog, "uLit").ok_or("no uLit")?;
        let u_far = gl.get_uniform_location(&prog, "uFar").ok_or("no uFar")?;

        let uni = |name: &str| gl.get_uniform_location(&prog, name).ok_or(format!("no {name}"));
        let u_section = (uni("uLo")?, uni("uHi")?, uni("uFloor")?);
        let holo = Holo {
            on: uni("uHolo")?,
            time: uni("uTime")?,
            off: uni("uOff")?,
            gain: uni("uGain")?,
            px: uni("uPx")?,
            fade: uni("uFade")?,
            blocks: (0, 0, 0),
            eye: uni("uEye")?,
            scan: uni("uScan")?,
            a_fly: attr("aFly"),
            a_gap: attr("aGap"),
            tri_buf: gl.create_buffer().ok_or("no buffer")?,
            line_buf: gl.create_buffer().ok_or("no buffer")?,
            gap_buf: gl.create_buffer().ok_or("no buffer")?,
            still: false,
            since: 0.0,
            last: 0.0,
            running: false,
            playing: false,
        };

        // triangles: position, normal, colour for each corner
        let tri_vao = gl.create_vertex_array().ok_or("no vertex array")?;
        let tri_buf = gl.create_buffer().ok_or("no buffer")?;
        gl.bind_vertex_array(Some(&tri_vao));
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&tri_buf));
        let stride = (FLOATS_TRI * 4) as i32;
        for (l, size, off) in [(a_pos, 3, 0), (a_nrm, 3, 12), (a_col, 4, 24)] {
            gl.enable_vertex_attrib_array(l);
            gl.vertex_attrib_pointer_with_i32(l, size, GL::FLOAT, false, stride, off);
        }
        // lines: position, colour (no light on lines)
        let line_vao = gl.create_vertex_array().ok_or("no vertex array")?;
        let line_buf = gl.create_buffer().ok_or("no buffer")?;
        gl.bind_vertex_array(Some(&line_vao));
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&line_buf));
        let stride = (FLOATS_LINE * 4) as i32;
        for (l, size, off) in [(a_pos, 3, 0), (a_col, 4, 12)] {
            gl.enable_vertex_attrib_array(l);
            gl.vertex_attrib_pointer_with_i32(l, size, GL::FLOAT, false, stride, off);
        }
        gl.vertex_attrib3f(a_nrm, 0.0, 0.0, 1.0);
        gl.bind_vertex_array(None);

        // colours from the dashboard's CSS, so light and dark mode match the other charts
        let css = web_sys::window().ok_or("no window")?.get_computed_style(root)?.ok_or("no style")?;
        let raw = |name: &str| css.get_property_value(name).unwrap_or_default();
        let holo = Holo { still: raw("--still").trim() == "1", ..holo };
        let var = |name: &str, fallback: [f32; 3]| hex(&raw(name)).unwrap_or(fallback);
        let palette = Palette {
            groups: [
                var("--seg-0", [0.52, 0.73, 0.95]),
                var("--seg-1", [0.14, 0.44, 0.80]),
                var("--seg-2", [0.05, 0.24, 0.49]),
                var("--text-secondary", [0.4, 0.4, 0.4]),
                var("--nolink", [0.7, 0.7, 0.68]),
            ],
            core: var("--core-x", [0.82, 0.82, 0.81]),
            select: var("--series-2", [0.96, 0.45, 0.19]),
            joint: var("--surface-1", [1.0, 1.0, 1.0]),
            cat: [var("--series-1", [0.15, 0.49, 0.88]), var("--series-2", [0.96, 0.45, 0.19]), var("--cat-3", [0.0, 0.72, 0.58])],
            other: var("--cat-other", [0.72, 0.72, 0.72]),
            ramp: raw("--ramp").split(',').filter_map(hex).collect(),
            ink: var("--text-primary", [0.1, 0.1, 0.1]),
            grid: var("--v3-grid", [0.81, 0.82, 0.84]),
        };
        // a light grey behind the model (dark grey in dark mode), so white joints and pale panels stand out
        let background = var("--v3-bg", [0.91, 0.92, 0.93]);

        let select = data.select.clone();
        let scene = Scene::new(data);
        let mut state = scene.initial_state();
        let mut cam = Camera { target: [0.0; 3], yaw: 35f32.to_radians(), pitch: 28f32.to_radians(), dist: 50.0, ortho: false };
        let aspect = canvas.client_width().max(1) as f32 / canvas.client_height().max(1) as f32;
        if let Some((lo, hi)) = scene.visible_bounds(&state) {
            cam.fit(lo, hi, aspect);
        }
        if let Some(id) = select {
            state.selected = scene.els.iter().position(|e| e.id == id).into_iter().collect();
        }
        let columns = scene.columns();
        Ok(App {
            doc, canvas, gl, u_mvp, u_lit, u_far, u_section, tri_vao, line_vao, tri_buf, line_buf, counts: (0, 0, 0, 0), spans: vec![],
            scene, state, cam, palette, background, columns, drag: None, fingers: Fingers::default(), tap: None, holo, measure: Measure::default(),
        })
    }

    /// Rebuild the triangles and lines after anything shown has changed.
    fn rebuild(&mut self) {
        let m = self.scene.mesh(&self.state, &self.palette);
        let gl = &self.gl;
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.tri_buf));
        gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, bytes(&m.tris), GL::DYNAMIC_DRAW);
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.line_buf));
        gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, bytes(&m.lines), GL::DYNAMIC_DRAW);
        for (vao, buf, v) in [(&self.tri_vao, &self.holo.tri_buf, &m.tri_flight), (&self.line_vao, &self.holo.line_buf, &m.line_flight)] {
            gl.bind_vertex_array(Some(vao));
            if self.state.mode == Mode::Hologram {
                gl.bind_buffer(GL::ARRAY_BUFFER, Some(buf));
                gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, bytes(v), GL::DYNAMIC_DRAW);
                gl.enable_vertex_attrib_array(self.holo.a_fly);
                gl.vertex_attrib_pointer_with_i32(self.holo.a_fly, 4, GL::FLOAT, false, 0, 0);
            } else {
                gl.disable_vertex_attrib_array(self.holo.a_fly);
            }
        }
        // (the lines are still the ones bound)
        if self.state.mode == Mode::Hologram {
            gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.holo.gap_buf));
            gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, bytes(&m.line_gap), GL::DYNAMIC_DRAW);
            gl.enable_vertex_attrib_array(self.holo.a_gap);
            gl.vertex_attrib_pointer_with_i32(self.holo.a_gap, 1, GL::FLOAT, false, 0, 0);
        } else {
            gl.disable_vertex_attrib_array(self.holo.a_gap);
        }
        gl.bind_vertex_array(None);
        self.holo.blocks = (m.solid_tris as i32, m.solid_line_from as i32, m.solid_line_to as i32);
        self.counts = (
            (m.tris.len() / FLOATS_TRI) as i32,
            m.ghost_tri_start as i32,
            (m.lines.len() / FLOATS_LINE) as i32,
            m.ghost_line_start as i32,
        );
        self.spans = m.spans;
    }

    /// Milestone 24: another element is under the mouse. Only it and the one before change
    /// colour, so only they are written again.
    fn hover(&mut self, now: Option<usize>) {
        let before = std::mem::replace(&mut self.state.hover, now);
        if let Some(i) = now {
            let view = self.cam.view_proj(self.aspect());
            self.state.hover_calm = scene::hover_calm(&self.scene.els[i].boxes, |p| view.project_front(p));
        }
        let changed: Vec<(usize, scene::Mesh)> = [before, now].into_iter().flatten().map(|i| (i, self.scene.mesh_of(&self.state, &self.palette, Some(i)))).collect();
        if changed.iter().any(|(i, m)| self.spans.get(*i).is_none_or(|s| [s[1] - s[0], s[3] - s[2]] != [m.tris.len(), m.lines.len()])) {
            return self.rebuild();
        }
        let gl = &self.gl;
        for (i, m) in &changed {
            let at = self.spans[*i];
            for (buf, from, v) in [(&self.tri_buf, at[0], &m.tris), (&self.line_buf, at[2], &m.lines)] {
                gl.bind_buffer(GL::ARRAY_BUFFER, Some(buf));
                gl.buffer_sub_data_with_i32_and_u8_array(GL::ARRAY_BUFFER, from as i32 * 4, bytes(v));
            }
        }
    }

    fn aspect(&self) -> f32 {
        self.canvas.client_width().max(1) as f32 / self.canvas.client_height().max(1) as f32
    }

    /// Draw one picture, then move the view cube and the selection label to match.
    /// Called after every change (there is no animation loop).
    fn draw(&self) {
        let gl = &self.gl;
        let ratio = web_sys::window().map(|w| w.device_pixel_ratio()).unwrap_or(1.0);
        let (w, h) = ((self.canvas.client_width() as f64 * ratio) as u32, (self.canvas.client_height() as f64 * ratio) as u32);
        if self.canvas.width() != w || self.canvas.height() != h {
            self.canvas.set_width(w);
            self.canvas.set_height(h);
        }
        gl.viewport(0, 0, w as i32, h as i32);
        // the camera, readable from the page (handy when testing the viewer by script)
        let c = &self.cam;
        let _ = self.canvas.set_attribute(
            "data-camera",
            &format!(
                "target {:.2} {:.2} {:.2}; yaw {:.3}; pitch {:.3}; dist {:.2}; ortho {}; buffer {w}x{h}",
                c.target[0], c.target[1], c.target[2], c.yaw, c.pitch, c.dist, c.ortho
            ),
        );
        let holo = self.state.mode == Mode::Hologram;
        gl.uniform1f(Some(&self.holo.on), if holo { 1.0 } else { 0.0 });
        gl.uniform2f(Some(&self.holo.off), 0.0, 0.0);
        // a hair wider than the section, so its own cut faces are inside
        let [lo, hi] = self.state.clip.unwrap_or([[-1.0e9; 3], [1.0e9; 3]]);
        gl.uniform3f(Some(&self.u_section.0), lo[0] - 0.002, lo[1] - 0.002, lo[2] - 0.002);
        gl.uniform3f(Some(&self.u_section.1), hi[0] + 0.002, hi[1] + 0.002, hi[2] + 0.002);
        gl.uniform1f(Some(&self.u_section.2), self.scene.lo[2] - 0.01);
        let b = if holo { [0.012, 0.035, 0.075] } else { self.background };
        gl.clear_color(b[0], b[1], b[2], 1.0);
        gl.clear(GL::COLOR_BUFFER_BIT | GL::DEPTH_BUFFER_BIT);
        gl.enable(GL::DEPTH_TEST);
        gl.depth_func(GL::LEQUAL);
        gl.enable(GL::BLEND);
        // the picture itself stays opaque: with a plain blend, ghosts also made the canvas
        // see-through and the white page behind it shone through them
        gl.blend_func_separate(GL::SRC_ALPHA, GL::ONE_MINUS_SRC_ALPHA, GL::ONE, GL::ONE_MINUS_SRC_ALPHA);
        gl.uniform_matrix4fv_with_f32_array(Some(&self.u_mvp), false, &self.cam.view_proj(self.aspect()).0);
        // without perspective nothing is nearer than the rest: the camera's distance counts
        gl.uniform1f(Some(&self.u_far), if self.cam.ortho { self.cam.dist } else { 0.0 });
        if holo {
            self.draw_holo(w as f32, h as f32, ratio as f32);
            self.place_cube();
            self.place_label();
            self.place_measure();
            return;
        }
        let (tris, ghost_tri, lines, ghost_line) = self.counts;

        // 1. solid faces, pushed back a little so the joint lines show on top
        gl.depth_mask(true);
        gl.uniform1f(Some(&self.u_lit), 1.0);
        gl.enable(GL::POLYGON_OFFSET_FILL);
        gl.polygon_offset(1.0, 1.0);
        gl.bind_vertex_array(Some(&self.tri_vao));
        gl.draw_arrays(GL::TRIANGLES, 0, ghost_tri);
        gl.disable(GL::POLYGON_OFFSET_FILL);
        // 2. the grid and the joints between panels
        gl.uniform1f(Some(&self.u_lit), 0.0);
        gl.bind_vertex_array(Some(&self.line_vao));
        gl.draw_arrays(GL::LINES, 0, ghost_line);
        // 3. ghosts: see-through, and they don't hide what is behind them
        gl.depth_mask(false);
        gl.draw_arrays(GL::LINES, ghost_line, lines - ghost_line);
        gl.uniform1f(Some(&self.u_lit), 1.0);
        gl.bind_vertex_array(Some(&self.tri_vao));
        gl.draw_arrays(GL::TRIANGLES, ghost_tri, tris - ghost_tri);
        gl.depth_mask(true);
        gl.bind_vertex_array(None);

        self.place_cube();
        self.place_label();
        self.place_measure();
    }

    /// Milestone 19: the hologram. What is done stands as solid blocks, what is on its way
    /// as tinted glass, what is still to come as a faint outline. Edges are painted over
    /// what is behind them and only their glow adds light: edges that all added up burnt
    /// out to white wherever a model has many small parts.
    fn draw_holo(&self, w: f32, h: f32, ratio: f32) {
        let (gl, u) = (&self.gl, &self.holo);
        let (tris, ghost_tri, lines, ghost_line) = self.counts;
        let (lo, hi) = (self.scene.lo[2], self.scene.hi[2]);
        let tall = (hi - lo).max(1.0);
        let t = now();
        gl.uniform1f(Some(&u.time), if u.still { 1.0e6 } else { t });
        let f = self.cam.forward();
        gl.uniform3f(Some(&u.eye), f[0], f[1], f[2]);
        // the first two seconds it builds up from the ground; then a line of light passes now and then
        let up = ((t - u.since) / 1.8).clamp(0.0, 1.0);
        let top = if u.still || up >= 1.0 { 1.0e6 } else { lo - 0.1 + (tall + 1.0) * up * up * (3.0 - 2.0 * up) };
        let scan = if u.still { -1.0e6 } else { lo + tall * (((t - u.since - 1.8).max(0.0) / 5.0).fract() * 1.8 - 0.4) };
        gl.uniform4f(Some(&u.scan), scan, top, tall * 0.03, 0.0);
        let gain = |g: f32| gl.uniform1f(Some(&u.gain), g);

        let (blocks, from, to) = u.blocks;
        let light = |on: bool| gl.blend_func_separate(GL::SRC_ALPHA, if on { GL::ONE } else { GL::ONE_MINUS_SRC_ALPHA }, GL::ZERO, GL::ONE);
        gl.uniform1f(Some(&u.px), self.cam.px_per_m(h / ratio));
        let fade = |from: f32, to: f32, least: f32| gl.uniform3f(Some(&u.fade), from, to, least);
        // only the depth of some faces, so of these only the front ones are painted after it;
        // pushed back a little, so their edges show on top
        let depth_first = |first: i32, n: i32| {
            gl.uniform1f(Some(&self.u_lit), 1.0);
            gl.bind_vertex_array(Some(&self.tri_vao));
            gl.enable(GL::POLYGON_OFFSET_FILL);
            gl.polygon_offset(1.0, 1.0);
            gl.color_mask(false, false, false, false);
            gl.depth_mask(true);
            gl.draw_arrays(GL::TRIANGLES, first, n);
            gl.color_mask(true, true, true, true);
            gl.depth_mask(false);
        };
        // edges with their glow: the same lines again a little beside themselves, ever
        // fainter (a very big model gets less of it, to stay quick)
        let rings: &[(f32, f32)] = if lines < 250_000 { &[(1.2, 0.10), (3.2, 0.045)] } else { &[(1.5, 0.10)] };
        let edges = |first: i32, n: i32, glow: f32, least: f32| {
            gl.uniform1f(Some(&self.u_lit), 0.0);
            gl.bind_vertex_array(Some(&self.line_vao));
            gain(1.0);
            fade(0.4, 3.0, least);
            gl.draw_arrays(GL::LINES, first, n);
            light(true);
            fade(1.2, 7.0, 0.0);
            for (r, g) in rings {
                gain(g * glow);
                for k in 0..8 {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4;
                    gl.uniform2f(Some(&u.off), a.cos() * r * ratio * 2.0 / w, a.sin() * r * ratio * 2.0 / h);
                    gl.draw_arrays(GL::LINES, first, n);
                }
            }
            gl.uniform2f(Some(&u.off), 0.0, 0.0);
            light(false);
            gain(1.0);
            fade(0.4, 3.0, least);
        };

        // 1. the solid blocks; they are bright enough with less glow
        light(false);
        depth_first(0, blocks);
        gl.draw_arrays(GL::TRIANGLES, 0, blocks);
        gl.disable(GL::POLYGON_OFFSET_FILL);
        edges(from, to - from, 0.35, 0.18);
        // 2. the grid
        gl.uniform1f(Some(&self.u_lit), 0.0);
        gl.draw_arrays(GL::LINES, 0, from);
        // 3. what is on its way: the blocks behind it shine through, but not each other
        depth_first(blocks, ghost_tri - blocks);
        gl.draw_arrays(GL::TRIANGLES, blocks, ghost_tri - blocks);
        gl.disable(GL::POLYGON_OFFSET_FILL);
        edges(to, ghost_line - to, 1.0, 0.35);
        // its edges show dimly through whatever is in front
        gl.depth_func(GL::GREATER);
        gain(0.10);
        gl.draw_arrays(GL::LINES, to, ghost_line - to);
        gl.depth_func(GL::LEQUAL);
        gain(1.0);
        // 4. what is still to come: an outline, all round, and then thin glass in front
        gl.draw_arrays(GL::LINES, ghost_line, lines - ghost_line);
        depth_first(ghost_tri, tris - ghost_tri);
        gl.draw_arrays(GL::TRIANGLES, ghost_tri, tris - ghost_tri);
        gl.disable(GL::POLYGON_OFFSET_FILL);
        gl.uniform2f(Some(&u.off), 0.0, 0.0);
        gl.depth_mask(true);
        gl.bind_vertex_array(None);
        gl.blend_func_separate(GL::SRC_ALPHA, GL::ONE_MINUS_SRC_ALPHA, GL::ONE, GL::ONE_MINUS_SRC_ALPHA);
    }

    /// Ask the browser for the next picture, while the hologram is on.
    fn keep_moving(&mut self) {
        if self.holo.running || self.holo.still || self.state.mode != Mode::Hologram {
            return;
        }
        let asked = TICK.with(|t| web_sys::window().map(|w| w.request_animation_frame(t.as_ref().unchecked_ref()).is_ok()));
        self.holo.running = asked == Some(true);
    }

    /// The ring and the counts over the hologram.
    fn show_hud(&self) {
        let Some(el) = self.el("v3hud") else { return };
        let on = self.state.mode == Mode::Hologram;
        if let Some(p) = el.parent_element() {
            let _ = p.class_list().toggle_with_force("holo", on);
        }
        if on {
            el.set_inner_html(&panels::hud(&self.scene, &self.state));
        }
    }

    fn place_cube(&self) {
        for f in &cube::FACES {
            let Ok(Some(el)) = self.doc.query_selector(&format!("#v3cube [data-cmd={}]", f.cmd)) else { continue };
            let Ok(el) = el.dyn_into::<HtmlElement>() else { continue };
            let (m, shown) = cube::face_transform(&self.cam, f, CUBE);
            let st = el.style();
            let _ = st.set_property("transform", &m);
            let _ = st.set_property("visibility", if shown { "visible" } else { "hidden" });
        }
    }

    /// The name of the current selection, pinned above it on screen.
    fn place_label(&self) {
        let Some(label) = self.el("v3label") else { return };
        let spot = self.state.current().filter(|&i| self.scene.visible(&self.state, i)).and_then(|i| {
            let (lo, hi) = bounds(&self.scene.els[i].boxes);
            let top = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, hi[2]];
            self.cam.view_proj(self.aspect()).project_front(top).map(|p| (i, p))
        });
        match spot {
            Some((i, (x, y))) if x.abs() <= 1.05 && y.abs() <= 1.05 => {
                let (w, h) = (self.canvas.client_width() as f32, self.canvas.client_height() as f32);
                let more = self.state.selected.len() - 1;
                let name = &self.scene.els[i].name;
                label.set_text_content(Some(&if more > 0 { format!("{name} +{more}") } else { name.clone() }));
                let st = label.style();
                let _ = st.set_property("left", &format!("{:.0}px", (x + 1.0) / 2.0 * w));
                let _ = st.set_property("top", &format!("{:.0}px", (1.0 - y) / 2.0 * h));
                let _ = st.set_property("display", "block");
            }
            _ => {
                let _ = label.style().set_property("display", "none");
            }
        }
    }

    /// Milestone 22: the measured lines, over the picture.
    fn place_measure(&self) {
        let Some(svg) = self.doc.get_element_by_id("v3meas") else { return };
        let (w, h) = (self.canvas.client_width() as f32, self.canvas.client_height() as f32);
        let vp = self.cam.view_proj(self.aspect());
        let html = measure::overlay(&self.measure, |p| vp.project_front(p).map(|(x, y)| ((x + 1.0) / 2.0 * w, (1.0 - y) / 2.0 * h)));
        if !html.is_empty() || svg.has_child_nodes() {
            svg.set_inner_html(&html);
        }
    }

    /// The measuring panel's numbers.
    fn show_measure(&self) {
        if let Some(p) = self.el("v3mout") {
            p.set_inner_html(&measure::readout(&self.measure));
        }
        self.place_measure();
    }

    /// The point the mouse catches while measuring.
    fn catch(&mut self, x: i32, y: i32) {
        let size = (self.canvas.client_width().max(1) as f32, self.canvas.client_height().max(1) as f32);
        self.measure.hover = measure::snap(&self.scene, &self.state, &self.cam, size, (x as f32, y as f32));
        self.show_measure();
    }

    /// The section's six sliders: two for each direction, in thousandths of the model.
    fn section_input(&self, k: usize, end: usize) -> Option<HtmlInputElement> {
        self.doc.query_selector(&format!("[data-cut=\"{k}-{end}\"]")).ok()??.dyn_into().ok()
    }

    /// Cut the model where the sliders stand, and write the metres beside them.
    fn read_section(&mut self) {
        let mut ends = [[0.0f32; 3], [1.0; 3]];
        for k in 0..3 {
            for (end, v) in ends.iter_mut().enumerate() {
                if let Some(i) = self.section_input(k, end) {
                    v[k] = i.value().parse::<f32>().unwrap_or(end as f32 * 1000.0) / 1000.0;
                }
            }
        }
        let sides: [V3; 2] = self.scene.section(ends[0], ends[1]);
        self.state.clip = Some(sides);
        for k in 0..3 {
            let (from, size) = (self.scene.lo[k], self.scene.hi[k] - self.scene.lo[k]);
            let at = [0, 1].map(|end| (sides[end][k] - from).clamp(0.0, size));
            if let Ok(Some(t)) = self.doc.query_selector(&format!("[data-cutv=\"{k}\"]")) {
                t.set_text_content(Some(&format!("{:.1} – {:.1} m", at[0], at[1])));
            }
            for end in 0..2 {
                let share = at[end] / size.max(1e-6);
                if let Some(i) = self.section_input(k, end) {
                    i.set_value(&format!("{:.0}", share * 1000.0)); // a slider can't pass the other one
                    if let Some(p) = i.parent_element().and_then(|p| p.dyn_into::<HtmlElement>().ok()) {
                        let _ = p.style().set_property(["--a", "--b"][end], &format!("{:.1}%", share * 100.0));
                    }
                }
            }
        }
    }

    fn set_section(&mut self, from: [f32; 3], to: [f32; 3]) {
        for k in 0..3 {
            for (end, v) in [from, to].iter().enumerate() {
                if let Some(i) = self.section_input(k, end) {
                    i.set_value(&format!("{:.0}", v[k] * 1000.0));
                }
            }
        }
        self.read_section();
    }

    /// The wheel: towards (or away from) what is under the mouse.
    fn zoom(&mut self, x: i32, y: i32, k: f32) {
        let (w, h) = (self.canvas.client_width().max(1) as f32, self.canvas.client_height().max(1) as f32);
        let ray = self.cam.ray(2.0 * x as f32 / w - 1.0, 1.0 - 2.0 * y as f32 / h, self.aspect());
        let to = self.scene.zoom_point(&self.state, &self.cam, ray);
        let size = math::length(math::sub(self.scene.hi, self.scene.lo));
        self.cam.zoom_at(to, k, (size * 10.0).max(2000.0));
        if self.drag.is_none() {
            // the mouse stands still but the picture moved under it
            if self.measure.on {
                self.catch(x, y);
            } else {
                let hit = self.pick_at(x, y);
                self.hover(hit);
                self.show_tip(x, y);
            }
        }
        self.draw();
    }

    /// The element under the mouse (offset in CSS pixels from the canvas corner).
    fn pick_at(&self, x: i32, y: i32) -> Option<usize> {
        self.pick_near(x, y, &[3.0, 6.0])
    }

    /// The same, looking as many pixels around it as `reach` says (a finger is less exact).
    fn pick_near(&self, x: i32, y: i32, reach: &[f32]) -> Option<usize> {
        let (w, h) = (self.canvas.client_width().max(1) as f32, self.canvas.client_height().max(1) as f32);
        let at = |x: f32, y: f32| {
            let (o, d) = self.cam.ray(2.0 * x / w - 1.0, 1.0 - 2.0 * y / h, self.aspect());
            self.scene.pick(&self.state, o, d)
        };
        let (x, y) = (x as f32, y as f32);
        // thin parts (a steel beam seen from afar) are a pixel or two wide: when nothing is
        // right under the mouse, look a few pixels around it (left out for very big models)
        at(x, y).or_else(|| {
            if self.scene.els.len() > 3000 {
                return None;
            }
            reach.iter().find_map(|r| {
                [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (0.7, 0.7), (-0.7, 0.7), (0.7, -0.7), (-0.7, -0.7)]
                    .iter()
                    .find_map(|(dx, dy)| at(x + dx * r, y + dy * r))
            })
        })
    }

    fn el(&self, id: &str) -> Option<HtmlElement> {
        self.doc.get_element_by_id(id).and_then(|e| e.dyn_into().ok())
    }

    fn show_properties(&self) {
        if let Some(panel) = self.el("v3props") {
            panel.set_inner_html(&panels::properties(&self.scene, &self.state, &self.columns));
        }
    }

    /// The legend, the menu and the stage key follow the "colour by" choice.
    fn show_colouring(&self) {
        let on = self.state.colouring.as_ref();
        if let Some(l) = self.el("v3legend") {
            match on {
                Some(c) => {
                    l.set_inner_html(&panels::legend(c, self.palette.ink));
                    let _ = l.style().set_property("display", "block");
                }
                None => {
                    l.set_inner_html("");
                    let _ = l.style().set_property("display", "none");
                }
            }
        }
        if let Some(k) = self.el("v3key") {
            let _ = k.style().set_property("display", if on.is_some() { "none" } else { "flex" });
        }
        if let Some(m) = self.doc.get_element_by_id("v3colour").and_then(|e| e.dyn_into::<HtmlSelectElement>().ok()) {
            m.set_inner_html(&panels::colour_menu(&self.columns, on.map(|c| c.column.as_str())));
        }
    }

    fn colour_by(&mut self, column: &str) {
        self.state.legend_hover = None;
        self.state.colouring = if column.is_empty() { None } else { self.scene.colouring(column, &self.palette) };
        self.show_colouring();
        self.rebuild();
        self.draw();
    }

    fn show_tip(&self, x: i32, y: i32) {
        let Some(tip) = self.el("v3tip") else { return };
        match self.state.hover {
            Some(i) => {
                let e = &self.scene.els[i];
                let mut text = if e.stage.is_empty() { e.name.clone() } else { format!("{} · {}", e.name, e.stage) };
                if let Some(c) = &self.state.colouring {
                    if let Some(k) = c.of[i] {
                        text += &format!(" · {}: {}", c.column, c.values[k].0);
                    }
                }
                tip.set_text_content(Some(&text));
                let st = tip.style();
                let _ = st.set_property("left", &format!("{}px", x + 14));
                let _ = st.set_property("top", &format!("{}px", y + 12));
                let _ = st.set_property("display", "block");
            }
            None => {
                let _ = tip.style().set_property("display", "none");
            }
        }
    }

    fn fit(&mut self) {
        if let Some((lo, hi)) = self.scene.visible_bounds(&self.state) {
            let aspect = self.aspect();
            self.cam.fit(lo, hi, aspect);
        }
    }

    /// Fly to the selection: one panel close up with its neighbours in view, several fitted.
    fn focus(&mut self) {
        let Some((lo, hi)) = self.scene.selection_bounds(&self.state) else { return };
        if self.state.selected.len() == 1 {
            self.cam.target = math::scale(math::add(lo, hi), 0.5);
            self.cam.dist = {
                let size = math::length(math::sub(hi, lo));
                // a small part from closer by than a panel, but still with its neighbours
                (size * 8.0).max(if size < 1.5 { 11.0 } else { 30.0 })
            };
            let i = self.state.selected[0];
            self.scene.turn_to_see(&self.state, &mut self.cam, i);
        } else {
            let aspect = self.aspect();
            self.cam.fit(lo, hi, aspect);
        }
    }

    /// Make the level slider, block ticks and button states match the state.
    fn sync_controls(&self) {
        if let Some(r) = self.doc.get_element_by_id("v3cut").and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
            r.set_value(&self.state.cut.to_string());
        }
        self.cut_label();
        if let Ok(list) = self.doc.query_selector_all("[data-block]") {
            for k in 0..list.length() {
                if let Some(b) = list.item(k).and_then(|n| n.dyn_into::<HtmlInputElement>().ok()) {
                    let name = b.get_attribute("data-block").unwrap_or_default();
                    b.set_checked(!self.state.hidden_buildings.contains(&name));
                }
            }
        }
        if let Ok(Some(b)) = self.doc.query_selector("[data-cmd=persp]") {
            b.set_text_content(Some(if self.cam.ortho { "Orthographic" } else { "Perspective" }));
        }
        let on = [
            ("shaded", self.state.mode == Mode::Shaded),
            ("wire", self.state.mode == Mode::Wireframe),
            ("xray", self.state.mode == Mode::XRay),
            ("holo", self.state.mode == Mode::Hologram),
            ("grid", self.state.grid),
            ("section", self.state.clip.is_some()),
            ("measure", self.measure.on),
        ];
        for (id, open) in [("v3sec", self.state.clip.is_some()), ("v3mea", self.measure.on)] {
            if let Some(p) = self.el(id) {
                let _ = if open { p.remove_attribute("hidden") } else { p.set_attribute("hidden", "") };
            }
        }
        for (cmd, active) in on {
            if let Ok(Some(b)) = self.doc.query_selector(&format!(".v3bar [data-cmd={cmd}]")) {
                let _ = b.class_list().toggle_with_force("on", active);
                let _ = b.set_attribute("aria-pressed", if active { "true" } else { "false" });
            }
        }
    }

    fn cut_label(&self) {
        if let Some(l) = self.el("v3cutv") {
            let n = self.scene.levels.len();
            let text = if self.state.cut >= n {
                "all levels".to_string()
            } else if self.state.cut == 0 {
                "none".to_string()
            } else {
                let i = self.state.cut - 1;
                let name = (0..self.scene.els.len()).find(|&e| self.scene.level_of[e] == i).map(|e| self.scene.els[e].storey.clone()).unwrap_or_default();
                format!("up to {name}")
            };
            l.set_text_content(Some(&text));
        }
    }

    /// After the selection changed: properties, colours, picture.
    fn selection_changed(&mut self) {
        self.show_properties();
        self.rebuild();
        self.draw();
    }

    fn command(&mut self, cmd: &str) {
        let deg = |d: f32| d.to_radians();
        self.measure.hover = None; // the view may move away from under the mouse
        match cmd {
            "fit" => self.fit(),
            "home" => {
                self.cam.yaw = deg(35.0);
                self.cam.pitch = deg(28.0);
                self.fit();
            }
            "top" => {
                self.cam.yaw = 0.0;
                self.cam.pitch = math::MAX_PITCH;
                self.fit();
            }
            // looking from the south means looking north (yaw 0), and so on round the compass
            "south" | "east" | "north" | "west" => {
                self.cam.yaw = deg(match cmd {
                    "south" => 0.0,
                    "east" => -90.0,
                    "north" => 180.0,
                    _ => 90.0,
                });
                self.cam.pitch = deg(4.0);
                self.fit();
            }
            "persp" => self.cam.ortho = !self.cam.ortho,
            "shaded" => self.state.mode = Mode::Shaded,
            "wire" => self.state.mode = Mode::Wireframe,
            "xray" => self.state.mode = Mode::XRay,
            "holo" => {
                self.state.mode = Mode::Hologram;
                self.holo.since = now();
            }
            "grid" => self.state.grid = !self.state.grid,
            // the section opens with the front cut away, so there is something to see at once
            "section" if self.state.clip.is_none() => self.set_section([0.0, 0.4, 0.0], [1.0; 3]),
            "section" => self.state.clip = None,
            "section-reset" => self.set_section([0.0; 3], [1.0; 3]),
            "measure" => {
                self.measure = Measure { on: !self.measure.on, ..Measure::default() };
                self.state.hover = None;
                self.show_tip(0, 0);
                self.show_measure();
                let _ = self.canvas.style().set_property("cursor", if self.measure.on { "crosshair" } else { "grab" });
            }
            "measure-clear" => {
                self.measure = Measure { on: self.measure.on, ..Measure::default() };
                self.show_measure();
            }
            "isolate" => {
                if !self.state.selected.is_empty() {
                    let keep = self.state.selected.clone();
                    for (i, h) in self.state.hidden.iter_mut().enumerate() {
                        *h = !keep.contains(&i);
                    }
                    self.fit();
                }
            }
            "hide" => {
                for i in std::mem::take(&mut self.state.selected) {
                    self.state.hidden[i] = true;
                }
                self.show_properties();
            }
            "show" => {
                let keep = std::mem::take(&mut self.state.selected);
                let (colouring, mode, grid) = (self.state.colouring.take(), self.state.mode, self.state.grid);
                self.state = State { selected: keep, colouring, mode, grid, ..self.scene.initial_state() };
                self.fit();
            }
            "focus" => self.focus(),
            "uncolour" => return self.colour_by(""),
            _ => return,
        }
        self.sync_controls();
        self.rebuild();
        self.draw();
        self.show_hud();
        self.keep_moving();
    }
}

fn listen<E: wasm_bindgen::convert::FromWasmAbi + 'static>(
    target: &web_sys::EventTarget,
    name: &str,
    f: impl FnMut(E) + 'static,
) -> Result<(), JsValue> {
    let c = Closure::<dyn FnMut(E)>::new(f);
    target.add_event_listener_with_callback(name, c.as_ref().unchecked_ref())?;
    c.forget(); // the listener lives as long as the page
    Ok(())
}

type Shared = Rc<RefCell<App>>;

fn by_finger(e: &PointerEvent) -> bool {
    e.pointer_type() == "touch"
}

thread_local! {
    /// The viewer on this page, so `load_meshes` can reach it after the start.
    static APP: RefCell<Option<Shared>> = const { RefCell::new(None) };
    /// Called by the browser for every picture while the hologram is on.
    static TICK: Closure<dyn FnMut(f64)> = Closure::new(|_| tick());
}

/// One picture of the moving hologram, at most 30 a second. The browser stops asking by
/// itself while the page is not in front.
fn tick() {
    let Some(app) = APP.with(|a| a.borrow().clone()) else { return };
    let mut a = app.borrow_mut();
    a.holo.running = false;
    let (t, last) = (now(), a.holo.last);
    if a.state.mode == Mode::Hologram && t - last > 0.030 {
        if a.holo.playing && a.drag.is_none() {
            a.cam.yaw += 0.10 * (t - last).min(0.1);
        }
        a.holo.last = t;
        a.draw();
    }
    a.keep_moving();
}

/// Milestone 19: the timeline starts or stops playing.
#[wasm_bindgen]
pub fn set_playing(on: bool) {
    if let Some(app) = APP.with(|a| a.borrow().clone()) {
        app.borrow_mut().holo.playing = on;
    }
}

/// Press one of the toolbar's buttons from the page ("holo", "shaded", ...). False: the
/// viewer has not started yet.
#[wasm_bindgen]
pub fn press(cmd: &str) -> bool {
    let Some(app) = APP.with(|a| a.borrow().clone()) else { return false };
    app.borrow_mut().command(cmd);
    true
}

/// A glTF model's triangles, fetched by the page after the start: swap them in
/// for the bounding boxes and draw again.
#[wasm_bindgen]
pub fn load_meshes(bytes: &[u8]) -> Result<(), JsValue> {
    let app = APP.with(|a| a.borrow().clone()).ok_or("the viewer has not started")?;
    let mut a = app.borrow_mut();
    a.scene.set_meshes(bytes).map_err(|e| JsValue::from_str(&e))?;
    a.rebuild();
    a.draw();
    Ok(())
}

/// Milestone 12: the studio's timeline. Every element's group (0 not started,
/// 1 in progress, 2 done, 3 ghost, 4 no item) and stage as of one day, in the
/// page's element order, as JSON (`pack::Frame`).
/// Only the colours change; the camera, selection and hidden parts stay.
#[wasm_bindgen]
pub fn set_frame(json: &str) -> Result<(), JsValue> {
    let app = APP.with(|a| a.borrow().clone()).ok_or("the viewer has not started")?;
    let day: crate::pack::Frame = serde_json::from_str(json).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let states = day.unpack().map_err(|e| JsValue::from_str(&e))?;
    let mut a = app.borrow_mut();
    let moving = a.state.mode == Mode::Hologram && !a.holo.still;
    let done = if moving { a.scene.set_states_at(states, now()) } else { a.scene.set_states(states) };
    done.map_err(|e| JsValue::from_str(&e))?;
    a.rebuild();
    a.draw();
    a.show_hud();
    a.show_properties();
    Ok(())
}

/// Milestone 17: select the element of an item (a row clicked in a table), moving
/// the camera only when it is out of the picture. False: the item has no element.
#[wasm_bindgen]
pub fn select_item(id: &str) -> Result<bool, JsValue> {
    let app = APP.with(|a| a.borrow().clone()).ok_or("the viewer has not started")?;
    let mut a = app.borrow_mut();
    let Some(i) = a.scene.els.iter().position(|e| e.id == id) else { return Ok(false) };
    a.state.selected = vec![i];
    let (lo, hi) = bounds(&a.scene.els[i].boxes);
    let mid = math::scale(math::add(lo, hi), 0.5);
    let aspect = a.aspect();
    if a.cam.view_proj(aspect).project_front(mid).is_none_or(|(x, y)| x.abs() > 0.95 || y.abs() > 0.95) {
        a.cam.target = mid;
    }
    a.selection_changed();
    Ok(true)
}

/// Milestone 16, 18: keep only the elements at some stages solid, as JSON:
/// {"stages": ["On site", "Fitted"], "paint": "#d9a900"}; "" shows all again.
#[wasm_bindgen]
pub fn show_stages(json: &str) -> Result<(), JsValue> {
    let app = APP.with(|a| a.borrow().clone()).ok_or("the viewer has not started")?;
    let only = if json.is_empty() { None } else { Some(serde_json::from_str(json).map_err(|e| JsValue::from_str(&e.to_string()))?) };
    let mut a = app.borrow_mut();
    a.state.only = only;
    a.state.hover = None;
    a.rebuild();
    a.draw();
    a.show_hud();
    Ok(())
}

/// Runs when the page loads the .wasm file.
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let doc = window.document().ok_or("no document")?;
    let Some(data_el) = doc.get_element_by_id("v3data") else { return Ok(()) };
    let root = doc.get_element_by_id("v3").ok_or("no #v3")?;
    let data: Data = serde_json::from_str(&data_el.text_content().unwrap_or_default()).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let colour = data.colour_by.clone();
    let app: Shared = Rc::new(RefCell::new(App::new(doc.clone(), &root, data)?));
    if let Some(r) = doc.get_element_by_id("v3cut").and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
        r.set_max(&app.borrow().scene.levels.len().to_string()); // before the value is set, or it would be clipped
    }
    {
        let mut a = app.borrow_mut();
        if !a.state.selected.is_empty() {
            a.focus();
        }
        a.sync_controls();
        if let Some(c) = colour {
            a.state.colouring = a.scene.colouring(&c, &a.palette);
        }
        a.show_properties();
        a.show_colouring();
        a.rebuild();
        a.draw();
    }
    mouse(&app, &window)?;
    controls(&app, &doc, &window)?;
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));
    if let Some(note) = app.borrow().el("v3fallback") {
        let _ = note.style().set_property("display", "none");
    }
    Ok(())
}

/// Turning, panning, zooming, hovering and clicking on the picture, with a mouse, a pen or
/// fingers: the browser reports all of them as "pointer" events.
fn mouse(app: &Shared, window: &web_sys::Window) -> Result<(), JsValue> {
    let canvas: web_sys::EventTarget = app.borrow().canvas.clone().into();

    let a = app.clone();
    listen(&canvas, "pointerdown", move |e: PointerEvent| {
        let mut guard = a.borrow_mut();
        let app = &mut *guard;
        // the picture keeps getting the moves when they leave it
        let _ = app.canvas.set_pointer_capture(e.pointer_id());
        let (x, y) = (e.offset_x(), e.offset_y());
        if by_finger(&e) {
            app.fingers.down(e.pointer_id(), x as f32, y as f32);
            if app.fingers.count() > 1 {
                if let Some(d) = &mut app.drag {
                    d.moved = true; // two fingers are never a tap
                }
                return;
            }
        }
        let pan = e.button() == 2 || e.button() == 1 || e.shift_key();
        let add = e.ctrl_key() || e.meta_key();
        app.drag = Some(Drag { x, y, pan, add, moved: false, since: e.time_stamp() });
    })?;

    let a = app.clone();
    listen(&canvas, "pointermove", move |e: PointerEvent| {
        let mut guard = a.borrow_mut();
        let app = &mut *guard; // a plain &mut, so the camera and the drag can be changed side by side
        let (x, y) = (e.offset_x(), e.offset_y());
        let height = app.canvas.client_height() as f32;
        if by_finger(&e) {
            let Some(g) = app.fingers.moved(e.pointer_id(), x as f32, y as f32) else { return };
            let Some(d) = &mut app.drag else { return };
            d.moved |= (x - d.x).abs().max((y - d.y).abs()) > TAP_PX;
            match g {
                Gesture::Turn(..) if !d.moved => {} // a finger never stands quite still
                Gesture::Turn(dx, dy) => {
                    app.cam.orbit(-dx * 0.006, dy * 0.006);
                    app.draw();
                }
                Gesture::Two { at, slide, k } => {
                    app.cam.pan(slide.0, slide.1, height);
                    app.zoom(at.0 as i32, at.1 as i32, k);
                }
            }
        } else if let Some(d) = &mut app.drag {
            let (dx, dy) = ((x - d.x) as f32, (y - d.y) as f32);
            if dx.abs() + dy.abs() > 2.0 {
                d.moved = true;
            }
            let pan = d.pan;
            d.x = x;
            d.y = y;
            if pan {
                app.cam.pan(dx, dy, height);
            } else {
                app.cam.orbit(-dx * 0.006, dy * 0.006);
            }
            app.draw();
        } else if app.measure.on {
            app.catch(x, y);
        } else {
            let hit = app.pick_at(x, y);
            if hit != app.state.hover {
                app.hover(hit);
                app.draw();
                let _ = app.canvas.style().set_property("cursor", if hit.is_some() { "pointer" } else { "grab" });
            }
            app.show_tip(x, y);
        }
    })?;

    let a = app.clone();
    listen(window, "pointerup", move |e: PointerEvent| {
        let mut app = a.borrow_mut();
        let finger = by_finger(&e);
        if finger && (!app.fingers.up(e.pointer_id()) || app.fingers.count() > 0) {
            return; // not on the picture, or another finger is still down
        }
        let Some(d) = app.drag.take() else { return };
        if d.moved || d.pan || e.button() != 0 {
            return;
        }
        if app.measure.on {
            app.catch(d.x, d.y);
            if let Some((p, _)) = app.measure.hover {
                app.measure.click(p);
                app.show_measure();
            }
            return;
        }
        // a click or a tap, not a drag: select what is there (Ctrl or holding adds), or clear
        let hit = if finger { app.pick_near(d.x, d.y, &[3.0, 6.0, 12.0]) } else { app.pick_at(d.x, d.y) };
        let held = finger && e.time_stamp() - d.since > HOLD_MS;
        app.state.click(hit, d.add || held);
        app.selection_changed();
        if finger && !held {
            let last = app.tap.replace((e.time_stamp(), d.x, d.y));
            if last.is_some_and(|(t, x, y)| e.time_stamp() - t < 350.0 && (x - d.x).abs().max((y - d.y).abs()) < 30) {
                app.tap = None;
                app.command("focus");
            }
        }
    })?;

    // the browser took the finger for something of its own: no tap, and nothing left half done
    let a = app.clone();
    listen(window, "pointercancel", move |e: PointerEvent| {
        let mut app = a.borrow_mut();
        app.fingers.up(e.pointer_id());
        if app.fingers.count() == 0 {
            app.drag = None;
        }
    })?;

    let a = app.clone();
    listen(&canvas, "dblclick", move |_e: MouseEvent| {
        let mut app = a.borrow_mut();
        if !app.measure.on {
            app.command("focus"); // while measuring, two quick clicks are two points
        }
    })?;

    let a = app.clone();
    listen(&canvas, "pointerleave", move |_e: PointerEvent| {
        let mut app = a.borrow_mut();
        if app.state.hover.is_some() {
            app.hover(None);
            app.draw();
        }
        app.show_tip(0, 0);
        if app.measure.hover.take().is_some() {
            app.show_measure();
        }
    })?;

    listen(&canvas, "contextmenu", |e: MouseEvent| e.prevent_default())?;

    // the wheel zooms; "passive: false" lets us stop the page from scrolling at the same time
    let a = app.clone();
    let wheel = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
        e.prevent_default();
        let mut app = a.borrow_mut();
        let k = (e.delta_y() as f32 * 0.0015).exp();
        app.zoom(e.offset_x(), e.offset_y(), k);
    });
    let opts = AddEventListenerOptions::new();
    opts.set_passive(false);
    canvas.add_event_listener_with_callback_and_add_event_listener_options("wheel", wheel.as_ref().unchecked_ref(), &opts)?;
    wheel.forget();

    let a = app.clone();
    listen(window, "resize", move |_e: Event| a.borrow().draw())?;

    // Esc drops the point just measured from, then ends measuring, then clears the selection
    let a = app.clone();
    listen(window, "keydown", move |e: KeyboardEvent| {
        if e.key() == "Escape" {
            let mut app = a.borrow_mut();
            if app.measure.first.take().is_some() {
                app.show_measure();
            } else if app.measure.on {
                app.command("measure");
            } else if !app.state.selected.is_empty() {
                app.state.selected.clear();
                app.selection_changed();
            }
        }
    })?;
    Ok(())
}

/// The toolbar, view cube, slider, block ticks, colour menu, legend and properties panel.
fn controls(app: &Shared, doc: &Document, _window: &web_sys::Window) -> Result<(), JsValue> {
    // buttons with data-cmd (toolbar and view cube) that are in the page from the start
    let buttons = doc.query_selector_all("#v3 .v3bar [data-cmd], #v3cube [data-cmd]")?;
    for k in 0..buttons.length() {
        let Some(b) = buttons.item(k).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        let cmd = b.get_attribute("data-cmd").unwrap_or_default();
        let a = app.clone();
        let t: web_sys::EventTarget = b.into();
        listen(&t, "click", move |_e: MouseEvent| a.borrow_mut().command(&cmd))?;
    }

    // the section's and the measuring panel's own buttons and sliders
    let tools = doc.query_selector_all(".v3tools [data-tool]")?;
    for k in 0..tools.length() {
        let Some(b) = tools.item(k).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        let cmd = b.get_attribute("data-tool").unwrap_or_default();
        let a = app.clone();
        listen(&b.into(), "click", move |_e: MouseEvent| a.borrow_mut().command(&cmd))?;
    }
    let sliders = doc.query_selector_all("[data-cut]")?;
    for k in 0..sliders.length() {
        let Some(r) = sliders.item(k).and_then(|n| n.dyn_into::<Element>().ok()) else { continue };
        let a = app.clone();
        listen(&r.into(), "input", move |_e: Event| {
            let mut app = a.borrow_mut();
            app.read_section();
            app.rebuild();
            app.draw();
        })?;
    }

    // the level slider: show only the lowest N levels (a section cut)
    if let Some(r) = doc.get_element_by_id("v3cut").and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
        let a = app.clone();
        let input = r.clone();
        let t: web_sys::EventTarget = r.into();
        listen(&t, "input", move |_e: Event| {
            let mut app = a.borrow_mut();
            app.state.cut = input.value().parse().unwrap_or(app.scene.levels.len());
            app.cut_label();
            app.rebuild();
            app.draw();
        })?;
    }

    // one tick box per building
    let boxes = doc.query_selector_all("[data-block]")?;
    for k in 0..boxes.length() {
        let Some(b) = boxes.item(k).and_then(|n| n.dyn_into::<HtmlInputElement>().ok()) else { continue };
        let name = b.get_attribute("data-block").unwrap_or_default();
        let a = app.clone();
        let tick = b.clone();
        let t: web_sys::EventTarget = b.into();
        listen(&t, "change", move |_e: Event| {
            let mut app = a.borrow_mut();
            if tick.checked() {
                app.state.hidden_buildings.remove(&name);
            } else {
                app.state.hidden_buildings.insert(name.clone());
            }
            app.rebuild();
            app.draw();
        })?;
    }

    // "Colour by" menu
    if let Some(m) = doc.get_element_by_id("v3colour").and_then(|e| e.dyn_into::<HtmlSelectElement>().ok()) {
        let a = app.clone();
        let menu = m.clone();
        let t: web_sys::EventTarget = m.into();
        listen(&t, "change", move |_e: Event| a.borrow_mut().colour_by(&menu.value()))?;
    }

    // the properties panel: a value selects its panels, the palette button colours by the column.
    // Its HTML is rewritten on every selection, so one listener on the panel handles all buttons.
    if let Some(p) = doc.get_element_by_id("v3props") {
        let a = app.clone();
        listen(&p.into(), "click", move |e: MouseEvent| {
            let add = e.ctrl_key() || e.meta_key();
            let ev: &Event = e.as_ref();
            if let Some(b) = closest(ev, "data-colour") {
                let column = b.get_attribute("data-colour").unwrap_or_default();
                a.borrow_mut().colour_by(&column);
            } else if let Some(b) = closest(ev, "data-value") {
                let (column, value) = (b.get_attribute("data-value").unwrap_or_default(), b.get_attribute("data-v").unwrap_or_default());
                let mut app = a.borrow_mut();
                let items = app.scene.with_value(&app.state, &column, &value);
                app.state.select_all(items, add);
                app.selection_changed();
            }
        })?;
    }

    // the legend: hover an entry to see only its panels, click to select them, Clear to stop
    if let Some(l) = doc.get_element_by_id("v3legend") {
        let target: web_sys::EventTarget = l.into();
        let a = app.clone();
        listen(&target, "mouseover", move |e: MouseEvent| {
            let entry = closest(e.as_ref(), "data-entry").and_then(|b| b.get_attribute("data-entry")).and_then(|k| k.parse().ok());
            let mut app = a.borrow_mut();
            if entry != app.state.legend_hover {
                app.state.legend_hover = entry;
                app.rebuild();
                app.draw();
            }
        })?;
        let a = app.clone();
        listen(&target, "mouseleave", move |_e: MouseEvent| {
            let mut app = a.borrow_mut();
            if app.state.legend_hover.take().is_some() {
                app.rebuild();
                app.draw();
            }
        })?;
        let a = app.clone();
        listen(&target, "click", move |e: MouseEvent| {
            let add = e.ctrl_key() || e.meta_key();
            let ev: &Event = e.as_ref();
            if let Some(b) = closest(ev, "data-cmd") {
                let cmd = b.get_attribute("data-cmd").unwrap_or_default();
                a.borrow_mut().command(&cmd);
            } else if let Some(k) = closest(ev, "data-entry").and_then(|b| b.get_attribute("data-entry")).and_then(|k| k.parse::<usize>().ok()) {
                let mut app = a.borrow_mut();
                let items = app.scene.in_legend_entry(&app.state, k);
                app.state.select_all(items, add);
                app.selection_changed();
            }
        })?;
    }

    // the view cube's face labels
    for f in &cube::FACES {
        if let Ok(Some(el)) = doc.query_selector(&format!("#v3cube [data-cmd={}]", f.cmd)) {
            el.set_text_content(Some(f.label));
            let _ = el.set_attribute("title", &format!("View from {}", esc(f.cmd)));
        }
    }
    Ok(())
}
