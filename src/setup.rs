// Milestone 11: "Get data". Setting up a new dataset from the browser instead
// of writing a config file by hand.
//
// The setup pages (setup_web.rs) save what has been chosen so far in a draft
// (projects/<name>/setup.json). This file holds the parts that need no browser:
// - guesses: which column is the ID, the stage, the date (and how dates are
//   written), which columns make good slicers, the stage order, and which
//   items column links to the 3D model
// - writing the finished choices as a normal config file (project.toml), so a
//   project made in the browser runs exactly like one written by hand
//
// Power BI equivalent: Get Data, then the Power Query steps that pick columns,
// set types and sort the status table.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::fs;
use std::sync::Arc;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::table::Table;

/// Where projects made in the browser are kept (relative to the folder stageflow runs in).
pub const PROJECTS: &str = "projects";

/// Everything chosen on the setup pages so far.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Draft {
    pub name: String,
    // files (paths as stageflow will read them)
    pub items: String,
    pub events: String,
    pub issues: Option<String>,
    pub model: Option<String>,
    /// Milestone 23: or a folder to take the latest model from.
    #[serde(default)]
    pub model_folder: Option<String>,
    // columns
    pub item_id: String,
    pub events_item_id: String,
    pub stage: String,
    pub date: String,
    pub date_format: Option<String>,
    pub filters: Vec<String>,
    pub issues_item_id: String,
    pub category: String,
    pub opened: String,
    pub closed: String,
    pub issues_date_format: Option<String>,
    // stages
    pub order: Vec<String>,
    pub done: String,
    pub not_started: String,
    /// Milestone 18: colours chosen for stages (a stage not here keeps its usual one).
    #[serde(default)]
    pub colours: BTreeMap<String, String>,
    // the 3D model
    pub guid_column: Option<String>,
    /// Milestone 13: the element property the items column matches (None: the GlobalId).
    #[serde(default)]
    pub link_property: Option<String>,
    /// Milestone 13: more tables (paths); each links to the items by itself.
    #[serde(default)]
    pub tables: Vec<String>,
    /// Milestone 16: databases and APIs, by name...
    #[serde(default)]
    pub conns: BTreeMap<String, ConnDraft>,
    /// ...which of "items", "events" and "issues" are read from one...
    #[serde(default)]
    pub from: BTreeMap<String, FromConn>,
    /// ...and more tables read from one, with their names.
    #[serde(default)]
    pub conn_tables: Vec<(String, FromConn)>,
}

/// A connection made on the setup page. Its password is never here, only the
/// name of the variable that holds it.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ConnDraft {
    pub conn: crate::connect::Connection,
    /// What was typed, to show it again.
    pub form: BTreeMap<String, String>,
    /// The tables found when it was tested.
    pub tables: Vec<String>,
    /// It has a password or key, kept in the variable `secret`.
    pub keyed: bool,
    pub secret: String,
    /// Why the test failed.
    pub error: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct FromConn {
    pub connection: String,
    pub query: String,
}

impl Draft {
    /// True when a table is read from this connection.
    pub fn uses(&self, conn: &str) -> bool {
        self.from.values().chain(self.conn_tables.iter().map(|t| &t.1)).any(|f| f.connection == conn)
    }

    pub fn rename_connection(&mut self, old: &str, new: &str) {
        for f in self.from.values_mut().chain(self.conn_tables.iter_mut().map(|t| &mut t.1)) {
            if f.connection == old {
                f.connection = new.to_string();
            }
        }
    }

    /// Where a role's table comes from: its connection query, else its file.
    pub fn place(&self, role: &str) -> Option<String> {
        if let Some(f) = self.from.get(role) {
            return Some(format!("{}: {}", f.connection, f.query));
        }
        let file = match role {
            "items" => Some(self.items.clone()),
            "events" => Some(self.events.clone()),
            _ => self.issues.clone(),
        };
        file.filter(|f| !f.is_empty()).map(|f| Path::new(&f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(f))
    }

    pub fn has_issues(&self) -> bool {
        self.issues.is_some() || self.from.contains_key("issues")
    }

    /// Read a role's table, a connection's through its copy in the project's folder.
    pub fn read(&self, slug: &str, role: &str) -> Result<Option<Arc<Table>>, String> {
        if let Some(f) = self.from.get(role) {
            let c = self.conns.get(&f.connection).ok_or_else(|| format!("there is no connection called {}", f.connection))?;
            return crate::connect::read(&crate::config::cache_dir(&config_path(slug)), &f.connection, &c.conn, &f.query, false)
                .map(Some)
                .map_err(|e| format!("{}: {e}", f.connection));
        }
        let file = match role {
            "items" => &self.items,
            "events" => &self.events,
            _ => match &self.issues {
                Some(f) => f,
                None => return Ok(None),
            },
        };
        if file.is_empty() {
            return Err(format!("say where the {} are", if role == "events" { "stage history rows" } else { role }));
        }
        crate::kept::file(Path::new(file)).map(Some).map_err(|e| e.to_string())
    }
}

pub fn project_dir(slug: &str) -> PathBuf {
    Path::new(PROJECTS).join(slug)
}

pub fn config_path(slug: &str) -> PathBuf {
    project_dir(slug).join("project.toml")
}

/// A folder name from a project name: letters, digits and dashes.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').chars().take(40).collect::<String>();
    if s.is_empty() { "project".into() } else { s }
}

