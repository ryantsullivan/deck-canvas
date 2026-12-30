//! The diagram tools: `draw` writes a drawing module and places it on a slide, and
//! `edit_drawing` changes one by label id or by quoted code edits.
//!
//! Nothing shows until a module passes the contract (`deck_model::diagram`). A module that fails
//! stays a draft in the git-ignored `.deck-canvas/drafts/` folder of the project, its problems go
//! back to Claude, and the slide keeps what it showed before. `edit_drawing` with `draft: true`
//! picks the draft up again, so a fix is a small edit rather than a full redraw.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use canvas_engine::axum::Json;
use canvas_engine::axum::http::StatusCode;
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::docs::write_atomic;
use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::diagram::{self, Drawing};
use deck_model::layout::{Rows, Theme};
use deck_model::{Body, Element, Place};
use serde_json::{Value, json};

use crate::activity::Activity;
use crate::build::{change, slide_id};
use crate::live;
use crate::module::{DeckModule, KIND, MAX_MODULE, deck_path, path_schema, read_csv, read_module};
use crate::packs::Packs;

/// Held from reading a drawing module to saving it, so two changes to one never lose each other.
pub(crate) static MODULES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "draw",
            "Draw a diagram on a slide from a drawing module: a React component returning one `<svg viewBox>` whose children are parts, `<g id anchor>`, holding rect, ellipse, circle, line, polyline, polygon, path (M L H V C Q Z) and `<text id>` labels. Colors are `{tokens.accent}` and the other tokens; values are literals, `const` names, `rows[r][c]` of the `rows` CSV, and + - * /. The module is checked first: on a problem nothing changes on the slide, the draft is kept, and the problems come back by line. Creates the element when the slide has none with this id, in `zone` or `box`.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": { "description": "The slide's id, number or title.", "type": ["string", "integer"] },
                    "element": { "type": "string", "description": "The diagram element's id." },
                    "source": { "type": "string", "description": "The whole drawing module." },
                    "module": { "type": "string", "description": "The module's name, saved as `diagrams/<module>.jsx`. Defaults to the element's current module, or to `<slide>-<element>` for a new diagram." },
                    "rows": { "type": "string", "description": "A CSV file in the deck folder that the module reads as `rows`." },
                    "zone": { "type": "string" },
                    "box": { "type": "object", "description": "{x, y, w, h} in inches." }
                },
                "required": ["path", "slide", "element", "source"]
            }),
        ),
        ToolSpec::new(
            "edit_drawing",
            "Change a diagram without redrawing it: `labels` rewrites labels by id ([{id, text}], text may hold line breaks), and `edits` applies quoted code edits ([{old, new}], each `old` found exactly once). With `draft: true` the edits start from the draft a failed draw or edit left. The result is checked like `draw`.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": { "description": "The slide's id, number or title.", "type": ["string", "integer"] },
                    "element": { "type": "string" },
                    "labels": { "type": "array", "items": { "type": "object", "properties": { "id": { "type": "string" }, "text": { "type": "string" } }, "required": ["id", "text"] } },
                    "edits": { "type": "array", "items": { "type": "object", "properties": { "old": { "type": "string" }, "new": { "type": "string" } }, "required": ["old", "new"] } },
                    "draft": { "type": "boolean", "description": "Start from the draft a failed write left for this element." },
                    "module": { "type": "string" },
                    "rows": { "type": "string" },
                    "zone": { "type": "string", "description": "For a draft of a new diagram." },
                    "box": { "type": "object", "description": "For a draft of a new diagram: {x, y, w, h} in inches." }
                },
                "required": ["path", "slide", "element"]
            }),
        ),
    ]
}

/// Where the draft of a slide's diagram is kept: `.deck-canvas/drafts/<deck>/<slide>/<element>.jsx`.
fn draft_path(root: &Path, deck: &str, slide: &str, element: &str) -> PathBuf {
    root.join(".deck-canvas/drafts")
        .join(deck)
        .join(file_safe(slide))
        .join(format!("{}.jsx", file_safe(element)))
}

