// Milestone 29: `stageflow showcase`, the version of stageflow that may stand on a public
// web page. It presents the idea (a report tool and a design tool on one screen) and lets
// anybody try it on made-up data.
//
// What makes it safe to show to strangers:
//   - it only has pages to look at (GET): no uploads, no setup, no connections, no refresh
//   - it knows four example projects by name, and opens nothing else
//   - the project is part of the address (/p/office/studio), so nobody changes what another
//     visitor sees, and a link can be shared
//
// `stageflow serve` keeps working as before and answers this computer only. The showcase
// also listens on 127.0.0.1 unless --host says otherwise (the Dockerfile does).

use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use axum::extract::{Path as UrlPath, Query, Request};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;

use crate::chart::esc;
use crate::config::Config;
use crate::web::{self, AppState};

/// The name in the address, and the config in configs/ it stands for.
const PROJECTS: [(&str, &str); 4] = [("office", "office"), ("brackets", "office_brackets"), ("steel", "steel"), ("batches", "batches")];

static ON: AtomicBool = AtomicBool::new(false);

/// Whether this program is the public showcase (and not somebody's own stageflow).
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether the showcase shows this config (for the project menu).
pub fn shows(config_name: &str) -> bool {
    PROJECTS.iter().any(|p| p.1 == config_name)
}

/// What the foot of each dashboard page says about where the data is.
pub fn footer() -> &'static str {
    if on() { "a concept, shown with made-up data" } else { "read on this computer only" }
}

/// The word on the link that leaves the dashboard.
pub fn home() -> &'static str {
    if on() { "About" } else { "Projects" }
}

fn config(name: &str) -> PathBuf {
    PathBuf::from("configs").join(format!("{name}.toml"))
}

fn router() -> Router {
    let mut app = Router::new()
        .route("/", get(|| async { Html(about()) }))
        .route("/health", get(|| async { "ok" }))
        .route("/picture/{file}", get(picture))
        .route("/viewer/{file}", get(web::viewer_file));
    for (slug, name) in PROJECTS {
        let at = |page: &str| format!("/p/{slug}/{page}");
        app = app.merge(
            Router::new()
                .route(&format!("/p/{slug}"), get(move || async move { Redirect::to(&format!("/p/{slug}/")) }))
                .route(&at(""), get(web::page))
                .route(&at("item"), get(web::item))
                .route(&at("model.bin"), get(web::model_bin))
                .route(&at("studio"), get(crate::studio::page))
                .route(&at("studio/frame"), get(crate::studio::frame))
                .route(&at("projects"), get(|| async { Redirect::to("/") }))
                .route(&at("open"), get(open))
                .with_state(Arc::new(AppState::of(config(name)))),
        );
    }
    app.layer(axum::middleware::from_fn(headers))
}

/// The dashboard's project menu and tabs link to open?config=configs/steel.toml: here that
/// leads to the project's own address, and to the front page for any other name.
async fn open(Query(q): Query<Vec<(String, String)>>) -> Redirect {
    let want = q.iter().find(|(k, _)| k == "config").map(|(_, v)| v.replace('\\', "/")).unwrap_or_default();
    match PROJECTS.iter().find(|(_, name)| want == format!("configs/{name}.toml")) {
        Some((slug, _)) => Redirect::to(&format!("/p/{slug}/studio")),
        None => Redirect::to("/"),
    }
}

/// Told to every browser: use nothing from other sites, and send nothing to them. The host
/// may keep a page it has made (the data never changes while this version runs), so most
/// visits don't need the program at all.
async fn headers(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    let good = r.status().is_success();
    let h = r.headers_mut();
    let mut set = |name, value| h.insert(name, HeaderValue::from_static(value));
    set(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'self'",
    );
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::REFERRER_POLICY, "same-origin");
    set(header::CACHE_CONTROL, if good { "public, max-age=0, s-maxage=86400" } else { "no-store" });
    r
}

pub fn serve(host: &str, port: u16) -> Result<(), Box<dyn Error>> {
    ON.store(true, Ordering::Relaxed);
    for (_, name) in PROJECTS {
        // a missing example is found now, not by the first visitor
        let cfg = Config::load(&config(name))?;
        if !cfg.connection_queries().is_empty() {
            return Err(format!("{name} reads from a connection; the showcase only shows files").into());
        }
        crate::analysis::run(&cfg, &[]).map_err(|e| format!("{name}: {e} (make the examples first: stageflow generate --dataset office, steel and batches)"))?;
        if let Some(m) = &cfg.model {
            m.shared().map_err(|e| format!("{name}: {e}"))?;
        }
    }
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind((host, port)).await.map_err(|e| format!("can't start on {host}:{port}: {e}"))?;
        println!("stageflow showcase: http://{}   (Ctrl+C to stop)", listener.local_addr()?);
        axum::serve(listener, router()).await?;
        Ok(())
    })
}

