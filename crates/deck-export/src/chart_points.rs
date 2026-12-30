//! Scatter and bubble charts as native charts: one series whose points are named by the cells of
//! column A.

use std::fmt::Write;

use deck_model::layout::{ChartScene, Theme};
use deck_model::model::{ChartKind, Rect};

use crate::chart::{Colors, ax_ids, held_axis, share_of, solid};
use crate::labels::{self, Label};
use crate::points::{self, PointPlot, Scale, Side};
use crate::svg_points::BUBBLE_OPACITY;
use crate::xlsx::column;
use crate::xml::{esc, hex};

/// The values of column `at` in one of the chart's number slots, such as `<c:xVal>`. A row without a
/// point keeps its numbers in the workbook only, or PowerPoint would make up the missing one.
fn numbers(chart: &ChartScene, plot: &PointPlot, tag: &str, at: usize) -> String {
    let (col, n) = (column(at + 1), chart.categories.len());
    let mut out = format!(
        "<c:{tag}><c:numRef><c:f>Sheet1!${col}$2:${col}${}</c:f><c:numCache><c:formatCode>General</c:formatCode>\
<c:ptCount val=\"{n}\"/>",
        n + 1
    );
    for (i, v) in chart.series[at].values.iter().enumerate() {
        if let Some(v) = v.filter(|_| plot.marks[i].is_some()) {
            let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>");
        }
    }
    let _ = write!(out, "</c:numCache></c:numRef></c:{tag}>");
    out
}

fn axis(
    scale: &Scale,
    theme: &Theme,
    (id, crosses): (&str, &str),
    side: &str,
    held: bool,
) -> String {
    let (ends, major) = match held {
        true => held_axis((scale.min, scale.max, scale.step)),
        false => Default::default(),
    };
    let across = side == "b";
    let turn = if across { "" } else { " rot=\"-5400000\" vert=\"horz\"" };
    let title = format!(
        "<c:title><c:tx><c:rich><a:bodyPr{turn}/><a:lstStyle/><a:p><a:pPr><a:defRPr b=\"0\"/></a:pPr>\
<a:r><a:rPr lang=\"en-US\" b=\"0\"/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>",
        esc(&scale.name)
    );
    let grid = format!(
        "<c:majorGridlines><c:spPr><a:ln w=\"6350\"><a:solidFill><a:srgbClr val=\"{}\"><a:alpha val=\"20000\"/>\
</a:srgbClr></a:solidFill></a:ln></c:spPr></c:majorGridlines>",
        hex(&theme.structure)
    );
    let line = if across { solid(&theme.structure) } else { "<a:noFill/>".into() };
    // Left alone, a long axis steps by whole numbers, and a short one shows each step as it is.
    let code = match held {
        true => scale.numbers.code(),
        false => scale.numbers.axis_code(scale.max - scale.min),
    };
    format!(
        "<c:valAx><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/>{ends}</c:scaling><c:delete val=\"0\"/>\
<c:axPos val=\"{side}\"/>{}{}<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/><c:majorTickMark val=\"none\"/>\
<c:minorTickMark val=\"none\"/><c:tickLblPos val=\"low\"/><c:spPr><a:ln w=\"9525\">{line}</a:ln></c:spPr>\
<c:crossAx val=\"{crosses}\"/><c:crosses val=\"min\"/><c:crossBetween val=\"midCat\"/>{major}</c:valAx>",
        if across { String::new() } else { grid },
        if scale.name.trim().is_empty() { String::new() } else { title },
        esc(&code),
    )
}

/// The plot and its axes. `None` without two columns of numbers.
pub fn points(chart: &ChartScene, colors: &Colors, rect: &Rect) -> Option<(String, String)> {
    let plot = points::plot(chart, rect)?;
    let theme = colors.theme;
    let bubbles = chart.spec.chart == ChartKind::Bubble;
    let fill = |color: &str| {
        format!(
            "<c:spPr><a:solidFill><a:srgbClr val=\"{}\"><a:alpha val=\"{}\"/></a:srgbClr></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr>",
            hex(color),
            if bubbles { (BUBBLE_OPACITY * 100_000.0) as i64 } else { 100_000 }
        )
    };
    let marker = |color: &str| {
        format!("<c:marker><c:symbol val=\"circle\"/><c:size val=\"8\"/>{}</c:marker>", fill(color))
    };
    let color = colors.series(0);
    let mut look = if bubbles {
        format!("{}<c:invertIfNegative val=\"0\"/>", fill(&color))
    } else {
        format!("<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr>{}", marker(&color))
    };
    for i in (0..chart.categories.len()).filter(|i| colors.picked(*i)) {
        let own = if bubbles {
            format!("<c:invertIfNegative val=\"0\"/><c:bubble3D val=\"0\"/>{}", fill(&theme.accent))
        } else {
            format!("{}<c:bubble3D val=\"0\"/>", marker(&theme.accent))
        };
        let _ = write!(look, "<c:dPt><c:idx val=\"{i}\"/>{own}</c:dPt>");
    }
    let mut end = String::new();
    if chart.spec.labels {
        let each: Vec<Label> = plot
            .marks
            .iter()
            .enumerate()
            .filter_map(|(index, mark)| Some((index, (*mark)?)))
            .map(|(index, mark)| Label {
                index,
                color: &theme.text,
                moved: (mark.by != (0.0, 0.0)).then(|| share_of(mark.by, rect)),
                hidden: false,
                side: Some(match mark.side {
                    Side::Right => "r",
                    Side::Left => "l",
                    Side::Above => "t",
                    Side::Below => "b",
                }),
            })
            .collect();
        let words: Vec<&str> = chart.categories.iter().map(String::as_str).collect();
        let (labels, range) = labels::from_cells(0, &words, &each);
        look.push_str(&labels);
        end = range;
    }
    let head = format!(
        "<c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:strRef><c:f>Sheet1!$C$1</c:f><c:strCache><c:ptCount val=\"1\"/>\
<c:pt idx=\"0\"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>",
        esc(&chart.series[1].name)
    );
    let values =
        format!("{}{}", numbers(chart, &plot, "xVal", 0), numbers(chart, &plot, "yVal", 1));
    let xml = if bubbles {
        format!(
            "<c:bubbleChart><c:varyColors val=\"0\"/><c:ser>{head}{look}{values}{}<c:bubble3D val=\"0\"/>{end}</c:ser>\
<c:bubbleScale val=\"100\"/><c:showNegBubbles val=\"0\"/><c:sizeRepresents val=\"area\"/>{}</c:bubbleChart>",
            numbers(chart, &plot, "bubbleSize", 2),
            ax_ids()
        )
    } else {
        format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>\
<c:ser>{head}{look}{values}<c:smooth val=\"0\"/>{end}</c:ser>{}</c:scatterChart>",
            ax_ids()
        )
    };
    let (x, y) = (crate::chart::CAT_AX.to_string(), crate::chart::VAL_AX.to_string());
    let axes = format!(
        "{}{}",
        axis(&plot.across, theme, (&x, &y), "b", chart.spec.labels),
        axis(&plot.up, theme, (&y, &x), "l", chart.spec.labels)
    );
    Some((xml, axes))
}