/// A slug that is not used yet.
pub fn free_slug(name: &str) -> String {
    let base = slug(name);
    let mut s = base.clone();
    let mut n = 2;
    while project_dir(&s).exists() {
        s = format!("{base}-{n}");
        n += 1;
    }
    s
}

/// True for a slug of a project that exists (also keeps "../" out of paths).
pub fn valid_slug(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && project_dir(s).join("setup.json").is_file()
}

pub fn load_draft(slug: &str) -> Result<Draft, Box<dyn Error>> {
    let text = fs::read_to_string(project_dir(slug).join("setup.json"))?;
    Ok(serde_json::from_str(&text)?)
}

pub fn save_draft(slug: &str, d: &Draft) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(project_dir(slug))?;
    fs::write(project_dir(slug).join("setup.json"), serde_json::to_string_pretty(d)?)?;
    Ok(())
}

/// A project shown on the start page.
pub struct Listed {
    pub name: String,
    pub config: PathBuf,
    /// The config's file name, which tells examples with the same name apart.
    pub file: String,
    /// What its data and model are: "Excel", "PostgreSQL", "IFC"...
    pub kinds: Vec<&'static str>,
    /// The slug, for projects made in the browser (they can be set up again).
    pub slug: Option<String>,
}

/// The examples in configs/ and the projects made in the browser.
pub fn list() -> (Vec<Listed>, Vec<Listed>) {
    let name_of = |p: &Path| -> Option<String> {
        let v: toml::Value = toml::from_str(&fs::read_to_string(p).ok()?).ok()?;
        v.get("name")?.as_str().map(String::from)
    };
    let kinds = |p: &Path| crate::config::Config::load(p).map(|c| c.kinds()).unwrap_or_default();
    let mut examples = Vec::new();
    if let Ok(rd) = fs::read_dir("configs") {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "toml") {
                let file = p.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                if crate::showcase::on() && !crate::showcase::shows(&file) {
                    continue;
                }
                let name = name_of(&p).unwrap_or_else(|| file.clone());
                examples.push(Listed { name, kinds: kinds(&p), file, config: p, slug: None });
            }
        }
    }
    let mut mine = Vec::new();
    // nobody's own projects are ever named in the showcase
    if let Some(rd) = fs::read_dir(PROJECTS).ok().filter(|_| !crate::showcase::on()) {
        for e in rd.flatten() {
            let slug = e.file_name().to_string_lossy().to_string();
            if !valid_slug(&slug) {
                continue;
            }
            let config = config_path(&slug);
            let name = load_draft(&slug).map(|d| d.name).unwrap_or_else(|_| slug.clone());
            mine.push(Listed { name, kinds: kinds(&config), file: String::new(), config, slug: Some(slug) });
        }
    }
    examples.sort_by(|a, b| (&a.name, &a.file).cmp(&(&b.name, &b.file)));
    mine.sort_by(|a, b| a.name.cmp(&b.name));
    (examples, mine)
}

// ------------------------------------------------------------------ guesses

/// The ways dates are commonly written. The first one every value fits is used.
pub const DATE_FORMATS: &[(&str, &str)] = &[
    ("%Y-%m-%d", "2026-12-18"),
    ("%d.%m.%Y", "18.12.2026"),
    ("%d/%m/%Y", "18/12/2026"),
    ("%m/%d/%Y", "12/18/2026"),
    ("%d-%m-%Y", "18-12-2026"),
    ("%d-%b-%y", "18-Dec-26"),
    ("%d-%m-%y", "18-12-26"),
    ("%Y/%m/%d", "2026/12/18"),
    ("%Y-%m-%d %H:%M:%S", "2026-12-18 14:30:00"),
    ("%Y-%m-%d %H:%M", "2026-12-18 14:30"),
    ("%Y-%m-%dT%H:%M:%S", "2026-12-18T14:30:00"),
    ("%d.%m.%Y %H:%M", "18.12.2026 14:30"),
    ("%d/%m/%Y %H:%M", "18/12/2026 14:30"),
    ("%m/%d/%Y %H:%M", "12/18/2026 14:30"),
];

use crate::config::parse_day;

fn values<'a>(t: &'a Table, c: usize) -> impl Iterator<Item = &'a str> {
    t.rows.iter().map(move |r| r.get(c).map(|s| s.trim()).unwrap_or(""))
}

/// How a column's dates are written, if it holds dates (at least 95% of its
/// non-empty values fit one format, and it has some).
pub fn date_format(t: &Table, col: &str) -> Option<&'static str> {
    let c = t.col(col).ok()?;
    let filled: Vec<&str> = values(t, c).filter(|v| !v.is_empty()).take(2000).collect();
    if filled.is_empty() {
        return None;
    }
    DATE_FORMATS.iter().map(|(f, _)| *f).find(|f| {
        let ok = filled.iter().filter(|v| parse_day(v, f).is_some()).count();
        ok * 100 >= filled.len() * 95
    })
}

