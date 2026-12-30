//! Charts drawn as SVG, in the same look as the native PowerPoint charts: the same colours,
//! highlights, gaps, gridlines, labels and legend.

use std::fmt::Write;

use deck_model::fit;
use deck_model::layout::{ChartScene, Theme};
use deck_model::model::{ChartKind, Rect};
use deck_model::numbers::NumberFormat;
use deck_model::overlay::{self, Plan};

use crate::chart::{Colors, dark};
use crate::overlays::{self, Overlay};
use crate::places;
use crate::svg::font_family;
use crate::svg_axes::{Names, Scale as AxisScale};
use crate::svg_bars::Put;
use crate::svg_pie::Slices;
use crate::xml::esc;

const PX: f64 = crate::svg::PX;

pub(crate) fn f(v: f64) -> String {
    let v = (v * 100.0).round() / 100.0;
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// A share of a whole as a label, such as `25%`.
pub(crate) fn share(v: f64) -> String {
    format!("{}%", (v * 100.0).round())
}

/// Round axis steps: the least of 1, 2, 2.5 or 5 times a power of ten that gives at most
/// `ticks` steps between `lo` and `hi`.
pub fn steps_between(lo: f64, hi: f64, ticks: usize) -> (f64, f64, f64) {
    if hi - lo <= 0.0 {
        return (0.0, 1.0, 0.2);
    }
    let raw = (hi - lo) / ticks.max(1) as f64;
    let power = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * power)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * power);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

/// An axis that holds zero.
pub fn axis(lo: f64, hi: f64, ticks: usize) -> (f64, f64, f64) {
    steps_between(lo.min(0.0), hi.max(0.0), ticks)
}

/// The values of an axis's gridlines, each computed from the start so no error builds up.
pub(crate) fn ticks(min: f64, max: f64, step: f64) -> impl Iterator<Item = f64> {
    let n = if step > 0.0 { ((max - min) / step + 1e-6).floor() as usize } else { 0 };
    (0..=n.min(100)).map(move |i| {
        let v = min + i as f64 * step;
        if v.abs() < step * 1e-9 { 0.0 } else { v }
    })
}

/// How the words of a chart are fitted into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    /// The share of their size the words have.
    size: f64,
    /// The numbers of columns stand upright.
    pub(crate) turned: bool,
    /// The gap between two clusters of bars, in bars: more of it has room for numbers beside a stack,
    /// and less for wide ones in it.
    pub(crate) gap: f64,
    /// All numbers of a stack of columns stand beside it, also those that would fit in it.
    pub(crate) aside: bool,
    /// The plot leaves room for the numbers beside the last stack of columns.
    pub(crate) last: bool,
    /// The values stand beside the plot although the points carry numbers, as some have no room.
    pub(crate) axis: bool,
    /// Whether a pie's words name its slices, which its legend does otherwise.
    pub(crate) named: bool,
    /// How much worse it is than having the words as they are asked for.
    cost: f64,
}

impl Fit {
    const PLAIN: Fit = Fit {
        size: 1.0,
        turned: false,
        gap: 0.6,
        aside: false,
        last: true,
        axis: false,
        named: true,
        cost: 0.0,
    };

    /// What to try for a chart, the best first.
    fn all(chart: &ChartScene) -> Vec<Fit> {
        use ChartKind::*;
        let kind = chart.spec.chart;
        let mut out = Vec::new();
        for (size, cost) in [(1.0, 0.0), (0.85, 0.05), (0.72, 0.15)] {
            if size < 1.0 && chart.style.size * size < 9.0 {
                continue;
            }
            let fit = Fit { size, cost, ..Fit::PLAIN };
            out.push(fit);
            if chart.spec.labels && overlay::stacked(kind) {
                for (gap, more) in [(0.85, 0.01), (1.2, 0.02), (0.4, 0.02), (0.25, 0.03)] {
                    out.push(Fit { gap, cost: cost + more, ..fit });
                    out.push(Fit { gap, last: false, cost: cost + more + 0.002, ..fit });
                }
                if matches!(kind, StackedColumn | PercentColumn) {
                    out.push(Fit { gap: 1.2, aside: true, cost: cost + 0.04, ..fit });
                }
            }
            if chart.spec.labels && kind == Bar && chart.series.len() > 1 {
                out.push(Fit { gap: 0.3, cost: cost + 0.01, ..fit });
            }
            if chart.spec.labels && matches!(kind, Column | Combo) {
                out.push(Fit { turned: true, cost: cost + 0.3, ..fit });
            }
            if chart.spec.labels && matches!(kind, Pie | Doughnut) && !shared(chart) {
                out.push(Fit { named: false, cost: cost + 0.4, ..fit });
            }
        }
        out.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        out
    }
}

/// The series in the order they are painted. Of areas the largest comes first, or it would hide the
/// others behind it.
pub(crate) fn painted(chart: &ChartScene) -> Vec<usize> {
    let mut order: Vec<usize> = (0..chart.series.len()).collect();
    if chart.spec.chart == ChartKind::Area {
        let size = |s: &usize| -> f64 {
            let values = chart.series[*s].values.iter().flatten();
            values.filter(|v| v.is_finite()).map(|v| v.abs()).sum()
        };
        order.sort_by(|a, b| size(b).total_cmp(&size(a)));
    }
    order
}

/// Whether slices of a pie share a color, as a highlight gives them only two. A legend cannot tell
/// those apart.
fn shared(chart: &ChartScene) -> bool {
    let lit = chart.categories.iter().filter(|c| chart.spec.highlight.contains(c)).count();
    !chart.spec.highlight.is_empty() && (lit > 1 || chart.categories.len() - lit > 1)
}

