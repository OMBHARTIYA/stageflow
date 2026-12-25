// Milestone 5: charts drawn by Rust as SVG.
//
// An SVG chart is just text: rectangles, lines and labels with x/y positions.
// These functions turn numbers into that text. Colours are CSS classes
// (bar, bar-hi, seg-0..2, solved, open) so the page's stylesheet sets them for
// light and dark mode in one place.
//
// Chart rules used here (from the data-viz guidance):
//   - thin bars, 4px rounded corners only at the data end, square at the baseline
//   - 2px gaps between stacked segments
//   - a legend when there are 2+ series, plus direct labels on the bars
//   - every mark has a hover tooltip (<title>) on a hit area bigger than the mark
//   - text uses the text colours, never the series colour

/// Escape text for HTML/SVG.
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A horizontal bar with square left end and 4px rounded right end.
fn hbar_path(x: f64, y: f64, w: f64, h: f64, round: bool) -> String {
    if w <= 0.0 {
        return String::new();
    }
    let r = if round { 4f64.min(w).min(h / 2.0) } else { 0.0 };
    format!(
        "M{x:.1},{y:.1} H{:.1} Q{:.1},{y:.1} {:.1},{:.1} V{:.1} Q{:.1},{:.1} {:.1},{:.1} H{x:.1} Z",
        x + w - r,
        x + w,
        x + w,
        y + r,
        y + h - r,
        x + w,
        y + h,
        x + w - r,
        y + h
    )
}

/// A vertical bar with square bottom and 4px rounded top.
fn vbar_path(x: f64, y: f64, w: f64, h: f64, round: bool) -> String {
    if h <= 0.0 {
        return String::new();
    }
    let r = if round { 4f64.min(h).min(w / 2.0) } else { 0.0 };
    format!(
        "M{x:.1},{:.1} V{:.1} Q{x:.1},{y:.1} {:.1},{y:.1} H{:.1} Q{:.1},{y:.1} {:.1},{:.1} V{:.1} Z",
        y + h,
        y + r,
        x + r,
        x + w - r,
        x + w,
        x + w,
        y + r,
        y + h
    )
}

pub struct Seg {
    pub value: f64,
    pub class: &'static str,
    pub tip: String,
}

pub struct Row {
    pub label: String,
    pub segs: Vec<Seg>,
    /// Text after the bar (the direct label), e.g. "34" or "10.4 days · Bottleneck".
    pub note: String,
}

/// Horizontal bars, one row per label; a row may have several stacked segments.
pub fn hbar_chart(rows: &[Row], legend: &[(&str, &str)]) -> String {
    let (label_w, note_w, width, row_h, bar_h) = (150.0, 150.0, 640.0, 26.0, 12.0);
    let top = if legend.is_empty() { 6.0 } else { 28.0 };
    let plot_w = width - label_w - note_w;
    let max = rows
        .iter()
        .map(|r| r.segs.iter().map(|s| s.value).sum::<f64>())
        .fold(0.0, f64::max)
        .max(1e-9);
    let height = top + rows.len() as f64 * row_h + 6.0;

    let mut svg = format!(
        r#"<svg viewBox="0 0 {width} {height}" width="100%" role="img" xmlns="http://www.w3.org/2000/svg">"#
    );
    svg += &legend_svg(legend, label_w, 14.0);
    // baseline
    svg += &format!(
        r#"<line class="axis" x1="{label_w}" y1="{}" x2="{label_w}" y2="{}"/>"#,
        top - 2.0,
        height - 4.0
    );
    for (i, r) in rows.iter().enumerate() {
        let y = top + i as f64 * row_h;
        let by = y + (row_h - bar_h) / 2.0;
        svg += "<g class=\"mark\">";
        // hit area: the whole row, so the tooltip is easy to reach
        let tip: Vec<String> = r.segs.iter().map(|s| s.tip.clone()).collect();
        svg += &format!(
            r#"<title>{}</title><rect class="hit" x="0" y="{y}" width="{width}" height="{row_h}"/>"#,
            esc(&format!("{}: {}", r.label, tip.join(", ")))
        );
        svg += &format!(
            r#"<text class="lbl" x="{}" y="{}" text-anchor="end">{}</text>"#,
            label_w - 8.0,
            y + row_h / 2.0 + 4.0,
            esc(&r.label)
        );
        let mut x = label_w;
        let n = r.segs.len();
        for (k, s) in r.segs.iter().enumerate() {
            let w = s.value / max * plot_w;
            let last_filled = r.segs[k + 1..].iter().all(|t| t.value <= 0.0);
            let gap = if k + 1 < n && !last_filled && w > 0.0 { 2.0 } else { 0.0 };
            svg += &format!(
                r#"<path class="{}" d="{}"/>"#,
                s.class,
                hbar_path(x, by, (w - gap).max(0.0), bar_h, last_filled)
            );
            x += w;
        }
        svg += &format!(
            r#"<text class="val" x="{}" y="{}">{}</text>"#,
            x + 6.0,
            y + row_h / 2.0 + 4.0,
            esc(&r.note)
        );
        svg += "</g>";
    }
    svg + "</svg>"
}

