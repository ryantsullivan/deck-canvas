//! A pack's `template.pptx`: its masters, layouts, theme and the pictures they use go into the file
//! as they are, and each slide is put on the layout of its name. The slides in it are left out.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use deck_inputs::package::{Package, all, attr, child, parse};
use deck_inputs::text::decode;
use deck_model::layout::{Layout, PAGE_H, PAGE_W, named};
use deck_model::model::{Body, Rect, Slide};
use roxmltree::Node;

use crate::pptx::{EMU, NS_P};
use crate::pptx_layouts::titled;
use crate::pptx_look::{Ground, Look};
use crate::xml::esc;

/// Relationships to what stays behind.
const LEFT_OUT: [&str; 2] = ["slide", "notesSlide"];

/// The layouts of a pack that PowerPoint has a kind of its own for.
const KINDS: [(&str, &str); 5] = [
    ("cover", "title"),
    ("divider", "secHead"),
    // This one has a zone for text under its title, so PowerPoint's own `titleOnly` is not it.
    ("title-only", "obj"),
    ("title-only", "tx"),
    ("blank", "blank"),
];

/// How much of a zone and a placeholder have to cover each other for one to be the other.
const SAME_PLACE: f64 = 0.5;
/// The same for a title to be about where another is.
const NEAR: f64 = 0.25;

/// A placeholder a slide can fill.
pub(crate) struct Holder {
    /// Its `<p:ph>`, as a slide names it.
    pub(crate) tag: String,
    /// What it is for, such as `ctrTitle`, `body` or `pic`.
    pub(crate) kind: String,
    pub(crate) title: bool,
    pub(crate) rect: Option<Rect>,
}

impl Holder {
    /// Whether it takes a slide's text. Those for pictures, charts and tables do not.
    fn takes_text(&self) -> bool {
        self.title || ["body", "obj", "subTitle"].contains(&&*self.kind)
    }
}

pub(crate) struct TemplateLayout {
    /// Its part, such as `ppt/slideLayouts/slideLayout2.xml`.
    pub(crate) part: String,
    pub(crate) name: String,
    /// PowerPoint's own kind, such as `titleOnly`.
    pub(crate) kind: String,
    pub(crate) holders: Vec<Holder>,
    /// The number and the footer, which a slide shows only when it has a copy of its own: the
    /// `<p:ph>` of each, and the words of a footer.
    pub(crate) running: Vec<(String, Option<String>)>,
    pub(crate) ground: Option<Ground>,
}

/// What a file's slides stand on: masters, layouts, theme and pictures.
pub(crate) struct Base {
    /// By name, with the content type of each; relationship files have none.
    pub(crate) parts: BTreeMap<String, (Vec<u8>, Option<String>)>,
    /// The masters, each with its number in the file.
    pub(crate) masters: Vec<(String, u32)>,
    /// The theme of the first master.
    pub(crate) theme: String,
}

pub struct Template {
    pub(crate) base: Base,
    pub(crate) layouts: Vec<TemplateLayout>,
    /// The width and height of its slides, in inches.
    pub(crate) page: (f64, f64),
}

/// A name to compare by: letters and digits only, in lower case.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The share of the space two boxes take together that both cover.
fn overlap(a: &Rect, b: &Rect) -> f64 {
    let w = ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x)).max(0.0);
    let h = ((a.y + a.h).min(b.y + b.h) - a.y.max(b.y)).max(0.0);
    let both = a.w * a.h + b.w * b.h - w * h;
    if both > 0.0 { w * h / both } else { 0.0 }
}

/// The content type of each part: by its name, or by its extension.
struct Types {
    parts: HashMap<String, String>,
    extensions: HashMap<String, String>,
}

/// A part's name to look it up by: in lower case, a space as a space.
fn key(part: &str) -> String {
    part.trim_start_matches('/').to_lowercase().replace("%20", " ")
}

impl Types {
    fn read(package: &Package) -> Result<Types, String> {
        let text = package.xml("[Content_Types].xml")?;
        let doc = parse(&text)?;
        let list = |tag: &str, key: &str| {
            let found = all(doc.root_element(), tag);
            found
                .filter_map(|n| {
                    Some((self::key(attr(n, key)?), attr(n, "ContentType")?.to_string()))
                })
                .collect()
        };
        Ok(Types { parts: list("Override", "PartName"), extensions: list("Default", "Extension") })
    }

    fn of(&self, part: &str) -> Option<String> {
        let part = key(part);
        let extension = part.rsplit('.').next().unwrap_or_default();
        self.parts.get(&part).or_else(|| self.extensions.get(extension)).cloned()
    }
}

/// The relationship file of a part.
fn rels_of(part: &str) -> String {
    let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
    format!("{folder}/_rels/{file}.rels")
}

