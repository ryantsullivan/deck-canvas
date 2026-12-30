//! The styles a slide may use, and what they come to for one element. Names, defaults and inheritance
//! are those of CSS. What is not on the list is left out and named, so one bad style never hides a slide.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use taffy::prelude::*;
use taffy::style::{GridTemplateTracks, Position};

use crate::web::html::El;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Times(f32),
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
}

/// How words are set. All of it is handed down to what is inside.
#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    pub family: Rc<str>,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub color: Rc<str>,
    pub spacing: f32,
    pub upper: bool,
    pub line: LineHeight,
}

impl Type {
    pub fn line_px(&self) -> f32 {
        match self.line {
            LineHeight::Times(n) => n * self.size,
            LineHeight::Px(n) => n,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    pub width: f32,
    /// `None` is the colour of the words.
    pub color: Option<Rc<str>>,
    pub dashed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Block,
    Inline,
    InlineBlock,
}

#[derive(Clone, Debug)]
pub struct Css {
    pub kind: Kind,
    pub words: Type,
    pub align: Align,
    pub nowrap: bool,
    pub valign: VAlign,
    /// Place and size, for the layout library.
    pub place: Style,
    pub fill: Option<Rc<str>>,
    /// Top, right, bottom, left.
    pub edges: [Edge; 4],
    pub radius: f32,
    pub round: bool,
    pub fixed_table: bool,
    pub collapse: bool,
    pub stroke: f32,
    pub dashed: bool,
    /// How far its words are turned, in degrees: 0, 90 or 270.
    pub turn: u16,
    vars: Rc<HashMap<String, String>>,
}

impl Css {
    /// The values the page itself starts from.
    pub fn page() -> Self {
        Self {
            kind: Kind::Block,
            words: Type {
                family: "Inter".into(),
                size: 16.0,
                weight: 400,
                italic: false,
                color: "#1b1f24".into(),
                spacing: 0.0,
                upper: false,
                line: LineHeight::Times(1.3),
            },
            align: Align::Left,
            nowrap: false,
            valign: VAlign::Baseline,
            place: block(),
            fill: None,
            edges: Default::default(),
            radius: 0.0,
            round: false,
            fixed_table: false,
            collapse: true,
            stroke: 1.5,
            dashed: false,
            turn: 0,
            vars: Rc::default(),
        }
    }

    /// Whether it sets what it holds in rows, columns or a grid.
    pub fn arranges(&self) -> bool {
        matches!(self.place.display, Display::Flex | Display::Grid)
    }

    /// What an element inside this one starts from.
    pub fn inside(&self) -> Self {
        Self {
            words: self.words.clone(),
            align: self.align,
            nowrap: self.nowrap,
            turn: self.turn,
            vars: self.vars.clone(),
            ..Self::page()
        }
    }
}

fn block() -> Style {
    Style { display: Display::Block, ..Style::default() }
}

#[derive(Clone)]
struct Rule {
    /// The last one is the element itself; `true` marks one that has to be the parent of the next.
    parts: Rc<Vec<(Simple, bool)>>,
    weight: (usize, usize),
    set: Rc<Vec<(String, String)>>,
}

#[derive(Default)]
struct Simple {
    tag: Option<String>,
    classes: Vec<String>,
    /// `:first-child`, `:last-child` or `:nth-child(n)`.
    nth: Option<Nth>,
}

#[derive(Clone, Copy)]
enum Nth {
    At(usize),
    Last,
    Even,
    Odd,
    NotLast,
}

/// An element with its place among its siblings, for a rule to look at.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub el: &'a El,
    pub at: usize,
    pub of: usize,
}

impl Simple {
    fn is(&self, s: &Seen) -> bool {
        self.tag.as_ref().is_none_or(|t| *t == s.el.tag)
            && self.classes.iter().all(|c| {
                s.el.attr("class").is_some_and(|own| own.split_whitespace().any(|o| o == c))
            })
            && match self.nth {
                None => true,
                Some(Nth::At(n)) => s.at + 1 == n,
                Some(Nth::Last) => s.at + 1 == s.of,
                Some(Nth::NotLast) => s.at + 1 != s.of,
                Some(Nth::Even) => s.at % 2 == 1,
                Some(Nth::Odd) => s.at.is_multiple_of(2),
            }
    }
}

/// Style rules, the house's first and then the slide's own.
#[derive(Clone, Default)]
pub struct Sheet {
    rules: Vec<Rule>,
    /// What could not be read or used, each once.
    problems: RefCell<Vec<String>>,
    /// Whether a slide's own rules are in it.
    own: bool,
}

impl Sheet {
    /// This sheet with more rules after its own.
    pub fn with(&self, text: &str) -> Self {
        let mut out = Self { rules: self.rules.clone(), problems: RefCell::default(), own: true };
        if let Err(e) = out.read(text) {
            out.problem(e);
        }
        out
    }

