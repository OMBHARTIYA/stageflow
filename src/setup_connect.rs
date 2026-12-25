// Milestone 16: "Connect a database or API" on the setup pages, so a project can
// read a server without writing a config by hand.
//
//   /setup/connect?p=slug            a form for a new connection
//   /setup/connect?p=slug&c=name     the same, to change one
//   /secret                          a password or key typed while the server runs
//
// Saving tries the connection at once and, for a database, lists its tables, so
// the files page can offer them. The password goes into this program's memory
// only (connect::set_secret): the project's files hold `${NAME}`, and after a
// restart the studio asks for it again, or finds it in that environment variable.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Form, Query, State};
use axum::response::{Html, IntoResponse, Redirect, Response};

use crate::chart::esc;
use crate::connect::{self, Connection};
use crate::setup::{self, ConnDraft, Draft};
use crate::setup_web::{back_to, err_box, get, shell, Pairs};
use crate::web::{url_encode, AppState};

/// The environment variable that holds a connection's password or key.
pub fn secret_name(slug: &str, conn: &str) -> String {
    let up = |s: &str| s.to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>();
    format!("{}_{}_SECRET", up(slug), up(conn))
}

/// The form's boxes as a connection. `keyed`: a password or key was given (now or before).
pub fn from_form(f: &BTreeMap<String, String>, secret: &str, keyed: bool) -> Result<Connection, String> {
    let v = |k: &str| f.get(k).map(|s| s.trim()).unwrap_or("");
    let opt = |k: &str| Some(v(k).to_string()).filter(|s| !s.is_empty());
    let need = |k: &str, what: &str| if v(k).is_empty() { Err(format!("give {what}")) } else { Ok(v(k)) };
    let port = |default: &str| match v("port") {
        "" => Ok(default.to_string()),
        p if p.parse::<u16>().is_ok() => Ok(p.to_string()),
        p => Err(format!("\"{p}\" is not a port number")),
    };
    let mut c = Connection { kind: v("kind").to_string(), refresh_minutes: v("refresh").parse().ok().filter(|m| *m > 0), ..Default::default() };
    match c.kind.as_str() {
        "api" => {
            let url = need("url", "the API's address")?;
            if !url.starts_with("http://") && !url.starts_with("https://") {
                return Err("the API's address starts with https:// or http://".into());
            }
            c.url = Some(url.trim_end_matches('/').to_string());
            if keyed {
                let (header, value) = match v("auth") {
                    "header" => (need("header", "the header the key goes in, e.g. X-Api-Key")?.to_string(), format!("${{{secret}}}")),
                    _ => ("Authorization".to_string(), format!("Bearer ${{{secret}}}")),
                };
                if !header.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
                    return Err(format!("\"{header}\" can't be a header's name"));
                }
                c.headers.insert(header, value);
            }
            (c.records, c.next, c.page_param) = (opt("records"), opt("next"), opt("page_param"));
        }
        "postgres" => {
            let mut s = format!(
                "host={} port={} dbname={} user={}",
                connect::postgres_value(need("host", "the server's name or address")?),
                port("5432")?,
                connect::postgres_value(need("database", "the database's name")?),
                connect::postgres_value(need("user", "the user name")?)
            );
            if keyed {
                s += &format!(" password=${{{secret}}}");
            }
            if v("plain") == "1" {
                s += " sslmode=disable";
            }
            c.connect = Some(s);
        }
        "sqlserver" => {
            let mut s = format!(
                "server=tcp:{},{};database={}",
                need("host", "the server's name or address")?,
                port("1433")?,
                connect::ado_value(need("database", "the database's name")?)?
            );
            if v("host").contains([';', ',']) {
                return Err("give the server's name alone; its port has its own box".into());
            }
            if v("user").is_empty() {
                s += ";integrated security=true"; // the Windows account stageflow runs under
            } else {
                s += &format!(";user={}", connect::ado_value(v("user"))?);
                if keyed {
                    s += &format!(";password=${{{secret}}}");
                }
            }
            if v("plain") == "1" {
                s += ";TrustServerCertificate=true";
            }
            c.connect = Some(s);
        }
        "sqlite" => {
            let p = need("path", "the database file's path")?.trim_matches('"').to_string();
            if !std::path::Path::new(&p).is_file() {
                return Err(format!("{p}: no such file on this computer"));
            }
            c.path = Some(p.into());
        }
        _ => return Err("choose what to connect to".into()),
    }
    Ok(c)
}

