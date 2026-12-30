//! Layouts and the scene they produce.
//!
//! A layout is a grid of named zones on the 13.333 by 7.5 inch page (`title`, `lede`, `main`,
//! `rail`, `footnote`, `tracker`, ...). Claude places content by zone; a drag writes an exact box.
//! [`lay_out`] turns a slide into a [`Scene`]: every element with its final box in inches and its
//! resolved look. Every renderer draws the scene (the canvas, `look`, PDF, HTML and the `.pptx`
//! writer), so they all agree.
//!
//! The layouts and the look come from the deck's brand pack ([`crate::pack`]).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::connector::{self, ConnectorScene, Target};
use crate::diagram::{self, Drawing};
use crate::facts::{self, Facts};
use crate::fit::Type;
use crate::icons;
use crate::markup::{self, Paragraph};
use crate::model::{Body, Chart, ChartData, ChartKind, Element, End, Place, Rect, Slide};
use crate::numbers::{NumberFormat, spoken_units};
use crate::overlay;
use crate::pack::{Pack, Role, Size};
use crate::table::{self, TableScene};
use crate::web::file::PAGE as PAGE_LAYOUT;
use crate::web::house::{self, House};
use crate::web::scene::{self, Drawn, Frame, Grid, Order, Part, Set, flows};

/// The page size in inches (16:9).
pub const PAGE_W: f64 = 13.333;
pub const PAGE_H: f64 = 7.5;

/// A colour as `#rrggbb`.
pub type Color = String;

/// The look a pack gives every slide: fonts, colours and the type scale, and how each role uses them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    pub heading_font: String,
    pub body_font: String,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    /// Rules, boxes and other structure.
    pub structure: Color,
    pub background: Color,
    /// Chart series colours, in order.
    pub series: Vec<Color>,
    /// The type scale: sizes in points by token name, from the largest down.
    pub sizes: Vec<(String, f64)>,
    /// How the text of each role looks, such as `title` or `callout`.
    pub roles: BTreeMap<String, Role>,
    /// What slides that arrange themselves have besides.
    #[serde(default)]
    pub house: House,
}

/// A colour written as `#rrggbb`, in lowercase.
pub(crate) fn literal(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    let ok = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| text.to_ascii_lowercase())
}

impl Theme {
    /// The neutral pack's look.
    pub fn neutral() -> Self {
        Pack::neutral().theme.clone()
    }

    /// A colour by token name (`accent`, `muted`, `series-2`), or a literal `#rrggbb`.
    pub fn color(&self, token: &str) -> Option<Color> {
        if token.starts_with('#') {
            return literal(token);
        }
        Some(match token {
            "text" => self.text.clone(),
            "muted" => self.muted.clone(),
            "accent" => self.accent.clone(),
            "structure" => self.structure.clone(),
            "background" => self.background.clone(),
            _ => match token.strip_prefix("series-") {
                Some(n) => self.series.get(n.parse::<usize>().ok()?.checked_sub(1)?)?.clone(),
                None => house::shades(self).into_iter().find(|(name, _)| *name == token)?.1,
            },
        })
    }

    /// Every colour by its token, the ones a slide may use.
    pub fn colors(&self) -> Vec<(String, Color)> {
        let named = ["text", "muted", "accent", "structure", "background"].map(String::from);
        let series = (1..=self.series.len()).map(|n| format!("series-{n}"));
        named.into_iter().chain(series).filter_map(|t| Some((t.clone(), self.color(&t)?))).collect()
    }

    /// A text size in points by token name (`title`, `body-sm`).
    pub fn size(&self, token: &str) -> Option<f64> {
        let own = self.sizes.iter().find(|(t, _)| t == token).map(|(_, size)| *size);
        // The two that slides which arrange themselves have in every pack.
        own.or(match token {
            "read" => self.size("chart"),
            "label" => Some(10.0),
            _ => None,
        })
    }
}

/// `color` with `share` of `into` mixed in, such as a rule lighter than the structure colour.
pub fn mix(color: &str, into: &str, share: f64) -> Color {
    let part = |c: &str, i: usize| {
        c.get(1 + 2 * i..3 + 2 * i).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0)
    };
    let one = |i| {
        let (a, b) = (f64::from(part(color, i)), f64::from(part(into, i)));
        (a + (b - a) * share).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", one(0), one(1), one(2))
}

/// The relative luminance of a `#rrggbb` colour, from 0 (black) to 1 (white).
pub fn luminance(color: &str) -> f64 {
    let hex = color.trim_start_matches('#');
    let channel = |at: usize| {
        let v =
            f64::from(u8::from_str_radix(hex.get(at..at + 2).unwrap_or("ff"), 16).unwrap_or(255))
                / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
}

/// The contrast between two colours, from 1 to 21, as WCAG measures it.
pub fn contrast(a: &str, b: &str) -> f64 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// How text in a zone looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    pub font: String,
    /// Size in points.
    pub size: f64,
    pub color: Color,
    pub bold: bool,
    /// `left`, `center` or `right`.
    pub align: String,
    /// Vertical anchor: `top`, `middle` or `bottom`.
    pub anchor: String,
}

impl TextStyle {
    /// What its words are measured in.
    pub fn set(&self) -> Type<'_> {
        Type { font: &self.font, size: self.size, bold: self.bold }
    }
}

/// One zone of a layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub name: String,
    pub rect: Rect,
    /// How text placed here looks, by the name of one of the pack's roles.
    pub role: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub name: String,
    /// The name people see.
    pub label: String,
    /// When to pick it, in a sentence.
    #[serde(rename = "use")]
    pub purpose: String,
    /// It carries no action title or body, so the content checks skip it.
    pub plain: bool,
    pub zones: Vec<Zone>,
}

impl Layout {
    pub fn zone(&self, name: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.name == name)
    }
}

/// The neutral pack's layouts.
pub fn neutral_layouts() -> Vec<Layout> {
    Pack::neutral().layouts.clone()
}

/// The text style for a zone role; one the pack does not have looks like body text.
pub fn role_style(theme: &Theme, role: &str) -> TextStyle {
    let font = |name: &str| match name {
        "heading" => theme.heading_font.clone(),
        _ => theme.body_font.clone(),
    };
    let Some(r) = theme.roles.get(role).or_else(|| theme.roles.get("body")) else {
        return TextStyle {
            font: font("body"),
            size: 14.0,
            color: theme.text.clone(),
            bold: false,
            align: "left".into(),
            anchor: "top".into(),
        };
    };
    TextStyle {
        font: font(&r.font),
        size: match &r.size {
            Size::Points(size) => *size,
            Size::Token(token) => theme.size(token).unwrap_or(14.0),
        },
        color: theme.color(&r.color).unwrap_or_else(|| theme.text.clone()),
        bold: r.bold,
        align: r.align.clone(),
        anchor: r.anchor.clone(),
    }
}

/// The preset shapes every renderer draws. A slide asking for another is drawn as a rectangle,
/// with a note.
pub const SHAPES: &[&str] = &[
    "rect",
    "roundRect",
    "ellipse",
    "triangle",
    "rtTriangle",
    "diamond",
    "pentagon",
    "homePlate",
    "chevron",
    "rightArrow",
    "leftArrow",
    "upArrow",
    "downArrow",
    "plus",
    "flowChartMerge",
    "line",
];

/// The part of a preset shape that holds its text, as PowerPoint's preset definitions place it
/// with their default adjustments, so every renderer wraps a shape's text in the same box.
pub fn text_rect(preset: &str, r: Rect) -> Rect {
    let (w, h) = (r.w, r.h);
    let ss = w.min(h);
    let (l, t, rr, b) = match preset {
        "chevron" => (ss * 0.5, 0.0, w - ss * 0.5, h),
        "homePlate" => (0.0, 0.0, w - ss * 0.25, h),
        "ellipse" => {
            let k = (1.0 - std::f64::consts::FRAC_1_SQRT_2) / 2.0;
            (w * k, h * k, w * (1.0 - k), h * (1.0 - k))
        }
        "diamond" => (w / 4.0, h / 4.0, w * 0.75, h * 0.75),
        "triangle" => (w / 4.0, h / 2.0, w * 0.75, h),
        "flowChartMerge" => (w / 4.0, 0.0, w * 0.75, h / 2.0),
        "rtTriangle" => (w / 12.0, h * 7.0 / 12.0, w * 7.0 / 12.0, h * 11.0 / 12.0),
        "pentagon" => (w * 0.19, h * 0.38, w * 0.81, h),
        "rightArrow" => (0.0, h / 4.0, w - ss / 4.0, h * 0.75),
        "leftArrow" => (ss / 4.0, h / 4.0, w, h * 0.75),
        "upArrow" => (w / 4.0, ss / 4.0, w * 0.75, h),
        "downArrow" => (w / 4.0, 0.0, w * 0.75, h - ss / 4.0),
        "plus" => (0.0, ss / 4.0, w, h - ss / 4.0),
        "roundRect" => {
            let k = ss * 0.1667 * 0.29289;
            (k, k, w - k, h - k)
        }
        _ => (0.0, 0.0, w, h),
    };
    if rr <= l || b <= t {
        return r;
    }
    Rect { x: r.x + l, y: r.y + t, w: rr - l, h: b - t }
}

/// A slide laid out: every element with its box and look.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Scene {
    pub slide: String,
    pub items: Vec<Item>,
    /// What the page is filled with, when it is not the pack's background.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<Color>,
    /// What could not be laid out, as plain sentences for check.
    pub notes: Vec<String>,
}

