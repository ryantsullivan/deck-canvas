//! How Claude's edits land, and the suggestion tools.
//!
//! The rule is doc-canvas's: Claude edits directly while it builds new slides, and once a slide has
//! content, or the deck is in review, its changes arrive as suggestions; a per-deck mode (`auto`,
//! `suggest`, `direct`) overrides that. A write tool takes `mode` and `reason`: a suggestion always
//! needs its one-line reason. Further edits to a slide that already has Claude's suggestion stack
//! onto it, each change keeping its own reason. `batch` names a deck-wide request, so its
//! suggestions are taken or left together.
//!
//! Accepting and rejecting is the person's act in the canvas; Claude does it with
//! `resolve_suggestion` only when the person asks in the session.

use std::collections::BTreeMap;
use std::sync::Arc;

use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::yrs::TransactionMut;
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::comments::{Author, now_rfc3339_millis};
use deck_model::model::{EditMode, ReviewState};
use deck_model::suggestions::{self, Proposal, Settled, Skipped, Suggestion};
use deck_model::{Body, Slide};
use serde_json::{Value, json};

use crate::build::change;
use crate::live::{self, DeckFiles};
use crate::module::{DeckModule, KIND, deck_path, path_schema, random};

/// What a write does: make a new slide, change one that exists, or change the deck's order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    New,
    Change,
    Order,
}

/// Where a write goes.
pub(crate) enum Route {
    Direct,
    Suggest { reason: String, batch: Option<String> },
}

impl Route {
    pub(crate) fn suggests(&self) -> bool {
        matches!(self, Route::Suggest { .. })
    }
}

/// A write tool's schema with the routing properties added.
pub(crate) fn with_route(mut schema: Value) -> Value {
    if let (Some(props), Value::Object(extra)) =
        (schema.get_mut("properties").and_then(Value::as_object_mut), route_schema())
    {
        props.extend(extra);
    }
    schema
}

/// A slide write tool's schema: routing, and `based_on`.
pub(crate) fn with_version(schema: Value) -> Value {
    let mut schema = with_route(schema);
    if let Some(props) = schema.get("properties").and_then(Value::as_object).cloned() {
        let mut props = props;
        props.insert(
            "based_on".into(),
            json!({ "type": "string", "description": "The slide's `version` from the read your change is based on. If the slide changed since, your change is mapped onto it, or refused when the person changed the same part." }),
        );
        schema["properties"] = Value::Object(props);
    }
    schema
}

/// The schema properties every write tool takes for routing.
fn route_schema() -> Value {
    json!({
        "mode": { "type": "string", "enum": ["direct", "suggest"], "description": "Leave out to follow the deck's rule: direct while building new slides, suggestions once a slide has content or the deck is in review." },
        "reason": { "type": "string", "description": "For a suggestion: one plain line saying why, shown with the change." },
        "batch": { "type": "string", "description": "A short name shared by the suggestions of one deck-wide request." }
    })
}

/// A slide with nothing on it yet but its title and placeholders.
pub(crate) fn is_empty(slide: &Slide) -> bool {
    slide.elements.iter().all(|e| e.is_title() || matches!(e.body, Body::Placeholder { .. }))
}

/// Whether a write arrives as a suggestion. `slide` is the slide it changes, when it changes one.
fn wants_suggestion(
    files: &DeckFiles,
    slide: Option<&Slide>,
    kind: Kind,
    args: &Value,
) -> Result<bool, ToolError> {
    let mode = files.deck.mode;
    let in_review = files.deck.review != ReviewState::Draft;
    match arg_opt_str(args, "mode") {
        Some("suggest") => Ok(true),
        Some("direct") => {
            if mode == EditMode::Suggest {
                return Err(ToolError::new(
                    "This deck is set to suggestions only. Make the change as a suggestion, or ask the person to switch the mode in the canvas.",
                ));
            }
            if in_review && mode != EditMode::Direct {
                return Err(ToolError::new(
                    "This deck is in review, so changes are suggestions. Leave out mode, or use mode \"suggest\".",
                ));
            }
            Ok(false)
        }
        Some(other) => Err(ToolError::new(format!("`mode` is direct or suggest, not `{other}`."))),
        None => Ok(match mode {
            EditMode::Direct => false,
            EditMode::Suggest => true,
            EditMode::Auto => {
                let fresh = match kind {
                    Kind::New | Kind::Order => true,
                    Kind::Change => slide.is_some_and(is_empty),
                };
                !fresh || in_review
            }
        }),
    }
}