/// The parts of a file that have to be there: without one of them it is not a template.
const NEEDED: [&str; 3] = ["slideMaster", "slideLayout", "theme"];

/// The words in a part: XML as it is written and as it is read, files within it part by part, and
/// whatever else it holds as letters.
fn words(name: &str, bytes: &[u8], out: &mut Vec<String>) -> Result<(), String> {
    let small = name.to_lowercase();
    let is = |ends: &[&str]| ends.iter().any(|end| small.ends_with(end));
    if bytes.starts_with(b"PK") {
        let package = Package::open(bytes)?;
        for name in package.names() {
            words(&name, &package.part(&name)?.unwrap_or_default(), out)?;
        }
    } else if is(&[".xml", ".rels", ".svg", ".vml"]) {
        let text =
            decode(bytes).ok_or_else(|| format!("is damaged: its part `{name}` is not text"))?;
        if let Ok(doc) = parse(&text) {
            for node in doc.descendants() {
                out.extend(node.attributes().map(|a| a.value().to_string()));
            }
            // A paragraph can be cut anywhere into runs.
            out.push(doc.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect());
        }
        out.push(text);
    } else {
        // Wide letters are plain ones with zeros between them.
        out.push(String::from_utf8_lossy(bytes).into_owned());
        let narrow: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0).collect();
        out.push(String::from_utf8_lossy(&narrow).into_owned());
    }
    Ok(())
}

/// Text with some of its ranges written anew.
fn edited(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    let mut out = text.to_string();
    edits.sort_by_key(|(at, _)| Reverse(at.start));
    for (at, new) in edits {
        out.replace_range(at, &new);
    }
    out
}

/// A part without its links to slides, as the slides are left out: its relationships and its XML.
fn unlinked(rels: &str, text: &str) -> Result<(String, String), String> {
    let doc = parse(rels)?;
    let slides = all(doc.root_element(), "Relationship").filter(|r| {
        let kind = attr(*r, "Type").and_then(|t| t.rsplit('/').next());
        kind.is_some_and(|kind| LEFT_OUT.contains(&kind))
    });
    let slides: Vec<_> = slides.collect();
    let ids: HashSet<&str> = slides.iter().filter_map(|r| attr(*r, "Id")).collect();
    let cut = |nodes: Vec<Node>| nodes.iter().map(|n| (n.range(), String::new())).collect();
    let part = parse(text)?;
    let links = part.root_element().descendants().filter(|n| {
        let named = n.tag_name().name().starts_with("hlink");
        named && n.attributes().any(|a| a.namespace().is_some() && ids.contains(a.value()))
    });
    Ok((edited(rels, cut(slides)), edited(text, cut(links.collect()))))
}

fn read_layout(part: &str, text: &str) -> Result<TemplateLayout, String> {
    let doc = parse(text)?;
    let root = doc.root_element();
    let number = |n, key| attr(n, key).and_then(|v| v.parse::<f64>().ok());
    let slide = child(root, "cSld");
    let mut running = Vec::new();
    let holders = slide.into_iter().flat_map(|s| all(s, "sp")).filter_map(|shape| {
        let ph = all(shape, "ph").next()?;
        let (kind, idx) = (attr(ph, "type").unwrap_or("obj"), attr(ph, "idx"));
        let title = ["title", "ctrTitle"].contains(&kind);
        // A slide is not written upright, and has no place for a date.
        if ["dt", "hdr"].contains(&kind) || attr(ph, "orient") == Some("vert") {
            return None;
        }
        let idx = match idx {
            Some(idx) => format!(" idx=\"{}\"", idx.parse::<u32>().ok()?),
            None => String::new(),
        };
        let own = if kind == "obj" { String::new() } else { format!(" type=\"{}\"", esc(kind)) };
        let tag = format!("<p:ph{own}{idx}/>");
        if ["ftr", "sldNum"].contains(&kind) {
            let words: String = all(shape, "t").filter_map(|t| t.text()).collect();
            let words = (kind == "ftr").then(|| words.trim().to_string());
            if words.as_ref().is_none_or(|words| !words.is_empty()) {
                running.push((tag, words));
            }
            return None;
        }
        let rect = all(shape, "xfrm").next().and_then(|at| {
            let (off, ext) = (child(at, "off")?, child(at, "ext")?);
            Some(Rect {
                x: number(off, "x")? / EMU,
                y: number(off, "y")? / EMU,
                w: number(ext, "cx")? / EMU,
                h: number(ext, "cy")? / EMU,
            })
        });
        Some(Holder { tag, kind: kind.into(), title, rect })
    });
    let holders = holders.collect();
    Ok(TemplateLayout {
        part: part.to_string(),
        name: slide.and_then(|s| attr(s, "name")).unwrap_or_default().to_string(),
        kind: attr(root, "type").unwrap_or_default().to_string(),
        holders,
        running,
        ground: None,
    })
}

