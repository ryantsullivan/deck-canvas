//! What Claude is doing in a deck, for the people who have it open.
//!
//! While a tool runs, and for a few seconds after, the engine's own awareness state names the slide
//! and the elements Claude works on, with one status line; every page shows it. Each tool call that
//! changes the deck is also one step to take back: the JSON strings it replaced and wrote are kept
//! here, in memory, and the `claude` map of the live document says how many there are. The page
//! takes a step from `POST /api/deck/undo-claude` and writes the old values as an edit of the
//! person's, so what changed since is left alone and their own undo brings Claude's change back. The
//! step leaves the list once the page has done so.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use canvas_engine::axum::Json;
use canvas_engine::axum::http::StatusCode;
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::docs::LiveDoc;
use canvas_engine::yrs::{Map, Transact, WriteTxn};
use canvas_engine::{Engine, ToolError, ToolOutput, doc_key};
use deck_model::ai::AI;
use serde::Serialize;
use serde_json::{Value, json};

use crate::build::slide_id;
use crate::live::{self, Raw};
use crate::module::{DeckModule, KIND, deck_path};

/// How many of Claude's changes can be taken back.
const STEPS: usize = 50;

/// How long Claude is still shown at work after a tool answered: it reads the answer and goes on.
const LINGERS: Duration = Duration::from_secs(8);

/// One value of the live document that a tool call changed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub(crate) map: &'static str,
    pub(crate) key: String,
    pub(crate) before: Option<String>,
    pub(crate) after: Option<String>,
}

struct Step {
    n: u64,
    /// The tool that made it.
    tool: String,
    changes: Vec<Change>,
}

impl Step {
    /// Whether it changed the deck itself. A step that only suggests is for Claude to take back: the
    /// person answers a suggestion where it is shown.
    fn changed_deck(&self) -> bool {
        self.changes.iter().any(|c| c.map != "suggestions")
    }
}

#[derive(Default)]
pub struct Activity {
    steps: Mutex<HashMap<String, VecDeque<Step>>>,
    there: Mutex<HashMap<String, There>>,
}

impl Activity {
    /// Claude's last change in a deck that can still be taken back: its number, the tool that made it
    /// and what it changed.
    pub(crate) fn last(&self, key: &str) -> Option<(u64, String, Vec<Change>)> {
        let steps = self.steps.lock().unwrap();
        let step = steps.get(key)?.back()?;
        Some((step.n, step.tool.clone(), step.changes.clone()))
    }

    /// The step is taken back, or cannot be.
    pub(crate) fn drop_step(&self, live: &LiveDoc, n: u64) {
        if let Some(steps) = self.steps.lock().unwrap().get_mut(&live.key) {
            steps.retain(|s| s.n != n);
            tell(live, steps);
        }
    }

    /// A diagram got a drawing module of its own, as a copy of its slide draws from the old one:
    /// Claude's earlier steps on it are about the new one from now on.
    pub(crate) fn moved(&self, ask: &Value, at: (&str, &str), from: &str, to: &str) {
        let Ok(path) = deck_path(&json!({ "path": ask.get("deck") })) else { return };
        if from == to {
            return;
        }
        let mut steps = self.steps.lock().unwrap();
        let steps = steps.get_mut(&doc_key(KIND, &path)).into_iter().flatten();
        for c in steps.flat_map(|s| &mut s.changes).filter(|c| on_slide(c, at.0)) {
            for side in [&mut c.before, &mut c.after] {
                set_drawing(side, at.1, from, "module", to);
            }
        }
    }
}

/// Whether a change is to an element of this slide.
fn on_slide(c: &Change, slide: &str) -> bool {
    c.map == "elements" && c.key.split_once('/').is_some_and(|(s, _)| s == slide)
}

