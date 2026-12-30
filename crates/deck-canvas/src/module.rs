//! The deck module: the engine's view of deck folders, and Claude's tools for them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use canvas_engine::axum::Json;
use canvas_engine::axum::http::StatusCode;
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::embed::{EmbedOption, EmbedRef, EmbedRequest, EmbedView};
use canvas_engine::tools::{Content, arg_opt_str, arg_str};
use canvas_engine::{Engine, Module, Persist, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_export::media::Media;
use deck_export::{embed, svg};
use deck_model::facts::{self, Facts};
use deck_model::layout::{Item, ItemKind, PAGE_H, PAGE_W, Scene, lay_out, needs};
use deck_model::layout::{Rows, Sources};
use deck_model::model::{Rect, Slide};
use deck_model::pack::Pack;
use deck_model::relayout;
use deck_model::{Body, Place};
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::live;
use crate::media::{For, media, picture_info, pictures};
use crate::packs::{self, Packs};
use crate::shelf::Shelf;
use crate::store::{Cover, DeckStore};

pub const KIND: &str = "deck";

/// The most slides on one sheet, and how wide it is: as large as Claude sees a picture without
/// losing detail.
const SHEET: usize = 30;
const SHEET_W: f64 = 1568.0;

pub struct DeckModule {
    root: PathBuf,
    store: Arc<DeckStore>,
    /// The brand packs, and the fonts they ship.
    pub(crate) shelf: Arc<Shelf>,
    /// Slide versions handed to Claude, so writes based on them can be mapped forward.
    pub(crate) seen: std::sync::Mutex<crate::versions::Seen>,
    /// What Claude is doing and what of it can be taken back.
    pub(crate) activity: Arc<crate::activity::Activity>,
}

impl DeckModule {
    pub fn new(root: PathBuf, packs: Packs) -> Self {
        let store = Arc::new(DeckStore::new(root.clone()));
        Self {
            root,
            store,
            shelf: Arc::new(Shelf::new(packs)),
            seen: Default::default(),
            activity: Default::default(),
        }
    }

    /// The brand pack a deck is drawn with.
    pub(crate) fn pack(&self, files: &live::DeckFiles) -> Arc<Pack> {
        self.packs().of(&files.deck).pack
    }

    pub(crate) fn store(&self) -> &DeckStore {
        &self.store
    }

    /// The deck's outline for Claude, keeping each slide's version as Claude saw it.
    pub(crate) fn outline(&self, files: &live::DeckFiles, path: &str, elements: bool) -> Value {
        let mut seen = self.seen.lock().expect("versions lock");
        for slide in files.slides.values() {
            seen.record(path, slide);
        }
        let mut out = outline(files, path, elements);
        let facts = read_facts(&self.root.join(path));
        if let Some(why) = &facts.problem {
            out["facts"] =
                json!({ "problem": format!("`{}` could not be read: {why}", facts::FILE) });
        } else if !facts.facts.is_empty() {
            // What a slide shows for each; a long file is cut, and says so.
            let shown = facts.facts.iter().take(FACTS_LISTED);
            let list: serde_json::Map<_, _> =
                shown.map(|(key, fact)| (key.clone(), json!(fact.text))).collect();
            out["facts"] = Value::Object(list);
            if facts.facts.len() > FACTS_LISTED {
                out["more_facts"] = json!(facts.facts.len() - FACTS_LISTED);
            }
        }
        self.say_pack(files, &mut out);
        out
    }

    /// The packs as they are on disk at this moment.
    pub(crate) fn packs_now(&self) -> Arc<Packs> {
        self.shelf.fresh()
    }

    pub(crate) fn fonts(&self) -> canvas_engine::render::Fonts {
        self.shelf.fonts()
    }

    pub(crate) fn packs(&self) -> Arc<Packs> {
        self.shelf.packs()
    }

    /// Why the deck is not drawn in its own pack, when it is not.
    pub(crate) fn pack_problem(&self, files: &live::DeckFiles) -> Option<String> {
        self.packs().of(&files.deck).problem
    }

    /// Add that to the `problems` of a tool's answer.
    pub(crate) fn say_pack(&self, files: &live::DeckFiles, out: &mut Value) {
        let Some(problem) = self.pack_problem(files) else { return };
        match out.get_mut("problems").and_then(Value::as_array_mut) {
            Some(list) => list.push(json!(problem)),
            None => out["problems"] = json!([problem]),
        }
    }

    /// The project folder the decks live in.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// Check a deck path from a tool call: relative, inside the project, ending in `.deck`.
pub(crate) fn deck_path(args: &Value) -> Result<String, ToolError> {
    normal_deck_path(arg_str(args, "path")?)
}

fn normal_deck_path(given: &str) -> Result<String, ToolError> {
    if !canvas_engine::docs::is_project_path(given) {
        return Err(ToolError::new(format!(
            "`{given}` must be a path inside the project, such as `decks/q1-review.deck`."
        )));
    }
    // One spelling per folder (`./decks//q1.deck/` is `decks/q1.deck`), so a deck never opens
    // twice under two keys.
    let path: Vec<String> = Path::new(given)
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let path = path.join("/");
    if path.is_empty() {
        return Err(ToolError::new(format!(
            "`{path}` must be a path inside the project, such as `decks/q1-review.deck`."
        )));
    }
    if !path.ends_with(".deck") {
        return Err(ToolError::new(format!(
            "A deck is a folder whose name ends in `.deck`, such as `decks/{}.deck`.",
            Path::new(&path).file_stem().and_then(|s| s.to_str()).unwrap_or("q1-review")
        )));
    }
    if let Some(problem) = canvas_engine::os::name_problem(&path) {
        return Err(ToolError::new(format!("`{path}` cannot be used: {problem}.")));
    }
    Ok(path)
}

/// How long one embedded block may take to draw before it is shown as a placeholder.
const EMBED_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Ask the engine to draw each embed that shows in `area` at its frame's size, all at once. A block
/// that does not answer in time is left out, and drawn as its placeholder.
pub(crate) async fn drawn_embeds<'a>(
    engine: &Arc<Engine>,
    scene: &'a Scene,
    area: &Rect,
) -> Vec<(&'a Item, EmbedView)> {
    let mut asked = Vec::new();
    for item in scene.leaves() {
        let r = &item.rect;
        let shows = r.x < area.x + area.w
            && r.x + r.w > area.x
            && r.y < area.y + area.h
            && r.y + r.h > area.y;
        if let (true, ItemKind::Embed { canvas, src, view }) = (shows, &item.kind) {
            let reference = EmbedRef { kind: canvas.clone(), src: src.clone(), view: view.clone() };
            asked.push(async move {
                let drawing = engine.embed(&reference, r.w * svg::PX, r.h * svg::PX);
                let view = tokio::time::timeout(EMBED_TIMEOUT, drawing).await.ok()?;
                Some((item, view))
            });
        }
    }
    futures_util::future::join_all(asked).await.into_iter().flatten().collect()
}

/// The blocks of a scene by the id of the item that embeds them.
pub(crate) async fn embed_blocks(
    engine: &Arc<Engine>,
    scene: &Scene,
    area: &Rect,
) -> HashMap<String, embed::Block> {
    let drawn = drawn_embeds(engine, scene, area).await;
    let block = |v: EmbedView| embed::Block { svg: v.svg, title: v.title };
    drawn.into_iter().map(|(item, view)| (item.id.clone(), block(view))).collect()
}

/// The biggest chart data file read, in bytes.
pub(crate) const MAX_CSV: u64 = 5 * 1024 * 1024;

/// Read a chart's CSV file, named relative to the deck folder.
pub(crate) fn read_csv(folder: &Path, csv: &str) -> Result<Rows, String> {
    if !canvas_engine::docs::is_project_path(csv) {
        return Err(format!(
            "`{csv}` must be a path inside the deck folder, such as `data/hours.csv`"
        ));
    }
    let path = folder.join(csv);
    inside(folder, &path, csv)?;
    let size =
        std::fs::metadata(&path).map_err(|e| format!("`{csv}` could not be read: {e}"))?.len();
    if size > MAX_CSV {
        return Err(format!("`{csv}` is larger than 5 MB; chart a summary of it instead"));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("`{csv}` could not be read: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("`{csv}` is not UTF-8 text"))?;
    deck_model::csv::parse(&text).map_err(|e| format!("`{csv}`: {e}"))
}

/// Refuse a file whose real path, links followed, is not inside `folder`.
pub(crate) fn inside(folder: &Path, path: &Path, name: &str) -> Result<(), String> {
    match (path.canonicalize(), folder.canonicalize()) {
        (Ok(file), Ok(folder)) if file.starts_with(&folder) => Ok(()),
        (Ok(_), Ok(_)) => Err(format!("`{name}` leads outside the deck folder")),
        (Err(e), _) | (_, Err(e)) => Err(format!("`{name}` could not be read: {e}")),
    }
}

/// The largest drawing module read, in bytes.
pub(crate) const MAX_MODULE: u64 = 256 * 1024;

/// Read a drawing module, by its path relative to the deck folder.
pub(crate) fn read_module(folder: &Path, module: &str) -> Result<String, String> {
    let path = folder.join(module);
    inside(folder, &path, module)?;
    let size =
        std::fs::metadata(&path).map_err(|e| format!("`{module}` could not be read: {e}"))?.len();
    if size > MAX_MODULE {
        return Err(format!("`{module}` is larger than 256 KB"));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("`{module}` could not be read: {e}"))?;
    crate::store::text_of(&bytes)
        .ok_or_else(|| format!("`{module}` is not UTF-8 text; save it as UTF-8"))
}

/// Read a drawing module by the path `needs` gives it, `diagrams/<name>.jsx`, and nothing else.
pub(crate) fn drawing_module(folder: &Path, path: &str) -> Result<String, String> {
    path.strip_prefix("diagrams/")
        .and_then(|m| m.strip_suffix(".jsx"))
        .map(deck_model::diagram::module_path)
        .filter(|p| p.as_ref().is_ok_and(|p| p == path))
        .unwrap_or_else(|| Err(format!("`{path}` is not a drawing module of this deck")))
        .and_then(|p| read_module(folder, &p))
}

/// The most facts an outline lists.
const FACTS_LISTED: usize = 200;

/// The most a facts file may hold, in bytes.
const MAX_FACTS: u64 = 5 * 1024 * 1024;

/// The deck's `facts.json` as it is, or null when there is none.
fn facts_file(folder: &Path) -> Result<Value, String> {
    let path = folder.join(facts::FILE);
    if !path.exists() {
        return Ok(Value::Null);
    }
    inside(folder, &path, facts::FILE)?;
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if size > MAX_FACTS {
        return Err("it is larger than 5 MB".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| format!("it is not JSON ({e})"))
}

/// The numbers a deck's slides cite.
pub(crate) fn read_facts(folder: &Path) -> Facts {
    match facts_file(folder) {
        Ok(Value::Null) => Facts::default(),
        Ok(file) => Facts::read(&file),
        Err(why) => Facts::broken(why),
    }
}

/// The files a slide's layout reads, read ahead so laying out stays synchronous.
#[derive(Default)]
struct Read {
    rows: HashMap<String, Result<Rows, String>>,
    modules: HashMap<String, Result<String, String>>,
    pictures: HashMap<String, Result<(f64, f64), String>>,
    facts: Facts,
}

impl Sources for Read {
    fn rows(&self, csv: &str) -> Result<Rows, String> {
        self.rows.get(csv).cloned().unwrap_or_else(|| Err(format!("`{csv}` was not read")))
    }

    fn module(&self, path: &str) -> Result<String, String> {
        self.modules.get(path).cloned().unwrap_or_else(|| Err(format!("`{path}` was not read")))
    }

    fn facts(&self) -> Facts {
        self.facts.clone()
    }

    fn picture(&self, path: &str) -> Result<(f64, f64), String> {
        self.pictures.get(path).cloned().unwrap_or_else(|| Err(format!("`{path}` was not read")))
    }
}

/// Whether everything in a live deck is on disk, as `routes` answers it.
async fn saved(
    engine: &Arc<Engine>,
    store: Arc<DeckStore>,
    q: &HashMap<String, String>,
) -> Response {
    let answer = async {
        let deck = deck_path(&json!({ "path": q.get("deck") }))?;
        let live = engine.docs.open(&doc_key(KIND, &deck)).await?;
        let held = tokio::task::spawn_blocking(move || store.holds(&deck, live.doc())).await;
        held.map_err(|e| ToolError::new(e.to_string()))?.map_err(ToolError::from)
    };
    match answer.await {
        Ok(saved) => Json(json!({ "saved": saved })).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, e.0).into_response(),
    }
}

/// One file a page asked for, as `routes` answers it.
async fn source(root: &Path, q: &HashMap<String, String>) -> Value {
    let deck = match deck_path(&json!({ "path": q.get("deck") })) {
        Ok(deck) => deck,
        Err(e) => return json!({ "error": e.0 }),
    };
    let folder = root.join(&deck);
    let one = |name: &str| q.get(name).cloned();
    let (csv, module, picture) = (one("csv"), one("module"), one("picture"));
    let facts = q.contains_key("facts");
    tokio::task::spawn_blocking(move || match (csv, module, picture) {
        (None, None, None) if facts => match facts_file(&folder) {
            Ok(file) => json!({ "facts": file }),
            Err(e) => json!({ "error": e }),
        },
        (None, None, Some(src)) => crate::media::describe(&folder, &src),
        (Some(csv), None, None) => match read_csv(&folder, &csv) {
            Ok(rows) => json!({ "rows": rows }),
            Err(e) => json!({ "error": e }),
        },
        (None, Some(module), None) => match drawing_module(&folder, &module) {
            Ok(text) => json!({ "source": text }),
            Err(e) => json!({ "error": e }),
        },
        _ => json!({ "error": "Ask for one `csv`, one `module`, one `picture` or the `facts`." }),
    })
    .await
    .unwrap_or_else(|e| json!({ "error": e.to_string() }))
}

pub(crate) fn random() -> u32 {
    rand::random()
}

pub(crate) fn path_schema() -> Value {
    json!({ "type": "string", "description": "The deck folder, relative to the project, such as `decks/q1-review.deck`." })
}

/// A one-line view of an element for the outline: its type and the start of its text.
pub(crate) fn preview(element: &deck_model::Element) -> Value {
    let mut out = json!({ "id": element.id, "type": element.body.kind() });
    match &element.place {
        Place::Zone { zone, r#box } => {
            out["zone"] = json!(zone);
            if let Some(rect) = r#box {
                out["placed"] = json!(rect);
            }
        }
        Place::Box { r#box } => out["placed"] = json!(r#box),
        Place::Flow { moved: Some(moved) } => out["moved"] = json!(moved.at),
        Place::Flow { moved: None } | Place::Unplaced => {}
    }
    if let Some(name) = &element.name {
        out["name"] = json!(name);
    }
    if let Some(text) = element.text() {
        let short: String = text.chars().take(80).collect();
        out["text"] = json!(if short.len() < text.len() { format!("{short}…") } else { short });
    }
    if let Body::Chart(chart) = &element.body {
        out["chart"] = serde_json::to_value(chart.chart).unwrap_or_default();
    }
    out
}

/// The deck's outline: titles, and what is on each slide when asked, never whole slides.
pub fn outline(files: &live::DeckFiles, key: &str, elements: bool) -> Value {
    let slides: Vec<Value> = files
        .deck
        .slides
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let Some(slide) = files.slides.get(id) else {
                return json!({ "n": i + 1, "id": id, "missing": true });
            };
            let mut out = json!({
                "n": i + 1,
                "id": id,
                "version": deck_model::versions::version(slide),
                "layout": slide.layout,
                "title": slide.title(),
            });
            if elements {
                out["elements"] = json!(slide.elements.iter().map(preview).collect::<Vec<_>>());
            }
            if files.deck.skipped.contains(id) {
                out["skipped"] = json!(true);
            }
            if files.notes.contains_key(id) {
                out["notes"] = json!(true);
            }
            let problems = slide.problems();
            if !problems.is_empty() {
                out["problems"] = json!(problems);
            }
            out
        })
        .collect();
    let mut out = json!({
        "deck": key,
        "title": files.deck.title,
        "pack": files.deck.pack,
        "mode": files.deck.mode,
        "review": files.deck.review,
        "slides": slides,
    });
    if let Some(thought) = &files.deck.thought {
        out["thought"] = json!(thought);
    }
    match files.deck.tweaks() {
        Ok(list) if !list.is_empty() => {
            out["tweaks"] =
                json!(list.iter().map(|t| crate::tweak::summary(t, files)).collect::<Vec<_>>());
        }
        Ok(_) => {}
        Err(e) => out["problems"] = json!([e]),
    }
    out
}

/// Deck folders in the project, skipping hidden folders and build output.
pub(crate) fn find_decks(root: &Path) -> Vec<String> {
    const SKIP: &[&str] = &["node_modules", "target", "vendor", "dist", "build"];
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if !kind.is_dir() || name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            let path = entry.path();
            if name.ends_with(".deck") && path.join("deck.json").is_file() {
                if let Ok(rel) = path.strip_prefix(root) {
                    out.push(crate::slashed(rel));
                }
            } else if depth < 6 {
                stack.push((path, depth + 1));
            }
        }
    }
    out.sort();
    out
}

