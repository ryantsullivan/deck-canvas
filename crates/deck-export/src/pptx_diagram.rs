//! A diagram as native PowerPoint shapes: the diagram is one group, each part a group named by its
//! anchor, each rect and ellipse a preset shape, each line, polyline, polygon and path a custom
//! geometry with its arrowheads as line ends, and each label a text box. A box moves with its
//! label, and every word stays editable.

use std::fmt::Write;

use deck_model::diagram::{self, Drawing, Label, Node, Paint, Segment};
use deck_model::fit::LINE_HEIGHT;
use deck_model::layout::Theme;
use deck_model::model::Rect;

use crate::pptx::line_spacing;
use crate::xml::{esc, hex};

const EMU: f64 = 914_400.0;

/// How the drawing's units map onto the slide: inches = offset + units * scale.
struct Map {
    ox: f64,
    oy: f64,
    vx: f64,
    vy: f64,
    scale: f64,
}

impl Map {
    fn new(r: &Rect, v: &Rect) -> Self {
        let scale = (r.w / v.w).min(r.h / v.h).max(0.0);
        Map {
            ox: r.x + (r.w - v.w * scale) / 2.0,
            oy: r.y + (r.h - v.h * scale) / 2.0,
            vx: v.x,
            vy: v.y,
            scale,
        }
    }

    fn x(&self, u: f64) -> i64 {
        emu(self.ox + (u - self.vx) * self.scale)
    }

    fn y(&self, u: f64) -> i64 {
        emu(self.oy + (u - self.vy) * self.scale)
    }

    /// A size in drawing units as points on the slide.
    fn pt(&self, u: f64) -> f64 {
        u * self.scale * 72.0
    }
}

fn emu(inches: f64) -> i64 {
    if inches.is_finite() { (inches * EMU).round() as i64 } else { 0 }
}

/// The writer's state: the next shape id and the shapes written.
pub struct Shapes<'a> {
    pub next_id: &'a mut u32,
    pub out: &'a mut String,
}

impl Shapes<'_> {
    fn id(&mut self) -> u32 {
        *self.next_id += 1;
        *self.next_id
    }

    /// Write a group around what `children` writes, framed by the boxes the children were written
    /// with, so the group's frame always holds its shapes and labels.
    fn group(
        &mut self,
        name: &str,
        descr: Option<&str>,
        children: impl FnOnce(&mut Shapes<'_>) -> Option<Box4>,
    ) -> Option<Box4> {
        let id = self.id();
        let mut inner = String::new();
        let b = children(&mut Shapes { next_id: self.next_id, out: &mut inner })?;
        self.group_open(id, name, descr, b);
        self.out.push_str(&inner);
        self.out.push_str("</p:grpSp>");
        Some(b)
    }

    fn group_open(&mut self, id: u32, name: &str, descr: Option<&str>, b: Box4) {
        let descr = descr.map(|d| format!(" descr=\"{}\"", esc(d))).unwrap_or_default();
        let (x, y, w, h) = (b.0, b.1, (b.2 - b.0).max(0), (b.3 - b.1).max(0));
        // Children keep slide coordinates: the group's child space is its own box.
        let _ = write!(
            self.out,
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"{descr}/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"{x}\" y=\"{y}\"/>\
<a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>",
            esc(name)
        );
    }
}

/// An EMU box: `(left, top, right, bottom)`.
type Box4 = (i64, i64, i64, i64);

fn union(a: Option<Box4>, b: Option<Box4>) -> Option<Box4> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (a, b) => a.or(b),
    }
}

/// Write `drawing`, placed in `r`, as one group named `name`.
pub fn diagram(shapes: &mut Shapes<'_>, name: &str, r: &Rect, drawing: &Drawing, theme: &Theme) {
    let map = Map::new(r, &drawing.view);
    shapes.group(name, None, |inner| nodes(inner, &map, &drawing.nodes, theme));
}

/// Write an icon, placed in `r`, as one shape named `name`: a line PowerPoint can recolour. The
/// shape is the icon's whole square, with a connection point in the middle of each side. Gives its
/// id.
pub fn icon(shapes: &mut Shapes<'_>, name: &str, r: &Rect, drawing: &Drawing) -> u32 {
    let map = Map::new(r, &drawing.view);
    let v = &drawing.view;
    let square = (map.x(v.x), map.y(v.y), map.x(v.x + v.w), map.y(v.y + v.h));
    for node in &drawing.nodes {
        if let Node::Path { segments, paint, .. } = node {
            custom(shapes, &map, name, segments, paint, false, Some(square));
        }
    }
    *shapes.next_id
}

