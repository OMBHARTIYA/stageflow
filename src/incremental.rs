// Milestone 7: incremental load with a watermark.
//
// A full build reads every event row on every run. An incremental build keeps a
// copy of the events it has already loaded (the store) and remembers the latest
// event date in it (the watermark). On the next run it takes from the events file
// only the rows dated on or after "watermark minus a few look-back days" (the
// refresh window). Stored rows older than the window are kept as they are; stored
// rows inside the window are thrown away and loaded again, so a row that arrived
// late or was corrected is picked up.
//
// Power BI equivalent: incremental refresh ("archive rows older than N years,
// refresh rows in the last N days"). In Fabric or Data Factory it is the
// watermark pattern: save the highest date loaded, next time ask only for newer rows.
//
// Items and issues are still read in full: they are small, and an issue row
// changes when it is solved, so "only rows after the watermark" would miss that.
// Events are only ever added, which is what makes them safe to load this way.

use std::error::Error;
use std::fs;
use std::path::Path;

use chrono::{Duration, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::kpi::parse_date;
use crate::table::Table;

pub const EVENTS_FILE: &str = "events.csv";
pub const STATE_FILE: &str = "state.toml";
pub const LOG_FILE: &str = "load_log.csv";

/// What the store remembers between runs (saved as state.toml).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The events file the store was loaded from.
    pub source: String,
    /// The latest valid event date in the store.
    pub watermark: NaiveDate,
    /// Rows in the store.
    pub rows: usize,
    /// When the last load ran (local time).
    pub loaded_at: String,
}

/// What one load did, for the report and the load log.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadReport {
    /// Why every row was read: "first load" or "full refresh". None for an incremental load.
    pub full_reason: Option<&'static str>,
    pub old_watermark: Option<NaiveDate>,
    /// First day of the refresh window (incremental loads only).
    pub window_start: Option<NaiveDate>,
    /// Rows in the events file.
    pub source_rows: usize,
    /// Stored rows older than the window, kept without reading them again.
    pub kept: usize,
    /// Stored rows inside the window, replaced by the source's rows.
    pub replaced: usize,
    /// Rows taken from the events file.
    pub loaded: usize,
    pub store_rows: usize,
    pub watermark: NaiveDate,
}

impl LoadReport {
    /// Rows the store gained this run (loaded minus replaced).
    pub fn new_rows(&self) -> i64 {
        self.loaded as i64 - self.replaced as i64
    }
}

/// Load the events into the store and return all stored events, ready for the analysis.
/// `full_refresh` throws the store away and reads every row again.
pub fn load(cfg: &Config, store: &Path, full_refresh: bool) -> Result<(Table, LoadReport), Box<dyn Error>> {
    let events_path = cfg.events_csv()?;
    let source_name = events_path.display().to_string();
    let previous = if full_refresh { None } else { read_store(store)? };
    if let Some((state, _)) = &previous {
        if state.source != source_name {
            return Err(format!(
                "the store in {} was loaded from {}, not {source_name}; run with --full-refresh to start again",
                store.display(), state.source
            ).into());
        }
    }

    // Stream the events file row by row: rows outside the window are only counted,
    // never kept in memory twice.
    let mut reader = csv::Reader::from_path(events_path)
        .map_err(|e| format!("cannot open {}: {e}", events_path.display()))?;
    let headers: Vec<String> = reader.headers()?.iter().map(String::from).collect();
    let rows = reader.records().map(|r| r.map(|rec| rec.iter().map(String::from).collect()));
    let reason = if full_refresh { "full refresh" } else { "first load" };
    let (table, report) = merge(previous, headers, rows, &cfg.columns.date, cfg.incremental.lookback_days, reason)?;

    save_store(store, &table, &report, &source_name)?;
    Ok((table, report))
}

