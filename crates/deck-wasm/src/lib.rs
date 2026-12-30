//! The deck model and the SVG renderer as WebAssembly, so the canvas page lays out and draws a slide
//! with the very code the tools and exports use.
//!
//! The interface is plain memory and JSON, with no bindings generator: the page calls `alloc` for
//! a buffer, writes a UTF-8 request into it, calls `call`, and reads the answer from the pointer
//! and length packed into the result (pointer in the high 32 bits), then gives both buffers back
//! with `dealloc`. A request is `{ "op": ..., ... }`; the answer is `{ "ok": ... }` or
//! `{ "error": "..." }`.
//!
//! | `op`     | Request                                              | Answer                         |
//! | -------- | ---------------------------------------------------- | ------------------------------ |
//! | `needs`  | `slide`                                              | `{ csvs, modules, pictures, facts }`  |
//! | `render` | `slide`, `width`, `rows`, `modules`, `pictures`, `facts`, `blocks` | `{ svg, items, inside, lines, looks, notes, embeds }` |
//!
//! | `review` | `deck`, `slides`, `suggestions`                      | one entry per open suggestion  |
//! | `settle` | the same, with `accept`, `key` for one change, `others` | what to write into the deck    |
//!
//! | `group`  | `slide`, `ids`, `id` for the group                    | the `slide` with the group     |
//! | `ungroup` | `slide`, `ids` of groups                            | `{ slide, freed }`             |
//! | `say`    | `texts`, `facts`                                      | the texts with the facts they cite |
//! | `facts`  | `facts`                                              | each fact's `text`, and its `value` in a chart |
//! | `zones`  | `layout`, by name                                    | the `{ name, rect, align, anchor }` of each zone |
//! | `theme`  | nothing                                              | its `colors` and `sizes`, `[token, value]` each |
//! | `pack`   | `pack`, the brand pack to draw with from now on       | nothing                        |
//! | `icons`  | `query`, words that say what it shows                | the `{ name, path }` of the best matches |
//!
//! `rows` maps a CSV path to its rows (or `{ "error": why }`), `modules` a diagram module path to its
//! source and `pictures` a picture's path to its `{ width, height, href }` (each or the same error
//! shape), and `facts` is the deck's `facts.json`. `embeds` lists the embeds on the slide (`id`, `kind`, `src`, `view`) with the size of each
//! frame in CSS pixels, `w` and `h`; `blocks` maps an embed's id to the `{ svg, title }` drawn for it, and one without is
//! drawn as a placeholder. `scope` starts the ids inside the drawing, so several drawings of one slide
//! can stand on a page. `items` are the laid-out elements with their boxes, in inches, for picking and outlines,
//! and `inside` the same of what each group holds, by the group's id,
//! with the `points` of a connector's line (`lines` has those inside groups too, and `looks` how the text of each
//! element is set and the `frame` it is set in) and the `place` a table or picture was given (and a table's column
//! widths, how each aligns and its row heights, in `columns`, `aligns` and `rows`). A diagram has its named `parts` and its
//! `labels`, each with its place and text. `slides` is
//! every slide of the deck and `suggestions` the ones to look at or settle; one that does not read is
//! left alone. `review` gives each its `changes` (`key`, `what`,
//! `reason`, and `stale` when it can no longer go in) and `after`, the slide with every change that
//! can go in. `settle` gives the new `deck`, the `slides` that changed, the ids `removed`, the
//! suggestions `left` with changes still open, the ids `finished`, and what was `skipped` and why.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use deck_export::embed::Block;
use deck_export::media::{Media, Picture};
use deck_model::check;
use deck_model::diagram::spots;
use deck_model::facts::{Fact, Facts};
use deck_model::fit::SHAPE_INSET;
use deck_model::icons;
use deck_model::layout::{self, ChartScene, Item, ItemKind, Rows, Sources, lay_out, needs};
use deck_model::model::Rect;
use deck_model::pack::Pack;
use deck_model::relayout::relayout;
use deck_model::suggestions::{self, Suggestion};
use deck_model::table::TableScene;
use deck_model::tweaks;
use deck_model::web::scene::{self, Frame, GridCell};
use deck_model::{Deck, Slide};
use serde::Deserialize;
use serde_json::{Value, json};

/// Answer one request. The same entry point the page calls, without the memory handling.
pub fn answer(request: &str) -> Value {
    match serde_json::from_str::<Request>(request) {
        Ok(r) => match run(r) {
            Ok(ok) => json!({ "ok": ok }),
            Err(error) => json!({ "error": error }),
        },
        Err(e) => json!({ "error": format!("the request cannot be read: {e}") }),
    }
}

