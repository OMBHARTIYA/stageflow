// Milestone 23: the watched folder.
//
// A design tool saves its model into a folder (`[model] folder = "..."`) and the
// dashboard takes it from there by itself, whatever the tool is: Revit, Tekla, Rhino or
// Blender, as long as it can save IFC or glTF. While the server runs it looks into the
// folder every two seconds (`check`), and also at the project's own data files.
//
// A folder gets files in every state: half saved, broken, or belonging to another
// building. So a new file is first copied, and only the copy is read; when it is whole
// and its parts match the items it takes the old one's place, and what changed between
// the two is kept to show. When it is not, the last good model stays and the page says why.
// Nothing in the folder is ever changed.
//
// Looking at the files' times is used instead of the system's change messages, because
// those are not sent for many network drives.
// Power BI equivalent: a folder data source with a refresh that starts by itself.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::{Config, ModelSettings};
use crate::ifc::Model;

/// A file as it was seen: enough to know it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub name: String,
    pub size: u64,
    /// When it came into the folder or was last saved, whichever is later (nanoseconds
    /// since 1970): a copied file keeps its old date of saving.
    pub stamp: u64,
}

/// The model taken from the folder, and how it differs from the one before it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Taken {
    pub file: Seen,
    /// The folder of the copy, inside the cache.
    pub copy: String,
    /// When it was taken (seconds since 1970).
    pub at: u64,
    pub parts: usize,
    /// The model before it, if there was one to compare with.
    pub before: Option<String>,
    /// Keys of the parts that are new, and of those that moved or have another shape.
    pub new: Vec<String>,
    pub changed: Vec<String>,
    /// Names of the parts that are not there any more.
    pub gone: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct State {
    /// The folder this is about: another one starts afresh.
    #[serde(default)]
    pub folder: PathBuf,
    pub current: Option<Taken>,
    /// Files that can't be used, with the reason, so they are not read again and again.
    #[serde(default)]
    pub refused: Vec<(Seen, String)>,
}

/// What `Config::load` keeps about a watched folder.
#[derive(Debug, Clone)]
pub struct Watched {
    pub folder: PathBuf,
    pub state: State,
    /// The [model] section, also while there is no model yet.
    pub settings: ModelSettings,
}

impl Taken {
    pub fn path(&self, cache: &Path) -> PathBuf {
        cache.join("model").join(&self.copy).join(&self.file.name)
    }

    /// "4 new, 8 changed, 4 gone"
    pub fn changes(&self) -> String {
        let n = [(self.new.len(), "new"), (self.changed.len(), "changed"), (self.gone.len(), "gone")];
        let said: Vec<String> = n.iter().filter(|x| x.0 > 0).map(|(n, what)| format!("{n} {what}")).collect();
        match (&self.before, said.is_empty()) {
            (None, _) => format!("{} parts", self.parts),
            (_, true) => "no part changed".into(),
            _ => said.join(", "),
        }
    }
}

impl State {
    pub fn load(cache: &Path, folder: &Path) -> State {
        let read = || serde_json::from_str::<State>(&fs::read_to_string(cache.join("model/state.json")).ok()?).ok();
        let mut s = read().filter(|s| s.folder == folder).unwrap_or_else(|| State { folder: folder.to_path_buf(), ..State::default() });
        s.current = s.current.filter(|c| c.path(cache).is_file());
        s
    }

    fn save(&self, cache: &Path) -> Result<(), Box<dyn Error>> {
        let dir = cache.join("model");
        fs::create_dir_all(&dir)?;
        let tmp = dir.join("state.tmp");
        fs::write(&tmp, serde_json::to_string(self)?)?;
        fs::rename(tmp, dir.join("state.json"))?;
        Ok(())
    }