/// The load without any files: combine what was stored with the source rows.
fn merge<I>(
    previous: Option<(State, Table)>,
    headers: Vec<String>,
    source: I,
    date_column: &str,
    lookback_days: i64,
    full_reason: &'static str,
) -> Result<(Table, LoadReport), Box<dyn Error>>
where
    I: Iterator<Item = Result<Vec<String>, csv::Error>>,
{
    let date_col = headers.iter().position(|h| h == date_column).ok_or_else(|| {
        format!("column \"{date_column}\" not found in the events file; columns are: {}", headers.join(", "))
    })?;
    let mut out = Table::new(headers);
    let mut report = LoadReport {
        full_reason: None,
        old_watermark: None,
        window_start: None,
        source_rows: 0,
        kept: 0,
        replaced: 0,
        loaded: 0,
        store_rows: 0,
        watermark: NaiveDate::MIN,
    };

    match previous {
        None => {
            // First load (or a full refresh): take every row.
            report.full_reason = Some(full_reason);
            for row in source {
                out.rows.push(row?);
            }
            report.source_rows = out.rows.len();
            report.loaded = out.rows.len();
        }
        Some((state, stored)) => {
            if stored.headers != out.headers {
                return Err(format!(
                    "the events file's columns changed since the last load ({} before, {} now); run with --full-refresh",
                    stored.headers.join(", "), out.headers.join(", ")
                ).into());
            }
            let start = state.watermark - Duration::days(lookback_days);
            // A row with a date that can't be read has no place in time, so it is
            // always reloaded; the data checks then count it once, like a full build.
            let in_window = |row: &[String]| parse_date(&row[date_col]).is_none_or(|d| d >= start);

            for row in stored.rows {
                if in_window(&row) {
                    report.replaced += 1;
                } else {
                    out.rows.push(row);
                    report.kept += 1;
                }
            }
            let mut older_in_source = 0;
            for row in source {
                let row = row?;
                report.source_rows += 1;
                if in_window(&row) {
                    out.rows.push(row);
                    report.loaded += 1;
                } else {
                    older_in_source += 1;
                }
            }
            // The promise of an incremental load: history before the window does
            // not change. If it did, the store would quietly disagree with the source.
            if older_in_source != report.kept {
                return Err(format!(
                    "the events file has {older_in_source} rows dated before {start}, but the store has {}: \
                     rows older than the refresh window were added or removed since the last load. \
                     Run with --full-refresh, or raise [incremental] lookback_days",
                    report.kept
                ).into());
            }
            report.old_watermark = Some(state.watermark);
            report.window_start = Some(start);
        }
    }

    report.store_rows = out.rows.len();
    report.watermark = out.rows.iter().filter_map(|r| parse_date(&r[date_col])).max()
        .ok_or("the events file has no valid dates, so there is no watermark")?;
    Ok((out, report))
}

/// The stored events and state, or None if nothing was loaded yet.
fn read_store(store: &Path) -> Result<Option<(State, Table)>, Box<dyn Error>> {
    let state_path = store.join(STATE_FILE);
    let events_path = store.join(EVENTS_FILE);
    if !state_path.exists() || !events_path.exists() {
        return Ok(None);
    }
    let text = fs::read_to_string(&state_path)?;
    let state: State = toml::from_str(&text)
        .map_err(|e| format!("cannot read {}: {e}; run with --full-refresh", state_path.display()))?;
    Ok(Some((state, Table::read_csv(&events_path)?)))
}

/// Save the events and the state (each written to a temporary file first, then
/// renamed, so a crash never leaves half a file), and add a row to the load log.
fn save_store(store: &Path, table: &Table, report: &LoadReport, source: &str) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(store)?;
    let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    let tmp = store.join(format!("{EVENTS_FILE}.tmp"));
    table.write_csv(&tmp)?;
    fs::rename(&tmp, store.join(EVENTS_FILE))?;

    let state = State { source: source.to_string(), watermark: report.watermark, rows: table.rows.len(), loaded_at: now.clone() };
    let tmp = store.join(format!("{STATE_FILE}.tmp"));
    fs::write(&tmp, format!("# stageflow incremental load state (written by build --incremental)\n{}", toml::to_string(&state)?))?;
    fs::rename(&tmp, store.join(STATE_FILE))?;

    // The refresh history: one row per load. Old rows are never changed, only added to.
    let log_path = store.join(LOG_FILE);
    let mut log = if log_path.exists() {
        Table::read_csv(&log_path)?
    } else {
        Table::new(["load", "loaded_at", "mode", "window_start", "source_rows", "kept", "replaced", "loaded", "store_rows", "watermark"]
            .map(String::from).to_vec())
    };
    let n = log.rows.len() + 1;
    log.rows.push(vec![
        n.to_string(),
        now,
        report.full_reason.unwrap_or("incremental").to_string(),
        report.window_start.map(|d| d.to_string()).unwrap_or_default(),
        report.source_rows.to_string(),
        report.kept.to_string(),
        report.replaced.to_string(),
        report.loaded.to_string(),
        report.store_rows.to_string(),
        report.watermark.to_string(),
    ]);
    log.write_csv(&log_path)?;
    Ok(())
}

