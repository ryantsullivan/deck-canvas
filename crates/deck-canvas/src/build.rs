//! Claude's tools for the storyline and for building slides. Reads stay small (one slide at a
//! time); writes change only the slides they name, inside one transaction on the live deck, so the
//! canvas shows each change at once and autosave writes only the files that changed.

use std::sync::Arc;

use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::yrs::{Transact, TransactionMut};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::check::Level;
use deck_model::grid::near_misses;
use deck_model::layout::{Theme, named, refit};
use deck_model::relayout::{hints, relayout};
use deck_model::web::file::PAGE;
use deck_model::web::house;
use deck_model::{Body, Element, Place, ReviewState, Slide, Transition};
use serde_json::{Value, json};

use crate::live::{self, DeckFiles};
use crate::module::{DeckModule, KIND, deck_path, path_schema, random};
use crate::page::{self, Spot};
use crate::suggest::{self, Kind, Landed, with_route, with_version};
use crate::versions::{Target, map_forward};

/// The origin of Claude's writes, so the canvas can show them as Claude's.
pub const ORIGIN_CLAUDE: &str = "claude";

fn slide_ref_schema() -> Value {
    json!({
        "description": "The slide's id, its number in the deck (1 is the first), or its title.",
        "type": ["string", "integer"]
    })
}

fn html_schema() -> Value {
    json!({
        "type": "string",
        "description": "What goes in the slide's `<section>`, one element to a line. `<h1>` is the title. Rows, columns and grids of `<div>`s are arranged by a `<style>` of class rules, or `data-layout` on a `<section>` names a layout of the pack and `data-zone` puts an element in one of its zones. Lengths are pixels of a 1280 by 720 slide; colors and sizes are the pack's, such as `var(--accent)` and `var(--body)`. Besides text, lists and `<table>`: `<chart type=\"column\">` with rows of CSV in it, `<img src alt>`, `<span data-icon=\"shield-check\">`, `<connector from to>`. The deck-canvas skill has the whole list, and pages to start from. {{fact:key}} cites a number of the deck's facts.json."
    })
}

fn data_schema() -> Value {
    json!({ "type": "array", "description": "Instead of `html`, elements as data, the way read_slide gives them with `data`." })
}

fn remove_schema() -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": "Ids of what is to go from the slide. A write that would lose anything else is refused." })
}

fn look_schema(usual: &str) -> Value {
    json!({ "type": "boolean", "description": format!("Whether the answer has the picture of the slide. {usual}") })
}

fn transition_schema() -> Value {
    json!({
        "type": "object",
        "description": "How the slide comes in: `kind` is fade, push or none, and `ms` how long, 50 to 2000. Use few, and one kind through a deck.",
        "properties": { "kind": { "type": "string" }, "ms": { "type": "integer" } },
        "required": ["kind"]
    })
}

