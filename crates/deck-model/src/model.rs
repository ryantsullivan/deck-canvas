//! The slide model: what a deck folder holds, as Rust types.
//!
//! A deck is a folder (`decks/q1.deck/`):
//!
//! ```text
//! deck.json            title, pack, slide order, skipped slides, Claude's edit mode, review state
//! slides/<id>.html     one slide: its layout and its elements, each with a stable id
//! slides/<id>.json     the same as version 1 wrote it: read, and written as HTML at the next save
//! notes/<id>.md        the slide's speaker notes
//! comments/<id>.json   one file per comment thread
//! suggestions/<id>.json
//! facts.json           optional numbers the slides cite
//! build/               exports, git-ignored
//! ```
//!
//! Every type keeps fields it does not know in `extra`, and an element of a type this version does
//! not know is kept whole ([`Body::Unknown`]), so a file written by a newer version, or edited by
//! hand, loses nothing when this version saves it. A new value of a closed list (an edit mode, a
//! review state, a chart kind) bumps [`FORMAT_VERSION`], and a deck with a newer format opens
//! read-only. Unknown keys are kept on the deck, on each slide and on each element; objects nested
//! inside an element (a box, a connector end, chart data) follow the format version instead.

pub use crate::connector::Side;
use crate::relayout::untouched;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The version of the deck file format. A deck with a newer version opens read-only. Version 1 kept
/// slides as JSON.
pub const FORMAT_VERSION: u32 = 2;

/// Fields a type does not model, kept as they are and in their order.
pub type Extra = serde_json::Map<String, Value>;

