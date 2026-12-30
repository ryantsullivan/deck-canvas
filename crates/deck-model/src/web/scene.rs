//! What a slide that arranges itself draws: boxes with their fills and lines, every line of words
//! where it stands, and tables with looks of their own. In inches and points, as the rest of a scene.

use std::collections::HashMap;

use serde::Serialize;

use crate::fit::LINE_HEIGHT;
use crate::layout::{Color, TextStyle};
use crate::model::{Body, Element, Place, Rect, Slide, Table};
use crate::web::css::{Align, Css, Edge, LineHeight, Sheet};
pub use crate::web::file::PX;
use crate::web::file::{self, PAGE};
use crate::web::flow::{Box2, LEAF, MOVED, Placed, lay_out};
use crate::web::html::{El, Node};
use crate::web::style::{self, n};
use crate::web::text::{BOX, raised};
use crate::web::words;

/// A line around a box or a cell.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stroke {
    pub color: Color,
    /// In points.
    pub weight: f64,
    pub dashed: bool,
}

/// How a box is painted.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Paint {
    pub fill: Option<Color>,
    /// Top, right, bottom, left.
    pub edges: [Option<Stroke>; 4],
    /// How far its corners are rounded, in inches.
    pub radius: f64,
}

impl Paint {
    pub fn is_bare(&self) -> bool {
        self.fill.is_none() && self.edges.iter().all(Option::is_none)
    }

    /// The line all around it, when it is the same on every side.
    pub fn around(&self) -> Option<&Stroke> {
        let first = self.edges[0].as_ref()?;
        self.edges.iter().all(|e| e.as_ref() == Some(first)).then_some(first)
    }
}

/// Words of one look in a line.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bit {
    pub x: f64,
    pub w: f64,
    /// Empty for the room of a box that stands in the line.
    pub text: String,
    pub font: String,
    /// In points.
    pub size: f64,
    pub weight: u16,
    pub italic: bool,
    pub color: Color,
    /// Between the letters, in points.
    pub spacing: f64,
    /// The key of the fact this is the value of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Which of the tags in the words it is in, counted from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub y: f64,
    pub h: f64,
    /// Where the letters stand.
    pub base: f64,
    /// It ends where it does for lack of room, and the next one goes on.
    pub goes_on: bool,
    pub bits: Vec<Bit>,
}

/// Lines that belong together: a paragraph, or an item of a list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Para {
    /// 0 for a plain paragraph, 1 for an item of a list, 2 for one a level in, and so on.
    pub bullet: u8,
    /// Its left side and its width.
    pub x: f64,
    pub w: f64,
    pub align: String,
    pub lines: Vec<Line>,
}

/// A box that stands in a line of words, such as a mark or a number in a circle.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mark {
    pub rect: Rect,
    /// Which of the tags in the words it is, as `Bit::tag` counts them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The colour of its icon.
    pub color: Color,
    pub paint: Paint,
    pub paras: Vec<Para>,
}

/// How the words of a box are set where they say nothing themselves. Sizes are in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Lettering {
    pub font: String,
    pub size: f64,
    pub weight: u16,
    pub italic: bool,
    pub color: Color,
    pub spacing: f64,
    pub raised: bool,
    pub align: String,
    /// The height of a line, in ems.
    pub line: f64,
}

/// Which way a box puts what it holds one after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Order {
    Row,
    Column,
    /// In rows, from left to right in each.
    Grid,
}

/// A box with its words.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Frame {
    pub words: Lettering,
    /// Its outline, when it is not a rectangle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    pub paint: Paint,
    pub paras: Vec<Para>,
    pub marks: Vec<Mark>,
    /// Where its words may stand, inside its padding.
    pub room: Rect,
    /// How it puts in order what it holds, when changing the order moves it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    /// The height its words take.
    pub used: f64,
    /// How far the words are turned, in degrees: 0, 90 or 270. Their lines are then those of a box
    /// around the same middle whose sides changed places.
    #[serde(skip_serializing_if = "is_zero")]
    pub turn: u16,
}

