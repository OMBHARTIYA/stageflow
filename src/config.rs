// Milestone 2: the config file.
//
// This is what makes stageflow a general tool. Nothing about façades or
// warehouses is written in the code: the config file says which files to read,
// which columns hold the item ID, stage and date, and the stage order.
// Power BI equivalent: the parameters and a small table of stages.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use crate::table::Table;

#[derive(Debug, Deserialize)]
pub struct Config {
    /// A title for this dataset, shown in output.
    pub name: String,
    /// CSV files. Give either [files] or [source].
    pub files: Option<Files>,
    /// Milestone 9: a SQLite database instead of CSV files.
    pub source: Option<SqlSource>,
    pub columns: Columns,
    pub stages: Stages,
    /// Which issue columns hold the category and the open/close dates.
    /// Needed only when [files] issues is set.
    pub issues: Option<IssueColumns>,
    #[serde(default)]
    pub kpi: KpiSettings,
    #[serde(default)]
    pub dashboard: DashboardSettings,
    #[serde(default)]
    pub incremental: IncrementalSettings,
    /// Milestone 8: an IFC building model whose elements are the items.
    pub model: Option<ModelSettings>,
    /// Milestone 13: more tables (daily output, quality checks, deliveries...).
    /// Each links to the items by matching values; see relations.rs.
    #[serde(default)]
    pub tables: Vec<ExtraTable>,
    /// Milestone 14: databases and web APIs, by name (see connect.rs).
    #[serde(default)]
    pub connections: std::collections::BTreeMap<String, crate::connect::Connection>,
    /// Milestone 15: one table from a connection while the others come from
    /// [files] or [source] (items in Excel, the history in a database...).
    #[serde(default)]
    pub from: FromTables,
    /// Milestone 18: other projects about the same building, shown as tabs (panels and
    /// their brackets). Each `config` is a file beside this one.
    #[serde(default)]
    pub pages: Vec<Page>,
    /// Where copies of connection data are kept (set when the config is loaded).
    #[serde(skip)]
    pub cache: PathBuf,
    /// Milestone 23: the folder the model comes from and what was found there (set when
    /// the config is loaded). While the folder has no model yet, `model` is None.
    #[serde(skip)]
    pub watched: Option<crate::watch::Watched>,
}

#[derive(Debug, Deserialize)]
pub struct Page {
    pub name: String,
    pub config: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelSettings {
    /// The IFC or glTF file. With `folder` it may be left out, or be the one to start with.
    #[serde(default)]
    pub file: PathBuf,
    /// Milestone 23: a folder a design tool saves models into. The latest one that fits
    /// the items is used (see watch.rs), and `file` then points at stageflow's copy of it.
    pub folder: Option<PathBuf>,
    /// The items column holding each item's GUID (the element's GlobalId in the model),
    /// or with `link_property`, the value of that property.
    pub guid_column: String,
    /// Milestone 13: link by an element property instead of the GlobalId, e.g.
    /// "Name", "Tag" or "Pset_Mark.Mark". Matched as text, case ignored.
    pub link_property: Option<String>,
    /// Milestone 18: another model drawn around this one as a faint ghost, only to show
    /// where things are (the building around its brackets). It is not in the data.
    pub context: Option<PathBuf>,
}

impl ModelSettings {
    /// An items value as the key it meets the elements by.
    pub fn item_key(&self, v: &str) -> String {
        if v.trim().is_empty() {
            // an element without a key has "", and nothing is not equal to nothing
            return "-".into();
        }
        match &self.link_property {
            Some(_) => text_key(v),
            None => crate::ifc::link_key(v),
        }
    }

    /// The model, read once and kept until its file changes: the studio needs it for
    /// every page, every day of the timeline and the links in the data pane. The last two
    /// are kept, so a project with two models on two pages can go back and forth.
    pub fn shared(&self) -> Result<std::sync::Arc<crate::ifc::Model>, Box<dyn Error>> {
        type Kept = (ModelSettings, std::time::SystemTime, Arc<crate::ifc::Model>);
        static LAST: std::sync::Mutex<Vec<Kept>> = std::sync::Mutex::new(Vec::new());
        let changed = fs::metadata(&self.file).and_then(|m| m.modified()).map_err(|e| format!("cannot open the model {}: {e}", self.file.display()))?;
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let same = |k: &Kept| k.0.file == self.file && k.0.link_property == self.link_property && k.0.context == self.context;
        if let Some(i) = last.iter().position(|k| same(k) && k.1 == changed) {
            last.rotate_left(i); // the one used last stands first
            return Ok(last[0].2.clone());
        }
        last.retain(|k| !same(k));
        last.truncate(1);
        let m = Arc::new(self.read()?);
        last.insert(0, (self.clone(), changed, m.clone()));
        Ok(m)
    }

