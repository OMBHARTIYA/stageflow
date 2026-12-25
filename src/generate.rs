// Milestone 1: make synthetic data (stands in for the REST API source).
//
// Nothing here comes from a real company: blocks, levels, kits and dates
// are invented. A fixed "seed" makes the random numbers repeatable, so the same
// command always gives the same files (handy for checking numbers by hand).

use std::error::Error;
use std::fs;
use std::path::Path;

use chrono::{Days, NaiveDate};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};
use serde::Serialize;

use crate::model::{Issue, StatusEvent, Unit};
use crate::stage::Stage;

/// Settings for one run of the generator.
pub struct Settings {
    pub units: u32,
    pub seed: u64,
    pub project_start: NaiveDate,
    /// The "today" of the data: no event is dated after this.
    pub report_date: NaiveDate,
}

/// The three generated tables.
pub struct Dataset {
    pub units: Vec<Unit>,
    pub events: Vec<StatusEvent>,
    pub issues: Vec<Issue>,
}

const BLOCKS: [&str; 3] = ["A", "B", "C"];
const TYPES: [&str; 4] = ["Unitised panel", "Spandrel panel", "Corner unit", "Door unit"];
/// (category, team) pairs: issues come from production, warehouse and site.
const ISSUE_KINDS: [(&str, &str); 6] = [
    ("Damaged glass", "Production"),
    ("Wrong dimension", "Production"),
    ("Missing part", "Warehouse"),
    ("Damaged in storage", "Warehouse"),
    ("Site access", "Site"),
    ("Sealant defect", "Site"),
];

/// Typical days a unit spends in a stage before the next one (the wait is random,
/// between 1 and twice this). Stored is long on purpose: units wait for the
/// site to be ready, so the KPIs should find it as the bottleneck.
fn typical_days(stage: Stage) -> u64 {
    match stage {
        Stage::Cut | Stage::Built | Stage::Checked => 2,
        Stage::GlassIn => 3,
        Stage::Wrapped | Stage::Picked => 1,
        Stage::Stored => 10,
        Stage::OnSite => 4,
        Stage::NotStarted | Stage::Fitted => 1,
    }
}

/// Build all three tables in memory.
pub fn generate(s: &Settings) -> Dataset {
    let mut rng = StdRng::seed_from_u64(s.seed);
    let mut units = Vec::new();
    let mut events = Vec::new();
    let mut issues = Vec::new();

    for panel_id in 1..=s.units {
        // --- the unit itself ---
        let block = *BLOCKS.choose(&mut rng).unwrap();
        let level: u8 = rng.random_range(1..=8);
        let unit = Unit {
            panel_id,
            name: format!("{block}-L{level:02}-{panel_id:04}"),
            block: block.to_string(),
            level,
            // 3.4 m per floor, rounded to 1 decimal (7 * 3.4 would print 23.800001)
            height_m: (level as f32 * 34.0).round() / 10.0,
            panel_type: TYPES.choose(&mut rng).unwrap().to_string(),
            rack: format!("R{:03}", (panel_id - 1) / 12 + 1),
            kit: format!("KIT-{}", 100 + rng.random_range(0..12)),
            model_guid: format!("{:032x}", rng.random::<u128>()),
        };

        // --- start date: lower levels start first; the top floors may not have started ---
        let start_offset = level as u64 * 35 + rng.random_range(0..90);
        let mut date = s.project_start + Days::new(start_offset);

        // --- some units get held up by an issue at one stage (about 6%) ---
        let hold = rng.random_bool(0.06).then(|| {
            let at_stage: u8 = rng.random_range(1..=8);
            let extra_days: u64 = rng.random_range(25..=60);
            (at_stage, extra_days)
        });

        // --- walk through the stages until the report date ---
        for order in 1..=9u8 {
            if date > s.report_date {
                break; // the next stage hasn't happened yet
            }
            let stage = Stage::from_order(order).unwrap();
            events.push(StatusEvent {
                event_id: events.len() as u32 + 1,
                panel_id,
                step_no: stage.order(),
                step: stage.label().to_string(),
                date,
            });
            let mut wait = rng.random_range(1..=2 * typical_days(stage));
            if let Some((at, extra)) = hold {
                if at == order {
                    // the hold-up: an issue is raised the day the unit reaches this stage
                    wait += extra;
                    let (category, team) = *ISSUE_KINDS.choose(&mut rng).unwrap();
                    let solved = date + Days::new(wait);
                    let is_closed = solved <= s.report_date;
                    issues.push(Issue {
                        issue_id: issues.len() as u32 + 1,
                        panel_id,
                        category: category.to_string(),
                        team: team.to_string(),
                        urgent: true,
                        opened_on: date,
                        closed_on: is_closed.then_some(solved),
                        closed_by: is_closed.then(|| format!("{team} team")),
                    });
                }
            }
            date = date + Days::new(wait);
        }

        // --- small everyday issues that do not stop the unit (about 10% of started units) ---
        let unit_events: Vec<&StatusEvent> =
            events.iter().filter(|e| e.panel_id == panel_id).collect();
        if !unit_events.is_empty() && rng.random_bool(0.10) {
            let created = unit_events.choose(&mut rng).unwrap().date;
            let (category, team) = *ISSUE_KINDS.choose(&mut rng).unwrap();
            let solved = created + Days::new(rng.random_range(1..=6));
            let is_closed = rng.random_bool(0.8) && solved <= s.report_date;
            issues.push(Issue {
                issue_id: issues.len() as u32 + 1,
                panel_id,
                category: category.to_string(),
                team: team.to_string(),
                urgent: false,
                opened_on: created,
                closed_on: is_closed.then_some(solved),
                closed_by: is_closed.then(|| format!("{team} team")),
            });
        }

        units.push(unit);
    }

    Dataset { units, events, issues }
}