    fn problem(&self, text: String) {
        let mut all = self.problems.borrow_mut();
        if !all.contains(&text) {
            all.push(text);
        }
    }

    /// The classes that its rules name.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.rules
            .iter()
            .flat_map(|r| r.parts.iter())
            .flat_map(|(s, _)| s.classes.iter())
            .map(String::as_str)
    }

    /// This sheet, for the slides that have no rules of their own.
    pub fn shared(self) -> Self {
        Self { own: false, ..self }
    }

    /// Forget the problems met in use. Only the shared sheet, which has none of its own, would
    /// carry them from one slide to the next.
    pub fn start_over(&self) {
        if !self.own {
            self.problems.borrow_mut().clear();
        }
    }

    pub fn problems(&self) -> Vec<String> {
        self.problems.borrow().clone()
    }

    fn read(&mut self, text: &str) -> Result<(), String> {
        let mut plain = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("/*") {
            plain.push_str(&rest[..at]);
            rest = rest[at..].find("*/").map_or("", |end| &rest[at + end + 2..]);
        }
        plain.push_str(rest);
        let mut rest = plain.as_str();
        while let Some(at) = rest.find('{') {
            let end = rest[at..].find('}').ok_or("a style rule does not end")? + at;
            let names = rest[..at].trim();
            if names.starts_with('@') {
                return Err(format!(
                    "{} is not used in slides, which have one size and load nothing",
                    names.split_whitespace().next().unwrap_or("@")
                ));
            }
            let (set, bad) = declarations(&rest[at + 1..end]);
            bad.into_iter().for_each(|b| self.problem(b));
            let set = Rc::new(set);
            for name in names.split(',') {
                match rule(name.trim(), set.clone()) {
                    Ok(rule) => self.rules.push(rule),
                    Err(e) => self.problem(e),
                }
            }
            rest = &rest[end + 1..];
        }
        match rest.trim() {
            "" => Ok(()),
            left => Err(format!("“{left}” in the styles is not a rule")),
        }
    }

    /// The styles of the last element of `path`, which starts at the slide.
    pub fn css(&self, path: &[Seen], from: &Css) -> Css {
        let me = path.last().expect("an element");
        let mut hits: Vec<(&Rule, usize)> = self
            .rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.fits(path))
            .map(|(i, r)| (r, i))
            .collect();
        hits.sort_by_key(|(r, i)| (r.weight, *i));
        let (own, bad) = declarations(me.el.attr("style").unwrap_or(""));
        bad.into_iter().for_each(|b| self.problem(b));
        let all: Vec<&(String, String)> =
            hits.iter().flat_map(|(r, _)| r.set.iter()).chain(own.iter()).collect();
        let mut css = from.inside();
        starts(&mut css, me.el);
        if all.iter().any(|(n, _)| n.starts_with("--")) {
            let vars = Rc::make_mut(&mut css.vars);
            for (n, v) in all.iter().filter(|(n, _)| n.starts_with("--")) {
                vars.insert(n.clone(), v.clone());
            }
        }
        // Sizes in em look at the element's own font size, so that one comes first.
        for first in [true, false] {
            for (n, v) in all.iter().filter(|(n, _)| (n == "font-size") == first) {
                if n.starts_with("--") {
                    continue;
                }
                let done = filled(v, &css.vars).map_err(Some).and_then(|v| {
                    set(&mut css, from, n, &v)
                        .map_err(|e| e.or_else(|| Some(format!("`{n}: {v}` cannot be used here"))))
                });
                if let Err(Some(why)) = done {
                    self.problem(why);
                }
            }
        }
        if css.kind == Kind::Block && css.place.position == Position::Absolute {
            css.place.item_is_table = false;
        }
        css
    }
}

