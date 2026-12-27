// Milestone 12: the studio, one screen where the data and the model meet.
//
//   /studio          data pane (sources, model, links, checks) | 3D model | KPIs and charts,
//                    with a timeline along the bottom
//   /studio/frame    the state on one day as JSON: KPIs and every element's colour group
//
// The timeline is the new part: dragging it (or pressing play) asks for the frame of
// that day and the viewer recolours in place (`set_frame` in viewer/src/web.rs), so the
// camera and the selection stay. A frame is the normal analysis run on the events up to
// that day; the model itself is read once and kept (`AppState::model`).
// Power BI equivalent: a date slicer with a play axis, driving a 3D visual.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use chrono::NaiveDate;

use crate::analysis::{self, Analysis};
use crate::chart::{self, esc};
use crate::config::Config;
use crate::filter::Filter;
use crate::ifc;
use crate::table::Table;
use crate::web::{self, filters_from_query, url_encode, AppState, CSS};

type Pairs = Vec<(String, String)>;

fn day(s: &str) -> Option<NaiveDate> {
    crate::kpi::parse_date(s.trim())
}

/// The events up to and including `until`.
pub fn events_until(cfg: &Config, events: &Arc<Table>, until: NaiveDate) -> Result<Arc<Table>, String> {
    let d = events.col(&cfg.columns.date)?;
    let then = |r: &&Vec<String>| day(&r[d]).is_some_and(|x| x <= until);
    if events.rows.iter().all(|r| then(&r)) {
        return Ok(events.clone());
    }
    let mut t = Table::new(events.headers.clone());
    t.rows = events.rows.iter().filter(then).cloned().collect();
    Ok(t.into())
}

/// The first and last event dates: the timeline's ends.
pub fn date_range(cfg: &Config, events: &Table) -> Option<(NaiveDate, NaiveDate)> {
    let d = events.col(&cfg.columns.date).ok()?;
    let days: Vec<NaiveDate> = events.rows.iter().filter_map(|r| day(&r[d])).collect();
    Some((*days.iter().min()?, *days.iter().max()?))
}

/// Every element's colour group and stage, in the model's element order (the
/// order the page's viewer data has): 0 not started, 1 in progress, 2 done,
/// 3 outside the filter, 4 no item.
pub fn element_states(cfg: &Config, model: &ifc::Model, all_items: &Table, items_current: &Table) -> Result<Vec<(u8, String)>, Box<dyn Error>> {
    let m = cfg.model.as_ref().ok_or("no model")?;
    let g = all_items.col(&m.guid_column)?;
    let known: HashSet<String> = all_items.rows.iter().map(|r| m.item_key(&r[g])).collect();
    let t = items_current;
    let (tg, num, stage) = (t.col(&m.guid_column)?, t.col("current_stage_number")?, t.col("current_stage")?);
    let chosen: HashMap<String, (usize, String)> =
        t.rows.iter().map(|r| (m.item_key(&r[tg]), (r[num].parse().unwrap_or(0), r[stage].clone()))).collect();
    let done = cfg.done_number();
    let own = model.own().len();
    Ok(model
        .elements
        .iter()
        .enumerate()
        .map(|(k, e)| match chosen.get(&e.guid) {
            _ if k >= own => (3, String::new()), // the context around the model
            Some((n, st)) => (if *n == 0 { 0 } else if *n == done { 2 } else { 1 }, st.clone()),
            None if known.contains(&e.guid) => (3, "not in the filter".into()),
            None => (4, "not in the data".into()),
        })
        .collect())
}

/// The charts on the right; the timeline swaps them for each day's.
fn charts(cfg: &Config, a: &Analysis, filters: &[Filter], until: Option<NaiveDate>) -> String {
    let mut h = String::new();
    let first = cfg.breakdown_column();
    // without tables of its own to show, a project has room for a second split here
    let second = cfg.columns.filters.iter().map(String::as_str).filter(|_| cfg.tables.is_empty()).find(|c| {
        Some(*c) != first && crate::filter::distinct_values(&a.items_all, c).is_ok_and(|v| (2..=8).contains(&v.len()))
    });
    for col in [first, second].into_iter().flatten() {
        // like a slicer, this chart keeps every value: it leaves its own column's filter
        // out, so the chosen ones can be seen next to the rest and clicked off again
        let others: Vec<Filter> = filters.iter().filter(|f| f.column != col).cloned().collect();
        let chosen: Vec<String> = filters.iter().filter(|f| f.column == col).flat_map(|f| f.values.clone()).collect();
        let cats = crate::filter::apply_shared(&a.items_all, &others).map_err(Into::into).and_then(|t| analysis::stages_by(cfg, &t, col));
        if let Ok(cats) = cats {
            h += &web::card(&format!("Progress by {}", web::label(col).to_lowercase()), &format!("Share that is {}", cfg.stages.done), &chart::share_rows(col, &cats, &cfg.stage_colours(), cfg.done_number(), &chosen));
        }
    }
    // milestone 13: one card per extra table, for the filter and the day
    if !cfg.tables.is_empty() {
        if let Ok(items) = cfg.read_items() {
            h += &crate::relations::cards(&crate::relations::load_all(cfg, &items), &a.items_current, until);
        }
    }
    h
}

/// Milestone 16: how many of these items' issues were open on a day, and how many had
/// been raised by then. (A closing date after that day means it was still open.)
fn issues_on(cfg: &Config, issues: &Table, items: &Table, on: NaiveDate) -> Option<(usize, usize)> {
    let ic = cfg.issues.as_ref()?;
    let (id, o, c) = (issues.col(&cfg.columns.item_id).ok()?, issues.col(&ic.opened).ok()?, issues.col(&ic.closed).ok()?);
    let i = items.col(&cfg.columns.item_id).ok()?;
    let ids: HashSet<&str> = items.rows.iter().map(|r| r[i].as_str()).collect();
    let raised: Vec<&Vec<String>> = issues.rows.iter().filter(|r| ids.contains(r[id].as_str()) && day(&r[o]).is_some_and(|d| d <= on)).collect();
    let open = raised.iter().filter(|r| r[c].is_empty() || day(&r[c]).is_some_and(|d| d > on)).count();
    Some((open, raised.len()))
}

/// Milestone 17: the visuals on screen, drawn for their places' sizes (see visuals.rs).
fn shelf(cfg: &Config, a: &Analysis, filters: &[Filter], on: NaiveDate, asked: &str) -> serde_json::Value {
    let out: serde_json::Map<String, serde_json::Value> = crate::visuals::asked(asked)
        .into_iter()
        .filter_map(|(k, w, h)| crate::visuals::draw(cfg, a, filters, on, &k, w, h).map(|v| (k, serde_json::json!([v.note, v.html]))))
        .collect();
    out.into()
}

fn kpis(cfg: &Config, a: &Analysis, until: Option<NaiveDate>) -> Vec<(&'static str, String, String)> {
    let s = &a.summary;
    let mut k = vec![
        ("done", format!("{:.1}%", s.pct_done * 100.0), format!("{} of {} {}", s.done, s.total, cfg.stages.done)),
        ("prog", s.in_progress.to_string(), "in progress".into()),
        ("ns", s.not_started.to_string(), "not started".into()),
        ("stuck", a.stuck.len().to_string(), format!("no move for {} days", cfg.kpi.stuck_after_days)),
    ];
    if let Some(i) = &a.issues {
        let then = until.and_then(|d| issues_on(cfg, &*cfg.read_issues().ok().flatten()?, &a.items_current, d));
        let (open, total) = then.unwrap_or((i.open, i.total));
        k.push(("iss", open.to_string(), format!("open issues of {total}")));
    }
    k
}