/// Decide how a write lands. `slide` is the slide it changes, when it changes one; `blocked` is
/// why the deck's suggestions file cannot be saved, when it cannot.
pub(crate) fn route(
    files: &DeckFiles,
    slide: Option<&Slide>,
    kind: Kind,
    args: &Value,
    blocked: Option<&str>,
) -> Result<Route, ToolError> {
    if !wants_suggestion(files, slide, kind, args)? {
        return Ok(Route::Direct);
    }
    if let Some(why) = blocked {
        return Err(ToolError::new(format!(
            "Nothing changed: this change arrives as a suggestion, and {why}, so it cannot be saved. Fix the file first."
        )));
    }
    let reason = arg_opt_str(args, "reason").map(str::trim).unwrap_or("");
    if reason.is_empty() {
        return Err(ToolError::new(
            "This change arrives as a suggestion, which needs a `reason`: one plain line shown with it.",
        ));
    }
    let batch = arg_opt_str(args, "batch").map(str::trim).filter(|b| !b.is_empty());
    Ok(Route::Suggest { reason: reason.to_string(), batch: batch.map(str::to_string) })
}

/// The `mode` of the tools whose change cannot be a suggestion, which `direct_only` reads.
pub(crate) fn direct_mode_schema() -> Value {
    json!({ "type": "string", "enum": ["direct", "suggest"], "description": "This change cannot be a suggestion: it is refused while the deck takes suggestions. Give `direct` only when the person asked for it to be made at once." })
}

/// Refuse a deck-wide write that has no suggestion form while the deck takes suggestions, and say
/// what to do instead.
pub(crate) fn direct_only(
    files: &DeckFiles,
    args: &Value,
    what: &str,
    instead: &str,
) -> Result<(), ToolError> {
    if wants_suggestion(files, None, Kind::Order, args)? {
        return Err(ToolError::new(format!(
            "Nothing changed: {what} cannot be a suggestion, and this deck takes suggestions now. {instead}"
        )));
    }
    Ok(())
}

/// The slide a write names: a slide of the deck, or a slide Claude has suggested adding, named by
/// its id. The flag says it is only a suggestion so far.
pub(crate) fn target(
    files: &DeckFiles,
    path: &str,
    given: Option<&Value>,
) -> Result<(String, bool), ToolError> {
    if let Some(Value::String(id)) = given
        && !files.slides.contains_key(id)
        && pending(files, id).is_some_and(|s| before(s).is_none())
    {
        return Ok((id.clone(), true));
    }
    Ok((crate::build::slide_id(files, path, given)?, false))
}

/// The schema property of the tools that can read a slide as Claude's open suggestion has it.
pub(crate) fn suggested_schema() -> Value {
    json!({ "type": "boolean", "description": "true reads the slide with your open suggestion on it, as it will be once accepted, instead of as it is now." })
}

/// The slide a read names: as it is, or, with `suggested`, as Claude's open suggestion has it. A
/// slide that is only a suggestion so far always reads as the suggestion. The flag says which.
pub(crate) fn as_read(
    files: &DeckFiles,
    path: &str,
    args: &Value,
) -> Result<(String, Slide, bool), ToolError> {
    let (id, only) = target(files, path, args.get("slide"))?;
    if !only && args.get("suggested") != Some(&Value::Bool(true)) {
        return Ok((id.clone(), files.slides[&id].clone(), false));
    }
    match pending(files, &id).and_then(|s| on_live(files, s)) {
        Some(slide) => Ok((id, slide, true)),
        None => Err(ToolError::new(format!(
            "You have no open suggestion for what is on slide `{id}`; leave out `suggested` to read it as it is."
        ))),
    }
}

/// The slide as it will be once the suggestion is accepted, when it proposes one. What the person
/// changed since stays: accepting brings in only the suggested changes, and not those the deck has
/// moved past.
fn on_live(files: &DeckFiles, s: &Suggestion) -> Option<Slide> {
    let after = proposed(s)?;
    let Some(live) = files.slides.get(&after.id) else {
        // A change to a slide the person has since deleted leaves nothing to read.
        return before(s).is_none().then(|| after.clone());
    };
    let stale = suggestions::stale(s, &files.deck, &files.slides);
    let mut slide = live.clone();
    for change in suggestions::changes(s) {
        if !stale.iter().any(|(key, _)| *key == change.key) {
            suggestions::copy_key(&mut slide, &change.key, after);
        }
    }
    Some(slide)
}