    /// Why the newest file is not the one shown, if so.
    pub fn problem(&self) -> Option<String> {
        let since = self.current.as_ref().map(|c| c.file.stamp).unwrap_or(0);
        let (f, why) = self.refused.iter().filter(|r| r.0.stamp > since).max_by_key(|r| r.0.stamp)?;
        let stays = self.current.as_ref().map(|c| format!(" Still showing {}.", c.file.name)).unwrap_or_default();
        Some(format!("{} can't be used: {why}.{stays}", f.name))
    }
}

/// Files of design tools that only the tool itself can read.
const OWN_FORMATS: &[&str] = &["rvt", "rfa", "dwg", "dgn", "nwd", "nwc", "nwf", "skp", "3dm", "blend", "db1", "pln", "fbx", "obj", "step", "stp"];

fn ext(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn nanos(t: std::io::Result<SystemTime>) -> u64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

fn seen(path: &Path) -> Option<Seen> {
    let m = fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(Seen { name: path.file_name()?.to_string_lossy().to_string(), size: m.len(), stamp: nanos(m.modified()).max(nanos(m.created())) })
}

/// The models in a folder, the latest first, and the files only their own tool can read.
/// Names that start with "~" or "." are a program's working files.
pub fn models_in(folder: &Path) -> Result<Vec<Seen>, String> {
    let rd = fs::read_dir(folder).map_err(|e| format!("the folder {} can't be opened: {e}", folder.display()))?;
    let mut out: Vec<Seen> = rd
        .flatten()
        .filter_map(|e| seen(&e.path()))
        .filter(|s| !s.name.starts_with(['~', '.']) && (matches!(ext(&s.name).as_str(), "ifc" | "glb" | "gltf") || OWN_FORMATS.contains(&ext(&s.name).as_str())))
        .collect();
    out.sort_by(|a, b| b.stamp.cmp(&a.stamp).then(a.name.cmp(&b.name)));
    Ok(out)
}

/// The folder's latest model that can be read, for the setup page.
pub fn latest(folder: &Path) -> Result<Option<(String, Model)>, String> {
    let mut first_error = None;
    for s in models_in(folder)?.iter().filter(|s| !OWN_FORMATS.contains(&ext(&s.name).as_str())) {
        let path = folder.join(&s.name);
        match if is_whole(&path) { crate::ifc::read_model(&path).map_err(|e| e.to_string()) } else { Err("the file ends early".into()) } {
            Ok(m) => return Ok(Some((s.name.clone(), m))),
            Err(e) => first_error = first_error.or(Some(format!("{}: {e}", s.name))),
        }
    }
    first_error.map_or(Ok(None), Err)
}

/// Is a program still writing this file? On Windows it can't be opened for reading
/// alone while another program has it open for writing.
fn being_written(path: &Path) -> bool {
    let mut o = fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(1); // FILE_SHARE_READ: others may read, not write
    }
    o.open(path).is_err()
}

/// Does the file go to its end? An IFC file says where it ends, a .glb how long it is.
/// (A .gltf is JSON: cut short, it can't be read at all.)
fn is_whole(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let part = |from: SeekFrom, n: u64| -> std::io::Result<Vec<u8>> {
        let mut f = fs::File::open(path)?;
        let mut b = Vec::new();
        f.seek(from)?;
        f.take(n).read_to_end(&mut b)?;
        Ok(b)
    };
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    match ext(&path.to_string_lossy()).as_str() {
        "ifc" => part(SeekFrom::End(-(size.min(4096) as i64)), 4096).is_ok_and(|b| String::from_utf8_lossy(&b).contains("END-ISO-10303-21")),
        "glb" => part(SeekFrom::Start(8), 4).is_ok_and(|b| b.len() == 4 && u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64 <= size),
        _ => size > 0,
    }
}

