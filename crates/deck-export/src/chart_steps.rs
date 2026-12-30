//! Waterfalls and funnels as native charts: stacked bars on bars with no fill, whose lengths are
//! formulas in the embedded workbook, so a value changed under Edit Data moves every bar after it.

use std::fmt::Write;

use deck_model::layout::ChartScene;
use deck_model::model::Rect;

use crate::chart::{Axes, Colors, FUNNEL_GAP, Held, ax_ids, dark, moved, share_of, solid};
use crate::derived::{self, Step, StepKind};
use crate::labels::{self, Label};
use crate::svg_axes::Names;
use crate::svg_chart::Drawn;
use crate::xlsx::{self, Cell, column};
use crate::xml::esc;

/// The sheet behind a chart: named columns after the categories in column A.
struct Sheet {
    columns: Vec<(String, Vec<Cell>)>,
}

impl Sheet {
    fn workbook(self, chart: &ChartScene) -> anyhow::Result<Vec<u8>> {
        let mut rows = vec![vec![Cell::Empty]];
        rows.extend(chart.categories.iter().map(|c| vec![Cell::Text(c.clone())]));
        for (name, cells) in self.columns {
            rows[0].push(Cell::Text(name));
            for (row, cell) in rows[1..].iter_mut().zip(cells) {
                row.push(cell);
            }
        }
        xlsx::workbook(&rows)
    }

    /// A series: its name, its look, its values from column `at`, and what comes after them.
    fn series(&self, chart: &ChartScene, order: usize, at: usize, look: &str, end: &str) -> String {
        let (name, cells) = &self.columns[at];
        let (col, n) = (column(at + 1), chart.categories.len());
        let mut out = format!(
            "<c:ser><c:idx val=\"{order}\"/><c:order val=\"{order}\"/><c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f>\
<c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>{look}\
<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${last}</c:f><c:strCache><c:ptCount val=\"{n}\"/>",
            esc(name),
            last = n + 1
        );
        for (i, c) in chart.categories.iter().enumerate() {
            let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(c));
        }
        let _ = write!(
            out,
            "</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${last}</c:f>\
<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{n}\"/>",
            last = n + 1
        );
        for (i, cell) in cells.iter().enumerate() {
            if let Cell::Number(v) | Cell::Formula(_, v) = cell {
                let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>");
            }
        }
        let _ = write!(out, "</c:numCache></c:numRef></c:val>{end}</c:ser>");
        out
    }
}

const UNSEEN: &str =
    "<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr><c:invertIfNegative val=\"0\"/>";

/// A fill for a series, and for the points that take another one.
fn fills(color: &str, points: &[(usize, String)]) -> String {
    let sp = |c: &str| format!("<c:spPr>{}<a:ln><a:noFill/></a:ln></c:spPr>", solid(c));
    let mut out = format!("{}<c:invertIfNegative val=\"0\"/>", sp(color));
    for (i, c) in points {
        let _ = write!(
            out,
            "<c:dPt><c:idx val=\"{i}\"/><c:invertIfNegative val=\"0\"/><c:bubble3D val=\"0\"/>{}</c:dPt>",
            sp(c)
        );
    }
    out
}

/// The labels of a series, each the words of a cell in column `at`, empty where the bar is of
/// another kind, so a label follows Edit Data and says what the bar stands for, not how long its
/// part is.
struct Labels<'a> {
    sheet: &'a Sheet,
    at: usize,
    each: Vec<Label<'a>>,
}

impl<'a> Labels<'a> {
    fn new(sheet: &'a Sheet, at: usize) -> Self {
        Labels { sheet, at, each: Vec::new() }
    }

    /// A row with nothing to say, until an edit gives it a bar.
    fn idle(&mut self, index: usize, color: &'a str) {
        self.each.push(Label { index, color, moved: None, side: None, hidden: false });
    }