/// Where a text of a module is kept for undo: `.deck-canvas/drawings/<deck>/<rev>.jsx`. It goes by
/// what it says, so a diagram that gets a module of its own still has its earlier texts.
fn kept_path(root: &Path, deck: &str, rev: &str) -> PathBuf {
    root.join(".deck-canvas/drawings").join(deck).join(format!("{}.jsx", file_safe(rev)))
}

/// `POST /api/deck/drawing` with `{ deck, drawings: [{ slide, element, module, from, to }] }`: undo
/// or redo of a change to a drawing. Each module goes back to the text whose hash is `to`, if they
/// all still hold the text whose hash is `from`; otherwise none does. Answers with the module each
/// diagram draws from then, which is one of its own when another diagram draws from the same one.
pub(crate) async fn bring_back(
    engine: &Arc<Engine>,
    root: &Path,
    activity: &Activity,
    ask: &Value,
) -> Response {
    // Once the document has a diagram drawn from its own module, the page says so.
    if let Some(moved) = ask.get("moved").and_then(Value::as_array) {
        for d in moved {
            let said = |key: &str| d.get(key).and_then(Value::as_str).unwrap_or_default();
            activity.moved(ask, (said("slide"), said("element")), said("from"), said("to"));
        }
        return Json(json!({ "ok": true })).into_response();
    }
    let _held = MODULES.lock().await;
    match redraw(engine, root, ask).await {
        Ok(modules) => Json(json!({ "modules": modules })).into_response(),
        Err(e) => (StatusCode::CONFLICT, e.0).into_response(),
    }
}

pub(crate) async fn redraw(
    engine: &Arc<Engine>,
    root: &Path,
    ask: &Value,
) -> Result<Vec<String>, ToolError> {
    let deck = deck_path(&json!({ "path": ask.get("deck") }))?;
    let live = engine.docs.open(&doc_key(KIND, &deck)).await?;
    let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
    let (root, ask) = (root.to_path_buf(), ask.clone());
    let work = move || -> Result<Vec<String>, String> {
        let folder = root.join(&deck);
        let mut texts = Vec::new();
        for d in ask.get("drawings").and_then(Value::as_array).into_iter().flatten() {
            let said = |key: &str| d.get(key).and_then(Value::as_str).unwrap_or_default();
            let (slide, element, module) = (said("slide"), said("element"), said("module"));
            let file = diagram::module_path(module)?;
            if rev(&read_module(&folder, &file)?) != said("from") {
                return Err("the drawing changed since".into());
            }
            let kept = kept_path(&root, &deck, said("to"));
            let text = std::fs::read_to_string(kept)
                .map_err(|_| "the earlier drawing is not kept".to_string())?;
            let module = if shared(&files, module, slide, element) {
                own_module(&folder, slide, element)
            } else {
                module.to_string()
            };
            texts.push((module, text));
        }
        for (module, text) in &texts {
            publish(&root, &deck, &diagram::module_path(module)?, text)
                .map_err(|e| format!("it could not be saved: {e}"))?;
        }
        Ok(texts.into_iter().map(|(module, _)| module).collect())
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ToolError::new(e.to_string()))?
        .map_err(ToolError::new)
}

/// Whether another diagram than this one draws from a module, as a copy of its slide does.
fn shared(files: &live::DeckFiles, module: &str, slide: &str, element: &str) -> bool {
    files.slides.iter().any(|(id, s)| {
        s.all_elements().any(|e| {
            matches!(&e.body, Body::Diagram { module: m, .. } if m == module)
                && !(id == slide && e.id == element)
        })
    })
}

/// A module name for a diagram that no file has yet.
fn own_module(folder: &Path, slide: &str, element: &str) -> String {
    let base = default_module(slide, element);
    let free =
        |name: &String| diagram::module_path(name).is_ok_and(|file| !folder.join(file).exists());
    let kept: String = base.chars().take(56).collect();
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{kept}-{n}")))
        .find(free)
        .unwrap_or(base)
}

