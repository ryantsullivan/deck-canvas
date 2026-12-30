//! Native PowerPoint charts. Each chart part holds its data as a cache, and points at an embedded
//! workbook with the same data, so PowerPoint draws it at once and "Edit Data" opens the numbers.

use std::fmt::Write;

use deck_model::layout::{ChartScene, Theme, contrast, luminance, mix};
use deck_model::model::{ChartKind, Rect};
use deck_model::numbers::NumberFormat;

use crate::derived::StepKind;
use crate::overlays::Overlay;
use crate::svg_axes::{Names, Scale};
use crate::svg_bars::{AREA_OPACITY, Put};
use crate::svg_chart::{Drawn, painted};
use crate::svg_pie::{Slices, part_code};
use crate::xlsx::{self, Cell, column};
use crate::xml::{DECL, esc, hex};
use crate::{chart_points, chart_steps, svg_chart};

const NS: &str = "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";

/// The space between a funnel's bars, as a share of a bar.
pub(crate) const FUNNEL_GAP: f64 = 0.25;

/// The chart's data as the embedded workbook: categories down column A, a series per column.
pub fn workbook(chart: &ChartScene) -> anyhow::Result<Vec<u8>> {
    match chart.spec.chart {
        ChartKind::Waterfall => return chart_steps::waterfall_book(chart),
        ChartKind::Funnel => return chart_steps::funnel_book(chart),
        _ => {}
    }
    let mut rows = vec![
        std::iter::once(Cell::Empty)
            .chain(chart.series.iter().map(|s| Cell::Text(s.name.clone())))
            .collect::<Vec<_>>(),
    ];
    for (i, category) in chart.categories.iter().enumerate() {
        let mut row = vec![Cell::Text(category.clone())];
        for series in &chart.series {
            row.push(match series.values.get(i).copied().flatten() {
                Some(v) => Cell::Number(v),
                None => Cell::Empty,
            });
        }
        rows.push(row);
    }
    xlsx::workbook(&rows)
}

pub(crate) fn solid(color: &str) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(color))
}

fn fill_sp(color: &str) -> String {
    format!("<c:spPr>{}<a:ln><a:noFill/></a:ln></c:spPr>", solid(color))
}

fn area_sp(color: &str) -> String {
    format!(
        "<c:spPr><a:solidFill><a:srgbClr val=\"{}\"><a:alpha val=\"{}\"/></a:srgbClr></a:solidFill>\
<a:ln><a:noFill/></a:ln></c:spPr>",
        hex(color),
        (AREA_OPACITY * 100_000.0) as i64
    )
}

fn line_sp(color: &str) -> String {
    format!("<c:spPr><a:ln w=\"28575\" cap=\"rnd\">{}<a:round/></a:ln></c:spPr>", solid(color))
}

/// How labels look: their ink, whether they stand on a plate of the background, for where they may lie
/// on a color of any kind, and what `<a:bodyPr>` says of them.
fn label_look(theme: &Theme, ink: &str, plate: bool, body: &str) -> String {
    let ground = if plate { solid(&theme.background) } else { "<a:noFill/>".into() };
    format!(
        "<c:spPr>{ground}<a:ln><a:noFill/></a:ln></c:spPr><c:txPr><a:bodyPr{body} wrap=\"none\"/><a:lstStyle/><a:p><a:pPr>\
<a:defRPr>{}</a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>",
        solid(ink)
    )
}

/// How far a label goes from where it would be, given in pixels, in a chart of the size of `rect`.
fn moved_by((x, y): (f64, f64), rect: &Rect) -> String {
    let (x, y) = share_of((x, y), rect);
    format!(
        "<c:layout><c:manualLayout><c:x val=\"{x:.5}\"/><c:y val=\"{y:.5}\"/></c:manualLayout></c:layout>"
    )
}

/// Pixels as shares of a chart's width and height.
pub(crate) fn share_of((x, y): (f64, f64), rect: &Rect) -> (f64, f64) {
    (x / crate::svg::PX / rect.w, y / crate::svg::PX / rect.h)
}

const LABEL_EXT: &str = "uri=\"{CE6537A1-D6FC-4f65-9D91-7224C49458BB}\" \
xmlns:c15=\"http://schemas.microsoft.com/office/drawing/2012/chart\"";

/// A slice's name on the lines it has on the slide, and its number as a field, which follows the data.
fn said((names, number): &(Vec<String>, String), index: usize, values: bool, ink: &str) -> String {
    let look = format!("<a:rPr lang=\"en-US\">{}</a:rPr>", solid(ink));
    let mut runs = String::new();
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            runs.push_str("</a:p><a:p>");
        }
        if !name.is_empty() {
            let _ = write!(runs, "<a:r>{look}<a:t>{}</a:t></a:r>", esc(name));
        }
    }
    format!(
        "<c:tx><c:rich><a:bodyPr wrap=\"none\"/><a:lstStyle/><a:p>{runs}\
<a:fld id=\"{{7A2C1A7E-0000-4000-8000-{index:012X}}}\" type=\"{}\">{look}<a:pPr/><a:t>{}</a:t></a:fld>\
</a:p></c:rich></c:tx>",
        if values { "VALUE" } else { "PERCENTAGE" },
        esc(number)
    )
}

