// Milestone 24: tables that were read once stay in memory until their file changes.
//
// One studio page needs the items eight times and the events three times (KPIs, slicers,
// links, the 3D model...), and every day of the timeline needs them again. Reading an
// Excel file of 90,000 rows takes about a second, so that was most of the waiting.
//
// Two shelves:
//   - `file`  a file's rows, kept for as long as the file's time and size stay the same
//   - `made`  a table made from another one (columns renamed, dates rewritten), kept for
//             as long as the table it was made from is the very same one
//
// Everybody shares one copy (`Arc`), and nobody can change it: a step that wants other
// rows makes a new table. Power BI equivalent: Import mode, but with a refresh that
// happens by itself as soon as the file is saved.
//
// A SQLite database is not kept: it can change without its file's time changing (the
// new rows may wait in a second file), and reading it is quick anyway.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::table::Table;

/// How many tables a shelf holds; the one not used for the longest time goes first.
const ROOM: usize = 16;

/// A file saved a moment ago may be saved again within the same tick of its clock, which
/// would look like no change at all. Such a file is read, but not kept yet.
const SETTLED: Duration = Duration::from_secs(2);

type Stamp = (SystemTime, u64);

struct Read {
    file: PathBuf,
    stamp: Stamp,
    table: Arc<Table>,
}

struct Made {
    from: Arc<Table>,
    how: String,
    table: Arc<Table>,
}

static READ: Mutex<Vec<Read>> = Mutex::new(Vec::new());
static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());

/// Take the matching entry to the end of the shelf (the last used) and give it back.
fn find<T>(shelf: &mut Vec<T>, is: impl Fn(&T) -> bool) -> Option<&T> {
    let i = shelf.iter().position(is)?;
    let e = shelf.remove(i);
    shelf.push(e);
    shelf.last()
}

fn add<T>(shelf: &mut Vec<T>, e: T) {
    if shelf.len() >= ROOM {
        shelf.remove(0);
    }
    shelf.push(e);
}

/// "book.xlsx#Sheet" is a file with a sheet's name behind it.
fn stamp(file: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(crate::table::split_sheet(file).0).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// A CSV or Excel file's rows (see `Table::read_any`).
pub fn file(path: &Path) -> Result<Arc<Table>, Box<dyn Error>> {
    file_with(path, Table::read_any)
}

/// The same, read by `read`.
pub fn file_with(path: &Path, read: fn(&Path) -> Result<Table, Box<dyn Error>>) -> Result<Arc<Table>, Box<dyn Error>> {
    // the shelf stays locked while the file is read: a second request for the same file
    // waits for these rows instead of reading them again
    let mut shelf = READ.lock().unwrap_or_else(|e| e.into_inner());
    let now = stamp(path);
    if let Some(e) = find(&mut shelf, |e| e.file == path && Some(e.stamp) == now) {
        return Ok(e.table.clone());
    }
    shelf.retain(|e| e.file != path);
    let table = Arc::new(read(path)?);
    if let Some(stamp) = now.filter(|n| stamp(path) == Some(*n) && n.0.elapsed().is_ok_and(|age| age > SETTLED)) {
        add(&mut shelf, Read { file: path.to_path_buf(), stamp, table: table.clone() });
    }
    Ok(table)
}

/// The table that `change` makes from `from`. `how` says everything the change depends on.
pub fn made(from: &Arc<Table>, how: &str, change: impl FnOnce(&mut Table) -> Result<(), String>) -> Result<Arc<Table>, String> {
    let mut shelf = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = find(&mut shelf, |e| Arc::ptr_eq(&e.from, from) && e.how == how) {
        return Ok(e.table.clone());
    }
    let mut table = Table::clone(from);
    change(&mut table)?;
    let table = Arc::new(table);
    add(&mut shelf, Made { from: from.clone(), how: how.to_string(), table: table.clone() });
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_once_until_it_changes() {
        let f = std::env::temp_dir().join(format!("stageflow-kept-{}.csv", std::process::id()));
        let save = |text: &str, ago: u64| {
            std::fs::write(&f, text).unwrap();
            let h = std::fs::File::options().write(true).open(&f).unwrap();
            h.set_modified(SystemTime::now() - Duration::from_secs(ago)).unwrap();
        };
        save("id\n1\n", 100);
        let a = file(&f).unwrap();
        assert!(Arc::ptr_eq(&a, &file(&f).unwrap()), "the same rows, not read again");

        save("id\n2\n", 50); // the same size, another time
        let b = file(&f).unwrap();
        assert_eq!((a.rows[0][0].as_str(), b.rows[0][0].as_str()), ("1", "2"), "who had the old rows keeps them");

        // saved just now: right, but not kept, since it could be saved again in this tick
        save("id\n3\n", 0);
        assert_eq!(file(&f).unwrap().rows[0][0], "3");
        assert!(!Arc::ptr_eq(&file(&f).unwrap(), &file(&f).unwrap()));

        std::fs::remove_file(&f).unwrap();
        assert!(file(&f).is_err(), "a file that is gone is not shown from memory");
    }

    #[test]
    fn a_changed_table_is_made_once_for_each_way() {
        let t = |v: &str| Arc::new(Table { headers: vec!["id".into()], rows: vec![vec![v.into()]] });
        let shout = |t: &mut Table| { t.rows[0][0] = t.rows[0][0].to_uppercase(); Ok(()) };
        let (x, y) = (t("a"), t("a"));
        let a = made(&x, "kept-test upper", shout).unwrap();
        assert_eq!((x.rows[0][0].as_str(), a.rows[0][0].as_str()), ("a", "A"));
        assert!(Arc::ptr_eq(&a, &made(&x, "kept-test upper", |_| panic!("made twice")).unwrap()));
        assert_eq!(made(&x, "kept-test same", |_| Ok(())).unwrap().rows[0][0], "a", "another way, another table");
        assert!(!Arc::ptr_eq(&a, &made(&y, "kept-test upper", shout).unwrap()), "equal rows are not the same table");
        assert!(made(&x, "kept-test bad", |_| Err("no".into())).is_err());
    }
}