/// The transition a call sets: `None` when it says nothing of one, and `Some(None)` for none.
fn transition(args: &Value) -> Result<Option<Option<Transition>>, ToolError> {
    let Some(given) = args.get("transition").filter(|t| !t.is_null()) else {
        return Ok(None);
    };
    let wrong = || {
        ToolError::new(
            "The slide was not changed: `transition` takes a `kind` (fade, push or none) and `ms`, 50 to 2000.",
        )
    };
    let t: Transition = serde_json::from_value(given.clone()).map_err(|_| wrong())?;
    if t.ms.is_some_and(|ms| !(50..=2000).contains(&ms)) {
        return Err(wrong());
    }
    match t.kind.as_str() {
        "none" => Ok(Some(None)),
        "fade" | "push" => Ok(Some(Some(t))),
        _ => Err(wrong()),
    }
}

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "read_slide",
            "Read one slide whole, as HTML, with its version and its speaker notes. Use read_deck for the outline.",
            json!({"type":"object","properties":{"path":path_schema(),"slide":slide_ref_schema(),"suggested":suggest::suggested_schema(),"data":{"type":"boolean","description":"true gives the elements as data instead of HTML."}},"required":["path","slide"]}),
        )
        .read_only(),
        ToolSpec::new(
            "set_storyline",
            "Set the deck's storyline: the governing thought and the slides in order, each with its action title. Read in order, the titles alone should make the argument. Listed slides keep their content and take the new title; entries without an id become new sketch slides. Every slide now in the deck must be listed or named in `remove`.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "thought": {"type": "string", "description": "The governing thought: the one sentence the deck argues. Left as it is when not given; an empty text removes it."},
                    "slides": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": {"type": "string", "description": "An existing slide's id; leave out for a new slide."},
                                "title": {"type": "string", "description": "The action title: the slide's point as a sentence."},
                                "layout": {"type": "string", "description": "For a new slide, by a name read_pack lists; defaults to `title-only`."}
                            },
                            "required": ["title"]
                        }
                    },
                    "remove": {"type": "array", "items": {"type": "string"}, "description": "Ids of slides to take out of the deck."},
                    "mode": suggest::direct_mode_schema()
                },
                "required": ["path", "slides"]
            }),
        ),
        ToolSpec::new(
            "reorder_slides",
            "Put the deck's slides in a new order. List every slide id once.",
            with_route(json!({"type":"object","properties":{"path":path_schema(),"order":{"type":"array","items":{"type":"string"}}},"required":["path","order"]})),
        ),
        ToolSpec::new(
            "duplicate_slide",
            "Copy a slide, with its notes, to just after it. Returns the copy's id. As a suggestion the copy comes without notes until it is accepted.",
            with_route(json!({"type":"object","properties":{"path":path_schema(),"slide":slide_ref_schema()},"required":["path","slide"]})),
        ),
        ToolSpec::new(
            "skip_slide",
            "Skip a slide, or bring it back. A skipped slide stays in the deck but is left out of presenting and export.",
            json!({"type":"object","properties":{"path":path_schema(),"slide":slide_ref_schema(),"skip":{"type":"boolean","description":"false brings the slide back. Defaults to true."}},"required":["path","slide"]}),
        ),
        ToolSpec::new(
            "build_slide",
            "Build a whole slide from `html`: a new one (placed after `after`, or at the end), or a full replacement of `slide`. Returns its picture, where each element is drawn (id, x,y, size, and the height left for more words) and what check finds, so there is no need to look or check next.",
            with_version(json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": { "type": ["string", "integer"], "description": "The slide to replace, by id, number or title. Leave it out for a new slide." },
                    "after": slide_ref_schema(),
                    "html": html_schema(),
                    "layout": { "type": "string", "description": "A layout of the deck's pack, when `html` does not name it; read_pack lists them with their zones." },
                    "remove": remove_schema(),
                    "elements": data_schema(),
                    "transition": transition_schema(),
                    "notes": { "type": "string", "description": "Speaker notes, in the light markup. A suggested new slide takes them with set_notes once it is accepted." },
                    "look": look_schema("It has, unless this is false.")
                },
                "required": ["path"]
            })),
        ),
        ToolSpec::new(
            "edit_slide",
            "Change part of a slide, and leave the rest exactly as it is. For a few words or one style, `edits` is shortest. `html` holds whole elements: one with the id of an element on the slide takes its place, others are new, and a `<style>` takes the place of the slide's. `layout` puts the slide in another layout, and what its zones held in the matching ones.",
            with_version(json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": slide_ref_schema(),
                    "edits": {
                        "type": "array",
                        "items": { "type": "object", "properties": { "old": { "type": "string" }, "new": { "type": "string" } }, "required": ["old", "new"] },
                        "description": "Each `old` is found exactly once in the slide's HTML as read_slide gives it, and `new` takes its place."
                    },
                    "html": { "type": "string", "description": "Elements, as build_slide takes them." },
                    "into": { "type": "string", "description": "The id of the box that new elements go in, at the end." },
                    "before": { "type": "string", "description": "The id of the element that new ones go before." },
                    "after": { "type": "string", "description": "The id of the element that new ones go after." },
                    "remove": remove_schema(),
                    "set": data_schema(),
                    "layout": { "type": "string" },
                    "transition": transition_schema(),
                    "look": look_schema("It has when this is true.")
                },
                "required": ["path", "slide"]
            })),
        ),
        ToolSpec::new(
            "set_notes",
            "Set a slide's speaker notes. They never show on the slide. An empty text removes them.",
            json!({"type":"object","properties":{"path":path_schema(),"slide":slide_ref_schema(),"notes":{"type":"string"}},"required":["path","slide","notes"]}),
        ),
    ]
}

/// Which slide a tool call names: an id, a number counted from 1, or the slide's title.
pub(crate) fn slide_id(
    files: &DeckFiles,
    path: &str,
    given: Option<&Value>,
) -> Result<String, ToolError> {
    let id = match given {
        Some(Value::String(id)) if files.slides.contains_key(id) => id.clone(),
        Some(Value::String(title)) => {
            let wanted = title.trim().to_lowercase();
            let matches: Vec<&String> = files
                .deck
                .slides
                .iter()
                .filter(|id| {
                    files
                        .slides
                        .get(*id)
                        .and_then(deck_title_text)
                        .is_some_and(|t| t.trim().to_lowercase() == wanted)
                })
                .collect();
            match matches.as_slice() {
                [one] => (*one).clone(),
                [] => {
                    return Err(ToolError::new(format!(
                        "`{path}` has no slide `{title}` by id or title; read_deck lists them."
                    )));
                }
                _ => {
                    return Err(ToolError::new(format!(
                        "{} slides are titled `{title}`; name one by its id or number.",
                        matches.len()
                    )));
                }
            }
        }
        Some(Value::Number(n)) => {
            let n = n.as_u64().unwrap_or(0) as usize;
            match n.checked_sub(1).and_then(|i| files.deck.slides.get(i)) {
                Some(id) => id.clone(),
                None => {
                    return Err(ToolError::new(format!(
                        "`{path}` has {} slides; pick a number from 1.",
                        files.deck.slides.len()
                    )));
                }
            }
        }
        _ => return Err(ToolError::new("Name the slide by its id or its number.")),
    };
    if !files.slides.contains_key(&id) {
        return Err(ToolError::new(format!("`{path}` has no slide `{id}`; read_deck lists them.")));
    }
    Ok(id)
}