impl Scene {
    /// Every item, inside groups too, in drawing order; a group comes before what it holds.
    pub fn all(&self) -> Vec<&Item> {
        fn walk<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
            for item in items {
                out.push(item);
                if let ItemKind::Group { items, .. } = &item.kind {
                    walk(items, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.items, &mut out);
        out
    }

    /// Every item that draws something, which is all but the groups.
    pub fn leaves(&self) -> impl Iterator<Item = &Item> {
        self.all().into_iter().filter(|i| !matches!(i.kind, ItemKind::Group { .. }))
    }

    /// The parts of the element `id`: its item, a chart's title and source, or a group's box.
    pub fn parts(&self, id: &str) -> Vec<&Item> {
        self.all().into_iter().filter(|i| i.id.split('#').next() == Some(id)).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    /// The element's id, so every renderer can tie what it draws back to the model.
    pub id: String,
    pub rect: Rect,
    pub kind: ItemKind,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ItemKind {
    Text {
        paragraphs: Vec<Paragraph>,
        style: TextStyle,
    },
    Shape {
        preset: String,
        fill: Option<Color>,
        line: Option<Color>,
        /// How thick that line is, in points.
        weight: f64,
        paragraphs: Vec<Paragraph>,
        style: TextStyle,
    },
    Chart(ChartScene),
    Table(TableScene),
    Connector(ConnectorScene),
    /// Elements that move as one, already in their places.
    Group {
        items: Vec<Item>,
        /// It only says what belongs together: a box that arranges what it holds, which PowerPoint gets
        /// as separate shapes.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        loose: bool,
        /// How a box puts them one after another, when it does.
        #[serde(skip_serializing_if = "Option::is_none")]
        order: Option<Order>,
    },
    /// A box with its words, each line where the layout set it.
    Frame(Frame),
    /// A table whose cells have looks of their own.
    Grid(Grid),
    /// A drawing module read and checked, in its own units; renderers scale its viewBox into the
    /// item's box, centred.
    Diagram {
        drawing: Drawing,
    },
    /// A picture from the deck folder, filling the item's box.
    Image(PictureScene),
    /// An icon by name, drawn in the largest square that fits its box.
    Icon {
        icon: String,
        drawing: Drawing,
    },
    /// A live block of another canvas, drawn from the engine's answer for this reference.
    Embed {
        /// The embedded file's kind (`sheet`, `design`); `kind` names the item's own variant.
        canvas: String,
        src: String,
        view: Option<String>,
    },
    /// Something drawn as a quiet box with a label: a placeholder for a missing fact, or an element
    /// this renderer cannot draw yet.
    Placeholder {
        label: String,
        /// How the words that come in its place will look, when it waits for some.
        #[serde(skip_serializing_if = "Option::is_none")]
        style: Option<TextStyle>,
    },
}

/// A picture placed on the slide. Its bytes are the renderer's to find, by `src`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PictureScene {
    pub src: String,
    pub alt: String,
    /// Its own size in pixels.
    pub width: f64,
    pub height: f64,
    /// Whether it covers its box, with what does not fit cut off evenly on both sides.
    pub cover: bool,
    /// The box its place gives it, which a picture shown whole may not fill.
    pub room: Rect,
}

impl PictureScene {
    /// The share of the picture cut off its left and right, and off its top and bottom, each side.
    pub fn crop(&self, rect: &Rect) -> (f64, f64) {
        let (own, frame) = (self.width / self.height, rect.w / rect.h);
        if !self.cover || !own.is_finite() || !frame.is_finite() || frame <= 0.0 {
            (0.0, 0.0)
        } else if own > frame {
            ((1.0 - frame / own) / 2.0, 0.0)
        } else {
            (0.0, (1.0 - own / frame) / 2.0)
        }
    }
}

/// Where a picture is drawn: its whole box when it covers it, and otherwise the largest box of its
/// own shape inside, set to the side the style asks for.
fn frame(rect: Rect, (width, height): (f64, f64), cover: bool, style: &TextStyle) -> Rect {
    if cover {
        return rect;
    }
    let scale = (rect.w / width).min(rect.h / height);
    let (w, h) = (width * scale, height * scale);
    let at = |word: &str, room: f64| match word {
        "left" | "top" => 0.0,
        "right" | "bottom" => room,
        _ => room / 2.0,
    };
    Rect {
        x: rect.x + at(&style.align, rect.w - w),
        y: rect.y + at(&style.anchor, rect.h - h),
        w,
        h,
    }
}

/// Whether an image's `fit` is to cover its box rather than show the whole picture.
fn covers(fit: Option<&str>) -> bool {
    fit == Some("cover")
}

/// A chart with its data resolved.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChartScene {
    pub spec: Chart,
    pub categories: Vec<String>,
    pub series: Vec<Series>,
    /// The rows of a waterfall that hold the sum so far instead of a change.
    pub totals: Vec<usize>,
    /// The labels of a pie give its values, not their shares.
    pub values: bool,
    pub colors: Vec<Color>,
    pub style: TextStyle,
}

impl ChartScene {
    /// The series the chart draws: some kinds show only the first.
    pub fn drawn(&self) -> &[Series] {
        use ChartKind::*;
        let most = match self.spec.chart {
            Pie | Doughnut | Waterfall | Funnel => 1,
            Scatter => 2,
            Bubble => 3,
            _ => usize::MAX,
        };
        &self.series[..self.series.len().min(most)]
    }

    /// How the chart writes its values, the same for every label.
    pub fn numbers(&self) -> NumberFormat {
        let values = self.drawn().iter().flat_map(|s| s.values.iter().copied().flatten());
        NumberFormat::of(values, self.spec.units.as_deref())
    }

    /// Whether the lines over columns have a scale of their own.
    pub fn second_scale(&self) -> bool {
        if self.spec.chart != ChartKind::Combo || self.series.len() < 2 {
            return false;
        }
        let largest = |all: &[Series]| {
            let values = all.iter().flat_map(|s| s.values.iter().copied().flatten());
            values.map(f64::abs).fold(0.0, f64::max)
        };
        let (columns, lines) = (largest(&self.series[..1]), largest(&self.series[1..]));
        let far = columns > 0.0 && lines > 0.0 && (lines > columns * 8.0 || columns > lines * 8.0);
        self.spec.second_scale.unwrap_or(far || self.spec.line_units.is_some())
    }

    /// How the numbers of one series are written. Lines over columns have decimals of their own.
    pub fn numbers_of(&self, series: usize) -> NumberFormat {
        if self.spec.chart != ChartKind::Combo || self.series.len() < 2 {
            return self.numbers();
        }
        let own = if series == 0 { &self.series[..1] } else { &self.series[1..] };
        let units = match series > 0 && self.second_scale() {
            true => self.spec.line_units.as_deref(),
            false => self.spec.units.as_deref(),
        };
        NumberFormat::of(own.iter().flat_map(|s| s.values.iter().copied().flatten()), units)
    }

    /// Whether no value is below zero.
    pub fn positive(&self) -> bool {
        self.series.iter().flat_map(|s| s.values.iter().flatten()).all(|v| *v >= 0.0)
    }

    /// The largest value, leaving its sign aside.
    pub fn largest(&self) -> f64 {
        let values = self.series.iter().flat_map(|s| s.values.iter().copied().flatten());
        values.map(f64::abs).fold(0.0, f64::max)
    }
}

/// Units whose lower-case letters mean something.
pub(crate) const SYMBOLS: [&str; 26] = [
    "ns", "ms", "s", "h", "hr", "hrs", "min", "mm", "cm", "m", "km", "m²", "km²", "mg", "g", "kg",
    "t", "ml", "l", "kbps", "bps", "bp", "pp", "pts", "p", "tn",
];

/// The line above a chart: its exhibit title, with the units it counts in when they are too long
/// for each number and the title does not say them already.
fn chart_heading(chart: &Chart) -> Option<String> {
    let title = chart.exhibit.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let said = |units: &&str| !title.is_some_and(|t| says(&markup::plain(t), units));
    let units = spoken_units(chart.units.as_deref());
    // A line with units of its own in words says them there too.
    let own = chart
        .line_units
        .as_deref()
        .filter(|_| chart.chart == ChartKind::Combo && chart.second_scale != Some(false));
    let both = spoken_units(own).filter(said).map(|own| {
        units.filter(said).map_or(format!("line in {own}"), |u| format!("{u}, line in {own}"))
    });
    match (title, both.as_deref().or(units)) {
        (Some(title), Some(units)) if both.is_some() || said(&units) => {
            Some(format!("{title} ({units})"))
        }
        (Some(title), _) => Some(title.to_string()),
        (None, Some(units)) => {
            // A word starts the line with a capital; a symbol such as `kWh` or `mg` is left alone.
            let first = units.split_whitespace().next().unwrap_or_default();
            let first = first.split('/').next().unwrap_or_default();
            if SYMBOLS.contains(&first) || first.chars().any(char::is_uppercase) {
                return Some(units.to_string());
            }
            let mut letters = units.chars();
            letters.next().map(|c| c.to_uppercase().chain(letters).collect())
        }
        (None, None) => None,
    }
}

/// Whether `text` holds `words` as whole words, in any case; a sign such as `$` or `%` is a word.
pub fn says(text: &str, words: &str) -> bool {
    let plain = |s: &str| {
        let mut kept = String::new();
        for c in s.chars() {
            match c {
                c if c.is_alphanumeric() => kept.push(c),
                c if c.is_ascii_punctuation() && !"$%".contains(c) => kept.push(' '),
                c if c.is_whitespace() || "–—‘’“”".contains(c) => kept.push(' '),
                sign => kept.extend([' ', sign, ' ']),
            }
        }
        format!(" {} ", kept.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" "))
    };
    plain(text).contains(&plain(words))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Series {
    pub name: String,
    pub values: Vec<Option<f64>>,
}

/// A chart's rows read into categories and series.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartRows {
    pub categories: Vec<String>,
    pub series: Vec<Series>,
    /// The rows whose first value is the word `total`, which a waterfall draws as the sum so far.
    pub totals: Vec<usize>,
    /// Things worth telling the author that still let the chart draw.
    pub warnings: Vec<String>,
}

/// Read a chart's rows: the first row is the header (category, then one column per series).
/// A cell that is not a finite number is a gap.
pub fn chart_series(rows: &[Vec<Value>]) -> Result<ChartRows, String> {
    let Some((header, body)) = rows.split_first() else {
        return Err("the chart has no rows".into());
    };
    if header.len() < 2 {
        return Err("the first row needs a category column and at least one series".into());
    }
    if body.is_empty() {
        return Err("the chart has a header row but no data rows".into());
    }
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    let mut warnings = Vec::new();
    let wide = body.iter().filter(|r| r.len() > header.len()).count();
    if wide > 0 {
        warnings.push(format!(
            "{wide} data row(s) have more cells than the header names; the extra cells are left out"
        ));
    }
    let categories = body.iter().map(|r| r.first().map(text).unwrap_or_default()).collect();
    let series = (1..header.len())
        .map(|col| Series {
            name: text(&header[col]),
            values: body
                .iter()
                .map(|r| match r.get(col) {
                    Some(Value::Number(n)) => n.as_f64(),
                    Some(Value::String(s)) => number_in(s),
                    _ => None,
                })
                .map(|v| v.filter(|v| v.is_finite()))
                .collect(),
        })
        .collect();
    let is_total = |r: &Vec<Value>| {
        r.get(1).and_then(Value::as_str).is_some_and(|s| s.trim().eq_ignore_ascii_case("total"))
    };
    let totals = (0..body.len()).filter(|i| is_total(&body[*i])).collect();
    Ok(ChartRows { categories, series, totals, warnings })
}

/// The rows of a chart of one kind, which says how many columns it needs.
pub fn chart_rows(kind: ChartKind, rows: &[Vec<Value>]) -> Result<ChartRows, String> {
    let read = chart_series(rows)?;
    match kind {
        ChartKind::Scatter if read.series.len() < 2 => Err("a scatter chart needs three columns: \
a name, then the number across and the number up"
            .into()),
        ChartKind::Bubble if read.series.len() < 3 => Err("a bubble chart needs four columns: a \
name, then the number across, the number up and the size"
            .into()),
        ChartKind::Scatter | ChartKind::Bubble => {
            let columns = &read.series[..if kind == ChartKind::Scatter { 2 } else { 3 }];
            let full = |i: usize| columns.iter().all(|s| s.values[i].is_some());
            match (0..read.categories.len()).any(full) {
                true => Ok(read),
                false => Err("no row has a number in every column yet".into()),
            }
        }
        _ => Ok(read),
    }
}

/// A number as it is written, with commas only where they set off thousands: `1,5` is not one.
pub fn number_in(text: &str) -> Option<f64> {
    let text = text.trim();
    let whole = text.split('.').next().unwrap_or_default().trim_start_matches(['+', '-']);
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or_default();
    let mut grouped = false;
    let thousands = groups.all(|g| {
        grouped = true;
        g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit())
    });
    let fits = !grouped || (1..=3).contains(&first.len());
    if !thousands || !fits || text.matches(',').count() != whole.matches(',').count() {
        return None;
    }
    text.replace(',', "").parse().ok()
}

