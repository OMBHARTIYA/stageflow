// Second synthetic dataset: manufacturing batches.
//
// Its only job is to prove that stageflow is general: different items, different
// stages, different column names, same `build` command with another config file.
// All data is invented.

use std::error::Error;
use std::fs;
use std::path::Path;

use chrono::{Days, NaiveDate};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};
use serde::Serialize;

use crate::generate::write_csv;

pub const STEPS: [&str; 6] = ["Released", "Mixing", "Production", "Quality check", "Packed", "Dispatched"];
/// Typical days spent at each step before the next (the wait is random, 0 to twice this).
/// Quality check is slow on purpose, so the KPIs should find it as the bottleneck.
const TYPICAL_DAYS: [u64; 6] = [1, 1, 2, 3, 1, 1];
const LINES: [&str; 2] = ["Line 1", "Line 2"];
const PRODUCTS: [&str; 4] = ["Product A", "Product B", "Product C", "Product D"];
/// (defect, area) pairs.
const DEFECTS: [(&str, &str); 4] = [
    ("Thickness out of range", "Production"),
    ("Surface defect", "Production"),
    ("Machine downtime", "Maintenance"),
    ("Label error", "Packing"),
];

#[derive(Debug, Serialize)]
pub struct Batch {
    pub batch_no: String,
    pub line: String,
    pub product: String,
    pub shift: String,
    pub planned_kg: u32,
}

#[derive(Debug, Serialize)]
pub struct BatchStep {
    pub batch_no: String,
    pub step: String,
    pub step_date: NaiveDate,
}

#[derive(Debug, Serialize)]
pub struct BatchDefect {
    pub batch_no: String,
    pub defect: String,
    pub area: String,
    pub opened: NaiveDate,
    pub closed: Option<NaiveDate>,
}

pub struct Dataset {
    pub batches: Vec<Batch>,
    pub steps: Vec<BatchStep>,
    pub defects: Vec<BatchDefect>,
}

pub fn generate(batches: u32, seed: u64, report_date: NaiveDate) -> Dataset {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut data = Dataset { batches: Vec::new(), steps: Vec::new(), defects: Vec::new() };

    for n in 1..=batches {
        let batch_no = format!("BATCH-{n:05}");

        // Batches are released over the last 40 days and keep moving until the report date.
        let released = report_date - Days::new(rng.random_range(0..40));

        // About 5% hit a defect that holds them at one step for 6-15 extra days.
        let hold = rng.random_bool(0.05).then(|| (rng.random_range(0..STEPS.len() - 1), rng.random_range(6..=15)));

        let mut date = released;
        for (i, step) in STEPS.iter().enumerate() {
            if date > report_date {
                break;
            }
            data.steps.push(BatchStep {
                batch_no: batch_no.clone(),
                step: step.to_string(),
                step_date: date,
            });
            let mut wait = rng.random_range(0..=2 * TYPICAL_DAYS[i]);
            if let Some((at, extra)) = hold {
                if at == i {
                    wait += extra;
                    let (defect, area) = *DEFECTS.choose(&mut rng).unwrap();
                    let closed = date + Days::new(wait);
                    data.defects.push(BatchDefect {
                        batch_no: batch_no.clone(),
                        defect: defect.to_string(),
                        area: area.to_string(),
                        opened: date,
                        closed: (closed <= report_date).then_some(closed),
                    });
                }
            }
            date = date + Days::new(wait);
        }

        // Small defects fixed on the spot (about 8%).
        if rng.random_bool(0.08) {
            let (defect, area) = *DEFECTS.choose(&mut rng).unwrap();
            let closed = released + Days::new(rng.random_range(0..=2));
            data.defects.push(BatchDefect {
                batch_no: batch_no.clone(),
                defect: defect.to_string(),
                area: area.to_string(),
                opened: released,
                closed: (rng.random_bool(0.85) && closed <= report_date).then_some(closed),
            });
        }

        data.batches.push(Batch {
            batch_no,
            line: LINES.choose(&mut rng).unwrap().to_string(),
            product: PRODUCTS.choose(&mut rng).unwrap().to_string(),
            shift: if rng.random_bool(0.5) { "Day" } else { "Night" }.to_string(),
            planned_kg: rng.random_range(5..=40) * 100,
        });
    }
    data
}

/// Generate and save batches.csv, batch_steps.csv and batch_defects.csv.
pub fn run(batches: u32, seed: u64, report_date: NaiveDate, out_dir: &Path) -> Result<Dataset, Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;
    let data = generate(batches, seed, report_date);
    write_csv(&out_dir.join("batches.csv"), &data.batches)?;
    write_csv(&out_dir.join("batch_steps.csv"), &data.steps)?;
    write_csv(&out_dir.join("batch_defects.csv"), &data.defects)?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_batch_is_released_and_nothing_is_in_the_future() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let d = generate(200, 1, today);
        assert_eq!(d.batches.len(), 200);
        for b in &d.batches {
            assert!(d.steps.iter().any(|s| s.batch_no == b.batch_no && s.step == "Released"));
        }
        assert!(d.steps.iter().all(|s| s.step_date <= today));
    }
}
