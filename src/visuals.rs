// Milestone 17: the visuals of the studio's chart shelf, each drawn for the exact
// size of the card it sits in, so its text is always readable and no space is lost.
//
// The page has a few places, each with a menu of these; the studio's frame request
// names the ones on screen with their sizes ("_v=curve:380x170,heat:380x170") and
// gets only those back. Power BI equivalent: the visuals pane and a visual's type.
//
//   curve    items started and done over time, with where the pace leads (a burn-up)
//   weeks    items done in each week (throughput)
//   spread   how long items stay in each stage: usual, middle half, 9 in 10
//   heat     stages against the breakdown column, darker where more items are
//   issues   issues open at the end of each week (the backlog)
//   items    the items in the filter, as a table

use std::collections::{HashMap, HashSet};

use chrono::{Duration, NaiveDate};

use crate::analysis::Analysis;
use crate::chart::{self, esc};
use crate::config::Config;
use crate::filter::{self, Filter};
use crate::web::{label, url_encode};

pub struct Visual {
    /// One line under the title: what it says, or how to read it.
    pub note: String,
    pub html: String,
}

/// The visuals this project can show: (key, name).
pub fn list(cfg: &Config) -> Vec<(&'static str, String)> {
    let mut v = vec![("curve", "Progress over time".to_string()), ("weeks", format!("{} per week", cfg.stages.done)), ("spread", "Days in each stage".to_string())];
    if let Some(c) = cfg.breakdown_column() {
        v.push(("heat", format!("Stages by {}", label(c).to_lowercase())));
    }
    if cfg.has_issues() {
        v.push(("issues", "Open issues over time".into()));
    }
    v.push(("items", "All items".into()));
    v
}

/// "curve:380x170,heat:400x200" → the visuals asked for, with sizes that make sense.
pub fn asked(v: &str) -> Vec<(String, f64, f64)> {
    v.split(',')
        .filter_map(|p| {
            let (key, size) = p.split_once(':')?;
            let (w, h) = size.split_once('x')?;
            Some((key.to_string(), w.parse::<f64>().ok()?.clamp(200.0, 2400.0), h.parse::<f64>().ok()?.clamp(90.0, 1400.0)))
        })
        .take(8)
        .collect()
}

/// Draw one visual for a card `w` by `h` pixels.
pub fn draw(cfg: &Config, a: &Analysis, filters: &[Filter], on: NaiveDate, key: &str, w: f64, h: f64) -> Option<Visual> {
    match key {
        "curve" => Some(curve(cfg, a, on, w, h)),
        "weeks" => Some(weeks(cfg, a, w, h)),
        "spread" => Some(spread(cfg, a, w, h)),
        "heat" => heat(cfg, a, filters),
        "issues" => backlog(cfg, a, on, w, h),
        "items" => Some(items(cfg, a)),
        _ => None,
    }
}

fn nice_day(d: NaiveDate) -> String {
    d.format("%-d %b %Y").to_string()
}

/// When everything would be done at the pace of the last four weeks. None when
/// there is too little history, fewer than five items were done lately, or it is
/// years away: a guess would then say more than the data does.
pub fn forecast(weeks: &[crate::timeline::Week], total: usize, on: NaiveDate) -> Option<NaiveDate> {
    let now = weeks.last()?.done;
    let before = weeks.iter().rev().find(|w| w.end <= on - Duration::days(28))?;
    let days = (on - before.end).num_days() as f64;
    let lately = now.checked_sub(before.done)?;
    let rate = lately as f64 / days;
    let left = total.checked_sub(now)? as f64;
    if lately < 5 || left == 0.0 || left / rate > 730.0 {
        return None;
    }
    Some(on + Duration::days((left / rate).ceil() as i64))
}