impl Rule {
    fn fits(&self, path: &[Seen]) -> bool {
        let (last, above) = self.parts.split_last().expect("a name");
        let (own, path) = path.split_last().expect("an element");
        if !last.0.is(own) {
            return false;
        }
        if above.is_empty() {
            return true;
        }
        // Going down to the element once: a bit for each part that an element so far answers to, with
        // those before it above, and the same for the last element alone. Trying every way instead
        // takes for ever on a deep page.
        let (mut any, mut here) = (0_u64, 0_u64);
        for e in path {
            let mut now = 0;
            for (k, (one, _)) in above.iter().enumerate() {
                let before = |bits: u64| k == 0 || bits & (1 << (k - 1)) != 0;
                let led = if k > 0 && above[k - 1].1 { before(here) } else { before(any) };
                if led && one.is(e) {
                    now |= 1 << k;
                }
            }
            any |= now;
            here = now;
        }
        let k = above.len() - 1;
        (if above[k].1 { here } else { any }) & (1 << k) != 0
    }
}

/// The most tags and classes one below the other in the name of a rule.
const MOST_PARTS: usize = 32;

fn rule(name: &str, set: Rc<Vec<(String, String)>>) -> Result<Rule, String> {
    let bad = || format!("the style rule for “{name}” is left out: rules name tags and classes");
    let mut parts: Vec<(Simple, bool)> = Vec::new();
    let spaced = name.replace('>', " > ");
    for word in spaced.split_whitespace() {
        if word == ">" {
            parts.last_mut().ok_or_else(bad)?.1 = true;
            continue;
        }
        let (word, nth) = match word.split_once(':') {
            None => (word, None),
            Some((w, "first-child")) => (w, Some(Nth::At(1))),
            Some((w, "last-child")) => (w, Some(Nth::Last)),
            Some((w, "not(:last-child)")) => (w, Some(Nth::NotLast)),
            Some((_, "root")) => ("section", None),
            Some((w, n)) => {
                let n = n.strip_prefix("nth-child(").and_then(|n| n.strip_suffix(')'));
                (
                    w,
                    Some(match n.ok_or_else(bad)? {
                        "even" | "2n" => Nth::Even,
                        "odd" | "2n+1" => Nth::Odd,
                        n => Nth::At(n.parse().map_err(|_| bad())?),
                    }),
                )
            }
        };
        let mut words = word.split('.');
        let tag = words.next().filter(|t| !t.is_empty() && *t != "*").map(str::to_string);
        let classes: Vec<String> = words.map(str::to_string).collect();
        let plain = |s: &String| {
            !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        };
        if !tag.iter().chain(&classes).all(plain) {
            return Err(bad());
        }
        parts.push((Simple { tag, classes, nth }, false));
    }
    if parts.is_empty() || parts.len() > MOST_PARTS {
        return Err(bad());
    }
    let classes = parts.iter().map(|(s, _)| s.classes.len() + usize::from(s.nth.is_some())).sum();
    let tags = parts.iter().filter(|(s, _)| s.tag.is_some()).count();
    Ok(Rule { parts: Rc::new(parts), weight: (classes, tags), set })
}

/// The styles in a list of them, and what of it is no style.
pub(crate) fn declarations(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let (mut out, mut bad) = (Vec::new(), Vec::new());
    for d in text.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        match d.split_once(':') {
            Some((n, v)) => {
                let v = v.trim().trim_end_matches("!important").trim_end();
                let name = n.trim();
                let name =
                    if name.starts_with("--") { name.into() } else { name.to_ascii_lowercase() };
                out.push((name, v.to_string()));
            }
            None => bad.push(format!("“{d}” is not a style")),
        }
    }
    (out, bad)
}

