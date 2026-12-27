// Milestone 5: the web dashboard (the report page).
//
//   cargo run -- serve --config configs/facade.toml      then open http://127.0.0.1:3000
//
// How it works:
//   - The slicers are dropdowns in an HTML form. Pressing Apply reloads the page
//     with the choices in the address, e.g. /?block=A&level=3
//   - Each request reads the CSV files again and runs the same analysis as `build`
//     (like DirectQuery: always the current files; fine for thousands of rows).
//   - `render_page` builds the whole page as text: KPI cards, SVG charts, tables.
//     No JavaScript; the hover tooltips are SVG <title> elements.
//   - The server listens on 127.0.0.1 only, so only this computer can open it.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::response::Html;
use axum::routing::get;
use axum::Router;

use crate::analysis::{self, Analysis};
use crate::chart::{self, esc, Row, Seg};
use crate::config::Config;
use crate::filter::{self, Filter};
use crate::ifc;
use crate::table::Table;
use crate::view3d::{self, Look};
use viewer::pack::{Packer, Page, Part};

/// The project the dashboard shows. Milestone 11: it can be switched on the
/// projects page (like opening another file in a desktop app), so it is kept
/// behind a lock; with no --config the server starts on the projects page.
pub struct AppState {
    current: std::sync::RwLock<Option<PathBuf>>,
    /// Milestone 26: the model opened with "View a model", kept in memory only.
    viewed: std::sync::RwLock<Option<Arc<crate::view_web::Viewed>>>,
}

impl AppState {
    /// A state that shows this one project (the showcase has one for each).
    pub fn of(config: PathBuf) -> Self {
        AppState { current: std::sync::RwLock::new(Some(config)), viewed: Default::default() }
    }
    pub fn current(&self) -> Option<PathBuf> {
        self.current.read().unwrap().clone()
    }
    pub fn set_current(&self, p: PathBuf) {
        *self.current.write().unwrap() = Some(p);
    }
    pub fn viewed(&self) -> Option<Arc<crate::view_web::Viewed>> {
        self.viewed.read().unwrap().clone()
    }
    pub fn set_viewed(&self, v: crate::view_web::Viewed) {
        *self.viewed.write().unwrap() = Some(Arc::new(v));
    }
}

/// Start the server and keep it running until Ctrl+C.
pub fn serve(config_path: Option<PathBuf>, port: u16, open: bool) -> Result<(), Box<dyn Error>> {
    let page_url = format!("http://127.0.0.1:{port}/{}", if config_path.is_some() { "studio" } else { "projects" });
    // milestone 25: started a second time (a double-click too many), show the page that is already there
    if open && already_running(port) {
        println!("stageflow is already running: opening {page_url}");
        open_browser(&page_url);
        return Ok(());
    }
    // Load once now, so a broken config fails here and not in the browser.
    let name = match &config_path {
        Some(p) => Some(Config::load(p)?.name),
        None => None,
    };
    let state = Arc::new(AppState { current: std::sync::RwLock::new(config_path), viewed: Default::default() });
    use crate::setup_web as sw;
    use axum::routing::post;
    let app = Router::new()
        .route("/", get(page))
        .route("/item", get(item))
        .route("/viewer/{file}", get(viewer_file))
        .route("/model.bin", get(model_bin))
        .route("/studio", get(crate::studio::page))
        .route("/studio/frame", get(crate::studio::frame))
        .route("/studio/refresh", post(crate::studio::refresh))
        .route("/studio/version", get(crate::studio::version))
        .route("/view", get(crate::view_web::form).post(crate::view_web::open).layer(axum::extract::DefaultBodyLimit::max(2 << 30)))
        .route("/view/model", get(crate::view_web::page))
        .route("/view/model.bin", get(crate::view_web::bin))
        .route("/projects", get(sw::projects))
        .route("/open", get(sw::open))
        .route("/setup", get(sw::files_page).post(sw::files_post).layer(axum::extract::DefaultBodyLimit::max(2 << 30)))
        .route("/setup/columns", get(sw::columns_page).post(sw::columns_post))
        .route("/setup/stages", get(sw::stages_page).post(sw::stages_post))
        .route("/setup/model", get(sw::model_page))
        .route("/setup/finish", post(sw::finish))
        .route("/setup/sheet", post(sw::sheet_post))
        .route("/setup/connect", get(crate::setup_connect::page).post(crate::setup_connect::post))
        .route("/secret", post(crate::setup_connect::secret_post))
        .layer(axum::middleware::from_fn(local_only))
        .with_state(state.clone());

    crate::connect::SERVING.store(true, std::sync::atomic::Ordering::Relaxed);
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let addr = format!("127.0.0.1:{port}");
        let listener = tokio::net::TcpListener::bind(&addr).await.map_err(|e| format!("can't start on {addr}: {e}. Is stageflow already running? Stop it, or use --port"))?;
        // milestone 14: the scheduled refresh. Each minute, fetch again the
        // connection queries of the open project whose copies are older than
        // their refresh_minutes (a project with only files has none).
        let bg = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                if let Some(path) = bg.current() {
                    let _ = tokio::task::spawn_blocking(move || Config::load(&path).map(|c| c.refresh(false)).ok()).await;
                }
            }
        });
        // milestone 23: the watched folder and the project's own files, every two seconds
        // milestone 24: and a project just opened is read at once, so that by the time its
        // page is asked for the model is ready, or nearly
        let bg = state.clone();
        tokio::spawn(async move {
            let mut ready = None;
            loop {
                if let Some(path) = bg.current() {
                    if ready.as_ref() != Some(&path) {
                        ready = Some(path.clone());
                        std::thread::spawn({
                            let path = path.clone();
                            move || Config::load(&path).ok()?.model?.shared().ok().map(drop)
                        });
                    }
                    let _ = tokio::task::spawn_blocking(move || crate::watch::check(&path)).await;
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        });
        match name {
            Some(n) => println!("{n} dashboard: http://{addr}   (Ctrl+C to stop)"),
            None => println!("stageflow: http://{addr}/projects   (Ctrl+C to stop)"),
        }
        if open {
            open_browser(&page_url);
        }
        axum::serve(listener, app).await?;
        Ok(())
    })
}

/// Whether a stageflow answers on this port already (its projects page names it).
fn already_running(port: u16) -> bool {
    use std::io::{Read, Write};
    let wait = std::time::Duration::from_secs(2);
    let ask = || -> std::io::Result<String> {
        let mut s = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), wait)?;
        s.set_read_timeout(Some(wait))?;
        s.write_all(format!("GET /projects HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes())?;
        let mut text = Vec::new();
        s.take(1 << 20).read_to_end(&mut text)?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    };
    ask().is_ok_and(|t| t.contains("<title>stageflow projects"))
}

/// The first port from `from` on where stageflow runs already or that nothing uses: on
/// somebody else's computer another program may well sit on 3000. After ten, `from` itself,
/// so that starting there says what is wrong.
pub fn usable_port(from: u16) -> u16 {
    let free = |p: u16| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok();
    (from..from.saturating_add(10)).find(|&p| free(p) || already_running(p)).unwrap_or(from)
}

/// Open an address in the usual browser. If that fails, the address is on screen.
fn open_browser(url: &str) {
    let mut c = if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    if c.arg(url).spawn().is_err() {
        println!("Open {url} in your browser.");
    }
}

/// Milestone 11: the setup pages read files on this computer, so the server
/// answers only pages opened as 127.0.0.1 or localhost, and form posts only from
/// its own pages. A web page elsewhere can't use it, even by pointing its own
/// name at 127.0.0.1 ("DNS rebinding"): the browser then sends that name as Host.
async fn local_only(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let local = |v: &str, prefix: &str| {
        let v = v.strip_prefix(prefix).unwrap_or("x");
        let host = v.split(':').next().unwrap_or("");
        host == "127.0.0.1" || host == "localhost"
    };
    let ok = {
        let h = |name| req.headers().get(name).and_then(|v: &axum::http::HeaderValue| v.to_str().ok());
        h(header::HOST).is_some_and(|v| local(v, "")) && h(header::ORIGIN).is_none_or(|v| local(v, "http://"))
    };
    if ok {
        next.run(req).await
    } else {
        (axum::http::StatusCode::FORBIDDEN, "stageflow answers only pages opened on this computer (127.0.0.1)").into_response()
    }
}

/// Milestone 10: `stageflow view <file>`. The model is read once; the page and
/// its triangles are made once and kept, so a big model opens quickly after.
struct ModelState {
    page: String,
    bin: Option<Vec<u8>>,
}

pub fn serve_model(name: &str, model: ifc::Model, port: u16) -> Result<(), Box<dyn Error>> {
    let bin = model.elements.iter().any(|e| e.mesh.is_some()).then(|| crate::gltf::mesh_bin(&model, &model.meshes));
    let page = model_page(name, &model, "")?;
    let state = Arc::new(ModelState { page, bin });
    let app = Router::new()
        .route("/", get(|State(st): State<Arc<ModelState>>| async move { Html(st.page.clone()) }))
        .route("/viewer/{file}", get(viewer_file))
        .route(
            "/model.bin",
            get(|State(st): State<Arc<ModelState>>| async move {
                match &st.bin {
                    Some(b) => ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CACHE_CONTROL, "no-cache")], b.clone()).into_response(),
                    None => (axum::http::StatusCode::NOT_FOUND, "the model has only boxes").into_response(),
                }
            }),
        )
        .with_state(state);
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let addr = format!("127.0.0.1:{port}");
        let listener = tokio::net::TcpListener::bind(&addr).await?;
        println!("3D viewer: http://{addr}   (Ctrl+C to stop; only this computer can open it)");
        axum::serve(listener, app).await?;
        Ok(())
    })
}