/// The burn-up: started and done, the gap between them being what is in progress,
/// and a dashed line to where the pace leads.
fn curve(cfg: &Config, a: &Analysis, on: NaiveDate, w: f64, h: f64) -> Visual {
    let total = a.summary.total;
    let ahead = forecast(&a.weeks, total, on);
    let done = a.summary.done;
    let note = match ahead {
        _ if done == total => format!("All {total} are {}", cfg.stages.done),
        Some(d) => format!("At the pace of the last 4 weeks, all {} around {}", cfg.stages.done, nice_day(d)),
        None => "Items started and done by the end of each week".into(),
    };
    if a.weeks.is_empty() {
        return Visual { note, html: "<p class=\"cs\">No dated events yet.</p>".into() };
    }
    let (left, right, top, bottom) = (34.0, if ahead.is_some() { 40.0 } else { 78.0 }, 20.0, 22.0);
    let (pw, ph) = (w - left - right, h - top - bottom);
    let first = a.weeks[0].end - Duration::days(7);
    // the line ends on the day shown, not on the Sunday after it
    let day = |i: usize| a.weeks[i].end.min(on);
    let last = ahead.unwrap_or(on).max(on);
    let span = (last - first).num_days().max(1) as f64;
    let x = |d: NaiveDate| left + (d - first).num_days() as f64 / span * pw;
    let step = chart::nice_step(total as f64, (ph / 34.0).clamp(2.0, 6.0));
    let ymax = (total as f64 / step).ceil().max(1.0) * step;
    let y = |v: f64| top + ph * (1.0 - v / ymax);

    let mut s = format!("<svg viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" aria-label=\"Items started and done over time\">");
    let mut v = 0.0;
    while v <= ymax + 1e-9 {
        s += &format!("<line class=\"grid\" x1=\"{left}\" x2=\"{}\" y1=\"{1:.1}\" y2=\"{1:.1}\"/><text class=\"lbl\" x=\"{2}\" y=\"{3:.1}\" text-anchor=\"end\">{v}</text>", left + pw, y(v), left - 6.0, y(v) + 4.0);
        v += step;
    }
    s += &month_labels(first, last, &x, h - 6.0, w - 24.0);
    let line = |get: &dyn Fn(usize) -> usize| -> Vec<(f64, f64)> { (0..a.weeks.len()).map(|i| (x(day(i)), y(get(i) as f64))).collect() };
    let (st, dn) = (line(&|i| a.weeks[i].started), line(&|i| a.weeks[i].done));
    let pts = |p: &[(f64, f64)]| p.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect::<Vec<_>>().join(" ");
    let mut band = st.clone();
    band.extend(dn.iter().rev());
    s += &format!("<polygon class=\"band\" points=\"{}\"/><polyline class=\"ln s-start\" points=\"{}\"/><polyline class=\"ln s-done\" points=\"{}\"/>", pts(&band), pts(&st), pts(&dn));
    let (sx, sy) = *st.last().unwrap_or(&(0.0, 0.0));
    let (dx, dy) = *dn.last().unwrap_or(&(0.0, 0.0));
    if let Some(d) = ahead {
        s += &format!("<line class=\"ln s-done ahead\" x1=\"{dx:.1}\" y1=\"{dy:.1}\" x2=\"{0:.1}\" y2=\"{1:.1}\"/><circle class=\"end\" cx=\"{0:.1}\" cy=\"{1:.1}\" r=\"4\"/>", x(d), y(total as f64));
    }
    // names at the line ends, kept apart
    let started = a.weeks.last().map(|w| w.started).unwrap_or(0);
    let (ly, my) = if dy - sy < 15.0 { (sy.min(dy - 15.0).max(top + 4.0), sy.min(dy - 15.0).max(top + 4.0) + 15.0) } else { (sy, dy) };
    let at = if ahead.is_some() { left + pw } else { sx.max(dx) } + 8.0;
    if ahead.is_some() {
        s += &format!("<text class=\"val\" x=\"{at:.1}\" y=\"{:.1}\">{total}</text>", y(total as f64) + 4.0);
        // left of the line's end, or right of it when the axis is too near
        let (tx, ty, anchor) = if sx - left > 90.0 { (sx - 6.0, sy - 7.0, "end") } else { (sx + 7.0, sy + 3.0, "start") };
        s += &format!("<text class=\"lbl\" x=\"{tx:.1}\" y=\"{ty:.1}\" text-anchor=\"{anchor}\">Started {started}</text><text class=\"val\" x=\"{:.1}\" y=\"{:.1}\">Done {done}</text>", dx + 6.0, dy + 14.0);
    } else {
        s += &format!("<text class=\"lbl\" x=\"{at:.1}\" y=\"{:.1}\">Started {started}</text><text class=\"val\" x=\"{at:.1}\" y=\"{:.1}\">Done {done}</text>", ly + 4.0, my + 4.0);
    }
    for i in 0..a.weeks.len() {
        let k = &a.weeks[i];
        let from = if i == 0 { left } else { (x(day(i - 1)) + x(day(i))) / 2.0 };
        let to = if i + 1 == a.weeks.len() { x(day(i)) } else { (x(day(i)) + x(day(i + 1))) / 2.0 };
        let (cx, cs, cd, floor, wide) = (x(day(i)), y(k.started as f64), y(k.done as f64), top + ph, (to - from).max(1.0));
        s += &format!(
            "<g class=\"xh\"><title>{} · started {}, done {}, in progress {}</title><rect class=\"hit\" x=\"{from:.1}\" y=\"{top}\" width=\"{wide:.1}\" height=\"{ph}\"/>\
             <line class=\"cross\" x1=\"{cx:.1}\" x2=\"{cx:.1}\" y1=\"{top}\" y2=\"{floor}\"/><circle class=\"dot s-start\" cx=\"{cx:.1}\" cy=\"{cs:.1}\" r=\"4\"/><circle class=\"dot s-done\" cx=\"{cx:.1}\" cy=\"{cd:.1}\" r=\"4\"/></g>",
            nice_day(day(i)),
            k.started,
            k.done,
            k.started - k.done.min(k.started),
        );
    }
    Visual { note, html: s + "</svg>" }
}

