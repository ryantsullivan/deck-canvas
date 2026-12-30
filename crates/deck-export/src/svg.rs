//! A slide as SVG: what the canvas shows, what Claude's look tool sees, and the picture behind
//! PNG and PDF exports. Self-contained, with no scripts and no external references.

use std::fmt::Write;

use deck_model::connector::ConnectorScene;
use deck_model::fit::{self, LINE_HEIGHT};
use deck_model::icons;
use deck_model::layout::{Item, ItemKind, PAGE_H, PAGE_W, Scene, TextStyle, Theme, text_rect};
use deck_model::markup::{Paragraph, from_right};
use deck_model::model::Rect;
use deck_model::web::scene::{Frame, Paint, Para, Stroke};

use crate::embed;
use crate::media::Media;
use crate::xml::esc;
use crate::{svg_chart, svg_diagram};

/// CSS pixels per inch; the SVG's user units are pixels of the 13.333 x 7.5 in page.
pub const PX: f64 = 96.0;

fn px(inches: f64) -> String {
    let v = (inches * PX * 100.0).round() / 100.0;
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// Draw a slide. `width_px` sets the picture's size; the drawing scales to it. Pictures
/// and embedded blocks come from `media`; a picture that is not there, an embed with no block, or with one that cannot be cleaned, is
/// drawn as a placeholder.
pub fn slide(scene: &Scene, theme: &Theme, width_px: f64, media: &Media) -> String {
    let page = Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H };
    view(scene, theme, &page, width_px, media)
}

/// Draw the part of a slide inside `area` (in inches), such as one element with a margin.
pub fn view(scene: &Scene, theme: &Theme, area: &Rect, width_px: f64, media: &Media) -> String {
    // The whole page is 1280 x 720: its 13.333 in is a rounded 13 1/3.
    let full = area.x == 0.0 && area.y == 0.0 && area.w == PAGE_W && area.h == PAGE_H;
    let (vx, vy, w, h) = if full {
        (0.0, 0.0, (PAGE_W * PX).round(), (PAGE_H * PX).round())
    } else {
        (area.x * PX, area.y * PX, area.w.max(0.01) * PX, area.h.max(0.01) * PX)
    };
    let height_px = width_px * h / w;
    let r = |v: f64| (v * 100.0).round() / 100.0;
    // Without `geometricPrecision` a browser may round each letter's width to the screen's pixels,
    // and lines no longer end where they were measured to.
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" \
text-rendering=\"geometricPrecision\">\
<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>",
        r(width_px),
        r(height_px),
        r(vx),
        r(vy),
        r(w),
        r(h),
        r(vx),
        r(vy),
        r(w),
        r(h),
        esc(&theme.background)
    );
    if let Some(fill) = &scene.page {
        let whole = format!("<rect width=\"1280\" height=\"720\" fill=\"{}\"/>", esc(fill));
        out.push_str(&whole);
    }
    items(&mut out, &scene.slide, &scene.items, theme, media);
    out.push_str("</svg>");
    out
}

fn items(out: &mut String, slide: &str, items: &[Item], theme: &Theme, media: &Media) {
    for item in items {
        let _ = write!(out, "<g data-id=\"{}\">", esc(&item.id));
        draw(out, slide, item, theme, media);
        out.push_str("</g>");
    }
}

