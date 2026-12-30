//! Claude's tweak tools: `add_tweak` makes a knob bound to model properties, `set_tweak` moves it
//! (each slide it changes lands directly or as a suggestion, by the deck's rule, in one batch), and
//! `remove_tweak` takes the knob away and leaves the slides as they are. The person moves knobs in
//! the canvas with the same `deck_model::tweaks` code.

use std::sync::Arc;

use canvas_engine::tools::{arg_opt_str, arg_str};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::tweaks::{self, Bind, Control, Tweak};
use serde_json::{Value, json};

use crate::build::change;
use crate::live::{self, DeckFiles};
use crate::module::{DeckModule, KIND, deck_path, path_schema, random};
use crate::suggest::{self, with_route};

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "add_tweak",
            "Make a knob for the deck: a slider, toggle or choice bound to model properties, on one slide or across the deck, so the person can try values in the canvas. Each binding picks slides (none means every slide), elements by `elements`, `zone` or `type` (none means the slide, for `layout`), and one `prop`. Adding a knob changes no slide; it reads where it stands from the deck.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "id": { "type": "string", "description": "Leave out for a new id; an existing id replaces that knob." },
                    "label": { "type": "string", "description": "Short, in sentence case, such as `Title size`." },
                    "control": {
                        "type": "object",
                        "description": "{kind: slider, min, max, step?, unit?}, {kind: toggle} or {kind: choice, options}.",
                        "properties": {
                            "kind": { "type": "string", "enum": ["slider", "toggle", "choice"] },
                            "min": { "type": "number" }, "max": { "type": "number" }, "step": { "type": "number" },
                            "unit": { "type": "string" },
                            "options": { "type": "array", "items": { "type": "string" } }
                        },
                        "required": ["kind"]
                    },
                    "binds": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "slides": { "type": "array", "items": { "type": "string" } },
                                "elements": { "type": "array", "items": { "type": "string" } },
                                "zone": { "type": "string" },
                                "type": { "type": "string" },
                                "prop": { "type": "string", "enum": tweaks::PROPS },
                                "scale": { "type": "number" }, "offset": { "type": "number" },
                                "values": { "type": "object", "description": "For a toggle, the property's value `on` and `off`; for a choice, by option (default: the option itself). null removes a style." }
                            },
                            "required": ["prop"]
                        }
                    }
                },
                "required": ["path", "label", "control", "binds"]
            }),
        ),
        ToolSpec::new(
            "set_tweak",
            "Move a knob: every property it binds takes the new value. Changed slides land directly or as suggestions by the deck's rule, as one batch named after the knob unless `batch` is given.",
            with_route(json!({
                "type": "object",
                "properties": { "path": path_schema(), "id": { "type": "string" }, "value": { "description": "A number for a slider, true or false for a toggle, an option for a choice." } },
                "required": ["path", "id", "value"]
            })),
        ),
        ToolSpec::new(
            "remove_tweak",
            "Take a knob away. The slides keep the values it set.",
            json!({ "type": "object", "properties": { "path": path_schema(), "id": { "type": "string" } }, "required": ["path", "id"] }),
        ),
    ]
}

/// The deck's tweaks, or why they cannot be read.
fn read_tweaks(files: &DeckFiles) -> Result<Vec<Tweak>, ToolError> {
    files
        .deck
        .tweaks()
        .map_err(|e| ToolError::new(format!("Nothing changed: {e}; fix it by hand.")))
}

/// A knob for the outline and tool results. `value` is read from the deck as it is now, so a knob
/// never shows a value its slides lost to another edit.
pub(crate) fn summary(t: &Tweak, files: &DeckFiles) -> Value {
    let value = tweaks::current(t, &files.deck.slides, &files.slides);
    json!({ "id": t.id, "label": t.label, "control": t.control, "value": value, "binds": t.binds.len() })
}

