// Milestone 13: the data model. More tables beside the items, each linked to them
// by matching values, the way Power BI's relationships link a fact table to a
// dimension: a quality-check log by item ID, daily output by zone, deliveries by
// panel mark. The link and the date column are found from the values when the
// config doesn't name them, so listing the files is enough.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::NaiveDate;

use crate::chart::{self, esc};
use crate::config::{Config, ExtraTable};
use crate::table::Table;

/// How a table meets the items.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// The table's column...
    pub key: String,
    /// ...and the items column it matches.
    pub items_column: String,
    /// Rows whose key is found among the items, of `rows`.
    pub matched: usize,
    pub rows: usize,
    /// True when each item has its own value (an ID), so the rows belong to single items.
    pub per_item: bool,
}

#[derive(Debug, Clone)]
pub struct Loaded {
    pub name: String,
    pub table: Arc<Table>,
    pub link: Option<Link>,
    /// The date column (dates rewritten as YYYY-MM-DD).
    pub date: Option<String>,
    /// Columns of numbers to add up (not the key, not dates).
    pub numbers: Vec<String>,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

fn is_number(v: &str) -> bool {
    v.trim().parse::<f64>().is_ok()
}

fn filled(t: &Table, c: usize) -> impl Iterator<Item = &str> {
    t.rows.iter().map(move |r| r[c].trim()).filter(|v| !v.is_empty())
}

/// The link between `t` and the items: the pair of columns where the most rows
/// of `t` find a value of the items. A column of plain numbers (quantities look
/// like IDs) only counts when its name matches the items column's. At least half
/// the rows must match.
pub fn find_link(items: &Table, t: &Table, date: Option<&str>) -> Option<Link> {
    let item_sets: Vec<HashSet<&str>> = (0..items.headers.len()).map(|c| filled(items, c).collect()).collect();
    let mut best: Option<(usize, usize, bool, usize, usize)> = None; // matched, distinct, same name, c, ic
    for c in 0..t.headers.len() {
        if Some(t.headers[c].as_str()) == date {
            continue;
        }
        let vals: Vec<&str> = filled(t, c).collect();
        if vals.is_empty() {
            continue;
        }
        let numeric = vals.iter().all(|v| is_number(v));
        for (ic, set) in item_sets.iter().enumerate() {
            let same = norm(&t.headers[c]) == norm(&items.headers[ic])
                || (norm(&t.headers[c]).contains(&norm(&items.headers[ic])) && !norm(&items.headers[ic]).is_empty())
                || (norm(&items.headers[ic]).contains(&norm(&t.headers[c])) && !norm(&t.headers[c]).is_empty());
            if numeric && !same {
                continue;
            }
            let matched = vals.iter().filter(|v| set.contains(*v)).count();
            if matched * 2 < vals.len() || matched == 0 {
                continue;
            }
            let cand = (matched, set.len(), same, c, ic);
            let better = match best {
                None => true,
                Some(b) => (cand.0, cand.1, cand.2) > (b.0, b.1, b.2),
            };
            if better {
                best = Some(cand);
            }
        }
    }
    best.map(|(matched, distinct, _, c, ic)| Link {
        key: t.headers[c].clone(),
        items_column: items.headers[ic].clone(),
        matched,
        rows: t.rows.len(),
        per_item: distinct == items.rows.len(),
    })
}

/// A number column that names rows rather than measures them: called "...id" or
/// "...no", or every value a different whole number (1, 2, 3...). Adding those up
/// means nothing.
fn is_identifier(t: &Table, c: usize) -> bool {
    let n = norm(&t.headers[c]);
    if n.ends_with("id") || n.ends_with("no") || n.ends_with("number") {
        return true;
    }
    let vals: Vec<&str> = filled(t, c).collect();
    let distinct: HashSet<&str> = vals.iter().copied().collect();
    vals.len() >= 5 && distinct.len() == vals.len() && vals.iter().all(|v| v.parse::<i64>().is_ok())
}

/// Milestone 24: what was worked out about a table, with the rows and the items it was
/// worked out from. Finding a link compares every column with every other.
type Known = (Arc<Table>, Arc<Table>, String, Loaded);
static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// Read one table and work out its link, date column and number columns.
pub fn load(cfg: &Config, x: &ExtraTable, items: &Arc<Table>) -> Result<Loaded, String> {
    let raw = x.read(cfg).map_err(|e| format!("{}: {e}", x.name))?;
    let how = format!("{x:?}");
    let known = |k: &&Known| Arc::ptr_eq(&k.0, &raw) && Arc::ptr_eq(&k.1, items) && k.2 == how;
    if let Some(k) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().find(known) {
        return Ok(k.3.clone());
    }
    let l = work_out(x, raw.clone(), items)?;
    let mut all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|k| k.2 != how); // the same table with older rows
    if all.len() >= 16 {
        all.remove(0);
    }
    all.push((raw, items.clone(), how, l.clone()));
    Ok(l)
}

