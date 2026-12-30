//! PowerPoint files: each slide's title, text, tables, charts, pictures and notes.

use std::collections::HashMap;

use roxmltree::Node;

use crate::outline::{Outline, emphasis, line};
use crate::package::{Package, Rel, all, attr, child, is, parse};

/// Read a presentation: one block per slide, in the order they are shown.
pub fn read(bytes: &[u8]) -> Result<(Outline, Package<'_>), String> {
    let package = Package::open(bytes)?;
    let main = package.main_part()?;
    let rels = package.rels(&main)?;
    let text = package.xml(&main)?;
    let doc = parse(&text)?;
    let list = child(doc.root_element(), "sldIdLst");
    if list.is_none() && !is(doc.root_element(), "presentation") {
        return Err("is not a PowerPoint file".into());
    }
    let mut out = Outline::default();
    let slides = list.into_iter().flat_map(|l| l.children()).filter(|s| is(*s, "sldId"));
    for (n, slide) in slides.enumerate() {
        // A slide has an id of its own beside that of its relationship.
        let id = slide.attributes().filter(|a| a.name() == "id").find_map(|a| rels.get(a.value()));
        let part = id.and_then(|r| r.part.as_deref()).ok_or("is damaged: a slide is missing")?;
        let text = read_slide(&package, part, n + 1, &mut out)?;
        out.blocks.push(text);
    }
    Ok((out, package))
}

struct Reader<'a> {
    package: &'a Package<'a>,
    rels: HashMap<String, Rel>,
    out: &'a mut Outline,
    title: Option<String>,
    blocks: Vec<String>,
}

fn read_slide(
    package: &Package,
    part: &str,
    n: usize,
    out: &mut Outline,
) -> Result<String, String> {
    let text = package.xml(part)?;
    let doc = parse(&text)?;
    let rels = package.rels(part)?;
    let notes = rels.values().find(|r| r.kind == "notesSlide").and_then(|r| r.part.clone());
    let mut reader = Reader { package, rels, out, title: None, blocks: Vec::new() };
    if let Some(tree) = all(doc.root_element(), "spTree").next() {
        reader.shapes(tree);
    }
    let hidden = matches!(doc.root_element().attribute("show"), Some("0" | "false"));
    let title = reader.title.take().map(|t| format!(": {t}")).unwrap_or_default();
    let hidden = if hidden { " (hidden)" } else { "" };
    let mut blocks = vec![format!("## Slide {n}{title}{hidden}")];
    blocks.append(&mut reader.blocks);
    if let Some(notes) = notes.map(|p| read_notes(package, &p)).transpose()?.flatten() {
        blocks.push(format!("Notes: {notes}"));
    }
    Ok(blocks.join("\n\n"))
}

/// The speaker notes: the text of their body, not the slide's picture or number.
fn read_notes(package: &Package, part: &str) -> Result<Option<String>, String> {
    let text = package.xml(part)?;
    let doc = parse(&text)?;
    let body = all(doc.root_element(), "sp").find(|s| placeholder(*s) == Some("body"));
    let words =
        body.and_then(|b| child(b, "txBody")).map(|t| paragraphs(t, Bullets::Own).join("\n"));
    Ok(words.filter(|w| !w.is_empty()))
}

/// The kind of placeholder a shape fills, if it fills one. One that does not say is for content.
fn placeholder<'a>(shape: Node<'a, '_>) -> Option<&'a str> {
    let own = shape.children().find(|n| n.tag_name().name().starts_with("nv"))?;
    let place = all(own, "ph").next()?;
    Some(place.attribute("type").unwrap_or("obj"))
}

/// Which paragraphs get a dash before them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bullets {
    None,
    /// Those with a bullet of their own.
    Own,
    /// All that do not turn it off, as in a placeholder whose text has bullets.
    All,
}

/// The paragraphs of a text body that are not empty.
fn paragraphs(body: Node, bullets: Bullets) -> Vec<String> {
    let mut out = Vec::new();
    for p in body.children().filter(|n| is(*n, "p")) {
        let mut runs = Vec::new();
        words(p, &mut runs);
        let text = emphasis(&runs);
        if text.is_empty() {
            continue;
        }
        let look = child(p, "pPr");
        let has = |name: &str| look.is_some_and(|l| child(l, name).is_some());
        let own = has("buChar") || has("buAutoNum") || has("buBlip");
        let level = look.and_then(|l| l.attribute("lvl")?.parse::<usize>().ok()).unwrap_or(0);
        let dash = match bullets {
            Bullets::None => false,
            Bullets::Own => own,
            Bullets::All => own || !has("buNone"),
        };
        out.push(match dash {
            true => format!("{}- {text}", "  ".repeat(level.min(8))),
            false => text,
        });
    }
    out
}