/// Set a field of the diagram `id` drawn from `module`, in the JSON of an element or a group.
fn set_drawing(text: &mut Option<String>, id: &str, module: &str, key: &str, value: &str) {
    fn set(v: &mut Value, id: &str, module: &str, key: &str, value: &str) {
        let is = |e: &serde_json::Map<String, Value>, key: &str, value: &str| {
            e.get(key).and_then(Value::as_str) == Some(value)
        };
        match v {
            Value::Object(e) if is(e, "id", id) => {
                if is(e, "module", module) {
                    e.insert(key.into(), json!(value));
                }
            }
            Value::Object(e) => {
                e.get_mut("children").into_iter().for_each(|c| set(c, id, module, key, value));
            }
            Value::Array(list) => list.iter_mut().for_each(|c| set(c, id, module, key, value)),
            _ => {}
        }
    }
    if let Some(mut v) = text.as_deref().and_then(|t| serde_json::from_str(t).ok()) {
        set(&mut v, id, module, key, value);
        *text = Some(v.to_string());
    }
}

tokio::task_local! {
    /// What the tool call that is running has changed so far.
    static CHANGES: RefCell<Vec<Change>>;
}

/// Keep what one transaction changed for the tool call it is part of. Outside a tool call, such as
/// for a label the person typed over, nothing is kept.
pub(crate) fn record(before: Raw, mut after: Raw) {
    let _ = CHANGES.try_with(|list| {
        let mut list = list.borrow_mut();
        let mut keep = |(map, key): (&'static str, String), before, after| {
            if before == after {
                return;
            }
            match list.iter_mut().find(|c| c.map == map && c.key == key) {
                Some(earlier) => earlier.after = after,
                None => list.push(Change { map, key, before, after }),
            }
        };
        for (at, was) in before {
            let now = after.remove(&at);
            keep(at, Some(was), now);
        }
        for (at, now) in after {
            keep(at, None, Some(now));
        }
    });
}

/// Say which text of its drawing module a diagram showed before this call changed that text, so
/// that taking the change back brings it back too.
pub(crate) fn drew_over(slide: &str, element: &str, module: &str, rev: &str) {
    let _ = CHANGES.try_with(|list| {
        for c in list.borrow_mut().iter_mut().filter(|c| on_slide(c, slide)) {
            set_drawing(&mut c.before, element, module, "rev", rev);
        }
    });
}

/// What Claude does with a tool, as the status line says it; `{}` is the slide. `None` for the
/// tools that do not work on what the deck shows.
fn doing(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "read_deck" => "Reading the deck",
        "read_slide" => "Reading {}",
        "look" => "Looking at {}",
        "set_storyline" => "Writing the storyline",
        "reorder_slides" => "Reordering the slides",
        "duplicate_slide" => "Copying {}",
        "skip_slide" => "Setting which slides show",
        "build_slide" => "Building {}",
        "edit_slide" => "Editing {}",
        "read_pack" => "Reading the brand pack",
        "set_pack" => "Changing the brand pack",
        "set_notes" => "Writing notes for {}",
        "add_tweak" | "remove_tweak" => "Making a tweak",
        "set_tweak" => "Moving a tweak",
        "get_feedback" => "Reading the comments",
        "reply" | "resolve" => "Answering a comment",
        "check" => "Checking the deck",
        "export" => "Exporting the deck",
        "set_data" => "Updating the numbers on {}",
        "arrange" => "Arranging {}",
        "restyle" => "Changing styles",
        "undo_change" => "Taking back a change",
        "draw" | "edit_drawing" => "Drawing on {}",
        _ => return None,
    })
}

/// The slides a call worked on, and the top-level elements it wrote on the first of them.
#[derive(Debug, Default, PartialEq)]
struct Worked {
    changed: Vec<String>,
    /// Slides it only suggested a change to.
    suggested: Vec<String>,
    elements: Vec<String>,
}

fn worked_on(changes: &[Change]) -> Worked {
    let mut out = Worked::default();
    for c in changes {
        let on = c.key.split('/').next().unwrap_or_default().to_string();
        let (list, slide) = match c.map {
            "slides" | "elements" | "notes" => (&mut out.changed, Some(on)),
            "suggestions" => {
                let s = c.after.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok());
                let slide = s.and_then(|s| s.get("slide")?.as_str().map(str::to_string));
                (&mut out.suggested, slide)
            }
            _ => continue,
        };
        if let Some(slide) = slide.filter(|s| !list.contains(s)) {
            list.push(slide);
        }
    }
    if let Some(first) = out.changed.first() {
        let written = changes.iter().filter(|c| c.map == "elements" && c.after.is_some());
        let on_first = written.filter_map(|c| c.key.split_once('/')).filter(|(s, _)| s == first);
        out.elements = on_first.map(|(_, e)| e.to_string()).collect();
    }
    out
}

