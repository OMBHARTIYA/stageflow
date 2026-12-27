// stageflow: the command-line entry point.
//
//   cargo run -- generate --dataset facade
//   cargo run -- build --config configs/facade.toml
//   cargo run -- build --config configs/facade.toml --filter block=A --filter level=3,4
//   cargo run -- build --config configs/facade.toml --incremental   (only new events; milestone 7)
//   cargo run -- values --config configs/facade.toml
//   cargo run -- serve --config configs/facade.toml     (dashboard at http://127.0.0.1:3000)
//   cargo run -- timeline --config configs/facade.toml --item 107
//   cargo run -- model --config configs/facade.toml      (the IFC model and its links; milestone 8)
//   cargo run -- --help
//
// Milestone 4: the clap library reads the command line. Each command is a
// variant of an enum and each option a field, so clap writes the --help text
// and the error messages for us.

mod analysis;
mod chart;
mod config;
mod filter;
mod generate;
mod generate_batches;
mod fullview;
mod gltf;
mod ifc;
mod ifc_shapes;
mod incremental;
mod setup;
mod setup_connect;
mod setup_web;
mod showcase;
mod connect;
mod demo_api;
mod relations;
mod scenes;
mod source;
mod kept;
mod kpi;
mod model;
mod parquet_out;
mod stage;
mod studio;
mod table;
mod timeline;
mod transform;
mod view3d;
mod view_web;
mod visuals;
mod watch;
mod web;

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use chrono::NaiveDate;
use clap::{Parser, Subcommand, ValueEnum};

use config::Config;
use table::Table;

