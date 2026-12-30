//! Native tables, connectors and groups for the PowerPoint writer.

use std::fmt::Write;

use deck_model::connector::{ConnectorScene, Glue, Side};
use deck_model::layout::Item;
use deck_model::model::Rect;
use deck_model::table::{CELL_X, CELL_Y, TableScene};

use crate::pptx::{SlideWriter, emu, paragraphs, solid, xfrm};
use crate::xml::esc;

/// Marks around a connector's end while its slide is written. Control characters never appear in
/// text that goes through `esc`.
const GLUE: (&str, &str) = ("\u{1}", "\u{2}");

/// The least width of a line that goes out and back, which the place of its bend is a share of.
const LEAST: f64 = 0.01;

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Top => "top",
        Side::Left => "left",
        Side::Bottom => "bottom",
        Side::Right => "right",
    }
}

/// The number PowerPoint gives the connection point on a side of a shape, for the shapes whose
/// points are known.
fn site(preset: &str, side: &str) -> Option<u32> {
    let n = ["top", "left", "bottom", "right"].iter().position(|s| *s == side)? as u32;
    match preset {
        "rect" | "roundRect" | "diamond" | "chevron" | "homePlate" | "rightArrow" | "leftArrow"
        | "upArrow" | "downArrow" | "icon" => Some(n),
        // Those with corners below count them between the left side and the bottom.
        "flowChartMerge" => Some(n),
        "triangle" | "rtTriangle" | "pentagon" => Some([0, 1, 3, 5][n as usize]),
        // An ellipse has eight, one every eighth of the way round.
        "ellipse" => Some(2 * n),
        _ => None,
    }
}

impl<'a> SlideWriter<'a> {
    /// A group and what it holds. Its own box and its children's are the same space, so nothing
    /// is scaled.
    pub(crate) fn group(&mut self, item: &'a Item, items: &'a [Item]) {
        let start = self.shapes.len();
        let id = self.id();
        let r = &item.rect;
        let _ = write!(
            self.shapes,
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
<p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"{x}\" y=\"{y}\"/>\
<a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>",
            esc(&item.id),
            x = emu(r.x),
            y = emu(r.y),
            w = emu(r.w).max(0),
            h = emu(r.h).max(0),
        );
        let head = self.shapes.len();
        self.depth += 1;
        for item in items {
            self.item(item);
        }
        self.depth -= 1;
        if self.shapes.len() == head {
            // Nothing in it can be grouped.
            self.shapes.truncate(start);
        } else {
            self.shapes.push_str("</p:grpSp>");
        }
        if self.depth == 0 {
            let tables = std::mem::take(&mut self.after);
            self.shapes.push_str(&tables);
        }
    }

    /// A table in a group is written after the group, because PowerPoint cannot group tables.
    pub(crate) fn grouped_table(&mut self, item: &Item, table: &TableScene) {
        let shapes = std::mem::take(&mut self.shapes);
        self.table(item, table);
        let table = std::mem::replace(&mut self.shapes, shapes);
        self.after.push_str(&table);
        self.notes.push(format!(
            "Slide {}: table `{}` is outside its group in PowerPoint, which cannot group tables.",
            self.slide_no, item.id
        ));
    }