fn is_zero(turn: &u16) -> bool {
    *turn == 0
}

impl Frame {
    /// Every line of words, those of the boxes in its lines too.
    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.paras.iter().chain(self.marks.iter().flat_map(|m| &m.paras)).flat_map(|p| &p.lines)
    }

    /// Whether its words need more room than they have.
    pub fn spills(&self) -> bool {
        let deep = if self.turn == 0 { self.room.h } else { self.room.w };
        self.used > deep + 0.01
    }

    /// A word that a line ends in the middle of, for lack of room.
    pub fn broken(&self) -> Option<String> {
        let last = |l: &Line| l.bits.iter().map(|b| &*b.text).collect::<String>();
        self.paras.iter().chain(self.marks.iter().flat_map(|m| &m.paras)).find_map(|p| {
            p.lines.windows(2).find_map(|w| {
                let (a, b) = (last(&w[0]), last(&w[1]));
                let cut = w[0].goes_on
                    && a.ends_with(char::is_alphanumeric)
                    && b.starts_with(char::is_alphanumeric);
                // Some languages have no spaces between words.
                let spaced = |t: &str| t.chars().next_back().is_some_and(|c| (c as u32) < 0x2E80);
                (cut && spaced(&a)).then(|| {
                    let head = a.rsplit(' ').next().unwrap_or("");
                    format!("{head}{}", b.split(' ').next().unwrap_or(""))
                })
            })
        })
    }

    /// Its words, a paragraph to a line.
    pub fn text(&self) -> String {
        let para = |p: &Para| {
            p.lines.iter().flat_map(|l| &l.bits).map(|b| b.text.as_str()).collect::<String>()
        };
        self.paras.iter().map(para).collect::<Vec<_>>().join("\n")
    }
}

/// A cell of a table that has looks of its own.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GridCell {
    pub row: usize,
    pub column: usize,
    pub down: usize,
    pub across: usize,
    pub head: bool,
    pub rect: Rect,
    #[serde(flatten)]
    pub frame: Frame,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Grid {
    pub columns: Vec<f64>,
    pub rows: Vec<f64>,
    pub cells: Vec<GridCell>,
}

/// Whether the words of a slide's element are set by the rules of the web: it has classes, styles or
/// a tag that only they know, or it holds others.
pub fn styled(e: &Element) -> bool {
    /// The styles that an element in a zone or a box has always had.
    const OLD: [&str; 5] = ["color", "size", "font", "align", "fill"];
    let tagged = |text: &str| {
        text.contains('<')
            && crate::markup::parse(text).iter().flat_map(|p| &p.runs).any(|r| !r.tags.is_empty())
    };
    let own = match &e.body {
        Body::Box { .. } => true,
        Body::Table(t) => t.rows.iter().flatten().any(|c| c.look.is_some() || tagged(c)),
        Body::Text { text } | Body::Shape { text: Some(text), .. } => tagged(text),
        Body::Connector { label, .. } => label.is_some(),
        Body::Group { .. } => return false,
        _ => false,
    };
    let known = |k: &String| OLD.contains(&k.as_str()) || style::OWN.contains(&k.as_str());
    own || e.class.is_some() || e.tag.is_some() || !e.style.keys().all(known)
}

/// Whether an element of a slide stands in rows, columns or grids, or is set by the rules of the web in
/// its box.
pub fn flows(e: &Element) -> bool {
    match &e.place {
        Place::Flow { .. } => true,
        Place::Unplaced => false,
        Place::Box { .. } | Place::Zone { .. } => styled(e),
    }
}

/// Whether the layout is asked about an element: also for the looks of a line on a slide whose sheet
/// says how lines look.
fn asked(e: &Element, slide: &Slide) -> bool {
    let line = matches!(e.body, Body::Connector { .. });
    flows(e) || line && (slide.layout == PAGE || styled(e))
}

