# Builds the 3D viewer (viewer/, Rust) for the browser and puts it in viewer/pkg,
# where `stageflow serve` finds it. Run once, and again after changing viewer/src.
#   1. cargo compiles the viewer crate to WebAssembly (viewer.wasm)
#   2. wasm-bindgen writes the small loader file the browser needs (viewer.js)
# Needs (once): rustup target add wasm32-unknown-unknown
#               cargo install wasm-bindgen-cli --version 0.2.130 --locked
$ErrorActionPreference = "Stop"
cargo build -p viewer --target wasm32-unknown-unknown --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
wasm-bindgen --target web --no-typescript --out-dir viewer/pkg target/wasm32-unknown-unknown/release/viewer.wasm
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Get-ChildItem viewer/pkg | Select-Object Name, Length
