//! The check tools: `check` returns the fit report and rule findings for the deck or one slide,
//! and `set_review_state` moves the deck between Draft, In review and Approved.

use std::sync::Arc;

use canvas_engine::tools::arg_str;
use canvas_engine::yrs::Transact;
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_export::svg_chart::crowding;
use deck_model::ReviewState;
use deck_model::check::{Context, Finding, Level, check_slide};
use deck_model::layout::ItemKind;
use deck_model::pack::Pack;
use serde_json::{Value, json};

use crate::build::ORIGIN_CLAUDE;
use crate::live::{self, DeckFiles};
use crate::module::{DeckModule, KIND, deck_path, path_schema};
use crate::suggest;

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "check",
            "Check the deck, or one slide: text that runs past its frame (by how many lines), placeholders still to fill, words and bold share against the pack's targets, titles, chart sources, numbers and names of a chart that have no room, colors off the palette, type off the scale, stock phrases and missing speaker notes. Errors come first. Run it after building and before export.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": {
                        "description": "Only this slide: its id, its number, or its title.",
                        "type": ["string", "integer"]
                    },
                    "suggested": suggest::suggested_schema()
                },
                "required": ["path"]
            }),
        )
        .read_only(),
        ToolSpec::new(
            "set_review_state",
            "Set the deck's review state: `draft`, `inReview` or `approved`. Approval is refused while check finds errors or unfilled placeholders.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "state": { "type": "string", "enum": ["draft", "inReview", "approved"] }
                },
                "required": ["path", "state"]
            }),
        ),
    ]
}

impl DeckModule {
    /// Findings for the slides named, in deck order, laid out with `pack`.
    pub(crate) async fn findings(
        &self,
        path: &str,
        files: &DeckFiles,
        ids: &[String],
        pack: &Pack,
    ) -> Vec<Finding> {
        let facts = crate::module::read_facts(&self.root().join(path));
        let mut out = Vec::new();
        for id in ids {
            let Some(slide) = files.slides.get(id) else {
                out.push(Finding {
                    slide: id.clone(),
                    element: None,
                    rule: "model",
                    level: Level::Error,
                    message: format!(
                        "Slide `{id}` is listed in deck.json but its file is missing or could not be read."
                    ),
                });
                continue;
            };
            let scene = self.lay_out_slide(path, slide, pack).await;
            let cx = Context {
                theme: &pack.theme,
                targets: &pack.targets,
                rules: &pack.rules,
                notes: files.notes.get(id).map(String::as_str),
                purpose: files.deck.purpose,
            };
            let mut found = check_slide(slide, &scene, &cx);
            found.extend(deck_model::facts::findings(slide, cx.notes, &facts));
            for item in scene.leaves() {
                let ItemKind::Chart(chart) = &item.kind else { continue };
                let short = item.id.split('#').next().unwrap_or(&item.id);
                found.extend(crowding(&item.rect, chart, &pack.theme).into_iter().map(|what| {
                    Finding {
                        slide: id.clone(),
                        element: Some(short.to_string()),
                        rule: "chart",
                        level: Level::Warning,
                        message: format!("Chart `{short}`: {what}."),
                    }
                }));
            }
            found.sort_by_key(|f| f.level);
            out.extend(found);
        }
        out
    }

    pub(crate) async fn review_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        Some(self.review_tool(engine, name, args).await)
    }

    async fn review_tool(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let mut files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        match name {
            "check" => {
                let ids = match args.get("slide") {
                    Some(_) => {
                        let (id, slide, _) = suggest::as_read(&files, &path, args)?;
                        files.slides.insert(id.clone(), slide);
                        vec![id]
                    }
                    None if args.get("suggested") == Some(&Value::Bool(true)) => {
                        return Err(ToolError::new(
                            "Name the `slide` to check with your suggestion on it.",
                        ));
                    }
                    None => files.deck.slides.clone(),
                };
                let mut findings = self.findings(&path, &files, &ids, &self.pack(&files)).await;
                findings.extend(self.packs().moved_on(&files.deck).map(|message| Finding {
                    slide: String::new(),
                    element: None,
                    rule: "pack",
                    level: Level::Note,
                    message,
                }));
                let count = |level| findings.iter().filter(|f| f.level == level).count();
                let slides: Vec<Value> = ids
                    .iter()
                    .map(|id| {
                        let n = files.deck.slides.iter().position(|s| s == id).map_or(0, |i| i + 1);
                        json!({
                            "id": id,
                            "n": n,
                            "skipped": files.deck.skipped.contains(id),
                            "findings": findings.iter().filter(|f| f.slide == *id).count(),
                        })
                    })
                    .collect();
                let mut out = json!({
                    "deck": path,
                    "review": files.deck.review,
                    "errors": count(Level::Error),
                    "warnings": count(Level::Warning),
                    "notes": count(Level::Note),
                    "suggestions": files.suggestions.len(),
                    "slides": slides,
                    "findings": findings,
                });
                self.say_pack(&files, &mut out);
                Ok(ToolOutput::json(out))
            }
            "set_review_state" => {
                let state: ReviewState = serde_json::from_value(json!(arg_str(args, "state")?))
                    .map_err(|_| {
                        ToolError::new("`state` is one of `draft`, `inReview` or `approved`.")
                    })?;
                if state == ReviewState::Approved && !files.suggestions.is_empty() {
                    let n = files.suggestions.len();
                    return Err(ToolError::new(format!(
                        "The deck was not approved: {n} suggestion{} {} still open. Approval means the deck as it is, so each is accepted or rejected first.",
                        if n == 1 { "" } else { "s" },
                        if n == 1 { "is" } else { "are" },
                    )));
                }
                if state == ReviewState::Approved {
                    // The rules of another pack, or of an earlier copy, say nothing about this one's.
                    if let Some(why) = self.pack_problem(&files) {
                        return Err(ToolError::new(format!("The deck was not approved. {why}")));
                    }
                    let shown: Vec<String> = files
                        .deck
                        .slides
                        .iter()
                        .filter(|id| !files.deck.skipped.contains(id))
                        .cloned()
                        .collect();
                    let blocking: Vec<Finding> = self
                        .findings(&path, &files, &shown, &self.pack(&files))
                        .await
                        .into_iter()
                        .filter(|f| f.level == Level::Error || f.rule == "placeholder")
                        .collect();
                    if !blocking.is_empty() {
                        let first: Vec<String> =
                            blocking.iter().take(3).map(|f| f.message.clone()).collect();
                        return Err(ToolError::new(format!(
                            "The deck was not approved: check finds {} thing{} to fix first. {}",
                            blocking.len(),
                            if blocking.len() == 1 { "" } else { "s" },
                            first.join(" ")
                        )));
                    }
                }
                {
                    let mut txn = live.doc().transact_mut_with(ORIGIN_CLAUDE);
                    let mut now = live::read(&txn).map_err(|e| ToolError::new(e.0))?;
                    // An edit that landed while the slides were checked was not checked.
                    if state == ReviewState::Approved && now != files {
                        return Err(ToolError::new(
                            "The deck changed while it was being checked; run set_review_state again.",
                        ));
                    }
                    now.deck.review = state;
                    live::write_deck(&mut txn, &now.deck);
                }
                Ok(ToolOutput::json(json!({ "deck": path, "review": state })))
            }
            other => Err(ToolError::new(format!("deck-canvas has no tool `{other}`."))),
        }
    }
}