/// The pictures on the front page, made from the example projects and built into the program.
async fn picture(UrlPath(file): UrlPath<String>) -> Response {
    let bytes: &'static [u8] = match file.as_str() {
        "both.jpg" => include_bytes!("../showcase/both.jpg"),
        "report.jpg" => include_bytes!("../showcase/report.jpg"),
        "model.jpg" => include_bytes!("../showcase/model.jpg"),
        _ => return (StatusCode::NOT_FOUND, "not found").into_response(),
    };
    ([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response()
}

/// The front page: what the idea is, a way in, and how it was made.
fn about() -> String {
    let more: String = [
        ("steel", "Steel frame", "A hall going up. The model is a glTF file, the data a SQLite database and a CSV."),
        ("brackets", "Brackets", "The small parts behind the façade, with the building drawn around them."),
        ("batches", "Factory batches", "No model at all. The same report works for anything that moves through stages."),
    ]
    .iter()
    .map(|(slug, name, text)| format!("<li><a href=\"/p/{slug}/studio\"><b>{}</b><span>{}</span></a></li>", esc(name), esc(text)))
    .collect();
    PAGE.replace("__CSS__", web::CSS).replace("__MORE__", &more)
}

const PAGE: &str = r##"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>stageflow: the report and the model on one screen</title>
<meta name="description" content="A concept: what a report tool and a 3D design tool can do together. Live demo with made-up data, built in Rust with AI-assisted coding.">
<style>__CSS__
.about{max-width:1120px;padding:28px 24px 40px;font-size:16px;line-height:1.55}
.about h1{font-size:clamp(30px,5vw,52px);line-height:1.08;letter-spacing:-.02em;max-width:15ch;margin:18px 0 16px;text-wrap:balance}
.about h2{font-size:24px;line-height:1.2;margin:0 0 8px;text-wrap:balance}.about h3{font-size:16px;margin:0 0 6px}
.about section{margin-top:64px}.about p{margin:0 0 12px;max-width:64ch}.about .lead{font-size:19px;color:var(--text-secondary);max-width:56ch}
.about .name{font-weight:600}.about .go{display:flex;flex-wrap:wrap;gap:10px;margin:22px 0 28px}
.about .go a{padding:11px 18px;border-radius:8px;text-decoration:none;border:1px solid var(--line);color:var(--text-primary);background:var(--surface-1)}
.about .go a.main{background:#1b64be;border-color:#1b64be;color:#fff;font-weight:600}.about .go a:hover{border-color:var(--text-secondary)}
.about a:focus-visible{outline:3px solid var(--series-1);outline-offset:2px}
.about img{display:block;width:100%;height:auto;border-radius:10px;border:1px solid var(--line)}
.about figure{margin:0}.sum{margin-top:16px}.about figcaption{margin-top:14px}.about figcaption p{color:var(--text-secondary)}
.sum{display:grid;grid-template-columns:1fr 1fr;gap:28px}.sum img{aspect-ratio:16/10;object-fit:cover;object-position:left top}
.both{margin-top:36px;padding-top:28px;border-top:1px solid var(--line);display:grid;grid-template-columns:1fr 1fr 1fr;gap:28px}
.both p{color:var(--text-secondary)}
.about ul.more{list-style:none;margin:16px 0 0;padding:0;border-top:1px solid var(--line)}
.about ul.more a{display:grid;grid-template-columns:180px 1fr;gap:16px;padding:14px 4px;border-bottom:1px solid var(--line);color:inherit;text-decoration:none}
.about ul.more a:hover b{text-decoration:underline}.about ul.more span{color:var(--text-secondary)}
.made{display:grid;grid-template-columns:1fr 1fr;gap:28px 48px;margin-top:20px}
.about footer{margin-top:64px;padding-top:18px;border-top:1px solid var(--line);font-size:14px}.about footer p{max-width:80ch}
@media (max-width:759px){.about{padding:18px 16px 32px}.about section{margin-top:48px}.sum,.both,.made{grid-template-columns:1fr}.about ul.more a{grid-template-columns:1fr;gap:2px}}
</style></head><body><div class="viz-root about">
<header><span class="name">stageflow</span> <span class="cs">a concept by Om Bhartiya</span>
<h1>The report and the model, on one screen</h1>
<p class="lead">A report tool like Power BI tells you how far the work is. A design tool like Revit shows you where every part sits. This is an idea of what you get when one screen does both.</p>
<p class="go"><a class="main" href="/p/office/studio">Open the live demo</a><a href="/p/office/studio#3d">Go straight to the 3D model</a></p>
<a href="/p/office/studio"><img src="/picture/both.jpg" width="1600" height="900" alt="The demo: a 3D office building coloured by progress in the middle, with key numbers above, the data on the left and charts on the right"></a></header>

<section><h2>What each side brings</h2>
<div class="sum"><figure><img src="/picture/report.jpg" width="1200" height="750" alt="The report side: progress charts, stage counts and filters" loading="lazy"><figcaption><h3>From report tools</h3><p>Key numbers, filters, charts, and the full history of every item: when it was made, packed, delivered and installed.</p></figcaption></figure>
<figure><img src="/picture/model.jpg" width="1200" height="750" alt="The design side: the building in a full-screen 3D viewer with its tools" loading="lazy"><figcaption><h3>From design tools</h3><p>The building model itself (IFC or glTF). Turn it, cut through it, measure it, hide parts, and read each part's properties.</p></figcaption></figure></div>
<div class="both"><div><h3>Pick a stage, see the place</h3><p>Click “On site” and those panels light up on the building. The number becomes a location.</p></div>
<div><h3>Pick a part, see its story</h3><p>Click one panel and get its dates, its delays and its open issues. The shape gets a history.</p></div>
<div><h3>Press Play, watch it grow</h3><p>Move through the days. The model, the numbers and the charts all change together.</p></div></div></section>

<section><h2>More examples</h2><p>The office is the main one. These show the same idea on other data.</p><ul class="more">__MORE__</ul></section>

<section><h2>How it was made with AI</h2><p>stageflow was built with AI-assisted coding. Here is who did what.</p>
<div class="made"><div><h3>Om Bhartiya</h3><p>The idea, taken from working with progress reports and building models. What to build next, how it should look and behave, and trying each version by hand.</p></div>
<div><h3>The AI assistant (Claude Code)</h3><p>Wrote the Rust code in small steps from those decisions, explained each step, and wrote the tests.</p></div>
<div><h3>How the work was checked</h3><p>More than 160 automatic tests run on every version. The dashboard and the command line must give the same numbers.</p></div>
<div><h3>What people still had to see</h3><p>Trying it by hand found what tests did not: a model that flickered at its edge, and a hologram view that was too bright on detailed buildings. Both were fixed.</p></div></div>
<p style="margin-top:20px">The server is written in Rust. So is the 3D viewer, which runs in your browser as WebAssembly.</p></section>

<footer><p>Everything here is made-up data. This demo is read-only: nothing you do is saved. The full version runs on your own computer and reads CSV, Excel, SQL databases and web APIs.</p>
<p>An independent concept, not connected with Microsoft or Autodesk. Power BI and Revit are trademarks of their owners.</p><p>stageflow · built in Rust with AI-assisted coding</p></footer>
</div></body></html>"##;

#[cfg(test)]
mod tests {
    use super::*;

    fn leads_to(config: &str) -> String {
        let r = tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(open(Query(vec![("config".into(), config.into())])));
        r.into_response().headers()[header::LOCATION].to_str().unwrap().to_string()
    }

    #[test]
    fn only_the_four_examples_can_be_opened() {
        assert_eq!(leads_to("configs/office.toml"), "/p/office/studio");
        assert_eq!(leads_to("configs\\office_brackets.toml"), "/p/brackets/studio", "as Windows writes the path");
        for other in ["", "configs/facade_pg.toml", "projects/mine/project.toml", "../configs/office.toml", "C:/x/configs/office.toml", "https://example.com"] {
            assert_eq!(leads_to(other), "/", "{other}");
        }
    }

    #[test]
    fn the_examples_read_only_files_and_every_page_link_exists() {
        for (_, name) in PROJECTS {
            assert!(Config::load(&config(name)).unwrap().connection_queries().is_empty(), "{name}");
        }
        let page = about();
        assert!(!page.contains("__"), "every placeholder is filled");
        for part in page.split("/p/").skip(1) {
            assert!(PROJECTS.iter().any(|(slug, _)| part.starts_with(&format!("{slug}/"))), "{}", &part[..20]);
        }
        let _ = router(); // panics if two routes are the same
    }
}
