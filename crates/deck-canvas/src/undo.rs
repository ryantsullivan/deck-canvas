//! `undo_change`: Claude takes back its own last change. What it wrote goes back to what stood there
//! before; what the person changed since stays, and where both changed the same part, theirs stands
//! and the answer says so.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use canvas_engine::yrs::{Transact, TransactionMut};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::suggestions::describe;
use deck_model::versions::rebase;
use deck_model::{Body, Deck, Slide};
use serde_json::{Value, json};

use crate::activity::Change;
use crate::build::change;
use crate::draw;
use crate::live::{self, Raw};
use crate::module::{DeckModule, KIND, deck_path, path_schema};

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec::new(
        "undo_change",
        "Take back your own last change to the deck, a suggestion too; again for the one before. What the person changed since stays.",
        json!({ "type": "object", "properties": { "path": path_schema() }, "required": ["path"] }),
    )]
}

/// What taking a step back does to the deck.
#[derive(Default)]
struct Plan {
    /// The slides as they will be; none for one that goes.
    slides: BTreeMap<String, Option<Slide>>,
    notes: BTreeMap<String, String>,
    suggestions: BTreeMap<String, Option<String>>,
    deck: Option<Deck>,
    /// What stays, and why.
    left: Vec<String>,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.slides.is_empty()
            && self.notes.is_empty()
            && self.suggestions.is_empty()
            && self.deck.is_none()
    }
}

/// A slide of the live document's strings.
fn slide_of(raw: &Raw, id: &str) -> Option<Slide> {
    let mut slide: Value = serde_json::from_str(raw.get(&("slides", id.to_string()))?).ok()?;
    let ids = slide["elements"].as_array()?.clone();
    slide["elements"] = ids
        .iter()
        .filter_map(|e| raw.get(&("elements", format!("{id}/{}", e.as_str()?))))
        .map(|text| serde_json::from_str::<Value>(text))
        .collect::<Result<Value, _>>()
        .ok()?;
    serde_json::from_value(slide).ok()
}

/// The strings with one side of the changes laid over them.
fn over(now: &Raw, changes: &[Change], side: fn(&Change) -> &Option<String>) -> Raw {
    let mut out = now.clone();
    for c in changes {
        let at = (c.map, c.key.clone());
        match side(c) {
            Some(text) => out.insert(at, text.clone()),
            None => out.remove(&at),
        };
    }
    out
}