/// An id as a file name: letters, digits, `-` and `_` kept, anything else as `%xx`.
fn file_safe(id: &str) -> String {
    let mut out = String::new();
    for b in id.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    out
}

/// A module name for a new diagram: its slide and element ids, as a module name allows.
fn default_module(slide: &str, element: &str) -> String {
    let name: String = format!("{slide}-{element}")
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9' | '-' | '_') => c,
            _ => '-',
        })
        .take(64)
        .collect();
    name
}

/// A short hash of a module's text (FNV-1a), so open pages see that it changed.
pub(crate) fn rev(source: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in source.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", h & 0xffff_ffff)
}

/// Keep a draft, inside the project, in a runtime folder that keeps itself out of git.
fn keep_draft(root: &Path, file: &Path, source: &str) -> std::io::Result<()> {
    let state = root.join(".deck-canvas");
    std::fs::create_dir_all(&state)?;
    if !state.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(std::io::Error::other("the runtime folder is outside the project"));
    }
    let ignore = state.join(".gitignore");
    if !ignore.exists() {
        write_atomic(&ignore, b"*\n")?;
    }
    write_atomic(file, source.as_bytes())
}

/// Apply quoted code edits, each `old` found exactly once.
pub fn apply_edits(source: &str, edits: &[Value]) -> Result<String, String> {
    let mut out = source.to_string();
    for (i, edit) in edits.iter().enumerate() {
        let old = edit.get("old").and_then(Value::as_str).unwrap_or_default();
        let new = edit.get("new").and_then(Value::as_str).unwrap_or_default();
        if old.is_empty() {
            return Err(format!("edit {} has no `old` text", i + 1));
        }
        match out.matches(old).count() {
            1 => out = out.replacen(old, new, 1),
            0 => return Err(format!("edit {}: `old` is not in the module", i + 1)),
            n => {
                return Err(format!(
                    "edit {}: `old` is in the module {n} times; quote more of it",
                    i + 1
                ));
            }
        }
    }
    Ok(out)
}

/// What Claude needs to make the next change: the labels and the parts.
fn summary(drawing: &Drawing) -> Value {
    json!({
        "parts": diagram::anchors(drawing).iter().map(|(id, anchor)| json!({"id": id, "anchor": anchor})).collect::<Vec<_>>(),
        "labels": diagram::labels(drawing).iter().map(|l| json!({"id": l.id, "text": l.lines.join("\n")})).collect::<Vec<_>>(),
    })
}