/// Copy a model into `dir`; a .gltf file brings the buffer files it names.
fn copy_model(from: &Path, dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    fs::create_dir_all(dir)?;
    let to = dir.join(from.file_name().ok_or("no file name")?);
    fs::copy(from, &to)?;
    if ext(&to.to_string_lossy()) == "gltf" {
        let j: serde_json::Value = serde_json::from_slice(&fs::read(&to)?)?;
        for uri in j["buffers"].as_array().into_iter().flatten().filter_map(|b| b["uri"].as_str()) {
            // the same rule as the reader's: only files beside the model
            if uri.starts_with("data:") || uri.contains("..") || uri.contains(':') || uri.starts_with(['/', '\\']) {
                continue;
            }
            if let Some(d) = dir.join(uri).parent() {
                fs::create_dir_all(d)?;
            }
            fs::copy(from.with_file_name("").join(uri), dir.join(uri)).map_err(|e| format!("its file {uri} can't be read: {e}"))?;
        }
    }
    Ok(to)
}

/// A part's shape to the millimetre. Of triangles only the outer box and their number are
/// compared, which finds every move and nearly every other change.
fn shape(m: &Model, e: &crate::ifc::Element) -> (Vec<[i64; 3]>, usize) {
    let corners = e.boxes.iter().flatten().map(|p| p.map(|v| (v * 1000.0).round() as i64)).collect();
    let count = |l: &Vec<Vec<[crate::ifc::V3; 3]>>| e.mesh.and_then(|k| l.get(k)).map_or(0, Vec::len);
    (corners, count(&m.meshes.solid) + count(&m.meshes.glass))
}

/// New parts, changed parts (keys) and parts that are gone (names).
fn compare(old: &Model, new: &Model) -> (Vec<String>, Vec<String>, Vec<String>) {
    let before: HashMap<&str, _> = old.own().iter().filter(|e| !e.guid.is_empty()).map(|e| (e.guid.as_str(), shape(old, e))).collect();
    let now: HashSet<&str> = new.own().iter().map(|e| e.guid.as_str()).collect();
    let (mut fresh, mut changed) = (vec![], vec![]);
    for e in new.own().iter().filter(|e| !e.guid.is_empty()) {
        match before.get(e.guid.as_str()) {
            None => fresh.push(e.guid.clone()),
            Some(s) if *s != shape(new, e) => changed.push(e.guid.clone()),
            _ => {}
        }
    }
    let gone = old.own().iter().filter(|e| !e.guid.is_empty() && !now.contains(e.guid.as_str())).map(|e| e.name.clone()).collect();
    (fresh, changed, gone)
}

/// What became of a file from the folder.
enum Verdict {
    Take(Box<Taken>),
    /// Not finished yet: look again next time.
    Wait,
    Refuse(String),
}

/// Files as they were at the last look: one that is still the same has been saved.
static LAST: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// One look at a time: the server's own, and the one when a project is opened.
static LOOKING: Mutex<()> = Mutex::new(());
/// The last thing that happened in each project (by its cache folder), for its open pages.
static NEWS: LazyLock<Mutex<HashMap<PathBuf, String>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn news(cache: &Path) -> String {
    NEWS.lock().unwrap().get(cache).cloned().unwrap_or_default()
}

/// True when the file was the same at the last look, or has not been touched for a while.
fn settled(path: &Path, s: &Seen) -> bool {
    let same = LAST.lock().unwrap().insert(path.to_path_buf(), s.clone()).is_some_and(|l| l == *s);
    same || age(s) > Duration::from_secs(10)
}

fn age(s: &Seen) -> Duration {
    Duration::from_nanos(nanos(Ok(SystemTime::now())).saturating_sub(s.stamp))
}

