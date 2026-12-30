//! Target lines and growth arrows as marks on a chart's plot. The canvas and the PDF draw them, and
//! the PowerPoint file gets the same marks as shapes over a native chart whose plot is held in place.

use std::fmt::Write as _;

use deck_model::layout::{TextStyle, Theme};
use deck_model::markup::{Paragraph, Run};
use deck_model::model::Rect;
use deck_model::overlay::{Arrow, Plan, width};

use crate::pptx::{SlideWriter, emu, paragraphs, solid, xfrm};
use crate::svg_chart::f;
use crate::xml::esc;

/// Pixels per inch, as the page draws them.
const PX: f64 = crate::svg::PX;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Side {
    Start,
    Middle,
}

/// One mark, in pixels of the slide.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Mark {
    Line {
        from: (f64, f64),
        to: (f64, f64),
        dashed: bool,
        arrow: bool,
    },
    /// Words on one line, centred on `y`.
    Words {
        x: f64,
        y: f64,
        side: Side,
        text: String,
    },
    /// Words in a rounded box, centred on a point.
    Pill {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        text: String,
    },
}

/// The marks of a chart, and the plot they stand on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Overlay {
    /// The left, top, right and bottom of the plot, in pixels of the slide.
    pub(crate) plot: [f64; 4],
    /// The value axis: its ends and its step.
    pub(crate) axis: (f64, f64, f64),
    pub(crate) marks: Vec<Mark>,
}

/// The marks on a plot. `at` places a value; `end` gives where an arrow meets a category: its place
/// among the categories and the value it stands on.
pub(crate) fn marks(
    plan: &Plan,
    [x0, y0, x1, y1]: [f64; 4],
    at: impl Fn(f64) -> f64,
    end: impl Fn(&Arrow, usize) -> (f64, f64),
) -> Vec<Mark> {
    let size = plan.size;
    let mut out = Vec::new();
    let dashed = |from, to| Mark::Line { from, to, dashed: true, arrow: false };
    if plan.horizontal {
        for (i, line) in plan.lines.iter().enumerate() {
            let x = at(line.at);
            let y = y0 - size * (0.75 + 1.5 * i as f64);
            out.push(dashed((x, y + size * 0.7), (x, y1)));
            let text = format!("{} {}", line.name, line.value).trim_end().to_string();
            // Beside the line near the ends of the plot, so the words stay in the frame.
            let x = inside(x, width(&text, size, &plan.font), (x0, x1));
            out.push(Mark::Words { x, y, side: Side::Middle, text });
        }
    } else {
        let mut places: Vec<(usize, f64)> =
            plan.lines.iter().enumerate().map(|(i, l)| (i, at(l.at))).collect();
        places.sort_by(|a, b| a.1.total_cmp(&b.1));
        // Names keep clear of the one above.
        let mut free = f64::NEG_INFINITY;
        for (i, y) in places {
            let line = &plan.lines[i];
            out.push(dashed((x0, y), (x1, y)));
            let half = if line.value.is_empty() { 0.65 } else { 1.25 } * size;
            let place = y.max(free + half);
            free = place + half;
            let x = x1 + size * 0.5;
            let words = |y, text: &str| Mark::Words { x, y, side: Side::Start, text: text.into() };
            if line.value.is_empty() {
                out.push(words(place, &line.name));
            } else {
                out.push(words(place - size * 0.6, &line.name));
                out.push(words(place + size * 0.6, &line.value));
            }
        }
    }
    // An arrow leaves one bar and comes down on the other, a little inside both middles, so two
    // that meet at a bar stay apart.
    for (arrow, row) in plan.arrows.iter().zip(&plan.rows) {
        let inward = size * 0.4 * if arrow.to > arrow.from { 1.0 } else { -1.0 };
        let ((a, tip_a), (b, tip_b)) = (end(arrow, arrow.from), end(arrow, arrow.to));
        let (a, b) = (a + inward, b - inward);
        let wide = width(&arrow.text, size, &plan.font) + size * 1.2;
        let gap = size * 0.4 + plan.label;
        let mut line = |from, to, arrow| {
            out.push(Mark::Line { from, to, dashed: false, arrow });
        };
        let (x, y) = if plan.horizontal {
            // Past the label of a bar that fills the plot.
            let x = x1 + plan.label + plan.pill * (*row as f64 + 0.5);
            line((at(tip_a) + gap, a), (x, a), false);
            line((x, a), (x, b), false);
            line((x, b), (at(tip_b) + gap, b), true);
            (x, (a + b) / 2.0)
        } else {
            let y = y0 - plan.label - size * (1.1 + 2.2 * *row as f64);
            line((a, at(tip_a) - gap), (a, y), false);
            line((a, y), (b, y), false);
            line((b, y), (b, at(tip_b) - gap), true);
            (inside((a + b) / 2.0, wide, (x0, x1)), y)
        };
        out.push(Mark::Pill { x, y, w: wide, h: size * 1.6, text: arrow.text.clone() });
    }
    out
}