/// The labels of one series of bars, lines or areas, each where the slide has it. `ink` is what most of
/// them are written in, and `side` is the `<c:dLblPos>` they are placed from.
fn point_labels(
    colors: &Colors,
    series: usize,
    drawn: &Drawn,
    rect: &Rect,
    (ink, plate): (&str, bool),
    side: &str,
) -> String {
    let (chart, theme) = (colors.chart, colors.theme);
    if !chart.spec.labels {
        return String::new();
    }
    let body = if drawn.fit.turned { " rot=\"-5400000\" vert=\"horz\"" } else { "" };
    let numbers = chart.numbers_of(series);
    let mut each = String::new();
    for c in 0..chart.categories.len() {
        let Some(put) = drawn.put(series, c) else { continue };
        if !put.shown {
            let _ = write!(each, "<c:dLbl><c:idx val=\"{c}\"/><c:delete val=\"1\"/></c:dLbl>");
            continue;
        }
        let value = chart.series[series].values.get(c).copied().flatten().unwrap_or(0.0);
        let own = numbers.of_one(value);
        if !moved(put) && put.plate == plate && put.ink == ink && own == numbers {
            continue;
        }
        let place = if moved(put) { moved_by(put.by, rect) } else { String::new() };
        let _ = write!(
            each,
            "<c:dLbl><c:idx val=\"{c}\"/>{place}<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>{}{side}\
<c:showLegendKey val=\"0\"/><c:showVal val=\"1\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/>\
<c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/></c:dLbl>",
            esc(&own.code()),
            label_look(theme, &put.ink, put.plate, body)
        );
    }
    // No line from a number to the bar or point it is for.
    let end = format!(
        "<c:extLst><c:ext {LABEL_EXT}><c15:showLeaderLines val=\"0\"/></c:ext></c:extLst></c:dLbls>"
    );
    labels(false, false, &numbers, &format!("{}{side}", label_look(theme, ink, plate, body)))
        .replacen("<c:dLbls>", &format!("<c:dLbls>{each}"), 1)
        .replacen("</c:dLbls>", &end, 1)
}

/// Whether a number stands somewhere else than where PowerPoint would have it.
pub(crate) fn moved(put: &Put) -> bool {
    put.by.0.abs() > 0.5 || put.by.1.abs() > 0.5
}

/// The labels of a series, with its values written as `format` says, when they show. `look` is what
/// they say of their own look and place.
fn labels(show_percent: bool, show_category: bool, format: &NumberFormat, look: &str) -> String {
    let code = if show_percent { "0%".into() } else { esc(&format.code()) };
    format!(
        "<c:dLbls><c:numFmt formatCode=\"{code}\" sourceLinked=\"0\"/>{look}<c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"{}\"/>\
<c:showSerName val=\"0\"/><c:showPercent val=\"{}\"/><c:showBubbleSize val=\"0\"/></c:dLbls>",
        u8::from(!show_percent),
        u8::from(show_category),
        u8::from(show_percent)
    )
}

/// Whether light text reads better than dark text on a `#rrggbb` fill (relative luminance).
pub(crate) fn dark(color: &str) -> bool {
    // The luminance where contrast with white equals contrast with black.
    luminance(color) < 0.179
}

/// What every series kind shares: its name, then (after the kind's own look) its categories and
/// values, each with the cache PowerPoint draws from.
struct Ser<'a> {
    chart: &'a ChartScene,
    index: usize,
    /// Its place among the series of the file, some of which draw another one again.
    order: usize,
}

impl Ser<'_> {
    fn head(&self) -> String {
        let s = &self.chart.series[self.index];
        format!(
            "<c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f>\
<c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>{name}</c:v></c:pt></c:strCache>\
</c:strRef></c:tx>",
            i = self.order,
            col = column(self.index + 1),
            name = esc(&s.name)
        )
    }

    fn data(&self) -> String {
        let chart = self.chart;
        let n = chart.categories.len();
        let last = n + 1;
        let mut out = format!(
            "<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${last}</c:f><c:strCache><c:ptCount val=\"{n}\"/>"
        );
        for (i, c) in chart.categories.iter().enumerate() {
            let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(c));
        }
        let col = column(self.index + 1);
        let _ = write!(
            out,
            "</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${last}</c:f>\
<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{n}\"/>"
        );
        for (i, v) in chart.series[self.index].values.iter().enumerate().take(n) {
            if let Some(v) = v.filter(|v| v.is_finite()) {
                let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>");
            }
        }
        out.push_str("</c:numCache></c:numRef></c:val>");
        out
    }
}

/// The colour of each series, and of each highlighted point. A chart with highlights draws its
/// series quiet, and the highlighted categories and series in the accent.
pub(crate) struct Colors<'a> {
    pub(crate) chart: &'a ChartScene,
    pub(crate) theme: &'a Theme,
    /// How the chart writes its values.
    pub(crate) numbers: NumberFormat,
}

impl<'a> Colors<'a> {
    pub(crate) fn new(chart: &'a ChartScene, theme: &'a Theme) -> Self {
        Colors { chart, theme, numbers: chart.numbers() }
    }

    /// An area is one shape, so it has no points to pick out, only whole series.
    pub(crate) fn highlighting(&self) -> bool {
        !self.chart.spec.highlight.is_empty()
            && (self.chart.spec.chart != ChartKind::Area
                || (0..self.chart.series.len()).any(|i| self.named(i)))
    }

    /// Whether a whole series is picked out.
    fn named(&self, index: usize) -> bool {
        let series = &self.chart.series;
        series.len() > 1
            && series.get(index).is_some_and(|s| self.chart.spec.highlight.contains(&s.name))
    }

    pub(crate) fn series(&self, index: usize) -> String {
        if self.highlighting() {
            return if self.named(index) { self.theme.accent.clone() } else { self.quiet() };
        }
        let colors = &self.chart.colors;
        if colors.is_empty() {
            self.theme.accent.clone()
        } else {
            colors[index % colors.len()].clone()
        }
    }

    /// What the numbers of a line or an area are written in: its own color where there are several,
    /// as dark as it takes to read, so that nobody takes one for another's.
    pub(crate) fn number_ink(&self, index: usize) -> String {
        if self.chart.series.len() < 2 {
            return self.theme.muted.clone();
        }
        let (own, ground) = (self.series(index), &self.theme.background);
        let mut shares = (0..10).map(|i| mix(&own, &self.theme.text, f64::from(i) / 10.0));
        shares.find(|c| contrast(c, ground) >= 4.5).unwrap_or_else(|| self.theme.text.clone())
    }

    /// Whether a category is picked out.
    pub(crate) fn picked(&self, category: usize) -> bool {
        let name = self.chart.categories.get(category);
        name.is_some_and(|c| self.chart.spec.highlight.iter().any(|h| h == c))
    }