#[derive(Parser)]
#[command(name = "stageflow", version, about = "Progress of items moving through ordered stages")]
struct Cli {
    /// Without one (a double-click on the program) the projects page opens in the browser
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Make synthetic CSV data
    Generate {
        #[arg(long, value_enum, default_value_t = Dataset::Facade)]
        dataset: Dataset,
        /// How many items (default: 300 façade units or 200 batches)
        #[arg(long)]
        count: Option<u32>,
        /// Same seed, same data
        #[arg(long, default_value_t = 42)]
        seed: u64,
        /// Output folder (default: output/<dataset>)
        #[arg(long)]
        out: Option<PathBuf>,
        /// Write the data as it looked on this day (YYYY-MM-DD): no events after it, and
        /// issues solved later still open. For trying `build --incremental` step by step
        #[arg(long, value_name = "DATE")]
        until: Option<NaiveDate>,
    },
    /// Current stage, KPIs and tables (CSV + Parquet) for the dataset in a config file
    Build {
        #[arg(long)]
        config: PathBuf,
        /// Output folder (default: built/ next to the items file, or built/filtered/ with filters)
        #[arg(long)]
        out: Option<PathBuf>,
        /// Keep only items where COLUMN has VALUE, like a slicer. Repeat for more columns
        /// (AND); give several values as A,B (OR). Example: --filter block=A --filter level=3,4
        #[arg(long = "filter", value_name = "COLUMN=VALUE", num_args = 1..)]
        filters: Vec<String>,
        /// Read only new events: keep the events already loaded in a store and take
        /// only rows on or after the watermark minus [incremental] lookback_days
        #[arg(long)]
        incremental: bool,
        /// Fetch every database and API query again first, however new its copy is
        #[arg(long)]
        refresh: bool,
        /// With --incremental: empty the store and load every row again
        #[arg(long, requires = "incremental")]
        full_refresh: bool,
    },
    /// Open the dashboard in your browser: KPI cards, charts, tables and filter dropdowns
    Serve {
        /// The project to open; without it the server starts on the projects page
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long, default_value_t = 3000)]
        port: u16,
        /// Open the page in the browser too (when it already runs, only that)
        #[arg(long)]
        open: bool,
    },
    /// The public version: a front page about the idea and four examples to look at, read-only
    /// (milestone 29). Make the examples first: generate --dataset office, steel and batches
    Showcase {
        /// Who can open it: this computer only, or every network with 0.0.0.0 (for a web host)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 3000)]
        port: u16,
    },
    /// One item's path through the stages, with the days spent in each
    Timeline {
        #[arg(long)]
        config: PathBuf,
        /// The item ID, e.g. 107 or BATCH-00129
        #[arg(long)]
        item: String,
    },
    /// List the filter columns and their values (what each slicer would show)
    Values {
        #[arg(long)]
        config: PathBuf,
    },
    /// Read the IFC model named in the config: buildings, storeys, elements and how they link to the items
    Model {
        #[arg(long)]
        config: PathBuf,
    },
    /// Open any IFC or glTF model in the 3D viewer, on its own, with each element's
    /// properties (no progress data needed). Nothing is written anywhere
    View {
        /// The model file (.ifc, .glb or .gltf)
        file: PathBuf,
        #[arg(long, default_value_t = 3000)]
        port: u16,
        /// Only print what the model holds; don't start the viewer
        #[arg(long)]
        check: bool,
    },
    /// A synthetic web API serving the generated façade data as JSON pages, to try
    /// the API connector on (configs/facade_api.toml). Only on this computer
    DemoApi {
        #[arg(long, default_value_t = 3002)]
        port: u16,
        /// The generated data to serve
        #[arg(long, default_value = "output/facade")]
        dir: PathBuf,
        /// Require "Authorization: Bearer <TOKEN>"
        #[arg(long)]
        token: Option<String>,
        /// Grow a table while it runs, one day per minute from 60 days before its last date:
        /// TABLE.COLUMN, e.g. pod_steps.done_at (alone: the façade's panel_steps.date)
        #[arg(long, num_args = 0..=1, default_missing_value = "")]
        live: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Dataset {
    Facade,
    Batches,
    /// Milestone 15 test scenes (see scenes.rs)
    Modular,
    Steel,
    Factory,
    /// Milestone 18: the brackets that hold the façade panels (needs the façade first)
    Brackets,
    /// Milestone 20: one stepped office building, with its panels, floors and brackets
    Office,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Some(command) = cli.command else { return double_clicked() };
    let result = match command {
        Command::Generate { dataset, count, seed, out, until } => run_generate(dataset, count, seed, out, until),
        Command::Build { config, out, filters, incremental, refresh, full_refresh } => {
            if refresh {
                if let Ok(cfg) = Config::load(&config) {
                    cfg.refresh(true); // a failure is shown with the copies, below
                }
            }
            run_build(&config, out, &filters, incremental, full_refresh)
        }
        Command::Values { config } => run_values(&config),
        Command::Model { config } => run_model(&config),
        Command::Serve { config, port, open } => web::serve(config, port, open),
        Command::Showcase { host, port } => showcase::serve(&host, port),
        Command::Timeline { config, item } => run_timeline(&config, &item),
        Command::View { file, port, check } => run_view(&file, port, check),
        Command::DemoApi { port, dir, token, live } => demo_api::run(dir, port, token, live),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Started with no command at all, as a double-click does: open the projects page. The
/// window belongs to the program then, so after an error it waits, or nobody could read it.
fn double_clicked() -> ExitCode {
    // the projects and examples are the ones beside the program, wherever it was started from
    if let Some(home) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).filter(|d| d.join("configs").is_dir()) {
        let _ = std::env::set_current_dir(home);
    }
    println!("Starting stageflow. Your browser opens by itself.");
    println!("Keep this window open while you work; close it to stop. (stageflow --help lists the commands.)\n");
    let Err(e) = web::serve(None, web::usable_port(3000), true) else { return ExitCode::SUCCESS };
    eprintln!("Error: {e}");
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        eprintln!("Press Enter to close this window.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    ExitCode::FAILURE
}

fn run_generate(dataset: Dataset, count: Option<u32>, seed: u64, out: Option<PathBuf>, until: Option<NaiveDate>) -> Result<(), Box<dyn Error>> {
    let report_date = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
    // Milestone 15: the test scenes write their own mix of files
    let scene = match dataset {
        Dataset::Modular => Some("modular"),
        Dataset::Steel => Some("steel"),
        Dataset::Factory => Some("factory"),
        Dataset::Brackets => Some("brackets"),
        Dataset::Office => Some("office"),
        _ => None,
    };
    if let Some(s) = scene {
        if until.is_some() || count.is_some() {
            return Err("the test scenes have a fixed size and date; leave out --count and --until".into());
        }
        let out = out.unwrap_or_else(|| PathBuf::from(format!("output/{s}")));
        let files = scenes::run(s, seed, &out)?;
        println!("Wrote to {} (synthetic test scene):", out.display());
        for (f, what) in files {
            println!("  {f:<32} {what}");
        }
        return Ok(());
    }
    // The files each dataset writes: (items, events, event date column, issues, opened, closed, also cleared when re-opened).
    let mut model_panels = None;
    let mut glb_triangles = None;
    let (out, files) = match dataset {
        Dataset::Facade => {
            let out = out.unwrap_or_else(|| PathBuf::from("output/facade"));
            let settings = generate::Settings {
                units: count.unwrap_or(300),
                seed,
                project_start: NaiveDate::from_ymd_opt(2026, 3, 2).unwrap(),
                report_date,
            };
            let d = generate::run(&settings, &out)?;
            // Milestone 8: the building model, one panel per unit, linked by the unit's GUID
            model_panels = Some(ifc::write_facade_model(&d.units, "Façade units (synthetic)", &out.join("model.ifc"))?);
            // Milestone 8c: the same model as glTF, the web's 3D format, read back from the IFC just written
            glb_triangles = Some(gltf::write_glb(&ifc::read_model(&out.join("model.ifc"))?, &out.join("model.glb"))?);
            (out, ["panels.csv", "panel_steps.csv", "date", "issues.csv", "opened_on", "closed_on", "closed_by"])
        }
        Dataset::Batches => {
            let out = out.unwrap_or_else(|| PathBuf::from("output/batches"));
            generate_batches::run(count.unwrap_or(200), seed, report_date, &out)?;
            (out, ["batches.csv", "batch_steps.csv", "step_date", "batch_defects.csv", "opened", "closed", ""])
        }
        Dataset::Modular | Dataset::Steel | Dataset::Factory | Dataset::Brackets | Dataset::Office => unreachable!("handled above"),
    };
    let [items, events, date, issues, opened, closed, clear] = files;

    // Milestone 7: the same data, cut back to an earlier day, so an incremental
    // build can be tried as if new events were arriving.
    if let Some(day) = until {
        let mut ev = Table::read_csv(&out.join(events))?;
        incremental::cut_after(&mut ev, date, day)?;
        ev.write_csv(&out.join(events))?;
        let mut iss = Table::read_csv(&out.join(issues))?;
        let also: Vec<&str> = [clear].into_iter().filter(|c| !c.is_empty()).collect();
        incremental::reopen_after(&mut iss, opened, closed, &also, day)?;
        iss.write_csv(&out.join(issues))?;
    }

    // Milestone 9: the same three tables in a SQLite database, to try the
    // dashboard on SQL instead of CSV (configs/facade-sqlite.toml).
    let db_name = format!("{}.db", out.file_name().and_then(|n| n.to_str()).unwrap_or("data"));
    let tables: Vec<(&str, Table)> = [items, events, issues]
        .iter()
        .map(|f| Ok((f.trim_end_matches(".csv"), Table::read_csv(&out.join(f))?)))
        .collect::<Result<_, Box<dyn Error>>>()?;
    source::write_sqlite(&out.join(&db_name), &tables.iter().map(|(n, t)| (*n, t)).collect::<Vec<_>>())?;

    let until_note = until.map(|d| format!(" (as it looked on {d})")).unwrap_or_default();
    println!("Wrote to {}{until_note}:", out.display());
    for name in [items, events, issues] {
        println!("  {name:<18} {:>5} rows", Table::read_csv(&out.join(name))?.rows.len());
    }
    println!("  {db_name:<18} the same {} tables as a SQLite database", tables.len());
    if let Some(n) = model_panels {
        println!("  {:<18} {n:>5} panels (IFC4 building model)", "model.ifc");
    }
    if let Some(n) = glb_triangles {
        println!("  {:<18} {n:>5} triangles (the same model as glTF)", "model.glb");
    }
    Ok(())
}

/// Print one item's stages with dates and days, like the drill-through page.
fn run_timeline(config_path: &Path, item: &str) -> Result<(), Box<dyn Error>> {
    let cfg = Config::load(config_path)?;
    let a = analysis::run(&cfg, &[])?;
    let spans = timeline::item_timeline(&cfg, &a.events, item, a.as_of);
    if spans.is_empty() && timeline::done_date(&cfg, &a.events, item).is_none() {
        let id = a.items_current.col(&cfg.columns.item_id)?;
        return Err(if a.items_current.rows.iter().any(|r| r[id] == item) {
            format!("item {item} has no events yet ({})", cfg.stages.not_started).into()
        } else {
            format!("no item with {} = {item}", cfg.columns.item_id).into()
        });
    }
    println!("{}: item {item}  (as of {})", cfg.name, a.as_of);
    for s in &spans {
        let now = if s.current { "   <- here now" } else { "" };
        println!("  {:<16} {} -> {}  {:>4} days{now}", s.stage, s.start, s.end, s.days);
    }
    if let Some(d) = timeline::done_date(&cfg, &a.events, item) {
        let first = spans.first().map(|s| s.start).unwrap_or(d);
        println!("  {:<16} {d}             total {} days", cfg.stages.done, (d - first).num_days());
    }
    Ok(())
}

/// Print what the IFC model holds and how its elements link to the items.
fn run_model(config_path: &Path) -> Result<(), Box<dyn Error>> {
    use std::collections::{BTreeMap, HashSet};
    if let Some(said) = watch::check(config_path) {
        println!("{said}");
    }
    let cfg = Config::load(config_path)?;
    if let (Some(w), None) = (&cfg.watched, &cfg.model) {
        return Err(w.state.problem().unwrap_or_else(|| format!("there is no model in {} yet", w.folder.display())).into());
    }
    let m = cfg.model.as_ref().ok_or("the config has no [model] section")?;
    let model = m.read()?;
    let items = cfg.read_items()?;
    let g = items.col(&m.guid_column)?;
    let item_guids: HashSet<String> = items.rows.iter().map(|r| m.item_key(&r[g])).collect();
    let model_guids: HashSet<&str> = model.own().iter().map(|e| e.guid.as_str()).collect();

    println!("{}: {}", cfg.name, m.file.display());
    let mut tree: BTreeMap<(&str, &str), (usize, BTreeMap<&str, usize>)> = BTreeMap::new();
    for e in model.own() {
        let b = tree.entry((e.building.as_str(), e.kind.as_str())).or_default();
        b.0 += 1;
        *b.1.entry(e.storey.as_str()).or_default() += 1;
    }
    for ((building, kind), (n, storeys)) in &tree {
        let name = if building.is_empty() { "(no building)" } else { building };
        println!("  {name:<12} {n:>4} {kind} on {} storeys", storeys.len());
    }
    let linked = model.own().iter().filter(|e| item_guids.contains(&e.guid)).count();
    let missing = items.rows.iter().filter(|r| !model_guids.contains(m.item_key(&r[g]).as_str())).count();
    println!("  {} elements, {linked} linked to items by {}", model.own().len(), m.guid_column);
    println!("  {} items have no element in the model; {} elements have no item", missing, model.own().len() - linked);
    if model.skipped > 0 {
        println!("  {} elements have shapes the 3D view can't draw", model.skipped);
    }
    Ok(())
}

/// Milestone 10: read a model on its own and show it in the viewer.
fn run_view(file: &Path, port: u16, check: bool) -> Result<(), Box<dyn Error>> {
    use std::collections::{BTreeMap, BTreeSet};
    let started = std::time::Instant::now();
    let model = ifc::read_model(file)?;
    let name = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    println!("{name}: read in {:.1} s", started.elapsed().as_secs_f64());
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for e in &model.elements {
        *kinds.entry(e.kind.as_str()).or_default() += 1;
    }
    let mut kinds: Vec<(&str, usize)> = kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, n) in kinds.iter().take(10) {
        println!("  {n:>6} {k}");
    }
    if kinds.len() > 10 {
        println!("  {:>6} of {} other types", kinds[10..].iter().map(|k| k.1).sum::<usize>(), kinds.len() - 10);
    }
    let triangles: usize = model.meshes.solid.iter().chain(&model.meshes.glass).map(Vec::len).sum();
    let meshed = model.elements.iter().filter(|e| e.mesh.is_some()).count();
    let storeys: BTreeSet<&str> = model.elements.iter().map(|e| e.storey.as_str()).filter(|s| !s.is_empty()).collect();
    let props: usize = model.elements.iter().map(|e| e.props.len()).sum();
    println!("  {} elements drawn: {} as boxes, {meshed} as {triangles} triangles", model.elements.len(), model.elements.len() - meshed);
    println!("  {} storeys; {props} property values", storeys.len());
    if model.skipped > 0 || model.parts_skipped > 0 {
        println!("  left out: {} elements with no shape it can draw, {} shape parts of other elements", model.skipped, model.parts_skipped);
    }
    if check {
        return Ok(());
    }
    web::serve_model(&name, model, port)
}

/// Print each filter column with its values and item counts.
fn run_values(config_path: &Path) -> Result<(), Box<dyn Error>> {
    let cfg = Config::load(config_path)?;
    let items = cfg.read_items()?;
    println!("{}: filter columns and their values (items)", cfg.name);
    for column in &cfg.columns.filters {
        let values = filter::distinct_values(&items, column)?;
        let shown: Vec<String> = values.iter().take(12).map(|(v, n)| format!("{v} ({n})")).collect();
        let more = if values.len() > 12 { format!(", ... {} values", values.len()) } else { String::new() };
        println!("  {column:<18} {}{more}", shown.join(", "));
    }
    Ok(())
}

fn run_build(config_path: &Path, out: Option<PathBuf>, raw_filters: &[String], incremental: bool, full_refresh: bool) -> Result<(), Box<dyn Error>> {
    let cfg = Config::load(config_path)?;
    // say how old each database or API copy is, so old numbers never pass for new ones
    for (table, c, q) in cfg.connection_queries() {
        let _ = cfg.read_connection(&c, &q, false);
        let Some(st) = cfg.connections.get(&c).and_then(|conn| connect::status(&cfg.cache, &c, conn, &q)) else { continue };
        match st.error {
            Some(e) if st.fetched > 0 => eprintln!("  Warning: {table}: the fetch failed, so the rows from {} are used. {e}", connect::when(st.fetched)),
            Some(_) => {} // nothing to use: the build stops with this error
            None => println!("  {table}: {} rows from {c}, fetched {}", st.rows, connect::when(st.fetched)),
        }
    }
    let filters = filter::parse(raw_filters)?;
    let out = out.unwrap_or_else(|| {
        let built = cfg.data_dir().join("built");
        if filters.is_empty() { built } else { built.join("filtered") }
    });

    // Milestone 7: with --incremental the events come from the store, topped up
    // with only the newest rows; otherwise the whole events file is read.
    let (a, load) = if incremental {
        let store = cfg.store_dir();
        let (events, report) = incremental::load(&cfg, &store, full_refresh)?;
        (analysis::run_with_events(&cfg, &filters, events.into())?, Some((store, report)))
    } else {
        (analysis::run(&cfg, &filters)?, None)
    };
    let (summary, stuck, times, items_current) = (&a.summary, &a.stuck, &a.times, &*a.items_current);
    let moves = &kpi::moves_table(&cfg, &a.reached);
    let (neck, cycle, issues, as_of, problems) = (a.bottleneck(), a.cycle, &a.issues, a.as_of, &a.problems);

    // --- output tables, each as CSV and Parquet ---
    fs::create_dir_all(&out)?;
    let mut stuck_t = Table::new(["item_id", "stage", "since", "days"].map(String::from).to_vec());
    for s in stuck {
        stuck_t.rows.push(vec![s.item_id.clone(), s.stage.clone(), s.since.to_string(), s.days.to_string()]);
    }
    let mut times_t = Table::new(["stage", "moves", "avg_days"].map(String::from).to_vec());
    for t in times {
        times_t.rows.push(vec![t.stage.clone(), t.moves.to_string(), format!("{:.2}", t.avg_days)]);
    }
    let mut counts_t = Table::new(["stage", "items"].map(String::from).to_vec());
    let counts = &a.counts;
    for (stage, n) in counts {
        counts_t.rows.push(vec![stage.clone(), n.to_string()]);
    }
    let mut summary_t = kpi::summary_table(summary, stuck.len(), neck, cycle, issues.as_ref(), as_of);
    summary_t.rows.insert(1, vec!["filter".into(), filter::describe(&filters)]);

    let weekly_t = timeline::weekly_table(&a.weeks);
    let outputs = [
        ("items_current", items_current),
        ("weekly_progress", &weekly_t),
        ("stage_counts", &counts_t),
        ("stage_moves", moves),
        ("time_per_stage", &times_t),
        ("stuck_items", &stuck_t),
        ("kpi_summary", &summary_t),
    ];
    for (name, table) in outputs {
        save(table, &out, name)?;
    }

    // --- report ---
    println!("{}  (as of {as_of})", cfg.name);
    println!("  filter: {}", filter::describe(&filters));
    println!("  {} of {} items, {} of {} events; wrote {} tables (CSV + Parquet) to {}",
        items_current.rows.len(), a.all_items, a.events.rows.len(), a.all_events,
        outputs.len(), out.display());
    if let Some((store, r)) = &load {
        println!();
        match r.full_reason {
            Some(why) => println!("  Incremental load ({why}): read all {} event rows into {}", r.loaded, store.display()),
            None => {
                let (old, start) = (r.old_watermark.unwrap(), r.window_start.unwrap());
                println!("  Incremental load into {}: watermark was {old}, refresh window from {start} ({} days back)",
                    store.display(), cfg.incremental.lookback_days);
                println!("    kept {} stored rows dated before {start}; took {} of {} rows from the events file",
                    r.kept, r.loaded, r.source_rows);
                println!("    {} rows in the window replaced, {:+} new rows", r.replaced, r.new_rows());
            }
        }
        println!("    store now {} rows, watermark {}", r.store_rows, r.watermark);
    }
    println!();
    println!("  Total {:>6}   Not started {:>5}   In progress {:>5}   Done {:>5}   Completed {:>5.1}%",
        summary.total, summary.not_started, summary.in_progress, summary.done, summary.pct_done * 100.0);
    println!();
    println!("  Stage                Items   Avg days before next stage");
    for (stage, n) in counts {
        let avg = times.iter().find(|t| &t.stage == stage).map(|t| format!("{:.1}", t.avg_days));
        println!("  {stage:<20} {n:>5}   {}", avg.unwrap_or_default());
    }
    if let Some(n) = neck {
        println!("\n  Bottleneck: {} (items wait {:.1} days on average before moving on)", n.stage, n.avg_days);
    }
    if let Some(c) = cycle {
        println!("  Average cycle, {} to {}: {c:.1} days", cfg.stages.order[0], cfg.stages.done);
    }
    println!("  Stuck (no move for more than {} days): {}", cfg.kpi.stuck_after_days, stuck.len());
    for s in stuck.iter().take(5) {
        println!("    {:<14} at {:<14} since {} ({} days)", s.item_id, s.stage, s.since, s.days);
    }
    let recent: Vec<String> = a.weeks.iter().rev().take(6).rev()
        .map(|w| format!("{} {}", w.end.format("%d %b"), w.done_in_week)).collect();
    if !recent.is_empty() {
        println!("  Done per week, last {} weeks (week ending): {}", recent.len(), recent.join(" · "));
    }
    if let Some(i) = &issues {
        println!();
        println!("  Issues: {} total, {} open, {} solved{}", i.total, i.open, i.solved,
            i.avg_days_to_solve.map(|d| format!(", {d:.1} days to solve on average")).unwrap_or_default());
        for (cat, open, solved) in &i.by_category {
            println!("    {cat:<24} open {open:>3}   solved {solved:>3}");
        }
    }

    if problems.is_empty() {
        println!("\n  Checks (all data): every event row was used.");
    } else {
        println!("\n  Checks (all data, rows not used):");
        if problems.unknown_stage_rows > 0 {
            let mut names: Vec<_> = problems.unknown_stages.iter().cloned().collect();
            names.sort();
            println!("    {} rows with stages not in the config: {}", problems.unknown_stage_rows, names.join(", "));
        }
        if problems.bad_date_rows > 0 {
            println!("    {} rows with dates not in YYYY-MM-DD form", problems.bad_date_rows);
        }
        if problems.unknown_item_ids > 0 {
            println!("    {} item IDs have events but are missing from the items file", problems.unknown_item_ids);
        }
    }
    Ok(())
}

/// Write a table as NAME.csv and NAME.parquet in `dir`.
fn save(table: &Table, dir: &Path, name: &str) -> Result<(), Box<dyn Error>> {
    table.write_csv(&dir.join(format!("{name}.csv")))?;
    parquet_out::write_parquet(table, &dir.join(format!("{name}.parquet")))?;
    Ok(())
}
