//! A slide as its file, `slides/<id>.html`, and back. `docs/SLIDES.md` describes the format.
//!
//! Reading what was written gives the same slide, and writing that gives the same file.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::csv;
use crate::model::*;
use crate::web::css::{Css, Kind, Seen, Sheet};
use crate::web::flow::seen;
use crate::web::house;
use crate::web::html::{self, El, INLINE, Node, TAGS};
use crate::web::style::{self, n};
use crate::web::words;

/// The layout of a slide that arranges itself, which its file does not name.
pub const PAGE: &str = "page";

/// The preset that a name for a shape stands for.
pub fn shape(name: &str) -> String {
    SHAPES.iter().find(|(n, _)| *n == name).map_or(name, |(_, preset)| preset).to_string()
}

/// Pixels in an inch: a slide is 1280 by 720.
pub const PX: f64 = 96.0;

/// The names that shapes also go by.
const SHAPES: [(&str, &str); 4] = [
    ("arrow", "homePlate"),
    ("circle", "ellipse"),
    ("rounded", "roundRect"),
    ("triangle-down", "flowChartMerge"),
];

fn four(r: &Rect) -> String {
    format!("{} {} {} {}", n(r.x * PX), n(r.y * PX), n(r.w * PX), n(r.h * PX))
}

fn rect(text: &str) -> Option<Rect> {
    let all: Vec<f64> = text.split_whitespace().map(inches).collect::<Option<_>>()?;
    let [x, y, w, h] = all[..] else { return None };
    Some(Rect { x, y, w, h })
}

/// Pixels as inches, to a ten-thousandth.
fn inches(px: &str) -> Option<f64> {
    let v: f64 = px.trim_end_matches("px").parse().ok()?;
    v.is_finite().then(|| (v / PX * 1e4).round() / 1e4)
}

// ---------------------------------------------------------------------------------------------
// Writing

/// The file of a slide.
pub fn write(slide: &Slide) -> String {
    let mut out = El::new("section");
    if slide.layout != PAGE {
        out.set("data-layout", slide.layout.clone());
    }
    if let Some(t) = &slide.transition {
        let ms = t.ms.map(|ms| format!(" {ms}")).unwrap_or_default();
        out.set("data-transition", format!("{}{ms}", t.kind));
    }
    looks(&mut out, &slide.class, &slide.style);
    more(&mut out, &slide.extra);
    if let Some(css) = &slide.css {
        let mut style = El::new("style");
        style.kids.push(Node::Text(format!("\n{}\n", css.trim_matches('\n'))));
        out.push(style);
    }
    slide.elements.iter().for_each(|e| out.push(element(e)));
    out.write() + "\n"
}

pub(crate) fn looks(el: &mut El, class: &Option<String>, style: &Extra) {
    if let Some(class) = class {
        el.set("class", class.clone());
    }
    let (css, own) = style::write(style);
    own.into_iter().for_each(|(n, v)| el.set(&n, v));
    if !css.is_empty() {
        el.set("style", css);
    }
}

/// Fields that this version does not know, as one attribute.
fn more(el: &mut El, extra: &Extra) {
    let mut left = extra.clone();
    if let Some(Value::Object(attrs)) = left.shift_remove("attrs") {
        for (name, value) in &attrs {
            el.set(name, value.as_str().unwrap_or_default());
        }
    }
    if !left.is_empty() {
        el.set("data-more", Value::Object(left).to_string());
    }
}

/// The tag an element is written with when it does not say: what people expect of its kind.
fn usual(e: &Element) -> &'static str {
    match &e.body {
        Body::Text { .. } if e.place.zone() == Some("title") => "h1",
        Body::Text { .. } | Body::Placeholder { .. } => "p",
        Body::Shape { .. } | Body::Group { .. } | Body::Box { .. } => "div",
        Body::Icon { .. } => "span",
        Body::Image { .. } => "img",
        Body::Table(_) => "table",
        Body::Chart(_) => "chart",
        Body::Diagram { .. } => "diagram",
        Body::Embed { .. } => "block",
        Body::Connector { .. } => "connector",
        Body::Unknown { .. } => "other",
    }
}

/// The tag an element is written with.
pub fn tag(e: &Element) -> &str {
    let listed = match &e.body {
        Body::Text { text } | Body::Placeholder { text } => words::inside(text).0,
        Body::Shape { text: Some(text), .. } => words::inside(text).0,
        _ => None,
    };
    listed.or(e.tag.as_deref()).unwrap_or(usual(e))
}

/// An element with everything inside it.
pub fn element(e: &Element) -> El {
    dressed(e, &|_, _| ())
}

/// An element with everything inside it, each one changed by `dress` once it is made.
pub fn dressed(e: &Element, dress: &dyn Fn(&Element, &mut El)) -> El {
    let mut el = bare(e, dress);
    dress(e, &mut el);
    el
}