// A request is read once and taken apart at once, so its size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    Needs {
        slide: Slide,
    },
    Facts {
        #[serde(default)]
        facts: Value,
    },
    Say {
        texts: Vec<String>,
        #[serde(default)]
        facts: Value,
    },
    Render {
        slide: Slide,
        #[serde(default = "default_width")]
        width: f64,
        #[serde(default)]
        rows: HashMap<String, Value>,
        #[serde(default)]
        modules: HashMap<String, Value>,
        #[serde(default)]
        pictures: HashMap<String, Value>,
        #[serde(default)]
        facts: Value,
        #[serde(default)]
        blocks: HashMap<String, Drawn>,
        #[serde(default)]
        scope: String,
        /// Only the drawing, for where nothing in it can be picked.
        #[serde(default)]
        bare: bool,
    },
    Pack {
        pack: Option<Box<Pack>>,
    },
    Zones {
        layout: String,
    },
    /// The pack's layouts, for picking one.
    Layouts,
    /// The slide in another layout.
    Relayout {
        slide: Slide,
        layout: String,
    },
    /// Which slides have something in a zone that the pack's layouts lack.
    Homeless {
        slides: Vec<Value>,
    },
    Theme,
    /// Stop measuring on a font face that is gone.
    Forget {
        family: String,
        weight: u16,
        italic: bool,
    },
    Icons {
        query: String,
    },
    Group {
        slide: Slide,
        ids: Vec<String>,
        id: String,
    },
    Ungroup {
        slide: Slide,
        ids: Vec<String>,
    },
    Review {
        #[serde(flatten)]
        about: About,
    },
    Settle {
        #[serde(flatten)]
        about: About,
        accept: bool,
        /// The suggestions left open.
        #[serde(default)]
        others: Vec<Value>,
        #[serde(default)]
        key: Option<String>,
    },
    /// The deck's knobs, each where it stands now.
    Tweaks {
        deck: Deck,
        slides: Vec<Value>,
    },
    /// Move a knob.
    Tweak {
        deck: Deck,
        slides: Vec<Value>,
        id: String,
        value: Value,
    },
}

/// What the engine drew for an embed.
#[derive(Deserialize)]
struct Drawn {
    svg: String,
    title: String,
}

/// A deck and the suggestions to look at or settle.
#[derive(Deserialize)]
struct About {
    deck: Deck,
    slides: Vec<Value>,
    suggestions: Vec<Value>,
}

/// The values that read as what they should be; the rest are left alone.
fn readable<T: serde::de::DeserializeOwned>(list: Vec<Value>) -> impl Iterator<Item = T> {
    list.into_iter().filter_map(|v| serde_json::from_value(v).ok())
}

/// The slides that can be read, by id.
fn by_id(slides: Vec<Value>) -> BTreeMap<String, Slide> {
    readable::<Slide>(slides).map(|s| (s.id.clone(), s)).collect()
}

impl About {
    fn read(self) -> (Deck, BTreeMap<String, Slide>, Vec<Suggestion>) {
        let slides = by_id(self.slides);
        let list = readable(self.suggestions).collect();
        (self.deck, slides, list)
    }
}

/// How many icons one search answers with: a full picker, not the whole set.
const ICONS_SHOWN: usize = 60;

fn default_width() -> f64 {
    1280.0
}

thread_local! {
    /// The brand pack everything is drawn with: the neutral one until the page gives another.
    static PACK: RefCell<Rc<Pack>> = RefCell::new(Rc::new(Pack::neutral().clone()));
}

fn pack() -> Rc<Pack> {
    PACK.with_borrow(Rc::clone)
}