/// How a slide write landed.
pub(crate) enum Landed {
    Direct,
    Suggested(Box<Suggestion>),
}

/// Write `slide` directly or as a suggestion. A new slide goes in the order at `at`.
pub(crate) fn land_slide(
    txn: &mut TransactionMut,
    files: &mut DeckFiles,
    slide: Slide,
    at: Option<usize>,
    route: &Route,
) -> Result<Landed, ToolError> {
    match route {
        Route::Direct => {
            if !files.slides.contains_key(&slide.id) {
                if pending(files, &slide.id).is_some() {
                    return Err(ToolError::new(format!(
                        "Slide `{}` is still a suggestion, so it changes only as one. Leave out mode, or use mode \"suggest\".",
                        slide.id
                    )));
                }
                let i = at.unwrap_or(files.deck.slides.len()).min(files.deck.slides.len());
                files.deck.slides.insert(i, slide.id.clone());
                // Slides still suggested after it move along.
                for s in files.suggestions.values_mut() {
                    if let Proposal::Slide { before: None, at: Some(at), .. } = &mut s.proposal
                        && *at > i
                    {
                        *at += 1;
                        live::write_suggestion(txn, s);
                    }
                }
                live::write_deck(txn, &files.deck);
            }
            live::write_one_slide(txn, &slide);
            Ok(Landed::Direct)
        }
        Route::Suggest { .. } => {
            let id = slide.id.clone();
            Ok(Landed::Suggested(Box::new(propose_slide(txn, files, &id, Some(slide), at, route)?)))
        }
    }
}

/// Land one change to many slides one way: if any slide it reaches takes suggestions, every slide
/// does, in one batch, so the person takes or leaves the whole of it. `make` changes the slides, each
/// as it is now or as Claude's pending proposal has it, and names those it changed. Answers with the
/// slides written and the suggestions made.
pub(crate) fn land_batch(
    txn: &mut TransactionMut,
    files: &mut DeckFiles,
    reach: &[String],
    args: &Value,
    blocked: Option<&str>,
    make: impl FnOnce(&mut BTreeMap<String, Slide>) -> Result<Vec<String>, ToolError>,
) -> Result<(Vec<String>, Vec<Suggestion>), ToolError> {
    let mut way = Route::Direct;
    for id in reach {
        let r = route(files, files.slides.get(id), Kind::Change, args, blocked)?;
        if r.suggests() {
            way = r;
            break;
        }
    }
    let mut bases: BTreeMap<String, Slide> =
        reach.iter().filter_map(|id| Some((id.clone(), base_slide(files, id, &way)?))).collect();
    let changed = make(&mut bases)?;
    // Everything that could refuse is checked before the first write.
    if let Route::Suggest { batch, .. } = &way {
        for id in &changed {
            if let Some(p) = pending(files, id)
                && p.batch != *batch
            {
                let n = files.deck.slides.iter().position(|o| o == id).map_or(0, |n| n + 1);
                return Err(ToolError::new(format!(
                    "Nothing changed: slide {n} already has your suggestion {}, and this change is batch `{}`. Resolve that suggestion first, or give its batch.",
                    p.batch
                        .as_ref()
                        .map_or("with no batch".to_string(), |b| format!("in batch `{b}`")),
                    batch.as_deref().unwrap_or_default()
                )));
            }
        }
    }
    let (mut written, mut suggested) = (Vec::new(), Vec::new());
    for (id, slide) in bases.into_iter().filter(|(id, _)| changed.contains(id)) {
        match land_slide(txn, files, slide, None, &way)? {
            Landed::Direct => written.push(id),
            Landed::Suggested(s) => suggested.push(*s),
        }
    }
    Ok((written, suggested))
}

/// What a tool says of a change to many slides.
pub(crate) fn batch_report(
    path: &str,
    files: &DeckFiles,
    written: &[String],
    suggested: &[Suggestion],
) -> Value {
    let stands = |s: &&Suggestion| files.suggestions.contains_key(&s.id);
    let mut out = json!({ "deck": path, "written": written });
    let open: Vec<Value> = suggested.iter().filter(stands).map(|s| describe(s, files)).collect();
    if !open.is_empty() {
        out["suggestions"] = json!(open);
    }
    let withdrawn: Vec<&str> =
        suggested.iter().filter(|s| !stands(s)).map(|s| s.id.as_str()).collect();
    if !withdrawn.is_empty() {
        out["withdrawn"] = json!(withdrawn);
    }
    out
}