/// The page of a model on its own: the viewer fills the window; each element's
/// properties come from the model itself, and it opens coloured by IFC type.
/// `links`: where to go from here (none when it is all the server shows).
pub fn model_page(name: &str, model: &ifc::Model, links: &str) -> Result<String, Box<dyn Error>> {
    if !viewer_built() {
        return Err("the 3D viewer is not built yet: run build-viewer.ps1".into());
    }
    let gltf = name.to_ascii_lowercase().ends_with(".glb") || name.to_ascii_lowercase().ends_with(".gltf");
    let type_key = if gltf { "Model type" } else { "IFC type" };
    let mut buildings: Vec<&str> = Vec::new();
    let mut storeys: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    let mut pack = Packer::default();
    for e in &model.elements {
        if !buildings.contains(&e.building.as_str()) {
            buildings.push(&e.building);
        }
        if !e.storey.is_empty() {
            storeys.insert(&e.storey);
        }
        let mut props = vec![(type_key.to_string(), e.kind.clone())];
        if !e.storey.is_empty() {
            props.push(("Storey".into(), e.storey.clone()));
        }
        if let Some(n) = u128::from_str_radix(&e.guid, 16).ok().filter(|_| !gltf) {
            props.push(("GlobalId".into(), ifc::guid_compress(n)));
        }
        props.extend(e.props.iter().cloned());
        pack.add(&part(e, "", 0, &e.kind), props.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    buildings.sort();
    let data = pack.finish(Page { colour_by: Some(type_key.into()), ..Default::default() });
    let json = serde_json::to_string(&data)?.replace("</", "<\\/");
    let mut sub = format!("{} elements on {} storeys.", model.elements.len(), storeys.len());
    if model.skipped > 0 || model.parts_skipped > 0 {
        sub += &format!(" Left out: {} elements and {} shape parts of kinds this viewer can't draw yet.", model.skipped, model.parts_skipped);
    }
    let blocks = building_ticks(&buildings);
    let entries = vec![(format!("Elements {}", model.elements.len()), "seg-0"), ("Selected".to_string(), "bar-hi")];
    let meshes = model.elements.iter().any(|e| e.mesh.is_some());
    let card = viewer_section("3D model", &sub, &key(&entries), &blocks, &json, meshes);
    Ok(format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{t} · stageflow viewer</title><style>{CSS}\
         .model-only{{--seg-0:#c9cfd6}}@media (prefers-color-scheme:dark){{.model-only{{--seg-0:#8d949c}}}}</style></head>\
         <body><div class=\"viz-root one model-only\"><header class=\"top\"><div class=\"ttl\"><h1>{t}</h1>\
         <p class=\"sub\">Model only: no progress data. Read on this computer; nothing is saved or sent.</p></div><p class=\"acts\">{links}</p></header>{card}\
         <footer>stageflow · built in Rust with AI-assisted coding</footer></div></body></html>",
        t = esc(name),
    ))
}

/// GET / : read the filters from the address and render the page.
pub(crate) async fn page(State(st): State<Arc<AppState>>, Query(pairs): Query<Vec<(String, String)>>) -> axum::response::Response {
    let Some(path) = st.current() else { return axum::response::Redirect::to("/projects").into_response() };
    let html = match Config::load(&path) {
        Ok(cfg) => render_page(&cfg, &pairs),
        Err(e) => error_page(&e.to_string()),
    };
    Html(html).into_response()
}

/// GET /item?id=107 : the drill-through page for one item.
pub(crate) async fn item(State(st): State<Arc<AppState>>, Query(q): Query<Vec<(String, String)>>) -> axum::response::Response {
    let Some(path) = st.current() else { return axum::response::Redirect::to("/projects").into_response() };
    let id = q.iter().find(|(k, _)| k == "id").map(|(_, v)| v.clone()).unwrap_or_default();
    let view = view_from_query(&q);
    let html = match Config::load(&path) {
        Ok(cfg) => render_item_page(&cfg, &id, view),
        Err(e) => error_page(&e.to_string()),
    };
    Html(html).into_response()
}

/// Where `build-viewer.ps1` puts the compiled 3D viewer (Rust compiled to WebAssembly).
/// A published copy (publish.ps1) has its own beside the program; otherwise it is
/// the one in the project folder this program was built from.
fn viewer_dir() -> PathBuf {
    let pkg = |root: &std::path::Path| root.join("viewer").join("pkg");
    let own = std::env::current_exe().ok().and_then(|e| e.parent().map(pkg)).filter(|d| d.is_dir());
    own.unwrap_or_else(|| pkg(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))))
}

/// True once the viewer has been built; until then the dashboard shows the SVG views.
pub fn viewer_built() -> bool {
    viewer_dir().join("viewer_bg.wasm").exists() && viewer_dir().join("viewer.js").exists()
}

/// GET /viewer/viewer.js and /viewer/viewer_bg.wasm: only these two files are served.
pub(crate) async fn viewer_file(UrlPath(file): UrlPath<String>) -> axum::response::Response {
    let kind = match file.as_str() {
        "viewer.js" => "text/javascript",
        "viewer_bg.wasm" => "application/wasm",
        _ => return (axum::http::StatusCode::NOT_FOUND, "not found").into_response(),
    };
    match std::fs::read(viewer_dir().join(&file)) {
        Ok(bytes) => ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache")], bytes).into_response(),
        Err(_) => (axum::http::StatusCode::NOT_FOUND, "the 3D viewer is not built yet: run build-viewer.ps1").into_response(),
    }
}

/// Milestone 8c: a model's triangles (glTF, or IFC from a design tool) for the viewer, in the order of the
/// page's elements (the page itself carries only each element's bounding box).
/// Milestone 24: the browser keeps them, and asks each time if they are still right (the
/// "ETag"): with the same model it gets a short yes instead of tens of megabytes.
pub(crate) async fn model_bin(State(st): State<Arc<AppState>>, headers: axum::http::HeaderMap) -> axum::response::Response {
    let cfg = st.current().ok_or("no project is open".to_string()).and_then(|p| Config::load(&p).map_err(|e| e.to_string()));
    let tag = cfg.as_ref().ok().and_then(|c| c.model.as_ref()?.tag());
    if tag.is_some() && headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == tag.as_deref() {
        return (axum::http::StatusCode::NOT_MODIFIED, [(header::ETAG, tag.unwrap_or_default())]).into_response();
    }
    let bytes = (|| -> Result<Vec<u8>, Box<dyn Error>> {
        let cfg = cfg?;
        let m = cfg.model.as_ref().ok_or("the config has no [model] section")?;
        let model = m.shared()?;
        if model.elements.iter().all(|e| e.mesh.is_none()) {
            return Err("the model has only boxes".into());
        }
        Ok(crate::gltf::mesh_bin(&model, &model.meshes))
    })();
    match bytes {
        Ok(b) => {
            let mut r = ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CACHE_CONTROL, "no-cache")], b).into_response();
            if let Some(t) = tag.and_then(|t| t.parse().ok()) {
                r.headers_mut().insert(header::ETAG, t);
            }
            r
        }
        Err(e) => (axum::http::StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}

/// Make text safe inside an address (?id=...): letters, digits and -_.~ stay, the rest become %XX.
pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A column's name as a person would write it: "member_type" → "Member type",
/// "location.block" → "Location block". Only for showing; the data keeps its own.
pub fn label(column: &str) -> String {
    let t = column.replace(['_', '.'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => column.to_string(),
    }
}

fn item_link(id: &str) -> String {
    format!("<a href=\"item?id={}\">{}</a>", url_encode(id), esc(id))
}

/// Address pairs (block=A, level=3, level=4, ...) to filters; "All" (empty) is skipped.
pub fn filters_from_query(pairs: &[(String, String)]) -> Vec<Filter> {
    let mut by_col: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut order: Vec<&str> = Vec::new();
    for (k, v) in pairs {
        if v.is_empty() || k == "view" || k == "page" || k.starts_with('_') {
            continue; // "view" picks the 3D view's angle and "page" the tab; they are not filters
        }
        if !by_col.contains_key(k.as_str()) {
            order.push(k);
        }
        by_col.entry(k).or_default().push(v.clone());
    }
    order.into_iter().map(|c| Filter { column: c.to_string(), values: by_col[c].clone() }).collect()
}

/// The whole dashboard page for these filter choices.
pub fn render_page(cfg: &Config, pairs: &[(String, String)]) -> String {
    let filters = filters_from_query(pairs);
    let view = view_from_query(pairs);
    let tab = Tab::from_query(pairs);
    let slicers = match analysis::filter_values(cfg) {
        Ok(v) => slicer_form(&v, &filters, view, tab),
        Err(e) => format!("<p class=\"err\">{}</p>", esc(&e.to_string())),
    };
    // One analysis per page view; the report date in it always comes from all the data.
    let (pills, body, subtitle) = match analysis::run(cfg, &filters) {
        Ok(a) => (kpi_pills(cfg, &a), report(cfg, &a, pairs, view, tab), format!("As of {} · filter: {}", a.as_of, esc(&filter::describe(&filters)))),
        Err(e) => (
            String::new(),
            format!("<p class=\"err\">{}</p><p><a href=\"./\">Reset filters</a></p>", esc(&e.to_string())),
            format!("filter: {}", esc(&filter::describe(&filters))),
        ),
    };
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{title} · stageflow</title><style>{CSS}</style></head><body style=\"--done:{done}\"><div class=\"viz-root{one}\">\
         <header class=\"top\"><div class=\"ttl\"><a class=\"back\" href=\"projects\">{home}</a> <a class=\"back\" href=\"studio\">Studio</a><h1>{title}</h1><p class=\"sub\">{subtitle}</p></div>{pills}</header>{slicers}{tabs}{body}\
         <footer>stageflow · built in Rust with AI-assisted coding · {foot}</footer></div></body></html>",
        foot = crate::showcase::footer(),
        title = esc(&cfg.name),
        home = crate::showcase::home(),
        done = cfg.stage_colour(&cfg.stages.done),
        // the pages with the model fit the window on a wide screen, like a report page
        one = if tab == Tab::Progress { "" } else { " one" },
        tabs = tabs(pairs, tab, cfg.has_issues(), cfg.model.is_some()),
    )
}

fn error_page(msg: &str) -> String {
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{CSS}</style></head><body><div class=\"viz-root\"><p class=\"err\">{}</p><p><a href=\"projects\">Projects</a></p></div></body></html>",
        esc(msg)
    )
}

/// One slicer per filter column, in one row above the charts. Each is a
/// <details> dropdown with a checkbox per value: tick several for OR, none for All.
/// Plain HTML, so it works without JavaScript.
pub(crate) fn slicer_form(values: &[(String, Vec<(String, usize)>)], filters: &[Filter], view: usize, tab: Tab) -> String {
    // Reset first, like the CLEAR button of a report; it keeps the page you are on
    let reset = if tab == Tab::Overview { "./".to_string() } else { format!("./?page={}", tab.key()) };
    let mut s = format!("<form class=\"slicers\" method=\"get\" action=\"./\"><a class=\"reset\" href=\"{reset}\">Reset</a>");
    if tab != Tab::Overview {
        s += &format!("<input type=\"hidden\" name=\"page\" value=\"{}\">", tab.key());
    }
    if view > 0 {
        // keep the 3D view's angle when the slicers are applied
        s += &format!("<input type=\"hidden\" name=\"view\" value=\"{view}\">");
    }
    for (col, vals) in values {
        let chosen: Vec<&String> = filters.iter().filter(|f| &f.column == col).flat_map(|f| &f.values).collect();
        let shown = if chosen.is_empty() {
            "All".to_string()
        } else {
            chosen.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")
        };
        s += &format!(
            "<div class=\"slicer\"><span class=\"sl\">{}</span><details><summary>{}</summary><div class=\"opts\">",
            esc(&label(col)),
            esc(&shown)
        );
        for (v, n) in vals {
            let on = if chosen.contains(&v) { " checked" } else { "" };
            s += &format!(
                "<label><input type=\"checkbox\" name=\"{}\" value=\"{}\"{on}> {} <span class=\"cnt\">{n}</span></label>",
                esc(col),
                esc(v),
                esc(v)
            );
        }
        s += "</div></details></div>";
    }
    s + "<button type=\"submit\">Apply</button></form>"
}

fn tile(label: &str, value: String, note: &str) -> String {
    format!(
        "<div class=\"tile\"><div class=\"tl\">{}</div><div class=\"tv\">{}</div><div class=\"tn\">{}</div></div>",
        esc(label),
        esc(&value),
        esc(note)
    )
}

/// Which page of the dashboard: `?page=` overview (the default), progress or issues.
/// Like report pages in Power BI, each answers one question and fits one screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Progress,
    Issues,
}

impl Tab {
    const ALL: [(Tab, &'static str, &'static str); 3] =
        [(Tab::Overview, "overview", "Overview"), (Tab::Progress, "progress", "Progress & timing"), (Tab::Issues, "issues", "Issues")];

    pub fn from_query(pairs: &[(String, String)]) -> Tab {
        let p = pairs.iter().find(|(k, _)| k == "page").map(|(_, v)| v.as_str()).unwrap_or("");
        Tab::ALL.iter().find(|t| t.1 == p).map(|t| t.0).unwrap_or(Tab::Overview)
    }