fn run(r: Request) -> Result<Value, String> {
    match r {
        Request::Pack { pack } => {
            PACK.set(pack.map_or_else(|| Rc::new(Pack::neutral().clone()), Rc::from));
            Ok(Value::Null)
        }
        Request::Needs { slide } => Ok(json!(needs(&slide))),
        Request::Render { slide, width, rows, modules, pictures, facts, blocks, scope, bare } => {
            if !(width.is_finite() && (1.0..=8000.0).contains(&width)) {
                return Err("`width` is a number of pixels from 1 to 8000".into());
            }
            let pack = pack();
            let theme = &pack.theme;
            let links = pictures.iter().filter_map(|(src, p)| {
                Some((src.clone(), Picture::Link(p.get("href")?.as_str()?.to_string())))
            });
            let blocks =
                blocks.into_iter().map(|(id, b)| (id, Block { svg: b.svg, title: b.title }));
            let media = Media { pictures: links.collect(), blocks: blocks.collect() };
            let read = Given { rows, modules, pictures, facts };
            let mut scene = lay_out(&slide, &pack.layouts, theme, &read);
            // The ids inside a drawing start with its slide's: gradients and clips of two drawings of
            // one slide would otherwise be taken for each other.
            scene.slide.insert_str(0, &scope);
            let svg = deck_export::svg::slide(&scene, theme, width, &media);
            if bare {
                return Ok(json!({ "svg": svg, "embeds": embeds(&scene) }));
            }
            let mut items = Vec::new();
            spread(&scene.items, &mut items);
            // What stands in rows and columns keeps inside the margins of the house style.
            let [top, right, bottom, left] = theme.house.margin;
            let room = Rect {
                x: left,
                y: top,
                w: layout::PAGE_W - left - right,
                h: layout::PAGE_H - top - bottom,
            };
            Ok(
                json!({ "svg": svg, "items": items, "lines": lines(&scene.items), "looks": looks(&scene.items), "inside": inside(&scene.items), "notes": scene.notes, "embeds": embeds(&scene), "room": room }),
            )
        }
        Request::Say { texts, facts } => {
            let facts = facts_of(&facts);
            Ok(texts.iter().map(|t| deck_model::facts::say(t, &facts)).collect())
        }
        Request::Facts { facts } => {
            let facts = facts_of(&facts).facts;
            let one = |(key, f): (String, Fact)| {
                let value = f.charted();
                (key, json!({ "text": f.text, "value": value }))
            };
            Ok(Value::Object(facts.into_iter().map(one).collect()))
        }
        Request::Theme => {
            let theme = &pack().theme;
            Ok(json!({ "colors": theme.colors(), "sizes": theme.sizes }))
        }
        Request::Icons { query } => {
            let found = icons::search(&query, ICONS_SHOWN);
            Ok(found.iter().map(|(name, path)| json!({ "name": name, "path": path })).collect())
        }
        Request::Zones { layout } => {
            let pack = pack();
            let zones = layout::named(&pack.layouts, &layout).map_or(&[][..], |l| &l.zones);
            let zone = |z: &layout::Zone| {
                let look = layout::role_style(&pack.theme, &z.role);
                json!({ "name": z.name, "role": z.role, "rect": z.rect, "align": look.align, "anchor": look.anchor })
            };
            Ok(zones.iter().map(zone).collect())
        }
        Request::Layouts => {
            let pack = pack();
            let one =
                |l: &layout::Layout| json!({ "name": l.name, "label": l.label, "use": l.purpose });
            Ok(pack.layouts.iter().map(one).collect())
        }
        Request::Relayout { slide, layout } => {
            let pack = pack();
            let to = layout::named(&pack.layouts, &layout)
                .ok_or_else(|| format!("the pack has no layout `{layout}`"))?;
            let from = layout::named(&pack.layouts, &slide.layout);
            Ok(json!(relayout(&slide, from, to, &pack.theme)))
        }
        Request::Forget { family, weight, italic } => {
            deck_model::fonts::remove(&family, weight, italic);
            Ok(Value::Null)
        }
        Request::Homeless { slides } => {
            let pack = pack();
            // One that cannot be read says so where it is drawn.
            let read = slides.into_iter().filter_map(|s| serde_json::from_value::<Slide>(s).ok());
            Ok(read.filter(|s| layout::homeless(s, &pack.layouts)).map(|s| json!(s.id)).collect())
        }
        Request::Group { slide, ids, id } => {
            Ok(json!(layout::group(&slide, &ids, &id, &pack().layouts)))
        }
        Request::Ungroup { slide, ids } => {
            let (slide, freed) = layout::ungroup(&slide, &ids, &pack().layouts);
            Ok(json!({ "slide": slide, "freed": freed }))
        }
        Request::Review { about } => {
            let (deck, slides, list) = about.read();
            Ok(list.iter().map(|s| review(s, &deck, &slides)).collect())
        }
        Request::Tweaks { deck, slides } => {
            let slides = by_id(slides);
            let knobs = deck.tweaks()?;
            let shown = knobs.iter().map(|t| {
                json!({
                    "id": t.id,
                    "label": t.label,
                    "control": t.control,
                    "value": tweaks::standing(t, &deck.slides, &slides),
                    "reach": tweaks::touched(t, &deck.slides, &slides),
                    // Build steps are whole numbers.
                    "whole": t.binds.iter().any(|b| b.prop == "build"),
                })
            });
            Ok(shown.collect())
        }
        Request::Tweak { mut deck, slides, id, value } => {
            let mut slides = by_id(slides);
            let mut knobs = deck.tweaks()?;
            let knob = knobs.iter_mut().find(|t| t.id == id).ok_or("the knob is gone")?;
            let moved = tweaks::apply(knob, value, &deck.slides, &mut slides)?;
            deck.set_tweaks(&knobs);
            Ok(json!({
                "tweaks": deck.extra.get("tweaks"),
                "slides": moved.iter().filter_map(|id| slides.get(id)).collect::<Vec<_>>(),
            }))
        }
        Request::Settle { about, accept, others, key } => {
            let (deck, slides, list) = about.read();
            let out = suggestions::resolve(
                list,
                readable(others).collect(),
                key.as_deref(),
                accept,
                &deck,
                &slides,
            );
            let (left, finished): (Vec<_>, Vec<_>) =
                out.suggestions.iter().partition(|s| !suggestions::changes(s).is_empty());
            Ok(json!({
                "deck": out.deck,
                "slides": out.slides.values().filter(|s| slides.get(&s.id) != Some(s)).collect::<Vec<_>>(),
                "removed": slides.keys().filter(|id| !out.slides.contains_key(*id)).collect::<Vec<_>>(),
                "left": left,
                "finished": finished.iter().map(|s| &s.id).collect::<Vec<_>>(),
                "skipped": out.skipped,
            }))
        }
    }
}

