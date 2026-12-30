//! Diagrams Claude draws as small drawing modules (`diagrams/<module>.jsx`).
//!
//! A module is a React component that returns one `<svg>`. The engine never runs it: it reads the
//! returned JSX as data, which is what makes the contract checkable before anything shows. The
//! vocabulary is the set of SVG forms with a direct DrawingML twin, so every part exports as a
//! native PowerPoint shape:
//!
//! - `<svg viewBox>`: the drawing's own units, scaled into the element's box.
//! - `<g id anchor transform="translate(x, y)">`: a named part. Every child of the `<svg>` is one,
//!   so a comment can attach to "the Approvals lane" and a box moves with its label.
//! - `<rect rx>`, `<ellipse>`, `<circle>`, `<line>`, `<polyline>`, `<polygon>`, `<path>` (with `M`,
//!   `L`, `H`, `V`, `C`, `Q` and `Z`), with `fill`, `stroke`, `strokeWidth`, `strokeDasharray` and
//!   `markerStart` / `markerEnd` set to `"arrow"`.
//! - `<text id x y fontSize fontWeight textAnchor fill>`: a label with a literal id, so the person
//!   can retype it in place and the change is written back by id. `{"\n"}` breaks a line.
//!
//! Values are literals, `tokens.<name>` for colours (`tokens.accent`, `tokens.series2`),
//! `rows[r][c]` for a cell of the diagram's CSV (row 0 is the header), names declared with
//! `const NAME = <value>;`, and `+ - * /` between them. Anything else is a [`Problem`] that names
//! the nearest allowed form.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::fit;
use crate::layout::{Color, Theme};
use crate::model::Rect;

/// A drawing module read and checked: geometry in the drawing's own units, colours resolved.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Drawing {
    pub view: Rect,
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "node", rename_all = "camelCase")]
pub enum Node {
    /// A named part, or a plain group inside one.
    Group {
        id: String,
        anchor: Option<String>,
        children: Vec<Node>,
    },
    Rect {
        id: Option<String>,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        radius: f64,
        paint: Paint,
    },
    Ellipse {
        id: Option<String>,
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        paint: Paint,
    },
    /// A line, polyline or polygon (`closed`).
    Lines {
        id: Option<String>,
        points: Vec<(f64, f64)>,
        closed: bool,
        paint: Paint,
    },
    Path {
        id: Option<String>,
        segments: Vec<Segment>,
        paint: Paint,
    },
    Text(Label),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Label {
    pub id: String,
    pub x: f64,
    /// The baseline of the first line.
    pub y: f64,
    pub lines: Vec<String>,
    pub font: String,
    pub size: f64,
    pub bold: bool,
    /// `start`, `middle` or `end`.
    pub align: String,
    pub color: Color,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Paint {
    pub fill: Option<Color>,
    pub stroke: Option<Color>,
    pub width: f64,
    pub dashed: bool,
    pub arrow_start: bool,
    pub arrow_end: bool,
    /// Round line ends and corners, as icons have.
    pub round: bool,
}

/// A path command in absolute coordinates.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Segment {
    Move(f64, f64),
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
    Cubic(f64, f64, f64, f64, f64, f64),
    Close,
}

/// Something in a module that breaks the contract, at a place in its source.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
    }
}

/// The file of a drawing module, relative to the deck folder: `diagrams/<module>.jsx`.
pub fn module_path(module: &str) -> Result<String, String> {
    let ok = !module.is_empty()
        && module.len() <= 64
        && module
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if ok {
        Ok(format!("diagrams/{module}.jsx"))
    } else {
        Err(format!("`{module}` is not a module name: use lowercase letters, digits, `-` and `_`"))
    }
}

/// Read and check a drawing module. `rows` are the diagram's CSV rows, if it has any.
pub fn compile(
    source: &str,
    theme: &Theme,
    rows: Option<&[Vec<Value>]>,
) -> Result<Drawing, Vec<Problem>> {
    let mut problems = Vec::new();
    let tree = match parse(source) {
        Ok(tree) => tree,
        Err((at, message)) => return Err(vec![problem(source, at, message)]),
    };
    let mut c = Compiler { source, theme, rows, consts: &tree.consts, problems: &mut problems };
    let drawing = c.root(&tree.root);
    duplicates(&tree.root, source, &mut HashSet::new(), &mut problems);
    match drawing {
        Some(d) if problems.is_empty() => Ok(d),
        _ => Err(problems),
    }
}