    /// The label of a bar, where the slide has it.
    fn add(&mut self, index: usize, drawn: &'a Drawn, rect: &Rect) {
        let Some(put) = drawn.put(0, index) else { return };
        let moved = moved(put).then(|| share_of(put.by, rect));
        self.each.push(Label { index, color: &put.ink, moved, side: None, hidden: !put.shown });
    }

    fn xml(self) -> (String, String) {
        let words: Vec<&str> = self.sheet.columns[self.at]
            .1
            .iter()
            .map(|c| if let Cell::Words(_, words) = c { words.as_str() } else { "" })
            .collect();
        labels::from_cells(self.at + 1, &words, &self.each)
    }
}

/// `TEXT` of a cell in a format code.
fn text_of(cell: &str, code: &str) -> String {
    format!("TEXT({cell},\"{}\")", code.replace('"', "\"\""))
}

/// The first of a waterfall's columns of labels, one for each kind of bar, after its bars.
const STEP_LABELS: usize = 10;

/// A waterfall's columns: the change, where each bar starts and ends, the unseen base, a column
/// for each kind of bar, one for the part of each that lies below zero when the bar passes through
/// it, and the labels.
fn waterfall_sheet(chart: &ChartScene) -> Sheet {
    let steps = derived::steps(chart);
    let numbers = chart.numbers();
    let code = numbers.code();
    let signed = format!("\"+\"{code};-{code}");
    let name = chart.series.first().map(|s| s.name.clone()).unwrap_or_default();
    let names = [
        name.as_str(),
        "From",
        "To",
        "Base",
        "Total",
        "Increase",
        "Decrease",
        "Total below zero",
        "Increase below zero",
        "Decrease below zero",
        "Total label",
        "Increase label",
        "Decrease label",
    ];
    let mut columns: Vec<(String, Vec<Cell>)> =
        names.iter().map(|n| (n.to_string(), vec![])).collect();
    let mut sum = 0.0;
    for (i, step) in steps.iter().enumerate() {
        let r = i + 2;
        let before = if i == 0 { "0".to_string() } else { format!("D{}", r - 1) };
        let total = chart.totals.contains(&i);
        let Step { from, to, kind } =
            step.unwrap_or(Step { from: sum, to: sum, kind: StepKind::Rise });
        let bar = Step { from, to, kind };
        sum = to;
        let (lo, hi) = (bar.low(), bar.high());
        let main = if hi > 0.0 { hi - lo.max(0.0) } else { lo - hi };
        let below = if bar.crosses() { lo } else { 0.0 };
        let long = format!(
            "IF(MAX(C{r},D{r})>0,MAX(C{r},D{r})-MAX(0,MIN(C{r},D{r})),MIN(C{r},D{r})-MAX(C{r},D{r}))"
        );
        let under = format!("IF(AND(MIN(C{r},D{r})<0,MAX(C{r},D{r})>0),MIN(C{r},D{r}),0)");
        // The bar a chart starts from is drawn as a total, though it is a value.
        let first = i == 0 && kind == StepKind::Total && !total;
        let whens = if first {
            ["TRUE".to_string(), "FALSE".into(), "FALSE".into()]
        } else {
            [
                format!("B{r}=\"total\""),
                format!("AND(B{r}<>\"total\",D{r}>=C{r})"),
                format!("AND(B{r}<>\"total\",D{r}<C{r})"),
            ]
        };
        let mut cells = vec![
            match (total, chart.series.first().and_then(|s| s.values.get(i).copied().flatten())) {
                (true, _) => Cell::Text("total".into()),
                (false, Some(v)) => Cell::Number(v),
                (false, None) => Cell::Empty,
            },
            Cell::Formula(format!("IF(B{r}=\"total\",0,{before})"), from),
            Cell::Formula(format!("IF(B{r}=\"total\",{before},ROUND({before}+N(B{r}),12))"), to),
            Cell::Formula(
                format!("MAX(0,MIN(C{r},D{r}))+MIN(0,MAX(C{r},D{r}))"),
                lo.max(0.0) + hi.min(0.0),
            ),
        ];
        let kinds = [StepKind::Total, StepKind::Rise, StepKind::Fall];
        for (part, value) in [(&long, main), (&under, below)] {
            for (when, k) in whens.iter().zip(kinds) {
                let value = if k == kind { value } else { 0.0 };
                cells.push(Cell::Formula(format!("IF({when},{part},0)"), value));
            }
        }
        let change = text_of(&format!("B{r}"), &signed);
        let sum = text_of(&format!("D{r}"), &code);
        for (when, k) in whens.iter().zip(kinds) {
            let words = step.filter(|s| s.kind == k).map(|s| derived::step_text(&numbers, &s));
            let text = if k == StepKind::Total { &sum } else { &change };
            // A row left empty has no label until it is filled in.
            let formula = format!("IF(AND({when},B{r}<>\"\"),{text},\"\")");
            cells.push(Cell::Words(formula, words.unwrap_or_default()));
        }
        for (column, cell) in columns.iter_mut().zip(cells) {
            column.1.push(cell);
        }
    }
    Sheet { columns }
}

