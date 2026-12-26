// Milestone 11: the "Get data" pages, served by `stageflow serve` next to the dashboard.
//
//   /projects        the start page: the examples and your own projects
//   /setup           1. files: upload them, or give a path on this computer
//   /setup/columns   2. which column is what (guessed, with a preview)
//   /setup/stages    3. the stage order (guessed from the dates) and which stage is "done"
//   /setup/model     4. the 3D model's link column, a summary, and Finish
//
// Each step saves to projects/<name>/setup.json; Finish writes projects/<name>/project.toml
// (a normal config) and opens its dashboard. The pages are plain HTML forms: no
// JavaScript, so every step can be bookmarked and the back button works.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Form, Multipart, Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};

use crate::chart::esc;
use crate::config::Config;
use crate::setup::{self, Draft};
use crate::table::Table;
use crate::web::{url_encode, AppState, CSS};

const DATA_EXT: &[&str] = &["csv", "xlsx", "xlsm", "xls", "xlsb", "ods"];
pub(crate) const MODEL_EXT: &[&str] = &["ifc", "glb", "gltf"];

pub(crate) type Pairs = Vec<(String, String)>;

pub(crate) fn get<'a>(q: &'a Pairs, k: &str) -> &'a str {
    q.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str()).unwrap_or("")
}

pub(crate) fn shell(title: &str, step: usize, body: &str) -> Html<String> {
    let steps = ["Data", "Columns", "Stages", "Model and finish"];
    let nav = if step == 0 {
        String::new()
    } else {
        let mut s = String::from("<ol class=\"steps\">");
        for (i, n) in steps.iter().enumerate() {
            let cls = match (i + 1).cmp(&step) {
                std::cmp::Ordering::Less => "was",
                std::cmp::Ordering::Equal => "now",
                _ => "",
            };
            s += &format!("<li class=\"{cls}\">{}. {n}</li>", i + 1);
        }
        s + "</ol>"
    };
    Html(format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{t} · stageflow</title><style>{CSS}{SETUP_CSS}</style></head><body><div class=\"viz-root setup\">\
         <header><a class=\"back\" href=\"/projects\">Projects</a><h1>{t}</h1></header>{nav}{body}\
         <footer>stageflow · built in Rust with AI-assisted coding · your data is read by this computer only and never passed on</footer></div></body></html>",
        t = esc(title)
    ))
}

pub(crate) fn err_box(msg: &str) -> String {
    if msg.is_empty() { String::new() } else { format!("<p class=\"err box\">{}</p>", esc(msg)) }
}

pub(crate) fn back_to(path: &str, slug: &str, err: &str) -> Response {
    Redirect::to(&format!("{path}?p={}&err={}", url_encode(slug), url_encode(err))).into_response()
}

fn select(name: &str, options: &[String], chosen: &str, none: Option<&str>) -> String {
    let mut s = format!("<select name=\"{name}\">");
    if let Some(label) = none {
        s += &format!("<option value=\"\"{}>{}</option>", if chosen.is_empty() { " selected" } else { "" }, esc(label));
    }
    for o in options {
        let sel = if o == chosen { " selected" } else { "" };
        s += &format!("<option value=\"{v}\"{sel}>{v}</option>", v = esc(o));
    }
    s + "</select>"
}

fn date_select(name: &str, chosen: Option<&str>) -> String {
    let mut s = format!("<select name=\"{name}\">");
    for (f, example) in setup::DATE_FORMATS {
        let sel = if Some(*f) == chosen { " selected" } else { "" };
        s += &format!("<option value=\"{}\"{sel}>like {}</option>", esc(f), esc(example));
    }
    s + "</select>"
}

/// The first rows of a file, so the column names mean something.
fn preview(t: &Table) -> String {
    let mut s = String::from("<div class=\"pv\"><table><thead><tr>");
    for h in &t.headers {
        s += &format!("<th>{}</th>", esc(h));
    }
    s += "</tr></thead><tbody>";
    for r in t.rows.iter().take(5) {
        s += "<tr>";
        for v in r {
            s += &format!("<td>{}</td>", esc(v));
        }
        s += "</tr>";
    }
    s + &format!("</tbody></table></div><p class=\"cs\">{} rows, {} columns; the first 5 are shown.</p>", t.rows.len(), t.headers.len())
}