    /// The colour of a waterfall's bar.
    pub(crate) fn step(&self, kind: StepKind, category: usize) -> String {
        if self.highlighting() {
            return if self.picked(category) { self.theme.accent.clone() } else { self.quiet() };
        }
        match kind {
            StepKind::Total => self.theme.structure.clone(),
            StepKind::Rise => self.series(0),
            StepKind::Fall => {
                let colors = &self.chart.colors;
                colors.get(4).or(colors.get(1)).unwrap_or(&self.theme.muted).clone()
            }
        }
    }

    pub(crate) fn quiet(&self) -> String {
        self.chart.colors.get(3).cloned().unwrap_or_else(|| self.theme.muted.clone())
    }

    /// `<c:dPt>` for each highlighted category: an accent fill on a bar, an accent marker on a
    /// line (a point's own outline on a line series would restyle the segment leading to it).
    fn points(&self, bar: bool) -> String {
        let mut out = String::new();
        for (i, c) in self.chart.categories.iter().enumerate() {
            if self.chart.spec.highlight.iter().any(|h| h == c) {
                let look = if bar {
                    format!(
                        "<c:invertIfNegative val=\"0\"/><c:bubble3D val=\"0\"/>{}",
                        fill_sp(&self.theme.accent)
                    )
                } else {
                    format!(
                        "<c:marker><c:symbol val=\"circle\"/><c:size val=\"7\"/>{}</c:marker><c:bubble3D val=\"0\"/>",
                        fill_sp(&self.theme.accent)
                    )
                };
                let _ = write!(out, "<c:dPt><c:idx val=\"{i}\"/>{look}</c:dPt>");
            }
        }
        out
    }
}

pub(crate) const CAT_AX: u32 = 500_000_001;
pub(crate) const VAL_AX: u32 = 500_000_002;
/// The axes of lines with a scale of their own.
const LINE_CAT_AX: u32 = 500_000_003;
const LINE_VAL_AX: u32 = 500_000_004;

/// The axes of a chart with categories.
pub(crate) struct Axes {
    pub(crate) horizontal: bool,
    /// The format code of the values.
    pub(crate) format: String,
    pub(crate) hide_values: bool,
    /// Holds the value axis at zero, as the canvas draws it; left alone, PowerPoint starts the axis
    /// near close values.
    pub(crate) from_zero: bool,
    /// The ends and the step of the value axis, when something drawn over the chart depends on them.
    pub(crate) fixed: Option<(f64, f64, f64)>,
    /// No line and no gridlines, only the names.
    pub(crate) bare: bool,
    /// Lines across the plot at the values.
    pub(crate) grid: bool,
    /// How the names stand.
    pub(crate) names: Names,
    /// What the values count, where there are two scales.
    pub(crate) title: Option<String>,
}

impl Axes {
    pub(crate) fn xml(&self, theme: &Theme) -> String {
        let horizontal = self.horizontal;
        let (min, major) = match self.fixed {
            Some(ends) => held_axis(ends),
            None if self.from_zero => ("<c:min val=\"0\"/>".to_string(), String::new()),
            None => Default::default(),
        };
        let (cat_pos, val_pos) = if horizontal { ("l", "b") } else { ("b", "l") };
        // Bars read top to bottom in the order of the data.
        let (orientation, val_crosses) =
            if horizontal { ("maxMin", "max") } else { ("minMax", "autoZero") };
        let axis_line = if self.bare {
            "<c:spPr><a:ln><a:noFill/></a:ln></c:spPr>".to_string()
        } else {
            format!("<c:spPr><a:ln w=\"9525\">{}</a:ln></c:spPr>", solid(&theme.structure))
        };
        // They would run through the numbers of the points.
        let grid = if self.bare || self.hide_values || !self.grid {
            String::new()
        } else {
            format!(
                "<c:majorGridlines><c:spPr><a:ln w=\"6350\"><a:solidFill><a:srgbClr val=\"{}\">\
<a:alpha val=\"20000\"/></a:srgbClr></a:solidFill></a:ln></c:spPr></c:majorGridlines>",
                hex(&theme.structure)
            )
        };
        let format = esc(&self.format);
        let turn = if self.names.tilted { "-2700000" } else { "0" };
        let names = format!(
            "<c:txPr><a:bodyPr rot=\"{turn}\" vert=\"horz\"/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr>\
<a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>"
        );
        let skip = match self.names.every {
            0 | 1 => String::new(),
            n => format!("<c:tickLblSkip val=\"{n}\"/>"),
        };
        let title = self.title.as_deref().map(upright_title).unwrap_or_default();
        format!(
            "<c:catAx><c:axId val=\"{CAT_AX}\"/><c:scaling><c:orientation val=\"{orientation}\"/></c:scaling>\
<c:delete val=\"0\"/><c:axPos val=\"{cat_pos}\"/><c:numFmt formatCode=\"General\" sourceLinked=\"0\"/>\
<c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"low\"/>{axis_line}{names}\
<c:crossAx val=\"{VAL_AX}\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/>\
<c:lblOffset val=\"100\"/>{skip}<c:noMultiLvlLbl val=\"0\"/></c:catAx>\
<c:valAx><c:axId val=\"{VAL_AX}\"/><c:scaling><c:orientation val=\"minMax\"/>{min}</c:scaling>\
<c:delete val=\"{hide}\"/><c:axPos val=\"{val_pos}\"/>{grid}{title}\
<c:numFmt formatCode=\"{format}\" sourceLinked=\"0\"/><c:majorTickMark val=\"none\"/>\
<c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:spPr><a:ln><a:noFill/></a:ln></c:spPr>\
<c:crossAx val=\"{CAT_AX}\"/><c:crosses val=\"{val_crosses}\"/><c:crossBetween val=\"between\"/>{major}</c:valAx>",
            hide = u8::from(self.hide_values),
        )
    }
}

/// The ends of a value axis and its step, in the two places an axis has them.
pub(crate) fn held_axis((min, max, step): (f64, f64, f64)) -> (String, String) {
    (
        format!("<c:max val=\"{max}\"/><c:min val=\"{min}\"/>"),
        format!("<c:majorUnit val=\"{step}\"/>"),
    )
}

