// Milestone 3: write tables as Parquet, with real column types.
//
// CSV stores everything as text. Parquet stores each column with a type
// (whole number, decimal, date, true/false, text), compressed, so Power BI or
// Fabric load it without a "Changed Type" step. Here we look at each column's
// values and pick the narrowest type that fits all of them: the same guess
// Power Query makes when it adds "Changed Type" automatically.

use std::error::Error;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use arrow_array::{ArrayRef, BooleanArray, Date32Array, Float64Array, Int64Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use chrono::NaiveDate;
use parquet::arrow::ArrowWriter;
use parquet::basic::Compression;
use parquet::file::properties::WriterProperties;

use crate::table::Table;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum ColType {
    Int,
    Float,
    Date,
    Bool,
    Text,
}

fn as_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// Guess a column's type from its values. Empty cells are allowed (they become nulls).
pub fn guess_type<'a>(values: impl Iterator<Item = &'a str> + Clone) -> ColType {
    let filled = values.filter(|v| !v.is_empty());
    if filled.clone().next().is_none() {
        return ColType::Text;
    }
    if filled.clone().all(|v| v.parse::<i64>().is_ok()) {
        ColType::Int
    } else if filled.clone().all(|v| v.parse::<f64>().is_ok()) {
        ColType::Float
    } else if filled.clone().all(|v| as_date(v).is_some()) {
        ColType::Date
    } else if filled.clone().all(|v| v == "true" || v == "false") {
        ColType::Bool
    } else {
        ColType::Text
    }
}

/// Build the typed column for column number `c`.
fn column(table: &Table, c: usize, t: ColType) -> (DataType, ArrayRef) {
    let cells = table.rows.iter().map(|r| r[c].as_str());
    let blank = |v: &str| v.is_empty();
    match t {
        ColType::Int => (
            DataType::Int64,
            Arc::new(Int64Array::from(cells.map(|v| (!blank(v)).then(|| v.parse().unwrap())).collect::<Vec<_>>())),
        ),
        ColType::Float => (
            DataType::Float64,
            Arc::new(Float64Array::from(cells.map(|v| (!blank(v)).then(|| v.parse().unwrap())).collect::<Vec<_>>())),
        ),
        ColType::Date => {
            let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
            // Parquet dates are "days since 1 Jan 1970".
            let days = cells.map(|v| as_date(v).map(|d| (d - epoch).num_days() as i32));
            (DataType::Date32, Arc::new(Date32Array::from(days.collect::<Vec<_>>())))
        }
        ColType::Bool => (
            DataType::Boolean,
            Arc::new(BooleanArray::from(cells.map(|v| (!blank(v)).then(|| v == "true")).collect::<Vec<_>>())),
        ),
        ColType::Text => (
            DataType::Utf8,
            Arc::new(StringArray::from(cells.map(|v| (!blank(v)).then_some(v)).collect::<Vec<_>>())),
        ),
    }
}

/// Write a table to a .parquet file. Returns the type chosen for each column.
pub fn write_parquet(table: &Table, path: &Path) -> Result<Vec<ColType>, Box<dyn Error>> {
    let mut fields = Vec::new();
    let mut arrays = Vec::new();
    let mut types = Vec::new();
    for (c, name) in table.headers.iter().enumerate() {
        let t = guess_type(table.rows.iter().map(|r| r[c].as_str()));
        let (dtype, array) = column(table, c, t);
        fields.push(Field::new(name, dtype, true));
        arrays.push(array);
        types.push(t);
    }
    let batch = RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays)?;
    // Snappy: fast compression, the usual default for Parquet.
    let props = WriterProperties::builder().set_compression(Compression::SNAPPY).build();
    let mut writer = ArrowWriter::try_new(File::create(path)?, batch.schema(), Some(props))?;
    writer.write(&batch)?;
    writer.close()?;
    Ok(types)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_guessed_like_changed_type() {
        assert_eq!(guess_type(["1", "2", ""].into_iter()), ColType::Int);
        assert_eq!(guess_type(["1", "2.5"].into_iter()), ColType::Float);
        assert_eq!(guess_type(["2026-12-01", ""].into_iter()), ColType::Date);
        assert_eq!(guess_type(["true", "false"].into_iter()), ColType::Bool);
        assert_eq!(guess_type(["KIT-101", "7"].into_iter()), ColType::Text);
        assert_eq!(guess_type(["", ""].into_iter()), ColType::Text);
    }

    #[test]
    fn writes_a_readable_parquet_file() {
        let t = Table {
            headers: vec!["id".into(), "day".into(), "name".into()],
            rows: vec![
                vec!["1".into(), "2026-12-01".into(), "A".into()],
                vec!["2".into(), "".into(), "B".into()],
            ],
        };
        let path = std::env::temp_dir().join("stageflow_test.parquet");
        let types = write_parquet(&t, &path).unwrap();
        assert_eq!(types, vec![ColType::Int, ColType::Date, ColType::Text]);

        // Read it back and check the row count.
        let file = File::open(&path).unwrap();
        let reader = parquet::file::reader::SerializedFileReader::new(file).unwrap();
        use parquet::file::reader::FileReader;
        assert_eq!(reader.metadata().file_metadata().num_rows(), 2);
        std::fs::remove_file(path).ok();
    }
}