fn bare(e: &Element, dress: &dyn Fn(&Element, &mut El)) -> El {
    if let Body::Unknown { kind, fields, .. } = &e.body
        && let Some(Value::String(source)) = fields.get("html")
        && let Ok(read) = html::keep(source)
        && read.el.tag == *kind
    {
        return read.el;
    }
    let mut el = El::new(e.tag.as_deref().unwrap_or(usual(e)));
    el.set("id", e.id.clone());
    if let Some(name) = &e.name {
        el.set("data-name", name.clone());
    }
    match &e.place {
        Place::Zone { zone, r#box } => {
            el.set("data-zone", zone.clone());
            if let Some(at) = r#box {
                el.set("data-box", four(at));
            }
        }
        Place::Box { r#box } => el.set("data-box", four(r#box)),
        Place::Flow { moved: Some(m) } => {
            let closed = if m.closed { " closed" } else { "" };
            el.set("data-moved", four(&m.at) + closed);
        }
        Place::Flow { moved: None } | Place::Unplaced => {}
    }
    if let Some(step) = e.build {
        el.set("data-step", step.to_string());
    }
    body(e, &mut el, dress);
    looks(&mut el, &e.class, &e.style);
    more(&mut el, &e.extra);
    el
}

/// What is inside an element's tag, and the attributes that say what it is.
fn body(e: &Element, el: &mut El, dress: &dyn Fn(&Element, &mut El)) {
    let some = |el: &mut El, name: &str, value: &Option<String>| {
        if let Some(value) = value {
            el.set(name, value.clone());
        }
    };
    match &e.body {
        Body::Text { text } => {
            if text.is_empty() {
                el.set("data-empty", "");
            }
            fill(el, text);
        }
        Body::Placeholder { text } => {
            el.set("data-waiting", "");
            fill(el, text);
        }
        Body::Shape { shape, text } => {
            el.set("data-shape", shape.clone());
            if let Some(text) = text {
                if text.is_empty() {
                    el.set("data-empty", "");
                }
                fill(el, text);
            }
        }
        Body::Group { children } => {
            el.set("data-group", "");
            children.iter().for_each(|c| el.push(dressed(c, dress)));
        }
        Body::Box { children, shape } => {
            some(el, "data-shape", shape);
            if children.is_empty() && shape.is_some() || lone(e) {
                el.set("data-holds", "");
            }
            children.iter().for_each(|c| el.push(dressed(c, dress)));
        }
        Body::Icon { icon } => el.set("data-icon", icon.clone()),
        Body::Image { src, alt, fit } => {
            el.set("src", src.clone());
            el.set("alt", alt.clone());
            some(el, "data-fit", fit);
        }
        Body::Table(t) => table(t, el),
        Body::Chart(c) => chart(c, el),
        Body::Diagram { module, rows, rev } => {
            if !module.is_empty() {
                el.set("module", module.clone());
            }
            some(el, "rows", rows);
            some(el, "rev", rev);
        }
        Body::Embed { kind, src, view } => {
            el.set("kind", kind.clone());
            el.set("src", src.clone());
            some(el, "view", view);
        }
        Body::Connector { from, to, arrow, from_side, to_side, label } => {
            for (name, end) in [("from", from), ("to", to)] {
                el.set(
                    name,
                    match end {
                        End::Element { element } => element.clone(),
                        End::Point { x, y } => format!("{} {}", n(x * PX), n(y * PX)),
                    },
                );
            }
            for (name, side) in [("from-side", from_side), ("to-side", to_side)] {
                if let Some(side) = side {
                    el.set(name, side.name());
                }
            }
            some(el, "arrow", arrow);
            some(el, "label", label);
        }
        Body::Unknown { kind, fields, .. } => {
            el.set("type", kind.clone());
            el.kids.push(Node::Text(Value::Object(fields.clone()).to_string()));
        }
    }
}

/// Whether a box holds only words that would read as its own.
fn lone(e: &Element) -> bool {
    let inline = |c: &Element| {
        matches!(&c.body, Body::Text { .. } | Body::Box { .. })
            && c.tag.as_deref().is_some_and(|t| INLINE.contains(&t))
    };
    !e.children().is_empty() && e.children().iter().all(inline)
}

fn fill(el: &mut El, text: &str) {
    let (tag, kids) = words::inside(text);
    if let Some(tag) = tag {
        el.tag = tag.into();
    }
    el.kids = kids;
}

fn table(t: &Table, el: &mut El) {
    if let Some(widths) = &t.widths {
        el.set("data-widths", widths.iter().map(|w| n(*w)).collect::<Vec<_>>().join(" "));
    }
    let mut covered: HashSet<(usize, usize)> = HashSet::new();
    let (mut head, mut rest) = (El::new("thead"), El::new("tbody"));
    for (r, row) in t.rows.iter().enumerate() {
        let mut tr = El::new("tr");
        let header = t.header && r == 0;
        if let Some(look) = row.first().and_then(|c| c.look.as_ref()?.row.as_ref()) {
            looks(&mut tr, &look.class, &look.style);
        }
        for (c, cell) in row.iter().enumerate() {
            if covered.contains(&(r, c)) {
                continue;
            }
            let look = cell.look.as_deref();
            let headed = header || look.is_some_and(|l| l.head);
            let mut td = El::new(if headed { "th" } else { "td" });
            if let Some(look) = look {
                let (across, down) = (look.across.unwrap_or(1), look.down.unwrap_or(1));
                for (name, many) in [("colspan", across), ("rowspan", down)] {
                    if many > 1 {
                        td.set(name, many.to_string());
                    }
                }
                for i in 0..usize::from(down.max(1)) {
                    covered.extend((0..usize::from(across.max(1))).map(|j| (r + i, c + j)));
                }
                looks(&mut td, &look.class, &look.style);
            }
            let (_, kids) = cell_words(cell);
            td.kids = kids;
            tr.push(td);
        }
        if header { &mut head } else { &mut rest }.push(tr);
    }
    for part in [head, rest] {
        if !part.kids.is_empty() {
            el.push(part);
        }
    }
}