pub(crate) struct Drawing<'a> {
    pub(crate) out: &'a mut String,
    /// Labels, written after every shape so no later shape covers them.
    pub(crate) later: String,
    pub(crate) chart: &'a ChartScene,
    pub(crate) theme: &'a Theme,
    pub(crate) colors: Colors<'a>,
    pub(crate) size: f64,
    /// The target lines and growth arrows, once drawn.
    pub(crate) overlay: Option<Overlay>,
    pub(crate) slices: Option<Slices>,
    /// How the numbers of each series are written.
    pub(crate) numbers: Vec<NumberFormat>,
    pub(crate) fit: Fit,
    /// The left, width and height of the legend, in pixels.
    pub(crate) legend: [f64; 3],
    /// Numbers with no room, and names cut short.
    pub(crate) lost: usize,
    pub(crate) cuts: usize,
    /// What it cost to have the names some other way than level.
    pub(crate) turns: f64,
    /// How many large parts of stacked columns have their number beside them, and in them.
    pub(crate) stacked: [usize; 2],
    pub(crate) puts: Vec<Put>,
    pub(crate) names: Names,
    /// The scale of the plot, and of lines with one of their own.
    pub(crate) scale: (AxisScale, Option<AxisScale>),
    /// The left, top, right and bottom of the plot.
    pub(crate) plot: [f64; 4],
    /// What it draws over its plot.
    pub(crate) plan: Option<Plan>,
}

impl Drawing<'_> {
    pub(crate) fn text(&mut self, x: f64, y: f64, anchor: &str, fill: &str, text: &str) {
        let _ = write!(
            self.out,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" fill=\"{}\">{}</text>",
            f(x),
            f(y),
            esc(fill),
            esc(text)
        );
    }

    /// A label drawn above all shapes.
    pub(crate) fn label(&mut self, x: f64, y: f64, anchor: &str, fill: &str, text: &str) {
        let at = self.out.len();
        self.text(x, y, anchor, fill, text);
        let written = self.out.split_off(at);
        self.later.push_str(&written);
    }

    /// A label on a small plate of the background, for where it may lie on a color of any kind. The
    /// plates come before every label, so none covers one.
    pub(crate) fn plated(&mut self, x: f64, y: f64, ink: &str, text: &str) {
        let (w, h) = (self.width(text) + self.size * 0.4, self.size * 1.15);
        let at = self.out.len();
        let ground = self.theme.background.clone();
        self.rect(x - w / 2.0, y - self.size * 0.93, w, h, &ground);
        let plate = self.out.split_off(at);
        self.later.insert_str(0, &plate);
        self.label(x, y, "middle", ink, text);
    }

    pub(crate) fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: &str) {
        let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
        let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
        let _ = write!(
            self.out,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
            f(x),
            f(y),
            f(w),
            f(h),
            esc(fill)
        );
    }

    pub(crate) fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, stroke: &str, extra: &str) {
        let _ = write!(
            self.out,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\"{extra}/>",
            f(x1),
            f(y1),
            f(x2),
            f(y2),
            esc(stroke)
        );
    }

    /// The colour of one point: the accent when its category is highlighted.
    pub(crate) fn point_color(&self, series: usize, category: usize) -> String {
        let highlighted = self.colors.highlighting()
            && self.chart.spec.highlight.iter().any(|h| *h == self.chart.categories[category]);
        if highlighted { self.theme.accent.clone() } else { self.colors.series(series) }
    }

    pub(crate) fn value(&self, series: usize, category: usize) -> Option<f64> {
        self.chart.series[series].values.get(category).copied().flatten().filter(|v| v.is_finite())
    }

    /// The width of a label, in pixels.
    pub(crate) fn width(&self, text: &str) -> f64 {
        let size = self.size * 72.0 / PX;
        fit::width(text, fit::Type { size, ..self.chart.style.set() }) * PX
    }

    /// A legend centred across the top of the frame. When one line is too short it stands in
    /// columns of one width, as PowerPoint's does, and takes no more than half of the frame.
    /// Returns its height.
    fn legend(&mut self, r: &Rect, entries: &[(String, String)]) -> f64 {
        let line_h = self.size * 1.6;
        let swatch = self.size * 0.75;
        // A name wider than the chart is cut.
        let entries: Vec<(String, &String)> = entries
            .iter()
            .map(|(name, color)| {
                let cut = places::cut(name, r.w * PX - swatch * 1.4, |t| self.width(t));
                self.cuts += usize::from(cut != *name);
                (cut, color)
            })
            .collect();
        let mut steps: Vec<f64> =
            entries.iter().map(|(name, _)| swatch * 1.4 + self.width(name) + self.size).collect();
        let room = r.w * PX + self.size;
        let mut columns = entries.len().max(1);
        if steps.iter().sum::<f64>() > room {
            let widest = steps.iter().copied().fold(1.0, f64::max);
            columns = ((room / widest) as usize).clamp(1, columns);
            steps.fill(widest);
        }
        let long = steps.iter().take(columns).sum::<f64>() - self.size;
        let left = ((r.x + r.w / 2.0) * PX - long / 2.0).max(r.x * PX);
        let muted = self.theme.muted.clone();
        let most = ((r.h * PX / 2.0 / line_h) as usize).max(1);
        // The last place says that there are more.
        let shown = if entries.len() > most * columns { most * columns - 1 } else { entries.len() };
        self.lost += entries.len() - shown;
        let mut x = left;
        for (i, (name, color)) in entries.iter().take(shown + 1).enumerate() {
            if i % columns == 0 {
                x = left;
            }
            let y = r.y * PX + (i / columns) as f64 * line_h;
            if i == shown {
                self.text(x, y + line_h * 0.7, "start", &muted, "…");
                break;
            }
            self.rect(x, y + (line_h - swatch) / 2.0, swatch, swatch, color);
            self.text(x + swatch * 1.4, y + line_h * 0.7, "start", &muted, name);
            x += steps[i];
        }
        let high = line_h * entries.len().div_ceil(columns).min(most) as f64;
        self.legend = [left, long, high];
        high
    }

    /// The ink that reads on a fill.
    pub(crate) fn ink_on(&self, fill: &str) -> String {
        if dark(fill) { self.theme.background.clone() } else { self.theme.text.clone() }
    }
}

/// Draw a chart in its frame. `None` when there is nothing to draw; the caller draws a
/// placeholder.
pub fn chart(out: &mut String, r: &Rect, chart: &ChartScene, theme: &Theme) -> Option<()> {
    draw(out, r, chart, theme).map(|_| ())
}

/// The chart as it is drawn, for the file to do the same.
pub(crate) fn drawn(r: &Rect, chart: &ChartScene, theme: &Theme) -> Option<Drawn> {
    draw(&mut String::new(), r, chart, theme)
}