/// Where an element with a place of its own stands on the page, and how its words look there.
pub struct Set {
    pub rect: Rect,
    pub style: TextStyle,
}

/// What the layout needs to know from elsewhere.
pub struct Ask<'a> {
    pub sheet: &'a Sheet,
    pub page: (f64, f64),
    /// The box and the look of an element in a zone or a box; `None` when it is drawn nowhere.
    pub set: &'a dyn Fn(&Element) -> Option<Set>,
    /// The size that a picture, a group or a drawing has by itself, in inches.
    pub size: &'a dyn Fn(&Element) -> Option<(f64, f64)>,
}

/// An element as it was laid out.
#[derive(Clone, Debug)]
pub enum Drawn {
    Frame(Box<Frame>),
    Grid(Grid),
    /// Something drawn by others in this box, with this look for its words.
    Leaf(TextStyle),
    /// A line: the weight in points, the colour, the look of its label, and whether it is dashed.
    Line {
        style: TextStyle,
        weight: f64,
        dashed: bool,
    },
}

pub struct Part {
    pub rect: Rect,
    pub drawn: Drawn,
}

/// The parts of a slide by the id of the element, and how the page is painted.
pub struct Laid {
    pub parts: HashMap<String, Part>,
    pub page: Paint,
    pub notes: Vec<String>,
}

fn inch(v: f32) -> f64 {
    (f64::from(v) / PX * 1e4).round() / 1e4
}

fn points(v: f32) -> f64 {
    (f64::from(v) * 0.75 * 1e3).round() / 1e3
}

fn rect(b: &Box2) -> Rect {
    Rect { x: inch(b.x), y: inch(b.y), w: inch(b.w), h: inch(b.h) }
}

fn align(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}

fn stroke(e: &Edge, words: &str) -> Option<Stroke> {
    (e.width > 0.0).then(|| Stroke {
        color: e.color.as_deref().unwrap_or(words).to_string(),
        weight: points(e.width),
        dashed: e.dashed,
    })
}

fn paint(css: &Css, at: &Box2) -> Paint {
    let words = &css.words.color;
    let [t, r, b, l] = &css.edges;
    Paint {
        fill: css.fill.as_deref().map(str::to_string),
        edges: [stroke(t, words), stroke(r, words), stroke(b, words), stroke(l, words)],
        radius: inch(css.radius.min(at.w / 2.0).min(at.h / 2.0)),
    }
}

fn lettering(css: &Css) -> Lettering {
    let t = &css.words;
    Lettering {
        font: t.family.to_string(),
        size: points(t.size),
        weight: t.weight,
        italic: t.italic,
        color: t.color.to_string(),
        spacing: points(t.spacing),
        raised: t.upper,
        align: align(css.align).into(),
        line: match t.line {
            LineHeight::Times(times) => f64::from(times),
            LineHeight::Px(px) => f64::from(px / t.size.max(1.0)),
        },
    }
}

/// Which of the tags in the words of `owner` something at `at` is in: they are counted as the markup
/// writes them, so without those that have a marker of their own.
fn tag_of(list: &[Listed], owner: usize, at: usize) -> Option<usize> {
    let own = |i: usize| list[i].el.is_some_and(words::is_tag);
    let mut at = at;
    while at > owner && !own(at) {
        at = list[at].up;
    }
    (at > owner).then(|| (owner + 1..at).filter(|i| own(*i)).count())
}

/// The look of an element's words, for what draws words by its own rules.
fn look(css: &Css, anchor: Option<&str>) -> TextStyle {
    TextStyle {
        font: css.words.family.to_string(),
        size: points(css.words.size),
        color: css.words.color.to_string(),
        bold: css.words.weight >= 600,
        align: align(css.align).into(),
        anchor: anchor.unwrap_or("top").into(),
    }
}