/// The project's connections, for the files page: what each reaches, or what it needs.
pub fn list_card(slug: &str, d: &Draft) -> String {
    let mut h = String::from("<fieldset class=\"card wide2\"><legend>Databases and APIs <span class=\"cs\">(optional)</span></legend>");
    if d.conns.is_empty() {
        h += "<p class=\"cs\">Is the data in PostgreSQL, SQL Server, SQLite or behind a web API? Connect it here, then choose what to read in the boxes below.</p>";
    } else {
        h += "<ul class=\"plist\">";
        for (name, c) in &d.conns {
            let missing = !c.conn.missing_secrets().is_empty();
            let state = match (&c.error, missing) {
                (_, true) => "<span class=\"err\">needs its password or key again</span>".to_string(),
                (Some(e), _) => format!("<span class=\"err\">{}</span>", esc(e)),
                (None, _) if c.conn.kind == "api" => "answers".to_string(),
                (None, _) => format!("{} table{}", c.tables.len(), if c.tables.len() == 1 { "" } else { "s" }),
            };
            h += &format!(
                "<li><span class=\"kd\">{}</span><span class=\"pn\"><b>{}</b> <span class=\"cs\">{} · {state}</span></span><a class=\"reset\" href=\"/setup/connect?p={}&amp;c={}\">Change</a></li>",
                c.conn.kind_label(),
                esc(name),
                esc(&c.conn.place()),
                url_encode(slug),
                url_encode(name)
            );
        }
        h += "</ul>";
    }
    // the names the boxes below offer while typing
    h += "<datalist id=\"alltables\">";
    for (name, c) in &d.conns {
        for t in &c.tables {
            h += &format!("<option value=\"{}\" label=\"{}\">", esc(t), esc(name));
        }
    }
    h + "</datalist><p><button type=\"submit\" name=\"go\" value=\"connect\" class=\"quiet\" formnovalidate>Connect a database or API</button></p></fieldset>"
}

