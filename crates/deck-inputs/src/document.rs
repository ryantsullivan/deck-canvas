//! Word documents: headings, paragraphs, lists, tables, footnotes, charts and pictures, in order.

use std::collections::{HashMap, HashSet};

use roxmltree::Node;

use crate::outline::{Outline, emphasis, line};
use crate::package::{Package, Rel, all, attr, child, is, on, parse};

/// How a paragraph style reads.
#[derive(Clone, Debug, Default)]
struct Style {
    name: String,
    based_on: Option<String>,
    /// 0 for a title, 1 for the first level of headings.
    heading: Option<usize>,
    /// The list it is in and its level there, each set or left to the style it is based on.
    list: (Option<String>, Option<usize>),
}

/// A list, by the id paragraphs give.
struct List {
    /// The kind of list it is of. Lists of one kind count on from each other.
    kind: String,
    /// Whether each level is numbered, and its first number.
    levels: HashMap<usize, (bool, usize)>,
    /// The levels that start again where this list is first used.
    restarts: Vec<usize>,
}

type Lists = HashMap<String, List>;

struct Reader<'a> {
    package: &'a Package<'a>,
    rels: HashMap<String, Rel>,
    styles: HashMap<String, Style>,
    lists: Lists,
    /// How far each kind of numbered list has counted.
    counts: HashMap<String, [Option<usize>; 9]>,
    /// The notes referred to so far, in order: the kind of note and its id.
    cited: Vec<(&'static str, String)>,
    comments: usize,
    changed: bool,
    /// Whether the text is for a cell, where marks would spoil its numbers.
    plain: bool,
    out: Outline,
}

/// A paragraph, or a table, chart or picture under its name.
struct Block {
    text: String,
    item: bool,
}

/// What one paragraph holds, besides its text.
#[derive(Default)]
struct Inline {
    runs: Vec<(String, bool)>,
    /// Pictures, charts and text boxes in it, which come after it.
    after: Vec<Block>,
}

pub fn read(bytes: &[u8]) -> Result<(Outline, Package<'_>), String> {
    let package = Package::open(bytes)?;
    let out = read_from(&package)?;
    Ok((out, package))
}

fn read_from(package: &Package) -> Result<Outline, String> {
    let main = package.main_part()?;
    let rels = package.rels(&main)?;
    let text = package.xml(&main)?;
    let doc = parse(&text)?;
    let body = child(doc.root_element(), "body").ok_or("is not a Word document")?;
    let part = |kind: &str| rels.values().find(|r| r.kind == kind).and_then(|r| r.part.clone());
    let optional = |kind: &str| match part(kind) {
        Some(part) => package.xml_if_any(&part),
        None => Ok(None),
    };
    let styles = optional("styles")?.map(|t| read_styles(&t)).transpose()?.unwrap_or_default();
    let lists = optional("numbering")?.map(|t| read_lists(&t)).transpose()?.unwrap_or_default();
    let mut reader = Reader {
        package,
        rels: HashMap::new(),
        styles,
        lists,
        counts: HashMap::new(),
        cited: Vec::new(),
        comments: 0,
        changed: false,
        plain: false,
        out: Outline::default(),
    };
    let notes = [("footnote", part("footnotes")), ("endnote", part("endnotes"))];
    reader.rels = rels;
    let blocks = reader.blocks(body);
    reader.out.blocks = blocks.into_iter().map(|b| b.text).collect();
    for (word, part) in notes {
        if let Some(part) = part {
            // Ids in the notes are those of their own part.
            reader.rels = package.rels(&part)?;
            reader.add_notes(word, package.xml_if_any(&part)?)?;
        }
    }
    if reader.changed {
        reader.out.notes.push(
            "The document has tracked changes; it is read here as if all were accepted.".into(),
        );
    }
    if reader.comments > 0 {
        let count = reader.comments;
        reader.out.notes.push(format!("Comments in the document are left out: {count}."));
    }
    Ok(reader.out)
}

fn value<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    attr(child(node, name)?, "val")
}