fn look_at(cfg: &Config, w: &Watched, s: &Seen) -> Verdict {
    if OWN_FORMATS.contains(&ext(&s.name).as_str()) {
        return Verdict::Refuse(format!("a .{} file opens only in its own program; export the model as IFC or glTF into this folder", ext(&s.name)));
    }
    let path = w.folder.join(&s.name);
    if !settled(&path, s) || being_written(&path) {
        return Verdict::Wait;
    }
    let dir = cfg.cache.join("model").join(format!("{:x}", s.stamp));
    let tried = (|| -> Result<Verdict, Box<dyn Error>> {
        let copy = copy_model(&path, &dir)?;
        if seen(&path).as_ref() != Some(s) {
            return Ok(Verdict::Wait); // saved again meanwhile
        }
        if !is_whole(&copy) {
            // a slow copy over a network looks finished before it is
            return Ok(if age(s) < Duration::from_secs(60) { Verdict::Wait } else { Verdict::Refuse("the file ends early, so its saving or copying was cut off".into()) });
        }
        let read = |file: PathBuf| ModelSettings { file, context: None, ..w.settings.clone() }.read();
        let model = read(copy)?;
        let items = cfg.read_items()?;
        let g = items.col(&w.settings.guid_column)?;
        let parts: HashSet<&str> = model.own().iter().map(|e| e.guid.as_str()).collect();
        if !items.rows.iter().any(|r| parts.contains(w.settings.item_key(&r[g]).as_str())) {
            return Ok(Verdict::Refuse(format!("none of its {} parts matches an item by {}, so it is probably another model", model.own().len(), w.settings.guid_column)));
        }
        let old = cfg.model.as_ref().and_then(|m| Some((m.file.file_name()?.to_string_lossy().to_string(), read(m.file.clone()).ok()?)));
        let (new, changed, gone) = old.as_ref().map(|(_, o)| compare(o, &model)).unwrap_or_default();
        Ok(Verdict::Take(Box::new(Taken { file: s.clone(), copy: format!("{:x}", s.stamp), at: nanos(Ok(SystemTime::now())) / 1_000_000_000, parts: model.own().len(), before: old.map(|o| o.0), new, changed, gone })))
    })();
    let verdict = tried.unwrap_or_else(|e| Verdict::Refuse(e.to_string().trim_end_matches('.').to_string()));
    if !matches!(verdict, Verdict::Take(_)) {
        let _ = fs::remove_dir_all(&dir); // the copy made above
    }
    verdict
}

/// Look into the project's folder and at its data files. Returns what is new, if anything.
pub fn check(config: &Path) -> Option<String> {
    let _one = LOOKING.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = Config::load(config).ok()?;
    let data = data_news(&cfg);
    let said = folder_news(&cfg).or(data)?;
    // read the new model now, so the page that shows it doesn't have to wait
    if let Some(m) = Config::load(config).ok().and_then(|c| c.model) {
        let _ = m.shared();
    }
    NEWS.lock().unwrap().insert(cfg.cache.clone(), said.clone());
    crate::connect::VERSION.fetch_add(1, Ordering::Relaxed);
    Some(said)
}

fn folder_news(cfg: &Config) -> Option<String> {
    let w = cfg.watched.as_ref()?;
    let mut state = w.state.clone();
    let files = models_in(&w.folder).ok()?;
    let since = state.current.as_ref().map(|c| c.file.stamp).unwrap_or(0);
    let was = (state.problem(), state.refused.len());
    state.refused.retain(|r| files.contains(&r.0));
    // the latest that can be used; one that was already here stays until a later one comes
    for s in files.iter().filter(|s| s.stamp > since) {
        if state.refused.iter().any(|r| r.0 == *s) {
            continue;
        }
        match look_at(cfg, w, s) {
            Verdict::Take(t) => {
                let said = format!("{} arrived: {}", t.file.name, t.changes());
                let copy = t.copy.clone();
                state.current = Some(*t);
                state.save(&cfg.cache).ok()?;
                // one copy is enough: the older ones go
                for d in fs::read_dir(cfg.cache.join("model")).into_iter().flatten().flatten().filter(|d| d.path().is_dir() && d.file_name() != copy.as_str()) {
                    let _ = fs::remove_dir_all(d.path());
                }
                return Some(said);
            }
            Verdict::Refuse(why) => state.refused.push((s.clone(), why)),
            // a file on its way: older ones are not worth a look now
            Verdict::Wait => break,
        }
    }
    let now = (state.problem(), state.refused.len());
    if now != was {
        state.save(&cfg.cache).ok()?;
    }
    now.0.filter(|p| was.0.as_ref() != Some(p))
}