    /// A name for the model's shapes as they are now: another file, a file saved again or
    /// other settings give another one.
    pub fn tag(&self) -> Option<String> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        for f in [Some(&self.file), self.context.as_ref()].into_iter().flatten() {
            let m = fs::metadata(f).ok()?;
            (f, m.modified().ok()?, m.len()).hash(&mut h);
        }
        self.link_property.hash(&mut h);
        Some(format!("\"sfm1-{:x}\"", h.finish()))
    }

    /// Read the model, with each element's `guid` set to the key it links by.
    pub fn read(&self) -> Result<crate::ifc::Model, Box<dyn Error>> {
        let mut model = crate::ifc::read_model(&self.file)?;
        if let Some(p) = &self.link_property {
            for e in &mut model.elements {
                e.guid = element_property(e, p).map(text_key).unwrap_or_default();
            }
        }
        if let Some(c) = &self.context {
            // an outline is enough to see where things are, and light to draw
            for e in crate::ifc::read_model(c)?.elements {
                let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
                for p in e.boxes.iter().flatten() {
                    for k in 0..3 {
                        (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                    }
                }
                model.elements.push(crate::ifc::Element { guid: String::new(), boxes: vec![crate::gltf::cuboid(lo, hi)], glass: vec![false], mesh: None, props: vec![], ..e });
                model.context += 1;
            }
        }
        Ok(model)
    }
}

/// Text as a link key: trimmed, case ignored ("P-01 " meets "p-01").
pub fn text_key(v: &str) -> String {
    let t = v.trim().to_lowercase();
    if t.is_empty() { t } else { format!("p:{t}") }
}

/// An element's property by name: "Name" and "Type" are the element's own,
/// the rest come from its property list, by the full name ("Text.Mark") or, when
/// no property is called that, by the name without its group ("Mark").
pub fn element_property<'a>(e: &'a crate::ifc::Element, name: &str) -> Option<&'a str> {
    match name {
        "Name" => Some(e.name.as_str()),
        "Type" if e.props.iter().all(|(k, _)| k != "Type") => Some(e.kind.as_str()),
        _ => e
            .props
            .iter()
            .find(|(k, _)| k == name)
            .or_else(|| e.props.iter().find(|(k, _)| k.strip_suffix(name).is_some_and(|set| set.ends_with('.'))))
            .map(|(_, v)| v.as_str()),
    }
    .filter(|v| !v.trim().is_empty())
}

/// Milestone 13: one more table. Only the file is needed: the link to the items
/// and the date column are found from the values when they are not given.
#[derive(Debug, Deserialize)]
pub struct ExtraTable {
    pub name: String,
    /// A CSV or Excel file, or with `sqlite` or `connection`, a table name or SELECT
    /// (for an API connection, the path after its url).
    pub file: Option<PathBuf>,
    pub sqlite: Option<PathBuf>,
    pub connection: Option<String>,
    pub query: Option<String>,
    /// This table's column that links to the items...
    pub key: Option<String>,
    /// ...and the items column it matches (default: found from the values).
    pub items_column: Option<String>,
    /// The date column, for the timeline (default: found from the values).
    pub date: Option<String>,
    pub date_format: Option<String>,
}

impl ExtraTable {
    pub fn read(&self, cfg: &Config) -> Result<Arc<Table>, Box<dyn Error>> {
        match (&self.file, &self.sqlite, &self.connection, &self.query) {
            (Some(f), _, _, _) => crate::kept::file(f),
            (None, Some(db), _, Some(q)) => crate::source::read_sqlite(db, q).map(Arc::new),
            (None, None, Some(c), Some(q)) => cfg.read_connection(c, q, false),
            _ => Err(format!("table \"{}\": give a file, or sqlite or connection with a query", self.name).into()),
        }
    }
}

/// Milestone 7: `build --incremental` keeps a copy of the events (the store) and
/// reads only the newest rows from the events file on each run.
#[derive(Debug, Deserialize)]
pub struct IncrementalSettings {
    /// Folder for the stored events, the watermark and the load log.
    /// Default: a `store` folder next to the events file.
    pub store: Option<PathBuf>,
    /// How many days before the watermark to reload on every run, to pick up
    /// late or corrected rows (Power BI: "refresh rows in the last N days").
    #[serde(default = "default_lookback_days")]
    pub lookback_days: i64,
}

impl Default for IncrementalSettings {
    fn default() -> Self {
        IncrementalSettings { store: None, lookback_days: default_lookback_days() }
    }
}

fn default_lookback_days() -> i64 {
    3
}