impl Template {
    /// Read a `.pptx` or `.potx`, or say what is wrong with it.
    pub fn read(bytes: &[u8]) -> Result<Template, String> {
        let template = Template::of_any_size(bytes)?;
        if !template.fits() {
            let (w, h) = template.page;
            return Err(format!(
                "has slides of {w:.2} by {h:.2} inches, where a deck has {PAGE_W:.2} by {PAGE_H:.2}"
            ));
        }
        Ok(template)
    }

    /// Whether its slides are as large as those of a deck.
    pub(crate) fn fits(&self) -> bool {
        (self.page.0 - PAGE_W).abs() <= 0.02 && (self.page.1 - PAGE_H).abs() <= 0.02
    }

    pub(crate) fn of_any_size(bytes: &[u8]) -> Result<Template, String> {
        let package = Package::open(bytes)?;
        let types = Types::read(&package)?;
        let main = package.main_part()?;
        let (text, rels) = (package.xml(&main)?, package.rels(&main)?);
        let doc = parse(&text)?;
        if doc.root_element().tag_name().namespace() != Some(NS_P) {
            return Err(
                "is not an ordinary PowerPoint file; save it as .pptx, not the strict kind".into(),
            );
        }
        let size = all(doc.root_element(), "sldSz").next();
        let side = |key| size.and_then(|s| attr(s, key)?.parse::<f64>().ok()).unwrap_or(0.0) / EMU;
        let page = (side("cx"), side("cy"));
        let mut masters = Vec::new();
        for id in all(doc.root_element(), "sldMasterId") {
            let to = id.attributes().find(|a| a.name() == "id" && a.namespace().is_some());
            let part = to.and_then(|to| rels.get(to.value())?.part.clone());
            // Its own number has no namespace, as the one of its relationship has.
            let own = id.attributes().find(|a| a.name() == "id" && a.namespace().is_none());
            let number = own.and_then(|n| n.value().parse::<u32>().ok());
            masters.push((part.ok_or("is damaged: it lists a master it lacks")?, number));
        }
        if masters.is_empty() {
            return Err("has no slide master".into());
        }

        // The masters, and all they lead to: layouts, themes and pictures.
        let mut parts = BTreeMap::new();
        let mut layouts = Vec::new();
        let mut next: Vec<String> = masters.iter().map(|(part, _)| part.clone()).collect();
        next.reverse();
        let mut seen: HashSet<String> = HashSet::new();
        // The masters and layouts are numbered in one row.
        let mut last = masters.iter().filter_map(|(_, n)| *n).max().unwrap_or(0).max(1 << 31);
        while let Some(part) = next.pop() {
            if !seen.insert(part.to_lowercase()) {
                continue;
            }
            let mut bytes = package.part(&part)?.unwrap_or_default();
            let kind = types.of(&part);
            // A damaged part would make every export a damaged file.
            if part.to_lowercase().ends_with(".xml") {
                parse(&package.xml(&part)?)
                    .map_err(|_| format!("is damaged: its part `{part}` cannot be read"))?;
            }
            if kind.as_ref().is_some_and(|k| k.ends_with("slideLayout+xml")) {
                let text = package.xml(&part)?;
                let mut layout = read_layout(&part, &text)?;
                // A placeholder that does not say where it is has the place of the master's.
                let master = package.rels(&part)?.into_values().find(|r| r.kind == "slideMaster");
                if let Some(master) = master.and_then(|r| r.part) {
                    let up = package.xml(&master)?;
                    let under = read_layout(&master, &up)?.holders;
                    for holder in layout.holders.iter_mut().filter(|h| h.rect.is_none()) {
                        let same = under.iter().find(|u| u.title == holder.title);
                        holder.rect = same.and_then(|u| u.rect);
                    }
                    let theme = package.rels(&master)?.into_values().find(|r| r.kind == "theme");
                    let theme = theme.and_then(|r| r.part).ok_or("has no theme")?;
                    let (up, theme) = (parse(&up)?, package.xml(&theme)?);
                    let look = Look::read(parse(&theme)?.root_element(), up.root_element());
                    let own = parse(&text)?;
                    let look = look.on(own.root_element());
                    let own = look.ground(own.root_element());
                    layout.ground = own.or_else(|| look.ground(up.root_element()));
                }
                layouts.push(layout);
            }
            let to = package.rels(&part)?;
            if to.values().any(|r| LEFT_OUT.contains(&&*r.kind)) {
                let (rels, text) = unlinked(&package.xml(&rels_of(&part))?, &package.xml(&part)?)?;
                parts.insert(rels_of(&part), (rels.into_bytes(), None));
                bytes = text.into_bytes();
            } else if let Some(rels) = package.part(&rels_of(&part))? {
                parts.insert(rels_of(&part), (rels, None));
            }
            let mut links = Vec::new();
            for rel in to.into_values().filter(|r| !LEFT_OUT.contains(&&*r.kind)) {
                let Some(to) = rel.part else { continue };
                if package.has(&to) {
                    links.push(to);
                } else if NEEDED.contains(&&*rel.kind) {
                    return Err(format!("is damaged: its part `{to}` is missing"));
                }
                // PowerPoint opens a file that lacks a picture, and so do exports.
            }
            links.sort();
            next.extend(links);
            if kind.as_ref().is_some_and(|k| k.ends_with("slideMaster+xml")) {
                let text = package.xml(&part)?;
                let doc = parse(&text)?;
                let ids = all(doc.root_element(), "sldLayoutId").flat_map(|n| n.attributes());
                let ids = ids.filter(|a| a.name() == "id" && a.namespace().is_none());
                last = ids.filter_map(|a| a.value().parse().ok()).max().unwrap_or(0).max(last);
            }
            parts.insert(part, (bytes, Some(kind.unwrap_or_else(|| "application/xml".into()))));
        }
        if layouts.is_empty() {
            return Err("has no slide layout".into());
        }
        let masters: Vec<(String, u32)> = masters
            .into_iter()
            .map(|(part, number)| {
                let number = number.unwrap_or_else(|| {
                    last += 1;
                    last
                });
                (part, number)
            })
            .collect();
        let theme = package.rels(&masters[0].0)?.into_values().find(|r| r.kind == "theme");
        let theme = theme.and_then(|r| r.part).ok_or("has no theme")?;
        layouts.sort_by_key(|l| (l.part.len(), l.part.clone()));
        // The name of a part has no spaces.
        let named = |part: String| part.replace(' ', "%20");
        let parts = parts.into_iter().map(|(part, held)| (named(part), held)).collect();
        let masters = masters.into_iter().map(|(part, number)| (named(part), number)).collect();
        let theme = named(theme);
        for layout in &mut layouts {
            layout.part = named(std::mem::take(&mut layout.part));
        }
        Ok(Template { base: Base { parts, masters, theme }, layouts, page })
    }