fn nodes(shapes: &mut Shapes<'_>, map: &Map, list: &[Node], theme: &Theme) -> Option<Box4> {
    list.iter().fold(None, |b, node| union(b, write_node(shapes, map, node, theme)))
}

/// Write one node and return the box it was written with.
fn write_node(shapes: &mut Shapes<'_>, map: &Map, node: &Node, theme: &Theme) -> Option<Box4> {
    match node {
        Node::Group { id, anchor, children } => {
            let name = anchor.as_deref().unwrap_or(id);
            shapes.group(name, Some(id), |inner| nodes(inner, map, children, theme))
        }
        Node::Rect { id, x, y, w, h, radius, paint } => {
            let geom = if *radius > 0.0 {
                let adj = (radius / w.min(*h) * 100_000.0).round().clamp(0.0, 50_000.0) as i64;
                format!(
                    "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
                )
            } else {
                "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".into()
            };
            let b = (map.x(*x), map.y(*y), map.x(x + w), map.y(y + h));
            Some(sp(shapes, id.as_deref().unwrap_or("Rectangle"), b, &geom, map, paint, true))
        }
        Node::Ellipse { id, cx, cy, rx, ry, paint } => {
            let b = (map.x(cx - rx), map.y(cy - ry), map.x(cx + rx), map.y(cy + ry));
            let geom = "<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>";
            Some(sp(shapes, id.as_deref().unwrap_or("Ellipse"), b, geom, map, paint, true))
        }
        Node::Lines { id, points, closed, paint } => {
            let mut segments: Vec<Segment> = Vec::new();
            for (i, p) in points.iter().enumerate() {
                segments.push(if i == 0 {
                    Segment::Move(p.0, p.1)
                } else {
                    Segment::Line(p.0, p.1)
                });
            }
            if *closed {
                segments.push(Segment::Close);
            }
            let name = id.as_deref().unwrap_or(if *closed { "Polygon" } else { "Line" });
            custom(shapes, map, name, &segments, paint, *closed, None)
        }
        Node::Path { id, segments, paint } => {
            let closed = segments.iter().any(|s| matches!(s, Segment::Close));
            custom(shapes, map, id.as_deref().unwrap_or("Path"), segments, paint, closed, None)
        }
        Node::Text(label) => Some(text(shapes, map, label, theme)),
    }
}

/// The line of a shape: its colour, width, dash and arrowheads.
fn line(map: &Map, p: &Paint) -> String {
    let Some(color) = &p.stroke else { return "<a:ln><a:noFill/></a:ln>".into() };
    let w = if p.width > 0.0 { p.width } else { 1.0 };
    let width = emu(map.pt(w) / 72.0).max(3175);
    let dash = if p.dashed { "<a:prstDash val=\"dash\"/>" } else { "" };
    let cap = if p.round { " cap=\"rnd\"" } else { "" };
    let head =
        if p.arrow_start { "<a:headEnd type=\"triangle\" w=\"med\" len=\"med\"/>" } else { "" };
    let tail =
        if p.arrow_end { "<a:tailEnd type=\"triangle\" w=\"med\" len=\"med\"/>" } else { "" };
    format!(
        "<a:ln w=\"{width}\"{cap}><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>{dash}<a:round/>{head}{tail}</a:ln>",
        hex(color)
    )
}

fn fill(p: &Paint, filled: bool) -> String {
    match (&p.fill, filled) {
        (Some(c), true) => format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(c)),
        _ => "<a:noFill/>".into(),
    }
}

fn sp(
    shapes: &mut Shapes<'_>,
    name: &str,
    b: (i64, i64, i64, i64),
    geom: &str,
    map: &Map,
    paint: &Paint,
    filled: bool,
) -> Box4 {
    let id = shapes.id();
    let (x, y, w, h) = (b.0, b.1, (b.2 - b.0).max(1), (b.3 - b.1).max(1));
    let _ = write!(
        shapes.out,
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>\
<a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>{geom}{}{}</p:spPr></p:sp>",
        esc(name),
        fill(paint, filled),
        line(map, paint)
    );
    (x, y, x + w, y + h)
}