fn draw(out: &mut String, slide: &str, item: &Item, theme: &Theme, media: &Media) {
    match &item.kind {
        ItemKind::Text { paragraphs, style } => {
            text(out, &item.rect, paragraphs, style, theme, 0.0)
        }
        ItemKind::Shape { preset, fill, line, weight, paragraphs, style } => {
            let fill = fill.as_deref().map(esc).unwrap_or_else(|| "none".into());
            let stroke = match line {
                Some(color) => {
                    format!(" stroke=\"{}\" stroke-width=\"{}\"", esc(color), points_wide(*weight))
                }
                None => String::new(),
            };
            let _ = write!(
                out,
                "<path d=\"{}\" fill=\"{fill}\"{stroke}/>",
                shape_path(preset, &item.rect)
            );
            text(out, &text_rect(preset, item.rect), paragraphs, style, theme, fit::SHAPE_INSET);
        }
        ItemKind::Chart(chart) => {
            if svg_chart::chart(out, &item.rect, chart, theme).is_none() {
                placeholder(out, &item.rect, &format!("{:?} chart", chart.spec.chart), theme);
            }
        }
        ItemKind::Embed { canvas, src, view } => {
            match media
                .blocks
                .get(&item.id)
                .and_then(|b| Some((b, embed::clean(&b.svg, &format!("{slide}-{}", item.id))?)))
            {
                Some((block, clean)) => {
                    // The block's own size maps onto the frame, and nothing it draws leaves the frame.
                    let _ = write!(
                        out,
                        "<svg x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\" overflow=\"hidden\"><title>{}</title>{}</svg>",
                        px(item.rect.x),
                        px(item.rect.y),
                        px(item.rect.w.max(0.0)),
                        px(item.rect.h.max(0.0)),
                        clean.width,
                        clean.height,
                        esc(&block.title),
                        clean.svg
                    );
                }
                _ => {
                    let what = match view {
                        Some(view) => format!("{src} · {view}"),
                        None => src.clone(),
                    };
                    placeholder(out, &item.rect, &format!("{canvas}: {what}"), theme);
                }
            }
        }
        ItemKind::Diagram { drawing } => {
            svg_diagram::diagram(out, &item.rect, drawing, &format!("{slide}-{}", item.id), theme)
        }
        ItemKind::Image(picture) => match media.pictures.get(&picture.src) {
            Some(found) => {
                let r = &item.rect;
                let _ = write!(
                    out,
                    "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"xMidYMid {}\" role=\"img\" aria-label=\"{}\" href=\"{}\"/>",
                    px(r.x),
                    px(r.y),
                    px(r.w.max(0.0)),
                    px(r.h.max(0.0)),
                    if picture.cover { "slice" } else { "meet" },
                    esc(&picture.alt),
                    esc(&found.href())
                );
            }
            None => placeholder(out, &item.rect, &format!("Picture `{}`", picture.src), theme),
        },
        ItemKind::Icon { drawing, .. } => {
            svg_diagram::diagram(out, &item.rect, drawing, &format!("{slide}-{}", item.id), theme)
        }
        ItemKind::Table(table) => {
            let r = &item.rect;
            let mut y = r.y;
            for (n, row) in table.rows.iter().enumerate() {
                y += row.height;
                // A rule under the header and a lighter one between rows; none after the last.
                if n + 1 < table.rows.len() || row.header {
                    let (color, w) =
                        if row.header { (&table.rule, 1.33) } else { (&table.line, 1.0) };
                    let _ = write!(
                        out,
                        "<path d=\"M {} {} H {}\" stroke=\"{}\" stroke-width=\"{w}\"/>",
                        px(r.x),
                        px(y),
                        px(r.x + r.w),
                        esc(color)
                    );
                }
            }
            for (n, c, rect) in table.cells(r) {
                text(out, &rect, &table.rows[n].cells[c], &table.cell_style(n, c), theme, 0.0);
            }
        }
        ItemKind::Connector(line) => {
            connector(out, line);
            if let Some(label) = &line.label {
                let words = deck_model::markup::parse(&label.text);
                text(out, &label.rect, &words, &label.style, theme, 0.0);
            }
        }
        ItemKind::Frame(f) => {
            paint(out, &item.rect, f.preset.as_deref(), &f.paint);
            words(out, slide, item, f, theme);
        }
        ItemKind::Grid(grid) => {
            for c in &grid.cells {
                let fill = Paint { edges: Default::default(), ..c.frame.paint.clone() };
                paint(out, &c.rect, None, &fill);
            }
            for c in &grid.cells {
                sides(out, &c.rect, &c.frame.paint.edges, true);
            }
            for c in &grid.cells {
                words(out, slide, item, &c.frame, theme);
            }
        }
        ItemKind::Group { items: inner, .. } => items(out, slide, inner, theme, media),
        ItemKind::Placeholder { label, style: None } => placeholder(out, &item.rect, label, theme),
        // The words stand where the ones that take their place will.
        ItemKind::Placeholder { label, style: Some(style) } => {
            frame(out, &item.rect, theme, 0.45);
            text(out, &item.rect, &deck_model::markup::parse(label), style, theme, 0.0);
        }
    }
}

