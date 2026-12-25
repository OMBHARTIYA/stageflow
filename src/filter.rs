// Milestone 4: filters, the slicers.
//
// In Power BI, picking "Block A" in a slicer changes the filter context and every
// measure on the page recalculates for those units only. stageflow does the same:
//
//   --filter block=A                 one value
//   --filter level=3,4               several values of one column: 3 OR 4
//   --filter block=A --filter level=3   different columns: A AND 3
//
// Only the columns listed under [columns] filters in the config can be used,
// like only the fields placed in slicers can filter a report page.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::config::Config;
use crate::table::Table;

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub column: String,
    /// Keep a row if its value is any of these.
    pub values: Vec<String>,
}

/// Turn ["block=A", "level=3,4"] into filters. The same column twice adds values (OR).
/// PowerShell splits `level=3,4` into "level=3" and "4" before we see it, so a
/// bare value (no "=") is taken as one more value for the filter just before it.
pub fn parse(raw: &[String]) -> Result<Vec<Filter>, String> {
    let mut out: Vec<Filter> = Vec::new();
    for r in raw {
        let Some((column, values)) = r.split_once('=') else {
            let last = out.last_mut().ok_or_else(|| {
                format!("filter \"{r}\" should look like COLUMN=VALUE, for example block=A")
            })?;
            last.values.extend(r.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()));
            continue;
        };
        let column = column.trim().to_string();
        let values: Vec<String> = values.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
        if column.is_empty() || values.is_empty() {
            return Err(format!("filter \"{r}\" needs a column and at least one value"));
        }
        match out.iter_mut().find(|f| f.column == column) {
            Some(f) => f.values.extend(values),
            None => out.push(Filter { column, values }),
        }
    }
    Ok(out)
}

/// Check each filter against the config and the data, with errors that say what is allowed.
pub fn check(cfg: &Config, items: &Table, filters: &[Filter]) -> Result<(), String> {
    for f in filters {
        if !cfg.columns.filters.contains(&f.column) {
            return Err(format!(
                "\"{}\" is not a filter column; the config allows: {}",
                f.column,
                cfg.columns.filters.join(", ")
            ));
        }
        let present = distinct_values(items, &f.column)?;
        for v in &f.values {
            if !present.iter().any(|(p, _)| p == v) {
                let shown: Vec<&str> = present.iter().take(15).map(|(p, _)| p.as_str()).collect();
                return Err(format!(
                    "no item has {} = \"{v}\"; values are: {}{}",
                    f.column,
                    shown.join(", "),
                    if present.len() > 15 { ", ..." } else { "" }
                ));
            }
        }
    }
    Ok(())
}

/// Keep only the rows that pass every filter.
pub fn apply(table: &Table, filters: &[Filter]) -> Result<Table, String> {
    let cols: Vec<(usize, &Filter)> =
        filters.iter().map(|f| table.col(&f.column).map(|c| (c, f))).collect::<Result<_, _>>()?;
    let mut out = Table::new(table.headers.clone());
    out.rows = table
        .rows
        .iter()
        .filter(|row| cols.iter().all(|(c, f)| f.values.contains(&row[*c])))
        .cloned()
        .collect();
    Ok(out)
}

/// The same for a shared table, which without a filter is simply shared again.
pub fn apply_shared(table: &Arc<Table>, filters: &[Filter]) -> Result<Arc<Table>, String> {
    if filters.is_empty() { Ok(table.clone()) } else { apply(table, filters).map(Arc::new) }
}

/// Keep only the rows whose ID column is in `ids` (events and issues of the filtered items).
pub fn keep_ids(table: &Table, id_column: &str, ids: &HashSet<String>) -> Result<Table, String> {
    let c = table.col(id_column)?;
    let mut out = Table::new(table.headers.clone());
    out.rows = table.rows.iter().filter(|r| ids.contains(&r[c])).cloned().collect();
    Ok(out)
}