/// What is on the page, from the bottom up. What a box holds is as free as the box, so it comes after
/// it, and what a group holds is part of the group.
fn spread(items: &[Item], out: &mut Vec<Value>) {
    for item in items {
        let ItemKind::Group { items: inner, loose: true, order } = &item.kind else {
            out.push(picked(item));
            continue;
        };
        let mut own = json!({ "id": item.id, "rect": item.rect, "holds": true, "order": order });
        let painted = inner.first().filter(|i| i.id.ends_with("#box"));
        if let Some(ItemKind::Frame(f)) = painted.map(|i| &i.kind) {
            own["card"] = json!(f.paint.fill.is_some() || f.paint.around().is_some());
        }
        out.push(own);
        spread(&inner[usize::from(painted.is_some())..], out);
    }
}

/// What the page needs of a drawn element: its box, the line of a connector, and the place a table
/// or picture was given, which it may not fill.
fn picked(item: &Item) -> Value {
    let mut out = json!({ "id": item.id, "rect": item.rect });
    match &item.kind {
        ItemKind::Table(t) => {
            out["place"] = json!(Rect { h: t.room, ..item.rect });
            out["columns"] = json!(t.columns);
            out["aligns"] = json!(t.aligns);
            out["rows"] = json!(t.rows.iter().map(|r| r.height).collect::<Vec<_>>());
        }
        ItemKind::Grid(g) => {
            out["columns"] = json!(g.columns);
            out["rows"] = json!(g.rows);
            let cell = |c: &GridCell| {
                json!({ "row": c.row, "column": c.column, "down": c.down, "across": c.across,
                    "rect": c.rect, "look": set(&c.frame) })
            };
            out["cells"] = g.cells.iter().map(cell).collect();
        }
        ItemKind::Image(p) => out["place"] = json!(p.room),
        ItemKind::Connector(c) => out["points"] = json!(c.points),
        ItemKind::Diagram { drawing } => {
            let (parts, labels) = spots(drawing, &item.rect);
            out["parts"] = json!(parts);
            out["labels"] = json!(labels);
        }
        _ => {}
    }
    out
}

/// What each group holds, however deep, by the group's id, from the bottom up.
fn inside(items: &[Item]) -> BTreeMap<&str, Vec<Value>> {
    fn leaves<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
        for item in items {
            match &item.kind {
                ItemKind::Group { items, .. } => leaves(items, out),
                _ => out.push(item),
            }
        }
    }
    let mut out = BTreeMap::new();
    for item in items {
        if let ItemKind::Group { items, .. } = &item.kind {
            let mut held = Vec::new();
            leaves(items, &mut held);
            out.insert(item.id.as_str(), held.into_iter().map(picked).collect());
        }
    }
    out
}

/// The live blocks the slide shows, with the size each is drawn at.
fn embeds(scene: &layout::Scene) -> Vec<Value> {
    let px = |inches: f64| (inches * deck_export::svg::PX * 100.0).round() / 100.0;
    scene
        .leaves()
        .filter_map(|item| match &item.kind {
            ItemKind::Embed { canvas, src, view } => Some(json!({ "id": item.id, "kind": canvas,
                "src": src, "view": view, "w": px(item.rect.w), "h": px(item.rect.h) })),
            _ => None,
        })
        .collect()
}

/// The corners of every connector's line by its id, inside groups too.
fn lines(items: &[Item]) -> BTreeMap<&str, &[(f64, f64)]> {
    let mut out = BTreeMap::new();
    for item in items {
        match &item.kind {
            ItemKind::Connector(c) => drop(out.insert(item.id.as_str(), c.points.as_slice())),
            ItemKind::Group { items, .. } => out.extend(lines(items)),
            _ => {}
        }
    }
    out
}