/// GET /studio/frame?asof=YYYY-MM-DD&block=A...
pub async fn frame(State(st): State<Arc<AppState>>, Query(q): Query<Pairs>) -> Response {
    // the analysis takes a moment: not on the web server's own threads
    let out = tokio::task::spawn_blocking(move || {
        let r: Result<serde_json::Value, Box<dyn Error>> = (|| {
            let path = st.current().ok_or("no project is open")?;
            let mut cfg = Config::load(&path)?;
            let filters: Vec<Filter> = filters_from_query(&q).into_iter().filter(|f| f.column != "asof").collect();
            let events = cfg.read_events()?;
            let until = q.iter().find(|(k, _)| k == "asof").and_then(|(_, v)| day(v)).ok_or("give asof=YYYY-MM-DD")?;
            // "stuck" and the like are counted from the day shown; on the last one, from the report date
            let last = date_range(&cfg, &events).is_none_or(|(_, last)| until >= last);
            if !last {
                cfg.kpi.as_of = Some(until);
            }
            let cut = events_until(&cfg, &events, until)?;
            if cut.rows.is_empty() {
                return Err("nothing had happened yet on that day".into());
            }
            let a = analysis::run_with_events(&cfg, &filters, cut)?;
            let states = match &cfg.model {
                Some(m) => element_states(&cfg, &*m.shared()?, &*cfg.read_items()?, &a.items_current)?,
                None => vec![],
            };
            let states = viewer::pack::Frame::pack(states);
            let then = Some(until).filter(|_| !last);
            let k: serde_json::Map<String, serde_json::Value> =
                kpis(&cfg, &a, then).into_iter().map(|(id, v, sub)| (id.to_string(), serde_json::json!([v, sub]))).collect();
            Ok(serde_json::json!({ "date": until.to_string(), "kpis": k, "strip": crate::visuals::stage_strip(&cfg, &a), "charts": charts(&cfg, &a, &filters, then), "states": states,
                "attention": crate::visuals::attention(&cfg, &a), "shelf": shelf(&cfg, &a, &filters, if last { a.as_of } else { until }, q.iter().find(|(k, _)| k == "_v").map(|(_, v)| v.as_str()).unwrap_or("")) }))
        })();
        r.map_err(|e| e.to_string())
    })
    .await
    .unwrap_or_else(|_| Err("the analysis stopped".into()));
    match out {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => (axum::http::StatusCode::BAD_REQUEST, e).into_response(),
    }
}

/// GET /studio
pub async fn page(State(st): State<Arc<AppState>>, Query(q): Query<Pairs>) -> Response {
    let Some(path) = st.current() else { return Redirect::to("/projects").into_response() };
    let html = tokio::task::spawn_blocking(move || match Config::load(&path) {
        Ok(cfg) => render(&cfg, &path, &q),
        Err(e) => format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>{CSS}</style></head><body><div class=\"viz-root\"><p class=\"err\">{}</p><p><a href=\"projects\">Projects</a></p></div></body></html>", esc(&e.to_string())),
    })
    .await
    .unwrap_or_else(|_| "the page could not be made".into());
    Html(html).into_response()
}

fn render(cfg: &Config, path: &Path, q: &Pairs) -> String {
    // read before the data: a fetch that ends while the page is made still counts as new
    let version = crate::connect::VERSION.load(std::sync::atomic::Ordering::Relaxed);
    let need = crate::setup_connect::secrets_box(&cfg.missing_secrets());
    let filters = filters_from_query(q);
    let a = match analysis::run(cfg, &filters) {
        Ok(a) => a,
        // without its password there is nothing to show yet, and the error only says so again
        Err(_) if !need.is_empty() => return shell(cfg, path, "", "", &need),
        Err(e) => {
            let msg = e.to_string();
            let file = msg.contains("cannot open") && path.starts_with("configs");
            let hint = if file { "<p class=\"cs\">The examples' data is made on this computer: run <code>stageflow generate</code> (add <code>--dataset modular</code>, <code>steel</code> or <code>factory</code> for the test scenes).</p>" } else { "" };
            let reset = if filters.is_empty() { "" } else { "<p><a href=\"studio\">Reset filters</a></p>" };
            return shell(cfg, path, "", "", &format!("<section class=\"card need\"><h2>The data can't be shown</h2><p class=\"err\">{}</p>{hint}{reset}<p><a href=\"projects\">All projects</a></p></section>", esc(&msg)));
        }
    };
    let slicers = match analysis::filter_values(cfg) {
        // the dashboard's slicers, pointed at this page
        Ok(v) => web::slicer_form(&v, &filters, 0, web::Tab::Overview).replacen("action=\"./\"", "action=\"studio\"", 1).replacen("href=\"./\"", "href=\"studio\"", 1),
        Err(e) => format!("<p class=\"err\">{}</p>", esc(&e.to_string())),
    };
    let events = cfg.read_events().unwrap_or_else(|_| Arc::new(Table::new(vec![])));
    let (first, last) = date_range(cfg, &events).unwrap_or((a.as_of, a.as_of));
    let days = (last - first).num_days().max(0);

    let tiles: String = kpis(cfg, &a, None)
        .iter()
        .map(|(id, v, sub)| format!("<div class=\"kt\"><b data-k=\"{id}\">{}</b><span data-ks=\"{id}\">{}</span></div>", esc(v), esc(sub)))
        .collect();
    // the places for visuals: a shelf under the model, or the whole middle without one
    let kinds = crate::visuals::list(cfg);
    let has = |k: &str| kinds.iter().any(|v| v.0 == k);
    let first_choice: Vec<&str> = if cfg.model.is_some() { vec!["curve", "spread", "heat"] } else { vec!["curve", "heat", "spread", "items"] };
    let places: String = first_choice
        .iter()
        .map(|k| if has(k) { *k } else { "weeks" })
        .enumerate()
        .map(|(i, k)| {
            let options: String = kinds.iter().map(|(v, name)| format!("<option value=\"{v}\"{}>{}</option>", if *v == k { " selected" } else { "" }, esc(name))).collect();
            format!("<section class=\"card slot\" data-slot=\"{i}\"><select aria-label=\"What this chart shows\">{options}</select><p class=\"cs\"></p><div class=\"vis\"></div></section>")
        })
        .collect();
    let model = if cfg.model.is_some() {
        format!("{}<div class=\"shelf\" id=\"shelf\">{places}</div>", web::viewer_card(cfg, &a.items_current, None, None))
    } else {
        format!("<div class=\"shelf all\" id=\"shelf\">{places}</div>")
    };
    let timeline = format!(
        "<div class=\"tl card\"><button type=\"button\" id=\"tlplay\">Play</button><b id=\"tld\">{last}</b>\
         <button type=\"button\" class=\"quiet\" id=\"tlprev\" aria-label=\"One day back\" title=\"One day back\">&#8249;</button>\
         <button type=\"button\" class=\"quiet\" id=\"tlnext\" aria-label=\"One day on\" title=\"One day on\">&#8250;</button>\
         <span class=\"cs\">{first}</span><input type=\"range\" id=\"tlr\" min=\"0\" max=\"{days}\" value=\"{days}\" step=\"1\" aria-label=\"Day\">\
         <span class=\"cs\">{last}</span><label class=\"cs\">Speed <select id=\"tlspeed\"><option value=\"1\">slow</option><option value=\"2\" selected>normal</option><option value=\"5\">fast</option></select></label></div>\
         <p id=\"stuerr\" class=\"toast\" role=\"status\" hidden></p>\
         <script type=\"module\">{js}</script>",
        js = STUDIO_JS
            .replace("__FIRST__", &first.to_string())
            .replace("__MODEL__", if cfg.model.is_some() { "true" } else { "false" })
            // the showcase's data never changes, so there is nothing to ask for
            .replace("__LIVE__", if crate::showcase::on() { "false" } else { "true" })
            .replace("__VERSION__", &version.to_string())
            .replace("__SINCE__", web::SINCE_LAST_MODEL)
            .replace("__STAGES__", &serde_json::to_string(&cfg.stage_colours()).unwrap_or("[]".into()).replace("</", "<\\/")),
    );
    let body = format!(
        "{slim}{strip}<div class=\"stu\" id=\"stu\" style=\"--done:{done}\"><aside class=\"dp\" aria-label=\"Data\">{data}</aside><main class=\"mc{all}\">{model}</main><aside class=\"rc\" id=\"stucharts\" aria-label=\"Charts\">{charts}</aside></div>{timeline}",
        slim = need.replacen("card need", "card need slim", 1).replacen("<h2>This project needs a password or key</h2>", "<b>To fetch new rows, this project needs a password or key</b>", 1),
        done = cfg.stage_colour(&cfg.stages.done),
        strip = format!(
            "<section class=\"strip\" id=\"strip\" aria-label=\"Stages\"><div class=\"seg\" role=\"group\" aria-label=\"What the tiles count\">\
             <button type=\"button\" data-mode=\"now\" aria-pressed=\"true\" title=\"Items that are at the stage now\">Now</button>\
             <button type=\"button\" data-mode=\"far\" aria-pressed=\"false\" title=\"Items that got to the stage or further\">Reached</button></div><div class=\"tiles\">{}</div></section>",
            crate::visuals::stage_strip(cfg, &a)
        ),
        all = if cfg.model.is_some() { "" } else { " nomodel" },
        data = data_pane(cfg, path, &a),
        charts = charts(cfg, &a, &filters, None),
    );
    shell(cfg, path, &format!("<div class=\"kts top5\">{tiles}</div>"), &slicers, &body)
}