fn work_out(x: &ExtraTable, mut t: Arc<Table>, items: &Table) -> Result<Loaded, String> {
    let date = x.date.clone().or_else(|| crate::setup::guess_date(&t, &["date", "day", "time", "when", "data"], &[]));
    if let Some(d) = &date {
        let f = x.date_format.clone().or_else(|| crate::setup::date_format(&t, d).map(String::from));
        if let Some(f) = f {
            t = crate::kept::made(&t, &format!("dates {:?}", (d, &f)), |t| crate::config::to_iso_dates(t, &[d], &f)).map_err(|e| format!("{}: {e}", x.name))?;
        }
    }
    let link = match (&x.key, &x.items_column) {
        (Some(k), ic) => {
            let c = t.col(k).map_err(|e| format!("{}: {e}", x.name))?;
            let found = find_link(items, &t, date.as_deref());
            let ic = ic.clone().or_else(|| found.filter(|f| &f.key == k).map(|f| f.items_column)).unwrap_or_else(|| k.clone());
            let i = items.col(&ic).map_err(|e| format!("{}: {e}", x.name))?;
            let set: HashSet<&str> = filled(items, i).collect();
            let matched = filled(&t, c).filter(|v| set.contains(v)).count();
            let per_item = set.len() == items.rows.len();
            Some(Link { key: k.clone(), items_column: ic, matched, rows: t.rows.len(), per_item })
        }
        (None, _) => find_link(items, &t, date.as_deref()),
    };
    let key = link.as_ref().map(|l| l.key.clone());
    let numbers = (0..t.headers.len())
        .filter(|&c| Some(&t.headers[c]) != key.as_ref() && Some(&t.headers[c]) != date.as_ref())
        .filter(|&c| filled(&t, c).next().is_some() && filled(&t, c).all(is_number))
        .filter(|&c| !is_identifier(&t, c))
        .map(|c| t.headers[c].clone())
        .collect();
    Ok(Loaded { name: x.name.clone(), table: t, link, date, numbers })
}

/// Every extra table of the config (a table that can't be read gives its error).
pub fn load_all(cfg: &Config, items: &Arc<Table>) -> Vec<Result<Loaded, String>> {
    cfg.tables.iter().map(|x| load(cfg, x, items)).collect()
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{v:.2}") }
}