/// The words of a cell, with a list in it as a list.
pub fn cell_words(text: &str) -> (bool, Vec<Node>) {
    match words::inside(text) {
        (None, kids) => (false, kids),
        (Some("ul"), kids) => {
            (true, vec![Node::El(El { tag: "ul".into(), attrs: Vec::new(), kids })])
        }
        (Some(_), kids) => (true, kids),
    }
}

fn names(list: &[String]) -> String {
    match list.iter().any(|h| h.contains('|') || h.trim() != h || h.is_empty()) {
        true => json!(list).to_string(),
        false => list.join("|"),
    }
}

fn chart(c: &Chart, el: &mut El) {
    // Everything but the rows, each under its own name.
    let mut fields = match serde_json::to_value(c) {
        Ok(Value::Object(map)) => map,
        _ => return,
    };
    fields.shift_remove("data");
    if let Some(kind) = fields.shift_remove("chart") {
        el.set("type", kind.as_str().unwrap_or_default());
    }
    for (key, value) in &fields {
        let name = kebab(key);
        match value {
            Value::Bool(true) if key == "labels" => el.set(&name, ""),
            Value::String(v) => el.set(&name, v.clone()),
            _ if key == "highlight" => el.set(&name, names(&c.highlight)),
            v => el.set(&name, v.to_string()),
        }
    }
    match &c.data {
        ChartData::Csv { csv } => el.set("data", csv.clone()),
        ChartData::Rows { rows } => {
            let lines: Vec<String> = rows
                .iter()
                .map(|r| r.iter().map(csv_cell).collect::<Vec<_>>().join(", "))
                .collect();
            el.kids.push(Node::Text(format!("\n{}\n", lines.join("\n"))));
        }
    }
}

fn kebab(key: &str) -> String {
    let mut out = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn csv_cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => {
            let bare = !s.is_empty()
                && s.trim() == s
                && !s.contains([',', '"', '\n', '\r'])
                && s.parse::<f64>().is_err();
            if bare { s.clone() } else { format!("\"{}\"", s.replace('"', "\"\"")) }
        }
        other => other.to_string(),
    }
}

/// The rows of a chart, as they stand in its tag. A bare number is a number, and one in quotes a word.
fn chart_rows(text: &str) -> Result<Vec<Vec<Value>>, String> {
    // Which cells have quotes is lost once they are read, so a mark goes in front of those.
    let mut marked = String::new();
    let mut start = true;
    let mut quoted = false;
    let mut chars = text.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted => {
                marked.push(c);
                if chars.peek() == Some(&'"') {
                    marked.extend(chars.next());
                } else {
                    quoted = false;
                }
                continue;
            }
            _ if quoted => {}
            '"' if start => {
                quoted = true;
                marked.push('"');
                marked.push('\u{1}');
                start = false;
                continue;
            }
            ' ' | '\t' if start => continue,
            ',' | '\n' => start = true,
            _ => start = false,
        }
        marked.push(c);
    }
    let rows = csv::parse(&marked)?;
    let cell = |v: Value| {
        let Value::String(s) = v else { return v };
        if let Some(word) = s.strip_prefix('\u{1}') {
            return Value::from(word);
        }
        let s = s.trim();
        match s.parse::<f64>() {
            _ if s.is_empty() => Value::Null,
            Ok(_) => serde_json::from_str(s.trim_start_matches('+')).unwrap_or(Value::from(s)),
            Err(_) => Value::from(s),
        }
    };
    Ok(rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect())
}

// ---------------------------------------------------------------------------------------------
// Reading

/// Reads elements, giving an id to each that has none.
struct Reader<'a> {
    sheet: &'a Sheet,
    taken: HashSet<String>,
    next: usize,
    /// What could not be read as it is written.
    notes: Vec<String>,
}

/// Read the file of a slide. What it holds that this version does not know is kept, and named in the
/// second value. `house` is the house style, which says what stands in a line.
pub fn read(id: &str, text: &str, house: &Sheet) -> Result<(Slide, Vec<String>), String> {
    let html::Read { el, strange } = html::keep(text)?;
    if el.tag != "section" {
        return Err(format!("a slide is a <section>, and this is a <{}>", el.tag));
    }
    let (slide, mut notes) = slide(id, &el, house, &HashSet::new());
    let strange = strange.iter().filter(|t| !TAGS.contains(&t.as_str()));
    notes.extend(strange.map(|t| match t.strip_prefix('@') {
        Some(attr) => format!("{attr} is not used in slides; it is kept and never runs"),
        None => format!("<{t}> is not used in slides; it is kept and not drawn"),
    }));
    Ok((slide, notes))
}

/// The largest slide file that is read, in bytes. Its pictures are files of their own.
pub const MOST: usize = 1 << 20;

/// Read the file `slides/<id>.html` from its bytes.
pub fn read_file(id: &str, bytes: &[u8]) -> Result<(Slide, Vec<String>), String> {
    if bytes.len() > MOST {
        return Err(format!("it is larger than {} MB", MOST >> 20));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())?;
    // What stands in a line does not depend on the pack.
    thread_local! {
        static HOUSE: std::rc::Rc<Sheet> = house::sheet(&crate::layout::Theme::neutral());
    }
    HOUSE.with(|house| read(id, &text.replace("\r\n", "\n"), house))
}