const ID: &str = "data-el";

/// A slide as the layout takes it: what stands in its rows and columns, and what is set by the rules
/// of the web in a zone or a box.
fn section(slide: &Slide, ask: &Ask) -> El {
    let mut out = El::new("section");
    file::looks(&mut out, &slide.class, &slide.style);
    let dress = |e: &Element, el: &mut El| {
        el.set(ID, e.id.clone());
        if let Some(anchor) = e.style.get("anchor").and_then(|a| a.as_str()) {
            anchored(e, el, anchor);
        }
        let leaf = matches!(
            e.body,
            Body::Chart(_)
                | Body::Diagram { .. }
                | Body::Embed { .. }
                | Body::Image { .. }
                | Body::Group { .. }
        );
        if leaf {
            let (w, h) = (ask.size)(e).unwrap_or_default();
            el.set(LEAF, format!("{} {}", n(w * PX), n(h * PX)));
            el.kids.clear();
        }
        if let Body::Table(Table { widths: Some(widths), .. }) = &e.body {
            let all: f64 = widths.iter().sum();
            let mut group = El::new("colgroup");
            for w in widths {
                let share = n(w / all.max(1e-9) * 100.0);
                group.push(El::new("col").with("style", format!("width:{share}%")));
            }
            el.kids.insert(0, Node::El(group));
        }
    };
    for e in slide.elements.iter().filter(|e| asked(e, slide)) {
        let mut el = file::dressed(e, &dress);
        if matches!(e.place, Place::Flow { .. } | Place::Unplaced) {
            out.push(el);
            continue;
        }
        let Some(Set { rect, style }) = (ask.set)(e) else { continue };
        el.attrs.retain(|(name, _)| name != MOVED);
        if !matches!(e.body, Body::Box { .. }) && !e.style.contains_key("anchor") {
            anchored(e, &mut el, &style.anchor);
        }
        // What the zone says of words comes from a box around it, so that the element's own
        // classes and styles go over it.
        let own = el.attr("style").unwrap_or("").to_string();
        el.set("style", format!("flex:1 1 0;min-height:0;margin:0;{own}"));
        let px = |v: f64| n(v * PX);
        let mut around = El::new("div").with(
            "style",
            format!(
                "position:absolute;display:flex;flex-direction:column;left:{}px;top:{}px;width:{}px;\
height:{}px;font-family:{};font-size:{}pt;font-weight:{};color:{};text-align:{};line-height:{LINE_HEIGHT}",
                px(rect.x),
                px(rect.y),
                px(rect.w),
                px(rect.h),
                style.font,
                n(style.size),
                if style.bold { 600 } else { 400 },
                style.color,
                style.align,
            ),
        );
        around.push(el);
        out.push(around);
    }
    out
}

/// Set the words of an element at the middle or the bottom of it.
fn anchored(e: &Element, el: &mut El, anchor: &str) {
    let to = match anchor {
        "middle" => "center",
        "bottom" => "flex-end",
        _ => return,
    };
    let words = matches!(e.body, Body::Text { .. } | Body::Shape { .. } | Body::Placeholder { .. });
    if !words {
        return;
    }
    // Its lines stay one text, in a box of its own.
    let mut inner = El::new(if el.tag == "ul" { "ul" } else { "div" });
    if el.tag == "ul" {
        el.tag = "div".into();
    }
    inner.kids = std::mem::take(&mut el.kids);
    el.push(inner);
    let own = el.attr("style").unwrap_or("").to_string();
    let set = format!("display:flex;flex-direction:column;justify-content:{to};{own}");
    el.set("style", set);
}

/// What the numbers of the layout stand for.
struct Listed<'a> {
    el: Option<&'a El>,
    /// The number of the element of the slide it belongs to.
    owner: usize,
    /// The number of what it is in.
    up: usize,
}