/// For each item: the rows of every per-item table, as properties ("QC checks · rows",
/// "QC checks · Minutes" as a sum). The 3D viewer shows them and can colour by them.
pub fn item_props(cfg: &Config, items: &Table, tables: &[Result<Loaded, String>]) -> HashMap<String, Vec<(String, String)>> {
    let mut out: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let Ok(idc) = items.col(&cfg.columns.item_id) else { return out };
    for lt in tables.iter().flatten() {
        let Some(l) = lt.link.as_ref().filter(|l| l.per_item) else { continue };
        let (Ok(ic), Ok(kc)) = (items.col(&l.items_column), lt.table.col(&l.key)) else { continue };
        let to_id: HashMap<&str, &str> = items.rows.iter().map(|r| (r[ic].trim(), r[idc].as_str())).collect();
        let nums: Vec<(usize, &String)> = lt.numbers.iter().filter_map(|n| lt.table.col(n).ok().map(|c| (c, n))).collect();
        let mut acc: HashMap<&str, (usize, Vec<f64>)> = HashMap::new();
        for r in &lt.table.rows {
            if let Some(id) = to_id.get(r[kc].trim()) {
                let a = acc.entry(id).or_insert_with(|| (0, vec![0.0; nums.len()]));
                a.0 += 1;
                for (i, (c, _)) in nums.iter().enumerate() {
                    a.1[i] += r[*c].trim().parse::<f64>().unwrap_or(0.0);
                }
            }
        }
        for r in &items.rows {
            let (n, sums) = acc.get(r[idc].as_str()).cloned().unwrap_or((0, vec![0.0; nums.len()]));
            let p = out.entry(r[idc].clone()).or_default();
            p.push((format!("{} · rows", lt.name), n.to_string()));
            for ((_, name), s) in nums.iter().zip(sums) {
                p.push((format!("{} · {name}", lt.name), fmt_num(s)));
            }
        }
    }
    out
}

