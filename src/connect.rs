// Milestone 14: connectors. Data that lives in a database server or behind a web
// API, read into the same `Table` every file becomes, so nothing after loading
// changes (see source.rs). Power BI equivalent: Get data → SQL Server, PostgreSQL,
// Web, plus the scheduled refresh.
//
// A config names its connections once and points tables at them:
//
//   [connections.erp]
//   kind = "postgres"
//   connect = "host=db.local user=report password=${ERP_PASSWORD} dbname=plant"
//   refresh_minutes = 15
//
//   [source]
//   connection = "erp"
//   items = "SELECT * FROM units"
//
// Secrets never go in the config: `${NAME}` is read from an environment variable
// when the connection opens, and nothing shown on a page includes it.
//
// Refresh: each query's rows are kept as a CSV copy in the project's cache folder.
// A page reads the copy while it is younger than `refresh_minutes`; the server
// fetches again in the background when it is older, and "Refresh now" fetches at
// once. When a fetch fails the last copy is used and the data pane says so.
//
// Milestone 16, after a review of what can go wrong between here and a source:
// a page never waits for a slow source it has a copy of, a source that is down is
// not asked again for every page, secrets can hold any character and can be typed
// on a page (kept in memory only), and a key is never sent to another site.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::table::Table;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    /// "api", "postgres", "sqlserver" or "sqlite".
    pub kind: String,
    /// api: the base address; a table's query is added to it ("/units?size=500").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// postgres: "host=... user=... password=${VAR} dbname=..." (or a postgres:// URL);
    /// sqlserver: "server=tcp:host,1433;user=...;password=${VAR};database=...;TrustServerCertificate=true".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<String>,
    /// sqlite: the database file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// api: request headers, e.g. Authorization = "Bearer ${PLANT_TOKEN}".
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    /// api: where the rows are in the answer: a key ("data") or a JSON pointer
    /// ("/result/items"). Default: the answer itself if it is a list, else its first list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records: Option<String>,
    /// api: the key holding the next page's address ("next", "/links/next").
    /// Default: a `next` key if there is one, else the Link header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// api: for an API that numbers its pages but names no next one: the parameter
    /// ("page"). Pages 1, 2, 3... are read until one comes back empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_param: Option<String>,
    /// How old a copy may be before it is fetched again (default 15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_minutes: Option<u64>,
}

impl Connection {
    pub fn refresh(&self) -> Duration {
        Duration::from_secs(self.refresh_minutes.unwrap_or(15).max(1) * 60)
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind.as_str() {
            "api" => "API",
            "postgres" => "PostgreSQL",
            "sqlserver" => "SQL Server",
            "sqlite" => "SQLite",
            _ => "?",
        }
    }

    /// Where it points, with no secrets: the API's host and path, the database's host.
    pub fn place(&self) -> String {
        match self.kind.as_str() {
            "api" => self.url.as_deref().map(|u| u.split(['?', '#']).next().unwrap_or("").to_string()).unwrap_or_default(),
            "sqlite" => self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            _ => {
                let c = self.connect.as_deref().unwrap_or("");
                if let Some(rest) = c.strip_prefix("postgres://").or(c.strip_prefix("postgresql://")) {
                    return rest.rsplit('@').next().unwrap_or("").split('?').next().unwrap_or("").to_string();
                }
                let keys = ["host", "server", "data source", "dbname", "database", "initial catalog"];
                c.split([';', ' '])
                    .filter_map(|kv| kv.split_once('='))
                    .filter(|(k, _)| keys.contains(&k.trim().to_lowercase().as_str()))
                    .map(|(_, v)| v.trim().trim_matches(['\'', '"', '{', '}']).to_string())
                    .collect::<Vec<_>>()
                    .join(" / ")
            }
        }
    }

    pub fn check(&self, name: &str) -> Result<(), String> {
        let need = |what: &str, v: bool| if v { Ok(()) } else { Err(format!("[connections.{name}] kind = \"{}\" needs {what}", self.kind)) };
        match self.kind.as_str() {
            "api" => need("url", self.url.is_some()),
            "postgres" | "sqlserver" => need("connect (the connection string)", self.connect.is_some()),
            "sqlite" => need("path", self.path.is_some()),
            k => Err(format!("[connections.{name}] kind = \"{k}\": use api, postgres, sqlserver or sqlite")),
        }?;
        // a password written into the file would be shown to anyone who opens it
        for (h, v) in &self.headers {
            let l = h.to_lowercase();
            if ["auth", "key", "token", "secret", "cookie"].iter().any(|w| l.contains(w)) && !v.contains("${") {
                return Err(format!("[connections.{name}]: put the value of {h} in an environment variable, e.g. {h} = \"${{{}_KEY}}\"", name.to_uppercase()));
            }
        }
        let c = self.connect.as_deref().unwrap_or("").to_lowercase();
        let c = c.split('=').map(str::trim).collect::<Vec<_>>().join("=");
        // postgres://user:password@host/db
        let in_url = c.split_once("://").and_then(|(_, r)| r.split_once('@')).and_then(|(cred, _)| cred.split_once(':')).map(|(_, pw)| pw.to_string());
        if in_url.is_some_and(|pw| !pw.starts_with("${")) {
            return Err(format!("[connections.{name}]: put the password in an environment variable, e.g. postgres://user:${{{}_PASSWORD}}@host/db", name.to_uppercase()));
        }
        for key in ["password=", "pwd="] {
            if let Some(i) = c.find(key) {
                if !c[i + key.len()..].trim_start_matches(['\'', '"']).starts_with("${") {
                    return Err(format!("[connections.{name}]: put the password in an environment variable, e.g. password=${{{}_PASSWORD}}", name.to_uppercase()));
                }
            }
        }
        Ok(())
    }

    /// Every text that may hold a `${NAME}`.
    fn texts(&self) -> impl Iterator<Item = &str> {
        self.url.as_deref().into_iter().chain(self.connect.as_deref()).chain(self.headers.values().map(String::as_str))
    }