fn listed(section: &El) -> Vec<Listed<'_>> {
    fn walk<'a>(el: &'a El, me: usize, owner: usize, out: &mut Vec<Listed<'a>>) {
        for k in &el.kids {
            let number = out.len();
            match k {
                Node::Text(_) => out.push(Listed { el: None, owner, up: me }),
                Node::El(e) => {
                    let own = if e.attr(ID).is_some() { number } else { owner };
                    out.push(Listed { el: Some(e), owner: own, up: me });
                    walk(e, number, own, out);
                }
            }
        }
    }
    let mut out = vec![Listed { el: Some(section), owner: 0, up: 0 }];
    walk(section, 0, 0, &mut out);
    out
}

/// Lay out what stands in rows, columns and grids on a slide.
pub fn lay(slide: &Slide, ask: &Ask) -> Result<Laid, String> {
    let section = section(slide, ask);
    let own = slide.css.as_ref().map(|css| ask.sheet.with(css));
    let sheet = own.as_ref().unwrap_or(ask.sheet);
    // The house's own sheet is kept between slides, and what one of them had wrong is not another's.
    sheet.start_over();
    let (w, h) = ask.page;
    let placed = lay_out(&section, sheet, ((w * PX) as f32, (h * PX) as f32))?;
    let list = listed(&section);
    let mut by: HashMap<usize, Vec<&Placed>> = HashMap::new();
    for p in &placed {
        by.entry(list[p.el.unwrap_or(p.within)].owner).or_default().push(p);
    }
    // The elements that each element holds.
    let mut held: HashMap<usize, Vec<&Placed>> = HashMap::new();
    for p in &placed {
        let own = p.el.filter(|n| list[*n].el.is_some_and(|e| e.attr(ID).is_some()));
        if let Some(number) = own {
            held.entry(list[list[number].up].owner).or_default().push(p);
        }
    }
    let mut parts = HashMap::new();
    let mut page = Paint::default();
    if let Some(me) = placed.first().filter(|p| p.el == Some(0)) {
        page = paint(&me.css, &me.at);
    }
    for (number, own) in by {
        let Some(el) = list[number].el else { continue };
        let Some(id) = el.attr(ID) else { continue };
        let me = own[0];
        let drawn = match el.tag.as_str() {
            _ if el.attr(LEAF).is_some() => Drawn::Leaf(look(&me.css, el.attr("data-anchor"))),
            "table" => Drawn::Grid(grid(&own, &list)),
            _ if el.attr("data-icon").is_some() => {
                Drawn::Leaf(look(&me.css, el.attr("data-anchor").or(Some("middle"))))
            }
            _ => {
                let mut out = frame(&own, &list, number);
                if let Some(kids) = held.get(&number) {
                    out.order = order(me, kids);
                }
                Drawn::Frame(Box::new(out))
            }
        };
        parts.insert(id.to_string(), Part { rect: rect(&me.at), drawn });
    }
    lines(&section, sheet, &mut parts);
    Ok(Laid { parts, page, notes: sheet.problems() })
}

/// The looks of the lines that join others, which take no room and so are not laid out.
fn lines(section: &El, sheet: &Sheet, parts: &mut HashMap<String, Part>) {
    use crate::web::css::Seen;
    use crate::web::flow::seen;
    fn walk(path: &[Seen], css: &Css, sheet: &Sheet, parts: &mut HashMap<String, Part>) {
        for s in seen(path.last().expect("one").el).into_iter().flatten() {
            let line = s.el.tag == "connector";
            if !line && !s.el.all().iter().any(|e| e.tag == "connector") {
                continue;
            }
            let own: Vec<Seen> = path.iter().copied().chain([s]).collect();
            let css = sheet.css(&own, css);
            if !line {
                walk(&own, &css, sheet, parts);
            } else if let Some(id) = s.el.attr(ID) {
                let zero = Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
                let drawn = Drawn::Line {
                    style: look(&css, None),
                    weight: points(css.stroke),
                    dashed: css.dashed,
                };
                parts.insert(id.to_string(), Part { rect: zero, drawn });
            }
        }
    }
    let path = [Seen { el: section, at: 0, of: 1 }];
    walk(&path, &sheet.css(&path, &Css::page()), sheet, parts);
}

