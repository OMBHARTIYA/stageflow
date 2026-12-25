// The HTML the viewer writes into the page: the properties panel, the
// "colour by" legend and the colour menu. Plain strings, so they are tested
// with cargo test; web.rs only puts them in place.
//
// Clickable bits carry data- attributes that web.rs listens for:
//   data-value="column"  a property value: selects every panel with that value
//   data-colour="column" the palette button beside a property name: colour by it
//   data-entry="k"       a legend entry: hover shows its panels, click selects them

use crate::scene::{neon, Colouring, Scene, State, HOLO_ACTIVE, HOLO_COMING, HOLO_DONE};

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A column's name as words, as the pages show it: "member_type" → "Member type".
fn label(column: &str) -> String {
    let t = column.replace('_', " ");
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn hex(c: [f32; 3]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// The properties panel: one element in full, or what several have in common.
pub fn properties(sc: &Scene, s: &State, colourable: &[String]) -> String {
    let palette_button = |k: &str| {
        if colourable.iter().any(|c| c == k) {
            format!("<button type=\"button\" class=\"v3pal\" data-colour=\"{0}\" title=\"Colour the model by {1}\">&#9632;</button>", esc(k), esc(&label(k)))
        } else {
            String::new()
        }
    };
    let row = |k: &str, v: &str, common: bool| {
        let value = if common {
            format!("<button type=\"button\" class=\"v3val\" data-value=\"{}\" data-v=\"{}\" title=\"Select every element with this value (Ctrl: add)\">{}</button>", esc(k), esc(v), esc(v))
        } else {
            "<span class=\"cs\">(various)</span>".to_string()
        };
        format!("<tr><th>{}{}</th><td>{}</td></tr>", esc(&label(k)), palette_button(k), value)
    };
    match s.selected.len() {
        0 => "<p class=\"cs\">Click an element to see its properties. Ctrl+click adds more; Esc clears.</p>".to_string(),
        1 => {
            let e = &sc.els[s.selected[0]];
            let mut h = format!("<h3>{}</h3><p class=\"cs\">{} · {}</p>", esc(&e.name), esc(&e.building), esc(&e.storey));
            if !e.stage.is_empty() {
                h += &format!("<p class=\"v3stage\">{}</p>", esc(&e.stage));
            }
            h += "<table>";
            for (k, v) in &e.props {
                h += &row(k, v, true);
            }
            h += "</table>";
            if let Some(link) = &e.href {
                h += &format!("<p><a href=\"{}\">Open the item page &rarr;</a></p>", esc(link));
            }
            h
        }
        n => {
            let first = &sc.els[s.selected[0]];
            let mut h = format!("<h3>{n} elements selected</h3><p class=\"cs\">Values they share; the rest differ.</p><table>");
            for (k, v) in &first.props {
                let same = s.selected.iter().all(|&i| sc.els[i].props.iter().any(|(k2, v2)| k2 == k && v2 == v));
                h += &row(k, v, same);
            }
            h += "</table>";
            h
        }
    }
}

/// The legend for "colour by": one entry per value with its count.
pub fn legend(c: &Colouring, select: [f32; 3]) -> String {
    let mut h = format!(
        "<div class=\"v3leghead\"><b>{}</b> <button type=\"button\" data-cmd=\"uncolour\">Clear</button></div>",
        esc(&label(&c.column))
    );
    let others = if c.ordered { 0 } else { c.values.len().saturating_sub(3) };
    for (k, (v, n)) in c.values.iter().enumerate() {
        h += &format!(
            "<button type=\"button\" class=\"v3ent\" data-entry=\"{k}\" title=\"Hover to show, click to select (Ctrl: add)\">\
             <i style=\"background:{}\"></i>{} <span class=\"cs\">({n})</span></button>",
            hex(c.colours[k]),
            esc(v)
        );
    }
    if others > 0 {
        let what = if others == 1 { "The smallest value is grey".to_string() } else { format!("The {others} smallest values share the grey") };
        h += &format!("<p class=\"cs\">{what}: only three colours stay apart for every reader. Hover an entry to see its elements.</p>");
    }
    h += &format!("<p class=\"cs\"><i class=\"v3sw\" style=\"background:{}\"></i>Selected</p>", hex(select));
    h
}

/// The options of the "Colour by" menu: the stage first, then the columns.
pub fn colour_menu(columns: &[String], current: Option<&str>) -> String {
    let mut h = format!("<option value=\"\"{}>Stage</option>", if current.is_none() { " selected" } else { "" });
    for c in columns {
        h += &format!("<option value=\"{0}\"{1}>{2}</option>", esc(c), if current == Some(c.as_str()) { " selected" } else { "" }, esc(&label(c)));
    }
    h
}

/// Milestone 19: over the hologram, a ring with the share that is done, and what the
/// colours mean. With stages picked in the strip the ring stays and the picked are named.
pub fn hud(scene: &Scene, s: &State) -> String {
    let n = scene.progress();
    let total = n.iter().sum::<usize>();
    if total == 0 || scene.stage_colours.is_empty() {
        return String::new(); // a model on its own has no progress to show
    }
    let share = n[2] as f32 / total as f32;
    let round = 2.0 * std::f32::consts::PI * 40.0;
    let row = |what: &str, c: [f32; 3], n: String| {
        let v = |x: f32| (x * 255.0).round() as u8;
        format!("<span><i style=\"--c:rgb({},{},{})\"></i>{} <b>{n}</b></span>", v(c[0]), v(c[1]), v(c[2]), esc(what))
    };
    let key = match (&s.only, &s.colouring) {
        (Some(o), _) => {
            let n = scene.els.iter().filter(|e| e.group < 3 && o.stages.contains(&e.stage)).count();
            let first = o.stages.first().cloned().unwrap_or_default();
            let (what, c) = match &o.paint {
                Some(p) => (format!("{first} or further"), crate::scene::hex(p)),
                None => (o.stages.join(", "), scene.stage_colours.get(&first).copied()),
            };
            row(&what, neon(c.unwrap_or(HOLO_DONE)), n.to_string())
        }
        (_, Some(_)) => String::new(), // the legend tells
        _ => row("Done", HOLO_DONE, n[2].to_string()) + &row("On its way", HOLO_ACTIVE, n[1].to_string()) + &row("To come", HOLO_COMING, n[0].to_string()),
    };
    format!(
        "<svg viewBox=\"0 0 100 100\" aria-hidden=\"true\"><circle class=\"tick\" cx=\"50\" cy=\"50\" r=\"47\"/><circle class=\"rail\" cx=\"50\" cy=\"50\" r=\"40\"/>\
         <circle class=\"arc\" cx=\"50\" cy=\"50\" r=\"40\" stroke-dasharray=\"{:.1} {round:.1}\"/><text x=\"50\" y=\"57\">{:.0}%</text></svg><div>{key}</div>",
        share * round,
        share * 100.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{cuboid, Data, El, Palette};

    fn el(id: &str, block: &str, kind: &str) -> El {
        El {
            id: id.into(),
            name: format!("P{id}"),
            building: format!("Block {block}"),
            storey: "Level 1".into(),
            group: 2,
            stage: "Fitted".into(),
            href: Some(format!("/item?id={id}")),
            props: vec![("block".into(), block.into()), ("type".into(), kind.into()), ("panel_id".into(), id.into())],
            boxes: vec![cuboid([0.0; 3], [1.0, 1.0, 1.0])],
            glass: vec![],
            tris: vec![],
            glass_from: 0,
            edges: vec![],
        }
    }

    fn scene() -> Scene {
        Scene::new(Data { elements: vec![el("1", "A", "Door <1>"), el("2", "A", "Corner"), el("3", "B", "Door <1>")], select: None, inset: 0.0, colour_by: None, stages: vec![] })
    }

    #[test]
    fn one_selected_shows_every_value_as_a_button_and_escapes_text() {
        let sc = scene();
        let mut st = sc.initial_state();
        st.selected = vec![0];
        let h = properties(&sc, &st, &["block".to_string()]);
        assert!(h.contains("<h3>P1</h3>"));
        assert!(h.contains("data-value=\"type\" data-v=\"Door &lt;1&gt;\""));
        assert!(h.contains("data-colour=\"block\""), "palette button for a colourable column");
        assert!(!h.contains("data-colour=\"panel_id\""));
        assert!(h.contains("/item?id=1"));
    }

    #[test]
    fn several_selected_show_what_they_share() {
        let sc = scene();
        let mut st = sc.initial_state();
        st.selected = vec![0, 1];
        let h = properties(&sc, &st, &[]);
        assert!(h.contains("2 elements selected"));
        assert!(h.contains("data-value=\"block\" data-v=\"A\""), "both are in block A");
        assert_eq!(h.matches("(various)").count(), 2, "type and panel_id differ");
    }

    #[test]
    fn the_legend_lists_values_with_counts_and_the_menu_marks_the_current_column() {
        let sc = scene();
        let p = Palette {
            groups: [[0.0; 3]; 5],
            core: [0.0; 3],
            select: [0.0; 3],
            joint: [0.0; 3],
            cat: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            other: [0.5; 3],
            ramp: vec![],
            ink: [0.0; 3],
            grid: [0.0; 3],
        };
        let c = sc.colouring("type", &p).unwrap();
        let h = legend(&c, [0.0; 3]);
        assert!(h.contains("data-entry=\"0\""));
        assert!(h.contains("#ff0000"), "the biggest value gets the first colour");
        assert!(h.contains("Door &lt;1&gt; <span class=\"cs\">(2)</span>"));
        let m = colour_menu(&sc.columns(), Some("type"));
        assert!(m.contains("<option value=\"type\" selected>"));
        assert!(m.starts_with("<option value=\"\">Stage"));
    }
}