    /// The names in `${...}` that have no value yet.
    pub fn missing_secrets(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in self.texts() {
            for part in t.split("${").skip(1) {
                let name = part.split('}').next().unwrap_or("").to_string();
                if !name.is_empty() && secret(&name).is_none() && !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        out
    }
}

/// Values typed on a page while the server runs: never written to a file, gone
/// when it stops.
static SECRETS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn set_secret(name: &str, value: &str) {
    SECRETS.lock().unwrap().insert(name.to_string(), value.to_string());
    FAILED.lock().unwrap().clear(); // ask again at once
}

fn secret(name: &str) -> Option<String> {
    SECRETS.lock().unwrap().get(name).cloned().or_else(|| std::env::var(name).ok())
}

/// `${NAME}` → the environment variable NAME. A missing one is an error that
/// names it (and never shows the rest of the text, which may hold other secrets).
pub fn expand(s: &str) -> Result<String, String> {
    expand_with(s, |v, _| Ok(v.to_string()))
}

/// The same, with each value written so that its characters can't be taken for
/// part of the text around it. `quote` gets the value and the text before it.
fn expand_with(s: &str, quote: impl Fn(&str, &str) -> Result<String, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out += &rest[..i];
        let after = &rest[i + 2..];
        let end = after.find('}').ok_or("a ${ has no closing }")?;
        let name = &after[..end];
        let value = secret(name).ok_or_else(|| format!("the environment variable {name} is not set"))?;
        let value = quote(&value, &out)?;
        out += &value;
        rest = &after[end + 1..];
    }
    Ok(out + rest)
}

/// A value inside an address: everything but letters, digits and -_.~ as %XX.
fn in_url(v: &str, _: &str) -> Result<String, String> {
    Ok(crate::web::url_encode(v))
}

/// A value in a PostgreSQL "key=value" string: in single quotes, unless the text
/// already opened them.
fn in_postgres(v: &str, before: &str) -> Result<String, String> {
    let v = v.replace('\\', "\\\\").replace('\'', "\\'");
    Ok(if before.ends_with('\'') { v } else { format!("'{v}'") })
}

/// A value in a SQL Server connection string, in whichever quotes it doesn't hold.
fn in_ado(v: &str, before: &str) -> Result<String, String> {
    if !v.is_ascii() {
        return Err("a SQL Server password here can only hold plain (ASCII) characters".into());
    }
    if before.ends_with(['\'', '"', '{']) || v.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Ok(v.to_string());
    }
    match (v.contains('}'), v.contains('"'), v.contains('\'')) {
        (false, _, _) => Ok(format!("{{{v}}}")),
        (_, false, _) => Ok(format!("\"{v}\"")),
        (_, _, false) => Ok(format!("'{v}'")),
        _ => Err("a SQL Server password can't hold }, \" and ' all at once here".into()),
    }
}

/// A plain value (a host, a name) for a PostgreSQL connection string.
pub fn postgres_value(v: &str) -> String {
    let plain = !v.is_empty() && v.chars().all(|c| c.is_alphanumeric() || "._-/:".contains(c));
    if plain { v.to_string() } else { in_postgres(v, "").unwrap_or_default() }
}

/// The same for SQL Server.
pub fn ado_value(v: &str) -> Result<String, String> {
    if v.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) { Ok(v.to_string()) } else { in_ado(v, "") }
}

fn connect_string(c: &Connection) -> Result<String, String> {
    let s = c.connect.as_deref().unwrap_or("");
    match c.kind.as_str() {
        "sqlserver" => expand_with(s, in_ado),
        _ if s.contains("://") => expand_with(s, in_url),
        _ => expand_with(s, in_postgres),
    }
}

/// A single word is a table name.
fn sql_of(query: &str, quote: (char, char)) -> String {
    let q = query.trim();
    if !q.is_empty() && q.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
        let parts: Vec<String> = q.split('.').map(|p| format!("{}{p}{}", quote.0, quote.1)).collect();
        format!("SELECT * FROM {}", parts.join("."))
    } else {
        q.to_string()
    }
}

/// Fetch one query's rows, straight from the source (no copy).
pub fn fetch(c: &Connection, query: &str) -> Result<Table, Box<dyn Error>> {
    if query.trim().is_empty() && c.kind != "api" {
        return Err("say which table to read, or give a SELECT".into());
    }
    let mut t = fetch_raw(c, query)?;
    // fixed-width text columns come padded with spaces; "A-1   " must meet "A-1"
    for v in t.rows.iter_mut().flatten() {
        if v.starts_with(char::is_whitespace) || v.ends_with(char::is_whitespace) {
            *v = v.trim().to_string();
        }
    }
    t.headers = crate::table::tidy_headers(std::mem::take(&mut t.headers));
    Ok(t)
}

/// What there is to read: a database's tables and views, each written as a query
/// can name it. For an API: nothing to list, but the address is tried.
pub fn list_tables(c: &Connection) -> Result<Vec<String>, Box<dyn Error>> {
    let sql = match c.kind.as_str() {
        "api" => {
            let base = expand_with(c.url.as_deref().unwrap_or(""), in_url)?;
            // any answer means the address is right; only a refused key is an error here
            let (status, _, _) = get(&agent(c), c, &base)?;
            return if status == 401 || status == 403 { Err(refused(status).into()) } else { Ok(vec![]) };
        }
        "sqlite" => "SELECT '' AS s, name AS n FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
        _ => "SELECT table_schema AS s, table_name AS n FROM information_schema.tables WHERE table_schema NOT IN ('pg_catalog', 'information_schema', 'sys') ORDER BY table_schema, table_name",
    };
    let t = fetch(c, sql)?;
    let plain = |v: &str| v.chars().all(|c| c.is_alphanumeric() || c == '_');
    let quote = |v: &str| if c.kind == "sqlserver" { format!("[{}]", v.replace(']', "]]")) } else { format!("\"{}\"", v.replace('"', "\"\"")) };
    Ok(t.rows
        .iter()
        .map(|r| match (r[0].as_str(), r[1].as_str()) {
            ("" | "public" | "dbo", n) if plain(n) => n.to_string(),
            ("", n) => format!("SELECT * FROM {}", quote(n)),
            (s, n) if plain(s) && plain(n) => format!("{s}.{n}"),
            (s, n) => format!("SELECT * FROM {}.{}", quote(s), quote(n)),
        })
        .collect())
}

