// Milestone 2: current stage per item (the main Power Query step).
//
// In Power Query this would be:
//   1. give each event row the number of its stage
//   2. group by item, sort by that number then the date, keep the top row
//   3. merge that back onto the items table
// Here: one pass over the events with a HashMap (item ID -> best event so far),
// then one pass over the items to add the current-stage columns.

use std::collections::{HashMap, HashSet};
use std::error::Error;

use chrono::NaiveDate;

use crate::config::Config;
use crate::table::Table;

/// The furthest stage an item has reached.
#[derive(Debug, Clone, PartialEq)]
pub struct Current {
    pub number: usize,
    pub stage: String,
    pub date: NaiveDate,
}

/// Rows we could not use, so the numbers can be trusted (or questioned).
#[derive(Debug, Default)]
pub struct Problems {
    /// Stage names that are not in the config's stage order.
    pub unknown_stages: HashSet<String>,
    pub unknown_stage_rows: usize,
    pub bad_date_rows: usize,
    /// Item IDs that have events but are missing from the items file.
    pub unknown_item_ids: usize,
}

impl Problems {
    pub fn is_empty(&self) -> bool {
        self.unknown_stage_rows == 0 && self.bad_date_rows == 0 && self.unknown_item_ids == 0
    }
}

/// Find each item's current stage from the events table.
pub fn current_stages(
    cfg: &Config,
    events: &Table,
    problems: &mut Problems,
) -> Result<HashMap<String, Current>, Box<dyn Error>> {
    let id_col = events.col(&cfg.columns.item_id)?;
    let stage_col = events.col(&cfg.columns.stage)?;
    let date_col = events.col(&cfg.columns.date)?;

    // (stage number, date) and the stage as that row writes it
    let mut best: HashMap<&str, ((usize, NaiveDate), &String)> = HashMap::new();
    for row in &events.rows {
        let stage = &row[stage_col];
        let Some(number) = cfg.stage_number(stage) else {
            problems.unknown_stages.insert(stage.clone());
            problems.unknown_stage_rows += 1;
            continue;
        };
        let Some(date) = crate::kpi::parse_date(&row[date_col]) else {
            problems.bad_date_rows += 1;
            continue;
        };
        // Keep the higher stage; for the same stage keep the later date
        // (sort by stage number, then date, and take the first row).
        let cur = best.entry(&row[id_col]).or_insert(((number, date), stage));
        if (number, date) > cur.0 {
            *cur = ((number, date), stage);
        }
    }
    Ok(best.into_iter().map(|(id, ((number, date), stage))| (id.to_string(), Current { number, stage: stage.clone(), date })).collect())
}

/// The items table with four new columns: current_stage, current_stage_number,
/// current_stage_date, is_done (the merge back onto Units).
pub fn items_with_current_stage(
    cfg: &Config,
    items: &Table,
    current: &HashMap<String, Current>,
    problems: &mut Problems,
) -> Result<Table, Box<dyn Error>> {
    let id_col = items.col(&cfg.columns.item_id)?;
    for f in &cfg.columns.filters {
        items.col(f)?; // fail early if a filter column is misspelt
    }

    let mut headers = items.headers.clone();
    headers.extend(
        ["current_stage", "current_stage_number", "current_stage_date", "is_done"]
            .map(String::from),
    );
    let mut out = Table::new(headers);

    let done = cfg.done_number();
    let item_ids: HashSet<&String> = items.rows.iter().map(|r| &r[id_col]).collect();
    problems.unknown_item_ids = current.keys().filter(|id| !item_ids.contains(id)).count();

    for row in &items.rows {
        let mut new_row = Vec::with_capacity(row.len() + 4);
        new_row.extend_from_slice(row);
        match current.get(&row[id_col]) {
            Some(c) => new_row.extend([
                c.stage.clone(),
                c.number.to_string(),
                c.date.to_string(),
                (c.number == done).to_string(),
            ]),
            None => new_row.extend([
                cfg.stages.not_started.clone(),
                "0".to_string(),
                String::new(),
                "false".to_string(),
            ]),
        }
        out.rows.push(new_row);
    }
    Ok(out)
}

/// How many items sit at each stage, in stage order, "not started" first.
pub fn count_by_stage(cfg: &Config, items_current: &Table) -> Vec<(String, usize)> {
    let col = items_current.col("current_stage_number").expect("added by items_with_current_stage");
    let mut counts = vec![0usize; cfg.stages.order.len() + 1];
    for row in &items_current.rows {
        let n: usize = row[col].parse().unwrap_or(0);
        counts[n] += 1;
    }
    let mut names = vec![cfg.stages.not_started.clone()];
    names.extend(cfg.stages.order.iter().cloned());
    names.into_iter().zip(counts).collect()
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

    #[test]
    fn current_stage_is_the_furthest_one_reached() {
        let cfg = test_config();
        let events = table(
            &["id", "stage", "date"],
            &[
                &["1", "Received", "2026-12-01"],
                &["1", "Picked", "2026-12-02"],
                &["2", "Received", "2026-12-01"],
                &["2", "Shipped", "2026-12-03"],
                &["2", "Picked", "2026-12-04"], // recorded late, still Shipped
            ],
        );
        let mut p = Problems::default();
        let cur = current_stages(&cfg, &events, &mut p).unwrap();
        assert_eq!(cur["1"].stage, "Picked");
        assert_eq!(cur["2"].stage, "Shipped");
        assert!(p.is_empty());
    }

    #[test]
    fn items_without_events_are_not_started_and_counts_add_up() {
        let cfg = test_config();
        let items = table(&["id", "zone"], &[&["1", "A"], &["2", "B"], &["3", "B"]]);
        let events = table(
            &["id", "stage", "date"],
            &[&["1", "Shipped", "2026-12-01"], &["2", "Picked", "2026-12-01"]],
        );
        let mut p = Problems::default();
        let cur = current_stages(&cfg, &events, &mut p).unwrap();
        let out = items_with_current_stage(&cfg, &items, &cur, &mut p).unwrap();

        assert_eq!(out.rows[0][2..], ["Shipped", "3", "2026-12-01", "true"].map(String::from));
        assert_eq!(out.rows[2][2..], ["Not Started", "0", "", "false"].map(String::from));

        let counts = count_by_stage(&cfg, &out);
        assert_eq!(counts.iter().map(|c| c.1).sum::<usize>(), 3);
        assert_eq!(counts[0], ("Not Started".to_string(), 1));
    }

    #[test]
    fn bad_rows_are_counted_not_silently_used() {
        let cfg = test_config();
        let events = table(
            &["id", "stage", "date"],
            &[
                &["1", "Teleported", "2026-12-01"],
                &["1", "Picked", "12/01/2026"],
                &["9", "Picked", "2026-12-01"],
            ],
        );
        let items = table(&["id", "zone"], &[&["1", "A"]]);
        let mut p = Problems::default();
        let cur = current_stages(&cfg, &events, &mut p).unwrap();
        items_with_current_stage(&cfg, &items, &cur, &mut p).unwrap();
        assert_eq!(p.unknown_stage_rows, 1);
        assert!(p.unknown_stages.contains("Teleported"));
        assert_eq!(p.bad_date_rows, 1);
        assert_eq!(p.unknown_item_ids, 1);
    }
}