fn shell(cfg: &Config, path: &Path, tiles: &str, slicers: &str, body: &str) -> String {
    // the other projects, one click away (like a report's file menu)
    let (examples, mine) = crate::setup::list();
    let link = |l: &crate::setup::Listed| {
        let on = if l.config == path { " class=\"on\"" } else { "" };
        format!("<a{on} href=\"open?config={}\">{} <span class=\"cs\">{}</span></a>", url_encode(&l.config.to_string_lossy()), esc(&l.name), esc(&l.file))
    };
    let mut menu = String::new();
    for (title, list) in [("Your projects", &mine), ("Examples", &examples)] {
        let ready: String = list.iter().filter(|l| l.config.is_file()).map(link).collect();
        if !ready.is_empty() {
            menu += &format!("<span class=\"cs\">{title}</span>{ready}");
        }
    }
    // milestone 18: this project's other pages (panels | brackets), as tabs
    let tabs: String = cfg
        .pages
        .iter()
        .map(|p| {
            let file = path.parent().map(|d| d.join(&p.config)).unwrap_or(p.config.clone());
            let on = if file.file_name() == path.file_name() { " class=\"on\" aria-current=\"page\"" } else { "" };
            format!("<a{on} href=\"open?config={}\">{}</a>", url_encode(&file.to_string_lossy()), esc(&p.name))
        })
        .collect();
    let tabs = if tabs.is_empty() { tabs } else { format!("<nav class=\"ptabs\" aria-label=\"Pages\">{tabs}</nav>") };
    let panes = if slicers.is_empty() {
        ""
    } else {
        "<button type=\"button\" class=\"quiet\" data-pane=\"nd\" aria-pressed=\"true\">Data</button><button type=\"button\" class=\"quiet\" data-pane=\"nc\" aria-pressed=\"true\">Progress</button><button type=\"button\" class=\"quiet\" data-pane=\"nb\" aria-pressed=\"true\">Charts</button>"
    };
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{t} · stageflow studio</title><style>{CSS}{STUDIO_CSS}</style></head><body><div class=\"viz-root studio\">\
         <header class=\"sbar\"><details class=\"proj\"><summary><h1>{t}</h1></summary><nav class=\"opts\">{menu}<a class=\"all\" href=\"projects\">{all}</a></nav></details>{tabs}{tiles}</header>\
         <div class=\"fbar\">{slicers}<span class=\"tools\">{panes}{three}<a class=\"reset\" href=\"./\">Report pages</a></span></div>{body}\
         <footer>stageflow · built in Rust with AI-assisted coding · {foot}</footer></div></body></html>",
        foot = crate::showcase::footer(),
        all = if crate::showcase::on() { "About this idea" } else { "All projects and new ones…" },
        three = if cfg.model.is_some() && !slicers.is_empty() { "<a class=\"reset three\" href=\"#3d\">3D model</a>" } else { "" },
        t = esc(&cfg.name)
    )
}

pub(crate) fn kind_of(p: &Path) -> &'static str {
    match crate::table::split_sheet(p).0.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("csv") => "CSV",
        Some("xlsx" | "xlsm" | "xls" | "xlsb" | "ods") => "Excel",
        Some("ifc") => "IFC",
        Some("glb" | "gltf") => "glTF",
        Some("db" | "sqlite") => "SQLite",
        _ => "file",
    }
}

/// A connection's kind and where it points (never its secrets).
fn conn_place(cfg: &Config, name: &str) -> (&'static str, String) {
    match cfg.connections.get(name) {
        Some(c) => (c.kind_label(), format!("{name}: {}", c.place())),
        None => ("?", name.to_string()),
    }
}

/// Milestone 14: how old a connection query's copy is, and the last error.
fn copy_line(cfg: &Config, c: &str, q: &str) -> String {
    let Some(conn) = cfg.connections.get(c) else { return String::new() };
    let every = conn.refresh().as_secs() / 60;
    match crate::connect::status(&cfg.cache, c, conn, q) {
        Some(s) if s.error.is_some() => format!("<p class=\"age bad\">{}</p>", if s.fetched > 0 { format!("not reached · rows from {}", crate::connect::when(s.fetched)) } else { "could not be read".into() }),
        Some(s) if s.busy => format!("<p class=\"age\">fetched {} · fetching again…</p>", crate::connect::when(s.fetched)),
        Some(s) => format!("<p class=\"age\">fetched {} · every {every} min</p>", crate::connect::when(s.fetched)),
        None => String::new(),
    }
}

/// POST /studio/refresh: fetch every connection query again, then show the studio
/// as it was (the page it came from holds the filters).
pub async fn refresh(State(st): State<Arc<AppState>>, headers: axum::http::HeaderMap) -> Response {
    if let Some(path) = st.current() {
        let _ = tokio::task::spawn_blocking(move || Config::load(&path).map(|c| c.refresh(true)).ok()).await;
    }
    let filters = headers.get(axum::http::header::REFERER).and_then(|v| v.to_str().ok()).and_then(|r| r.split_once("/studio?")).map(|(_, q)| format!("?{q}")).unwrap_or_default();
    Redirect::to(&format!("/studio{filters}")).into_response()
}

/// GET /studio/version: goes up when a fetch brings new rows, or a file of the project
/// is saved again. On the second line, what happened (milestone 23).
pub async fn version(State(st): State<Arc<AppState>>) -> String {
    let v = crate::connect::VERSION.load(std::sync::atomic::Ordering::Relaxed);
    format!("{v}\n{}", st.current().map(|p| crate::watch::news(&crate::config::cache_dir(&p))).unwrap_or_default())
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()
}

/// Milestone 23: the watched folder, the model taken from it and what that one changed.
fn folder_lines(w: &crate::watch::Watched) -> String {
    let folder = w.folder.display().to_string();
    let mut h = match &w.state.current {
        Some(t) => {
            let mut h = format!("<p class=\"age\" title=\"{}\">{} · from the watched folder, {}</p>", esc(&folder), esc(&t.file.name), crate::connect::when(t.at));
            if let Some(b) = &t.before {
                let more = |n: usize| if n > 8 { format!(" and {} more", n - 8) } else { String::new() };
                let gone = if t.gone.is_empty() { String::new() } else { format!("<p class=\"cs\">Gone: {}{}</p>", esc(&t.gone.iter().take(8).cloned().collect::<Vec<_>>().join(", ")), more(t.gone.len())) };
                let show = if t.new.len() + t.changed.len() > 0 { "<button type=\"button\" class=\"quiet\" id=\"showchanges\">Show in 3D</button>" } else { "" };
                h += &format!("<details class=\"src chg\" open><summary>{}</summary><p class=\"cs\">Compared with {}</p>{gone}{show}</details>", esc(&t.changes()), esc(b));
            }
            h
        }
        None => format!("<p class=\"age rep\">Waiting for a model: save an IFC or glTF file into {}</p>", esc(&folder)),
    };
    if let Some(p) = w.state.problem() {
        h += &format!("<div class=\"lk warn\">{}</div>", esc(&p));
    }
    if !w.folder.is_dir() {
        h += &format!("<div class=\"lk warn\">The watched folder can't be opened: {}</div>", esc(&folder));
    }
    h
}

