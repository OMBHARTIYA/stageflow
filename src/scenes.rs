// Milestone 15: three made-up test scenes, each built differently on purpose, to
// see the tool work on data and models that are not the façade (and never on real
// project data). `stageflow generate --dataset modular|steel|factory`.
//
// - modular: a factory of volumetric housing modules stacked into terraces.
//   Items in Excel (date cells), the stage history for PostgreSQL, quality checks
//   for the API, snags with day-first dates; an IFC model linked by each module's
//   Tag (the model carries no GUIDs the data knows).
// - steel: the steel frame of a distribution hall, erected zone by zone. Members
//   and the erection log in SQLite (and as CSV), truck deliveries per zone with
//   day-first dates; a glTF model linked by each member's mark (its node name).
// - brackets (milestone 18): the brackets that hang the façade's panels on the
//   building, two per panel, made from the façade's own model and dates. The
//   façade is then shown as a ghost around them.
// - office (milestone 20): one stepped office building, its façade panels, floors
//   and brackets; the first example to open.
// - factory: a bathroom-pod factory. Pods, their production steps (which grow
//   while the demo API runs live), holds and scrap per line, all for the API; a
//   glTF yard model linked by each pod's IFC GlobalId (22 characters), plus the
//   workstations, which no data row names.

use std::error::Error;
use std::fs;
use std::path::Path;

use chrono::{Datelike, Days, NaiveDate};
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};

use crate::gltf::cuboid;
use crate::ifc::{Element, Model};
use crate::table::Table;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn table(headers: &[&str]) -> Table {
    Table::new(headers.iter().map(|s| s.to_string()).collect())
}

/// The stages an item has reached by `until`, starting on `start`, each taking
/// `days` (and now and then stalling for weeks).
fn walk(rng: &mut StdRng, stages: usize, start: NaiveDate, days: (u64, u64), until: NaiveDate) -> Vec<(usize, NaiveDate)> {
    let mut out = vec![];
    let mut at = start;
    for s in 0..stages {
        if at > until {
            break;
        }
        out.push((s, at));
        let mut step = rng.random_range(days.0..=days.1);
        if rng.random_bool(0.06) {
            step += rng.random_range(18..40);
        }
        at = at + Days::new(step);
    }
    out
}

fn element(kind: &str, name: &str, building: &str, storey: &str, boxes: Vec<([f64; 3], [f64; 3], bool)>, props: Vec<(&str, String)>) -> Element {
    Element {
        kind: kind.into(),
        guid: String::new(),
        name: name.into(),
        building: building.into(),
        storey: storey.into(),
        glass: boxes.iter().map(|b| b.2).collect(),
        boxes: boxes.iter().map(|b| cuboid(b.0, b.1)).collect(),
        mesh: None,
        props: props.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
    }
}

pub fn run(scene: &str, seed: u64, out: &Path) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    fs::create_dir_all(out)?;
    let mut rng = StdRng::seed_from_u64(seed);
    match scene {
        "modular" => modular(&mut rng, out),
        "steel" => steel(&mut rng, out),
        "factory" => factory(&mut rng, out),
        "office" => office(&mut rng, out),
        "brackets" => brackets(&mut rng, Path::new("output/facade"), out),
        s => Err(format!("unknown scene {s}").into()),
    }
}

const REPORT: (i32, u32, u32) = (2026, 12, 18);

// ------------------------------------------------------------------ modular