fn distinct(t: &Table, c: usize) -> usize {
    values(t, c).filter(|v| !v.is_empty()).collect::<HashSet<_>>().len()
}

fn named(h: &str, words: &[&str]) -> bool {
    let h = h.to_lowercase();
    words.iter().any(|w| h.contains(w))
}

/// Named like an ID, by whole words: "item_id", "ItemID", "Module ref", "mark",
/// but not "gridline" (which only has the letters "id" inside).
fn id_named(h: &str) -> bool {
    h.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| ["id", "code", "number", "nr", "no", "key", "ref", "mark", "tag"].contains(&w) || (w.len() > 2 && w.ends_with("id")))
}

/// The ID column: a column with a different, filled value in every row,
/// preferring one named like an ID. Given the stage history, first the column whose values the
/// history uses most: two columns may both be unique (a mark and a grid position),
/// but only one is what the other tables name the items by.
pub fn guess_id_for(t: &Table, events: Option<&Table>) -> Option<String> {
    let unique = |c: usize| t.rows.iter().all(|r| !r[c].trim().is_empty()) && distinct(t, c) == t.rows.len();
    let cols: Vec<usize> = (0..t.headers.len()).filter(|&c| unique(c)).collect();
    let used = |c: usize| -> usize {
        let Some(e) = events else { return 0 };
        let ids: HashSet<&str> = values(t, c).collect();
        (0..e.headers.len()).map(|k| values(e, k).filter(|v| ids.contains(v)).count()).max().unwrap_or(0)
    };
    let best = cols.iter().map(|&c| used(c)).max().unwrap_or(0);
    let cols: Vec<usize> = if best > 0 { cols.into_iter().filter(|&c| used(c) == best).collect() } else { cols };
    cols.iter()
        .copied()
        .find(|&c| id_named(&t.headers[c]))
        .or(cols.first().copied())
        .map(|c| t.headers[c].clone())
}

/// A column in `other` that holds the same IDs as `ids` (most values found),
/// preferring the same name.
pub fn guess_link(other: &Table, ids: &HashSet<String>, same_name: &str) -> Option<String> {
    if other.headers.iter().any(|h| h == same_name) {
        return Some(same_name.to_string());
    }
    (0..other.headers.len())
        .map(|c| (c, values(other, c).filter(|v| ids.contains(*v)).count()))
        .filter(|(_, n)| *n > 0)
        .max_by_key(|(_, n)| *n)
        .map(|(c, _)| other.headers[c].clone())
}

/// A date column, preferring names with one of `words`.
pub fn guess_date(t: &Table, words: &[&str], not: &[&str]) -> Option<String> {
    let dates: Vec<&String> = t.headers.iter().filter(|h| !not.contains(&h.as_str()) && date_format(t, h).is_some()).collect();
    dates.iter().find(|h| named(h, words)).or(dates.first()).map(|h| h.to_string())
}

/// A text column with a few repeated values (a stage, a category), preferring
/// names with one of `words`.
pub fn guess_category(t: &Table, words: &[&str], not: &[&str]) -> Option<String> {
    let ok: Vec<usize> = (0..t.headers.len())
        .filter(|&c| !not.contains(&t.headers[c].as_str()) && date_format(t, &t.headers[c]).is_none())
        .filter(|&c| {
            let n = distinct(t, c);
            (1..=60).contains(&n) && values(t, c).any(|v| v.parse::<f64>().is_err() && !v.is_empty())
        })
        .collect();
    // a well-named column may be all different in a small file; an unnamed one must repeat
    let repeats = |c: usize| (2..t.rows.len()).contains(&distinct(t, c));
    ok.iter()
        .copied()
        .find(|&c| named(&t.headers[c], words))
        .or(ok.iter().copied().find(|&c| repeats(c)))
        .map(|c| t.headers[c].clone())
}

/// A column of measurements (every value a number, some with decimals), like
/// a height or a weight: a poor slicer even with few values.
fn measured(t: &Table, col: &str) -> bool {
    let Ok(c) = t.col(col) else { return false };
    let filled: Vec<&str> = values(t, c).filter(|v| !v.is_empty()).collect();
    let numbers = !filled.is_empty() && filled.iter().all(|v| v.parse::<f64>().is_ok());
    // decimals, or whole numbers in a column named for a unit ("weight_kg", "Length mm")
    numbers
        && (filled.iter().any(|v| v.contains('.'))
            || col.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| {
                ["kg", "t", "m", "mm", "cm", "m2", "m3", "weight", "length", "width", "height", "area", "volume", "cost", "price"].contains(&w)
            }))
}

/// Item columns that make good slicers: a few repeated values each (2 to 40),
/// not the ID and not dates; at most six, fewest values first.
pub fn guess_filters(items: &Table, id: &str) -> Vec<String> {
    let mut ok: Vec<(usize, &String)> = items
        .headers
        .iter()
        .enumerate()
        .filter(|(_, h)| h.as_str() != id && date_format(items, h).is_none() && !measured(items, h))
        .map(|(c, h)| (distinct(items, c), h))
        .filter(|(n, _)| (2..=40).contains(n) && *n < items.rows.len())
        .collect();
    ok.sort_by_key(|(n, _)| *n);
    ok.into_iter().take(6).map(|(_, h)| h.clone()).collect()
}