    fn key(self) -> &'static str {
        Tab::ALL.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("overview")
    }
}

/// The address of a page with the current filters (and 3D view angle) kept.
fn page_href(pairs: &[(String, String)], tab: Tab) -> String {
    let mut kept: Vec<String> =
        pairs.iter().filter(|(k, v)| k != "page" && !v.is_empty()).map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect();
    if tab != Tab::Overview {
        kept.insert(0, format!("page={}", tab.key()));
    }
    if kept.is_empty() {
        "./".into()
    } else {
        format!("./?{}", kept.join("&amp;"))
    }
}

/// The row of page tabs.
fn tabs(pairs: &[(String, String)], tab: Tab, has_issues: bool, has_model: bool) -> String {
    let mut s = String::from("<nav class=\"tabs\" aria-label=\"Pages\">");
    for (t, _, label) in Tab::ALL {
        if t == Tab::Issues && !has_issues {
            continue;
        }
        let on = if t == tab { " class=\"on\" aria-current=\"page\"" } else { "" };
        s += &format!("<a href=\"{}\"{on}>{}</a>", page_href(pairs, t), esc(label));
    }
    if has_model {
        // the studio's 3D view, with the same filters
        let kept: Vec<String> = pairs.iter().filter(|(k, v)| k != "page" && k != "view" && !v.is_empty()).map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect();
        let q = if kept.is_empty() { String::new() } else { format!("?{}", kept.join("&amp;")) };
        s += &format!("<a href=\"studio{q}#3d\">3D model</a>");
    }
    s + "</nav>"
}

/// The KPIs, as small pills in the header row.
fn kpi_pills(cfg: &Config, a: &Analysis) -> String {
    let s = &a.summary;
    let mut html = String::from("<div class=\"pills\">");
    html += &tile("Total", s.total.to_string(), &format!("of {} items", a.all_items));
    html += &tile("Not started", s.not_started.to_string(), &cfg.stages.not_started);
    html += &tile("In progress", s.in_progress.to_string(), "started, not done");
    html += &tile("Done", s.done.to_string(), &cfg.stages.done);
    html += &tile("Completed", format!("{:.1}%", s.pct_done * 100.0), "done / total");
    html += &tile("Stuck", a.stuck.len().to_string(), &format!("no move > {} days", cfg.kpi.stuck_after_days));
    if let Some(i) = &a.issues {
        html += &tile("Open issues", i.open.to_string(), &format!("of {} raised", i.total));
    }
    if let Some(c) = a.cycle {
        html += &tile("Avg cycle", format!("{c:.1} d"), &format!("{} → {}", cfg.stages.order[0], cfg.stages.done));
    }
    html + "</div>"
}

/// The body of one page.
fn report(cfg: &Config, a: &Analysis, pairs: &[(String, String)], view: usize, tab: Tab) -> String {
    match tab {
        Tab::Overview => overview(cfg, a, pairs, view),
        Tab::Progress => progress(cfg, a),
        Tab::Issues => issues_page(cfg, a, pairs, view),
    }
}

/// The 3D model for a page: the WebGL viewer, or the SVG view when it isn't built.
fn model_for(cfg: &Config, a: &Analysis, pairs: &[(String, String)], view: usize, colour: Option<&str>) -> String {
    if viewer_built() {
        viewer_card(cfg, &a.items_current, None, colour)
    } else {
        model_card(cfg, a, pairs, view)
    }
}

/// Overview: where the items are (stage tiles, progress by level, the items table)
/// on the left, the 3D model on the right.
fn overview(cfg: &Config, a: &Analysis, pairs: &[(String, String)], view: usize) -> String {
    let mut left = stage_tiles(cfg, a);
    if let Some(col) = cfg.breakdown_column() {
        if let Ok(cats) = analysis::stages_by(cfg, &a.items_current, col) {
            let segs = cfg.stage_colours();
            // a short version, so the items table below still gets room
            left += &card(&format!("Progress by {}", label(col).to_lowercase()), "Share of items at each stage", &chart::col100_chart(&cats, &segs, if cfg.model.is_none() { 100.0 } else { 130.0 }))
                .replacen("class=\"card\"", "class=\"card short\"", 1);
        }
    }
    let model = model_for(cfg, a, pairs, view, None);
    if model.is_empty() {
        // no 3D model: the items table takes the right-hand side instead, and the pace
        // of the work the room below the shares
        left += &crate::visuals::card(cfg, a, &filters_from_query(pairs), "curve", 820.0, 165.0);
        return format!("<div class=\"ov\"><div class=\"col\">{left}</div><div class=\"col\">{}</div></div>", items_table(cfg, a));
    }
    left += &items_table(cfg, a);
    format!("<div class=\"ov\"><div class=\"col\">{left}</div><div class=\"col\">{model}</div></div>")
}

/// One tile per stage, in stage order and in the colour the 3D model uses for it: the
/// count and its share.
pub(crate) fn stage_tiles(cfg: &Config, a: &Analysis) -> String {
    let total = a.counts.iter().map(|c| c.1).sum::<usize>().max(1);
    let mut s = String::from(
        "<section class=\"card\"><h2>Items by current stage</h2><p class=\"cs\">Where every item is now, in stage order</p><div class=\"stages\">",
    );
    for (stage, n) in &a.counts {
        let pct = *n as f64 / total as f64 * 100.0;
        let colour = cfg.stage_colour(stage);
        s += &format!(
            "<div class=\"st\" style=\"--c:{colour};--i:{}\" title=\"{n} items ({pct:.1}%) are at {name} now\"><div class=\"stn\">{name}</div><div class=\"stv\">{n}</div><div class=\"stp\">{pct:.1}%</div></div>",
            crate::config::ink_on(&colour),
            name = esc(stage)
        );
    }
    s + "</div></section>"
}

/// The items table (the table visual); it scrolls inside its card.
fn items_table(cfg: &Config, a: &Analysis) -> String {
    let t = &a.items_current;
    let mut cols = vec![cfg.columns.item_id.clone()];
    cols.extend(cfg.columns.filters.iter().cloned());
    cols.extend(["current_stage".to_string(), "current_stage_date".to_string()]);
    let idx: Vec<usize> = cols.iter().filter_map(|c| t.col(c).ok()).collect();
    let shown = t.rows.len().min(200);
    let mut html = format!(
        "<section class=\"card grow\"><h2>Item details</h2><p class=\"cs\">Showing {shown} of {} items (all rows: <code>build</code> writes items_current.csv)</p><div class=\"scroll\"><table><thead><tr>",
        t.rows.len()
    );
    for &c in &idx {
        html += &format!("<th>{}</th>", esc(&label(&t.headers[c])));
    }
    html += "</tr></thead><tbody>";
    for r in t.rows.iter().take(shown) {
        html += "<tr>";
        for (k, &c) in idx.iter().enumerate() {
            // the first column is the item ID: link it to the item page
            let cell = if k == 0 { item_link(&r[c]) } else { esc(&r[c]) };
            html += &format!("<td>{cell}</td>");
        }
        html += "</tr>";
    }
    html + "</tbody></table></div></section>"
}

/// Progress & timing: how long the stages take, what is stuck, and the trend.
fn progress(cfg: &Config, a: &Analysis) -> String {
    let mut html = String::from("<section class=\"charts two\">");

    // how long the stages take: the usual time and its spread, not only an average
    html += &crate::visuals::card(cfg, a, &[], "spread", 860.0, 260.0);

    // stuck items
    html += "<section class=\"card\"><h2>Stuck items</h2>";
    html += &format!("<p class=\"cs\">Not done and no move for more than {} days, longest first</p>", cfg.kpi.stuck_after_days);
    if a.stuck.is_empty() {
        html += "<p>None.</p>";
    } else {
        html += "<div class=\"scroll\"><table><thead><tr><th>Item</th><th>Stage</th><th>Since</th><th class=\"n\">Days</th></tr></thead><tbody>";
        for st in a.stuck.iter().take(25) {
            html += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"n\">{}</td></tr>",
                item_link(&st.item_id),
                esc(&st.stage),
                st.since,
                st.days
            );
        }
        html += "</tbody></table></div>";
    }
    html += "</section>";

    // the timeline (milestone 6)
    if !a.weeks.is_empty() {
        html += &crate::visuals::card(cfg, a, &[], "curve", 860.0, 280.0);
        html += &crate::visuals::card(cfg, a, &[], "weeks", 860.0, 280.0);
    }
    if let Some(h) = crate::visuals::heat_card(cfg, a, &[]) {
        html += &h;
    }
    if cfg.has_issues() {
        html += &crate::visuals::card(cfg, a, &[], "issues", 860.0, 280.0);
    }
    html += "</section>";

    // data checks
    let p = &a.problems;
    html += "<section class=\"checks\">";
    html += &if p.is_empty() {
        format!("Data checks (all data): every one of the {} event rows was used.", a.all_events)
    } else {
        format!(
            "Data checks (all data): {} rows with unknown stages, {} with bad dates, {} item IDs missing from the items file.",
            p.unknown_stage_rows, p.bad_date_rows, p.unknown_item_ids
        )
    };
    html + "</section>"
}

/// Each element's number of open issues, shown in the side panel.
/// Milestone 23: "new", "changed" or "same", for a model from a watched folder.
pub(crate) const SINCE_LAST_MODEL: &str = "Since last model";
const OPEN_ISSUES: &str = "open_issues";
/// "yes" or "no": what the 3D model is coloured by on the Issues page. Two values
/// get the first two colours (blue for the many without, orange for the few with
/// one, the same orange as "Open" in the chart), so the problem panels stand out.
const HAS_OPEN_ISSUE: &str = "has_open_issue";

/// Issues: the categories and the list on the left, the model coloured by each
/// item's open issues on the right.
fn issues_page(cfg: &Config, a: &Analysis, pairs: &[(String, String)], view: usize) -> String {
    let Some(i) = &a.issues else { return "<p class=\"cs\">This config has no issues file.</p>".into() };
    let rows: Vec<Row> = i
        .by_category
        .iter()
        .map(|(cat, open, solved)| Row {
            label: cat.clone(),
            segs: vec![
                Seg { value: *solved as f64, class: "solved", tip: format!("{solved} solved") },
                Seg { value: *open as f64, class: "open", tip: format!("{open} open") },
            ],
            note: format!("{solved} solved · {open} open"),
        })
        .collect();
    let sub = match i.avg_days_to_solve {
        Some(d) => format!("{} issues, {} open, {:.1} days to solve on average", i.total, i.open, d),
        None => format!("{} issues, {} open", i.total, i.open),
    };
    let mut left = card("Issues by category", &sub, &chart::hbar_chart(&rows, &[("Solved", "solved"), ("Open", "open")]));
    let table = issues_table(cfg, a).unwrap_or_else(|e| format!("<p class=\"err\">{}</p>", esc(&e.to_string())));
    if cfg.model.is_none() {
        // no 3D model: the issue list takes the right-hand side
        left += &crate::visuals::card(cfg, a, &[], "issues", 820.0, 260.0);
        return format!("<div class=\"ov\"><div class=\"col\">{left}</div><div class=\"col\">{table}</div></div>");
    }
    left += &table;
    format!(
        "<div class=\"ov\"><div class=\"col\">{left}</div><div class=\"col\">{}</div></div>",
        model_for(cfg, a, pairs, view, Some(HAS_OPEN_ISSUE))
    )
}