fn modular(rng: &mut StdRng, out: &Path) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};
    let until = d(REPORT.0, REPORT.1, REPORT.2);
    let stages = ["Chassis welded", "Walls & roof", "MEP first fix", "Linings", "Finished", "QA passed", "Delivered", "Craned in"];
    let (mw, md, mh) = (3.6, 7.2, 3.1);
    let mut wb = Workbook::new();
    let sheet = wb.add_worksheet().set_name("Modules")?;
    let date_fmt = Format::new().set_num_format("dd.mm.yyyy");
    for (c, h) in ["Module ref", "Terrace", "Floor", "Module type", "Factory bay", "Planned set date", "Weight t"].iter().enumerate() {
        sheet.write_string(0, c as u16, *h)?;
    }
    let mut progress = table(&["progress_id", "module", "step", "completed"]);
    let mut qc = table(&["inspection", "module_ref", "inspected_on", "inspector", "defects", "result"]);
    let mut snags = table(&["Snag no", "Module", "Type", "Raised", "Closed"]);
    let mut model = Model::default();
    let mut row = 1u32;
    // three terraces, set on site one after another, floor by floor
    let mut set_day = d(2026, 11, 2);
    for t in 1..=3u32 {
        let floors = if t == 3 { 3 } else { 4 };
        for f in 1..=floors {
            for k in 0..6u32 {
                let (col, back) = (k % 3, k / 3);
                let r = format!("M-T{t}-{f}-{:02}", k + 1);
                let kind = if k == 1 { "Stair core" } else if col == 1 { "1-bed" } else if back == 0 { "2-bed" } else { "Studio" };
                let weight = match kind { "Stair core" => 18.5, "2-bed" => 22.0, "1-bed" => 19.0, _ => 16.5 } + rng.random_range(-0.8..0.8f64);
                set_day = set_day + Days::new(rng.random_range(0..3));
                let planned = set_day;
                // factory work starts about ten weeks before the module is set
                let start = planned - Days::new(rng.random_range(62..80));
                let bay = format!("Bay {}", rng.random_range(1..=4));
                sheet.write_string(row, 0, &r)?;
                sheet.write_string(row, 1, format!("Terrace {t}"))?;
                sheet.write_number(row, 2, f as f64)?;
                sheet.write_string(row, 3, kind)?;
                sheet.write_string(row, 4, &bay)?;
                sheet.write_datetime_with_format(row, 5, &ExcelDateTime::from_ymd(planned.year_ce().1 as u16, planned.month0() as u8 + 1, planned.day0() as u8 + 1)?, &date_fmt)?;
                sheet.write_number(row, 6, (weight * 10.0).round() / 10.0)?;
                row += 1;
                for (s, day) in walk(rng, stages.len(), start, (5, 11), until) {
                    progress.rows.push(vec![(progress.rows.len() + 1).to_string(), r.clone(), stages[s].into(), day.to_string()]);
                    if stages[s] == "QA passed" {
                        let defects = if rng.random_bool(0.25) { rng.random_range(1..5) } else { 0 };
                        qc.rows.push(vec![
                            format!("QA-{:04}", qc.rows.len() + 1),
                            r.clone(),
                            day.to_string(),
                            ["A. Nowak", "J. Smith", "K. Patel"].choose(rng).unwrap().to_string(),
                            defects.to_string(),
                            if defects > 2 { "re-inspect" } else { "pass" }.into(),
                        ]);
                    }
                }
                if rng.random_bool(0.22) {
                    let raised = start + Days::new(rng.random_range(10..60));
                    if raised <= until {
                        let closed = raised + Days::new(rng.random_range(2..30));
                        snags.rows.push(vec![
                            format!("S{:03}", snags.rows.len() + 1),
                            r.clone(),
                            ["Damaged lining", "Leak at joint", "Wrong socket position", "Door clearance", "Paint finish"].choose(rng).unwrap().to_string(),
                            raised.format("%d/%m/%Y").to_string(),
                            if closed <= until { closed.format("%d/%m/%Y").to_string() } else { String::new() },
                        ]);
                    }
                }
                // the model: the module's box, with a window on its outer face
                let x0 = (t - 1) as f64 * (3.0 * mw + 9.0) + col as f64 * mw;
                let y0 = back as f64 * md;
                let z0 = (f - 1) as f64 * mh;
                let (lo, hi) = ([x0 + 0.03, y0 + 0.03, z0 + 0.03], [x0 + mw - 0.03, y0 + md - 0.03, z0 + mh - 0.03]);
                let (wy0, wy1) = if back == 0 { (y0 - 0.02, y0 + 0.05) } else { (y0 + md - 0.05, y0 + md + 0.02) };
                let window = ([x0 + 0.7, wy0, z0 + 0.9], [x0 + mw - 0.7, wy1, z0 + 2.4], true);
                model.elements.push(element(
                    "IFCBUILDINGELEMENTPROXY",
                    &format!("{kind} module"),
                    &format!("Terrace {t}"),
                    &format!("Floor {f}"),
                    vec![(lo, hi, false), window],
                    vec![("Tag", r.clone()), ("Pset_Module.Module type", kind.into()), ("Pset_Module.Weight (t)", format!("{:.1}", weight))],
                ));
            }
        }
        set_day = set_day + Days::new(rng.random_range(8..14));
    }
    wb.save(out.join("modules.xlsx"))?;
    progress.write_csv(&out.join("module_progress.csv"))?;
    qc.write_csv(&out.join("qc_inspections.csv"))?;
    snags.write_csv(&out.join("snags.csv"))?;
    let n = crate::ifc::write_elements("Hillside modular homes (synthetic)", &model.elements, &out.join("modules.ifc"), 15)?;
    Ok(vec![
        ("modules.xlsx".into(), format!("{} modules (Excel, planned set date as date cells)", row - 1)),
        ("module_progress.csv".into(), format!("{} rows (load into PostgreSQL)", progress.rows.len())),
        ("qc_inspections.csv".into(), format!("{} rows (served by demo-api)", qc.rows.len())),
        ("snags.csv".into(), format!("{} rows (dd/mm/yyyy dates)", snags.rows.len())),
        ("modules.ifc".into(), format!("{n} modules, linked by Tag")),
    ])
}

// ------------------------------------------------------------------ steel