#[canvas_engine::async_trait]
impl Module for DeckModule {
    fn kind(&self) -> &'static str {
        KIND
    }

    fn owns(&self, path: &str) -> bool {
        path.trim_end_matches('/').ends_with(".deck")
    }

    fn persist(&self) -> Arc<dyn Persist> {
        self.store.clone()
    }

    fn files(&self) -> Option<&dyn canvas_engine::Files> {
        Some(self)
    }

    /// `GET /api/deck/source?deck=<path>&csv=<file>` (or `&module=<file>`, or `&picture=<file>`):
    /// what a canvas page needs to lay out a slide in the browser, read the way the tools read it,
    /// inside the deck folder only: `{ "rows": [...] }`, `{ "source": "..." }`,
    /// `{ "picture": { "width", "height", "version" } }` or `{ "error": "..." }`. The picture itself
    /// is at `/api/deck/asset?deck=<path>&src=<file>&v=<version>`. `GET /api/deck/packs` lists the
    /// brand packs, and `GET /api/deck/pack?name=<pack>` is one with the addresses of its fonts.
    /// `GET /api/deck/saved?deck=<path>` is `{ "saved": false }` while a change to the live deck is
    /// not on disk yet, and `GET /api/deck/listening?deck=<path>` is `{ "listening": false }` while
    /// nothing would tell Claude of a comment before the person's next message. `POST /api/deck/export` takes what the `export` tool takes and answers
    /// with the file. `decks`, `cover` and `new` are for the page of all decks, and `there` for a link
    /// that may lead nowhere: see `home.rs`.
    fn routes(&self, engine: Arc<Engine>) -> canvas_engine::axum::Router {
        use canvas_engine::axum::body::Bytes;
        use canvas_engine::axum::extract::{DefaultBodyLimit, Query};
        use canvas_engine::axum::{Json, Router, routing::get, routing::post};
        let (root, assets, uploads) = (self.root.clone(), self.root.clone(), self.root.clone());
        let (decks, drawings, kept) = (self.root.clone(), self.root.clone(), self.root.clone());
        let (activity, pages) = (self.activity.clone(), engine.clone());
        let kept_in = engine.clone();
        let (open, store) = (engine.clone(), self.store.clone());
        let heard = self.store.clone();
        let (labels, redrawn) = (self.activity.clone(), self.activity.clone());
        let listed = self.shelf.clone();
        // The same decks and packs, for as long as the page is served.
        let twin = Arc::new(DeckModule {
            root: self.root.clone(),
            store: self.store.clone(),
            shelf: self.shelf.clone(),
            seen: Default::default(),
            activity: self.activity.clone(),
        });
        let exports = engine.clone();
        let (asked, asked_in) = (engine.clone(), self.root.clone());
        let (all, covers, made) = (self.root.clone(), twin.clone(), twin.clone());
        let drawn_in = engine.clone();
        let (renames, renamed_in) = (twin.clone(), engine.clone());
        let (copies, copied_in) = (twin.clone(), engine.clone());
        let (deletes, deleted_in) = (twin.clone(), engine.clone());
        let (restores, restored_in) = (twin.clone(), engine.clone());
        let (looks, fonts, inks) = (self.shelf.clone(), self.shelf.clone(), self.shelf.clone());
        Router::new()
            .route(
                "/decks",
                get(move || {
                    let root = all.clone();
                    async move {
                        let list = tokio::task::spawn_blocking(move || crate::home::decks(&root));
                        Json(list.await.unwrap_or_default())
                    }
                }),
            )
            .route(
                "/there",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let (engine, root) = (asked.clone(), asked_in.clone());
                    async move {
                        let deck = q.get("deck").cloned().unwrap_or_default();
                        let there = move || crate::home::there(&engine, &root, &deck);
                        Json(tokio::task::spawn_blocking(there).await.unwrap_or_default())
                    }
                }),
            )
            .route(
                "/cover",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let (deck, engine) = (covers.clone(), drawn_in.clone());
                    async move { deck.cover(&engine, &q).await }
                }),
            )
            .route(
                "/new",
                post(move |Json(ask): Json<Value>| {
                    let deck = made.clone();
                    async move { deck.new_for_page(&ask).await }
                }),
            )
            .route(
                "/rename",
                post(move |Json(ask): Json<Value>| {
                    let (deck, engine) = (renames.clone(), renamed_in.clone());
                    async move { deck.rename_for_page(&engine, &ask).await }
                }),
            )
            .route(
                "/copy",
                post(move |Json(ask): Json<Value>| {
                    let (deck, engine) = (copies.clone(), copied_in.clone());
                    async move { deck.copy_for_page(&engine, &ask).await }
                }),
            )
            .route(
                "/delete",
                post(move |Json(ask): Json<Value>| {
                    let (deck, engine) = (deletes.clone(), deleted_in.clone());
                    async move { deck.delete_for_page(&engine, &ask).await }
                }),
            )
            .route(
                "/restore",
                post(move |Json(ask): Json<Value>| {
                    let (deck, engine) = (restores.clone(), restored_in.clone());
                    async move { deck.restore_for_page(&engine, &ask).await }
                }),
            )
            .route(
                "/saved",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let (engine, store) = (open.clone(), store.clone());
                    async move { saved(&engine, store, &q).await }
                }),
            )
            .route(
                "/listening",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let store = heard.clone();
                    async move {
                        let deck = q.get("deck").cloned().unwrap_or_default();
                        let listened = move || store.posted.listened(&deck);
                        let listening = tokio::task::spawn_blocking(listened).await;
                        Json(json!({ "listening": listening.unwrap_or_default() }))
                    }
                }),
            )
            .route(
                "/pack",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let shelf = looks.clone();
                    async move { Json(shelf.fresh().answer(&q)) }
                }),
            )
            .route(
                "/packs",
                get(move || {
                    let shelf = listed.clone();
                    async move { Json(shelf.fresh().list()) }
                }),
            )
            .route(
                "/font",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let shelf = fonts.clone();
                    async move { shelf.packs().font(&q) }
                }),
            )
            .route(
                "/source",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let root = root.clone();
                    async move { Json(source(&root, &q).await) }
                }),
            )
            .route(
                "/asset",
                get(move |Query(q): Query<HashMap<String, String>>| {
                    let root = assets.clone();
                    async move { crate::media::asset(&root, &q).await }
                })
                .post(move |Query(q): Query<HashMap<String, String>>, body: Bytes| {
                    let root = uploads.clone();
                    async move { crate::media::keep(&root, &q, body.to_vec()).await }
                })
                .layer(DefaultBodyLimit::max(crate::media::MAX_UPLOAD)),
            )
            .route(
                "/bring",
                post(move |Json(ask): Json<Value>| {
                    let root = decks.clone();
                    async move { crate::media::bring(&root, ask).await }
                }),
            )
            .route(
                "/label",
                post(move |Json(ask): Json<Value>| {
                    let (root, engine) = (drawings.clone(), engine.clone());
                    let (packs, steps) = (inks.packs(), labels.clone());
                    async move { crate::draw::label(&engine, &root, &packs, &steps, &ask).await }
                }),
            )
            .route(
                "/drawing",
                post(move |Json(ask): Json<Value>| {
                    let (root, engine) = (kept.clone(), kept_in.clone());
                    let steps = redrawn.clone();
                    async move { crate::draw::bring_back(&engine, &root, &steps, &ask).await }
                }),
            )
            .route(
                "/export",
                post(move |Json(ask): Json<Value>| {
                    let (deck, engine) = (twin.clone(), exports.clone());
                    async move {
                        let _held = deck.shelf.hold();
                        deck.export_for_page(&engine, &ask).await
                    }
                }),
            )
            .route(
                "/undo-claude",
                post(move |Json(ask): Json<Value>| {
                    let (activity, engine) = (activity.clone(), pages.clone());
                    async move { DeckModule::take_step(&activity, &engine, &ask).await }
                }),
            )
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::new(
                "list_decks",
                "List the decks in the project (folders ending in `.deck`), or its files of every kind.",
                json!({
                    "type": "object",
                    "properties": { "everything": canvas_engine::home::everything_schema() }
                }),
            )
            .read_only(),
            ToolSpec::new(
                "new_deck",
                "Create a deck folder with one cover slide, open it in the canvas and return its link. Build the storyline next.",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_schema(),
                        "title": { "type": "string", "description": "The deck's title, shown on the cover." },
                        "pack": { "type": "string", "description": "The brand pack to build on. Defaults to `neutral`." }
                    },
                    "required": ["path", "title"]
                }),
            ),
            ToolSpec::new(
                "open_deck",
                "Open a deck in the canvas and return the link to give the person.",
                json!({ "type": "object", "properties": { "path": path_schema() }, "required": ["path"] }),
            ),
            ToolSpec::new(
                "read_deck",
                "Read a deck's outline: its governing thought, and each slide's number, id, version, layout and title. Read a slide in full only when you need it.",
                json!({ "type": "object", "properties": {
                    "path": path_schema(),
                    "elements": { "type": "boolean", "description": "true also lists what is on each slide: ids, types and first words." }
                }, "required": ["path"] }),
            )
            .read_only(),
            ToolSpec::new(
                "look",
                "See a slide as the person sees it, as a picture: the whole slide, or one element with a little room around it. Also returns what could not be laid out. Without `slide`, all slides of the deck on one sheet, with their numbers.",
                json!({
                    "type": "object",
                    "properties": {
                        "path": path_schema(),
                        "slide": {
                            "description": "The slide's id, its number in the deck (1 is the first), or its title.",
                            "type": ["string", "integer"]
                        },
                        "element": { "type": "string", "description": "An element id, to see only that element." },
                        "positions": { "type": "boolean", "description": "true also gives where each element is drawn." },
                        "from": { "type": "integer", "description": "The number of the first slide on the sheet, for a deck with more than 30." },
                        "scale": { "type": "number", "description": "1 (the default) is 1280 pixels wide for the whole slide; up to 2." },
                        "suggested": crate::suggest::suggested_schema()
                    },
                    "required": ["path"]
                }),
            )
            .read_only(),
        ]
        .into_iter()
        .chain(crate::build::specs())
            .chain(crate::review::specs())
            .chain(crate::export::specs())
            .chain(crate::converse::specs())
            .chain(crate::data::specs())
            .chain(crate::draw::specs())
            .chain(crate::suggest::specs())
            .chain(crate::tweak::specs())
            .chain(crate::arrange::specs())
            .chain(crate::undo::specs())
            .chain(crate::inputs::specs())
            .chain(crate::pack_tools::specs())
        .collect()
    }

    async fn call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: Value,
    ) -> Result<ToolOutput, ToolError> {
        self.known_arguments(name, &args)?;
        // The whole call uses the packs as they are now. One that waits for people uses none.
        let _held = (name != "await_requests").then(|| self.shelf.hold());
        let out = self.shown(engine, name, &args, self.answer(engine, name, args.clone())).await?;
        Ok(terse(out))
    }

    /// A slide of a deck, drawn for another canvas: `view` is the slide id, and no view means
    /// the first slide shown. The slide keeps its 16:9 shape, centred in the frame.
    async fn embed(
        &self,
        engine: &Arc<Engine>,
        request: &EmbedRequest,
    ) -> Result<EmbedView, ToolError> {
        let _held = self.shelf.hold();
        let (w, h) = (request.width, request.height);
        if !(w.is_finite()
            && h.is_finite()
            && (1.0..=20_000.0).contains(&w)
            && (1.0..=20_000.0).contains(&h))
        {
            return Err(ToolError::new(
                "An embedded slide needs a frame between 1 and 20,000 pixels.",
            ));
        }
        let path = normal_deck_path(&request.src)?;
        let key = doc_key(KIND, &path);
        let live = engine.docs.open(&key).await?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let shown: Vec<&String> =
            files.deck.slides.iter().filter(|id| !files.deck.skipped.contains(id)).collect();
        let id = match &request.view {
            Some(view) => view.clone(),
            None => match shown.first() {
                Some(id) => (*id).clone(),
                None => return Err(ToolError::new(format!("`{path}` has no slides to show."))),
            },
        };
        let Some(slide) = files.slides.get(&id) else {
            return Err(ToolError::new(format!("`{path}` has no slide `{id}`.")));
        };
        let pack = self.packs().drawn(&self.pack(&files));
        let theme = &pack.theme;
        let mut scene = self.lay_out_slide(&path, slide, &pack).await;
        // An empty box is a hint for the person on the canvas, and nothing in another file.
        let hints = relayout::hints(slide);
        scene.items.retain(|i| !hints.contains(&&*i.id));
        // A block inside an embedded slide stays a placeholder: it opens from its own deck, and
        // two canvases can never draw each other in a loop.
        let slide_w = w.min(h * 16.0 / 9.0);
        let slide_h = slide_w * 9.0 / 16.0;
        let pictures =
            pictures(self.shelf.fonts(), &self.root.join(&path), &[&scene], For::Embed).await;
        let media = Media { pictures, ..Media::default() };
        let inner = svg::slide(&scene, theme, slide_w, &media);
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\
<g transform=\"translate({x} {y})\">{inner}<rect x=\"0.5\" y=\"0.5\" width=\"{bw}\" height=\"{bh}\" \
fill=\"none\" stroke=\"{}\" stroke-opacity=\"0.25\"/></g></svg>",
            theme.structure,
            x = ((w - slide_w) / 2.0 * 100.0).round() / 100.0,
            y = ((h - slide_h) / 2.0 * 100.0).round() / 100.0,
            // A hairline edge, so a white slide still reads as a slide on a white page.
            bw = ((slide_w - 1.0).max(0.0) * 100.0).round() / 100.0,
            bh = ((slide_h - 1.0).max(0.0) * 100.0).round() / 100.0,
        );
        let n = files.deck.slides.iter().position(|s| *s == id).map_or(0, |i| i + 1);
        let title = match slide.title() {
            Some(t) => {
                let title = facts::say(t, &read_facts(&self.root.join(&path)));
                format!("{}, slide {n}: {}", files.deck.title, deck_model::markup::plain(&title))
            }
            None => format!("{}, slide {n}", files.deck.title),
        };
        Ok(EmbedView { svg, title, live: vec![key], ..EmbedView::default() })
    }

    /// Each slide of a deck, in order, for a picker.
    async fn embed_views(
        &self,
        engine: &Arc<Engine>,
        src: &str,
    ) -> Result<Vec<EmbedOption>, ToolError> {
        let path = normal_deck_path(src)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let facts = read_facts(&self.root.join(&path));
        Ok(files
            .deck
            .slides
            .iter()
            .enumerate()
            .filter(|(_, id)| files.slides.contains_key(*id))
            .map(|(i, id)| {
                let title = files.slides[id]
                    .title()
                    .map(|t| deck_model::markup::plain(&facts::say(t, &facts)))
                    .unwrap_or_else(|| "Untitled".into());
                EmbedOption { view: id.clone(), title: format!("{}. {title}", i + 1) }
            })
            .collect())
    }
}