fn short(p: &str) -> String {
    Path::new(p).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

// ------------------------------------------------------------------ start page

/// GET /projects
pub async fn projects(State(st): State<Arc<AppState>>) -> Html<String> {
    let current = st.current();
    let (examples, mine) = setup::list();
    let row = |l: &setup::Listed| {
        let open = format!("/open?config={}", url_encode(&l.config.to_string_lossy()));
        let now = current.as_deref() == Some(l.config.as_path());
        let edit = l.slug.as_ref().map(|s| format!(" <a class=\"reset\" href=\"/setup?p={}\">Change setup</a>", url_encode(s))).unwrap_or_default();
        let ready = l.config.is_file();
        let main = if ready {
            format!("<a class=\"go\" href=\"{open}\">Open</a>")
        } else {
            "<span class=\"cs\">setup not finished</span>".to_string()
        };
        format!(
            "<li{}><span class=\"pn\"><b>{}</b><span class=\"cs\">{}</span></span><span class=\"kds\">{}</span><span class=\"acts\">{main}{edit}{}</span></li>",
            if now { " class=\"cur\"" } else { "" },
            esc(&l.name),
            esc(&l.file),
            l.kinds.iter().map(|k| format!("<span class=\"kd\">{k}</span>")).collect::<String>(),
            if now { "<span class=\"tag\">open now</span>" } else { "" }
        )
    };
    let mut body = String::from("<p class=\"sub\">Open a project, or make one from your own data: files, a database or an API, with a 3D model if you have one.</p>");
    body += "<section class=\"psec\"><h2>Your projects</h2><ul class=\"pgrid\">";
    for l in &mine {
        body += &row(l);
    }
    body += "<li class=\"new\"><a href=\"/setup\"><b>New project</b><span class=\"cs\">From files, a database or an API. Kept in the projects folder.</span></a></li>\
             <li class=\"new\"><a href=\"/view\"><b>View a model</b><span class=\"cs\">Just look at an IFC or glTF file in 3D. No other data needed; nothing is saved.</span></a></li></ul></section>\
             <section class=\"psec\"><h2>Examples <span class=\"cs\">made-up data to try things on</span></h2><ul class=\"pgrid\">";
    for l in &examples {
        body += &row(l);
    }
    body += "</ul></section>";
    shell("stageflow projects", 0, &body)
}

/// GET /open?config=... : switch the dashboard to a listed project.
pub async fn open(State(st): State<Arc<AppState>>, Query(q): Query<Pairs>) -> Response {
    let want = PathBuf::from(get(&q, "config"));
    let (examples, mine) = setup::list();
    // only a project from the list can be opened, never any path someone puts in the address
    if !examples.iter().chain(mine.iter()).any(|l| l.config == want && l.config.is_file()) {
        return Redirect::to("/projects").into_response();
    }
    if let Err(e) = Config::load(&want) {
        return shell("Cannot open the project", 0, &format!("{}<p><a href=\"/projects\">Back to the projects</a></p>", err_box(&e.to_string()))).into_response();
    }
    // a model that came into its watched folder meanwhile is shown at once
    let p = want.clone();
    let _ = tokio::task::spawn_blocking(move || crate::watch::check(&p)).await;
    st.set_current(want);
    Redirect::to("/studio").into_response()
}

// ------------------------------------------------------------------ 1. files

/// The files of the made-up office (`generate --dataset office`), to learn the steps with.
const PRACTICE: [(&str, &str); 4] =
    [("items", "output/office/panels.csv"), ("events", "output/office/panel_steps.csv"), ("issues", "output/office/issues.csv"), ("model", "output/office/model.ifc")];

fn practice_ready() -> bool {
    PRACTICE.iter().all(|(_, p)| std::path::Path::new(p).is_file())
}

/// GET /setup?p=slug, or /setup?practice=1
pub async fn files_page(Query(q): Query<Pairs>) -> Html<String> {
    let slug = get(&q, "p");
    let d = if setup::valid_slug(slug) { setup::load_draft(slug).unwrap_or_default() } else { Draft::default() };
    let editing = setup::valid_slug(slug);
    // milestone 25: "Fill in the practice files" puts the made-up office's files in the boxes
    let practice = !editing && !get(&q, "practice").is_empty() && practice_ready();
    let fill = |key: &str| PRACTICE.iter().find(|x| practice && x.0 == key).map(|x| x.1).unwrap_or("");
    let role = |key: &str, label: &str, help: &str, now: Option<&str>, ext: &[&str], optional: bool| {
        // milestone 16: or a table, a query or an API path from a connection
        let from = d.from.get(key);
        let conn = if d.conns.is_empty() || key == "model" {
            String::new()
        } else {
            let names: Vec<String> = d.conns.keys().cloned().collect();
            format!(
                "<div class=\"fl\">or from a connection<div class=\"row3\">{}<input type=\"text\" name=\"{key}_query\" list=\"alltables\" value=\"{}\" placeholder=\"a table, SELECT …, or /path\"></div></div>",
                select(&format!("{key}_conn"), &names, from.map(|f| f.connection.as_str()).unwrap_or(""), Some("choose…")),
                esc(from.map(|f| f.query.as_str()).unwrap_or(""))
            )
        };
        let accept: Vec<String> = ext.iter().map(|e| format!(".{e}")).collect();
        let current = match now {
            Some(p) if !p.is_empty() => {
                let remove = if optional {
                    format!(" <label class=\"cs\"><input type=\"checkbox\" name=\"remove_{key}\" value=\"1\"> remove</label>")
                } else {
                    String::new()
                };
                format!("<p class=\"now\">Now: <code>{}</code>{remove}</p>", esc(p))
            }
            _ => String::new(),
        };
        format!(
            "<fieldset class=\"card\"><legend>{label}{opt}</legend><p class=\"cs\">{help}</p>{current}\
             <label class=\"fl\">Upload <input type=\"file\" name=\"{key}\" accept=\"{acc}\"></label>\
             <label class=\"fl\">or a path on this computer <input type=\"text\" name=\"{key}_path\" value=\"{path}\" placeholder=\"C:\\folder\\file.{e0}\"></label>{conn}{folder}</fieldset>",
            path = fill(key),
            folder = if key == "model" {
                "<label class=\"fl\">or a folder to watch <input type=\"text\" name=\"model_folder\" placeholder=\"C:\\folder\"></label>\
                 <p class=\"cs\">Save the model into this folder from Revit, Tekla, Rhino or any other design tool. Each time you do, the dashboard takes the new one and shows what changed.</p>"
            } else {
                ""
            },
            opt = if optional { " <span class=\"cs\">(optional)</span>" } else { "" },
            acc = accept.join(","),
            e0 = ext[0],
        )
    };
    let body = format!(
        "{err}{hint}<form method=\"post\" action=\"/setup\" enctype=\"multipart/form-data\" class=\"wiz\">\
         <input type=\"hidden\" name=\"p\" value=\"{p}\">\
         <label class=\"fl\">Project name <input type=\"text\" name=\"name\" required value=\"{name}\" placeholder=\"e.g. Hall 3 orders\"></label>\
         {conns}<div class=\"grid2\">{items}{events}{issues}{model}</div>{tables}\
         <p class=\"cs\">CSV (comma, semicolon or tab) or Excel, with the column names in the first row. If one workbook holds several tables, \
         give it in each box; you pick the sheets in the next step. An uploaded file is copied into \
         <code>projects\\&lt;name&gt;\\data</code> on this computer; a path is read where it is, and nothing is copied. \
         Either way the files never leave this computer.</p>\
         <button type=\"submit\">Next: columns</button></form>",
        err = err_box(get(&q, "err")),
        hint = if editing || !practice_ready() {
            ""
        } else if practice {
            "<p class=\"sub\">The boxes below hold the files of a made-up office building. Click <b>Next: columns</b> at the bottom, then check each step.</p>"
        } else {
            "<p class=\"sub\">First time here? <a href=\"/setup?practice=1\">Fill in the practice files</a> and go through the four steps with made-up data.</p>"
        },
        p = esc(if editing { slug } else { "" }),
        conns = crate::setup_connect::list_card(slug, &d),
        name = esc(if practice { "My first project" } else { &d.name }),
        items = role("items", "Items", "One row per thing you track (a unit, an order, a batch), with an ID and the columns to filter by.", d.place("items").as_deref(), DATA_EXT, false),
        events = role("events", "Stage history", "One row each time an item reached a stage: the item's ID, the stage and the date.", d.place("events").as_deref(), DATA_EXT, false),
        issues = role("issues", "Issues", "Problems per item: the item's ID, a category, the date raised and the date solved (empty while open).", d.place("issues").as_deref(), DATA_EXT, true),
        model = role("model", "3D model", "An IFC (.ifc) or glTF (.glb, .gltf) model whose elements are the items.", d.model_folder.as_deref().or(d.model.as_deref()), MODEL_EXT, true),
        tables = more_tables(&d),
    );
    shell(if editing { "Change the data" } else { "New project" }, 1, &body)
}

/// Milestone 13: any number of other tables (QC checks, daily output, deliveries).
/// Each is linked to the items by matching values; nothing to choose here.
fn more_tables(d: &Draft) -> String {
    let mut list: String = d.tables.iter().map(|t| format!("<li>{}</li>", esc(&short(t)))).collect();
    for (name, f) in &d.conn_tables {
        list += &format!("<li>{} <span class=\"cs\">({}: {})</span></li>", esc(name), esc(&f.connection), esc(&f.query));
    }
    let conn = if d.conns.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = d.conns.keys().cloned().collect();
        format!(
            "<div class=\"fl\">or one from a connection<div class=\"row3\">{}<input type=\"text\" name=\"tables_query\" list=\"alltables\" placeholder=\"a table, SELECT …, or /path\">\
             <input type=\"text\" name=\"tables_name\" placeholder=\"its name, e.g. Deliveries\"></div></div>",
            select("tables_conn", &names, "", Some("choose…"))
        )
    };
    let current = if list.is_empty() {
        String::new()
    } else {
        format!("<ul class=\"cs\">{list}</ul><label class=\"chk\"><input type=\"checkbox\" name=\"remove_tables\" value=\"1\"> Remove these</label>")
    };
    format!(
        "<fieldset class=\"card\"><legend>More tables <span class=\"cs\">(optional)</span></legend>\
         <p class=\"cs\">Other data about the same items: quality checks, daily output, deliveries, costs. Each table is linked to the items \
         by the column whose values match theirs (an ID, a mark, a zone), found for you; its numbers are added up per item, per filter and per day.</p>\
         {current}<label class=\"fl\">Upload <input type=\"file\" name=\"tables\" multiple accept=\".csv,.xlsx,.xls,.xlsm,.ods\"></label>\
         <label class=\"fl\">or paths on this computer, one per line <textarea name=\"tables_path\" rows=\"2\"></textarea></label>{conn}</fieldset>"
    )
}