/// The fill of a box and the lines around it, which stand inside it.
fn paint(out: &mut String, r: &Rect, preset: Option<&str>, p: &Paint) {
    if p.is_bare() {
        return;
    }
    let fill = p.fill.as_deref().map_or_else(|| "none".into(), esc);
    let around = p.around();
    let line = around.map_or(String::new(), |s| {
        format!(
            " stroke=\"{}\" stroke-width=\"{}\"{}",
            esc(&s.color),
            points_wide(s.weight),
            dash(s)
        )
    });
    // A line is drawn over the middle of an outline, and in a box it is all inside.
    let half = around.map_or(0.0, |s| s.weight / 144.0);
    let inner = Rect {
        x: r.x + half,
        y: r.y + half,
        w: (r.w - 2.0 * half).max(0.0),
        h: (r.h - 2.0 * half).max(0.0),
    };
    if let Some(preset) = preset {
        let _ = write!(out, "<path d=\"{}\" fill=\"{fill}\"{line}/>", shape_path(preset, &inner));
        return;
    }
    if p.fill.is_some() || around.is_some() {
        let round = (p.radius - half).max(0.0);
        let _ = write!(
            out,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{} fill=\"{fill}\"{line}/>",
            px(inner.x),
            px(inner.y),
            px(inner.w),
            px(inner.h),
            if round > 0.0 { format!(" rx=\"{}\"", px(round)) } else { String::new() },
        );
    }
    if around.is_none() {
        sides(out, r, &p.edges, false);
    }
}

fn dash(s: &Stroke) -> &'static str {
    if s.dashed { " stroke-dasharray=\"4 3\"" } else { "" }
}

/// A line on some sides of a box: inside it, or on its sides as those of a table's cells are.
fn sides(out: &mut String, r: &Rect, edges: &[Option<Stroke>; 4], on: bool) {
    let (l, t, right, b) = (r.x, r.y, r.x + r.w, r.y + r.h);
    for (i, s) in edges.iter().enumerate() {
        let Some(s) = s else { continue };
        let half = if on { 0.0 } else { s.weight / 144.0 };
        let ((x0, y0), (x1, y1)) = match i {
            0 => ((l, t + half), (right, t + half)),
            1 => ((right - half, t), (right - half, b)),
            2 => ((l, b - half), (right, b - half)),
            _ => ((l + half, t), (l + half, b)),
        };
        let _ = write!(
            out,
            "<path d=\"M {} {} L {} {}\" stroke=\"{}\" stroke-width=\"{}\"{} fill=\"none\"/>",
            px(x0),
            px(y0),
            px(x1),
            px(y1),
            esc(&s.color),
            points_wide(s.weight),
            dash(s)
        );
    }
}

/// The words of a box, each line where the layout set it.
fn words(out: &mut String, slide: &str, item: &Item, f: &Frame, theme: &Theme) {
    if f.turn != 0 {
        let (cx, cy) = (f.room.x + f.room.w / 2.0, f.room.y + f.room.h / 2.0);
        let _ = write!(out, "<g transform=\"rotate({} {} {})\">", f.turn, px(cx), px(cy));
    }
    paras(out, &f.paras);
    for (i, m) in f.marks.iter().enumerate() {
        paint(out, &m.rect, m.preset.as_deref(), &m.paint);
        if let Some(Ok(drawing)) = m.icon.as_deref().map(|n| icons::drawing(n, m.color.clone())) {
            let id = format!("{slide}-{}-{i}", item.id);
            svg_diagram::diagram(out, &icons::square(m.rect), &drawing, &id, theme);
        }
        paras(out, &m.paras);
    }
    if f.turn != 0 {
        out.push_str("</g>");
    }
}