/// Each stage with its number of events and their middle (median) date, in the
/// order items go through them. Milestone 25: the order comes from each item's own
/// path (did more items reach A before B, or B before A?), because the middle dates
/// of all items together lie days apart at most when many items are on their way at
/// once. Stages no item went through both of are compared by their middle date.
pub fn stage_order(events: &Table, item: &str, stage: &str, date: &str, format: Option<&str>) -> Result<Vec<(String, usize, Option<NaiveDate>)>, String> {
    use chrono::Datelike;
    let (i, s, d) = (events.col(item)?, events.col(stage)?, events.col(date)?);
    let f = format.unwrap_or("%Y-%m-%d");
    let mut by: HashMap<&str, Vec<i64>> = HashMap::new();
    // each item's stages, with the first day (then the first row) it reached them
    let mut paths: HashMap<&str, HashMap<&str, (i64, usize)>> = HashMap::new();
    for (row, r) in events.rows.iter().enumerate() {
        let name = r[s].trim();
        if name.is_empty() {
            continue;
        }
        let days = by.entry(name).or_default();
        if let Some(day) = parse_day(r[d].trim(), f) {
            let day = day.num_days_from_ce() as i64;
            days.push(day);
            let first = paths.entry(r[i].trim()).or_default().entry(name).or_insert((day, row));
            *first = (*first).min((day, row));
        }
    }
    let mut out: Vec<(String, usize, i64)> = by
        .into_iter()
        .map(|(name, mut days)| {
            days.sort();
            let mid = days.get(days.len() / 2).copied().unwrap_or(i64::MAX);
            (name.to_string(), days.len(), mid)
        })
        .collect();
    out.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)));
    // a column with this many values is not a stage column: the page says so
    if out.len() <= 60 {
        let at: HashMap<&str, usize> = out.iter().enumerate().map(|(k, o)| (o.0.as_str(), k)).collect();
        let n = out.len();
        // before[a][b]: how many items reached a on an earlier day than b, and on
        // the same day but in an earlier row
        let mut before = vec![vec![(0usize, 0usize); n]; n];
        for (id, path) in &paths {
            if id.is_empty() {
                continue;
            }
            let steps: Vec<(usize, (i64, usize))> = path.iter().map(|(name, first)| (at[name], *first)).collect();
            for (a, x) in &steps {
                for (b, y) in &steps {
                    if x.0 < y.0 {
                        before[*a][*b].0 += 1;
                    } else if x.0 == y.0 && x.1 < y.1 {
                        before[*a][*b].1 += 1;
                    }
                }
            }
        }
        // a stage's place: how many of the others usually come before it
        let mut placed: Vec<(usize, usize)> = (0..n)
            .map(|a| {
                let earlier = (0..n).filter(|&b| b != a && before[b][a].cmp(&before[a][b]).then(a.cmp(&b)).is_gt()).count();
                (earlier, a)
            })
            .collect();
        placed.sort();
        out = placed.into_iter().map(|(_, a)| out[a].clone()).collect();
    }
    Ok(out.into_iter().map(|(n, c, mid)| (n, c, NaiveDate::from_num_days_from_ce_opt(mid as i32).filter(|_| mid != i64::MAX))).collect())
}

/// For each items column: how many of its values are the link key of an element
/// in the model (an IFC GlobalId written as 22 characters or as 32 hex digits;
/// a glTF node's name).
pub fn link_counts(items: &Table, model_guids: &HashSet<String>) -> Vec<(String, usize)> {
    let key = |v: &str| -> Option<String> {
        let k = crate::ifc::link_key(v);
        (!k.is_empty()).then_some(k)
    };
    items
        .headers
        .iter()
        .enumerate()
        .map(|(c, h)| (h.clone(), values(items, c).filter_map(key).filter(|k| model_guids.contains(k)).count()))
        .collect()
}