/// The values in a column with how many rows have each (what a slicer lists).
/// Sorted as numbers when every value is a number, else alphabetically.
pub fn distinct_values(table: &Table, column: &str) -> Result<Vec<(String, usize)>, String> {
    let c = table.col(column)?;
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for r in &table.rows {
        *counts.entry(&r[c]).or_default() += 1;
    }
    let mut list: Vec<(&str, usize)> = counts.into_iter().collect();
    list.sort_unstable();
    if let Some(numbers) = list.iter().map(|(v, _)| v.parse::<f64>().ok()).collect::<Option<Vec<f64>>>() {
        let mut both: Vec<_> = numbers.into_iter().zip(list).collect();
        both.sort_by(|a, b| a.0.total_cmp(&b.0));
        list = both.into_iter().map(|(_, v)| v).collect();
    }
    Ok(list.into_iter().map(|(v, n)| (v.to_string(), n)).collect())
}

/// "block = A, level = 3 or 4", or "none".
pub fn describe(filters: &[Filter]) -> String {
    if filters.is_empty() {
        return "none".to_string();
    }
    filters
        .iter()
        .map(|f| format!("{} = {}", f.column, f.values.join(" or ")))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;

    fn items() -> Table {
        Table {
            headers: vec!["id".into(), "zone".into()],
            rows: vec![
                vec!["1".into(), "A".into()],
                vec!["2".into(), "B".into()],
                vec!["3".into(), "B".into()],
                vec!["4".into(), "C".into()],
            ],
        }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn same_column_twice_means_or() {
        let f = parse(&s(&["zone=A", "zone=B,C"])).unwrap();
        assert_eq!(f, vec![Filter { column: "zone".into(), values: s(&["A", "B", "C"]) }]);
        assert_eq!(describe(&f), "zone = A or B or C");
    }

    #[test]
    fn powershell_split_values_join_the_filter_before() {
        // PowerShell turns `--filter level=3,4` into "level=3" "4"
        let f = parse(&s(&["level=3", "4", "block=A"])).unwrap();
        assert_eq!(f[0], Filter { column: "level".into(), values: s(&["3", "4"]) });
        assert_eq!(f[1].values, s(&["A"]));
    }

    #[test]
    fn bad_filter_text_is_explained() {
        assert!(parse(&s(&["zoneA"])).unwrap_err().contains("COLUMN=VALUE"));
        assert!(parse(&s(&["zone="])).is_err());
    }

    #[test]
    fn apply_keeps_matching_rows_only() {
        let f = parse(&s(&["zone=B"])).unwrap();
        let t = apply(&items(), &f).unwrap();
        assert_eq!(t.rows.len(), 2);
        assert!(t.rows.iter().all(|r| r[1] == "B"));
        // no filters: everything stays
        assert_eq!(apply(&items(), &[]).unwrap().rows.len(), 4);
    }

    #[test]
    fn check_names_the_allowed_columns_and_values() {
        let cfg = test_config(); // filters = ["zone"]
        let wrong_col = parse(&s(&["id=1"])).unwrap();
        assert!(check(&cfg, &items(), &wrong_col).unwrap_err().contains("allows: zone"));
        let wrong_val = parse(&s(&["zone=Z"])).unwrap();
        assert!(check(&cfg, &items(), &wrong_val).unwrap_err().contains("values are: A, B, C"));
        assert!(check(&cfg, &items(), &parse(&s(&["zone=C"])).unwrap()).is_ok());
    }

    #[test]
    fn numbers_sort_as_numbers() {
        let t = Table { headers: vec!["level".into()], rows: vec![vec!["10".into()], vec!["9".into()], vec!["10".into()]] };
        assert_eq!(distinct_values(&t, "level").unwrap(), vec![("9".into(), 1), ("10".into(), 2)]);
    }

    #[test]
    fn keep_ids_follows_the_filtered_items() {
        let ids: HashSet<String> = ["2".to_string()].into();
        assert_eq!(keep_ids(&items(), "id", &ids).unwrap().rows, vec![s(&["2", "B"])]);
    }
}