fn paras(out: &mut String, all: &[Para]) {
    let two = |v: f64| (v * 100.0).round() / 100.0;
    for p in all {
        if let Some((line, bit)) =
            p.lines.first().filter(|_| p.bullet > 0).and_then(|l| Some((l, l.bits.first()?)))
        {
            // The mark of an item stands left of its first line.
            let em = bit.size / 72.0;
            let _ = write!(
                out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>",
                px(bit.x - 0.7 * em),
                px(line.base - 0.33 * em),
                px(0.17 * em),
                esc(&bit.color)
            );
        }
        for l in &p.lines {
            for b in l.bits.iter().filter(|b| !b.text.trim().is_empty()) {
                let _ = write!(
                    out,
                    "<text x=\"{}\" y=\"{}\" xml:space=\"preserve\" style=\"white-space:pre\" \
font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\" fill=\"{}\"",
                    px(b.x),
                    px(l.base),
                    font_family(&b.font),
                    two(b.size * PX / 72.0),
                    b.weight,
                    esc(&b.color)
                );
                if b.italic {
                    out.push_str(" font-style=\"italic\"");
                }
                if b.spacing != 0.0 {
                    let _ = write!(out, " letter-spacing=\"{}\"", two(b.spacing * PX / 72.0));
                }
                if b.fact.is_some() {
                    out.push_str(" class=\"dk-fact\"");
                }
                let _ = write!(out, ">{}</text>", esc(b.text.trim_end()));
            }
        }
    }
}

/// A width in points, as one of the slide's pixels.
fn points_wide(pt: f64) -> f64 {
    (pt * 400.0 / 3.0).round() / 100.0
}

/// The length of an arrowhead and half its width, in inches: PowerPoint's medium triangle on a
/// 1.25 pt line. It grows with the line.
const HEAD: (f64, f64) = (0.09, 0.045);

fn connector(out: &mut String, line: &ConnectorScene) {
    let points = &line.points;
    let color = esc(&line.color);
    let by = line.weight / 1.25;
    let head_size = (HEAD.0 * by, HEAD.1 * by);
    // The line stops at the back of its head, so the point stays sharp.
    let head = |tip: (f64, f64), from: (f64, f64)| {
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let len = dx.hypot(dy);
        let (ux, uy) = if len > 0.0 { (dx / len, dy / len) } else { (1.0, 0.0) };
        let l = head_size.0.min(len);
        let back = (tip.0 - ux * l, tip.1 - uy * l);
        let d = format!(
            "M {} {} L {} {} L {} {} Z",
            px(tip.0),
            px(tip.1),
            px(back.0 - uy * head_size.1),
            px(back.1 + ux * head_size.1),
            px(back.0 + uy * head_size.1),
            px(back.1 - ux * head_size.1)
        );
        (back, d)
    };
    let mut path = points.clone();
    let last = path.len() - 1;
    let mut heads = String::new();
    if line.start_arrow {
        let (back, d) = head(points[0], points[1]);
        path[0] = back;
        heads.push_str(&d);
    }
    if line.end_arrow {
        let (back, d) = head(points[last], points[last - 1]);
        path[last] = back;
        heads.push_str(&d);
    }
    let d: Vec<String> = path.iter().map(|p| format!("{} {}", px(p.0), px(p.1))).collect();
    let dash = match line.dashed {
        true => format!(" stroke-dasharray=\"{} {}\"", (6.0 * by).round(), (4.0 * by).round()),
        false => String::new(),
    };
    let _ = write!(
        out,
        "<path d=\"M {}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\"{dash}/>",
        d.join(" L "),
        points_wide(line.weight)
    );
    if !heads.is_empty() {
        let _ = write!(out, "<path d=\"{heads}\" fill=\"{color}\"/>");
    }
}

/// A dashed outline.
fn frame(out: &mut String, r: &Rect, theme: &Theme, opacity: f64) {
    let _ = write!(
        out,
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.33\" stroke-dasharray=\"5 4\" stroke-opacity=\"{opacity}\"/>",
        px(r.x),
        px(r.y),
        px(r.w.max(0.0)),
        px(r.h.max(0.0)),
        esc(&theme.muted)
    );
}

fn placeholder(out: &mut String, r: &Rect, label: &str, theme: &Theme) {
    frame(out, r, theme, 1.0);
    let style = TextStyle {
        font: theme.body_font.clone(),
        size: 11.0,
        color: theme.muted.clone(),
        bold: false,
        align: "center".into(),
        anchor: "middle".into(),
    };
    text(out, r, &deck_model::markup::parse(label), &style, theme, 0.1);
}

/// The family text falls back to in every renderer.
pub const FALLBACK: &str = "Inter";

