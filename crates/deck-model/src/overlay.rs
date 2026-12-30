//! What a chart says on top of its bars and lines: the order of its categories, target lines and
//! growth arrows, all worked out from its data so they follow it.

use crate::fit::{self, Type};
use crate::layout::ChartScene;
use crate::model::{ChartKind, Growth, Rect, Sort};
use crate::numbers::NumberFormat;

/// Whether each category holds one bar made of every series.
pub fn stacked(kind: ChartKind) -> bool {
    use ChartKind::*;
    matches!(kind, StackedColumn | StackedBar | PercentColumn | PercentBar)
}

/// Whether the values are drawn as shares of their category.
pub fn percent(kind: ChartKind) -> bool {
    matches!(kind, ChartKind::PercentColumn | ChartKind::PercentBar)
}

/// Whether the kind has a value axis a target line can stand on.
pub fn takes_targets(kind: ChartKind) -> bool {
    use ChartKind::*;
    !matches!(kind, Pie | Doughnut | Waterfall | Funnel | Scatter | Bubble)
}

/// Whether the kind has bars or points a growth arrow can join.
pub fn takes_growth(kind: ChartKind) -> bool {
    takes_targets(kind) && !percent(kind)
}

/// Put the categories in the order the chart asks for. Categories without a value come last.
pub fn sort(chart: &mut ChartScene) {
    use ChartKind::*;
    let kind = chart.spec.chart;
    let Some(order) = chart.spec.sort else { return };
    if matches!(kind, Line | Area | Waterfall | Scatter | Bubble) {
        return;
    }
    let by: Vec<Option<f64>> = (0..chart.categories.len())
        .map(|c| match percent(kind) {
            // By the share of the first series, which starts at the axis.
            true => {
                let whole: f64 =
                    chart.series.iter().filter_map(|s| s.values[c]).map(f64::abs).sum();
                chart.series.first()?.values[c].filter(|_| whole > 0.0).map(|v| v / whole)
            }
            false => value(chart, None, c),
        })
        .collect();
    let mut rows: Vec<usize> = (0..by.len()).collect();
    rows.sort_by(|a, b| match (by[*a], by[*b]) {
        (Some(a), Some(b)) if order == Sort::Ascending => a.total_cmp(&b),
        (Some(a), Some(b)) => b.total_cmp(&a),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    chart.categories = rows.iter().map(|r| chart.categories[*r].clone()).collect();
    for series in &mut chart.series {
        series.values = rows.iter().map(|r| series.values[*r]).collect();
    }
}

/// The value of a category: of one series, or by default the whole of a stacked bar and the first
/// series of any other chart.
fn value(chart: &ChartScene, series: Option<usize>, category: usize) -> Option<f64> {
    if series.is_none() && stacked(chart.spec.chart) {
        let parts: Vec<f64> =
            chart.series.iter().filter_map(|s| s.values.get(category).copied().flatten()).collect();
        return (!parts.is_empty()).then(|| parts.iter().sum());
    }
    chart.series.get(series.unwrap_or(0))?.values.get(category).copied().flatten()
}

/// A growth arrow with its ends found in the data.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrow {
    pub from: usize,
    pub to: usize,
    /// The one series it compares; `None` for the whole of a stacked bar.
    pub series: Option<usize>,
    /// What it says: the words given for it, or the change.
    pub text: String,
}

/// The change between two values, such as `+28%`; the difference itself when there is no
/// percentage to give, because one of them is not above zero.
fn change(from: f64, to: f64, numbers: &NumberFormat) -> String {
    let signed = |v: f64, text: String| {
        if v > 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
            format!("+{text}")
        } else {
            text
        }
    };
    if from <= 0.0 || to < 0.0 {
        return signed(to - from, numbers.label(to - from));
    }
    let share = (to / from - 1.0) * 100.0;
    // A small change keeps one decimal, unless there is nothing in it.
    let decimals = usize::from(share.abs() < 9.95 && (share - share.round()).abs() >= 0.05);
    let format = NumberFormat { suffix: "%".into(), decimals, ..NumberFormat::default() };
    signed(share, format.text(share))
}