/// One card per table, for the items in the filter and the days up to `until`:
/// the row count, the sums, and the rows over time.
pub fn cards(tables: &[Result<Loaded, String>], items_current: &Table, until: Option<NaiveDate>) -> String {
    let mut h = String::new();
    for lt in tables {
        let lt = match lt {
            Ok(l) => l,
            Err(e) => {
                h += &format!("<section class=\"card\"><p class=\"err\">{}</p></section>", esc(e));
                continue;
            }
        };
        let keep: Option<(usize, HashSet<&str>)> = lt.link.as_ref().and_then(|l| {
            let ic = items_current.col(&l.items_column).ok()?;
            let kc = lt.table.col(&l.key).ok()?;
            Some((kc, items_current.rows.iter().map(|r| r[ic].trim()).collect()))
        });
        let dc = lt.date.as_ref().and_then(|d| lt.table.col(d).ok());
        let day = |r: &Vec<String>| dc.and_then(|c| crate::kpi::parse_date(r[c].trim()));
        let rows: Vec<&Vec<String>> = lt
            .table
            .rows
            .iter()
            .filter(|r| keep.as_ref().is_none_or(|(kc, set)| set.contains(r[*kc].trim())))
            .filter(|r| until.is_none_or(|u| day(r).is_none_or(|d| d <= u)))
            .collect();
        let mut stats = format!("<div class=\"kt\"><b>{}</b><span>rows</span></div>", rows.len());
        for n in lt.numbers.iter().take(3) {
            if let Ok(c) = lt.table.col(n) {
                let s: f64 = rows.iter().map(|r| r[c].trim().parse::<f64>().unwrap_or(0.0)).sum();
                stats += &format!("<div class=\"kt\"><b>{}</b><span>{}</span></div>", fmt_num(s), esc(&crate::web::label(n)));
            }
        }
        // over time: the first number column added up (or the rows counted), per day or per week
        let mut svg = String::new();
        if dc.is_some() {
            let measure = lt.numbers.first().and_then(|n| lt.table.col(n).ok().map(|c| (c, n.clone())));
            let mut by: std::collections::BTreeMap<NaiveDate, f64> = std::collections::BTreeMap::new();
            let dated: Vec<NaiveDate> = rows.iter().filter_map(|r| day(r)).collect();
            let span = match (dated.iter().min(), dated.iter().max()) {
                (Some(a), Some(b)) => (*b - *a).num_days(),
                _ => 0,
            };
            for r in &rows {
                if let Some(d) = day(r) {
                    let d = if span > 70 { crate::timeline::week_end(d) } else { d };
                    *by.entry(d).or_default() += measure.as_ref().map(|(c, _)| r[*c].trim().parse::<f64>().unwrap_or(0.0)).unwrap_or(1.0);
                }
            }
            if !by.is_empty() {
                let (dates, values): (Vec<NaiveDate>, Vec<f64>) = by.into_iter().unzip();
                let unit = measure.map(|m| m.1).unwrap_or_else(|| "rows".into());
                let per = if span > 70 { "per week" } else { "per day" };
                svg = format!("<p class=\"cs\">{} {per}</p>{}", esc(&crate::web::label(&unit)), chart::time_bars_sized(&dates, &values, "seg-1", &unit, 320.0, 120.0));
            }
        }
        h += &format!(
            "<section class=\"card xt\"><h2>{}</h2>{}<div class=\"kts\">{stats}</div>{svg}</section>",
            esc(&lt.name),
            if keep.is_some() { "" } else { "<p class=\"cs\">Not linked to the items: all rows</p>" }
        );
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(headers: &[&str], rows: &[&[&str]]) -> Table {
        let mut t = Table::new(headers.iter().map(|s| s.to_string()).collect());
        t.rows = rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        t
    }

    fn items() -> Table {
        t(&["panel_id", "name", "block"], &[&["1", "A-01", "A"], &["2", "A-02", "A"], &["3", "B-01", "B"]])
    }

    #[test]
    fn a_log_links_by_the_column_whose_values_are_item_marks() {
        let qc = t(&["Panel", "Result", "Minutes", "Checked"], &[&["A-01", "ok", "12", "2026-03-01"], &["B-01", "fail", "30", "2026-03-02"], &["X-99", "ok", "5", "2026-03-02"]]);
        let l = find_link(&items(), &qc, Some("Checked")).unwrap();
        assert_eq!((l.key.as_str(), l.items_column.as_str(), l.matched, l.per_item), ("Panel", "name", 2, true));
    }

    #[test]
    fn daily_output_links_by_block_and_quantities_never_pass_for_ids() {
        // "Pieces" 1..3 look like panel IDs, but a number column needs a matching name
        let out = t(&["Day", "Block", "Pieces"], &[&["2026-03-01", "A", "1"], &["2026-03-01", "B", "2"], &["2026-03-02", "A", "3"]]);
        let l = find_link(&items(), &out, Some("Day")).unwrap();
        assert_eq!((l.key.as_str(), l.items_column.as_str(), l.per_item), ("Block", "block", false));
        let by_id = t(&["panel_id", "Pieces"], &[&["1", "7"], &["3", "9"]]);
        assert_eq!(find_link(&items(), &by_id, None).unwrap().key, "panel_id");
    }

    #[test]
    fn row_numbers_are_not_added_up() {
        let qc = t(&["check_id", "seq", "minutes"], &[&["1", "1", "5"], &["2", "2", "5"], &["3", "3", "7"], &["4", "4", "5"], &["5", "5", "9"]]);
        assert!(is_identifier(&qc, 0) && is_identifier(&qc, 1) && !is_identifier(&qc, 2));
    }

    #[test]
    fn per_item_tables_become_item_properties_and_cards_follow_the_filter_and_the_day() {
        let mut cfg = crate::config::test_config();
        cfg.columns.item_id = "panel_id".into();
        let qc = t(&["Panel", "Minutes", "Checked"], &[&["A-01", "12", "2026-03-01"], &["A-01", "3", "2026-03-05"], &["B-01", "30", "2026-03-02"]]);
        let x = ExtraTable { name: "QC".into(), file: None, sqlite: None, connection: None, query: None, key: None, items_column: None, date: None, date_format: None };
        let link = find_link(&items(), &qc, Some("Checked"));
        let loaded = vec![Ok(Loaded { name: x.name.clone(), table: qc.into(), link, date: Some("Checked".into()), numbers: vec!["Minutes".into()] })];
        let p = item_props(&cfg, &items(), &loaded);
        assert!(p["1"].contains(&("QC · rows".into(), "2".into())));
        assert!(p["1"].contains(&("QC · Minutes".into(), "15".into())));
        assert!(p["2"].contains(&("QC · rows".into(), "0".into())));
        // only block A, up to 2 March: one row, 12 minutes
        let a_only = t(&["panel_id", "name", "block"], &[&["1", "A-01", "A"], &["2", "A-02", "A"]]);
        let html = cards(&loaded, &a_only, NaiveDate::from_ymd_opt(2026, 3, 2));
        assert!(html.contains("<b>1</b><span>rows</span>") && html.contains("<b>12</b>"), "{html}");
    }
}