/// `deck.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deck {
    #[serde(default = "format_version")]
    pub version: u32,
    pub title: String,
    /// The governing thought: the one sentence the whole deck argues, which its titles carry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought: Option<String>,
    /// The brand pack (kit) the deck is built on, and the version that built it.
    pub pack: PackRef,
    /// Slide ids in order. Each names `slides/<id>.html`.
    pub slides: Vec<String>,
    /// Slides kept in the deck but left out of presenting and export.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// How Claude's edits land.
    #[serde(default)]
    pub mode: EditMode,
    #[serde(default)]
    pub review: ReviewState,
    /// `present` (notes expected on every slide) or `preread` (pages must stand alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn format_version() -> u32 {
    FORMAT_VERSION
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// How Claude's edits land on a slide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditMode {
    /// Direct edits on new slides; suggestions once a slide has content or the deck is in review.
    #[default]
    Auto,
    /// Every Claude edit is a suggestion.
    Suggest,
    /// Every Claude edit is direct.
    Direct,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewState {
    #[default]
    Draft,
    InReview,
    Approved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Purpose {
    Present,
    Preread,
}

/// `slides/<id>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slide {
    pub id: String,
    /// A layout of the deck's pack, such as `exhibit-rail`.
    pub layout: String,
    #[serde(default)]
    pub elements: Vec<Element>,
    /// A transition into this slide, played in the canvas and the HTML export.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<Transition>,
    /// The slide's own style rules, for the elements that stand in rows, columns and grids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
    /// The classes and styles of the page itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub style: Extra,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Slide {
    pub fn new(id: impl Into<String>, layout: impl Into<String>, elements: Vec<Element>) -> Self {
        Self {
            id: id.into(),
            layout: layout.into(),
            elements,
            transition: None,
            css: None,
            class: None,
            style: Extra::new(),
            extra: Extra::new(),
        }
    }

    /// The slide's action title: the text of its element in the `title` zone, or of its first `h1`.
    /// An empty box there is no title.
    pub fn title(&self) -> Option<&str> {
        let mut there = self.all_elements().filter(|e| e.is_title());
        there.find_map(|e| e.text().filter(|_| !untouched(e)))
    }

    /// What is wrong with the slide, for check to report: its faults, and elements this version
    /// cannot read. Each is one plain sentence.
    pub fn problems(&self) -> Vec<String> {
        let mut out = self.faults();
        for e in self.all_elements() {
            match &e.body {
                Body::Unknown { kind, problem: None, .. } => out.push(format!(
                    "Element `{}` is a `{kind}`, which this version cannot show; it is kept as it is.",
                    e.id
                )),
                Body::Unknown { kind, problem: Some(p), .. } => {
                    out.push(format!("Element `{}` ({kind}) could not be read: {p}.", e.id))
                }
                _ => {}
            }
        }
        out
    }

    /// The problems no slide should be written with: an id used twice, or a box with no size. An
    /// element a newer version wrote is not one, so the rest of its slide can still be edited.
    pub fn faults(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for e in self.all_elements() {
            if !seen.insert(e.id.as_str()) {
                out.push(format!(
                    "Element id `{}` is used twice; give one of them a new id.",
                    e.id
                ));
            }
            if let Some(r#box) = e.place.own_box()
                && ![r#box.x, r#box.y, r#box.w, r#box.h].iter().all(|n| n.is_finite())
            {
                out.push(format!("Element `{}` has a box that is not a finite size.", e.id));
            }
        }
        out
    }

    /// Every element, including those inside groups, depth first.
    pub fn all_elements(&self) -> impl Iterator<Item = &Element> {
        let mut stack: Vec<&Element> = self.elements.iter().rev().collect();
        std::iter::from_fn(move || {
            let next = stack.pop()?;
            stack.extend(next.children().iter().rev());
            Some(next)
        })
    }

    /// The element with `id`, inside groups too.
    pub fn element(&self, id: &str) -> Option<&Element> {
        self.all_elements().find(|e| e.id == id)
    }

    /// The element with `id`, inside groups too.
    pub fn element_mut(&mut self, id: &str) -> Option<&mut Element> {
        fn find<'a>(elements: &'a mut [Element], id: &str) -> Option<&'a mut Element> {
            for e in elements {
                if e.id == id {
                    return Some(e);
                }
                if let Some(found) = e.children_mut().and_then(|c| find(c, id)) {
                    return Some(found);
                }
            }
            None
        }
        find(&mut self.elements, id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    /// `fade`, `push` or `none`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u32>,
}

/// One thing on a slide.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Stable for the element's life: comments, suggestions and Claude's edits address it by id.
    pub id: String,
    /// A name people use for it ("the Approvals lane"), for comments and the outline.
    pub name: Option<String>,
    pub place: Place,
    pub body: Body,
    /// The HTML tag it is written with, when that is not the usual one of its type.
    pub tag: Option<String>,
    /// Its classes, for the style rules of the slide and the house.
    pub class: Option<String>,
    /// Overrides of the zone's style, mostly by token name (`color: accent`, `size: body-sm`), and
    /// any other style by its CSS name (`flex: 1`).
    pub style: Extra,
    /// Shown one by one when presenting: the step on which it appears.
    pub build: Option<u32>,
    /// Fields this version does not model (or whose value it cannot read), kept as they are.
    pub extra: Extra,
}

impl Serialize for Element {
    // Written in a fixed order: id, name, place, type and body fields, style, build, then the
    // fields this version does not model. A key is written once: `extra` never repeats one.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeMap};
        let mut out = serde_json::Map::new();
        out.insert("id".into(), Value::String(self.id.clone()));
        if let Some(name) = &self.name {
            out.insert("name".into(), Value::String(name.clone()));
        }
        match &self.place {
            Place::Zone { zone, r#box } => {
                out.insert("zone".into(), Value::String(zone.clone()));
                if let Some(r) = r#box {
                    out.insert("box".into(), serde_json::to_value(r).map_err(S::Error::custom)?);
                }
            }
            Place::Box { r#box } => {
                out.insert("box".into(), serde_json::to_value(r#box).map_err(S::Error::custom)?);
            }
            Place::Flow { moved: Some(at) } => {
                out.insert("moved".into(), serde_json::to_value(at).map_err(S::Error::custom)?);
            }
            Place::Flow { moved: None } | Place::Unplaced => {}
        }
        for (key, value) in [("tag", &self.tag), ("class", &self.class)] {
            if let Some(value) = value {
                out.insert(key.into(), Value::String(value.clone()));
            }
        }
        match &self.body {
            Body::Unknown { kind, fields, .. } => {
                out.insert("type".into(), Value::String(kind.clone()));
                for (k, v) in fields {
                    out.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
            body => {
                let body = serde_json::to_value(body).map_err(S::Error::custom)?;
                for (k, v) in body.as_object().into_iter().flatten() {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
        if !self.style.is_empty() {
            out.insert(
                "style".into(),
                serde_json::to_value(&self.style).map_err(S::Error::custom)?,
            );
        }
        if let Some(build) = self.build {
            out.insert("build".into(), Value::from(build));
        }
        // A stray key that the current type owns would be read back as one of its fields.
        let owned = match &self.body {
            Body::Unknown { .. } => &[][..],
            body => Body::fields(body.kind()),
        };
        for (k, v) in &self.extra {
            if !owned.contains(&k.as_str()) {
                out.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        let mut map = serializer.serialize_map(Some(out.len()))?;
        for (k, v) in &out {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Element {
    // Read field by field rather than with serde's `flatten`, which would copy the fields that
    // `place` and `body` read into `extra` too. A shared field whose value this version cannot
    // read stays in `extra` as it is; a known type with bad fields is an error.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let mut map = serde_json::Map::<String, Value>::deserialize(deserializer)?;
        let Some(Value::String(id)) = map.shift_remove("id") else {
            return Err(D::Error::custom("every element needs a string `id`"));
        };
        let Some(Value::String(kind)) = map.shift_remove("type") else {
            return Err(D::Error::custom(format!("element `{id}` needs a string `type`")));
        };
        let known = Body::TYPES.contains(&kind.as_str());

        /// Take `key` from the map when it reads as a `T`; otherwise leave it there.
        fn take<T: serde::de::DeserializeOwned>(
            map: &mut serde_json::Map<String, Value>,
            key: &str,
        ) -> Option<T> {
            let value = serde_json::from_value(map.get(key)?.clone()).ok()?;
            map.shift_remove(key);
            Some(value)
        }
        let name = take::<String>(&mut map, "name");
        let place = if let Some(zone) = take::<String>(&mut map, "zone") {
            Place::Zone { zone, r#box: take::<Rect>(&mut map, "box") }
        } else if let Some(r#box) = take::<Rect>(&mut map, "box") {
            Place::Box { r#box }
        } else if known && kind != "connector" {
            Place::Flow { moved: take::<Moved>(&mut map, "moved") }
        } else {
            Place::Unplaced
        };
        let tag = take::<String>(&mut map, "tag");
        let class = take::<String>(&mut map, "class");
        let style = take::<Extra>(&mut map, "style").unwrap_or_default();
        let build = take::<u32>(&mut map, "build");

        let body_keys: Vec<String> = if known {
            Body::fields(&kind)
                .iter()
                .filter(|k| map.contains_key(**k))
                .map(|k| k.to_string())
                .collect()
        } else {
            // An unknown type owns every key that is not a shared one.
            map.keys().filter(|k| !SHARED_KEYS.contains(&k.as_str())).cloned().collect()
        };
        let mut fields = serde_json::Map::new();
        for k in body_keys {
            if let Some(v) = map.shift_remove(&k) {
                fields.insert(k, v);
            }
        }
        let body = if known {
            let mut tagged = fields.clone();
            tagged.insert("type".into(), Value::String(kind.clone()));
            // A known type with a value this version cannot read (a chart kind from a newer
            // version, a typo) is kept as it is and reported, so the rest of the slide still opens.
            serde_json::from_value(Value::Object(tagged)).unwrap_or_else(|e| Body::Unknown {
                kind,
                fields,
                problem: Some(e.to_string()),
            })
        } else {
            Body::Unknown { kind, fields, problem: None }
        };
        Ok(Element { id, name, place, body, tag, class, style, build, extra: map })
    }
}

/// The keys every element type shares.
const SHARED_KEYS: &[&str] =
    &["id", "name", "zone", "box", "moved", "type", "tag", "class", "style", "build"];

impl Element {
    /// Whether this is the element `id`, or a group that holds it at any depth.
    pub fn holds(&self, id: &str) -> bool {
        self.id == id || self.children().iter().any(|c| c.holds(id))
    }

    /// An element with nothing but its id, place and body.
    pub fn new(id: impl Into<String>, place: Place, body: Body) -> Self {
        Element {
            id: id.into(),
            name: None,
            place,
            body,
            tag: None,
            class: None,
            style: Extra::new(),
            build: None,
            extra: Extra::new(),
        }
    }

    /// The elements inside this one: those of a group, or of a box.
    pub fn children(&self) -> &[Element] {
        match &self.body {
            Body::Group { children } | Body::Box { children, .. } => children,
            _ => &[],
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Element>> {
        match &mut self.body {
            Body::Group { children } | Body::Box { children, .. } => Some(children),
            _ => None,
        }
    }

    /// Whether it is where the slide's title goes.
    pub fn is_title(&self) -> bool {
        self.place.zone() == Some("title") || self.tag.as_deref() == Some("h1")
    }

    /// The element's text, for elements that have one.
    pub fn text(&self) -> Option<&str> {
        match &self.body {
            Body::Text { text } | Body::Placeholder { text } => Some(text),
            Body::Shape { text, .. } => text.as_deref(),
            _ => None,
        }
    }
}

/// Where an element sits: in a zone of the slide's layout (how Claude places content), or in an
/// exact box in inches on the 13.333 by 7.5 inch page. A drag gives an element of a zone a box and
/// keeps the zone, so a title moved a little is still the title and still looks like one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Place {
    Zone {
        zone: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        r#box: Option<Rect>,
    },
    Box {
        r#box: Rect,
    },
    /// Where the rows, columns and grids of what holds it put it. One a person dragged away has a
    /// place of its own.
    #[serde(skip)]
    Flow {
        moved: Option<Moved>,
    },
    /// A connector, which runs between its ends, or an element of an unknown type whose place this
    /// version cannot read; that one is drawn nowhere, and its fields stay in `extra`.
    #[serde(skip)]
    Unplaced,
}

impl Place {
    pub fn zone(&self) -> Option<&str> {
        match self {
            Place::Zone { zone, .. } => Some(zone),
            _ => None,
        }
    }

    /// The box the element was given, when it does not fill its place in a zone.
    pub fn own_box(&self) -> Option<&Rect> {
        match self {
            Place::Box { r#box } | Place::Zone { r#box: Some(r#box), .. } => Some(r#box),
            Place::Flow { moved: Some(moved) } => Some(&moved.at),
            _ => None,
        }
    }

    pub fn own_box_mut(&mut self) -> Option<&mut Rect> {
        match self {
            Place::Box { r#box } | Place::Zone { r#box: Some(r#box), .. } => Some(r#box),
            Place::Flow { moved: Some(moved) } => Some(&mut moved.at),
            _ => None,
        }
    }

    /// Put the element in a box, keeping the zone or the row it belongs to.
    pub fn put(&mut self, at: Rect) {
        match self {
            Place::Zone { r#box, .. } => *r#box = Some(at),
            Place::Flow { moved } => {
                let closed = moved.is_some_and(|m| m.closed);
                *moved = Some(Moved { at, closed });
            }
            place => *place = Place::Box { r#box: at },
        }
    }
}

/// A rectangle in inches from the page's top left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where an element of a row, column or grid was dragged to. Its old place stays empty, or closes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    #[serde(flatten)]
    pub at: Rect,
    /// The others have filled the place it left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
}

/// What an element is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Body {
    /// Text in the light markup.
    Text {
        text: String,
    },
    /// A preset shape, optionally holding text.
    Shape {
        shape: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// A line or arrow between two elements (by id) or two points; it needs no place of its own.
    Connector {
        from: End,
        to: End,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arrow: Option<String>,
        /// The sides it leaves and meets; without them, the two that face each other.
        #[serde(default, rename = "fromSide", skip_serializing_if = "Option::is_none")]
        from_side: Option<Side>,
        #[serde(default, rename = "toSide", skip_serializing_if = "Option::is_none")]
        to_side: Option<Side>,
        /// A word at its start, such as the answer that takes this way.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// A picture from the repo, by path relative to the deck folder.
    Image {
        src: String,
        alt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fit: Option<String>,
    },
    /// An icon from the pack's set, by name.
    Icon {
        icon: String,
    },
    Table(Table),
    Chart(Chart),
    /// A drawing module Claude writes (`diagrams/<module>.jsx`), with an optional CSV of rows.
    Diagram {
        module: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<String>,
        /// A short hash of the module as last written by a tool, so open pages see the change.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
    },
    /// Elements that move as one. Each keeps its own box on the page; the group's place is where
    /// the bounds of those boxes go, so moving or resizing the group touches only its place.
    Group {
        children: Vec<Element>,
    },
    /// A box that arranges what it holds by its styles: in rows, columns or a grid.
    Box {
        #[serde(default)]
        children: Vec<Element>,
        /// Its outline, when it is not a rectangle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape: Option<String>,
    },
    /// A live block of another canvas's file: the engine's embed reference.
    Embed {
        kind: String,
        src: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<String>,
    },
    /// A visible gap where a fact is missing. Check flags it and export warns until it is filled.
    Placeholder {
        text: String,
    },
    /// An element this version cannot read: a type it does not know, or a known type with a
    /// value it cannot read. Its type and fields are written back unchanged, and it is drawn as a
    /// placeholder.
    #[serde(skip)]
    Unknown {
        kind: String,
        fields: serde_json::Map<String, Value>,
        /// Why a known type could not be read; `None` for a type this version does not know.
        problem: Option<String>,
    },
}

impl Body {
    /// The element types this version knows.
    pub const TYPES: &[&str] = &[
        "text",
        "shape",
        "connector",
        "image",
        "icon",
        "table",
        "chart",
        "diagram",
        "group",
        "box",
        "embed",
        "placeholder",
    ];

    /// The body's `type`.
    pub fn kind(&self) -> &str {
        match self {
            Body::Text { .. } => "text",
            Body::Shape { .. } => "shape",
            Body::Connector { .. } => "connector",
            Body::Image { .. } => "image",
            Body::Icon { .. } => "icon",
            Body::Table(_) => "table",
            Body::Chart(_) => "chart",
            Body::Diagram { .. } => "diagram",
            Body::Group { .. } => "group",
            Body::Box { .. } => "box",
            Body::Embed { .. } => "embed",
            Body::Placeholder { .. } => "placeholder",
            Body::Unknown { kind, .. } => kind,
        }
    }

    /// The keys a body of `kind` uses, besides `type`.
    pub fn fields(kind: &str) -> &'static [&'static str] {
        match kind {
            "text" | "placeholder" => &["text"],
            "shape" => &["shape", "text"],
            "connector" => &["from", "to", "arrow", "fromSide", "toSide", "label"],
            "image" => &["src", "alt", "fit"],
            "icon" => &["icon"],
            "table" => &["rows", "header", "widths"],
            "chart" => &[
                "chart",
                "data",
                "units",
                "highlight",
                "exhibit",
                "source",
                "labels",
                "sort",
                "targets",
                "growth",
                "secondScale",
                "lineUnits",
            ],
            "diagram" => &["module", "rows", "rev"],
            "group" => &["children"],
            "box" => &["children", "shape"],
            "embed" => &["kind", "src", "view"],
            _ => &[],
        }
    }
}

/// One end of a connector.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum End {
    Element { element: String },
    Point { x: f64, y: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    /// Rows of cell text in the light markup; the first row is the header when `header` is true.
    pub rows: Vec<Vec<Cell>>,
    #[serde(default = "yes")]
    pub header: bool,
    /// Column widths as shares of the table's width; widths come from content when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widths: Option<Vec<f64>>,
}

/// A cell of a table: its words in the light markup, and how it looks when that is not as the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    pub look: Option<Box<CellLook>>,
}

/// What a cell says about itself besides its words.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub style: Extra,
    /// How many columns and rows it takes, when more than one. What it covers stays an empty cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub across: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down: Option<u16>,
    /// It heads its row, or its column below the first row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub head: bool,
    /// The classes and styles of its row, on the first cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowLook>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "Extra::is_empty")]
    pub style: Extra,
}

impl Cell {
    /// Its look, for changing it.
    pub fn look_mut(&mut self) -> &mut CellLook {
        self.look.get_or_insert_default()
    }
}

impl Table {
    /// New words for its cells. Each cell keeps its look, and new rows and columns take the look of
    /// the ones before them.
    pub fn refill(&mut self, rows: Vec<Vec<String>>) {
        let old = std::mem::take(&mut self.rows);
        let first = usize::from(self.header);
        let look = |r: usize, c: usize| {
            // A new row looks like the last one, unless that is the header.
            let from =
                if r < old.len() { r } else { old.len().checked_sub(1).filter(|l| *l >= first)? };
            let row = &old[from];
            let mut look = row.get(c).or(row.last())?.look.clone()?;
            if r >= old.len() || c >= row.len() {
                (look.across, look.down) = (None, None);
            }
            Some(look)
        };
        let cell = |r: usize, (c, text): (usize, String)| Cell { text, look: look(r, c) };
        self.rows = rows
            .into_iter()
            .enumerate()
            .map(|(r, row)| row.into_iter().enumerate().map(|at| cell(r, at)).collect())
            .collect();
        self.uncover();
    }

    /// A cell that reaches over words, or past the table, is as large as one again, so that all the
    /// words are seen.
    fn uncover(&mut self) {
        let high = self.rows.len();
        let mut covered: HashSet<(usize, usize)> = HashSet::new();
        for r in 0..high {
            for c in 0..self.rows[r].len() {
                let span = |look: &CellLook| {
                    let many = |n: Option<u16>| usize::from(n.unwrap_or(1).max(1));
                    (many(look.down), many(look.across))
                };
                let (down, across) = self.rows[r][c].look.as_deref().map_or((1, 1), span);
                if covered.contains(&(r, c)) || (down, across) == (1, 1) {
                    continue;
                }
                let under: Vec<(usize, usize)> = (r..r + down)
                    .flat_map(|i| (c..c + across).map(move |j| (i, j)))
                    .filter(|at| *at != (r, c))
                    .collect();
                let free = |(i, j): &(usize, usize)| {
                    self.rows.get(*i).and_then(|row| row.get(*j)).is_some_and(|c| c.text.is_empty())
                };
                if under.iter().all(free) {
                    covered.extend(under);
                } else {
                    let look = self.rows[r][c].look_mut();
                    (look.across, look.down) = (None, None);
                }
            }
        }
    }
}

impl std::ops::Deref for Cell {
    type Target = String;

    fn deref(&self) -> &String {
        &self.text
    }
}

impl std::ops::DerefMut for Cell {
    fn deref_mut(&mut self) -> &mut String {
        &mut self.text
    }
}

impl<T: Into<String>> From<T> for Cell {
    fn from(text: T) -> Self {
        Cell { text: text.into(), look: None }
    }
}

impl Serialize for Cell {
    // Words alone are a string, as they always were.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Full<'a> {
            text: &'a str,
            #[serde(flatten)]
            look: &'a CellLook,
        }
        match &self.look {
            Some(look) if **look != CellLook::default() => {
                Full { text: &self.text, look }.serialize(serializer)
            }
            _ => serializer.serialize_str(&self.text),
        }
    }
}

impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        match Value::deserialize(deserializer)? {
            Value::String(text) => Ok(text.into()),
            Value::Object(mut map) => {
                let Some(Value::String(text)) = map.shift_remove("text") else {
                    return Err(D::Error::custom("a cell needs a string `text`"));
                };
                let look: CellLook =
                    serde_json::from_value(Value::Object(map)).map_err(D::Error::custom)?;
                let look = (look != CellLook::default()).then(|| Box::new(look));
                Ok(Cell { text, look })
            }
            _ => Err(D::Error::custom("a cell is a string, or an object with a `text`")),
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chart {
    pub chart: ChartKind,
    /// The data: inline rows (the first row is the header: category, then one column per series),
    /// or a CSV file in the repo.
    pub data: ChartData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<String>,
    /// Categories or points to highlight, by category name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlight: Vec<String>,
    /// The exhibit title with its period, such as "Hours saved per quarter, 2026".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exhibit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Label the points directly instead of with a legend.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub labels: bool,
    /// The order of the categories, by value; without it they keep the order of the rows. Lines,
    /// areas, waterfalls, scatters and bubbles always do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<Sort>,
    /// For columns and a line: whether the line has a scale of its own. Without it, it does when its
    /// values are far from the columns' in size, or have units of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_scale: Option<bool>,
    /// The units of a line with a scale of its own. Without them its numbers stand bare, as nothing
    /// says that a ratio counts what the columns do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_units: Option<String>,
    /// Lines across the plot at a value, such as a target or a limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<TargetLine>,
    /// Arrows that say how much a value changed from one category to another.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub growth: Vec<Growth>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    Ascending,
    Descending,
}

/// A line across a chart's plot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetLine {
    /// Where the line stands on the value axis; in percent on a chart to 100%.
    pub value: f64,
    /// What it is; "Target" when left out. The value is written with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A growth arrow between two categories.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Growth {
    pub from: String,
    pub to: String,
    /// The series it compares; the first when left out, or the whole bar of a stacked chart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// Words in place of the computed change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartKind {
    Column,
    Bar,
    StackedColumn,
    StackedBar,
    PercentColumn,
    PercentBar,
    Line,
    Area,
    Combo,
    Scatter,
    Bubble,
    Pie,
    Doughnut,
    Waterfall,
    Funnel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChartData {
    Rows { rows: Vec<Vec<Value>> },
    Csv { csv: String },
}

impl Deck {
    /// The deck's tweaks (`tweaks` in `deck.json`; see [`crate::tweaks`]). They stay in `extra` as
    /// written, so a tweak edited by hand into a shape this version cannot read is reported here
    /// and kept, and the rest of the deck still opens.
    pub fn tweaks(&self) -> Result<Vec<crate::tweaks::Tweak>, String> {
        match self.extra.get("tweaks") {
            None => Ok(Vec::new()),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("the tweaks in deck.json cannot be read ({e})")),
        }
    }

    pub fn set_tweaks(&mut self, tweaks: &[crate::tweaks::Tweak]) {
        if tweaks.is_empty() {
            self.extra.remove("tweaks");
        } else {
            self.extra
                .insert("tweaks".into(), serde_json::to_value(tweaks).expect("tweaks serialize"));
        }
    }

    /// A new, empty deck on a pack.
    pub fn new(title: &str, pack: &str) -> Self {
        Deck {
            version: FORMAT_VERSION,
            title: title.to_string(),
            pack: PackRef { name: pack.to_string(), version: None },
            slides: Vec::new(),
            skipped: Vec::new(),
            mode: EditMode::Auto,
            review: ReviewState::Draft,
            purpose: None,
            thought: None,
            extra: Extra::new(),
        }
    }

    /// The slides that are presented and exported, in order.
    pub fn shown(&self) -> impl Iterator<Item = &str> {
        self.slides.iter().map(String::as_str).filter(|id| !self.skipped.iter().any(|s| s == id))
    }
}

/// Write a model value as its file: pretty JSON with two-space indents and a final newline. The
/// same value always gives the same bytes, so an unchanged slide is never rewritten.
pub fn to_file<T: Serialize>(value: &T) -> Vec<u8> {
    let mut out = serde_json::to_vec_pretty(value).expect("model values always serialize");
    out.push(b'\n');
    out
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{file} is not valid JSON for a {what}: {source}")]
    Invalid { file: String, what: &'static str, source: serde_json::Error },
    #[error(
        "{file} was written by a newer deck-canvas (format {found}); update the plugin to edit it"
    )]
    Newer { file: String, found: u32 },
}

/// Read `deck.json`.
pub fn read_deck(file: &str, bytes: &[u8]) -> Result<Deck, ReadError> {
    let invalid = |source| ReadError::Invalid { file: file.to_string(), what: "deck", source };
    // The version first, so a newer deck is reported as newer even when its other fields use
    // values this version does not know.
    let value: Value = serde_json::from_slice(bytes).map_err(invalid)?;
    let found = value.get("version").and_then(Value::as_u64).unwrap_or(FORMAT_VERSION as u64);
    if found > FORMAT_VERSION as u64 {
        return Err(ReadError::Newer { file: file.to_string(), found: found as u32 });
    }
    serde_json::from_value(value).map_err(invalid)
}

/// Read `slides/<id>.json`, as version 1 wrote it.
pub fn read_slide(file: &str, bytes: &[u8]) -> Result<Slide, ReadError> {
    serde_json::from_slice(bytes).map_err(|source| ReadError::Invalid {
        file: file.to_string(),
        what: "slide",
        source,
    })
}

/// Whether `id` can name a slide or an element: 1 to 64 letters, digits, `-` and `_`. Slide ids
/// name files, and element ids are joined to slide ids with `/` in the live deck.
pub fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A new id for a slide (`s-…`) or an element (`e-…`): four characters from a 32-letter alphabet
/// with no look-alikes, retried until it is not in `taken`.
pub fn new_id(
    prefix: &str,
    taken: &dyn Fn(&str) -> bool,
    mut random: impl FnMut() -> u32,
) -> String {
    const ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
    let mut len = 4;
    loop {
        for _ in 0..16 {
            let id: String =
                (0..len).map(|_| ALPHABET[(random() as usize) % ALPHABET.len()] as char).collect();
            let id = format!("{prefix}-{id}");
            if !taken(&id) {
                return id;
            }
        }
        len += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLIDE: &str = r#"{
  "id": "s-3k9x",
  "layout": "exhibit-rail",
  "elements": [
    {
      "id": "e-title",
      "zone": "title",
      "type": "text",
      "text": "Automation frees **1,200 hours** a quarter"
    },
    {
      "id": "e-chart",
      "zone": "main",
      "type": "chart",
      "chart": "column",
      "data": {
        "rows": [
          [
            "Quarter",
            "Hours"
          ],
          [
            "Q1",
            300
          ]
        ]
      },
      "source": "Time study, made-up data"
    },
    {
      "id": "e-box",
      "name": "Approvals",
      "box": {
        "x": 1.0,
        "y": 2.5,
        "w": 3.0,
        "h": 1.0
      },
      "type": "shape",
      "shape": "roundRect",
      "text": "Approvals",
      "style": {
        "fill": "accent"
      },
      "futureField": {
        "kept": true
      }
    }
  ],
  "notes2": "kept too"
}
"#;

    #[test]
    fn a_slide_round_trips_byte_for_byte() {
        let slide = read_slide("s.json", SLIDE.as_bytes()).unwrap();
        assert_eq!(slide.title(), Some("Automation frees **1,200 hours** a quarter"));
        assert!(matches!(slide.element("e-chart").unwrap().body, Body::Chart(_)));
        assert_eq!(String::from_utf8(to_file(&slide)).unwrap(), SLIDE);
    }

    #[test]
    fn unknown_fields_are_kept() {
        let slide = read_slide("s.json", SLIDE.as_bytes()).unwrap();
        assert!(slide.extra.contains_key("notes2"));
        assert!(slide.element("e-box").unwrap().extra.contains_key("futureField"));
    }

    #[test]
    fn an_unknown_element_type_is_kept_whole() {
        let text = r#"{"id":"e-v","zone":"main","type":"video","src":"a.mp4","loop":true}"#;
        let element: Element = serde_json::from_str(text).unwrap();
        assert!(matches!(element.body, Body::Unknown { .. }));
        assert_eq!(serde_json::to_string(&element).unwrap(), text);
    }

    #[test]
    fn an_unknown_element_with_unfamiliar_shared_fields_is_kept() {
        let text = r#"{"id":"e-a","type":"audio","src":"x.mp3","style":{"volume":0.5}}"#;
        let element: Element = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&element).unwrap(), text);
        let slide = Slide::new("s", "blank", vec![element]);
        assert_eq!(slide.problems().len(), 1);
        assert!(slide.problems()[0].contains("`audio`"));
    }

    #[test]
    fn a_diagram_reads_back_the_hash_of_its_module() {
        let text = r#"{"id":"d","zone":"main","type":"diagram","module":"flow","rev":"0b659ef6"}"#;
        let e: Element = serde_json::from_str(text).unwrap();
        assert!(matches!(&e.body, Body::Diagram { rev: Some(r), .. } if r == "0b659ef6"));
        assert_eq!(serde_json::to_string(&e).unwrap(), text);
    }

    #[test]
    fn replacing_an_unknown_body_drops_its_old_fields() {
        let text = r#"{"id":"e-v","zone":"main","type":"video","src":"a.mp4"}"#;
        let mut element: Element = serde_json::from_str(text).unwrap();
        element.body = Body::Placeholder { text: "A video".into() };
        let back: Element = serde_json::from_slice(&to_file(&element)).unwrap();
        assert_eq!(back.body, Body::Placeholder { text: "A video".into() });
        assert!(back.extra.is_empty());
    }

    #[test]
    fn replacing_an_unknown_body_keeps_its_place_and_new_shared_fields() {
        let text = r#"{"id":"e-a","zone":"main","type":"audio","src":"x.mp3","style":{"volume":0.5},"lock":true}"#;
        let mut element: Element = serde_json::from_str(text).unwrap();
        assert_eq!(element.place.zone(), Some("main"));
        // Nothing is lost, though a shared field this version cannot read moves to the end.
        let same: Value = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_value(&element).unwrap(), same);
        element.body = Body::Placeholder { text: "Audio".into() };
        let back: Element = serde_json::from_slice(&to_file(&element)).unwrap();
        assert_eq!(back.place.zone(), Some("main"));
        assert_eq!(back.body, Body::Placeholder { text: "Audio".into() });
        assert!(!back.extra.contains_key("src"));
    }

    #[test]
    fn an_empty_zone_round_trips() {
        let text = r#"{"id":"e-1","zone":"","type":"text","text":"x"}"#;
        let element: Element = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&element).unwrap(), text);
    }

    #[test]
    fn a_known_type_with_a_newer_value_is_kept_and_reported() {
        let text = r#"{"id":"s","layout":"blank","elements":[{"id":"c","zone":"main","type":"chart","chart":"radar","data":{"rows":[]}},{"id":"t","zone":"title","type":"text","text":"Still here"}]}"#;
        let slide = read_slide("s.json", text.as_bytes()).unwrap();
        assert_eq!(slide.title(), Some("Still here"));
        assert!(slide.problems()[0].contains("could not be read"));
        let same: Value = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_value(&slide).unwrap(), same);
    }

    #[test]
    fn duplicate_ids_and_bad_numbers_are_reported() {
        let mut slide = read_slide(
            "s.json",
            br#"{"id":"s","layout":"blank","elements":[{"id":"a","zone":"main","type":"text","text":"x"},{"id":"a","box":{"x":0,"y":0,"w":1,"h":1},"type":"text","text":"y"}]}"#,
        )
        .unwrap();
        if let Place::Box { r#box } = &mut slide.elements[1].place {
            r#box.w = f64::NAN;
        }
        let problems = slide.problems();
        assert!(problems.iter().any(|p| p.contains("used twice")));
        assert!(problems.iter().any(|p| p.contains("not a finite size")));
    }

    #[test]
    fn a_stray_key_the_new_type_owns_is_not_read_back_as_a_field() {
        let mut element: Element = serde_json::from_str(
            r#"{"id":"e","zone":"main","type":"text","text":"x","arrow":"both"}"#,
        )
        .unwrap();
        element.body = Body::Connector {
            from: End::Element { element: "a".into() },
            to: End::Element { element: "b".into() },
            arrow: None,
            from_side: None,
            to_side: None,
            label: None,
        };
        let back: Element = serde_json::from_slice(&to_file(&element)).unwrap();
        assert!(matches!(back.body, Body::Connector { arrow: None, .. }));
    }

    #[test]
    fn style_keeps_values_of_any_kind_in_order() {
        let text = r#"{"id":"e","zone":"main","type":"shape","shape":"rect","style":{"fill":"accent","opacity":0.5}}"#;
        let element: Element = serde_json::from_str(text).unwrap();
        assert_eq!(element.style.len(), 2);
        assert_eq!(serde_json::to_string(&element).unwrap(), text);
    }

    #[test]
    fn a_newer_deck_with_new_values_is_reported_as_newer() {
        let err = read_deck(
            "deck.json",
            br#"{"version":3,"title":"x","pack":{"name":"n"},"slides":[],"mode":"pair"}"#,
        )
        .unwrap_err();
        assert!(matches!(err, ReadError::Newer { found: 3, .. }));
    }

    #[test]
    fn a_missing_type_is_an_error() {
        let err = serde_json::from_str::<Element>(r#"{"id":"e-1","zone":"main"}"#).unwrap_err();
        assert!(err.to_string().contains("needs a string `type`"));
    }

    #[test]
    fn an_element_of_a_zone_may_have_its_own_box() {
        let text = r#"{"id":"e-1","zone":"main","type":"text","text":"x","box":{"x":1.0,"y":1.0,"w":1.0,"h":1.0}}"#;
        let element: Element = serde_json::from_str(text).unwrap();
        assert_eq!(element.place.zone(), Some("main"));
        assert_eq!(element.place.own_box().unwrap().x, 1.0);
        let back = serde_json::to_string(&element).unwrap();
        assert!(back.contains("\"box\"") && back.contains("\"zone\""), "{back}");
    }

    #[test]
    fn a_group_in_the_title_zone_gives_its_text() {
        let text = r#"{"id":"s-1","layout":"blank","elements":[{"id":"g","zone":"title","type":"group","children":[{"id":"t","zone":"title","type":"text","text":"Inside"}]}]}"#;
        assert_eq!(read_slide("s.json", text.as_bytes()).unwrap().title(), Some("Inside"));
    }

    #[test]
    fn optional_fields_left_out_can_be_set_later() {
        let text = r#"{"id":"e-c","zone":"main","type":"chart","chart":"bar","data":{"rows":[]},"labels":false,"highlight":[]}"#;
        let mut element: Element = serde_json::from_str(text).unwrap();
        assert!(element.extra.is_empty(), "{:?}", element.extra);
        if let Body::Chart(chart) = &mut element.body {
            chart.labels = true;
            chart.highlight = vec!["Q1".into()];
        }
        let back: Element = serde_json::from_slice(&to_file(&element)).unwrap();
        let Body::Chart(chart) = back.body else { panic!("a chart") };
        assert!(chart.labels);
        assert_eq!(chart.highlight, ["Q1"]);
    }

    #[test]
    fn elements_inside_groups_are_found() {
        let text = r#"{"id":"s-1","layout":"blank","elements":[{"id":"g","zone":"main","type":"group","children":[{"id":"t","zone":"title","type":"text","text":"Inside"}]}]}"#;
        let mut slide = read_slide("s.json", text.as_bytes()).unwrap();
        assert_eq!(slide.title(), Some("Inside"));
        assert!(slide.element("t").is_some());
        slide.element_mut("t").unwrap().name = Some("Title".into());
        assert_eq!(slide.element("t").unwrap().name.as_deref(), Some("Title"));
    }

    #[test]
    fn a_deck_round_trips_and_lists_shown_slides() {
        let mut deck = Deck::new("Q1 review", "neutral");
        deck.slides = vec!["s-a".into(), "s-b".into(), "s-c".into()];
        deck.skipped = vec!["s-b".into()];
        let bytes = to_file(&deck);
        let back = read_deck("deck.json", &bytes).unwrap();
        assert_eq!(back, deck);
        assert_eq!(back.shown().collect::<Vec<_>>(), ["s-a", "s-c"]);
        assert_eq!(to_file(&back), bytes);
    }

    #[test]
    fn a_newer_format_is_refused() {
        let err =
            read_deck("deck.json", br#"{"version":9,"title":"x","pack":{"name":"n"},"slides":[]}"#)
                .unwrap_err();
        assert!(err.to_string().contains("newer deck-canvas"));
    }

    #[test]
    fn bad_json_names_the_file() {
        let err = read_slide("slides/s-1.json", b"{").unwrap_err();
        assert!(err.to_string().starts_with("slides/s-1.json is not valid JSON"));
    }

    #[test]
    fn ids_avoid_taken_ones() {
        let mut n = 0u32;
        let taken = |id: &str| id == "s-2222";
        let id = new_id("s", &taken, || {
            n += 1;
            if n <= 4 { 0 } else { 1 }
        });
        assert_eq!(id, "s-3333");
    }
}