/// The number a typed label gives as a percentage, with its decimals: 28 for `+28% since Q1`.
/// `None` for one that measures something else, such as growth per year.
fn typed_share(label: &str) -> Option<(f64, usize)> {
    let lower = label.to_lowercase();
    if ["cagr", "year", "annual", "p.a", "month", "quarter", "week"]
        .iter()
        .any(|w| lower.contains(w))
        || label.matches('%').count() != 1
    {
        return None;
    }
    let before = label[..label.find('%')?].trim_end().replace(',', "");
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
        .last()
        .map(|(i, _)| i)?;
    let digits = &before[start..];
    let v: f64 = digits.parse().ok()?;
    let down = before[..start].trim_end().ends_with(['-', '−', '–'])
        || ["down", "fell", "less", "lower", "fewer"].iter().any(|w| lower.contains(w));
    let decimals = digits.split_once('.').map_or(0, |(_, d)| d.len());
    Some((if down { -v } else { v }, decimals))
}

/// The ends of an arrow in the data, or what is wrong with it.
fn ends(chart: &ChartScene, growth: &Growth) -> Result<(Arrow, f64, f64), String> {
    let Growth { from, to, series, label } = growth;
    let find =
        |name: &str| {
            chart.categories.iter().position(|c| c == name).ok_or_else(|| {
                format!("a growth arrow points at `{name}`, which is not in the data")
            })
        };
    let (a, b) = (find(from)?, find(to)?);
    if a == b {
        return Err(format!("a growth arrow goes from `{from}` to itself"));
    }
    let series =
        match series {
            None => (!stacked(chart.spec.chart)).then_some(0),
            Some(name) => {
                Some(chart.series.iter().position(|s| s.name == *name).ok_or_else(|| {
                    format!("a growth arrow follows `{name}`, which is not a series")
                })?)
            }
        };
    let at = |c: usize, name: &str| {
        value(chart, series, c)
            .ok_or_else(|| format!("a growth arrow points at `{name}`, which has no number"))
    };
    let (v, w) = (at(a, from)?, at(b, to)?);
    let text = match label.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => label.to_string(),
        // Among several series, the change says whose it is.
        None => match series.filter(|_| chart.series.len() > 1) {
            Some(s) => {
                format!("{} {}", chart.series[s].name, change(v, w, &chart.numbers_of(s)))
            }
            None => change(v, w, &chart.numbers()),
        },
    };
    Ok((Arrow { from: a, to: b, series, text }, v, w))
}

/// The growth arrows the data can carry.
pub fn arrows(chart: &ChartScene) -> Vec<Arrow> {
    if !takes_growth(chart.spec.chart) {
        return Vec::new();
    }
    chart.spec.growth.iter().filter_map(|g| Some(ends(chart, g).ok()?.0)).collect()
}

/// A target line's place on the value axis, its name and its value as text.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// As the axis counts: from 0 to 1 on a chart to 100%.
    pub at: f64,
    pub name: String,
    /// Empty when the name already gives a number.
    pub value: String,
}

/// Whether words already give a number, in full or scaled: 1500 in `Limit of 1.5bn` when the chart
/// counts in millions. The digit of a name such as `Q4` is not a number.
fn says(words: &str, v: f64) -> bool {
    let words = words.replace(',', "");
    words.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).any(|word| {
        let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '.');
        let Ok(n) = digits.parse::<f64>() else { return false };
        let same = |scale: f64| (n * scale - v.abs()).abs() <= v.abs() * 1e-9;
        // Without its unit, a number stands for itself only.
        same(1.0) || (word.len() > digits.len() && [1e3, 1e-3, 1e6, 1e-6].into_iter().any(same))
    })
}

/// The target lines the chart can carry.
pub fn lines(chart: &ChartScene) -> Vec<Line> {
    let kind = chart.spec.chart;
    if !takes_targets(kind) {
        return Vec::new();
    }
    let share = percent(kind);
    let fits = |v: f64| v.is_finite() && (!share || (0.0..=100.0).contains(&v));
    let targets = chart.spec.targets.iter().filter(|t| fits(t.value));
    targets
        .map(|t| {
            let name = t.label.as_deref().map(str::trim).filter(|l| !l.is_empty());
            let name = name.unwrap_or("Target").to_string();
            let units = if share { Some("%") } else { chart.spec.units.as_deref() };
            let said = says(&name, t.value);
            Line {
                at: if share { t.value / 100.0 } else { t.value },
                value: if said {
                    String::new()
                } else {
                    NumberFormat::of([t.value], units).text(t.value)
                },
                name,
            }
        })
        .collect()
}