#[derive(Debug, Default, Deserialize)]
pub struct DashboardSettings {
    /// The item column for the 100% stacked chart (like "level" in the original
    /// report). Default: the first filter column.
    pub breakdown: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct IssueColumns {
    pub category: String,
    /// Date the issue was raised (YYYY-MM-DD).
    pub opened: String,
    /// Date it was solved; empty while open.
    pub closed: String,
    /// The issues file's ID column, when it is named differently from `item_id`.
    pub item_id: Option<String>,
    /// How the issue dates are written (default YYYY-MM-DD).
    pub date_format: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct KpiSettings {
    /// An unfinished item that has not moved for more than this many days is "stuck".
    #[serde(default = "default_stuck_days")]
    pub stuck_after_days: i64,
    /// The "today" for the KPIs (YYYY-MM-DD). If left out: the latest event date.
    pub as_of: Option<chrono::NaiveDate>,
}

impl Default for KpiSettings {
    fn default() -> Self {
        KpiSettings { stuck_after_days: default_stuck_days(), as_of: None }
    }
}

fn default_stuck_days() -> i64 {
    14
}

/// Milestone 9: the data from a SQLite database. Each of items, events and
/// issues is a SQL query (`SELECT ...`) or just a table name. The columns it
/// returns are named in [columns] and [issues], the same as for CSV files.
#[derive(Debug, Deserialize)]
pub struct SqlSource {
    /// The database file...
    pub sqlite: Option<PathBuf>,
    /// ...or, milestone 14, a connection from [connections] (a database server or
    /// an API; for an API each query is the path after its url, e.g. "/units").
    pub connection: Option<String>,
    pub items: String,
    pub events: String,
    pub issues: Option<String>,
}

/// A table read through a connection: `events = { connection = "erp", query = "..." }`.
#[derive(Debug, Clone, Deserialize)]
pub struct ConnQuery {
    pub connection: String,
    pub query: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct FromTables {
    pub items: Option<ConnQuery>,
    pub events: Option<ConnQuery>,
    pub issues: Option<ConnQuery>,
}

#[derive(Debug, Deserialize)]
pub struct Files {
    /// One row per item (unit, order, batch...). May be left out when [from] gives it.
    #[serde(default)]
    pub items: PathBuf,
    /// One row per stage an item reached, with a date.
    #[serde(default)]
    pub events: PathBuf,
    /// Optional: one row per problem, linked to an item.
    pub issues: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
pub struct Columns {
    /// The ID column, used in the items, events and issues files.
    pub item_id: String,
    /// The stage-name column in the events file.
    pub stage: String,
    /// The date column in the events file (YYYY-MM-DD).
    pub date: String,
    /// Item columns people can filter by (the slicers).
    #[serde(default)]
    pub filters: Vec<String>,
    /// Milestone 11: the events file's ID column, when it is named differently
    /// from the items file's (`item_id`).
    pub events_item_id: Option<String>,
    /// How the events dates are written, e.g. "%d.%m.%Y" (default YYYY-MM-DD).
    pub date_format: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Stages {
    /// Stage names in process order, first to last.
    pub order: Vec<String>,
    /// The stage that counts as finished.
    pub done: String,
    /// Label for items with no event yet.
    #[serde(default = "default_not_started")]
    pub not_started: String,
    /// Milestone 18: a colour of your own for a stage, e.g. Painted = "#d9a900".
    #[serde(default)]
    pub colors: std::collections::BTreeMap<String, String>,
}

/// What has not started yet: no colour.
pub const NOT_STARTED_COLOUR: &str = "#c3c9d1";
/// Done is green, whatever the stages are called.
const DONE_COLOUR: &str = "#0e8f55";
/// The stages before it, counted back from the last one, so that a short process
/// gets the strongest of them. The order matters: each was checked against its
/// neighbours for every common kind of colour blindness (nine hues can't all stay
/// apart from each other, so a stage's name and count always stand beside its colour).
const STAGE_COLOURS: [&str; 9] = ["#8fc241", "#e667a8", "#7a3fa0", "#25b0c9", "#8a5a3c", "#ee7d22", "#2f6fd0", "#b8263a", "#d9a900"];

/// Whether "#rrggbb" is a colour.
pub fn is_colour(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The colour each stage gets when none is chosen, in stage order.
pub fn default_colours(order: &[String], done: &str) -> Vec<String> {
    let others = order.iter().filter(|s| *s != done).count();
    let mut k = 0;
    order
        .iter()
        .map(|s| {
            if s == done {
                return DONE_COLOUR.to_string();
            }
            let back = others - 1 - k; // 0 for the last one before "done"
            k += 1;
            let c = STAGE_COLOURS[STAGE_COLOURS.len() - 1 - back % STAGE_COLOURS.len()];
            // more than nine: the same hues again, paler each time round
            let pale = 0.45 * (back / STAGE_COLOURS.len()).min(2) as f64;
            if pale == 0.0 { c.to_string() } else { towards_white(c, pale) }
        })
        .collect()
}

fn towards_white(c: &str, k: f64) -> String {
    let v = |i: usize| u8::from_str_radix(&c[i..i + 2], 16).unwrap_or(0) as f64;
    let m = |x: f64| (x + (255.0 - x) * k).round() as u8;
    format!("#{:02x}{:02x}{:02x}", m(v(1)), m(v(3)), m(v(5)))
}

/// Black or white: whichever is easier to read on `c`.
pub fn ink_on(c: &str) -> &'static str {
    if !is_colour(c) {
        return "#191919";
    }
    let lin = |i: usize| { let v = u8::from_str_radix(&c[i..i + 2], 16).unwrap_or(0) as f64 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
    let l = 0.2126 * lin(1) + 0.7152 * lin(3) + 0.0722 * lin(5);
    // white as soon as it reads well (4 to 1): it looks calmer on a strong colour
    if 1.05 / (l + 0.05) >= 4.0 { "#ffffff" } else { "#191919" }
}

fn default_not_started() -> String {
    "Not Started".to_string()
}

impl Config {
    /// Read a config file and check that it makes sense.
    pub fn load(path: &Path) -> Result<Config, Box<dyn Error>> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
        let mut config: Config = toml::from_str(&text)?;
        config.check()?;
        config.cache = cache_dir(path);
        if let Some((mut m, folder)) = config.model.take().map(|m| (m.clone(), m.folder)) {
            if let Some(folder) = folder {
                let state = crate::watch::State::load(&config.cache, &folder);
                let settings = m.clone();
                if let Some(c) = &state.current {
                    m.file = c.path(&config.cache);
                }
                config.watched = Some(crate::watch::Watched { folder, state, settings });
            }
            config.model = Some(m).filter(|m| !m.file.as_os_str().is_empty());
        }
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        if self.stages.order.is_empty() {
            return Err("[stages] order is empty".into());
        }
        if self.stage_number(&self.stages.done).is_none() {
            return Err(format!(
                "[stages] done = \"{}\" is not in the stage order",
                self.stages.done
            ));
        }
        for (stage, c) in &self.stages.colors {
            if !is_colour(c) {
                return Err(format!("[stages.colors] {stage} = \"{c}\": write a colour like \"#d9a900\""));
            }
            if self.stage_number(stage).is_none() && *stage != self.stages.not_started {
                return Err(format!("[stages.colors] {stage}: there is no such stage"));
            }
        }
        if self.incremental.lookback_days < 0 {
            return Err("[incremental] lookback_days cannot be negative".into());
        }
        match (&self.files, &self.source) {
            (None, None) => return Err("say where the data is: a [files] section (CSV) or a [source] section (SQLite)".into()),
            (Some(_), Some(_)) => return Err("give either [files] or [source], not both".into()),
            _ => {}
        }
        for (name, c) in &self.connections {
            c.check(name)?;
        }
        if let Some(s) = &self.source {
            match (&s.sqlite, &s.connection) {
                (None, None) | (Some(_), Some(_)) => return Err("[source]: give sqlite = \"<file>\" or connection = \"<name>\"".into()),
                (_, Some(c)) if !self.connections.contains_key(c) => return Err(format!("[source] connection = \"{c}\" is not in [connections]")),
                _ => {}
            }
        }
        for (what, f) in [("items", &self.from.items), ("events", &self.from.events), ("issues", &self.from.issues)] {
            if let Some(q) = f.as_ref().filter(|q| !self.connections.contains_key(&q.connection)) {
                return Err(format!("[from] {what}: connection = \"{}\" is not in [connections]", q.connection));
            }
        }
        if let Some(f) = &self.files {
            if f.items.as_os_str().is_empty() && self.from.items.is_none() {
                return Err("[files] items is missing (or give [from] items)".into());
            }
            if f.events.as_os_str().is_empty() && self.from.events.is_none() {
                return Err("[files] events is missing (or give [from] events)".into());
            }
        }
        for t in &self.tables {
            if let Some(c) = t.connection.as_ref().filter(|c| !self.connections.contains_key(*c)) {
                return Err(format!("table \"{}\": connection = \"{c}\" is not in [connections]", t.name));
            }
        }
        if self.model.as_ref().is_some_and(|m| m.file.as_os_str().is_empty() && m.folder.is_none()) {
            return Err("[model]: give a file, or a folder to take the latest model from".into());
        }
        if self.has_issues() && self.issues.is_none() {
            return Err("issues are given, so add an [issues] section with category, opened and closed".into());
        }
        Ok(())
    }

    /// Milestone 18: "not started" and every stage, in order, with its colour.
    pub fn stage_colours(&self) -> Vec<(String, String)> {
        let mut out = vec![(self.stages.not_started.clone(), self.stages.colors.get(&self.stages.not_started).cloned().unwrap_or(NOT_STARTED_COLOUR.into()))];
        let auto = default_colours(&self.stages.order, &self.stages.done);
        out.extend(self.stages.order.iter().zip(auto).map(|(s, c)| (s.clone(), self.stages.colors.get(s).cloned().unwrap_or(c))));
        out
    }

    pub fn stage_colour(&self, name: &str) -> String {
        self.stage_colours().into_iter().find(|c| c.0 == name).map(|c| c.1).unwrap_or(NOT_STARTED_COLOUR.into())
    }

    /// The position of a stage, counting from 1 (0 is kept for "not started").
    /// Read from the config, never hard-coded.
    pub fn stage_number(&self, name: &str) -> Option<usize> {
        self.stages.order.iter().position(|s| s == name).map(|i| i + 1)
    }

    /// The column the dashboard breaks progress down by.
    pub fn breakdown_column(&self) -> Option<&str> {
        self.dashboard.breakdown.as_deref().or(self.columns.filters.first().map(String::as_str))
    }

    /// Where `build --incremental` keeps its stored events.
    pub fn store_dir(&self) -> PathBuf {
        self.incremental.store.clone().unwrap_or_else(|| self.data_dir().join("store"))
    }

    /// The folder the data is in (the items file's or the database's), where
    /// `build` writes its `built` folder.
    pub fn data_dir(&self) -> PathBuf {
        let file = match (&self.files, &self.source) {
            (Some(f), _) if !f.items.as_os_str().is_empty() => &f.items,
            (_, Some(SqlSource { sqlite: Some(db), .. })) => db,
            // a database server or an API: build writes next to the copies
            _ => return self.cache.clone(),
        };
        file.parent().unwrap_or(Path::new(".")).to_path_buf()
    }

    // Milestone 9: everything reads its data through these three, so the rest
    // of the program does not know whether it came from CSV or SQL.

    pub fn read_items(&self) -> Result<Arc<Table>, Box<dyn Error>> {
        if let Some(q) = &self.from.items {
            return self.read_connection(&q.connection, &q.query, false);
        }
        match (&self.files, &self.source) {
            (Some(f), _) => crate::kept::file(&f.items),
            (_, Some(s)) => self.read_source(s, &s.items, false),
            _ => Err("no data source".into()),
        }
    }

    pub fn read_events(&self) -> Result<Arc<Table>, Box<dyn Error>> {
        let t = match (&self.from.events, &self.files, &self.source) {
            (Some(q), _, _) => self.read_connection(&q.connection, &q.query, false)?,
            (_, Some(f), _) => crate::kept::file(&f.events)?,
            (_, _, Some(s)) => self.read_source(s, &s.events, false)?,
            _ => return Err("no data source".into()),
        };
        let (id, format) = (self.columns.events_item_id.as_deref(), self.columns.date_format.as_deref().unwrap_or("%Y-%m-%d"));
        let how = format!("events {:?}", (id, &self.columns.item_id, &self.columns.date, format));
        Ok(crate::kept::made(&t, &how, |t| {
            rename(t, id, &self.columns.item_id)?;
            to_iso_dates(t, &[&self.columns.date], format)
        })?)
    }

    /// A [source] query: from the SQLite file, or through a connection's copy.
    fn read_source(&self, s: &SqlSource, query: &str, force: bool) -> Result<Arc<Table>, Box<dyn Error>> {
        match (&s.sqlite, &s.connection) {
            (Some(db), _) => crate::source::read_sqlite(db, query).map(Arc::new),
            (_, Some(c)) => self.read_connection(c, query, force),
            _ => Err("no data source".into()),
        }
    }

    /// Milestone 14: a query on a named connection, through its copy.
    pub fn read_connection(&self, name: &str, query: &str, force: bool) -> Result<Arc<Table>, Box<dyn Error>> {
        let c = self.connections.get(name).ok_or_else(|| format!("no connection \"{name}\""))?;
        crate::connect::read(&self.cache, name, c, query, force)
    }

    /// What the data and the model are kept in, each kind once, the model last.
    pub fn kinds(&self) -> Vec<&'static str> {
        use crate::studio::kind_of;
        let mut out = vec![];
        if let Some(f) = &self.files {
            out.extend([Some(&f.items), Some(&f.events), f.issues.as_ref()].into_iter().flatten().filter(|p| !p.as_os_str().is_empty()).map(|p| kind_of(p)));
        }
        if self.source.as_ref().is_some_and(|s| s.sqlite.is_some()) || self.tables.iter().any(|t| t.sqlite.is_some()) {
            out.push("SQLite");
        }
        out.extend(self.tables.iter().filter_map(|t| t.file.as_ref()).map(|p| kind_of(p)));
        out.extend(self.connections.values().map(|c| c.kind_label()));
        out.extend(self.model.iter().map(|m| kind_of(&m.file)));
        let mut seen = std::collections::HashSet::new();
        out.retain(|k| seen.insert(*k));
        out
    }

    /// Milestone 23: every file on this computer that a page is made from, except the
    /// model that comes from a watched folder.
    pub fn local_files(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = vec![];
        if let Some(f) = &self.files {
            out.extend([Some(&f.items), Some(&f.events), f.issues.as_ref()].into_iter().flatten().cloned());
        }
        out.extend(self.source.iter().filter_map(|s| s.sqlite.clone()));
        out.extend(self.tables.iter().flat_map(|t| [t.file.clone(), t.sqlite.clone()]).flatten());
        if let Some(m) = &self.model {
            out.extend(m.context.clone());
            if m.folder.is_none() {
                out.push(m.file.clone());
            }
        }
        let mut out: Vec<PathBuf> = out.iter().filter(|p| !p.as_os_str().is_empty()).map(|p| crate::table::split_sheet(p).0).collect();
        out.sort();
        out.dedup();
        out
    }

    /// Secrets the connections need that have no value yet.
    pub fn missing_secrets(&self) -> Vec<String> {
        let mut out: Vec<String> = self.connections.values().flat_map(|c| c.missing_secrets()).collect();
        out.sort();
        out.dedup();
        out
    }

    /// Every (connection, query) this config reads, for the refresh and the data pane.
    pub fn connection_queries(&self) -> Vec<(String, String, String)> {
        let mut out = vec![];
        for (what, f) in [("Items", &self.from.items), ("Stage history", &self.from.events), ("Issues", &self.from.issues)] {
            if let Some(q) = f {
                out.push((what.to_string(), q.connection.clone(), q.query.clone()));
            }
        }
        if let Some(SqlSource { connection: Some(c), items, events, issues, .. }) = &self.source {
            out.push(("Items".into(), c.clone(), items.clone()));
            out.push(("Stage history".into(), c.clone(), events.clone()));
            if let Some(i) = issues {
                out.push(("Issues".into(), c.clone(), i.clone()));
            }
        }
        for t in &self.tables {
            if let (Some(c), Some(q)) = (&t.connection, &t.query) {
                out.push((t.name.clone(), c.clone(), q.clone()));
            }
        }
        out
    }

    /// Fetch every connection query again: those older than their refresh time,
    /// or all with `force`. Returns the errors, by table.
    pub fn refresh(&self, force: bool) -> Vec<(String, String)> {
        let mut errs = vec![];
        for (table, c, q) in self.connection_queries() {
            let Some(conn) = self.connections.get(&c) else { continue };
            let copy_old = crate::connect::status(&self.cache, &c, conn, &q).is_none_or(|s| s.fetched + conn.refresh().as_secs() <= now_secs());
            if force || copy_old {
                if let Err(e) = crate::connect::read(&self.cache, &c, conn, &q, true) {
                    errs.push((table, e.to_string()));
                }
            }
        }
        errs
    }

    /// The issues, or None when the data has none.
    pub fn read_issues(&self) -> Result<Option<Arc<Table>>, Box<dyn Error>> {
        let t = match (&self.from.issues, &self.files, &self.source) {
            (Some(q), _, _) => self.read_connection(&q.connection, &q.query, false)?,
            (_, Some(Files { issues: Some(p), .. }), _) => crate::kept::file(p)?,
            (_, _, Some(s @ SqlSource { issues: Some(q), .. })) => self.read_source(s, q, false)?,
            _ => return Ok(None),
        };
        let Some(ic) = &self.issues else { return Ok(Some(t)) };
        let format = ic.date_format.as_deref().unwrap_or("%Y-%m-%d");
        let how = format!("issues {:?}", (&ic.item_id, &self.columns.item_id, &ic.opened, &ic.closed, format));
        Ok(Some(crate::kept::made(&t, &how, |t| {
            rename(t, ic.item_id.as_deref(), &self.columns.item_id)?;
            to_iso_dates(t, &[&ic.opened, &ic.closed], format)
        })?))
    }

    pub fn has_issues(&self) -> bool {
        self.from.issues.is_some()
            || matches!((&self.files, &self.source), (Some(Files { issues: Some(_), .. }), _) | (_, Some(SqlSource { issues: Some(_), .. })))
    }

    /// The events CSV file, for `build --incremental`, which streams it row by row.
    pub fn events_csv(&self) -> Result<&Path, String> {
        if self.from.events.is_some() {
            return Err("build --incremental reads an events CSV file; the events come from a connection, so run a full build".into());
        }
        if self.columns.events_item_id.is_some() || self.columns.date_format.is_some() {
            return Err("build --incremental reads the events file as it is: it needs the items' ID column name and YYYY-MM-DD dates; run a full build".into());
        }
        match &self.files {
            Some(f) if f.events.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) => Ok(&f.events),
            Some(_) => Err("build --incremental streams a CSV events file; for a spreadsheet, run a full build".into()),
            None => Err("build --incremental reads an events CSV file; with a [source] database, run a full build (a date filter in the events query does the same job)".into()),
        }
    }

    /// The stage number that means "finished".
    pub fn done_number(&self) -> usize {
        self.stage_number(&self.stages.done).expect("checked in load")
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Where a config's connection copies go: a setup project keeps them in its own
/// folder (projects/<name>/cache); any other config in output/cache/<config name>.
pub fn cache_dir(config: &Path) -> PathBuf {
    let dir = config.parent().unwrap_or(Path::new("."));
    let in_projects = dir.parent().and_then(|p| p.file_name()).is_some_and(|n| n == crate::setup::PROJECTS);
    if in_projects {
        dir.join("cache")
    } else {
        let stem = config.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "config".into());
        Path::new("output").join("cache").join(stem)
    }
}

/// Give column `from` the name `to` (the ID column of another file).
fn rename(t: &mut Table, from: Option<&str>, to: &str) -> Result<(), String> {
    if let Some(from) = from.filter(|f| *f != to) {
        let i = t.col(from)?;
        t.headers[i] = to.to_string();
    }
    Ok(())
}

/// The day in `v`, written as `format` with or without a time. A date that starts
/// YYYY-MM-DD is read whatever follows it: APIs and databases add times in many
/// ways ("T14:30:00.000Z", " 14:30:00+01"). The day is the one written; no time
/// zone is applied.
pub fn parse_day(v: &str, format: &str) -> Option<chrono::NaiveDate> {
    use chrono::{NaiveDate, NaiveDateTime};
    let exact = NaiveDate::parse_from_str(v, format).ok().or_else(|| NaiveDateTime::parse_from_str(v, format).ok().map(|d| d.date()));
    // "18.12.26" is not a day in the year 26: another format will fit it
    let exact = exact.filter(|d| chrono::Datelike::year(d) >= 1000);
    if exact.is_some() || !format.starts_with("%Y-%m-%d") {
        return exact;
    }
    let (day, rest) = (v.get(..10)?, v.get(10..)?);
    let time = rest.strip_prefix(['T', 't', ' '])?;
    let ok = time.len() >= 5 && time.as_bytes()[0].is_ascii_digit() && time.as_bytes()[2] == b':';
    if ok { NaiveDate::parse_from_str(day, "%Y-%m-%d").ok() } else { None }
}

/// Rewrite dates written as `format` (e.g. "%d.%m.%Y") as YYYY-MM-DD. A date
/// with a time keeps only the day. A value that doesn't fit is left as it is, so
/// the data checks count it.
pub fn to_iso_dates(t: &mut Table, columns: &[&str], format: &str) -> Result<(), String> {
    for c in columns {
        let i = t.col(c)?;
        for r in &mut t.rows {
            let v = r[i].trim();
            if v.is_empty() {
                continue;
            }
            if let Some(d) = parse_day(v, format) {
                r[i] = d.format("%Y-%m-%d").to_string();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn a_blank_never_links_and_a_property_is_found_without_its_group() {
    let m = |p: Option<&str>| ModelSettings { file: PathBuf::new(), folder: None, guid_column: "g".into(), link_property: p.map(String::from), context: None };
    let mut e = crate::ifc::Element { props: vec![("Text.Mark no".into(), "x".into()), ("Text.Mark".into(), "P-1".into())], ..Default::default() };
    assert_eq!(element_property(&e, "Mark"), Some("P-1"));
    assert_eq!(element_property(&e, "Text.Mark"), Some("P-1"));
    assert_eq!(element_property(&e, "ark"), None);
    e.guid = String::new();
    // the shapes' name changes with the file it names; a file that is not there has none
    assert!(m(None).tag().is_none());
    let tag = |f: &str, p| ModelSettings { file: f.into(), ..m(p) }.tag().unwrap();
    assert_eq!(tag("Cargo.toml", None), tag("Cargo.toml", None));
    assert!(tag("Cargo.toml", None) != tag("README.md", None) && tag("Cargo.toml", None) != tag("Cargo.toml", Some("Mark")));
    assert!(m(None).item_key(" ") != e.guid && m(Some("Mark")).item_key("") != e.guid);
}

#[cfg(test)]
pub fn test_config() -> Config {
    toml::from_str(
        r#"
        name = "test"
        [files]
        items = "items.csv"
        events = "events.csv"
        [columns]
        item_id = "id"
        stage = "stage"
        date = "date"
        filters = ["zone"]
        [stages]
        order = ["Received", "Picked", "Shipped"]
        done = "Shipped"
        "#,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_after_an_iso_date_is_left_out_however_it_is_written() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 18);
        for v in ["2026-12-18", "2026-12-18T14:30:00Z", "2026-12-18T14:30:00.123+01:00", "2026-12-18 14:30:00.123456+01", "2026-12-18 14:30"] {
            assert_eq!(parse_day(v, "%Y-%m-%d"), day, "{v}");
        }
        for v in ["2026-12-18 shipped", "2026-12-181", "2026-13-01T10:00:00Z", "18.12.2026", "2026-12-1é"] {
            assert_eq!(parse_day(v, "%Y-%m-%d"), None, "{v}");
        }
        assert_eq!(parse_day("18.12.2026", "%d.%m.%Y"), day);
        assert_eq!(parse_day("18-Dec-26", "%d-%b-%y"), day, "how Excel saves dates to CSV");
        assert_eq!(parse_day("18-12-26", "%d-%m-%Y"), None);
        assert_eq!(parse_day("18-12-26", "%d-%m-%y"), day);
    }

    #[test]
    fn every_stage_gets_a_colour_of_its_own_and_done_is_green() {
        let order: Vec<String> = ["a", "b", "c", "d", "end"].map(String::from).to_vec();
        assert_eq!(default_colours(&order, "end"), ["#ee7d22", "#2f6fd0", "#b8263a", "#d9a900", "#0e8f55"], "the strongest ones, in the checked order");
        let long: Vec<String> = (0..14).map(|i| format!("s{i}")).collect();
        let c = default_colours(&long, "s13");
        assert_eq!(c.iter().collect::<std::collections::HashSet<_>>().len(), 14, "{c:?}");
        assert!(c.iter().all(|c| is_colour(c)));
        assert_eq!((ink_on("#0e3d7e"), ink_on("#d9a900"), ink_on("#ffffff")), ("#ffffff", "#191919", "#191919"));
        let mut cfg = test_config();
        cfg.stages.colors.insert("Picked".into(), "#123456".into());
        assert_eq!(cfg.stage_colour("Picked"), "#123456");
        assert_eq!(cfg.stage_colours().len(), 4, "not started comes first");
        assert!(cfg.check().is_ok());
        cfg.stages.colors.insert("Picked".into(), "red".into());
        assert!(cfg.check().unwrap_err().contains("#d9a900"));
        cfg.stages.colors = [("Nope".to_string(), "#123456".to_string())].into();
        assert!(cfg.check().unwrap_err().contains("no such stage"));
    }

    #[test]
    fn stage_numbers_start_at_one() {
        let c = test_config();
        assert_eq!(c.stage_number("Received"), Some(1));
        assert_eq!(c.stage_number("Shipped"), Some(3));
        assert_eq!(c.stage_number("Lost"), None);
        assert_eq!(c.done_number(), 3);
        assert_eq!(c.stages.not_started, "Not Started");
    }

    #[test]
    fn other_date_formats_and_id_names_are_read_as_the_tool_expects() {
        let mut t = Table::new(vec!["Unit".into(), "When".into()]);
        t.rows = vec![vec!["1".into(), "18.12.2026".into()], vec!["2".into(), "".into()], vec!["3".into(), "soon".into()]];
        to_iso_dates(&mut t, &["When"], "%d.%m.%Y").unwrap();
        assert_eq!(t.rows.iter().map(|r| r[1].as_str()).collect::<Vec<_>>(), ["2026-12-18", "", "soon"]);
        let mut t2 = Table::new(vec!["When".into()]);
        t2.rows = vec![vec!["2026-12-18 14:30".into()]];
        to_iso_dates(&mut t2, &["When"], "%Y-%m-%d %H:%M").unwrap();
        assert_eq!(t2.rows[0][0], "2026-12-18", "a time keeps only the day");
        rename(&mut t, Some("Unit"), "id").unwrap();
        assert_eq!(t.headers[0], "id");
        assert!(rename(&mut t, Some("nope"), "id").is_err());
    }

    #[test]
    fn the_data_is_in_files_or_a_database_not_both() {
        let mut c = test_config();
        c.source = Some(SqlSource { sqlite: Some("d.db".into()), connection: None, items: "items".into(), events: "events".into(), issues: None });
        assert!(c.check().unwrap_err().contains("not both"));
        let files = c.files.take().unwrap();
        assert!(c.check().is_ok());
        assert_eq!(c.data_dir(), PathBuf::from(""));
        assert!(c.events_csv().is_err(), "incremental needs a CSV file");
        c.source = None;
        assert!(c.check().unwrap_err().contains("[source]"));
        c.files = Some(files);
        assert!(c.check().is_ok());
    }

    #[test]
    fn done_must_be_a_real_stage() {
        let mut c = test_config();
        c.stages.done = "Finished".into();
        assert!(c.check().is_err());
    }
}