pub fn waterfall_book(chart: &ChartScene) -> anyhow::Result<Vec<u8>> {
    waterfall_sheet(chart).workbook(chart)
}

pub(crate) fn waterfall(
    chart: &ChartScene,
    colors: &Colors,
    drawn: &Drawn,
    rect: &Rect,
) -> (String, String, Held) {
    let sheet = waterfall_sheet(chart);
    let steps = derived::steps(chart);
    let lo = steps.iter().flatten().map(Step::low).fold(0.0, f64::min);
    let hi = steps.iter().flatten().map(Step::high).fold(0.0, f64::max);
    let mut out = String::from(
        "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"stacked\"/><c:varyColors val=\"0\"/>",
    );
    out.push_str(&sheet.series(chart, 0, 3, UNSEEN, ""));
    let theme = colors.theme;
    let reads = |c: &str| if dark(c) { &theme.background } else { &theme.text };
    let kinds = [StepKind::Total, StepKind::Rise, StepKind::Fall];
    for at in 4..STEP_LABELS {
        let (kind, below) = (kinds[(at - 4) % 3], at >= 7);
        let own = |i: &usize| steps[*i].is_some_and(|s| s.kind == kind);
        let picked: Vec<(usize, String)> = (0..steps.len())
            .filter(|i| own(i) && colors.picked(*i))
            .map(|i| (i, theme.accent.clone()))
            .collect();
        let color = colors.step(kind, usize::MAX);
        let (mut look, mut end) = (fills(&color, &picked), String::new());
        if chart.spec.labels {
            let mut labels = Labels::new(&sheet, STEP_LABELS + (at - 4) % 3);
            for (i, step) in steps.iter().enumerate() {
                let Some(step) = step.filter(|s| s.kind == kind) else {
                    // Nothing to say, until an edit makes this a bar of the kind.
                    if !below {
                        labels.idle(i, reads(&color));
                    }
                    continue;
                };
                // A bar through zero is labelled on its longer part.
                let (over, under) = (step.high().max(0.0), -step.low().min(0.0));
                let sinks = step.crosses() && under > over;
                if sinks != below {
                    continue;
                }
                labels.add(i, drawn, rect);
            }
            let (labels, range) = labels.xml();
            look.push_str(&labels);
            end = range;
        }
        out.push_str(&sheet.series(chart, at - 3, at, &look, &end));
    }
    let _ =
        write!(out, "<c:gapWidth val=\"60\"/><c:overlap val=\"100\"/>{}</c:barChart>", ax_ids());
    // A number far from the middle of its bar counts on the scale it was placed with.
    let far = chart.style.size / 72.0 * crate::svg::PX * 2.5;
    let held = drawn.puts.iter().any(|p| !p.shown || p.by.1.abs() > far);
    let scale = drawn.scale.0;
    let axes = Axes {
        horizontal: false,
        format: colors.numbers.axis_code(hi.max(-lo)),
        hide_values: chart.spec.labels,
        // The first bar starts from zero, so PowerPoint's own axis always holds it, and a sum
        // that an edit takes below zero stays in view.
        from_zero: false,
        fixed: held.then_some((scale.min, scale.max, scale.step)),
        bare: false,
        grid: !chart.spec.labels,
        names: drawn.names,
        title: None,
    };
    (out, axes.xml(colors.theme), Held { plot: held, axis: held })
}