fn plan(now: &Raw, changes: &[Change]) -> Plan {
    let mut plan = Plan::default();
    let (was, wrote) = (over(now, changes, |c| &c.before), over(now, changes, |c| &c.after));
    let slides: BTreeSet<&str> = changes
        .iter()
        .filter(|c| c.map == "slides" || c.map == "elements")
        .filter_map(|c| c.key.split('/').next())
        .collect();
    for id in slides {
        let of = |raw: &Raw| slide_of(raw, id);
        let changed = || format!("the person changed slide `{id}` since, so it stays");
        match (of(&was), of(&wrote), of(now)) {
            (Some(was), Some(wrote), Some(now)) => match rebase(&wrote, &was, &now, &now) {
                Ok(slide) if slide != now => {
                    plan.slides.insert(id.into(), Some(slide));
                }
                Ok(_) => {}
                Err(clash) => {
                    let parts: Vec<String> = clash.iter().map(|k| describe(k)).collect();
                    plan.left.push(format!(
                        "the person changed {} of slide `{id}` since, so the slide stays",
                        parts.join(", ")
                    ));
                }
            },
            (None, Some(wrote), Some(now)) if wrote == now => {
                plan.slides.insert(id.into(), None);
            }
            (None, Some(_), Some(_)) => plan.left.push(changed()),
            (Some(was), None, None) => {
                plan.slides.insert(id.into(), Some(was));
            }
            _ => plan.left.push(format!("slide `{id}` is no longer in the deck")),
        }
    }
    let gone = |id: &str| matches!(plan.slides.get(id), Some(None));
    for c in changes {
        let stands = now.get(&(c.map, c.key.clone())) == c.after.as_ref();
        match c.map {
            "notes" if stands || gone(&c.key) => {
                plan.notes.insert(c.key.clone(), c.before.clone().unwrap_or_default());
            }
            "notes" => plan.left.push(format!("the person changed the notes of `{}` since", c.key)),
            "suggestions" if stands => {
                plan.suggestions.insert(c.key.clone(), c.before.clone());
            }
            "suggestions" => plan.left.push("a suggestion was answered or changed since".into()),
            _ => {}
        }
    }
    // A slide that stays keeps its place in the deck.
    let kept = |id: &str| now.contains_key(&("slides", id.to_string())) && !gone(id);
    let back = |id: &str| matches!(plan.slides.get(id), Some(Some(_)));
    let deck = |raw: &Raw| -> Option<Value> {
        serde_json::from_str(raw.get(&("deck", "json".to_string()))?).ok()
    };
    if let (Some(was), Some(wrote), Some(mut out)) = (deck(&was), deck(&wrote), deck(now)) {
        let same = out.clone();
        let names: BTreeSet<&String> = [&was, &wrote]
            .into_iter()
            .filter_map(Value::as_object)
            .flat_map(|o| o.keys())
            .collect();
        for name in names {
            let (b, a) = (was.get(name), wrote.get(name));
            // Approval is given again, never brought back.
            if b == a || name == "review" {
                continue;
            }
            if name == "slides" {
                out["slides"] = json!(order(&ids(b), &ids(a), &ids(out.get(name)), kept, back));
            } else if out.get(name) == a {
                match b {
                    Some(value) => out[name.as_str()] = value.clone(),
                    None => {
                        out.as_object_mut().map(|o| o.remove(name));
                    }
                }
            } else {
                plan.left.push(format!("the person changed the deck's {name} since"));
            }
        }
        if out != same {
            plan.deck = serde_json::from_value(out).ok();
        }
    }
    plan
}

fn ids(list: Option<&Value>) -> Vec<String> {
    let list = list.and_then(Value::as_array).into_iter().flatten();
    list.filter_map(Value::as_str).map(String::from).collect()
}

/// The order of the slides `now` without what the change put in, and with what it took out.
fn order(
    was: &[String],
    wrote: &[String],
    now: &[String],
    kept: impl Fn(&str) -> bool,
    back: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut out: Vec<String> =
        now.iter().filter(|id| was.contains(id) || kept(id)).cloned().collect();
    // What it moved goes back when nobody moved the slides since.
    if now == wrote {
        let mut old =
            was.iter().filter(|id| out.contains(id)).cloned().collect::<Vec<_>>().into_iter();
        for id in out.iter_mut().filter(|id| was.contains(id)) {
            *id = old.next().unwrap_or_else(|| id.clone());
        }
    }
    for (i, id) in was.iter().enumerate() {
        if !out.contains(id) && back(id) {
            let before = was[..i].iter().rev().find_map(|b| out.iter().position(|o| o == b));
            out.insert(before.map_or(0, |at| at + 1), id.clone());
        }
    }
    out
}

/// The drawings of a slide whose module holds another text after taking its change back.
fn drawings(now: &Slide, after: &Slide) -> Vec<Value> {
    let of = |s: &Slide, id: &str| match &s.element(id)?.body {
        Body::Diagram { module, rev: Some(rev), .. } => Some((module.clone(), rev.clone())),
        _ => None,
    };
    now.all_elements()
        .filter_map(|e| {
            let ((module, from), (m, to)) = (of(now, &e.id)?, of(after, &e.id)?);
            (module == m && from != to).then(
                || json!({ "slide": now.id, "element": e.id, "module": module, "from": from, "to": to }),
            )
        })
        .collect()
}