/// Month names along a date axis, as many as fit; the year on the first and on January.
fn month_labels(first: NaiveDate, last: NaiveDate, x: &dyn Fn(NaiveDate) -> f64, y: f64, max_x: f64) -> String {
    use chrono::Datelike;
    let mut s = String::new();
    let mut prev = f64::NEG_INFINITY;
    let mut m = first.with_day(1).unwrap_or(first);
    let mut named = false;
    while m <= last {
        let at = x(m.max(first));
        if at - prev >= 58.0 && at <= max_x {
            let t = if !named || m.month() == 1 { m.format("%b %Y").to_string() } else { m.format("%b").to_string() };
            s += &format!("<text class=\"lbl\" x=\"{at:.1}\" y=\"{y:.1}\">{t}</text>");
            (prev, named) = (at + if t.len() > 3 { 28.0 } else { 0.0 }, true);
        }
        m = (m + Duration::days(32)).with_day(1).unwrap_or(last + Duration::days(1));
    }
    s
}

fn weeks(cfg: &Config, a: &Analysis, w: f64, h: f64) -> Visual {
    let dates: Vec<NaiveDate> = a.weeks.iter().map(|k| k.end).collect();
    let v: Vec<f64> = a.weeks.iter().map(|k| k.done_in_week as f64).collect();
    let recent: Vec<f64> = v.iter().rev().take(4).copied().collect();
    let note = if recent.is_empty() { String::new() } else { format!("Last 4 weeks: {:.1} a week on average", recent.iter().sum::<f64>() / recent.len() as f64) };
    Visual { note, html: chart::time_bars_sized(&dates, &v, "bar", &format!("items {}", cfg.stages.done), w, h) }
}