/// The slide a `<section>` describes, and what in it could not be read as it is written. New ids keep
/// away from `taken`.
pub fn slide(id: &str, el: &El, house: &Sheet, taken: &HashSet<String>) -> (Slide, Vec<String>) {
    let mut own = String::new();
    for style in el.els().filter(|e| e.tag == "style") {
        for k in &style.kids {
            if let Node::Text(t) = k {
                own.push_str(t.trim_matches('\n').trim_end());
            }
        }
    }
    let sheet = house.with(&own);
    let mut taken = taken.clone();
    taken.extend(el.all().iter().filter_map(|e| e.attr("id").map(str::to_string)));
    let mut reader = Reader { sheet: &sheet, taken, next: 1, notes: sheet.problems() };
    let mut out = Slide::new(id, PAGE, Vec::new());
    out.css = (!own.is_empty()).then_some(own);
    let mut strange = serde_json::Map::new();
    for (name, value) in &el.attrs {
        match name.as_str() {
            "data-layout" => out.layout = value.clone(),
            "data-transition" => {
                let (kind, ms) = value.split_once(' ').unwrap_or((value, ""));
                out.transition = Some(Transition { kind: kind.into(), ms: ms.parse().ok() });
            }
            "class" => out.class = Some(value.clone()),
            "style" => out.style.extend(reader.styles(value)),
            "data-more" => out.extra.extend(object(value)),
            other if other.starts_with("data-") && own_style(other, value, &mut out.style) => {}
            _ => {
                strange.insert(name.clone(), value.clone().into());
            }
        }
    }
    if !strange.is_empty() {
        out.extra.insert("attrs".into(), strange.into());
    }
    let path = [Seen { el, at: 0, of: 1 }];
    let css = sheet.css(&path, &Css::page());
    let mut seen_ids = HashSet::new();
    out.elements = reader.children(&path, &css, true, &mut seen_ids);
    let notes = reader.notes;
    (out, notes)
}

fn object(text: &str) -> Extra {
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => map,
        _ => Extra::new(),
    }
}

/// Take a style that is an attribute of its own.
fn own_style(name: &str, value: &str, style: &mut Extra) -> bool {
    if name == style::ODD {
        // One that cannot be read stays as it is, like any attribute with no meaning here.
        let Ok(Value::Object(styles)) = serde_json::from_str(value) else { return false };
        style.extend(styles);
        return true;
    }
    let Some(key) = name.strip_prefix("data-") else { return false };
    if let Some(key) = key.strip_prefix("style-") {
        let value = serde_json::from_str(value).unwrap_or_else(|_| value.into());
        style.insert(key.into(), value);
        return true;
    }
    let ours = style::OWN.contains(&key);
    if ours {
        style.insert(key.into(), value.into());
    }
    ours
}

/// Whether a node is a tag that stands in a line, by how it is styled.
fn inline(k: &Node, css: Option<&Css>) -> bool {
    match k {
        Node::Text(_) => true,
        Node::El(e) => {
            e.tag == "br"
                || INLINE.contains(&e.tag.as_str())
                    && css.is_none_or(|c| c.kind != Kind::Block)
                    && words::is_line(&e.kids)
        }
    }
}