fn fetch_raw(c: &Connection, query: &str) -> Result<Table, Box<dyn Error>> {
    match c.kind.as_str() {
        "sqlite" => crate::source::read_sqlite(c.path.as_ref().ok_or("no path")?, query),
        "api" => fetch_api(c, query),
        "postgres" => {
            let (conn, sql) = (connect_string(c)?, sql_of(query, ('"', '"')));
            // postgres and tiberius run their own async runtime; a thread keeps it
            // apart from the web server's
            std::thread::spawn(move || fetch_postgres(&conn, &sql).map_err(|e| e.to_string())).join().map_err(|_| "the PostgreSQL reader stopped")?.map_err(Into::into)
        }
        "sqlserver" => {
            let (conn, sql) = (connect_string(c)?, sql_of(query, ('[', ']')));
            std::thread::spawn(move || fetch_sqlserver(&conn, &sql).map_err(|e| e.to_string())).join().map_err(|_| "the SQL Server reader stopped")?.map_err(Into::into)
        }
        k => Err(format!("unknown connection kind {k}").into()),
    }
}

/// How long to wait for a server to answer at all, and then for a whole query.
const CONNECT_WAIT: Duration = Duration::from_secs(10);
const QUERY_WAIT: Duration = Duration::from_secs(120);

fn fetch_postgres(conn: &str, sql: &str) -> Result<Table, Box<dyn Error>> {
    use postgres::SimpleQueryMessage as M;
    let tls = postgres_native_tls::MakeTlsConnector::new(native_tls::TlsConnector::new()?);
    let mut config: postgres::Config = conn.parse().map_err(|e: postgres::Error| format!("PostgreSQL connection: {}", pg_err(&e)))?;
    if config.get_connect_timeout().is_none() {
        config.connect_timeout(CONNECT_WAIT);
    }
    let mut client = config.connect(tls).map_err(|e| format!("PostgreSQL: {}", pg_err(&e)))?;
    // this program only reads: the server refuses anything else, and stops a query that hangs
    client.batch_execute("SET default_transaction_read_only = on; SET statement_timeout = '120s'").map_err(|e| format!("PostgreSQL: {}", pg_err(&e)))?;
    // the simple query protocol sends every value as text, as a CSV would hold it
    let mut table = Table::new(vec![]);
    for m in client.simple_query(sql).map_err(|e| format!("PostgreSQL: {}\n  query: {sql}", pg_err(&e)))? {
        match m {
            M::RowDescription(cols) if table.headers.is_empty() => table.headers = cols.iter().map(|c| c.name().to_string()).collect(),
            M::Row(r) => {
                if table.headers.is_empty() {
                    table.headers = r.columns().iter().map(|c| c.name().to_string()).collect();
                }
                table.rows.push((0..r.len()).map(|i| r.get(i).unwrap_or("").to_string()).collect());
            }
            _ => {}
        }
    }
    booleans_as_words(&mut table);
    Ok(table)
}

/// The server's own message ("password authentication failed for user ..."),
/// not just "db error".
fn pg_err(e: &postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => db.message().to_string(),
        None => match std::error::Error::source(e) {
            Some(s) if s.to_string().contains("certificate") => format!("{e}: {s} (for a server with its own certificate on your network, add sslmode=disable)"),
            Some(s) if e.to_string().contains(&s.to_string()) => e.to_string(),
            Some(s) => format!("{e}: {s}"),
            None => e.to_string(),
        },
    }
}

/// PostgreSQL sends a boolean as t or f; a column of only those (and empty)
/// becomes true / false, as CSV files and the other sources write it.
fn booleans_as_words(t: &mut Table) {
    for c in 0..t.headers.len() {
        let vals = || t.rows.iter().map(|r| r[c].as_str());
        if vals().any(|v| !v.is_empty()) && vals().all(|v| matches!(v, "t" | "f" | "")) {
            for r in &mut t.rows {
                r[c] = match r[c].as_str() {
                    "t" => "true".into(),
                    "f" => "false".into(),
                    _ => String::new(),
                };
            }
        }
    }
}

fn fetch_sqlserver(conn: &str, sql: &str) -> Result<Table, Box<dyn Error>> {
    use tokio_util::compat::TokioAsyncWriteCompatExt;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        // the parser's own message may quote the string, password and all
        let config = tiberius::Config::from_ado_string(conn).map_err(|_| "SQL Server: the connection string can't be read; write it like server=tcp:host,1433;user=...;password=${NAME};database=...")?;
        let addr = config.get_addr();
        let slow = |what: &str| format!("SQL Server: {addr} did not {what} in time");
        let tcp = tokio::time::timeout(CONNECT_WAIT, tokio::net::TcpStream::connect(&addr)).await.map_err(|_| slow("answer"))?.map_err(|e| format!("SQL Server at {addr}: {e}"))?;
        tcp.set_nodelay(true)?;
        let mut client = tokio::time::timeout(CONNECT_WAIT, tiberius::Client::connect(config, tcp.compat_write())).await.map_err(|_| slow("sign in"))?.map_err(|e| format!("SQL Server: {}", ms_err(&e)))?;
        // this program only reads: whatever a query might change is undone when it ends
        client.simple_query("BEGIN TRANSACTION").await.map_err(|e| format!("SQL Server: {}", ms_err(&e)))?.into_results().await?;
        let query = client.simple_query(sql);
        let mut stream = tokio::time::timeout(QUERY_WAIT, query).await.map_err(|_| slow("answer the query"))?.map_err(|e| format!("SQL Server: {}\n  query: {sql}", ms_err(&e)))?;
        let headers: Vec<String> = stream.columns().await.map_err(|e| format!("SQL Server: {}\n  query: {sql}", ms_err(&e)))?.map(|cs| cs.iter().map(|c| c.name().to_string()).collect()).unwrap_or_default();
        let rows = tokio::time::timeout(QUERY_WAIT, stream.into_first_result()).await.map_err(|_| slow("send the rows"))?.map_err(|e| format!("SQL Server: {}\n  query: {sql}", ms_err(&e)))?;
        client.simple_query("IF @@TRANCOUNT > 0 ROLLBACK").await?.into_results().await?;
        let mut table = Table::new(headers);
        for r in rows {
            table.rows.push(r.into_iter().map(|d| sql_text(&d)).collect());
        }
        Ok::<Table, Box<dyn Error>>(table)
    })
}