/// The value a share `q` of the sorted numbers stays below.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let p = q * (sorted.len() - 1) as f64;
    let (i, f) = (p.floor() as usize, p.fract());
    sorted[i] + (sorted[(i + 1).min(sorted.len() - 1)] - sorted[i]) * f
}

/// How long items stayed in each stage. An average hides the few that waited a
/// month; here the bar holds the middle half and the thin line 9 in 10 of them.
fn spread(cfg: &Config, a: &Analysis, w: f64, h: f64) -> Visual {
    let mut rows: Vec<(&str, Vec<f64>)> = Vec::new();
    let mut days: Vec<Vec<f64>> = vec![vec![]; cfg.stages.order.len()];
    for m in crate::kpi::moves(&a.reached) {
        days[m.from - 1].push(m.days() as f64);
    }
    for (st, mut v) in cfg.stages.order.iter().zip(days) {
        v.sort_by(f64::total_cmp);
        if !v.is_empty() {
            rows.push((st, v));
        }
    }
    if rows.is_empty() {
        return Visual { note: String::new(), html: "<p class=\"cs\">Nothing has moved on from a stage yet.</p>".into() };
    }
    let slow = rows.iter().enumerate().max_by(|a, b| quantile(&a.1 .1, 0.5).total_cmp(&quantile(&b.1 .1, 0.5)).then(b.0.cmp(&a.0))).map(|(i, _)| i).unwrap_or(0);
    let usual = |i: usize| quantile(&rows[i].1, 0.5).round();
    // one stage stands out only when no other takes as long
    let stands_out = rows.len() > 1 && (0..rows.len()).all(|i| i == slow || usual(i) < usual(slow));
    let note = if !stands_out { format!("Usually up to {:.0} days in a stage. Bars: the middle half of the items", usual(slow)) } else { format!("Longest: {}, usually {:.0} days. Bars: the middle half of the items", rows[slow].0, usual(slow)) };
    let longest = rows.iter().map(|r| r.0.chars().count()).max().unwrap_or(0) as f64;
    let left = (longest * 6.6 + 10.0).clamp(50.0, (w * 0.36).max(80.0));
    let (right, bottom) = (44.0, 20.0);
    let pw = w - left - right;
    let rh = ((h - bottom) / rows.len() as f64).min(54.0);
    let max = rows.iter().map(|r| quantile(&r.1, 0.95)).fold(1.0, f64::max);
    let step = chart::nice_step(max, (pw / 70.0).clamp(2.0, 8.0));
    let xmax = (max / step).ceil() * step;
    let x = |v: f64| left + v / xmax * pw;
    let floor = rh * rows.len() as f64;
    let mut s = format!("<svg viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" aria-label=\"Days items stay in each stage\">");
    let mut v = 0.0;
    while v <= xmax + 1e-9 {
        s += &format!("<line class=\"grid\" x1=\"{0:.1}\" x2=\"{0:.1}\" y1=\"0\" y2=\"{floor:.1}\"/><text class=\"lbl\" x=\"{0:.1}\" y=\"{1:.1}\" text-anchor=\"middle\">{v}{2}</text>", x(v), floor + 15.0, if v == 0.0 { " days" } else { "" });
        v += step;
    }
    let fits = ((left - 10.0) / 6.6) as usize;
    for (i, (name, v)) in rows.iter().enumerate() {
        let (lo, q1, m, q3, hi) = (quantile(v, 0.05), quantile(v, 0.25), quantile(v, 0.5), quantile(v, 0.75), quantile(v, 0.95));
        let mid = rh * (i as f64 + 0.5);
        let bh = (rh * 0.46).clamp(6.0, 14.0);
        let short: String = if name.chars().count() > fits { name.chars().take(fits.saturating_sub(1)).collect::<String>() + "…" } else { name.to_string() };
        s += &format!(
            "<g class=\"mark\"><title>{}: usually {m:.0} days; the middle half {q1:.0} to {q3:.0}, 9 in 10 {lo:.0} to {hi:.0} ({} moves)</title><rect class=\"hit\" x=\"0\" y=\"{:.1}\" width=\"{w}\" height=\"{rh:.1}\"/>\
             <text class=\"lbl\" x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\">{}</text><line class=\"whisk\" x1=\"{:.1}\" x2=\"{:.1}\" y1=\"{mid:.1}\" y2=\"{mid:.1}\"/>\
             <rect fill=\"{}\" x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{bh:.1}\" rx=\"3\"/><line class=\"med\" x1=\"{x5:.1}\" x2=\"{x5:.1}\" y1=\"{:.1}\" y2=\"{:.1}\"/><text class=\"val{bold}\" x=\"{:.1}\" y=\"{:.1}\">{m:.0} d</text></g>",
            esc(name),
            v.len(),
            mid - rh / 2.0,
            left - 8.0,
            mid + 4.0,
            esc(&short),
            x(lo),
            x(hi),
            cfg.stage_colour(name),
            x(q1),
            mid - bh / 2.0,
            (x(q3) - x(q1)).max(3.0),
            mid - bh / 2.0 - 2.0,
            mid + bh / 2.0 + 2.0,
            w - right + 8.0,
            mid + 4.0,
            x5 = x(m),
            bold = if i == slow && stands_out { " bold" } else { "" },
        );
    }
    Visual { note, html: s + "</svg>" }
}