/// The issues of the items in the filter, open ones first, newest first.
fn issues_table(cfg: &Config, a: &Analysis) -> Result<String, Box<dyn Error>> {
    let (Some(all), Some(ic)) = (cfg.read_issues()?, &cfg.issues) else { return Ok(String::new()) };
    let t = &a.items_current;
    let idc = t.col(&cfg.columns.item_id)?;
    let ids: std::collections::HashSet<String> = t.rows.iter().map(|r| r[idc].clone()).collect();
    let mut iss = filter::keep_ids(&all, &cfg.columns.item_id, &ids)?;
    let (opened, closed, item) = (iss.col(&ic.opened)?, iss.col(&ic.closed)?, iss.col(&cfg.columns.item_id)?);
    iss.rows.sort_by(|x, y| (!x[closed].is_empty()).cmp(&!y[closed].is_empty()).then(y[opened].cmp(&x[opened])));
    let shown = iss.rows.len().min(200);
    let mut html = format!(
        "<section class=\"card grow\"><h2>Issue list</h2><p class=\"cs\">{} issues for the items in the filter, open first</p><div class=\"scroll\"><table><thead><tr><th>Status</th>",
        iss.rows.len()
    );
    for h in &iss.headers {
        html += &format!("<th>{}</th>", esc(h));
    }
    html += "</tr></thead><tbody>";
    for r in iss.rows.iter().take(shown) {
        let status = if r[closed].is_empty() { "<b class=\"open-t\">Open</b>" } else { "Solved" };
        html += &format!("<tr><td>{status}</td>");
        for (k, v) in r.iter().enumerate() {
            html += &format!("<td>{}</td>", if k == item { item_link(v) } else { esc(v) });
        }
        html += "</tr>";
    }
    Ok(html + "</tbody></table></div></section>")
}

/// The 3D view's angle from the address (?view=0..3).
pub fn view_from_query(pairs: &[(String, String)]) -> usize {
    pairs.iter().find(|(k, _)| k == "view").and_then(|(_, v)| v.parse().ok()).unwrap_or(0) % view3d::VIEWS.len()
}

/// Items' GUIDs from the items file: normalised GUID -> item ID.
pub(crate) fn guid_index(cfg: &Config, guid_column: &str) -> Result<std::collections::HashMap<String, String>, Box<dyn Error>> {
    let items = cfg.read_items()?;
    let (g, id) = (items.col(guid_column)?, items.col(&cfg.columns.item_id)?);
    let key = |v: &str| cfg.model.as_ref().map(|m| m.item_key(v)).unwrap_or_else(|| ifc::link_key(v));
    Ok(items.rows.iter().map(|r| (key(&r[g]), r[id].clone())).collect())
}

/// A small colour key: a swatch and a label per class.
pub(crate) fn key(entries: &[(String, &str)]) -> String {
    let mut s = String::from("<div class=\"lg\">");
    for (label, class) in entries {
        s += &format!("<span><svg width=\"12\" height=\"12\" class=\"{class}\"><rect width=\"12\" height=\"12\" rx=\"2\"/></svg>{}</span>", esc(label));
    }
    s + "</div>"
}

/// The same with the colours themselves.
pub(crate) fn colour_key(entries: &[(String, String)]) -> String {
    let rows: String = entries.iter().map(|(label, c)| format!("<span><i style=\"background:{c}\"></i>{}</span>", esc(label))).collect();
    format!("<div class=\"lg\">{rows}</div>")
}

/// Links to the four view angles, keeping the current filters.
fn view_links(pairs: &[(String, String)], view: usize, path: &str) -> String {
    let kept: Vec<String> = pairs
        .iter()
        .filter(|(k, v)| k != "view" && !v.is_empty())
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect();
    let mut s = String::from("<div class=\"views\"><span class=\"sl\">View from</span>");
    for (i, (name, _)) in view3d::VIEWS.iter().enumerate() {
        if i == view {
            s += &format!("<b>{name}</b>");
        } else {
            let mut q = kept.clone();
            q.push(format!("view={i}"));
            s += &format!("<a href=\"{path}?{}\">{name}</a>", esc(&q.join("&")));
        }
    }
    s + "</div>"
}

/// The 3D card: every element of the IFC model, coloured by its item's progress.
/// Items outside the filter stay in place but pale, like a cross-filtered visual.
pub(crate) fn model_card(cfg: &Config, a: &Analysis, pairs: &[(String, String)], view: usize) -> String {
    let Some(m) = &cfg.model else { return String::new() };
    let result = (|| -> Result<String, Box<dyn Error>> {
        let model = m.shared()?;
        let all = guid_index(cfg, &m.guid_column)?;
        let t = &a.items_current;
        let (g, num, stage) = (t.col(&m.guid_column)?, t.col("current_stage_number")?, t.col("current_stage")?);
        let done = cfg.done_number();
        let chosen: std::collections::HashMap<String, (usize, String)> = t
            .rows
            .iter()
            .map(|r| (m.item_key(&r[g]), (r[num].parse().unwrap_or(0), r[stage].clone())))
            .collect();

        let mut counts = [0usize; 5]; // not started, in progress, done, outside the filter, no item
        let look = |e: &ifc::Element| -> Look {
            let href = all.get(&e.guid).map(|id| format!("item?id={}", url_encode(id)));
            let id = all.get(&e.guid).map(|id| format!(" · {} {id}", cfg.columns.item_id)).unwrap_or_default();
            match (chosen.get(&e.guid), all.contains_key(&e.guid)) {
                (Some((n, st)), _) => {
                    let class = if *n == 0 { "seg-0" } else if *n == done { "seg-2" } else { "seg-1" };
                    Look { class, tip: format!("{}{id} · {st} · {}", e.name, e.storey), href }
                }
                (None, true) => Look { class: "dim", tip: format!("{}{id} · not in the filter", e.name), href },
                (None, false) => Look { class: "nolink", tip: format!("{} · no item has this GUID", e.name), href: None },
            }
        };
        for e in &model.elements {
            let k = match look(e).class { "seg-0" => 0, "seg-1" => 1, "seg-2" => 2, "dim" => 3, _ => 4 };
            counts[k] += 1;
        }
        let svg = view3d::model_svg(&model.elements, &look, view, 0.15);

        let mut entries = vec![
            (format!("Not started {}", counts[0]), "seg-0"),
            (format!("In progress {}", counts[1]), "seg-1"),
            (format!("Done {}", counts[2]), "seg-2"),
        ];
        if counts[3] > 0 {
            entries.push((format!("Not in the filter {}", counts[3]), "dim"));
        }
        if counts[4] > 0 {
            entries.push((format!("Not in the data {}", counts[4]), "nolink"));
        }
        let linked = model.elements.len() - counts[4];
        let mut sub = format!(
            "{} elements in {}, {linked} linked to items by {}. Hover a panel for its stage; click it for its page.",
            model.elements.len(),
            m.file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
            m.link_property.as_deref().unwrap_or("GUID")
        );
        if model.skipped > 0 {
            sub += &format!(" {} elements have shapes this view can't draw.", model.skipped);
        }
        Ok(format!(
            "<section class=\"card wide\"><h2>3D model</h2><p class=\"cs\">{}</p>{}{}{svg}</section>",
            esc(&sub),
            view_links(pairs, view, "./"),
            key(&entries)
        ))
    })();
    result.unwrap_or_else(|e| format!("<section class=\"card wide\"><h2>3D model</h2><p class=\"err\">{}</p></section>", esc(&e.to_string())))
}

/// The interactive 3D viewer card (milestone 8b). stageflow reads the IFC file,
/// links each element to its item and writes it all into the page as JSON; the
/// viewer (Rust compiled to WebAssembly) draws it and handles the mouse.
/// `items_current` holds the items in the filter; the rest become ghosts.
pub(crate) fn viewer_card(cfg: &Config, items_current: &Table, select: Option<&str>, colour: Option<&str>) -> String {
    let Some(m) = &cfg.model else { return String::new() };
    let result = (|| -> Result<String, Box<dyn Error>> {
        let model = m.shared()?;
        let gltf = crate::gltf::is_gltf(&m.file);
        let items = cfg.read_items()?;
        let (g, idc) = (items.col(&m.guid_column)?, items.col(&cfg.columns.item_id)?);
        let rows: std::collections::HashMap<String, &Vec<String>> = items.rows.iter().map(|r| (m.item_key(&r[g]), r)).collect();
        // milestone 13: what the other tables hold for each item, as properties
        let extra = crate::relations::item_props(cfg, &items, &crate::relations::load_all(cfg, &items));
        let t = items_current;
        let (tg, num, stage) = (t.col(&m.guid_column)?, t.col("current_stage_number")?, t.col("current_stage")?);
        let chosen: std::collections::HashMap<String, (usize, String)> =
            t.rows.iter().map(|r| (m.item_key(&r[tg]), (r[num].parse().unwrap_or(0), r[stage].clone()))).collect();
        let done = cfg.done_number();
        // each item's open issues (all of them: an item outside the filter is a ghost anyway)
        let mut open: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        if let (Some(iss), Some(ic)) = (cfg.read_issues()?, &cfg.issues) {
            let (ii, cl) = (iss.col(&cfg.columns.item_id)?, iss.col(&ic.closed)?);
            for r in iss.rows.iter().filter(|r| r[cl].is_empty()) {
                *open.entry(r[ii].clone()).or_default() += 1;
            }
        }

        // milestone 23: which parts the last model from the watched folder brought or changed
        let since: Option<std::collections::HashMap<&str, &str>> = cfg.watched.as_ref().and_then(|w| w.state.current.as_ref()).filter(|t| t.before.is_some()).map(|t| {
            t.new.iter().map(|k| (k.as_str(), "new")).chain(t.changed.iter().map(|k| (k.as_str(), "changed"))).collect()
        });

        let mut counts = [0usize; 5];
        let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let own = model.own().len();
        let has_issues = cfg.has_issues();
        let mut pack = Packer::default();
        let mut buildings: Vec<String> = Vec::new();
        for (k, e) in model.elements.iter().enumerate() {
            if k >= own {
                // the context: an outline that is never picked
                pack.add(&part(e, "", 3, ""), []);
                continue;
            }
            let row = rows.get(&e.guid);
            let (group, stage) = match (chosen.get(&e.guid), row) {
                (Some((n, st)), _) => (if *n == 0 { 0 } else if *n == done { 2 } else { 1 }, st.clone()),
                (None, Some(_)) => (3, "not in the filter".to_string()),
                (None, None) => (4, "not in the data".to_string()),
            };
            counts[group] += 1;
            *at.entry(stage.clone()).or_default() += 1;
            if !buildings.contains(&e.building) {
                buildings.push(e.building.clone());
            }
            let issues = row.map(|r| open.get(&r[idc]).copied().unwrap_or(0)).unwrap_or(0).to_string();
            let mut props: Vec<(&str, &str)> = match row {
                Some(r) => items.headers.iter().map(String::as_str).zip(r.iter().map(String::as_str)).collect(),
                None => vec![],
            };
            if let Some(x) = row.and_then(|r| extra.get(&r[idc])) {
                props.extend(x.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
            if row.is_some() && has_issues {
                props.push((OPEN_ISSUES, &issues));
                props.push((HAS_OPEN_ISSUE, if issues != "0" { "yes" } else { "no" }));
            }
            if let Some(was) = &since {
                props.push((SINCE_LAST_MODEL, was.get(e.guid.as_str()).copied().unwrap_or("same")));
            }
            props.push((if gltf { "Model type" } else { "IFC type" }, &e.kind));
            if row.is_none() {
                // with an item, its GUID column shows this already
                props.push((if gltf { "Link key" } else { "IFC GlobalId (hex)" }, &e.guid));
            }
            let id = row.map(|r| r[idc].as_str()).unwrap_or_default();
            pack.add(&part(e, id, group as u8, &stage), props);
        }
        buildings.sort();
        // the grey cores fill a building's wall of panels; a glTF model without
        // buildings (a Sketchfab scene, say) gets none
        let inset = if model.elements.iter().all(|e| !e.building.is_empty()) { 0.15 } else { 0.0 };
        let data = pack.finish(Page { select: select.map(String::from), inset, colour_by: colour.map(String::from), stages: cfg.stage_colours(), ..Default::default() });
        // inside <script> the text "</" would end the script early, so it is written "<\/"
        let json = serde_json::to_string(&data)?.replace("</", "<\\/");

        let mut entries: Vec<(String, String)> = cfg.stage_colours().into_iter().filter_map(|(n, c)| Some((format!("{n} {}", at.get(&n)?), c))).collect();
        if counts[3] > 0 {
            entries.push((format!("Not in the filter {}", counts[3]), "var(--dim)".into()));
        }
        if counts[4] > 0 {
            entries.push((format!("Not in the data {}", counts[4]), "var(--nolink)".into()));
        }
        entries.push(("Selected".to_string(), "var(--text-primary)".into()));
        let file = m.file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let linked = own - counts[4];
        let by = m.link_property.as_deref().unwrap_or("GUID");
        let mut sub = format!("{own} elements in {file}, {linked} linked to items by {by}.");
        if model.skipped > 0 {
            sub += &format!(" {} elements have shapes the viewer can't draw.", model.skipped);
        }
        let blocks = building_ticks(&buildings);
        let meshes = model.elements.iter().any(|e| e.mesh.is_some());
        let title = if select.is_some() { "In the model" } else { "3D model" };
        Ok(viewer_section(title, &sub, &colour_key(&entries), &blocks, &json, meshes))
    })();
    result.unwrap_or_else(|e| format!("<section class=\"card wide\"><h2>3D model</h2><p class=\"err\">{}</p></section>", esc(&e.to_string())))
}

/// An element for the page's data (an item's page is found by its ID).
fn part<'a>(e: &'a ifc::Element, id: &'a str, group: u8, stage: &'a str) -> Part<'a> {
    Part { id, name: &e.name, building: &e.building, storey: &e.storey, group, stage, boxes: &e.boxes, glass: &e.glass }
}