/// An answer without the spaces that indent it, which Claude pays for and does not need.
fn terse(mut out: ToolOutput) -> ToolOutput {
    if let (Some(value), Some(Content::Text(text))) = (&out.structured, out.content.first_mut()) {
        *text = value.to_string();
    }
    out
}

impl DeckModule {
    /// Refuse an argument the tool does not have. Left out quietly, a misspelt one would look to
    /// Claude like an edit that was made.
    fn known_arguments(&self, name: &str, args: &Value) -> Result<(), ToolError> {
        let Some(tool) = self.tools().into_iter().find(|t| t.name == name) else { return Ok(()) };
        let (Some(takes), Some(given)) =
            (tool.input_schema["properties"].as_object(), args.as_object())
        else {
            return Ok(());
        };
        let list = |names: Vec<&String>| {
            names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
        };
        let unknown: Vec<&String> = given.keys().filter(|k| !takes.contains_key(*k)).collect();
        if unknown.is_empty() {
            return Ok(());
        }
        let has = if takes.is_empty() {
            "It takes no arguments.".into()
        } else {
            format!("It takes {}.", list(takes.keys().collect()))
        };
        Err(ToolError::new(format!("Nothing was done: {name} has no {}. {has}", list(unknown))))
    }

    async fn answer(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: Value,
    ) -> Result<ToolOutput, ToolError> {
        match name {
            "list_decks" if canvas_engine::home::wants_everything(&args) => {
                Ok(canvas_engine::home::everything(engine).await)
            }
            "list_decks" => {
                let root = self.root.clone();
                let decks = tokio::task::spawn_blocking(move || find_decks(&root))
                    .await
                    .map_err(|e| ToolError::new(e.to_string()))?;
                Ok(ToolOutput::json(json!({ "decks": decks })))
            }
            "new_deck" => {
                let path = deck_path(&args)?;
                let pack = arg_opt_str(&args, "pack").unwrap_or(packs::NEUTRAL);
                self.create(&path, arg_str(&args, "title")?, pack, Cover::Plain).await?;
                self.open(engine, &path).await
            }
            "open_deck" => {
                let path = deck_path(&args)?;
                self.open(engine, &path).await
            }
            "read_deck" => {
                let path = deck_path(&args)?;
                let key = doc_key(KIND, &path);
                let live = engine.docs.open(&key).await?;
                let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
                let elements = args.get("elements") == Some(&json!(true));
                Ok(ToolOutput::json(self.outline(&files, &path, elements)))
            }
            "look" => self.look(engine, &args).await,
            other => {
                // The other tool groups each answer for their own names.
                if let Some(result) = self.build_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.review_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.export_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.converse_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.data_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.draw_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.suggest_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.tweak_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.arrange_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.undo_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.inputs_call(engine, other, &args).await {
                    return result;
                }
                if let Some(result) = self.pack_call(engine, other, &args).await {
                    return result;
                }
                Err(ToolError::new(format!("deck-canvas has no tool `{other}`.")))
            }
        }
    }