/// The left pane: where the data comes from, how the tables link, and the checks.
/// What is fine takes one line; what is not is spelled out.
/// Power BI equivalent: the Data pane and the Model view.
fn data_pane(cfg: &Config, path: &Path, a: &Analysis) -> String {
    let items = cfg.read_items().ok();
    let events = cfg.read_events().ok();
    let issues = cfg.read_issues().ok().flatten();
    let src = |what: &str, place: String, kind: &str, t: Option<&Arc<Table>>, conn: Option<(&str, &str)>| {
        let (rows, cols) = t.map(|t| (t.rows.len(), t.headers.join(", "))).unwrap_or((0, String::new()));
        format!(
            "<details class=\"src\"><summary><span class=\"kd\">{kind}</span><span class=\"nm\">{w}</span><span class=\"cs\">{rows}</span></summary><p class=\"cs\">{f}</p><p class=\"cols\">{c}</p></details>{age}",
            w = esc(what),
            f = esc(&place),
            c = esc(&cols),
            age = conn.map(|(c, q)| copy_line(cfg, c, q)).unwrap_or_default(),
        )
    };
    let mut h = String::from("<h2>Data <span class=\"cs\">rows</span></h2>");
    // the three main tables: from [from], a [source] or a file
    let main = [
        ("Items", items.as_ref(), &cfg.from.items),
        ("Stage history", events.as_ref(), &cfg.from.events),
        ("Issues", issues.as_ref(), &cfg.from.issues),
    ];
    for (k, (what, table, from)) in main.into_iter().enumerate() {
        if let Some(q) = from {
            let (kind, place) = conn_place(cfg, &q.connection);
            h += &src(what, format!("{place} · {}", q.query), kind, table, Some((&q.connection, &q.query)));
        } else if let Some(f) = &cfg.files {
            let file = [Some(&f.items), Some(&f.events), f.issues.as_ref()][k];
            if let Some(f) = file {
                h += &src(what, f.display().to_string(), kind_of(f), table, None);
            }
        } else if let Some(s) = &cfg.source {
            let query = [Some(&s.items), Some(&s.events), s.issues.as_ref()][k];
            if let Some(q) = query {
                let (kind, place) = match (&s.sqlite, &s.connection) {
                    (Some(db), _) => ("SQLite", file_name(db)),
                    (_, Some(c)) => conn_place(cfg, c),
                    _ => ("?", String::new()),
                };
                h += &src(what, format!("{place} · {q}"), kind, table, s.connection.as_ref().map(|c| (c.as_str(), q.as_str())));
            }
        }
    }
    let extra = items.as_ref().map(|it| crate::relations::load_all(cfg, it)).unwrap_or_default();
    for (x, lt) in cfg.tables.iter().zip(&extra) {
        let q = x.query.as_deref().unwrap_or("");
        let (kind, place) = match (&x.file, &x.sqlite, &x.connection) {
            (Some(f), _, _) => (kind_of(f), f.display().to_string()),
            (_, Some(db), _) => ("SQLite", format!("{} · {q}", file_name(db))),
            (_, _, Some(c)) => {
                let (k, p) = conn_place(cfg, c);
                (k, format!("{p} · {q}"))
            }
            _ => ("?", String::new()),
        };
        h += &src(&x.name, place, kind, lt.as_ref().ok().map(|l| &l.table), x.connection.as_deref().map(|c| (c, q)));
    }
    let model = cfg.model.as_ref().map(|m| m.shared());
    if let Some(m) = &cfg.model {
        let n = model.as_ref().and_then(|r| r.as_ref().ok()).map(|m| m.own().len()).unwrap_or(0);
        h += &format!(
            "<details class=\"src\"><summary><span class=\"kd\">{}</span><span class=\"nm\">3D model</span><span class=\"cs\">{n}</span></summary><p class=\"cs\">{}</p></details>",
            kind_of(&m.file),
            esc(&if cfg.watched.as_ref().is_some_and(|w| w.state.current.is_some()) { file_name(&m.file) } else { m.file.display().to_string() })
        );
    }
    h += &cfg.watched.as_ref().map(folder_lines).unwrap_or_default();
    // why a source could not be read: once, however many tables come from it
    let mut errors: Vec<String> = Vec::new();
    for (_, c, q) in cfg.connection_queries() {
        if let Some(e) = cfg.connections.get(&c).and_then(|conn| crate::connect::status(&cfg.cache, &c, conn, &q)).and_then(|s| s.error) {
            // a missing password has its own box at the top of the page
            let asked = cfg.connections.get(&c).is_some_and(|conn| !conn.missing_secrets().is_empty());
            let e = format!("{c}: {e}");
            if !asked && !errors.contains(&e) {
                errors.push(e);
            }
        }
    }
    for e in &errors {
        h += &format!("<div class=\"lk warn\">{}</div>", esc(e));
    }
    if !cfg.connection_queries().is_empty() {
        h += "<form method=\"post\" action=\"/studio/refresh\" id=\"refresh\"><button type=\"submit\" class=\"quiet\">Refresh now</button></form>";
    }

    // links: how many rows of each table find their item (the relationships)
    let mut links: Vec<(bool, String)> = Vec::new();
    let ids: HashSet<String> = items
        .as_ref()
        .and_then(|t| t.col(&cfg.columns.item_id).ok().map(|c| t.rows.iter().map(|r| r[c].clone()).collect()))
        .unwrap_or_default();
    for (label, t) in [("Stage history", events.as_ref()), ("Issues", issues.as_ref())] {
        let Some(t) = t else { continue };
        let Ok(c) = t.col(&cfg.columns.item_id) else { continue };
        let ok = t.rows.iter().filter(|r| ids.contains(&r[c])).count();
        links.push((ok == t.rows.len(), format!("{label} → Items: {ok} of {} rows", t.rows.len())));
    }
    if let (Some(m), Some(it)) = (&cfg.model, items.as_ref()) {
        match model.as_ref() {
            Some(Ok(model)) => {
                if let Ok(g) = it.col(&m.guid_column) {
                    let guids: HashSet<&str> = model.own().iter().map(|e| e.guid.as_str()).collect();
                    let ok = it.rows.iter().filter(|r| guids.contains(m.item_key(&r[g]).as_str())).count();
                    links.push((ok == it.rows.len(), format!("Items → 3D model by {}: {ok} of {}", m.guid_column, it.rows.len())));
                }
            }
            Some(Err(e)) => links.push((false, e.to_string())),
            None => {}
        }
    }
    for lt in &extra {
        links.push(match lt {
            Ok(l) => match &l.link {
                Some(k) => {
                    let kind = if k.per_item { "per item" } else { "many items share a value" };
                    (k.matched == k.rows, format!("{} → Items by {} = {}: {} of {} rows, {kind}", l.name, k.key, k.items_column, k.matched, k.rows))
                }
                None => (false, format!("{}: no column matches the items", l.name)),
            },
            Err(e) => (false, e.clone()),
        });
    }
    h += "<h2>Links</h2>";
    h += &diagram(cfg, &extra);
    let good: Vec<&String> = links.iter().filter(|l| l.0).map(|l| &l.1).collect();
    for (_, text) in links.iter().filter(|l| !l.0) {
        h += &format!("<div class=\"lk warn\">{}</div>", esc(text));
    }
    if !good.is_empty() {
        let list: String = good.iter().map(|g| format!("<li>{}</li>", esc(g))).collect();
        let all = if good.len() == links.len() { "All rows find their item".to_string() } else { format!("{} links are complete", good.len()) };
        h += &format!("<details class=\"src fine\"><summary>{all}</summary><ul class=\"cols\">{list}</ul></details>");
    }

    let p = &a.problems;
    if !p.is_empty() {
        h += "<h2>Check the data</h2>";
        for (n, what) in [
            (p.unknown_stage_rows, "rows have a stage that is not in the stage order"),
            (p.bad_date_rows, "rows have a date that can't be read"),
            (p.unknown_item_ids, "item IDs have a history but are not in the items"),
        ] {
            if n > 0 {
                h += &format!("<div class=\"lk warn\">{n} {what}</div>");
            }
        }
    }
    let setup = path
        .parent()
        .and_then(|d| d.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| crate::setup::valid_slug(s))
        .map(|s| format!("<p><a class=\"reset\" href=\"/setup?p={}\">Change the data</a></p>", url_encode(&s)))
        .unwrap_or_default();
    h += &format!("<p class=\"age rep\">Report date {} · {} events</p>", a.as_of, a.all_events);
    if cfg.model.is_none() && cfg.watched.is_none() {
        h += "<p class=\"age rep\">No 3D model: add an IFC or glTF file in the project's setup to see the progress on it.</p>";
    }
    h + &setup + &format!("<div id=\"stuatt\">{}</div>", crate::visuals::attention(cfg, a))
}