/// The project's own files as this server last used them. A file that was saved again,
/// an Excel sheet say, is news too: pages read it fresh every time they are made.
static DATA: LazyLock<Mutex<HashMap<PathBuf, Seen>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn data_news(cfg: &Config) -> Option<String> {
    let mut known = DATA.lock().unwrap();
    let mut changed: Vec<String> = Vec::new();
    for f in cfg.local_files() {
        let Some(s) = seen(&f) else { continue }; // being replaced
        match known.get(&f) {
            Some(k) if *k == s => {}
            // the first look only learns the file
            None => drop(known.insert(f, s)),
            Some(_) if settled(&f, &s) && !being_written(&f) => {
                changed.push(s.name.clone());
                known.insert(f, s);
            }
            Some(_) => {}
        }
    }
    (!changed.is_empty()).then(|| format!("{} saved again", changed.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ifc::{write_elements, Element};

    fn part(n: u128, x: f64) -> Element {
        Element {
            kind: "IFCPLATE".into(), guid: crate::ifc::guid_hex(n), name: format!("P{n}"), building: "A".into(), storey: "Level 1".into(),
            boxes: vec![crate::gltf::cuboid([x, 0.0, 0.0], [x + 1.0, 0.2, 3.0])], glass: vec![false], mesh: None, props: vec![],
        }
    }

    /// A project with items 1 to 4 whose model comes from a folder.
    fn project(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("stageflow-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // in "projects/<name>", so the copies are kept beside the config
        let own = dir.join("projects/p");
        fs::create_dir_all(own.join("in")).unwrap();
        let items: String = (1..=4u128).map(|n| format!("{n},{}\n", crate::ifc::guid_hex(n))).collect();
        fs::write(own.join("items.csv"), format!("id,guid\n{items}")).unwrap();
        fs::write(own.join("events.csv"), "id,stage,date\n1,Done,2026-01-05\n").unwrap();
        let at = |f: &str| own.join(f).to_string_lossy().replace('\\', "/");
        let toml = format!(
            "name = \"T\"\n[files]\nitems = \"{}\"\nevents = \"{}\"\n[columns]\nitem_id = \"id\"\nstage = \"stage\"\ndate = \"date\"\nfilters = []\n[stages]\norder = [\"Done\"]\ndone = \"Done\"\n[model]\nfolder = \"{}\"\nguid_column = \"guid\"\n",
            at("items.csv"), at("events.csv"), at("in")
        );
        fs::write(own.join("project.toml"), toml).unwrap();
        (own.join("project.toml"), own.join("in"))
    }

    /// The server's looks, until the file counts as saved.
    fn looks(p: &Path) -> Option<String> {
        check(p).or_else(|| check(p))
    }

    #[test]
    fn a_new_model_takes_over_and_tells_what_changed() {
        let (p, dir) = project("new");
        assert!(check(&p).is_none());
        let cfg = Config::load(&p).unwrap();
        assert!(cfg.model.is_none() && cfg.watched.is_some(), "no model yet, and the project still opens");

        write_elements("v1", &[part(1, 0.0), part(2, 2.0), part(3, 4.0)], &dir.join("v1.ifc"), 1).unwrap();
        assert!(check(&p).is_none(), "seen once: it may still be growing");
        assert_eq!(check(&p).as_deref(), Some("v1.ifc arrived: 3 parts"));
        assert!(check(&p).is_none(), "and it is news only once");

        // 1 stays, 2 moves by 5 cm, 3 is gone, 4 is new
        write_elements("v2", &[part(1, 0.0), part(2, 2.05), part(4, 6.0)], &dir.join("v2.ifc"), 2).unwrap();
        assert_eq!(looks(&p).as_deref(), Some("v2.ifc arrived: 1 new, 1 changed, 1 gone"));
        let cfg = Config::load(&p).unwrap();
        let t = cfg.watched.unwrap().state.current.unwrap();
        assert_eq!((t.new, t.changed, t.gone), (vec![crate::ifc::guid_hex(4)], vec![crate::ifc::guid_hex(2)], vec!["P3".to_string()]));
        assert_eq!(t.before.as_deref(), Some("v1.ifc"));
        // it is the copy that is used: the folder can be emptied, and one copy is kept
        let m = cfg.model.unwrap();
        fs::remove_file(dir.join("v1.ifc")).unwrap();
        fs::remove_file(dir.join("v2.ifc")).unwrap();
        assert!(check(&p).is_none());
        assert_eq!(m.shared().unwrap().own().len(), 3);
        assert_eq!(fs::read_dir(cfg.cache.join("model")).unwrap().flatten().filter(|e| e.path().is_dir()).count(), 1);
        let _ = fs::remove_dir_all(p.ancestors().nth(3).unwrap());
    }

    #[test]
    fn a_file_that_cannot_be_used_leaves_the_last_good_model() {
        let (p, dir) = project("bad");
        write_elements("v1", &[part(1, 0.0)], &dir.join("v1.ifc"), 1).unwrap();
        looks(&p).unwrap();
        let shown = || Config::load(&p).unwrap().model.unwrap().file.file_name().unwrap().to_string_lossy().to_string();

        // half a file: wait for the rest, and say nothing yet
        let whole = fs::read(dir.join("v1.ifc")).unwrap();
        fs::write(dir.join("v2.ifc"), &whole[..whole.len() / 2]).unwrap();
        assert!(looks(&p).is_none() && shown() == "v1.ifc");
        // the rest arrives
        fs::write(dir.join("v2.ifc"), &whole).unwrap();
        assert_eq!(looks(&p).as_deref(), Some("v2.ifc arrived: no part changed"));

        // another building, a file that isn't what its name says, and a tool's own format
        write_elements("other", &[part(77, 0.0)], &dir.join("other.ifc"), 3).unwrap();
        let said = looks(&p).unwrap();
        assert!(said.contains("none of its 1 parts matches") && said.contains("Still showing v2.ifc") && shown() == "v2.ifc", "{said}");
        fs::write(dir.join("broken.gltf"), "not a model").unwrap();
        assert!(looks(&p).unwrap().starts_with("broken.gltf can't be used"));
        fs::write(dir.join("tower.rvt"), "x").unwrap();
        assert!(looks(&p).unwrap().contains("export the model as IFC or glTF"));
        fs::write(dir.join("~tower.ifc"), "x").unwrap();
        assert!(looks(&p).is_none(), "each is told once, and working files never");
        assert_eq!(shown(), "v2.ifc");
        // a good one again, and the warning is over
        write_elements("v3", &[part(1, 0.5)], &dir.join("v3.ifc"), 4).unwrap();
        assert_eq!(looks(&p).as_deref(), Some("v3.ifc arrived: 1 changed"));
        assert!(Config::load(&p).unwrap().watched.unwrap().state.problem().is_none());
        let _ = fs::remove_dir_all(p.ancestors().nth(3).unwrap());
    }

    #[test]
    fn a_data_file_saved_again_is_news() {
        let (p, _) = project("data");
        assert!(check(&p).is_none());
        fs::write(p.with_file_name("events.csv"), "id,stage,date\n1,Done,2026-01-05\n2,Done,2026-01-06\n").unwrap();
        assert_eq!(looks(&p).as_deref(), Some("events.csv saved again"));
        assert!(looks(&p).is_none());
        let _ = fs::remove_dir_all(p.ancestors().nth(3).unwrap());
    }
}