/// The server's own words, without the driver's codes around them.
fn ms_err(e: &tiberius::error::Error) -> String {
    match e {
        tiberius::error::Error::Server(t) => t.message().to_string(),
        tiberius::error::Error::Tls(m) => format!("{} (for a server on your own network without an official certificate, add TrustServerCertificate=true, or tick that box on the setup page)", m.split(" (os error").next().unwrap_or(m)),
        _ => e.to_string(),
    }
}

/// A SQL Server value as text, the way a CSV export would write it.
fn sql_text(d: &tiberius::ColumnData<'static>) -> String {
    use tiberius::{ColumnData as D, FromSql};
    let opt = |v: Option<String>| v.unwrap_or_default();
    match d {
        D::U8(v) => opt(v.map(|x| x.to_string())),
        D::I16(v) => opt(v.map(|x| x.to_string())),
        D::I32(v) => opt(v.map(|x| x.to_string())),
        D::I64(v) => opt(v.map(|x| x.to_string())),
        D::F32(v) => opt(v.map(|x| x.to_string())),
        D::F64(v) => opt(v.map(|x| x.to_string())),
        D::Bit(v) => opt(v.map(|x| x.to_string())),
        D::String(v) => opt(v.as_ref().map(|x| x.to_string())),
        D::Guid(v) => opt(v.map(|x| x.to_string())),
        D::Numeric(v) => opt(v.map(|x| x.to_string())),
        D::Date(_) => opt(chrono::NaiveDate::from_sql(d).ok().flatten().map(|x| x.to_string())),
        D::DateTime(_) | D::SmallDateTime(_) | D::DateTime2(_) => {
            // a midnight time is a date (Power BI shows these as dates too)
            opt(chrono::NaiveDateTime::from_sql(d).ok().flatten().map(|x| if x.time() == chrono::NaiveTime::MIN { x.date().to_string() } else { x.to_string() }))
        }
        D::DateTimeOffset(_) => opt(chrono::DateTime::<chrono::Utc>::from_sql(d).ok().flatten().map(|x| x.to_rfc3339())),
        D::Time(_) => opt(chrono::NaiveTime::from_sql(d).ok().flatten().map(|x| x.to_string())),
        D::Xml(v) => opt(v.as_ref().map(|x| x.to_string())),
        D::Binary(_) => String::new(),
    }
}

// ---- web APIs ----

/// The rows of a JSON answer: `records` names where they are; otherwise the
/// answer itself when it is a list, else its first list.
pub fn records<'a>(v: &'a serde_json::Value, at: Option<&str>) -> Result<&'a Vec<serde_json::Value>, String> {
    let found = match at {
        Some(p) if p.starts_with('/') => v.pointer(p),
        Some(k) => v.get(k),
        None if v.is_array() => Some(v),
        None => v.as_object().and_then(|o| o.values().find(|x| x.is_array())),
    };
    found.and_then(|x| x.as_array()).ok_or_else(|| match at {
        Some(p) => format!("the answer has no list at \"{p}\""),
        None => "the answer holds no list of rows; set records = \"<key>\"".into(),
    })
}

/// One record as columns: nested objects become "a.b", lists stay as JSON text.
fn flatten(prefix: &str, v: &serde_json::Value, out: &mut Vec<(String, String)>) {
    use serde_json::Value as V;
    match v {
        V::Object(o) => {
            for (k, x) in o {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, x, out);
            }
        }
        V::Null => out.push((prefix.to_string(), String::new())),
        V::String(s) => out.push((prefix.to_string(), s.clone())),
        V::Bool(b) => out.push((prefix.to_string(), b.to_string())),
        V::Number(n) => out.push((prefix.to_string(), n.to_string())),
        V::Array(_) => out.push((prefix.to_string(), v.to_string())),
    }
}

/// Records into a table; a column any record has is a column (missing values empty).
pub fn json_table(rows: &[serde_json::Value]) -> Table {
    let mut headers: Vec<String> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut flat: Vec<Vec<(String, String)>> = Vec::with_capacity(rows.len());
    for r in rows {
        let mut f = Vec::new();
        flatten(if r.is_object() { "" } else { "value" }, r, &mut f);
        for (k, _) in &f {
            if !index.contains_key(k) {
                index.insert(k.clone(), headers.len());
                headers.push(k.clone());
            }
        }
        flat.push(f);
    }
    let mut t = Table::new(headers);
    for f in flat {
        let mut row = vec![String::new(); t.headers.len()];
        for (k, v) in f {
            row[index[&k]] = v;
        }
        t.rows.push(row);
    }
    t
}

/// The next page's address: the `next` key (or pointer), or a Link header.
pub fn next_page(v: &serde_json::Value, key: Option<&str>, link: Option<&str>) -> Option<String> {
    let from_body = match key {
        Some(p) if p.starts_with('/') => v.pointer(p),
        Some(k) => v.get(k),
        None => v.get("next"),
    }
    .and_then(|x| x.as_str())
    .filter(|s| !s.is_empty())
    .map(String::from);
    from_body.or_else(|| {
        // Link: <https://x/api?page=2>; rel="next"
        link?.split(',').find(|p| p.contains("rel=\"next\"")).and_then(|p| Some(p.split('<').nth(1)?.split('>').next()?.to_string()))
    })
}

