//! Boxes with their words and tables with looks of their own, as PowerPoint has them: a box is one
//! shape with its text, and a table is a table.

use std::fmt::Write;

use deck_model::fonts;
use deck_model::icons;
use deck_model::layout::{Item, SHAPES, text_rect};
use deck_model::model::Rect;
use deck_model::web::scene::{Bit, Frame, Grid, GridCell, Mark, Paint, Para, Stroke};

use crate::pptx::{SlideWriter, emu, points, solid, xfrm};
use crate::pptx_diagram;
use crate::xml::esc;

/// How near two places count as one, in inches.
const NEAR: f64 = 0.02;

/// A little more room at the end of a line than it was laid out in, so that a hair of difference
/// does not break it.
const EASE: f64 = 0.03;

fn ln(tag: &str, s: &Stroke) -> String {
    format!(
        "<a:{tag} w=\"{}\">{}{}</a:{tag}>",
        (s.weight * 12_700.0).round(),
        solid(&s.color),
        if s.dashed { "<a:prstDash val=\"dash\"/>" } else { "" }
    )
}

/// The least room to spare beside words whose box is just as wide as they are, in inches, and its
/// share of their width. Another program can measure them a little wider.
const SPARE: (f64, f64) = (0.06, 0.03);

/// One line of words in a box no wider than they are: the box and the room to write for it, and
/// whether the words stand in the middle. PowerPoint would break it for a hair of difference, and
/// it should have room for more words.
fn tight(paras: &[Para], room: &Rect, at: &Rect, bare: bool) -> Option<(Rect, Rect, bool)> {
    if paras.iter().any(|p| p.lines.len() > 1 || p.bullet > 0) {
        return None;
    }
    let long = |p: &Para| p.lines.iter().flat_map(|l| &l.bits).map(|b| b.w).sum::<f64>();
    let wide = paras.iter().map(long).fold(0.0, f64::max);
    if wide <= 0.0 || room.w - wide > NEAR {
        return None;
    }
    let align = paras[0].align.as_str();
    let more = SPARE.0.max(wide * SPARE.1);
    if bare {
        let left = match align {
            "center" => more / 2.0,
            "right" => more,
            _ => 0.0,
        };
        let grow = |r: &Rect| Rect { x: r.x - left, w: r.w + more, ..*r };
        return Some((grow(at), grow(room), false));
    }
    let (left, right) = (room.x - at.x, at.x + at.w - room.x - room.w);
    let (left, right, middle) = if (left - right).abs() < NEAR {
        (0.0, 0.0, true)
    } else if align == "right" {
        (left.min(right), right, false)
    } else {
        (left, right.min(left), false)
    };
    Some((*at, Rect { x: at.x + left, w: at.w - left - right, ..*room }, middle))
}

/// Where the words of a box stand in its shape.
struct Seat {
    /// How far the shape moves down to have the first line where it is.
    down: f64,
    /// Left, top, right and bottom, in inches.
    insets: [f64; 4],
    anchor: &'static str,
}

fn first_line(paras: &[Para]) -> Option<(f64, f64)> {
    let l = paras.first()?.lines.first()?;
    // PowerPoint sets the letters four fifths of the way down a line.
    Some((l.base - 0.8 * l.h, l.h))
}

fn seat(paras: &[Para], room: &Rect, at: &Rect, bare: bool) -> Seat {
    let left = room.x - at.x;
    let right = (at.x + at.w - room.x - room.w - EASE).max(0.0);
    let (Some((top, _)), Some(end)) =
        (first_line(paras), paras.last().and_then(|p| p.lines.last()).map(|l| l.y + l.h))
    else {
        return Seat { down: 0.0, insets: [left, 0.0, right, 0.0], anchor: "t" };
    };
    let (over, under) = (top - at.y, at.y + at.h - end);
    let seen = paras.first().and_then(|p| p.lines.first()).map_or(over, |l| l.y - at.y);
    if (seen - under).abs() < NEAR && (under > 2.0 * NEAR || !bare) {
        // In the middle, where it stays when words are added.
        return Seat { down: 0.0, insets: [left, 0.0, right, 0.0], anchor: "ctr" };
    }
    if over < 0.0 && bare {
        return Seat { down: over, insets: [left, 0.0, right, 0.0], anchor: "t" };
    }
    Seat { down: 0.0, insets: [left, over.max(0.0), right, 0.0], anchor: "t" }
}