/// Table rows read from a chart's data file.
pub type Rows = Vec<Vec<Value>>;

/// What laying out reads from the deck folder, by path relative to it: the CSV rows of a chart or
/// diagram, and a diagram's drawing module. A plain closure reads rows and no modules.
pub trait Sources {
    fn rows(&self, csv: &str) -> Result<Rows, String>;

    fn module(&self, path: &str) -> Result<String, String> {
        Err(format!("`{path}` was not read"))
    }

    /// The numbers the slides cite.
    fn facts(&self) -> Facts {
        Facts::default()
    }

    /// The width and height of a picture, in pixels.
    fn picture(&self, path: &str) -> Result<(f64, f64), String> {
        Err(format!("`{path}` was not read"))
    }
}

/// Whether a note of a scene is about a mistake in what was written: a style, a colour or a picture
/// that does not exist. The others are about room, which is for whoever wrote it to weigh.
pub fn is_mistake(note: &str) -> bool {
    ["The styles: ", "Image `", "Icon `", "The slide could not be laid out: "]
        .iter()
        .any(|start| note.starts_with(start))
        || note.ends_with(" is not a value this pack knows, so it is left out.")
}

/// The files of its deck folder a slide reads, for callers that read them ahead.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Needs {
    pub csvs: Vec<String>,
    pub modules: Vec<String>,
    pub pictures: Vec<String>,
    /// Whether it cites facts.
    pub facts: bool,
}

pub fn needs(slide: &Slide) -> Needs {
    let mut out = Needs { facts: facts::cites(slide), ..Needs::default() };
    for e in slide.all_elements() {
        match &e.body {
            Body::Chart(chart) => {
                if let ChartData::Csv { csv } = &chart.data {
                    out.csvs.push(csv.clone());
                }
            }
            Body::Diagram { module, rows, .. } => {
                out.csvs.extend(rows.clone());
                out.modules.extend(diagram::module_path(module).ok());
            }
            Body::Image { src, .. } => out.pictures.push(src.clone()),
            _ => {}
        }
    }
    for list in [&mut out.csvs, &mut out.modules, &mut out.pictures] {
        list.sort();
        list.dedup();
    }
    out
}

impl<F: Fn(&str) -> Result<Rows, String>> Sources for F {
    fn rows(&self, csv: &str) -> Result<Rows, String> {
        self(csv)
    }
}

/// The space between elements stacked in one zone, in inches.
const STACK_GAP: f64 = 0.15;
/// The band above a chart for its exhibit title, and below it for its source, in inches.
const EXHIBIT_H: f64 = 0.35;
const SOURCE_H: f64 = 0.3;
/// The least height a chart's plot keeps once its title and source are placed.
const CHART_MIN_H: f64 = 1.0;
/// Below this height, stacked elements drop the gap between them.
const MIN_STACKED_H: f64 = 0.2;

/// Reads an element's style overrides, noting the ones that can't be used.
struct Overrides<'a> {
    element: &'a Element,
    theme: &'a Theme,
    notes: &'a mut Vec<String>,
}

impl<'a> Overrides<'a> {
    fn new(element: &'a Element, theme: &'a Theme, notes: &'a mut Vec<String>) -> Self {
        Overrides { element, theme, notes }
    }

    fn note(&mut self, key: &str, value: &Value) {
        self.notes.push(format!(
            "Element `{}`: `{key}: {value}` is not a value this pack knows, so it is left out.",
            self.element.id
        ));
    }

    /// `None` when the key is absent or unreadable, `Some(None)` for `"none"`.
    fn color(&mut self, key: &str) -> Option<Option<Color>> {
        let value = self.element.style.get(key)?;
        match value.as_str() {
            Some("none") => Some(None),
            Some(token) if self.theme.color(token).is_some() => Some(self.theme.color(token)),
            _ => {
                self.note(key, value);
                None
            }
        }
    }

    fn size(&mut self) -> Option<f64> {
        let value = self.element.style.get("size")?;
        let size = match value {
            Value::String(token) => self.theme.size(token),
            other => other.as_f64(),
        };
        match size.filter(|s| s.is_finite() && *s > 0.0) {
            Some(size) => Some(size),
            None => {
                self.note("size", value);
                None
            }
        }
    }

    /// How thick a line is, in points: `thin`, when nothing is said.
    fn weight(&mut self, thin: f64) -> f64 {
        match self.word("weight", &["thin", "medium", "thick"]).as_deref() {
            Some("medium") => 2.25,
            Some("thick") => 4.5,
            _ => thin,
        }
    }

    fn word(&mut self, key: &str, allowed: &[&str]) -> Option<String> {
        let value = self.element.style.get(key)?;
        match value.as_str().filter(|w| allowed.contains(w)) {
            Some(word) => Some(word.to_string()),
            None => {
                self.note(key, value);
                None
            }
        }
    }
}

/// What every element of a slide is laid out against.
struct Cx<'a> {
    layout: Option<&'a Layout>,
    theme: &'a Theme,
    sources: &'a dyn Sources,
    /// Where every placed element is drawn, by id, for connectors.
    targets: HashMap<String, Target>,
    /// What the rules of the web laid out, by id.
    laid: HashMap<String, Part>,
}

/// The layout with a name, or the blank one when the pack does not have it.
pub fn named<'a>(layouts: &'a [Layout], name: &str) -> Option<&'a Layout> {
    let find = |name| layouts.iter().find(|l| l.name == name);
    find(name).or_else(|| find("blank"))
}

/// Lay out a slide on a layout, reading data files and drawing modules from `sources`.
pub fn lay_out(slide: &Slide, layouts: &[Layout], theme: &Theme, sources: &dyn Sources) -> Scene {
    let filled = match facts::cites(slide) {
        true => facts::fill(slide, &sources.facts()),
        false => Cow::Borrowed(slide),
    };
    let slide = &*filled;
    let mut notes = Vec::new();
    let layout = named(layouts, &slide.layout);
    if layout.is_some_and(|l| l.name != slide.layout) {
        notes.push(format!("The layout `{}` is not in this pack; using `blank`.", slide.layout));
    }
    let mut cx = Cx { layout, theme, sources, targets: HashMap::new(), laid: HashMap::new() };
    let places = place(&slide.elements, layout, &mut notes);
    let mut page = None;
    let line = |e: &Element| matches!(e.body, Body::Connector { .. });
    let free = |e: &&Element| {
        matches!(e.place, Place::Flow { .. }) || line(e) && slide.layout == PAGE_LAYOUT
    };
    if slide.elements.iter().any(|e| free(&e)) {
        let own = Slide {
            elements: slide.elements.iter().filter(free).cloned().collect(),
            ..slide.clone()
        };
        let laid = lay_web(&own, None, &mut cx, &mut notes);
        page = laid.filter(|c| *c != theme.background);
    }
    for (id, target) in gather(&places, slide, &mut cx, &mut notes) {
        cx.targets.entry(id).or_insert(target);
    }
    let mut items = Vec::new();
    // What a person dragged away lies over the rest.
    let mut moved = Vec::new();
    let mut places = places.into_iter().peekable();
    for element in &slide.elements {
        let own = places.next_if(|(p, ..)| p.id == element.id);
        if cx.laid.contains_key(&element.id) && !line(element) {
            lay_part(element, &cx, &mut notes, &mut items, &mut moved);
        } else if let Some((element, rect, role)) = own {
            lay_element(&element, rect, Look::Role(&role), &cx, &mut notes, &mut items);
        }
    }
    items.extend(moved);
    Scene { slide: slide.id.clone(), items, page, notes }
}