fn filled(value: &str, vars: &HashMap<String, String>) -> Result<String, String> {
    let mut out = value.to_string();
    for _ in 0..8 {
        let Some(at) = out.find("var(") else { return Ok(out) };
        let end = out[at..].find(')').ok_or("a var() does not end")? + at;
        let inside = &out[at + 4..end];
        let (name, other) = inside.split_once(',').map_or((inside, None), |(n, o)| (n, Some(o)));
        let is = vars.get(name.trim()).map(String::as_str).or(other);
        let is = is
            .ok_or_else(|| format!("`{}` is not one of the values this pack sets", name.trim()))?
            .trim()
            .to_string();
        out.replace_range(at..=end, &is);
    }
    Err("the styles name each other in a circle".into())
}

/// The values a tag has before any rule, as a browser gives them without the margins and sizes that a
/// slide sets itself.
fn starts(css: &mut Css, el: &El) {
    let tag = el.tag.as_str();
    match tag {
        "span" if el.attr("data-icon").is_some() => {
            css.kind = Kind::InlineBlock;
            css.valign = VAlign::Middle;
            let side = Dimension::length(1.25 * css.words.size);
            css.place.size = Size { width: side, height: side };
            css.place.flex_shrink = 0.0;
        }
        "span" | "b" | "strong" | "i" | "em" | "a" | "br" => css.kind = Kind::Inline,
        "img" => css.kind = Kind::InlineBlock,
        "style" | "connector" | "col" | "colgroup" | "other" => css.place.display = Display::None,
        "table" => css.place.item_is_table = true,
        "td" => css.valign = VAlign::Middle,
        "th" => {
            css.valign = VAlign::Middle;
            css.align = Align::Left;
        }
        "ul" | "ol" => {
            css.place.padding.left = LengthPercentage::length(1.2 * css.words.size);
        }
        _ => {}
    }
    match tag {
        "b" | "strong" | "th" | "h1" | "h2" | "h3" => css.words.weight = 600,
        "i" | "em" => css.words.italic = true,
        _ => {}
    }
}

/// A length with its unit worked out to pixels. Percentages and keywords stay.
fn length(value: &str, em: f32) -> Option<String> {
    let unit = |u: &str| value.strip_suffix(u).and_then(|n| n.trim().parse::<f32>().ok());
    if let Some(n) = unit("pt") {
        return Some(format!("{}px", n * 4.0 / 3.0));
    }
    if let Some(n) = unit("rem") {
        return Some(format!("{}px", n * 16.0));
    }
    if let Some(n) = unit("em") {
        return Some(format!("{}px", n * em));
    }
    if value == "0" {
        return Some("0px".into());
    }
    let ok = unit("px").or(unit("%")).or(unit("fr")).is_some_and(f32::is_finite)
        || matches!(value, "auto" | "min-content" | "max-content");
    ok.then(|| value.to_string())
}

fn px(value: &str, em: f32) -> Option<f32> {
    let n: f32 = length(value, em)?.strip_suffix("px")?.parse().ok()?;
    n.is_finite().then_some(n)
}

/// A colour as `#rrggbb`. PowerPoint and paper know no other.
pub(crate) fn colour(value: &str) -> Option<Rc<str>> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(hex) = value.strip_prefix('#') {
        let hex = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 => hex.to_string(),
            8 if hex.ends_with("ff") => hex[..6].to_string(),
            _ => return None,
        };
        return hex.chars().all(|c| c.is_ascii_hexdigit()).then(|| format!("#{hex}").into());
    }
    if let Some(inside) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let all: Vec<u8> = inside
            .split([',', ' '])
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        let [r, g, b] = all[..] else { return None };
        return Some(format!("#{r:02x}{g:02x}{b:02x}").into());
    }
    match value.as_str() {
        "white" => Some("#ffffff".into()),
        "black" => Some("#000000".into()),
        _ => None,
    }
}

type Refused = Result<(), Option<String>>;

fn sides<T: Copy>(value: &str, one: impl Fn(&str) -> Option<T>) -> Option<[T; 4]> {
    let v: Vec<T> = value.split_whitespace().map(one).collect::<Option<_>>()?;
    Some(match v[..] {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return None,
    })
}