/// Where turned words stand in their shape, the box that their lines are counted in, which has the same
/// middle as `room` and its sides changed, and whether they are in the middle along their lines.
fn turned_seat(paras: &[Para], room: &Rect, at: &Rect, turn: u16) -> (Seat, Rect, bool) {
    let own = Rect {
        x: room.x + (room.w - room.h) / 2.0,
        y: room.y + (room.h - room.w) / 2.0,
        w: room.h,
        h: room.w,
    };
    let lines = || paras.iter().flat_map(|p| &p.lines).filter(|l| !l.bits.is_empty());
    let from = lines().map(|l| l.bits[0].x).fold(f64::INFINITY, f64::min);
    let to = lines().flat_map(|l| l.bits.last()).map(|b| b.x + b.w).fold(0.0, f64::max);
    let (Some(first), Some(last)) = (lines().next(), lines().next_back()) else {
        return (Seat { down: 0.0, insets: [0.0; 4], anchor: "t" }, own, false);
    };
    let [left, top] = [room.x - at.x, room.y - at.y];
    let [right, bottom] = [at.x + at.w - room.x - room.w, at.y + at.h - room.y - room.h];
    // The words run up when they are turned to the left, and down when they are turned to the right.
    let [over, under, start, end] = match turn {
        90 => [right, left, top, bottom],
        _ => [left, right, bottom, top],
    };
    let (over, under) = (over + first.y - own.y, under + own.y + own.h - last.y - last.h);
    let gaps = (start + from - own.x, end + own.x + own.w - to);
    let near = |a: f64, b: f64| (a - b).abs() < 2.0 * NEAR;
    let middle = near(gaps.0, gaps.1) && paras.iter().all(|p| p.bullet == 0);
    let (over, anchor) = if near(over, under) { (0.0, "ctr") } else { (over, "t") };
    // Past the end of a line there is room to spare, as PowerPoint measures letters a little wider.
    let start = if middle { 0.0 } else { start };
    let insets = match turn {
        90 => [0.0, start, over, 0.0],
        _ => [over, 0.0, 0.0, start],
    };
    (Seat { down: 0.0, insets, anchor }, own, middle)
}

fn body_pr(seat: &Seat, vert: &str, holder: bool) -> String {
    let [l, t, r, b] = seat.insets.map(emu);
    // A template's own placeholder may be turned, in columns or centred as a block.
    let held = if holder { " rot=\"0\" numCol=\"1\" anchorCtr=\"0\"" } else { "" };
    format!(
        "<a:bodyPr{held} vert=\"{vert}\" wrap=\"square\" lIns=\"{l}\" tIns=\"{t}\" rIns=\"{r}\" bIns=\"{b}\" \
anchor=\"{}\" rtlCol=\"0\"><a:noAutofit/></a:bodyPr>",
        seat.anchor
    )
}

fn preset(name: Option<&str>, paint: &Paint, r: &Rect) -> (String, String) {
    match name {
        Some(name) if SHAPES.contains(&name) => (name.into(), String::new()),
        None if paint.radius > 0.0 => {
            let share = paint.radius / r.w.min(r.h).max(1e-6);
            let adj = (share * 100_000.0).round().min(50_000.0);
            ("roundRect".into(), format!("<a:gd name=\"adj\" fmla=\"val {adj}\"/>"))
        }
        _ => ("rect".into(), String::new()),
    }
}