/// Elements from a tool call, refusing types this version does not know.
fn elements(value: Option<&Value>) -> Result<Vec<Element>, ToolError> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let list: Vec<Element> = serde_json::from_value(value.clone())
        .map_err(|e| ToolError::new(format!("The elements could not be read: {e}.")))?;
    for e in &list {
        if let Some((e, kind, problem)) = unknown(e) {
            return Err(ToolError::new(match problem {
                Some(problem) => format!("Element `{}` ({kind}): {problem}.", e.id),
                None => format!("Element `{}` has type `{kind}`, which decks do not have.", e.id),
            }));
        }
        if let Some(id) = wrong_step(e) {
            return Err(ToolError::new(format!(
                "Element `{id}`: `build` is a whole number, 1 for the first step."
            )));
        }
    }
    Ok(list)
}

/// The first element, inside groups too, that this version does not know: its type, and what could
/// not be read of a type it does.
fn unknown(e: &Element) -> Option<(&Element, &str, Option<&str>)> {
    match &e.body {
        Body::Unknown { kind, problem, .. } => Some((e, kind, problem.as_deref())),
        _ => e.children().iter().find_map(unknown),
    }
}

/// The first element, inside groups too, whose `build` the model could not read and so kept aside.
fn wrong_step(e: &Element) -> Option<&str> {
    if e.extra.get("build").is_some_and(|b| !b.is_null()) {
        return Some(&e.id);
    }
    e.children().iter().find_map(wrong_step)
}

/// A slide built from a tool call, checked before it touches the deck.
fn checked_slide(id: &str, layout: &str, list: Vec<Element>) -> Result<Slide, ToolError> {
    let slide = Slide::new(id, layout, list);
    check_slide(&slide)?;
    Ok(slide)
}

/// Refuse a slide with ids that are not plain, or with faults. What a newer version wrote on it is
/// kept and does not stand in the way: `elements` refuses unknown types in what a tool is given.
pub(crate) fn check_slide(slide: &Slide) -> Result<(), ToolError> {
    let mut problems: Vec<String> = slide
        .all_elements()
        .filter(|e| !deck_model::is_plain_id(&e.id))
        .map(|e| {
            format!("Element id `{}` is not plain; use 1 to 64 letters, digits, `-` or `_`.", e.id)
        })
        .collect();
    problems.extend(slide.faults());
    if !problems.is_empty() {
        return Err(ToolError::new(format!("The slide was not changed: {}", problems.join(" "))));
    }
    Ok(())
}

pub(crate) fn new_slide_id(files: &DeckFiles) -> String {
    deck_model::new_id(
        "s",
        &|id| {
            files.slides.contains_key(id)
                || files.deck.slides.iter().any(|s| s == id)
                || suggest::pending_any(files, id)
        },
        random,
    )
}

/// Run a change on the live deck in one transaction.
pub(crate) fn change<R>(
    live: &canvas_engine::docs::LiveDoc,
    f: impl FnOnce(&mut TransactionMut, DeckFiles) -> Result<R, ToolError>,
) -> Result<R, ToolError> {
    let mut txn = live.doc().transact_mut_with(ORIGIN_CLAUDE);
    let files = live::read(&txn).map_err(|e| ToolError::new(e.0))?;
    let before = live::raw(&txn);
    let result = f(&mut txn, files)?;
    // A change to an approved deck sends it back to review, so approval always means the
    // deck as checked.
    let mut now = live::read(&txn).map_err(|e| ToolError::new(e.0))?;
    if now.deck.review == ReviewState::Approved {
        now.deck.review = ReviewState::InReview;
        live::write_deck(&mut txn, &now.deck);
    }
    crate::activity::record(before, live::raw(&txn));
    Ok(result)
}

fn deck_title_text(slide: &Slide) -> Option<String> {
    slide.title().map(deck_model::markup::plain)
}