/// Lay out by the rules of the web: the elements of a slide that stand in its rows and columns, or
/// the one that is `set` in a box of its own. Gives the fill of the page.
fn lay_web(
    slide: &Slide,
    set: Option<(Rect, &TextStyle)>,
    cx: &mut Cx<'_>,
    notes: &mut Vec<String>,
) -> Option<Color> {
    let sources = cx.sources;
    let layout = cx.layout;
    let sheet = house::sheet(cx.theme);
    let ask = scene::Ask {
        sheet: &sheet,
        page: (PAGE_W, PAGE_H),
        set: &|_| set.map(|(rect, style)| Set { rect, style: style.clone() }),
        size: &|e| match &e.body {
            Body::Image { src, .. } => {
                sources.picture(src).ok().map(|(w, h)| (w / scene::PX, h / scene::PX))
            }
            Body::Group { children } => {
                extent(&place(children, layout, &mut Vec::new())).map(|r| (r.w, r.h))
            }
            _ => None,
        },
    };
    match scene::lay(slide, &ask) {
        Ok(laid) => {
            notes.extend(laid.notes.into_iter().map(|n| format!("The styles: {n}.")));
            for (id, part) in &laid.parts {
                let mut target = Target { rect: part.rect, preset: None };
                match (&part.drawn, slide.element(id).map(|e| &e.body)) {
                    (Drawn::Line { .. }, _) => continue,
                    (Drawn::Frame(f), _) => target.preset = f.preset.clone(),
                    (Drawn::Leaf(style), Some(Body::Image { src, fit, .. })) => {
                        if let Ok(size) = sources.picture(src) {
                            target.rect = frame(part.rect, size, covers(fit.as_deref()), style);
                        }
                    }
                    (_, Some(Body::Icon { .. })) => target.rect = icons::square(part.rect),
                    _ => {}
                }
                cx.targets.insert(id.clone(), target);
            }
            for e in slide.all_elements() {
                let rect = laid.parts.get(&e.id).map(|p| p.rect);
                if let (Body::Group { children }, Some(rect)) = (&e.body, rect) {
                    let inner = inside(children, &rect, layout, &mut Vec::new());
                    let targets = gather(&inner, slide, cx, notes);
                    cx.targets.extend(targets);
                }
            }
            cx.laid.extend(laid.parts);
            laid.page.fill
        }
        Err(problem) => {
            notes.push(format!("The slide could not be laid out: {problem}."));
            None
        }
    }
}

/// Draw an element that the rules of the web laid out, and what it holds.
fn lay_part(
    element: &Element,
    cx: &Cx<'_>,
    notes: &mut Vec<String>,
    items: &mut Vec<Item>,
    moved: &mut Vec<Item>,
) {
    if matches!(element.body, Body::Connector { .. }) {
        let none = Rect::default();
        return lay_element(element, none, Look::Role("body"), cx, notes, items);
    }
    let Some(Part { rect, drawn }) = cx.laid.get(&element.id) else { return };
    let mut own = Vec::new();
    let item = |kind| Item { id: element.id.clone(), rect: *rect, kind };
    match (&element.body, drawn) {
        (Body::Box { children, .. }, Drawn::Frame(frame)) => {
            let mut inner = Vec::new();
            if !frame.paint.is_bare() {
                let id = format!("{}#box", element.id);
                inner.push(Item { id, rect: *rect, kind: ItemKind::Frame((**frame).clone()) });
            }
            for child in children {
                lay_part(child, cx, notes, &mut inner, moved);
            }
            own.push(item(ItemKind::Group { items: inner, loose: true, order: frame.order }));
        }
        (Body::Placeholder { text }, _) => {
            let style = TextStyle { color: cx.theme.muted.clone(), ..role_style(cx.theme, "body") };
            own.push(item(ItemKind::Placeholder { label: text.clone(), style: Some(style) }));
        }
        (_, Drawn::Frame(frame)) => own.push(item(ItemKind::Frame((**frame).clone()))),
        (_, Drawn::Grid(grid)) => own.push(item(ItemKind::Grid(grid.clone()))),
        (_, Drawn::Leaf(style)) => {
            lay_element(element, *rect, Look::Css(style), cx, notes, &mut own);
        }
        (_, Drawn::Line { .. }) => {}
    }
    match &element.place {
        Place::Flow { moved: Some(_) } => moved.extend(own),
        _ => items.extend(own),
    }
}

/// Where an element goes and the role of the zone it is in.
pub(crate) type Placed<'a> = (Cow<'a, Element>, Rect, String);