/// A tick per building, in a drop-down; nothing when there is only one.
fn building_ticks<S: AsRef<str>>(buildings: &[S]) -> String {
    if buildings.len() < 2 {
        return String::new();
    }
    let ticks: String = buildings
        .iter()
        .map(|b| {
            let name = if b.as_ref().is_empty() { "(no building)".to_string() } else { esc(b.as_ref()) };
            format!("<label><input type=\"checkbox\" data-block=\"{}\" checked> {name}</label>", esc(b.as_ref()))
        })
        .collect();
    format!("<details class=\"grp g-blk\"><summary>Buildings ({})</summary><div class=\"opts\">{ticks}</div></details>", buildings.len())
}

/// The viewer's card: toolbar, legend, canvas, properties panel and the data as JSON.
/// `meshes`: the real shapes come separately from /model.bin.
fn viewer_section(title: &str, sub: &str, key: &str, blocks: &str, json: &str, meshes: bool) -> String {
    format!(
        "<section class=\"card wide\" id=\"v3\"><h2>{title}</h2><p class=\"cs\">{sub}</p>\
         <div class=\"v3bar\">\
          <span class=\"grp\"><button type=\"button\" data-cmd=\"home\">Home</button><button type=\"button\" data-cmd=\"fit\">Fit</button></span>\
          <span class=\"grp g-view\"><span class=\"sl\">View</span><button type=\"button\" data-cmd=\"top\">Top</button><button type=\"button\" class=\"side\" data-cmd=\"south\">South</button>\
           <button type=\"button\" class=\"side\" data-cmd=\"east\">East</button><button type=\"button\" class=\"side\" data-cmd=\"north\">North</button><button type=\"button\" class=\"side\" data-cmd=\"west\">West</button>\
           <button type=\"button\" data-cmd=\"persp\">Perspective</button></span>\
          <span class=\"grp\"><span class=\"sl\">Display</span><button type=\"button\" data-cmd=\"shaded\">Shaded</button>\
           <button type=\"button\" data-cmd=\"wire\">Wireframe</button><button type=\"button\" data-cmd=\"xray\">X-ray</button><button type=\"button\" data-cmd=\"holo\">Hologram</button>\
           <button type=\"button\" data-cmd=\"grid\">Grid</button></span>\
          <span class=\"grp g-tool\"><button type=\"button\" data-cmd=\"section\" title=\"Cut the model open\">Section</button><button type=\"button\" data-cmd=\"measure\" title=\"The distance between two points\">Measure</button></span>\
          <span class=\"grp\"><label class=\"sl\" for=\"v3colour\">Colour by</label><select id=\"v3colour\"><option value=\"\">Stage</option></select></span>\
          <span class=\"grp g-lev\"><label class=\"sl\" for=\"v3cut\">Levels</label><input type=\"range\" id=\"v3cut\" min=\"0\" max=\"1\" value=\"1\"><span id=\"v3cutv\" class=\"cs\">all levels</span></span>\
          {blocks}\
          <span class=\"grp g-sel\"><span class=\"sl\">Selection</span><button type=\"button\" class=\"onsel\" data-cmd=\"focus\">Focus</button><button type=\"button\" class=\"onsel\" data-cmd=\"isolate\">Isolate</button>\
           <button type=\"button\" class=\"onsel\" data-cmd=\"hide\">Hide</button><button type=\"button\" data-cmd=\"show\">Show all</button></span>\
         </div><div id=\"v3key\">{key}</div><div id=\"v3legend\" class=\"v3legend\"></div>\
         <div class=\"v3main\"><div class=\"v3wrap\"><canvas id=\"v3c\"></canvas><div id=\"v3tip\" class=\"v3tip\"></div>\
          <div id=\"v3label\" class=\"v3label\"></div><div id=\"v3hud\" class=\"v3hud\"></div>\
          <svg id=\"v3meas\" class=\"v3meas\" aria-hidden=\"true\"></svg>{tools}\
          <div id=\"v3cube\" class=\"v3cube\" aria-label=\"View cube\"><button type=\"button\" data-cmd=\"top\"></button><button type=\"button\" data-cmd=\"south\"></button>\
           <button type=\"button\" data-cmd=\"north\"></button><button type=\"button\" data-cmd=\"east\"></button><button type=\"button\" data-cmd=\"west\"></button></div>\
          <div id=\"v3fallback\" class=\"v3fallback\">Starting the 3D viewer… If this stays, the browser could not start it (it needs WebGL2).</div>\
          <details class=\"v3help\"><summary>How to move around</summary><p>Drag to turn · right-drag or Shift+drag to pan · scroll to zoom to the mouse<br>Click an element to select it, Ctrl+click to add, Esc to clear<br>\
           Double-click to fly to it · click a face of the cube to look from that side<br>\
           <b>With your fingers:</b> one turns · two move and zoom · tap to select, hold to add · tap twice to fly to it</p></details>\
          <button type=\"button\" class=\"v3open\" data-win=\"open\" data-fill title=\"The model alone, with every control around it\">Full screen</button></div>\
          <aside id=\"v3props\" class=\"v3props\"></aside></div>\
         <script type=\"application/json\" id=\"v3data\">{json}</script>\
         {script}<style>{css}</style><script type=\"module\">{js}</script></section>",
         css = crate::fullview::CSS,
         js = crate::fullview::JS,
        // (model.bin with no slash: beside this page, so /view/model gets /view/model.bin)
        // a glTF model's triangles come separately, as binary: the viewer starts with the
        // bounding boxes and swaps in the real shapes when they arrive
        script = if meshes {
            "<script type=\"module\">import init, { load_meshes } from \"/viewer/viewer.js\"; const r = fetch(\"model.bin\"); \
             await init(); const b = await r; if (b.ok) load_meshes(new Uint8Array(await b.arrayBuffer()));</script>"
        } else {
            "<script type=\"module\">import init from \"/viewer/viewer.js\"; init();</script>"
        },
        sub = esc(sub),
        tools = tool_panels(),
    )
}

/// Milestone 22: the panels of the section (two sliders for each direction) and of
/// measuring. The viewer shows them while the tool is on.
fn tool_panels() -> String {
    let rows: String = ["West – East", "South – North", "Height"]
        .iter()
        .enumerate()
        .map(|(k, name)| {
            let slider = |end: usize, what: &str| format!("<input type=\"range\" min=\"0\" max=\"1000\" step=\"5\" value=\"{}\" data-cut=\"{k}-{end}\" aria-label=\"{name}, {what}\">", end * 1000);
            format!("<div class=\"v3cutrow\"><span>{name}</span><span class=\"cs\" data-cutv=\"{k}\"></span><div class=\"dual\">{}{}</div></div>", slider(0, "from"), slider(1, "to"))
        })
        .collect();
    let head = |name: &str, tool: &str, again: &str| {
        format!("<header><b>{name}</b><button type=\"button\" data-tool=\"{tool}\">{again}</button><button type=\"button\" data-tool=\"{}\" aria-label=\"Close {name}\">&#10005;</button></header>", name.to_lowercase())
    };
    format!(
        "<div class=\"v3tools\"><section id=\"v3sec\" hidden>{}{rows}</section><section id=\"v3mea\" hidden>{}<div id=\"v3mout\" aria-live=\"polite\"></div></section></div>",
        head("Section", "section-reset", "Whole model"),
        head("Measure", "measure-clear", "Clear")
    )
}

/// On the item page: the same model with only this item's element coloured.
fn item_model(cfg: &Config, id: &str, view: usize) -> String {
    let Some(m) = &cfg.model else { return String::new() };
    let result = (|| -> Result<String, Box<dyn Error>> {
        let model = m.shared()?;
        let all = guid_index(cfg, &m.guid_column)?;
        let Some(mine) = all.iter().find(|(_, v)| v.as_str() == id).map(|(g, _)| g.clone()) else {
            return Ok(String::new());
        };
        let look = |e: &ifc::Element| -> Look {
            let href = all.get(&e.guid).map(|i| format!("item?id={}", url_encode(i)));
            if e.guid == mine {
                Look { class: "bar-hi", tip: format!("{} · this item · {}", e.name, e.storey), href }
            } else {
                Look { class: "dim", tip: e.name.clone(), href }
            }
        };
        let Some(e) = model.elements.iter().find(|e| e.guid == mine) else {
            return Ok(format!("<section class=\"card wide\"><h2>In the model</h2><p class=\"cs\">No element in the model has this item's GUID.</p></section>"));
        };
        let sub = format!("{} · {} · {}", e.name, e.building, e.storey);
        let pairs = vec![("id".to_string(), id.to_string())];
        Ok(format!(
            "<section class=\"card wide\"><h2>In the model</h2><p class=\"cs\">{}</p>{}{}</section>",
            esc(&sub),
            view_links(&pairs, view, "item"),
            view3d::model_svg(&model.elements, &look, view, 0.15)
        ))
    })();
    result.unwrap_or_else(|e| format!("<section class=\"card wide\"><h2>In the model</h2><p class=\"err\">{}</p></section>", esc(&e.to_string())))
}