/// Whether a change is only to how Claude's edits land, which is not work to take back.
fn only_mode(c: &Change) -> bool {
    let rest = |t: &Option<String>| {
        let mut v: Value = serde_json::from_str(t.as_deref()?).ok()?;
        v.as_object_mut()?.remove("mode");
        Some(v)
    };
    c.map == "deck" && c.before.is_some() && rest(&c.before) == rest(&c.after)
}

/// Claude in one deck: the calls running there now, and the state its pages show.
#[derive(Default)]
struct There {
    running: usize,
    /// The calls begun and ended there so far.
    calls: u64,
    ended: u64,
    state: Value,
}

/// One call running in a deck. It ends when dropped, also when the call was given up.
struct Running {
    activity: Arc<Activity>,
    live: Arc<LiveDoc>,
    n: u64,
}

impl Running {
    fn start(activity: Arc<Activity>, live: Arc<LiveDoc>) -> Self {
        let n = {
            let mut there = activity.there.lock().unwrap();
            let there = there.entry(live.key.clone()).or_default();
            there.running += 1;
            there.calls += 1;
            there.calls
        };
        Self { activity, live, n }
    }

    /// Change what the pages show of Claude in this deck.
    fn show(&self, change: impl FnOnce(&mut Value)) {
        let mut there = self.activity.there.lock().unwrap();
        let there = there.entry(self.live.key.clone()).or_default();
        change(&mut there.state);
        present(&self.live, there.state.clone());
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let (activity, live) = (self.activity.clone(), self.live.clone());
        let mut ended = 0;
        if let Some(there) = activity.there.lock().unwrap().get_mut(&live.key) {
            there.running -= 1;
            there.ended += 1;
            ended = there.ended;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        runtime.spawn(async move {
            tokio::time::sleep(LINGERS).await;
            let mut there = activity.there.lock().unwrap();
            let Some(there) = there.get_mut(&live.key) else { return };
            // A call still running keeps it, and so does one that ended since.
            if there.running == 0 && there.ended == ended {
                there.state = Value::Null;
                present(&live, json!({}));
            }
        });
    }
}

impl DeckModule {
    /// Run a tool call with Claude shown at work in its deck, and keep what it changed as one step.
    pub(crate) async fn shown(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
        call: impl Future<Output = Result<ToolOutput, ToolError>>,
    ) -> Result<ToolOutput, ToolError> {
        let live = match deck_path(args) {
            Ok(path) => engine.docs.open(&doc_key(KIND, &path)).await.ok(),
            Err(_) => None,
        };
        let Some(live) = live else { return call.await };
        // A wait for requests is not work, and it can last.
        if name == "await_requests" {
            return call.await;
        }
        let running = Running::start(self.activity.clone(), live.clone());
        if let Some(status) = doing(name) {
            let files = live::snapshot(live.doc()).ok();
            let slide = files
                .as_ref()
                .and_then(|f| args.get("slide").and_then(|s| slide_id(f, &live.key, Some(s)).ok()));
            let n = files
                .zip(slide.as_ref())
                .and_then(|(f, id)| f.deck.slides.iter().position(|s| s == id));
            let at = n.map_or("a slide".to_string(), |n| format!("slide {}", n + 1));
            let element = args.get("element").and_then(Value::as_str);
            running.show(|state| {
                *state = json!({
                    "status": status.replace("{}", &at),
                    "slide": slide,
                    "elements": element.into_iter().collect::<Vec<_>>(),
                });
            });
        }
        let (result, mut changes) = CHANGES
            .scope(RefCell::default(), async {
                let result = call.await;
                (result, CHANGES.with(RefCell::take))
            })
            .await;
        changes.retain(|c| !only_mode(c));
        let worked = worked_on(&changes);
        if let Some(first) = worked.changed.first().or(worked.suggested.first()) {
            running.show(|state| {
                state["slide"] = json!(first);
                state["elements"] = json!(worked.elements);
                // For the page to say aloud, once for each call.
                state["changed"] = json!({
                    "n": running.n, "slides": worked.changed, "suggested": worked.suggested,
                });
            });
        }
        // Taking a change back is no change to take back.
        if !changes.is_empty() && name != "undo_change" {
            let mut steps = self.activity.steps.lock().unwrap();
            let steps = steps.entry(live.key.clone()).or_default();
            steps.push_back(Step { n: running.n, tool: name.into(), changes });
            if steps.len() > STEPS {
                steps.pop_front();
            }
            tell(&live, steps);
        }
        result
    }

