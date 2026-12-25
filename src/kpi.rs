// Milestone 3: the KPI measures (the DAX twin).
//
//   summary          how many items: all, not started, in progress, done, % done
//   count_by_stage   items at each stage (in transform.rs)
//   cycle_days       days from the first stage to the done stage
//   stuck items      unfinished items that have not moved for N days
//   bottleneck       the stage where items wait longest before moving on
//   issue KPIs       open / solved, days to solve, by category
//
// Each function takes the tables by reference (&Table): it reads them and
// returns numbers, it never changes the data.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;

use crate::config::Config;
use crate::table::Table;

/// A date written YYYY-MM-DD. The calculations read every date many times, so the usual
/// ten characters are read directly; anything else goes to chrono's slower reader.
pub(crate) fn parse_date(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    let n = |from: usize, to: usize| b[from..to].iter().try_fold(0u32, |n, c| c.is_ascii_digit().then(|| n * 10 + (c - b'0') as u32));
    if b.len() == 10 && b[4] == b'-' && b[7] == b'-' {
        if let (Some(y), Some(m), Some(d)) = (n(0, 4), n(5, 7), n(8, 10)) {
            return NaiveDate::from_ymd_opt(y as i32, m, d);
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

// ---------------------------------------------------------------- summary

#[derive(Debug, PartialEq)]
pub struct Summary {
    pub total: usize,
    pub not_started: usize,
    pub in_progress: usize,
    pub done: usize,
    /// done / total, 0.0 when there are no items (DIVIDE(..., 0) in DAX).
    pub pct_done: f64,
}

/// Total, not started, in progress, done and % completed.
pub fn summary(cfg: &Config, items_current: &Table) -> Summary {
    let col = items_current.col("current_stage_number").expect("built by transform");
    let done_n = cfg.done_number();
    let mut s = Summary { total: 0, not_started: 0, in_progress: 0, done: 0, pct_done: 0.0 };
    for row in &items_current.rows {
        let n: usize = row[col].parse().unwrap_or(0);
        s.total += 1;
        match n {
            0 => s.not_started += 1,
            n if n == done_n => s.done += 1,
            _ => s.in_progress += 1,
        }
    }
    if s.total > 0 {
        s.pct_done = s.done as f64 / s.total as f64;
    }
    s
}

// ---------------------------------------------------------------- as-of date

/// The report date: from the config, or else the latest event date.
pub fn as_of_date(cfg: &Config, events: &Table) -> Option<NaiveDate> {
    if let Some(d) = cfg.kpi.as_of {
        return Some(d);
    }
    let col = events.col(&cfg.columns.date).ok()?;
    events.rows.iter().filter_map(|r| parse_date(&r[col])).max()
}

// ---------------------------------------------------------------- stuck items

#[derive(Debug, PartialEq)]
pub struct Stuck {
    pub item_id: String,
    pub stage: String,
    pub since: NaiveDate,
    pub days: i64,
}

/// Unfinished, started items whose current stage is older than the limit.
/// Longest-waiting first.
pub fn stuck_items(cfg: &Config, items_current: &Table, as_of: NaiveDate) -> Vec<Stuck> {
    let id = items_current.col(&cfg.columns.item_id).expect("checked in transform");
    let num = items_current.col("current_stage_number").expect("built by transform");
    let stage = items_current.col("current_stage").expect("built by transform");
    let date = items_current.col("current_stage_date").expect("built by transform");
    let done_n = cfg.done_number();

    let mut out: Vec<Stuck> = items_current
        .rows
        .iter()
        .filter(|r| {
            let n: usize = r[num].parse().unwrap_or(0);
            n != 0 && n != done_n
        })
        .filter_map(|r| {
            let since = parse_date(&r[date])?;
            let days = (as_of - since).num_days();
            (days > cfg.kpi.stuck_after_days).then(|| Stuck {
                item_id: r[id].clone(),
                stage: r[stage].clone(),
                since,
                days,
            })
        })
        .collect();
    out.sort_by(|a, b| b.days.cmp(&a.days).then(a.item_id.cmp(&b.item_id)));
    out
}

// ---------------------------------------------------------------- stage durations

/// For each item: stage number -> the first date it reached that stage.
/// Rows with an unknown stage or a bad date are skipped (transform counts them).
/// Every measure below, and the timeline (milestone 6), is worked out from these.
pub type FirstDates = BTreeMap<String, BTreeMap<usize, NaiveDate>>;

pub fn first_dates(cfg: &Config, events: &Table) -> FirstDates {
    let id = events.col(&cfg.columns.item_id).expect("checked in transform");
    let st = events.col(&cfg.columns.stage).expect("checked in transform");
    let dt = events.col(&cfg.columns.date).expect("checked in transform");
    let mut per_item: HashMap<&str, BTreeMap<usize, NaiveDate>> = HashMap::new();
    for r in &events.rows {
        let (Some(n), Some(d)) = (cfg.stage_number(&r[st]), parse_date(&r[dt])) else {
            continue;
        };
        let stages = per_item.entry(&r[id]).or_default();
        let first = stages.entry(n).or_insert(d);
        if d < *first {
            *first = d;
        }
    }
    per_item.into_iter().map(|(id, stages)| (id.to_string(), stages)).collect()
}

/// An item went from one stage to the next.
pub struct Move<'a> {
    pub item: &'a str,
    /// Stage numbers, from 1.
    pub from: usize,
    pub to: usize,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

impl Move<'_> {
    pub fn days(&self) -> i64 {
        (self.end - self.start).num_days()
    }
}

/// Every move, item by item.
pub fn moves(reached: &FirstDates) -> impl Iterator<Item = Move<'_>> {
    // a BTreeMap keeps the stage numbers sorted, so neighbours are consecutive moves
    reached.iter().flat_map(|(item, stages)| {
        stages.iter().zip(stages.iter().skip(1)).map(move |((&from, &start), (&to, &end))| Move { item, from, to, start, end })
    })
}

/// The moves as a table, for CSV and Parquet: one row each.
pub fn moves_table(cfg: &Config, reached: &FirstDates) -> Table {
    let mut t = Table::new(
        ["item_id", "from_stage", "to_stage", "from_date", "to_date", "days"]
            .map(String::from)
            .to_vec(),
    );
    for m in moves(reached) {
        t.rows.push(vec![
            m.item.to_string(),
            cfg.stages.order[m.from - 1].clone(),
            cfg.stages.order[m.to - 1].clone(),
            m.start.to_string(),
            m.end.to_string(),
            m.days().to_string(),
        ]);
    }
    t
}

#[derive(Debug, PartialEq)]
pub struct StageTime {
    pub stage: String,
    pub moves: usize,
    pub avg_days: f64,
}

/// Average days items spend in each stage before moving on, in stage order.
pub fn time_per_stage(cfg: &Config, reached: &FirstDates) -> Vec<StageTime> {
    let mut sums: BTreeMap<usize, (usize, i64)> = BTreeMap::new();
    for m in moves(reached) {
        let e = sums.entry(m.from).or_insert((0, 0));
        e.0 += 1;
        e.1 += m.days();
    }
    sums.into_iter()
        .map(|(n, (count, total))| StageTime {
            stage: cfg.stages.order[n - 1].clone(),
            moves: count,
            avg_days: total as f64 / count as f64,
        })
        .collect()
}

/// The stage with the longest average wait (ties: the earlier stage).
pub fn bottleneck(times: &[StageTime]) -> Option<&StageTime> {
    times.iter().reduce(|best, t| if t.avg_days > best.avg_days { t } else { best })
}

/// Average days from the first stage to the done stage, for finished items
/// (the "Full Cycle Duration (Days)" measure).
pub fn cycle_days(cfg: &Config, reached: &FirstDates) -> Option<f64> {
    let done = cfg.done_number();
    let mut per_item: BTreeMap<&str, (i64, bool)> = BTreeMap::new();
    for m in moves(reached) {
        let e = per_item.entry(m.item).or_insert((0, false));
        e.0 += m.days();
        e.1 |= m.to == done;
    }
    let finished: Vec<i64> = per_item.values().filter(|v| v.1).map(|v| v.0).collect();
    (!finished.is_empty()).then(|| finished.iter().sum::<i64>() as f64 / finished.len() as f64)
}

// ---------------------------------------------------------------- issues

#[derive(Debug, PartialEq)]
pub struct IssueKpis {
    pub total: usize,
    pub open: usize,
    pub solved: usize,
    pub avg_days_to_solve: Option<f64>,
    /// category -> (open, solved), sorted by category name
    pub by_category: Vec<(String, usize, usize)>,
}

pub fn issue_kpis(cfg: &Config, issues: &Table) -> Result<IssueKpis, String> {
    let ic = cfg.issues.as_ref().ok_or("no [issues] section in the config")?;
    let cat = issues.col(&ic.category)?;
    let opened = issues.col(&ic.opened)?;
    let closed = issues.col(&ic.closed)?;

    let mut k = IssueKpis { total: 0, open: 0, solved: 0, avg_days_to_solve: None, by_category: vec![] };
    let mut cats: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut solve_days = Vec::new();
    for r in &issues.rows {
        k.total += 1;
        let entry = cats.entry(r[cat].clone()).or_insert((0, 0));
        match (parse_date(&r[opened]), parse_date(&r[closed])) {
            (o, Some(c)) => {
                k.solved += 1;
                entry.1 += 1;
                if let Some(o) = o {
                    solve_days.push((c - o).num_days());
                }
            }
            _ => {
                k.open += 1;
                entry.0 += 1;
            }
        }
    }
    if !solve_days.is_empty() {
        k.avg_days_to_solve = Some(solve_days.iter().sum::<i64>() as f64 / solve_days.len() as f64);
    }
    k.by_category = cats.into_iter().map(|(c, (o, s))| (c, o, s)).collect();
    Ok(k)
}

// ---------------------------------------------------------------- output table

/// All headline KPIs as a two-column table (kpi, value) for Power BI or Excel.
pub fn summary_table(
    s: &Summary,
    stuck: usize,
    neck: Option<&StageTime>,
    cycle: Option<f64>,
    issues: Option<&IssueKpis>,
    as_of: NaiveDate,
) -> Table {
    let mut t = Table::new(vec!["kpi".into(), "value".into()]);
    let mut add = |k: &str, v: String| t.rows.push(vec![k.to_string(), v]);
    add("as_of", as_of.to_string());
    add("total", s.total.to_string());
    add("not_started", s.not_started.to_string());
    add("in_progress", s.in_progress.to_string());
    add("done", s.done.to_string());
    add("pct_done", format!("{:.4}", s.pct_done));
    add("stuck", stuck.to_string());
    if let Some(n) = neck {
        add("bottleneck_stage", n.stage.clone());
        add("bottleneck_avg_days", format!("{:.2}", n.avg_days));
    }
    if let Some(c) = cycle {
        add("avg_cycle_days", format!("{c:.2}"));
    }
    if let Some(i) = issues {
        add("issues_total", i.total.to_string());
        add("issues_open", i.open.to_string());
        add("issues_solved", i.solved.to_string());
        if let Some(d) = i.avg_days_to_solve {
            add("avg_days_to_solve", format!("{d:.2}"));
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;

    fn table(headers: &[&str], rows: &[&[&str]]) -> Table {
        Table {
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect(),
        }
    }

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    // Stages in test_config: Received(1) -> Picked(2) -> Shipped(3, done)
    fn items_current() -> Table {
        table(
            &["id", "current_stage", "current_stage_number", "current_stage_date"],
            &[
                &["1", "Shipped", "3", "2026-12-05"],
                &["2", "Picked", "2", "2026-11-01"],    // 47 days before as_of: stuck
                &["3", "Received", "1", "2026-12-15"],  // 3 days: fine
                &["4", "Not Started", "0", ""],
            ],
        )
    }

    fn events() -> Table {
        table(
            &["id", "stage", "date"],
            &[
                &["1", "Received", "2026-12-01"],
                &["1", "Picked", "2026-12-02"],
                &["1", "Shipped", "2026-12-05"],
                &["2", "Received", "2026-10-25"],
                &["2", "Picked", "2026-11-01"],
                &["3", "Received", "2026-12-15"],
            ],
        )
    }

    #[test]
    fn summary_counts_match_a_hand_count() {
        let s = summary(&test_config(), &items_current());
        assert_eq!(s, Summary { total: 4, not_started: 1, in_progress: 2, done: 1, pct_done: 0.25 });
    }

    #[test]
    fn summary_of_no_items_does_not_divide_by_zero() {
        let empty = Table::new(vec!["current_stage_number".into()]);
        assert_eq!(summary(&test_config(), &empty).pct_done, 0.0);
    }

    #[test]
    fn only_unfinished_items_past_the_limit_are_stuck() {
        let stuck = stuck_items(&test_config(), &items_current(), d("2026-12-18"));
        assert_eq!(stuck.len(), 1);
        assert_eq!(stuck[0].item_id, "2");
        assert_eq!(stuck[0].days, 47);
    }

    #[test]
    fn moves_times_bottleneck_and_cycle() {
        let cfg = test_config();
        let reached = first_dates(&cfg, &events());
        let moves = moves_table(&cfg, &reached);
        // item 1: R->P 1 day, P->S 3 days; item 2: R->P 7 days
        assert_eq!(moves.rows.len(), 3);
        assert_eq!(moves.rows[1], ["1", "Picked", "Shipped", "2026-12-02", "2026-12-05", "3"]);

        let times = time_per_stage(&cfg, &reached);
        assert_eq!(times[0], StageTime { stage: "Received".into(), moves: 2, avg_days: 4.0 });
        assert_eq!(times[1], StageTime { stage: "Picked".into(), moves: 1, avg_days: 3.0 });
        assert_eq!(bottleneck(&times).unwrap().stage, "Received");

        // only item 1 finished: 1 + 3 = 4 days
        assert_eq!(cycle_days(&cfg, &reached), Some(4.0));
    }

    #[test]
    fn a_date_reads_the_same_directly_as_with_chrono() {
        for s in ["2026-12-25", "2024-02-29", "2026-02-29", "2026-13-01", "2026-1-5", " 2026-12-25", "2026-12-2x", "2026/12/25", "+026-12-25", "", "żółć-12-25"] {
            assert_eq!(parse_date(s), NaiveDate::parse_from_str(s, "%Y-%m-%d").ok(), "{s:?}");
        }
    }

    #[test]
    fn issue_counts_and_days_to_solve() {
        let mut cfg = test_config();
        cfg.issues = Some(crate::config::IssueColumns {
            category: "cat".into(),
            opened: "opened".into(),
            closed: "closed".into(),
            item_id: None,
            date_format: None,
        });
        let issues = table(
            &["id", "cat", "opened", "closed"],
            &[
                &["1", "Damaged", "2026-12-01", "2026-12-03"],
                &["2", "Damaged", "2026-12-02", ""],
                &["3", "Late", "2026-12-01", "2026-12-07"],
            ],
        );
        let k = issue_kpis(&cfg, &issues).unwrap();
        assert_eq!((k.total, k.open, k.solved), (3, 1, 2));
        assert_eq!(k.avg_days_to_solve, Some(4.0)); // (2 + 6) / 2
        assert_eq!(k.by_category, vec![("Damaged".into(), 1, 1), ("Late".into(), 0, 1)]);
    }
}