/// Stages down, the breakdown's values across; each column adds up to its items, and
/// a cell is darker the bigger its share of them. A click shows those items.
fn heat(cfg: &Config, a: &Analysis, filters: &[Filter]) -> Option<Visual> {
    const MOST: usize = 14;
    let col = cfg.breakdown_column()?;
    // every value stays, as in the progress bars: the chosen ones are marked instead
    let others: Vec<Filter> = filters.iter().filter(|f| f.column != col).cloned().collect();
    let chosen: HashSet<&String> = filters.iter().filter(|f| f.column == col).flat_map(|f| &f.values).collect();
    let t = filter::apply_shared(&a.items_all, &others).ok()?;
    let (c, st) = (t.col(col).ok()?, t.col("current_stage").ok()?);
    let values = filter::distinct_values(&t, col).ok()?;
    let mut stages = vec![cfg.stages.not_started.clone()];
    stages.extend(cfg.stages.order.iter().cloned());
    let shown = &values[..values.len().min(MOST)];
    let mut at: HashMap<(&str, &str), usize> = HashMap::new();
    for r in &t.rows {
        *at.entry((&r[c], &r[st])).or_default() += 1;
    }
    let mut h = String::from("<div class=\"scroll\"><table class=\"heat\"><thead><tr><th></th>");
    for (v, n) in shown {
        h += &format!("<th class=\"{}\" title=\"{1}: {n} items\">{1}</th>", if chosen.contains(v) { "on" } else { "" }, esc(v));
    }
    h += "</tr></thead><tbody>";
    for s in &stages {
        h += &format!("<tr><th title=\"{0}\"><i style=\"background:{1}\"></i>{0}</th>", esc(s), cfg.stage_colour(s));
        for (v, total) in shown {
            let n = at.get(&(v.as_str(), s.as_str())).copied().unwrap_or(0);
            let share = n as f64 / (*total).max(1) as f64;
            let class = if n == 0 { 0 } else { 1 + ((share * 5.0) as usize).min(4) };
            h += &format!(
                "<td><button type=\"button\"{} class=\"hc h{class}\" data-stage=\"{}\" data-col=\"{}\" data-val=\"{}\" title=\"{} at {}: {n} of {total} ({:.0}%)\">{}</button></td>",
                if n == 0 { " disabled" } else { "" },
                esc(s),
                esc(col),
                esc(v),
                esc(v),
                esc(s),
                share * 100.0,
                if n == 0 { "·".into() } else { n.to_string() }
            );
        }
        h += "</tr>";
    }
    let note = if values.len() > MOST { format!("Items now; the first {MOST} of {}", values.len()) } else { "Items now; darker is a bigger share of the column".into() };
    Some(Visual { note, html: h + "</tbody></table></div>" })
}