/// Write a module into the deck folder and return what the file held before. The deck folder and
/// `diagrams/` are checked to be inside the project before anything is created.
fn publish(root: &Path, deck: &str, file: &str, source: &str) -> std::io::Result<Option<String>> {
    let real_root = root.canonicalize()?;
    let folder = root.join(deck).canonicalize()?;
    let outside = || std::io::Error::other("the folder is outside the project");
    if !folder.starts_with(&real_root) {
        return Err(outside());
    }
    let target = folder.join(file);
    let dir = target.parent().unwrap_or(&folder);
    match std::fs::create_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    if !dir.canonicalize()?.starts_with(&folder) {
        return Err(outside());
    }
    let before = match std::fs::read(&target) {
        Ok(bytes) => Some(
            crate::store::text_of(&bytes)
                .ok_or_else(|| std::io::Error::other("the file there is not UTF-8 text"))?,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    write_atomic(&target, source.as_bytes())?;
    // Both texts stay in the runtime folder, for undo; without them undo leaves the drawing alone.
    for text in before.iter().map(String::as_str).chain([source]) {
        let _ = keep_draft(root, &kept_path(root, deck, &rev(text)), text);
    }
    Ok(before)
}

/// Put back what `publish` replaced, when the slide could not take the change.
fn unpublish(root: &Path, deck: &str, file: &str, before: Option<String>) {
    let target = root.join(deck).join(file);
    let _ = match before {
        Some(text) => write_atomic(&target, text.as_bytes()),
        None => std::fs::remove_file(&target),
    };
}

/// `POST /api/deck/label` with `{ deck, slide, element, label, text, was }`: the person typed over a
/// label of a diagram. Its text in the drawing module is rewritten by id, if it still says `was`.
/// Answers with the `module` and `rev` the element had `before` and has `after`.
pub(crate) async fn label(
    engine: &Arc<Engine>,
    root: &Path,
    packs: &Packs,
    activity: &Activity,
    ask: &Value,
) -> Response {
    match relabel(engine, root, packs, ask).await {
        Ok(drawn) => {
            let said = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_string();
            let (from, to) = (said(&drawn["before"], "module"), said(&drawn["after"], "module"));
            activity.moved(ask, (&said(ask, "slide"), &said(ask, "element")), &from, &to);
            Json(drawn).into_response()
        }
        Err(e) => (StatusCode::CONFLICT, e.0).into_response(),
    }
}

async fn relabel(
    engine: &Arc<Engine>,
    root: &Path,
    packs: &Packs,
    ask: &Value,
) -> Result<Value, ToolError> {
    let path = deck_path(&json!({ "path": ask.get("deck") }))?;
    let said = |key: &str| arg_str(ask, key).map(str::to_string);
    let (slide, element, label) = (said("slide")?, said("element")?, said("label")?);
    let text_of = |key: &str| ask.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let (text, was) = (text_of("text"), text_of("was"));
    let live = engine.docs.open(&doc_key(KIND, &path)).await?;
    let _held = MODULES.lock().await;
    let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
    let theme = packs.of(&files.deck).pack.theme.clone();
    let drawn = files.slides.get(&slide).and_then(|s| s.element(&element)).map(|e| &e.body);
    let Some(Body::Diagram { module, rows, rev: old_rev }) = drawn else {
        return Err(ToolError::new("the diagram is no longer on its slide"));
    };
    let file = diagram::module_path(module).map_err(ToolError::new)?;
    // A copy of a slide draws from the same module until one of them changes; then it gets its own.
    let own = shared(&files, module, &slide, &element)
        .then(|| own_module(&root.join(&path), &slide, &element));
    let old = module.clone();
    let module = own.unwrap_or_else(|| old.clone());
    let target = diagram::module_path(&module).map_err(ToolError::new)?;
    let (root, rows) = (root.to_path_buf(), rows.clone());
    let drawn_from = |module: &str, rev: Option<&str>| match rev {
        Some(rev) => json!({ "module": module, "rev": rev }),
        None => json!({ "module": module }),
    };
    let before = drawn_from(&old, old_rev.as_deref());
    let (deck, home, kept_as) = (path.clone(), root.clone(), target.clone());
    let write = move || -> Result<(String, Option<String>), String> {
        let folder = root.join(&path);
        let source = read_module(&folder, &file)?;
        let rows = rows.map(|csv| read_csv(&folder, &csv)).transpose()?;
        let compile = |source: &str| {
            let first =
                |p: Vec<diagram::Problem>| p.first().map(ToString::to_string).unwrap_or_default();
            diagram::compile(source, &theme, rows.as_deref()).map_err(first)
        };
        let drawing = compile(&source)?;
        let labels = diagram::labels(&drawing);
        let now = labels.iter().find(|l| l.id == label).map(|l| l.lines.join("\n"));
        if now.as_ref() != Some(&was) {
            return Err("the label changed since".into());
        }
        if diagram::from_data(&source, &label) {
            return Err("it shows a cell of the diagram's data, so change it there".into());
        }
        let next = diagram::set_label(&source, &label, &text)?;
        if next.len() as u64 > MAX_MODULE {
            return Err("the text is too long for one diagram".into());
        }
        compile(&next)?;
        let replaced = publish(&root, &path, &target, &next)
            .map_err(|e| format!("it could not be saved: {e}"))?;
        Ok((rev(&next), replaced))
    };
    let (new_rev, replaced) = tokio::task::spawn_blocking(write)
        .await
        .map_err(|e| ToolError::new(e.to_string()))?
        .map_err(ToolError::new)?;
    // Pages draw it again, and an approved deck goes back to review.
    let after = drawn_from(&module, Some(&new_rev));
    let placed = change(&live, |txn, files| {
        if let Some(mut slide) = files.slides.get(&slide).cloned()
            && let Some(e) = slide.element_mut(&element)
            && let Body::Diagram { module: m, rev, .. } = &mut e.body
            && *m == old
        {
            *m = module;
            *rev = Some(new_rev);
            live::write_one_slide(txn, &slide);
            return Ok(());
        }
        Err(ToolError::new("the diagram changed meanwhile"))
    });
    if let Err(e) = placed {
        let undo = move || unpublish(&home, &deck, &kept_as, replaced);
        let _ = tokio::task::spawn_blocking(undo).await;
        return Err(e);
    }
    Ok(json!({ "before": before, "after": after }))
}

/// What a write of a diagram says about its element.
struct Target {
    element: String,
    module: Option<String>,
    rows: Option<String>,
    zone: Option<Value>,
    r#box: Option<Value>,
}

impl Target {
    fn from_args(args: &Value) -> Result<Self, ToolError> {
        Ok(Target {
            element: arg_str(args, "element")?.to_string(),
            module: arg_opt_str(args, "module").map(str::to_string),
            rows: arg_opt_str(args, "rows").map(str::to_string),
            zone: args.get("zone").cloned(),
            r#box: args.get("box").cloned(),
        })
    }
}

impl DeckModule {
    pub(crate) async fn draw_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        let _held = MODULES.lock().await;
        Some(match name {
            "draw" => {
                let source = match arg_str(args, "source") {
                    Ok(s) => s.to_string(),
                    Err(e) => return Some(Err(e)),
                };
                self.commit(engine, args, source).await
            }
            _ => self.edit_drawing(engine, args).await,
        })
    }

    async fn edit_drawing(
        &self,
        engine: &Arc<Engine>,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let element_id = arg_str(args, "element")?.to_string();
        let labels = args.get("labels").and_then(Value::as_array).cloned().unwrap_or_default();
        let edits = args.get("edits").and_then(Value::as_array).cloned().unwrap_or_default();
        if labels.is_empty() && edits.is_empty() {
            return Err(ToolError::new("Give `labels` or `edits` to change."));
        }
        let from_draft = args.get("draft").and_then(Value::as_bool).unwrap_or(false);
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let id = slide_id(&files, &path, args.get("slide"))?;
        let current = match files.slides[&id].element(&element_id).map(|e| &e.body) {
            Some(Body::Diagram { module, .. }) => Some(module.clone()),
            Some(other) => {
                return Err(ToolError::new(format!(
                    "`{element_id}` on slide `{id}` is a {}, not a diagram.",
                    other.kind()
                )));
            }
            None => None,
        };
        let (folder, name) = if from_draft {
            let draft = draft_path(self.root(), &path, &id, &element_id);
            let name = draft.file_name().map(|n| n.to_string_lossy().into_owned());
            (draft.parent().map(Path::to_path_buf).unwrap_or_default(), name.unwrap_or_default())
        } else {
            let Some(module) = current else {
                return Err(ToolError::new(format!(
                    "Slide `{id}` has no diagram `{element_id}`; draw it first."
                )));
            };
            (self.root().join(&path), diagram::module_path(&module).map_err(ToolError::new)?)
        };
        let source = tokio::task::spawn_blocking(move || read_module(&folder, &name))
            .await
            .map_err(|e| ToolError::new(e.to_string()))?
            .map_err(|e| {
                let what = if from_draft {
                    "There is no draft to edit"
                } else {
                    "The module could not be read"
                };
                ToolError::new(format!("{what}: {e}"))
            })?;
        let mut next = apply_edits(&source, &edits)
            .map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))?;
        for label in &labels {
            let lid = label.get("id").and_then(Value::as_str).unwrap_or_default();
            let text = label.get("text").and_then(Value::as_str).unwrap_or_default();
            next = diagram::set_label(&next, lid, text)
                .map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))?;
        }
        let mut pinned = args.clone();
        pinned["slide"] = json!(id);
        self.commit(engine, &pinned, next).await
    }

    /// Check a module, then publish it and place or update its element in one step. On a problem
    /// the draft is kept and the slide is left as it was.
    async fn commit(
        &self,
        engine: &Arc<Engine>,
        args: &Value,
        source: String,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let target = Target::from_args(args)?;
        // As it is read back, so that its `rev` stays the same.
        let source = source.replace("\r\n", "\n");
        if source.len() as u64 > MAX_MODULE {
            return Err(ToolError::new(
                "The drawing module is larger than 256 KB; draw less in one diagram.",
            ));
        }
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let id = slide_id(&files, &path, args.get("slide"))?;
        // A redraw keeps the element's module and rows unless the call names others.
        let (module, rows) = match files.slides[&id].element(&target.element).map(|e| &e.body) {
            Some(Body::Diagram { module, rows, .. }) => (
                target
                    .module
                    .clone()
                    // A diagram that only has its place so far.
                    .or_else(|| (!module.is_empty()).then(|| module.clone()))
                    .unwrap_or_else(|| default_module(&id, &target.element)),
                target.rows.clone().or_else(|| rows.clone()),
            ),
            Some(other) => {
                return Err(ToolError::new(format!(
                    "`{}` on slide `{id}` is a {}, not a diagram.",
                    target.element,
                    other.kind()
                )));
            }
            None => (
                target.module.clone().unwrap_or_else(|| default_module(&id, &target.element)),
                target.rows.clone(),
            ),
        };
        let file = diagram::module_path(&module).map_err(ToolError::new)?;
        // One module draws one diagram: another element's module is not overwritten.
        for (slide, s) in &files.slides {
            for e in s.all_elements() {
                if let Body::Diagram { module: m, .. } = &e.body
                    && *m == module
                    && !(*slide == id && e.id == target.element)
                {
                    return Err(ToolError::new(format!(
                        "The module `{module}` already draws `{}` on slide `{slide}`; give this diagram its own `module`.",
                        e.id
                    )));
                }
            }
        }
        let fresh = files.slides[&id].element(&target.element).is_none();
        let place = match (&target.zone, &target.r#box) {
            (Some(zone), None) => Some(json!({ "zone": zone })),
            (None, Some(b)) => Some(json!({ "box": b })),
            (None, None) if !fresh => None,
            _ => {
                return Err(ToolError::new(
                    "A new diagram needs a `zone` of the layout or a `box`, one of the two.",
                ));
            }
        };
        let drawing = self
            .check_module(
                &self.pack(&files).theme,
                &path,
                &id,
                &target.element,
                &source,
                rows.as_deref(),
            )
            .await?;

        let body =
            Body::Diagram { module: module.clone(), rows: rows.clone(), rev: Some(rev(&source)) };
        let new_element = {
            let mut value = json!({ "id": target.element, "type": "diagram", "module": module });
            if let Some(Value::Object(place)) = &place {
                for (k, v) in place {
                    value[k] = v.clone();
                }
            }
            if fresh {
                Some(serde_json::from_value::<Element>(value).map_err(|e| {
                    ToolError::new(format!("The diagram element is not valid: {e}"))
                })?)
            } else {
                None
            }
        };
        let place = match &place {
            Some(value) => Some(
                serde_json::from_value::<Place>(value.clone())
                    .map_err(|e| ToolError::new(format!("The place is not valid: {e}")))?,
            ),
            None => None,
        };
        let (root, deck, name, text) =
            (self.root().to_path_buf(), path.clone(), file.clone(), source.clone());
        let before = tokio::task::spawn_blocking(move || publish(&root, &deck, &name, &text))
            .await
            .map_err(|e| ToolError::new(e.to_string()))?
            .map_err(|e| ToolError::new(format!("`{file}` could not be written: {e}")))?;
        let element_id = target.element.clone();
        let placed = change(&live, |txn, files| {
            let id = slide_id(&files, &path, Some(&json!(id)))?;
            let mut slide = files.slides[&id].clone();
            match slide.element_mut(&element_id) {
                Some(e) if matches!(e.body, Body::Diagram { .. }) => {
                    e.body = body;
                    if let Some(place) = place {
                        e.place = place;
                    }
                }
                Some(e) => {
                    return Err(ToolError::new(format!(
                        "`{element_id}` on slide `{id}` became a {} meanwhile; nothing changed.",
                        e.body.kind()
                    )));
                }
                None => {
                    let Some(mut element) = new_element else {
                        return Err(ToolError::new(format!(
                            "`{element_id}` left slide `{id}` meanwhile; nothing changed."
                        )));
                    };
                    element.body = body;
                    slide.elements.push(element);
                }
            }
            live::write_one_slide(txn, &slide);
            Ok(id)
        });
        let id = match placed {
            Ok(id) => id,
            Err(e) => {
                let (root, deck, name) = (self.root().to_path_buf(), path.clone(), file.clone());
                let _ = tokio::task::spawn_blocking(move || unpublish(&root, &deck, &name, before))
                    .await;
                return Err(e);
            }
        };
        if let Some(before) = &before {
            crate::activity::drew_over(&id, &target.element, &module, &rev(before));
        }
        // The draft is done with; one that cannot be removed is only stale.
        let draft = draft_path(self.root(), &path, &id, &target.element);
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(draft)).await;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        Ok(with_drawing(self.written(&path, files, &id).await, &file, &drawing))
    }

    /// Check a module against the contract; on a problem keep it as a draft and say why.
    async fn check_module(
        &self,
        theme: &Theme,
        deck: &str,
        slide: &str,
        element: &str,
        source: &str,
        rows_file: Option<&str>,
    ) -> Result<Drawing, ToolError> {
        let rows: Option<Rows> = match rows_file {
            Some(csv) => {
                let (folder, name) = (self.root().join(deck), csv.to_string());
                Some(
                    tokio::task::spawn_blocking(move || read_csv(&folder, &name))
                        .await
                        .map_err(|e| ToolError::new(e.to_string()))?
                        .map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))?,
                )
            }
            None => None,
        };
        match diagram::compile(source, theme, rows.as_deref()) {
            Ok(drawing) => Ok(drawing),
            Err(problems) => {
                let draft = draft_path(self.root(), deck, slide, element);
                let (root, text) = (self.root().to_path_buf(), source.to_string());
                let kept = tokio::task::spawn_blocking(move || keep_draft(&root, &draft, &text))
                    .await
                    .map_err(|e| ToolError::new(e.to_string()))?;
                let list: Vec<String> = problems.iter().map(|p| format!("- {p}")).collect();
                let draft_note = match kept {
                    Ok(()) => "The draft is kept: fix it with `edit_drawing` and `draft: true` (with `zone` or `box` if the diagram is new), or draw again.".to_string(),
                    Err(e) => format!("The draft could not be kept: {e}."),
                };
                Err(ToolError::new(format!(
                    "The drawing module breaks the contract, so nothing changed on the slide:\n{}\n{draft_note}",
                    list.join("\n")
                )))
            }
        }
    }
}

/// The slide's outline after the write, with the module's file, parts and labels.
fn with_drawing(out: ToolOutput, file: &str, drawing: &Drawing) -> ToolOutput {
    match out.structured {
        Some(Value::Object(mut map)) => {
            map.insert("module".into(), json!(file));
            map.insert("drawing".into(), summary(drawing));
            ToolOutput::json(Value::Object(map))
        }
        _ => out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_need_one_match() {
        let s = "a b a c";
        assert_eq!(apply_edits(s, &[json!({"old":"b","new":"x"})]).unwrap(), "a x a c");
        assert!(apply_edits(s, &[json!({"old":"a","new":"x"})]).unwrap_err().contains("2 times"));
        assert!(apply_edits(s, &[json!({"old":"z","new":"x"})]).unwrap_err().contains("not in"));
        assert!(apply_edits(s, &[json!({"old":"","new":"x"})]).is_err());
    }
}