/// What a reader misses in a chart because it has no room, for the check and the list before sharing.
pub fn crowding(r: &Rect, chart: &ChartScene, theme: &Theme) -> Vec<String> {
    let Some(drawn) = drawn(r, chart, theme) else { return Vec::new() };
    let mut out = Vec::new();
    let some = |n: usize, one: &str, more: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {more}"),
    };
    if drawn.lost > 0 {
        let what = some(drawn.lost, "number or name is", "numbers or names are");
        out.push(format!(
            "{what} left out, as there is no room; make the chart larger, or give it fewer series or rows"
        ));
    }
    if drawn.cuts > 0 {
        let what = some(drawn.cuts, "name is", "names are");
        out.push(format!("{what} cut short; make the chart larger or the names shorter"));
    }
    out
}

/// What the file has to know of a chart as it was drawn.
pub(crate) struct Drawn {
    pub(crate) overlay: Option<Overlay>,
    /// A pie with words beside it.
    pub(crate) slices: Option<Slices>,
    pub(crate) fit: Fit,
    /// The size of its words, in points.
    pub(crate) size: f64,
    /// The left, width and height of the legend, in pixels.
    pub(crate) legend: [f64; 3],
    pub(crate) puts: Vec<Put>,
    pub(crate) names: Names,
    pub(crate) scale: (AxisScale, Option<AxisScale>),
    pub(crate) plot: [f64; 4],
    lost: usize,
    cuts: usize,
    cost: f64,
}

impl Drawn {
    /// Where the number of a bar or point went.
    pub(crate) fn put(&self, series: usize, category: usize) -> Option<&Put> {
        self.puts.iter().find(|p| (p.series, p.category) == (series, category))
    }
}

/// Draw the chart the way its words fit best.
fn draw(out: &mut String, r: &Rect, chart: &ChartScene, theme: &Theme) -> Option<Drawn> {
    let start = out.len();
    let mut best: Option<(String, Drawn)> = None;
    for fit in Fit::all(chart) {
        if best.as_ref().is_some_and(|(_, b)| b.cost <= fit.cost) {
            break;
        }
        let Some(drawn) = draw_as(out, r, chart, theme, fit) else { continue };
        let svg = out.split_off(start);
        if best.as_ref().is_none_or(|(_, b)| drawn.cost < b.cost - 1e-9) {
            best = Some((svg, drawn));
        }
    }
    let (svg, drawn) = best?;
    let missing = drawn.puts.iter().any(|p| !p.shown);
    let measured = !matches!(chart.spec.chart, ChartKind::Waterfall | ChartKind::Funnel);
    if missing && measured && !overlay::percent(chart.spec.chart) {
        // The values beside the plot say what the numbers left out would have.
        let mut best: Option<(String, Drawn)> = None;
        for fit in Fit::all(chart) {
            if let Some(drawn) = draw_as(out, r, chart, theme, Fit { axis: true, ..fit }) {
                let svg = out.split_off(start);
                if best.as_ref().is_none_or(|(_, b)| drawn.cost < b.cost - 1e-9) {
                    best = Some((svg, drawn));
                }
            }
        }
        if let Some((svg, drawn)) = best {
            out.push_str(&svg);
            return Some(drawn);
        }
    }
    out.push_str(&svg);
    Some(drawn)
}