/// What an axis counts, beside it, read from the bottom to the top.
fn upright_title(name: &str) -> String {
    format!(
        "<c:title><c:tx><c:rich><a:bodyPr rot=\"-5400000\" vert=\"horz\"/><a:lstStyle/><a:p><a:pPr><a:defRPr b=\"0\"/></a:pPr>\
<a:r><a:rPr lang=\"en-US\" b=\"0\"/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>",
        esc(name)
    )
}

/// The axes of lines with a scale of their own: their values on the right, and names nobody sees.
fn line_axes(format: &str, hidden: bool, fixed: Option<Scale>, title: &str) -> String {
    let (ends, major) = fixed.map(|s| held_axis((s.min, s.max, s.step))).unwrap_or_default();
    let title = if hidden { String::new() } else { upright_title(title) };
    format!(
        "<c:valAx><c:axId val=\"{LINE_VAL_AX}\"/><c:scaling><c:orientation val=\"minMax\"/>{ends}</c:scaling>\
<c:delete val=\"0\"/><c:axPos val=\"r\"/>{title}<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>\
<c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"{}\"/>\
<c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:crossAx val=\"{LINE_CAT_AX}\"/><c:crosses val=\"max\"/>\
<c:crossBetween val=\"between\"/>{major}</c:valAx>\
<c:catAx><c:axId val=\"{LINE_CAT_AX}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>\
<c:delete val=\"1\"/><c:axPos val=\"b\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/>\
<c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{LINE_VAL_AX}\"/><c:crosses val=\"autoZero\"/>\
<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>",
        esc(format),
        // One that is deleted loses its scale in some programs.
        if hidden { "none" } else { "nextTo" },
    )
}

pub(crate) fn ax_ids() -> String {
    format!("<c:axId val=\"{CAT_AX}\"/><c:axId val=\"{VAL_AX}\"/>")
}

fn bar_group(
    colors: &Colors,
    series: &[usize],
    dir: &str,
    grouping: &str,
    drawn: &Drawn,
    rect: &Rect,
) -> String {
    let (chart, theme) = (colors.chart, colors.theme);
    let mut out = format!(
        "<c:barChart><c:barDir val=\"{dir}\"/><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>"
    );
    for &i in series {
        let ser = Ser { chart, index: i, order: i };
        let color = colors.series(i);
        let ink = match grouping {
            "clustered" => &theme.muted,
            _ if dark(&color) => &theme.background,
            _ => &theme.text,
        };
        let _ = write!(
            out,
            "<c:ser>{}{}<c:invertIfNegative val=\"0\"/>{}{}{}</c:ser>",
            ser.head(),
            fill_sp(&color),
            colors.points(true),
            point_labels(colors, i, drawn, rect, (ink, false), ""),
            ser.data()
        );
    }
    // Side by side, the bars of a cluster touch, as on the slide.
    let overlap = if grouping == "clustered" { "0" } else { "100" };
    let _ = write!(
        out,
        "<c:gapWidth val=\"{}\"/><c:overlap val=\"{overlap}\"/>{}</c:barChart>",
        (drawn.fit.gap * 100.0).round(),
        ax_ids()
    );
    out
}

/// Lines, which may run over columns, with a scale of their own or not.
fn line_group(
    colors: &Colors,
    series: &[usize],
    own_scale: bool,
    drawn: &Drawn,
    rect: &Rect,
) -> String {
    let chart = colors.chart;
    let mut out =
        "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>".to_string();
    for &i in series {
        let ser = Ser { chart, index: i, order: i };
        let ink = colors.number_ink(i);
        let ink = (ink.as_str(), false);
        let _ = write!(
            out,
            "<c:ser>{}{}<c:marker><c:symbol val=\"none\"/></c:marker>{}{}{}<c:smooth val=\"0\"/></c:ser>",
            ser.head(),
            line_sp(&colors.series(i)),
            colors.points(false),
            point_labels(colors, i, drawn, rect, ink, "<c:dLblPos val=\"t\"/>"),
            ser.data()
        );
    }
    let ids = match own_scale {
        true => format!("<c:axId val=\"{LINE_CAT_AX}\"/><c:axId val=\"{LINE_VAL_AX}\"/>"),
        false => ax_ids(),
    };
    let _ = write!(out, "<c:marker val=\"1\"/>{ids}</c:lineChart>");
    out
}

/// Areas. Their numbers belong to lines nobody sees along their edges, because the numbers of an area
/// itself stand halfway down in it, where another area may lie.
fn area_group(colors: &Colors, series: &[usize], drawn: &Drawn, rect: &Rect) -> String {
    let chart = colors.chart;
    let mut out =
        "<c:areaChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>".to_string();
    for (order, i) in painted(chart).into_iter().enumerate() {
        let ser = Ser { chart, index: i, order };
        let look = area_sp(&colors.series(i));
        let _ = write!(out, "<c:ser>{}{look}{}</c:ser>", ser.head(), ser.data());
    }
    let _ = write!(out, "{}</c:areaChart>", ax_ids());
    if !chart.spec.labels {
        return out;
    }
    out.push_str("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>");
    for &i in series {
        let ser = Ser { chart, index: i, order: series.len() + i };
        let ink = colors.number_ink(i);
        let ink = (ink.as_str(), true);
        let _ = write!(
            out,
            "<c:ser>{}<c:spPr><a:ln w=\"28575\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>\
{}{}<c:smooth val=\"0\"/></c:ser>",
            ser.head(),
            point_labels(colors, i, drawn, rect, ink, "<c:dLblPos val=\"t\"/>"),
            ser.data()
        );
    }
    let _ = write!(out, "<c:marker val=\"1\"/>{}</c:lineChart>", ax_ids());
    out
}