fn read_styles(text: &str) -> Result<HashMap<String, Style>, String> {
    let doc = parse(text)?;
    let read = |s: Node| {
        let name = value(s, "name").unwrap_or_default().to_lowercase();
        let look = child(s, "pPr");
        let level = look.and_then(|p| value(p, "outlineLvl")?.parse::<usize>().ok());
        let named = name.strip_prefix("heading ").and_then(|n| n.parse::<usize>().ok());
        let heading = match name.as_str() {
            "title" => Some(0),
            _ => level.filter(|l| *l < 9).map(|l| l + 1).or(named),
        };
        let list = look.and_then(|p| child(p, "numPr")).map(numbering).unwrap_or_default();
        let based_on = value(s, "basedOn").map(str::to_string);
        Some((attr(s, "styleId")?.to_string(), Style { name, based_on, heading, list }))
    };
    let own: HashMap<String, Style> = all(doc.root_element(), "style").filter_map(read).collect();
    // A style has what it does not say from the one it is based on.
    let whole = |id: &String| {
        let mut style = own[id].clone();
        let mut seen = HashSet::from([id.clone()]);
        let mut next = style.based_on.clone();
        while let Some(base) = next.filter(|b| seen.insert(b.clone())).and_then(|b| own.get(&b)) {
            style.heading = style.heading.or(base.heading);
            style.list.0 = style.list.0.or(base.list.0.clone());
            style.list.1 = style.list.1.or(base.list.1);
            next = base.based_on.clone();
        }
        (id.clone(), style)
    };
    Ok(own.keys().map(whole).collect())
}

/// The list and level a paragraph or style names.
fn numbering(node: Node) -> (Option<String>, Option<usize>) {
    let level = value(node, "ilvl").and_then(|l| l.parse::<usize>().ok());
    (value(node, "numId").map(str::to_string), level.map(|l| l.min(8)))
}