/// Milestone 13: every way the items could meet the model's elements: an items
/// column against the GlobalId (property None) or against an element property
/// ("Name", "Tag", "Pset_X.Mark"), with how many items find an element. Best first.
pub fn model_links(items: &Table, model: &crate::ifc::Model) -> Vec<(String, Option<String>, usize)> {
    use crate::config::{element_property, text_key};
    let guids: HashSet<String> = model.elements.iter().map(|e| e.guid.clone()).collect();
    let mut out: Vec<(String, Option<String>, usize)> = link_counts(items, &guids).into_iter().map(|(c, n)| (c, None, n)).collect();
    let mut props: Vec<String> = vec!["Name".into()];
    for e in &model.elements {
        for (k, _) in &e.props {
            if !props.contains(k) {
                props.push(k.clone());
            }
        }
    }
    for p in props {
        let marks: Vec<String> = model.elements.iter().filter_map(|e| element_property(e, &p)).map(text_key).collect();
        let keys: HashSet<&String> = marks.iter().collect();
        // a property elements share (a type, a storey) can't tell them apart. Only those
        // that have it count: a model often holds more than the parts being tracked
        if keys.len() * 2 < marks.len() {
            continue;
        }
        for (c, h) in items.headers.iter().enumerate() {
            // an items column whose values repeat (a level, a type) names groups, not elements
            let filled: Vec<&str> = values(items, c).filter(|v| !v.trim().is_empty()).collect();
            if filled.iter().collect::<HashSet<_>>().len() * 2 < filled.len() {
                continue;
            }
            // measurements (a weight, a length) can match by chance; marks are not decimals
            if !filled.is_empty() && filled.iter().all(|v| v.trim().parse::<f64>().is_ok()) && filled.iter().any(|v| v.contains('.')) {
                continue;
            }
            let n = values(items, c).filter(|v| !v.trim().is_empty() && keys.contains(&text_key(v))).count();
            out.push((h.clone(), Some(p.clone()), n));
        }
    }
    out.retain(|l| l.2 > 0);
    // more matches first; at a tie the GlobalId, then the element's own Name and Tag
    let rank = |p: &Option<String>| match p.as_deref() {
        None => 0,
        Some("Name") => 1,
        Some("Tag") => 2,
        _ => 3,
    };
    out.sort_by(|a, b| b.2.cmp(&a.2).then(rank(&a.1).cmp(&rank(&b.1))));
    out
}

/// How many of a column's filled values `format` reads as dates, of how many.
pub fn dates_read(t: &Table, col: &str, format: &str) -> (usize, usize) {
    let Ok(c) = t.col(col) else { return (0, 0) };
    let filled: Vec<&str> = values(t, c).filter(|v| !v.is_empty()).collect();
    (filled.iter().filter(|v| parse_day(v, format).is_some()).count(), filled.len())
}

/// Fill in guesses for every column choice that is still empty.
pub fn guess_columns(d: &mut Draft, items: &Table, events: &Table, issues: Option<&Table>) {
    if d.item_id.is_empty() {
        d.item_id = guess_id_for(items, Some(events)).unwrap_or_else(|| items.headers.first().cloned().unwrap_or_default());
    }
    let ids: HashSet<String> = items.col(&d.item_id).map(|c| values(items, c).map(String::from).collect()).unwrap_or_default();
    if d.events_item_id.is_empty() {
        d.events_item_id = guess_link(events, &ids, &d.item_id).unwrap_or_default();
    }
    if d.date.is_empty() {
        d.date = guess_date(events, &["date", "day", "time", "when", "data"], &[&d.events_item_id]).unwrap_or_default();
    }
    if d.date_format.is_none() {
        d.date_format = date_format(events, &d.date).map(String::from);
    }
    if d.stage.is_empty() {
        d.stage = guess_category(events, &["stage", "status", "step", "phase", "state", "etap"], &[&d.events_item_id, &d.date]).unwrap_or_default();
    }
    if d.filters.is_empty() {
        d.filters = guess_filters(items, &d.item_id);
    }
    if let Some(iss) = issues {
        if d.issues_item_id.is_empty() {
            d.issues_item_id = guess_link(iss, &ids, &d.item_id).unwrap_or_default();
        }
        if d.opened.is_empty() {
            d.opened = guess_date(iss, &["creat", "open", "raised", "report", "start"], &[]).unwrap_or_default();
        }
        if d.closed.is_empty() {
            d.closed = guess_date(iss, &["solv", "clos", "resol", "fix", "end", "done"], &[&d.opened]).unwrap_or_default();
        }
        if d.issues_date_format.is_none() {
            d.issues_date_format = date_format(iss, &d.opened).map(String::from);
        }
        if d.category.is_empty() {
            d.category = guess_category(iss, &["categ", "type", "kind", "reason", "problem"], &[&d.issues_item_id, &d.opened, &d.closed]).unwrap_or_default();
        }
    }
}

// ------------------------------------------------------------------ the config