fn pie_group(
    chart: &ChartScene,
    colors: &Colors,
    doughnut: bool,
    drawn: &Drawn,
    rect: &Rect,
) -> String {
    let slices = drawn.slices.as_ref();
    let named = drawn.fit.named;
    let values = &chart.series[0].values;
    let whole: f64 = values.iter().flatten().filter(|v| v.is_finite()).map(|v| v.max(0.0)).sum();
    let tag = if doughnut { "doughnutChart" } else { "pieChart" };
    let ser = Ser { chart, index: 0, order: 0 };
    let mut points = String::new();
    let mut slice_colors = Vec::new();
    for (i, c) in chart.categories.iter().enumerate() {
        let color = if colors.highlighting() {
            if chart.spec.highlight.iter().any(|h| h == c) {
                colors.theme.accent.clone()
            } else {
                colors.quiet()
            }
        } else {
            colors.series(i)
        };
        // White edges keep the slices apart.
        let _ = write!(
            points,
            "<c:dPt><c:idx val=\"{i}\"/><c:bubble3D val=\"0\"/><c:spPr>{}<a:ln w=\"12700\">{}</a:ln></c:spPr></c:dPt>",
            solid(&color),
            solid(&colors.theme.background)
        );
        slice_colors.push(color);
    }
    // Each slice's label takes the text colour that reads on that slice.
    let lbls = if chart.spec.labels {
        // A label with a look of its own takes nothing from the ones around it, its format either.
        let mut each = String::new();
        for (i, color) in slice_colors.iter().enumerate() {
            let value = values.get(i).copied().flatten().unwrap_or(0.0);
            if value <= 0.0 {
                // Nothing to see, so nothing to say.
                let _ = write!(each, "<c:dLbl><c:idx val=\"{i}\"/><c:delete val=\"1\"/></c:dLbl>");
                continue;
            }
            let code = match chart.values {
                true => esc(&colors.numbers.of_one(value).code()),
                false => esc(part_code(value / whole)),
            };
            let number = format!("<c:numFmt formatCode=\"{code}\" sourceLinked=\"0\"/>");
            let ink = if dark(color) { &colors.theme.background } else { &colors.theme.text };
            // The words of a thin slice go beside the pie, on one line.
            let moved = slices.and_then(|s| s.beside.iter().find(|b| b.slice == i));
            let (place, look, apart) = match moved {
                None => (String::new(), label_look(colors.theme, ink, false, ""), ""),
                Some(b) => (
                    moved_by(b.by, rect)
                        + &b.lines.as_ref().map_or(String::new(), |lines| {
                            said(lines, i, chart.values, &colors.theme.muted)
                        }),
                    label_look(colors.theme, &colors.theme.muted, false, ""),
                    "<c:separator> </c:separator>",
                ),
            };
            let field = match moved.and_then(|b| b.lines.as_ref()) {
                Some(_) => format!(
                    "<c:extLst><c:ext {LABEL_EXT}><c15:dlblFieldTable/><c15:showDataLabelsRange val=\"0\"/>\
</c:ext></c:extLst>"
                ),
                None => String::new(),
            };
            let side = if doughnut { "" } else { "<c:dLblPos val=\"ctr\"/>" };
            let _ = write!(
                each,
                "<c:dLbl><c:idx val=\"{i}\"/>{place}{number}{look}{side}\
<c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"{}\"/><c:showSerName val=\"0\"/>\
<c:showPercent val=\"{}\"/><c:showBubbleSize val=\"0\"/>{apart}{field}</c:dLbl>",
                u8::from(chart.values),
                u8::from(named),
                u8::from(!chart.values)
            );
        }
        labels(!chart.values, named, &colors.numbers, "")
            .replacen("<c:dLbls>", &format!("<c:dLbls>{each}"), 1)
            .replacen("</c:dLbls>", "<c:showLeaderLines val=\"0\"/></c:dLbls>", 1)
    } else {
        String::new()
    };
    let hole = if doughnut { "<c:holeSize val=\"55\"/>" } else { "" };
    format!(
        "<c:{tag}><c:varyColors val=\"1\"/><c:ser>{}{points}{lbls}{}</c:ser>\
<c:firstSliceAng val=\"0\"/>{hole}</c:{tag}>",
        ser.head(),
        ser.data()
    )
}

/// What the file holds where the slide has it, for the numbers to be there too.
#[derive(Clone, Copy, Default)]
pub(crate) struct Held {
    /// The frame of the plot.
    pub(crate) plot: bool,
    /// The ends of the value axis, which then don't follow the data. Only where the numbers have no
    /// room without it.
    pub(crate) axis: bool,
}

/// The plot and axes of a chart that draws its rows as they are, and what of them is held.
fn plain(colors: &Colors, drawn: &Drawn, rect: &Rect) -> Option<(String, String, Held)> {
    use ChartKind::*;
    let chart = colors.chart;
    let all: Vec<usize> = (0..chart.series.len()).collect();
    let bars =
        |series: &[usize], dir, grouping| bar_group(colors, series, dir, grouping, drawn, rect);
    let second = chart.second_scale();
    let plot = match chart.spec.chart {
        Column => bars(&all, "col", "clustered"),
        Bar => bars(&all, "bar", "clustered"),
        StackedColumn => bars(&all, "col", "stacked"),
        StackedBar => bars(&all, "bar", "stacked"),
        PercentColumn => bars(&all, "col", "percentStacked"),
        PercentBar => bars(&all, "bar", "percentStacked"),
        Line => line_group(colors, &all, false, drawn, rect),
        Area => area_group(colors, &all, drawn, rect),
        Combo => {
            // The first series as columns, the rest as lines.
            let lines = match all.len() {
                1 => String::new(),
                _ => line_group(colors, &all[1..], second, drawn, rect),
            };
            bars(&[0], "col", "clustered") + &lines
        }
        Pie | Doughnut => {
            let ring = chart.spec.chart == Doughnut;
            let pie = pie_group(chart, colors, ring, drawn, rect);
            return Some((pie, String::new(), Held::default()));
        }
        _ => return None,
    };
    let horizontal = matches!(chart.spec.chart, Bar | StackedBar | PercentBar);
    let percent = matches!(chart.spec.chart, PercentColumn | PercentBar);
    // Below zero and on two scales, the numbers count on the scale they were placed with.
    let labels = chart.spec.labels;
    let below = !chart.positive();
    let placed = drawn.puts.iter().any(|p| !p.shown || moved(p));
    let held = drawn.overlay.is_some() || (labels && (below || second)) || (second && below);
    let scale = drawn.scale.0;
    let fixed = held.then_some((scale.min, scale.max, scale.step));
    let units = chart.spec.units.as_deref();
    let format = match fixed {
        _ if percent => "0%".to_string(),
        // The steps are the canvas's own, so their numbers are too.
        Some((_, _, step)) => NumberFormat::of_steps(step, units).code(),
        None => colors.numbers.axis_code(chart.largest()),
    };
    let hide_values = labels && !drawn.fit.axis;
    let axes = Axes {
        horizontal,
        format,
        hide_values,
        from_zero: !below,
        fixed,
        bare: false,
        grid: !labels,
        names: drawn.names,
        title: (second && !hide_values).then(|| chart.series[0].name.clone()),
    };
    let mut axes = axes.xml(colors.theme);
    if let Some(scale) = drawn.scale.1 {
        let units = chart.spec.line_units.as_deref();
        let code = NumberFormat::of_steps(scale.step, units).code();
        let names: Vec<&str> = chart.series[1..].iter().map(|s| s.name.as_str()).collect();
        let fixed = held.then_some(scale);
        axes.push_str(&line_axes(&code, hide_values, fixed, &names.join(", ")));
    }
    Some((plot, axes, Held { plot: held || placed || drawn.fit.turned, axis: held }))
}