fn read_lists(text: &str) -> Result<Lists, String> {
    let doc = parse(text)?;
    let root = doc.root_element();
    let level = |l: Node| {
        let at = attr(l, "ilvl")?.parse().ok()?;
        let bullet = matches!(value(l, "numFmt"), Some("bullet" | "none"));
        let first = value(l, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
        Some((at, (!bullet, usize::min(first, 1_000_000))))
    };
    let kinds: HashMap<&str, HashMap<usize, (bool, usize)>> = root
        .children()
        .filter(|n| is(*n, "abstractNum"))
        .filter_map(|n| {
            Some((attr(n, "abstractNumId")?, all(n, "lvl").filter_map(level).collect()))
        })
        .collect();
    // A list may take its levels from a list style, which another kind defines.
    let styled = |id: &str| {
        let kinds = || root.children().filter(|n| is(*n, "abstractNum"));
        let own = kinds().find(|n| attr(*n, "abstractNumId") == Some(id))?;
        let style = value(own, "numStyleLink")?;
        let from = kinds().find(|n| value(*n, "styleLink") == Some(style))?;
        attr(from, "abstractNumId")
    };
    let lists = root.children().filter(|n| is(*n, "num")).filter_map(|n| {
        let kind = value(n, "abstractNumId")?;
        let kind = styled(kind).unwrap_or(kind);
        let mut levels = kinds.get(kind)?.clone();
        let mut restarts = Vec::new();
        // One list may start elsewhere, or look another way, than the kind it is of.
        for change in n.children().filter(|c| is(*c, "lvlOverride")) {
            let Some(at) = attr(change, "ilvl").and_then(|l| l.parse().ok()) else { continue };
            if let Some((_, whole)) = child(change, "lvl").and_then(level) {
                levels.insert(at, whole);
            }
            let start = value(change, "startOverride").and_then(|s| s.parse().ok());
            if let (Some(start), Some(own)) = (start, levels.get_mut(&at)) {
                own.1 = usize::min(start, 1_000_000);
                restarts.push(at);
            }
        }
        Some((attr(n, "numId")?.to_string(), List { kind: kind.into(), levels, restarts }))
    });
    Ok(lists.collect())
}

impl Reader<'_> {
    /// The blocks of the body, a cell, a text box or a note.
    fn blocks(&mut self, node: Node) -> Vec<Block> {
        let mut out = Vec::new();
        for part in node.children().filter(Node::is_element) {
            match part.tag_name().name() {
                "p" => out.extend(self.paragraph(part)),
                "tbl" => out.extend(self.table(part)),
                "del" | "moveFrom" => self.changed = true,
                // Content controls, inserted text and custom XML hold blocks of their own.
                "sdt" | "sdtContent" | "ins" | "moveTo" | "customXml" | "smartTag" => {
                    out.extend(self.blocks(part));
                }
                "AlternateContent" => {
                    if let Some(one) = child(part, "Choice").or(child(part, "Fallback")) {
                        out.extend(self.blocks(one));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn paragraph(&mut self, node: Node) -> Vec<Block> {
        let look = child(node, "pPr");
        let style = look.and_then(|p| value(p, "pStyle")).and_then(|s| self.styles.get(s));
        let style = style.cloned().unwrap_or_default();
        // A table of contents says again what the headings say.
        if style.name.starts_with("toc ") || style.name == "table of figures" {
            return Vec::new();
        }
        let mut inline = Inline::default();
        self.inline(node, false, &mut inline);
        let text = emphasis(&inline.runs);
        let own = look.and_then(|p| value(p, "outlineLvl")?.parse::<usize>().ok());
        let heading = own.map_or(style.heading, |l| (l < 9).then_some(l + 1));
        let own = look.and_then(|p| child(p, "numPr")).map(numbering).unwrap_or_default();
        let list = own.0.or(style.list.0).map(|id| (id, own.1.or(style.list.1).unwrap_or(0)));
        let mut out = Vec::new();
        if !text.is_empty() {
            let text = match (heading, list) {
                _ if self.plain => text.replace("**", ""),
                (Some(level), _) => {
                    format!("{} {}", "#".repeat((level + 1).min(6)), line(&text.replace("**", "")))
                }
                (None, Some((list, level))) if list != "0" => {
                    format!("{}{} {text}", "  ".repeat(level), self.mark(&list, level))
                }
                _ => text,
            };
            out.push(Block { text, item: false });
        }
        out.append(&mut inline.after);
        out
    }

    /// What stands before an item of a list: a dash, or its number.
    fn mark(&mut self, list: &str, level: usize) -> String {
        let Some(list) = self.lists.get_mut(list) else { return "-".into() };
        let counts = self.counts.entry(list.kind.clone()).or_default();
        for level in list.restarts.drain(..) {
            if let Some(count) = counts.get_mut(level) {
                *count = None;
            }
        }
        counts[level + 1..].fill(None);
        let Some((true, first)) = list.levels.get(&level).copied() else { return "-".into() };
        let n = counts[level].map_or(first, |n| n + 1);
        counts[level] = Some(n);
        format!("{n}.")
    }

    fn inline(&mut self, node: Node, bold: bool, out: &mut Inline) {
        for part in node.children().filter(Node::is_element) {
            match part.tag_name().name() {
                "r" => {
                    let look = child(part, "rPr");
                    let is_on = |name: &str| {
                        let set = look.and_then(|l| child(l, name));
                        set.is_some_and(|b| attr(b, "val").is_none() || on(attr(b, "val")))
                    };
                    if !is_on("vanish") {
                        self.inline(part, is_on("b"), out);
                    }
                }
                "t" => out.runs.push((part.text().unwrap_or_default().into(), bold)),
                "tab" | "ptab" => out.runs.push((" ".into(), bold)),
                "br" | "cr" => {
                    let page = matches!(attr(part, "type"), Some("page" | "column"));
                    out.runs.push((if page { " " } else { "\n" }.into(), bold));
                }
                "noBreakHyphen" => out.runs.push(("-".into(), bold)),
                "footnoteReference" => self.cite("footnote", part, out),
                "endnoteReference" => self.cite("endnote", part, out),
                "commentReference" => self.comments += 1,
                "del" | "moveFrom" => self.changed = true,
                "ins" | "moveTo" => {
                    self.changed = true;
                    self.inline(part, bold, out);
                }
                "drawing" | "pict" | "object" => self.graphic(part, out),
                "AlternateContent" => {
                    let before = (out.runs.len(), out.after.len());
                    for one in ["Choice", "Fallback"].iter().filter_map(|n| child(part, n)) {
                        // The fallback says the same in an older form, for when nothing is read.
                        if before == (out.runs.len(), out.after.len()) {
                            self.inline(one, bold, out);
                        }
                    }
                }
                "pPr" | "rPr" | "sdtPr" | "instrText" | "delText" => {}
                _ => self.inline(part, bold, out),
            }
        }
    }

    fn cite(&mut self, word: &'static str, node: Node, out: &mut Inline) {
        if let Some(id) = attr(node, "id") {
            self.cited.push((word, id.to_string()));
            let mark = format!("[^{}]", self.cited.len());
            if self.plain {
                let text = format!("(The table cites {mark}.)");
                out.after.push(Block { text, item: true });
            } else {
                out.runs.push((mark, false));
            }
        }
    }

    /// A picture, chart or text box. What cannot be read is passed over.
    fn graphic(&mut self, node: Node, out: &mut Inline) {
        let boxes: Vec<Node> = all(node, "txbxContent").collect();
        for text in &boxes {
            // A box inside a box is read with the outer one.
            if !boxes.iter().any(|b| b != text && text.ancestors().any(|a| a == *b)) {
                let blocks = self.blocks(*text);
                out.after.extend(blocks);
            }
        }
        let inside = |n: &Node| {
            n.ancestors().any(|a| is(a, "txbxContent") && a.ancestors().any(|b| b == node))
        };
        let about = all(node, "docPr").next();
        let title = about.and_then(|d| attr(d, "descr").or(attr(d, "title"))).unwrap_or_default();
        for found in node.descendants().filter(|n| n.is_element() && !inside(n)) {
            let id = match found.tag_name().name() {
                "chart" => attr(found, "id"),
                "blip" => attr(found, "embed"),
                "imagedata" => attr(found, "id"),
                "relIds" => attr(found, "dm"),
                _ => None,
            };
            let rel = id.and_then(|id| self.rels.get(id)).cloned();
            let Some(Rel { kind, part: Some(part) }) = rel else { continue };
            if kind == "diagramData" {
                if let Some(text) = crate::slides::smart_art(self.package, &part) {
                    out.after.push(Block { text, item: true });
                }
                continue;
            }
            if kind == "image" {
                let text = self.out.picture(part, title);
                out.after.push(Block { text, item: true });
            } else if !kind.starts_with("chart") {
                continue;
            } else if let Ok(chart) = crate::chart::read(self.package, &part) {
                let text = self.out.chart(chart);
                out.after.push(Block { text, item: true });
            }
        }
    }

    fn table(&mut self, node: Node) -> Vec<Block> {
        // One cell is a frame around text, not a table.
        if let [row] = parts(node, "tr").as_slice()
            && let [cell] = parts(*row, "tc").as_slice()
        {
            return self.blocks(*cell);
        }
        let outer = std::mem::replace(&mut self.plain, true);
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut after = Vec::new();
        // Pictures and charts in cells come after the table, under their names.
        for row in parts(node, "tr") {
            let skip = |name: &str| {
                let look = child(row, "trPr")?;
                value(look, name)?.parse::<usize>().ok()
            };
            let deleted = child(row, "trPr").is_some_and(|p| child(p, "del").is_some());
            if deleted {
                self.changed = true;
                continue;
            }
            let mut cells = vec![String::new(); skip("gridBefore").unwrap_or(0).min(64)];
            for cell in parts(row, "tc") {
                let look = child(cell, "tcPr");
                let span = look.and_then(|l| value(l, "gridSpan")?.parse::<usize>().ok());
                let merge = look.and_then(|l| child(l, "vMerge"));
                let below = merge.is_some_and(|m| attr(m, "val") != Some("restart"));
                let (items, texts): (Vec<_>, Vec<_>) =
                    self.blocks(cell).into_iter().partition(|b| b.item);
                let texts: Vec<String> = texts.into_iter().map(|b| b.text).collect();
                after.extend(items);
                cells.push(if below { String::new() } else { texts.join("\n") });
                cells.extend(vec![String::new(); span.unwrap_or(1).clamp(1, 64) - 1]);
            }
            rows.push(cells);
        }
        self.plain = outer;
        let mut out = vec![Block { text: self.out.table(rows), item: true }];
        out.append(&mut after);
        out
    }

    /// The footnotes or endnotes the text refers to, at the end.
    fn add_notes(&mut self, word: &'static str, text: Option<String>) -> Result<(), String> {
        let Some(text) = text else { return Ok(()) };
        let doc = parse(&text)?;
        for n in 0..self.cited.len() {
            let (kind, id) = self.cited[n].clone();
            let same = |f: &Node| attr(*f, "id") == Some(id.as_str());
            let note = doc.root_element().children().filter(|f| is(*f, word)).find(same);
            if let (true, Some(note)) = (kind == word, note) {
                let words: Vec<String> = self.blocks(note).into_iter().map(|b| b.text).collect();
                let text = line(&words.join(" "));
                self.out.blocks.push(format!("[^{}]: {text}", n + 1));
            }
        }
        Ok(())
    }
}

/// The rows of a table or cells of a row, through the wrappers that may stand around them.
fn parts<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    for part in node.children().filter(Node::is_element) {
        match part.tag_name().name() {
            n if n == name => out.push(part),
            "sdt" | "sdtContent" | "ins" | "customXml" => out.extend(parts(part, name)),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outline::Kind;

    const STYLES: &str = r#"<styles><style styleId="T"><name val="Title"/></style>
<style styleId="H1"><name val="heading 1"/></style><style styleId="Own"><name val="Own"/><basedOn val="H1"/></style>
<style styleId="LB"><name val="List Bullet"/><pPr><numPr><numId val="1"/></numPr></pPr></style>
<style styleId="LN"><name val="List Number"/><pPr><numPr><numId val="3"/></numPr></pPr></style>
<style styleId="C1"><name val="toc 1"/></style></styles>"#;
    const LISTS: &str = r#"<numbering><abstractNum abstractNumId="7"><lvl ilvl="0"><numFmt val="bullet"/></lvl></abstractNum>
<abstractNum abstractNumId="8"><lvl ilvl="0"><start val="3"/><numFmt val="decimal"/></lvl><lvl ilvl="1"><numFmt val="lowerLetter"/></lvl></abstractNum>
<num numId="1"><abstractNumId val="7"/></num><num numId="2"><abstractNumId val="8"/></num>
<num numId="3"><abstractNumId val="8"/><lvlOverride ilvl="0"><startOverride val="0"/></lvlOverride></num></numbering>"#;

    fn document(body: &str) -> Outline {
        let rel = |id: &str, kind: &str, to: &str| {
            format!(r#"<Relationship Id="{id}" Type="http://x.example/{kind}" Target="{to}"/>"#)
        };
        let rels = |inner: String| format!("<Relationships>{inner}</Relationships>");
        let own = rel("s", "styles", "styles.xml")
            + &rel("n", "numbering", "numbering.xml")
            + &rel("f", "footnotes", "footnotes.xml")
            + &rel("p1", "image", "media/a.png")
            + &rel("dm", "diagramData", "d.xml");
        let mut zip = deck_export::zip::Zip::new();
        for (name, body) in [
            ("_rels/.rels", rels(rel("d", "officeDocument", "word/document.xml"))),
            ("word/_rels/document.xml.rels", rels(own)),
            ("word/document.xml", format!("<document><body>{body}</body></document>")),
            ("word/styles.xml", STYLES.into()),
            ("word/numbering.xml", LISTS.into()),
            ("word/d.xml", "<dataModel><pt><t><p><r><t>Triage</t></r></p></t></pt></dataModel>".into()),
            ("word/footnotes.xml", "<footnotes><footnote id=\"2\"><p><r><t>From the log.</t></r></p></footnote></footnotes>".into()),
        ] {
            zip.add(name, body.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap();
        read(&bytes).unwrap().0
    }

    fn p(style: &str, text: &str) -> String {
        format!("<p><pPr>{style}</pPr><r><t>{text}</t></r></p>")
    }

    #[test]
    fn headings_lists_and_words_read_as_markdown() {
        let item =
            |level: usize| format!("<numPr><ilvl val=\"{level}\"/><numId val=\"2\"/></numPr>");
        let body = [
            p("<pStyle val=\"T\"/>", "Claims memo"),
            p("<pStyle val=\"C1\"/>", "Why now 1"),
            p("<pStyle val=\"Own\"/>", "Why now"),
            "<p><r><t xml:space=\"preserve\">Wait </t></r><r><rPr><b/></rPr><t>nine days</t></r><r><rPr><b val=\"0\"/></rPr><t>.</t></r><r><footnoteReference id=\"2\"/></r></p>".into(),
            p("<pStyle val=\"LB\"/>", "Two queues"),
            p(&item(0), "Third"),
            p(&item(1), "Inner"),
            p(&item(1), "Inner two"),
            p(&item(0), "Fourth"),
            p(&item(1), "Again"),
            p("<pStyle val=\"LN\"/>", "Zero"),
            p("<pStyle val=\"LN\"/><numPr><ilvl val=\"1\"/></numPr>", "Under zero"),
            p("<pStyle val=\"LN\"/>", "One"),
            "<p><ins><r><t>new</t></r></ins><del><r><delText>old</delText></r></del><moveFrom><r><t>gone</t></r></moveFrom><r><rPr><vanish/></rPr><t>secret</t></r><r><instrText>PAGE</instrText></r></p>".into(),
        ]
        .concat();
        let out = document(&body);
        assert_eq!(
            out.blocks,
            [
                "# Claims memo",
                "## Why now",
                "Wait **nine days**.[^1]",
                "- Two queues",
                "3. Third",
                "  1. Inner",
                "  2. Inner two",
                "4. Fourth",
                "  1. Again",
                "0. Zero",
                "  1. Under zero",
                "1. One",
                "new",
                "[^1]: From the log."
            ]
        );
        assert_eq!(out.notes.len(), 1);
    }

    #[test]
    fn lists_count_the_way_word_does() {
        let lists = r#"<numbering><abstractNum abstractNumId="1"><lvl ilvl="0"><numFmt val="bullet"/></lvl><lvl ilvl="1"><numFmt val="decimal"/></lvl></abstractNum>
<abstractNum abstractNumId="2"><styleLink val="Steps"/><lvl ilvl="0"><numFmt val="decimal"/></lvl></abstractNum>
<abstractNum abstractNumId="3"><numStyleLink val="Steps"/></abstractNum>
<num numId="1"><abstractNumId val="1"/></num><num numId="2"><abstractNumId val="2"/></num><num numId="3"><abstractNumId val="3"/></num>
<num numId="4"><abstractNumId val="2"/><lvlOverride ilvl="0"><startOverride val="1"/></lvlOverride></num></numbering>"#;
        let mut zip = deck_export::zip::Zip::new();
        zip.add("a.xml", b"<a/>").unwrap();
        let bytes = zip.finish().unwrap();
        let package = Package::open(&bytes).unwrap();
        let mut reader = Reader {
            package: &package,
            rels: HashMap::new(),
            styles: HashMap::new(),
            lists: read_lists(lists).unwrap(),
            counts: HashMap::new(),
            cited: Vec::new(),
            comments: 0,
            changed: false,
            plain: false,
            out: Outline::default(),
        };
        let mut marks = |items: &[(&str, usize)]| {
            items
                .iter()
                .map(|(list, level)| reader.mark(list, *level))
                .collect::<Vec<_>>()
                .join(" ")
        };
        // Numbers under each bullet start again.
        assert_eq!(marks(&[("1", 0), ("1", 1), ("1", 1), ("1", 0), ("1", 1)]), "- 1. 2. - 1.");
        // Lists of one kind count on, through a list style too, until one says to start again.
        assert_eq!(marks(&[("2", 0), ("2", 0), ("3", 0), ("4", 0), ("4", 0)]), "1. 2. 3. 1. 2.");
    }

    #[test]
    fn tables_pictures_and_text_boxes_come_in_order() {
        let tc = |look: &str, text: &str| format!("<tc><tcPr>{look}</tcPr>{}</tc>", p("", text));
        let row = |cells: &[String]| format!("<tr>{}</tr>", cells.concat());
        let picture =
            "<p><r><drawing><docPr descr=\"The queue\"/><blip embed=\"p1\"/></drawing></r></p>";
        let body = [
            "<tbl>".to_string(),
            row(&["<tc><p><pPr><outlineLvl val=\"1\"/></pPr><r><t>Step</t></r><r><footnoteReference id=\"2\"/></r></p></tc>".into(), tc("<gridSpan val=\"2\"/>", "Days")]),
            row(&[tc("<vMerge val=\"restart\"/>", "Intake"), tc("", "4"), tc("", "5%")]),
            row(&[tc("<vMerge/>", "x"), tc("", "6"), format!("<tc>{picture}</tc>")]),
            "</tbl><tbl><tr><tc><p><r><t>Framed</t></r></p><p><r><t>Whole</t></r></p></tc></tr></tbl>".into(),
            "<p><r><AlternateContent><Choice><drawing><txbxContent><p><r><t>Boxed</t></r></p></txbxContent></drawing></Choice><Fallback><pict><txbxContent><p><r><t>Boxed</t></r></p></txbxContent></pict></Fallback></AlternateContent></r></p>".into(),
            "<p><r><drawing><relIds dm=\"dm\"/></drawing></r></p>".into(),
        ]
        .concat();
        let out = document(&body);
        assert_eq!(
            out.blocks,
            [
                "[table-1]\n\n| Step | Days |  |\n| --- | --- | --- |\n| Intake | 4 | 5% |\n|  | 6 |  |",
                "(The table cites [^1].)",
                "![The queue](picture-1)",
                "Framed",
                "Whole",
                "Boxed",
                "- Triage",
                "[^1]: From the log."
            ]
        );
        assert!(matches!(&out.items[0].kind, Kind::Picture(p) if p == "word/media/a.png"));
    }
}