/// Each element of one list with its box and role. Elements sharing a zone stack top to bottom,
/// each with an equal share of its height; one with a box of its own only keeps the zone's role.
pub(crate) fn place<'a>(
    elements: &'a [Element],
    layout: Option<&Layout>,
    notes: &mut Vec<String>,
) -> Vec<Placed<'a>> {
    let mut out = Vec::new();
    for (at, element) in elements.iter().enumerate() {
        let connector = matches!(element.body, Body::Connector { .. });
        let (rect, role) = match &element.place {
            // It has no box of its own: its ends say where it is.
            _ if connector => (Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, "body".to_string()),
            Place::Box { r#box } => (*r#box, "body".to_string()),
            Place::Zone { zone, r#box: Some(r#box) } => {
                let role = layout.and_then(|l| l.zone(zone)).map_or("body", |z| &z.role);
                (*r#box, role.to_string())
            }
            Place::Zone { zone, .. } => match layout.and_then(|l| l.zone(zone)) {
                Some(z) => {
                    let in_zone = |e: &&Element| {
                        matches!(&e.place, Place::Zone { zone: z, r#box: None } if z == zone)
                            && !matches!(e.body, Body::Connector { .. })
                    };
                    let n = elements.iter().filter(in_zone).count() as f64;
                    let index = elements[..at].iter().filter(in_zone).count() as f64;
                    let mut gap = STACK_GAP;
                    if n > 1.0 && (z.rect.h - gap * (n - 1.0)) / n < MIN_STACKED_H {
                        notes.push(format!(
                            "Zone `{zone}` is too short for {n} elements, so they touch."
                        ));
                        gap = 0.0;
                    }
                    let h = (z.rect.h - gap * (n - 1.0)) / n;
                    let rect = Rect { y: z.rect.y + index * (h + gap), h, ..z.rect };
                    (rect, z.role.clone())
                }
                None => {
                    notes.push(format!(
                        "Element `{}` is placed in zone `{zone}`, which layout `{}` does not have.",
                        element.id,
                        layout.map_or("blank", |l| &l.name)
                    ));
                    continue;
                }
            },
            Place::Flow { .. } | Place::Unplaced => continue,
        };
        out.push((Cow::Borrowed(element), rect, role));
    }
    out
}

/// Whether something on the slide is not drawn, as it is in a zone the slide's layout does not have.
pub fn homeless(slide: &Slide, layouts: &[Layout]) -> bool {
    let layout = named(layouts, &slide.layout);
    slide.all_elements().any(|e| match &e.place {
        Place::Zone { zone, r#box: None } if !matches!(e.body, Body::Connector { .. }) => {
            layout.and_then(|l| l.zone(zone)).is_none()
        }
        _ => false,
    })
}

/// The elements of a group placed in its box: their own boxes, scaled so that their bounds fill it.
/// Text keeps its size, as it does when a group is resized in PowerPoint.
fn inside<'a>(
    children: &'a [Element],
    group: &Rect,
    layout: Option<&Layout>,
    notes: &mut Vec<String>,
) -> Vec<Placed<'a>> {
    let mut places = place(children, layout, notes);
    let Some(from) = extent(&places) else { return places };
    let map = scaled(from, *group);
    for (element, rect, _) in &mut places {
        *rect = map(*rect);
        // A connector's free ends move along.
        if let Body::Connector { from, to, .. } = &element.body
            && [from, to].iter().any(|e| matches!(e, End::Point { .. }))
        {
            let mut own = element.clone().into_owned();
            if let Body::Connector { from, to, .. } = &mut own.body {
                for end in [from, to] {
                    if let End::Point { x, y } = end {
                        let at = map(Rect { x: *x, y: *y, w: 0.0, h: 0.0 });
                        (*x, *y) = (at.x, at.y);
                    }
                }
            }
            *element = Cow::Owned(own);
        }
    }
    places
}

/// The space a group's elements take in their own coordinates: the box around them, or around the
/// free ends of its lines when it holds nothing else.
fn extent(places: &[Placed<'_>]) -> Option<Rect> {
    let line = |e: &Element| matches!(e.body, Body::Connector { .. });
    bounds(places.iter().filter(|(e, ..)| !line(e)).map(|(_, r, _)| *r)).or_else(|| {
        let ends = places.iter().flat_map(|(e, ..)| match &e.body {
            Body::Connector { from, to, .. } => vec![from, to],
            _ => vec![],
        });
        bounds(ends.filter_map(|end| match end {
            End::Point { x, y } => Some(Rect { x: *x, y: *y, w: 0.0, h: 0.0 }),
            End::Element { .. } => None,
        }))
    })
}

/// After an edit, give each boxed group whose elements now take another space a box that keeps
/// the rest of the slide's group where it was: without it, moving one element of a group would
/// rescale the others. Groups named in `given` have the box the edit gave them.
pub fn refit(before: &Slide, after: &mut Slide, given: &[&str], layouts: &[Layout]) {
    fn walk(elements: &mut [Element], before: &Slide, given: &[&str], layout: Option<&Layout>) {
        for e in elements {
            let Body::Group { children } = &mut e.body else { continue };
            if given.contains(&e.id.as_str()) {
                continue;
            }
            walk(children, before, given, layout);
            let Some(Element { body: Body::Group { children: old }, .. }) = before.element(&e.id)
            else {
                continue;
            };
            let Some(r#box) = e.place.own_box_mut() else { continue };
            let space = |list: &[Element]| extent(&place(list, layout, &mut Vec::new()));
            if let (Some(was), Some(now)) = (space(old), space(children))
                && was != now
            {
                *r#box = scaled(was, *r#box)(now);
            }
        }
    }
    let layout = layouts.iter().find(|l| l.name == after.layout);
    walk(&mut after.elements, before, given, layout);
}

/// The slide with some of its top-level elements in one new group `id`, where the front one of
/// them is. Everything stays where it is drawn. Nothing changes for fewer than two, and an element
/// that is drawn nowhere, in a zone the layout does not have, stays out of the group.
pub fn group(slide: &Slide, ids: &[String], id: &str, layouts: &[Layout]) -> Slide {
    let layout = named(layouts, &slide.layout);
    let places = place(&slide.elements, layout, &mut Vec::new());
    let children: Vec<Element> =
        boxed(places.iter().filter(|(e, ..)| ids.contains(&e.id)).cloned().collect());
    let around = extent(&place(&children, layout, &mut Vec::new()));
    let (Some(r#box), true) = (around, children.len() > 1) else { return slide.clone() };
    let picked: Vec<String> = children.iter().map(|c| c.id.clone()).collect();
    let mut elements = settled(&slide.elements, &picked, &places);
    let front = elements.iter().rposition(|e| picked.contains(&e.id)).expect("two were picked");
    let group = Element::new(id, Place::Box { r#box }, Body::Group { children });
    elements.insert(front + 1, group);
    elements.retain(|e| !picked.contains(&e.id));
    Slide { elements, ..slide.clone() }
}

/// The slide with these top-level groups taken apart, and the ids of what was in them. What a
/// group held stays where it is drawn, and a line that joined a group joins the largest of it.
pub fn ungroup(slide: &Slide, ids: &[String], layouts: &[Layout]) -> (Slide, Vec<String>) {
    let layout = named(layouts, &slide.layout);
    let mut freed = Vec::new();
    let mut heirs: HashMap<String, Option<String>> = HashMap::new();
    let mut elements = Vec::new();
    let places = place(&slide.elements, layout, &mut Vec::new());
    for e in settled(&slide.elements, ids, &places) {
        let placed = places.iter().find(|(p, ..)| p.id == e.id);
        let (Body::Group { children }, true, Some((_, rect, _))) =
            (&e.body, ids.contains(&e.id), placed)
        else {
            elements.push(e);
            continue;
        };
        let inside = inside(children, rect, layout, &mut Vec::new());
        let heir = inside
            .iter()
            .filter(|(c, ..)| !matches!(c.body, Body::Connector { .. }))
            .max_by(|(_, a, _), (_, b, _)| (a.w * a.h).total_cmp(&(b.w * b.h)));
        heirs.insert(e.id.clone(), heir.map(|(c, ..)| c.id.clone()));
        let drawn = boxed(inside);
        for child in children {
            // One drawn nowhere comes out as it is.
            let mut child = drawn.iter().find(|c| c.id == child.id).unwrap_or(child).clone();
            child.build = child.build.or(e.build);
            freed.push(child.id.clone());
            elements.push(child);
        }
    }
    rejoin(&mut elements, &heirs);
    (Slide { elements, ..slide.clone() }, freed)
}

/// The slide with what shares a zone with one of `leaving` in the boxes it is drawn in, before those
/// are given places of their own.
pub fn settle_beside(slide: &Slide, leaving: &[String], layouts: &[Layout]) -> Slide {
    let layout = named(layouts, &slide.layout);
    let places = place(&slide.elements, layout, &mut Vec::new());
    Slide { elements: settled(&slide.elements, leaving, &places), ..slide.clone() }
}

/// Elements with those that share a zone with one in `leaving` in the boxes they are drawn in, so
/// they do not spread over the room it leaves.
fn settled(elements: &[Element], leaving: &[String], places: &[Placed<'_>]) -> Vec<Element> {
    let stacked = |e: &Element| match &e.place {
        Place::Zone { zone, r#box: None } if !matches!(e.body, Body::Connector { .. }) => {
            Some(zone.clone())
        }
        _ => None,
    };
    let zones: Vec<String> =
        elements.iter().filter(|e| leaving.contains(&e.id)).filter_map(stacked).collect();
    elements
        .iter()
        .map(|e| {
            let shares = stacked(e).is_some_and(|z| zones.contains(&z)) && !leaving.contains(&e.id);
            let place = places.iter().find(|(p, ..)| p.id == e.id);
            match place {
                Some(place) if shares => boxed(vec![place.clone()]).remove(0),
                _ => e.clone(),
            }
        })
        .collect()
}

/// Point the lines that joined something in `heirs` at what takes its place. One that nothing can
/// take the place of goes.
fn rejoin(elements: &mut Vec<Element>, heirs: &HashMap<String, Option<String>>) {
    elements.retain_mut(|e| match &mut e.body {
        Body::Group { children } | Body::Box { children, .. } => {
            rejoin(children, heirs);
            true
        }
        Body::Connector { from, to, .. } => [from, to].into_iter().all(|end| {
            let End::Element { element, .. } = end else { return true };
            match heirs.get(element.as_str()) {
                Some(Some(heir)) => {
                    *element = heir.clone();
                    true
                }
                Some(None) => false,
                None => true,
            }
        }),
        _ => true,
    });
}

/// Placed elements as elements with a box of their own, to a ten-thousandth of an inch.
pub(crate) fn boxed(places: Vec<Placed<'_>>) -> Vec<Element> {
    let near = |v: f64| (v * 1e4).round() / 1e4;
    places
        .into_iter()
        .map(|(e, rect, _)| {
            let mut e = e.into_owned();
            if !matches!(e.body, Body::Connector { .. }) {
                e.place.put(Rect {
                    x: near(rect.x),
                    y: near(rect.y),
                    w: near(rect.w),
                    h: near(rect.h),
                });
            }
            e
        })
        .collect()
}

/// The box around boxes.
pub fn bounds(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects.reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
    })
}

/// Take a box in `from` to its place in `to`.
fn scaled(from: Rect, to: Rect) -> impl Fn(Rect) -> Rect {
    let kx = if from.w > 0.0 { to.w / from.w } else { 1.0 };
    let ky = if from.h > 0.0 { to.h / from.h } else { 1.0 };
    move |r| Rect {
        x: to.x + (r.x - from.x) * kx,
        y: to.y + (r.y - from.y) * ky,
        w: r.w * kx,
        h: r.h * ky,
    }
}

/// Where every element is drawn, inside groups too. What cannot be laid out is noted when it is
/// drawn, not here. What is set by the rules of the web in its box is laid out on the way.
fn gather(
    places: &[Placed<'_>],
    slide: &Slide,
    cx: &mut Cx<'_>,
    said: &mut Vec<String>,
) -> Vec<(String, Target)> {
    let mut out = Vec::new();
    let mut notes = Vec::new();
    for (e, rect, role) in places {
        if flows(e) || matches!(&e.body, Body::Connector { .. }) && scene::styled(e) {
            let own = Slide { elements: vec![e.clone().into_owned()], ..slide.clone() };
            let style = role_style(cx.theme, role);
            lay_web(&own, Some((*rect, &style)), cx, said);
            continue;
        }
        let mut target = Target { rect: *rect, preset: None };
        match &e.body {
            Body::Connector { .. } => continue,
            Body::Group { children } => {
                let inner = inside(children, rect, cx.layout, &mut notes);
                out.extend(gather(&inner, slide, cx, said))
            }
            Body::Icon { .. } => target.rect = icons::square(*rect),
            Body::Image { src, fit, .. } => {
                if let Ok(size) = cx.sources.picture(src) {
                    let style =
                        text_style(role, cx.theme, &mut Overrides::new(e, cx.theme, &mut notes));
                    target.rect = frame(*rect, size, covers(fit.as_deref()), &style);
                }
            }
            Body::Shape { shape, .. } => target.preset = Some(shape.clone()),
            // A table is as tall as its rows.
            Body::Table(t) if !t.rows.is_empty() => {
                let style =
                    text_style(role, cx.theme, &mut Overrides::new(e, cx.theme, &mut notes));
                target.rect.h = table::lay_out(t, rect, style, None, cx.theme).height();
            }
            _ => {}
        }
        out.push((e.id.clone(), target));
    }
    out
}

/// What a shape is filled with, unless it is left open or is a line: the accent when it does not
/// say, or says something the pack does not know.
pub(crate) fn shape_fill(shape: &Element, theme: &Theme) -> Option<Color> {
    let own = shape.style.get("fill").and_then(Value::as_str);
    let line = matches!(&shape.body, Body::Shape { shape, .. } if shape == "line");
    let open = line || own == Some("none");
    (!open).then(|| own.and_then(|c| theme.color(c)).unwrap_or_else(|| theme.accent.clone()))
}

/// How an element's text looks: its zone's role, then the element type's defaults, then its own
/// overrides.
fn text_style(role: &str, theme: &Theme, overrides: &mut Overrides<'_>) -> TextStyle {
    let mut style = role_style(theme, role);
    match &overrides.element.body {
        Body::Image { .. } => {
            style.align = "center".into();
            style.anchor = "middle".into();
        }
        Body::Shape { .. } => {
            style.align = "center".into();
            style.anchor = "middle".into();
            // Words on a filled shape are in whichever of the pack's text and page colours reads
            // better there; a zone's own colour may be the fill.
            if let Some(fill) = shape_fill(overrides.element, theme) {
                let on = |c: &str| contrast(c, &fill);
                let light = on(&theme.background) > on(&theme.text);
                style.color = if light { &theme.background } else { &theme.text }.clone();
            }
        }
        Body::Icon { .. } => style.color = theme.accent.clone(),
        Body::Chart(_) => style.size = theme.size("chart").unwrap_or(style.size),
        Body::Table(_) => style.size = theme.size("body-sm").unwrap_or(style.size),
        _ => {}
    }
    if let Some(c) = overrides.color("color") {
        style.color = c.unwrap_or(style.color);
    }
    if let Some(font) = overrides.word("font", &["heading", "body"]) {
        style.font = if font == "heading" { &theme.heading_font } else { &theme.body_font }.clone();
    }
    if let Some(size) = overrides.size() {
        style.size = size;
    }
    // Words of a language that is written from the right begin there, unless the pack or the element
    // sets them otherwise. A list keeps its bullets on the left.
    if let Body::Text { text } = &overrides.element.body
        && style.align == "left"
        && markup::from_right(&markup::plain(text))
        && markup::parse(text).iter().all(|p| p.bullet == 0)
    {
        style.align = "right".into();
    }
    if let Some(align) = overrides.word("align", &["left", "center", "right"]) {
        style.align = align;
    }
    if let Some(anchor) = overrides.word("anchor", &["top", "middle", "bottom"]) {
        style.anchor = anchor;
    }
    style
}

/// Where the look of an element's words comes from.
#[derive(Clone, Copy)]
enum Look<'a> {
    /// The role of its zone, and its own styles.
    Role(&'a str),
    /// The rules of the web, its own styles counted in.
    Css(&'a TextStyle),
}

/// Lay out one element in its box.
fn lay_element(
    element: &Element,
    mut rect: Rect,
    look: Look<'_>,
    cx: &Cx<'_>,
    notes: &mut Vec<String>,
    items: &mut Vec<Item>,
) {
    let Cx { theme, sources, .. } = cx;
    let mut overrides = Overrides::new(element, theme, notes);
    let style = match look {
        Look::Role(role) => text_style(role, theme, &mut overrides),
        Look::Css(style) => style.clone(),
    };
    let kind = match &element.body {
        Body::Text { text } => ItemKind::Text { paragraphs: markup::parse(text), style },
        Body::Shape { shape, text } => ItemKind::Shape {
            preset: if SHAPES.contains(&shape.as_str()) {
                shape.clone()
            } else {
                overrides.notes.push(format!(
                    "Element `{}` asks for a `{shape}` shape, which is drawn as a rectangle.",
                    element.id
                ));
                "rect".into()
            },
            fill: overrides.color("fill").unwrap_or_else(|| Some(theme.accent.clone())),
            line: overrides.color("line").flatten(),
            weight: overrides.weight(1.0),
            paragraphs: text.as_deref().map(markup::parse).unwrap_or_default(),
            style,
        },
        Body::Chart(chart) => {
            let rows = match &chart.data {
                ChartData::Rows { rows } => Ok(rows.clone()),
                ChartData::Csv { csv } => sources.rows(csv),
            };
            match rows.and_then(|r| chart_rows(chart.chart, &r)) {
                Ok(read) => {
                    for warning in read.warnings {
                        notes.push(format!("Chart `{}`: {warning}.", element.id));
                    }
                    // The exhibit title sits above the plot and the source below it, as
                    // text of their own so every renderer draws them the same way.
                    // Each is placed only while the plot keeps its least height.
                    let mut left_out = Vec::new();
                    if let Some(title) = chart_heading(chart) {
                        if rect.h - EXHIBIT_H >= CHART_MIN_H {
                            let style = TextStyle { bold: true, size: 12.0, ..style.clone() };
                            items.push(Item {
                                id: format!("{}#exhibit", element.id),
                                rect: Rect { h: EXHIBIT_H, ..rect },
                                kind: ItemKind::Text { paragraphs: markup::parse(&title), style },
                            });
                            rect.y += EXHIBIT_H;
                            rect.h -= EXHIBIT_H;
                        } else {
                            left_out.push(if chart.exhibit.is_some() {
                                "exhibit title"
                            } else {
                                "units"
                            });
                        }
                    }
                    if let Some(source) = &chart.source {
                        if rect.h - SOURCE_H >= CHART_MIN_H {
                            let text = if source.starts_with("Source") {
                                source.clone()
                            } else {
                                format!("Source: {source}")
                            };
                            items.push(Item {
                                id: format!("{}#source", element.id),
                                rect: Rect { y: rect.y + rect.h - SOURCE_H, h: SOURCE_H, ..rect },
                                kind: ItemKind::Text {
                                    paragraphs: markup::parse(&text),
                                    style: role_style(theme, "small"),
                                },
                            });
                            rect.h -= SOURCE_H;
                        } else {
                            left_out.push("source");
                        }
                    }
                    if !left_out.is_empty() {
                        notes.push(format!(
                            "Chart `{}` is too short to show its {}.",
                            element.id,
                            left_out.join(" and ")
                        ));
                    }
                    let mut scene = ChartScene {
                        spec: chart.clone(),
                        categories: read.categories,
                        series: read.series,
                        totals: read.totals,
                        values: false,
                        colors: theme.series.clone(),
                        style,
                    };
                    overlay::sort(&mut scene);
                    for problem in overlay::problems(&scene, &rect) {
                        notes.push(format!("Chart `{}`: {problem}.", element.id));
                    }
                    ItemKind::Chart(scene)
                }
                Err(problem) => {
                    notes.push(format!("Chart `{}`: {problem}.", element.id));
                    ItemKind::Placeholder {
                        label: format!("Chart data missing: {problem}"),
                        style: None,
                    }
                }
            }
        }
        Body::Embed { kind, src, view } => {
            ItemKind::Embed { canvas: kind.clone(), src: src.clone(), view: view.clone() }
        }
        Body::Diagram { module, rows, .. } => {
            diagram_item(element, module, rows, &rect, theme, *sources, notes)
        }
        Body::Image { src, alt, fit } => match sources.picture(src) {
            Ok(size) => {
                if let Some(other) = fit.as_deref().filter(|f| !["contain", "cover"].contains(f)) {
                    notes.push(format!(
                        "Image `{}`: its fit is `{other}`; use contain (the whole picture) or cover (fill the box).",
                        element.id
                    ));
                }
                let cover = covers(fit.as_deref());
                let room = rect;
                rect = frame(rect, size, cover, &style);
                let (width, height) = size;
                ItemKind::Image(PictureScene {
                    src: src.clone(),
                    alt: alt.clone(),
                    width,
                    height,
                    cover,
                    room,
                })
            }
            Err(problem) => {
                notes.push(format!("Image `{}`: {problem}.", element.id));
                ItemKind::Placeholder { label: format!("Picture missing: {problem}"), style: None }
            }
        },
        Body::Icon { icon } => match icons::drawing(icon, style.color) {
            Ok(drawing) => ItemKind::Icon { icon: icon.clone(), drawing },
            Err(problem) => {
                notes.push(format!("Icon `{}`: {problem}.", element.id));
                ItemKind::Placeholder { label: format!("No icon `{icon}`"), style: None }
            }
        },
        Body::Placeholder { text } => ItemKind::Placeholder {
            label: text.clone(),
            style: Some(TextStyle { color: theme.muted.clone(), ..style }),
        },
        Body::Table(t) if t.rows.is_empty() => {
            notes.push(format!("Table `{}` has no rows.", element.id));
            ItemKind::Placeholder { label: "Table with no rows".into(), style: None }
        }
        Body::Table(t) => {
            let line = overrides.color("line").flatten();
            let scene = table::lay_out(t, &rect, style, line, theme);
            rect.h = scene.height();
            ItemKind::Table(scene)
        }
        Body::Group { children } => {
            let mut inner = Vec::new();
            for (child, place, role) in inside(children, &rect, cx.layout, notes) {
                // One that is set by the rules of the web is laid out already.
                if cx.laid.contains_key(&child.id) {
                    let mut moved = Vec::new();
                    lay_part(&child, cx, notes, &mut inner, &mut moved);
                    inner.extend(moved);
                } else {
                    lay_element(&child, place, Look::Role(&role), cx, notes, &mut inner);
                }
            }
            ItemKind::Group { items: inner, loose: false, order: None }
        }
        Body::Connector { from, to, arrow, from_side, to_side, label } => {
            // What the sheet says of lines, on a slide that has it.
            let sheet = match cx.laid.get(&element.id).map(|p| &p.drawn) {
                Some(Drawn::Line { style, weight, dashed }) => Some((style, *weight, *dashed)),
                _ => None,
            };
            let ink = sheet.map_or(&theme.structure, |(style, ..)| &style.color).clone();
            let words = sheet.map_or_else(|| role_style(theme, "small"), |s| s.0.clone());
            let dash = overrides.word("dash", &["solid", "dash"]);
            let line = connector::Look {
                color: overrides.color("line").flatten().unwrap_or(ink),
                elbow: overrides.word("route", &["straight", "elbow"]).map(|r| r == "elbow"),
                dashed: dash.map_or(sheet.is_some_and(|s| s.2), |d| d == "dash"),
                weight: overrides.weight(sheet.map_or(1.25, |s| s.1)),
                sides: (*from_side, *to_side),
                label: label.clone().map(|text| (markup::plain(&text), words)),
            };
            match connector::lay_out(from, to, arrow.as_deref(), line, &cx.targets) {
                Ok(scene) => {
                    rect = scene.bounds();
                    ItemKind::Connector(scene)
                }
                Err(problem) => {
                    notes.push(format!("Connector `{}` {problem}.", element.id));
                    return;
                }
            }
        }
        other => ItemKind::Placeholder {
            label: format!("{} (not drawn yet)", other.kind()),
            style: None,
        },
    };
    items.push(Item { id: element.id.clone(), rect, kind });
}

/// The smallest size a diagram's label may draw at on the slide, in points.
pub const DIAGRAM_MIN_PT: f64 = 9.0;

fn diagram_item(
    element: &Element,
    module: &str,
    rows: &Option<String>,
    rect: &Rect,
    theme: &Theme,
    sources: &dyn Sources,
    notes: &mut Vec<String>,
) -> ItemKind {
    let id = &element.id;
    let read = diagram::module_path(module).and_then(|path| sources.module(&path));
    let rows = rows.as_deref().map(|csv| sources.rows(csv)).transpose();
    let compiled = match (read, rows) {
        (Err(problem), _) | (_, Err(problem)) => Err(problem),
        (Ok(source), Ok(rows)) => diagram::compile(&source, theme, rows.as_deref()).map_err(|p| {
            let first: Vec<String> = p.iter().take(3).map(|p| p.to_string()).collect();
            format!("the drawing module breaks the contract ({})", first.join("; "))
        }),
    };
    match compiled {
        Ok(drawing) => {
            let v = drawing.view;
            let scale = (rect.w * 72.0 / v.w).min(rect.h * 72.0 / v.h);
            let smallest =
                diagram::labels(&drawing).iter().map(|l| l.size).fold(f64::INFINITY, f64::min);
            if smallest.is_finite() && smallest * scale < DIAGRAM_MIN_PT - 0.05 {
                notes.push(format!(
                    "Diagram `{id}`: its smallest label draws at {:.1} pt, under {DIAGRAM_MIN_PT} pt; give it a larger zone or a smaller viewBox.",
                    smallest * scale
                ));
            }
            ItemKind::Diagram { drawing }
        }
        Err(_) if module.is_empty() => {
            ItemKind::Placeholder { label: "This diagram is not drawn yet".into(), style: None }
        }
        Err(problem) => {
            notes.push(format!("Diagram `{id}`: {problem}."));
            ItemKind::Placeholder {
                label: format!("Diagram `{module}` is not drawn: {problem}"),
                style: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn slide(value: Value) -> Slide {
        serde_json::from_value(value).unwrap()
    }

    fn no_csv(_: &str) -> Result<Vec<Vec<Value>>, String> {
        Err("no files in this test".into())
    }

    #[test]
    fn a_group_moves_and_scales_its_children() {
        let s = slide(json!({"id":"s","layout":"blank","elements":[
            {"id":"g","box":{"x":2.0,"y":2.0,"w":8.0,"h":2.0},"type":"group","children":[
                {"id":"a","box":{"x":0.0,"y":0.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"},
                {"id":"b","box":{"x":3.0,"y":0.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"},
                {"id":"c","type":"connector","from":{"element":"a"},"to":{"element":"b"}},
                {"id":"d","type":"connector","from":{"x":0.0,"y":1.0},"to":{"x":4.0,"y":1.0},"arrow":"none"}]},
            {"id":"n","type":"connector","from":{"element":"g"},"to":{"x":6.0,"y":6.0}}]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        let find = |id: &str| scene.parts(id)[0].rect;
        assert_eq!(find("b"), Rect { x: 8.0, y: 2.0, w: 2.0, h: 2.0 });
        // The line between them runs from edge to edge, and the free one moved along.
        assert_eq!(find("c"), Rect { x: 4.0, y: 3.0, w: 4.0, h: 0.0 });
        assert_eq!(find("d"), Rect { x: 2.0, y: 4.0, w: 8.0, h: 0.0 });
        assert_eq!(find("n"), Rect { x: 6.0, y: 4.0, w: 0.0, h: 2.0 });
        assert_eq!(scene.leaves().count(), 5);
        assert_eq!(serde_json::to_value(&s).unwrap()["elements"][1].get("zone"), None);
    }

    #[test]
    fn a_picture_keeps_its_shape_or_fills_its_box() {
        struct Wide;
        impl Sources for Wide {
            fn rows(&self, _: &str) -> Result<Rows, String> {
                Err("none".into())
            }
            fn picture(&self, path: &str) -> Result<(f64, f64), String> {
                if path == "a.png" { Ok((800.0, 400.0)) } else { Err("`b.png` is gone".into()) }
            }
        }
        let place = json!({"x":1.0,"y":1.0,"w":4.0,"h":4.0});
        let s = slide(json!({"id":"s","layout":"blank","elements":[
            {"id":"a","box":place,"type":"image","src":"a.png","alt":"A"},
            {"id":"b","box":place,"type":"image","src":"a.png","alt":"A","fit":"cover"},
            {"id":"c","box":place,"type":"image","src":"b.png","alt":"B"},
            {"id":"d","box":place,"type":"image","src":"a.png","alt":"A","style":{"anchor":"top"}},
            {"id":"l","type":"connector","from":{"element":"a"},"to":{"x":3.0,"y":6.0}}]}));
        assert_eq!(needs(&s).pictures, ["a.png", "b.png"]);
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &Wide);
        assert_eq!(scene.items[0].rect, Rect { x: 1.0, y: 2.0, w: 4.0, h: 2.0 });
        assert_eq!(scene.items[3].rect.y, 1.0);
        assert_eq!(scene.items[4].rect.y, 4.0, "the line leaves the picture, not its box");
        let ItemKind::Image(cover) = &scene.items[1].kind else { panic!() };
        assert_eq!((scene.items[1].rect.h, cover.crop(&scene.items[1].rect)), (4.0, (0.25, 0.0)));
        assert!(matches!(scene.items[2].kind, ItemKind::Placeholder { .. }));
        assert_eq!(scene.notes, ["Image `c`: `b.png` is gone."]);
    }

    #[test]
    fn a_connector_meets_a_table_where_it_is_drawn() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"main","type":"table","rows":[["A","B"],["1","2"]]},
            {"id":"e","zone":"rail","type":"text","text":""},
            {"id":"c","type":"connector","from":{"element":"t"},"to":{"x":6.0,"y":6.5}}]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let (t, c) = (scene.parts("t")[0].rect, scene.parts("c")[0].rect);
        assert!(t.h < 1.0 && (c.y - (t.y + t.h)).abs() < 1e-9, "{t:?} {c:?}");
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"main","type":"table","rows":[]}]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert_eq!(scene.notes, ["Table `t` has no rows."]);
        assert!(matches!(scene.items[0].kind, ItemKind::Placeholder { .. }));
    }

    #[test]
    fn a_group_of_lines_fills_its_box() {
        let s = slide(json!({"id":"s","layout":"blank","elements":[
            {"id":"g","box":{"x":2.0,"y":2.0,"w":4.0,"h":2.0},"type":"group","children":[
                {"id":"a","type":"connector","from":{"x":0.0,"y":0.0},"to":{"x":1.0,"y":0.0}},
                {"id":"b","type":"connector","from":{"x":0.0,"y":1.0},"to":{"x":1.0,"y":1.0}}]}]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert_eq!(scene.parts("b")[0].rect, Rect { x: 2.0, y: 4.0, w: 4.0, h: 0.0 });
    }

    #[test]
    fn a_group_is_refitted_when_one_of_its_elements_moves() {
        let make = |bx: f64| {
            slide(json!({"id":"s","layout":"blank","elements":[
                {"id":"g","box":{"x":2.0,"y":2.0,"w":8.0,"h":2.0},"type":"group","children":[
                    {"id":"a","box":{"x":0.0,"y":0.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"},
                    {"id":"b","box":{"x":bx,"y":0.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"}]}]}))
        };
        let (before, mut after) = (make(3.0), make(5.0));
        let mut kept = after.clone();
        refit(&before, &mut kept, &["g"], &neutral_layouts());
        assert_eq!(kept, after);
        refit(&before, &mut after, &["b"], &neutral_layouts());
        let scene = lay_out(&after, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert_eq!(scene.parts("a")[0].rect, Rect { x: 2.0, y: 2.0, w: 2.0, h: 2.0 });
        assert_eq!(scene.parts("b")[0].rect, Rect { x: 12.0, y: 2.0, w: 2.0, h: 2.0 });
    }

    #[test]
    fn elements_land_in_their_zones() {
        let s = slide(json!({"id":"s","layout":"exhibit-rail","elements":[
            {"id":"t","zone":"title","type":"text","text":"A **title**"},
            {"id":"r","zone":"rail","type":"text","text":"- a point"},
            {"id":"b","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"shape","shape":"rect","style":{"fill":"series-2"}}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
        assert_eq!(scene.items[0].rect, Rect { x: 0.6, y: 0.5, w: 12.13, h: 0.85 });
        let ItemKind::Text { style, paragraphs } = &scene.items[0].kind else { panic!() };
        assert!(style.bold && style.size == 24.0);
        assert!(paragraphs[0].runs[1].bold);
        assert_eq!(scene.items[1].rect.x, 9.0);
        let ItemKind::Shape { fill, .. } = &scene.items[2].kind else { panic!() };
        assert_eq!(fill.as_deref(), Some("#8aa9c8"));
    }

    #[test]
    fn elements_sharing_a_zone_stack() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"a","zone":"main","type":"text","text":"one"},
            {"id":"b","zone":"main","type":"text","text":"two"}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let (a, b) = (scene.items[0].rect, scene.items[1].rect);
        assert!((a.h - b.h).abs() < 1e-9);
        assert!((b.y - (a.y + a.h + 0.15)).abs() < 1e-9);
    }

    #[test]
    fn chart_rows_become_series() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"c","zone":"main","type":"chart","chart":"column","data":{"rows":[
                ["Quarter","Hours","Target"],["Q1",300,"350"],["Q2",420,null]
            ]}}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let ItemKind::Chart(chart) = &scene.items[0].kind else { panic!("{:?}", scene.items[0]) };
        assert_eq!(chart.categories, ["Q1", "Q2"]);
        assert_eq!(chart.series[0].values, [Some(300.0), Some(420.0)]);
        assert_eq!(chart.series[1].values, [Some(350.0), None]);
    }

    #[test]
    fn problems_become_notes_and_placeholders() {
        let s = slide(json!({"id":"s","layout":"nope","elements":[
            {"id":"c","zone":"main","type":"chart","chart":"column","data":{"csv":"data/x.csv"}},
            {"id":"z","zone":"rail","type":"text","text":"x"}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert_eq!(scene.notes.len(), 3, "{:?}", scene.notes);
        assert!(matches!(scene.items[0].kind, ItemKind::Placeholder { .. }));
    }

    #[test]
    fn color_tokens() {
        let t = Theme::neutral();
        assert_eq!(t.color("series-1").as_deref(), Some("#2f5d8a"));
        assert_eq!(t.color("#123456").as_deref(), Some("#123456"));
        assert_eq!(t.color("series-0"), None);
        assert_eq!(t.color("loud"), None);
        assert_eq!(t.color("#zzzzzz"), None);
        assert_eq!(t.color("#ABCDEF").as_deref(), Some("#abcdef"));
    }

    #[test]
    fn overrides_win_over_type_defaults_and_bad_ones_are_noted() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"a","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"shape","shape":"rect",
             "text":"Step 1","style":{"align":"left","font":"heading","fill":"none","line":"structure"}},
            {"id":"b","box":{"x":1.0,"y":3.0,"w":2.0,"h":1.0},"type":"shape","shape":"rect",
             "style":{"fill":"acent","size":"body-sm"}},
            {"id":"c","zone":"main","type":"chart","chart":"column","style":{"size":14},
             "data":{"rows":[["Q","H"],["Q1",1]]}}
        ]}));
        let theme = Theme { heading_font: "Serif".into(), ..Theme::neutral() };
        let scene = lay_out(&s, &neutral_layouts(), &theme, &no_csv);
        let ItemKind::Shape { fill, line, style, .. } = &scene.items[0].kind else { panic!() };
        assert_eq!((fill, line.as_deref()), (&None, Some("#3d3d38")));
        assert_eq!(style.font, "Serif");
        assert_eq!((style.align.as_str(), style.anchor.as_str()), ("left", "middle"));
        let ItemKind::Shape { fill, style, .. } = &scene.items[1].kind else { panic!() };
        assert_eq!((fill.as_deref(), style.size), (Some("#2f5d8a"), 12.0));
        let ItemKind::Chart(chart) = &scene.items[2].kind else { panic!() };
        assert_eq!(chart.style.size, 14.0);
        assert_eq!(scene.notes.len(), 1, "{:?}", scene.notes);
        assert!(scene.notes[0].contains("`b`") && scene.notes[0].contains("acent"));
    }

    #[test]
    fn words_on_a_shape_read_on_its_fill() {
        let s = slide(json!({"id":"s","layout":"process","elements":[
            {"id":"a","zone":"first-step","type":"shape","shape":"chevron","text":"Read"},
            {"id":"b","zone":"second-step","type":"shape","shape":"rect","text":"Sort","style":{"fill":"series-4"}},
            {"id":"c","zone":"third-step","type":"shape","shape":"rect","text":"Pay","style":{"fill":"none"}},
            {"id":"d","zone":"fourth-step","type":"shape","shape":"rect","text":"Close","style":{"color":"series-5"}},
            {"id":"e","zone":"first","type":"shape","shape":"line","text":"Phase 2"},
        ]}));
        let theme = Theme::neutral();
        let scene = lay_out(&s, &neutral_layouts(), &theme, &no_csv);
        let inks: Vec<&str> = scene
            .items
            .iter()
            .map(|i| match &i.kind {
                ItemKind::Shape { style, .. } => style.color.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            inks,
            [&theme.background, &theme.text, &theme.accent, &theme.series[4], &theme.text]
        );
    }

    #[test]
    fn a_short_zone_and_repeated_ids_still_stack() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"a","zone":"tracker","type":"text","text":"x"},
            {"id":"a","zone":"tracker","type":"text","text":"y"},
            {"id":"a","zone":"tracker","type":"text","text":"z"}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let ys: Vec<f64> = scene.items.iter().map(|i| i.rect.y).collect();
        assert!(ys[0] < ys[1] && ys[1] < ys[2], "{ys:?}");
        assert!(scene.items.iter().all(|i| i.rect.h > 0.0));
        assert!(scene.notes[0].contains("too short"), "{:?}", scene.notes);
    }

    #[test]
    fn commas_set_off_thousands_and_nothing_else() {
        let read = ["1,200", " -1,234,567.5 ", "0.25", "1,5", "1,2000", ",500", "1.5,000", "soon"]
            .map(number_in);
        let none = None;
        assert_eq!(
            read,
            [Some(1200.0), Some(-1_234_567.5), Some(0.25), none, none, none, none, none]
        );
    }

    #[test]
    fn units_in_words_are_said_once_above_the_chart() {
        let heading = |extra: Value| {
            let mut chart = json!({"chart":"bar","data":{"rows":[]}});
            chart.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            chart_heading(&serde_json::from_value(chart).unwrap())
        };
        assert_eq!(
            heading(json!({"exhibit":"Claims by step","units":"days"})).as_deref(),
            Some("Claims by step (days)")
        );
        let said = json!({"exhibit":"**Hours** freed, 2027","units":"hours"});
        assert_eq!(heading(said).as_deref(), Some("**Hours** freed, 2027"));
        assert_eq!(heading(json!({"units":"hours a week"})).as_deref(), Some("Hours a week"));
        assert_eq!(heading(json!({"exhibit":"Cost","units":"$m"})).as_deref(), Some("Cost"));
        assert_eq!(heading(json!({"units":"%"})), None);
        assert_eq!(heading(json!({"units":"new hires"})).as_deref(), Some("New hires"));
        assert_eq!(heading(json!({"units":"kWh"})).as_deref(), Some("kWh"));
        assert_eq!(heading(json!({"units":"mg per litre"})).as_deref(), Some("mg per litre"));
        assert_eq!(
            heading(json!({"exhibit":"Cost per claim, 2027","units":"$ per claim"})).as_deref(),
            Some("Cost per claim, 2027 ($ per claim)")
        );
    }

    #[test]
    fn odd_chart_rows_are_reported() {
        let only_header = vec![vec![json!("Q"), json!("H")]];
        assert!(chart_series(&only_header).unwrap_err().contains("no data rows"));
        let rows = vec![
            vec![json!("Q"), json!("H")],
            vec![json!("Q1"), json!("NaN"), json!(3)],
            vec![json!("Q2"), json!("inf")],
        ];
        let read = chart_series(&rows).unwrap();
        assert_eq!(read.series[0].values, [None, None]);
        assert_eq!(read.warnings.len(), 1);
    }

    #[test]
    fn a_chart_gets_its_exhibit_title_and_source() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"c","zone":"main","type":"chart","chart":"column","exhibit":"Hours, 2026",
             "source":"team survey","data":{"rows":[["Q","H"],["Q1",1]]}}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let ids: Vec<&str> = scene.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["c#exhibit", "c#source", "c"]);
        let layouts = neutral_layouts();
        let main = layouts.iter().find(|l| l.name == "exhibit").unwrap().zone("main").unwrap().rect;
        assert_eq!(scene.items[2].rect.y, main.y + EXHIBIT_H);
        assert!((scene.items[2].rect.h - (main.h - EXHIBIT_H - SOURCE_H)).abs() < 1e-9);
        let ItemKind::Text { paragraphs, .. } = &scene.items[1].kind else { panic!() };
        assert_eq!(paragraphs[0].plain(), "Source: team survey");
    }

    #[test]
    fn a_short_chart_keeps_what_fits_and_says_what_does_not() {
        let chart = |extra: Value| {
            let mut c = json!({"id":"c","box":{"x":0.0,"y":0.0,"w":4.0,"h":1.4},"type":"chart",
                "chart":"column","data":{"rows":[["Q","H"],["Q1",1]]}});
            c.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            slide(json!({"id":"s","layout":"blank","elements":[c]}))
        };
        let both = chart(json!({"exhibit":"Hours","source":"survey"}));
        let scene = lay_out(&both, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let ids: Vec<&str> = scene.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["c#exhibit", "c"]);
        assert_eq!(scene.notes, ["Chart `c` is too short to show its source."]);
        let mut tiny = chart(json!({}));
        if let Place::Box { r#box } = &mut tiny.elements[0].place {
            r#box.h = 0.8;
        }
        let scene = lay_out(&tiny, &neutral_layouts(), &Theme::neutral(), &no_csv);
        assert!(scene.notes.is_empty(), "{:?}", scene.notes);
    }

    #[test]
    fn an_unknown_shape_is_a_rectangle_with_a_note() {
        let s = slide(json!({"id":"s","layout":"blank","elements":[
            {"id":"h","box":{"x":1.0,"y":1.0,"w":2.0,"h":1.0},"type":"shape","shape":"star5"}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let ItemKind::Shape { preset, .. } = &scene.items[0].kind else { panic!() };
        assert_eq!(preset, "rect");
        assert!(scene.notes[0].contains("star5"), "{:?}", scene.notes);
    }

    #[test]
    fn text_boxes_sit_inside_their_shapes() {
        let r = Rect { x: 1.0, y: 1.0, w: 3.0, h: 1.0 };
        for preset in SHAPES {
            let t = text_rect(preset, r);
            assert!(t.x >= r.x && t.y >= r.y && t.w > 0.0 && t.h > 0.0, "{preset}");
            assert!(t.x + t.w <= r.x + r.w + 1e-9 && t.y + t.h <= r.y + r.h + 1e-9, "{preset}");
        }
        assert_eq!(text_rect("rightArrow", r), Rect { x: 1.0, y: 1.25, w: 2.75, h: 0.5 });
    }

    #[test]
    fn a_scene_carries_its_text_when_serialized() {
        let s = slide(json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"title","type":"text","text":"A **title**"}
        ]}));
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &no_csv);
        let v = serde_json::to_value(&scene).unwrap();
        assert_eq!(v["items"][0]["kind"]["paragraphs"][0]["runs"][1]["text"], "title");
    }

    #[test]
    fn grouping_and_ungrouping_leave_everything_where_it_is() {
        let slide: Slide = serde_json::from_value(serde_json::json!({
            "id": "s", "layout": "title-only", "elements": [
                {"id": "t", "zone": "title", "type": "text", "text": "Title"},
                {"id": "a", "box": {"x": 1, "y": 2, "w": 2, "h": 1}, "type": "shape", "shape": "rect"},
                {"id": "z", "box": {"x": 9, "y": 5, "w": 1, "h": 1}, "type": "shape", "shape": "rect"},
                {"id": "b", "box": {"x": 5, "y": 2, "w": 3, "h": 2}, "type": "shape", "shape": "rect"},
                {"id": "l", "type": "connector", "from": {"element": "a"}, "to": {"element": "b"}},
                {"id": "f", "box": {"x": 0, "y": 6, "w": 1, "h": 1}, "type": "shape", "shape": "rect"}]
        }))
        .unwrap();
        let drawn = |s: &Slide| {
            let scene = lay_out(s, &neutral_layouts(), &Theme::neutral(), &no_csv);
            let near = |v: f64| (v * 1e3).round() / 1e3;
            let rect = |r: Rect| [near(r.x), near(r.y), near(r.w), near(r.h)];
            let mut out: Vec<(String, [f64; 4])> =
                scene.leaves().map(|i| (i.id.clone(), rect(i.rect))).collect();
            out.sort_by(|a, b| a.0.cmp(&b.0));
            out
        };
        let ids = |s: &Slide| s.elements.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        let pick = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        let grouped = group(&slide, &pick(&["t", "a", "b", "l"]), "g", &neutral_layouts());
        assert_eq!(ids(&grouped), ["z", "g", "f"]);
        assert_eq!(drawn(&grouped), drawn(&slide));
        assert_eq!(grouped.title(), Some("Title"), "it is still the title");
        assert_eq!(group(&slide, &pick(&["a"]), "g", &neutral_layouts()), slide);

        // What shares a zone with them keeps its place, and what is drawn nowhere is not lost.
        let stacked: Slide = serde_json::from_value(serde_json::json!({
            "id": "s", "layout": "from-another-pack", "elements": [
                {"id": "a", "zone": "main", "type": "text", "text": "One"},
                {"id": "b", "zone": "main", "type": "text", "text": "Two"},
                {"id": "c", "zone": "main", "type": "text", "text": "Three"},
                {"id": "n", "zone": "nowhere", "type": "text", "text": "Lost"}]
        }))
        .unwrap();
        let part = group(&stacked, &pick(&["a", "b", "n"]), "g", &neutral_layouts());
        assert_eq!(ids(&part), ["g", "c", "n"]);
        assert_eq!(drawn(&part), drawn(&stacked));

        // A group made smaller lets go of its parts at the size they are drawn.
        let mut small = grouped.clone();
        small.elements[1].place.own_box_mut().unwrap().w /= 2.0;
        small.elements.push(
            serde_json::from_value(serde_json::json!(
                {"id": "m", "type": "connector", "from": {"element": "g"}, "to": {"element": "f"}}
            ))
            .unwrap(),
        );
        let (apart, freed) = ungroup(&small, &pick(&["g"]), &neutral_layouts());
        assert_eq!(freed, ["t", "a", "b", "l"]);
        assert_eq!(ids(&apart), ["z", "t", "a", "b", "l", "f", "m"]);
        let near = |a: [f64; 4], b: [f64; 4]| (0..4).all(|i| (a[i] - b[i]).abs() < 0.002);
        for (id, at) in drawn(&small).into_iter().filter(|(id, _)| id != "m") {
            let now = drawn(&apart).into_iter().find(|(i, _)| *i == id).unwrap().1;
            assert!(near(at, now), "{id}: {at:?} {now:?}");
        }
        let joined = serde_json::to_value(apart.element("m").unwrap()).unwrap();
        assert_eq!(joined["from"]["element"], "t", "the largest part takes the line");
    }
}