/// Milestone 16: the same shares as plain rows (a name, a bar, the done share), for
/// a narrow pane: any number of categories stays readable. Each row is a button
/// that the studio's script turns into a filter on `column`.
pub fn share_rows(column: &str, categories: &[(String, Vec<usize>)], segments: &[(String, String)], done: usize, chosen: &[String]) -> String {
    let mut h = String::from("<div class=\"prs\">");
    for (cat, counts) in categories {
        let total: usize = counts.iter().sum();
        let tip: Vec<String> = segments.iter().zip(counts).filter(|(_, c)| **c > 0).map(|((name, _), c)| format!("{name} {c} ({:.0}%)", pct(*c, total))).collect();
        // the last stage first, so the bars start with what is finished, like a progress bar
        let bars: String = segments
            .iter()
            .zip(counts)
            .rev()
            .filter(|(_, c)| **c > 0)
            .map(|((_, colour), c)| format!("<i style=\"flex:{c};background:{colour}\"></i>"))
            .collect();
        h += &format!(
            "<button type=\"button\" class=\"pr{on}\" data-col=\"{col}\" data-val=\"{v}\" aria-pressed=\"{p}\" title=\"{t}\"><span class=\"prn\">{v}</span><span class=\"prb\">{bars}</span><span class=\"prv\">{done:.0}%</span></button>",
            on = if chosen.contains(cat) { " on" } else { "" },
            p = chosen.contains(cat),
            col = esc(column),
            v = esc(cat),
            t = esc(&format!("{cat}: {total} items. {}. Click to filter.", tip.join(", "))),
            done = pct(counts.get(done).copied().unwrap_or(0), total),
        );
    }
    h + "</div>"
}