fn draw_as(
    out: &mut String,
    r: &Rect,
    chart: &ChartScene,
    theme: &Theme,
    fit: Fit,
) -> Option<Drawn> {
    let kind = chart.spec.chart;
    if chart.series.is_empty() || chart.categories.is_empty() {
        return None;
    }
    let mut chart = chart.clone();
    chart.style.size *= fit.size;
    let chart = &chart;
    let size = chart.style.size * PX / 72.0;
    let start = out.len();
    let _ = write!(
        out,
        "<g font-family=\"{}\" font-size=\"{}\">",
        font_family(&chart.style.font),
        f(size)
    );
    let mut d = Drawing {
        out,
        later: String::new(),
        chart,
        theme,
        colors: Colors::new(chart, theme),
        size,
        overlay: None,
        slices: None,
        numbers: (0..chart.series.len()).map(|s| chart.numbers_of(s)).collect(),
        fit,
        legend: [0.0; 3],
        lost: 0,
        cuts: 0,
        turns: 0.0,
        stacked: [0; 2],
        puts: Vec::new(),
        names: Names::default(),
        scale: Default::default(),
        plot: [0.0; 4],
        plan: Plan::of(chart, r),
    };
    let pie = matches!(kind, ChartKind::Pie | ChartKind::Doughnut);
    let mut plot = *r;
    let one = matches!(
        kind,
        ChartKind::Waterfall | ChartKind::Funnel | ChartKind::Scatter | ChartKind::Bubble
    );
    let legend = if one {
        false
    } else if pie {
        !chart.spec.labels || !fit.named
    } else {
        chart.series.len() > 1
    };
    if legend {
        // A pie's legend names its slices; any other chart's names its series.
        let entries: Vec<(String, String)> = if pie {
            (0..chart.categories.len())
                .map(|c| {
                    let color = if !d.colors.highlighting() {
                        d.colors.series(c)
                    } else if chart.spec.highlight.iter().any(|h| *h == chart.categories[c]) {
                        theme.accent.clone()
                    } else {
                        d.colors.quiet()
                    };
                    (chart.categories[c].clone(), color)
                })
                .collect()
        } else {
            painted(chart)
                .into_iter()
                .map(|s| (chart.series[s].name.clone(), d.colors.series(s)))
                .collect()
        };
        let h = d.legend(r, &entries);
        plot.y += h / PX;
        plot.h -= h / PX;
    }
    let mut drawn = true;
    match kind {
        ChartKind::Pie | ChartKind::Doughnut => d.pie(&plot, kind == ChartKind::Doughnut),
        ChartKind::Waterfall => d.waterfall(&plot),
        ChartKind::Funnel => d.funnel(&plot),
        ChartKind::Scatter | ChartKind::Bubble => drawn = d.points(&plot),
        _ => d.cartesian(&plot, kind),
    }
    let later = std::mem::take(&mut d.later);
    let made = Drawn {
        overlay: d.overlay.take(),
        slices: d.slices.take(),
        fit,
        size: chart.style.size,
        legend: d.legend,
        puts: std::mem::take(&mut d.puts),
        names: d.names,
        scale: d.scale,
        plot: d.plot,
        lost: d.lost,
        cuts: d.cuts,
        cost: fit.cost + d.turns + d.lost as f64 + d.cuts as f64 * 0.3,
    };
    // The numbers last, so that no line runs through one that has a plate.
    if let Some(overlay) = &made.overlay {
        overlays::svg(out, &overlay.marks, theme, size);
    }
    out.push_str(&later);
    out.push_str("</g>");
    if !drawn {
        out.truncate(start);
        return None;
    }
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_round_to_friendly_steps() {
        assert_eq!(axis(0.0, 1900.0, 5), (0.0, 2000.0, 500.0));
        assert_eq!(axis(0.0, 12.6, 5), (0.0, 15.0, 5.0));
        assert_eq!(axis(0.0, 12.4, 5), (0.0, 12.5, 2.5));
        assert_eq!(axis(-3.0, 7.0, 5), (-4.0, 8.0, 2.0));
        assert_eq!(axis(0.0, 0.0, 5), (0.0, 1.0, 0.2));
    }

    fn laid(kind: &str, rows: serde_json::Value, extra: serde_json::Value) -> (Rect, ChartScene) {
        use deck_model::layout::{ItemKind, lay_out, neutral_layouts};
        let mut el = serde_json::json!({"id":"c","box":{"x":1.0,"y":1.0,"w":6.0,"h":4.0},
            "type":"chart","chart":kind,"data":{"rows":rows}});
        el.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let slide =
            serde_json::from_value(serde_json::json!({"id":"s","layout":"blank","elements":[el]}))
                .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err(String::new()));
        let item = scene.items.last().unwrap();
        let ItemKind::Chart(c) = &item.kind else { panic!("{:?}", scene.notes) };
        (item.rect, c.clone())
    }

    fn draw(kind: &str, rows: serde_json::Value, extra: serde_json::Value) -> Option<String> {
        let (rect, scene) = laid(kind, rows, extra);
        let mut out = String::new();
        chart(&mut out, &rect, &scene, &Theme::neutral()).map(|_| out)
    }

    #[test]
    fn every_kind_draws() {
        let rows =
            serde_json::json!([["Q", "A", "B"], ["Q1", 3, -1], ["Q2", null, 2], ["Q3", 5, "n/a"]]);
        for kind in [
            "column",
            "bar",
            "stackedColumn",
            "stackedBar",
            "percentColumn",
            "percentBar",
            "line",
            "area",
            "combo",
            "pie",
            "doughnut",
            "waterfall",
            "funnel",
            "scatter",
        ] {
            let svg =
                draw(kind, rows.clone(), serde_json::json!({"labels":true,"highlight":["Q3"]}))
                    .unwrap_or_else(|| panic!("{kind}"));
            assert!(svg.starts_with("<g font-family=\"Inter\"") && svg.ends_with("</g>"), "{kind}");
            assert!(!svg.contains("NaN") && !svg.contains("inf"), "{kind}: {svg}");
        }
    }

    #[test]
    fn a_waterfall_carries_its_sum_and_a_funnel_is_centred() {
        let rows = serde_json::json!([
            ["Step", "Hours"],
            ["2026", 1900],
            ["Intake", -500],
            ["New claims", 100],
            ["2027", "total"]
        ]);
        let svg = draw("waterfall", rows, serde_json::json!({"labels":true})).unwrap();
        for text in [">1,900<", ">-500<", ">+100<", ">1,500<"] {
            assert!(svg.contains(text), "{text}: {svg}");
        }
        let rows = serde_json::json!([["Stage", "n"], ["Sent", 400], ["Won", 100]]);
        let svg = draw("funnel", rows, serde_json::json!({})).unwrap();
        let bars: Vec<(f64, f64)> = svg
            .split("<rect ")
            .skip(1)
            .map(|b| {
                let read = |key: &str| -> f64 {
                    let from = b.find(key).unwrap() + key.len();
                    b[from..from + b[from..].find('"').unwrap()].parse().unwrap()
                };
                (read("x=\""), read("width=\""))
            })
            .collect();
        assert!((bars[0].1 - 4.0 * bars[1].1).abs() < 0.1, "{bars:?}");
        assert!((bars[0].0 + bars[0].1 / 2.0 - bars[1].0 - bars[1].1 / 2.0).abs() < 0.1);
    }

    #[test]
    fn a_bubble_is_as_large_as_its_share_and_small_ones_come_last() {
        let rows = serde_json::json!([
            ["Step", "Hours", "Errors", "Claims"],
            ["Intake", 2, 30, 100],
            ["Checks", 8, 60, 400],
            ["Payment", 5, 10, null]
        ]);
        let extra = serde_json::json!({"labels":true,"units":"%"});
        let svg = draw("bubble", rows, extra).unwrap();
        let radii: Vec<f64> = svg
            .split(" r=\"")
            .skip(1)
            .map(|c| c[..c.find('"').unwrap()].parse().unwrap())
            .collect();
        // A bubble without a size is a gap.
        assert_eq!(radii.len(), 2);
        assert!((radii[0] / radii[1] - 2.0).abs() < 0.01, "{radii:?}");
        assert!(svg.contains(">Intake<") && svg.contains(">Errors<") && svg.contains(">60%<"));
        assert!(!svg.contains(">8%<") && !svg.contains(">Payment<"), "{svg}");
    }

    #[test]
    fn an_arrow_for_one_part_of_a_stack_stands_on_the_whole_bar() {
        let rows = serde_json::json!([["Q", "A", "B"], ["Q1", 100, 50], ["Q2", 120, 90]]);
        let arrow = |extra: serde_json::Value| {
            let mut growth = serde_json::json!({"from":"Q1","to":"Q2","label":"More"});
            growth.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            draw("stackedColumn", rows.clone(), serde_json::json!({"growth":[growth]})).unwrap()
        };
        assert_eq!(arrow(serde_json::json!({"series":"A"})), arrow(serde_json::json!({})));
    }

    #[test]
    fn a_gap_breaks_a_line_and_a_highlight_gets_a_marker() {
        let rows = serde_json::json!([["Q", "A"], ["Q1", 1], ["Q2", null], ["Q3", 3], ["Q4", 4]]);
        let svg = draw("line", rows, serde_json::json!({"highlight":["Q4"]})).unwrap();
        let path = &svg[svg.find("<path d=\"").unwrap()..];
        let d = &path[..path.find("\" fill").unwrap()];
        assert_eq!(d.matches('M').count(), 2, "{d}");
        assert_eq!(svg.matches("<circle").count(), 1);
    }

    #[test]
    fn ticks_land_on_zero_and_labels_draw_last() {
        let t: Vec<f64> = ticks(-0.3, 0.5, 0.1).collect();
        assert_eq!(t.len(), 9);
        assert_eq!(t[3], 0.0);
        let svg = draw(
            "stackedColumn",
            serde_json::json!([["Q", "A", "B"], ["Q1", 3, 2]]),
            serde_json::json!({"labels":true}),
        )
        .unwrap();
        let last_shape = svg.rfind("<rect").unwrap();
        assert!(svg.contains(">3</text>") && svg.contains(">2</text>"), "{svg}");
        assert!(svg[..last_shape].matches(">3</text>").count() == 0, "labels come after the bars");
    }

    #[test]
    fn no_gridline_runs_through_the_numbers_on_the_bars() {
        let rows = serde_json::json!([["", "A"], ["Q1", 1200], ["Q2", 1450], ["Q3", 980]]);
        for kind in ["column", "bar", "line"] {
            let grid = |labels: bool| {
                draw(kind, rows.clone(), serde_json::json!({"labels": labels}))
                    .unwrap()
                    .matches("stroke-opacity=\"0.2\"")
                    .count()
            };
            assert_eq!(grid(true), 0, "{kind}");
            assert!(grid(false) > 2, "{kind}");
        }
    }

    /// The place and ink of the text that says `words`.
    fn text_at(svg: &str, words: &str) -> (f64, f64, String) {
        let end = svg.find(&format!(">{words}</text>")).unwrap_or_else(|| panic!("{words}: {svg}"));
        let tag = &svg[svg[..end].rfind("<text").unwrap()..end];
        let read = |key: &str| tag.split(key).nth(1).unwrap().split('"').next().unwrap();
        (read(" x=\"").parse().unwrap(), read(" y=\"").parse().unwrap(), read("fill=\"").into())
    }

    #[test]
    fn a_number_below_zero_stands_beyond_the_end_of_its_bar() {
        let rows = serde_json::json!([["", "A"], ["Q1", 5], ["Q2", -4], ["Q3", 4]]);
        let on = serde_json::json!({"labels":true});
        // Between the end of its bar and the names of the quarters.
        let svg = draw("column", rows.clone(), on.clone()).unwrap();
        let bars: Vec<f64> = svg
            .split("<rect")
            .skip(1)
            .map(|b| {
                let read = |key: &str| -> f64 {
                    b.split(key).nth(1).unwrap().split('"').next().unwrap().parse().unwrap()
                };
                read(" y=\"") + read("height=\"")
            })
            .collect();
        let (number, name) = (text_at(&svg, "-4").1, text_at(&svg, "Q2").1);
        assert!(number > bars[1] + 8.0 && number < name - 10.0, "{bars:?} {number} {name}");
        let svg = draw("bar", rows, on).unwrap();
        assert!(text_at(&svg, "-4").0 > text_at(&svg, "Q2").0 + 10.0, "{svg}");
    }

    #[test]
    fn a_number_that_may_lie_on_a_color_has_a_plate() {
        let rows = serde_json::json!([["", "A", "B"], ["Q1", 5, 3], ["Q2", 6, 2]]);
        let rects = |kind: &str, labels: bool| {
            let svg = draw(kind, rows.clone(), serde_json::json!({"labels":labels})).unwrap();
            svg.matches("<rect").count()
        };
        assert_eq!(rects("combo", true), rects("combo", false) + 2);
        assert_eq!(rects("area", true), rects("area", false) + 4);
        assert_eq!(rects("line", true), rects("line", false));
    }

    #[test]
    fn the_number_of_a_thin_part_goes_beside_it() {
        let rows = serde_json::json!([["", "A", "B"], ["Q1", 1450, 40], ["Q2", 700, 900]]);
        let muted = Theme::neutral().muted;
        for kind in ["stackedColumn", "stackedBar"] {
            let svg = draw(kind, rows.clone(), serde_json::json!({"labels":true})).unwrap();
            assert_eq!(text_at(&svg, "40").2, muted, "{kind}");
            assert_ne!(text_at(&svg, "900").2, muted, "{kind}");
        }
        let rows = serde_json::json!([["", "A"], ["Simple", 97], ["Fraud", 2], ["Other", 1]]);
        for kind in ["pie", "doughnut"] {
            let svg = draw(kind, rows.clone(), serde_json::json!({"labels":true})).unwrap();
            let (fraud, other) = (text_at(&svg, "Fraud 2%"), text_at(&svg, "Other 1%"));
            assert!((fraud.1 - other.1).abs() >= 12.0, "one under the other: {svg}");
            assert_eq!(fraud.2, muted);
            assert!(svg.contains(">97%<") && !svg.contains("NaN"));
        }
    }

    #[test]
    fn what_goes_beside_stays_in_the_frame() {
        let quarters = (1..=5).map(|q| serde_json::json!([format!("Q{q}"), 900, 7]));
        let mut rows = vec![serde_json::json!(["", "A", "B"])];
        rows.extend(quarters);
        let on =
            |w: f64, h: f64| serde_json::json!({"labels":true,"box":{"x":1.0,"y":1.0,"w":w,"h":h}});
        let svg = draw("stackedColumn", rows.into(), on(3.0, 3.0)).unwrap();
        let at = &svg[..svg.rfind(">7</text>").unwrap()];
        let tag = &at[at.rfind("<text").unwrap()..];
        assert!(tag.contains("\"middle\""), "the last one has no room at its side: {tag}");
        let mut rows = vec![serde_json::json!(["", "A"])];
        rows.extend((1..=16).map(|n| serde_json::json!([format!("Part {n}"), 1])));
        let svg = draw("pie", rows.into(), on(3.0, 1.5)).unwrap();
        for text in svg.split("<text").skip(1) {
            let y: f64 =
                text.split(" y=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
            assert!((96.0 + 8.0..=96.0 * 2.5).contains(&y), "{y}: {svg}");
        }
    }

    #[test]
    fn many_thin_parts_stay_apart_and_in_the_frame() {
        let rows = serde_json::json!([["", "A", "B", "C", "D", "E"], ["Q1", 900, 5, 6, 7, 8]]);
        let on = serde_json::json!({"labels":true});
        let svg = draw("percentColumn", rows.clone(), on.clone()).unwrap();
        let ys: Vec<f64> = ["5", "6", "7", "8"].map(|n| text_at(&svg, n).1).to_vec();
        assert!(ys.windows(2).all(|y| y[0] - y[1] > 12.0), "{ys:?}");
        // Under the legend.
        assert!(ys[3] > text_at(&svg, "A").1 + 12.0, "{ys:?}");
        // Nothing at all is one of them.
        let rows = serde_json::json!([["", "A", "B", "C"], ["Q1", 1450, 40, 0], ["Q2", 9, 9, 9]]);
        let svg = draw("stackedColumn", rows, on.clone()).unwrap();
        assert!(text_at(&svg, "40").1 - text_at(&svg, "0").1 > 12.0, "{svg}");
        let rows = serde_json::json!([["", "A"], ["First", 1], ["Second", 98], ["Third", 1]]);
        let svg = draw("pie", rows, on).unwrap();
        let (first, third) = (text_at(&svg, "First 1%").0, text_at(&svg, "Third 1%").0);
        assert!(first - third >= 8.0, "{first} {third}");
    }

    #[test]
    fn words_beside_a_pie_stay_in_its_frame() {
        let name = "Claims from enterprise partners abroad";
        let rows = serde_json::json!([["", "A"], ["Simple", 97], [name, 3]]);
        let extra = serde_json::json!({"labels":true,"box":{"x":1.0,"y":1.0,"w":2.5,"h":2.5}});
        let svg = draw("pie", rows, extra).unwrap();
        assert!(svg.contains(">from ent…<") && svg.contains(">3%<"), "{svg}");
        // In a small one a legend names them all.
        let rows = serde_json::json!([["", "A"], ["Simple", 60], ["Standard", 33], ["Complex", 7]]);
        let extra = serde_json::json!({"labels":true,"box":{"x":1.0,"y":1.0,"w":1.6,"h":1.6}});
        let svg = draw("doughnut", rows, extra).unwrap();
        for text in [">Simple<", ">Standard<", ">Complex<", ">60%<", ">33%<", ">7%<"] {
            assert!(svg.contains(text), "{text}: {svg}");
        }
        // Not with a highlight, where the other slices share a color.
        let rows = serde_json::json!([["", "A"], ["Simple", 60], ["Standard", 33], ["Complex", 7]]);
        let extra = serde_json::json!({"labels":true,"highlight":["Simple"],"box":{"x":1.0,"y":1.0,"w":1.6,"h":1.6}});
        let lit = draw("doughnut", rows, extra).unwrap();
        assert!(!lit.contains(">Standard<"), "{lit}");
        // Two slices have a color each.
        let rows = serde_json::json!([["", "A"], ["Simple claims", 60], ["Standard claims", 40]]);
        let extra = serde_json::json!({"labels":true,"highlight":["Simple claims"],"box":{"x":1.0,"y":1.0,"w":1.6,"h":1.6}});
        let two = draw("doughnut", rows, extra).unwrap();
        assert!(two.contains(">Simple claims<") && two.contains(">Standard claims<"), "{two}");
        // A legend never takes more than half of the chart.
        let mut rows = vec![serde_json::json!(["", "A"])];
        rows.extend((1..=12).map(|n| serde_json::json!([format!("A rather long name {n}"), n])));
        let extra = serde_json::json!({"labels":true,"box":{"x":1.0,"y":1.0,"w":1.8,"h":1.8}});
        let crowded = draw("pie", rows.into(), extra).unwrap();
        assert!(crowded.contains(">…<") && !crowded.contains(" A -"), "{crowded}");
        // On two lines, as one is wider than the chart.
        assert!(text_at(&svg, "Complex").1 > text_at(&svg, "Simple").1 + 10.0, "{svg}");
        assert!(text_at(&svg, "Simple").0 > 96.0, "{svg}");
    }

    #[test]
    fn an_area_breaks_at_a_gap() {
        let rows = serde_json::json!([["Q", "A"], ["Q1", 3], ["Q2", null], ["Q3", 5], ["Q4", 6]]);
        let svg = draw("area", rows, serde_json::json!({"labels":true})).unwrap();
        assert_eq!(svg.matches("fill-opacity=\"0.85\"").count(), 2, "{svg}");
        assert!(svg.contains(">6</text>"));
    }

    #[test]
    fn labels_and_axes_set_thousands_apart_and_carry_the_units() {
        let rows = serde_json::json!([["Q", "Cost"], ["Q1", 900], ["Q2", 1900.5]]);
        let labelled =
            draw("bar", rows.clone(), serde_json::json!({"labels":true,"units":"$k"})).unwrap();
        assert!(labelled.contains(">$1,900.5k</text>") && labelled.contains(">$900.0k</text>"));
        // The axis counts its own steps, so it needs no decimals.
        let axis = draw("column", rows.clone(), serde_json::json!({"units":"$k"})).unwrap();
        assert!(axis.contains(">$1,500k</text>") && axis.contains(">$0k</text>"), "{axis}");
        let percent = draw("percentColumn", rows, serde_json::json!({"units":"$k"})).unwrap();
        assert!(percent.contains(">25%</text>"), "{percent}");
    }

    /// The box of every word in a drawing that stands level.
    fn boxes(svg: &str) -> Vec<(String, [f64; 4])> {
        let read = |tag: &str, key: &str| -> Option<String> {
            Some(tag.split_once(key)?.1.split_once('"')?.0.to_string())
        };
        let size: f64 = read(svg, "font-size=\"").unwrap().parse().unwrap();
        svg.split("<text x")
            .skip(1)
            .map(|one| {
                let (tag, rest) = one.split_once('>').unwrap();
                let words = rest.split_once('<').unwrap().0.replace("&lt;", "<");
                let wide = fit::width(
                    &words,
                    fit::Type { font: "Inter", size: size * 72.0 / PX, bold: false },
                ) * PX;
                let x: f64 = tag.split('"').nth(1).unwrap().parse().unwrap();
                let y: f64 = read(tag, " y=\"").unwrap().parse().unwrap();
                let left = match read(tag, "text-anchor=\"").as_deref() {
                    Some("middle") => x - wide / 2.0,
                    Some("end") => x - wide,
                    _ => x,
                };
                (words, [left, y - size * 0.72, left + wide, y])
            })
            .collect()
    }

    #[test]
    fn no_word_of_a_chart_lies_on_another_or_leaves_the_chart() {
        let bridge = serde_json::json!([
            ["", "$"],
            ["Revenue 2025", 1240000],
            ["New customers", 185000],
            ["Price changes", 62000],
            ["Lost customers", -140000],
            ["Exchange rates", -23000],
            ["Revenue 2026", "total"]
        ]);
        let parts = serde_json::json!([
            ["", "Motor", "Home", "Travel", "Pet"],
            ["2024", 1240000, 810000, 130000, 42000],
            ["2025", 1310000, 890000, 150000, 55000],
            ["2026", 1390000, 930000, 170000, 1]
        ]);
        let close = serde_json::json!([
            ["", "Plan", "Actual", "Last year"],
            ["Q1", 62, 58, 55],
            ["Q2", 64, 60, 61],
            ["Q3", 66, 65, 63],
            ["Q4", 71, 68, 69]
        ]);
        let loss = serde_json::json!([["", "A", "B"], ["North", 12.5, -3.2], ["South", -8.4, 4.1]]);
        let cases = [
            ("waterfall", &bridge),
            ("funnel", &bridge),
            ("column", &bridge),
            ("bar", &bridge),
            ("pie", &bridge),
            ("column", &parts),
            ("bar", &parts),
            ("stackedColumn", &parts),
            ("stackedBar", &parts),
            ("percentColumn", &parts),
            ("percentBar", &parts),
            ("area", &parts),
            ("combo", &parts),
            ("line", &close),
            ("combo", &close),
            ("area", &close),
            ("stackedColumn", &loss),
            ("bar", &loss),
            ("line", &loss),
            ("scatter", &close),
            ("bubble", &close),
        ];
        for (w, h) in [(6.0, 4.0), (4.0, 2.6)] {
            for (kind, rows) in cases {
                let extra = serde_json::json!({"labels":true,"box":{"x":1.0,"y":1.0,"w":w,"h":h}});
                let svg = draw(kind, rows.clone(), extra).unwrap();
                let all = boxes(&svg);
                for (i, (words, a)) in all.iter().enumerate() {
                    let inside = a[0] >= PX - 1.0
                        && a[2] <= (1.0 + w) * PX + 1.0
                        && a[1] >= PX - 1.0
                        && a[3] <= (1.0 + h) * PX + 1.0;
                    assert!(inside, "{kind} {w}: {words} {a:?}");
                    for (other, b) in &all[i + 1..] {
                        let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
                        assert!(apart, "{kind} {w}: {words} on {other}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_line_of_another_size_has_a_scale_of_its_own() {
        let rows =
            serde_json::json!([["", "Claims", "Ratio"], ["Q1", 12400, 0.63], ["Q2", 18900, 0.57]]);
        let height = |extra: serde_json::Value| {
            let svg = draw("combo", rows.clone(), extra).unwrap();
            let end = svg.find("\" fill=\"none\"").expect(&svg);
            let line = &svg[svg[..end].rfind('"').unwrap() + 1..end];
            let numbers: Vec<f64> = line
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter_map(|n| n.parse().ok())
                .collect();
            assert_eq!(numbers.len(), 4, "{line}");
            (numbers[1] - numbers[3]).abs()
        };
        assert!(height(serde_json::json!({"labels":true})) > 10.0);
        assert!(height(serde_json::json!({"labels":true,"secondScale":false})) < 0.1);
    }

    #[test]
    fn a_line_over_columns_that_go_down_keeps_a_scale_of_its_size() {
        let rows =
            serde_json::json!([["", "Change", "Ratio"], ["Q1", -400, 0.3], ["Q2", -900, 0.6]]);
        for labels in [true, false] {
            let extra = serde_json::json!({"labels":labels,"secondScale":true});
            let svg = draw("combo", rows.clone(), extra).unwrap();
            assert!(!svg.contains("000,000"), "{svg}");
            assert!(svg.contains(if labels { ">0.6<" } else { ">1<" }), "{svg}");
        }
    }

    #[test]
    fn a_number_never_stands_past_another_line_and_has_its_color() {
        let rows = serde_json::json!([
            ["", "Low", "Base", "High"],
            ["2026", 100, 100, 100],
            ["2027", 104, 108, 113],
            ["2028", 107, 117, 129],
            ["2029", 109, 126, 147]
        ]);
        let (rect, chart) = laid("line", rows, serde_json::json!({"labels":true}));
        let theme = Theme::neutral();
        let drawn = drawn(&rect, &chart, &theme).unwrap();
        let base = drawn.put(1, 2).unwrap();
        // From above its point it moves down no further than the line under it.
        assert!(!base.shown || base.by.1 < 1.0, "{base:?}");
        let ink = |s| drawn.put(s, 3).unwrap().ink.clone();
        assert!(ink(0) != ink(1) && ink(1) != ink(2));
        assert!((0..3).all(|s| deck_model::layout::contrast(&ink(s), &theme.background) >= 4.5));
    }

    #[test]
    fn the_large_parts_of_a_stack_all_have_their_number_in_them() {
        let rows = serde_json::json!([
            ["", "Licenses", "Cloud", "Support", "Training"],
            ["2023", 320000, 140000, 45000, 8000],
            ["2024", 335000, 210000, 52000, 12000],
            ["2025", 310000, 290000, 61000, 15000],
            ["2026", 298000, 370000, 66000, 11000]
        ]);
        let extra = serde_json::json!({"labels":true,"units":"$",
            "box":{"x":1.0,"y":1.0,"w":5.9,"h":4.2}});
        let (rect, chart) = laid("stackedColumn", rows, extra);
        let theme = Theme::neutral();
        let drawn = drawn(&rect, &chart, &theme).unwrap();
        for put in &drawn.puts {
            assert!(put.shown, "{put:?}");
            // Only the thin part at the top has its number at its side.
            assert_eq!(put.by.0.abs() > 1.0, put.series == 3, "{put:?}");
        }
        assert_eq!(drawn.puts.len(), 16);
    }

    #[test]
    fn upright_numbers_leave_the_columns_half_of_the_height() {
        let rows = serde_json::json!([
            ["", "Revenue", "Cost"],
            ["2023", 1240000, 1010000],
            ["2024", 1310000, 1130000],
            ["2025", 1480000, 1190000],
            ["2026", 1620000, 1240000]
        ]);
        for h in [1.4, 1.8, 2.4, 4.0] {
            let extra = serde_json::json!({"labels":true,"units":"$",
                "box":{"x":1.0,"y":1.0,"w":5.0,"h":h}});
            let svg = draw("column", rows.clone(), extra).unwrap();
            let tallest = svg
                .split("height=\"")
                .skip(1)
                .map(|t| t.split('"').next().unwrap().parse::<f64>().unwrap())
                .fold(0.0, f64::max);
            assert!(tallest > h * PX * 0.3, "{h}: {tallest}");
        }
    }

    #[test]
    fn a_number_over_a_target_line_does_not_touch_it() {
        let rows = serde_json::json!([["", "A"], ["Q1", 420], ["Q2", 438], ["Q3", 455]]);
        let extra = serde_json::json!({"labels":true,"targets":[{"value":450,"label":"Plan"}]});
        let svg = draw("column", rows, extra).unwrap();
        let line = svg.split("<line ").find(|l| l.contains("stroke-dasharray")).unwrap();
        let y: f64 =
            line.split("y1=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
        for n in ["420", "438", "455"] {
            let at = text_at(&svg, n).1;
            assert!(at < y - 3.0 || at > y + 14.0, "{n}: {at} {y}");
        }
    }

    #[test]
    fn the_numbers_of_columns_keep_off_the_line_over_them() {
        let rows = serde_json::json!([
            ["", "Actual", "Plan"],
            ["Q1", 98, 100],
            ["Q2", 104, 105],
            ["Q3", 121, 115],
            ["Q4", 133, 130]
        ]);
        let svg = draw("combo", rows, serde_json::json!({"labels":true})).unwrap();
        let muted = Theme::neutral().muted;
        for n in ["98", "104", "121", "133"] {
            assert_ne!(text_at(&svg, n).2, muted, "{n} stands in its column");
        }
        // Those of the line are not on top of a column that is taller than the plan.
        let ground = format!("fill=\"{}\"", Theme::neutral().background);
        let plates =
            svg.split("<rect").skip(1).filter(|r| r.split('>').next().unwrap().contains(&ground));
        assert_eq!(plates.count(), 2, "{svg}");
    }

    #[test]
    fn no_number_stands_halfway_between_two_bars() {
        let rows = serde_json::json!([
            ["", "Licenses", "Cloud", "Support"],
            ["2023", 320000, 140000, 45000],
            ["2024", 335000, 210000, 52000],
            ["2025", 310000, 290000, 61000],
            ["2026", 298000, 370000, 66000]
        ]);
        let small = serde_json::json!({"labels":true,"units":"$",
            "box":{"x":1.0,"y":1.0,"w":5.9,"h":1.4}});
        let svg = draw("stackedBar", rows.clone(), small).unwrap();
        assert!(svg.contains(">$370,000<") && !svg.contains(">$52,000<"), "{svg}");
        let large = serde_json::json!({"labels":true,"units":"$",
            "box":{"x":1.0,"y":1.0,"w":5.9,"h":4.5}});
        assert!(draw("stackedBar", rows, large).unwrap().contains(">$52,000<"));
    }

    #[test]
    fn the_largest_area_is_behind_the_others() {
        let rows = serde_json::json!([["", "Net", "Gross"], ["2025", 62, 95], ["2026", 71, 110]]);
        let (rect, chart) = laid("area", rows, serde_json::json!({}));
        let theme = Theme::neutral();
        let mut svg = String::new();
        super::chart(&mut svg, &rect, &chart, &theme).unwrap();
        let colors = Colors::new(&chart, &theme);
        let at = |s: usize| svg.rfind(&format!("fill=\"{}\"", colors.series(s))).unwrap();
        assert!(at(1) < at(0), "{svg}");
        assert!(svg.find(">Gross<") < svg.find(">Net<"), "{svg}");
    }

    #[test]
    fn what_has_no_room_is_said() {
        let names: Vec<_> = (0..30)
            .map(|i| serde_json::json!([format!("Region number {i} of the country"), 1234567 + i]))
            .collect();
        let mut rows = vec![serde_json::json!(["", "A"])];
        rows.extend(names);
        let chart_of = |rows: serde_json::Value| {
            use deck_model::layout::{ItemKind, lay_out, neutral_layouts};
            let slide = serde_json::from_value(serde_json::json!({"id":"s","layout":"blank",
                "elements":[{"id":"c","box":{"x":1.0,"y":1.0,"w":4.0,"h":2.0},"type":"chart",
                    "chart":"column","labels":true,"data":{"rows":rows}}]}));
            let theme = Theme::neutral();
            let scene =
                lay_out(&slide.unwrap(), &neutral_layouts(), &theme, &|_: &str| Err(String::new()));
            let item = scene.items.last().unwrap();
            let ItemKind::Chart(c) = &item.kind else { panic!("{:?}", scene.notes) };
            crowding(&item.rect, c, &theme)
        };
        let said = chart_of(serde_json::json!(rows));
        assert!(said.iter().any(|s| s.contains("no room")), "{said:?}");
        let said = chart_of(serde_json::json!([["", "A"], ["Q1", 1], ["Q2", 2]]));
        assert!(said.is_empty(), "{said:?}");
    }
}