    /// Set the text of the masters and layouts in Arial, for readers without the brand's fonts.
    pub fn in_standard_fonts(&mut self) {
        for (part, (bytes, kind)) in &mut self.base.parts {
            let styled = ["theme+xml", "slideMaster+xml", "slideLayout+xml"];
            if !kind.as_ref().is_some_and(|k| styled.iter().any(|end| k.ends_with(end))) {
                continue;
            }
            let Ok(text) =
                String::from_utf8(std::mem::take(bytes)).map_err(|e| *bytes = e.into_bytes())
            else {
                continue;
            };
            let edits = parse(&text).map(|doc| {
                let fonts =
                    doc.root_element().descendants().filter(|n| n.tag_name().name() == "latin");
                let faces = fonts.flat_map(|n| n.attributes()).filter(|a| a.name() == "typeface");
                // One that starts with a plus sign is a font of the theme.
                let own = faces.filter(|a| !a.value().starts_with('+') && !a.value().is_empty());
                own.map(|a| (a.range_value(), "Arial".to_string())).collect()
            });
            debug_assert!(edits.is_ok(), "{part}");
            *bytes = edited(&text, edits.unwrap_or_default()).into_bytes();
        }
    }

    /// Give layouts of the same name, such as those of a second master, names of their own.
    pub(crate) fn tell_apart(&mut self) -> Result<(), String> {
        let mut names = HashSet::new();
        for layout in &mut self.layouts {
            let first = match layout.name.trim() {
                "" => "Layout",
                name => name,
            };
            let mut own = (2..).map(|n| format!("{first} {n}"));
            let mut name = first.to_string();
            while !names.insert(plain(&name)) {
                name = own.next().expect("numbers never run out");
            }
            if name == layout.name {
                continue;
            }
            let Some((bytes, _)) = self.base.parts.get_mut(&layout.part) else { continue };
            let text = String::from_utf8_lossy(bytes).into_owned();
            let doc = parse(&text)?;
            let Some(slide) = child(doc.root_element(), "cSld") else { continue };
            let edit = match slide.attributes().find(|a| a.name() == "name") {
                Some(old) => (old.range_value(), esc(&name)),
                None => {
                    let tag = &text[slide.range()];
                    let end = tag.find([' ', '>', '/', '\n', '\r', '\t']).unwrap_or(tag.len());
                    let at = slide.range().start + end;
                    (at..at, format!(" name=\"{}\"", esc(&name)))
                }
            };
            *bytes = edited(&text, vec![edit]).into_bytes();
            layout.name = name;
        }
        Ok(())
    }

