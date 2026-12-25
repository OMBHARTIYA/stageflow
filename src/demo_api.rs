// Milestone 14: a synthetic web API to try the API connector on, with nothing
// real behind it. `stageflow demo-api` serves the generated façade data (output/
// facade) as JSON pages on 127.0.0.1, the way a production system's API would:
//
//   GET /api/panels?page=1&size=200   {"data": [...], "next": "/api/panels?page=2&size=200"}
//   GET /api/steps   GET /api/issues   GET /api/qc
//
// Units come nested ({"location": {"block": "A", "level": 5}}) as many APIs send
// them. With --live the stage history grows while it runs: it starts 60 days
// before the report date and one day passes each minute, so the studio's refresh
// has new rows to bring. With --token, requests need "Authorization: Bearer <token>".

use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::NaiveDate;
use serde_json::{json, Map, Value};

use crate::table::Table;

struct Demo {
    dir: PathBuf,
    token: Option<String>,
    live: Option<(Instant, NaiveDate)>,
    /// The table that grows with --live, and its date column.
    live_table: String,
    live_column: String,
}

/// A CSV value as JSON: whole numbers and decimals as numbers, empty as null.
fn value(v: &str) -> Value {
    if v.is_empty() {
        Value::Null
    } else if let Ok(i) = v.parse::<i64>() {
        json!(i)
    } else if let Some(f) = v.parse::<f64>().ok().filter(|f| f.is_finite() && v.contains('.')) {
        json!(f)
    } else {
        json!(v)
    }
}

/// The rows of one CSV as records; `nest` moves those columns under one key.
fn records(t: &Table, nest: Option<(&str, &[&str])>) -> Vec<Value> {
    t.rows
        .iter()
        .map(|r| {
            let mut o = Map::new();
            let mut inner = Map::new();
            for (h, v) in t.headers.iter().zip(r) {
                match nest {
                    Some((_, cols)) if cols.contains(&h.as_str()) => {
                        inner.insert(h.clone(), value(v));
                    }
                    _ => {
                        o.insert(h.clone(), value(v));
                    }
                }
            }
            if let Some((key, _)) = nest {
                o.insert(key.to_string(), Value::Object(inner));
            }
            Value::Object(o)
        })
        .collect()
}

async fn list(State(d): State<Arc<Demo>>, Path(what): Path<String>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if let Some(t) = &d.token {
        let ok = headers.get("authorization").and_then(|h| h.to_str().ok()) == Some(format!("Bearer {t}").as_str());
        if !ok {
            return (StatusCode::UNAUTHORIZED, Json(json!({"error": "send Authorization: Bearer <token>"}))).into_response();
        }
    }
    let (file, nest): (&str, Option<(&str, &[&str])>) = match what.as_str() {
        "panels" => ("panels.csv", Some(("location", &["block", "level", "height_m"]))),
        "steps" => ("panel_steps.csv", None),
        "issues" => ("issues.csv", None),
        "qc" => ("qc_checks.csv", None),
        // milestone 15: any other CSV in the folder, by its name (/api/pods → pods.csv)
        w if w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && d.dir.join(format!("{w}.csv")).is_file() => (Box::leak(format!("{w}.csv").into_boxed_str()) as &str, None),
        _ => return (StatusCode::NOT_FOUND, Json(json!({"error": "no such table here"}))).into_response(),
    };
    let mut t = match Table::read_csv(&d.dir.join(file)) {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response(),
    };
    // --live: only what had happened by the moving day
    if let Some((start, from)) = d.live.filter(|_| file == d.live_table) {
        let today = from + chrono::Days::new(start.elapsed().as_secs() / 60);
        if let Ok(c) = t.col(&d.live_column) {
            t.rows.retain(|r| NaiveDate::parse_from_str(&r[c], "%Y-%m-%d").is_ok_and(|x| x <= today));
        }
    }
    let size: usize = q.get("size").and_then(|s| s.parse().ok()).unwrap_or(200).clamp(1, 1000);
    let page: usize = q.get("page").and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    let all = records(&t, nest);
    let rows: Vec<Value> = all.iter().skip((page - 1) * size).take(size).cloned().collect();
    let next = (page * size < all.len()).then(|| format!("/api/{what}?page={}&size={size}", page + 1));
    Json(json!({"data": rows, "page": page, "total": all.len(), "next": next})).into_response()
}

pub fn run(dir: PathBuf, port: u16, token: Option<String>, live: Option<String>) -> Result<(), Box<dyn Error>> {
    if !dir.is_dir() {
        return Err(format!("{} not found: run `stageflow generate` first", dir.display()).into());
    }
    // --live TABLE.COLUMN (default panel_steps.date, the façade's stage history)
    let (live_table, live_column) = match live.as_deref() {
        Some(spec) if !spec.is_empty() => {
            let (t, c) = spec.split_once('.').ok_or("--live wants TABLE.COLUMN, e.g. pod_steps.done_at")?;
            (format!("{t}.csv"), c.to_string())
        }
        _ => ("panel_steps.csv".to_string(), "date".to_string()),
    };
    let live = if live.is_some() {
        let events = Table::read_csv(&dir.join(&live_table))?;
        let c = events.col(&live_column)?;
        let last = events.rows.iter().filter_map(|r| NaiveDate::parse_from_str(&r[c], "%Y-%m-%d").ok()).max().ok_or("no dated events")?;
        Some((Instant::now(), last - chrono::Days::new(60)))
    } else {
        None
    };
    let state = Arc::new(Demo { dir, token, live, live_table, live_column });
    let app = Router::new().route("/api/{what}", get(list)).with_state(state.clone());
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        let addr = format!("127.0.0.1:{port}");
        let listener = tokio::net::TcpListener::bind(&addr).await?;
        // every CSV in the folder is a table: /api/<file name without .csv>
        let mut names: Vec<String> = std::fs::read_dir(&state.dir)?
            .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".csv").map(str::to_string))
            .collect();
        names.sort();
        println!("synthetic API on http://{addr}/api/   (Ctrl+C to stop)");
        println!("  tables: {}", names.join(", "));
        if let Some((_, from)) = state.live {
            println!("  live: {} starts on {from} and one day passes each minute", state.live_table.trim_end_matches(".csv"));
        }
        axum::serve(listener, app).await?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_rows_become_typed_and_nested_records_that_the_connector_flattens_back() {
        let mut t = Table::new(vec!["panel_id".into(), "name".into(), "block".into(), "height_m".into(), "solved".into()]);
        t.rows = vec![vec!["7".into(), "A-L02-0007".into(), "A".into(), "6.8".into(), "".into()]];
        let r = records(&t, Some(("location", &["block", "height_m"])));
        assert_eq!(r[0], json!({"panel_id": 7, "name": "A-L02-0007", "solved": null, "location": {"block": "A", "height_m": 6.8}}));
        let back = crate::connect::json_table(&r);
        assert_eq!(back.headers, ["panel_id", "name", "solved", "location.block", "location.height_m"]);
        assert_eq!(back.rows[0], ["7", "A-L02-0007", "", "A", "6.8"]);
    }
}