/// A funnel's columns: the value, the bar's length, the space on each side that centres it, and
/// the labels.
fn funnel_sheet(chart: &ChartScene) -> Sheet {
    let (stages, longest) = derived::stages(chart);
    let last = stages.len() + 1;
    let numbers = chart.numbers();
    let given = |i: usize| chart.series.first().and_then(|s| s.values.get(i).copied().flatten());
    let mut columns: Vec<(String, Vec<Cell>)> = [
        chart.series.first().map_or("", |s| s.name.as_str()),
        "Length",
        "Space before",
        "Space after",
        "Label",
    ]
    .iter()
    .map(|n| (n.to_string(), vec![]))
    .collect();
    for (i, length) in stages.iter().enumerate() {
        let (r, length) = (i + 2, length.unwrap_or(0.0));
        let space = Cell::Formula(format!("(MAX(C$2:C${last})-C{r})/2"), (longest - length) / 2.0);
        let words = given(i).map(|v| numbers.label(v)).unwrap_or_default();
        let label = format!("IF(B{r}=\"\",\"\",{})", text_of(&format!("B{r}"), &numbers.code()));
        let cells = [
            given(i).map_or(Cell::Empty, Cell::Number),
            Cell::Formula(format!("MAX(0,N(B{r}))"), length),
            space.clone(),
            space,
            Cell::Words(label, words),
        ];
        for (column, cell) in columns.iter_mut().zip(cells) {
            column.1.push(cell);
        }
    }
    Sheet { columns }
}

pub fn funnel_book(chart: &ChartScene) -> anyhow::Result<Vec<u8>> {
    funnel_sheet(chart).workbook(chart)
}