impl<'a> SlideWriter<'a> {
    fn run(&mut self, b: &Bit, out: &mut String) {
        let bold = b.weight >= 600;
        let shown = |text: &str| {
            fonts::width(text, &b.font, bold).unwrap_or_else(|| text.chars().count() as f64 * 0.55)
                * b.size
        };
        let count = b.text.chars().count().max(1) as f64;
        // The room of a mark that stands in the line is a space as wide as it.
        let (text, spacing) = match b.text.is_empty() {
            true => ("\u{a0}".to_string(), b.w * 72.0 - shown("\u{a0}")),
            // PowerPoint has one bold, which can be wider than the one it was laid out in.
            false => {
                let off = (b.w * 72.0 - shown(&b.text)) / count;
                (b.text.clone(), if off.abs() < 0.02 { 0.0 } else { off })
            }
        };
        let spacing = match (spacing * 100.0).round().clamp(-400_000.0, 400_000.0) as i64 {
            0 => String::new(),
            n => format!(" spc=\"{n}\""),
        };
        let link = b.href.as_deref().and_then(address).map(|h| self.link(&h));
        let link = link.map_or(String::new(), |id| format!("<a:hlinkClick r:id=\"{id}\"/>"));
        let font = esc(&b.font);
        let _ = write!(
            out,
            "<a:r><a:rPr lang=\"en-US\" sz=\"{}\" b=\"{}\" i=\"{}\"{spacing} dirty=\"0\">{}\
<a:latin typeface=\"{font}\"/><a:cs typeface=\"{font}\"/>{link}</a:rPr><a:t>{}</a:t></a:r>",
            points(b.size),
            u8::from(bold),
            u8::from(b.italic),
            solid(&b.color),
            esc(&text)
        );
    }

    /// Paragraphs in a room, each line as high as it was laid out.
    fn paras(&mut self, paras: &[Para], room: &Rect, middle: bool, held: bool) -> String {
        let mut out = String::new();
        let mut before: Option<f64> = None;
        for p in paras {
            let Some(first) = p.lines.first() else { continue };
            let bit = p.lines.iter().flat_map(|l| &l.bits).max_by(|a, b| a.size.total_cmp(&b.size));
            let size = bit.map_or(12.0, |b| b.size);
            let natural = bit.and_then(|b| fonts::line(&b.font)).unwrap_or(LINE);
            let share = first.h * 72.0 / size / natural;
            let gap = before.map_or(0.0, |end| ((first.y - end) * 72.0).max(0.0));
            before = p.lines.last().map(|l| l.y + l.h);
            let algn = match p.align.as_str() {
                _ if middle => "ctr",
                "center" => "ctr",
                "right" => "r",
                _ => "l",
            };
            let em = size / 72.0;
            // Words in the middle or at the right have no left side of their own to keep.
            let left = if algn == "l" { (p.x - room.x).max(0.0) } else { 0.0 };
            let (indent, bullet) = match p.bullet {
                0 => (0.0, "<a:buNone/>".to_string()),
                _ => (
                    -(0.87 * em).min(left),
                    "<a:buFont typeface=\"Arial\"/><a:buChar char=\"&#8226;\"/>".to_string(),
                ),
            };
            let level = match p.bullet {
                0 | 1 => String::new(),
                n => format!(" lvl=\"{}\"", (n - 1).min(8)),
            };
            let after = if held { "<a:spcAft><a:spcPts val=\"0\"/></a:spcAft>" } else { "" };
            let _ = write!(
                out,
                "<a:p><a:pPr marL=\"{}\"{level} indent=\"{}\" algn=\"{algn}\"><a:lnSpc><a:spcPct val=\"{}\"/></a:lnSpc>\
<a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>{after}{bullet}</a:pPr>",
                emu(left),
                emu(indent),
                (share * 100_000.0).round() as i64,
                (gap * 100.0).round() as i64,
            );
            let last = p.lines.len() - 1;
            for (i, l) in p.lines.iter().enumerate() {
                l.bits.iter().for_each(|b| self.run(b, &mut out));
                if i < last && !l.goes_on {
                    let _ =
                        write!(out, "<a:br><a:rPr lang=\"en-US\" sz=\"{}\"/></a:br>", points(size));
                }
            }
            let _ = write!(
                out,
                "<a:endParaRPr lang=\"en-US\" sz=\"{}\" dirty=\"0\"/></a:p>",
                points(size)
            );
        }
        if out.is_empty() {
            out.push_str("<a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>");
        }
        out
    }