/// A chart part, and what it leaves out of the chart as the canvas shows it.
pub struct ChartPart {
    pub xml: String,
    pub notes: Vec<String>,
    /// Whether its axis ends where the canvas has it end, whatever becomes of its data.
    pub held: bool,
    /// The target lines and growth arrows, drawn as shapes over the chart.
    pub(crate) overlay: Option<Overlay>,
}

/// The chart part, for a frame of `rect`. `None` when there is nothing to draw.
pub fn chart_xml(chart: &ChartScene, theme: &Theme, rect: &Rect) -> Option<ChartPart> {
    use ChartKind::*;
    let kind = chart.spec.chart;
    // As the slide has it: how large its words are and where each number goes.
    let drawn = svg_chart::drawn(rect, chart, theme)?;
    let mut chart = chart.clone();
    chart.style.size = drawn.size;
    let chart = &chart;
    let colors = Colors::new(chart, theme);
    let mut notes = Vec::new();
    let one = match kind {
        Pie => "pie",
        Doughnut => "doughnut",
        Waterfall => "waterfall",
        Funnel => "funnel",
        _ => "",
    };
    if !one.is_empty() && chart.series.len() > 1 {
        notes
            .push(format!("a {one} shows one series, so only `{}` is drawn", chart.series[0].name));
    }
    let left: Vec<String> =
        chart.series[chart.drawn().len()..].iter().map(|s| format!("`{}`", s.name)).collect();
    if matches!(kind, Scatter | Bubble) && !left.is_empty() {
        notes.push(format!("it has no place for the columns {}", left.join(", ")));
    }
    if kind == Area && !chart.spec.highlight.is_empty() && !colors.highlighting() {
        notes.push("an area chart has no points to highlight, so the highlight is left out".into());
    }
    let (plot, axes, held) = match kind {
        Waterfall => chart_steps::waterfall(chart, &colors, &drawn, rect),
        Funnel => chart_steps::funnel(chart, &colors, &drawn, rect),
        Scatter | Bubble => {
            let (plot, axes) = chart_points::points(chart, &colors, rect)?;
            // Its names were placed between the points of this scale.
            let labels = chart.spec.labels;
            (plot, axes, Held { plot: labels, axis: labels })
        }
        _ => plain(&colors, &drawn, rect)?,
    };
    // A legend only when the reader needs one to tell the series apart.
    let pie = matches!(kind, Pie | Doughnut);
    let pointed = matches!(kind, Scatter | Bubble);
    let legend = if (pie && (!chart.spec.labels || !drawn.fit.named))
        || (one.is_empty() && !pointed && chart.series.len() > 1)
    {
        // Over a plot that is held in place, it is as high as the canvas has it.
        let place = match held.plot || drawn.slices.is_some() {
            true => {
                // A little wider than its words, as the program's own differ a little.
                let [left, long, high] = drawn.legend.map(|v| v / crate::svg::PX);
                // The keys of lines are longer than those of bars.
                let lines = matches!(kind, Line | Combo);
                let keys =
                    if lines { chart.series.len() as f64 * chart.style.size / 24.0 } else { 0.0 };
                let wide = (long * 1.12 + keys).min(rect.w);
                let x = (left - rect.x - (wide - long) / 2.0).clamp(0.0, rect.w - wide);
                format!(
                    "<c:layout><c:manualLayout><c:xMode val=\"edge\"/><c:yMode val=\"edge\"/><c:x val=\"{:.5}\"/>\
<c:y val=\"0\"/><c:w val=\"{:.5}\"/><c:h val=\"{:.5}\"/></c:manualLayout></c:layout>",
                    x / rect.w,
                    wide / rect.w,
                    high / rect.h
                )
            }
            false => String::new(),
        };
        // The lines that carry the numbers of areas have no place in it.
        let mut unseen = String::new();
        if kind == Area && chart.spec.labels {
            for i in chart.series.len()..chart.series.len() * 2 {
                let _ = write!(
                    unseen,
                    "<c:legendEntry><c:idx val=\"{i}\"/><c:delete val=\"1\"/></c:legendEntry>"
                );
            }
        }
        format!(
            "<c:legend><c:legendPos val=\"t\"/>{unseen}{place}<c:overlay val=\"0\"/></c:legend>"
        )
    } else {
        String::new()
    };
    let place = |[x0, y0, x1, y1]: [f64; 4]| {
        format!(
            "<c:layout><c:manualLayout><c:layoutTarget val=\"inner\"/><c:xMode val=\"edge\"/>\
<c:yMode val=\"edge\"/><c:x val=\"{:.5}\"/><c:y val=\"{:.5}\"/><c:w val=\"{:.5}\"/><c:h val=\"{:.5}\"/>\
</c:manualLayout></c:layout>",
            (x0 - rect.x) / rect.w,
            (y0 - rect.y) / rect.h,
            (x1 - x0) / rect.w,
            (y1 - y0) / rect.h,
        )
    };
    let inches = |plot: [f64; 4]| plot.map(|v| v / crate::svg::PX);
    if drawn.overlay.is_some() {
        notes.push(
            "its target lines and growth arrows are shapes grouped with the chart, which \
PowerPoint does not move when the chart's data changes"
                .into(),
        );
    }
    // Shapes over the chart, words beside a pie and numbers that were moved need its plot to stay where
    // the canvas has it.
    let layout = match &drawn.slices {
        Some(Slices { middle: (x, y), radius: r, .. }) => {
            place(inches([x - r, y - r, x + r, y + r]))
        }
        None if held.plot => place(inches(drawn.plot)),
        None => "<c:layout/>".to_string(),
    };
    let style = &chart.style;
    let xml = format!(
        "{DECL}<c:chartSpace {NS}><c:roundedCorners val=\"0\"/><c:chart><c:autoTitleDeleted val=\"1\"/>\
<c:plotArea>{layout}{plot}{axes}<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr></c:plotArea>{legend}\
<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>\
<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>\
<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"{size}\">{fill}<a:latin typeface=\"{font}\"/>\
</a:defRPr></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>\
<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData></c:chartSpace>",
        size = (style.size * 100.0).round().clamp(100.0, 400_000.0) as i64,
        fill = solid(&theme.muted),
        font = esc(&style.font),
    );
    Some(ChartPart { xml, notes, held: held.axis, overlay: drawn.overlay })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT: Rect = Rect { x: 0.0, y: 0.0, w: 6.0, h: 4.0 };

    #[test]
    fn an_axis_is_held_only_where_the_numbers_need_it() {
        let held = |kind: &str, rows: serde_json::Value, extra: serde_json::Value| {
            let mut all = serde_json::json!({"labels":true,"data":{"rows":rows}});
            all.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            chart_xml(&scene(kind, all), &Theme::neutral(), &RECT).unwrap()
        };
        let none = serde_json::json!({});
        let long = serde_json::json!([
            ["", "A", "B"],
            ["Q1", 2310000, 2275000],
            ["Q2", 845000, 912000],
            ["Q3", 1120000, 1098000],
            ["Q4", 640000, 655000],
            ["Q5", 310000, 298000]
        ]);
        for kind in ["column", "bar", "stackedColumn", "line"] {
            let part = held(kind, long.clone(), none.clone());
            assert!(!part.held && !part.xml.contains("<c:max"), "{kind}");
        }
        let loss = serde_json::json!([["", "A"], ["Q1", 12.3], ["Q2", -4.1]]);
        let part = held("column", loss, none.clone());
        assert!(part.held && part.xml.contains("<c:majorUnit val=\"2\"/>"), "{}", part.xml);
        // Names between points count on both axes.
        let rows = serde_json::json!([["", "Effort", "Value"], ["One", 3, 8], ["Two", 8, 9]]);
        let part = held("scatter", rows, none);
        assert_eq!((part.held, part.xml.matches("<c:max").count()), (true, 2), "{}", part.xml);
    }

    #[test]
    fn label_ink_follows_the_fill() {
        assert!(dark("#2f5d8a") && dark("#5f5f58") && dark("#000000"));
        assert!(!dark("#8aa9c8") && !dark("#ffffff") && !dark("#b5b5ad"));
    }

    fn scene(kind: &str, extra: serde_json::Value) -> ChartScene {
        use deck_model::layout::{ItemKind, lay_out, neutral_layouts};
        let mut el = serde_json::json!({"id":"c","zone":"main","type":"chart","chart":kind,
            "data":{"rows":[["Q","A","B"],["Q1",1,2],["Q2",3,4]]}});
        el.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let slide = serde_json::from_value(
            serde_json::json!({"id":"s","layout":"exhibit","elements":[el]}),
        )
        .unwrap();
        let scene =
            lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &|_: &str| Err(String::new()));
        let ItemKind::Chart(c) = scene.items.into_iter().last().unwrap().kind else { panic!() };
        c
    }

    #[test]
    fn a_series_can_be_picked_out_of_the_others() {
        let mut c = scene("line", serde_json::json!({}));
        let mut other = c.series[0].clone();
        other.name = "Other".into();
        c.series.push(other);
        c.spec.highlight = vec!["Other".into()];
        let theme = Theme::neutral();
        let colors = Colors::new(&c, &theme);
        let last = c.series.len() - 1;
        assert_eq!(colors.series(last), theme.accent);
        assert_eq!(colors.series(0), colors.quiet());
        c.spec.chart = ChartKind::Area;
        assert_eq!(Colors::new(&c, &theme).series(last), theme.accent);
    }

    #[test]
    fn a_highlighted_line_point_is_a_marker_not_a_hidden_segment() {
        let c = scene("line", serde_json::json!({"highlight":["Q2"]}));
        let xml = chart_xml(&c, &Theme::neutral(), &RECT).unwrap().xml;
        let point = &xml[xml.find("<c:dPt>").unwrap()..xml.find("</c:dPt>").unwrap()];
        // The accent sits on the marker; the point has no look of its own to restyle the segment.
        let own = &point[point.find("</c:marker>").unwrap()..];
        assert!(point.contains("<c:marker>") && !own.contains("<c:spPr>"), "{point}");
    }

    #[test]
    fn marks_over_a_chart_hold_its_plot_and_axis_in_place() {
        let marks = serde_json::json!({"targets":[{"value":7}],"growth":[{"from":"Q1","to":"Q2"}]});
        let part = chart_xml(&scene("column", marks), &Theme::neutral(), &RECT).unwrap();
        assert!(part.xml.contains("<c:layoutTarget val=\"inner\"/>"), "{}", part.xml);
        // The axis reaches the target, which stands above every bar.
        assert!(part.xml.contains("<c:max val=\"8\"/><c:min val=\"0\"/>"), "{}", part.xml);
        assert!(part.xml.contains("<c:majorUnit val=\"2\"/>"), "{}", part.xml);
        assert!(part.notes[0].contains("does not move"), "{:?}", part.notes);
        // A line and two words for the target; three lines and a label for the arrow.
        let overlay = part.overlay.unwrap();
        assert_eq!(overlay.marks.len(), 7, "{:?}", overlay.marks);
        let [x0, y0, x1, y1] = overlay.plot;
        assert!(x0 > 0.0 && y0 > 0.0 && x1 < 576.0 && y1 < 384.0, "{:?}", overlay.plot);
        // An arrow comes back to a bar whose label runs past the plot.
        let full = serde_json::json!({"labels":true,"units":"$m",
            "data":{"rows":[["Q","A"],["Q1",1000],["Q2",2000]]},"growth":[{"from":"Q1","to":"Q2"}]});
        let part = chart_xml(&scene("bar", full), &Theme::neutral(), &RECT).unwrap();
        let back = part.overlay.unwrap().marks.into_iter().find_map(|m| match m {
            crate::overlays::Mark::Line { from, to, arrow: true, .. } => Some(from.0 - to.0),
            _ => None,
        });
        assert!(back.unwrap() > 7.0, "{back:?}");
        // Steps of 2.5 say so.
        let marks = serde_json::json!({"targets":[{"value":11}]});
        let xml = chart_xml(&scene("column", marks), &Theme::neutral(), &RECT).unwrap().xml;
        assert!(xml.contains("<c:numFmt formatCode=\"#,##0.0\""), "{xml}");
        let plain = chart_xml(&scene("column", serde_json::json!({})), &Theme::neutral(), &RECT);
        assert!(plain.unwrap().overlay.is_none());
    }

    #[test]
    fn what_a_chart_cannot_hold_is_noted() {
        let part =
            chart_xml(&scene("pie", serde_json::json!({})), &Theme::neutral(), &RECT).unwrap();
        assert!(part.notes[0].contains("only `A`"), "{:?}", part.notes);
        let part = chart_xml(
            &scene("area", serde_json::json!({"highlight":["Q1"],"labels":true})),
            &Theme::neutral(),
            &RECT,
        )
        .unwrap();
        assert_eq!(part.notes.len(), 1);
        assert!(part.xml.contains("<c:dLbls>"));
    }

    #[test]
    fn the_numbers_of_a_stack_are_written_in_ink_that_reads_on_it() {
        let theme = Theme::neutral();
        let rows = serde_json::json!({"rows":[["Q","A","B"],["Q1",1450,40],["Q2",900,0]]});
        let extra = serde_json::json!({"labels":true,"data":rows});
        for kind in ["stackedColumn", "percentBar"] {
            let xml = chart_xml(&scene(kind, extra.clone()), &theme, &RECT).unwrap().xml;
            let all: Vec<&str> = xml.split("<c:dLbls>").skip(1).collect();
            assert!(all[0].contains(&format!("<a:defRPr>{}", solid(&theme.background))), "{xml}");
            // The thin part has a look of its own, and nothing at all has one too: beside the bar,
            // or on a plate where that has no room.
            assert_eq!(all[1].matches("<c:dLbl>").count(), 2, "{xml}");
            for one in all[1].split("<c:dLbl>").skip(1) {
                let one = &one[..one.find("<c:showVal").unwrap()];
                assert!(one.contains(&solid(&theme.muted)), "{one}");
                assert_ne!(
                    one.contains("<c:manualLayout>"),
                    one.contains(&solid(&theme.background))
                );
            }
        }
        let line = chart_xml(&scene("combo", extra), &theme, &RECT).unwrap().xml;
        assert!(line.contains("<c:dLblPos val=\"t\"/>"), "{line}");
    }

    #[test]
    fn the_words_of_a_thin_slice_go_beside_the_pie() {
        let rows = serde_json::json!({"rows":[["","A"],["Simple",98],["Fraud",2]]});
        let extra = serde_json::json!({"labels":true,"data":rows});
        for kind in ["pie", "doughnut"] {
            let xml = chart_xml(&scene(kind, extra.clone()), &Theme::neutral(), &RECT).unwrap().xml;
            assert!(xml.contains("<c:layoutTarget val=\"inner\"/>"), "{xml}");
            assert_eq!(xml.matches("<c:separator> </c:separator>").count(), 1, "{xml}");
            assert_eq!(xml.contains("<c:dLblPos"), kind == "pie", "a ring has no places: {xml}");
        }
        // A name that is cut on the slide is cut here.
        let rows = [["", "A"], ["Simple", "98"], ["Claims from enterprise partners abroad", "2"]];
        let extra = serde_json::json!({"labels":true,"data":{"rows":rows}});
        let small = Rect { x: 0.0, y: 0.0, w: 2.5, h: 2.5 };
        let xml = chart_xml(&scene("pie", extra), &Theme::neutral(), &small).unwrap().xml;
        assert!(xml.contains("from ent…</a:t>") && xml.contains("<a:t>2%</a:t>"), "{xml}");
    }

    #[test]
    fn labels_and_the_axis_carry_a_format_code() {
        let rows = serde_json::json!({"rows":[["Q","A"],["Q1",1900],["Q2",0.5]]});
        let extra = serde_json::json!({"labels":true,"units":"$m","data":rows});
        let xml = chart_xml(&scene("column", extra.clone()), &Theme::neutral(), &RECT).unwrap().xml;
        assert!(
            xml.contains("<c:dLbls><c:numFmt formatCode=\"&quot;$&quot;#,##0.0&quot;m&quot;\""),
            "{xml}"
        );
        assert!(xml.contains("<c:numFmt formatCode=\"&quot;$&quot;#,##0&quot;m&quot;\""), "{xml}");
        assert!(xml.contains("<c:orientation val=\"minMax\"/><c:min val=\"0\"/>"), "{xml}");
        let xml = chart_xml(&scene("percentBar", extra), &Theme::neutral(), &RECT).unwrap().xml;
        assert!(xml.contains("<c:numFmt formatCode=\"0%\""), "{xml}");
    }
}
