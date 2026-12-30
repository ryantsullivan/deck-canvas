//! A diagram as SVG: the drawing's viewBox scaled into the item's box, centred, with every part a
//! group that names its anchor, so the canvas can tie a click or a comment back to the part.

use std::fmt::Write;

use deck_model::diagram::{Drawing, Label, Node, Paint, Segment};
use deck_model::fit::LINE_HEIGHT;
use deck_model::layout::Theme;
use deck_model::model::Rect;

use crate::svg::PX;
use crate::svg::font_family;
use crate::xml::esc;

fn n(v: f64) -> String {
    let v = (v * 100.0).round() / 100.0;
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// Draw `drawing` into `r` (inches). `scope` keeps the drawing's ids apart from other items'.
pub fn diagram(out: &mut String, r: &Rect, drawing: &Drawing, scope: &str, theme: &Theme) {
    let v = drawing.view;
    let _ = write!(
        out,
        "<svg x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"xMidYMid meet\" overflow=\"hidden\">",
        n(r.x * PX),
        n(r.y * PX),
        n(r.w.max(0.0) * PX),
        n(r.h.max(0.0) * PX),
        n(v.x),
        n(v.y),
        n(v.w),
        n(v.h)
    );
    for node in &drawing.nodes {
        draw(out, node, scope, theme);
    }
    out.push_str("</svg>");
}

fn draw(out: &mut String, node: &Node, scope: &str, theme: &Theme) {
    match node {
        Node::Group { id, anchor, children } => {
            let _ = write!(out, "<g id=\"{}-{}\"", esc(scope), esc(id));
            if let Some(anchor) = anchor {
                let _ = write!(out, " data-anchor=\"{}\"", esc(anchor));
            }
            out.push('>');
            for child in children {
                draw(out, child, scope, theme);
            }
            out.push_str("</g>");
        }
        Node::Rect { x, y, w, h, radius, paint, .. } => {
            let _ = write!(
                out,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
                n(*x),
                n(*y),
                n(*w),
                n(*h)
            );
            if *radius > 0.0 {
                let _ = write!(out, " rx=\"{}\"", n(*radius));
            }
            paint_attrs(out, paint);
            out.push_str("/>");
        }
        Node::Ellipse { cx, cy, rx, ry, paint, .. } => {
            let _ = write!(
                out,
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"",
                n(*cx),
                n(*cy),
                n(*rx),
                n(*ry)
            );
            paint_attrs(out, paint);
            out.push_str("/>");
        }
        Node::Lines { points, closed, paint, .. } => {
            let tag = if *closed { "polygon" } else { "polyline" };
            let pts: Vec<String> =
                points.iter().map(|p| format!("{},{}", n(p.0), n(p.1))).collect();
            let _ = write!(out, "<{tag} points=\"{}\"", pts.join(" "));
            paint_attrs(out, paint);
            out.push_str("/>");
            if !closed && points.len() >= 2 {
                let last = points.len() - 1;
                arrows(out, paint, (points[1], points[0]), (points[last - 1], points[last]));
            }
        }
        Node::Path { segments, paint, .. } => {
            let _ = write!(out, "<path d=\"{}\"", path_data(segments));
            paint_attrs(out, paint);
            out.push_str("/>");
            if let Some((start, end)) = path_ends(segments) {
                arrows(out, paint, start, end);
            }
        }
        Node::Text(label) => text(out, label, scope, theme),
    }
}

fn paint_attrs(out: &mut String, p: &Paint) {
    let _ =
        write!(out, " fill=\"{}\"", p.fill.as_deref().map(esc).unwrap_or_else(|| "none".into()));
    if let Some(stroke) = &p.stroke {
        let w = if p.width > 0.0 { p.width } else { 1.0 };
        let _ = write!(out, " stroke=\"{}\" stroke-width=\"{}\"", esc(stroke), n(w));
        if p.round {
            out.push_str(" stroke-linecap=\"round\" stroke-linejoin=\"round\"");
        }
        if p.dashed {
            let _ = write!(out, " stroke-dasharray=\"{} {}\"", n(w * 3.0), n(w * 2.0));
        }
    }
}

/// The SVG path data of a drawing's segments.
pub fn path_data(segments: &[Segment]) -> String {
    let mut d = Vec::new();
    for s in segments {
        d.push(match *s {
            Segment::Move(x, y) => format!("M{} {}", n(x), n(y)),
            Segment::Line(x, y) => format!("L{} {}", n(x), n(y)),
            Segment::Quad(a, b, x, y) => format!("Q{} {} {} {}", n(a), n(b), n(x), n(y)),
            Segment::Cubic(a, b, c, e, x, y) => {
                format!("C{} {} {} {} {} {}", n(a), n(b), n(c), n(e), n(x), n(y))
            }
            Segment::Close => "Z".into(),
        });
    }
    d.join(" ")
}

type Pt = (f64, f64);

/// The direction a path leaves its first point and enters its last: `((toward, from), (from, to))`.
/// Each looks back past control points that sit on the end itself.
pub fn path_ends(segments: &[Segment]) -> Option<((Pt, Pt), (Pt, Pt))> {
    let mut first: Option<(Pt, Pt)> = None;
    let mut last: Option<(Pt, Pt)> = None;
    let mut at: Option<Pt> = None;
    for s in segments {
        // The segment's points in order, from its start to its end.
        let points: Vec<Pt> = match *s {
            Segment::Move(x, y) => {
                at = Some((x, y));
                continue;
            }
            Segment::Line(x, y) => vec![(x, y)],
            Segment::Quad(a, b, x, y) => vec![(a, b), (x, y)],
            Segment::Cubic(a, b, c, d, x, y) => vec![(a, b), (c, d), (x, y)],
            Segment::Close => return None,
        };
        let from = at?;
        let end = *points.last()?;
        let mut chain = vec![from];
        chain.extend(&points);
        if first.is_none() {
            let toward = chain[1..].iter().find(|p| **p != from).copied().unwrap_or(end);
            first = Some((toward, from));
        }
        let back = chain.iter().rev().find(|p| **p != end).copied().unwrap_or(from);
        last = Some((back, end));
        at = Some(end);
    }
    Some((first?, last?))
}

fn arrows(out: &mut String, paint: &Paint, start: (Pt, Pt), end: (Pt, Pt)) {
    let Some(color) = &paint.stroke else { return };
    let w = if paint.width > 0.0 { paint.width } else { 1.0 };
    for (on, (from, to)) in [(paint.arrow_start, start), (paint.arrow_end, end)] {
        if !on {
            continue;
        }
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let size = w * 3.0 + 4.0;
        let base = (to.0 - ux * size, to.1 - uy * size);
        let half = size * 0.5;
        let _ = write!(
            out,
            "<polygon points=\"{},{} {},{} {},{}\" fill=\"{}\"/>",
            n(to.0),
            n(to.1),
            n(base.0 - uy * half),
            n(base.1 + ux * half),
            n(base.0 + uy * half),
            n(base.1 - ux * half),
            esc(color)
        );
    }
}

fn text(out: &mut String, l: &Label, scope: &str, theme: &Theme) {
    let _ = write!(
        out,
        "<text id=\"{}-{}\" x=\"{}\" y=\"{}\" font-family=\"{}\" font-size=\"{}\" fill=\"{}\" text-anchor=\"{}\"{}>",
        esc(scope),
        esc(&l.id),
        n(l.x),
        n(l.y),
        font_family(&theme.body_font),
        n(l.size),
        esc(&l.color),
        esc(&l.align),
        if l.bold { " font-weight=\"bold\"" } else { "" }
    );
    for (i, line) in l.lines.iter().enumerate() {
        let dy = if i == 0 { 0.0 } else { l.size * LINE_HEIGHT };
        let _ = write!(out, "<tspan x=\"{}\" dy=\"{}\">{}</tspan>", n(l.x), n(dy), esc(line));
    }
    out.push_str("</text>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_model::diagram::compile;

    #[test]
    fn draws_parts_labels_and_arrows() {
        let source = r#"<svg viewBox="0 0 200 100">
  <g id="a" anchor="Approvals lane">
    <rect x={10} y={10} width={80} height={40} rx={6} fill={tokens.accent}/>
    <text id="a-label" x={50} y={35} textAnchor="middle" fill={tokens.background}>Approve{"\n"}& sign</text>
  </g>
  <g id="link" anchor="Hand-off">
    <line x1={90} y1={30} x2={180} y2={30} stroke={tokens.muted} strokeWidth={2} strokeDasharray="4 2" markerEnd="arrow"/>
  </g>
</svg>"#;
        let d = compile(source, &Theme::neutral(), None).unwrap();
        let mut out = String::new();
        let r = Rect { x: 1.0, y: 1.0, w: 4.0, h: 2.0 };
        diagram(&mut out, &r, &d, "s1-d", &Theme::neutral());
        assert!(
            out.starts_with(
                "<svg x=\"96\" y=\"96\" width=\"384\" height=\"192\" viewBox=\"0 0 200 100\""
            ),
            "{out}"
        );
        assert!(out.contains("<g id=\"s1-d-a\" data-anchor=\"Approvals lane\">"), "{out}");
        assert!(out.contains("rx=\"6\" fill=\"#2f5d8a\""), "{out}");
        assert!(out.contains("<tspan x=\"50\" dy=\"0\">Approve</tspan><tspan x=\"50\" dy=\"16.8\">&amp; sign</tspan>"), "{out}");
        assert!(out.contains("stroke-dasharray=\"6 4\""), "{out}");
        // The arrowhead's tip is the line's end.
        assert!(out.contains("<polygon points=\"180,30 "), "{out}");
    }

    #[test]
    fn path_ends_follow_the_curve() {
        let s = vec![Segment::Move(0.0, 0.0), Segment::Cubic(10.0, 0.0, 20.0, 10.0, 20.0, 20.0)];
        let ((toward, from), (c, end)) = path_ends(&s).unwrap();
        assert_eq!((toward, from), ((10.0, 0.0), (0.0, 0.0)));
        assert_eq!((c, end), ((20.0, 10.0), (20.0, 20.0)));
        assert_eq!(path_data(&s), "M0 0 C10 0 20 10 20 20");
        // A control point on the end itself is looked past.
        let s = vec![Segment::Move(0.0, 0.0), Segment::Cubic(0.0, 0.0, 20.0, 20.0, 20.0, 20.0)];
        let ((toward, _), (back, _)) = path_ends(&s).unwrap();
        assert_eq!((toward, back), ((20.0, 20.0), (0.0, 0.0)));
    }
}