/// How many issues were open at the end of each week.
fn backlog(cfg: &Config, a: &Analysis, on: NaiveDate, w: f64, h: f64) -> Option<Visual> {
    let (dates, open) = open_by_week(cfg, a, on)?;
    let peak = open.iter().copied().fold(0.0, f64::max);
    Some(Visual { note: format!("{} open now; {peak} at most", open.last().unwrap_or(&0.0)), html: chart::time_bars_sized(&dates, &open, "open", "issues open", w, h) })
}

pub fn open_by_week(cfg: &Config, a: &Analysis, on: NaiveDate) -> Option<(Vec<NaiveDate>, Vec<f64>)> {
    let ic = cfg.issues.as_ref()?;
    let all = cfg.read_issues().ok().flatten()?;
    let id = a.items_current.col(&cfg.columns.item_id).ok()?;
    let ids: HashSet<String> = a.items_current.rows.iter().map(|r| r[id].clone()).collect();
    let t = filter::keep_ids(&all, &cfg.columns.item_id, &ids).ok()?;
    let (o, c) = (t.col(&ic.opened).ok()?, t.col(&ic.closed).ok()?);
    let day = |v: &str| crate::kpi::parse_date(v.trim());
    let spans: Vec<(NaiveDate, Option<NaiveDate>)> = t.rows.iter().filter_map(|r| Some((day(&r[o])?, day(&r[c])))).collect();
    let dates: Vec<NaiveDate> = a.weeks.iter().map(|k| k.end.min(on)).collect();
    let open = dates.iter().map(|d| spans.iter().filter(|(from, to)| from <= d && to.is_none_or(|t| t > *d)).count() as f64).collect();
    (!dates.is_empty()).then_some((dates, open))
}

/// The items in the filter. A click on a row selects its element in the model.
fn items(cfg: &Config, a: &Analysis) -> Visual {
    const MOST: usize = 300;
    let t = &a.items_current;
    let mut cols = vec![cfg.columns.item_id.clone()];
    cols.extend(cfg.columns.filters.iter().cloned());
    cols.extend(["current_stage".to_string(), "current_stage_date".to_string()]);
    let idx: Vec<usize> = cols.iter().filter_map(|c| t.col(c).ok()).collect();
    let mut h = String::from("<div class=\"scroll\"><table class=\"its\"><thead><tr>");
    for &c in &idx {
        h += &format!("<th>{}</th>", esc(&label(t.headers[c].trim_start_matches("current_"))));
    }
    h += "</tr></thead><tbody>";
    let stage = t.col("current_stage").ok();
    for r in t.rows.iter().take(MOST) {
        h += &format!("<tr data-item=\"{}\" data-at=\"{}\">", esc(&r[idx[0]]), stage.map(|s| esc(&r[s])).unwrap_or_default());
        let dot = stage.map(|s| cfg.stage_colour(&r[s])).unwrap_or_default();
        for (k, &c) in idx.iter().enumerate() {
            h += &if k == 0 { format!("<td><a href=\"/item?id={}\">{}</a></td>", url_encode(&r[c]), esc(&r[c])) } else if Some(c) == stage { format!("<td><i class=\"dot2\" style=\"background:{dot}\"></i>{}</td>", esc(&r[c])) } else { format!("<td>{}</td>", esc(&r[c])) };
        }
        h += "</tr>";
    }
    let note = if t.rows.len() > MOST { format!("The first {MOST} of {}; filter to see the others", t.rows.len()) } else { format!("{} items", t.rows.len()) };
    Visual { note, html: h + "</tbody></table></div>" }
}