/// 100% stacked columns: for each category, the share of items in each segment.
/// `counts[i]` holds one count per segment, bottom segment first.
/// `plot_h` is the height of the bars; the drawing is 640 wide. The segments' colours
/// are explained by the stage tiles above the chart, so it has no legend of its own.
pub fn col100_chart(categories: &[(String, Vec<usize>)], segments: &[(String, String)], plot_h: f64) -> String {
    let (left, width, top) = (40.0, 640.0, 6.0);
    let height = top + plot_h + 24.0;
    let n = categories.len().max(1) as f64;
    let slot = (width - left) / n;
    let bar_w = (slot * 0.6).min(48.0);

    let mut svg = format!(
        r#"<svg viewBox="0 0 {width} {height}" width="100%" role="img" xmlns="http://www.w3.org/2000/svg">"#
    );
    // recessive gridlines at 0, 50, 100 %
    for p in [0.0, 0.5, 1.0] {
        let y = top + plot_h * (1.0 - p);
        svg += &format!(
            r#"<line class="grid" x1="{left}" y1="{y}" x2="{width}" y2="{y}"/><text class="lbl" x="{}" y="{}" text-anchor="end">{:.0}%</text>"#,
            left - 6.0,
            y + 4.0,
            p * 100.0
        );
    }
    for (i, (cat, counts)) in categories.iter().enumerate() {
        let total: usize = counts.iter().sum();
        let x = left + i as f64 * slot + (slot - bar_w) / 2.0;
        let mut y = top + plot_h;
        let tip: Vec<String> = segments
            .iter()
            .zip(counts)
            .filter(|(_, c)| **c > 0)
            .map(|((name, _), c)| format!("{name} {c} ({:.0}%)", pct(*c, total)))
            .collect();
        svg += &format!(
            r#"<g class="mark"><title>{}</title><rect class="hit" x="{:.1}" y="{top}" width="{slot:.1}" height="{plot_h}"/>"#,
            esc(&format!("{cat}: {} items. {}", total, tip.join(", "))),
            left + i as f64 * slot
        );
        let last = counts.iter().rposition(|c| *c > 0);
        for (k, c) in counts.iter().enumerate() {
            let h = if total == 0 { 0.0 } else { *c as f64 / total as f64 * plot_h };
            let gap = if Some(k) != last && h > 0.0 { 2.0 } else { 0.0 };
            svg += &format!(
                r#"<path fill="{}" d="{}"/>"#,
                segments[k].1,
                vbar_path(x, y - h + gap, bar_w, (h - gap).max(0.0), Some(k) == last)
            );
            // direct label inside the segment when there is room
            if h >= 18.0 {
                svg += &format!(
                    r#"<text class="inbar" style="fill:{}" x="{:.1}" y="{:.1}" text-anchor="middle">{:.0}%</text>"#,
                    crate::config::ink_on(&segments[k].1),
                    x + bar_w / 2.0,
                    y - h / 2.0 + 4.0,
                    pct(*c, total)
                );
            }
            y -= h;
        }
        svg += &format!(
            r#"<text class="lbl" x="{:.1}" y="{:.1}" text-anchor="middle">{}</text></g>"#,
            x + bar_w / 2.0,
            top + plot_h + 16.0,
            esc(cat)
        );
    }
    svg + "</svg>"
}

fn pct(c: usize, total: usize) -> f64 {
    if total == 0 { 0.0 } else { c as f64 * 100.0 / total as f64 }
}

/// A row of legend swatches with names.
fn legend_svg(items: &[(&str, &str)], x0: f64, y: f64) -> String {
    let mut s = String::new();
    let mut x = x0;
    for (name, class) in items {
        s += &format!(
            r#"<rect class="{class}" x="{x}" y="{}" width="10" height="10" rx="2"/><text class="lbl" x="{}" y="{}">{}</text>"#,
            y - 9.0,
            x + 14.0,
            y,
            esc(name)
        );
        x += 24.0 + name.chars().count() as f64 * 7.0;
    }
    s
}

// ---------- milestone 6: charts over time ----------

/// A "nice" gridline step (1, 2, 5 x 10^n) giving about `target` lines up to `max`.
pub fn nice_step(max: f64, target: f64) -> f64 {
    if max <= 0.0 {
        return 1.0;
    }
    let raw = max / target;
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let nice = if f <= 1.0 { 1.0 } else if f <= 2.0 { 2.0 } else if f <= 5.0 { 5.0 } else { 10.0 };
    (nice * mag).max(1.0)
}

/// Where each month starts along the x axis: (index, "Mar") with the year on January
/// and on the first label.
fn month_ticks(dates: &[chrono::NaiveDate]) -> Vec<(usize, String)> {
    use chrono::Datelike;
    let mut out = Vec::new();
    let mut last: Option<(i32, u32)> = None;
    for (i, d) in dates.iter().enumerate() {
        let ym = (d.year(), d.month());
        if last != Some(ym) {
            let name = d.format("%b").to_string();
            let label = if last.is_none() || d.month() == 1 { format!("{name} {}", d.year()) } else { name };
            out.push((i, label));
            last = Some(ym);
        }
    }
    out
}