/// How thick a mark that is a bar is, in inches.
const DASH: f64 = 0.03;

/// How deep in lists something stands, up to its owner.
fn depth(list: &[Listed], mut at: usize, owner: usize) -> u8 {
    let mut out = 0;
    loop {
        if list[at].el.is_some_and(|e| e.tag == "ul") {
            out += 1;
        }
        if at == owner || at == 0 {
            return out;
        }
        at = list[at].up;
    }
}

fn frame(own: &[&Placed], list: &[Listed], owner: usize) -> Frame {
    let me = own[0];
    let el = list[owner].el;
    let mut out = Frame {
        preset: preset(el, &me.css),
        paint: paint(&me.css, &me.at),
        words: lettering(&me.css),
        ..Frame::default()
    };
    fill(&mut out, own, list, owner);
    out
}

/// The way a box puts its boxes one after another; none where one of them says itself where it goes.
fn order(me: &Placed, kids: &[&Placed]) -> Option<Order> {
    use taffy::style::{Display, FlexDirection, GridPlacement};
    let place = &me.css.place;
    let set = |p: &&&Placed| {
        let own = &p.css.place;
        [&own.grid_row, &own.grid_column].iter().any(|l| {
            !matches!(l.start, GridPlacement::Auto | GridPlacement::Span(_))
                || !matches!(l.end, GridPlacement::Auto | GridPlacement::Span(_))
        })
    };
    match place.display {
        Display::Flex => match place.flex_direction {
            FlexDirection::Row => Some(Order::Row),
            FlexDirection::Column => Some(Order::Column),
            _ => None,
        },
        Display::Grid if kids.iter().any(|k| set(&k)) => None,
        Display::Grid => Some(Order::Grid),
        Display::Block => Some(Order::Column),
        _ => None,
    }
}

fn preset(el: Option<&El>, css: &Css) -> Option<String> {
    let own = el.and_then(|e| e.attr("data-shape")).map(file::shape);
    own.or_else(|| css.round.then(|| "ellipse".to_string()))
}

/// Put the words of some boxes, the first of which holds the others, into a frame.
fn fill(out: &mut Frame, own: &[&Placed], list: &[Listed], owner: usize) {
    let me = own[0];
    let pad = |i: usize| {
        let p = me.css.place.padding;
        let side = [p.top, p.right, p.bottom, p.left][i];
        let px = match side.expand() {
            taffy::style::ExpandedLengthPercentage::Length(px) => px,
            taffy::style::ExpandedLengthPercentage::Percent(_) => 0.0,
        };
        px + me.css.edges[i].width
    };
    let mut room = Box2 {
        x: me.at.x + pad(3),
        y: me.at.y + pad(0),
        w: (me.at.w - pad(1) - pad(3)).max(0.0),
        h: (me.at.h - pad(0) - pad(2)).max(0.0),
    };
    let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    for (i, p) in own.iter().enumerate() {
        let number = p.el.unwrap_or(p.within);
        let el = p.el.and_then(|n| list[n].el);
        if p.inline {
            let icon = el.and_then(|e| e.attr("data-icon")).map(str::to_string);
            let paint = paint(&p.css, &p.at);
            let paras = para(p, list, owner, 0).into_iter().collect::<Vec<_>>();
            if icon.is_some() || !paint.is_bare() || !paras.is_empty() {
                let mut at = rect(&p.at);
                let mut preset = preset(el, &p.css);
                // A bar across the middle, which says that nothing changed.
                if preset.as_deref() == Some("dash") {
                    at = Rect { y: at.y + (at.h - DASH) / 2.0, h: DASH, ..at };
                    preset = None;
                }
                out.marks.push(Mark {
                    rect: at,
                    tag: tag_of(list, owner, number),
                    preset,
                    icon,
                    color: p.css.words.color.to_string(),
                    paint,
                    paras,
                });
            }
            continue;
        }
        if let Some(w) = &p.words {
            if i == 0 {
                room = w.room;
                out.turn = w.turn;
            }
            let first = w.lines.first().map_or(0.0, |l| l.top);
            let last = w.lines.last().map_or(0.0, |l| l.top + l.height);
            top = top.min(p.at.y + w.top + first);
            bottom = bottom.max(p.at.y + w.top + last);
            let bullet = match el.is_some_and(|e| e.tag == "li")
                || list[number].el.is_some_and(|e| e.tag == "li") && p.el.is_none()
            {
                true => depth(list, number, owner),
                false => 0,
            };
            out.paras.extend(para(p, list, owner, bullet));
        } else if i > 0 && !paint(&p.css, &p.at).is_bare() {
            // A box with a fill inside words that are one element, such as a cell with a card in it.
            out.marks.push(Mark {
                rect: rect(&p.at),
                tag: None,
                preset: preset(el, &p.css),
                icon: None,
                color: p.css.words.color.to_string(),
                paint: paint(&p.css, &p.at),
                paras: Vec::new(),
            });
        }
    }
    out.room = rect(&room);
    out.used = if bottom > top { inch(bottom - top) } else { 0.0 };
}