/// A small model view: the items in the middle of their tables and the model,
/// one line per link. Power BI equivalent: the Model view.
fn diagram(cfg: &Config, extra: &[Result<crate::relations::Loaded, String>]) -> String {
    let mut boxes: Vec<(String, bool)> = vec![("Stage history".into(), true)];
    if cfg.has_issues() {
        boxes.push(("Issues".into(), true));
    }
    for lt in extra.iter().flatten() {
        boxes.push((lt.name.clone(), lt.link.is_some()));
    }
    if cfg.model.is_some() {
        boxes.push(("3D model".into(), true));
    }
    let row = 30.0;
    let h = (boxes.len() as f64 * row).max(row) + 6.0;
    let mid = h / 2.0;
    let mut svg = format!("<svg class=\"dg\" viewBox=\"0 0 216 {h}\" role=\"img\" aria-label=\"How the tables link to the items\">");
    for (i, (name, linked)) in boxes.iter().enumerate() {
        let y = 3.0 + i as f64 * row;
        let dash = if *linked { "" } else { " stroke-dasharray=\"3 3\"" };
        svg += &format!(
            "<line x1=\"70\" y1=\"{mid}\" x2=\"112\" y2=\"{}\" class=\"dgl\"{dash}/><rect x=\"112\" y=\"{y}\" width=\"100\" height=\"24\" rx=\"5\" class=\"dgb\"/>\
             <text x=\"118\" y=\"{}\" class=\"dgt\">{}</text>",
            y + 12.0,
            y + 16.0,
            esc(&name.chars().take(16).collect::<String>())
        );
    }
    svg += &format!("<rect x=\"4\" y=\"{}\" width=\"66\" height=\"26\" rx=\"5\" class=\"dgb main\"/><text x=\"14\" y=\"{}\" class=\"dgt\">Items</text></svg>", mid - 13.0, mid + 4.0);
    svg
}

/// The studio's script. Everything goes through one request, the frame of a day and
/// a filter: moving the timeline, ticking a slicer and clicking a bar all ask for it,
/// then the numbers, the charts and the model's colours change in place, so the
/// camera and the selection stay. Requests never overlap: a new one waits for the
/// last, and a day dragged past meanwhile is skipped. Without the script the
/// slicers still work, as a form.
const STUDIO_JS: &str = r##"
const $ = s => document.querySelector(s), $$ = s => [...document.querySelectorAll(s)];
const first = new Date("__FIRST__T00:00:00Z"), hasModel = __MODEL__;
const root = $(".studio"), stu = $("#stu"), form = $(".slicers"), charts = $("#stucharts");
root.classList.add("js");

// milestones 14 and 23: new rows or a new model. A page nobody is using shows them by
// itself; one in use offers it, so the camera and the selection aren't lost under the mouse.
{
  let used = Date.now();
  for (const e of ["pointermove", "pointerdown", "wheel", "keydown"]) addEventListener(e, () => { used = Date.now(); }, { passive: true, capture: true });
  const note = (text, act) => {
    const b = $("#newdata") || root.appendChild(document.createElement("button"));
    b.id = "newdata"; b.type = "button"; b.className = "newdata"; b.setAttribute("role", "status"); b.textContent = text; b.onclick = act;
  };
  const again = what => { sessionStorage.setItem("stageflow.news", what); location.reload(); };
  const check = async () => {
    const [v, what] = (await (await fetch("studio/version")).text()).split("\n");
    if (v === "__VERSION__") return;
    const said = what || "New data arrived";
    if (Date.now() - used > 15000 && !timer) again(said); else note(said + " · Show it", () => again(said));
  };
  const quiet = () => check().catch(() => {});
  if (__LIVE__) setInterval(quiet, 4000);
  const told = sessionStorage.getItem("stageflow.news");
  if (told) { sessionStorage.removeItem("stageflow.news"); note("Updated: " + told, () => $("#newdata").remove()); 
    // gone after a while, counted from when somebody can see it
    const fade = () => setTimeout(() => { if ($("#newdata")?.textContent.startsWith("Updated")) $("#newdata").remove(); }, 12000);
    if (document.hidden) document.addEventListener("visibilitychange", fade, { once: true }); else fade();
  }
  $("#showchanges")?.addEventListener("click", () => { const s = $("#v3colour"); if ([...s.options].some(o => o.value === "__SINCE__")) { s.value = "__SINCE__"; s.dispatchEvent(new Event("change", { bubbles: true })); } });
  $("#refresh")?.addEventListener("submit", e => { const b = e.target.querySelector("button"); b.disabled = true; b.textContent = "Fetching…"; });
}

const r = $("#tlr"), out = $("#tld"), err = $("#stuerr"), play = $("#tlplay");
const say = t => { err.textContent = t; err.hidden = !t; };
let viewer = null, busy = false, want = null, timer = null;
// the stages picked in the strip (by place in STAGES, 0 = not started), and what its tiles count
const STAGES = __STAGES__; let picks = new Set(), mode = "now";
// the stages those stand for: "reached" means that stage or any after it
const shown = () => picks.size === 0 ? null : mode === "far" ? STAGES.map(s => s[0]).slice(Math.min(...picks)) : [...picks].map(i => STAGES[i][0]);
if (hasModel) import("/viewer/viewer.js").then(m => {
  viewer = m;
  // the hologram is a taste: once chosen it stays, on every project
  $$("[data-cmd=shaded],[data-cmd=wire],[data-cmd=xray],[data-cmd=holo]").forEach(b => b.addEventListener("click", () => localStorage.setItem("stageflow.look", b.dataset.cmd)));
  if (localStorage.getItem("stageflow.look") === "holo") { const t = setInterval(() => { try { if (viewer.press("holo")) clearInterval(t); } catch { /* not loaded yet */ } }, 100); }
});
const dayOf = i => new Date(first.getTime() + i * 86400000).toISOString().slice(0, 10);
const filters = () => { const q = new URLSearchParams(); for (const [k, v] of new FormData(form)) if (v) q.append(k, v); return q; };

// the visuals on screen and the room each has: "curve:380x170,heat:380x170"
const wanted = () => $$(".slot").filter(s => s.offsetWidth > 0).map(s => { const v = s.querySelector(".vis"); return s.querySelector("select").value + ":" + Math.floor(v.clientWidth) + "x" + Math.floor(v.clientHeight); }).join(",");
function markStage() {
  const names = shown();
  $$("#strip .tile").forEach(t => {
    const on = picks.has(+t.dataset.n);
    t.classList.toggle("on", on); t.classList.toggle("off", names !== null && !on);
    t.setAttribute("aria-pressed", on);
  });
  $$(".its tr[data-item]").forEach(t => { t.hidden = names !== null && !names.includes(t.dataset.at); });
  $$(".hc[data-stage]").forEach(c => c.classList.toggle("on", mode === "now" && picks.size > 0 && names.includes(c.dataset.stage) && $$(".slicer input:checked").some(b => b.name === c.dataset.col && b.value === c.dataset.val)));
}
async function show(i) {
  want = i; if (busy) return; busy = true;
  while (want !== null) {
    const d = dayOf(want); want = null; out.textContent = d;
    try {
      const q = filters(); q.append("asof", d); q.append("_v", wanted());
      const res = await fetch("studio/frame?" + q);
      if (!res.ok) { say(await res.text()); continue; }
      say("");
      const f = await res.json();
      for (const [k, [v, sub]] of Object.entries(f.kpis)) {
        const a = $('[data-k="' + k + '"]'), b = $('[data-ks="' + k + '"]');
        if (a) a.textContent = v; if (b) b.textContent = sub;
      }
      charts.innerHTML = f.charts; $("#strip .tiles").innerHTML = f.strip; $("#stuatt").innerHTML = f.attention;
      $$(".slot").forEach(s => {
        const v = f.shelf[s.querySelector("select").value], vis = s.querySelector(".vis"), old = vis.querySelector(".scroll")?.scrollTop;
        const p = s.querySelector("p"); p.textContent = p.title = v ? v[0] : ""; vis.innerHTML = v ? v[1] : "";
        if (old) { const n = vis.querySelector(".scroll"); if (n) n.scrollTop = old; }
      });
      markStage();
      if (viewer && f.states.of.length) viewer.set_frame(JSON.stringify(f.states));
    } catch (e) { say("The studio got no answer: is stageflow still running? (" + e.message + ")"); }
  }
  busy = false;
}

// ---- slicers: each tick applies at once
function filtered() {
  $$(".slicer").forEach(s => {
    const on = [...s.querySelectorAll("input[type=checkbox]:checked")].map(c => c.value);
    s.querySelector("summary").textContent = on.length === 0 ? "All" : on.length > 2 ? on.length + " chosen" : on.join(", ");
    s.classList.toggle("on", on.length > 0);
  });
  const q = filters().toString();
  history.replaceState(null, "", "studio" + (q ? "?" + q : "") + location.hash);
  form.querySelector(".reset").classList.toggle("off", !q);
  show(+r.value);
}
form.addEventListener("change", filtered);
form.addEventListener("submit", e => { e.preventDefault(); filtered(); });
form.querySelector(".reset").addEventListener("click", e => { e.preventDefault(); $$(".slicer input[type=checkbox]").forEach(c => { c.checked = false; }); filtered(); });
form.querySelector(".reset").classList.toggle("off", !filters().toString());
$$(".slicer").forEach(s => {
  s.classList.toggle("on", !!s.querySelector("input:checked"));
  const rows = [...s.querySelectorAll(".opts label")];
  if (rows.length > 12) {
    // a long list gets a box to find a value in
    const f = document.createElement("input"); f.type = "search"; f.placeholder = "Find…"; f.className = "find";
    f.addEventListener("input", e => { e.stopPropagation(); const t = f.value.toLowerCase(); rows.forEach(l => { l.hidden = !l.textContent.toLowerCase().includes(t); }); });
    f.addEventListener("change", e => e.stopPropagation());
    f.addEventListener("keydown", e => { if (e.key === "Enter") e.preventDefault(); });
    s.querySelector(".opts").prepend(f);
  }
});
// one drop-down open at a time; a click elsewhere or Esc closes it
const drops = ".slicer details, .proj, .g-blk, .v3help";
document.addEventListener("click", e => $$(drops).forEach(d => { if (d.open && !d.contains(e.target)) d.open = false; }));
document.addEventListener("keydown", e => { if (e.key === "Escape") $$(drops).forEach(d => { d.open = false; }); });