/// How the words of a box are set: the look they have where they say nothing themselves, and the look
/// of each tag in them.
fn set(f: &Frame) -> Value {
    let w = &f.words;
    let first = f.paras.first().and_then(|p| p.lines.first());
    let last = f.paras.last().and_then(|p| p.lines.last());
    let mut room = f.room;
    let mut anchor = "top";
    let mut base = w.line / 2.0 + 0.35;
    if let (Some(first), Some(last)) = (first, last) {
        let (over, under) = (first.y - room.y, room.y + room.h - last.y - last.h);
        if (over - under).abs() < 0.02 {
            anchor = "middle";
        } else {
            (room.y, room.h) = (first.y, room.h - over);
        }
        base = (first.base - first.y) * 72.0 / w.size.max(1.0);
    }
    let gap = f.paras.windows(2).find_map(|p| {
        let end = p[0].lines.last().map(|l| l.y + l.h)?;
        Some((p[1].lines.first()?.y - end) * 72.0 / w.size.max(1.0))
    });
    let mut tags = BTreeMap::new();
    for b in f.paras.iter().flat_map(|p| &p.lines).flat_map(|l| &l.bits) {
        if let (Some(tag), false) = (b.tag, b.text.is_empty()) {
            tags.entry(tag).or_insert_with(|| {
                json!({ "size": b.size, "color": b.color, "weight": b.weight, "italic": b.italic })
            });
        }
    }
    for m in &f.marks {
        // Up to where the words after it start.
        let line = |l: &&scene::Line| l.y <= m.rect.y + m.rect.h / 2.0 && m.rect.y < l.y + l.h;
        let lines = f.paras.iter().flat_map(|p| &p.lines).filter(line);
        let after = lines.flat_map(|l| &l.bits).map(|b| b.x).filter(|x| *x >= m.rect.x + m.rect.w);
        let end = after.reduce(f64::min).unwrap_or(m.rect.x + m.rect.w);
        if let Some(tag) = m.tag {
            tags.insert(tag, json!({ "w": end - m.rect.x }));
        }
    }
    // How far in the words of a first bullet are.
    let step = f.paras.iter().find(|p| p.bullet == 1).map(|p| p.x - f.room.x);
    json!({
        "font": w.font, "size": w.size, "color": w.color, "bold": w.weight >= 600, "weight": w.weight,
        "italic": w.italic, "spacing": w.spacing, "raised": w.raised, "align": w.align,
        "anchor": anchor, "frame": room, "line": w.line, "base": base, "gap": gap.unwrap_or(0.0), "step": step,
        "tags": tags, "fill": f.paint.fill, "over": if f.spills() { 1 } else { 0 },
    })
}

/// How the text of every element is set, by its id, inside groups too. A table and a chart say it
/// without a `frame`, since theirs is in many places.
fn looks(items: &[Item]) -> BTreeMap<&str, Value> {
    let mut out = BTreeMap::new();
    for item in items {
        // The words of a shape have a frame of their own, a little inside it.
        let (style, frame, words) = match &item.kind {
            ItemKind::Text { style, paragraphs } => (style, item.rect, paragraphs),
            ItemKind::Shape { style, preset, paragraphs, .. } => {
                let r = layout::text_rect(preset, item.rect);
                let by = SHAPE_INSET;
                let (w, h) = ((r.w - 2.0 * by).max(0.0), (r.h - 2.0 * by).max(0.0));
                (style, Rect { x: r.x + by, y: r.y + by, w, h }, paragraphs)
            }
            ItemKind::Group { items, loose, .. } => {
                if let (true, Some(ItemKind::Frame(f))) = (loose, items.first().map(|i| &i.kind))
                    && items[0].id.ends_with("#box")
                {
                    out.insert(item.id.as_str(), json!({ "fill": f.paint.fill }));
                }
                out.extend(looks(items));
                continue;
            }
            ItemKind::Table(TableScene { style, .. })
            | ItemKind::Chart(ChartScene { style, .. }) => {
                out.insert(item.id.as_str(), json!(style));
                continue;
            }
            ItemKind::Frame(f) if !item.id.contains('#') => {
                if f.turn == 0 {
                    out.insert(item.id.as_str(), set(f));
                }
                continue;
            }
            _ => continue,
        };
        let mut look = json!(style);
        look["frame"] = json!(frame);
        look["over"] = json!(check::lines_over(words, frame.w, frame.h, style.set()));
        out.insert(item.id.as_str(), look);
    }
    out
}

fn review(s: &Suggestion, deck: &Deck, slides: &BTreeMap<String, Slide>) -> Value {
    let stale: BTreeMap<String, String> = suggestions::stale(s, deck, slides).into_iter().collect();
    let changes: Vec<Value> = suggestions::changes(s)
        .into_iter()
        .map(|c| {
            let stale = stale.get(&c.key);
            json!({ "key": c.key, "what": c.what, "reason": c.reason, "stale": stale })
        })
        .collect();
    let slide = suggestions::slide_of(s);
    let out = suggestions::resolve(vec![s.clone()], vec![], None, true, deck, slides);
    json!({ "id": s.id, "slide": slide, "changes": changes, "after": slide.and_then(|id| out.slides.get(id)) })
}

/// What the page fetched for a slide.
struct Given {
    rows: HashMap<String, Value>,
    modules: HashMap<String, Value>,
    pictures: HashMap<String, Value>,
    facts: Value,
}