/// The middle nearest `x` for something `wide` that has to stay between two edges, or halfway
/// between them when it is wider.
fn inside(x: f64, wide: f64, (left, right): (f64, f64)) -> f64 {
    if wide >= right - left {
        return (left + right) / 2.0;
    }
    x.max(left + wide / 2.0).min(right - wide / 2.0)
}

/// Draw the marks as SVG.
pub(crate) fn svg(out: &mut String, marks: &[Mark], theme: &Theme, size: f64) {
    let words = |out: &mut String, x: f64, y: f64, side: Side, text: &str| {
        let side = match side {
            Side::Start => "start",
            Side::Middle => "middle",
        };
        let _ = write!(
            out,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"{side}\" fill=\"{}\">{}</text>",
            f(x),
            f(y + size * 0.35),
            esc(&theme.text),
            esc(text)
        );
    };
    let ink = esc(&theme.structure);
    for mark in marks {
        match mark {
            Mark::Line { from, to, dashed, arrow } => {
                let dash = if *dashed { " stroke-dasharray=\"6 4.5\"" } else { "" };
                let long = (to.0 - from.0).hypot(to.1 - from.1);
                let (ux, uy) = match long > 0.0 {
                    true => ((to.0 - from.0) / long, (to.1 - from.1) / long),
                    false => (0.0, 0.0),
                };
                // `data-mark` tells it from the grid, for the page. The line stops inside its head, so its square end does not show at the point.
                let short = if *arrow { long.min(4.0) } else { 0.0 };
                let _ = write!(
                    out,
                    "<line data-mark=\"\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{ink}\" stroke-width=\"1.5\"{dash}/>",
                    f(from.0),
                    f(from.1),
                    f(to.0 - ux * short),
                    f(to.1 - uy * short),
                );
                if *arrow {
                    let (bx, by) = (to.0 - ux * 7.0, to.1 - uy * 7.0);
                    let _ = write!(
                        out,
                        "<path d=\"M {} {} L {} {} L {} {} Z\" fill=\"{ink}\"/>",
                        f(to.0),
                        f(to.1),
                        f(bx - uy * 3.5),
                        f(by + ux * 3.5),
                        f(bx + uy * 3.5),
                        f(by - ux * 3.5),
                    );
                }
            }
            Mark::Words { x, y, side, text } => words(out, *x, *y, *side, text),
            Mark::Pill { x, y, w, h, text } => {
                let _ = write!(
                    out,
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{}\" stroke=\"{ink}\" stroke-width=\"1\"/>",
                    f(x - w / 2.0),
                    f(y - h / 2.0),
                    f(*w),
                    f(*h),
                    f(h / 2.0),
                    esc(&theme.background),
                );
                words(out, *x, *y, Side::Middle, text);
            }
        }
    }
}