/// Pixels per inch, as the page draws them.
const PX: f64 = 96.0;

/// The width of words in `font` at `size`, in pixels.
pub fn width(text: &str, size: f64, font: &str) -> f64 {
    fit::width(text, Type { font, size: size * 72.0 / PX, bold: false }) * PX
}

/// `text`, cut to `room` pixels with an ellipsis.
fn shortened(text: &str, room: f64, wide: impl Fn(&str) -> f64) -> String {
    if wide(text) <= room {
        return text.to_string();
    }
    let mut letters: Vec<char> = text.chars().collect();
    while letters.pop().is_some() {
        let cut = format!("{}…", letters.iter().collect::<String>().trim_end());
        if wide(&cut) <= room {
            return cut;
        }
    }
    String::new()
}

/// Room kept beside the plot, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// What a chart draws over its plot and the room that takes, before the plot has a place. Lengths
/// are in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub lines: Vec<Line>,
    pub arrows: Vec<Arrow>,
    /// The row each arrow runs in, counted from the plot.
    pub rows: Vec<usize>,
    /// Bars that lie down, whose values run from left to right.
    pub horizontal: bool,
    /// The size of the chart's words.
    pub size: f64,
    pub font: String,
    /// Room a value label takes past the end of its bar.
    pub label: f64,
    /// The width a row of arrows takes beside bars that lie down.
    pub pill: f64,
    pub room: Room,
    /// The arrows are left out, because they would take most of the chart.
    pub crowded: bool,
    /// Whether the target lines were left out for want of room.
    pub unlined: bool,
}

/// The row of each arrow: the first where neither it nor its words run over another's, short arrows
/// nearest the plot. `band` is the room of one category and `wide` the length of each arrow's words
/// along the categories.
fn rows(arrows: &[Arrow], band: f64, wide: &[f64]) -> Vec<usize> {
    let span = |i: usize| {
        let a = &arrows[i];
        (a.from.min(a.to) as f64, a.from.max(a.to) as f64)
    };
    let clear = |i: usize, j: usize| {
        let ((a, b), (c, d)) = (span(i), span(j));
        let apart = ((a + b) - (c + d)).abs() / 2.0 * band;
        (b <= c || a >= d) && apart >= (wide[i] + wide[j]) / 2.0
    };
    let mut order: Vec<usize> = (0..arrows.len()).collect();
    order.sort_by(|i, j| {
        let ((a, b), (c, d)) = (span(*i), span(*j));
        (b - a).total_cmp(&(d - c)).then(a.total_cmp(&c))
    });
    let mut rows = vec![0; arrows.len()];
    let mut taken: Vec<Vec<usize>> = Vec::new();
    for i in order {
        let free = taken.iter().position(|t| t.iter().all(|j| clear(i, *j)));
        let row = free.unwrap_or_else(|| {
            taken.push(Vec::new());
            taken.len() - 1
        });
        taken[row].push(i);
        rows[i] = row;
    }
    rows
}