fn steel(rng: &mut StdRng, out: &Path) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    let until = d(REPORT.0, REPORT.1, REPORT.2);
    let steps = ["Fabricated", "Blasted & painted", "Delivered", "Erected", "Bolted", "Inspected"];
    let (bay_x, bay_y, h) = (7.5, 6.0, 9.0);
    let lines = 9usize;
    let rows = ["A", "B", "C", "D", "E"];
    let zone = |line: usize| format!("Zone {}", (line - 1) / 3 + 1);
    let mut members = table(&["mark", "member_type", "profile", "zone", "gridline", "length_m", "weight_kg"]);
    let mut log = table(&["log_id", "mark", "activity", "logged"]);
    let mut model = Model::default();
    // erection runs zone by zone: zone 1 starts in July, each next zone ~5 weeks later
    let zone_start = |z: usize| d(2026, 11, 9) + Days::new(28 * (z as u64 - 1));
    let add = |rng: &mut StdRng, mark: String, kind: &str, profile: &str, line: usize, grid: String, len: f64, kg_m: f64, lo: [f64; 3], hi: [f64; 3], members: &mut Table, log: &mut Table, model: &mut Model| {
        let z = (line - 1) / 3 + 1;
        let weight = (len * kg_m).round();
        members.rows.push(vec![mark.clone(), kind.into(), profile.into(), zone(line), grid, format!("{len:.2}"), format!("{weight}")]);
        // fabrication a month or two ahead of erection
        let start = zone_start(z) - Days::new(rng.random_range(30..60)) + Days::new(((line - 1) % 3) as u64 * 4);
        for (s, day) in walk(rng, steps.len(), start, (3, 12), until) {
            log.rows.push(vec![(log.rows.len() + 1).to_string(), mark.clone(), steps[s].into(), day.to_string()]);
        }
        let storey = if kind == "Column" { "Columns" } else { "Roof steel" };
        let ifc = if kind == "Column" { "IFCCOLUMN" } else { "IFCBEAM" };
        model.elements.push(element(ifc, &mark, "Distribution hall", storey, vec![(lo, hi, false)], vec![("profile", profile.into()), ("weight_kg", format!("{weight}"))]));
    };
    for line in 1..=lines {
        for (r, row) in rows.iter().enumerate() {
            let (x, y) = ((line - 1) as f64 * bay_x, r as f64 * bay_y);
            add(rng, format!("C-{row}{line}"), "Column", "HEA300", line, format!("{row}/{line}"), h, 88.3, [x - 0.15, y - 0.15, 0.0], [x + 0.15, y + 0.15, h], &mut members, &mut log, &mut model);
        }
    }
    for line in 1..lines {
        for (r, row) in rows.iter().enumerate() {
            let (x, y) = ((line - 1) as f64 * bay_x, r as f64 * bay_y);
            add(rng, format!("B-{row}{line}-{}", line + 1), "Beam", "IPE400", line, format!("{row}/{line}-{}", line + 1), bay_x - 0.3, 66.3, [x + 0.15, y - 0.09, h - 0.4], [x + bay_x - 0.15, y + 0.09, h], &mut members, &mut log, &mut model);
        }
    }
    for line in 1..=lines {
        for r in 0..rows.len() - 1 {
            let (x, y) = ((line - 1) as f64 * bay_x, r as f64 * bay_y);
            add(rng, format!("R-{line}-{}{}", rows[r], rows[r + 1]), "Rafter", "IPE330", line, format!("{line}/{}-{}", rows[r], rows[r + 1]), bay_y - 0.3, 49.1, [x - 0.08, y + 0.15, h - 0.33], [x + 0.08, y + bay_y - 0.15, h], &mut members, &mut log, &mut model);
        }
    }
    // the trucks: one load per few delivered members, by zone, with day-first dates
    let mut deliveries = table(&["Load no", "Delivered on", "Zone", "Pieces", "Tonnes", "Haulier"]);
    let (mark_c, act_c, day_c) = (1, 2, 3);
    let mut by_day: std::collections::BTreeMap<(String, String), (u32, f64)> = Default::default();
    let weight_of: std::collections::HashMap<&str, f64> = members.rows.iter().map(|r| (r[0].as_str(), r[6].parse().unwrap_or(0.0))).collect();
    let zone_of: std::collections::HashMap<&str, String> = members.rows.iter().map(|r| (r[0].as_str(), r[3].clone())).collect();
    for r in log.rows.iter().filter(|r| r[act_c] == "Delivered") {
        let e = by_day.entry((r[day_c].clone(), zone_of[r[mark_c].as_str()].clone())).or_default();
        e.0 += 1;
        e.1 += weight_of[r[mark_c].as_str()] / 1000.0;
    }
    for ((day, z), (pieces, tonnes)) in by_day {
        let day = NaiveDate::parse_from_str(&day, "%Y-%m-%d")?;
        deliveries.rows.push(vec![
            format!("L{:03}", deliveries.rows.len() + 1),
            day.format("%d/%m/%Y").to_string(),
            z,
            pieces.to_string(),
            format!("{tonnes:.2}"),
            ["Northline Haulage", "Steelmove"].choose(rng).unwrap().to_string(),
        ]);
    }
    members.write_csv(&out.join("members.csv"))?;
    log.write_csv(&out.join("erection_log.csv"))?;
    deliveries.write_csv(&out.join("deliveries.csv"))?;
    crate::source::write_sqlite(&out.join("steel.db"), &[("members", &members), ("erection_log", &log)])?;
    let tri = crate::gltf::write_glb(&model, &out.join("frame.glb"))?;
    Ok(vec![
        ("steel.db".into(), format!("members ({}) and erection_log ({}) in SQLite", members.rows.len(), log.rows.len())),
        ("members.csv / erection_log.csv".into(), "the same two tables as CSV".into()),
        ("deliveries.csv".into(), format!("{} truck loads by zone (dd/mm/yyyy)", deliveries.rows.len())),
        ("frame.glb".into(), format!("{} members, {tri} triangles, linked by mark (node name)", model.elements.len())),
    ])
}

// ------------------------------------------------------------------ factory