impl SlideWriter<'_> {
    /// Start a group that covers `rect`; its children keep the slide's coordinates.
    pub(crate) fn open_group(&mut self, name: &str, rect: &Rect) {
        let id = self.id();
        let (x, y) = (emu(rect.x), emu(rect.y));
        let (w, h) = (emu(rect.w).max(0), emu(rect.h).max(0));
        let _ = write!(
            self.shapes,
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"{x}\" y=\"{y}\"/>\
<a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>",
            esc(name)
        );
    }

    /// A chart's marks as lines and text of their own.
    pub(crate) fn marks(&mut self, chart: &str, marks: &[Mark], style: &TextStyle) {
        let size = style.size * PX / 72.0;
        let ink = solid(&self.theme.structure);
        for (n, mark) in marks.iter().enumerate() {
            let id = self.id();
            match mark {
                Mark::Line { from, to, dashed, arrow } => {
                    let flip = |on: bool, name: &str| match on {
                        true => format!(" {name}=\"1\""),
                        false => String::new(),
                    };
                    let place = |v: f64| emu(v / PX);
                    let _ = write!(
                        self.shapes,
                        "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{} line {}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr>\
<p:spPr><a:xfrm{}{}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom><a:ln w=\"14288\">{ink}{}{}</a:ln></p:spPr></p:cxnSp>",
                        esc(chart),
                        n + 1,
                        flip(to.0 < from.0, "flipH"),
                        flip(to.1 < from.1, "flipV"),
                        place(from.0.min(to.0)),
                        place(from.1.min(to.1)),
                        place((to.0 - from.0).abs()),
                        place((to.1 - from.1).abs()),
                        if *dashed { "<a:prstDash val=\"dash\"/>" } else { "" },
                        if *arrow { "<a:tailEnd type=\"triangle\"/>" } else { "" },
                    );
                }
                Mark::Words { x, y, side, text } => {
                    let (w, h) = (width(text, size, &style.font), size * 1.3);
                    let (left, align) = match side {
                        Side::Start => (*x, "left"),
                        Side::Middle => (x - w / 2.0, "center"),
                    };
                    let rect = Rect { x: left / PX, y: (y - h / 2.0) / PX, w: w / PX, h: h / PX };
                    self.mark_text(
                        id,
                        &format!("{chart} label {}", n + 1),
                        &rect,
                        text,
                        style,
                        align,
                        "",
                    );
                }
                Mark::Pill { x, y, w, h, text } => {
                    let rect =
                        Rect { x: (x - w / 2.0) / PX, y: (y - h / 2.0) / PX, w: w / PX, h: h / PX };
                    let look =
                        format!("{}<a:ln w=\"9525\">{ink}</a:ln>", solid(&self.theme.background));
                    self.mark_text(
                        id,
                        &format!("{chart} change {}", n + 1),
                        &rect,
                        text,
                        style,
                        "center",
                        &look,
                    );
                }
            }
        }
    }

    /// Words on one line, in a rounded box when they have a `look`.
    #[allow(clippy::too_many_arguments)]
    fn mark_text(
        &mut self,
        id: u32,
        name: &str,
        rect: &Rect,
        text: &str,
        style: &TextStyle,
        align: &str,
        look: &str,
    ) {
        let style =
            TextStyle { color: self.theme.text.clone(), align: align.into(), ..style.clone() };
        let run = Run { text: text.into(), ..Run::default() };
        let words = paragraphs(&[Paragraph { runs: vec![run], bullet: 0 }], &style, self.theme);
        let (shape, look, kind) = match look {
            "" => {
                ("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>", "<a:noFill/>", " txBox=\"1\"")
            }
            look => (
                "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val 50000\"/></a:avLst></a:prstGeom>",
                look,
                "",
            ),
        };
        let _ = write!(
            self.shapes,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr{kind}/><p:nvPr/></p:nvSpPr>\
<p:spPr>{}{shape}{look}</p:spPr><p:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"ctr\">\
<a:noAutofit/></a:bodyPr><a:lstStyle/>{words}</p:txBody></p:sp>",
            esc(name),
            xfrm(rect, "a:xfrm"),
        );
    }
}