/// GET /setup/connect
pub async fn page(Query(q): Query<Pairs>) -> Response {
    let slug = get(&q, "p").to_string();
    if !setup::valid_slug(&slug) {
        return Redirect::to("/setup").into_response();
    }
    let d = setup::load_draft(&slug).unwrap_or_default();
    let name = get(&q, "c");
    let old = d.conns.get(name);
    let empty = BTreeMap::new();
    let f = old.map(|c| &c.form).unwrap_or(&empty);
    let v = |k: &str| esc(f.get(k).map(String::as_str).unwrap_or(""));
    let kind = f.get("kind").map(String::as_str).unwrap_or("postgres");
    let kinds: String = [("postgres", "PostgreSQL"), ("sqlserver", "SQL Server"), ("api", "Web API"), ("sqlite", "SQLite file")]
        .iter()
        .map(|(k, l)| format!("<label class=\"pick\"><input type=\"radio\" name=\"kind\" value=\"{k}\"{}> {l}</label>", if *k == kind { " checked" } else { "" }))
        .collect();
    let has_secret = old.is_some_and(|c| c.keyed);
    let secret = format!(
        "<label class=\"fl\"><span>{{what}}</span> <input type=\"password\" name=\"{{name}}\" autocomplete=\"off\" placeholder=\"{}\"></label>",
        if has_secret && old.is_some_and(|c| c.conn.missing_secrets().is_empty()) { "leave empty to keep it" } else { "" }
    );
    let secret = |what: &str, name: &str| secret.replace("{what}", what).replace("{name}", name);
    let ck = |k: &str, val: &str| if f.get(k).map(String::as_str) == Some(val) { " checked" } else { "" };
    let remove = match old {
        Some(_) if d.uses(name) => "<p class=\"cs\">The project reads from this connection, so it can't be removed now.</p>".to_string(),
        Some(_) => "<button type=\"submit\" name=\"go\" value=\"remove\" class=\"quiet\" formnovalidate>Remove</button>".to_string(),
        None => String::new(),
    };
    let body = format!(
        "{err}<p class=\"sub\">stageflow only reads. The password or key stays in this program's memory: it is not saved, and after a restart you are asked for it again \
         (or set the environment variable <code>{var}</code>).</p>\
         <form method=\"post\" action=\"/setup/connect?p={p}\" class=\"wiz conn\"><input type=\"hidden\" name=\"old\" value=\"{old_name}\">\
         <fieldset class=\"card\"><legend>What to connect to</legend><div class=\"picks\">{kinds}</div>\
         <label class=\"fl\">A short name for it <input type=\"text\" name=\"cname\" value=\"{old_name}\" placeholder=\"e.g. plant\" required></label>\
         <div class=\"k k-db\"><div class=\"row2\"><label class=\"fl\">Server <input type=\"text\" name=\"host\" value=\"{host}\" placeholder=\"e.g. 192.168.1.20 or db.company.local\"></label>\
          <label class=\"fl\">Port <input type=\"text\" name=\"port\" value=\"{port}\" placeholder=\"usual one\" inputmode=\"numeric\"></label></div>\
          <label class=\"fl\">Database <input type=\"text\" name=\"database\" value=\"{db}\"></label>\
          <label class=\"fl\"><span>User <span class=\"k-ms\">(empty: your Windows account)</span></span> <input type=\"text\" name=\"user\" value=\"{user}\" autocomplete=\"off\"></label>{db_pw}\
          <label class=\"chk\"><input type=\"checkbox\" name=\"plain\" value=\"1\"{plain}> The server is on my own network and has no official certificate</label></div>\
         <div class=\"k k-api\"><label class=\"fl\">Address <input type=\"text\" name=\"url\" value=\"{url}\" placeholder=\"https://api.example.com/v1\"></label>{api_pw}\
          <div class=\"fl\">The key is sent as<div class=\"chks\"><label class=\"chk\"><input type=\"radio\" name=\"auth\" value=\"bearer\"{bearer}> Authorization: Bearer …</label>\
          <label class=\"chk\"><input type=\"radio\" name=\"auth\" value=\"header\"{header_on}> a header called <input type=\"text\" name=\"header\" value=\"{header}\" placeholder=\"X-Api-Key\" class=\"mini\"></label></div></div>\
          <details class=\"adv\"{adv}><summary>Rows and pages (found by themselves in most APIs)</summary>\
          <label class=\"fl\">The list of rows is under the key <input type=\"text\" name=\"records\" value=\"{records}\" placeholder=\"e.g. data, or /result/items\"></label>\
          <label class=\"fl\">The next page's address is under the key <input type=\"text\" name=\"next\" value=\"{next}\" placeholder=\"e.g. next, or /links/next\"></label>\
          <label class=\"fl\">Or pages are numbered with the parameter <input type=\"text\" name=\"page_param\" value=\"{page_param}\" placeholder=\"e.g. page\"></label></details></div>\
         <div class=\"k k-file\"><label class=\"fl\">Path on this computer <input type=\"text\" name=\"path\" value=\"{path}\" placeholder=\"C:\\folder\\data.db\"></label></div>\
         <label class=\"fl\">Fetch new rows every … minutes <input type=\"text\" name=\"refresh\" value=\"{refresh}\" class=\"mini\" inputmode=\"numeric\"></label></fieldset>\
         <p class=\"acts\"><a class=\"reset\" href=\"/setup?p={p}\">Back</a> <button type=\"submit\">Test and save</button> {remove}</p></form>",
        err = err_box(get(&q, "err")),
        var = esc(&secret_name(&slug, if name.is_empty() { "name" } else { name })),
        p = url_encode(&slug),
        old_name = esc(name),
        host = v("host"),
        port = v("port"),
        db = v("database"),
        user = v("user"),
        db_pw = secret("Password", "secret_db"),
        plain = ck("plain", "1"),
        url = v("url"),
        api_pw = secret("Key or token <span class=\"cs\">(if it needs one)</span>", "secret_api"),
        bearer = if f.get("auth").map(String::as_str) == Some("header") { "" } else { " checked" },
        header_on = ck("auth", "header"),
        header = v("header"),
        adv = if ["records", "next", "page_param"].iter().any(|k| f.get(*k).is_some_and(|x| !x.is_empty())) { " open" } else { "" },
        records = v("records"),
        next = v("next"),
        page_param = v("page_param"),
        path = v("path"),
        refresh = f.get("refresh").map(|r| esc(r)).unwrap_or("15".into()),
    );
    shell(if name.is_empty() { "Connect a database or API" } else { "Change the connection" }, 1, &body).into_response()
}