/// Milestone 7 demo helper for `generate --until`: make a source look as it did on
/// an earlier day. Keeps only rows dated on or before `until`; returns rows removed.
pub fn cut_after(table: &mut Table, date_column: &str, until: NaiveDate) -> Result<usize, Box<dyn Error>> {
    let c = table.col(date_column)?;
    let before = table.rows.len();
    table.rows.retain(|r| parse_date(&r[c]).is_some_and(|d| d <= until));
    Ok(before - table.rows.len())
}

/// The issues side of `generate --until`: drop issues raised after `until`, and
/// re-open those solved after it (clear the closed date and the `also_clear` columns).
pub fn reopen_after(table: &mut Table, opened: &str, closed: &str, also_clear: &[&str], until: NaiveDate) -> Result<(), Box<dyn Error>> {
    cut_after(table, opened, until)?;
    let c = table.col(closed)?;
    let extra: Vec<usize> = also_clear.iter().map(|name| table.col(name)).collect::<Result<_, _>>()?;
    for r in &mut table.rows {
        if parse_date(&r[c]).is_some_and(|d| d > until) {
            r[c].clear();
            for &e in &extra {
                r[e].clear();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    fn headers() -> Vec<String> {
        vec!["id".into(), "stage".into(), "date".into()]
    }

    fn rows(list: &[(&str, &str, &str)]) -> Vec<Vec<String>> {
        list.iter().map(|(a, b, c)| vec![a.to_string(), b.to_string(), c.to_string()]).collect()
    }

    fn source(list: &[(&str, &str, &str)]) -> impl Iterator<Item = Result<Vec<String>, csv::Error>> {
        rows(list).into_iter().map(Ok)
    }

    fn run(previous: Option<(State, Table)>, src: &[(&str, &str, &str)], lookback: i64) -> Result<(Table, LoadReport), Box<dyn Error>> {
        merge(previous, headers(), source(src), "date", lookback, "first load")
    }

    fn stored(table: &Table, watermark: &str) -> Option<(State, Table)> {
        let state = State { source: "events.csv".into(), watermark: d(watermark), rows: table.rows.len(), loaded_at: String::new() };
        Some((state, table.clone()))
    }

    fn sorted(t: &Table) -> Vec<Vec<String>> {
        let mut r = t.rows.clone();
        r.sort();
        r
    }

    const DAY1: [(&str, &str, &str); 3] = [
        ("1", "Received", "2026-12-01"),
        ("1", "Picked", "2026-12-03"),
        ("2", "Received", "2026-12-05"),
    ];

    #[test]
    fn first_load_takes_every_row_and_sets_the_watermark() {
        let (t, r) = run(None, &DAY1, 3).unwrap();
        assert_eq!(t.rows.len(), 3);
        assert_eq!(r.full_reason, Some("first load"));
        assert_eq!((r.loaded, r.kept, r.replaced), (3, 0, 0));
        assert_eq!(r.watermark, d("2026-12-05"));
    }

    #[test]
    fn running_again_on_the_same_file_changes_nothing() {
        let (first, _) = run(None, &DAY1, 3).unwrap();
        let (second, r) = run(stored(&first, "2026-12-05"), &DAY1, 3).unwrap();
        assert_eq!(sorted(&second), sorted(&first));
        // Window starts 2026-12-02: the 12-01 row is kept, the other two reloaded.
        assert_eq!(r.window_start, Some(d("2026-12-02")));
        assert_eq!((r.kept, r.replaced, r.loaded, r.new_rows()), (1, 2, 2, 0));
        assert_eq!(r.watermark, d("2026-12-05"));
    }

    #[test]
    fn new_and_late_rows_are_picked_up() {
        let (first, _) = run(None, &DAY1, 3).unwrap();
        let mut grown = DAY1.to_vec();
        grown.push(("2", "Picked", "2026-12-09"));   // new, after the watermark
        grown.push(("3", "Received", "2026-12-04")); // late: dated before the watermark, inside the window
        let (t, r) = run(stored(&first, "2026-12-05"), &grown, 3).unwrap();
        assert_eq!(r.new_rows(), 2);
        assert_eq!(r.watermark, d("2026-12-09"));
        // The same rows a full load of the grown file gives.
        let (full, _) = run(None, &grown, 3).unwrap();
        assert_eq!(sorted(&t), sorted(&full));
    }

    #[test]
    fn a_row_older_than_the_window_is_an_error_not_a_silent_miss() {
        let (first, _) = run(None, &DAY1, 3).unwrap();
        let mut grown = DAY1.to_vec();
        grown.push(("4", "Received", "2026-11-20")); // far before the window
        let err = run(stored(&first, "2026-12-05"), &grown, 3).unwrap_err().to_string();
        assert!(err.contains("--full-refresh"), "{err}");
        // A longer look-back covers it.
        assert!(run(stored(&first, "2026-12-05"), &grown, 30).is_ok());
    }

    #[test]
    fn changed_columns_need_a_full_refresh() {
        let (first, _) = run(None, &DAY1, 3).unwrap();
        let other = vec!["id".into(), "step".into(), "date".into()];
        let err = merge(stored(&first, "2026-12-05"), other, source(&DAY1), "date", 3, "first load")
            .unwrap_err().to_string();
        assert!(err.contains("columns changed"), "{err}");
    }

    #[test]
    fn bad_dates_are_reloaded_not_doubled() {
        let mut src = DAY1.to_vec();
        src.push(("5", "Received", "05/12/2026"));
        let (first, _) = run(None, &src, 0).unwrap();
        let (second, r) = run(stored(&first, "2026-12-05"), &src, 0).unwrap();
        assert_eq!(second.rows.len(), 4);
        assert_eq!(r.new_rows(), 0);
    }

    #[test]
    fn load_writes_the_store_state_and_log() {
        let dir = std::env::temp_dir().join(format!("stageflow_m7_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let events = dir.join("events_source.csv");
        let mut t = Table::new(headers());
        t.rows = rows(&DAY1);
        t.write_csv(&events).unwrap();

        let mut cfg = crate::config::test_config();
        cfg.files.as_mut().unwrap().events = events.clone();
        let store = dir.join("store");
        let (_, r1) = load(&cfg, &store, false).unwrap();
        assert_eq!(r1.full_reason, Some("first load"));
        let (_, r2) = load(&cfg, &store, false).unwrap();
        assert_eq!(r2.full_reason, None);
        let (_, r3) = load(&cfg, &store, true).unwrap();
        assert_eq!(r3.full_reason, Some("full refresh"));

        let state: State = toml::from_str(&fs::read_to_string(store.join(STATE_FILE)).unwrap()).unwrap();
        assert_eq!((state.watermark, state.rows), (d("2026-12-05"), 3));
        let log = Table::read_csv(&store.join(LOG_FILE)).unwrap();
        assert_eq!(log.rows.len(), 3);
        assert_eq!(log.rows[1][2], "incremental");

        // A different source file is refused.
        cfg.files.as_mut().unwrap().events = dir.join("other.csv");
        assert!(load(&cfg, &store, false).unwrap_err().to_string().contains("--full-refresh"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn until_cuts_events_and_reopens_issues() {
        let mut ev = Table::new(headers());
        ev.rows = rows(&DAY1);
        assert_eq!(cut_after(&mut ev, "date", d("2026-12-03")).unwrap(), 1);

        let mut iss = Table::new(["id", "opened", "closed", "by"].map(String::from).to_vec());
        iss.rows = vec![
            ["1", "2026-12-01", "2026-12-02", "team"].map(String::from).to_vec(), // solved before: unchanged
            ["2", "2026-12-01", "2026-12-08", "team"].map(String::from).to_vec(), // solved after: open again
            ["3", "2026-12-06", "", ""].map(String::from).to_vec(),               // raised after: gone
        ];
        reopen_after(&mut iss, "opened", "closed", &["by"], d("2026-12-03")).unwrap();
        assert_eq!(iss.rows.len(), 2);
        assert_eq!(iss.rows[0][2], "2026-12-02");
        assert_eq!((iss.rows[1][2].as_str(), iss.rows[1][3].as_str()), ("", ""));
    }
}
