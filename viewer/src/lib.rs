// stageflow's 3D model viewer, written in Rust and compiled to WebAssembly.
//
// The browser runs it inside the dashboard page. It reads the model data that
// stageflow put in the page, draws it with WebGL (the browser's 3D graphics) and
// answers the mouse: drag to turn, right-drag to pan, scroll to zoom, click to
// select; or fingers: one turns, two pan and zoom, a tap selects. The toolbar, view cube, legend and properties panel are ordinary HTML
// that this code finds by id and fills in.
//
//   math.rs    camera, matrices, mouse ray hits a box               (cargo test)
//   pack.rs    the model data as the page carries it            (cargo test)
//   scene.rs   shown/hidden/cut/selected, colour by, display modes  (cargo test)
//   cube.rs    the view cube's face positions                       (cargo test)
//   measure.rs measuring: catching corners and edges, the numbers  (cargo test)
//   touch.rs   what one or two fingers moving mean               (cargo test)
//   panels.rs  HTML of the properties panel, legend and menu        (cargo test)
//   web.rs     WebGL drawing and the browser events (only in the browser build)
//
// wasm-bindgen writes the small JavaScript file the browser needs to load the
// .wasm file; everything the viewer does is in this Rust code.

pub mod cube;
pub mod math;
pub mod measure;
pub mod pack;
pub mod panels;
pub mod scene;
pub mod touch;

#[cfg(target_arch = "wasm32")]
mod web;