/// A line, polyline, polygon or path as custom geometry in its own box, or in a `frame` of its
/// own that connectors can join on every side.
fn custom(
    shapes: &mut Shapes<'_>,
    map: &Map,
    name: &str,
    segments: &[Segment],
    paint: &Paint,
    closed: bool,
    frame: Option<Box4>,
) -> Option<Box4> {
    let mut b = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    let mut add = |x: f64, y: f64| {
        let (x, y) = (map.x(x), map.y(y));
        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    };
    for s in segments {
        match *s {
            Segment::Move(x, y) | Segment::Line(x, y) => add(x, y),
            Segment::Quad(a, c, x, y) => {
                add(a, c);
                add(x, y);
            }
            Segment::Cubic(a, c, d, e, x, y) => {
                add(a, c);
                add(d, e);
                add(x, y);
            }
            Segment::Close => {}
        }
    }
    if b.0 > b.2 {
        return None;
    }
    let b = frame.unwrap_or(b);
    let (w, h) = ((b.2 - b.0).max(1), (b.3 - b.1).max(1));
    let pt = |x: f64, y: f64| format!("<a:pt x=\"{}\" y=\"{}\"/>", map.x(x) - b.0, map.y(y) - b.1);
    let mut path = String::new();
    for s in segments {
        match *s {
            Segment::Move(x, y) => {
                let _ = write!(path, "<a:moveTo>{}</a:moveTo>", pt(x, y));
            }
            Segment::Line(x, y) => {
                let _ = write!(path, "<a:lnTo>{}</a:lnTo>", pt(x, y));
            }
            Segment::Quad(a, c, x, y) => {
                let _ = write!(path, "<a:quadBezTo>{}{}</a:quadBezTo>", pt(a, c), pt(x, y));
            }
            Segment::Cubic(a, c, d, e, x, y) => {
                let _ = write!(
                    path,
                    "<a:cubicBezTo>{}{}{}</a:cubicBezTo>",
                    pt(a, c),
                    pt(d, e),
                    pt(x, y)
                );
            }
            Segment::Close => path.push_str("<a:close/>"),
        }
    }
    let fill_attr = if closed || paint.fill.is_some() { "" } else { " fill=\"none\"" };
    let sides = "<a:cxnLst><a:cxn ang=\"3cd4\"><a:pos x=\"hc\" y=\"t\"/></a:cxn><a:cxn ang=\"cd2\"><a:pos x=\"l\" y=\"vc\"/></a:cxn>\
<a:cxn ang=\"cd4\"><a:pos x=\"hc\" y=\"b\"/></a:cxn><a:cxn ang=\"0\"><a:pos x=\"r\" y=\"vc\"/></a:cxn></a:cxnLst>";
    let cxn = if frame.is_some() { sides } else { "<a:cxnLst/>" };
    let geom = format!(
        "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/>{cxn}<a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/>\
<a:pathLst><a:path w=\"{w}\" h=\"{h}\"{fill_attr}>{path}</a:path></a:pathLst></a:custGeom>"
    );
    let filled = closed || paint.fill.is_some();
    Some(sp(shapes, name, (b.0, b.1, b.0 + w, b.1 + h), &geom, map, paint, filled))
}