    /// One shape, with its words when it has some. Gives its number.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        name: &str,
        at: &Rect,
        shape: Option<&str>,
        paint: &Paint,
        paras: &[Para],
        room: &Rect,
        turn: u16,
        holder: Option<String>,
    ) -> u32 {
        let id = self.id();
        let bare = paint.is_bare();
        let around = paint.around();
        let half = around.map_or(0.0, |s| s.weight / 144.0);
        let eased = if turn == 0 { tight(paras, room, at, bare) } else { None };
        let (at, wider, middle) =
            eased.as_ref().map_or((at, room, false), |(at, room, middle)| (at, room, *middle));
        let (prst, adj) = preset(shape, paint, at);
        let vert = match turn {
            90 => "vert",
            270 => "vert270",
            _ => "horz",
        };
        let (seat, lines, middle) = match turn {
            0 => (seat(paras, wider, at, bare), *room, middle),
            _ => turned_seat(paras, room, at, turn),
        };
        let shown = Rect {
            x: at.x + half,
            y: at.y + half + seat.down,
            w: (at.w - 2.0 * half).max(0.0),
            h: (at.h - 2.0 * half - seat.down).max(0.0),
        };
        let words = if paras.is_empty() && holder.is_none() {
            String::new()
        } else {
            // PowerPoint counts from the part of a shape that it keeps for words, which can be
            // smaller than the room they have here.
            let own = shape.map_or(shown, |name| text_rect(name, shown));
            let kept = [
                own.x - shown.x,
                own.y - shown.y,
                shown.x + shown.w - own.x - own.w,
                shown.y + shown.h - own.y - own.h,
            ];
            let mut insets = seat.insets.map(|v| (v - half).max(0.0));
            insets.iter_mut().zip(kept).for_each(|(v, k)| *v -= k);
            let seat = Seat { insets, ..seat };
            format!(
                "<p:txBody>{}<a:lstStyle/>{}</p:txBody>",
                body_pr(&seat, vert, holder.is_some()),
                self.paras(paras, &lines, middle, holder.is_some())
            )
        };
        let kind = match &holder {
            Some(h) => {
                format!("<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{h}</p:nvPr>")
            }
            None if bare => "<p:cNvSpPr txBox=\"1\"/><p:nvPr/>".into(),
            None => "<p:cNvSpPr/><p:nvPr/>".into(),
        };
        let _ = write!(
            self.shapes,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/>{kind}</p:nvSpPr><p:spPr>{}\
<a:prstGeom prst=\"{prst}\"><a:avLst>{adj}</a:avLst></a:prstGeom>{}{}</p:spPr>{words}</p:sp>",
            esc(name),
            xfrm(&shown, "a:xfrm"),
            paint.fill.as_deref().map_or_else(|| "<a:noFill/>".into(), solid),
            around.map_or_else(|| "<a:ln><a:noFill/></a:ln>".into(), |s| ln("ln", s)),
        );
        if around.is_none() {
            self.sides(name, at, &paint.edges);
        }
        id
    }

    /// Lines on some sides of a box, which a shape cannot have.
    fn sides(&mut self, name: &str, r: &Rect, edges: &[Option<Stroke>; 4]) {
        for (i, s) in edges.iter().enumerate() {
            let Some(s) = s else { continue };
            let half = s.weight / 144.0;
            let (side, line) = match i {
                0 => ("top", Rect { y: r.y + half, h: 0.0, ..*r }),
                1 => ("right", Rect { x: r.x + r.w - half, w: 0.0, ..*r }),
                2 => ("bottom", Rect { y: r.y + r.h - half, h: 0.0, ..*r }),
                _ => ("left", Rect { x: r.x + half, w: 0.0, ..*r }),
            };
            let id = self.id();
            let _ = write!(
                self.shapes,
                "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{} {side} line\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr>\
<p:spPr>{}<a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom>{}</p:spPr></p:cxnSp>",
                esc(name),
                xfrm(&line, "a:xfrm"),
                ln("ln", s)
            );
        }
    }

    /// The marks that stand among the words of a box, as small shapes of their own over it.
    fn small(&mut self, name: &str, marks: &[Mark]) {
        for (i, m) in marks.iter().enumerate() {
            let name = format!("{name} mark {}", i + 1);
            if !m.paint.is_bare() || !m.paras.is_empty() {
                self.part(
                    &name,
                    &m.rect,
                    m.preset.as_deref(),
                    &m.paint,
                    &m.paras,
                    &m.rect,
                    0,
                    None,
                );
            }
            if let Some(Ok(drawing)) = m.icon.as_deref().map(|n| icons::drawing(n, m.color.clone()))
            {
                let mut shapes =
                    pptx_diagram::Shapes { next_id: &mut self.next_id, out: &mut self.shapes };
                pptx_diagram::icon(&mut shapes, &name, &icons::square(m.rect), &drawing);
            }
        }
    }

    pub(crate) fn frame(&mut self, item: &'a Item, f: &'a Frame) {
        // The paint of a box that arranges others is an item beside them.
        let name = item.id.split('#').next().unwrap_or(&item.id);
        if f.paint.is_bare() && f.paras.is_empty() && f.marks.is_empty() {
            return;
        }
        let holder = if self.depth == 0 { self.holders.remove(&item.id) } else { None };
        let shape = f.preset.as_deref();
        let id = self.part(name, &item.rect, shape, &f.paint, &f.paras, &f.room, f.turn, holder);
        let joined = match shape {
            Some(shape) => shape,
            None if f.paint.radius > 0.0 => "roundRect",
            None => "rect",
        };
        self.ids.insert(name, (id, joined));
        self.turned(name, f);
    }

    /// The marks of a box. Those among turned words are a group that is turned about the middle of the
    /// room, as the words are.
    fn turned(&mut self, name: &str, f: &Frame) {
        if f.turn == 0 || f.marks.is_empty() {
            return self.small(name, &f.marks);
        }
        let id = self.id();
        let [x, y, w, h] = [f.room.x, f.room.y, f.room.w, f.room.h].map(emu);
        let _ = write!(
            self.shapes,
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{} marks\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm rot=\"{}\"><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/>\
<a:chOff x=\"{x}\" y=\"{y}\"/><a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>",
            esc(name),
            u32::from(f.turn) * 60_000
        );
        self.small(name, &f.marks);
        self.shapes.push_str("</p:grpSp>");
    }

    /// A native table, with the lines, fills, margins and merged cells it was laid out with.
    pub(crate) fn grid(&mut self, item: &'a Item, grid: &'a Grid) {
        let (id, cnv) = (self.id(), self.cnv_end());
        self.ids.insert(&item.id, (id, "rect"));
        let columns: String =
            grid.columns.iter().map(|w| format!("<a:gridCol w=\"{}\"/>", emu(*w))).collect();
        let head = grid.cells.iter().filter(|c| c.row == 0).all(|c| c.head);
        let mut out = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"{cnv}<p:cNvGraphicFramePr>\
<a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic>\
<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr{}/>\
<a:tblGrid>{columns}</a:tblGrid>",
            esc(&item.id),
            xfrm(&item.rect, "p:xfrm"),
            if head { " firstRow=\"1\"" } else { "" }
        );
        for (r, high) in grid.rows.iter().enumerate() {
            let _ = write!(out, "<a:tr h=\"{}\">", emu(*high));
            for c in 0..grid.columns.len() {
                let covers = |cell: &&GridCell| {
                    (cell.row..cell.row + cell.down).contains(&r)
                        && (cell.column..cell.column + cell.across).contains(&c)
                };
                match grid.cells.iter().find(covers) {
                    Some(cell) if cell.row == r && cell.column == c => self.cell(cell, &mut out),
                    Some(cell) => covered(grid, cell, (r, c), &mut out),
                    None => {
                        let _ = write!(out, "<a:tc>{EMPTY}<a:tcPr/></a:tc>");
                    }
                }
            }
            out.push_str("</a:tr>");
        }
        out.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
        let marks: Vec<&'a GridCell> =
            grid.cells.iter().filter(|c| !c.frame.marks.is_empty()).collect();
        let into_after = self.depth > 0;
        let shapes = std::mem::take(&mut self.shapes);
        self.shapes = out;
        for c in marks {
            let name = format!("{} {}-{}", item.id, c.row + 1, c.column + 1);
            self.turned(&name, &c.frame);
        }
        let own = std::mem::replace(&mut self.shapes, shapes);
        // PowerPoint cannot group tables.
        if into_after {
            self.after.push_str(&own);
            self.notes.push(format!(
                "Slide {}: table `{}` is outside its group in PowerPoint, which cannot group tables.",
                self.slide_no, item.id
            ));
        } else {
            self.shapes.push_str(&own);
        }
    }

    fn cell(&mut self, cell: &GridCell, out: &mut String) {
        let f = &cell.frame;
        let mut span = String::new();
        if cell.across > 1 {
            let _ = write!(span, " gridSpan=\"{}\"", cell.across);
        }
        if cell.down > 1 {
            let _ = write!(span, " rowSpan=\"{}\"", cell.down);
        }
        let (at, room) = (&cell.rect, &f.room);
        let (seat, lines, middle, vert) = match f.turn {
            0 => (seat(&f.paras, room, at, false), *room, false, ""),
            turn => {
                let (seat, lines, middle) = turned_seat(&f.paras, room, at, turn);
                (
                    seat,
                    lines,
                    middle,
                    if turn == 90 { " vert=\"vert\"" } else { " vert=\"vert270\"" },
                )
            }
        };
        let [l, t, r, b] = seat.insets.map(|v| emu(v.max(0.0)));
        let words = self.paras(&f.paras, &lines, middle, false);
        let _ = write!(
            out,
            "<a:tc{span}><a:txBody><a:bodyPr/><a:lstStyle/>{words}</a:txBody>\
<a:tcPr marL=\"{l}\" marR=\"{r}\" marT=\"{t}\" marB=\"{b}\"{vert} anchor=\"{}\">",
            seat.anchor
        );
        painted(&f.paint.edges, f.paint.fill.as_deref(), out);
        out.push_str("</a:tcPr></a:tc>");
    }

    /// The words beside a line.
    pub(crate) fn line_label(&mut self, item: &Item, label: &deck_model::connector::Label) {
        let paras = deck_model::markup::parse(&label.text);
        let words = crate::pptx::paragraphs(&paras, &label.style, self.theme);
        let id = self.id();
        // As wide as its words, with some room so that they stay on one line.
        let _ = write!(
            self.shapes,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{} words\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
<p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody>\
<a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"><a:noAutofit/></a:bodyPr><a:lstStyle/>{words}\
</p:txBody></p:sp>",
            esc(&item.id),
            xfrm(&label.rect, "a:xfrm")
        );
    }

    /// The relationship of a link, one for each address.
    fn link(&mut self, href: &str) -> String {
        let n = self.links.iter().position(|l| l == href).unwrap_or_else(|| {
            self.links.push(href.to_string());
            self.links.len() - 1
        });
        format!("rIdLink{n}")
    }
}