    /// A native table: its rows and columns are PowerPoint's own, ready to edit.
    pub(crate) fn table(&mut self, item: &Item, table: &TableScene) {
        let (id, cnv) = (self.id(), self.cnv_end());
        let grid: String =
            table.columns.iter().map(|w| format!("<a:gridCol w=\"{}\"/>", emu(*w))).collect();
        let _ = write!(
            self.shapes,
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"{cnv}<p:cNvGraphicFramePr>\
<a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>{}<a:graphic>\
<a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr{}/>\
<a:tblGrid>{grid}</a:tblGrid>",
            esc(&item.id),
            xfrm(&item.rect, "p:xfrm"),
            if table.rows.first().is_some_and(|r| r.header) { " firstRow=\"1\"" } else { "" }
        );
        let (mx, my) = (emu(CELL_X), emu(CELL_Y));
        let none = |side: &str| format!("<a:{side} w=\"0\"><a:noFill/></a:{side}>");
        let rule = |side: &str, header: bool| {
            let (color, w) = if header { (&table.rule, 12_700) } else { (&table.line, 9_525) };
            format!("<a:{side} w=\"{w}\">{}</a:{side}>", solid(color))
        };
        for (r, row) in table.rows.iter().enumerate() {
            let _ = write!(self.shapes, "<a:tr h=\"{}\">", emu(row.height));
            // Both cells beside a rule carry it, as PowerPoint writes it. None after the last row.
            let above = r.checked_sub(1).map(|i| table.rows[i].header);
            let top = above.map_or_else(|| none("lnT"), |header| rule("lnT", header));
            let below = r + 1 < table.rows.len() || row.header;
            let bottom = if below { rule("lnB", row.header) } else { none("lnB") };
            for (c, cell) in row.cells.iter().enumerate() {
                let style = table.cell_style(r, c);
                let _ = write!(
                    self.shapes,
                    "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{}</a:txBody><a:tcPr marL=\"{mx}\" marR=\"{mx}\" \
marT=\"{my}\" marB=\"{my}\" anchor=\"{}\">{}{}{top}{bottom}<a:noFill/></a:tcPr></a:tc>",
                    paragraphs(cell, &style, self.theme),
                    if row.header { "b" } else { "t" },
                    none("lnL"),
                    none("lnR"),
                );
            }
            self.shapes.push_str("</a:tr>");
        }
        self.shapes.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    }

    /// A native connector, attached to the shapes it joins, so it follows them in PowerPoint too.
    pub(crate) fn connector(&mut self, item: &Item, line: &ConnectorScene) {
        let id = self.id();
        let (p, q) = (line.points[0], line.points[line.points.len() - 1]);
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let turns = |v: f64, on: bool| {
            if line.points.len() > 3 && on { v.abs().max(LEAST) } else { v.abs() }
        };
        let (w, h) = (turns(dx, line.sideways()), turns(dy, !line.sideways()));
        let elbow = line.points.len() > 2;
        // Where the middle of a line with two bends is, when that is not halfway: it goes out and back.
        let mut adj = String::new();
        let shape = match line.points[..] {
            [_, _] => "straightConnector1",
            [_, _, _] => "bentConnector2",
            [_, bend, ..] => {
                let (from, to, at) = match line.sideways() {
                    true => (p.0, q.0, bend.0),
                    false => (p.1, q.1, bend.1),
                };
                let run = if (to - from).abs() < LEAST { LEAST } else { to - from };
                let share = (at - from) / run;
                if (share - 0.5).abs() > 0.01 {
                    let share = (share * 100_000.0).round() as i64;
                    adj = format!("<a:gd name=\"adj1\" fmla=\"val {share}\"/>");
                }
                "bentConnector3"
            }
            [_] | [] => return,
        };
        let flip = |on: bool, name: &str| {
            if on { format!(" {name}=\"1\"") } else { String::new() }
        };
        let (rect, attrs) = if elbow && !line.sideways() {
            // One that starts up or down is PowerPoint's sideways elbow turned a quarter.
            let (cx, cy) = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
            (
                Rect { x: cx - h / 2.0, y: cy - w / 2.0, w: h, h: w },
                format!(" rot=\"5400000\"{}{}", flip(dy < 0.0, "flipH"), flip(dx > 0.0, "flipV")),
            )
        } else {
            (
                Rect { x: p.0.min(q.0), y: p.1.min(q.1), w, h },
                format!("{}{}", flip(dx < 0.0, "flipH"), flip(dy < 0.0, "flipV")),
            )
        };
        // The shape an end is glued to may come later on the slide, so its id is filled in last.
        let glue = |tag: &str, glue: &Option<Glue>| match glue {
            Some(g) => {
                format!("{}{tag} {} {} {}{}", GLUE.0, side_name(g.side), g.element, item.id, GLUE.1)
            }
            None => String::new(),
        };
        let end = |tag: &str, on: bool| {
            if on { format!("<a:{tag} type=\"triangle\"/>") } else { String::new() }
        };
        let _ = write!(
            self.shapes,
            "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvCxnSpPr>{}{}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr>\
<p:spPr>{}<a:prstGeom prst=\"{}\"><a:avLst>{adj}</a:avLst></a:prstGeom><a:ln w=\"{}\">{}{}{}{}</a:ln></p:spPr></p:cxnSp>",
            esc(&item.id),
            glue("stCxn", &line.start),
            glue("endCxn", &line.end),
            xfrm(&rect, "a:xfrm").replacen("<a:xfrm>", &format!("<a:xfrm{attrs}>"), 1),
            shape,
            line.weight * 12_700.0,
            solid(&line.color),
            if line.dashed { "<a:prstDash val=\"dash\"/>" } else { "" },
            end("headEnd", line.start_arrow),
            end("tailEnd", line.end_arrow),
        );
    }