/// Y gridlines with labels from 0 to `ymax`.
fn y_grid(left: f64, right: f64, top: f64, plot_h: f64, ymax: f64, step: f64) -> String {
    let mut s = String::new();
    let mut v = 0.0;
    while v <= ymax + 1e-9 {
        let y = top + plot_h * (1.0 - v / ymax);
        s += &format!(
            r#"<line class="grid" x1="{left}" y1="{y:.1}" x2="{right}" y2="{y:.1}"/><text class="lbl" x="{}" y="{:.1}" text-anchor="end">{v}</text>"#,
            left - 6.0,
            y + 4.0
        );
        v += step;
    }
    s
}

/// Thin vertical bars over time (one series), month labels below, the highest bar labelled.
/// The drawing is scaled to fit its card, so its width here should be near the
/// card's, or the text comes out tiny.
pub fn time_bars_sized(dates: &[chrono::NaiveDate], values: &[f64], class: &str, unit: &str, width: f64, height: f64) -> String {
    let (left, top) = (44.0, 24.0);
    let plot_w = width - left - 20.0;
    let plot_h = height - top - 26.0;
    let n = dates.len().max(1);
    let max = values.iter().copied().fold(0.0, f64::max);
    let step = nice_step(max, 3.0);
    let ymax = (max / step).ceil().max(1.0) * step;
    let slot = plot_w / n as f64;
    let bar_w = (slot - 2.0).clamp(1.0, 18.0);
    let peak = values.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).map(|(i, _)| i);

    let mut svg = format!(r#"<svg viewBox="0 0 {width} {height}" width="100%" role="img" xmlns="http://www.w3.org/2000/svg">"#);
    svg += &y_grid(left, left + plot_w, top, plot_h, ymax, step);
    let mut last_x = f64::NEG_INFINITY;
    for (i, label) in month_ticks(dates) {
        let lx = left + (i as f64 + 0.5) * slot;
        if lx - last_x < 60.0 {
            continue;
        }
        last_x = lx;
        svg += &format!(
            r#"<text class="lbl" x="{:.1}" y="{}" text-anchor="middle">{}</text>"#,
            lx,
            top + plot_h + 18.0,
            esc(&label)
        );
    }
    for (i, v) in values.iter().enumerate() {
        let h = v / ymax * plot_h;
        let bx = left + i as f64 * slot + (slot - bar_w) / 2.0;
        svg += &format!(
            r#"<g class="mark"><title>{}</title><rect class="hit" x="{:.1}" y="{top}" width="{slot:.1}" height="{plot_h}"/><path class="{class}" d="{}"/>"#,
            esc(&format!("Week ending {}: {v} {unit}", dates[i])),
            left + i as f64 * slot,
            vbar_path(bx, top + plot_h - h, bar_w, h, true)
        );
        if Some(i) == peak && *v > 0.0 {
            svg += &format!(
                r#"<text class="val" x="{:.1}" y="{:.1}" text-anchor="middle">{v}</text>"#,
                bx + bar_w / 2.0,
                top + plot_h - h - 5.0
            );
        }
        svg += "</g>";
    }
    svg + "</svg>"
}

pub struct GanttRow {
    pub label: String,
    /// Days from the item's first stage to the start of this one.
    pub offset: f64,
    pub days: f64,
    /// The bar's colour ("#rrggbb"): the stage's.
    pub fill: String,
    pub tip: String,
    pub note: String,
}