/// A line's natural height in ems where the font does not say.
const LINE: f64 = 1.2;

const EMPTY: &str =
    "<a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\"/></a:p></a:txBody>";

/// The lines of a cell (top, right, bottom, left), and its fill.
fn painted(edges: &[Option<Stroke>; 4], fill: Option<&str>, out: &mut String) {
    let [top, right, bottom, left] = edges;
    for (tag, edge) in [("lnL", left), ("lnR", right), ("lnT", top), ("lnB", bottom)] {
        match edge {
            Some(s) => out.push_str(&ln(tag, s)),
            None => {
                let _ = write!(out, "<a:{tag} w=\"0\"><a:noFill/></a:{tag}>");
            }
        }
    }
    out.push_str(&fill.map_or_else(|| "<a:noFill/>".into(), solid));
}

/// A place in a table that a merged cell reaches over, as PowerPoint writes it: with the reach of the
/// cell along the sides it starts from, and with the part of its outline that is there.
fn covered(grid: &Grid, cell: &GridCell, (r, c): (usize, usize), out: &mut String) {
    let (right, below) = (cell.column < c, cell.row < r);
    let mut merged = String::new();
    if !below && cell.down > 1 {
        let _ = write!(merged, " rowSpan=\"{}\"", cell.down);
    }
    if !right && cell.across > 1 {
        let _ = write!(merged, " gridSpan=\"{}\"", cell.across);
    }
    merged.push_str(if right { " hMerge=\"1\"" } else { "" });
    merged.push_str(if below { " vMerge=\"1\"" } else { "" });
    let _ = write!(out, "<a:tc{merged}>{EMPTY}<a:tcPr>");
    // Beside a cell that reaches far there can be several, each with a line of its own.
    let beside = |r: usize, c: usize, side: usize| {
        let there = |g: &&GridCell| {
            (g.row..g.row + g.down).contains(&r) && (g.column..g.column + g.across).contains(&c)
        };
        grid.cells.iter().find(there).map(|g| g.frame.paint.edges[side].clone())
    };
    let own = &cell.frame.paint.edges;
    let line = |side: usize, on: bool, next: Option<Option<Stroke>>| match on {
        true => next.unwrap_or_else(|| own[side].clone()),
        false => None,
    };
    let edges = [
        line(0, !below, r.checked_sub(1).and_then(|r| beside(r, c, 2))),
        line(1, c + 1 == cell.column + cell.across, beside(r, c + 1, 3)),
        line(2, r + 1 == cell.row + cell.down, beside(r + 1, c, 0)),
        line(3, !right, c.checked_sub(1).and_then(|c| beside(r, c, 1))),
    ];
    painted(&edges, cell.frame.paint.fill.as_deref(), out);
    out.push_str("</a:tcPr></a:tc>");
}