/// Claude's open suggestion on a slide, if there is one.
pub(crate) fn pending<'a>(files: &'a DeckFiles, slide: &str) -> Option<&'a Suggestion> {
    files
        .suggestions
        .values()
        .find(|s| s.author.is_claude() && suggestions::slide_of(s) == Some(slide))
}

/// Whether any open suggestion adds a slide with this id, so a new slide must not take it.
pub(crate) fn pending_any(files: &DeckFiles, id: &str) -> bool {
    files.suggestions.values().any(|s| suggestions::slide_of(s) == Some(id))
}

/// The slide a suggestion proposes, when it proposes one.
pub(crate) fn proposed(s: &Suggestion) -> Option<&Slide> {
    match &s.proposal {
        Proposal::Slide { after, .. } => after.as_ref(),
        Proposal::Order { .. } => None,
    }
}

/// The slide a suggestion was made against: none when it adds the slide.
fn before(s: &Suggestion) -> Option<&Slide> {
    match &s.proposal {
        Proposal::Slide { before, .. } => before.as_ref(),
        Proposal::Order { .. } => None,
    }
}

/// The slide Claude's pending suggestion was made against, when a write goes onto that suggestion.
pub(crate) fn made_on<'a>(files: &'a DeckFiles, id: &str, route: &Route) -> Option<&'a Slide> {
    if route.suggests() { pending(files, id).and_then(before) } else { None }
}

/// The slide a suggested edit starts from: the slide with Claude's pending suggestion on it, as
/// `as_read` gives it, else the slide. A slide that is only a suggestion so far always starts from
/// its proposal.
pub(crate) fn base_slide(files: &DeckFiles, id: &str, route: &Route) -> Option<Slide> {
    if (route.suggests() || !files.slides.contains_key(id))
        && let Some(slide) = pending(files, id).and_then(|s| on_live(files, s))
    {
        return Some(slide);
    }
    files.slides.get(id).cloned()
}

/// Propose a slide as `after` (none to remove it), stacking onto Claude's pending suggestion for
/// the slide. The suggestion is then made against the slide as it is now, so what the person changed
/// since stays theirs, and a change the deck has moved past is dropped unless `after` makes it
/// again. `at` places an added slide in the order.
pub(crate) fn propose_slide(
    txn: &mut TransactionMut,
    files: &DeckFiles,
    slide: &str,
    after: Option<Slide>,
    at: Option<usize>,
    route: &Route,
) -> Result<Suggestion, ToolError> {
    let Route::Suggest { reason, batch } = route else {
        return Err(ToolError::new("not a suggestion"));
    };
    let s = match pending(files, slide).cloned() {
        Some(mut s) => {
            match (&s.batch, batch) {
                (Some(old), Some(new)) if old != new => {
                    return Err(ToolError::new(format!(
                        "Nothing changed: your suggestion on slide `{slide}` is in batch `{old}`, and a slide holds one suggestion of yours. Use batch `{old}`, or leave out `batch`."
                    )));
                }
                (None, Some(new)) => s.batch = Some(new.clone()),
                _ => {}
            }
            // A pending removal proposes no slide, so what it becomes is a change to the slide.
            let was = on_live(files, &s).or_else(|| files.slides.get(slide).cloned());
            if let Proposal::Slide { before, after: old, reasons, .. } = &mut s.proposal {
                let changed = match (was.as_ref(), after.as_ref()) {
                    (Some(o), Some(a)) => suggestions::keys(o, a),
                    _ => vec!["slide".to_string()],
                };
                for key in changed {
                    reasons.insert(key, reason.clone());
                }
                *old = after;
                if before.is_some()
                    && let Some(live) = files.slides.get(slide)
                {
                    *before = Some(live.clone());
                }
            }
            let kept: Vec<String> = suggestions::changes(&s).into_iter().map(|c| c.key).collect();
            if let Proposal::Slide { reasons, .. } = &mut s.proposal {
                reasons.retain(|key, _| kept.contains(key));
            }
            s
        }
        None => Suggestion {
            id: new_suggestion_id(files),
            author: Author::claude(),
            created_at: now_rfc3339_millis(),
            reason: reason.clone(),
            batch: batch.clone(),
            proposal: Proposal::Slide {
                slide: slide.to_string(),
                before: files.slides.get(slide).cloned(),
                after,
                at,
                reasons: BTreeMap::new(),
            },
        },
    };
    suggestions::check(&s).map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))?;
    if suggestions::changes(&s).is_empty() {
        // An edit that brings the slide back to what it is withdraws the suggestion.
        live::remove_suggestion(txn, &s.id);
    } else {
        live::write_suggestion(txn, &s);
    }
    Ok(s)
}