impl Plan {
    /// The plan for a chart in a frame, in inches. `None` when it draws nothing over its plot.
    pub fn of(chart: &ChartScene, frame: &Rect) -> Option<Plan> {
        use ChartKind::*;
        let (mut lines, mut arrows) = (lines(chart), arrows(chart));
        if lines.is_empty() && arrows.is_empty() {
            return None;
        }
        let horizontal = matches!(chart.spec.chart, Bar | StackedBar | PercentBar);
        let (w, h) = (frame.w * PX, frame.h * PX);
        let size = chart.style.size * PX / 72.0;
        let wide = |t: &str| width(t, size, &chart.style.font);
        // A name gets a third of the frame at most.
        for line in &mut lines {
            line.name = shortened(&line.name, w * 0.3, wide);
        }
        for arrow in &mut arrows {
            arrow.text = shortened(&arrow.text, w * 0.3, wide);
        }
        let label = match (chart.spec.labels, horizontal) {
            (false, _) => 0.0,
            (true, false) => size * 1.4,
            (true, true) => {
                let numbers = chart.numbers();
                let values = chart.series.iter().flat_map(|s| s.values.iter().copied().flatten());
                values.map(|v| wide(&numbers.text(v))).fold(0.0, f64::max) + size * 0.4
            }
        };
        let pills: Vec<f64> = arrows.iter().map(|a| wide(&a.text) + size * 1.6).collect();
        let pill = pills.iter().copied().fold(0.0, f64::max);
        // The plot is a little smaller than the frame: the axis and the names take the rest.
        let along = if horizontal { h } else { w };
        let band = along * 0.8 / chart.categories.len().max(1) as f64;
        let lengths = if horizontal { vec![size * 1.6; arrows.len()] } else { pills };
        let mut rows = rows(&arrows, band, &lengths);
        let deep = rows.iter().max().map_or(0.0, |r| *r as f64 + 1.0);
        // Beside bars that lie down stand the names of the categories.
        let names = chart.categories.iter().map(|c| wide(c)).fold(0.0, f64::max) + size;
        // The names below or beside the axis, the values over the bars and the legend stay.
        let legend = if chart.series.len() > 1 { size * 2.0 } else { 0.0 };
        let above = if horizontal { 0.0 } else { label };
        let tall = (h - legend - size * 1.8 - above).max(0.0);
        let across = if horizontal { w - names } else { w - size * 3.0 }.max(0.0);
        // Lines and arrows each take at most half of the room from the bars they are about.
        let said = lines.iter().map(|l| wide(&l.name).max(wide(&l.value))).fold(0.0, f64::max);
        let beside = if said > 0.0 { said + size * 0.6 } else { 0.0 };
        let (top, half) = match horizontal {
            true => (lines.len() as f64 * size * 1.5, tall * 0.5),
            false => (beside, across * 0.5),
        };
        let unlined = top > half;
        if unlined {
            lines.clear();
        }
        let top = if unlined { 0.0 } else { top };
        let (need, most) = match horizontal {
            true if arrows.is_empty() => (0.0, w),
            true => (deep * pill + label, across * 0.5),
            false => (deep * size * 2.2, tall * 0.5),
        };
        let crowded = need > most;
        let need = if crowded { 0.0 } else { need };
        if crowded {
            arrows.clear();
            rows.clear();
        }
        let room = if horizontal {
            Room { top, right: need, ..Room::default() }
        } else {
            Room { top: need, right: top, ..Room::default() }
        };
        let font = chart.style.font.clone();
        Some(Plan {
            lines,
            arrows,
            rows,
            horizontal,
            size,
            font,
            label,
            pill,
            room,
            crowded,
            unlined,
        })
    }
}

