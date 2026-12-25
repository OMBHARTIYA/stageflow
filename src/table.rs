// Milestone 2: a simple table that can hold any CSV file.
//
// The generator (milestone 1) used fixed structs because it knows its columns.
// The general tool does not: the columns come from the config. So a Table is
// just a header row plus rows of text, like a Power Query table before
// "Changed Type". Columns are found by name.

use std::error::Error;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(headers: Vec<String>) -> Table {
        Table { headers, rows: Vec::new() }
    }

    /// Read a whole CSV file into memory.
    pub fn read_csv(path: &Path) -> Result<Table, Box<dyn Error>> {
        let mut reader = csv::Reader::from_path(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let headers = reader.headers()?.iter().map(String::from).collect();
        let mut table = Table::new(headers);
        for record in reader.records() {
            table.rows.push(record?.iter().map(String::from).collect());
        }
        Ok(table)
    }

    /// Milestone 11: read a CSV or a spreadsheet (Excel .xlsx/.xlsm/.xls, or .ods),
    /// chosen by the file's extension. A spreadsheet's first sheet is read; its
    /// first non-empty row holds the column names. Excel date cells become
    /// YYYY-MM-DD, whole numbers lose their ".0", empty cells become "".
    /// Milestone 16: "book.xlsx#History" reads the sheet named History, and a CSV
    /// may be written the way Excel does it in any country (see `parse_csv`).
    pub fn read_any(path: &Path) -> Result<Table, Box<dyn Error>> {
        let (path, sheet) = split_sheet(path);
        if !is_workbook(&path) {
            let bytes = std::fs::read(&path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
            return parse_csv(&bytes).map_err(|e| format!("{}: {e}", path.display()).into());
        }
        use calamine::{open_workbook_auto, Data, Reader};
        let mut book = open_workbook_auto(&path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let names = book.sheet_names();
        // the named sheet, else the first one with anything in it
        let sheet = match sheet {
            Some(s) if names.contains(&s) => s,
            Some(s) => return Err(format!("{} has no sheet \"{s}\"; its sheets are: {}", path.display(), names.join(", ")).into()),
            None => names
                .iter()
                .find(|n| book.worksheet_range(n).is_ok_and(|r| !r.is_empty()))
                .or(names.first())
                .cloned()
                .ok_or_else(|| format!("{} has no sheets", path.display()))?,
        };
        let range = book.worksheet_range(&sheet).map_err(|e| format!("{}: {e}", path.display()))?;
        let cell = |d: &Data| -> String {
            match d {
                Data::Empty => String::new(),
                Data::String(s) => s.trim().to_string(),
                Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
                Data::Float(f) => f.to_string(),
                Data::Int(i) => i.to_string(),
                Data::Bool(b) => b.to_string(),
                Data::DateTime(dt) => dt.as_datetime().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_else(|| dt.to_string()),
                Data::DateTimeIso(s) => s.get(..10).unwrap_or(s).to_string(),
                Data::DurationIso(s) => s.clone(),
                Data::Error(e) => format!("#{e:?}"),
            }
        };
        let mut rows = range.rows().map(|r| r.iter().map(cell).collect::<Vec<String>>()).skip_while(|r| r.iter().all(String::is_empty));
        let headers: Vec<String> = rows.next().ok_or_else(|| format!("{}: the first sheet is empty", path.display()))?;
        let mut table = Table::new(tidy_headers(headers));
        for r in rows.filter(|r| !r.iter().all(String::is_empty)) {
            table.rows.push(r);
        }
        Ok(table)
    }

    /// Write the table to a CSV file.
    pub fn write_csv(&self, path: &Path) -> Result<(), Box<dyn Error>> {
        let mut writer = csv::Writer::from_path(path)?;
        writer.write_record(&self.headers)?;
        for row in &self.rows {
            writer.write_record(row)?;
        }
        writer.flush()?;
        Ok(())
    }

    /// The position of a column, or a clear error naming the file's columns.
    pub fn col(&self, name: &str) -> Result<usize, String> {
        self.headers.iter().position(|h| h == name).ok_or_else(|| {
            format!("column \"{name}\" not found; columns are: {}", self.headers.join(", "))
        })
    }
}

pub fn is_workbook(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "xlsb" | "ods")
}

/// "folder/book.xlsx#Sheet" → the file and the sheet. A `#` in a file's own name
/// stays part of it.
pub fn split_sheet(path: &Path) -> (PathBuf, Option<String>) {
    if !path.exists() {
        if let Some((file, sheet)) = path.to_string_lossy().rsplit_once('#') {
            if is_workbook(Path::new(file)) && !sheet.is_empty() {
                return (PathBuf::from(file), Some(sheet.to_string()));
            }
        }
    }
    (path.to_path_buf(), None)
}

/// The sheets of a workbook that hold anything (a CSV has none).
pub fn sheets(path: &Path) -> Vec<String> {
    use calamine::{open_workbook_auto, Reader};
    let (file, _) = split_sheet(path);
    if !is_workbook(&file) {
        return vec![];
    }
    let Ok(mut book) = open_workbook_auto(&file) else { return vec![] };
    book.sheet_names().into_iter().filter(|n| book.worksheet_range(n).is_ok_and(|r| !r.is_empty())).collect()
}

/// Column names people can choose from: trimmed, never empty, never twice.
pub fn tidy_headers(headers: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(headers.len());
    for (i, h) in headers.into_iter().enumerate() {
        let base = if h.trim().is_empty() { format!("Column {}", i + 1) } else { h.trim().to_string() };
        let mut name = base.clone();
        let mut n = 2;
        while out.contains(&name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        out.push(name);
    }
    out
}

/// A text file's bytes as text: UTF-8 (with or without a mark), UTF-16 (Excel's
/// "Unicode text"), or else Windows-1250, which an older Excel writes in Poland
/// and Central Europe (and agrees with the western one on most letters).
fn decode(bytes: &[u8]) -> String {
    if let Some((enc, skip)) = encoding_rs::Encoding::for_bom(bytes) {
        return enc.decode_without_bom_handling(&bytes[skip..]).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1250.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

/// The character between the columns: of comma, semicolon, tab and bar, the one
/// the header line has most of, outside quotes. (Excel writes semicolons where the
/// comma is the decimal sign, so in most of Europe.)
fn delimiter(text: &str) -> u8 {
    let mut counts = [(b',', 0usize), (b';', 0), (b'\t', 0), (b'|', 0)];
    let mut quoted = false;
    for b in text.trim_start_matches(['\r', '\n']).bytes() {
        match b {
            b'"' => quoted = !quoted,
            b'\n' if !quoted => break,
            _ if !quoted => {
                if let Some(c) = counts.iter_mut().find(|c| c.0 == b) {
                    c.1 += 1;
                }
            }
            _ => {}
        }
    }
    // the first of the biggest, so a file with one column stays a comma file
    let most = counts.iter().map(|c| c.1).max().unwrap_or(0);
    counts.iter().find(|c| c.1 == most).map(|c| c.0).unwrap_or(b',')
}

/// Milestone 16: a CSV as other programs write it. Finds the separator and the
/// letters' encoding, skips Excel's "sep=;" line and empty lines, trims the cells,
/// fills short rows, and reads decimal commas ("12,5") as numbers.
pub fn parse_csv(bytes: &[u8]) -> Result<Table, String> {
    let text = decode(bytes);
    let mut body = text.as_str();
    let mut sep = None;
    if let Some(rest) = body.strip_prefix("sep=") {
        sep = rest.bytes().next();
        body = rest.split_once('\n').map(|(_, b)| b).unwrap_or("");
    }
    let sep = sep.unwrap_or_else(|| delimiter(body));
    let mut reader = csv::ReaderBuilder::new().delimiter(sep).flexible(true).trim(csv::Trim::All).from_reader(body.as_bytes());
    let headers: Vec<String> = reader.headers().map_err(|e| e.to_string())?.iter().map(String::from).collect();
    if headers.iter().all(|h| h.is_empty()) {
        return Err("the file is empty".into());
    }
    let mut table = Table::new(tidy_headers(headers));
    let n = table.headers.len();
    for record in reader.records() {
        let record = record.map_err(|e| e.to_string())?;
        let mut row: Vec<String> = record.iter().map(String::from).collect();
        if row.iter().all(|v| v.is_empty()) {
            continue;
        }
        if row.len() > n && row[n..].iter().any(|v| !v.is_empty()) {
            let line = record.position().map(|p| p.line()).unwrap_or(0);
            return Err(format!("line {line} has {} values, but there are {n} columns", row.len()));
        }
        row.resize(n, String::new());
        table.rows.push(row);
    }
    if sep != b',' {
        decimal_commas(&mut table);
    }
    Ok(table)
}

/// "12,5" → "12.5", in columns where every value is a number written that way.
fn decimal_commas(t: &mut Table) {
    let number = |v: &str| {
        let v = v.strip_prefix('-').unwrap_or(v);
        let (a, b) = v.split_once(',').unwrap_or((v, "0"));
        !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())
    };
    for c in 0..t.headers.len() {
        let filled = || t.rows.iter().map(|r| r[c].as_str()).filter(|v| !v.is_empty());
        if filled().any(|v| v.contains(',')) && filled().all(number) {
            for r in &mut t.rows {
                r[c] = r[c].replace(',', ".");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_excel_sheet_reads_like_a_csv_with_dates_and_whole_numbers() {
        let t = Table::read_any(&Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/orders/orders.xlsx")).unwrap();
        assert_eq!(t.headers, ["Order No", "Zone", "Customer", "Weight kg", "Placed"]);
        assert_eq!(t.rows.len(), 60);
        assert!(t.rows[0][0].starts_with("WO-"));
        assert!(t.rows[0][3].parse::<u32>().is_ok(), "a whole number has no .0: {}", t.rows[0][3]);
        assert!(chrono::NaiveDate::parse_from_str(&t.rows[0][4], "%Y-%m-%d").is_ok(), "a date cell: {}", t.rows[0][4]);
    }

    #[test]
    fn a_csv_reads_whatever_country_wrote_it() {
        // Excel in Poland: semicolons, decimal commas, Windows-1250 letters
        let t = parse_csv(b"Nr;Kolor;Waga\r\nA-1;\xbf\xf3\xb3ty;12,5\r\nA-2 ;czerwony;7\r\n;;\r\n").unwrap();
        assert_eq!(t.headers, ["Nr", "Kolor", "Waga"]);
        assert_eq!(t.rows, [["A-1", "żółty", "12.5"], ["A-2", "czerwony", "7"]]);
        // Excel's "Unicode text": UTF-16 with tabs
        let utf16: Vec<u8> = [0xffu8, 0xfe].into_iter().chain("id\tname\n1\tŁódź\n".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(parse_csv(&utf16).unwrap().rows, [["1", "Łódź"]]);
        // a UTF-8 mark, a sep= line, a comma inside quotes, a short row
        assert_eq!(parse_csv("\u{feff}id,note\n1,\"a; b, c\"\n2\n".as_bytes()).unwrap().rows, [["1", "a; b, c"], ["2", ""]]);
        assert_eq!(parse_csv(b"sep=;\nid;v\n1;2\n").unwrap().headers, ["id", "v"]);
        // names left empty or used twice still tell the columns apart
        assert_eq!(parse_csv(b"id,,id\n1,2,3\n").unwrap().headers, ["id", "Column 2", "id (2)"]);
        let e = parse_csv(b"a,b\n1,2\n1,2,3\n").unwrap_err();
        assert!(e.contains("line 3 has 3 values"), "{e}");
        assert!(parse_csv(b"").is_err());
    }

    #[test]
    fn a_workbook_sheet_is_chosen_by_name() {
        let dir = std::env::temp_dir().join(format!("stageflow-sheets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("book.xlsx");
        let mut wb = rust_xlsxwriter::Workbook::new();
        wb.add_worksheet().set_name("Notes").unwrap(); // empty
        for (name, v) in [("Orders", "o1"), ("History", "h1")] {
            let s = wb.add_worksheet().set_name(name).unwrap();
            s.write_string(0, 0, "id").unwrap();
            s.write_string(1, 0, v).unwrap();
        }
        wb.save(&file).unwrap();
        assert_eq!(sheets(&file), ["Orders", "History"]);
        assert_eq!(Table::read_any(&file).unwrap().rows, [["o1"]], "the first sheet with anything in it");
        let named = |s: &str| Table::read_any(Path::new(&format!("{}#{s}", file.display())));
        assert_eq!(named("History").unwrap().rows, [["h1"]]);
        assert!(named("Nope").unwrap_err().to_string().contains("Orders, History"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_column_error_lists_the_real_columns() {
        let t = Table::new(vec!["id".into(), "zone".into()]);
        assert_eq!(t.col("zone"), Ok(1));
        let err = t.col("level").unwrap_err();
        assert!(err.contains("id, zone"));
    }
}