// ---- the charts act on the rest: a stage leaves its elements solid, a bar filters, a row
// selects its element, and a cell of the stage table does the first two at once
const tick = (col, val, on) => {
  const all = $$(".slicer input[type=checkbox]").filter(c => c.name === col), box = all.find(c => c.value === val);
  if (!box) return false;
  if (on === undefined) box.checked = !box.checked; else all.forEach(c => { c.checked = on && c === box; });
  filtered(); return true;
};
const pickStages = p => {
  picks = p; markStage(); const names = shown();
  if (viewer) viewer.show_stages(names === null ? "" : JSON.stringify({ stages: names, paint: mode === "far" ? STAGES[Math.min(...picks)][1] : null }));
};
$$("#strip [data-mode]").forEach(b => b.addEventListener("click", () => {
  mode = b.dataset.mode; $("#strip").classList.toggle("far", mode === "far");
  $$("#strip [data-mode]").forEach(x => x.setAttribute("aria-pressed", x === b));
  // "reached" counts from one stage on; not started is no stage to reach
  const keep = [...picks].filter(i => mode === "now" || i > 0); pickStages(new Set(mode === "far" ? keep.slice(0, 1) : keep));
}));
document.addEventListener("click", e => {
  const t = e.target, st = t.closest(".st"), bar = t.closest(".pr[data-col]"), cell = t.closest(".hc[data-stage]"), row = t.closest("[data-item]");
  if (cell) {
    const again = cell.classList.contains("on");
    if (mode === "far") $("#strip [data-mode=now]").click();
    tick(cell.dataset.col, cell.dataset.val, !again); pickStages(again ? new Set() : new Set([STAGES.findIndex(s => s[0] === cell.dataset.stage)]));
  } else if (st) {
    // like a report's chart: a click picks one, Ctrl adds more, the same again clears
    const n = +st.dataset.n, had = picks.has(n);
    if (e.ctrlKey && mode === "now") { const p = new Set(picks); had ? p.delete(n) : p.add(n); pickStages(p); }
    else pickStages(had && picks.size === 1 ? new Set() : new Set([n]));
  }
  else if (bar) tick(bar.dataset.col, bar.dataset.val);
  else if (row && viewer && !e.ctrlKey && !(t.closest("a") && t.closest(".its"))) {
    // a filter or a stage may be hiding it as a ghost; it is shown all the same
    if (viewer.select_item(row.dataset.item)) e.preventDefault();
  }
});
$("#v3 [data-cmd=show]")?.addEventListener("click", () => { picks = new Set(); markStage(); });
markStage();

// ---- the shelf: each place remembers its visual, and is drawn again for a new size
const picked = (() => { try { return JSON.parse(localStorage.getItem("stageflow.shelf")) || {}; } catch { return {}; } })(), where = hasModel ? "m" : "n";
$$(".slot").forEach(s => {
  const sel = s.querySelector("select"), k = where + s.dataset.slot;
  if ([...sel.options].some(o => o.value === picked[k])) sel.value = picked[k];
  sel.addEventListener("change", () => { picked[k] = sel.value; try { localStorage.setItem("stageflow.shelf", JSON.stringify(picked)); } catch {} show(+r.value); });
});
let sized = "", later = null;
new ResizeObserver(() => { clearTimeout(later); later = setTimeout(() => { const w = wanted(); if (w !== sized) { sized = w; show(+r.value); } }, 120); }).observe($("#shelf"));

// ---- the panes can be put away to give the model the room
const low = hasModel && innerWidth > 1099 && innerHeight < 840, small = low ? ["nb"] : []; // a low window: the model first
const paneKey = low ? "stageflow.panes.low" : "stageflow.panes"; // the choice is kept for each kind of window
const kept = (() => { try { return JSON.parse(localStorage.getItem(paneKey)) || small; } catch { return small; } })();
$$("[data-pane]").forEach(b => {
  const c = b.dataset.pane;
  const set = off => { stu.classList.toggle(c, off); b.setAttribute("aria-pressed", !off); };
  set(kept.includes(c));
  b.addEventListener("click", () => {
    set(!stu.classList.contains(c));
    try { localStorage.setItem(paneKey, JSON.stringify(["nd", "nc", "nb"].filter(x => stu.classList.contains(x)))); } catch {}
  });
});
const canvas = $("#v3c");
if (canvas) new ResizeObserver(() => window.dispatchEvent(new Event("resize"))).observe(canvas);

// ---- the timeline
r.addEventListener("input", () => { stop(); show(+r.value); });
function stop() { clearInterval(timer); timer = null; play.textContent = "Play"; if (viewer) viewer.set_playing(false); }
const go = d => { stop(); r.value = Math.max(0, Math.min(+r.max, +r.value + d)); show(+r.value); };
$("#tlprev").addEventListener("click", () => go(-1));
$("#tlnext").addEventListener("click", () => go(1));
play.addEventListener("click", () => {
  if (timer) return stop();
  if (+r.value >= +r.max) r.value = 0;
  play.textContent = "Pause"; if (viewer) viewer.set_playing(true);
  timer = setInterval(() => {
    if (busy) return;
    // the whole time takes about 50, 25 or 10 seconds, but never less than a day a step
    const step = Math.max(1, Math.round(+r.max * $("#tlspeed").value / 400));
    const v = Math.min(+r.max, +r.value + step); r.value = v; show(v);
    if (v >= +r.max) stop();
  }, 125);
});
"##;