fn error_of(v: &Value) -> Option<String> {
    v.get("error").and_then(Value::as_str).map(str::to_string)
}

/// The deck's facts as the page fetched them: what the file holds under `file` (null without one),
/// or the `error` in reading it.
fn facts_of(v: &Value) -> Facts {
    match v.get("file") {
        Some(Value::Null) => Facts::default(),
        Some(file) => Facts::read(file),
        None => error_of(v).map(Facts::broken).unwrap_or_default(),
    }
}

impl Sources for Given {
    fn facts(&self) -> Facts {
        facts_of(&self.facts)
    }

    fn rows(&self, csv: &str) -> Result<Rows, String> {
        let v = self.rows.get(csv).ok_or_else(|| format!("`{csv}` was not read"))?;
        if let Some(why) = error_of(v) {
            return Err(why);
        }
        serde_json::from_value(v.clone()).map_err(|_| format!("`{csv}` did not arrive as rows"))
    }

    fn module(&self, path: &str) -> Result<String, String> {
        let v = self.modules.get(path).ok_or_else(|| format!("`{path}` was not read"))?;
        if let Some(why) = error_of(v) {
            return Err(why);
        }
        v.as_str().map(str::to_string).ok_or_else(|| format!("`{path}` did not arrive as text"))
    }

    fn picture(&self, path: &str) -> Result<(f64, f64), String> {
        let v = self.pictures.get(path).ok_or_else(|| format!("`{path}` was not read"))?;
        if let Some(why) = error_of(v) {
            return Err(why);
        }
        let side = |name: &str| v.get(name).and_then(Value::as_f64);
        side("width")
            .zip(side("height"))
            .ok_or_else(|| format!("`{path}` did not arrive as a picture"))
    }
}

/// A buffer of `len` bytes for the page to write a request into.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Give back a buffer from `alloc` or an answer from `call`.
///
/// # Safety
/// `ptr` and `len` must be a buffer this module handed out, given back once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    // SAFETY: the caller hands back a buffer `alloc` or `call` made with this capacity.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len.max(1)) });
}

/// Measure text on the font file in `ptr[..len]` from now on. Returns 1 when it holds a font.
///
/// # Safety
/// `ptr` must come from `alloc(len)` with all `len` bytes written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn font(ptr: *const u8, len: usize) -> u32 {
    // SAFETY: the page wrote `len` bytes into a buffer `alloc` gave it.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    u32::from(deck_model::fonts::add(bytes))
}