/// The finished choices as a config file, the same format as one written by hand.
pub fn config_text(d: &Draft) -> Result<String, Box<dyn Error>> {
    use toml::Value;
    let s = |v: &str| Value::String(v.to_string());
    let mut root = toml::Table::new();
    root.insert("name".into(), s(&d.name));

    let mut files = toml::Table::new();
    for (role, file) in [("items", Some(&d.items)), ("events", Some(&d.events)), ("issues", d.issues.as_ref())] {
        if let Some(f) = file.filter(|f| !f.is_empty() && !d.from.contains_key(role)) {
            files.insert(role.into(), s(f));
        }
    }
    root.insert("files".into(), Value::Table(files));
    let from_conn = |f: &FromConn| {
        let mut t = toml::Table::new();
        t.insert("connection".into(), s(&f.connection));
        t.insert("query".into(), s(&f.query));
        t
    };
    if !d.from.is_empty() {
        root.insert("from".into(), Value::Table(d.from.iter().map(|(role, f)| (role.clone(), Value::Table(from_conn(f)))).collect()));
    }
    let used: toml::Table = d.conns.iter().filter(|(n, _)| d.uses(n)).map(|(n, c)| Ok((n.clone(), Value::try_from(&c.conn)?))).collect::<Result<_, toml::ser::Error>>()?;
    if !used.is_empty() {
        root.insert("connections".into(), Value::Table(used));
    }

    let mut cols = toml::Table::new();
    cols.insert("item_id".into(), s(&d.item_id));
    cols.insert("stage".into(), s(&d.stage));
    cols.insert("date".into(), s(&d.date));
    cols.insert("filters".into(), Value::Array(d.filters.iter().map(|f| s(f)).collect()));
    if d.events_item_id != d.item_id && !d.events_item_id.is_empty() {
        cols.insert("events_item_id".into(), s(&d.events_item_id));
    }
    if let Some(f) = d.date_format.as_deref().filter(|f| *f != "%Y-%m-%d") {
        cols.insert("date_format".into(), s(f));
    }
    root.insert("columns".into(), Value::Table(cols));

    let mut st = toml::Table::new();
    st.insert("order".into(), Value::Array(d.order.iter().map(|o| s(o)).collect()));
    st.insert("done".into(), s(&d.done));
    st.insert("not_started".into(), s(if d.not_started.trim().is_empty() { "Not Started" } else { d.not_started.trim() }));
    // only what differs from the usual colours, and only for stages that are used
    let auto = crate::config::default_colours(&d.order, &d.done);
    let own: toml::Table = d.order.iter().zip(&auto).filter_map(|(n, a)| d.colours.get(n).filter(|c| *c != a && crate::config::is_colour(c)).map(|c| (n.clone(), s(c)))).collect();
    if !own.is_empty() {
        st.insert("colors".into(), Value::Table(own));
    }
    root.insert("stages".into(), Value::Table(st));

    if d.has_issues() {
        let mut iss = toml::Table::new();
        iss.insert("category".into(), s(&d.category));
        iss.insert("opened".into(), s(&d.opened));
        iss.insert("closed".into(), s(&d.closed));
        if d.issues_item_id != d.item_id && !d.issues_item_id.is_empty() {
            iss.insert("item_id".into(), s(&d.issues_item_id));
        }
        if let Some(f) = d.issues_date_format.as_deref().filter(|f| *f != "%Y-%m-%d") {
            iss.insert("date_format".into(), s(f));
        }
        root.insert("issues".into(), Value::Table(iss));
    }
    if let (Some((key, place)), Some(g)) = (d.model_folder.as_ref().map(|f| ("folder", f)).or(d.model.as_ref().map(|m| ("file", m))), &d.guid_column) {
        let mut model = toml::Table::new();
        model.insert(key.into(), s(place));
        model.insert("guid_column".into(), s(g));
        if let Some(p) = &d.link_property {
            model.insert("link_property".into(), s(p));
        }
        root.insert("model".into(), Value::Table(model));
    }
    if !d.tables.is_empty() || !d.conn_tables.is_empty() {
        let mut tables: Vec<Value> = d
            .tables
            .iter()
            .map(|f| {
                let mut t = toml::Table::new();
                // a sheet of a workbook is named after the sheet
                let (file, sheet) = crate::table::split_sheet(Path::new(f));
                let stem = sheet.unwrap_or_else(|| file.file_stem().map(|s| s.to_string_lossy().replace('_', " ")).unwrap_or_default());
                t.insert("name".into(), s(&stem));
                t.insert("file".into(), s(f));
                Value::Table(t)
            })
            .collect();
        for (name, f) in &d.conn_tables {
            let mut t = from_conn(f);
            t.insert("name".into(), s(name));
            tables.push(Value::Table(t));
        }
        root.insert("tables".into(), Value::Array(tables));
    }
    let body = toml::to_string(&Value::Table(root))?;
    Ok(format!("# Made on stageflow's setup page (\"Get data\"); it can be edited by hand like any config.\n{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(headers: &[&str], rows: &[&[&str]]) -> Table {
        let mut t = Table::new(headers.iter().map(|s| s.to_string()).collect());
        t.rows = rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        t
    }

    fn sample() -> (Table, Table, Table) {
        // differently named columns and Polish-style dates, as an export might have them
        let items = t(
            &["Zone", "Order No", "Weight", "Customer"],
            &[&["North", "A-1", "10", "Acme"], &["North", "A-2", "12", "Acme"], &["South", "A-3", "9", "Bolt"], &["South", "A-4", "10", "Bolt"]],
        );
        let events = t(
            &["Order", "Status", "Changed on"],
            &[
                &["A-1", "Packed", "05.03.2026"],
                &["A-1", "Received", "01.03.2026"],
                &["A-2", "Received", "02.03.2026"],
                &["A-1", "Shipped", "09.03.2026"],
                &["A-3", "Received", "03.03.2026"],
                &["A-2", "Packed", "06.03.2026"],
            ],
        );
        let issues = t(&["Ref", "Order", "Problem", "Raised", "Closed"], &[&["1", "A-1", "Damaged", "04.03.2026", ""], &["2", "A-2", "Late", "05.03.2026", "06.03.2026"]]);
        (items, events, issues)
    }

    #[test]
    fn the_columns_of_an_unfamiliar_export_are_guessed() {
        let (items, events, issues) = sample();
        let mut d = Draft::default();
        guess_columns(&mut d, &items, &events, Some(&issues));
        assert_eq!(d.item_id, "Order No", "unique, and named like an ID");
        assert_eq!(d.events_item_id, "Order", "the events column holding the same IDs");
        assert_eq!((d.stage.as_str(), d.date.as_str()), ("Status", "Changed on"));
        assert_eq!(d.date_format.as_deref(), Some("%d.%m.%Y"));
        assert_eq!(d.filters, ["Zone", "Customer"], "few values first; the ID and a weight are never slicers");
        assert_eq!((d.issues_item_id.as_str(), d.category.as_str()), ("Order", "Problem"));
        assert_eq!((d.opened.as_str(), d.closed.as_str()), ("Raised", "Closed"));
    }

    #[test]
    fn stages_are_ordered_by_when_items_usually_reach_them() {
        let (_, events, _) = sample();
        let order = stage_order(&events, "Order", "Status", "Changed on", Some("%d.%m.%Y")).unwrap();
        let names: Vec<&str> = order.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(names, ["Received", "Packed", "Shipped"]);
        assert_eq!(order[0].1, 3);
    }

    #[test]
    fn the_stage_order_follows_each_items_own_path_not_the_middle_dates() {
        // the last items have only been cut, late: the middle date of "Cut" is after
        // that of "Glued" and "Sent", but every item was cut first
        let events = t(
            &["id", "step", "day"],
            &[
                &["1", "Glued", "2026-01-02"],
                &["1", "Cut", "2026-01-01"],
                &["1", "Sent", "2026-01-03"],
                &["2", "Cut", "2026-01-04"],
                &["2", "Glued", "2026-01-04"], // the same day: the earlier row comes first
                &["3", "Cut", "2026-02-01"],
                &["4", "Cut", "2026-02-02"],
                &["5", "Cut", "2026-02-03"],
                &["6", "Lost", "2026-03-01"], // shares no item with the others: by its date
            ],
        );
        let names = |t: &Table| stage_order(t, "id", "step", "day", None).unwrap().into_iter().map(|o| o.0).collect::<Vec<_>>();
        assert_eq!(names(&events), ["Cut", "Glued", "Sent", "Lost"]);
    }

    #[test]
    fn month_first_dates_are_told_apart_from_day_first_ones() {
        let us = t(&["d"], &[&["12/18/2026"], &["01/02/2026"]]);
        assert_eq!(date_format(&us, "d"), Some("%m/%d/%Y"), "18 cannot be a month");
        assert_eq!(date_format(&t(&["d"], &[&["Monday"]]), "d"), None);
    }

    #[test]
    fn the_model_link_counts_ids_written_either_way() {
        let n: u128 = 0xabc;
        let guids: HashSet<String> = [crate::ifc::guid_hex(n)].into();
        let items = t(&["id", "guid22", "guid32"], &[&["1", &crate::ifc::guid_compress(n), &crate::ifc::guid_hex(n).to_uppercase()]]);
        let counts = link_counts(&items, &guids);
        assert_eq!(counts, [("id".into(), 0), ("guid22".into(), 1), ("guid32".into(), 1)]);
    }

    #[test]
    fn a_finished_draft_is_a_config_that_loads() {
        let (items, events, issues) = sample();
        let mut d = Draft { name: "Orders \"test\"".into(), items: "i.xlsx".into(), events: "e.csv".into(), issues: Some("x.csv".into()), ..Default::default() };
        guess_columns(&mut d, &items, &events, Some(&issues));
        d.order = vec!["Received".into(), "Packed".into(), "Shipped".into()];
        d.done = "Shipped".into();
        let text = config_text(&d).unwrap();
        let cfg: crate::config::Config = toml::from_str(&text).unwrap();
        assert_eq!(cfg.name, "Orders \"test\"");
        assert_eq!(cfg.columns.events_item_id.as_deref(), Some("Order"));
        assert_eq!(cfg.columns.date_format.as_deref(), Some("%d.%m.%Y"));
        assert_eq!(cfg.issues.unwrap().item_id.as_deref(), Some("Order"));
        assert!(!text.contains("colors"), "the usual colours are not written down");
        // one chosen, one the same as usual, one of a stage that is left out
        d.colours = [("Packed".to_string(), "#123456".to_string()), ("Shipped".into(), "#0e8f55".into()), ("Old".into(), "#abcdef".into())].into();
        let cfg: crate::config::Config = toml::from_str(&config_text(&d).unwrap()).unwrap();
        assert_eq!(cfg.stages.colors.len(), 1);
        assert_eq!(cfg.stage_colour("Packed"), "#123456");
        assert_eq!(slug("Façade  units / 2026!"), "fa-ade-units-2026");
    }

    #[test]
    fn the_id_is_the_column_the_history_names_items_by_not_any_unique_one() {
        // steel: the grid position is unique too, and "gridline" has "id" inside
        let items = t(&["gridline", "mark", "zone", "weight_kg"], &[&["A/1", "C-A1", "Zone 1", "795"], &["A/2", "C-A2", "Zone 1", "795"], &["B/1", "C-B1", "Zone 2", "795"], &["B/2", "C-B2", "Zone 2", "1200"]]);
        let events = t(&["log_id", "mark", "activity", "logged"], &[&["1", "C-A1", "Fabricated", "2026-11-02"], &["2", "C-B2", "Fabricated", "2026-11-03"]]);
        let mut d = Draft::default();
        guess_columns(&mut d, &items, &events, None);
        assert_eq!((d.item_id.as_str(), d.events_item_id.as_str()), ("mark", "mark"));
        assert_eq!(d.filters, vec!["zone".to_string()], "a weight is no slicer, even in whole kilograms");
        assert!(!id_named("gridline") && id_named("UnitID") && id_named("Module ref"));
    }

    #[test]
    fn a_project_from_connections_makes_a_config_that_loads() {
        let conn = crate::connect::Connection { kind: "postgres".into(), connect: Some("host=h dbname=d user=u password=${X_SECRET}".into()), refresh_minutes: Some(5), ..Default::default() };
        let from = |q: &str| FromConn { connection: "plant".into(), query: q.into() };
        let mut d = Draft { name: "P".into(), item_id: "id".into(), stage: "s".into(), date: "d".into(), order: vec!["A".into()], done: "A".into(), ..Default::default() };
        d.conns.insert("plant".into(), ConnDraft { conn, ..Default::default() });
        d.conns.insert("unused".into(), ConnDraft::default());
        d.from = [("items".to_string(), from("units")), ("events".to_string(), from("SELECT * FROM h"))].into();
        d.conn_tables = vec![("QC".into(), from("qc"))];
        let text = config_text(&d).unwrap();
        let dir = std::env::temp_dir().join(format!("stageflow-fromconn-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("project.toml"), &text).unwrap();
        let cfg = crate::config::Config::load(&dir.join("project.toml")).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(cfg.connection_queries().len(), 3);
        assert_eq!(cfg.connections.len(), 1, "a connection nothing reads is left out: {text}");
        assert!(cfg.missing_secrets() == ["X_SECRET"] && !cfg.has_issues());
        assert_eq!(d.place("items").as_deref(), Some("plant: units"));
        d.rename_connection("plant", "hall");
        assert!(d.uses("hall") && !d.uses("plant"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_model_links_by_its_globalid_or_by_a_mark_the_items_also_have() {
        let el = |guid: &str, name: &str, mark: &str| crate::ifc::Element {
            kind: "IfcPlate".into(),
            guid: guid.into(),
            name: name.into(),
            building: "B".into(),
            storey: "L1".into(),
            boxes: vec![],
            glass: vec![],
            mesh: None,
            props: vec![("Tag".into(), mark.into()), ("Pset.Type".into(), "Panel".into())],
        };
        let model = crate::ifc::Model {
            elements: vec![el("0a", "Panel 1", "P-01"), el("0b", "Panel 2", "P-02"), el("0c", "Panel 3", "P-03")],
            ..Default::default()
        };
        // no GlobalIds in the items, but a mark column written differently ("p-01 ")
        let items = t(&["Unit", "Mark", "Kind", "Floor"], &[&["1", "p-01 ", "Panel", "P-01"], &["2", "P-02", "Panel", "P-01"], &["3", "P-09", "Panel", "P-01"]]);
        let links = model_links(&items, &model);
        assert_eq!(links[0], ("Mark".to_string(), Some("Tag".to_string()), 2));
        assert!(links.iter().all(|l| l.1.as_deref() != Some("Pset.Type")), "a value every element shares can't link");
        assert!(links.iter().all(|l| l.0 != "Floor"), "an items column of repeated values can't link");
        // a weight that happens to equal an element's weight property is no mark
        let mut heavy = crate::ifc::Model { elements: vec![el("0a", "Panel 1", "P-01"), el("0b", "Panel 2", "P-02"), el("0c", "Panel 3", "P-03")], ..Default::default() };
        for (e, w) in heavy.elements.iter_mut().zip(["19.5", "22.0", "16.5"]) {
            e.props.push(("Pset.Weight".into(), w.into()));
        }
        let weighed = t(&["Unit", "Weight"], &[&["1", "19.5"], &["2", "22.0"], &["3", "16.5"]]);
        assert!(model_links(&weighed, &heavy).iter().all(|l| l.0 != "Weight"), "{:?}", model_links(&weighed, &heavy));

        let mut d = Draft { name: "x".into(), items: "i.csv".into(), events: "e.csv".into(), model: Some("m.ifc".into()), guid_column: Some("Mark".into()), ..Default::default() };
        d.link_property = Some("Tag".into());
        d.tables = vec!["data/qc_log.csv".into()];
        let text = config_text(&d).unwrap();
        assert!(text.contains("link_property = \"Tag\""), "{text}");
        assert!(text.contains("[[tables]]") && text.contains("name = \"qc log\""), "{text}");
    }
}