/// The address of a link as it may stand in a file, when it leads to a page on the web or a mailbox.
/// What an address cannot hold is written as its code, or PowerPoint finds the file damaged.
fn address(href: &str) -> Option<String> {
    let href = href.trim();
    let starts = |s: &&&str| href.get(..s.len()).is_some_and(|h| h.eq_ignore_ascii_case(s));
    let start = ["https://", "http://", "mailto:"].iter().find(starts)?;
    let rest = &href[start.len()..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = |c: char| c.is_ascii_alphanumeric() || "-._:@".contains(c);
    if *start != "mailto:" && (end == 0 || !rest[..end].chars().all(host)) {
        return None;
    }
    let mut out = start.to_string();
    let mut part = false;
    for (i, c) in rest.char_indices() {
        let code = |n: usize| rest.as_bytes().get(i + n).is_some_and(u8::is_ascii_hexdigit);
        let fits = match c {
            '%' => code(1) && code(2),
            '#' => !std::mem::replace(&mut part, true),
            c => c.is_ascii_alphanumeric() || "-._~:/?@!$&'()*+,;=".contains(c),
        };
        match fits {
            true => out.push(c),
            false => c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| {
                let _ = write!(out, "%{b:02X}");
            }),
        }
    }
    Some(out)
}

#[cfg(test)]
mod links {
    use super::address;

    #[test]
    fn only_a_link_to_a_page_or_a_mailbox_leaves_the_deck() {
        for (written, sent) in [
            ("https://larkspur.example/a?b=c%20d#e", "https://larkspur.example/a?b=c%20d#e"),
            (" HTTP://larkspur.example", "http://larkspur.example"),
            ("mailto:a@b.example", "mailto:a@b.example"),
            ("https://files.example/Q1 report.pdf", "https://files.example/Q1%20report.pdf"),
            ("https://files.example/50%/é#a#b", "https://files.example/50%25/%C3%A9#a%23b"),
        ] {
            assert_eq!(address(written).as_deref(), Some(sent));
        }
        for bad in [
            "javascript:alert(1)",
            " JaVaScRiPt:x()",
            "data:text/html,a",
            "file:///a",
            "a.exe",
            "https://",
            "http://a b/",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }
}
