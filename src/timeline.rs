// Milestone 6: progress over time.
//
// Two views, both from the event dates:
//   1. weekly_progress: for every week, how many items had started and how many
//      were done by the end of that week (cumulative), and how many finished in
//      that week. In Power BI this is a measure over a date table:
//          Done to date = CALCULATE([Done], FILTER(ALL(Dates), Dates[Date] <= MAX(Dates[Date])))
//   2. item_timeline: one item's path through the stages, with the days it
//      spent in each one (the drill-through page).

use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};

use crate::config::Config;
use crate::kpi::{first_dates, FirstDates};
use crate::table::Table;

#[derive(Debug, Clone, PartialEq)]
pub struct Week {
    /// The Sunday that ends the week.
    pub end: NaiveDate,
    /// Items with any event on or before `end`.
    pub started: usize,
    /// Items that reached the done stage on or before `end`.
    pub done: usize,
    /// Items that reached the done stage during this week.
    pub done_in_week: usize,
}

/// The Sunday on or after `d` (weeks run Monday to Sunday).
pub fn week_end(d: NaiveDate) -> NaiveDate {
    d + Duration::days(6 - d.weekday().num_days_from_monday() as i64)
}

/// Week-by-week started / done counts for the items in `per_item`, from the first
/// event's week up to the week that holds `as_of`.
pub fn weekly_progress(cfg: &Config, per_item: &FirstDates, as_of: NaiveDate) -> Vec<Week> {
    let done_n = cfg.done_number();

    // How many items started / finished in each week (keyed by the week's Sunday).
    let mut starts: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    let mut dones: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    for stages in per_item.values() {
        if let Some(first) = stages.values().min() {
            *starts.entry(week_end(*first)).or_default() += 1;
        }
        if let Some(d) = stages.get(&done_n) {
            *dones.entry(week_end(*d)).or_default() += 1;
        }
    }
    let Some(&first_week) = starts.keys().next() else {
        return Vec::new();
    };

    // Walk week by week, adding up as we go (a running total).
    let mut out = Vec::new();
    let (mut started, mut done) = (0, 0);
    let mut w = first_week;
    while w <= week_end(as_of) {
        started += starts.get(&w).copied().unwrap_or(0);
        let this_week = dones.get(&w).copied().unwrap_or(0);
        done += this_week;
        out.push(Week { end: w, started, done, done_in_week: this_week });
        w += Duration::days(7);
    }
    out
}

/// The weekly numbers as a table for CSV / Parquet.
pub fn weekly_table(weeks: &[Week]) -> Table {
    let mut t = Table::new(
        ["week_end", "started_to_date", "done_to_date", "in_progress", "done_in_week"]
            .map(String::from)
            .to_vec(),
    );
    for w in weeks {
        t.rows.push(vec![
            w.end.to_string(),
            w.started.to_string(),
            w.done.to_string(),
            (w.started - w.done).to_string(),
            w.done_in_week.to_string(),
        ]);
    }
    t
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub stage: String,
    pub start: NaiveDate,
    /// When the next stage began, or `as_of` if the item is still here.
    pub end: NaiveDate,
    pub days: i64,
    /// True for the stage the item is in now (not done yet).
    pub current: bool,
}

/// One item's stages in order, with the days spent in each. The done stage has
/// no length (the journey ends there), so it is left out of the spans.
pub fn item_timeline(cfg: &Config, events: &Table, item_id: &str, as_of: NaiveDate) -> Vec<Span> {
    let per_item = first_dates(cfg, events);
    let Some(stages) = per_item.get(item_id) else {
        return Vec::new();
    };
    let done_n = cfg.done_number();
    let list: Vec<(usize, NaiveDate)> = stages.iter().map(|(n, d)| (*n, *d)).collect();
    let mut out = Vec::new();
    for (i, (n, start)) in list.iter().enumerate() {
        if *n == done_n {
            break;
        }
        let (end, current) = match list.get(i + 1) {
            Some((_, next)) => (*next, false),
            None => (as_of, true),
        };
        out.push(Span {
            stage: cfg.stages.order[n - 1].clone(),
            start: *start,
            end,
            days: (end - *start).num_days(),
            current,
        });
    }
    out
}

/// The date the item reached the done stage, if it has.
pub fn done_date(cfg: &Config, events: &Table, item_id: &str) -> Option<NaiveDate> {
    first_dates(cfg, events).get(item_id)?.get(&cfg.done_number()).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    // test_config: id/stage/date columns, stages Received -> Picked -> Shipped (done).
    fn events() -> Table {
        let mut t = Table::new(vec!["id".into(), "stage".into(), "date".into()]);
        for (id, st, dt) in [
            ("a", "Received", "2026-03-02"), // Monday, week ends Sun 03-08
            ("a", "Picked", "2026-03-04"),
            ("a", "Shipped", "2026-03-10"), // done in week ending 03-15
            ("b", "Received", "2026-03-09"),
            ("b", "Picked", "2026-03-20"), // still Picked
        ] {
            t.rows.push(vec![id.into(), st.into(), dt.into()]);
        }
        t
    }

    #[test]
    fn week_ends_on_sunday() {
        assert_eq!(week_end(d("2026-03-02")), d("2026-03-08")); // Monday
        assert_eq!(week_end(d("2026-03-08")), d("2026-03-08")); // Sunday itself
    }

    #[test]
    fn running_totals_by_week() {
        let w = weekly_progress(&test_config(), &first_dates(&test_config(), &events()), d("2026-03-25"));
        let got: Vec<(NaiveDate, usize, usize, usize)> = w.iter().map(|w| (w.end, w.started, w.done, w.done_in_week)).collect();
        assert_eq!(
            got,
            vec![
                (d("2026-03-08"), 1, 0, 0),
                (d("2026-03-15"), 2, 1, 1),
                (d("2026-03-22"), 2, 1, 0),
                (d("2026-03-29"), 2, 1, 0),
            ]
        );
        // in progress = started - done, never negative
        assert!(weekly_table(&w).rows.iter().all(|r| r[3].parse::<i64>().unwrap() >= 0));
    }

    #[test]
    fn one_item_path_with_days_and_the_stage_it_is_in_now() {
        let cfg = test_config();
        let a = item_timeline(&cfg, &events(), "a", d("2026-03-25"));
        assert_eq!(a.len(), 2); // Received 2 days, Picked 6 days; Shipped ends the path
        assert_eq!((a[0].days, a[1].days, a[1].current), (2, 6, false));
        assert_eq!(done_date(&cfg, &events(), "a"), Some(d("2026-03-10")));

        let b = item_timeline(&cfg, &events(), "b", d("2026-03-25"));
        assert_eq!(b[1].stage, "Picked");
        assert!(b[1].current);
        assert_eq!(b[1].days, 5); // 03-20 to the report date 03-25
        assert!(item_timeline(&cfg, &events(), "nobody", d("2026-03-25")).is_empty());
    }
}