/// Propose a new order of the slides.
pub(crate) fn propose_order(
    txn: &mut TransactionMut,
    files: &DeckFiles,
    order: Vec<String>,
    route: &Route,
) -> Result<Suggestion, ToolError> {
    let Route::Suggest { reason, batch } = route else {
        return Err(ToolError::new("not a suggestion"));
    };
    let s = Suggestion {
        id: new_suggestion_id(files),
        author: Author::claude(),
        created_at: now_rfc3339_millis(),
        reason: reason.clone(),
        batch: batch.clone(),
        proposal: Proposal::Order { before: files.deck.slides.clone(), after: order },
    };
    suggestions::check(&s).map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))?;
    if suggestions::changes(&s).is_empty() {
        return Err(ToolError::new("Nothing changed: the slides are already in that order."));
    }
    live::write_suggestion(txn, &s);
    Ok(s)
}

fn new_suggestion_id(files: &DeckFiles) -> String {
    deck_model::new_id(
        "g",
        &|id| files.suggestions.contains_key(id) || files.stray_suggestions.contains_key(id),
        random,
    )
}

/// What a suggestion proposes, for Claude and the canvas: its changes, each with its reason and,
/// when the deck moved on since, why it can no longer go in.
pub(crate) fn describe(s: &Suggestion, files: &DeckFiles) -> Value {
    let stale: BTreeMap<String, String> =
        suggestions::stale(s, &files.deck, &files.slides).into_iter().collect();
    let changes: Vec<Value> = suggestions::changes(s)
        .into_iter()
        .map(|c| {
            let mut v = json!({ "key": c.key, "what": c.what, "reason": c.reason });
            if let Some(why) = stale.get(&c.key) {
                v["stale"] = json!(why);
            }
            v
        })
        .collect();
    let mut out =
        json!({ "id": s.id, "reason": s.reason, "author": s.author.name, "changes": changes });
    if let Some(slide) = suggestions::slide_of(s) {
        out["slide"] = json!(slide);
        if let Some(n) = files.deck.slides.iter().position(|id| id == slide) {
            out["n"] = json!(n + 1);
        }
    }
    if let Some(batch) = &s.batch {
        out["batch"] = json!(batch);
    }
    out
}

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "list_suggestions",
            "The open suggestions on a deck, oldest first: each with its slide, its reason, its batch, and its changes (key, what, reason), and why a change can no longer go in when the deck moved on since.",
            json!({ "type": "object", "properties": { "path": path_schema() }, "required": ["path"] }),
        )
        .read_only(),
        ToolSpec::new(
            "resolve_suggestion",
            "Accept or reject suggestions: one by `id`, or every suggestion of a `batch`; `key` takes or leaves one change of it. Only when the person asks in this session; they normally do this in the canvas.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "action": { "type": "string", "enum": ["accept", "reject"] },
                    "id": { "type": "string" },
                    "batch": { "type": "string" },
                    "key": { "type": "string", "description": "One change, such as `element:e-chart` or `layout`." }
                },
                "required": ["path", "action"]
            }),
        ),
        ToolSpec::new(
            "set_mode",
            "Switch how your edits land in this deck: auto (direct while building new slides, suggestions once a slide has content or the deck is in review), suggest (always suggestions) or direct. Only when the person asks you to in this session; they normally set it in the canvas.",
            json!({
                "type": "object",
                "properties": { "path": path_schema(), "mode": { "type": "string", "enum": ["auto", "suggest", "direct"] } },
                "required": ["path", "mode"]
            }),
        ),
    ]
}