fn edge(value: &str, em: f32) -> Option<Edge> {
    if matches!(value, "none" | "0") {
        return Some(Edge::default());
    }
    let mut out = Edge { width: 3.0, ..Edge::default() };
    for word in value.split_whitespace() {
        match word {
            "solid" => {}
            "dashed" | "dotted" => out.dashed = true,
            w if px(w, em).is_some() => out.width = px(w, em)?,
            "currentcolor" => out.color = None,
            w => out.color = Some(colour(w)?),
        }
    }
    Some(out)
}

fn set(css: &mut Css, from: &Css, name: &str, value: &str) -> Refused {
    let v = value;
    let em = css.words.size;
    let no = || None::<String>;
    macro_rules! read {
        ($v:expr) => {
            length($v, em).and_then(|v| v.parse().ok()).ok_or_else(no)?
        };
    }
    let side = |n: &str| ["top", "right", "bottom", "left"].iter().position(|s| *s == n);
    match name {
        "display" => match v {
            "block" | "inline" | "inline-block" => {
                css.kind = match v {
                    "block" => Kind::Block,
                    "inline" => Kind::Inline,
                    _ => Kind::InlineBlock,
                };
                css.place.display = Display::Block;
            }
            "none" => css.place.display = Display::None,
            "flex" | "inline-flex" | "grid" | "inline-grid" => {
                css.kind = if v.starts_with('i') { Kind::InlineBlock } else { Kind::Block };
                css.place.display = if v.ends_with("flex") { Display::Flex } else { Display::Grid };
            }
            _ => return Err(no()),
        },
        "position" => {
            css.place.position = match v {
                "static" => Position::Static,
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                _ => return Err(no()),
            };
            if v == "absolute" {
                css.kind = Kind::Block;
            }
        }
        "top" => css.place.inset.top = read!(v),
        "right" => css.place.inset.right = read!(v),
        "bottom" => css.place.inset.bottom = read!(v),
        "left" => css.place.inset.left = read!(v),
        "inset" => {
            let [t, r, b, l] = sides(v, |v| length(v, em)?.parse().ok()).ok_or_else(no)?;
            css.place.inset = Rect { top: t, right: r, bottom: b, left: l };
        }
        "width" => css.place.size.width = read!(v),
        "height" => css.place.size.height = read!(v),
        "min-width" => css.place.min_size.width = read!(v),
        "min-height" => css.place.min_size.height = read!(v),
        "max-width" => css.place.max_size.width = read!(v),
        "max-height" => css.place.max_size.height = read!(v),
        "margin" => {
            let [t, r, b, l] = sides(v, |v| length(v, em)?.parse().ok()).ok_or_else(no)?;
            css.place.margin = Rect { top: t, right: r, bottom: b, left: l };
        }
        "margin-top" => css.place.margin.top = read!(v),
        "margin-right" => css.place.margin.right = read!(v),
        "margin-bottom" => css.place.margin.bottom = read!(v),
        "margin-left" => css.place.margin.left = read!(v),
        "padding" => {
            let [t, r, b, l] = sides(v, |v| length(v, em)?.parse().ok()).ok_or_else(no)?;
            css.place.padding = Rect { top: t, right: r, bottom: b, left: l };
        }
        "padding-top" => css.place.padding.top = read!(v),
        "padding-right" => css.place.padding.right = read!(v),
        "padding-bottom" => css.place.padding.bottom = read!(v),
        "padding-left" => css.place.padding.left = read!(v),
        "border" => {
            let e = edge(v, em).ok_or_else(no)?;
            css.edges = [e.clone(), e.clone(), e.clone(), e];
        }
        "border-width" => {
            let w = sides(v, |v| px(v, em)).ok_or_else(no)?;
            css.edges.iter_mut().zip(w).for_each(|(e, w)| e.width = w);
        }
        "border-color" => {
            let c = colour(v).ok_or_else(no)?;
            css.edges.iter_mut().for_each(|e| e.color = Some(c.clone()));
        }
        "border-radius" => {
            css.round = v == "50%";
            css.radius = if css.round { 9999.0 } else { px(v, em).ok_or_else(no)? };
        }
        "border-collapse" if v == "collapse" => {}
        "table-layout" => css.fixed_table = v == "fixed",
        "background" | "background-color" => {
            css.fill = match v {
                "none" | "transparent" => None,
                v => Some(colour(v).ok_or_else(no)?),
            };
        }
        "border-style" => {
            let dashed = matches!(v, "dashed" | "dotted");
            css.edges.iter_mut().for_each(|e| {
                e.dashed = dashed;
                if v == "none" {
                    e.width = 0.0;
                }
            });
        }
        "color" => css.words.color = colour(v).ok_or_else(no)?,
        "stroke-width" => css.stroke = px(v, em).or(v.parse().ok()).ok_or_else(no)?,
        "stroke-dasharray" => css.dashed = v != "none",
        "font-size" => {
            let em = from.words.size;
            css.words.size = match v.strip_suffix('%') {
                Some(n) => n.parse::<f32>().map_err(|_| no())? / 100.0 * em,
                None => px(v, em).ok_or_else(no)?,
            };
        }
        "font-weight" => {
            css.words.weight = match v {
                "normal" => 400,
                "bold" => 700,
                n => n.parse().map_err(|_| no())?,
            }
        }
        "font-style" => css.words.italic = v == "italic",
        "font-family" => {
            let first = v.split(',').next().unwrap_or(v).trim().trim_matches(['"', '\'']);
            css.words.family = first.into();
        }
        "letter-spacing" => {
            css.words.spacing = if v == "normal" { 0.0 } else { px(v, em).ok_or_else(no)? }
        }
        "text-transform" => css.words.upper = v == "uppercase",
        "line-height" => {
            css.words.line = match v.parse::<f32>() {
                Ok(n) => LineHeight::Times(n),
                Err(_) => LineHeight::Px(match v.strip_suffix('%') {
                    Some(n) => n.parse::<f32>().map_err(|_| no())? / 100.0 * em,
                    None => px(v, em).ok_or_else(no)?,
                }),
            }
        }
        "text-align" => {
            css.align = match v {
                "left" | "start" => Align::Left,
                "center" => Align::Center,
                "right" | "end" => Align::Right,
                _ => return Err(no()),
            }
        }
        "white-space" => css.nowrap = v == "nowrap",
        "writing-mode" => {
            css.turn = match v {
                "horizontal-tb" => 0,
                "vertical-rl" | "sideways-rl" => 90,
                "sideways-lr" => 270,
                _ => return Err(no()),
            }
        }
        "vertical-align" => {
            css.valign = match v {
                "baseline" => VAlign::Baseline,
                "top" => VAlign::Top,
                "middle" => VAlign::Middle,
                "bottom" => VAlign::Bottom,
                _ => return Err(no()),
            }
        }
        // Nothing scrolls on a slide, and what does not fit is a finding.
        "overflow" | "font-variant-numeric" => {}
        "box-sizing" if v == "border-box" => {}
        "aspect-ratio" => {
            let (w, h) = v.split_once('/').unwrap_or((v, "1"));
            let n = |v: &str| v.trim().parse::<f32>().ok().filter(|n| *n > 0.0);
            css.place.aspect_ratio = Some(n(w).ok_or_else(no)? / n(h).ok_or_else(no)?);
        }
        "order" | "z-index" | "float" | "transform" | "opacity" | "box-shadow" | "font" => {
            let instead = match name {
                "order" => "write the elements in the order they are seen",
                "z-index" => "what is written later lies on top",
                "float" => "use a row: display: flex",
                "opacity" => "use a lighter color",
                "box-shadow" => "use a border or a fill",
                "font" => "use font-size, font-weight and font-family",
                _ => "set its place with left and top",
            };
            return Err(Some(format!("`{name}` is not used in slides; {instead}")));
        }
        "gap" => {
            let mut g = v.split_whitespace();
            let row = g.next().ok_or_else(no)?;
            css.place.gap = Size { width: read!(g.next().unwrap_or(row)), height: read!(row) };
        }
        "row-gap" => css.place.gap.height = read!(v),
        "column-gap" => css.place.gap.width = read!(v),
        "flex" => {
            let mut w = v.split_whitespace();
            let (grow, shrink, basis) = match (w.next(), w.next(), w.next()) {
                (Some("none"), None, _) => (0.0, 0.0, "auto"),
                (Some("auto"), None, _) => (1.0, 1.0, "auto"),
                (Some(g), None, _) => (g.parse().map_err(|_| no())?, 1.0, "0%"),
                (Some(g), Some(s), b) => {
                    (g.parse().map_err(|_| no())?, s.parse().map_err(|_| no())?, b.unwrap_or("0%"))
                }
                _ => return Err(no()),
            };
            css.place.flex_grow = grow;
            css.place.flex_shrink = shrink;
            css.place.flex_basis = read!(basis);
        }
        "flex-grow" => css.place.flex_grow = v.parse().map_err(|_| no())?,
        "flex-shrink" => css.place.flex_shrink = v.parse().map_err(|_| no())?,
        "flex-basis" => css.place.flex_basis = read!(v),
        "flex-direction" => css.place.flex_direction = v.parse().map_err(|_| no())?,
        "flex-wrap" => css.place.flex_wrap = v.parse().map_err(|_| no())?,
        "align-items" => css.place.align_items = v.parse().map_err(|_| no())?,
        "align-self" => css.place.align_self = Some(v.parse().map_err(|_| no())?),
        "justify-items" => css.place.justify_items = v.parse().map_err(|_| no())?,
        "justify-self" => css.place.justify_self = Some(v.parse().map_err(|_| no())?),
        "align-content" => css.place.align_content = v.parse().map_err(|_| no())?,
        "justify-content" => css.place.justify_content = v.parse().map_err(|_| no())?,
        "grid-template-columns" | "grid-template-rows" => {
            let t: GridTemplateTracks<String, GridTemplateComponent<String>> =
                tracks(v, em).ok_or_else(no)?.parse().map_err(|_| no())?;
            match name {
                "grid-template-columns" => css.place.grid_template_columns = t.tracks,
                _ => css.place.grid_template_rows = t.tracks,
            }
        }
        "grid-auto-rows" => css.place.grid_auto_rows = vec![read!(v)],
        "grid-auto-columns" => css.place.grid_auto_columns = vec![read!(v)],
        "grid-auto-flow" => css.place.grid_auto_flow = v.parse().map_err(|_| no())?,
        "grid-column" | "grid-row" => {
            let (a, b) = v.split_once('/').unwrap_or((v, "auto"));
            let one = |v: &str| v.trim().parse().map_err(|_| no());
            let l = Line { start: one(a)?, end: one(b)? };
            match name {
                "grid-column" => css.place.grid_column = l,
                _ => css.place.grid_row = l,
            }
        }
        n if n.starts_with("border-") => {
            let mut w = n["border-".len()..].split('-');
            let at = w.next().and_then(side);
            let at = at.ok_or_else(|| Some(format!("`{n}` is not used in slides")))?;
            match w.next() {
                None => css.edges[at] = edge(v, em).ok_or_else(no)?,
                Some("width") => css.edges[at].width = px(v, em).ok_or_else(no)?,
                Some("color") => css.edges[at].color = Some(colour(v).ok_or_else(no)?),
                _ => return Err(Some(format!("`{n}` is not used in slides"))),
            }
        }
        n => return Err(Some(format!("`{n}` is not used in slides"))),
    }
    let w = |i: usize| LengthPercentage::length(css.edges[i].width);
    css.place.border = Rect { top: w(0), right: w(1), bottom: w(2), left: w(3) };
    Ok(())
}

/// Grid tracks with every length in pixels.
fn tracks(value: &str, em: f32) -> Option<String> {
    let mut done = String::new();
    let mut word = String::new();
    for c in value.chars().chain([' ']) {
        match c {
            ' ' | ',' | ')' => {
                let keep = word.is_empty()
                    || word.parse::<u16>().is_ok_and(|n| n > 0)
                    || matches!(word.as_str(), "auto-fill" | "auto-fit");
                done.push_str(&if keep { word.clone() } else { length(&word, em)? });
                word.clear();
                done.push(c);
            }
            '(' => {
                done.push_str(&std::mem::take(&mut word));
                done.push(c);
            }
            c => word.push(c),
        }
    }
    Some(done)
}