/// POST /setup/connect: save it, try it, list its tables.
pub async fn post(Query(q): Query<Pairs>, Form(form): Form<Pairs>) -> Response {
    let slug = get(&q, "p").to_string();
    if !setup::valid_slug(&slug) {
        return Redirect::to("/setup").into_response();
    }
    let mut d = setup::load_draft(&slug).unwrap_or_default();
    let old = get(&form, "old").to_string();
    let to_files = || Redirect::to(&format!("/setup?p={}", url_encode(&slug))).into_response();
    if get(&form, "go") == "remove" {
        if !d.uses(&old) {
            d.conns.remove(&old);
            let _ = setup::save_draft(&slug, &d);
        }
        return to_files();
    }
    let name: String = get(&form, "cname").trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let name = name.trim_matches('_').to_string();
    let fail = |name: &str, e: &str| Redirect::to(&format!("/setup/connect?p={}&c={}&err={}", url_encode(&slug), url_encode(name), url_encode(e))).into_response();
    if name.is_empty() {
        return fail(&old, "give the connection a short name");
    }
    if name != old && d.conns.contains_key(&name) {
        return fail(&old, &format!("there is already a connection called {name}"));
    }
    // the boxes, without the secret
    let boxes: BTreeMap<String, String> = form
        .iter()
        .filter(|(k, _)| !k.starts_with("secret") && !["old", "cname", "go"].contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.trim().to_string()))
        .collect();
    let typed = get(&form, if boxes.get("kind").map(String::as_str) == Some("api") { "secret_api" } else { "secret_db" }).to_string();
    let before = d.conns.get(&old).cloned();
    let same_kind = before.as_ref().is_some_and(|b| b.form.get("kind") == boxes.get("kind"));
    let keyed = !typed.is_empty() || (same_kind && before.as_ref().is_some_and(|b| b.keyed));
    // a renamed connection keeps the variable its secret is in
    let var = before.as_ref().filter(|b| !b.secret.is_empty()).map(|b| b.secret.clone()).unwrap_or_else(|| secret_name(&slug, &name));
    let made = from_form(&boxes, &var, keyed).and_then(|c| c.check(&name).map(|_| c));
    let mut entry = ConnDraft { conn: Connection::default(), form: boxes, tables: vec![], keyed, secret: var.clone(), error: None };
    let conn = match made {
        Ok(c) => c,
        Err(e) => {
            // keep what was typed, so only the wrong box needs changing
            if before.is_none() {
                entry.error = Some(e.clone());
                entry.conn.kind = entry.form.get("kind").cloned().unwrap_or_default();
                d.conns.insert(name.clone(), entry);
                let _ = setup::save_draft(&slug, &d);
                return fail(&name, &e);
            }
            return fail(&old, &e);
        }
    };
    if !typed.is_empty() {
        connect::set_secret(&var, &typed);
    }
    entry.conn = conn.clone();
    let tried = tokio::task::spawn_blocking(move || connect::list_tables(&conn).map_err(|e| e.to_string())).await.unwrap_or_else(|_| Err("the test stopped".into()));
    match tried {
        Ok(t) => entry.tables = t,
        Err(e) => entry.error = Some(e),
    }
    let error = entry.error.clone();
    if name != old {
        d.conns.remove(&old);
        d.rename_connection(&old, &name);
    }
    d.conns.insert(name.clone(), entry);
    if let Err(e) = setup::save_draft(&slug, &d) {
        return back_to("/setup", &slug, &e.to_string());
    }
    match error {
        Some(e) => fail(&name, &e),
        None => to_files(),
    }
}