fn write(txn: &mut TransactionMut, plan: &Plan) {
    for (id, slide) in &plan.slides {
        match slide {
            Some(slide) => live::write_one_slide(txn, slide),
            None => live::remove_slide(txn, id),
        }
    }
    for (id, notes) in &plan.notes {
        live::write_notes(txn, id, notes);
    }
    for (id, text) in &plan.suggestions {
        match text.as_deref().and_then(|t| serde_json::from_str(t).ok()) {
            Some(suggestion) => live::write_suggestion(txn, &suggestion),
            None => live::remove_suggestion(txn, id),
        }
    }
    if let Some(deck) = &plan.deck {
        live::write_deck(txn, deck);
    }
}

impl DeckModule {
    pub(crate) async fn undo_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if name != "undo_change" {
            return None;
        }
        Some(self.undo_change(engine, args).await)
    }

    async fn undo_change(
        &self,
        engine: &Arc<Engine>,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let Some((n, tool, changes)) = self.activity.last(&live.key) else {
            return Err(ToolError::new(
                "Nothing to take back: you have made no change to this deck in this session, or all of them are taken back.",
            ));
        };
        let _held = draw::MODULES.lock().await;
        let now = live::raw(&live.doc().transact());
        let mut first = plan(&now, &changes);
        // The drawings go back before the slides that show them.
        let mut own: Vec<(String, String, String)> = Vec::new();
        let list: Vec<Value> = first
            .slides
            .iter()
            .filter_map(|(id, after)| Some(drawings(&slide_of(&now, id)?, after.as_ref()?)))
            .flatten()
            .collect();
        if !list.is_empty() {
            // All of them in one call, which writes none when one of them cannot go back.
            let ask = json!({ "deck": path, "drawings": list });
            let modules = draw::redraw(engine, self.root(), &ask).await.map_err(|e| {
                let mut on: Vec<_> = list.iter().filter_map(|d| d["slide"].as_str()).collect();
                on.dedup();
                ToolError::new(format!(
                    "Nothing changed: a drawing on slide `{}` cannot go back, because {}.",
                    on.join("`, `"),
                    e.0
                ))
            })?;
            for (d, module) in list.iter().zip(modules) {
                let said = |key: &str| d[key].as_str().unwrap_or_default().to_string();
                own.push((said("slide"), said("element"), module));
            }
        }
        if first.is_empty() {
            self.activity.drop_step(&live, n);
            first.left.dedup();
            return Err(ToolError::new(format!(
                "Nothing changed: {}.",
                if first.left.is_empty() {
                    "that change is gone already".into()
                } else {
                    first.left.join("; ")
                }
            )));
        }
        let done = change(&live, |txn, _| {
            let mut done = plan(&live::raw(txn), &changes);
            for (slide, element, module) in &own {
                let slide = done.slides.get_mut(slide).and_then(Option::as_mut);
                if let Some(e) = slide.and_then(|s| s.element_mut(element))
                    && let Body::Diagram { module: at, .. } = &mut e.body
                {
                    *at = module.clone();
                }
            }
            write(txn, &done);
            Ok(done)
        })?;
        self.activity.drop_step(&live, n);
        let mut out = json!({ "deck": path, "undone": tool });
        let slides: Vec<&String> = done
            .slides
            .keys()
            .chain(done.notes.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !slides.is_empty() {
            out["slides"] = json!(slides);
        }
        if !done.left.is_empty() {
            out["left"] = json!(done.left);
        }
        Ok(ToolOutput::json(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_go_back_to_their_order() {
        let list = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let run = |was: &str, wrote: &str, now: &str| {
            order(&list(was), &list(wrote), &list(now), |_| false, |_| true).join(" ")
        };
        assert_eq!(run("a b c", "a x b c", "a x b c"), "a b c");
        assert_eq!(run("a b c", "a c", "a c"), "a b c");
        assert_eq!(run("a b c", "c b a", "c b a"), "a b c");
        // The person moved them since, so their order stands.
        assert_eq!(run("a b c", "c b a", "b c a"), "b c a");
        let kept = order(&list("a"), &list("a x"), &list("a x y"), |_| true, |_| false);
        assert_eq!(kept, list("a x y"));
    }
}