/// Milestone 18: the stage strip, one coloured tile per stage in order: the project's
/// colour key and its main filter at once. Each tile holds two counts, and the page
/// shows one kind at a time: how many items are at the stage now, and how many got at
/// least that far ("reached").
pub fn stage_strip(cfg: &Config, a: &Analysis) -> String {
    let total = a.counts.iter().map(|c| c.1).sum::<usize>().max(1);
    let share = |n: usize| if n > 0 && n * 200 < total { "&lt;1%".to_string() } else { format!("{:.0}%", n as f64 * 100.0 / total as f64) };
    let mut s = String::new();
    for (k, (stage, colour)) in cfg.stage_colours().iter().enumerate() {
        let now = a.counts.iter().find(|c| &c.0 == stage).map(|c| c.1).unwrap_or(0);
        let far: usize = cfg.stages.order.iter().skip(k.max(1) - 1).map(|o| a.counts.iter().find(|c| &c.0 == o).map(|c| c.1).unwrap_or(0)).sum();
        s += &format!(
            "<button type=\"button\" class=\"tile st{first}\" data-stage=\"{0}\" data-n=\"{k}\" style=\"--c:{colour};--i:{ink}\" title=\"{0}: {now} are here now{more}\">\
             <span class=\"tn\">{0}</span><b class=\"now\">{now}</b><b class=\"far\">{far}</b><span class=\"now\">{1}</span><span class=\"far\">{2}</span></button>",
            esc(stage),
            share(now),
            share(far),
            first = if k == 0 { " zero" } else { "" },
            ink = crate::config::ink_on(colour),
            more = if k == 0 { String::new() } else { format!("; {far} got this far or further") },
        );
    }
    s
}

/// What to look at first: the items that have not moved for too long, longest first.
pub fn attention(cfg: &Config, a: &Analysis) -> String {
    let mut h = format!("<h2>Not moving <span class=\"cs\">{}</span></h2>", if a.stuck.is_empty() { String::new() } else { "days".into() });
    if a.stuck.is_empty() {
        return h + &format!("<p class=\"age rep\">Nothing has waited more than {} days</p>", cfg.kpi.stuck_after_days);
    }
    h += "<ul class=\"att\">";
    for s in a.stuck.iter().take(40) {
        h += &format!(
            "<li><a href=\"/item?id={}\" data-item=\"{1}\" title=\"At {2} since {3}\"><b>{1}</b><span class=\"cs\"><i class=\"dot2\" style=\"background:{5}\"></i>{2}</span><span>{4}</span></a></li>",
            url_encode(&s.item_id),
            esc(&s.item_id),
            esc(&s.stage),
            s.since,
            s.days,
            cfg.stage_colour(&s.stage),
        );
    }
    h + "</ul>"
}

/// The breakdown, for a report page with room for more.
pub fn heat_card(cfg: &Config, a: &Analysis, filters: &[Filter]) -> Option<String> {
    let v = heat(cfg, a, filters)?;
    let name = analysis_name(cfg);
    // on a report page the cells are plain numbers: nothing there reacts to a click
    let html = v.html.replace("<button type=\"button\" disabled", "<span").replace("<button type=\"button\"", "<span").replace("</button>", "</span>");
    Some(format!("<section class=\"card\"><h2>{}</h2><p class=\"cs\">{}</p>{html}</section>", esc(&name), esc(&v.note)))
}

fn analysis_name(cfg: &Config) -> String {
    list(cfg).into_iter().find(|v| v.0 == "heat").map(|v| v.1).unwrap_or_default()
}