/// Every label of a drawing, by id, in drawing order.
pub fn labels(drawing: &Drawing) -> Vec<&Label> {
    fn walk<'a>(nodes: &'a [Node], out: &mut Vec<&'a Label>) {
        for node in nodes {
            match node {
                Node::Text(label) => out.push(label),
                Node::Group { children, .. } => walk(children, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&drawing.nodes, &mut out);
    out
}

/// Every named part of a drawing: `(id, anchor)`.
pub fn anchors(drawing: &Drawing) -> Vec<(&str, &str)> {
    drawing
        .nodes
        .iter()
        .filter_map(|n| match n {
            Node::Group { id, anchor: Some(anchor), .. } => Some((id.as_str(), anchor.as_str())),
            _ => None,
        })
        .collect()
}

/// Rewrite the text of the label `id` in a module's source, leaving every other byte as it was.
pub fn set_label(source: &str, id: &str, text: &str) -> Result<String, String> {
    let tree = parse(source).map_err(|(at, m)| problem(source, at, m).to_string())?;
    let mut found = None;
    find_text(&tree.root, id, &tree.consts, &mut found);
    let Some((range, _)) = found else {
        return Err(format!("the drawing has no label with id `{id}`"));
    };
    let plain = !text.is_empty()
        && !text.contains(['{', '}', '<', '>', '\n', '\r'])
        && text.trim() == text
        && !text.contains("  ");
    let written = if plain { text.to_string() } else { format!("{{{}}}", Value::from(text)) };
    Ok(format!("{}{written}{}", &source[..range.0], &source[range.1..]))
}

/// Whether the text of the label `id` comes from the diagram's data, not from the module.
pub fn from_data(source: &str, id: &str) -> bool {
    let mut found = None;
    if let Ok(tree) = parse(source) {
        find_text(&tree.root, id, &tree.consts, &mut found);
    }
    found.is_some_and(|(_, from_data)| from_data)
}

/// Whether a value reads a cell of the diagram's rows, itself or through a `const`.
fn reads_data(e: &Expr, consts: &HashMap<String, (usize, Expr)>, depth: u8) -> bool {
    match e {
        Expr::Cell(..) => true,
        Expr::Name(n) => {
            depth < 16 && consts.get(n).is_some_and(|(_, e)| reads_data(e, consts, depth + 1))
        }
        Expr::Neg(a) => reads_data(a, consts, depth),
        Expr::Bin(_, a, b) => reads_data(a, consts, depth) || reads_data(b, consts, depth),
        _ => false,
    }
}

/// Find the label `id`: the range of its text, and whether that comes from the data.
fn find_text(
    el: &El,
    id: &str,
    consts: &HashMap<String, (usize, Expr)>,
    found: &mut Option<((usize, usize), bool)>,
) {
    if el.name == "text" && el.attr("id").is_some_and(|a| a.value.literal() == Some(id)) {
        let from_data = el.children.iter().any(|c| match c {
            Child::Expr(_, e) => reads_data(e, consts, 0),
            _ => false,
        });
        *found = Some((el.inner, from_data));
        return;
    }
    for child in &el.children {
        if let Child::El(e) = child {
            find_text(e, id, consts, found);
        }
    }
}

fn duplicates(el: &El, source: &str, ids: &mut HashSet<String>, problems: &mut Vec<Problem>) {
    if let Some(id) = el.attr("id").and_then(|a| a.value.literal())
        && !ids.insert(id.to_string())
    {
        problems.push(problem(source, el.at, format!("the id `{id}` is used twice")));
    }
    for child in &el.children {
        if let Child::El(e) = child {
            duplicates(e, source, ids, problems);
        }
    }
}

fn problem(source: &str, at: usize, message: impl Into<String>) -> Problem {
    let before = &source[..at.min(source.len())];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    Problem { line, column, message: message.into() }
}

// ---- Reading the JSX -----------------------------------------------------------------------

struct Tree {
    root: El,
    consts: HashMap<String, (usize, Expr)>,
}

#[derive(Debug)]
struct El {
    name: String,
    at: usize,
    attrs: Vec<Attr>,
    children: Vec<Child>,
    /// The byte range between the opening and the closing tag.
    inner: (usize, usize),
}

impl El {
    fn attr(&self, key: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| norm(&a.name) == key)
    }
}

#[derive(Debug)]
struct Attr {
    name: String,
    at: usize,
    value: Expr,
}

#[derive(Debug)]
enum Child {
    El(El),
    Text(String),
    Expr(usize, Expr),
}

#[derive(Clone, Debug)]
enum Expr {
    Num(f64),
    Str(String),
    Token(String),
    Cell(usize, usize),
    Name(String),
    Neg(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
}

impl Expr {
    fn literal(&self) -> Option<&str> {
        match self {
            Expr::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// `strokeWidth`, `stroke-width` and `strokewidth` are one attribute.
fn norm(name: &str) -> String {
    name.chars().filter(|c| *c != '-').flat_map(char::to_lowercase).collect()
}

type Fail = (usize, String);

fn parse(source: &str) -> Result<Tree, Fail> {
    for (at, line) in line_starts(source) {
        let t = line.trim_start();
        if t.starts_with("import ") && !t.contains("\"react\"") && !t.contains("'react'") {
            return Err((at, "a drawing module imports nothing but React".into()));
        }
    }
    let Some(start) = find_root(source) else {
        return Err((0, "the module returns no `<svg>`".into()));
    };
    let mut p = Parser { s: source, i: start };
    let consts = consts(source, start);
    let root = p.element()?;
    Ok(Tree { root, consts })
}

fn line_starts(source: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    source.split('\n').map(move |line| {
        let here = at;
        at += line.len() + 1;
        (here, line)
    })
}

/// The first `<svg` outside comments.
fn find_root(source: &str) -> Option<usize> {
    let b = source.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if source[i..].starts_with("//") {
            i += source[i..].find('\n').unwrap_or(source.len() - i);
        } else if source[i..].starts_with("/*") {
            i += source[i..].find("*/").map_or(source.len() - i, |n| n + 2);
        } else if source[i..].starts_with("<svg")
            && b.get(i + 4).is_some_and(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/')
        {
            return Some(i);
        } else {
            i += source[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

/// `const NAME = value;` declarations before the root, whose values read as expressions.
fn consts(source: &str, end: usize) -> HashMap<String, (usize, Expr)> {
    let mut out = HashMap::new();
    let head = &source[..end];
    let mut from = 0;
    while let Some(n) = head[from..].find("const ") {
        let at = from + n;
        from = at + 6;
        let boundary = at == 0 || !head.as_bytes()[at - 1].is_ascii_alphanumeric();
        let Some(eq) = head[from..].find('=') else { break };
        let name = head[from..from + eq].trim();
        if !boundary || name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let mut p = Parser { s: head, i: from + eq + 1 };
        if let Ok(expr) = p.expr() {
            let end = p.i;
            p.space();
            let ended = p.peek() == Some(';') || head[end..p.i].contains('\n') || p.i >= head.len();
            if ended {
                out.insert(name.to_string(), (at, expr));
            }
        }
    }
    out
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn rest(&self) -> &str {
        &self.s[self.i..]
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += c.len_utf8();
        Some(c)
    }

    fn space(&mut self) {
        loop {
            while self.peek().is_some_and(char::is_whitespace) {
                self.bump();
            }
            if self.rest().starts_with("//") {
                self.i += self.rest().find('\n').unwrap_or(self.rest().len());
            } else if self.rest().starts_with("/*") {
                self.i += self.rest().find("*/").map_or(self.rest().len(), |n| n + 2);
            } else {
                return;
            }
        }
    }

    fn eat(&mut self, what: &str) -> Result<(), Fail> {
        if self.rest().starts_with(what) {
            self.i += what.len();
            Ok(())
        } else {
            Err((self.i, format!("expected `{what}` here")))
        }
    }

    fn name(&mut self) -> Result<String, Fail> {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == ':' || c == '_')
        {
            self.bump();
        }
        if start == self.i {
            return Err((start, "expected a name here".into()));
        }
        Ok(self.s[start..self.i].to_string())
    }

    fn element(&mut self) -> Result<El, Fail> {
        let at = self.i;
        self.eat("<")?;
        let name = self.name()?;
        let mut attrs = Vec::new();
        loop {
            self.space();
            match self.peek() {
                Some('/') => {
                    self.eat("/>")?;
                    return Ok(El {
                        name,
                        at,
                        attrs,
                        children: Vec::new(),
                        inner: (self.i, self.i),
                    });
                }
                Some('>') => {
                    self.bump();
                    break;
                }
                Some('{') => {
                    return Err((
                        self.i,
                        "spread attributes are not part of a drawing module".into(),
                    ));
                }
                Some(_) => {
                    let a = self.i;
                    let key = self.name()?;
                    self.space();
                    if self.peek() != Some('=') {
                        return Err((a, format!("the attribute `{key}` needs a value")));
                    }
                    self.bump();
                    self.space();
                    let value = match self.peek() {
                        Some('"') | Some('\'') => Expr::Str(self.string()?),
                        Some('{') => {
                            self.bump();
                            let e = self.expr()?;
                            self.space();
                            self.eat("}")?;
                            e
                        }
                        _ => return Err((self.i, "expected a quoted value or `{...}`".into())),
                    };
                    attrs.push(Attr { name: key, at: a, value });
                }
                None => return Err((at, format!("the `<{name}>` tag is never closed"))),
            }
        }
        let inner_start = self.i;
        let mut children = Vec::new();
        let mut text = String::new();
        loop {
            if self.rest().starts_with("</") {
                let inner = (inner_start, self.i);
                push_text(&mut children, &mut text);
                self.i += 2;
                let close = self.name()?;
                if close != name {
                    return Err((self.i, format!("`</{close}>` closes `<{name}>`")));
                }
                self.space();
                self.eat(">")?;
                return Ok(El { name, at, attrs, children, inner });
            }
            match self.peek() {
                Some('<') => {
                    push_text(&mut children, &mut text);
                    children.push(Child::El(self.element()?));
                }
                Some('{') => {
                    push_text(&mut children, &mut text);
                    let a = self.i;
                    self.bump();
                    self.space();
                    if self.peek() == Some('}') {
                        self.bump();
                        continue;
                    }
                    let e = self.expr()?;
                    self.space();
                    self.eat("}")?;
                    children.push(Child::Expr(a, e));
                }
                Some(c) => {
                    text.push(c);
                    self.bump();
                }
                None => return Err((at, format!("`<{name}>` is never closed"))),
            }
        }
    }

    fn string(&mut self) -> Result<String, Fail> {
        let at = self.i;
        let quote = self.bump().unwrap_or('"');
        let mut out = String::new();
        loop {
            match self.bump() {
                Some(c) if c == quote => return Ok(out),
                Some('\\') => match self.bump() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('b') => out.push('\u{8}'),
                    Some('f') => out.push('\u{c}'),
                    Some('v') => out.push('\u{b}'),
                    Some('0') => out.push('\0'),
                    Some('u') => {
                        let hex: String = self.s[self.i..].chars().take(4).collect();
                        let c = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                        out.push(c.ok_or((self.i, "a `\\u` escape needs four hex digits".into()))?);
                        self.i += 4;
                    }
                    Some(c) => out.push(c),
                    None => break,
                },
                Some('$') if quote == '`' && self.peek() == Some('{') => {
                    return Err((
                        self.i - 1,
                        "template strings take no `${...}`; join with `+`".into(),
                    ));
                }
                Some(c) => out.push(c),
                None => break,
            }
        }
        Err((at, "the string is never closed".into()))
    }

    fn expr(&mut self) -> Result<Expr, Fail> {
        let mut left = self.term()?;
        loop {
            let before = self.i;
            self.space();
            match self.peek() {
                Some(op @ ('+' | '-')) => {
                    self.bump();
                    let right = self.term()?;
                    left = Expr::Bin(op, Box::new(left), Box::new(right));
                }
                _ => {
                    // The space after a value belongs to whatever follows it.
                    self.i = before;
                    return Ok(left);
                }
            }
        }
    }

    fn term(&mut self) -> Result<Expr, Fail> {
        let mut left = self.atom()?;
        loop {
            let before = self.i;
            self.space();
            match self.peek() {
                Some(op @ ('*' | '/'))
                    if !self.rest().starts_with("/*") && !self.rest().starts_with("//") =>
                {
                    self.bump();
                    let right = self.atom()?;
                    left = Expr::Bin(op, Box::new(left), Box::new(right));
                }
                _ => {
                    // The space after a value belongs to whatever follows it.
                    self.i = before;
                    return Ok(left);
                }
            }
        }
    }

    fn atom(&mut self) -> Result<Expr, Fail> {
        self.space();
        let at = self.i;
        match self.peek() {
            Some('-') => {
                self.bump();
                Ok(Expr::Neg(Box::new(self.atom()?)))
            }
            Some('(') => {
                self.bump();
                let e = self.expr()?;
                self.space();
                self.eat(")")?;
                Ok(e)
            }
            Some('"' | '\'' | '`') => Ok(Expr::Str(self.string()?)),
            Some(c) if c.is_ascii_digit() || c == '.' => {
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                    self.bump();
                }
                self.s[at..self.i].parse().map(Expr::Num).map_err(|_| (at, "not a number".into()))
            }
            Some(c) if c.is_alphabetic() || c == '_' => {
                let mut name = String::new();
                while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    name.push(self.bump().unwrap_or_default());
                }
                match name.as_str() {
                    "tokens" => {
                        self.eat(".").map_err(|_| (self.i, "use `tokens.<name>`".to_string()))?;
                        let mut token = String::new();
                        while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            token.push(self.bump().unwrap_or_default());
                        }
                        Ok(Expr::Token(token))
                    }
                    "rows" => {
                        let r = self.index()?;
                        let c = self.index()?;
                        Ok(Expr::Cell(r, c))
                    }
                    _ => {
                        if matches!(self.peek(), Some('(' | '.' | '[')) {
                            return Err((
                                at,
                                "a drawing module calls nothing and has no loops: write each part out, with literal values, `tokens.<name>` and `rows[r][c]`".into(),
                            ));
                        }
                        Ok(Expr::Name(name))
                    }
                }
            }
            _ => Err((
                at,
                "expected a value: a number, a string, `tokens.<name>` or `rows[r][c]`".into(),
            )),
        }
    }

    fn index(&mut self) -> Result<usize, Fail> {
        let at = self.i;
        self.eat("[").map_err(|_| (at, "use `rows[r][c]`".to_string()))?;
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        let n = self.s[start..self.i]
            .parse()
            .map_err(|_| (start, "a row or column is a whole number".to_string()))?;
        self.eat("]")?;
        Ok(n)
    }
}

/// JSX text: whitespace that holds a line break goes at the ends and becomes one space inside.
fn push_text(children: &mut Vec<Child>, text: &mut String) {
    if text.is_empty() {
        return;
    }
    let mut out = String::new();
    let mut pending: Option<String> = None;
    for c in text.chars() {
        if c.is_whitespace() {
            pending.get_or_insert_with(String::new).push(c);
        } else {
            if let Some(ws) = pending.take() {
                if !out.is_empty() {
                    out.push_str(if ws.contains('\n') { " " } else { &ws });
                } else if !ws.contains('\n') {
                    out.push_str(&ws);
                }
            }
            out.push(c);
        }
    }
    if let Some(ws) = pending
        && !ws.contains('\n')
    {
        out.push_str(&ws);
    }
    if !out.is_empty() {
        children.push(Child::Text(out));
    }
    text.clear();
}

// ---- Checking and resolving ----------------------------------------------------------------

#[derive(Clone, Debug)]
enum Val {
    Num(f64),
    /// A number read from a CSV cell, with the cell's own text for labels.
    Cell(f64, String),
    Str(String),
    Color(String),
}

/// What a group passes down to its children.
#[derive(Clone, Default)]
struct Inherit {
    dx: f64,
    dy: f64,
    paint: Paint,
    size: Option<f64>,
    bold: Option<bool>,
    align: Option<String>,
}

const PAINT: &[&str] = &["fill", "stroke", "strokewidth", "strokedasharray"];
const TEXT_STYLE: &[&str] = &["fontsize", "fontweight", "textanchor"];
const MARKERS: &[&str] = &["markerstart", "markerend"];

/// SVG forms outside the vocabulary, with the nearest allowed form.
fn nearest(name: &str) -> &'static str {
    match name {
        "tspan" => "write the lines in one `<text>`, with `{\"\\n\"}` between them",
        "image" => "put pictures on the slide as image elements, not inside a drawing",
        "foreignObject" | "div" | "span" | "p" => "use `<text>`",
        "defs" | "marker" => "set `markerEnd=\"arrow\"` on the line or path",
        "use" | "symbol" => "write the shape out again",
        "linearGradient" | "radialGradient" | "pattern" | "filter" | "mask" | "clipPath" => {
            "use a flat fill from tokens"
        }
        "textPath" => "place `<text>` beside the path",
        _ => "use rect, ellipse, circle, line, polyline, polygon, path, text or g",
    }
}

struct Compiler<'a> {
    source: &'a str,
    theme: &'a Theme,
    rows: Option<&'a [Vec<Value>]>,
    consts: &'a HashMap<String, (usize, Expr)>,
    problems: &'a mut Vec<Problem>,
}

impl Compiler<'_> {
    fn fail(&mut self, at: usize, message: impl Into<String>) {
        let p = problem(self.source, at, message);
        self.problems.push(p);
    }

    fn eval(&mut self, at: usize, e: &Expr, depth: u8) -> Option<Val> {
        Some(match e {
            Expr::Num(n) => Val::Num(*n),
            Expr::Str(s) => Val::Str(s.clone()),
            Expr::Token(t) => {
                let name = match t.strip_prefix("series") {
                    Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => {
                        format!("series-{n}")
                    }
                    _ => t.clone(),
                };
                if name.starts_with('#') {
                    return None;
                }
                match self.theme.color(&name) {
                    Some(c) => Val::Color(c),
                    None => {
                        self.fail(
                            at,
                            format!(
                                "`tokens.{t}` is not a color of the pack: use text, muted, accent, structure, background or series1 to series{}",
                                self.theme.series.len()
                            ),
                        );
                        return None;
                    }
                }
            }
            Expr::Cell(r, c) => {
                let Some(rows) = self.rows else {
                    self.fail(at, "`rows` is read, but the diagram has no `rows` file");
                    return None;
                };
                match rows.get(*r).and_then(|row| row.get(*c)) {
                    Some(Value::Number(n)) => Val::Cell(n.as_f64().unwrap_or(0.0), n.to_string()),
                    Some(Value::String(s)) => match s.trim().parse::<f64>() {
                        Ok(n) if n.is_finite() => Val::Cell(n, s.trim().to_string()),
                        _ => Val::Str(s.clone()),
                    },
                    Some(Value::Null) => Val::Str(String::new()),
                    Some(other) => Val::Str(other.to_string()),
                    None => {
                        self.fail(
                            at,
                            format!("`rows[{r}][{c}]` is outside the rows ({} rows)", rows.len()),
                        );
                        return None;
                    }
                }
            }
            Expr::Name(n) => {
                let Some((def, e)) = self.consts.get(n).filter(|_| depth < 16) else {
                    self.fail(
                        at,
                        format!("`{n}` is not declared: declare it with `const {n} = <value>;` above the drawing, or write the value"),
                    );
                    return None;
                };
                let (def, e) = (*def, e.clone());
                self.eval(def, &e, depth + 1)?
            }
            Expr::Neg(e) => match self.eval(at, e, depth)? {
                Val::Num(n) | Val::Cell(n, _) => Val::Num(-n),
                _ => {
                    self.fail(at, "only a number can be negative");
                    return None;
                }
            },
            Expr::Bin(op, a, b) => {
                let (a, b) = (self.eval(at, a, depth)?, self.eval(at, b, depth)?);
                // Joined with text, a cell keeps its own text; in arithmetic it is its number.
                let text = matches!(a, Val::Str(_)) || matches!(b, Val::Str(_));
                let number = |v: Val| match v {
                    Val::Cell(n, _) if !text => Val::Num(n),
                    v => v,
                };
                match (op, number(a), number(b)) {
                    ('+', Val::Num(a), Val::Num(b)) => Val::Num(a + b),
                    ('+', Val::Str(a), b) => Val::Str(a + &show(&b)),
                    ('+', a, Val::Str(b)) => Val::Str(show(&a) + &b),
                    ('-', Val::Num(a), Val::Num(b)) => Val::Num(a - b),
                    ('*', Val::Num(a), Val::Num(b)) => Val::Num(a * b),
                    ('/', Val::Num(a), Val::Num(b)) if b != 0.0 => Val::Num(a / b),
                    ('/', Val::Num(_), Val::Num(_)) => {
                        self.fail(at, "division by zero");
                        return None;
                    }
                    _ => {
                        self.fail(at, format!("`{op}` needs two numbers"));
                        return None;
                    }
                }
            }
        })
    }

    fn num(&mut self, el: &El, key: &str, default: Option<f64>) -> Option<f64> {
        let Some(attr) = el.attr(key) else {
            if default.is_none() {
                self.fail(el.at, format!("`<{}>` needs `{key}`", el.name));
            }
            return default;
        };
        match self.eval(attr.at, &attr.value, 0)? {
            Val::Num(n) | Val::Cell(n, _) if n.is_finite() => Some(n),
            Val::Str(s) if s.trim().parse::<f64>().is_ok_and(f64::is_finite) => {
                s.trim().parse().ok()
            }
            _ => {
                self.fail(attr.at, format!("`{}` is a number", attr.name));
                None
            }
        }
    }

    fn text_attr(&mut self, el: &El, key: &str) -> Option<String> {
        let attr = el.attr(key)?;
        match self.eval(attr.at, &attr.value, 0)? {
            Val::Str(s) => Some(s),
            v @ (Val::Num(_) | Val::Cell(..)) => Some(show(&v)),
            Val::Color(_) => {
                self.fail(attr.at, format!("`{}` is a word, not a color", attr.name));
                None
            }
        }
    }

    fn color(&mut self, el: &El, key: &str) -> Option<Option<Color>> {
        let attr = el.attr(key)?;
        match self.eval(attr.at, &attr.value, 0)? {
            Val::Color(c) => Some(Some(c)),
            Val::Str(s) if s == "none" || s == "transparent" => Some(None),
            Val::Str(s) => {
                self.fail(
                    attr.at,
                    format!("colors come from the pack's tokens: write `{}={{tokens.accent}}`, not \"{s}\"", attr.name),
                );
                None
            }
            Val::Num(_) | Val::Cell(..) => {
                self.fail(attr.at, format!("`{}` is a color from tokens", attr.name));
                None
            }
        }
    }

    fn check_attrs(&mut self, el: &El, allowed: &[&str]) {
        for a in &el.attrs {
            let key = norm(&a.name);
            if key == "key" || key == "xmlns" || allowed.contains(&key.as_str()) {
                continue;
            }
            let hint = match key.as_str() {
                "style" | "classname" | "class" => {
                    "set each property as its own attribute".to_string()
                }
                "opacity" | "fillopacity" | "strokeopacity" => {
                    "use a lighter token instead of opacity".to_string()
                }
                "transform" => {
                    "only a `<g>` moves, with `transform=\"translate(x, y)\"`".to_string()
                }
                _ => format!("`<{}>` takes {}", el.name, allowed.join(", ")),
            };
            self.fail(a.at, format!("`{}` is not part of a drawing module: {hint}", a.name));
        }
    }

    fn paint(&mut self, el: &El, inherit: &Inherit) -> Paint {
        let mut p = inherit.paint.clone();
        p.arrow_start = false;
        p.arrow_end = false;
        if let Some(fill) = self.color(el, "fill") {
            p.fill = fill;
        }
        if let Some(stroke) = self.color(el, "stroke") {
            p.stroke = stroke;
        }
        if let Some(w) = self.num(el, "strokewidth", Some(p.width)) {
            p.width = w.max(0.0);
        }
        if let Some(dash) = self.text_attr(el, "strokedasharray") {
            p.dashed = !matches!(dash.trim(), "" | "none" | "0");
        }
        for (key, slot) in [("markerstart", &mut p.arrow_start), ("markerend", &mut p.arrow_end)] {
            if let Some(attr) = el.attr(key) {
                match attr.value.literal() {
                    Some("arrow") => *slot = true,
                    Some("none") => {}
                    _ => {
                        let p = problem(
                            self.source,
                            attr.at,
                            format!("`{}` is \"arrow\" or \"none\"", attr.name),
                        );
                        self.problems.push(p);
                    }
                }
            }
        }
        p
    }

    fn root(&mut self, el: &El) -> Option<Drawing> {
        self.check_attrs(el, &["viewbox", "width", "height"]);
        let view = match el.attr("viewbox") {
            None => {
                self.fail(el.at, "the `<svg>` needs a `viewBox`, such as \"0 0 960 400\"");
                None
            }
            Some(attr) => {
                let text = self.text_attr(el, "viewbox").unwrap_or_default();
                let n: Vec<f64> = text
                    .split([' ', ','])
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse().ok())
                    .collect();
                match n[..] {
                    [x, y, w, h] if w > 0.0 && h > 0.0 => Some(Rect { x, y, w, h }),
                    _ => {
                        self.fail(attr.at, "the `viewBox` is four numbers: x, y, width and height");
                        None
                    }
                }
            }
        };
        let mut nodes = Vec::new();
        for child in &el.children {
            match child {
                Child::El(g) if g.name == "g" => {
                    if g.attr("id").and_then(|a| a.value.literal()).is_none() {
                        self.fail(g.at, "every part of the drawing has a literal `id`");
                    }
                    if g.attr("anchor")
                        .and_then(|a| a.value.literal())
                        .is_none_or(|a| a.trim().is_empty())
                    {
                        self.fail(
                            g.at,
                            "every part of the drawing names itself with `anchor`, such as anchor=\"Approvals lane\", so comments can attach to it",
                        );
                    }
                    nodes.extend(self.node(g, &Inherit::default()));
                }
                Child::El(other) => self.fail(
                    other.at,
                    format!(
                        "put the `<{}>` inside a named part: `<g id=\"...\" anchor=\"...\">`",
                        other.name
                    ),
                ),
                Child::Text(t) if t.trim().is_empty() => {}
                Child::Text(_) | Child::Expr(..) => {
                    self.fail(el.inner.0, "text goes inside `<text>` in a part")
                }
            }
        }
        if nodes.is_empty() && self.problems.is_empty() {
            self.fail(el.at, "the drawing has no parts");
        }
        let view = view?;
        let drawing = Drawing { view, nodes };
        self.bounds(&drawing);
        Some(drawing)
    }

    fn node(&mut self, el: &El, inherit: &Inherit) -> Option<Node> {
        let id = el.attr("id").and_then(|a| match a.value.literal() {
            Some(s) => Some(s.to_string()),
            None => {
                let p = problem(self.source, a.at, "an `id` is a literal string");
                self.problems.push(p);
                None
            }
        });
        let (dx, dy) = (inherit.dx, inherit.dy);
        let node = match el.name.as_str() {
            "g" => {
                let mut allowed = vec!["id", "anchor", "transform"];
                allowed.extend(PAINT);
                allowed.extend(TEXT_STYLE);
                self.check_attrs(el, &allowed);
                let mut next = inherit.clone();
                next.paint = self.paint(el, inherit);
                next.size = self
                    .num(el, "fontsize", inherit.size.or(Some(f64::NAN)))
                    .filter(|n| !n.is_nan());
                if let Some(w) = self.text_attr(el, "fontweight") {
                    next.bold = Some(bold(&w));
                }
                if let Some(a) = self.align(el) {
                    next.align = Some(a);
                }
                if let Some(t) = self.text_attr(el, "transform") {
                    match translate(&t) {
                        Some((x, y)) => {
                            next.dx += x;
                            next.dy += y;
                        }
                        None => {
                            let at = el.attr("transform").map_or(el.at, |a| a.at);
                            self.fail(at, "a part moves only with `translate(x, y)`; draw rotated or scaled shapes in place");
                        }
                    }
                }
                let anchor = el.attr("anchor").and_then(|a| a.value.literal()).map(str::to_string);
                let mut children = Vec::new();
                for child in &el.children {
                    match child {
                        Child::El(e) => children.extend(self.node(e, &next)),
                        Child::Text(t) if t.trim().is_empty() => {}
                        _ => self.fail(el.inner.0, "text goes inside `<text>`"),
                    }
                }
                Node::Group { id: id.unwrap_or_default(), anchor, children }
            }
            "rect" => {
                self.shape_attrs(el, &["id", "x", "y", "width", "height", "rx", "ry"], false);
                let paint = self.paint(el, inherit);
                let (x, y) = (self.num(el, "x", Some(0.0))?, self.num(el, "y", Some(0.0))?);
                let (w, h) = (self.num(el, "width", None)?, self.num(el, "height", None)?);
                let rx = self.num(el, "rx", Some(0.0))?;
                let radius = self.num(el, "ry", Some(rx))?.max(rx).min(w.min(h) / 2.0).max(0.0);
                if w <= 0.0 || h <= 0.0 {
                    self.fail(el.at, "a `<rect>` has a width and height above zero");
                }
                self.visible(el, &paint, false);
                Node::Rect { id, x: x + dx, y: y + dy, w, h, radius, paint }
            }
            "ellipse" | "circle" => {
                let round = el.name == "circle";
                let keys: &[&str] =
                    if round { &["id", "cx", "cy", "r"] } else { &["id", "cx", "cy", "rx", "ry"] };
                self.shape_attrs(el, keys, false);
                let paint = self.paint(el, inherit);
                let (cx, cy) = (self.num(el, "cx", Some(0.0))?, self.num(el, "cy", Some(0.0))?);
                let (rx, ry) = if round {
                    let r = self.num(el, "r", None)?;
                    (r, r)
                } else {
                    (self.num(el, "rx", None)?, self.num(el, "ry", None)?)
                };
                self.visible(el, &paint, false);
                Node::Ellipse { id, cx: cx + dx, cy: cy + dy, rx: rx.abs(), ry: ry.abs(), paint }
            }
            "line" => {
                self.shape_attrs(el, &["id", "x1", "y1", "x2", "y2"], true);
                let paint = self.paint(el, inherit);
                let a = (self.num(el, "x1", Some(0.0))? + dx, self.num(el, "y1", Some(0.0))? + dy);
                let b = (self.num(el, "x2", Some(0.0))? + dx, self.num(el, "y2", Some(0.0))? + dy);
                self.visible(el, &paint, true);
                Node::Lines { id, points: vec![a, b], closed: false, paint }
            }
            "polyline" | "polygon" => {
                let closed = el.name == "polygon";
                self.shape_attrs(el, &["id", "points"], !closed);
                let paint = self.paint(el, inherit);
                let text = self.text_attr(el, "points").unwrap_or_default();
                let n: Vec<f64> = text
                    .split([' ', ',', '\n'])
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if n.len() < 4 || !n.len().is_multiple_of(2) {
                    self.fail(el.at, "`points` is pairs of numbers, at least two points");
                    return None;
                }
                let points = n.chunks(2).map(|p| (p[0] + dx, p[1] + dy)).collect();
                self.visible(el, &paint, !closed);
                Node::Lines { id, points, closed, paint }
            }
            "path" => {
                self.shape_attrs(el, &["id", "d"], true);
                let paint = self.paint(el, inherit);
                let d = self.text_attr(el, "d").unwrap_or_default();
                let segments = match path(&d, dx, dy) {
                    Ok(s) => s,
                    Err(m) => {
                        let at = el.attr("d").map_or(el.at, |a| a.at);
                        self.fail(at, m);
                        return None;
                    }
                };
                let open = !segments.iter().any(|s| matches!(s, Segment::Close));
                self.visible(el, &paint, open && paint.fill.is_none());
                Node::Path { id, segments, paint }
            }
            "text" => {
                let mut allowed = vec!["id", "x", "y", "fill"];
                allowed.extend(TEXT_STYLE);
                self.check_attrs(el, &allowed);
                let Some(id) = id else {
                    self.fail(
                        el.at,
                        "every `<text>` has a literal `id`, so it can be edited in place",
                    );
                    return None;
                };
                let color = match self.color(el, "fill") {
                    Some(Some(c)) => c,
                    Some(None) => {
                        self.fail(el.at, "a label has a color");
                        return None;
                    }
                    // A group's fill is for its shapes; a label without its own is in the text colour.
                    None => self.theme.text.clone(),
                };
                let mut content = String::new();
                for child in &el.children {
                    match child {
                        Child::Text(t) => content.push_str(t),
                        Child::Expr(at, e) => {
                            if let Some(v) = self.eval(*at, e, 0) {
                                match v {
                                    Val::Color(_) => self.fail(*at, "a color is not text"),
                                    v => content.push_str(&show(&v)),
                                }
                            }
                        }
                        Child::El(e) => self.fail(
                            e.at,
                            format!("`<{}>` inside a label: {}", e.name, nearest(&e.name)),
                        ),
                    }
                }
                let lines: Vec<String> = content.split('\n').map(str::to_string).collect();
                if content.trim().is_empty() {
                    self.fail(el.at, format!("the label `{id}` is empty"));
                }
                let size = self.num(el, "fontsize", Some(inherit.size.unwrap_or(14.0)))?;
                if size <= 0.0 {
                    self.fail(el.at, "`fontSize` is above zero");
                }
                let bold = self
                    .text_attr(el, "fontweight")
                    .map(|w| bold(&w))
                    .or(inherit.bold)
                    .unwrap_or(false);
                let align = self
                    .align(el)
                    .or_else(|| inherit.align.clone())
                    .unwrap_or_else(|| "start".into());
                let (x, y) = (self.num(el, "x", Some(0.0))?, self.num(el, "y", Some(0.0))?);
                let font = self.theme.body_font.clone();
                Node::Text(Label {
                    id,
                    x: x + dx,
                    y: y + dy,
                    lines,
                    font,
                    size,
                    bold,
                    align,
                    color,
                })
            }
            other => {
                self.fail(
                    el.at,
                    format!("`<{other}>` is not in the drawing vocabulary: {}", nearest(other)),
                );
                return None;
            }
        };
        if !matches!(el.name.as_str(), "g" | "text")
            && el.children.iter().any(|c| !matches!(c, Child::Text(t) if t.trim().is_empty()))
        {
            self.fail(
                el.inner.0,
                format!("a `<{}>` holds nothing; put its label in a `<text>` beside it", el.name),
            );
        }
        Some(node)
    }

    fn align(&mut self, el: &El) -> Option<String> {
        let a = self.text_attr(el, "textanchor")?;
        if matches!(a.as_str(), "start" | "middle" | "end") {
            Some(a)
        } else {
            let at = el.attr("textanchor").map_or(el.at, |x| x.at);
            self.fail(at, "`textAnchor` is start, middle or end");
            None
        }
    }

    fn shape_attrs(&mut self, el: &El, keys: &[&str], markers: bool) {
        let mut allowed: Vec<&str> = keys.to_vec();
        allowed.extend(PAINT);
        if markers {
            allowed.extend(MARKERS);
        }
        self.check_attrs(el, &allowed);
    }

    fn visible(&mut self, el: &El, paint: &Paint, line: bool) {
        // A colour that could not be read is reported already.
        let reported = !self.problems.is_empty();
        if reported && (el.attr("stroke").is_some() || (!line && el.attr("fill").is_some())) {
            return;
        }
        if line && paint.stroke.is_none() {
            self.fail(
                el.at,
                format!("the `<{}>` draws nothing: give it `stroke={{tokens.structure}}`", el.name),
            );
        } else if !line && paint.fill.is_none() && paint.stroke.is_none() {
            self.fail(
                el.at,
                format!(
                    "the `<{}>` draws nothing: give it a `fill` or a `stroke` from tokens",
                    el.name
                ),
            );
        }
    }

    /// Every part stays inside the viewBox, labels measured on the pack's fonts.
    fn bounds(&mut self, drawing: &Drawing) {
        let v = drawing.view;
        let slack = (v.w.max(v.h)) * 0.005;
        let mut outside = Vec::new();
        for part in &drawing.nodes {
            let Node::Group { id, .. } = part else { continue };
            let b = extent(part);
            if b.0 < v.x - slack
                || b.1 < v.y - slack
                || b.2 > v.x + v.w + slack
                || b.3 > v.y + v.h + slack
            {
                outside.push(id.clone());
            }
        }
        for id in outside {
            self.problems.push(Problem {
                line: 0,
                column: 0,
                message: format!(
                    "the part `{id}` reaches outside the viewBox {} {} {} {}",
                    v.x, v.y, v.w, v.h
                ),
            });
        }
    }
}