impl Reader<'_> {
    fn styles(&mut self, text: &str) -> Extra {
        let (style, bad) = style::read(text);
        self.notes.extend(bad);
        style
    }

    fn id(&mut self, el: &El, used: &mut HashSet<String>) -> String {
        if let Some(id) = el.attr("id") {
            if is_plain_id(id) && used.insert(id.to_string()) {
                return id.into();
            }
            self.notes.push(match is_plain_id(id) {
                true => format!("the id “{id}” is used twice"),
                false => format!("“{id}” cannot be an id: letters, digits, - and _"),
            });
        }
        loop {
            let id = format!("e{}", self.next);
            self.next += 1;
            if self.taken.insert(id.clone()) {
                used.insert(id.clone());
                return id;
            }
        }
    }

    /// The elements in one that arranges them.
    fn children(
        &mut self,
        path: &[Seen],
        css: &Css,
        top: bool,
        used: &mut HashSet<String>,
    ) -> Vec<Element> {
        let el = path.last().expect("an element").el;
        let rows = css.arranges();
        let mut out = Vec::new();
        let mut line: Vec<Node> = Vec::new();
        let own: Vec<_> = el
            .kids
            .iter()
            .zip(seen(el))
            .map(|(k, s)| {
                let own: Option<(Vec<Seen>, Css)> = s.map(|s| {
                    let path: Vec<Seen> = path.iter().copied().chain([s]).collect();
                    let css = self.sheet.css(&path, css);
                    (path, css)
                });
                (k, own)
            })
            .collect();
        let end = |me: &mut Self, line: &mut Vec<Node>, out: &mut Vec<Element>, used: &mut _| {
            let kids = std::mem::take(line);
            let blank = |k: &Node| match k {
                Node::Text(t) => t.trim().is_empty(),
                Node::El(e) => e.tag == "br",
            };
            if kids.iter().all(blank) {
                return;
            }
            let text = words::markup(&kids);
            let id = me.id(&El::default(), used);
            let mut e = Element::new(id, Place::Flow { moved: None }, Body::Text { text });
            e.tag = Some(if rows { "span" } else { "div" }.into());
            out.push(e);
        };
        for (k, styled) in own {
            let apart = |e: &El| rows || e.attr("id").is_some() || e.attr("data-icon").is_some();
            match k {
                Node::El(e) if e.tag == "style" && top => {}
                Node::Text(_) => line.push(k.clone()),
                Node::El(e) if inline(k, styled.as_ref().map(|s| &s.1)) && !apart(e) => {
                    line.push(k.clone())
                }
                Node::El(_) => {
                    end(self, &mut line, &mut out, used);
                    let (path, css) = styled.expect("an element has styles");
                    out.push(self.element(&path, &css, used));
                }
            }
        }
        end(self, &mut line, &mut out, used);
        out
    }

    fn element(&mut self, path: &[Seen], css: &Css, used: &mut HashSet<String>) -> Element {
        let el = path.last().expect("an element").el;
        let id = self.id(el, used);
        let mut e =
            Element::new(id, Place::Flow { moved: None }, Body::Icon { icon: String::new() });
        // A table is kept as it is written when it holds what no table here can.
        let own = ["tr", "thead", "tbody", "tfoot", "colgroup", "col"];
        let odd = el.els().find(|k| el.tag == "table" && !own.contains(&k.tag.as_str()));
        if let Some(odd) = odd {
            self.notes.push(format!(
                "the table `{}` holds a <{}>, so it is kept as it is and not drawn; take that out to see the table",
                e.id,
                odd.tag
            ));
        }
        if !TAGS.contains(&el.tag.as_str()) || odd.is_some() {
            let mut kept = el.clone();
            if kept.attr("id").is_none() {
                kept.attrs.insert(0, ("id".into(), e.id.clone()));
            }
            let fields = [("html".to_string(), kept.write().into())].into_iter().collect();
            e.body = Body::Unknown { kind: el.tag.clone(), fields, problem: None };
            e.place = Place::Unplaced;
            return e;
        }
        let known = self.about(el, &mut e);
        e.body = self.body(path, css, &mut e, used);
        if matches!(e.body, Body::Connector { .. }) {
            e.place = Place::Unplaced;
        }
        let taken = body_attrs(&e.body);
        let left: serde_json::Map<String, Value> = known
            .into_iter()
            .filter(|(n, _)| !taken.contains(&n.as_str()))
            .map(|(n, v)| (n, v.into()))
            .collect();
        if !left.is_empty() {
            e.extra.insert("attrs".into(), left.into());
        }
        // The usual tag goes without saying. Lists choose theirs.
        let listed = match &e.body {
            Body::Text { text } | Body::Placeholder { text } => words::inside(text).0,
            Body::Shape { text: Some(text), .. } => words::inside(text).0,
            _ => None,
        };
        if e.tag.is_none() && listed != Some(el.tag.as_str()) && usual(&e) != el.tag {
            e.tag = Some(el.tag.clone());
        }
        e
    }

    /// Read the attributes that every element can have, and give back the others.
    fn about(&mut self, el: &El, e: &mut Element) -> Vec<(String, String)> {
        let mut left = Vec::new();
        let (mut zone, mut at) = (None, None);
        for (name, value) in &el.attrs {
            match name.as_str() {
                "id" => {}
                "data-name" => e.name = Some(value.clone()),
                "class" => e.class = Some(value.clone()),
                "style" => {
                    let style = self.styles(value);
                    e.style.extend(style);
                }
                "data-zone" => zone = Some(value.clone()),
                "data-box" | "data-moved" => {
                    let closed = value.trim_end().ends_with("closed");
                    match rect(value.trim_end().trim_end_matches("closed")) {
                        Some(r) if name == "data-box" => at = Some(r),
                        Some(at) => e.place = Place::Flow { moved: Some(Moved { at, closed }) },
                        None => self.notes.push(format!(
                            "{name} is “x y w h” in pixels of a 1280 by 720 page, not “{value}”"
                        )),
                    }
                }
                "data-step" => e.build = value.parse().ok(),
                "data-more" => e.extra.extend(object(value)),
                other if own_style(other, value, &mut e.style) => {}
                _ => left.push((name.clone(), value.clone())),
            }
        }
        match (zone, at) {
            (Some(zone), r#box) => e.place = Place::Zone { zone, r#box },
            (None, Some(r#box)) => e.place = Place::Box { r#box },
            _ => {}
        }
        left
    }

    fn body(
        &mut self,
        path: &[Seen],
        css: &Css,
        e: &mut Element,
        used: &mut HashSet<String>,
    ) -> Body {
        let el = path.last().expect("an element").el;
        let attr = |name: &str| el.attr(name).map(str::to_string);
        let or_none = |name: &str| attr(name).unwrap_or_default();
        match el.tag.as_str() {
            "img" => {
                return Body::Image {
                    src: or_none("src"),
                    alt: or_none("alt"),
                    fit: attr("data-fit"),
                };
            }
            "diagram" => {
                return Body::Diagram {
                    module: or_none("module"),
                    rows: attr("rows"),
                    rev: attr("rev"),
                };
            }
            "block" => {
                return Body::Embed {
                    kind: or_none("kind"),
                    src: or_none("src"),
                    view: attr("view"),
                };
            }
            "connector" => return self.connector(el, e),
            "chart" => return self.chart(el),
            "table" => return Body::Table(self.table(path, css)),
            "other" => {
                let mut fields = object(&el.text());
                let kind = or_none("type");
                fields.insert("type".into(), kind.clone().into());
                fields.insert("id".into(), "x".into());
                fields.insert("box".into(), json!({ "x": 0, "y": 0, "w": 0, "h": 0 }));
                // The same reading as in a file of the first format, so the reason is there again.
                return match serde_json::from_value::<Element>(Value::Object(fields)) {
                    Ok(e) => e.body,
                    Err(_) => Body::Unknown { kind, fields: Extra::new(), problem: None },
                };
            }
            _ => {}
        }
        if let Some(icon) = attr("data-icon") {
            return Body::Icon { icon };
        }
        if el.attr("data-group").is_some() {
            let children = self.children(path, css, false, used);
            let flowing = |e: &&Element| matches!(e.place, Place::Flow { .. });
            let many = children.iter().filter(flowing).count();
            // Nothing in it says where it goes, so it stands as in any other box.
            if many > 0 && many == children.len() {
                return Body::Box { children, shape: None };
            }
            for e in children.iter().filter(flowing) {
                self.notes.push(format!(
                    "`{}` in the group `{}` has no data-box, so it is not drawn",
                    e.id,
                    attr("id").unwrap_or_default()
                ));
            }
            return Body::Group { children };
        }
        let waiting = el.attr("data-waiting").is_some();
        let shape = attr("data-shape").map(|s| shape(&s));
        let holds = el.attr("data-holds").is_some();
        let text = match el.tag.as_str() {
            "ul" => words::of_list(el),
            _ => words::of_blocks(&el.kids),
        };
        // Words in a row stay one thing when nothing in the row stands beside them.
        let text = text.or_else(|| {
            let own = el.kids.iter().zip(seen(el)).all(|(k, s)| {
                let css = s.map(|s| {
                    let path: Vec<Seen> = path.iter().copied().chain([s]).collect();
                    self.sheet.css(&path, css)
                });
                let apart = matches!(k, Node::El(e) if e.attr("id").is_some()
                    || e.attr("data-icon").is_some());
                inline(k, css.as_ref()) && !apart
            });
            let beside =
                css.arranges() && el.kids.iter().any(|k| matches!(k, Node::El(e) if e.tag != "br"));
            let line = own && !beside && !holds;
            line.then(|| words::markup(&el.kids))
        });
        let empty = el.kids.is_empty()
            && el.attr("data-empty").is_none()
            && !matches!(el.tag.as_str(), "p" | "h1" | "h2" | "h3" | "li");
        match (waiting, shape, text) {
            (true, _, Some(text)) => Body::Placeholder { text },
            (_, Some(shape), Some(text)) if !holds => {
                let some = !text.is_empty() || el.attr("data-empty").is_some();
                Body::Shape { shape, text: some.then_some(text) }
            }
            (_, None, Some(text)) if !empty => Body::Text { text },
            (_, shape, _) => Body::Box { children: self.children(path, css, false, used), shape },
        }
    }

    fn connector(&mut self, el: &El, e: &Element) -> Body {
        let mut end = |name: &str| {
            let value = el.attr(name).unwrap_or_default();
            let mut two = value.split_whitespace().map(inches);
            if let (Some(Some(x)), Some(Some(y)), None) = (two.next(), two.next(), two.next()) {
                return End::Point { x, y };
            }
            if !is_plain_id(value) {
                self.notes.push(format!(
                    "connector `{}` needs `{name}`: the id of an element, or “x y” in pixels",
                    e.id
                ));
            }
            End::Element { element: value.into() }
        };
        let (from, to) = (end("from"), end("to"));
        let mut side = |name: &str| {
            let value = el.attr(name)?;
            let side = Side::named(value);
            if side.is_none() {
                self.notes.push(format!("{name} is top, right, bottom or left, not “{value}”"));
            }
            side
        };
        let (from_side, to_side) = (side("from-side"), side("to-side"));
        let attr = |name: &str| el.attr(name).map(str::to_string);
        Body::Connector { from, to, arrow: attr("arrow"), from_side, to_side, label: attr("label") }
    }

    fn chart(&mut self, el: &El) -> Body {
        let mut fields = serde_json::Map::new();
        for (name, value) in &el.attrs {
            let key = match name.as_str() {
                "type" => "chart".to_string(),
                "data" => {
                    fields.insert("data".into(), json!({ "csv": value }));
                    continue;
                }
                other => camel(other),
            };
            if !Body::fields("chart").contains(&key.as_str()) {
                continue;
            }
            let read = match key.as_str() {
                "labels" => Value::from(value != "false"),
                "highlight" if !value.starts_with('[') => {
                    value.split('|').map(|v| Value::from(v.trim())).collect()
                }
                "highlight" | "targets" | "growth" | "secondScale" => {
                    serde_json::from_str(value).unwrap_or_else(|_| value.clone().into())
                }
                _ => value.clone().into(),
            };
            fields.insert(key, read);
        }
        if !fields.contains_key("data") {
            match chart_rows(&el.text()) {
                Ok(rows) => fields.insert("data".into(), json!({ "rows": rows })),
                Err(e) => {
                    self.notes.push(format!("the rows of a chart: {e}"));
                    fields.insert("data".into(), json!({ "rows": [] }))
                }
            };
        }
        let mut tagged = fields.clone();
        tagged.insert("type".into(), "chart".into());
        serde_json::from_value(Value::Object(tagged)).unwrap_or_else(|e| Body::Unknown {
            kind: "chart".into(),
            fields,
            problem: Some(e.to_string()),
        })
    }

    fn table(&mut self, path: &[Seen], css: &Css) -> Table {
        let el = path.last().expect("a table").el;
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        let mut covered: HashSet<(usize, usize)> = HashSet::new();
        let mut header = false;
        let mut cols: Vec<Option<Value>> = Vec::new();
        let parts = seen(el).into_iter().flatten().flat_map(|s| match s.el.tag.as_str() {
            "tr" => vec![(s.el, false)],
            "thead" | "tbody" => s.el.els().map(|tr| (tr, s.el.tag == "thead")).collect(),
            _ => vec![],
        });
        // The foot stands last, wherever it is written.
        let foot = el.els().filter(|e| e.tag == "tfoot").flat_map(El::els).map(|tr| (tr, false));
        let trs: Vec<(&El, bool)> = parts.chain(foot).collect();
        for col in el.all().into_iter().filter(|e| e.tag == "col") {
            cols.push(self.styles(col.attr("style").unwrap_or("")).get("width").cloned());
        }
        let heads = |tr: &El| tr.els().count() > 0 && tr.els().all(|c| c.tag == "th");
        for (r, (tr, head)) in trs.iter().enumerate() {
            let first = r == 0 && (*head || heads(tr) && trs.len() > 1);
            header |= first;
            let mut row: Vec<Cell> = Vec::new();
            for td in tr.els() {
                while covered.contains(&(r, row.len())) {
                    row.push(Cell::default());
                }
                let mut look = CellLook { head: td.tag == "th" && !first, ..CellLook::default() };
                for (name, value) in &td.attrs {
                    match name.as_str() {
                        "class" => look.class = Some(value.clone()),
                        "style" => look.style.extend(self.styles(value)),
                        "colspan" | "rowspan" => {
                            let many = value.parse::<u16>().ok().filter(|n| (1..=100).contains(n));
                            if many.is_none() {
                                self.notes.push(format!("{name} is 1 to 100, not “{value}”"));
                            }
                            let many = many.filter(|n| *n > 1);
                            if name == "colspan" { look.across = many } else { look.down = many }
                        }
                        other => {
                            if !own_style(other, value, &mut look.style) {
                                self.notes.push(format!("{other} is not used on a cell"));
                            }
                        }
                    }
                }
                let c = row.len();
                let (across, down) = (look.across.unwrap_or(1), look.down.unwrap_or(1));
                for i in 0..usize::from(down) {
                    covered.extend((0..usize::from(across)).map(|j| (r + i, c + j)));
                }
                let text = self.cell(&td.kids);
                let look = (look != CellLook::default()).then(|| Box::new(look));
                row.push(Cell { text, look });
                row.extend((1..across).map(|_| Cell::default()));
            }
            while covered.contains(&(r, row.len())) {
                row.push(Cell::default());
            }
            let mut look = RowLook::default();
            for (name, value) in &tr.attrs {
                match name.as_str() {
                    "class" => look.class = Some(value.clone()),
                    "style" => look.style.extend(self.styles(value)),
                    other => self.notes.push(format!("{other} is not used on a row")),
                }
            }
            if look != RowLook::default()
                && let Some(cell) = row.first_mut()
            {
                cell.look_mut().row = Some(look);
            }
            rows.push(row);
        }
        if let Some(first) = rows.first_mut() {
            for (cell, width) in first.iter_mut().zip(cols) {
                if let Some(width) = width {
                    cell.look_mut().style.entry("width").or_insert(width);
                }
            }
        }
        let widths = el.attr("data-widths").and_then(|w| {
            w.split_whitespace().map(|n| n.parse().ok()).collect::<Option<Vec<f64>>>()
        });
        let _ = css;
        Table { rows, header, widths }
    }

    fn cell(&mut self, kids: &[Node]) -> String {
        if words::is_line(kids) {
            return words::markup(kids);
        }
        if let Some(text) = words::of_blocks(kids) {
            return text;
        }
        let mut lines: Vec<String> = Vec::new();
        for k in kids {
            match k {
                Node::El(p)
                    if ["p", "div"].contains(&p.tag.as_str()) && words::is_line(&p.kids) =>
                {
                    if !p.attrs.is_empty() {
                        self.notes.push(format!(
                            "a cell holds words and marks: write the <{}> in it as a <span>",
                            p.tag
                        ));
                    }
                    lines.push(words::markup(&p.kids));
                }
                k if words::is_line(std::slice::from_ref(k)) => {
                    lines.push(words::markup(std::slice::from_ref(k)))
                }
                k => {
                    let Node::El(e) = k else { continue };
                    self.notes.push(format!(
                        "a cell holds words, marks and lists, not a <{}>; use a grid for that",
                        e.tag
                    ));
                    lines.push(markup_of_text(&e.text()));
                }
            }
        }
        lines.join("\n")
    }
}

fn markup_of_text(text: &str) -> String {
    words::markup(&[Node::Text(text.replace('\n', " "))])
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        match c {
            '-' => up = true,
            c if up => {
                out.push(c.to_ascii_uppercase());
                up = false;
            }
            c => out.push(c),
        }
    }
    out
}

/// The attributes that say what an element is, by its kind.
fn body_attrs(body: &Body) -> &'static [&'static str] {
    match body {
        Body::Text { .. } => &["data-empty"],
        Body::Placeholder { .. } => &["data-waiting"],
        Body::Shape { .. } => &["data-shape", "data-empty"],
        Body::Group { .. } => &["data-group"],
        Body::Box { .. } => &["data-shape", "data-holds", "data-group"],
        Body::Icon { .. } => &["data-icon"],
        Body::Image { .. } => &["src", "alt", "data-fit"],
        Body::Table(_) => &["data-widths"],
        Body::Chart(_) => &[
            "type",
            "data",
            "units",
            "highlight",
            "exhibit",
            "source",
            "labels",
            "sort",
            "targets",
            "growth",
            "second-scale",
            "line-units",
        ],
        Body::Diagram { .. } => &["module", "rows", "rev"],
        Body::Embed { .. } => &["kind", "src", "view"],
        Body::Connector { .. } => &["from", "to", "arrow", "from-side", "to-side", "label"],
        Body::Unknown { .. } => &["type"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn house() -> Sheet {
        Sheet::default().with(".row { display: flex } .grid { display: grid }")
    }

    /// Read a file, and see that writing it and reading that again changes nothing.
    fn round(text: &str) -> (Slide, Vec<String>) {
        let (slide, notes) = read("a", text, &house()).unwrap();
        let out = write(&slide);
        let (again, _) = read("a", &out, &house()).unwrap();
        assert_eq!(again, slide, "{out}");
        assert_eq!(write(&again), out);
        (slide, notes)
    }

    #[test]
    fn a_slide_as_claude_writes_it() {
        let text = r#"<section class="page">
  <style>.kpi { padding: 12px }</style>
  <h1>Costs fell in every region</h1>
  <div class="row">
    <div id="left" class="kpi">
      <p>Run cost</p>
      <p><b>$4.2M</b> a year</p>
    </div>
    <ul>
      <li>One</li>
      <li>Two
        <ul><li>Deeper</li></ul>
      </li>
    </ul>
    <chart type="bar" labels data-name="Regions">
      Region, Cost
      North, 12
      "South, far", 9.5
      "2024", 3
    </chart>
  </div>
  <connector from="left" to="100 200" to-side="top" label="feeds"></connector>
</section>"#;
        let (slide, notes) = round(text);
        assert_eq!(notes, Vec::<String>::new());
        assert_eq!(slide.layout, PAGE);
        assert_eq!(slide.elements.len(), 3);
        assert!(slide.elements[0].is_title());
        let row = &slide.elements[1];
        assert_eq!(row.children().len(), 3);
        assert_eq!(row.children()[0].children().len(), 2);
        assert_eq!(row.children()[1].text(), Some("- One\n- Two\n  - Deeper"));
        let Body::Chart(chart) = &row.children()[2].body else { panic!("{row:?}") };
        assert!(chart.labels);
        let ChartData::Rows { rows } = &chart.data else { panic!() };
        assert_eq!(rows[2][0], "South, far");
        assert_eq!(rows[3], vec![Value::from("2024"), Value::from(3)]);
    }

    #[test]
    fn tables_with_looks() {
        let (slide, notes) = round(
            r#"<section><table class="t">
<thead><tr><th>Item</th><th style="text-align: right">Cost</th><th>x</th></tr></thead>
<tbody>
<tr style="background: var(--pale)"><td rowspan="2">A</td><td colspan="2"><b>9</b></td></tr>
<tr><td>1<br>2</td><td><ul><li>p</li><li>q</li></ul></td></tr>
</tbody></table></section>"#,
        );
        assert_eq!(notes, Vec::<String>::new());
        let Body::Table(t) = &slide.elements[0].body else { panic!() };
        assert!(t.header);
        assert!(t.rows.iter().all(|r| r.len() == 3), "{t:?}");
        assert_eq!(&*t.rows[2][1].text, "1\n2");
        assert_eq!(&*t.rows[2][2].text, "- p\n- q");
    }

    #[test]
    fn unknown_things_are_kept_and_named() {
        let (slide, notes) = round(
            r#"<section data-theme="x"><video src="a.mp4"><source src="b"></video><p data-foo="1" data-styles='{"aB":2,}' onclick="x()">Hi</p></section>"#,
        );
        assert!(notes.iter().any(|n| n.contains("video")), "{notes:?}");
        assert!(matches!(&slide.elements[0].body, Body::Unknown { kind, .. } if kind == "video"));
        assert!(write(&slide).contains("data-foo=\"1\""));
        assert!(write(&slide).contains("aB"), "{}", write(&slide));
    }

    #[test]
    fn moved_placed_and_empty() {
        let (slide, _) = round(
            r#"<section data-layout="two-content" data-transition="fade 300"><h1 data-zone="title">T</h1>
<div data-moved="96 48 192 96 closed" class="row"><span>a</span><span data-icon="check"></span> b</div>
<div data-shape="circle" data-box="96 96 96 96"></div><div class="rule"></div>
<div data-shape="rounded">Words</div><div><p>One</p><div class="row"><b>x</b> y</div></div>
<other type="later">{"a":1}</other></section>"#,
        );
        assert_eq!(slide.transition.as_ref().unwrap().ms, Some(300));
        let Place::Flow { moved: Some(m) } = &slide.elements[1].place else { panic!() };
        assert!(m.closed && m.at.x == 1.0 && m.at.h == 1.0);
        assert_eq!(slide.elements[1].children().len(), 3);
        assert!(
            matches!(&slide.elements[2].body, Body::Shape { shape, text: None } if shape == "ellipse")
        );
        assert!(matches!(&slide.elements[3].body, Body::Box { .. }));
    }
}