/// Answer the request in `ptr[..len]`; the answer's pointer and length come packed in the result.
///
/// # Safety
/// `ptr[..len]` must be a buffer from `alloc` that the page filled.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn call(ptr: *const u8, len: usize) -> u64 {
    // SAFETY: the page wrote `len` bytes into a buffer `alloc` gave it.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let out = match std::str::from_utf8(bytes) {
        Ok(text) => answer(text),
        Err(_) => json!({ "error": "the request is not UTF-8" }),
    };
    // An answer is never empty JSON, so its box holds exactly `n` bytes, as `dealloc` expects.
    let bytes = serde_json::to_vec(&out).unwrap_or_else(|_| b"{}".to_vec()).into_boxed_slice();
    let n = bytes.len();
    let p = Box::into_raw(bytes) as *mut u8 as usize;
    ((p as u64) << 32) | n as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide() -> Value {
        json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait **nine days**"},
            {"id":"c","zone":"main","type":"chart","chart":"column","data":{"csv":"data/hours.csv"}}]})
    }

    #[test]
    fn needs_lists_the_files_a_slide_reads() {
        let out = answer(&json!({"op":"needs","slide": slide()}).to_string());
        assert_eq!(out["ok"]["csvs"], json!(["data/hours.csv"]));
        assert_eq!(out["ok"]["modules"], json!([]));
    }

    #[test]
    fn render_draws_the_slide_with_the_rows_it_was_given() {
        let rows = json!({"data/hours.csv": [["Q","Hours"],["Q1", 9],["Q2", 6]]});
        let out =
            answer(&json!({"op":"render","slide": slide(),"width": 640,"rows": rows}).to_string());
        let ok = &out["ok"];
        assert!(ok["svg"].as_str().unwrap().starts_with("<svg"), "{out}");
        assert_eq!(ok["items"].as_array().unwrap().len(), 2);
        assert_eq!(ok["notes"], json!([]), "{out}");
        let missing =
            answer(&json!({"op":"render","slide": slide(),"rows":{"data/hours.csv":{"error":"`data/hours.csv` could not be read"}}}).to_string());
        assert!(missing["ok"]["notes"].to_string().contains("could not be read"), "{missing}");
    }

    #[test]
    fn slides_are_drawn_with_the_pack_the_page_gave() {
        let pack = Pack::read(
            r#"{"deckPack":1,"name":"larkspur","layouts":[{"name":"exhibit","zones":[
                {"name":"title","role":"title","rect":[1,1,9,1]}]}]}"#,
            Some(r##"{"color":{"accent":"#5b3a86"}}"##),
        )
        .unwrap();
        assert_eq!(answer(&json!({"op":"pack","pack": pack}).to_string()), json!({"ok": null}));
        let slide = json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"title","type":"text","text":"[[Nine days]]"}]});
        let out = answer(&json!({"op":"render","slide": slide}).to_string());
        assert_eq!(out["ok"]["items"][0]["rect"]["w"], 9.0, "{out}");
        assert!(out["ok"]["svg"].as_str().unwrap().contains("#5b3a86"), "{out}");
        let zones = || {
            let out = answer(&json!({"op":"zones","layout":"exhibit"}).to_string());
            out["ok"].as_array().unwrap().len()
        };
        assert_eq!(zones(), 1);
        // Without a pack, the neutral one again.
        assert_eq!(answer(&json!({"op":"pack"}).to_string()), json!({"ok": null}));
        assert!(zones() > 1);
    }

    #[test]
    fn an_embed_is_named_with_its_size_then_drawn_with_its_block() {
        let slide = json!({"id":"s","layout":"blank","elements":[
            {"id":"g","type":"group","box":{"x":1,"y":1,"w":4,"h":3},"children":[
                {"id":"e","box":{"x":1,"y":1,"w":4,"h":3},"type":"embed","kind":"sheet","src":"plan.sheet","view":"Costs"}]}]});
        let out = answer(&json!({"op":"render","slide": slide}).to_string());
        let named = json!([{"id":"e","kind":"sheet","src":"plan.sheet","view":"Costs","w":384.0,"h":288.0}]);
        assert_eq!(out["ok"]["embeds"], named, "{out}");
        assert!(out["ok"]["svg"].to_string().contains("sheet: plan.sheet · Costs"));
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"384\" height=\"288\"><clipPath id=\"c\"><rect width=\"9\" height=\"9\"/></clipPath><script>x</script></svg>";
        let blocks = json!({"e": {"svg": svg, "title": "Costs by month"}});
        let out = answer(
            &json!({"op":"render","slide": slide,"blocks": blocks,"scope":"r1"}).to_string(),
        );
        let drawn = out["ok"]["svg"].as_str().unwrap();
        assert!(drawn.contains("<title>Costs by month</title>") && !drawn.contains("script"));
        assert!(drawn.contains("id=\"r1s-e"), "{drawn}");
    }

    #[test]
    fn items_carry_what_moving_them_needs() {
        let slide = json!({"id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"main","type":"table","rows":[["A"],["1"]]},
            {"id":"l","type":"connector","from":{"x":1.0,"y":6.0},"to":{"x":3.0,"y":6.0}},
            {"id":"p","box":{"x":0.0,"y":0.0,"w":2.0,"h":2.0},"type":"image","src":"assets/a.png","alt":"A"}]});
        let pictures = json!({"assets/a.png": {"width": 200, "height": 100, "href": "/a?b=1&c"}});
        let out = answer(&json!({"op":"render","slide": slide,"pictures": pictures}).to_string());
        assert!(out["ok"]["svg"].to_string().contains("/a?b=1&amp;c"), "{out}");
        let items = &out["ok"]["items"];
        assert_eq!(items[0]["place"]["h"], 4.7, "{out}");
        assert!(items[0]["rect"]["h"].as_f64().unwrap() < 1.0);
        let sum = |v: &Value| v.as_array().unwrap().iter().filter_map(Value::as_f64).sum::<f64>();
        assert!((sum(&items[0]["rows"]) - items[0]["rect"]["h"].as_f64().unwrap()).abs() < 1e-9);
        assert!((sum(&items[0]["columns"]) - items[0]["rect"]["w"].as_f64().unwrap()).abs() < 1e-9);
        assert_eq!((&items[2]["rect"]["h"], &items[2]["place"]["h"]), (&json!(1.0), &json!(2.0)));
        assert_eq!(items[1]["points"], json!([[1.0, 6.0], [3.0, 6.0]]));
    }

    #[test]
    fn boxes_in_rows_are_picked_one_by_one() {
        let slide = json!({"id":"s","layout":"page","elements":[
            {"id":"row","type":"box","style":{"display":"flex","gap":"20px"},"children":[
                {"id":"card","type":"box","style":{"fill":"pale","padding":"12px","flex":"1"},"children":[
                    {"id":"h","tag":"h3","type":"text","text":"Head"},
                    {"id":"p","type":"text","text":"By <span class=\"late\">May</span> <span class=\"mark good\"></span>"}]},
                {"id":"b","type":"text","text":"Other","style":{"flex":"1"},
                    "moved":{"x":2.0,"y":5.0,"w":3.0,"h":1.0}}]},
            {"id":"t","type":"table","class":"x","rows":[["A",{"text":"B","class":"late"}],["1","2"]]}]});
        let out = answer(&json!({"op":"render","slide": slide}).to_string());
        let items = out["ok"]["items"].as_array().unwrap();
        let ids: Vec<&str> = items.iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["row", "card", "h", "p", "t", "b"], "{out}");
        assert_eq!((&items[0]["order"], &items[0]["card"]), (&json!("row"), &Value::Null));
        assert_eq!((&items[1]["order"], &items[1]["card"]), (&json!("column"), &json!(true)));
        assert_eq!(items[5]["rect"], json!({"x":2.0,"y":5.0,"w":3.0,"h":1.0}));
        assert_eq!(items[4]["cells"].as_array().unwrap().len(), 4);
        let look = &out["ok"]["looks"]["p"];
        assert_eq!(look["align"], "left");
        let theme = pack().theme.clone();
        assert_eq!(look["tags"]["0"]["color"], json!(theme.color("bad-words").unwrap()));
        assert!(look["tags"]["1"]["w"].as_f64().unwrap() > 0.05, "{look}");
        assert!(out["ok"]["room"]["w"].as_f64().unwrap() > 12.0);
    }

    #[test]
    fn suggestions_are_reviewed_and_settled_like_the_tools_do() {
        let mut after = slide();
        after["elements"][0]["text"] = json!("Claims wait nine days");
        after["elements"][1]["chart"] = json!("bar");
        let suggestion = json!({"id":"g-1","author":{"kind":"claude","name":"Claude"},
            "createdAt":"2026-12-21T10:00:00Z","reason":"Tighten","kind":"slide","slide":"s",
            "before": slide(), "after": after});
        let about = json!({"deck": {"version":1,"title":"D","pack":{"name":"neutral"},"slides":["s"]},
            "slides": [slide()], "suggestions": [suggestion, {"id":"odd"}]});
        let ask = |more: Value| {
            let mut r = about.clone();
            r.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            answer(&r.to_string())
        };
        let review = ask(json!({"op":"review"}));
        assert_eq!(review["ok"].as_array().map(Vec::len), Some(1), "{review}");
        assert_eq!(review["ok"][0]["changes"][0]["key"], "element:t");
        assert_eq!(review["ok"][0]["after"]["elements"][1]["chart"], "bar");
        let one = ask(json!({"op":"settle","accept":true,"key":"element:t"}));
        assert_eq!(one["ok"]["slides"][0]["elements"][0]["text"], "Claims wait nine days");
        assert_eq!(one["ok"]["slides"][0]["elements"][1]["chart"], "column");
        assert_eq!(one["ok"]["left"][0]["id"], "g-1");
        let none = ask(json!({"op":"settle","accept":false}));
        assert_eq!((&none["ok"]["slides"], &none["ok"]["finished"]), (&json!([]), &json!(["g-1"])));
    }

    #[test]
    fn a_knob_moves_the_slides_it_binds() {
        let ask = |mut op: Value| {
            op["deck"] = json!({"version":1,"title":"D","pack":{"name":"neutral"},"slides":["s"],
                "tweaks":[{"id":"k","label":"Title size","value":28,
                    "control":{"kind":"slider","min":20,"max":40},
                    "binds":[{"zone":"title","prop":"style.size"}]}]});
            op["slides"] = json!([slide()]);
            answer(&op.to_string())
        };
        let shown = ask(json!({"op":"tweaks"}));
        assert_eq!(
            (&shown["ok"][0]["value"], &shown["ok"][0]["reach"]),
            (&Value::Null, &json!(["s"]))
        );
        let moved = ask(json!({"op":"tweak","id":"k","value":32}));
        assert_eq!(moved["ok"]["slides"][0]["elements"][0]["style"]["size"], 32);
        assert_eq!(moved["ok"]["tweaks"][0]["value"], 32);
        assert!(ask(json!({"op":"tweak","id":"k","value":99}))["error"].is_string());
    }

    #[test]
    fn bad_requests_say_why() {
        assert!(answer("{").get("error").is_some());
        assert!(
            answer(&json!({"op":"render","slide": slide(),"width": 0}).to_string())["error"]
                .as_str()
                .unwrap()
                .contains("width")
        );
    }

    #[test]
    fn the_memory_interface_round_trips() {
        let request = json!({"op":"needs","slide": slide()}).to_string();
        let ptr = alloc(request.len());
        unsafe {
            std::ptr::copy_nonoverlapping(request.as_ptr(), ptr, request.len());
            let packed = call(ptr, request.len());
            dealloc(ptr, request.len());
            // Native pointers are wider than 32 bits; the packing is for wasm32, so only the
            // length is checked here.
            let n = (packed & 0xffff_ffff) as usize;
            assert!(n > 10);
        }
    }
}