pub(crate) fn funnel(
    chart: &ChartScene,
    colors: &Colors,
    drawn: &Drawn,
    rect: &Rect,
) -> (String, String, Held) {
    let sheet = funnel_sheet(chart);
    let (stages, _) = derived::stages(chart);
    let theme = colors.theme;
    let color = colors.series(0);
    let picked: Vec<(usize, String)> = (0..stages.len())
        .filter(|i| colors.picked(*i))
        .map(|i| (i, theme.accent.clone()))
        .collect();
    let (mut look, mut end) = (fills(&color, &picked), String::new());
    if chart.spec.labels {
        let reads = |c: &str| if dark(c) { &theme.background } else { &theme.text };
        let mut labels = Labels::new(&sheet, 4);
        for (i, length) in stages.iter().enumerate() {
            match length {
                Some(_) => labels.add(i, drawn, rect),
                None => labels.idle(i, reads(&color)),
            }
        }
        let (labels, range) = labels.xml();
        look.push_str(&labels);
        end = range;
    }
    let plot = format!(
        "<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"percentStacked\"/><c:varyColors val=\"0\"/>\
{}{}{}<c:gapWidth val=\"{}\"/><c:overlap val=\"100\"/>{}</c:barChart>",
        sheet.series(chart, 0, 2, UNSEEN, ""),
        sheet.series(chart, 1, 1, &look, &end),
        sheet.series(chart, 2, 3, UNSEEN, ""),
        (FUNNEL_GAP * 100.0).round(),
        ax_ids()
    );
    let axes = Axes {
        horizontal: true,
        format: "0%".into(),
        hide_values: true,
        from_zero: true,
        fixed: None,
        bare: true,
        grid: false,
        names: Names::default(),
        title: None,
    };
    let held = drawn.puts.iter().any(moved);
    (plot, axes.xml(theme), Held { plot: held, axis: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_model::layout::{ItemKind, Theme, lay_out, neutral_layouts};

    fn sheet_and_xml(chart: serde_json::Value) -> (Vec<Vec<f64>>, String) {
        let mut el = serde_json::json!({"id":"c","zone":"main","type":"chart"});
        el.as_object_mut().unwrap().extend(chart.as_object().unwrap().clone());
        let slide = serde_json::from_value(
            serde_json::json!({"id":"s","layout":"exhibit","elements":[el]}),
        )
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err(String::new()));
        let item = scene.items.last().unwrap();
        let ItemKind::Chart(c) = &item.kind else { panic!("{:?}", scene.notes) };
        let sheet = if c.totals.is_empty() { funnel_sheet(c) } else { waterfall_sheet(c) };
        let numbers = sheet.columns.iter().map(|(_, cells)| {
            let value = |c: &Cell| match c {
                Cell::Number(v) | Cell::Formula(_, v) => *v,
                _ => f64::NAN,
            };
            cells.iter().map(value).collect()
        });
        (numbers.collect(), crate::chart::chart_xml(c, &theme, &item.rect).unwrap().xml)
    }

    #[test]
    fn a_waterfall_stacks_each_step_on_an_unseen_base() {
        let rows = serde_json::json!([
            ["Step", "h"],
            ["2026", 10],
            ["Less", -4],
            ["More", 1],
            ["2027", "total"]
        ]);
        let (columns, xml) = sheet_and_xml(
            serde_json::json!({"chart":"waterfall","labels":true,"data":{"rows":rows}}),
        );
        assert_eq!(columns[3], [0.0, 6.0, 6.0, 0.0]);
        assert_eq!(columns[4], [10.0, 0.0, 0.0, 7.0]);
        assert_eq!(columns[5], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(columns[6], [0.0, 4.0, 0.0, 0.0]);
        assert_eq!(xml.matches("<c:ser>").count(), 7);
        // A fall is a length on the slide, and a loss in its label, which is a cell's.
        assert!(xml.contains("<c15:f>Sheet1!$N$2:$N$5</c15:f>") && xml.contains("<a:t>-4</a:t>"));
        assert_eq!(xml.matches("<c:dLbl>").count(), 12);
        assert_eq!(xml.matches("<a:t></a:t>").count(), 8);
    }

    #[test]
    fn a_step_through_zero_is_two_parts_with_one_label() {
        let rows = serde_json::json!([["Step", "h"], ["2026", -3], ["More", 5], ["2027", "total"]]);
        let (columns, xml) = sheet_and_xml(
            serde_json::json!({"chart":"waterfall","labels":true,"data":{"rows":rows}}),
        );
        assert_eq!((columns[4][0], columns[5][1], columns[8][1]), (-3.0, 2.0, -3.0));
        assert_eq!(xml.matches("<a:t>+5</a:t>").count(), 1);
    }

    #[test]
    fn decimals_that_add_up_to_nothing_end_at_zero() {
        let rows = serde_json::json!([
            ["Step", "h"],
            ["a", 0.3],
            ["b", -0.1],
            ["c", -0.2],
            ["End", "total"]
        ]);
        let (columns, xml) = sheet_and_xml(
            serde_json::json!({"chart":"waterfall","labels":true,"data":{"rows":rows}}),
        );
        assert_eq!((columns[2][2], columns[9][2]), (0.0, 0.0));
        assert!(xml.contains("<a:t>0.0</a:t>"), "a total of nothing is labelled");
    }

    #[test]
    fn a_funnel_is_centred_by_the_space_beside_it() {
        let rows = serde_json::json!([["Stage", "n"], ["Sent", 400], ["Won", 100], ["Lost", null]]);
        let (columns, xml) =
            sheet_and_xml(serde_json::json!({"chart":"funnel","data":{"rows":rows}}));
        assert_eq!(columns[2], [0.0, 150.0, 200.0]);
        assert_eq!(columns[2], columns[3]);
        assert!(xml.contains("percentStacked") && !xml.contains("<c:legend>"));
    }
}