fn card_wide(title: &str, sub: &str, svg: &str) -> String {
    format!("<section class=\"card wide\"><h2>{}</h2><p class=\"cs\">{}</p>{svg}</section>", esc(title), esc(sub))
}

/// The drill-through page: one item's details, its stages as a Gantt chart
/// (compared with the average for all items) and its issues.
pub fn render_item_page(cfg: &Config, id: &str, view: usize) -> String {
    let body = match item_body(cfg, id) {
        Ok(b) => format!("<div class=\"it2\"><div>{b}</div><div>") + &if viewer_built() {
            analysis::run(cfg, &[]).map(|a| viewer_card(cfg, &a.items_current, Some(id), None)).unwrap_or_default()
        } else {
            item_model(cfg, id, view)
        } + "</div></div>",
        Err(e) => format!("<p class=\"err\">{}</p>", esc(&e.to_string())),
    };
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{id_e} · {title}</title><style>{CSS}</style></head><body><div class=\"viz-root\">\
         <p><a href=\"studio\">&larr; Studio</a> · <a href=\"./\">Report pages</a></p><header style=\"margin-bottom:12px\"><h1>{title}: {id_e}</h1></header>{body}\
         <footer>stageflow · built in Rust with AI-assisted coding · {foot}</footer></div></body></html>",
        foot = crate::showcase::footer(),
        title = esc(&cfg.name),
        id_e = esc(id),
    )
}

fn item_body(cfg: &Config, id: &str) -> Result<String, Box<dyn Error>> {
    use crate::timeline;
    let a = analysis::run(cfg, &[])?;
    let t = &a.items_current;
    let idc = t.col(&cfg.columns.item_id)?;
    let row = t.rows.iter().find(|r| r[idc] == id).ok_or_else(|| format!("no item with {} = {id}", cfg.columns.item_id))?;

    let mut html = String::from("<section class=\"card wide\"><h2>Details</h2><dl class=\"facts\">");
    for (h, v) in t.headers.iter().zip(row).filter(|(h, _)| h.as_str() != "current_stage_number" && h.as_str() != "is_done") {
        html += &format!("<div><dt>{}</dt><dd>{}</dd></div>", esc(&label(h)), if v.is_empty() { "–".into() } else { esc(v) });
    }
    html += "</dl></section>";

    let spans = timeline::item_timeline(cfg, &a.events, id, a.as_of);
    let done = timeline::done_date(cfg, &a.events, id);
    let sub = match (spans.first(), done) {
        (Some(f), Some(d)) => format!("Reached {} on {d}, {} days after {}", cfg.stages.done, (d - f.start).num_days(), f.stage),
        (Some(f), None) => format!("Started {} ({}); not {} yet, as of {}", f.start, f.stage, cfg.stages.done, a.as_of),
        (None, Some(d)) => format!("Reached {} on {d}", cfg.stages.done),
        (None, None) => format!("No events yet: {}", cfg.stages.not_started),
    };
    if spans.is_empty() {
        html += &format!("<section class=\"card wide\"><h2>Stages</h2><p class=\"cs\">{}</p></section>", esc(&sub));
    } else {
        let first = spans[0].start;
        let rows: Vec<chart::GanttRow> = spans
            .iter()
            .map(|s| {
                let avg = a.times.iter().find(|t| t.stage == s.stage).map(|t| t.avg_days);
                let avg_txt = avg.map(|v| format!(" (avg {v:.1})")).unwrap_or_default();
                chart::GanttRow {
                    label: s.stage.clone(),
                    offset: (s.start - first).num_days() as f64,
                    days: s.days as f64,
                    fill: cfg.stage_colour(&s.stage),
                    tip: format!("{}: {} to {}, {} days{avg_txt}{}", s.stage, s.start, s.end, s.days, if s.current { ", still here" } else { "" }),
                    note: if s.current { format!("{} d so far · here now", s.days) } else { format!("{} d{avg_txt}", s.days) },
                }
            })
            .collect();
        html += &card_wide("Stages", &sub, &chart::gantt_chart(&rows));
    }

    // This item's issues, every column of the issues file.
    if let Some(issues) = cfg.read_issues()? {
        let ic = issues.col(&cfg.columns.item_id)?;
        let mine: Vec<&Vec<String>> = issues.rows.iter().filter(|r| r[ic] == id).collect();
        html += &format!("<section class=\"card wide\"><h2>Issues</h2><p class=\"cs\">{} for this item</p>", mine.len());
        if !mine.is_empty() {
            html += "<table><thead><tr>";
            for h in &issues.headers {
                html += &format!("<th>{}</th>", esc(h));
            }
            html += "</tr></thead><tbody>";
            for r in mine {
                html += "<tr>";
                for v in r {
                    html += &format!("<td>{}</td>", esc(v));
                }
                html += "</tr>";
            }
            html += "</tbody></table>";
        }
        html += "</section>";
    }
    Ok(html)
}

pub(crate) fn card(title: &str, sub: &str, svg: &str) -> String {
    format!("<section class=\"card\"><h2>{}</h2><p class=\"cs\">{}</p>{svg}</section>", esc(title), esc(sub))
}