/// The value of a `font-family` attribute: the font, then the one drawn where it is not there.
pub(crate) fn font_family(font: &str) -> String {
    if font.eq_ignore_ascii_case(FALLBACK) {
        return esc(font);
    }
    let name: String = font.chars().filter(|c| !matches!(c, '\'' | '"' | '\\')).collect();
    format!("{}, {FALLBACK}", esc(&format!("'{name}'")))
}

/// Text in a frame, broken into lines the way every renderer breaks them.
fn text(
    out: &mut String,
    r: &Rect,
    paragraphs: &[Paragraph],
    style: &TextStyle,
    theme: &Theme,
    inset: f64,
) {
    if paragraphs.iter().all(|p| p.runs.iter().all(|r| r.text.is_empty())) {
        return;
    }
    let frame_w = (r.w - 2.0 * inset).max(0.0);
    let wrapped = fit::wrap(paragraphs, frame_w, style.set());
    let line_h = style.size * LINE_HEIGHT / 72.0;
    let inner_h = r.h - 2.0 * inset;
    let top = r.y
        + inset
        + match style.anchor.as_str() {
            "middle" => (inner_h - wrapped.height) / 2.0,
            "bottom" => inner_h - wrapped.height,
            _ => 0.0,
        };
    let (left, right) = (r.x + inset, r.x + r.w - inset);
    let anchor = match style.align.as_str() {
        "center" => "middle",
        "right" => "end",
        _ => "start",
    };
    let size_px = style.size * PX / 72.0;
    let _ = write!(
        out,
        "<g font-family=\"{}\" font-size=\"{}\" fill=\"{}\"{}>",
        font_family(&style.font),
        (size_px * 100.0).round() / 100.0,
        esc(&style.color),
        if style.bold { " font-weight=\"700\"" } else { "" }
    );
    let mut y = top;
    let mut starts = paragraphs.iter();
    // Words written from the right run that way for the whole paragraph, also a line of it that
    // begins with a number or a name. The marks around a line say so without moving its anchor.
    let mut from_the_right = false;
    for line in &wrapped.lines {
        if line.first {
            from_the_right = starts.next().is_some_and(|p| from_right(&p.plain()));
        }
        if line.spaced {
            y += fit::BULLET_SPACE_PT / 72.0;
        }
        // The baseline sits about four fifths of the way down the line.
        let baseline = y + line_h * 0.8;
        // A line's text runs from its indent to the right edge, aligned in that span, as in
        // PowerPoint; the bullet sits one step before where the text starts.
        let span_left = left + line.indent;
        let (x, start) = match anchor {
            "middle" => {
                let mid = (span_left + right) / 2.0;
                (mid, mid - line.width / 2.0)
            }
            "end" => (right, right - line.width),
            _ => (span_left, span_left),
        };
        if line.first && line.bullet > 0 {
            let _ = write!(
                out,
                "<text x=\"{}\" y=\"{}\">&#8226;</text>",
                px(start - fit::bullet_step(style.size) + 0.05),
                px(baseline)
            );
        }
        if !line.runs.is_empty() {
            let _ = write!(
                out,
                "<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" xml:space=\"preserve\">",
                px(x),
                px(baseline)
            );
            if from_the_right {
                out.push_str("&#8235;");
            }
            for run in &line.runs {
                let mut attrs = String::new();
                if run.bold && !style.bold {
                    attrs.push_str(" font-weight=\"700\"");
                }
                let fact = run.fact.is_some();
                if run.accent || fact {
                    let color = if run.accent { &theme.accent } else { &style.color };
                    let _ = write!(attrs, " fill=\"{}\"", esc(color));
                }
                // The canvas underlines a cited number, in the colour of the span around it; in a
                // file it looks like any other text.
                let (open, close) =
                    if fact { ("<tspan class=\"dk-fact\">", "</tspan>") } else { ("", "") };
                // Spaces at a run's edge become no-break spaces, which every SVG reader keeps.
                let text = esc(&run.text);
                let start = text.len() - text.trim_start_matches(' ').len();
                let end = text.trim_end_matches(' ').len().max(start);
                let _ = write!(
                    out,
                    "{open}<tspan{attrs}>{}{}{}</tspan>{close}",
                    "&#160;".repeat(start),
                    &text[start..end],
                    "&#160;".repeat(text.len() - end)
                );
            }
            if from_the_right {
                out.push_str("&#8236;");
            }
            out.push_str("</text>");
        }
        y += line_h;
    }
    out.push_str("</g>");
}