/// A page address relative to the one it came from.
fn join(base: &str, next: &str) -> String {
    if next.contains("://") {
        return next.to_string();
    }
    let origin_end = base.find("://").map(|i| i + 3 + base[i + 3..].find('/').unwrap_or(base.len() - i - 3)).unwrap_or(0);
    if next.starts_with('/') {
        format!("{}{next}", &base[..origin_end])
    } else if next.starts_with('?') {
        format!("{}{next}", base.split('?').next().unwrap_or(base))
    } else {
        let dir = base.split('?').next().unwrap_or(base);
        format!("{}/{next}", &dir[..dir.rfind('/').unwrap_or(dir.len())])
    }
}

fn agent(c: &Connection) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_WAIT))
        .timeout_global(Some(QUERY_WAIT))
        .http_status_as_error(false)
        // a key goes only to the address in the config, never on to where it points
        .max_redirects(if c.headers.is_empty() { 5 } else { 0 })
        .max_redirects_will_error(false)
        .build()
        .into()
}

fn refused(status: u16) -> String {
    format!("the API refused the request ({status}): check its key")
}

/// The scheme, host and port of an address.
fn origin(url: &str) -> &str {
    let start = url.find("://").map(|i| i + 3).unwrap_or(0);
    &url[..start + url[start..].find(['/', '?', '#']).unwrap_or(url.len() - start)]
}

/// One GET: the status, the Link header and the body. The address is shown in
/// errors without its query, which may hold a key. A busy or restarting server
/// (429, 502, 503, 504) is asked twice more, a little later each time.
fn get(agent: &ureq::Agent, c: &Connection, url: &str) -> Result<(u16, Option<String>, String), String> {
    let shown = url.split('?').next().unwrap_or("");
    let mut wait = 1;
    loop {
        let mut req = agent.get(url).header("Accept", "application/json").header("User-Agent", "stageflow");
        for (k, v) in &c.headers {
            req = req.header(k, expand(v)?);
        }
        let mut resp = req.call().map_err(|e| match &e {
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::ConnectionRefused => format!("nothing answers at {}: is it running?", origin(url)),
            ureq::Error::HostNotFound => format!("there is no server called {}: check the address", origin(url)),
            ureq::Error::Timeout(_) => format!("{} did not answer in time", origin(url)),
            _ => format!("{shown}: {e}"),
        })?;
        let status = resp.status().as_u16();
        let header = |n: &str| resp.headers().get(n).and_then(|h| h.to_str().ok()).map(String::from);
        if matches!(status, 429 | 502 | 503 | 504) && wait <= 4 {
            let asked: Option<u64> = header("retry-after").and_then(|v| v.parse().ok());
            std::thread::sleep(Duration::from_secs(asked.unwrap_or(wait).min(10)));
            wait *= 4;
            continue;
        }
        let link = header("link");
        // the reader's own limit is 10 MB, which a year of history can pass
        let body = resp.body_mut().with_config().limit(500 << 20).read_to_string().map_err(|e| format!("{shown}: {e}"))?;
        return Ok((status, link, body));
    }
}

/// `url` with `name=value` added to (or replaced in) its query.
fn with_param(url: &str, name: &str, value: usize) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut parts: Vec<String> = query.split('&').filter(|p| !p.is_empty() && p.split('=').next() != Some(name)).map(String::from).collect();
    parts.push(format!("{name}={value}"));
    format!("{base}?{}", parts.join("&"))
}

fn fetch_api(c: &Connection, query: &str) -> Result<Table, Box<dyn Error>> {
    let base = expand_with(c.url.as_deref().unwrap_or("").trim_end_matches('/'), in_url)?;
    let q = expand_with(query.trim(), in_url)?;
    let mut url = if q.is_empty() { base.to_string() } else if q.starts_with('/') || q.starts_with('?') { format!("{base}{q}") } else { format!("{base}/{q}") };
    if let Some(p) = &c.page_param {
        url = with_param(&url, p, 1);
    }
    let agent = agent(c);
    let mut all: Vec<serde_json::Value> = Vec::new();
    let mut last: Option<Vec<serde_json::Value>> = None;
    let mut seen: HashSet<String> = HashSet::new();
    for page in 1.. {
        let shown = url.split('?').next().unwrap_or("").to_string();
        if page > 1000 {
            return Err(format!("{shown}: more than 1000 pages").into());
        }
        let (status, link, body) = get(&agent, c, &url)?;
        match status {
            200..=299 => {}
            300..=399 => return Err(format!("{shown}: the API sends this request on to another address; put the final address in url").into()),
            401 | 403 => return Err(format!("{shown}: {}", refused(status)).into()),
            404 => return Err(format!("{shown}: there is nothing at this address (404)").into()),
            _ => return Err(format!("{shown}: the API answered with an error ({status})").into()),
        }
        let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| format!("{shown}: the answer is not JSON ({e})"))?;
        let rows = records(&v, c.records.as_deref()).map_err(|e| format!("{shown}: {e}"))?;
        if let Some(p) = &c.page_param {
            // an API that ignores the number sends the same page for ever
            if rows.is_empty() || last.as_ref() == Some(rows) {
                break;
            }
            all.extend(rows.iter().cloned());
            last = Some(rows.clone());
            url = with_param(&url, p, page + 1);
            continue;
        }
        all.extend(rows.iter().cloned());
        seen.insert(url.clone());
        let Some(n) = next_page(&v, c.next.as_deref(), link.as_deref()) else { break };
        let to = join(&url, &n);
        if origin(&to) != origin(&url) {
            return Err(format!("{shown}: its next page is on another site ({}), so it was not followed", origin(&to)).into());
        }
        if seen.contains(&to) {
            return Err(format!("{shown}: its pages go round in a circle").into());
        }
        url = to;
    }
    Ok(json_table(&all))
}