/// Colours are the validated palette: an ordinal blue ramp for not started ->
/// in progress -> done, categorical blue/orange for solved/open, with separate
/// dark-mode steps checked against the dark surface.
pub(crate) const CSS: &str = r#"
:root,.viz-root{color-scheme:light;--surface-0:#f6f6f6;--surface-1:#ffffff;--text-primary:#191919;--text-secondary:#666666;--line:#e3e3e3;
 --series-1:#257de0;--series-2:#f47230;--seg-0:#84b9f3;--seg-1:#2370cd;--seg-2:#0e3d7e;--inbar:#ffffff;--inbar-0:#191919;--err:#dc3c3d;
 --core-z:#ececea;--core-x:#d2d2cf;--core-y:#dfdfdc;--dim:#ffffff;--cat-3:#00b894;--cat-other:#8c8c8c;--v3-bg:#e8eaed;--v3-grid:#cfd2d7;--nolink:#b9b9b4;
 --h1:#e2eefc;--hi1:#191919;--h2:#b6d5f8;--hi2:#191919;--h3:#84b9f3;--hi3:#191919;--h4:#2370cd;--hi4:#fff;--h5:#0e3d7e;--hi5:#fff;
 --ramp:#84b9f3,#6aabf1,#519ced,#338ced,#257de0,#2370cd,#1b64be,#1757ac,#0f4a96,#0e3d7e}
@media (prefers-color-scheme:dark){:root,.viz-root{color-scheme:dark;--surface-0:#111111;--surface-1:#191919;--text-primary:#efefef;--text-secondary:#9c9c9c;--line:#333333;
 --series-1:#338ced;--series-2:#e76624;--seg-0:#cce3fd;--seg-1:#519ced;--seg-2:#1757ac;--inbar:#ffffff;--inbar-0:#191919;
 --core-z:#3a3a3a;--core-x:#262626;--core-y:#303030;--dim:#191919;--cat-3:#00a888;--cat-other:#7a7a7a;--v3-bg:#242526;--v3-grid:#3a3b3d;--nolink:#5b5b58;
 --h1:#142c4d;--hi1:#efefef;--h2:#0f4a96;--hi2:#fff;--h3:#2370cd;--hi3:#fff;--h4:#84b9f3;--hi4:#191919;--h5:#cce3fd;--hi5:#191919;
 --ramp:#cce3fd,#b6d5f8,#9dc8f7,#84b9f3,#6aabf1,#519ced,#338ced,#257de0,#2370cd,#1b64be,#1757ac}}
body{margin:0;background:var(--surface-0)}
.viz-root{font:14px/1.4 system-ui,"Segoe UI",sans-serif;color:var(--text-primary);background:var(--surface-0);padding:16px 24px;max-width:1800px;margin:0 auto}
h1{font-size:22px;margin:0}h2{font-size:15px;margin:0}.sub,.cs{color:var(--text-secondary);margin:2px 0 10px}
.slicers{display:flex;flex-wrap:wrap;gap:12px;align-items:end;margin:0 0 10px}
.slicer{display:flex;flex-direction:column;gap:3px}.sl{font-size:12px;color:var(--text-secondary)}
details{position:relative}summary{list-style:none;cursor:pointer;min-width:110px;max-width:220px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;
 padding:5px 26px 5px 8px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1)}
summary::after{content:"\25BE";position:absolute;right:9px;color:var(--text-secondary)}summary::-webkit-details-marker{display:none}
.opts{position:absolute;z-index:5;top:calc(100% + 4px);left:0;min-width:180px;max-height:260px;overflow:auto;background:var(--surface-1);
 border:1px solid var(--line);border-radius:8px;padding:6px;box-shadow:0 6px 18px rgba(0,0,0,.12)}
.opts label{display:flex;gap:8px;align-items:center;padding:4px 6px;border-radius:4px;cursor:pointer;white-space:nowrap}
.opts label:hover{background:var(--surface-0)}.cnt{margin-left:auto;color:var(--text-secondary);font-size:12px}
button{font:inherit;padding:5px 8px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);color:var(--text-primary)}
button{cursor:pointer;background:var(--series-1);border-color:var(--series-1);color:#fff}
.reset{color:var(--text-primary);padding:5px 10px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);text-decoration:none}
.reset:hover{border-color:var(--text-secondary)}
.top{display:flex;flex-wrap:wrap;gap:10px 16px;align-items:center;margin-bottom:12px}.top .ttl{margin-right:auto}.top .sub{margin:2px 0 0}
.pills{display:flex;flex-wrap:wrap;gap:8px}.pills .tile{padding:5px 12px;border-radius:8px;min-width:86px}
.pills .tv{font-size:19px;line-height:1.2;margin:0}.pills .tn{font-size:11px}
.tabs{display:flex;gap:2px;border-bottom:1px solid var(--line);margin:0 0 12px}
.tabs a{padding:7px 14px;color:var(--text-secondary);text-decoration:none;border-bottom:2px solid transparent;margin-bottom:-1px}
.tabs a:hover{color:var(--text-primary)}.tabs a.on{color:var(--text-primary);border-bottom-color:var(--series-1);font-weight:600}
.ov{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.35fr);gap:14px;margin-bottom:12px}
.ov .col{display:flex;flex-direction:column;gap:14px;min-width:0}.ov .wide{margin:0}
.stages{display:grid;grid-template-columns:repeat(auto-fill,minmax(92px,1fr));gap:8px;margin-top:4px}
.st{border:1px solid var(--line);border-radius:8px;padding:6px 9px;background:var(--surface-0)}
.stn{font-size:12px;color:var(--text-secondary);white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.stv{font-size:19px;font-weight:600;line-height:1.25}.stp{font-size:12px;color:var(--text-secondary)}
.st[style]{background:var(--c);border-color:transparent;color:var(--i)}.st[style] .stn,.st[style] .stp{color:inherit}.lg i{display:inline-block;width:12px;height:12px;border-radius:3px;margin-right:6px;vertical-align:-1px;box-shadow:inset 0 0 0 1px rgba(0,0,0,.12)}
.dot2,.heat th i{display:inline-block;width:9px;height:9px;border-radius:3px;margin-right:6px}.val.bold{font-weight:700}
.stb{height:4px;background:var(--line);border-radius:2px;margin-top:5px;overflow:hidden}.stb i{display:block;height:100%;border-radius:2px}
.stb i.seg-0{background:var(--seg-0)}.stb i.seg-1{background:var(--seg-1)}.stb i.seg-2{background:var(--seg-2)}
.open-t{color:var(--series-2)}.short svg{display:block;max-height:210px;margin:0 auto}
@media (max-width:1099px){.ov{grid-template-columns:minmax(0,1fr)}}
@media (min-width:1100px){.charts.two{grid-template-columns:repeat(2,minmax(0,1fr))}}
@media (min-width:1100px) and (min-height:640px){
 .viz-root.one{height:100vh;box-sizing:border-box;display:flex;flex-direction:column}
 .one .ov{flex:1;min-height:0;margin-bottom:6px}.one .ov .col{min-height:0}.one .ov .col:first-child{overflow:auto;padding-right:2px}
 .one .grow{flex:1;min-height:180px;display:flex;flex-direction:column}.one .grow .scroll{flex:1;min-height:0;max-height:none}
 .one #v3{flex:1;min-height:0;display:flex;flex-direction:column}
 .one .v3main{flex:1;min-height:0;grid-template-columns:minmax(0,1fr) 250px}.one .v3wrap{min-height:0}
 .one #v3c,.one .v3props{height:100%}
 .one:not(.model-only) #v3:not(.full){position:relative;padding:10px 12px}.one:not(.model-only) #v3>h2,.one:not(.model-only) #v3>.cs,.one:not(.model-only) .v3bar .side,.one:not(.model-only) .v3bar .g-view .sl,.one:not(.model-only) .g-sel .sl{display:none}
 .one:not(.model-only) #v3:not(.full) #v3key{display:none!important}
 .one:not(.model-only) .v3bar{margin:0 0 2px;gap:6px 14px}.one:not(.model-only) .v3bar button,.one:not(.model-only) .v3bar select{font-size:13px;padding:3px 8px}
 .one:not(.model-only) .g-sel{position:absolute;right:136px;bottom:20px;z-index:3}.one:not(.model-only) #v3:not(:has(#v3props h3)) .onsel{display:none}
 .one:not(.model-only) .v3main{grid-template-columns:minmax(0,1fr);position:relative}.one:not(.model-only) .v3props{display:none;position:absolute;left:10px;top:10px;width:250px;height:auto;max-height:calc(100% - 20px);background:var(--surface-1);box-shadow:0 6px 18px rgba(0,0,0,.14);z-index:3}.one:not(.model-only) .v3props:has(h3){display:block}.one footer{margin-top:0}}
.tiles{display:grid;grid-template-columns:repeat(auto-fit,minmax(130px,1fr));gap:12px;margin-bottom:16px}
.tile,.card{background:var(--surface-1);border:1px solid var(--line);border-radius:10px;padding:12px 14px}
.tl{font-size:12px;color:var(--text-secondary)}.tv{font-size:26px;font-weight:600;margin:2px 0}.tn{font-size:12px;color:var(--text-secondary)}
.charts{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(520px,100%),1fr));gap:16px;margin-bottom:16px}
.wide{margin-bottom:16px}
svg text{font:12px system-ui,"Segoe UI",sans-serif}
.lbl{fill:var(--text-secondary)}.val{fill:var(--text-primary)}.inbar{fill:var(--inbar);font-weight:600}.inbar.on-light{fill:var(--inbar-0)}
.axis{stroke:var(--text-secondary);stroke-width:1}line.grid{stroke:var(--line);stroke-width:1}
.bar{fill:var(--series-1)}.bar-hi{fill:var(--series-2)}.solved{fill:var(--series-1)}.open{fill:var(--series-2)}
.ln{fill:none;stroke-width:2;stroke-linejoin:round}.ln.s-start{stroke:var(--text-secondary)}.ln.s-done{stroke:var(--done,var(--series-1))}
rect.s-start{fill:var(--text-secondary)}rect.s-done{fill:var(--done,var(--series-1))}.band{fill:var(--done,var(--series-1));opacity:.16}rect.band{opacity:.35}
.ref{stroke:var(--text-secondary);stroke-width:1;stroke-dasharray:4 4}
.cross{stroke:var(--text-secondary);stroke-width:1;opacity:0}.dot{stroke:var(--surface-1);stroke-width:2;opacity:0}
.dot.s-start{fill:var(--text-secondary)}.dot.s-done{fill:var(--done,var(--series-1))}.xh:hover .cross,.xh:hover .dot{opacity:1}
a{color:var(--series-1)}
.seg-0{fill:var(--seg-0)}.seg-1{fill:var(--seg-1)}.seg-2{fill:var(--seg-2)}
.hit{fill:transparent}.mark:hover .hit{fill:var(--line);opacity:.45}
table{border-collapse:collapse;width:100%;font-size:13px}th,td{text-align:left;padding:5px 8px;border-bottom:1px solid var(--line)}
th{color:var(--text-secondary);font-weight:600;position:sticky;top:0;background:var(--surface-1)}.n{text-align:right}
.scroll{max-height:420px;overflow:auto}.checks{color:var(--text-secondary);font-size:13px;margin:6px 0 14px}
.back{font-size:12px;color:var(--text-secondary)}.err{color:var(--err);font-weight:600}footer{color:var(--text-secondary);font-size:12px;margin-top:8px}
code{font-size:12px}
.m3{display:block;width:100%;height:auto}.m3 polygon{stroke:var(--surface-1);stroke-width:.8;stroke-linejoin:round}
.core-z{fill:var(--core-z)}.core-x{fill:var(--core-x)}.core-y{fill:var(--core-y)}.core polygon{stroke:none}
.pnl polygon.fx{filter:brightness(.86)}.pnl.dim{fill:var(--dim)}.pnl.dim polygon{stroke:var(--line)}.dim rect{fill:var(--dim);stroke:var(--text-secondary)}
.nolink{fill:var(--nolink)}.m3 a:hover polygon{stroke:var(--text-primary);stroke-width:1.5}
.v3help{position:absolute;left:10px;bottom:10px;font-size:12px}.v3help summary{min-width:0;padding:3px 24px 3px 8px;opacity:.9}
.v3help p{position:absolute;bottom:calc(100% + 6px);left:0;margin:0;width:max-content;max-width:min(440px,70vw);background:var(--surface-1);border:1px solid var(--line);border-radius:8px;padding:8px 12px;box-shadow:0 6px 18px rgba(0,0,0,.12)}
.g-blk .opts{right:auto}button:focus-visible,a:focus-visible,summary:focus-visible,input:focus-visible,select:focus-visible{outline:2px solid var(--series-1);outline-offset:1px}
button.quiet{background:var(--surface-1);color:var(--text-primary);border-color:var(--line)}button.quiet:hover{border-color:var(--text-secondary)}
.kd{display:inline-block;min-width:44px;font-size:11px;padding:1px 5px;border-radius:4px;background:var(--surface-0);border:1px solid var(--line);color:var(--text-secondary);text-align:center;white-space:nowrap}
.facts{display:grid;grid-template-columns:repeat(auto-fill,minmax(170px,1fr));gap:12px 20px;margin:10px 0 2px}.facts dt{font-size:12px;color:var(--text-secondary)}.facts dd{margin:1px 0 0;overflow-wrap:anywhere}
@media (min-width:1400px){.it2{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.1fr);gap:16px;align-items:start}}
.ln.ahead{stroke-dasharray:2 5;stroke-linecap:round}circle.end{fill:var(--surface-1);stroke:var(--done,var(--series-1));stroke-width:2}.whisk{stroke:var(--text-secondary);stroke-width:1.5}.med{stroke:var(--surface-1);stroke-width:2.5}
.card.vis svg{display:block;width:100%;height:auto}
.heat{border-collapse:separate;border-spacing:2px 1px;font-size:12px;height:100%}.heat th,.heat td{border:0;padding:0}.heat thead th{padding:0 2px 3px;text-align:center;font-weight:400;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;max-width:70px}.heat thead th.on{color:var(--text-primary);font-weight:600}
.heat tbody th{font-weight:400;white-space:nowrap;padding-right:8px;line-height:15px;width:1%;position:static}.heat tbody td{height:15px}
.hc{display:flex;align-items:center;justify-content:center;width:100%;height:100%;min-height:15px;line-height:15px;border:0;border-radius:3px;padding:0;font-size:12px;color:var(--text-primary);background:var(--surface-0)}
.hc.h0{color:var(--text-secondary)}.hc.h1{background:var(--h1);color:var(--hi1)}.hc.h2{background:var(--h2);color:var(--hi2)}.hc.h3{background:var(--h3);color:var(--hi3)}.hc.h4{background:var(--h4);color:var(--hi4)}.hc.h5{background:var(--h5);color:var(--hi5)}
.views{display:flex;gap:12px;align-items:baseline;font-size:13px;margin:0 0 4px}.views b{font-weight:600}
.v3bar{display:flex;flex-wrap:wrap;gap:8px 18px;align-items:center;margin:6px 0 4px}.grp{display:flex;gap:4px;align-items:center}
.v3bar .sl{margin-right:4px}.v3bar button{background:var(--surface-1);color:var(--text-primary);border-color:var(--line);padding:4px 9px}
.v3bar button:hover{border-color:var(--text-secondary)}.v3bar label{display:flex;gap:4px;align-items:center;margin-right:6px}
.v3main{display:grid;grid-template-columns:minmax(0,1fr) 290px;gap:12px;margin-top:6px}.v3wrap{position:relative}
#v3c{display:block;width:100%;background:var(--v3-bg);height:min(620px,72vh);border:1px solid var(--line);border-radius:8px;cursor:grab;touch-action:none}
.v3tip{position:absolute;display:none;pointer-events:none;background:var(--surface-1);color:var(--text-primary);border:1px solid var(--line);
 border-radius:6px;padding:3px 8px;font-size:12px;white-space:nowrap;box-shadow:0 4px 12px rgba(0,0,0,.12)}
.v3fallback{position:absolute;inset:0;display:flex;align-items:center;justify-content:center;color:var(--text-secondary);pointer-events:none}
.v3props{border:1px solid var(--line);border-radius:8px;padding:10px 12px;height:min(620px,72vh);box-sizing:border-box;overflow:auto;font-size:13px}
.v3props h3{margin:0;font-size:15px}.v3props table{table-layout:fixed;width:100%}.v3props th{position:static;width:45%;overflow-wrap:anywhere;vertical-align:top}.v3props td{word-break:break-all}.v3stage{font-weight:600;margin:4px 0 8px}
.bar-hi rect{fill:var(--series-2)}.nolink rect{fill:var(--nolink)}
.v3bar button.on{background:var(--text-primary);color:var(--surface-1);border-color:var(--text-primary)}
.v3bar select{background:var(--surface-1);color:var(--text-primary);border:1px solid var(--line);border-radius:6px;padding:3px 6px}
.v3legend{display:none;margin:4px 0}.v3leghead{display:inline-flex;gap:8px;align-items:center;margin-right:10px}
.v3legend button{background:var(--surface-1);color:var(--text-primary);border:1px solid var(--line);border-radius:6px;padding:2px 8px;margin:2px 4px 2px 0;font-size:12px}
.v3ent i,.v3sw{display:inline-block;width:11px;height:11px;border-radius:2px;margin-right:5px;vertical-align:-1px}
.v3legend p{display:inline;margin-left:8px}.v3ent:hover{border-color:var(--text-secondary)}
.v3label{position:absolute;display:none;transform:translate(-50%,-130%);pointer-events:none;background:var(--text-primary);color:var(--surface-1);
 border-radius:5px;padding:2px 7px;font-size:12px;font-weight:600;white-space:nowrap}