fn words(node: Node, runs: &mut Vec<(String, bool)>) {
    for part in node.children().filter(Node::is_element) {
        match part.tag_name().name() {
            "r" => {
                let bold = child(part, "rPr").and_then(|l| l.attribute("b"));
                let text = child(part, "t").and_then(|t| t.text()).unwrap_or_default();
                runs.push((text.into(), matches!(bold, Some("1" | "true"))));
            }
            "br" => runs.push(("\n".into(), false)),
            // Slide numbers and dates change by themselves.
            "fld" | "pPr" | "endParaRPr" => {}
            // An equation, or a choice between two forms of one.
            "AlternateContent" => {
                if let Some(one) = child(part, "Choice").or(child(part, "Fallback")) {
                    words(one, runs);
                }
            }
            "t" => runs.push((part.text().unwrap_or_default().into(), false)),
            _ => words(part, runs),
        }
    }
}

impl Reader<'_> {
    fn part(&self, id: Option<&str>) -> Option<String> {
        self.rels.get(id?)?.part.clone()
    }

    fn shapes(&mut self, node: Node) {
        for shape in node.children().filter(Node::is_element) {
            match shape.tag_name().name() {
                "sp" | "cxnSp" => self.shape(shape),
                "grpSp" => self.shapes(shape),
                "pic" => self.picture(shape),
                "graphicFrame" => self.frame(shape),
                "AlternateContent" => {
                    let read = |r: &Self| (r.blocks.len(), r.title.is_some());
                    let before = read(self);
                    for one in ["Choice", "Fallback"].iter().filter_map(|n| child(shape, n)) {
                        // The fallback is a picture of it, for when nothing is read.
                        if read(self) == before {
                            self.shapes(one);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn shape(&mut self, shape: Node) {
        let place = placeholder(shape);
        if matches!(place, Some("dt" | "ftr" | "sldNum" | "hdr")) {
            return;
        }
        if child(shape, "spPr").is_some_and(|l| child(l, "blipFill").is_some()) {
            self.picture(shape);
        }
        let Some(body) = child(shape, "txBody") else { return };
        let title = matches!(place, Some("title" | "ctrTitle")) && self.title.is_none();
        let bullets = match place {
            Some("obj" | "body") => Bullets::All,
            _ => Bullets::Own,
        };
        let text = paragraphs(body, bullets).join("\n");
        if text.is_empty() {
            return;
        }
        match title {
            true => self.title = Some(line(&text.replace("**", ""))),
            false => self.blocks.push(text),
        }
    }

    fn picture(&mut self, shape: Node) {
        let blip = all(shape, "blip").next();
        let Some(part) = self.part(blip.and_then(|b| attr(b, "embed"))) else { return };
        let about = all(shape, "cNvPr").next();
        let title = about.and_then(|a| a.attribute("descr")).unwrap_or_default();
        let text = self.out.picture(part, title);
        self.blocks.push(text);
    }

    /// A table, a chart, a SmartArt drawing or an object of another program.
    fn frame(&mut self, frame: Node) {
        let Some(data) = all(frame, "graphicData").next() else { return };
        for part in data.children().filter(Node::is_element) {
            match part.tag_name().name() {
                "tbl" => {
                    let text = self.out.table(rows(part));
                    self.blocks.push(text);
                }
                "chart" => {
                    let Some(part) = self.part(attr(part, "id")) else { continue };
                    // A chart that cannot be read is passed over.
                    if let Ok(chart) = crate::chart::read(self.package, &part) {
                        let text = self.out.chart(chart);
                        self.blocks.push(text);
                    }
                }
                "relIds" => {
                    let Some(part) = self.part(attr(part, "dm")) else { continue };
                    self.blocks.extend(smart_art(self.package, &part));
                }
                _ => {
                    // An object shows as the picture kept with it.
                    for picture in all(part, "pic").take(1) {
                        self.picture(picture);
                    }
                }
            }
        }
    }
}

/// The words of a SmartArt drawing, an item for each of its boxes.
pub(crate) fn smart_art(package: &Package, part: &str) -> Option<String> {
    let text = package.xml_if_any(part).ok()??;
    let doc = parse(&text).ok()?;
    let boxes: Vec<String> = all(doc.root_element(), "pt")
        .filter_map(|p| child(p, "t"))
        .map(|t| line(&paragraphs(t, Bullets::None).join(" ")))
        .filter(|t| !t.is_empty())
        .map(|t| format!("- {t}"))
        .collect();
    (!boxes.is_empty()).then(|| boxes.join("\n"))
}

fn rows(table: Node) -> Vec<Vec<String>> {
    let cell = |c: Node| {
        let text = child(c, "txBody").map(|t| paragraphs(t, Bullets::None).join("\n"));
        text.unwrap_or_default().replace("**", "")
    };
    let row = |r: Node| r.children().filter(|c| is(*c, "tc")).map(cell).collect();
    table.children().filter(|r| is(*r, "tr")).map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp(place: &str, body: &str) -> String {
        format!(
            "<sp><nvSpPr><cNvPr id=\"2\"/><nvPr>{place}</nvPr></nvSpPr><spPr/><txBody>{body}</txBody></sp>"
        )
    }

    fn p(look: &str, text: &str) -> String {
        format!("<p><pPr {look}/><r><t>{text}</t></r></p>")
    }

    #[test]
    fn slides_read_in_the_order_they_are_shown() {
        let rel = |id: &str, kind: &str, to: &str| {
            format!(r#"<Relationship Id="{id}" Type="http://x.example/{kind}" Target="{to}"/>"#)
        };
        let rels = |inner: String| format!("<Relationships>{inner}</Relationships>");
        let tree = |show: &str, inner: String| {
            format!("<sld {show}><cSld><spTree>{inner}</spTree></cSld></sld>")
        };
        let first = [
            sp("<ph type=\"sldNum\"/>", &p("", "7")),
            sp("", "<p><pPr><buChar char=\"-\"/></pPr><r><t>Own bullet</t></r></p>"),
            format!(
                "<AlternateContent><Choice>{}</Choice><Fallback>{}</Fallback></AlternateContent>",
                sp("<ph type=\"title\"/>", "<p><r><t>Hours</t></r><br/><r><t>grew</t></r></p>"),
                sp("<ph type=\"title\"/>", &p("", "Hours grew"))
            ),
            sp("<ph idx=\"1\"/>", &(p("", "First") + &p("lvl=\"1\"", "Second"))),
            "<graphicFrame><graphic><graphicData><tbl><tr><tc><txBody><p><pPr><buChar char=\"-\"/></pPr><r><t>A</t></r></p></txBody></tc><tc/></tr></tbl></graphicData></graphic></graphicFrame>".into(),
            "<grpSp><pic><nvPicPr><cNvPr descr=\"A chart\"/></nvPicPr><blipFill><blip embed=\"i\"/></blipFill></pic></grpSp>".into(),
            "<graphicFrame><graphic><graphicData><relIds dm=\"d\"/></graphicData></graphic></graphicFrame>".into(),
        ]
        .concat();
        let notes = sp("<ph type=\"sldImg\"/>", "") + &sp("<ph type=\"body\"/>", &p("", "Say hi"));
        let mut zip = deck_export::zip::Zip::new();
        for (name, body) in [
            ("_rels/.rels", rels(rel("p", "officeDocument", "ppt/presentation.xml"))),
            ("ppt/_rels/presentation.xml.rels", rels(rel("r1", "slide", "slides/a.xml") + &rel("r2", "slide", "slides/b.xml"))),
            ("ppt/presentation.xml", "<presentation xmlns:r=\"r\"><sldIdLst><sldId id=\"256\" r:id=\"r2\"/><sldId id=\"257\" r:id=\"r1\"/></sldIdLst></presentation>".into()),
            ("ppt/slides/a.xml", tree("show=\"0\"", sp("", &p("", "Later")))),
            ("ppt/slides/b.xml", tree("", first)),
            ("ppt/slides/_rels/b.xml.rels", rels(rel("i", "image", "../media/i.png") + &rel("n", "notesSlide", "../notes/n.xml") + &rel("d", "diagramData", "../d.xml"))),
            ("ppt/notes/n.xml", tree("", notes)),
            ("ppt/d.xml", "<dataModel><ptLst><pt><t><p><r><t>Intake</t></r></p></t></pt><pt type=\"sibTrans\"><t><p/></t></pt></ptLst></dataModel>".into()),
        ] {
            zip.add(name, body.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap();
        let (out, _) = read(&bytes).unwrap();
        assert_eq!(
            out.blocks,
            [
                "## Slide 1: Hours grew\n\n- Own bullet\n\n- First\n  - Second\n\n[table-1]\n\n| A |\n| --- |\n\n![A chart](picture-1)\n\n- Intake\n\nNotes: Say hi",
                "## Slide 2 (hidden)\n\nLater"
            ]
        );
    }
}