// ---- copies and refresh ----

/// What the data pane shows for one query.
#[derive(Debug, Clone, Default)]
#[allow(dead_code)] // connection and query: for a later list of every copy
pub struct Status {
    pub connection: String,
    pub query: String,
    pub rows: usize,
    /// When the copy in use was fetched (seconds since 1970).
    pub fetched: u64,
    /// The last fetch's error, while the older copy is in use.
    pub error: Option<String>,
    /// A fetch is running now.
    pub busy: bool,
}

/// While the web server runs, a page with an old copy shows it at once and the
/// fetch goes on behind it; the command line waits for the new rows instead.
pub static SERVING: AtomicBool = AtomicBool::new(false);
/// Copies being fetched now, so a source is never asked twice at the same time.
static BUSY: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
/// When a source last failed: it is left alone for a while, so that a page that
/// reads four tables from a server that is down doesn't wait four times.
static FAILED: LazyLock<Mutex<HashMap<PathBuf, (std::time::Instant, String)>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
const LEAVE_ALONE: Duration = Duration::from_secs(30);

static STATUS: LazyLock<Mutex<BTreeMap<PathBuf, Status>>> = LazyLock::new(|| Mutex::new(BTreeMap::new()));
/// Goes up whenever a fetch brings rows that differ from the copy: open pages
/// compare it to offer a reload.
pub static VERSION: AtomicU64 = AtomicU64::new(1);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn copy_path(cache: &Path, connection: &str, c: &Connection, query: &str) -> PathBuf {
    // FNV-1a: a short stable name for the query and the place it is asked, so a
    // connection pointed at another database never shows the old one's copy
    let place = format!("{}|{}|{}|", c.url.as_deref().unwrap_or(""), c.connect.as_deref().unwrap_or(""), c.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
    let mut h: u64 = 0xcbf29ce484222325;
    for b in place.bytes().chain(query.bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let safe: String = connection.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    cache.join(format!("{safe}-{h:016x}.csv"))
}

fn age(p: &Path) -> Option<Duration> {
    std::fs::metadata(p).ok()?.modified().ok()?.elapsed().ok()
}

/// Read a query through its copy: the copy while it is fresh, else a new fetch
/// (and the copy when that fails). `force` fetches whatever the copy's age.
pub fn read(cache: &Path, name: &str, c: &Connection, query: &str, force: bool) -> Result<Arc<Table>, Box<dyn Error>> {
    let copy = copy_path(cache, name, c, query);
    let have = copy.is_file();
    if !force {
        let fresh = age(&copy).is_some_and(|a| a < c.refresh());
        let failed = FAILED.lock().unwrap().get(&copy).filter(|(t, _)| t.elapsed() < LEAVE_ALONE).map(|(_, e)| e.clone());
        if have && (fresh || failed.is_some()) {
            return read_copy(&copy, name, query);
        }
        if let (false, Some(e)) = (have, failed) {
            return Err(e.into());
        }
        if have && SERVING.load(Ordering::Relaxed) {
            if !BUSY.lock().unwrap().contains(&copy) {
                let (cache, name, c, q) = (cache.to_path_buf(), name.to_string(), c.clone(), query.to_string());
                std::thread::spawn(move || {
                    let _ = read(&cache, &name, &c, &q, true);
                });
            }
            return read_copy(&copy, name, query);
        }
    }
    let first = BUSY.lock().unwrap().insert(copy.clone());
    if !first && have {
        return read_copy(&copy, name, query);
    }
    let got = fetch(c, query).and_then(|t| {
        std::fs::create_dir_all(cache)?;
        static N: AtomicU64 = AtomicU64::new(0);
        let tmp = copy.with_extension(format!("tmp{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        t.write_csv(&tmp)?;
        // the first copy is no news: the page that asked for it is showing it
        let same = !copy.is_file() || std::fs::read(&copy).ok() == std::fs::read(&tmp).ok();
        std::fs::rename(&tmp, &copy).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        if !same {
            VERSION.fetch_add(1, Ordering::Relaxed);
        }
        Ok(t)
    });
    BUSY.lock().unwrap().remove(&copy);
    let set = |rows: usize, fetched: u64, error: Option<String>| {
        STATUS.lock().unwrap().insert(copy.clone(), Status { connection: name.into(), query: query.into(), rows, fetched, error, busy: false });
    };
    match got {
        Ok(t) => {
            FAILED.lock().unwrap().remove(&copy);
            set(t.rows.len(), now(), None);
            Ok(Arc::new(t))
        }
        Err(e) => {
            FAILED.lock().unwrap().insert(copy.clone(), (std::time::Instant::now(), e.to_string()));
            if copy.is_file() {
                let t = crate::kept::file_with(&copy, Table::read_csv)?;
                set(t.rows.len(), modified(&copy), Some(e.to_string()));
                Ok(t)
            } else {
                set(0, 0, Some(e.to_string()));
                Err(e)
            }
        }
    }
}

fn modified(p: &Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// The copy as it is. Written by this program, so read exactly, with no guessing.
fn read_copy(copy: &Path, name: &str, query: &str) -> Result<Arc<Table>, Box<dyn Error>> {
    let t = crate::kept::file_with(copy, Table::read_csv)?;
    let mut st = STATUS.lock().unwrap();
    let s = st.entry(copy.to_path_buf()).or_insert_with(|| Status { connection: name.into(), query: query.into(), rows: 0, fetched: modified(copy), error: None, busy: false });
    s.rows = t.rows.len();
    Ok(t)
}

/// The status of one query, if it was read in this run.
pub fn status(cache: &Path, connection: &str, c: &Connection, query: &str) -> Option<Status> {
    let copy = copy_path(cache, connection, c, query);
    let mut s = STATUS.lock().unwrap().get(&copy).cloned()?;
    s.busy = BUSY.lock().unwrap().contains(&copy);
    Some(s)
}

/// "3 min ago", "14:05", "18 Dec 14:05".
pub fn when(secs: u64) -> String {
    let ago = now().saturating_sub(secs);
    if ago < 60 {
        "just now".into()
    } else if ago < 3600 {
        format!("{} min ago", ago / 60)
    } else {
        chrono::DateTime::from_timestamp(secs as i64, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%-d %b %H:%M").to_string())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_rows_become_columns_and_pages_follow_next_or_link() {
        let v = json!({"data": [{"id": 1, "where": {"block": "A", "level": 5}, "ok": true}, {"id": 2, "note": null, "tags": ["x"]}], "next": "/api/units?page=2"});
        let t = json_table(records(&v, Some("data")).unwrap());
        assert_eq!(t.headers, ["id", "where.block", "where.level", "ok", "note", "tags"]);
        assert_eq!(t.rows[0], ["1", "A", "5", "true", "", ""]);
        assert_eq!(t.rows[1], ["2", "", "", "", "", "[\"x\"]"]);
        // the first list is found without being named; a bare list is rows itself
        assert_eq!(records(&v, None).unwrap().len(), 2);
        assert_eq!(records(&json!([{"a": 1}]), None).unwrap().len(), 1);
        assert!(records(&v, Some("/result/items")).is_err());

        assert_eq!(next_page(&v, None, None).as_deref(), Some("/api/units?page=2"));
        assert_eq!(join("http://127.0.0.1:3002/api/units?page=1", "/api/units?page=2"), "http://127.0.0.1:3002/api/units?page=2");
        assert_eq!(join("http://h/api/units?page=1", "?page=3"), "http://h/api/units?page=3");
        let link = "<https://h/api?page=1>; rel=\"prev\", <https://h/api?page=3>; rel=\"next\"";
        assert_eq!(next_page(&json!({"next": null}), None, Some(link)).as_deref(), Some("https://h/api?page=3"));
        assert_eq!(next_page(&json!({"links": {"next": "p4"}}), Some("/links/next"), None).as_deref(), Some("p4"));
    }

    #[test]
    fn postgres_booleans_read_like_csv_ones() {
        let mut t = Table::new(vec!["urgent".into(), "grade".into()]);
        t.rows = vec![vec!["t".into(), "t".into()], vec!["f".into(), "A".into()], vec!["".into(), "f".into()]];
        booleans_as_words(&mut t);
        assert_eq!(t.rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["true", "false", ""]);
        assert_eq!(t.rows[0][1], "t", "a text column that has other values stays as it is");
    }

    #[test]
    fn secrets_come_from_the_environment_and_never_show() {
        std::env::set_var("STAGEFLOW_TEST_PW", "s3cret");
        assert_eq!(expand("user=a password=${STAGEFLOW_TEST_PW};").unwrap(), "user=a password=s3cret;");
        let e = expand("password=${STAGEFLOW_NOT_SET_42}").unwrap_err();
        assert!(e.contains("STAGEFLOW_NOT_SET_42") && !e.contains("password"), "{e}");

        let c = |kind: &str, connect: &str| Connection { kind: kind.into(), connect: Some(connect.into()), ..Default::default() };
        assert!(c("postgres", "host=db user=r password=plain").check("erp").unwrap_err().contains("environment variable"));
        assert!(c("postgres", "host=db user=r password=${ERP_PW}").check("erp").is_ok());
        assert!(c("postgres", "postgres://r:plain@db/plant").check("erp").is_err());
        assert!(c("postgres", "postgres://r:${ERP_PW}@db/plant").check("erp").is_ok());
        assert_eq!(c("postgres", "host=db.local user=r password=${X} dbname=plant").place(), "db.local / plant");
        assert_eq!(c("postgres", "postgres://r:${X}@db.local:5432/plant?sslmode=require").place(), "db.local:5432/plant");
        assert_eq!(c("sqlserver", "server=tcp:sql1,1433;user id=r;password=${X};database=Plant").place(), "tcp:sql1,1433 / Plant");
        assert_eq!(sql_of("dbo.units", ('[', ']')), "SELECT * FROM [dbo].[units]");
        assert_eq!(sql_of("SELECT id FROM t", ('"', '"')), "SELECT id FROM t");
    }

    #[test]
    fn a_copy_is_read_while_fresh_and_kept_when_a_fetch_fails() {
        let dir = std::env::temp_dir().join(format!("stageflow-connect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("d.db");
        let mut t = Table::new(vec!["id".into(), "v".into()]);
        t.rows = vec![vec!["1".into(), "a".into()]];
        crate::source::write_sqlite(&db, &[("t", &t)]).unwrap();
        let c = Connection { kind: "sqlite".into(), path: Some(db.clone()), refresh_minutes: Some(60), ..Default::default() };
        let cache = dir.join("cache");
        assert_eq!(read(&cache, "db", &c, "t", false).unwrap().rows.len(), 1);
        // the source changes, but the copy is fresh: the copy is read
        t.rows.push(vec!["2".into(), "b".into()]);
        crate::source::write_sqlite(&db, &[("t", &t)]).unwrap();
        assert_eq!(read(&cache, "db", &c, "t", false).unwrap().rows.len(), 1);
        let v = VERSION.load(Ordering::Relaxed);
        assert_eq!(read(&cache, "db", &c, "t", true).unwrap().rows.len(), 2, "refresh now");
        assert!(VERSION.load(Ordering::Relaxed) > v, "new rows tell open pages");
        // the source is gone: the last copy is used, and the error is kept
        std::fs::remove_file(&db).unwrap();
        assert_eq!(read(&cache, "db", &c, "t", true).unwrap().rows.len(), 2);
        let s = status(&cache, "db", &c, "t").unwrap();
        assert!(s.error.unwrap().contains("not found") && s.rows == 2);
        // another database under the same name has its own copy
        let other = Connection { path: Some(dir.join("other.db")), ..c.clone() };
        assert!(read(&cache, "db", &other, "t", false).is_err(), "not the first database's rows");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_password_can_hold_any_character() {
        let odd = r#"it's a \ =; } pw"#;
        std::env::set_var("STAGEFLOW_TEST_ODD", odd);
        let c = |kind: &str, s: &str| connect_string(&Connection { kind: kind.into(), connect: Some(s.into()), ..Default::default() }).unwrap();
        let pw = |s: &str| s.parse::<postgres::Config>().unwrap().get_password().map(|p| String::from_utf8_lossy(p).to_string());
        assert_eq!(pw(&c("postgres", "host=h user=u password=${STAGEFLOW_TEST_ODD} dbname=d")).as_deref(), Some(odd));
        assert_eq!(pw(&c("postgres", "host=h user=u password='${STAGEFLOW_TEST_ODD}' dbname=d")).as_deref(), Some(odd));
        assert_eq!(pw(&c("postgres", "postgres://u:${STAGEFLOW_TEST_ODD}@h/d")).as_deref(), Some(odd));
        let ado = c("sqlserver", "server=tcp:h,1433;user=u;password=${STAGEFLOW_TEST_ODD};database=d");
        assert!(ado.contains("password=\"it's a") && tiberius::Config::from_ado_string(&ado).is_ok(), "{ado}");
    }

    /// A small web server for one test: answers each request with `reply(path, headers)`.
    fn serve(reply: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let (status, body) = reply(&path, &head);
                let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        addr
    }

    #[test]
    fn an_api_is_read_page_by_page_and_its_errors_say_what_to_do() {
        std::env::set_var("STAGEFLOW_TEST_KEY", "k 1");
        let busy = AtomicU64::new(0);
        let url = serve(move |path, head| match path {
            "/busy" if busy.fetch_add(1, Ordering::Relaxed) == 0 => (503, String::new()),
            "/busy" => (200, r#"[{"id":5}]"#.into()),
            p if p.starts_with("/numbered") => match p.split("page=").nth(1) {
                Some("1") => (200, r#"[{"id":1},{"id":2}]"#.into()),
                Some("2") => (200, r#"[{"id":3}]"#.into()),
                _ => (200, "[]".into()),
            },
            "/away" => (200, r#"{"rows":[{"id":1}],"next":"http://elsewhere.example/p2"}"#.into()),
            "/circle" => (200, r#"{"rows":[{"id":1}],"next":"/circle"}"#.into()),
            "/keyed?key=k%201" => (200, r#"[{"id":7}]"#.into()),
            "/private" if !head.to_lowercase().contains("x-api-key: k 1") => (401, "no".into()),
            "/private" => (200, r#"[{"id":9}]"#.into()),
            _ => (404, String::new()),
        });
        let c = Connection { kind: "api".into(), url: Some(url), ..Default::default() };
        let err = |c: &Connection, q: &str| fetch(c, q).unwrap_err().to_string();
        let numbered = Connection { page_param: Some("page".into()), ..c.clone() };
        assert_eq!(fetch(&numbered, "/numbered?size=2").unwrap().rows, [["1"], ["2"], ["3"]]);
        assert_eq!(fetch(&c, "/busy").unwrap().rows, [["5"]], "a busy server is asked again");
        assert!(err(&c, "/away").contains("another site"), "a key must not follow a link off the site");
        assert!(err(&c, "/circle").contains("circle"));
        assert!(err(&c, "/nothing").contains("404"));
        assert_eq!(fetch(&c, "/keyed?key=${STAGEFLOW_TEST_KEY}").unwrap().rows, [["7"]]);
        assert!(err(&c, "/private").contains("check its key"));
        let keyed = Connection { headers: [("X-Api-Key".to_string(), "${STAGEFLOW_TEST_KEY}".to_string())].into(), ..c.clone() };
        assert_eq!(fetch(&keyed, "/private").unwrap().rows, [["9"]]);
        assert!(keyed.check("erp").is_ok() && keyed.missing_secrets().is_empty());
        let plain = Connection { headers: [("X-Api-Key".to_string(), "abc".to_string())].into(), ..c.clone() };
        assert!(plain.check("erp").unwrap_err().contains("environment variable"));
        let unset = Connection { headers: [("X-Api-Key".to_string(), "${STAGEFLOW_NOT_SET_43}".to_string())].into(), ..c.clone() };
        assert_eq!(unset.missing_secrets(), ["STAGEFLOW_NOT_SET_43"]);
        assert_eq!(origin("https://h:8443/a/b?c"), "https://h:8443");
    }

    #[test]
    fn a_source_that_is_down_is_not_asked_again_for_every_table() {
        let dir = std::env::temp_dir().join(format!("stageflow-down-{}", std::process::id()));
        let hits = std::sync::Arc::new(AtomicU64::new(0));
        let h = hits.clone();
        let url = serve(move |_, _| {
            h.fetch_add(1, Ordering::Relaxed);
            (500, String::new())
        });
        let c = Connection { kind: "api".into(), url: Some(url), ..Default::default() };
        for _ in 0..4 {
            assert!(read(&dir, "x", &c, "/t", false).unwrap_err().to_string().contains("500"));
        }
        assert_eq!(hits.load(Ordering::Relaxed), 1);
        assert!(read(&dir, "x", &c, "/t", true).is_err());
        assert_eq!(hits.load(Ordering::Relaxed), 2, "Refresh now asks again");
    }

    #[test]
    fn a_database_lists_its_tables() {
        let dir = std::env::temp_dir().join(format!("stageflow-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("d.db");
        let mut t = Table::new(vec!["id".into()]);
        t.rows = vec![vec![" A-1  ".into()]];
        crate::source::write_sqlite(&db, &[("units", &t), ("odd name", &t)]).unwrap();
        let c = Connection { kind: "sqlite".into(), path: Some(db), ..Default::default() };
        let l = list_tables(&c).unwrap();
        assert_eq!(l, ["SELECT * FROM \"odd name\"", "units"]);
        for q in l {
            assert_eq!(fetch(&c, &q).unwrap().rows, [["A-1"]], "{q}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