/// Write any list of rows to a CSV file (headers come from the struct fields).
pub fn write_csv<T: Serialize>(path: &Path, rows: &[T]) -> Result<(), Box<dyn Error>> {
    let mut writer = csv::Writer::from_path(path)?;
    for row in rows {
        writer.serialize(row)?;
    }
    writer.flush()?;
    Ok(())
}

/// Generate and save panels.csv, panel_steps.csv and issues.csv in `out_dir`.
pub fn run(s: &Settings, out_dir: &Path) -> Result<Dataset, Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;
    let data = generate(s);
    write_csv(&out_dir.join("panels.csv"), &data.units)?;
    write_csv(&out_dir.join("panel_steps.csv"), &data.events)?;
    write_csv(&out_dir.join("issues.csv"), &data.issues)?;
    let (qc, output) = operations(s, &data);
    write_csv(&out_dir.join("qc_checks.csv"), &qc)?;
    write_csv(&out_dir.join("daily_output.csv"), &output)?;
    Ok(data)
}

/// Milestone 13: a quality check when a unit is produced.
#[derive(Serialize)]
pub struct QcCheck {
    pub check_id: u32,
    /// The unit's mark (its `name`), as a factory's QC log would write it.
    pub panel: String,
    pub checked_on: NaiveDate,
    pub result: &'static str,
    pub minutes: u32,
}

/// Milestone 13: the factory's output per day and block (not per unit).
#[derive(Serialize)]
pub struct DailyOutput {
    pub day: NaiveDate,
    pub block: String,
    pub pieces: u32,
    pub scrap: u32,
}

/// Operational tables made from the same units and events, with their own random
/// numbers (seed + 1), so the first three files stay as they were.
pub fn operations(s: &Settings, data: &Dataset) -> (Vec<QcCheck>, Vec<DailyOutput>) {
    let mut rng = StdRng::seed_from_u64(s.seed + 1);
    let produced = Some(Stage::Checked.order());
    let unit = |id: u32| data.units.iter().find(|u| u.panel_id == id);
    let mut qc = Vec::new();
    let mut by_day: std::collections::BTreeMap<(NaiveDate, String), u32> = std::collections::BTreeMap::new();
    for e in data.events.iter().filter(|e| Some(e.step_no) == produced) {
        let Some(u) = unit(e.panel_id) else { continue };
        let rework = rng.random_bool(0.12);
        qc.push(QcCheck {
            check_id: qc.len() as u32 + 1,
            panel: u.name.clone(),
            checked_on: e.date,
            result: if rework { "rework" } else { "ok" },
            minutes: rng.random_range(8..=25) + if rework { 30 } else { 0 },
        });
        *by_day.entry((e.date, u.block.clone())).or_default() += 1;
    }
    let output = by_day
        .into_iter()
        .map(|((day, block), pieces)| DailyOutput { day, block, pieces, scrap: if rng.random_bool(0.2) { rng.random_range(1..=2) } else { 0 } })
        .collect();
    (qc, output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            units: 200,
            seed: 7,
            project_start: NaiveDate::from_ymd_opt(2026, 3, 2).unwrap(),
            report_date: NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(),
        }
    }

    #[test]
    fn same_seed_gives_same_data() {
        let a = generate(&settings());
        let b = generate(&settings());
        assert_eq!(a.events.len(), b.events.len());
        assert_eq!(a.units[10].model_guid, b.units[10].model_guid);
    }

    #[test]
    fn stages_and_dates_move_forward_for_every_unit() {
        let d = generate(&settings());
        for pair in d.events.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if a.panel_id == b.panel_id {
                assert_eq!(b.step_no, a.step_no + 1);
                assert!(b.date > a.date);
            }
        }
    }

    #[test]
    fn nothing_is_dated_after_the_report_date() {
        let s = settings();
        let d = generate(&s);
        assert!(d.events.iter().all(|e| e.date <= s.report_date));
        assert!(d.issues.iter().all(|i| i.closed_on.map_or(true, |x| x <= s.report_date)));
    }

    #[test]
    fn every_issue_points_to_a_real_unit() {
        let d = generate(&settings());
        assert!(d.issues.iter().all(|i| i.panel_id >= 1 && i.panel_id <= 200));
    }
}