/// The outline of a preset shape, in the same proportions PowerPoint draws by default.
fn shape_path(preset: &str, r: &Rect) -> String {
    let (x, y, w, h) = (r.x * PX, r.y * PX, r.w.max(0.0) * PX, r.h.max(0.0) * PX);
    let (x2, y2, cx, cy) = (x + w, y + h, x + w / 2.0, y + h / 2.0);
    let ss = w.min(h);
    let f = |v: f64| format!("{}", (v * 100.0).round() / 100.0);
    let poly = |points: &[(f64, f64)]| {
        let mut d = String::new();
        for (i, (px_, py_)) in points.iter().enumerate() {
            let _ = write!(d, "{}{} {} ", if i == 0 { "M" } else { "L" }, f(*px_), f(*py_));
        }
        d.push('Z');
        d
    };
    match preset {
        "ellipse" => format!(
            "M {} {} A {} {} 0 1 0 {} {} A {} {} 0 1 0 {} {} Z",
            f(x),
            f(cy),
            f(w / 2.0),
            f(h / 2.0),
            f(x2),
            f(cy),
            f(w / 2.0),
            f(h / 2.0),
            f(x),
            f(cy)
        ),
        "roundRect" => {
            let k = ss * 0.1667;
            format!(
                "M {} {} H {} A {k} {k} 0 0 1 {} {} V {} A {k} {k} 0 0 1 {} {} H {} A {k} {k} 0 0 1 {} {} V {} A {k} {k} 0 0 1 {} {} Z",
                f(x + k),
                f(y),
                f(x2 - k),
                f(x2),
                f(y + k),
                f(y2 - k),
                f(x2 - k),
                f(y2),
                f(x + k),
                f(x),
                f(y2 - k),
                f(y + k),
                f(x + k),
                f(y)
            )
        }
        "chevron" => {
            let k = ss * 0.5;
            poly(&[(x, y), (x2 - k, y), (x2, cy), (x2 - k, y2), (x, y2), (x + k, cy)])
        }
        "pentagon" => poly(&[
            (cx, y),
            (x2, y + h * 0.382),
            (x + w * 0.809, y2),
            (x + w * 0.191, y2),
            (x, y + h * 0.382),
        ]),
        "homePlate" => {
            let k = ss * 0.5;
            poly(&[(x, y), (x2 - k, y), (x2, cy), (x2 - k, y2), (x, y2)])
        }
        "flowChartMerge" => poly(&[(x, y), (x2, y), (cx, y2)]),
        "triangle" => poly(&[(cx, y), (x2, y2), (x, y2)]),
        "rtTriangle" => poly(&[(x, y), (x2, y2), (x, y2)]),
        "diamond" => poly(&[(cx, y), (x2, cy), (cx, y2), (x, cy)]),
        "rightArrow" => {
            let (k, t) = (ss * 0.5, h * 0.25);
            poly(&[
                (x, y + t),
                (x2 - k, y + t),
                (x2 - k, y),
                (x2, cy),
                (x2 - k, y2),
                (x2 - k, y2 - t),
                (x, y2 - t),
            ])
        }
        "leftArrow" => {
            let (k, t) = (ss * 0.5, h * 0.25);
            poly(&[
                (x2, y + t),
                (x + k, y + t),
                (x + k, y),
                (x, cy),
                (x + k, y2),
                (x + k, y2 - t),
                (x2, y2 - t),
            ])
        }
        "upArrow" => {
            let (k, t) = (ss * 0.5, w * 0.25);
            poly(&[
                (x + t, y2),
                (x + t, y + k),
                (x, y + k),
                (cx, y),
                (x2, y + k),
                (x2 - t, y + k),
                (x2 - t, y2),
            ])
        }
        "downArrow" => {
            let (k, t) = (ss * 0.5, w * 0.25);
            poly(&[
                (x + t, y),
                (x2 - t, y),
                (x2 - t, y2 - k),
                (x2, y2 - k),
                (cx, y2),
                (x, y2 - k),
                (x + t, y2 - k),
            ])
        }
        "plus" => {
            let k = ss * 0.25;
            poly(&[
                (x + k, y),
                (x2 - k, y),
                (x2 - k, y + k),
                (x2, y + k),
                (x2, y2 - k),
                (x2 - k, y2 - k),
                (x2 - k, y2),
                (x + k, y2),
                (x + k, y2 - k),
                (x, y2 - k),
                (x, y + k),
                (x + k, y + k),
            ])
        }
        "line" => format!("M {} {} L {} {}", f(x), f(y), f(x2), f(y2)),
        _ => poly(&[(x, y), (x2, y), (x2, y2), (x, y2)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_model::layout::{lay_out, neutral_layouts};
    use serde_json::json;

    fn draw_slide(elements: serde_json::Value) -> String {
        let slide =
            serde_json::from_value(json!({"id":"s","layout":"exhibit","elements":elements}))
                .unwrap();
        let theme = Theme::neutral();
        slide_svg(
            &lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err(String::new())),
            &theme,
        )
    }

    fn slide_svg(scene: &Scene, theme: &Theme) -> String {
        slide(scene, theme, 1280.0, crate::media::none())
    }

    #[test]
    fn text_runs_keep_their_look_and_are_escaped() {
        let svg = draw_slide(
            json!([{"id":"t","zone":"title","type":"text","text":"A **bold** [[R&D]] <title>"}]),
        );
        assert!(svg.starts_with(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1280\" height=\"720\""
        ));
        assert!(svg.contains("<g data-id=\"t\">"));
        assert!(svg.contains("<tspan>R&amp;D</tspan>") || svg.contains(">R&amp;D</tspan>"));
        assert!(svg.contains("&lt;title&gt;"));
        assert!(!svg.contains("<script") && !svg.contains("href"));
    }

    #[test]
    fn a_long_title_wraps_inside_its_frame() {
        let svg =
            draw_slide(json!([{"id":"t","box":{"x":1.0,"y":1.0,"w":3.0,"h":2.0},"type":"text",
            "text":"A title that is far too long to fit on one line of a narrow frame"}]));
        assert!(svg.matches("<text ").count() >= 2, "{svg}");
    }

    #[test]
    fn shapes_draw_their_outline_and_text() {
        let svg =
            draw_slide(json!([{"id":"c","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"shape",
            "shape":"chevron","text":"Step","style":{"fill":"none","line":"structure"}}]));
        assert!(svg.contains("<path d=\"M96 96 L240 96 L288 144 L240 192 L96 192 L144 144 Z\" fill=\"none\" stroke=\"#3d3d38\""), "{svg}");
        assert!(svg.contains(">Step</tspan>"));
    }

    #[test]
    fn a_line_is_as_thick_as_its_weight_with_a_head_to_match() {
        let line = |weight: &str| {
            draw_slide(json!([
                {"id":"c","type":"connector","from":{"x":1.0,"y":1.0},"to":{"x":4.0,"y":1.0},
                 "arrow":"end","style":{"weight":weight}},
                {"id":"s","box":{"x":1.0,"y":3.0,"w":2.0,"h":1.0},"type":"shape","shape":"rect",
                 "style":{"fill":"none","line":"structure","weight":weight}}]))
        };
        let (thin, thick) = (line("thin"), line("thick"));
        // 4.5 pt is 6 px on a slide of 1280 px.
        assert_eq!(thick.matches("stroke-width=\"6\"").count(), 2, "{thick}");
        assert!(!thin.contains("stroke-width=\"6\""), "{thin}");
        assert_ne!(thin.matches("M 384 96").count(), 0, "{thin}");
        assert_ne!(thick.matches("M 384 96").count(), 0, "the point stays on the end: {thick}");
    }

    #[test]
    fn a_centred_bullet_sits_before_its_text() {
        let svg =
            draw_slide(json!([{"id":"c","box":{"x":1.0,"y":1.0,"w":4.0,"h":1.0},"type":"shape",
            "shape":"rect","text":"- Step one"}]));
        let num = |key: &str, from: &str| -> f64 {
            let at = from.find(key).unwrap() + key.len();
            from[at..at + from[at..].find('"').unwrap()].parse().unwrap()
        };
        let bullet = &svg[svg.find("&#8226;").unwrap() - 40..];
        let bullet_x = num("x=\"", &bullet[bullet.find("<text").unwrap()..]);
        let words = &svg[svg.find("text-anchor=\"middle\"").unwrap() - 40..];
        let mid = num("x=\"", &words[words.find("<text").unwrap()..]);
        let half =
            fit::width("Step one", fit::Type { font: "Inter", size: 14.0, bold: false }) / 2.0 * PX;
        assert!(bullet_x < mid - half, "bullet at {bullet_x}, text from {}", mid - half);
    }

    #[test]
    fn a_font_that_is_not_there_falls_back_to_the_shipped_one() {
        assert_eq!(font_family("Inter"), "Inter");
        let said = font_family("Lark \"Serif\" & Co");
        assert!(said.contains("Lark Serif &amp; Co") && said.ends_with(", Inter"), "{said}");
    }

    #[test]
    fn an_embed_draws_its_block_or_a_placeholder() {
        let slide_with = |svg: &str| {
            let s = serde_json::from_value(json!({"id":"s","layout":"blank","elements":[
                {"id":"e","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"embed","kind":"sheet",
                 "src":"plan.sheet","view":"A1:B4"}]}))
            .unwrap();
            let theme = Theme::neutral();
            let scene = lay_out(&s, &neutral_layouts(), &theme, &|_: &str| Err(String::new()));
            let blocks = std::collections::HashMap::from([(
                "e".to_string(),
                embed::Block { svg: svg.into(), title: "Plan".into() },
            )]);
            slide(&scene, &theme, 1280.0, &Media { blocks, ..Media::default() })
        };
        let ok = slide_with(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"96\" height=\"48\"><rect/></svg>",
        );
        assert!(
            ok.contains("<svg x=\"96\" y=\"96\" width=\"192\" height=\"96\" viewBox=\"0 0 96 48\" overflow=\"hidden\"><title>Plan</title><svg"),
            "{ok}"
        );
        let bad = slide_with("<svg onload=\"x()\"/>");
        assert!(!bad.contains("onload") && bad.contains("sheet: plan.sheet · A1:B4"), "{bad}");
    }

    #[test]
    fn a_view_shows_one_area_of_the_slide() {
        let theme = Theme::neutral();
        let scene = Scene { slide: "s".into(), items: vec![], notes: vec![], page: None };
        let area = Rect { x: 1.0, y: 2.0, w: 2.0, h: 1.0 };
        let svg = view(&scene, &theme, &area, 400.0, crate::media::none());
        assert!(svg.contains("width=\"400\" height=\"200\" viewBox=\"96 192 192 96\""), "{svg}");
    }

    #[test]
    fn the_picture_scales_to_the_asked_width() {
        let theme = Theme::neutral();
        let scene = Scene { slide: "s".into(), items: vec![], notes: vec![], page: None };
        assert!(
            slide(&scene, &theme, 640.0, crate::media::none())
                .contains("width=\"640\" height=\"360\" viewBox=\"0 0 1280 720\"")
        );
    }

    #[test]
    fn a_table_draws_its_cells_and_rules_and_a_connector_its_head() {
        let svg = draw_slide(json!([
            {"id":"t","zone":"main","type":"table","rows":[["Step","Hours"],["Intake","1,250"],["Payment","90"]]},
            {"id":"g","box":{"x":1.0,"y":1.0,"w":4.0,"h":1.0},"type":"group","children":[
                {"id":"a","box":{"x":0.0,"y":0.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"},
                {"id":"b","box":{"x":3.0,"y":0.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"}]},
            {"id":"c","type":"connector","from":{"element":"a"},"to":{"element":"b"}}
        ]));
        // The rule under the header and one between the two rows below it.
        let table =
            svg.split("data-id=\"t\"").nth(1).unwrap().split("data-id=\"g\"").next().unwrap();
        assert_eq!(table.matches("<path").count(), 2, "{table}");
        assert!(table.contains("text-anchor=\"end\""), "numbers align right");
        assert!(svg.contains("<g data-id=\"g\"><g data-id=\"a\">"), "{svg}");
        // The line stops at its head, whose point touches the box at x = 4 in.
        let line = svg.split("data-id=\"c\"").nth(1).unwrap();
        assert!(line.contains("M 192 144 L 375.36 144") && line.contains("M 384 144"), "{line}");
    }
}
