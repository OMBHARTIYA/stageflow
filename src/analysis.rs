// Milestone 5: the whole pipeline in one function.
//
// `build` (the command line) and `serve` (the web dashboard) need exactly the same
// numbers, so the steps live here once: read -> current stage -> filter -> KPIs.
// Power BI equivalent: one semantic model, used by every report page.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::Arc;

use chrono::NaiveDate;

use crate::config::Config;
use crate::filter::{self, Filter};
use crate::kpi::{self, FirstDates, IssueKpis, StageTime, Stuck, Summary};
use crate::table::Table;
use crate::timeline::{self, Week};
use crate::transform::{self, Problems};

pub struct Analysis {
    pub as_of: NaiveDate,
    /// Item and event counts before the filter.
    pub all_items: usize,
    pub all_events: usize,
    /// The filtered items with their current stage.
    pub items_current: Arc<Table>,
    /// All items with their current stage, whatever the filter.
    pub items_all: Arc<Table>,
    /// The filtered events (the timeline and the item page need the dates).
    pub events: Arc<Table>,
    /// Week-by-week progress (milestone 6).
    pub weeks: Vec<Week>,
    pub summary: Summary,
    pub counts: Vec<(String, usize)>,
    /// When each filtered item first reached each stage (its moves are worked out from it).
    pub reached: FirstDates,
    pub times: Vec<StageTime>,
    pub cycle: Option<f64>,
    pub stuck: Vec<Stuck>,
    pub issues: Option<IssueKpis>,
    /// Checks on all the data (never filtered).
    pub problems: Problems,
}

impl Analysis {
    pub fn bottleneck(&self) -> Option<&StageTime> {
        kpi::bottleneck(&self.times)
    }
}

/// For each value of `column` (e.g. each level): how many items are at each stage now,
/// "not started" first. The data behind the 100% stacked chart.
pub fn stages_by(cfg: &Config, items_current: &Table, column: &str) -> Result<Vec<(String, Vec<usize>)>, Box<dyn Error>> {
    let c = items_current.col(column)?;
    let num = items_current.col("current_stage_number")?;
    let last = cfg.stages.order.len();
    let mut counts: HashMap<&str, Vec<usize>> = HashMap::new();
    for r in &items_current.rows {
        let n: usize = r[num].parse().unwrap_or(0);
        counts.entry(&r[c]).or_insert_with(|| vec![0; last + 1])[n.min(last)] += 1;
    }
    let values = filter::distinct_values(items_current, column)?;
    Ok(values.into_iter().filter_map(|(v, _)| counts.remove(v.as_str()).map(|n| (v, n))).collect())
}

/// The values every filter column can take, for the slicer dropdowns.
pub fn filter_values(cfg: &Config) -> Result<Vec<(String, Vec<(String, usize)>)>, Box<dyn Error>> {
    let items = cfg.read_items()?;
    let mut out = Vec::new();
    for c in &cfg.columns.filters {
        out.push((c.clone(), filter::distinct_values(&items, c)?));
    }
    Ok(out)
}

/// Read the files in the config and calculate everything for the chosen filters.
pub fn run(cfg: &Config, filters: &[Filter]) -> Result<Analysis, Box<dyn Error>> {
    run_with_events(cfg, filters, cfg.read_events()?)
}

/// The same, with the events already loaded (milestone 7: from the incremental store).
pub fn run_with_events(cfg: &Config, filters: &[Filter], all_events: Arc<Table>) -> Result<Analysis, Box<dyn Error>> {
    let items = cfg.read_items()?;
    filter::check(cfg, &items, filters)?;

    // Current stage and the data checks run on ALL the data, so a filter never hides a problem.
    let mut problems = Problems::default();
    let current = transform::current_stages(cfg, &all_events, &mut problems)?;
    let all_items_current = Arc::new(transform::items_with_current_stage(cfg, &items, &current, &mut problems)?);
    // The report date also comes from all the data: a slicer doesn't change "today".
    let as_of = kpi::as_of_date(cfg, &all_events).ok_or("no valid event dates, so no report date")?;

    // Filter context: keep the chosen items, then their events and issues.
    let items_current = filter::apply_shared(&all_items_current, filters)?;
    if items_current.rows.is_empty() {
        return Err(format!("no items match the filter: {}", filter::describe(filters)).into());
    }
    let id_col = items_current.col(&cfg.columns.item_id)?;
    let ids: HashSet<String> = items_current.rows.iter().map(|r| r[id_col].clone()).collect();
    let e = all_events.col(&cfg.columns.item_id)?;
    let events = if all_events.rows.iter().all(|r| ids.contains(&r[e])) {
        all_events.clone() // nothing to leave out: the same rows, shared
    } else {
        Arc::new(filter::keep_ids(&all_events, &cfg.columns.item_id, &ids)?)
    };

    // KPIs on the filtered items.
    let summary = kpi::summary(cfg, &items_current);
    let counts = transform::count_by_stage(cfg, &items_current);
    let stuck = kpi::stuck_items(cfg, &items_current, as_of);
    let reached = kpi::first_dates(cfg, &events);
    let times = kpi::time_per_stage(cfg, &reached);
    let cycle = kpi::cycle_days(cfg, &reached);
    let issues = match cfg.read_issues()? {
        Some(all) => {
            let issues = filter::keep_ids(&all, &cfg.columns.item_id, &ids)?;
            Some(kpi::issue_kpis(cfg, &issues)?)
        }
        None => None,
    };

    Ok(Analysis {
        as_of,
        all_items: items.rows.len(),
        all_events: all_events.rows.len(),
        weeks: timeline::weekly_progress(cfg, &reached, as_of),
        events,
        items_current,
        items_all: all_items_current,
        summary,
        counts,
        reached,
        times,
        cycle,
        stuck,
        issues,
        problems,
    })
}