fn factory(rng: &mut StdRng, out: &Path) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    let until = d(REPORT.0, REPORT.1, REPORT.2);
    let steps = ["Cut", "Weld", "Paint", "Assemble", "Test", "Ship"];
    let mut pods = table(&["pod_no", "customer", "project", "pod_type", "line", "priority", "due_date", "ifc_guid"]);
    let mut done = table(&["step_id", "pod_no", "step", "done_at"]);
    let mut holds = table(&["hold_id", "pod_no", "reason", "put_on", "released"]);
    let mut model = Model::default();
    let customers = [("Riverside Hotel", "Hotel"), ("Campus Living", "Student"), ("Harbour Care", "Care home")];
    for i in 1..=120u32 {
        let (customer, kind) = customers[(i as usize * 7 / 3) % 3];
        let pod = format!("POD-{i:04}");
        let line = format!("Line {}", (i - 1) % 4 + 1);
        let start = d(2026, 9, 14) + Days::new((i as u64 - 1) * 3 / 4 + rng.random_range(0..4));
        let guid: u128 = rng.random();
        pods.rows.push(vec![
            pod.clone(),
            customer.into(),
            format!("{customer} phase {}", 1 + i / 61),
            format!("{kind} {}", ["A", "B"].choose(rng).unwrap()),
            line.clone(),
            if rng.random_bool(0.15) { "High" } else { "Normal" }.into(),
            (start + Days::new(40)).to_string(),
            crate::ifc::guid_compress(guid),
        ]);
        for (s, day) in walk(rng, steps.len(), start, (2, 7), until) {
            done.rows.push(vec![(done.rows.len() + 1).to_string(), pod.clone(), steps[s].into(), day.to_string()]);
        }
        if rng.random_bool(0.12) && start < until {
            let on = start + Days::new(rng.random_range(2..12));
            let off = on + Days::new(rng.random_range(1..9));
            holds.rows.push(vec![
                format!("H{:03}", holds.rows.len() + 1),
                pod.clone(),
                ["Waiting for tiles", "Weld rework", "Test failed: leak", "Customer change"].choose(rng).unwrap().to_string(),
                on.to_string(),
                if off <= until { off.to_string() } else { String::new() },
            ]);
        }
        // the yard: 12 rows of 10 pods, each on its line's side
        let (r, c) = ((i - 1) / 10, (i - 1) % 10);
        let (x, y) = (40.0 + c as f64 * 3.0, r as f64 * 2.6);
        let mut e = element("IFCFURNISHINGELEMENT", &pod, "Pod factory", "Yard", vec![([x, y, 0.0], [x + 2.4, y + 1.9, 2.5], false), ([x + 0.4, y - 0.02, 1.2], [x + 2.0, y + 0.03, 2.2], true)], vec![("pod_type", pods.rows.last().unwrap()[3].clone())]);
        e.guid = format!("{guid:032x}");
        model.elements.push(e);
    }
    // scrap per line per working day
    let mut scrap = table(&["day", "line", "scrap_kg", "reason"]);
    let mut day = d(2026, 8, 3);
    while day <= until {
        if day.weekday().number_from_monday() <= 5 {
            for l in 1..=4 {
                if rng.random_bool(0.4) {
                    scrap.rows.push(vec![day.to_string(), format!("Line {l}"), format!("{:.1}", rng.random_range(2.0..40.0f64)), ["Offcuts", "Weld rework", "Paint defect"].choose(rng).unwrap().to_string()]);
                }
            }
        }
        day = day + Days::new(1);
    }
    // the workstations: on the shop floor, named by no data row
    for (k, name) in ["Cut cell", "Weld bay 1", "Weld bay 2", "Paint booth", "Assembly", "Test rig"].iter().enumerate() {
        let x = (k % 3) as f64 * 12.0;
        let y = (k / 3) as f64 * 14.0;
        model.elements.push(element("IFCFURNITURE", name, "Pod factory", "Shop floor", vec![([x, y, 0.0], [x + 9.0, y + 10.0, 3.5], false)], vec![]));
    }
    pods.write_csv(&out.join("pods.csv"))?;
    done.write_csv(&out.join("pod_steps.csv"))?;
    holds.write_csv(&out.join("holds.csv"))?;
    scrap.write_csv(&out.join("scrap.csv"))?;
    let tri = crate::gltf::write_glb(&model, &out.join("factory.glb"))?;
    Ok(vec![
        ("pods.csv".into(), format!("{} pods (served by demo-api)", pods.rows.len())),
        ("pod_steps.csv".into(), format!("{} steps (grows with demo-api --live)", done.rows.len())),
        ("holds.csv".into(), format!("{} holds", holds.rows.len())),
        ("scrap.csv".into(), format!("{} scrap records per line", scrap.rows.len())),
        ("factory.glb".into(), format!("{} elements ({tri} triangles): pods linked by GlobalId, and 6 workstations", model.elements.len())),
    ])
}

// ------------------------------------------------------------------ office

/// Panels are this wide, storeys this high, in metres.
const BAY: f64 = 3.0;
const STOREY: f64 = 3.4;
/// The office steps back as it rises: (up to this level, length, depth). All made up.
const STEPS_BACK: [(u32, f64, f64); 3] = [(3, 48.0, 21.0), (6, 39.0, 18.0), (8, 27.0, 15.0)];