    /// `POST /api/deck/undo-claude` with `{ deck, n }`: what Claude's last step changed, if that is
    /// still step `n`. With `done: true`, the page is through with the step, and it leaves the list.
    pub(crate) async fn take_step(
        activity: &Activity,
        engine: &Arc<Engine>,
        ask: &Value,
    ) -> Response {
        let gone = || (StatusCode::CONFLICT, "The AI changed the deck again").into_response();
        let Ok(path) = deck_path(&json!({ "path": ask.get("deck") })) else { return gone() };
        let Some(live) = engine.docs.get(&doc_key(KIND, &path)) else { return gone() };
        let mut steps = activity.steps.lock().unwrap();
        let Some(steps) = steps.get_mut(&live.key) else { return gone() };
        let n = ask.get("n").and_then(Value::as_u64);
        if ask.get("done").and_then(Value::as_bool) != Some(true) {
            let last = steps.iter().rev().find(|s| s.changed_deck());
            let Some(step) = last.filter(|s| Some(s.n) == n) else { return gone() };
            return Json(json!({ "changes": step.changes })).into_response();
        }
        // Claude may have changed the deck again since, so the step need not be the last any more.
        steps.retain(|s| Some(s.n) != n);
        tell(&live, steps);
        Json(json!({ "ok": true })).into_response()
    }
}

/// Show Claude's state to every page that has the deck open.
fn present(live: &LiveDoc, mut state: Value) {
    state["user"] = json!({ "name": AI, "kind": "claude" });
    let _ = live.awareness().set_local_state(state);
}

/// Say in the live document how many of Claude's changes can be taken back, and which is the last.
fn tell(live: &LiveDoc, steps: &VecDeque<Step>) {
    let steps: Vec<&Step> = steps.iter().filter(|s| s.changed_deck()).collect();
    let last = steps.last().map(|s| s.n);
    let mut txn = live.doc().transact_mut_with("claude-undo");
    let map = txn.get_or_insert_map("claude");
    map.insert(&mut txn, "undo", json!({ "count": steps.len(), "n": last }).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(list: &[(&'static str, &str, &str)]) -> Raw {
        list.iter().map(|(m, k, v)| ((*m, k.to_string()), v.to_string())).collect()
    }

    #[tokio::test]
    async fn one_call_is_one_step_from_its_first_value_to_its_last() {
        let changes = CHANGES
            .scope(RefCell::default(), async {
                record(
                    raw(&[
                        ("elements", "s/a", r#"{"id":"a","type":"diagram","module":"flow"}"#),
                        ("notes", "s", "x"),
                    ]),
                    raw(&[("elements", "s/a", "2"), ("notes", "s", "x")]),
                );
                record(
                    raw(&[("elements", "s/a", "2")]),
                    raw(&[("elements", "s/a", "3"), ("slides", "t", "4")]),
                );
                drew_over("s", "a", "flow", "0f");
                drew_over("s", "a", "other", "1f");
                CHANGES.with(RefCell::take)
            })
            .await;
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes[0].before.as_deref(),
            Some(r#"{"id":"a","type":"diagram","module":"flow","rev":"0f"}"#)
        );
        assert_eq!(changes[0].after.as_deref(), Some("3"));
        let worked = worked_on(&changes);
        assert_eq!(
            (worked.changed, worked.elements),
            (vec!["s".into(), "t".into()], vec!["a".into()])
        );
        let deck = |text: &str| Some(text.to_string());
        let mut mode = Change {
            map: "deck",
            key: "json".into(),
            before: deck(r#"{"mode":"auto"}"#),
            after: deck(r#"{"mode":"suggest"}"#),
        };
        assert!(only_mode(&mode));
        mode.after = deck(r#"{"mode":"suggest","title":"T"}"#);
        assert!(!only_mode(&mode));
        // Outside a call nothing is kept, and nothing breaks.
        record(raw(&[]), raw(&[("notes", "s", "x")]));
    }
}
