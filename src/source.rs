// Milestone 9: where the data comes from.
//
// Every step after loading (filters, current stage, KPIs, the dashboard, the 3D
// links) works on a `Table` and never sees a file. So a new kind of source is
// one function that returns a `Table`; nothing else changes. Power BI works the
// same way: a different connector, the same model.
//
// Two sources so far:
// - CSV files (`[files]` in the config)
// - a SQLite database (`[source]`): each table is a SQL query or a table name.
//
// SQLite keeps a whole database in one file, so there is no server to install
// or sign in to. The database is opened read-only: a query can only read.

use std::error::Error;
use std::path::Path;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

use crate::table::Table;

/// Run a query and return its rows as a Table. A single word is taken as a
/// table name (`units` means `SELECT * FROM "units"`).
pub fn read_sqlite(db: &Path, query: &str) -> Result<Table, Box<dyn Error>> {
    if !db.is_file() {
        return Err(format!("database {} not found", db.display()).into());
    }
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("cannot open {}: {e}", db.display()))?;
    let sql = if query.trim().chars().all(|c| c.is_alphanumeric() || c == '_') {
        format!("SELECT * FROM \"{}\"", query.trim())
    } else {
        query.to_string()
    };
    let mut st = conn.prepare(&sql).map_err(|e| format!("{}: {e}\n  query: {sql}", db.display()))?;
    let headers: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
    let n = headers.len();
    let mut table = Table::new(headers);
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let mut row = Vec::with_capacity(n);
        for i in 0..n {
            // Every value becomes text, as if it came from a CSV file; NULL is empty.
            row.push(match r.get_ref(i)? {
                ValueRef::Null => String::new(),
                ValueRef::Integer(v) => v.to_string(),
                ValueRef::Real(v) => v.to_string(),
                ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                ValueRef::Blob(_) => return Err(format!("column \"{}\" holds binary data, which a report cannot show", table.headers[i]).into()),
            });
        }
        table.rows.push(row);
    }
    Ok(table)
}

/// Write tables to a new SQLite database (an existing file is replaced). A
/// column whose every value is a whole number is stored as INTEGER, the rest as
/// TEXT; dates stay as YYYY-MM-DD text, which is how SQLite keeps dates. An
/// empty value is stored as NULL.
pub fn write_sqlite(db: &Path, tables: &[(&str, &Table)]) -> Result<(), Box<dyn Error>> {
    if db.exists() {
        std::fs::remove_file(db)?;
    }
    let mut conn = Connection::open(db)?;
    let tx = conn.transaction()?;
    for (name, t) in tables {
        let ints: Vec<bool> = (0..t.headers.len())
            .map(|c| {
                t.rows.iter().any(|r| !r[c].is_empty())
                    && t.rows.iter().all(|r| r[c].is_empty() || r[c].parse::<i64>().is_ok_and(|v| v.to_string() == r[c]))
            })
            .collect();
        let cols: Vec<String> = t
            .headers
            .iter()
            .zip(&ints)
            .map(|(h, &i)| format!("\"{h}\" {}", if i { "INTEGER" } else { "TEXT" }))
            .collect();
        tx.execute(&format!("CREATE TABLE \"{name}\" ({})", cols.join(", ")), [])?;
        let marks = vec!["?"; t.headers.len()].join(", ");
        let mut ins = tx.prepare(&format!("INSERT INTO \"{name}\" VALUES ({marks})"))?;
        for r in &t.rows {
            let values: Vec<rusqlite::types::Value> = r
                .iter()
                .zip(&ints)
                .map(|(v, &i)| match (v.is_empty(), i) {
                    (true, _) => rusqlite::types::Value::Null,
                    (false, true) => rusqlite::types::Value::Integer(v.parse().unwrap()),
                    (false, false) => rusqlite::types::Value::Text(v.clone()),
                })
                .collect();
            ins.execute(rusqlite::params_from_iter(values))?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(headers: &[&str], rows: &[&[&str]]) -> Table {
        let mut t = Table::new(headers.iter().map(|s| s.to_string()).collect());
        t.rows = rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
        t
    }

    #[test]
    fn a_table_comes_back_from_sqlite_exactly_as_it_went_in() {
        let dir = std::env::temp_dir().join(format!("stageflow-sqlite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        // "007" must stay text (a whole number would lose its zeros); empty is NULL
        let items = t(&["id", "level", "code", "note"], &[&["1", "5", "007", ""], &["2", "12", "8", "late"]]);
        write_sqlite(&db, &[("items", &items)]).unwrap();

        assert_eq!(read_sqlite(&db, "items").unwrap(), items, "a table name reads the whole table");
        let q = read_sqlite(&db, "SELECT id, level FROM items WHERE level > 6").unwrap();
        assert_eq!(q, t(&["id", "level"], &[&["2", "12"]]), "level is a number, so 12 > 6");

        // read-only: a query cannot change the database
        assert!(read_sqlite(&db, "DELETE FROM items").is_err());
        assert_eq!(read_sqlite(&db, "items").unwrap().rows.len(), 2);
        let err = read_sqlite(&db, "SELECT nope FROM items").unwrap_err().to_string();
        assert!(err.contains("query: SELECT nope FROM items"), "{err}");
        assert!(read_sqlite(&dir.join("missing.db"), "items").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