/// A visual as a card of a report page.
pub fn card(cfg: &Config, a: &Analysis, filters: &[Filter], key: &str, w: f64, h: f64) -> String {
    let Some(v) = draw(cfg, a, filters, a.as_of, key, w, h) else { return String::new() };
    let name = list(cfg).into_iter().find(|x| x.0 == key).map(|x| x.1).unwrap_or_default();
    format!("<section class=\"card vis\"><h2>{}</h2><p class=\"cs\">{}</p>{}</section>", esc(&name), esc(&v.note), v.html)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis;
    use crate::timeline::Week;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn the_forecast_follows_the_last_four_weeks_and_says_nothing_without_a_pace() {
        let weeks = |done: &[usize]| -> Vec<Week> {
            done.iter().enumerate().map(|(i, n)| Week { end: d("2026-11-01") + Duration::days(7 * i as i64), started: 50, done: *n, done_in_week: 0 }).collect()
        };
        // 28 items in the last 28 days: one a day, so 10 more take 10 days
        let w = weeks(&[0, 2, 9, 16, 23, 30]);
        assert_eq!(forecast(&w, 40, d("2026-12-06")), Some(d("2026-12-16")));
        assert_eq!(forecast(&w, 30, d("2026-12-06")), None, "all done");
        assert_eq!(forecast(&weeks(&[5, 5, 5, 5, 5, 5]), 40, d("2026-12-06")), None, "nothing done lately");
        assert_eq!(forecast(&weeks(&[1, 3]), 40, d("2026-11-08")), None, "too little history");
        assert_eq!(forecast(&weeks(&[0, 0, 0, 0, 0, 1]), 400, d("2026-12-06")), None, "decades away");
    }

    #[test]
    fn quantiles_lie_between_the_numbers() {
        let v = [1.0, 2.0, 3.0, 4.0];
        assert_eq!((quantile(&v, 0.0), quantile(&v, 0.5), quantile(&v, 1.0)), (1.0, 2.5, 4.0));
        assert_eq!((quantile(&[7.0], 0.95), quantile(&[], 0.5)), (7.0, 0.0));
    }

    #[test]
    fn asked_sizes_are_kept_within_reason() {
        assert_eq!(asked("curve:380x170,heat:99999x5"), [("curve".to_string(), 380.0, 170.0), ("heat".to_string(), 2400.0, 90.0)]);
        assert!(asked("").is_empty() && asked("curve,x:1,y:axb").is_empty());
        assert_eq!(asked(&vec!["curve:300x200"; 50].join(",")).len(), 8);
    }

    #[test]
    fn each_visual_is_drawn_from_a_small_project() {
        let dir = std::env::temp_dir().join(format!("stageflow-visuals-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("i.csv"), "id,zone\n1,<A>\n2,<A>\n3,B\n").unwrap();
        std::fs::write(dir.join("e.csv"), "id,stage,date\n1,Received,2026-03-02\n1,Picked,2026-03-06\n1,Shipped,2026-03-20\n2,Received,2026-03-03\n2,Picked,2026-03-23\n").unwrap();
        let mut cfg = crate::config::test_config();
        cfg.files.as_mut().unwrap().items = dir.join("i.csv");
        cfg.files.as_mut().unwrap().events = dir.join("e.csv");
        cfg.kpi.as_of = Some(d("2026-04-30"));
        cfg.kpi.stuck_after_days = 14;
        let a = analysis::run(&cfg, &[]).unwrap();
        let v = |k: &str| draw(&cfg, &a, &[], a.as_of, k, 380.0, 170.0).unwrap();
        for (key, _) in list(&cfg) {
            let v = v(key);
            assert!(!v.html.contains("<A>") && !v.html.contains("NaN") && !v.html.contains("inf"), "{key}: {}", v.html);
        }
        assert!(v("spread").note.starts_with("Longest: Picked, usually 14 days"), "{}", v("spread").note);
        assert!(v("heat").html.contains("&lt;A&gt; at Shipped: 1 of 2 (50%)"), "{}", v("heat").html);
        assert_eq!(v("items").html.matches("data-item").count(), 3);
        assert!(attention(&cfg, &a).contains("data-item=\"2\""), "{}", attention(&cfg, &a));
        let strip = stage_strip(&cfg, &a);
        assert_eq!(strip.matches("data-stage").count(), 4);
        assert!(strip.contains("Picked: 1 are here now; 2 got this far or further"), "{strip}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