/// Give a slide a new title: the text of its title-zone element, added when it has none.
/// The same element `Slide::title` reads from is rewritten, inside groups too.
fn retitle(slide: &mut Slide, title: &str) {
    let current =
        slide.all_elements().find(|e| e.is_title() && e.text().is_some()).map(|e| e.id.clone());
    if let Some(e) = current.and_then(|id| slide.element_mut(&id)) {
        match &mut e.body {
            Body::Shape { text, .. } => *text = Some(title.to_string()),
            body => *body = Body::Text { text: title.to_string() },
        }
        return;
    }
    // The blank layout has no place for a title.
    if slide.layout == "blank" {
        slide.layout = "title-only".into();
    }
    let id = deck_model::new_id("e", &|id| slide.element(id).is_some(), random);
    let element = if slide.layout == PAGE {
        let mut h1 =
            Element::new(id, Place::Flow { moved: None }, Body::Text { text: title.into() });
        h1.tag = Some("h1".into());
        h1
    } else {
        let zone = Place::Zone { zone: "title".into(), r#box: None };
        Element::new(id, zone, Body::Text { text: title.into() })
    };
    slide.elements.insert(0, element);
}

/// The texts of a list argument.
pub(crate) fn names(args: &Value, name: &str) -> Vec<String> {
    let list = args.get(name).and_then(Value::as_array).into_iter().flatten();
    list.filter_map(Value::as_str).map(String::from).collect()
}

/// Where a call says that new elements go.
fn spot(args: &Value) -> Result<Spot, ToolError> {
    let said: Vec<(&str, &str)> = ["into", "before", "after"]
        .into_iter()
        .filter_map(|key| Some((key, arg_opt_str(args, key)?)))
        .collect();
    match said[..] {
        [] => Ok(Spot::Last),
        [("into", id)] => Ok(Spot::Into(id.into())),
        [("before", id)] => Ok(Spot::Before(id.into())),
        [(_, id)] => Ok(Spot::After(id.into())),
        _ => Err(ToolError::new("Nothing changed: give one of `into`, `before` and `after`.")),
    }
}

/// The slide a build gives, as markup or as data.
fn given_slide(
    args: &Value,
    id: &str,
    theme: &Theme,
    before: Option<&Slide>,
) -> Result<Slide, ToolError> {
    let layout = arg_opt_str(args, "layout");
    match (arg_opt_str(args, "html"), args.get("elements")) {
        (Some(html), None) => page::read(id, html, layout, &house::sheet(theme), before),
        (None, Some(list)) => Ok(Slide::new(id, layout.unwrap_or(PAGE), elements(Some(list))?)),
        _ => Err(ToolError::new("Nothing changed: give the slide as `html`.")),
    }
}

/// Take out the boxes to write in of zones that something else fills now.
fn fill_hints(slide: &mut Slide) {
    let hints: Vec<String> = hints(slide).into_iter().map(str::to_string).collect();
    let filled = |e: &Element| {
        slide.elements.iter().any(|x| {
            !hints.contains(&x.id) && e.place.zone().is_some() && x.place.zone() == e.place.zone()
        })
    };
    let gone: Vec<String> = slide
        .elements
        .iter()
        .filter(|e| hints.contains(&e.id) && filled(e))
        .map(|e| e.id.clone())
        .collect();
    slide.elements.retain(|e| !gone.contains(&e.id));
}

/// Add the boxes that miss the layout's grid by a hair to the report of a write.
fn off_grid(out: &mut Value, misses: Vec<String>) {
    if !misses.is_empty() {
        out["offGrid"] = json!(misses);
    }
}

impl DeckModule {
    /// The slide's outline after a write, with what could not be laid out.
    pub(crate) async fn written(&self, path: &str, files_after: DeckFiles, id: &str) -> ToolOutput {
        match files_after.slides.get(id) {
            Some(slide) => {
                ToolOutput::json(self.slide_report(path, &files_after, slide, false).await)
            }
            None => ToolOutput::json(json!({ "deck": path })),
        }
    }

    /// The report of a write that `land_slide` made: the slide as written, or the slide as
    /// suggested with the suggestion's changes. For a write that places boxes, `placed` holds
    /// the slide as it was, if there was one, to say which of them just miss the grid.
    pub(crate) async fn landed(
        &self,
        path: &str,
        files_after: DeckFiles,
        id: &str,
        landed: Landed,
        placed: Option<Option<Slide>>,
    ) -> ToolOutput {
        let misses = |slide: &Slide| {
            let layouts = &self.pack(&files_after).layouts;
            placed.as_ref().map(|old| near_misses(slide, old.as_ref(), layouts)).unwrap_or_default()
        };
        let Landed::Suggested(s) = landed else {
            let Some(slide) = files_after.slides.get(id) else {
                return self.written(path, files_after, id).await;
            };
            let mut out = self.slide_report(path, &files_after, slide, placed.is_some()).await;
            off_grid(&mut out, misses(slide));
            return ToolOutput::json(out);
        };
        let mut out = match suggest::proposed(&s) {
            Some(slide) => {
                let mut out = self.slide_report(path, &files_after, slide, placed.is_some()).await;
                off_grid(&mut out, misses(slide));
                out
            }
            None => json!({ "deck": path, "slide": id }),
        };
        if files_after.suggestions.contains_key(&s.id) {
            out["suggestion"] = suggest::describe(&s, &files_after);
        } else {
            out["withdrawn"] = json!(s.id);
            out["note"] =
                json!("The slide is back to what it is, so the suggestion was withdrawn.");
        }
        ToolOutput::json(out)
    }

    /// What a write says of the slide: where it is, and what could not be laid out. A write of what
    /// is on it also says where each element stands and what check finds.
    async fn slide_report(
        &self,
        path: &str,
        files: &DeckFiles,
        slide: &Slide,
        written: bool,
    ) -> Value {
        let pack = self.pack(files);
        let scene = self.lay_out_slide(path, slide, &pack).await;
        let mut problems = slide.problems();
        problems.extend(scene.notes.iter().cloned());
        let id = &slide.id;
        let n = files.deck.slides.iter().position(|s| s == id).map_or(0, |i| i + 1);
        let version = self.seen.lock().expect("versions lock").record(path, slide);
        let mut out = json!({
            "deck": path,
            "slide": id,
            "n": n,
            "version": version,
            "layout": slide.layout,
            "title": deck_title_text(slide),
        });
        if files.notes.contains_key(id) {
            out["notes"] = json!(true);
        }
        if written {
            let mut on = files.clone();
            on.slides.insert(id.clone(), slide.clone());
            let found = self.findings(path, &on, std::slice::from_ref(id), &pack).await;
            for f in found {
                let known =
                    problems.iter().any(|p| p.contains(&f.message) || f.message.contains(p));
                if f.level != Level::Note && f.rule != "notes" && !known {
                    problems.push(f.message);
                }
            }
            problems.extend(page::unstyled(slide, &house::sheet(&pack.theme)));
            // A cover and a divider have room to spare by design.
            if n != 1 && !["cover", "divider"].contains(&slide.layout.as_str()) {
                problems.extend(deck_model::space::empty(&scene));
            }
            out["drawn"] = json!(page::places(&scene, slide));
        }
        out["problems"] = json!(problems);
        out
    }

    /// A write's answer with the picture of its slide, as suggested when it is a suggestion.
    pub(crate) async fn pictured(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        files: &DeckFiles,
        id: &str,
        look: bool,
        out: ToolOutput,
    ) -> ToolOutput {
        let suggested = suggest::pending(files, id).and_then(suggest::proposed);
        let Some(slide) = suggested.or_else(|| files.slides.get(id)).filter(|_| look) else {
            return out;
        };
        let pack = self.packs().drawn(&self.pack(files));
        let scene = self.lay_out_slide(path, slide, &pack).await;
        match self.draw_page(engine, path, &scene, &pack, None, 1.0).await {
            Ok(png) => out.with_png(png),
            Err(_) => out,
        }
    }

    /// Refuse a write whose layout finds a mistake in it that the slide did not have. Answers with
    /// what else it finds that is new.
    pub(crate) async fn vet(
        &self,
        path: &str,
        files: &DeckFiles,
        before: Option<&Slide>,
        after: &Slide,
    ) -> Result<Vec<String>, ToolError> {
        let pack = self.pack(files);
        if before.is_none_or(|b| b.layout != after.layout) {
            page::known_layout(&after.layout, &pack.layouts)?;
        }
        let scene = self.lay_out_slide(path, after, &pack).await;
        let was = match before {
            Some(before) => Some(self.lay_out_slide(path, before, &pack).await),
            None => None,
        };
        page::no_mistakes(&scene, was.as_ref(), &pack.theme)?;
        let old = was.map_or_else(Vec::new, |s| s.notes);
        Ok(scene.notes.into_iter().filter(|n| !old.contains(n)).collect())
    }

    pub(crate) async fn build_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        Some(self.build_tool(engine, name, args).await)
    }

    async fn build_tool(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let snapshot = || live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0));
        // A suggestions file that cannot be read cannot be saved either.
        let blocked = self.store().suggestions_problem(&path);
        let blocked = blocked.as_deref();
        let based_on = arg_opt_str(args, "based_on");
        match name {
            "read_slide" => {
                let files = snapshot()?;
                let (id, slide, suggested) = suggest::as_read(&files, &path, args)?;
                let data = args.get("data") == Some(&json!(true));
                let mut out = if data {
                    json!({ "deck": path, "slide": slide, "notes": files.notes.get(&id) })
                } else {
                    json!({ "deck": path, "slide": id })
                };
                if files.deck.skipped.contains(&id) {
                    out["skipped"] = json!(true);
                }
                if let Some(notes) = files.notes.get(&id).filter(|_| !data) {
                    out["notes"] = json!(notes);
                }
                // The version is of what this read shows, so a write is based on what Claude saw.
                out["version"] =
                    json!(self.seen.lock().expect("versions lock").record(&path, &slide));
                // A slide that is only suggested has no number yet.
                if files.slides.contains_key(&id) {
                    let n = files.deck.slides.iter().position(|s| *s == id).map_or(0, |i| i + 1);
                    out["n"] = json!(n);
                }
                if suggested {
                    out["suggested"] = json!(true);
                } else if let Some(open) = suggest::pending(&files, &id) {
                    out["openSuggestion"] = json!(open.id);
                }
                if data {
                    return Ok(ToolOutput::json(out));
                }
                // The markup stands as it is, so `edits` can quote it.
                Ok(ToolOutput::text(format!("{out}\n{}", page::write(&slide))))
            }
            "set_storyline" => {
                let entries = args
                    .get("slides")
                    .and_then(Value::as_array)
                    .ok_or_else(|| ToolError::new("Give `slides`, the storyline in order."))?;
                let remove: Vec<String> = args
                    .get("remove")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_default();
                change(&live, |txn, mut files| {
                    suggest::direct_only(
                        &files,
                        args,
                        "a new storyline",
                        "Use build_slide, edit_slide and reorder_slides, which can.",
                    )?;
                    if let Some(thought) = arg_opt_str(args, "thought") {
                        let thought = thought.trim();
                        files.deck.thought = (!thought.is_empty()).then(|| thought.to_string());
                    }
                    let mut order = Vec::new();
                    for entry in entries {
                        let title = entry.get("title").and_then(Value::as_str).unwrap_or("").trim();
                        if title.is_empty() {
                            return Err(ToolError::new("Every storyline entry needs a title."));
                        }
                        let id = match entry.get("id").and_then(Value::as_str) {
                            Some(id) => {
                                let Some(slide) = files.slides.get_mut(id) else {
                                    return Err(ToolError::new(format!(
                                        "`{path}` has no slide `{id}`."
                                    )));
                                };
                                if order.contains(&id.to_string()) {
                                    return Err(ToolError::new(format!(
                                        "Slide `{id}` is listed twice."
                                    )));
                                }
                                if deck_title_text(slide).as_deref() != Some(title) {
                                    retitle(slide, title);
                                }
                                id.to_string()
                            }
                            None => {
                                let id = new_slide_id(&files);
                                let layout = entry
                                    .get("layout")
                                    .and_then(Value::as_str)
                                    .unwrap_or("title-only");
                                let mut slide = checked_slide(&id, layout, Vec::new())?;
                                retitle(&mut slide, title);
                                files.slides.insert(id.clone(), slide);
                                files.deck.slides.push(id.clone());
                                id
                            }
                        };
                        order.push(id);
                    }
                    let unlisted: Vec<&String> = files
                        .deck
                        .slides
                        .iter()
                        .filter(|id| !order.contains(id) && !remove.contains(id))
                        .collect();
                    if !unlisted.is_empty() {
                        let names: Vec<String> =
                            unlisted.iter().map(|s| format!("`{s}`")).collect();
                        return Err(ToolError::new(format!(
                            "Nothing changed: {} would drop out of the deck. List them, or name them in `remove`.",
                            names.join(", ")
                        )));
                    }
                    if let Some(id) = remove.iter().find(|id| order.contains(id)) {
                        return Err(ToolError::new(format!(
                            "Slide `{id}` is both listed and removed."
                        )));
                    }
                    for id in &remove {
                        files.slides.remove(id);
                        files.notes.remove(id);
                        live::remove_slide(txn, id);
                    }
                    files.deck.skipped.retain(|id| order.contains(id));
                    files.deck.slides = order.clone();
                    for id in &order {
                        live::write_one_slide(txn, &files.slides[id]);
                    }
                    live::write_deck(txn, &files.deck);
                    Ok(())
                })?;
                let files = snapshot()?;
                Ok(ToolOutput::json(self.outline(&files, &path, false)))
            }
            "reorder_slides" => {
                let order: Vec<String> = args
                    .get("order")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                    .unwrap_or_default();
                let suggested = change(&live, |txn, mut files| {
                    let mut sorted_new = order.clone();
                    sorted_new.sort();
                    let mut sorted_old = files.deck.slides.clone();
                    sorted_old.sort();
                    if sorted_new != sorted_old {
                        return Err(ToolError::new(
                            "List every slide id exactly once; read_deck lists them.",
                        ));
                    }
                    let route = suggest::route(&files, None, Kind::Order, args, blocked)?;
                    if route.suggests() {
                        return suggest::propose_order(txn, &files, order.clone(), &route)
                            .map(Some);
                    }
                    files.deck.slides = order.clone();
                    live::write_deck(txn, &files.deck);
                    Ok(None)
                })?;
                let files = snapshot()?;
                let mut out = self.outline(&files, &path, false);
                if let Some(s) = suggested {
                    out["suggestion"] = suggest::describe(&s, &files);
                }
                Ok(ToolOutput::json(out))
            }
            "duplicate_slide" => {
                let (copy, landed) = change(&live, |txn, mut files| {
                    let id = slide_id(&files, &path, args.get("slide"))?;
                    let route = suggest::route(&files, None, Kind::New, args, blocked)?;
                    let copy_id = new_slide_id(&files);
                    let mut copy = files.slides[&id].clone();
                    copy.id = copy_id.clone();
                    let at = files
                        .deck
                        .slides
                        .iter()
                        .position(|s| *s == id)
                        .map_or(files.deck.slides.len(), |i| i + 1);
                    let notes = files.notes.get(&id).cloned();
                    let landed = suggest::land_slide(txn, &mut files, copy, Some(at), &route)?;
                    if let (Landed::Direct, Some(notes)) = (&landed, notes) {
                        live::write_notes(txn, &copy_id, &notes);
                    }
                    Ok((copy_id, landed))
                })?;
                Ok(self.landed(&path, snapshot()?, &copy, landed, None).await)
            }
            "skip_slide" => {
                let skip = args.get("skip").and_then(Value::as_bool).unwrap_or(true);
                let id = change(&live, |txn, mut files| {
                    let id = slide_id(&files, &path, args.get("slide"))?;
                    files.deck.skipped.retain(|s| *s != id);
                    if skip {
                        files.deck.skipped.push(id.clone());
                    }
                    live::write_deck(txn, &files.deck);
                    Ok(id)
                })?;
                let files = snapshot()?;
                Ok(ToolOutput::json(
                    json!({"deck": path, "slide": id, "skipped": files.deck.skipped.contains(&id)}),
                ))
            }
            "build_slide" => {
                let remove = names(args, "remove");
                let made = {
                    let files = snapshot()?;
                    let id = match args.get("slide") {
                        Some(given) => suggest::target(&files, &path, Some(given))?.0,
                        None => "new".into(),
                    };
                    let house = self.pack(&files).theme.clone();
                    let on = suggest::pending(&files, &id).and_then(suggest::proposed);
                    let on = on.or_else(|| files.slides.get(&id));
                    let slide = given_slide(args, &id, &house, on)?;
                    let was = files.slides.get(&id);
                    self.vet(&path, &files, was, &slide).await?;
                    slide
                };
                let notes = args.get("notes").and_then(Value::as_str);
                let comes_in = transition(args)?;
                let (id, landed, before) = change(&live, |txn, mut files| {
                    let (id, at, route) = match args.get("slide") {
                        Some(given) => {
                            let (id, _) = suggest::target(&files, &path, Some(given))?;
                            let current = files.slides.get(&id);
                            (
                                id.clone(),
                                None,
                                suggest::route(&files, current, Kind::Change, args, blocked)?,
                            )
                        }
                        None => {
                            let at = match args.get("after") {
                                Some(after) => {
                                    let after = slide_id(&files, &path, Some(after))?;
                                    files
                                        .deck
                                        .slides
                                        .iter()
                                        .position(|s| *s == after)
                                        .map_or(0, |i| i + 1)
                                }
                                None => files.deck.slides.len(),
                            };
                            let route = suggest::route(&files, None, Kind::New, args, blocked)?;
                            (new_slide_id(&files), Some(at), route)
                        }
                    };
                    if notes.is_some() && route.suggests() && !files.slides.contains_key(&id) {
                        return Err(ToolError::new(
                            "Nothing changed: a suggested new slide takes its notes with set_notes once it is accepted. Leave out `notes`.",
                        ));
                    }
                    let mut slide = Slide { id: id.clone(), ..made };
                    check_slide(&slide)?;
                    let mut before = None;
                    let own = slide.transition.take();
                    let comes_in = comes_in.clone().or(own.map(Some));
                    slide.transition = comes_in.clone().flatten();
                    if let Some(current) = suggest::base_slide(&files, &id, &route) {
                        if based_on.is_none() && !suggest::is_empty(&current) {
                            return Err(ToolError::new(format!(
                                "Nothing changed: slide `{id}` has content. Give its `version`, from your last read or write of it, as `based_on`."
                            )));
                        }
                        before = Some(current.clone());
                        // A full replacement keeps what it does not set from the version it
                        // was based on, and is mapped forward from it.
                        let t = Target {
                            deck: &path,
                            current: &current,
                            live: files.slides.get(&id),
                            made_on: suggest::made_on(&files, &id, &route),
                            whole: true,
                        };
                        slide = map_forward(&self.seen, t, based_on, |base| {
                            slide.transition = comes_in.unwrap_or(base.transition);
                            slide.extra = base.extra;
                            Ok(slide)
                        })?;
                        check_slide(&slide)?;
                        page::keep_all(&files, &current, &slide, &remove)?;
                    }
                    let landed = suggest::land_slide(txn, &mut files, slide, at, &route)?;
                    if let Some(notes) = notes {
                        live::write_notes(txn, &id, notes);
                    }
                    Ok((id, landed, before))
                })?;
                let out = self.landed(&path, snapshot()?, &id, landed, Some(before)).await;
                let look = args.get("look") != Some(&json!(false));
                Ok(self.pictured(engine, &path, &snapshot()?, &id, look, out).await)
            }
            "edit_slide" => {
                let set = elements(args.get("set"))?;
                let comes_in = transition(args)?;
                let mut ids: Vec<&str> = set.iter().map(|e| e.id.as_str()).collect();
                ids.sort_unstable();
                if let Some(pair) = ids.windows(2).find(|w| w[0] == w[1]) {
                    return Err(ToolError::new(format!(
                        "Element `{}` is in `set` twice; give each element once.",
                        pair[0]
                    )));
                }
                let edit = page::Edit {
                    html: arg_opt_str(args, "html").map(str::to_string),
                    edits: args.get("edits").and_then(Value::as_array).cloned().unwrap_or_default(),
                    remove: names(args, "remove"),
                    spot: spot(args)?,
                };
                let layout = arg_opt_str(args, "layout");
                // The slide as the call makes it of `base`.
                let make = |files: &DeckFiles, base: &Slide| -> Result<Slide, ToolError> {
                    let pack = self.pack(files);
                    let layouts = &pack.layouts;
                    let mut start = base.clone();
                    if let Some(name) = layout.filter(|l| *l != base.layout) {
                        page::known_layout(name, layouts)?;
                        if name == PAGE || base.layout == PAGE {
                            return Err(ToolError::new(
                                "Nothing changed: rows and grids are written for one slide, so their content has no zones to go to or come from. Write the slide anew with build_slide.",
                            ));
                        }
                        start = match named(layouts, name) {
                            Some(to) => {
                                relayout(base, named(layouts, &base.layout), to, &pack.theme)
                            }
                            None => start,
                        };
                    }
                    let mut slide = page::edit(&start, &edit, &house::sheet(&pack.theme))?;
                    let given: Vec<&str> = set.iter().map(|e| e.id.as_str()).collect();
                    for element in &set {
                        match slide.element_mut(&element.id) {
                            Some(old) => *old = element.clone(),
                            None => slide.elements.push(element.clone()),
                        }
                    }
                    fill_hints(&mut slide);
                    refit(base, &mut slide, &given, layouts);
                    if let Some(comes_in) = &comes_in {
                        slide.transition = comes_in.clone();
                    }
                    check_slide(&slide)?;
                    page::keep_all(files, &start, &slide, &edit.remove)?;
                    Ok(slide)
                };
                {
                    let files = snapshot()?;
                    let (id, _) = suggest::target(&files, &path, args.get("slide"))?;
                    let slide = files.slides.get(&id);
                    let route = suggest::route(&files, slide, Kind::Change, args, blocked)?;
                    // What is wrong with the call itself is said where it is made.
                    if let Some(base) = suggest::base_slide(&files, &id, &route)
                        && let Ok(slide) = make(&files, &base)
                    {
                        self.vet(&path, &files, Some(&base), &slide).await?;
                    }
                }
                let (id, landed, before) = change(&live, |txn, mut files| {
                    let (id, _) = suggest::target(&files, &path, args.get("slide"))?;
                    let route =
                        suggest::route(&files, files.slides.get(&id), Kind::Change, args, blocked)?;
                    let current = suggest::base_slide(&files, &id, &route)
                        .ok_or_else(|| ToolError::new(format!("`{path}` has no slide `{id}`.")))?;
                    let t = Target {
                        deck: &path,
                        current: &current,
                        live: files.slides.get(&id),
                        made_on: suggest::made_on(&files, &id, &route),
                        whole: false,
                    };
                    let slide = map_forward(&self.seen, t, based_on, |base| make(&files, &base))?;
                    // A slide mapped forward holds the person's changes too; it is checked whole.
                    check_slide(&slide)?;
                    let before = Some(current.clone());
                    let landed = suggest::land_slide(txn, &mut files, slide, None, &route)?;
                    Ok((id, landed, before))
                })?;
                let out = self.landed(&path, snapshot()?, &id, landed, Some(before)).await;
                let look = args.get("look") == Some(&json!(true));
                Ok(self.pictured(engine, &path, &snapshot()?, &id, look, out).await)
            }
            "set_notes" => {
                let notes = arg_str(args, "notes")?.to_string();
                let id = change(&live, |txn, files| {
                    let id = slide_id(&files, &path, args.get("slide"))?;
                    live::write_notes(txn, &id, &notes);
                    Ok(id)
                })?;
                Ok(self.written(&path, snapshot()?, &id).await)
            }
            other => Err(ToolError::new(format!("deck-canvas has no tool `{other}`."))),
        }
    }
}