/// What the chart asks for on top of its data that the data cannot carry, or no longer agrees with.
pub fn problems(chart: &ChartScene, frame: &Rect) -> Vec<String> {
    let kind = chart.spec.chart;
    let mut out = Vec::new();
    if !chart.spec.targets.is_empty() && !takes_targets(kind) {
        out.push(
            "this kind of chart has no value axis for a target line, so it is left out".into(),
        );
    } else if lines(chart).len() < chart.spec.targets.len() {
        out.push("a target line on a chart to 100% needs a value from 0 to 100".into());
    }
    let plan = Plan::of(chart, frame);
    if plan.as_ref().is_some_and(|p| p.unlined) {
        out.push(
            "there is no room for the target lines, so they are left out; make the chart larger"
                .into(),
        );
    }
    if chart.spec.growth.is_empty() {
        return out;
    }
    if plan.is_some_and(|p| p.crowded) {
        out.push("there is no room for the growth arrows, so they are left out; make the chart larger or give it fewer".into());
    }
    if !takes_growth(kind) {
        out.push("this kind of chart has no place for a growth arrow, so it is left out".into());
        return out;
    }
    for growth in &chart.spec.growth {
        match ends(chart, growth) {
            Err(problem) => out.push(problem),
            Ok((arrow, from, to)) if from > 0.0 && to >= 0.0 && growth.label.is_some() => {
                let Some((typed, decimals)) = typed_share(&arrow.text) else { continue };
                let share = (to / from - 1.0) * 100.0;
                if (typed - share).abs() > 0.5 * 10f64.powi(-(decimals as i32)) + 1e-6 {
                    out.push(format!(
                        "the growth arrow from `{}` to `{}` says {}, but the data gives {}",
                        growth.from,
                        growth.to,
                        arrow.text,
                        change(from, to, &chart.numbers())
                    ));
                }
            }
            Ok(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ItemKind, Theme, lay_out, neutral_layouts};
    use serde_json::{Value, json};

    fn chart(kind: &str, extra: Value) -> (ChartScene, Vec<String>) {
        let mut el = json!({"id":"c","zone":"main","type":"chart","chart":kind,"data":{"rows":[
            ["Q","A","B"],["Q1",100,50],["Q2",300,10],["Q3",null,null],["Q4",128,90]]}});
        el.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let slide =
            serde_json::from_value(json!({"id":"s","layout":"exhibit","elements":[el]})).unwrap();
        let scene =
            lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &|_: &str| Err(String::new()));
        let ItemKind::Chart(c) = scene.items.into_iter().last().unwrap().kind else { panic!() };
        (c, scene.notes)
    }

    #[test]
    fn categories_sort_by_what_their_bars_show() {
        let order = |kind, sort: &str| chart(kind, json!({"sort":sort})).0.categories.join(" ");
        assert_eq!(order("bar", "descending"), "Q2 Q4 Q1 Q3");
        assert_eq!(order("bar", "ascending"), "Q1 Q4 Q2 Q3");
        assert_eq!(order("stackedBar", "ascending"), "Q1 Q4 Q2 Q3");
        assert_eq!(order("percentBar", "descending"), "Q2 Q1 Q4 Q3");
        assert_eq!(order("line", "descending"), "Q1 Q2 Q3 Q4");
        let c = chart("bar", json!({"sort":"descending"})).0;
        assert_eq!(c.series[1].values, [Some(10.0), Some(90.0), Some(50.0), None]);
    }

    #[test]
    fn an_arrow_says_the_change_in_the_data() {
        let text = |kind, growth: Value| arrows(&chart(kind, json!({"growth":[growth]})).0);
        let first = text("column", json!({"from":"Q1","to":"Q4"}));
        assert_eq!(first, [Arrow { from: 0, to: 3, series: Some(0), text: "A +28%".into() }]);
        assert_eq!(text("column", json!({"from":"Q2","to":"Q4"}))[0].text, "A -57%");
        let b = json!({"from":"Q1","to":"Q4","series":"B"});
        assert_eq!(text("column", b)[0].text, "B +80%");
        assert_eq!(text("stackedColumn", json!({"from":"Q1","to":"Q4"}))[0].text, "+45%");
        assert!(text("pie", json!({"from":"Q1","to":"Q4"})).is_empty());
        let n = NumberFormat::default();
        assert_eq!(change(-20.0, 1500.0, &n), "+1,520");
        assert_eq!(change(25.0, -45.0, &n), "-70");
        assert_eq!(change(200.0, 209.0, &n), "+4.5%");
        assert_eq!((change(200.0, 210.0, &n), change(5.0, 5.0, &n)), ("+5%".into(), "0%".into()));
    }

    #[test]
    fn an_arrow_the_data_left_behind_is_reported() {
        let notes = |kind, growth: Value| chart(kind, json!({"growth":[growth]})).1.join("\n");
        assert_eq!(notes("column", json!({"from":"Q1","to":"Q4"})), "");
        assert_eq!(notes("column", json!({"from":"Q1","to":"Q4","label":"+28% since Q1"})), "");
        assert_eq!(notes("column", json!({"from":"Q1","to":"Q4","label":"CAGR 9%"})), "");
        let old = notes("column", json!({"from":"Q1","to":"Q4","label":"+31%"}));
        assert!(old.contains("says +31%, but the data gives +28%"), "{old}");
        assert_eq!(notes("column", json!({"from":"Q2","to":"Q4","label":"down 57%"})), "");
        assert!(notes("column", json!({"from":"Q1","to":"Q9"})).contains("`Q9`"));
        assert!(notes("column", json!({"from":"Q1","to":"Q3"})).contains("no number"));
        assert!(notes("pie", json!({"from":"Q1","to":"Q4"})).contains("no place"));
    }

    #[test]
    fn a_target_line_says_its_value_once() {
        let get = |kind, t: Value| chart(kind, json!({"units":"$m","targets":[t]}));
        let line = lines(&get("bar", json!({"value":1500})).0).remove(0);
        assert_eq!((line.at, &*line.name, &*line.value), (1500.0, "Target", "$1,500m"));
        let line = lines(&get("bar", json!({"value":1500,"label":"Limit of 1.5bn"})).0).remove(0);
        assert_eq!((&*line.name, &*line.value), ("Limit of 1.5bn", ""));
        let line = lines(&get("bar", json!({"value":1500,"label":"Q4 plan, 2026"})).0).remove(0);
        assert_eq!((&*line.name, &*line.value), ("Q4 plan, 2026", "$1,500m"));
        let line = lines(&get("percentBar", json!({"value":80})).0).remove(0);
        assert_eq!((line.at, &*line.value), (0.8, "80%"));
        assert!(get("percentBar", json!({"value":180})).1[0].contains("0 to 100"));
        assert!(get("pie", json!({"value":80})).1[0].contains("no value axis"));
    }

    #[test]
    fn arrows_that_overlap_run_in_rows_of_their_own() {
        let arrow = |from, to| Arrow { from, to, series: None, text: String::new() };
        let arrows = [arrow(0, 3), arrow(0, 1), arrow(1, 3)];
        assert_eq!(rows(&arrows, 100.0, &[40.0; 3]), [1, 0, 0]);
        assert_eq!(rows(&[arrow(2, 0), arrow(1, 3)], 100.0, &[40.0; 2]), [0, 1]);
        // Two that only meet share a row while their words do too.
        assert_eq!(rows(&[arrow(0, 1), arrow(1, 2)], 40.0, &[60.0; 2]), [0, 1]);
    }

    #[test]
    fn arrows_without_room_are_reported() {
        let spans = [("Q1", "Q2"), ("Q1", "Q4"), ("Q2", "Q4")];
        let growth: Vec<Value> = spans
            .iter()
            .map(|(a, b)| json!({"from":a,"to":b,"label":"a change worth a sentence"}))
            .collect();
        let small = json!({"growth":growth,"box":{"x":1.0,"y":1.0,"w":4.0,"h":3.0}});
        let (c, notes) = chart("bar", small);
        assert!(notes.join(" ").contains("no room for the growth arrows"), "{notes:?}");
        let plan = Plan::of(&c, &Rect { x: 1.0, y: 1.0, w: 4.0, h: 3.0 }).unwrap();
        assert!(plan.crowded && plan.arrows.is_empty() && plan.room == Room::default());

        // The axis, the legend and the values count too.
        let low = json!({"labels":true,"growth":[{"from":"Q1","to":"Q4"}],
            "targets":[{"value":1500}],"box":{"x":1.0,"y":1.0,"w":4.0,"h":0.6}});
        let (_, notes) = chart("column", low);
        assert!(notes.join(" ").contains("no room for the growth arrows"), "{notes:?}");
        let thin = json!({"targets":[{"value":1500}],"box":{"x":1.0,"y":1.0,"w":4.0,"h":0.5}});
        let (_, notes) = chart("bar", thin);
        assert!(notes.join(" ").contains("no room for the target lines"), "{notes:?}");
    }

    #[test]
    fn a_long_name_is_cut_to_its_room() {
        let wide = |t: &str| width(t, 14.0, "Inter");
        let cut = shortened("The level agreed with the board in March", 100.0, wide);
        assert!(cut.ends_with('…') && wide(&cut) <= 100.0, "{cut}");
        assert_eq!(shortened("Target", 100.0, wide), "Target");
    }
}