/// A label as a text box that does not wrap, placed so its first baseline sits where the drawing
/// puts it.
fn text(shapes: &mut Shapes<'_>, map: &Map, l: &Label, theme: &Theme) -> Box4 {
    let (left, right) = diagram::label_span(l);
    // A little room either side, so PowerPoint's own measuring never wraps a line.
    let pad = l.size * 0.3;
    let (left, right) = match l.align.as_str() {
        "middle" => (left - pad, right + pad),
        "end" => (left - pad * 2.0, right),
        _ => (left, right + pad * 2.0),
    };
    let top = l.y - l.size * 0.95;
    let bottom = top + l.size * LINE_HEIGHT * l.lines.len() as f64;
    let b = (map.x(left), map.y(top), map.x(right), map.y(bottom));
    let algn = match l.align.as_str() {
        "middle" => "ctr",
        "end" => "r",
        _ => "l",
    };
    let sz = (map.pt(l.size) * 100.0).round().clamp(100.0, 400_000.0) as i64;
    let font = esc(&theme.body_font);
    let spacing = line_spacing(&theme.body_font);
    let mut paras = String::new();
    for line in &l.lines {
        let _ = write!(
            paras,
            "<a:p><a:pPr algn=\"{algn}\">{spacing}<a:buNone/></a:pPr>\
<a:r><a:rPr lang=\"en-US\" sz=\"{sz}\" b=\"{}\" dirty=\"0\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>\
<a:latin typeface=\"{font}\"/><a:cs typeface=\"{font}\"/></a:rPr><a:t>{}</a:t></a:r></a:p>",
            u8::from(l.bold),
            hex(&l.color),
            esc(line)
        );
    }
    let id = shapes.id();
    let (x, y, w, h) = (b.0, b.1, (b.2 - b.0).max(0), (b.3 - b.1).max(0));
    let _ = write!(
        shapes.out,
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>\
<a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
<a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\" rtlCol=\"0\">\
<a:noAutofit/></a:bodyPr><a:lstStyle/>{paras}</p:txBody></p:sp>",
        esc(&l.id)
    );
    (x, y, x + w, y + h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_model::diagram::compile;

    #[test]
    fn parts_become_groups_of_native_shapes() {
        let source = r#"<svg viewBox="0 0 200 100">
  <g id="a" anchor="Approvals lane">
    <rect x={0} y={0} width={100} height={50} rx={10} fill={tokens.accent}/>
    <text id="a-label" x={50} y={30} textAnchor="middle" fill={tokens.background}>Approve{"\n"}sign</text>
  </g>
  <g id="link" anchor="Hand-off">
    <path d="M 100 25 C 150 25 150 75 200 75" stroke={tokens.muted} strokeWidth={2} markerEnd="arrow"/>
    <polygon points="0,60 20,100 0,100" fill={tokens.series2}/>
  </g>
</svg>"#;
        let d = compile(source, &Theme::neutral(), None).unwrap();
        let (mut id, mut out) = (10, String::new());
        let r = Rect { x: 1.0, y: 1.0, w: 4.0, h: 2.0 };
        diagram(&mut Shapes { next_id: &mut id, out: &mut out }, "flow", &r, &d, &Theme::neutral());
        assert_eq!(out.matches("<p:grpSp>").count(), 3, "{out}");
        assert!(out.contains("name=\"Approvals lane\" descr=\"a\""), "{out}");
        // A 10-unit radius on a 50-unit side is a fifth.
        assert!(
            out.contains("prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val 20000\"/>"),
            "{out}"
        );
        // The drawing starts at the box's corner: 0 units is 1 inch.
        assert!(
            out.contains("<a:off x=\"914400\" y=\"914400\"/><a:ext cx=\"1828800\" cy=\"914400\"/>"),
            "{out}"
        );
        assert!(out.contains("<a:cubicBezTo>"), "{out}");
        assert!(out.contains("<a:tailEnd type=\"triangle\""), "{out}");
        assert!(out.contains("fill=\"none\"><a:moveTo>"), "{out}");
        assert!(out.contains("<a:close/>"), "{out}");
        assert!(out.contains("wrap=\"none\""), "{out}");
        assert!(out.contains("<a:t>Approve</a:t>") && out.contains("<a:t>sign</a:t>"), "{out}");
        // 14-unit labels at 0.02 in a unit are about 20 pt.
        assert!(out.contains("sz=\"2016\""), "{out}");
        assert_eq!(id, 10 + 7);
        // Every group's frame holds the boxes of what it holds, labels included.
        let frames = frames(&out);
        let (whole, part) = (frames[0], frames[1]);
        assert!(whole.0 <= part.0 && whole.2 >= part.2, "{frames:?}");
        let label = boxed(&out, "a-label");
        assert!(
            part.0 <= label.0 && part.1 <= label.1 && part.2 >= label.2 && part.3 >= label.3,
            "{part:?} {label:?}"
        );
    }

    #[test]
    fn a_flat_line_gets_a_frame_with_height() {
        let source = r#"<svg viewBox="0 0 200 100"><g id="h" anchor="Hand-off"><line x1={0} y1={50} x2={200} y2={50} stroke={tokens.muted}/></g></svg>"#;
        let d = compile(source, &Theme::neutral(), None).unwrap();
        let (mut id, mut out) = (0, String::new());
        let r = Rect { x: 0.0, y: 0.0, w: 4.0, h: 2.0 };
        diagram(&mut Shapes { next_id: &mut id, out: &mut out }, "flow", &r, &d, &Theme::neutral());
        assert!(frames(&out).iter().all(|f| f.3 > f.1 && f.2 > f.0), "{out}");
    }

    /// The first number after `key` in `s`.
    fn num(s: &str, key: &str) -> i64 {
        let rest = &s[s.find(key).unwrap() + key.len()..];
        rest[..rest.find('"').unwrap()].parse().unwrap()
    }

    fn frame_of(g: &str) -> Box4 {
        let (x, y) = (num(g, "<a:off x=\""), num(g, "\" y=\""));
        let (w, h) = (num(g, "<a:ext cx=\""), num(g, "\" cy=\""));
        (x, y, x + w, y + h)
    }

    /// Every group's frame, in order.
    fn frames(out: &str) -> Vec<Box4> {
        out.split("<p:grpSpPr>").skip(1).map(frame_of).collect()
    }

    /// The box of the shape named `name`.
    fn boxed(out: &str, name: &str) -> Box4 {
        frame_of(&out[out.find(&format!("name=\"{name}\"")).unwrap()..])
    }
}