fn bold(weight: &str) -> bool {
    matches!(weight.trim(), "bold" | "bolder" | "600" | "700" | "800" | "900")
}

fn translate(t: &str) -> Option<(f64, f64)> {
    let inner = t.trim().strip_prefix("translate(")?.strip_suffix(')')?;
    let n: Vec<f64> = inner
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().ok())
        .collect::<Option<_>>()?;
    match n[..] {
        [x] => Some((x, 0.0)),
        [x, y] => Some((x, y)),
        _ => None,
    }
}

/// A number as a label shows it: whole numbers plain, others to two places.
fn show(v: &Val) -> String {
    match v {
        Val::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
        Val::Num(n) => {
            let s = format!("{n:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        Val::Str(s) | Val::Color(s) | Val::Cell(_, s) => s.clone(),
    }
}

/// Read path data into absolute segments: `M L H V C Q Z`, upper or lower case.
pub(crate) fn path(d: &str, dx: f64, dy: f64) -> Result<Vec<Segment>, String> {
    let mut out = Vec::new();
    let mut tokens = Vec::new();
    let mut num = String::new();
    let flush = |num: &mut String, tokens: &mut Vec<PathTok>| -> Result<(), String> {
        if !num.is_empty() {
            tokens.push(PathTok::Num(
                num.parse().map_err(|_| format!("`{num}` in the path is not a number"))?,
            ));
            num.clear();
        }
        Ok(())
    };
    for c in d.chars() {
        match c {
            c if c.is_ascii_alphabetic() && c != 'e' && c != 'E' => {
                flush(&mut num, &mut tokens)?;
                tokens.push(PathTok::Cmd(c));
            }
            '-' if !num.is_empty() && !num.ends_with(['e', 'E']) => {
                flush(&mut num, &mut tokens)?;
                num.push(c);
            }
            '.' if num.contains('.') => {
                flush(&mut num, &mut tokens)?;
                num.push(c);
            }
            c if c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E') => num.push(c),
            _ => flush(&mut num, &mut tokens)?,
        }
    }
    flush(&mut num, &mut tokens)?;
    let (mut x, mut y, mut sx, mut sy) = (0.0, 0.0, 0.0, 0.0);
    let mut i = 0;
    let mut cmd = None;
    while i < tokens.len() {
        if let PathTok::Cmd(c) = tokens[i] {
            cmd = Some(c);
            i += 1;
            if c.eq_ignore_ascii_case(&'z') {
                out.push(Segment::Close);
                (x, y) = (sx, sy);
                continue;
            }
        }
        let Some(c) = cmd else {
            return Err("path data starts with a command, such as `M`".into());
        };
        let arity = match c.to_ascii_uppercase() {
            'M' | 'L' => 2,
            'H' | 'V' => 1,
            'Q' => 4,
            'C' => 6,
            'A' => {
                return Err(
                    "arcs (`A`) are not in the vocabulary: use a curve (`C`) or an ellipse".into(),
                );
            }
            'S' | 'T' => {
                return Err(format!(
                    "`{c}` is not in the vocabulary: write the curve out with `C` or `Q`"
                ));
            }
            'Z' => return Err("numbers after `Z`".into()),
            _ => return Err(format!("`{c}` is not a path command")),
        };
        let mut n = [0.0; 6];
        for slot in n.iter_mut().take(arity) {
            match tokens.get(i) {
                Some(PathTok::Num(v)) => *slot = *v,
                _ => return Err(format!("`{c}` needs {arity} numbers")),
            }
            i += 1;
        }
        let rel = c.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let p = |k: usize| (n[k] + ox, n[k + 1] + oy);
        match c.to_ascii_uppercase() {
            'M' => {
                (x, y) = p(0);
                (sx, sy) = (x, y);
                out.push(Segment::Move(x + dx, y + dy));
                // Pairs after a move are lines.
                cmd = Some(if rel { 'l' } else { 'L' });
            }
            'L' => {
                (x, y) = p(0);
                out.push(Segment::Line(x + dx, y + dy));
            }
            'H' => {
                x = n[0] + if rel { x } else { 0.0 };
                out.push(Segment::Line(x + dx, y + dy));
            }
            'V' => {
                y = n[0] + if rel { y } else { 0.0 };
                out.push(Segment::Line(x + dx, y + dy));
            }
            'Q' => {
                let (a, b) = (p(0), p(2));
                out.push(Segment::Quad(a.0 + dx, a.1 + dy, b.0 + dx, b.1 + dy));
                (x, y) = b;
            }
            _ => {
                let (a, b, e) = (p(0), p(2), p(4));
                out.push(Segment::Cubic(
                    a.0 + dx,
                    a.1 + dy,
                    b.0 + dx,
                    b.1 + dy,
                    e.0 + dx,
                    e.1 + dy,
                ));
                (x, y) = e;
            }
        }
    }
    if !matches!(out.first(), Some(Segment::Move(..))) {
        return Err("path data starts with `M`".into());
    }
    Ok(out)
}

enum PathTok {
    Cmd(char),
    Num(f64),
}

/// A named part or a label of a drawing, and where it is on the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Spot {
    pub id: String,
    /// The name of a part, or the text of a label.
    pub text: String,
    pub rect: Rect,
    /// How a label is set; its size in points on the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<LabelLook>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LabelLook {
    pub size: f64,
    pub bold: bool,
    pub align: &'static str,
}

/// The parts and the labels of a drawing shown in `r`, in the page's inches, in drawing order.
pub fn spots(drawing: &Drawing, r: &Rect) -> (Vec<Spot>, Vec<Spot>) {
    let v = drawing.view;
    // The drawing is shown whole and in the middle of its box.
    let scale = (r.w / v.w).min(r.h / v.h);
    let (left, top) = (r.x + (r.w - v.w * scale) / 2.0, r.y + (r.h - v.h * scale) / 2.0);
    let place = |(x0, y0, x1, y1): (f64, f64, f64, f64)| Rect {
        x: left + (x0 - v.x) * scale,
        y: top + (y0 - v.y) * scale,
        w: (x1 - x0) * scale,
        h: (y1 - y0) * scale,
    };
    let parts = drawing.nodes.iter().filter_map(|node| match node {
        Node::Group { id, anchor: Some(anchor), .. } => {
            let bounds = extent(node);
            bounds.0.is_finite().then(|| Spot {
                id: id.clone(),
                text: anchor.clone(),
                rect: place(bounds),
                look: None,
            })
        }
        _ => None,
    });
    let labels = labels(drawing).into_iter().map(|l| Spot {
        id: l.id.clone(),
        text: l.lines.join("\n"),
        rect: place(extent(&Node::Text(l.clone()))),
        look: Some(LabelLook {
            size: l.size * scale * 72.0,
            bold: l.bold,
            align: match l.align.as_str() {
                "middle" => "center",
                "end" => "right",
                _ => "left",
            },
        }),
    });
    (parts.collect(), labels.collect())
}

/// A node's extent `(left, top, right, bottom)`, labels measured on the pack's fonts.
pub fn extent(node: &Node) -> (f64, f64, f64, f64) {
    let mut b = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut add = |x: f64, y: f64| {
        b.0 = b.0.min(x);
        b.1 = b.1.min(y);
        b.2 = b.2.max(x);
        b.3 = b.3.max(y);
    };
    match node {
        Node::Group { children, .. } => {
            for c in children {
                let e = extent(c);
                if e.0.is_finite() {
                    add(e.0, e.1);
                    add(e.2, e.3);
                }
            }
        }
        Node::Rect { x, y, w, h, .. } => {
            add(*x, *y);
            add(x + w, y + h);
        }
        Node::Ellipse { cx, cy, rx, ry, .. } => {
            add(cx - rx, cy - ry);
            add(cx + rx, cy + ry);
        }
        Node::Lines { points, .. } => points.iter().for_each(|p| add(p.0, p.1)),
        Node::Path { segments, .. } => {
            for s in segments {
                match *s {
                    Segment::Move(x, y) | Segment::Line(x, y) => add(x, y),
                    Segment::Quad(a, b, x, y) => {
                        add(a, b);
                        add(x, y);
                    }
                    Segment::Cubic(a, b, c, d, x, y) => {
                        add(a, b);
                        add(c, d);
                        add(x, y);
                    }
                    Segment::Close => {}
                }
            }
        }
        Node::Text(l) => {
            let (left, right) = label_span(l);
            let ascent = l.size * 0.8;
            add(left, l.y - ascent);
            add(
                right,
                l.y + l.size * fit::LINE_HEIGHT * (l.lines.len() as f64 - 1.0) + l.size * 0.25,
            );
        }
    }
    b
}

/// A label's left and right edges in drawing units.
pub fn label_span(l: &Label) -> (f64, f64) {
    let set = fit::Type { font: &l.font, size: l.size, bold: l.bold };
    let w = l.lines.iter().map(|line| fit::width(line, set) * 72.0).fold(0.0, f64::max);
    match l.align.as_str() {
        "middle" => (l.x - w / 2.0, l.x + w / 2.0),
        "end" => (l.x - w, l.x),
        _ => (l.x, l.x + w),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FLOW: &str = r#"import React from "react";

const W = 200
const H = 80;

export default function Flow({ rows, tokens }) {
  return (
    <svg viewBox="0 0 960 300">
      {/* Two steps and the hand-off between them. */}
      <g id="intake" anchor="Intake">
        <rect x={20} y={100} width={W} height={H} rx={8} fill={tokens.accent} />
        <text id="intake-label" x={20 + W / 2} y={145} textAnchor="middle" fill={tokens.background} fontWeight="bold">
          Intake
        </text>
      </g>
      <g id="approvals" anchor="Approvals lane" transform="translate(400, 0)">
        <rect x={20} y={100} width={W} height={80} rx={8} fill="none" stroke={tokens.structure} strokeWidth={2} />
        <text id="approvals-label" x={120} y={135} textAnchor="middle">Approvals{"\n"}{rows[1][1]} days</text>
      </g>
      <g id="handoff" anchor="Hand-off">
        <line x1={220} y1={140} x2={420} y2={140} stroke={tokens.muted} strokeWidth={2} markerEnd="arrow" />
        <path d="M 640 140 C 700 140 700 60 760 60 L 900 60" stroke={tokens.series2} fill="none" />
      </g>
    </svg>
  );
}
"#;

    fn rows() -> Vec<Vec<Value>> {
        vec![vec![json!("Step"), json!("Days")], vec![json!("Approvals"), json!(4)]]
    }

    fn errors(source: &str) -> Vec<String> {
        compile(source, &Theme::neutral(), Some(&rows()))
            .unwrap_err()
            .into_iter()
            .map(|p| p.to_string())
            .collect()
    }

    fn wrap(parts: &str) -> String {
        format!("export default () => (<svg viewBox=\"0 0 100 100\">{parts}</svg>);")
    }

    #[test]
    fn reads_a_flow_with_tokens_rows_and_consts() {
        let d = compile(FLOW, &Theme::neutral(), Some(&rows())).unwrap();
        assert_eq!(d.view, Rect { x: 0.0, y: 0.0, w: 960.0, h: 300.0 });
        assert_eq!(
            anchors(&d),
            vec![("intake", "Intake"), ("approvals", "Approvals lane"), ("handoff", "Hand-off")]
        );
        let labels = labels(&d);
        assert_eq!(labels[0].x, 120.0);
        assert!(labels[0].bold);
        assert_eq!(labels[0].color, "#ffffff");
        assert_eq!(labels[0].lines, vec!["Intake"]);
        assert_eq!(labels[1].lines, vec!["Approvals", "4 days"]);
        // The translate is baked in.
        assert_eq!(labels[1].x, 520.0);
        let Node::Group { children, .. } = &d.nodes[1] else { panic!() };
        let Node::Rect { x, paint, .. } = &children[0] else { panic!() };
        assert_eq!(*x, 420.0);
        assert_eq!(paint.fill, None);
        assert_eq!(paint.stroke.as_deref(), Some("#3d3d38"));
        let Node::Group { children, .. } = &d.nodes[2] else { panic!() };
        let Node::Lines { paint, .. } = &children[0] else { panic!() };
        assert!(paint.arrow_end && !paint.arrow_start);
        let Node::Path { segments, paint, .. } = &children[1] else { panic!() };
        assert_eq!(segments.len(), 3);
        assert_eq!(paint.stroke.as_deref(), Some("#8aa9c8"));
    }

    #[test]
    fn refuses_what_is_outside_the_contract_with_the_nearest_form() {
        let e = errors(&wrap(
            r##"<g id="a" anchor="A"><rect width={10} height={10} fill="#ff0000"/></g>"##,
        ));
        assert!(e[0].contains("tokens.accent"), "{e:?}");
        let e = errors(&wrap(r#"<g id="a" anchor="A"><text x={1} y={10}>Hi</text></g>"#));
        assert!(e[0].contains("literal `id`"), "{e:?}");
        let e = errors(&wrap(r#"<rect width={10} height={10} fill={tokens.accent}/>"#));
        assert!(e[0].contains("named part"), "{e:?}");
        let e =
            errors(&wrap(r#"<g id="a"><rect width={10} height={10} fill={tokens.accent}/></g>"#));
        assert!(e[0].contains("anchor"), "{e:?}");
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><text id="t" y={10}>A<tspan>B</tspan></text></g>"#,
        ));
        assert!(e[0].contains("{\"\\n\"}"), "{e:?}");
        let e = errors(&wrap(r#"<g id="a" anchor="A"><foreignObject/></g>"#));
        assert!(e[0].contains("use `<text>`"), "{e:?}");
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><path d="M 0 0 A 5 5 0 0 1 10 10" stroke={tokens.text}/></g>"#,
        ));
        assert!(e[0].contains("`C`"), "{e:?}");
        let e = errors(&wrap(r#"<g id="a" anchor="A"><line x2={10} y2={10}/></g>"#));
        assert!(e[0].contains("draws nothing"), "{e:?}");
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><rect width={10} height={10} fill={tokens.pink}/></g>"#,
        ));
        assert!(e[0].contains("not a color of the pack"), "{e:?}");
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><rect width={W} height={10} fill={tokens.accent}/></g>"#,
        ));
        assert!(e[0].contains("`W` is not declared"), "{e:?}");
        let e = errors(&wrap(r#"<g id="a" anchor="A">{items.map(i => <rect/>)}</g>"#));
        assert!(e[0].contains("no loops"), "{e:?}");
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><rect width={10} height={10} fill={tokens.accent} style="x"/></g>"#,
        ));
        assert!(e[0].contains("own attribute"), "{e:?}");
        let e =
            errors(&wrap(r#"<g id="a" anchor="A"><text id="t" y={10}>{rows[9][0]}</text></g>"#));
        assert!(e[0].contains("outside the rows"), "{e:?}");
        let e = errors("import x from \"./x\";\n<svg viewBox=\"0 0 1 1\"></svg>");
        assert!(e[0].starts_with("line 1, column 1"), "{e:?}");
    }

    #[test]
    fn cells_keep_their_text_in_labels() {
        let rows = vec![vec![json!("Zip"), json!("Rate")], vec![json!("02139"), json!("1.50")]];
        let source = wrap(
            r#"<g id="a" anchor="A"><text id="t" y={20} fontSize={4}>{rows[1][0]} {rows[1][1] + "%"} {rows[1][1] * 2}</text></g>"#,
        );
        let d = compile(&source, &Theme::neutral(), Some(&rows)).unwrap();
        assert_eq!(labels(&d)[0].lines, vec!["02139 1.50% 3"]);
    }

    #[test]
    fn checks_ids_and_bounds() {
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><text id="t" y={10}>A</text></g><g id="b" anchor="B"><text id="t" y={20}>B</text></g>"#,
        ));
        assert!(e.iter().any(|m| m.contains("`t` is used twice")), "{e:?}");
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><rect x={50} width={80} height={10} fill={tokens.accent}/></g>"#,
        ));
        assert!(e[0].contains("`a` reaches outside"), "{e:?}");
        // A long label measured on the fonts runs past the edge.
        let e = errors(&wrap(
            r#"<g id="a" anchor="A"><text id="t" x={10} y={20}>A label far too long for this</text></g>"#,
        ));
        assert!(e[0].contains("outside the viewBox"), "{e:?}");
    }

    #[test]
    fn problems_carry_their_line() {
        let source = "export default () => (\n  <svg viewBox=\"0 0 100 100\">\n    <g id=\"a\" anchor=\"A\">\n      <circle r={5} cx={5} cy={5} fill=\"red\"/>\n    </g>\n  </svg>\n);";
        let p = compile(source, &Theme::neutral(), None).unwrap_err();
        assert_eq!((p[0].line, p[0].column), (4, 35), "{p:?}");
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn set_label_rewrites_only_that_label() {
        let out = set_label(FLOW, "intake-label", "Intake and triage").unwrap();
        assert!(out.contains(">Intake and triage</text>"));
        assert_eq!(
            out.len(),
            FLOW.len()
                - FLOW
                    .find("\n          Intake\n        ")
                    .map(|_| "\n          Intake\n        ".len())
                    .unwrap()
                + "Intake and triage".len()
        );
        let d = compile(&out, &Theme::neutral(), Some(&rows())).unwrap();
        assert_eq!(labels(&d)[0].lines, vec!["Intake and triage"]);
        let out = set_label(&out, "approvals-label", "Approvals\n{fast}").unwrap();
        let d = compile(&out, &Theme::neutral(), Some(&rows())).unwrap();
        assert_eq!(labels(&d)[1].lines, vec!["Approvals", "{fast}"]);
        let out = set_label(&out, "approvals-label", "A\r\nB\tC\u{8}").unwrap();
        let d = compile(&out, &Theme::neutral(), Some(&rows())).unwrap();
        assert_eq!(labels(&d)[1].lines, vec!["A\r", "B\tC\u{8}"]);
        assert!(set_label(FLOW, "nope", "x").is_err());
        assert!(from_data(FLOW, "approvals-label") && !from_data(FLOW, "intake-label"));
        // Through a `const` too.
        let named = "const DAYS = rows[1][1];\nexport default () => (<svg viewBox=\"0 0 9 9\">\
                     <g id=\"a\" anchor=\"A\"><text id=\"d\">{DAYS}</text></g></svg>);";
        assert!(from_data(named, "d"));
    }

    #[test]
    fn parts_and_labels_have_a_place_on_the_page() {
        let d = compile(FLOW, &Theme::neutral(), Some(&rows())).unwrap();
        // Twice as tall as the drawing needs: it is shown in the middle.
        let r = Rect { x: 1.0, y: 1.0, w: 9.6, h: 6.0 };
        let (parts, labels) = spots(&d, &r);
        assert_eq!(parts.len(), anchors(&d).len());
        assert_eq!(labels.len(), super::labels(&d).len());
        for s in parts.iter().chain(&labels) {
            assert!(s.rect.x >= 1.0 && s.rect.x + s.rect.w <= 10.6, "{s:?}");
            assert!(s.rect.y >= 2.5 && s.rect.y + s.rect.h <= 5.5, "{s:?}");
        }
        let (label, drawn) = (&labels[0], super::labels(&d)[0].clone());
        assert_eq!(label.text, drawn.lines.join("\n"));
        assert!((label.look.as_ref().unwrap().size - drawn.size * 0.72).abs() < 1e-9);
    }
}