    /// Change each picture, by its extension, to what `plain` makes of it, such as one without
    /// notes on where it was made.
    pub fn pictures(&mut self, plain: impl Fn(&str, &[u8]) -> Option<Vec<u8>>) {
        for (part, (bytes, _)) in &mut self.base.parts {
            let extension = part.rsplit('.').next().unwrap_or_default().to_lowercase();
            if let Some(made) = plain(&extension, bytes) {
                *bytes = made;
            }
        }
    }

    /// What the file says in words, to look for what must not be shared.
    pub fn texts(&self) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for (name, (bytes, _)) in &self.base.parts {
            words(name, bytes, &mut out)?;
        }
        Ok(out)
    }

    /// The layout a slide goes on, and whether it is the slide's own: the one with its label, its
    /// name or PowerPoint's kind for it, or else one of the same sort whose title is in the same
    /// place, the plainest of those.
    fn layout(&self, own: Option<&Layout>) -> (&TemplateLayout, bool) {
        let of = |name: &str| self.layouts.iter().find(|l| plain(&l.name) == plain(name));
        let kind = |own: &Layout| {
            let kinds = KINDS.iter().filter(|(name, _)| *name == own.name);
            kinds.filter_map(|(_, kind)| self.layouts.iter().find(|l| l.kind == *kind)).next()
        };
        let same =
            own.and_then(|own| of(&own.label).or_else(|| of(&own.name)).or_else(|| kind(own)));
        if let Some(found) = same {
            return (found, true);
        }
        let title = own.and_then(|l| l.zone("title"));
        let opens = title.is_some_and(|z| z.role == "cover-title");
        let cover = own.is_some_and(|l| l.name.contains("cover"));
        let score = |l: &TemplateLayout| {
            let holder = l.holders.iter().find(|h| h.title);
            let apart = match (title, holder.and_then(|h| h.rect)) {
                (Some(zone), Some(rect)) => overlap(&zone.rect, &rect) < NEAR,
                (zone, rect) => zone.is_some() || rect.is_some(),
            };
            // A cover or divider often has a picture or a colour behind it that content cannot be
            // read on.
            (
                holder.is_some() != title.is_some(),
                ["title", "secHead"].contains(&&*l.kind) != opens,
                opens && (l.kind == "title") != cover,
                l.kind != "titleOnly" || opens,
                apart,
                l.holders.len(),
            )
        };
        let found = self.layouts.iter().min_by_key(|l| score(l));
        (found.expect("a template has a layout"), false)
    }

    /// The layout that is this part.
    pub(crate) fn at(&self, part: &str) -> Option<&TemplateLayout> {
        self.layouts.iter().find(|l| l.part == part)
    }

    /// What to tell about slides on a layout the template lacks.
    pub(crate) fn lacks(&self, layouts: &[Layout], slides: &[&Slide]) -> Vec<String> {
        let mut told = Vec::new();
        for slide in slides {
            let titled = titled(layouts, slide).map(|(l, _)| l);
            let Some(own) = titled.or_else(|| named(layouts, &slide.layout)) else { continue };
            if let (layout, false) = self.layout(Some(own)) {
                let note = format!(
                    "The template has no layout named \"{}\", so slides on it are on its \"{}\".",
                    own.label, layout.name
                );
                if !told.contains(&note) {
                    told.push(note);
                }
            }
        }
        told
    }

    /// The part of the layout a slide goes on, and the placeholder each of its texts fills, by
    /// element id.
    pub(crate) fn place(
        &self,
        layouts: &[Layout],
        slide: &Slide,
    ) -> (String, HashMap<String, String>) {
        let titled = titled(layouts, slide);
        let own = titled.as_ref().map(|(l, _)| *l).or_else(|| named(layouts, &slide.layout));
        let (layout, same) = self.layout(own);
        if let Some((_, title)) = titled {
            let holder = layout.holders.iter().find(|h| h.takes_text() && h.title);
            let title = title.zip(holder).map(|(id, h)| (id, h.tag.clone()));
            return (layout.part.clone(), title.into_iter().collect());
        }
        let mut free: Vec<&Holder> = layout.holders.iter().filter(|h| h.takes_text()).collect();
        let mut out = HashMap::new();
        for e in slide.elements.iter().filter(|e| matches!(e.body, Body::Text { .. })) {
            let Some(zone) = e.place.zone().and_then(|zone| own?.zone(zone)) else { continue };
            let found = if zone.name == "title" {
                free.iter().position(|h| h.title)
            } else {
                // On a layout of another name, a text would land in a place that means something else.
                let covers = |h: &Holder| {
                    let rect = h.rect.filter(|_| same && !h.title);
                    rect.map_or(0.0, |rect| overlap(&rect, &zone.rect))
                };
                let best =
                    (0..free.len()).max_by(|a, b| covers(free[*a]).total_cmp(&covers(free[*b])));
                best.filter(|i| covers(free[*i]) >= SAME_PLACE)
            };
            if let Some(i) = found {
                out.insert(e.id.clone(), free.remove(i).tag.clone());
            }
        }
        (layout.part.clone(), out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pptx::{SlideOut, write};
    use crate::zip::{Zip, tests::entries};
    use deck_model::layout::{Theme, lay_out, neutral_layouts};
    use serde_json::json;

    fn slide(layout: &str, elements: serde_json::Value) -> Slide {
        serde_json::from_value(json!({"id":"s","layout":layout,"elements":elements})).unwrap()
    }

    fn file(template: Option<&Template>, slides: &[Slide]) -> Vec<u8> {
        let (layouts, theme) = (neutral_layouts(), Theme::neutral());
        let draw = |s| lay_out(s, &layouts, &theme, &|_: &str| Err(String::new()));
        let scenes: Vec<_> = slides.iter().map(draw).collect();
        let outs: Vec<SlideOut> = scenes
            .iter()
            .zip(slides)
            .map(|(scene, slide)| SlideOut {
                scene,
                slide,
                number: None,
                notes: None,
                blocks: None,
                problems: None,
            })
            .collect();
        write("Deck", None, &theme, &layouts, template, &outs, crate::media::none()).unwrap().bytes
    }

    /// A template as a brand team would save it: a slide of its own, a picture on the master, and
    /// layouts with their own names.
    pub(crate) fn brand(change: impl Fn(&str, String) -> String) -> Vec<u8> {
        let mut zip = Zip::new();
        for (name, bytes) in entries(&file(None, &[slide("blank", json!([]))])) {
            let text = String::from_utf8(bytes).unwrap();
            let text = match name.as_str() {
                "ppt/slideMasters/_rels/slideMaster1.xml.rels" => text.replace(
                    "</Relationships>",
                    "<Relationship Id=\"rIdLogo\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/image1.png\"/></Relationships>",
                ),
                _ => text.replace("name=\"Exhibit with rail\"", "name=\"EXHIBIT - with rail\""),
            };
            zip.add(&name, change(&name, text).as_bytes()).unwrap();
        }
        zip.add("ppt/media/image1.png", b"logo").unwrap();
        zip.finish().unwrap()
    }

    #[test]
    fn slides_go_on_the_layouts_of_the_template() {
        let template = Template::read(&brand(|_, text| text)).unwrap();
        let slides = [
            slide(
                "exhibit-rail",
                json!([
                    {"id":"t","zone":"title","type":"text","text":"Claims wait"},
                    {"id":"r","zone":"rail","type":"text","text":"Why"}]),
            ),
            slide("blank", json!([])),
        ];
        let parts = entries(&file(Some(&template), &slides));
        let part = |name: &str| {
            let found = parts.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name}"));
            String::from_utf8(found.1.clone()).unwrap()
        };
        // The picture of the master came along; the template's slide did not.
        assert_eq!(part("ppt/media/image1.png"), "logo");
        assert_eq!(parts.iter().filter(|(n, _)| n.starts_with("ppt/slides/slide")).count(), 2);
        assert!(
            part("[Content_Types].xml")
                .contains("/ppt/media/image1.png\" ContentType=\"image/png\"")
        );
        let at = neutral_layouts().iter().position(|l| l.name == "exhibit-rail").unwrap() + 1;
        let to = format!("/ppt/slideLayouts/slideLayout{at}.xml");
        assert!(part("ppt/slides/_rels/slide1.xml.rels").contains(&to));
        let xml = part("ppt/slides/slide1.xml");
        assert_eq!(xml.matches("<p:ph ").count(), 2, "{xml}");
        assert!(xml.contains("<p:ph type=\"title\"/>") && !xml.contains("<p:bg>"));
        // Every part appears once.
        let names: HashSet<&String> = parts.iter().map(|(n, _)| n).collect();
        assert_eq!(names.len(), parts.len());
    }

    #[test]
    fn a_layout_the_template_lacks_keeps_its_title() {
        let bare = brand(|_, text| text.replace("name=\"EXHIBIT - with rail\"", "name=\"Other\""));
        let template = Template::read(&bare).unwrap();
        let elements = json!([
            {"id":"t","zone":"title","type":"text","text":"Claims wait"},
            {"id":"r","zone":"rail","type":"text","text":"Why"}]);
        let (part, holders) = template.place(&neutral_layouts(), &slide("exhibit-rail", elements));
        // One with its title in the same place, not the divider, which has a title and nothing else.
        let titled = neutral_layouts().iter().position(|l| l.name == "title-only").unwrap() + 1;
        assert_eq!(part, format!("ppt/slideLayouts/slideLayout{titled}.xml"));
        let on = slide("exhibit-rail", json!([]));
        let told = template.lacks(&neutral_layouts(), &[&on, &on, &slide("cover", json!([]))]);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("no layout named \"Exhibit with rail\""), "{told:?}");
        assert_eq!(holders.len(), 1);
        assert_eq!(holders["t"], "<p:ph type=\"title\"/>");
    }

    #[test]
    fn a_template_that_cannot_be_used_says_why() {
        let why = |bytes: &[u8]| Template::read(bytes).err().unwrap();
        assert!(why(b"no").contains("not an Office file"));
        let narrow = brand(|name, text| match name {
            "ppt/presentation.xml" => text.replace("sldSz cx=\"12191695\"", "sldSz cx=\"9144000\""),
            _ => text,
        });
        assert!(why(&narrow).contains("has slides of 10.00 by 7.50 inches"), "{}", why(&narrow));
        let strict = brand(|_, text| {
            text.replace(
                "schemas.openxmlformats.org/presentationml/2006",
                "purl.oclc.org/ooxml/presentationml",
            )
        });
        assert!(why(&strict).contains("not the strict kind"));
        let headless = brand(|name, text| match name {
            "ppt/presentation.xml" => text.replace("sldMasterId ", "gone "),
            _ => text,
        });
        assert!(why(&headless).contains("no slide master"));
    }

    #[test]
    fn slides_of_the_template_stay_behind() {
        let link = "<Relationship Id=\"rIdBack\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"../slides/slide1.xml\"/></Relationships>";
        let linked = brand(|name, text| {
            match name {
            "ppt/slideMasters/_rels/slideMaster1.xml.rels" => {
                let gone = link.replace("rIdBack", "rIdGone").replace("relationships/slide", "relationships/image");
                let text = text.replace("</Relationships>", link);
                text.replace("</Relationships>", &gone.replace("../slides/slide1.xml", "NULL"))
            }
            "ppt/slideMasters/slideMaster1.xml" => text.replacen(
                "name=\"Title\"/>",
                "name=\"Title\"><a:hlinkClick r:id=\"rIdBack\" action=\"ppaction://hlinksldjump\"/></p:cNvPr>",
                1,
            ),
            "ppt/presentation.xml" => text.replace("sldMasterId id=\"2147483648\"", "sldMasterId"),
            _ => text,
        }
        });
        let template = Template::read(&linked).unwrap();
        assert!(!template.base.parts.keys().any(|part| part.starts_with("ppt/slides/")));
        assert!(!template.texts().unwrap().iter().any(|text| text.contains("rIdBack")));
        // A master without a number gets one of its own.
        assert_eq!(template.base.masters[0].1, (1 << 31) + 31);
        for (part, (bytes, _)) in &template.base.parts {
            if !part.ends_with(".png") {
                parse(std::str::from_utf8(bytes).unwrap()).unwrap();
            }
        }
    }

    #[test]
    fn a_part_in_another_encoding_is_looked_at_too() {
        let mut template = Template::read(&brand(|_, text| text)).unwrap();
        let wide: Vec<u8> =
            "\u{feff}<a>/home/sam/logo.png</a>".encode_utf16().flat_map(u16::to_le_bytes).collect();
        template.base.parts.insert("ppt/media/logo.svg".into(), (wide, None));
        assert!(template.texts().unwrap().iter().any(|text| text.contains("/home/sam/")));
        template.base.parts.insert("ppt/media/logo.svg".into(), (vec![1, 0, 2], None));
        assert!(template.texts().is_err());
    }

    #[test]
    fn secrets_are_found_however_they_are_written() {
        let mut template = Template::read(&brand(|_, text| text)).unwrap();
        let mut book = Zip::new();
        book.add("xl/sharedStrings.xml", b"<sst><t>/home/</t><t>sam/plan</t></sst>").unwrap();
        let wide: Vec<u8> = "/home/ana/logo".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for (name, bytes) in [
            ("ppt/embeddings/book.xlsx", book.finish().unwrap()),
            ("ppt/media/logo.emf", wide),
            ("ppt/link.xml", b"<a to=\"https://files.example/?id=4&amp;token=abc\"/>".to_vec()),
        ] {
            template.base.parts.insert(name.into(), (bytes, None));
        }
        let texts = template.texts().unwrap();
        for wanted in ["/home/sam/plan", "/home/ana/logo", "4&token=abc"] {
            assert!(texts.iter().any(|text| text.contains(wanted)), "{wanted}");
        }
        template.pictures(|kind, _| (kind == "emf").then(|| b"plain".to_vec()));
        assert!(!template.texts().unwrap().iter().any(|text| text.contains("/home/ana/logo")));
    }

    #[test]
    fn numbers_footers_and_backgrounds_come_from_the_layout() {
        let running = "<p:sp><p:nvSpPr><p:cNvPr id=\"90\" name=\"N\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"sldNum\" idx=\"12\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>\
<p:sp><p:nvSpPr><p:cNvPr id=\"91\" name=\"F\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"ftr\" idx=\"11\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>Q&amp;A only</a:t></a:r></a:p></p:txBody></p:sp></p:spTree>";
        let dark = "<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"102A43\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>";
        let bytes = brand(|name, text| {
            if !name.starts_with("ppt/slideLayouts/slideLayout") {
                return text;
            }
            let text = text.replace("</p:spTree>", running);
            if text.contains("name=\"Cover\"") { text.replace("<p:spTree>", dark) } else { text }
        });
        let template = Template::read(&bytes).unwrap();
        let title = json!([{"id":"t","zone":"title","type":"text","text":"Claims wait"}]);
        let slides = [slide("cover", title.clone()), slide("exhibit-rail", title)];
        let parts = entries(&file(Some(&template), &slides));
        let part = |n: usize| {
            let name = format!("ppt/slides/slide{n}.xml");
            String::from_utf8(parts.iter().find(|(p, _)| *p == name).unwrap().1.clone()).unwrap()
        };
        // Dark text cannot be read on the dark cover, so that slide keeps its own background.
        assert!(part(1).contains("<p:bg>") && !part(1).contains("sldNum"), "{}", part(1));
        let xml = part(2);
        assert!(!xml.contains("<p:bg>"));
        assert!(xml.contains("type=\"slidenum\"") && xml.contains("<a:t>2</a:t>"), "{xml}");
        assert!(xml.contains("<a:t>Q&amp;A only</a:t>"), "{xml}");
        assert!(xml.contains("anchorCtr=\"0\""));
    }

    #[test]
    fn standard_kinds_are_matched_and_damaged_parts_refused() {
        let standard = |kinds: [(&'static str, &'static str); 4]| {
            brand(move |name, text| {
                let mut text = text;
                if name.starts_with("ppt/slideLayouts/slideLayout") {
                    let at = |label: &str| text.contains(&format!("name=\"{label}\""));
                    let kind = kinds.iter().find(|(label, _)| at(label)).map(|(_, kind)| *kind);
                    let own = format!("<p:sldLayout type=\"{}\" ", kind.unwrap_or("cust"));
                    text = text.replace("<p:sldLayout ", &own);
                    text = text.replace("<p:cSld name=\"", "<p:cSld name=\"Brand ");
                }
                text
            })
        };
        let layouts = neutral_layouts();
        let label = |name: &str| named(&layouts, name).unwrap().label.clone().leak() as &str;
        let kinds = [
            (label("cover"), "title"),
            (label("divider"), "secHead"),
            (label("title-only"), "obj"),
            (label("exhibit"), "titleOnly"),
        ];
        let template = Template::read(&standard(kinds)).unwrap();
        for name in ["cover", "divider", "title-only"] {
            let (part, _) = template.place(&layouts, &slide(name, json!([])));
            let found = &template.at(&part).unwrap().name;
            assert_eq!(*found, format!("Brand {}", label(name)));
        }
        let cut = brand(|name, text| match name {
            "ppt/theme/theme1.xml" => text[..text.len() / 2].to_string(),
            _ => text,
        });
        let why = Template::read(&cut).err().unwrap();
        assert!(why.contains("theme1.xml"), "{why}");
    }

    #[test]
    fn a_label_comes_before_a_name_and_fonts_can_be_standard() {
        let two = brand(|_, text| {
            let text = text.replace("name=\"Cover\"", "name=\"exhibit rail\"");
            text.replace("name=\"EXHIBIT - with rail\"", "name=\"Exhibit with rail\"")
        });
        let mut template = Template::read(&two).unwrap();
        let (part, _) = template.place(&neutral_layouts(), &slide("exhibit-rail", json!([])));
        let at = neutral_layouts().iter().position(|l| l.name == "exhibit-rail").unwrap() + 1;
        assert_eq!(part, format!("ppt/slideLayouts/slideLayout{at}.xml"));
        assert!(
            template.texts().unwrap().iter().any(|text| text.contains("<a:latin typeface=\"Inter"))
        );
        template.in_standard_fonts();
        assert!(
            !template
                .texts()
                .unwrap()
                .iter()
                .any(|text| text.contains("<a:latin typeface=\"Inter"))
        );
    }
}