/// One bar per stage, placed along a shared day axis (a Gantt chart).
pub fn gantt_chart(rows: &[GanttRow]) -> String {
    let (label_w, note_w, width, row_h, bar_h, top) = (130.0, 150.0, 820.0, 30.0, 13.0, 8.0);
    let plot_w = width - label_w - note_w;
    let total = rows.iter().map(|r| r.offset + r.days).fold(0.0, f64::max).max(1.0);
    let step = nice_step(total, 6.0);
    let xmax = (total / step).ceil() * step;
    let height = top + rows.len() as f64 * row_h + 24.0;
    let x = |d: f64| label_w + d / xmax * plot_w;

    let mut svg = format!(r#"<svg viewBox="0 0 {width} {height}" width="100%" role="img" xmlns="http://www.w3.org/2000/svg">"#);
    let axis_y = top + rows.len() as f64 * row_h;
    let mut d = 0.0;
    while d <= xmax + 1e-9 {
        svg += &format!(
            r#"<line class="grid" x1="{:.1}" y1="{top}" x2="{:.1}" y2="{axis_y}"/><text class="lbl" x="{:.1}" y="{}" text-anchor="middle">{d} d</text>"#,
            x(d),
            x(d),
            x(d),
            axis_y + 16.0
        );
        d += step;
    }
    for (i, r) in rows.iter().enumerate() {
        let y = top + i as f64 * row_h;
        let w = (r.days / xmax * plot_w).max(if r.days == 0.0 { 2.0 } else { 0.0 });
        svg += &format!(
            r#"<g class="mark"><title>{}</title><rect class="hit" x="0" y="{y}" width="{width}" height="{row_h}"/><text class="lbl" x="{}" y="{}" text-anchor="end">{}</text><path fill="{}" d="{}"/><text class="val" x="{:.1}" y="{}">{}</text></g>"#,
            esc(&r.tip),
            label_w - 8.0,
            y + row_h / 2.0 + 4.0,
            esc(&r.label),
            r.fill,
            hbar_path(x(r.offset), y + (row_h - bar_h) / 2.0, w, bar_h, true),
            x(r.offset) + w + 6.0,
            y + row_h / 2.0 + 4.0,
            esc(&r.note)
        );
    }
    svg + "</svg>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_html() {
        assert_eq!(esc("<a & \"b\">"), "&lt;a &amp; &quot;b&quot;&gt;");
    }

    #[test]
    fn longest_bar_fills_the_plot_and_every_row_has_a_tooltip() {
        let rows = vec![
            Row { label: "A".into(), segs: vec![Seg { value: 10.0, class: "bar", tip: "10".into() }], note: "10".into() },
            Row { label: "B".into(), segs: vec![Seg { value: 5.0, class: "bar", tip: "5".into() }], note: "5".into() },
        ];
        let svg = hbar_chart(&rows, &[]);
        assert_eq!(svg.matches("<title>").count(), 2);
        // A's bar runs the full plot width (640 - 150 - 150 = 340): ends at x=490
        assert!(svg.contains("H486.0 Q490.0"));
        // B is half as long: ends at 150 + 170 = 320
        assert!(svg.contains("H316.0 Q320.0"));
    }

    #[test]
    fn stacked_columns_label_shares_that_add_to_100() {
        let svg = col100_chart(
            &[("L1".into(), vec![1, 1, 2])],
            &[("Not started".to_string(), "#c3c9d1".to_string()), ("In progress".into(), "#2f6fd0".into()), ("Done".into(), "#0e8f55".into())],
            200.0,
        );
        assert!(svg.contains(">25%<") && svg.contains(">50%<"));
        assert!(svg.contains("L1: 4 items"));
    }

    #[test]
    fn nice_steps_are_1_2_5_times_ten() {
        assert_eq!(nice_step(300.0, 4.0), 100.0);
        assert_eq!(nice_step(45.0, 4.0), 20.0);
        assert_eq!(nice_step(7.0, 3.0), 5.0);
        assert_eq!(nice_step(0.0, 4.0), 1.0);
    }

    #[test]
    fn zero_values_draw_nothing() {
        assert_eq!(hbar_path(0.0, 0.0, 0.0, 10.0, true), "");
        assert_eq!(vbar_path(0.0, 0.0, 10.0, 0.0, true), "");
    }
}