/// The words of one box, as a paragraph. A break in it starts a new one for PowerPoint, and here goes
/// on with a line that says so.
fn para(p: &Placed, list: &[Listed], owner: usize, bullet: u8) -> Option<Para> {
    let w = p.words.as_ref()?;
    let (left, top) = match w.turn {
        0 => (p.at.x + w.left, p.at.y + w.top),
        // Its lines are those of a box around the same middle whose sides changed places.
        _ => (w.room.x + (w.room.w - w.room.h) / 2.0, w.room.y + (w.room.h - w.room.w) / 2.0),
    };
    let text = &w.para.text;
    if text.is_empty() {
        return None;
    }
    let lines = w
        .lines
        .iter()
        .map(|l| Line {
            y: inch(top + l.top),
            h: inch(l.height),
            base: inch(top + l.base),
            goes_on: !text[l.at.clone()].ends_with('\n') && l.at.end < text.len(),
            bits: l
                .bits
                .iter()
                .filter_map(|b| {
                    let run = &w.para.runs[b.run];
                    let words = text[b.at.clone()].trim_end_matches('\n');
                    if words.is_empty() {
                        return None;
                    }
                    let t = &run.set;
                    let words = match () {
                        () if words.starts_with(BOX) => String::new(),
                        () if t.upper => raised(words),
                        () => words.to_string(),
                    };
                    let around = |name: &str| {
                        let mut at = run.from?;
                        loop {
                            if let Some(v) = list[at].el.and_then(|e| e.attr(name)) {
                                return Some(v.to_string());
                            }
                            if at == 0 || list[at].el.is_some_and(|e| e.attr(ID).is_some()) {
                                return None;
                            }
                            at = list[at].up;
                        }
                    };
                    Some(Bit {
                        x: inch(left + b.x),
                        w: inch(b.w),
                        text: words,
                        font: t.family.to_string(),
                        size: points(t.size),
                        weight: t.weight,
                        italic: t.italic,
                        color: t.color.to_string(),
                        spacing: points(t.spacing),
                        tag: run.from.and_then(|at| tag_of(list, owner, at)),
                        fact: around("data-fact"),
                        href: around("href"),
                    })
                })
                .collect(),
        })
        .collect();
    let width = if w.turn == 0 { w.room.w } else { w.room.h };
    Some(Para { bullet, x: inch(left), w: inch(width), align: align(w.para.align).into(), lines })
}