/// A box for each secret the open project still needs (on the studio).
pub fn secrets_box(missing: &[String]) -> String {
    if missing.is_empty() {
        return String::new();
    }
    let rows: String = missing
        .iter()
        .map(|m| {
            format!(
                "<form method=\"post\" action=\"/secret\"><label class=\"sl\">{0}<input type=\"hidden\" name=\"name\" value=\"{0}\"> \
                 <input type=\"password\" name=\"value\" autocomplete=\"off\" required></label> <button type=\"submit\">Use it</button></form>",
                esc(m)
            )
        })
        .collect();
    format!(
        "<section class=\"card need\"><h2>This project needs a password or key</h2><p class=\"cs\">It stays in this program's memory until it stops; it is not saved. \
         To skip this step, set the environment variable before starting stageflow.</p>{rows}</section>"
    )
}

/// POST /secret: only a name the open project is waiting for is taken.
pub async fn secret_post(State(st): State<Arc<AppState>>, Form(f): Form<Pairs>) -> Response {
    let (name, value) = (get(&f, "name"), get(&f, "value"));
    let wanted = st.current().and_then(|p| crate::config::Config::load(&p).ok()).is_some_and(|c| c.missing_secrets().iter().any(|m| m == name));
    if !wanted || value.is_empty() {
        return (axum::http::StatusCode::BAD_REQUEST, Html("no project is waiting for that".to_string())).into_response();
    }
    connect::set_secret(name, value);
    Redirect::to("/studio").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_form_becomes_a_connection_that_never_holds_the_password() {
        let var = secret_name("hall-3", "plant db");
        assert_eq!(var, "HALL_3_PLANT_DB_SECRET");
        let pg = from_form(&form(&[("kind", "postgres"), ("host", "db.local"), ("database", "my plant"), ("user", "o'neil"), ("refresh", "5")]), &var, true).unwrap();
        assert_eq!(pg.connect.as_deref(), Some(r"host=db.local port=5432 dbname='my plant' user='o\'neil' password=${HALL_3_PLANT_DB_SECRET}"));
        assert!(pg.check("plant").is_ok());
        assert_eq!((pg.missing_secrets(), pg.refresh_minutes), (vec![var.clone()], Some(5)));

        let ms = from_form(&form(&[("kind", "sqlserver"), ("host", "sql1"), ("database", "Plant"), ("user", "r"), ("plain", "1")]), &var, true).unwrap();
        assert_eq!(ms.connect.as_deref(), Some("server=tcp:sql1,1433;database=Plant;user=r;password=${HALL_3_PLANT_DB_SECRET};TrustServerCertificate=true"));
        assert!(ms.check("plant").is_ok());

        let api = from_form(&form(&[("kind", "api"), ("url", "https://h/api/"), ("auth", "header"), ("header", "X-Api-Key"), ("page_param", "page")]), &var, true).unwrap();
        assert_eq!(api.url.as_deref(), Some("https://h/api"));
        assert_eq!(api.headers["X-Api-Key"], "${HALL_3_PLANT_DB_SECRET}");
        assert!(from_form(&form(&[("kind", "api"), ("url", "https://h")]), &var, false).unwrap().headers.is_empty(), "no key given");

        for (bad, says) in [
            (form(&[("kind", "api"), ("url", "h/api")]), "https://"),
            (form(&[("kind", "postgres"), ("host", "h")]), "database"),
            (form(&[("kind", "postgres"), ("host", "h"), ("database", "d"), ("user", "u"), ("port", "x")]), "port"),
            (form(&[("kind", "sqlserver"), ("host", "h;pwd=x"), ("database", "d")]), "name alone"),
            (form(&[("kind", "sqlite"), ("path", "no/such.db")]), "no such file"),
            (form(&[]), "choose"),
        ] {
            let e = from_form(&bad, &var, false).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
    }
}