    /// Lay out a slide, with its charts' and diagrams' files read from the deck folder.
    pub(crate) async fn lay_out_slide(&self, path: &str, slide: &Slide, pack: &Pack) -> Scene {
        let needs = needs(slide);
        let folder = self.root.join(path);
        let read = tokio::task::spawn_blocking(move || Read {
            facts: if needs.facts { read_facts(&folder) } else { Facts::default() },
            rows: needs.csvs.into_iter().map(|c| (c.clone(), read_csv(&folder, &c))).collect(),
            modules: needs
                .modules
                .into_iter()
                .map(|m| (m.clone(), read_module(&folder, &m)))
                .collect(),
            pictures: needs
                .pictures
                .into_iter()
                .map(|src| {
                    let size = picture_info(&folder, &src).map(|(i, _)| (i.width, i.height));
                    (src, size)
                })
                .collect(),
        })
        .await
        .unwrap_or_default();
        lay_out(slide, &pack.layouts, &pack.theme, &read)
    }

    /// Draw a slide, or one element of it, to PNG with its embeds drawn by their canvases.
    async fn look(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let key = doc_key(KIND, &path);
        let live = engine.docs.open(&key).await?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        if args.get("slide").is_none() {
            if let Some(name) = ["element", "positions", "scale", "suggested"]
                .iter()
                .find(|name| args.get(**name).is_some())
            {
                return Err(ToolError::new(format!(
                    "`{name}` is for one slide: give `slide` too."
                )));
            }
            return self.sheet(engine, &path, &files, args).await;
        }
        if args.get("from").is_some() {
            return Err(ToolError::new(
                "`from` is for the sheet of all slides: leave out `slide`.",
            ));
        }
        let (id, slide, suggested) = crate::suggest::as_read(&files, &path, args)?;
        let pack = self.packs().drawn(&self.pack(&files));
        let scene = self.lay_out_slide(&path, &slide, &pack).await;
        let scale = args.get("scale").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.25, 2.0);
        let area = match arg_opt_str(args, "element") {
            None => None,
            Some(element) => {
                let items: Vec<&Rect> = scene.parts(element).into_iter().map(|i| &i.rect).collect();
                if items.is_empty() {
                    return Err(ToolError::new(format!(
                        "Slide `{id}` shows no element `{element}`; `read_deck` lists them."
                    )));
                }
                let margin = 0.15;
                let x0 = items.iter().map(|r| r.x).fold(f64::INFINITY, f64::min) - margin;
                let y0 = items.iter().map(|r| r.y).fold(f64::INFINITY, f64::min) - margin;
                let x1 = items.iter().map(|r| r.x + r.w).fold(f64::NEG_INFINITY, f64::max) + margin;
                let y1 = items.iter().map(|r| r.y + r.h).fold(f64::NEG_INFINITY, f64::max) + margin;
                // Only the part of the element on the page can be seen.
                let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(PAGE_W), y1.min(PAGE_H));
                if x1 - x0 < 0.05 || y1 - y0 < 0.05 {
                    return Err(ToolError::new(format!(
                        "Element `{element}` is off the slide, so there is nothing to see; move it onto the page."
                    )));
                }
                Some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
            }
        };
        let png = self.draw_page(engine, &path, &scene, &pack, area, scale).await?;
        let n = files.deck.slides.iter().position(|s| *s == id).map_or(0, |i| i + 1);
        let mut out = json!({
            "path": path,
            "slide": id,
            "n": n,
            "suggested": suggested,
            "title": slide.title().map(deck_model::markup::plain),
            "problems": scene.notes,
        });
        if args.get("positions") == Some(&json!(true)) {
            out["drawn"] = json!(crate::page::places(&scene, &slide));
        }
        self.say_pack(&files, &mut out);
        Ok(ToolOutput::json(out).with_png(png))
    }

    /// The picture of a laid out slide, or of an area of it, as a PNG. At a scale of 1 a whole
    /// slide is 1280 pixels wide.
    pub(crate) async fn draw_page(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        scene: &Scene,
        pack: &Pack,
        area: Option<Rect>,
        scale: f64,
    ) -> Result<Vec<u8>, ToolError> {
        let area = area.unwrap_or(Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H });
        let folder = self.root.join(path);
        let media = media(engine, self.shelf.fonts(), &folder, scene, &area, For::Render).await;
        let width_px = (area.w * svg::PX * scale).round();
        let picture = svg::view(scene, &pack.theme, &area, width_px, &media);
        self.to_png(picture).await
    }

    async fn to_png(&self, picture: String) -> Result<Vec<u8>, ToolError> {
        let fonts = self.shelf.fonts();
        tokio::task::spawn_blocking(move || {
            canvas_engine::render::svg_to_png(&picture, &fonts, 1.0)
        })
        .await
        .map_err(|e| ToolError::new(e.to_string()))?
        .map_err(|e| ToolError::new(format!("The slide could not be drawn: {e}")))
    }

    /// The slides of a deck on one sheet, each with its number.
    async fn sheet(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        files: &live::DeckFiles,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let all = &files.deck.slides;
        let from = args.get("from").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
        if from > all.len() {
            return Err(ToolError::new(format!("`{path}` has {} slides.", all.len())));
        }
        let shown = &all[from - 1..all.len().min(from - 1 + SHEET)];
        let columns = shown.len().min(if shown.len() > 12 { 5 } else { 4 });
        let (gap, label) = (12.0, 20.0);
        let w = ((SHEET_W - gap) / columns.max(3) as f64 - gap).floor();
        let h = (w * PAGE_H / PAGE_W).round();
        let rows = shown.len().div_ceil(columns);
        let (sheet_w, sheet_h) =
            (gap + columns as f64 * (w + gap), gap + rows as f64 * (h + label + gap));
        let pack = self.packs().drawn(&self.pack(files));
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{sheet_w}\" height=\"{sheet_h}\">\
<rect width=\"{sheet_w}\" height=\"{sheet_h}\" fill=\"#d9d9d9\"/>"
        );
        for (i, id) in shown.iter().enumerate() {
            let x = gap + (i % columns) as f64 * (w + gap);
            let y = gap + (i / columns) as f64 * (h + label + gap);
            let mut said = (from + i).to_string();
            match files.slides.get(id) {
                Some(slide) => {
                    let scene = self.lay_out_slide(path, slide, &pack).await;
                    let scale = w / (PAGE_W * svg::PX);
                    let png = self.draw_page(engine, path, &scene, &pack, None, scale).await?;
                    out.push_str(&format!(
                        "<image x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" \
href=\"data:image/png;base64,{}\"/>",
                        STANDARD.encode(png)
                    ));
                }
                None => said.push_str(" (its file cannot be read)"),
            }
            if files.deck.skipped.contains(id) {
                said.push_str(" (skipped)");
            }
            out.push_str(&format!(
                "<text x=\"{x}\" y=\"{}\" font-family=\"{}\" font-size=\"14\" fill=\"#222\">{said}</text>",
                y + h + 15.0,
                pack.theme.body_font.replace(['"', '<', '&'], ""),
            ));
        }
        out.push_str("</svg>");
        let png = self.to_png(out).await?;
        let mut said = json!({ "path": path, "slides": all.len(), "from": from });
        if from - 1 + shown.len() < all.len() {
            said["next"] = json!(from + shown.len());
        }
        self.say_pack(files, &mut said);
        Ok(ToolOutput::json(said).with_png(png))
    }

    async fn open(&self, engine: &Arc<Engine>, path: &str) -> Result<ToolOutput, ToolError> {
        let key = doc_key(KIND, path);
        let live = engine.docs.open(&key).await?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let link = engine.link(&format!("deck={}", canvas_engine::encode_query(&key)));
        let mut out = self.outline(&files, path, false);
        out["link"] = json!(link);
        Ok(ToolOutput::json(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_page_reads_only_the_data_modules_and_pictures_of_the_deck() {
        let dir = tempfile::tempdir().unwrap();
        let deck = dir.path().join("d.deck");
        std::fs::create_dir_all(deck.join("data")).unwrap();
        std::fs::create_dir_all(deck.join("diagrams")).unwrap();
        std::fs::write(deck.join("data/h.csv"), "Q,H\nQ1,9\n").unwrap();
        std::fs::write(deck.join("diagrams/flow.jsx"), "export default () => null").unwrap();
        std::fs::write(deck.join("deck.json"), "{}").unwrap();
        let ask = |pairs: &[(&str, &str)]| {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>()
        };
        let root = dir.path();
        let rows = source(root, &ask(&[("deck", "d.deck"), ("csv", "data/h.csv")])).await;
        assert_eq!(rows["rows"][1][1], "9", "{rows}");
        let module =
            source(root, &ask(&[("deck", "d.deck"), ("module", "diagrams/flow.jsx")])).await;
        assert!(module["source"].as_str().unwrap().contains("export"), "{module}");
        for bad in [
            ask(&[("deck", "d.deck"), ("module", "deck.json")]),
            ask(&[("deck", "d.deck"), ("module", "diagrams/../deck.json")]),
            ask(&[("deck", "d.deck"), ("picture", "deck.json")]),
            ask(&[("deck", "d.deck"), ("picture", "../x.png")]),
            ask(&[("deck", "d.deck"), ("csv", "../x.csv")]),
            ask(&[("deck", "../d.deck"), ("csv", "data/h.csv")]),
            ask(&[("deck", "d.deck")]),
        ] {
            let out = source(root, &bad).await;
            assert!(out.get("error").is_some(), "{bad:?} gave {out}");
        }
    }

    #[test]
    fn deck_paths_are_checked() {
        assert_eq!(deck_path(&json!({"path": "decks/q1.deck/"})).unwrap(), "decks/q1.deck");
        assert_eq!(deck_path(&json!({"path": "./decks//q1.deck"})).unwrap(), "decks/q1.deck");
        assert!(deck_path(&json!({"path": "../q1.deck"})).is_err());
        assert!(deck_path(&json!({"path": "/tmp/q1.deck"})).is_err());
        let err = deck_path(&json!({"path": "decks/q1"})).unwrap_err();
        assert!(err.0.contains("decks/q1.deck"), "{err}");
    }

    #[test]
    fn decks_are_found_and_hidden_folders_skipped() {
        let dir = tempfile::tempdir().unwrap();
        for p in ["decks/a.deck", "b.deck", ".hidden/c.deck", "node_modules/d.deck", "notes/e.deck"]
        {
            std::fs::create_dir_all(dir.path().join(p)).unwrap();
            if p != "notes/e.deck" {
                std::fs::write(dir.path().join(p).join("deck.json"), "{}").unwrap();
            }
        }
        assert_eq!(find_decks(dir.path()), ["b.deck", "decks/a.deck"]);
    }
}