impl DeckModule {
    pub(crate) async fn tweak_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        Some(self.tweak_tool(engine, name, args).await)
    }

    async fn tweak_tool(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let id = arg_opt_str(args, "id").map(str::to_string);
        match name {
            "add_tweak" => {
                let control: Control = serde_json::from_value(args["control"].clone())
                    .map_err(|e| ToolError::new(format!("`control` cannot be read: {e}.")))?;
                let binds: Vec<Bind> = serde_json::from_value(args["binds"].clone())
                    .map_err(|e| ToolError::new(format!("`binds` cannot be read: {e}.")))?;
                let label = arg_str(args, "label")?.trim().to_string();
                let tweak = change(&live, |txn, mut files| {
                    let mut list = read_tweaks(&files)?;
                    let id = id.clone().unwrap_or_else(|| {
                        deck_model::new_id("k", &|id| list.iter().any(|t| t.id == id), random)
                    });
                    let mut tweak = Tweak { id, label, control, value: Value::Null, binds };
                    tweak.value = tweaks::current(&tweak, &files.deck.slides, &files.slides);
                    tweaks::check(&tweak, &files.deck.slides, &files.slides)
                        .map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))?;
                    match list.iter_mut().find(|t| t.id == tweak.id) {
                        Some(old) => *old = tweak.clone(),
                        None => list.push(tweak.clone()),
                    }
                    files.deck.set_tweaks(&list);
                    live::write_deck(txn, &files.deck);
                    Ok(tweak)
                })?;
                let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
                Ok(ToolOutput::json(json!({ "deck": path, "tweak": summary(&tweak, &files) })))
            }
            "remove_tweak" => {
                let id = id.ok_or_else(|| ToolError::new("Name the knob by its `id`."))?;
                change(&live, |txn, mut files| {
                    let mut list = read_tweaks(&files)?;
                    let before = list.len();
                    list.retain(|t| t.id != id);
                    if list.len() == before {
                        return Err(ToolError::new(format!("The deck has no knob `{id}`.")));
                    }
                    files.deck.set_tweaks(&list);
                    live::write_deck(txn, &files.deck);
                    Ok(())
                })?;
                Ok(ToolOutput::json(json!({ "deck": path, "removed": id })))
            }
            _ => self.set_tweak(&live, &path, id, args).await,
        }
    }

    async fn set_tweak(
        &self,
        live: &canvas_engine::docs::LiveDoc,
        path: &str,
        id: Option<String>,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let id = id.ok_or_else(|| ToolError::new("Name the knob by its `id`."))?;
        let value = args.get("value").cloned().unwrap_or(Value::Null);
        // The batch defaults to the knob, so one move is taken or left together.
        let mut routed = args.clone();
        if arg_opt_str(args, "batch").is_none() {
            routed["batch"] = json!(id);
        }
        let blocked = self.store().suggestions_problem(path);
        let (tweak, written, suggested) = change(live, |txn, mut files| {
            let mut list = read_tweaks(&files)?;
            let Some(i) = list.iter().position(|t| t.id == id) else {
                return Err(ToolError::new(format!("The deck has no knob `{id}`.")));
            };
            let order = files.deck.slides.clone();
            let reach = tweaks::reach(&list[i], &order);
            let mut tweak = list[i].clone();
            let (written, suggested) = suggest::land_batch(
                txn,
                &mut files,
                &reach,
                &routed,
                blocked.as_deref(),
                |bases| {
                    tweaks::apply(&mut tweak, value.clone(), &order, bases)
                        .map_err(|e| ToolError::new(format!("Nothing changed: {e}.")))
                },
            )?;
            // The stored value is where the knob was last set; a move made as suggestions sets
            // it once they are accepted, when the knob is read back from the deck.
            if suggested.is_empty() {
                list[i] = tweak.clone();
                files.deck.set_tweaks(&list);
                live::write_deck(txn, &files.deck);
            }
            Ok((tweak, written, suggested))
        })?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let mut out = suggest::batch_report(path, &files, &written, &suggested);
        out["tweak"] = summary(&tweak, &files);
        if !suggested.is_empty() {
            out["note"] =
                json!("The changes are suggestions; the knob moves when they are accepted.");
        }
        Ok(ToolOutput::json(out))
    }
}