fn clean_name(f: &str) -> String {
    let base = Path::new(f).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let s: String = base.chars().map(|c| if c.is_alphanumeric() || "._- ".contains(c) { c } else { '_' }).collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() { "file".into() } else { s }
}

pub(crate) fn ext_ok(p: &str, allowed: &[&str]) -> bool {
    crate::table::split_sheet(Path::new(p)).0.extension().and_then(|e| e.to_str()).is_some_and(|e| allowed.contains(&e.to_ascii_lowercase().as_str()))
}

/// Move an uploaded file into the project's data folder and give its path. A newer
/// file replaces the one of the same name, unless another box reads that one and
/// it is a different file: then this one gets its box's name in front.
fn keep_upload(tmp: &Path, data: &Path, role: &str, others: &[String]) -> Result<String, String> {
    fs::create_dir_all(data).map_err(|e| e.to_string())?;
    let name = tmp.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let mut dest = data.join(&name);
    let taken = dest.is_file() && others.iter().any(|o| crate::table::split_sheet(Path::new(o)).0 == dest);
    if taken && fs::read(&dest).ok() != fs::read(tmp).ok() {
        dest = data.join(format!("{role}-{name}"));
    }
    fs::rename(tmp, &dest).or_else(|_| fs::copy(tmp, &dest).map(|_| ())).map_err(|e| format!("{name}: {e}"))?;
    Ok(dest.to_string_lossy().replace('\\', "/"))
}