/// Milestone 20: one building instead of three blocks. An office with eight levels and
/// two roof terraces, its façade put up level by level, once around each; the floors,
/// roofs and the lift core as a context model, and the brackets behind the panels.
fn office(rng: &mut StdRng, out: &Path) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    let until = d(REPORT.0, REPORT.1, REPORT.2);
    // each stage and the days it takes to get there from the one before
    let steps = [("Cut", (0, 0)), ("Built", (1, 4)), ("Glass in", (1, 4)), ("Wrapped", (2, 5)), ("Checked", (1, 2)), ("Stored", (1, 3)), ("Picked", (5, 16)), ("On site", (1, 2)), ("Fitted", (2, 6))];
    let kinds = [("Damaged glass", "Production"), ("Wrong dimension", "Production"), ("Missing part", "Warehouse"), ("Damaged in storage", "Warehouse"), ("Site access", "Site"), ("Sealant defect", "Site")];
    let mut units = table(&["panel_id", "name", "side", "level", "height_m", "panel_type", "rack", "kit", "width_m", "model_guid"]);
    let mut events = table(&["event_id", "panel_id", "step_no", "step", "date"]);
    let mut issues = table(&["issue_id", "panel_id", "category", "team", "urgent", "opened_on", "closed_on", "closed_by"]);
    let mut qc = table(&["check_id", "panel", "checked_on", "result", "minutes"]);
    let (mut model, mut structure) = (Model::default(), Model::default());
    let (name, inside) = ("Office", 0.5);

    let mut from = 1;
    for (k, (to, long, deep)) in STEPS_BACK.into_iter().enumerate() {
        // flush at the north and east, so the terraces face the south-west, as the viewer does
        let (west, south) = (STEPS_BACK[0].1 - long, STEPS_BACK[0].2 - deep);
        let (east, north) = (west + long, south + deep);
        for level in from..=to {
            let (z, storey) = ((level - 1) as f64 * STOREY, format!("Level {level}"));
            // the four sides, anticlockwise from the south-west corner: where it starts and which way it runs
            let sides = [("South", [west, south], [1.0, 0.0], long), ("East", [east, south], [0.0, 1.0], deep), ("North", [east, north], [-1.0, 0.0], long), ("West", [west, north], [0.0, -1.0], deep)];
            for (side, start, along, length) in sides {
                let n = (length / BAY).round() as u32;
                for j in 0..n {
                    let id = units.rows.len() as u32 + 1;
                    let kind = match j {
                        0 => "Corner unit",
                        j if j == n - 1 => "Corner unit",
                        j if level == 1 && side != "North" && j % 4 == 2 => "Door unit",
                        _ if rng.random_bool(0.22) => "Spandrel panel",
                        _ => "Unitised panel",
                    };
                    let mark = format!("L{level:02}-{}{:02}", &side[..1], j + 1);
                    let guid = format!("{:032x}", rng.random::<u128>());
                    // the panel's own frame (x along the wall, y inwards) turned onto its side
                    let (mid, wall) = ((j as f64 + 0.5) * BAY, 0.075);
                    let inwards = [-along[1], along[0]];
                    let boxes = crate::ifc::panel_parts(kind, BAY - 0.04)
                        .into_iter()
                        .map(|p| {
                            let at = |x: f64, y: f64, k: usize| start[k] + along[k] * (mid + x) + inwards[k] * (wall + y);
                            let (a, b) = ([at(p.x.0, p.y.0, 0), at(p.x.0, p.y.0, 1)], [at(p.x.1, p.y.1, 0), at(p.x.1, p.y.1, 1)]);
                            let lo = [a[0].min(b[0]), a[1].min(b[1]), z + p.z.0];
                            let hi = [a[0].max(b[0]), a[1].max(b[1]), z + p.z.1];
                            (lo, hi, p.material == crate::ifc::Material::Glass)
                        })
                        .collect();
                    let mut e = element("IFCPLATE", &mark, name, &storey, boxes, vec![("Tag", id.to_string()), ("Pset_Panel.Type", kind.into()), ("Pset_Panel.Side", side.into())]);
                    e.guid = guid.clone();
                    model.elements.push(e);
                    units.rows.push(vec![id.to_string(), mark.clone(), side.into(), level.to_string(), format!("{z:.1}"), kind.into(), format!("R{:03}", (id - 1) / 8 + 1), format!("KIT-{}", 100 + rng.random_range(0..12)), format!("{BAY:.1}"), guid]);

                    // about one panel a day goes up, in this order; the stages before lead up to it
                    let waits: Vec<u64> = steps.iter().map(|(_, (a, b))| rng.random_range(*a..=*b)).collect();
                    let planned = d(2026, 5, 4) + Days::new(id as u64 + rng.random_range(0..5));
                    let mut day = planned - Days::new(waits.iter().sum());
                    // now and then one is held up for weeks
                    let hold = rng.random_bool(0.06).then(|| rng.random_range(1..steps.len()));
                    let small = rng.random_bool(0.10).then(|| rng.random_range(1..steps.len()));
                    for (s, (stage, _)) in steps.iter().enumerate() {
                        day = day + Days::new(waits[s]);
                        if day > until {
                            break;
                        }
                        events.rows.push(vec![(events.rows.len() + 1).to_string(), id.to_string(), (s + 1).to_string(), stage.to_string(), day.to_string()]);
                        if *stage == "Checked" {
                            let again = rng.random_bool(0.12);
                            let minutes = rng.random_range(8..=25) + if again { 30 } else { 0 };
                            qc.rows.push(vec![(qc.rows.len() + 1).to_string(), mark.clone(), day.to_string(), if again { "rework" } else { "ok" }.into(), minutes.to_string()]);
                        }
                        let days = match (hold == Some(s), small == Some(s)) {
                            (true, _) => rng.random_range(21..45),
                            (_, true) => rng.random_range(1..6),
                            _ => continue,
                        };
                        let ((what, team), solved) = (*kinds.choose(rng).unwrap(), day + Days::new(days));
                        let shut = solved <= until;
                        issues.rows.push(vec![(issues.rows.len() + 1).to_string(), id.to_string(), what.into(), team.into(), (hold == Some(s)).to_string(), day.to_string(), if shut { solved.to_string() } else { String::new() }, if shut { format!("{team} team") } else { String::new() }]);
                        if hold == Some(s) {
                            day = solved;
                        }
                    }
                }
            }
            let slab = |z: f64| vec![([west + inside, south + inside, z], [east - inside, north - inside, z + 0.25], false)];
            structure.elements.push(element("IFCSLAB", &format!("Floor {level}"), name, &storey, slab(z), vec![]));
            structure.elements.push(element("IFCWALL", &format!("Lift core {level}"), name, &storey, vec![([33.0, 11.0, z + 0.25], [39.0, 16.0, z + STOREY], false)], vec![]));
            if level == to {
                let what = if k + 1 == STEPS_BACK.len() { "Roof".to_string() } else { format!("Terrace {}", k + 1) };
                structure.elements.push(element("IFCSLAB", &what, name, &storey, slab(z + STOREY - 0.25), vec![]));
            }
        }
        from = to + 1;
    }
    units.write_csv(&out.join("panels.csv"))?;
    events.write_csv(&out.join("panel_steps.csv"))?;
    issues.write_csv(&out.join("issues.csv"))?;
    qc.write_csv(&out.join("qc_checks.csv"))?;
    let n = crate::ifc::write_elements("Office façade (synthetic)", &model.elements, &out.join("model.ifc"), 20)?;
    // milestone 23: the model a week later, to save into the watched folder. A loading bay
    // replaces four ground floor panels, under a canopy, and one bay of windows moves.
    let mut later = Model::default();
    for e in &model.elements {
        let mut e = e.clone();
        if ["L01-S07", "L01-S08", "L01-S09", "L01-S10"].contains(&e.name.as_str()) {
            continue;
        }
        if e.name.ends_with("-S05") && ["L04", "L05", "L06"].iter().any(|l| e.name.starts_with(l)) {
            e.boxes.iter_mut().flatten().for_each(|p| p[1] -= 0.6);
        }
        later.elements.push(e);
    }
    for (k, x) in [18.0, 24.0].into_iter().enumerate() {
        later.elements.push(element("IFCSLAB", &format!("Canopy {}", k + 1), name, "Level 1", vec![([x, -3.0, 3.0], [x + 6.0, 0.0, 3.2], false)], vec![]));
    }
    crate::ifc::write_elements("Office façade (synthetic)", &later.elements, &out.join("model-v2.ifc"), 23)?;
    std::fs::create_dir_all(out.join("incoming"))?;
    let around = crate::ifc::write_elements("Office structure (synthetic)", &structure.elements, &out.join("structure.ifc"), 21)?;
    let mut files = vec![
        ("panels.csv".into(), format!("{} façade panels on 8 levels", units.rows.len())),
        ("panel_steps.csv".into(), format!("{} steps", events.rows.len())),
        ("issues.csv / qc_checks.csv".into(), format!("{} issues, {} checks", issues.rows.len(), qc.rows.len())),
        ("model.ifc".into(), format!("{n} panels, linked by GlobalId")),
        ("model-v2.ifc".into(), "the same a week later: copy it into incoming to see the watched folder work".into()),
        ("structure.ifc".into(), format!("{around} floors, roofs and lift core parts, drawn as a ghost")),
    ];
    files.extend(brackets(rng, out, out)?);
    Ok(files)
}