.v3meas{position:absolute;inset:0;width:100%;height:100%;pointer-events:none;overflow:hidden}.v3meas line{stroke-linecap:round}.v3meas .halo{stroke:#fff;stroke-width:5;opacity:.75}.v3meas .ml{stroke:#d6336c;stroke-width:2}.v3meas .now{stroke-dasharray:5 5}.v3meas circle{fill:#d6336c;stroke:#fff;stroke-width:1.5}
.v3meas .catch{fill:rgba(214,51,108,.18);stroke:#d6336c;stroke-width:2}.v3meas text{font:600 13px system-ui,"Segoe UI",sans-serif;fill:#a3154a;stroke:#fff;stroke-width:4px;paint-order:stroke;text-anchor:middle}
.holo .v3meas .halo{stroke:#04101c}.holo .v3meas .ml{stroke:#ff7eb0}.holo .v3meas circle{fill:#ff7eb0;stroke:#04101c}.holo .v3meas .catch{fill:rgba(255,126,176,.2);stroke:#ff7eb0}.holo .v3meas text{fill:#ffd3e4;stroke:#04101c}
.v3tools{position:absolute;top:10px;right:112px;z-index:4;pointer-events:none;display:flex;flex-direction:row-reverse;gap:8px;align-items:flex-start;font-size:13px}.v3tools section{pointer-events:auto;width:264px;box-sizing:border-box;background:var(--surface-1);border:1px solid var(--line);border-radius:10px;padding:8px 12px 10px;box-shadow:0 6px 18px rgba(0,0,0,.14)}.v3tools section[hidden]{display:none}
.v3tools header{display:flex;align-items:center;gap:6px;margin-bottom:4px}.v3tools header b{margin-right:auto}.v3tools button{background:none;color:var(--text-primary);border-color:var(--line);font-size:12px;padding:2px 8px}.v3tools button:hover{border-color:var(--text-secondary)}.v3tools .cs{margin:0;font-size:12px}
.v3cutrow{display:grid;grid-template-columns:1fr auto;gap:0 8px;margin-top:4px}.v3cutrow .cs{font-variant-numeric:tabular-nums}.dual{grid-column:1/-1;position:relative;height:20px}.dual::before,.dual::after{content:"";position:absolute;top:8px;height:4px;border-radius:2px;left:0;right:0;background:var(--line)}.dual::after{left:var(--a,0%);right:calc(100% - var(--b,100%));background:var(--series-1)}
.dual input{position:absolute;inset:0;z-index:1;width:100%;margin:0;background:none;-webkit-appearance:none;appearance:none;pointer-events:none}.dual input::-webkit-slider-runnable-track{background:none}.dual input::-moz-range-track{background:none}
.dual input::-webkit-slider-thumb{-webkit-appearance:none;pointer-events:auto;width:16px;height:16px;border-radius:50%;background:var(--series-1);border:2px solid var(--surface-1);box-shadow:0 0 0 1px var(--line);cursor:ew-resize}.dual input::-moz-range-thumb{pointer-events:auto;width:12px;height:12px;border-radius:50%;background:var(--series-1);border:2px solid var(--surface-1);cursor:ew-resize}
.v3dist{font-size:20px;font-weight:600;margin:0 0 2px;font-variant-numeric:tabular-nums}.v3tools table{margin-bottom:6px}.v3tools th,.v3tools td{padding:2px 0;border:0;position:static;background:none}.v3tools td{text-align:right;font-variant-numeric:tabular-nums}
.v3hud{display:none}.holo .v3hud:not(:empty){display:flex;align-items:center;gap:12px;position:absolute;left:18px;top:16px;pointer-events:none;color:#bfefff;font-size:12px;text-shadow:0 0 8px rgba(64,217,255,.6)}
.v3hud svg{width:92px;height:92px;filter:drop-shadow(0 0 5px rgba(64,217,255,.7))}.v3hud circle{fill:none}.v3hud .rail{stroke:rgba(64,217,255,.18);stroke-width:6}.v3hud .arc{stroke:#40d9ff;stroke-width:6;transform:rotate(-90deg);transform-origin:50px 50px;transition:stroke-dasharray .3s}
.v3hud .tick{stroke:rgba(64,217,255,.55);stroke-width:2;stroke-dasharray:1.5 4.65;transform-origin:50px 50px;animation:v3spin 24s linear infinite}@keyframes v3spin{to{transform:rotate(360deg)}}.v3hud text{fill:#e6fbff;font-size:19px;font-weight:600;text-anchor:middle}
.v3hud span{display:block;line-height:1.7}.v3hud b{color:#fff;font-variant-numeric:tabular-nums}.v3hud i{display:inline-block;width:9px;height:9px;border-radius:50%;margin-right:7px;background:var(--c);box-shadow:0 0 7px var(--c)}
.holo #v3c{border-color:#0d3550}#v3:has(.holo) .v3sw{background:#fff!important;box-shadow:0 0 0 1px var(--line)}@media (prefers-reduced-motion:reduce){:root{--still:1}.v3hud .tick{animation:none}}
.v3cube{position:absolute;right:22px;top:22px;width:64px;height:64px}
.v3cube button{position:absolute;left:0;top:0;width:64px;height:64px;box-sizing:border-box;padding:0;transform-origin:50% 50%;
 background:var(--surface-0);color:var(--text-secondary);border:1px solid var(--text-secondary);border-radius:3px;font-size:11px;font-weight:600;cursor:pointer;opacity:.92}
.v3cube button:hover{background:var(--series-1);color:#ffffff;border-color:var(--series-1)}
.v3props .v3val{background:none;border:0;padding:0;color:var(--series-1);text-align:left;cursor:pointer;font:inherit;word-break:break-all}
.v3props .v3val:hover{text-decoration:underline}
.v3pal{background:none;border:0;padding:0 0 0 4px;color:var(--text-secondary);cursor:pointer;font-size:12px;visibility:hidden}
.v3props tr:hover .v3pal{visibility:visible}.v3pal:hover{color:var(--series-1)}
.lg{display:flex;flex-wrap:wrap;gap:16px;font-size:12px;color:var(--text-secondary);margin:6px 0 4px}.lg svg{vertical-align:-1px;margin-right:6px}
#v3c{-webkit-touch-callout:none;-webkit-user-select:none;user-select:none}
@media (max-width:899px){.v3main{grid-template-columns:minmax(0,1fr)}.v3props{height:auto;max-height:320px}}
@media (max-width:759px){.viz-root{padding:12px}.facts{grid-template-columns:repeat(auto-fill,minmax(130px,1fr))}.scroll td,.scroll th{white-space:nowrap}
 .v3bar .grp{flex-wrap:wrap}.v3bar button{white-space:nowrap}.v3help summary{font-size:0;padding:4px 11px}.v3help summary::before{content:"?";font-size:15px}.v3help summary::after{content:none}
 .v3tools{left:10px;right:104px;flex-direction:column}.v3tools section{width:100%;padding:4px 10px}}
@media (pointer:coarse){button,select,summary,a.go,.reset,.ptabs a,.slicer summary,.opts label,.opts a{min-height:40px;box-sizing:border-box}summary,.ptabs a,.opts a{display:flex;align-items:center;justify-content:space-between;gap:10px}a.go,.reset{display:inline-flex;align-items:center}.ptabs a,a.go{justify-content:center}.v3bar button{min-width:40px}
 .hc,.v3cube button,.pr,.v3props .v3val,.v3pal,.dp summary,.strip .seg button,.slot select{min-height:0}input[type=checkbox],input[type=radio]{width:20px;height:20px;margin:2px 4px;vertical-align:middle}input[type=range]{height:32px}.dual,.dual input{height:32px}.dual::before,.dual::after{top:14px}
 .dual input::-webkit-slider-thumb{width:26px;height:26px}.v3props .v3val{padding:6px 0}.v3pal{visibility:visible;padding:6px}.pr{padding-top:8px;padding-bottom:8px}.strip .tile{align-content:center}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_another_program_uses_is_passed_over() {
        // a program that is not stageflow: it hangs up on everybody who asks
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = other.local_addr().unwrap().port();
        std::thread::spawn(move || other.incoming().for_each(drop));
        let p = usable_port(taken);
        assert!(p > taken && p < taken + 10, "{p} instead of {taken}");
        assert_eq!(usable_port(p), p, "a free one is taken as it is");
    }

    fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn query_pairs_become_filters_and_all_is_ignored() {
        let f = filters_from_query(&pairs(&[("block", "A"), ("level", ""), ("level", "3"), ("level", "4")]));
        assert_eq!(f.len(), 2);
        assert_eq!(f[0], Filter { column: "block".into(), values: vec!["A".into()] });
        assert_eq!(f[1].values, vec!["3".to_string(), "4".to_string()]);
        assert!(filters_from_query(&pairs(&[("block", "")])).is_empty());
    }

    #[test]
    fn slicer_ticks_every_chosen_value_and_names_them() {
        let vals = vec![("level".to_string(), vec![("3".to_string(), 5), ("4".to_string(), 2), ("5".to_string(), 1)])];
        let f = vec![Filter { column: "level".into(), values: vec!["3".into(), "4".into()] }];
        let html = slicer_form(&vals, &f, 0, Tab::Overview);
        assert_eq!(html.matches(" checked").count(), 2);
        assert!(html.contains("<summary>3, 4</summary>"));
        assert!(slicer_form(&vals, &[], 0, Tab::Overview).contains("<summary>All</summary>"));
        // on another page the form keeps the page, and Reset stays on it
        let html = slicer_form(&vals, &[], 0, Tab::Issues);
        assert!(html.contains("name=\"page\" value=\"issues\"") && html.contains("href=\"./?page=issues\""));
    }

    #[test]
    fn tabs_keep_the_filters_and_the_page_is_not_a_filter() {
        let p = pairs(&[("page", "issues"), ("block", "A"), ("level", "3")]);
        assert_eq!(Tab::from_query(&p), Tab::Issues);
        assert_eq!(Tab::from_query(&pairs(&[("page", "nonsense")])), Tab::Overview);
        assert_eq!(filters_from_query(&p).len(), 2, "page is not a column");
        assert_eq!(page_href(&p, Tab::Progress), "./?page=progress&amp;block=A&amp;level=3");
        assert_eq!(page_href(&p, Tab::Overview), "./?block=A&amp;level=3");
        assert_eq!(page_href(&pairs(&[("page", "issues")]), Tab::Overview), "./");
    }

    #[test]
    fn column_names_are_shown_as_words() {
        assert_eq!((label("member_type").as_str(), label("location.block").as_str(), label("Zone").as_str()), ("Member type", "Location block", "Zone"));
    }

    #[test]
    fn ids_are_made_safe_for_the_address() {
        assert_eq!(url_encode("BATCH-00129"), "BATCH-00129");
        assert_eq!(url_encode("a b&c"), "a%20b%26c");
    }

    #[test]
    fn item_page_names_a_missing_item() {
        let mut cfg = crate::config::test_config();
        cfg.files.as_mut().unwrap().items = "does/not/exist.csv".into();
        assert!(render_item_page(&cfg, "x", 0).contains("class=\"err\""));
    }

    #[test]
    fn page_shows_an_error_for_a_missing_file_instead_of_crashing() {
        let mut cfg = crate::config::test_config();
        cfg.files.as_mut().unwrap().items = "does/not/exist.csv".into();
        let html = render_page(&cfg, &[]);
        assert!(html.contains("class=\"err\""));
        assert!(html.contains("AI-assisted coding"));
    }
}