/// POST /setup (the files form)
pub async fn files_post(mut form: Multipart) -> Response {
    let incoming = Path::new(setup::PROJECTS).join("_incoming").join(format!("{}", std::process::id() as u128 * 1_000_000_007 + nanos()));
    let mut text: Vec<(String, String)> = Vec::new();
    let mut uploads: Vec<(String, PathBuf)> = Vec::new(); // role, saved file
    let result: Result<(), String> = async {
        while let Some(mut field) = form.next_field().await.map_err(|e| format!("the upload stopped: {e}"))? {
            let name = field.name().unwrap_or("").to_string();
            match field.file_name().map(str::to_string) {
                Some(f) if !f.is_empty() => {
                    // a folder each: two boxes may be given files of the same name
                    let dir = incoming.join(uploads.len().to_string());
                    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    let path = dir.join(clean_name(&f));
                    let mut out = fs::File::create(&path).map_err(|e| e.to_string())?;
                    let mut size = 0u64;
                    while let Some(chunk) = field.chunk().await.map_err(|e| format!("the upload stopped: {e}"))? {
                        size += chunk.len() as u64;
                        out.write_all(&chunk).map_err(|e| e.to_string())?;
                    }
                    if size > 0 {
                        uploads.push((name, path));
                    }
                }
                Some(_) => {} // an empty file box
                None => text.push((name, field.text().await.map_err(|e| e.to_string())?)),
            }
        }
        Ok(())
    }
    .await;
    let name = get(&text, "name").trim().to_string();
    let given = get(&text, "p").to_string();
    let slug = if setup::valid_slug(&given) { given } else { setup::free_slug(&name) };
    let mut d = if setup::valid_slug(&slug) { setup::load_draft(&slug).unwrap_or_default() } else { Draft::default() };
    let before = (d.place("items"), d.place("events"), d.place("issues"), (d.model.clone(), d.model_folder.clone()));
    d.name = if !name.is_empty() { name } else if d.name.is_empty() { "New project".into() } else { d.name.clone() };
    let connect_next = get(&text, "go") == "connect";

    let outcome = (|| -> Result<(), String> {
        result?;
        let data = setup::project_dir(&slug).join("data");
        for (role, allowed) in [("items", DATA_EXT), ("events", DATA_EXT), ("issues", DATA_EXT), ("model", MODEL_EXT)] {
            let mut chosen: Option<String> = None;
            if let Some((_, tmp)) = uploads.iter().find(|(r, _)| r == role) {
                let f = tmp.file_name().unwrap().to_string_lossy().to_string();
                if !ext_ok(&f, allowed) {
                    return Err(format!("{f}: for {role} use a {} file", allowed.join(", .")));
                }
                let others: Vec<String> = [("items", Some(d.items.clone())), ("events", Some(d.events.clone())), ("issues", d.issues.clone()), ("model", d.model.clone())]
                    .into_iter()
                    .filter(|(r, _)| *r != role)
                    .filter_map(|(_, p)| p)
                    .chain(d.tables.iter().cloned())
                    .collect();
                chosen = Some(keep_upload(tmp, &data, role, &others)?);
            } else {
                let typed = get(&text, &format!("{role}_path")).trim().trim_matches('"').trim().to_string();
                if !typed.is_empty() {
                    if !crate::table::split_sheet(Path::new(&typed)).0.is_file() {
                        return Err(format!("{typed}: no such file on this computer"));
                    }
                    if !ext_ok(&typed, allowed) {
                        return Err(format!("{typed}: for {role} use a {} file", allowed.join(", .")));
                    }
                    chosen = Some(typed);
                }
            }
            let remove = get(&text, &format!("remove_{role}")) == "1";
            if role != "model" {
                let (conn, query) = (get(&text, &format!("{role}_conn")).to_string(), get(&text, &format!("{role}_query")).trim().to_string());
                if chosen.is_some() || remove {
                    d.from.remove(role); // a file given now replaces the connection
                } else if d.conns.contains_key(&conn) {
                    if query.is_empty() && d.conns[&conn].conn.kind != "api" {
                        return Err(format!("say which table of {conn} holds the {role}"));
                    }
                    d.from.insert(role.into(), setup::FromConn { connection: conn, query });
                    match role {
                        "items" => d.items.clear(),
                        "events" => d.events.clear(),
                        _ => d.issues = None,
                    }
                } else if !query.is_empty() {
                    return Err(format!("choose the connection to read \"{query}\" from"));
                } else if !d.conns.is_empty() {
                    d.from.remove(role); // set back to "choose…"
                }
            }
            match role {
                "items" => d.items = chosen.unwrap_or(d.items.clone()),
                "events" => d.events = chosen.unwrap_or(d.events.clone()),
                "issues" => d.issues = if remove { None } else { chosen.or(d.issues.clone()) },
                _ => {
                    let folder = get(&text, "model_folder").trim().trim_matches('"').trim().to_string();
                    if chosen.is_some() || remove {
                        (d.model, d.model_folder) = (chosen, None);
                    } else if !folder.is_empty() {
                        if !Path::new(&folder).is_dir() {
                            return Err(format!("{folder}: no such folder on this computer"));
                        }
                        (d.model, d.model_folder) = (None, Some(folder));
                    }
                }
            }
        }
        if get(&text, "remove_tables") == "1" {
            d.tables.clear();
            d.conn_tables.clear();
        }
        let (conn, query) = (get(&text, "tables_conn").to_string(), get(&text, "tables_query").trim().to_string());
        if !query.is_empty() {
            if !d.conns.contains_key(&conn) {
                return Err(format!("choose the connection to read \"{query}\" from"));
            }
            let name = match get(&text, "tables_name").trim() {
                "" => query.split(['?', ' ']).next().unwrap_or("table").trim_matches('/').replace('_', " "),
                n => n.to_string(),
            };
            d.conn_tables.push((name, setup::FromConn { connection: conn, query }));
        }
        for (_, tmp) in uploads.iter().filter(|(r, _)| r == "tables") {
            let f = tmp.file_name().unwrap().to_string_lossy().to_string();
            if !ext_ok(&f, DATA_EXT) {
                return Err(format!("{f}: for a table use a {} file", DATA_EXT.join(", .")));
            }
            let others: Vec<String> = [Some(d.items.clone()), Some(d.events.clone()), d.issues.clone(), d.model.clone()].into_iter().flatten().collect();
            let p = keep_upload(tmp, &data, "table", &others)?;
            if !d.tables.contains(&p) {
                d.tables.push(p);
            }
        }
        for line in get(&text, "tables_path").lines() {
            let typed = line.trim().trim_matches('"').trim().to_string();
            if typed.is_empty() {
                continue;
            }
            if !crate::table::split_sheet(Path::new(&typed)).0.is_file() {
                return Err(format!("{typed}: no such file on this computer"));
            }
            if !ext_ok(&typed, DATA_EXT) {
                return Err(format!("{typed}: for a table use a {} file", DATA_EXT.join(", .")));
            }
            if !d.tables.contains(&typed) {
                d.tables.push(typed);
            }
        }
        if !connect_next && (d.place("items").is_none() || d.place("events").is_none()) {
            let only_model = if d.model.is_some() { ". To look at the model without them, use \"View a model\" on the projects page" } else { "" };
            return Err(format!("give the items and the stage history: a file each, or a table from a connection{only_model}"));
        }
        // one workbook for both: the history is its next sheet with dates in it
        if !d.items.is_empty() && d.items == d.events {
            let sheets = crate::table::sheets(Path::new(&d.items));
            let path = |s: &String| format!("{}#{s}", d.items);
            let dated = |s: &&String| Table::read_any(Path::new(&path(s))).is_ok_and(|t| setup::guess_date(&t, &["date"], &[]).is_some());
            if let Some(s) = sheets.iter().skip(1).find(dated).or(sheets.get(1)) {
                d.events = path(s);
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&incoming);
    // a changed file starts its choices again
    if before.0 != d.place("items") {
        (d.item_id, d.filters, d.guid_column) = (String::new(), vec![], None);
        (d.events_item_id, d.issues_item_id) = (String::new(), String::new());
    }
    if before.1 != d.place("events") {
        (d.events_item_id, d.stage, d.date, d.date_format, d.order, d.done) = (String::new(), String::new(), String::new(), None, vec![], String::new());
    }
    if before.2 != d.place("issues") {
        (d.issues_item_id, d.category, d.opened, d.closed, d.issues_date_format) = (String::new(), String::new(), String::new(), String::new(), None);
    }
    if before.3 != (d.model.clone(), d.model_folder.clone()) {
        (d.guid_column, d.link_property) = (None, None);
    }
    if let Err(e) = setup::save_draft(&slug, &d) {
        return shell("Cannot save", 1, &err_box(&e.to_string())).into_response();
    }
    if let Err(e) = outcome {
        return back_to("/setup", &slug, &e);
    }
    if connect_next {
        return Redirect::to(&format!("/setup/connect?p={}", url_encode(&slug))).into_response();
    }
    guess_and_go(&slug, d).await
}

/// Read the tables, guess what is still open, and go on to the columns.
async fn guess_and_go(slug: &str, mut d: Draft) -> Response {
    // a first read from a server may take a while: not on the web server's own thread
    let (s, copy) = (slug.to_string(), d.clone());
    let tables = tokio::task::spawn_blocking(move || read_tables(&s, &copy)).await.unwrap_or_else(|_| Err("reading the data stopped".into()));
    match tables {
        Ok((items, events, issues)) => {
            setup::guess_columns(&mut d, &items, &events, issues.as_deref());
            let _ = setup::save_draft(slug, &d);
            Redirect::to(&format!("/setup/columns?p={}", url_encode(slug))).into_response()
        }
        Err(e) => back_to("/setup", slug, &e),
    }
}

/// POST /setup/sheet?p=slug: use another sheet of a workbook, and guess again.
pub async fn sheet_post(Query(q): Query<Pairs>, Form(f): Form<Pairs>) -> Response {
    let (slug, mut d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let role = get(&f, "role").to_string();
    let sheet = get(&f, &format!("sheet_{role}")).to_string();
    let path = match role.as_str() {
        "items" => &mut d.items,
        "events" => &mut d.events,
        _ => match &mut d.issues {
            Some(i) => i,
            None => return Redirect::to("/setup").into_response(),
        },
    };
    if crate::table::sheets(Path::new(path.as_str())).contains(&sheet) {
        *path = format!("{}#{sheet}", crate::table::split_sheet(Path::new(path.as_str())).0.display());
        // the choices were made for the other sheet
        d = Draft { name: d.name, items: d.items, events: d.events, issues: d.issues, model: d.model, model_folder: d.model_folder, tables: d.tables, conns: d.conns, from: d.from, conn_tables: d.conn_tables, ..Default::default() };
        let _ = setup::save_draft(&slug, &d);
    }
    guess_and_go(&slug, d).await
}

/// A choice of sheet, when the workbook has more than one.
fn sheet_choice(role: &str, path: &str, slug: &str) -> String {
    let names = crate::table::sheets(Path::new(path));
    if names.len() < 2 {
        return String::new();
    }
    let now = crate::table::split_sheet(Path::new(path)).1.unwrap_or_else(|| names[0].clone());
    format!(
        "<div class=\"fl\">Sheet of the workbook<div class=\"row3\">{}<button type=\"submit\" class=\"quiet\" name=\"role\" value=\"{role}\" formaction=\"/setup/sheet?p={}\">Use this sheet</button></div></div>",
        select(&format!("sheet_{role}"), &names, &now, None),
        url_encode(slug)
    )
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

fn read_tables(slug: &str, d: &Draft) -> Result<(Arc<Table>, Arc<Table>, Option<Arc<Table>>), String> {
    let items = d.read(slug, "items")?.ok_or("give the items")?;
    let events = d.read(slug, "events")?.ok_or("give the stage history")?;
    let issues = d.read(slug, "issues")?;
    for (t, role) in [(&items, "items"), (&events, "events")] {
        if t.rows.is_empty() {
            return Err(format!("{} has no rows", d.place(role).unwrap_or_default()));
        }
    }
    Ok((items, events, issues))
}

fn draft_or_back(q: &Pairs) -> Result<(String, Draft), Response> {
    let slug = get(q, "p").to_string();
    if !setup::valid_slug(&slug) {
        return Err(Redirect::to("/setup").into_response());
    }
    match setup::load_draft(&slug) {
        Ok(d) => Ok((slug, d)),
        Err(_) => Err(Redirect::to("/setup").into_response()),
    }
}

// ------------------------------------------------------------------ 2. columns

/// GET /setup/columns?p=slug
pub async fn columns_page(Query(q): Query<Pairs>) -> Response {
    let (slug, d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (items, events, issues) = match read_tables(&slug, &d) {
        Ok(t) => t,
        Err(e) => return back_to("/setup", &slug, &e),
    };
    let reads = |t: &Table, col: &str, f: Option<&str>| {
        let (ok, all) = setup::dates_read(t, col, f.unwrap_or("%Y-%m-%d"));
        let cls = if ok == all { "ok" } else { "err" };
        format!("<span class=\"{cls}\">reads {ok} of {all} dates</span>")
    };
    let mut filters = String::new();
    for h in items.headers.iter().filter(|h| **h != d.item_id) {
        let on = if d.filters.contains(h) { " checked" } else { "" };
        filters += &format!("<label class=\"chk\"><input type=\"checkbox\" name=\"filters\" value=\"{v}\"{on}> {v}</label>", v = esc(h));
    }
    let mut body = format!(
        "{err}<p class=\"sub\">stageflow guessed each column from its name and values; check them against the first rows.</p>\
         <form method=\"post\" action=\"/setup/columns?p={p}\" class=\"wiz\">\
         <fieldset class=\"card\"><legend>Items · {fi}</legend>{si}{pi}\
         <div class=\"cols\"><label class=\"fl\">ID column (different in every row) {id}</label></div>\
         <div class=\"fl wide\">Slicers: the columns to filter by<div class=\"chks\">{filters}</div></div></fieldset>\
         <fieldset class=\"card\"><legend>Stage history · {fe}</legend>{se}{pe}\
         <div class=\"cols\"><label class=\"fl\">Item ID column {eid}</label>\
         <label class=\"fl\">Stage column {st}</label>\
         <label class=\"fl\">Date column {dt}</label>\
         <label class=\"fl\">Dates are written {df} {dr}</label></div></fieldset>",
        err = err_box(get(&q, "err")),
        p = url_encode(&slug),
        fi = esc(&d.place("items").unwrap_or_default()),
        si = sheet_choice("items", &d.items, &slug),
        se = sheet_choice("events", &d.events, &slug),
        pi = preview(&items),
        id = select("item_id", &items.headers, &d.item_id, None),
        fe = esc(&d.place("events").unwrap_or_default()),
        pe = preview(&events),
        eid = select("events_item_id", &events.headers, &d.events_item_id, None),
        st = select("stage", &events.headers, &d.stage, None),
        dt = select("date", &events.headers, &d.date, None),
        df = date_select("date_format", d.date_format.as_deref()),
        dr = reads(&events, &d.date, d.date_format.as_deref()),
    );
    if let Some(iss) = &issues {
        body += &format!(
            "<fieldset class=\"card\"><legend>Issues · {f}</legend>{sh}{pv}\
             <div class=\"cols\"><label class=\"fl\">Item ID column {iid}</label>\
             <label class=\"fl\">Category column {cat}</label>\
             <label class=\"fl\">Raised on {op}</label>\
             <label class=\"fl\">Solved on (empty while open) {cl}</label>\
             <label class=\"fl\">Dates are written {df} {dr}</label></div></fieldset>",
            f = esc(&d.place("issues").unwrap_or_default()),
            sh = sheet_choice("issues", d.issues.as_deref().unwrap_or(""), &slug),
            pv = preview(iss),
            iid = select("issues_item_id", &iss.headers, &d.issues_item_id, None),
            cat = select("category", &iss.headers, &d.category, None),
            op = select("opened", &iss.headers, &d.opened, None),
            cl = select("closed", &iss.headers, &d.closed, None),
            df = date_select("issues_date_format", d.issues_date_format.as_deref()),
            dr = reads(iss, &d.opened, d.issues_date_format.as_deref()),
        );
    }
    body += &format!("<p class=\"acts\"><a class=\"reset\" href=\"/setup?p={p}\">Back</a> <button type=\"submit\">Next: stages</button></p></form>", p = url_encode(&slug));
    shell(&d.name, 2, &body).into_response()
}

/// POST /setup/columns?p=slug
pub async fn columns_post(Query(q): Query<Pairs>, Form(f): Form<Pairs>) -> Response {
    let (slug, mut d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let (items, events, issues) = match read_tables(&slug, &d) {
        Ok(t) => t,
        Err(e) => return back_to("/setup", &slug, &e),
    };
    let old = (d.stage.clone(), d.date.clone(), d.date_format.clone());
    let has = |t: &Table, c: &str| t.headers.iter().any(|h| h == c);
    d.item_id = get(&f, "item_id").into();
    d.filters = f.iter().filter(|(k, v)| k == "filters" && *v != d.item_id && has(&items, v)).map(|(_, v)| v.clone()).collect();
    d.events_item_id = get(&f, "events_item_id").into();
    d.stage = get(&f, "stage").into();
    d.date = get(&f, "date").into();
    d.date_format = Some(get(&f, "date_format").to_string()).filter(|s| !s.is_empty());
    if old != (d.stage.clone(), d.date.clone(), d.date_format.clone()) {
        d.order.clear();
    }
    let mut problem = None;
    if !has(&items, &d.item_id) || !has(&events, &d.events_item_id) || !has(&events, &d.stage) || !has(&events, &d.date) {
        problem = Some("choose a column for each box".to_string());
    } else if d.stage == d.date || d.stage == d.events_item_id {
        problem = Some("the stage column must be a column of its own".to_string());
    } else if setup::dates_read(&events, &d.date, d.date_format.as_deref().unwrap_or("%Y-%m-%d")).0 == 0 {
        problem = Some(format!("no value of \"{}\" is a date written that way: try another date column or format", d.date));
    }
    if let Some(iss) = &issues {
        d.issues_item_id = get(&f, "issues_item_id").into();
        d.category = get(&f, "category").into();
        d.opened = get(&f, "opened").into();
        d.closed = get(&f, "closed").into();
        d.issues_date_format = Some(get(&f, "issues_date_format").to_string()).filter(|s| !s.is_empty());
        if problem.is_none() && [&d.issues_item_id, &d.category, &d.opened, &d.closed].iter().any(|c| !has(iss, c)) {
            problem = Some("choose a column for each issues box".into());
        }
    }
    let _ = setup::save_draft(&slug, &d);
    match problem {
        Some(e) => back_to("/setup/columns", &slug, &e),
        None => Redirect::to(&format!("/setup/stages?p={}", url_encode(&slug))).into_response(),
    }
}

// ------------------------------------------------------------------ 3. stages

/// GET /setup/stages?p=slug
pub async fn stages_page(Query(q): Query<Pairs>) -> Response {
    let (slug, d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let events = match read_tables(&slug, &d) {
        Ok(t) => t.1,
        Err(e) => return back_to("/setup", &slug, &e),
    };
    let found = match setup::stage_order(&events, if d.events_item_id.is_empty() { &d.item_id } else { &d.events_item_id }, &d.stage, &d.date, d.date_format.as_deref()) {
        Ok(f) => f,
        Err(e) => return back_to("/setup/columns", &slug, &e),
    };
    // the saved order first (a stage left out keeps an empty position), then any new names
    let mut rows: Vec<(String, usize, Option<chrono::NaiveDate>, Option<usize>)> = Vec::new();
    if d.order.is_empty() {
        rows = found.iter().enumerate().map(|(i, (n, c, m))| (n.clone(), *c, *m, Some(i + 1))).collect();
    } else {
        for (i, n) in d.order.iter().enumerate() {
            let (c, m) = found.iter().find(|f| &f.0 == n).map(|f| (f.1, f.2)).unwrap_or((0, None));
            rows.push((n.clone(), c, m, Some(i + 1)));
        }
        for (n, c, m) in &found {
            if !d.order.contains(n) {
                rows.push((n.clone(), *c, *m, None));
            }
        }
    }
    let done = if d.order.contains(&d.done) { d.done.clone() } else { rows.iter().rev().find(|r| r.3.is_some()).map(|r| r.0.clone()).unwrap_or_default() };
    let mut table = String::from("<table class=\"stg\"><thead><tr><th>Position</th><th>Stage</th><th>Events</th><th>Usual date</th><th>Colour</th><th>Done</th></tr></thead><tbody>");
    let used: Vec<String> = rows.iter().filter(|r| r.3.is_some()).map(|r| r.0.clone()).collect();
    let auto = crate::config::default_colours(&used, &done);
    for (i, (n, c, m, pos)) in rows.iter().enumerate() {
        let usual = used.iter().position(|u| u == n).map(|k| auto[k].clone()).unwrap_or(crate::config::NOT_STARTED_COLOUR.into());
        let colour = d.colours.get(n).cloned().unwrap_or(usual.clone());
        table += &format!(
            "<tr><td><input type=\"number\" min=\"1\" name=\"pos_{i}\" value=\"{p}\"><input type=\"hidden\" name=\"name_{i}\" value=\"{v}\"></td>\
             <td>{v}</td><td class=\"n\">{c}</td><td>{m}</td><td><input type=\"color\" name=\"colour_{i}\" value=\"{colour}\" aria-label=\"Colour of {v}\"><input type=\"hidden\" name=\"usual_{i}\" value=\"{usual}\"></td><td><input type=\"radio\" name=\"done\" value=\"{v}\"{ck}></td></tr>",
            p = pos.map(|p| p.to_string()).unwrap_or_default(),
            v = esc(n),
            m = m.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_else(|| "no dates".into()),
            ck = if *n == done { " checked" } else { "" },
        );
    }
    table += "</tbody></table>";
    let many = if found.len() > 30 {
        format!("<p class=\"err box\">\"{}\" has {} different values: is it really the stage column? <a href=\"/setup/columns?p={}\">Change it</a></p>", esc(&d.stage), found.len(), url_encode(&slug))
    } else {
        String::new()
    };
    let body = format!(
        "{err}{many}<p class=\"sub\">The order items go through the stages. stageflow put them in the order most items went through them; change a position to move a stage, \
         and leave a position empty to leave that stage out. Mark the stage that means <b>done</b>, and click a colour to choose another: the tiles, the charts and the 3D model all use it.</p>\
         <form method=\"post\" action=\"/setup/stages?p={p}\" class=\"wiz\"><div class=\"card\">{table}\
         <label class=\"fl\">Items with no stage yet are shown as <input type=\"text\" name=\"not_started\" value=\"{ns}\"></label></div>\
         <p><a class=\"reset\" href=\"/setup/columns?p={p}\">Back</a> <button type=\"submit\">Next: model and finish</button></p></form>",
        err = err_box(get(&q, "err")),
        p = url_encode(&slug),
        ns = esc(if d.not_started.is_empty() { "Not Started" } else { &d.not_started }),
    );
    shell(&d.name, 3, &body).into_response()
}

/// POST /setup/stages?p=slug
pub async fn stages_post(Query(q): Query<Pairs>, Form(f): Form<Pairs>) -> Response {
    let (slug, mut d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let mut placed: Vec<(usize, usize, String)> = Vec::new();
    for i in 0.. {
        let name = get(&f, &format!("name_{i}"));
        if name.is_empty() {
            break;
        }
        if let Ok(p) = get(&f, &format!("pos_{i}")).trim().parse::<usize>() {
            placed.push((p, i, name.to_string()));
        }
    }
    // a colour is kept when it is not the one the stage would have got by itself (the
    // page sends that along); one never touched goes on following the order
    for i in 0.. {
        let n = get(&f, &format!("name_{i}")).to_string();
        if n.is_empty() {
            break;
        }
        let c = get(&f, &format!("colour_{i}")).to_lowercase();
        if crate::config::is_colour(&c) && c != get(&f, &format!("usual_{i}")) {
            d.colours.insert(n, c);
        } else {
            d.colours.remove(&n);
        }
    }
    placed.sort();
    d.order = placed.into_iter().map(|(_, _, n)| n).collect();
    d.done = get(&f, "done").to_string();
    d.not_started = get(&f, "not_started").trim().to_string();
    let problem = if d.order.is_empty() {
        Some("give at least one stage a position")
    } else if !d.order.contains(&d.done) {
        Some("mark a stage that has a position as done")
    } else if d.order.contains(&d.not_started) {
        Some("the name for items with no stage yet must not be a stage's name")
    } else {
        None
    };
    let _ = setup::save_draft(&slug, &d);
    match problem {
        Some(e) => back_to("/setup/stages", &slug, e),
        None => Redirect::to(&format!("/setup/model?p={}", url_encode(&slug))).into_response(),
    }
}

// ------------------------------------------------------------------ 4. model and finish

/// GET /setup/model?p=slug
pub async fn model_page(Query(q): Query<Pairs>) -> Response {
    let (slug, d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let items = match read_tables(&slug, &d) {
        Ok(t) => t.0,
        Err(e) => return back_to("/setup", &slug, &e),
    };
    let mut model = String::new();
    // milestone 23: from a watched folder, its latest model shows how the rows meet it
    let found = match (&d.model_folder, &d.model) {
        (Some(f), _) => Some(match crate::watch::latest(Path::new(f)) {
            Ok(Some((name, m))) => (name, Ok(m)),
            Ok(None) => (f.clone(), Err("there is no IFC or glTF file in this folder yet. Save the first model there and refresh this page: it shows how the rows meet the model's elements".to_string())),
            Err(e) => (f.clone(), Err(e)),
        }),
        (_, Some(p)) => Some((short(p), crate::ifc::read_model(Path::new(p)).map_err(|e| e.to_string()))),
        _ => None,
    };
    match found {
        None => model += "<p class=\"cs\">No 3D model. The dashboard shows the charts and tables; you can add a model later in step 1.</p>",
        Some((name, read)) => match read {
            Err(e) => model += &format!("<p class=\"err\">{}: {}</p>", esc(&name), esc(&e)),
            Ok(m) => {
                // milestone 13: by the GlobalId or by any property of the elements
                let links: Vec<(String, Option<String>, usize)> = setup::model_links(&items, &m).into_iter().take(8).collect();
                let val = |c: &str, p: &Option<String>| match p {
                    Some(p) => format!("{c}\u{1f}{p}"),
                    None => c.to_string(),
                };
                let current = d.guid_column.as_ref().map(|g| val(g, &d.link_property));
                let chosen = current
                    .filter(|v| links.iter().any(|l| &val(&l.0, &l.1) == v))
                    .or(links.first().map(|l| val(&l.0, &l.1)))
                    .unwrap_or_default();
                model += &format!("<p class=\"cs\">{}: {} elements.</p>", esc(&name), m.elements.len());
                if links.is_empty() {
                    model += "<p class=\"err box\">No items column matches the elements' GlobalIds, names or properties, so the model can't be linked. \
                              Finish without the model, or give an items column that holds an ID or mark the model also has.</p>";
                }
                model += "<p>How does a row meet its element?</p><div class=\"chks col\">";
                for (c, p, n) in &links {
                    let v = val(c, p);
                    let ck = if v == chosen { " checked" } else { "" };
                    let by = match p {
                        Some(p) => format!("the element's <b>{}</b>", esc(p)),
                        None => "the element's GlobalId".into(),
                    };
                    model += &format!(
                        "<label class=\"chk\"><input type=\"radio\" name=\"guid_column\" value=\"{}\"{ck}> <b>{}</b> = {by}: {n} of {t} items match an element</label>",
                        esc(&v),
                        esc(c),
                        t = items.rows.len()
                    );
                }
                let none_ck = if chosen.is_empty() { " checked" } else { "" };
                model += &format!("<label class=\"chk\"><input type=\"radio\" name=\"guid_column\" value=\"\"{none_ck}> Don't show the model</label></div>");
            }
        },
    }
    let summary = format!(
        "<dl class=\"sum\"><dt>Items</dt><dd>{} · ID <b>{}</b> · slicers: {}</dd><dt>Stage history</dt><dd>{} · {} / {} / {}</dd>\
         <dt>Stages</dt><dd>{} · done = <b>{}</b></dd>{}</dl>",
        esc(&d.place("items").unwrap_or_default()),
        esc(&d.item_id),
        esc(&if d.filters.is_empty() { "none".to_string() } else { d.filters.join(", ") }),
        esc(&d.place("events").unwrap_or_default()),
        esc(&d.events_item_id),
        esc(&d.stage),
        esc(&d.date),
        esc(&d.order.join(" → ")),
        esc(&d.done),
        d.place("issues").map(|i| format!("<dt>Issues</dt><dd>{} · {}</dd>", esc(&i), esc(&d.category))).unwrap_or_default(),
    );
    let body = format!(
        "{err}<form method=\"post\" action=\"/setup/finish?p={p}\" class=\"wiz\"><fieldset class=\"card\"><legend>3D model</legend>{model}</fieldset>\
         <section class=\"card\"><h2>Summary</h2>{summary}</section>\
         <p><a class=\"reset\" href=\"/setup/stages?p={p}\">Back</a> <button type=\"submit\">Finish and open the dashboard</button></p></form>",
        err = err_box(get(&q, "err")),
        p = url_encode(&slug),
    );
    shell(&d.name, 4, &body).into_response()
}

/// POST /setup/finish?p=slug : write the config, check it runs, open it.
pub async fn finish(State(st): State<Arc<AppState>>, Query(q): Query<Pairs>, Form(f): Form<Pairs>) -> Response {
    let (slug, mut d) = match draft_or_back(&q) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let link = get(&f, "guid_column").to_string();
    let (col, prop) = match link.split_once('\u{1f}') {
        Some((c, p)) => (c.to_string(), Some(p.to_string())),
        None => (link, None),
    };
    d.guid_column = Some(col).filter(|s| !s.is_empty());
    d.link_property = prop.filter(|_| d.guid_column.is_some());
    let _ = setup::save_draft(&slug, &d);
    let path = setup::config_path(&slug);
    let checked = (|| -> Result<(), Box<dyn std::error::Error>> {
        fs::write(&path, setup::config_text(&d)?)?;
        crate::watch::check(&path); // the first model from a watched folder
        let cfg = Config::load(&path)?;
        crate::analysis::run(&cfg, &[])?;
        Ok(())
    })();
    match checked {
        Ok(()) => {
            st.set_current(path);
            Redirect::to("/studio").into_response()
        }
        Err(e) => back_to("/setup/model", &slug, &format!("the dashboard could not be made: {e}")),
    }
}

const SETUP_CSS: &str = r#"
.setup header{margin-bottom:8px}.back{font-size:13px;color:var(--text-secondary)}
.steps{display:flex;gap:6px;list-style:none;padding:0;margin:6px 0 14px;flex-wrap:wrap}
.steps li{padding:4px 10px;border:1px solid var(--line);border-radius:14px;color:var(--text-secondary);font-size:13px;background:var(--surface-1)}
.steps li.now{border-color:var(--series-1);color:var(--text-primary);font-weight:600}.steps li.was{color:var(--text-primary)}
.wiz{display:flex;flex-direction:column;gap:12px;max-width:1100px}
.wiz fieldset{margin:0;min-width:0}legend{font-weight:600;padding:0 4px}
.fl{display:flex;flex-direction:column;gap:3px;margin:8px 0;font-size:13px;color:var(--text-secondary)}
.fl input[type=text],.fl select{font:inherit;color:var(--text-primary);padding:5px 8px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);max-width:520px}
.fl input[type=file]{font:inherit;color:var(--text-primary)}
.chks{display:flex;flex-wrap:wrap;gap:6px 14px;margin-top:4px;color:var(--text-primary)}.chks.col{flex-direction:column}.chk{font-size:14px}
.pv{overflow:auto;max-height:190px;border:1px solid var(--line);border-radius:6px;margin:6px 0 2px}
.pv table{border-collapse:collapse;font-size:12px;white-space:nowrap}.pv th,.pv td{padding:3px 8px;border-bottom:1px solid var(--line);text-align:left}
.pv th{position:sticky;top:0;background:var(--surface-1)}
.stg{border-collapse:collapse}.stg th,.stg td{padding:4px 10px;border-bottom:1px solid var(--line);text-align:left}.stg .n{text-align:right}
.stg input[type=color]{width:46px;height:28px;padding:2px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);cursor:pointer;vertical-align:middle}.stg input[type=number]{width:60px;font:inherit;padding:3px 6px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);color:var(--text-primary)}
.ok{color:var(--text-secondary)}.box{border:1px solid var(--err);border-radius:8px;padding:8px 12px;background:var(--surface-1);max-width:1100px}
.two{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(340px,100%),1fr));gap:14px;max-width:1100px}
.plist{list-style:none;padding:0;margin:8px 0 0}.plist li{display:flex;align-items:center;gap:10px;padding:7px 0;border-bottom:1px solid var(--line)}
.plist .pn{flex:1}.plist li.cur .pn{font-weight:600}.tag{font-size:12px;color:var(--text-secondary)}
.go{display:inline-block;padding:5px 12px;border-radius:6px;background:var(--series-1);color:#fff;text-decoration:none}.go.big{padding:8px 16px;font-weight:600}
.setup{max-width:1360px}.wiz{max-width:none}.box{max-width:none}.two{max-width:none;align-items:start}
.grid2{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(420px,100%),1fr));gap:12px}.fl input[type=text],.fl input[type=password],.fl select,.fl textarea{max-width:none;width:100%;box-sizing:border-box}
.fl input[type=password],.fl textarea,.mini{font:inherit;color:var(--text-primary);padding:5px 8px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1)}
.wiz .fl input.mini{width:130px}.wiz>.fl,.k .fl,.row2{max-width:640px}.wiz fieldset>.fl{max-width:640px}.wiz fieldset>.fl.wide{max-width:none}.grid2 fieldset>.fl{max-width:none}
input[type=file]::file-selector-button{font:inherit;padding:4px 12px;margin-right:10px;border:1px solid var(--line);border-radius:6px;background:var(--surface-1);color:var(--text-primary);cursor:pointer}
input[type=file]::file-selector-button:hover{border-color:var(--text-secondary)}
p.now{margin:4px 0;font-size:13px;overflow-wrap:anywhere}.row2{display:grid;grid-template-columns:1fr 130px;gap:12px}.row3{display:flex;gap:8px;align-items:center}.row3 select{width:auto!important;flex:none;max-width:220px!important}.row3 button{white-space:nowrap}
.picks{display:flex;flex-wrap:wrap;gap:8px}.pick{border:1px solid var(--line);border-radius:8px;padding:8px 14px 8px 10px;cursor:pointer}.pick:hover{border-color:var(--text-secondary)}.pick:has(:checked){border-color:var(--series-1);box-shadow:inset 0 0 0 1px var(--series-1)}
.conn .k,.conn .k-ms{display:none}.conn:has([value=postgres]:checked) .k-db,.conn:has([value=sqlserver]:checked) .k-db,.conn:has([value=api]:checked) .k-api,.conn:has([value=sqlite]:checked) .k-file{display:block}.conn:has([value=sqlserver]:checked) .k-ms{display:inline}
.conn .chk .mini{width:140px;margin-left:4px}.adv summary{max-width:none;display:inline-block}.adv{margin:8px 0;width:fit-content}.acts{display:flex;gap:8px;align-items:center;margin:0}
.kds{display:flex;gap:4px;margin-top:3px}.plist .pn .cs{margin:0;font-weight:400;font-size:12px}
.psec{margin:20px 0 28px}.psec h2 .cs{font-weight:400;font-size:13px;margin-left:6px}.pgrid{list-style:none;padding:0;margin:12px 0 0;display:grid;grid-template-columns:repeat(auto-fill,minmax(min(290px,100%),1fr));gap:16px}
.pgrid li{background:var(--surface-1);border:1px solid var(--line);border-radius:10px;padding:16px;display:flex;flex-direction:column;gap:12px}.pgrid li.cur{border-color:var(--series-1)}.pgrid .pn{display:flex;flex-direction:column;gap:2px}.pgrid .pn b{font-size:15px}.pgrid .kds{flex-wrap:wrap;margin:0}.pgrid .pn .cs{margin:0;font-size:12px}.pgrid .acts{margin-top:auto}
.pgrid .new{border-style:dashed;background:none;padding:0}.pgrid .new a{display:flex;flex-direction:column;gap:4px;justify-content:center;flex:1;padding:16px;min-height:88px;text-decoration:none;border-radius:10px}.pgrid .new a:hover{background:var(--surface-1)}.pgrid .new .cs{margin:0;font-size:13px}
.cols{display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:4px 20px;align-items:start}.wiz .cols .fl{max-width:none}
.sum{display:grid;grid-template-columns:max-content 1fr;gap:4px 14px;margin:8px 0 0}.sum dt{color:var(--text-secondary)}.sum dd{margin:0}
code{font-size:12px}
@media (max-width:759px){.stg th,.stg td{padding:4px 5px}.stg th:nth-child(4),.stg td:nth-child(4){display:none}.stg{width:100%}input[type=file]{max-width:100%}.row2{grid-template-columns:minmax(0,1fr)}.row3{flex-wrap:wrap}.sum{grid-template-columns:minmax(0,1fr)}.sum dd{margin-bottom:6px;overflow-wrap:anywhere}}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_uploads_of_one_name_never_overwrite_each_other() {
        let dir = std::env::temp_dir().join(format!("stageflow-upload-{}", std::process::id()));
        let data = dir.join("data");
        let up = |n: u8, text: &str| {
            let d = dir.join(n.to_string());
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("export.csv"), text).unwrap();
            d.join("export.csv")
        };
        let items = keep_upload(&up(1, "a"), &data, "items", &[]).unwrap();
        let events = keep_upload(&up(2, "b"), &data, "events", &[items.clone()]).unwrap();
        assert!(items.ends_with("/export.csv") && events.ends_with("/events-export.csv"));
        assert_eq!((fs::read_to_string(&items).unwrap(), fs::read_to_string(&events).unwrap()), ("a".into(), "b".into()));
        // the same workbook in both boxes stays one file; a newer version replaces it
        assert_eq!(keep_upload(&up(3, "a"), &data, "events", &[format!("{items}")]).unwrap(), items);
        assert_eq!(keep_upload(&up(4, "new"), &data, "items", &[events]).unwrap(), items);
        assert_eq!(fs::read_to_string(&items).unwrap(), "new");
        let _ = fs::remove_dir_all(&dir);
    }
}