impl DeckModule {
    pub(crate) async fn suggest_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        Some(self.suggest_tool(engine, name, args).await)
    }

    async fn suggest_tool(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let snapshot = || live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0));
        match name {
            "list_suggestions" => {
                let files = snapshot()?;
                let mut list: Vec<&Suggestion> = files.suggestions.values().collect();
                list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
                let mut out = json!({
                    "deck": path,
                    "mode": files.deck.mode,
                    "suggestions": list.iter().map(|s| describe(s, &files)).collect::<Vec<_>>(),
                });
                if let Some(why) = self.store().suggestions_problem(&path) {
                    out["problems"] = json!([why]);
                }
                Ok(ToolOutput::json(out))
            }
            "set_mode" => {
                let mode: EditMode = serde_json::from_value(json!(arg_str(args, "mode")?))
                    .map_err(|_| ToolError::new("`mode` is auto, suggest or direct."))?;
                change(&live, |txn, mut files| {
                    files.deck.mode = mode;
                    live::write_deck(txn, &files.deck);
                    Ok(())
                })?;
                Ok(ToolOutput::json(json!({ "deck": path, "mode": mode })))
            }
            _ => {
                if let Some(why) = self.store().suggestions_problem(&path) {
                    return Err(ToolError::new(format!(
                        "Nothing changed: {why}, so the suggestions cannot be saved."
                    )));
                }
                let accept = match arg_str(args, "action")? {
                    "accept" => true,
                    "reject" => false,
                    other => {
                        return Err(ToolError::new(format!(
                            "`action` is accept or reject, not `{other}`."
                        )));
                    }
                };
                let key = arg_opt_str(args, "key");
                let result = change(&live, |txn, files| resolve(txn, &files, args, accept, key))?;
                let files = snapshot()?;
                Ok(ToolOutput::json(json!({
                    "deck": path,
                    "done": result.done,
                    "skipped": result.skipped,
                    "open": files.suggestions.values().map(|s| describe(s, &files)).collect::<Vec<_>>(),
                })))
            }
        }
    }
}

struct Resolved {
    done: Vec<Settled>,
    skipped: Vec<Skipped>,
}

/// Accept or reject the suggestions `args` names, writing the slides, order and suggestions that
/// change. With no `key`, every change that can go in does, and the rest are reported.
fn resolve(
    txn: &mut TransactionMut,
    files: &DeckFiles,
    args: &Value,
    accept: bool,
    key: Option<&str>,
) -> Result<Resolved, ToolError> {
    let targets: Vec<Suggestion> = match (arg_opt_str(args, "id"), arg_opt_str(args, "batch")) {
        (Some(id), None) => vec![files.suggestions.get(id).cloned().ok_or_else(|| {
            ToolError::new(format!(
                "There is no open suggestion `{id}`; list_suggestions lists them."
            ))
        })?],
        (None, Some(batch)) => {
            let list: Vec<Suggestion> = files
                .suggestions
                .values()
                .filter(|s| s.batch.as_deref() == Some(batch))
                .cloned()
                .collect();
            if list.is_empty() {
                return Err(ToolError::new(format!("No open suggestion is in batch `{batch}`.")));
            }
            list
        }
        _ => return Err(ToolError::new("Give `id` or `batch`, one of the two.")),
    };
    if key.is_some() && targets.len() > 1 {
        return Err(ToolError::new("`key` names one change of one suggestion; give its `id`."));
    }
    let others = files
        .suggestions
        .values()
        .filter(|s| !targets.iter().any(|t| t.id == s.id))
        .cloned()
        .collect();
    let out = suggestions::resolve(targets, others, key, accept, &files.deck, &files.slides);
    if let (Some(_), Some(skipped)) = (key, out.skipped.first()) {
        return Err(ToolError::new(format!("Nothing changed: {}.", skipped.why)));
    }
    for s in &out.suggestions {
        if suggestions::changes(s).is_empty() {
            live::remove_suggestion(txn, &s.id);
        } else {
            live::write_suggestion(txn, s);
        }
    }
    let (deck, slides) = (out.deck, out.slides);
    for (id, slide) in &slides {
        if files.slides.get(id) != Some(slide) {
            live::write_one_slide(txn, slide);
        }
    }
    for id in files.slides.keys().filter(|id| !slides.contains_key(*id)) {
        live::remove_slide(txn, id);
    }
    if deck != files.deck {
        live::write_deck(txn, &deck);
    }
    Ok(Resolved { done: out.done, skipped: out.skipped })
}