    /// Put the ids of the shapes connectors join in the places kept for them.
    pub(crate) fn attach(&mut self) {
        let mut out = String::with_capacity(self.shapes.len());
        let mut rest = self.shapes.as_str();
        while let Some((before, after)) = rest.split_once(GLUE.0) {
            out.push_str(before);
            let Some((mark, after)) = after.split_once(GLUE.1) else { break };
            let mut parts = mark.split(' ');
            if let (Some(tag), Some(side), Some(element), Some(line)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            {
                let joined = self.ids.get(element);
                match joined.and_then(|(id, preset)| Some((id, site(preset, side)?))) {
                    Some((id, site)) => {
                        let _ = write!(out, "<a:{tag} id=\"{id}\" idx=\"{site}\"/>");
                    }
                    None => self.notes.push(format!(
                        "Slide {}: connector `{line}` meets `{element}` but is not attached to it in PowerPoint, so it stays where it is when `{element}` is moved there.",
                        self.slide_no
                    )),
                }
            }
            rest = after;
        }
        out.push_str(rest);
        self.shapes = out;
    }
}

#[cfg(test)]
mod tests {
    use deck_model::layout::{Theme, lay_out, neutral_layouts};
    use deck_model::model::Slide;
    use serde_json::json;

    use crate::pptx::{SlideOut, write};