// ------------------------------------------------------------------ brackets

/// Two brackets per panel, near its top corners on the inside, each made of the parts
/// a real one has: a plate on the slab, two fins and an arm that the panel hangs on.
/// They are drawn half as big again as real ones, to be seen on a whole building.
/// A panel can only be delivered once its brackets are up, so theirs come first.
fn brackets(rng: &mut StdRng, facade: &Path, out: &Path) -> Result<Vec<(String, String)>, Box<dyn Error>> {
    let until = d(REPORT.0, REPORT.1, REPORT.2);
    let steps = ["Ordered", "Checked", "Stored", "On site", "Fitted"];
    let need = |f: &str| if facade.join(f).is_file() { Ok(facade.join(f)) } else { Err(format!("{} not found: run `stageflow generate` first (the brackets belong to its panels)", facade.join(f).display())) };
    let (units, events) = (Table::read_csv(&need("panels.csv")?)?, Table::read_csv(&need("panel_steps.csv")?)?);
    let building = crate::ifc::read_model(&need("model.ifc")?)?;
    let (uid, uname, ublock, ulevel) = (units.col("panel_id")?, units.col("name")?, units.col("block").ok(), units.col("level")?);
    let (eid, est, eday) = (events.col("panel_id")?, events.col("step")?, events.col("date")?);
    let delivered: std::collections::HashMap<&str, NaiveDate> =
        events.rows.iter().filter(|r| r[est] == "On site").filter_map(|r| Some((r[eid].as_str(), NaiveDate::parse_from_str(&r[eday], "%Y-%m-%d").ok()?))).collect();
    // the panels still to come, lowest level first: their brackets go up in that order
    let mut later: Vec<&Vec<String>> = units.rows.iter().filter(|r| !delivered.contains_key(r[uid].as_str())).collect();
    later.sort_by_key(|r| (r[ulevel].parse::<u32>().unwrap_or(0), ublock.map(|b| r[b].clone()), r[uid].parse::<u32>().unwrap_or(0)));
    let place: std::collections::HashMap<&str, usize> = later.iter().enumerate().map(|(i, r)| (r[uid].as_str(), i)).collect();

    let bounds = |boxes: &[[[f64; 3]; 8]]| {
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for p in boxes.iter().flatten() {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
        }
        (lo, hi)
    };
    // per storey: a building can step back as it rises
    let mut middle: std::collections::HashMap<(&str, &str), ([f64; 3], [f64; 3])> = Default::default();
    for e in &building.elements {
        let (lo, hi) = bounds(&e.boxes);
        let m = middle.entry((&e.building, &e.storey)).or_insert((lo, hi));
        for k in 0..3 {
            (m.0[k], m.1[k]) = (m.0[k].min(lo[k]), m.1[k].max(hi[k]));
        }
    }
    let mut items = table(&["bracket", "panel", "block", "level", "side", "bracket_type", "load_kn"]);
    if ublock.is_none() {
        items.headers.remove(2);
    }
    let mut log = table(&["log_id", "bracket", "stage", "date"]);
    let mut model = Model::default();
    for u in &units.rows {
        let Some(e) = building.elements.iter().find(|e| e.name == u[uname]) else { continue };
        let ((lo, hi), (blo, bhi)) = (bounds(&e.boxes), middle[&(e.building.as_str(), e.storey.as_str())]);
        // along the wall (w) and into the building (n)
        let w = if hi[0] - lo[0] > hi[1] - lo[1] { 0 } else { 1 };
        let n = 1 - w;
        let inward = if (lo[n] + hi[n]) / 2.0 < (blo[n] + bhi[n]) / 2.0 { 1.0 } else { -1.0 };
        let face = if inward > 0.0 { hi[n] } else { lo[n] };
        let side = match (w, inward > 0.0) { (0, true) => "South", (0, false) => "North", (_, true) => "West", _ => "East" };
        let corner = (lo[w] - blo[w]).min(bhi[w] - hi[w]) < 0.6;
        for (k, share) in [0.18, 0.82].into_iter().enumerate() {
            let mark = format!("BR-{}{}", u[uname], ["a", "b"][k]);
            let mid = lo[w] + (hi[w] - lo[w]) * share;
            let z = hi[2] - 0.62;
            // a part: from-to along the wall, away from the panel, and up, in metres
            let part = |a: (f64, f64), o: (f64, f64), h: (f64, f64)| {
                let s = 1.5;
                let (mut p, mut q) = ([0.0; 3], [0.0; 3]);
                (p[w], q[w]) = (mid + a.0 * s, mid + a.1 * s);
                let (x, y) = (face + inward * o.0 * s, face + inward * o.1 * s);
                (p[n], q[n]) = (x.min(y), x.max(y));
                (p[2], q[2]) = (z + h.0 * s, z + h.1 * s);
                (p, q, false)
            };
            let kind = if corner { "Corner" } else { "Standard" };
            let parts = vec![
                part((-0.16, 0.16), (0.36, 0.39), (0.0, 0.32)),
                part((-0.115, -0.09), (0.10, 0.36), (0.0, 0.32)),
                part((0.09, 0.115), (0.10, 0.36), (0.0, 0.32)),
                part((-0.09, 0.09), (0.21, 0.235), (0.05, 0.27)),
                part((-0.045, 0.045), (0.01, 0.21), (0.13, 0.19)),
            ];
            model.elements.push(element("IFCDISCRETEACCESSORY", &mark, &e.building, &e.storey, parts, vec![("Tag", mark.clone()), ("Pset_Bracket.Panel", u[uname].clone()), ("Pset_Bracket.Type", kind.into())]));
            let mut row = vec![mark.clone(), u[uname].clone()];
            row.extend(ublock.map(|b| u[b].clone()));
            row.extend([u[ulevel].clone(), side.into(), kind.into(), format!("{:.1}", rng.random_range(4.0..9.5f64))]);
            items.rows.push(row);
            // up a week or so before the panel comes; the next ones follow the plan
            let up = match (delivered.get(u[uid].as_str()), place.get(u[uid].as_str())) {
                (Some(day), _) => *day - Days::new(rng.random_range(4..12)),
                (_, Some(i)) => until - Days::new(16) + Days::new((*i as u64 * 66) / later.len().max(1) as u64 + rng.random_range(0..6)),
                _ => until,
            };
            let mut day = up;
            let mut trip = vec![(steps[4], up)];
            for (s, gap) in [(steps[3], (1, 5)), (steps[2], (3, 12)), (steps[1], (2, 8)), (steps[0], (12, 24))] {
                day = day - Days::new(rng.random_range(gap.0..=gap.1));
                trip.push((s, day));
            }
            // now and then an order is forgotten: it stays where it got to weeks ago
            let forgotten = up > until && rng.random_bool(0.07);
            let (last, early) = if forgotten { (2, 30) } else { (5, 0) };
            for (s, day) in trip.into_iter().rev().take(last).map(|t| (t.0, t.1 - Days::new(early))).filter(|t| t.1 <= until) {
                log.rows.push(vec![(log.rows.len() + 1).to_string(), mark.clone(), s.into(), day.to_string()]);
            }
        }
    }
    items.write_csv(&out.join("brackets.csv"))?;
    log.write_csv(&out.join("bracket_log.csv"))?;
    let n = crate::ifc::write_elements("Façade brackets (synthetic)", &model.elements, &out.join("brackets.ifc"), 18)?;
    Ok(vec![
        ("brackets.csv".into(), format!("{} brackets, two per façade panel", items.rows.len())),
        ("bracket_log.csv".into(), format!("{} steps", log.rows.len())),
        ("brackets.ifc".into(), format!("{n} brackets of five parts each, linked by Tag")),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_scenes_are_written_and_their_models_read_back() {
        let dir = std::env::temp_dir().join(format!("stageflow-scenes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for s in ["modular", "steel", "factory"] {
            run(s, 42, &dir.join(s)).unwrap();
        }
        let m = crate::ifc::read_model(&dir.join("modular/modules.ifc")).unwrap();
        assert_eq!(m.elements.len(), 66);
        assert!(m.elements[0].props.contains(&("Tag".into(), "M-T1-1-01".into())));
        assert!(m.elements[0].props.iter().any(|(k, _)| k == "Pset_Module.Weight (t)"));
        assert_eq!(m.elements[0].glass, vec![false, true], "a window on its face");
        let items = Table::read_any(&dir.join("modular/modules.xlsx")).unwrap();
        assert_eq!(items.rows.len(), 66);
        assert!(items.rows[0][5].starts_with("2026-"), "the planned date cell reads as a date: {:?}", items.rows[0]);

        let f = crate::ifc::read_model(&dir.join("steel/frame.glb")).unwrap();
        assert!(f.elements.iter().any(|e| e.name == "C-A1" && e.guid == crate::ifc::normalise_hex("C-A1")));
        assert!(f.elements[0].props.iter().any(|(k, _)| k == "profile"), "the node's extras come back as properties");

        let p = crate::ifc::read_model(&dir.join("factory/factory.glb")).unwrap();
        assert_eq!(p.elements.len(), 126);
        let pods = Table::read_csv(&dir.join("factory/pods.csv")).unwrap();
        let g = pods.col("ifc_guid").unwrap();
        assert_eq!(crate::ifc::link_key(&pods.rows[0][g]), p.elements[0].guid, "the 22-character GlobalId meets the glTF node's guid");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_office_is_one_building_and_every_panel_has_its_row_and_brackets() {
        let dir = std::env::temp_dir().join(format!("stageflow-office-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        run("office", 42, &dir).unwrap();
        let (units, m) = (Table::read_csv(&dir.join("panels.csv")).unwrap(), crate::ifc::read_model(&dir.join("model.ifc")).unwrap());
        // two sides of 16, 13 and 9 bays, two of 7, 6 and 5, on 3 + 3 + 2 levels
        assert_eq!((units.rows.len(), m.elements.len()), (138 + 114 + 56, 308));
        assert!(m.elements.iter().all(|e| e.building == "Office"));
        let guid = units.col("model_guid").unwrap();
        assert!(units.rows.iter().zip(&m.elements).all(|(r, e)| crate::ifc::normalise_hex(&r[guid]) == e.guid && r[1] == e.name));
        // every panel stands within its level's outline; the higher levels are smaller
        let west = |l: &str| m.elements.iter().filter(|e| e.storey == l).flat_map(|e| e.boxes.iter().flatten()).map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!(west("Level 3") < 0.1 && west("Level 4") > 8.5 && west("Level 8") > 20.5);
        // each panel's steps go forward in time and none is after the report date
        let ev = Table::read_csv(&dir.join("panel_steps.csv")).unwrap();
        assert!(ev.rows.windows(2).all(|w| w[0][1] != w[1][1] || (w[0][4] <= w[1][4] && w[0][2] < w[1][2])));
        assert!(ev.rows.iter().all(|r| r[4].as_str() <= "2026-12-18"));
        let br = Table::read_csv(&dir.join("brackets.csv")).unwrap();
        assert_eq!((br.rows.len(), br.col("block").is_err()), (616, true));
        let side = |t: &Table, i: usize| t.rows[i][t.col("side").unwrap()].clone();
        assert!((0..308).all(|i| side(&br, 2 * i) == side(&units, i)), "a bracket is on its panel's side, on every step of the building");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_context_is_a_ghost_around_the_model_and_no_item() {
        let dir = std::env::temp_dir().join(format!("stageflow-context-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let one = |kind: &str, name: &str, parts: usize| {
            let boxes = (0..parts).map(|i| ([i as f64, 0.0, 0.0], [i as f64 + 0.5, 1.0, 1.0], false)).collect();
            element(kind, name, "Block A", "Level 1", boxes, vec![("Tag", name.to_string())])
        };
        crate::ifc::write_elements("t", &[one("IFCDISCRETEACCESSORY", "BR-1", 2)], &dir.join("own.ifc"), 1).unwrap();
        crate::ifc::write_elements("t", &[one("IFCWALL", "W-1", 3), one("IFCWALL", "W-2", 1)], &dir.join("around.ifc"), 2).unwrap();
        let m: crate::config::ModelSettings = toml::from_str(&format!("file = '{0}/own.ifc'\nguid_column = 'bracket'\nlink_property = 'Tag'\ncontext = '{0}/around.ifc'", dir.display())).unwrap();
        let model = m.read().unwrap();
        assert_eq!((model.own().len(), model.context, model.elements.len()), (1, 2, 3));
        assert_eq!(model.own()[0].boxes.len(), 2);
        let wall = &model.elements[1];
        assert_eq!((wall.boxes.len(), wall.guid.as_str()), (1, ""), "one outline, linked to nothing");
        let wide = wall.boxes[0].iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        assert!((wide - 2.5).abs() < 1e-6, "around all three parts: {wide}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