const STUDIO_CSS: &str = r#"
.studio{max-width:none;padding:8px 12px}
.sbar{display:flex;align-items:center;gap:8px 16px;margin-bottom:8px;flex-wrap:wrap}.sbar h1{font-size:18px;display:inline}
.proj{margin-right:auto}.proj>summary{max-width:none;border-color:transparent;background:none;padding:4px 26px 4px 4px}.proj>summary::after{top:7px}.proj>summary:hover{border-color:var(--line)}
.proj .opts{max-height:70vh;display:flex;flex-direction:column;padding:8px;min-width:300px;z-index:12}.proj .opts a{padding:5px 8px;border-radius:5px;color:var(--text-primary);text-decoration:none}
.proj .opts a:hover{background:var(--surface-0)}.proj .opts a.on{font-weight:600}.proj .opts>.cs{padding:4px 8px 0;margin:0;font-size:12px}.proj .opts .all{border-top:1px solid var(--line);margin-top:6px;border-radius:0;color:var(--series-1)}
.fbar{display:flex;gap:8px 12px;align-items:center;margin-bottom:8px;flex-wrap:wrap}.fbar .slicers{margin:0;gap:8px 12px;align-items:center}.fbar .slicer{flex-direction:row;align-items:center;gap:6px}
.fbar summary{min-width:60px}.slicer.on summary{border-color:var(--series-1)}.slicers .reset{order:9}.slicers .reset.off{display:none}.js .slicers button[type=submit]{display:none}
.tools{margin-left:auto;display:flex;gap:6px}.tools button{padding:5px 10px}.tools button[aria-pressed=false]{color:var(--text-secondary);background:var(--surface-0);border-style:dashed}
.opts .find{width:100%;box-sizing:border-box;font:inherit;padding:4px 8px;margin-bottom:4px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);color:var(--text-primary)}.opts label[hidden]{display:none}
.studio{--g:12px;--cp:12px 14px}
.strip{display:flex;gap:10px;align-items:stretch;margin-bottom:10px}.strip .seg{display:flex;flex-direction:column;gap:3px;flex:none}
.strip .seg button{flex:1;background:var(--surface-1);color:var(--text-secondary);border-color:var(--line);font-size:12px;padding:1px 10px}.strip .seg button[aria-pressed=true]{background:var(--text-primary);border-color:var(--text-primary);color:var(--surface-1)}
.strip .tiles{flex:1;display:grid;grid-template-columns:none;grid-auto-flow:column;grid-auto-columns:minmax(0,1fr);gap:6px;margin:0}
.strip .tile{display:grid;grid-template-columns:auto 1fr;gap:0 8px;align-items:baseline;text-align:left;background:var(--c);color:var(--i);border:2px solid transparent;border-radius:9px;padding:5px 10px;min-width:0;transition:opacity .15s}
.strip .tn{grid-column:1/-1;font-size:12px;color:inherit;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.strip .tile b{font-size:19px;line-height:1.2;font-variant-numeric:tabular-nums}.strip .tile span:not(.tn){font-size:12px;opacity:.92}
.strip .tile:hover{box-shadow:0 2px 8px rgba(0,0,0,.22)}.strip .tile.off{background:color-mix(in srgb,var(--c) 26%,var(--surface-1));color:var(--text-secondary)}.strip .tile.on{border-color:var(--text-primary);box-shadow:inset 0 0 0 2px var(--surface-1)}
.strip:not(.far) .far,.strip.far .now{display:none}.strip.far .tile.zero{visibility:hidden}
.ptabs{display:flex;gap:2px;background:var(--surface-0);border:1px solid var(--line);border-radius:8px;padding:2px;margin-right:auto}.ptabs a{padding:4px 14px;border-radius:6px;text-decoration:none;color:var(--text-secondary)}.ptabs a.on{background:var(--surface-1);color:var(--text-primary);font-weight:600;box-shadow:0 1px 3px rgba(0,0,0,.12)}.proj:has(+.ptabs){margin-right:8px}
.stu{display:grid;grid-template-columns:var(--l) minmax(0,1fr) var(--r);gap:var(--g);--l:244px;--r:320px}
.stu.nd{--l:0px;margin-left:calc(-1*var(--g))}.stu.nc{--r:0px;margin-right:calc(-1*var(--g))}.stu.nd .dp,.stu.nc .rc{visibility:hidden;overflow:hidden;padding:0;border:0}.stu.nb .shelf:not(.all){display:none}
.mc{display:flex;flex-direction:column;gap:var(--g);min-width:0}
.shelf{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:var(--g);flex:none}.slot{display:flex;flex-direction:column;min-width:0;padding:var(--cp)!important}
.slot select{font:inherit;font-weight:600;font-size:14px;color:var(--text-primary);background:none;border:1px solid transparent;border-radius:6px;padding:1px 2px;margin:-2px 0 0 -4px;max-width:100%;align-self:flex-start;cursor:pointer}.slot select:hover{border-color:var(--line)}.slot select option{font-weight:400;background:var(--surface-1)}
.slot p.cs{margin:0 0 6px;font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-height:17px}.slot .vis{height:164px;min-height:0;overflow:hidden}.vis .scroll{height:100%;max-height:none}.vis svg{display:block}
.shelf.all{flex:1;grid-template-columns:repeat(2,minmax(0,1fr));grid-template-rows:repeat(2,minmax(0,1fr));min-height:0}.shelf.all .slot{min-height:0}.shelf.all .slot .vis{flex:1;height:auto}
.its th{white-space:nowrap}.its td{white-space:nowrap}.its tr[data-item]{cursor:pointer}.its tbody tr:hover{background:var(--surface-0)}
.att{list-style:none;margin:2px -6px 0;padding:0}.att a{display:grid;grid-template-columns:auto 1fr auto;gap:8px;padding:4px 6px;border-radius:5px;text-decoration:none;color:var(--text-primary);font-size:13px;align-items:baseline}.att a:hover{background:var(--surface-0)}.att b{font-weight:600}.att .cs{margin:0;font-size:12px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
#stuatt{margin-top:6px;border-top:1px solid var(--line);padding-top:8px}#stuatt h2{margin:0 0 2px}
.hc[data-stage]:not(:disabled){cursor:pointer}.hc:disabled{cursor:default}.hc[data-stage]:not(:disabled):hover{box-shadow:0 0 0 2px var(--text-secondary)}.hc.on{box-shadow:0 0 0 2px var(--series-2)}
.dp,.rc{display:flex;flex-direction:column;gap:var(--g);min-width:0}.dp>*,.rc>*{flex:none}
.dp{background:var(--surface-1);border:1px solid var(--line);border-radius:10px;padding:var(--cp);gap:5px}
.dp h2{font-size:12px;color:var(--text-secondary);font-weight:600;margin:8px 0 0;display:flex;justify-content:space-between}.dp h2:first-child{margin-top:0}.dp h2 .cs{margin:0;font-weight:400}
.src{font-size:13px}.src summary{display:flex;gap:7px;align-items:center;min-width:0;max-width:none;border:0;padding:2px 0;background:none;white-space:normal}.src summary::after{content:none}
.src .nm{flex:1;min-width:0;overflow-wrap:anywhere}.src summary .cs{margin:0;font-variant-numeric:tabular-nums}.src summary:hover .nm,.fine summary:hover{text-decoration:underline}
.src>.cs,.src .cols{font-size:12px;overflow-wrap:anywhere;margin:2px 0 4px;color:var(--text-secondary)}.src ul.cols{padding-left:16px}.fine summary{color:var(--text-secondary);font-size:12px}.src.fine summary{display:block}.fine summary::before{content:"\2713";margin-right:7px}
.age{font-size:11px;color:var(--text-secondary);margin:-4px 0 2px}.src+.age:not(.rep){margin-left:51px}.age.rep{margin:4px 0}.age.bad{color:var(--err)}.dp form{margin:2px 0}.dp form button{font-size:12px;padding:3px 9px}
.lk{font-size:12px;padding:5px 8px;border-radius:6px;border:1px solid var(--line);overflow-wrap:anywhere}.lk.warn{border-color:var(--err);color:var(--err)}
.newdata{border:0;font:inherit;cursor:pointer;position:fixed;top:12px;left:50%;transform:translateX(-50%);background:var(--series-1);color:#fff;padding:8px 14px;border-radius:6px;text-decoration:none;z-index:9;box-shadow:0 6px 18px rgba(0,0,0,.2)}
.toast{position:fixed;bottom:74px;left:50%;transform:translateX(-50%);margin:0;background:var(--surface-1);border:1px solid var(--err);color:var(--err);padding:8px 14px;border-radius:6px;z-index:9;max-width:70vw}
.need.slim{display:flex;flex-wrap:wrap;gap:4px 14px;align-items:center;max-width:none;margin:0 0 8px;padding:6px 12px;border-color:var(--series-2)}.need.slim form{margin:0}.need.slim .cs{margin:0;flex:1;min-width:300px}
.need{max-width:760px;margin:24px auto}.need form{display:flex;gap:8px;align-items:center;margin:8px 0}.need input{font:inherit;padding:5px 8px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);color:var(--text-primary)}
.dg{width:100%;margin-top:4px}.dgl{stroke:var(--text-secondary);stroke-width:1}.dgb{fill:var(--surface-1);stroke:var(--line)}.dgb.main{stroke:var(--series-1);stroke-width:1.5}
.dgt{font-size:11px;fill:var(--text-primary)}.xt .kts{margin:6px 0}.xt svg{display:block}.xt>.cs{margin:4px 0 0}
.kts{display:grid;grid-template-columns:repeat(auto-fit,minmax(84px,1fr));gap:6px}
.kt{background:var(--surface-1);border:1px solid var(--line);border-radius:8px;padding:5px 9px;display:flex;flex-direction:column}
.kt b{font-size:18px;font-weight:600;line-height:1.25;font-variant-numeric:tabular-nums}.kt span{font-size:11px;color:var(--text-secondary)}
.top5{display:flex;flex-wrap:wrap}.top5 .kt{min-width:92px;padding:3px 11px}.top5 .kt:first-child{border-color:var(--series-1)}
.rc .card{padding:var(--cp)}.rc .stn{white-space:normal;line-height:1.2;font-size:11px}.rc .card>.cs{margin:0 0 6px;font-size:12px}.rc .stages{grid-template-columns:repeat(auto-fill,minmax(88px,1fr));gap:6px}
.prs{display:grid;grid-template-columns:minmax(0,auto) minmax(80px,1fr) auto;row-gap:1px}.srs{grid-template-columns:minmax(0,auto) minmax(60px,1fr) auto auto;margin-top:6px}
.pr{display:grid;grid-column:1/-1;grid-template-columns:subgrid;column-gap:10px;align-items:center;background:none;border:1px solid transparent;color:var(--text-primary);padding:4px 6px;margin:0 -6px;font-size:13px;text-align:left}.pr:hover{background:var(--surface-0)}.pr.on{border-color:var(--series-1)}
.prt{height:10px;border-radius:5px;background:var(--surface-0);overflow:hidden;display:block}.prt i{display:block;height:100%;border-radius:5px}.prt .seg-0{background:var(--seg-0)}.prt .seg-1{background:var(--seg-1)}.prt .seg-2{background:var(--seg-2)}.pr .cs{margin:0;font-size:12px;min-width:30px}.pr b{font-weight:600}
.prn{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.prb{display:flex;gap:2px;height:12px}.prb i{border-radius:2px;min-width:2px}.prb .seg-0{background:var(--seg-0)}.prb .seg-1{background:var(--seg-1)}.prb .seg-2{background:var(--seg-2)}.prv{text-align:right;font-variant-numeric:tabular-nums}
.mc>#v3{margin:0;padding:10px 12px}.mc .slot{margin:0}.studio #v3>h2,.studio #v3>.cs,.studio #v3key{display:none!important}.studio .v3bar{margin:0 0 4px;gap:6px 16px}.studio .v3bar button,.studio .v3bar select{font-size:13px;padding:3px 8px}
.studio .v3bar .side,.studio .v3bar .g-view .sl,.studio .g-sel .sl{display:none}.studio #v3{position:relative}.studio .g-sel{position:absolute;right:22px;bottom:20px;z-index:3}.studio #v3:not(:has(#v3props h3)) .onsel{display:none}.studio #v3cut{width:90px}.studio #v3cutv{margin:0;font-size:12px}.g-blk>summary{min-width:0;padding:3px 24px 3px 8px;font-size:13px}.studio #v3key .lg{margin:2px 0 4px}
.studio .v3main{grid-template-columns:minmax(0,1fr);position:relative;margin-top:2px}
.studio .v3props{display:none;position:absolute;left:10px;top:10px;width:270px;height:auto;max-height:calc(100% - 20px);background:var(--surface-1);box-shadow:0 6px 18px rgba(0,0,0,.14);z-index:3}.studio .v3props:has(h3){display:block}
.tl.card{display:flex;align-items:center;gap:8px;margin-top:8px;padding:7px 12px;position:sticky;bottom:0}.tl button{min-width:58px}.tl .quiet{min-width:30px;font-size:16px;line-height:1;padding:4px 8px}
.tl input[type=range]{flex:1;min-width:120px}.tl b{min-width:86px;font-size:15px;font-variant-numeric:tabular-nums;color:var(--text-primary)}.tl .cs{margin:0;white-space:nowrap}.tl select{font:inherit;background:var(--surface-1);color:var(--text-primary);border:1px solid var(--line);border-radius:6px;padding:2px 4px}
.studio footer{font-size:11px;margin-top:5px}
@media (min-width:1100px) and (min-height:560px){
 .studio{height:100vh;box-sizing:border-box;display:flex;flex-direction:column;overflow:hidden}.sbar,.fbar,.strip,.tl,.studio footer,.need{flex:none}
 .stu{flex:1;min-height:0;grid-template-rows:minmax(0,1fr)}.dp,.rc{overflow:auto;scrollbar-width:thin}.mc{min-height:0}.tl.card{margin-top:var(--g)}
 .studio #v3{flex:1;min-height:0;box-sizing:border-box;display:flex;flex-direction:column}.studio .v3main{flex:1;min-height:0}.studio .v3wrap{min-height:0}.studio #v3c{height:100%}}
@media (min-width:1700px) and (min-height:800px){.studio{--g:16px;--cp:14px 16px;padding:12px 16px}.stu{--l:272px;--r:376px}.sbar{margin-bottom:10px}.fbar{margin-bottom:12px}.slot .vis{height:194px}.kt b{font-size:20px}.kt span{font-size:12px}.top5 .kt{padding:4px 14px;min-width:104px}.sbar h1{font-size:20px}}
@media (min-width:1700px) and (min-height:1000px){.slot .vis{height:230px}}
@media (min-width:1100px) and (max-height:839px){.mc{overflow:auto;scrollbar-width:thin}.studio .mc:not(.nomodel) #v3{flex:1 0 340px}}
@media (max-width:1480px){.shelf:not(.all){grid-template-columns:repeat(2,minmax(0,1fr))}.shelf:not(.all) .slot:nth-child(3){display:none}}
@media (max-width:1099px){.strip .tiles{grid-auto-flow:row;grid-template-columns:repeat(auto-fill,minmax(96px,1fr))}.stu,.stu.nc,.stu.nd{grid-template-columns:220px minmax(0,1fr);margin:0}.stu.nd{grid-template-columns:minmax(0,1fr)}.stu.nd .dp,.stu.nc .rc{display:none}.rc{grid-column:1 / -1}.shelf.all{grid-template-rows:none}.shelf.all .slot .vis{height:220px;flex:none}}
@media (max-width:759px){.shelf,.shelf.all{grid-template-columns:minmax(0,1fr)!important}.shelf:not(.all) .slot:nth-child(3){display:flex}.stu,.stu.nd,.stu.nc{grid-template-columns:minmax(0,1fr)}.mc{order:-1}.tl.card{flex-wrap:wrap}.tl label{display:none}.studio #v3c{height:56vh}.studio .v3props{width:auto;right:104px;max-height:38%}
 .proj .opts,.g-blk .opts{min-width:0;width:max-content;max-width:calc(100vw - 48px);box-sizing:border-box}
 .top5{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));width:100%}.top5 .kt:first-child{grid-column:1/-1}.ptabs{width:100%}.ptabs a{flex:1;text-align:center}
 .fbar>*,.fbar .slicers{width:100%}.fbar .slicers{display:grid;grid-template-columns:repeat(2,minmax(0,1fr))}.fbar .slicer{flex-direction:column;align-items:stretch;gap:2px;min-width:0}.fbar summary{max-width:none}
 .fbar .slicer .opts{min-width:100%;box-sizing:border-box;max-width:calc(100vw - 48px)}.fbar .slicer:nth-of-type(2n) .opts{left:auto;right:0}.tools{margin:0;flex-wrap:wrap}.tools button{flex:1 1 auto;white-space:nowrap}
 .studio #v3:not(.full) .g-sel{right:22px;bottom:68px;flex-wrap:nowrap}.studio .v3bar .grp{flex-wrap:wrap}.v3bar button{white-space:nowrap}.need.slim .cs{min-width:0}.toast{max-width:90vw}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issues_replay_as_they_stood_on_a_day() {
        let mut cfg = crate::config::test_config();
        cfg.issues = Some(crate::config::IssueColumns { category: "k".into(), opened: "o".into(), closed: "c".into(), item_id: None, date_format: None });
        let mut t = Table::new(["id", "k", "o", "c"].map(String::from).to_vec());
        for r in [["1", "x", "2026-03-01", "2026-03-05"], ["1", "x", "2026-03-04", ""], ["9", "x", "2026-03-01", ""]] {
            t.rows.push(r.map(String::from).to_vec());
        }
        let mut items = Table::new(vec!["id".into()]);
        items.rows = vec![vec!["1".into()]];
        let on = |d: &str| issues_on(&cfg, &t, &items, day(d).unwrap());
        assert_eq!(on("2026-02-28"), Some((0, 0)));
        assert_eq!(on("2026-03-04"), Some((2, 2)), "one more was closed only the next day; item 9 is not in the filter");
        assert_eq!(on("2026-03-05"), Some((1, 2)));
    }

    #[test]
    fn the_timeline_keeps_the_events_up_to_a_day_and_knows_its_ends() {
        let cfg = crate::config::test_config();
        let mut ev = Table::new(vec!["id".into(), "stage".into(), "date".into()]);
        ev.rows = vec![
            vec!["1".into(), "A".into(), "2026-03-01".into()],
            vec!["1".into(), "B".into(), "2026-03-09".into()],
            vec!["2".into(), "A".into(), "bad".into()],
        ];
        let ev = Arc::new(ev);
        let cut = events_until(&cfg, &ev, day("2026-03-05").unwrap()).unwrap();
        assert_eq!(cut.rows.len(), 1);
        assert_eq!(date_range(&cfg, &ev), Some((day("2026-03-01").unwrap(), day("2026-03-09").unwrap())));
    }
}