    #[test]
    fn connectors_are_glued_and_tables_are_native() {
        let slide: Slide = serde_json::from_value(json!({"id":"s","layout":"blank","elements":[
            {"id":"c","type":"connector","from":{"element":"a"},"to":{"element":"b"},"arrow":"both"},
            {"id":"a","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"shape","shape":"rect"},
            {"id":"g","box":{"x":6.0,"y":4.0,"w":2.0,"h":1.0},"type":"group","children":[
                {"id":"b","box":{"x":0.0,"y":0.0,"w":2.0,"h":1.0},"type":"shape","shape":"ellipse"}]},
            {"id":"d","type":"connector","from":{"element":"b"},"to":{"x":1.0,"y":6.0}},
            {"id":"t","box":{"x":1.0,"y":6.0,"w":4.0,"h":1.0},"type":"table","rows":[["A","B"],["x & y",""]]}
        ]}))
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        let out = write(
            "Deck",
            None,
            &theme,
            &[],
            None,
            &[SlideOut {
                scene: &scene,
                slide: &slide,
                number: None,
                notes: None,
                blocks: None,
                problems: None,
            }],
            crate::media::none(),
        )
        .unwrap();
        let parts = crate::zip::tests::entries(&out.bytes);
        let xml = &parts.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").unwrap().1;
        let xml = String::from_utf8(xml.clone()).unwrap();
        // The connector comes first and is joined to shapes written after it, by their ids.
        let id = |name: &str| {
            let at = xml.find(&format!("name=\"{name}\"")).unwrap();
            let before = &xml[..at];
            before[before.rfind("id=\"").unwrap() + 4..]
                .trim_end()
                .trim_end_matches('"')
                .to_string()
        };
        assert!(xml.contains(&format!("<a:stCxn id=\"{}\" idx=\"3\"/>", id("a"))), "{xml}");
        assert!(xml.contains(&format!("<a:endCxn id=\"{}\" idx=\"2\"/>", id("b"))), "{xml}");
        assert!(xml.contains("bentConnector3") && xml.contains("straightConnector1"));
        assert_eq!(xml.matches("<a:tr ").count(), 2);
        assert!(xml.contains("x &amp; y"));
        assert!(!xml.contains(['\u{1}', '\u{2}']), "every mark was filled in or dropped");
    }

    #[test]
    fn a_thick_line_is_thick_in_powerpoint() {
        let slide: Slide = serde_json::from_value(json!({"id":"s","layout":"blank","elements":[
            {"id":"a","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"shape","shape":"rect",
             "style":{"fill":"none","line":"structure","weight":"medium"}},
            {"id":"c","type":"connector","from":{"x":1.0,"y":4.0},"to":{"x":5.0,"y":4.0},
             "style":{"weight":"thick"}}
        ]}))
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        let out = write(
            "Deck",
            None,
            &theme,
            &[],
            None,
            &[SlideOut {
                scene: &scene,
                slide: &slide,
                number: None,
                notes: None,
                blocks: None,
                problems: None,
            }],
            crate::media::none(),
        )
        .unwrap();
        let parts = crate::zip::tests::entries(&out.bytes);
        let xml = &parts.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").unwrap().1;
        let xml = String::from_utf8(xml.clone()).unwrap();
        assert!(xml.contains("<a:ln w=\"28575\"") && xml.contains("<a:ln w=\"57150\""), "{xml}");
    }

    #[test]
    fn what_powerpoint_cannot_do_is_noted() {
        let slide: Slide = serde_json::from_value(json!({"id":"s","layout":"blank","elements":[
            {"id":"g","box":{"x":1.0,"y":1.0,"w":4.0,"h":3.0},"type":"group","children":[
                {"id":"t","box":{"x":1.0,"y":1.0,"w":4.0,"h":1.0},"type":"table","rows":[["A"],["1"]]},
                {"id":"a","box":{"x":1.0,"y":3.0,"w":4.0,"h":1.0},"type":"shape","shape":"chevron"}]},
            {"id":"alone","box":{"x":7.0,"y":1.0,"w":2.0,"h":1.0},"type":"group","children":[
                {"id":"u","box":{"x":0.0,"y":0.0,"w":2.0,"h":1.0},"type":"table","rows":[["B"]]}]},
            {"id":"c","type":"connector","from":{"element":"a"},"to":{"element":"u"}}
        ]}))
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        let out = write(
            "Deck",
            None,
            &theme,
            &[],
            None,
            &[SlideOut {
                scene: &scene,
                slide: &slide,
                number: None,
                notes: None,
                blocks: None,
                problems: None,
            }],
            crate::media::none(),
        )
        .unwrap();
        let parts = crate::zip::tests::entries(&out.bytes);
        let xml = &parts.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").unwrap().1;
        let xml = String::from_utf8(xml.clone()).unwrap();
        // The table follows its group, and a group of nothing but a table is not written.
        assert_eq!(xml.matches("<p:grpSp>").count(), 1, "{xml}");
        assert!(xml.find("name=\"t\"") > xml.find("</p:grpSp>"));
        assert!(xml.contains("<a:stCxn ") && !xml.contains("<a:endCxn "), "{xml}");
        assert_eq!(out.notes.len(), 3, "{:?}", out.notes);
        assert!(out.notes[2].contains("`c` meets `u`"), "{:?}", out.notes);
    }
}