fn grid(own: &[&Placed], list: &[Listed]) -> Grid {
    let cell_of = |mut at: usize| loop {
        match list[at].el {
            Some(e) if e.tag == "td" || e.tag == "th" => return Some(at),
            _ if at == 0 || list[at].el.is_some_and(|e| e.tag == "table") => return None,
            _ => at = list[at].up,
        }
    };
    let mut order: Vec<usize> = Vec::new();
    let mut by: HashMap<usize, Vec<&Placed>> = HashMap::new();
    let mut rows: Vec<(usize, &Placed)> = Vec::new();
    let mut rules = Vec::new();
    for p in own {
        rules.extend(&p.rules);
        let Some(number) = p.el.or(Some(p.within)) else { continue };
        if let Some(cell) = cell_of(number) {
            if !by.contains_key(&cell) {
                order.push(cell);
            }
            by.entry(cell).or_default().push(p);
        } else if list[number].el.is_some_and(|e| e.tag == "tr") && p.el.is_some() {
            rows.push((number, p));
        }
    }
    let near = |a: f32, b: f32| (a - b).abs() < 0.3;
    // Where columns and rows begin: the sides of all cells.
    let mut xs: Vec<f32> = Vec::new();
    for p in by.values().map(|v| v[0]) {
        for x in [p.at.x, p.at.x + p.at.w] {
            if !xs.iter().any(|have| near(*have, x)) {
                xs.push(x);
            }
        }
    }
    xs.sort_by(f32::total_cmp);
    let mut ys: Vec<f32> = rows.iter().map(|(_, p)| p.at.y).collect();
    ys.extend(rows.last().map(|(_, p)| p.at.y + p.at.h));
    let at = |all: &[f32], v: f32| {
        (0..all.len())
            .min_by(|a, b| (all[*a] - v).abs().total_cmp(&(all[*b] - v).abs()))
            .unwrap_or(0)
    };
    let mut cells = Vec::new();
    for number in order {
        let parts = &by[&number];
        let me = parts[0];
        let el = list[number].el;
        let mut frame =
            Frame { paint: paint(&me.css, &me.at), words: lettering(&me.css), ..Frame::default() };
        fill(&mut frame, parts, list, number);
        let (row, column) = (at(&ys, me.at.y), at(&xs, me.at.x));
        let row_fill = rows.iter().find(|(n, _)| *n == list[number].up).map(|(_, p)| &p.css.fill);
        if frame.paint.fill.is_none() {
            frame.paint.fill = row_fill.and_then(|f| f.as_deref()).map(str::to_string);
        }
        let (l, t, r, b) = (me.at.x, me.at.y, me.at.x + me.at.w, me.at.y + me.at.h);
        for rule in &rules {
            let ((x0, y0), (x1, y1)) = (rule.from, rule.to);
            let words = &own[0].css.words.color;
            let level = near(y0, y1) && x0 <= l + 0.3 && x1 >= r - 0.3;
            let upright = near(x0, x1) && y0 <= t + 0.3 && y1 >= b - 0.3;
            for (side, on) in [
                (0, level && near(y0, t)),
                (1, upright && near(x0, r)),
                (2, level && near(y0, b)),
                (3, upright && near(x0, l)),
            ] {
                if on {
                    frame.paint.edges[side] = stroke(&rule.edge, words);
                }
            }
        }
        cells.push(GridCell {
            row,
            column,
            down: at(&ys, b).saturating_sub(row).max(1),
            across: at(&xs, r).saturating_sub(column).max(1),
            head: el.is_some_and(|e| e.tag == "th"),
            rect: rect(&me.at),
            frame,
        });
    }
    let gaps = |all: &[f32]| all.windows(2).map(|w| inch(w[1] - w[0])).collect::<Vec<_>>();
    Grid { columns: gaps(&xs), rows: gaps(&ys), cells }
}
