// Milestone 1: the three tables, written as Rust structs.
//
// A struct is one row type: it says which columns a row has and what type each
// column is (like the column list and data types in Power Query).
// `#[derive(Serialize)]` lets the csv library turn a row into a CSV line;
// the field names become the column headers.

use chrono::NaiveDate;
use serde::Serialize;

/// One façade panel (panels.csv).
#[derive(Debug, Clone, Serialize)]
pub struct Unit {
    pub panel_id: u32,
    pub name: String,
    pub block: String,
    pub level: u8,
    pub height_m: f32,
    pub panel_type: String,
    pub rack: String,
    pub kit: String,
    pub model_guid: String,
}

/// One stage a unit reached, with the date (panel_steps.csv).
#[derive(Debug, Clone, Serialize)]
pub struct StatusEvent {
    pub event_id: u32,
    pub panel_id: u32,
    pub step_no: u8,
    pub step: String,
    pub date: NaiveDate,
}

/// One reported problem on a unit (issues.csv).
#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub issue_id: u32,
    pub panel_id: u32,
    pub category: String,
    pub team: String,
    pub urgent: bool,
    pub opened_on: NaiveDate,
    /// Empty (None) while the issue is still open.
    pub closed_on: Option<NaiveDate>,
    pub closed_by: Option<String>,
}
