//! What the page of all files asks this canvas about its decks, and what it does with them there. The
//! engine serves it, as for every other kind of file.
use std::path::Path;
use std::sync::Arc;

use canvas_engine::yrs::Transact;
use canvas_engine::{
    About, Can, EmbedRef, EmbedView, Engine, Files, Passage, Place, ToolError, Use, Waiting,
    async_trait, doc_key, place_for,
};
use deck_model::comments::{Status, Thread};
use deck_model::facts::{self, Facts};
use deck_model::markup;
use deck_model::model::{Body, ChartData, Element, ReviewState, Slide};
use deck_model::relayout;
use serde_json::{Value, json};

use crate::live::{self, DeckFiles};
use crate::module::{DeckModule, KIND, read_csv, read_facts};
use crate::store::{self, Cover};
use crate::{home, packs};

/// A slide as people name it, counted from one.
fn place(at: &str, number: usize) -> Place {
    Place { at: at.into(), words: format!("slide {number}") }
}

/// Whether Claude had the last word in an open thread, so that its answer waits to be read.
fn answered(thread: &Thread) -> bool {
    thread.status == Status::Open && thread.last_word().is_some_and(|c| c.author.is_claude())
}

/// The words on a slide, a line for each thing, as people read them.
fn words_on(slide: &Slide, folder: &Path, facts: &Facts) -> Vec<String> {
    let hints = relayout::hints(slide);
    let plain = |text: &str| markup::plain(&facts::say(text, facts));
    let cell = |v: &Value| match v {
        Value::String(text) => plain(text),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    let row = |cells: Vec<String>| cells.join("\t");
    let mut out = Vec::new();
    for e in slide.all_elements().filter(|e| !hints.contains(&&*e.id)) {
        out.extend(e.text().map(plain));
        match &e.body {
            Body::Image { alt, .. } => out.push(alt.clone()),
            Body::Table(table) => {
                out.extend(table.rows.iter().map(|r| row(r.iter().map(|c| plain(c)).collect())));
            }
            Body::Chart(chart) => {
                out.extend(chart.exhibit.iter().chain(&chart.source).map(|t| plain(t)));
                let read = match &chart.data {
                    ChartData::Csv { csv } => read_csv(folder, csv).unwrap_or_default(),
                    ChartData::Rows { rows } => rows.clone(),
                };
                out.extend(read.iter().map(|r| row(r.iter().map(cell).collect())));
            }
            _ => {}
        }
    }
    out.retain(|line| !line.trim().is_empty());
    out
}

/// A slide at the end of the deck with a block of another file on it, as the person's own change.
fn add_block(files: &DeckFiles, block: &EmbedRef, title: &str) -> Result<Slide, ToolError> {
    let slide = json!({
        "id": crate::build::new_slide_id(files),
        "layout": "title-only",
        "elements": [
            { "id": "e-title", "zone": "title", "type": "text", "text": title },
            {
                "id": "e-block", "zone": "main", "type": "embed",
                "kind": block.kind, "src": block.src, "view": block.view,
            },
        ],
    });
    serde_json::from_value(slide).map_err(|e| ToolError::new(e.to_string()))
}

impl DeckModule {
    fn read(&self, path: &str) -> anyhow::Result<DeckFiles> {
        store::read_folder(&self.root().join(path))
    }
}

#[async_trait]
impl Files for DeckModule {
    fn can(&self) -> Can {
        Can { show: true, hold: true, ..Can::ALL }
    }

    fn about(&self, _engine: &Engine, path: &str) -> Option<About> {
        if !self.root().join(path).join("deck.json").exists() {
            return None;
        }
        let files = match self.read(path) {
            Ok(files) => files,
            Err(why) => {
                let said = home::cannot_open(path, &why);
                let text = |key: &str| said[key].as_str().map(str::to_string);
                return Some(About {
                    problem: text("problem"),
                    ask: text("ask"),
                    ..About::default()
                });
            }
        };
        let slides = files.deck.slides.len();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Some(About {
            title: files.deck.title.clone(),
            size: Some(format!("{slides} {}", if slides == 1 { "slide" } else { "slides" })),
            cover: slides > 0,
            waiting: Waiting {
                suggestions: count(files.suggestions.len()),
                answers: count(files.threads.values().filter(|t| answered(t)).count()),
            },
            ..About::default()
        })
    }

    fn passages(&self, _engine: &Engine, path: &str) -> Option<Vec<Passage>> {
        let files = self.read(path).ok()?;
        let folder = self.root().join(path);
        let facts = read_facts(&folder);
        let on = |(i, id): (usize, &String)| {
            let mut lines = words_on(files.slides.get(id)?, &folder, &facts);
            lines.extend(files.notes.get(id).cloned());
            Some(Passage { place: place(id, i + 1), text: lines.join("\n") })
        };
        Some(files.deck.slides.iter().enumerate().filter_map(on).collect())
    }

    async fn begin(&self, engine: &Arc<Engine>, title: &str) -> Result<String, ToolError> {
        let path = place_for(engine, KIND, "", title, "deck", ".deck");
        self.create(&path, title, packs::NEUTRAL, Cover::WithHints).await?;
        Ok(path)
    }

    async fn rename(&self, engine: &Arc<Engine>, path: &str, title: &str) -> Result<(), ToolError> {
        self.retitle(engine, path, title).await
    }

    async fn copy(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        title: &str,
    ) -> Result<String, ToolError> {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let to = place_for(engine, KIND, folder, title, "deck", ".deck");
        let args = json!({ "path": path, "to": to, "title": title });
        self.duplicate_deck(engine, &args)
            .await
            .map_err(|e| ToolError::new(home::because("The deck was not copied.", &e.0)))?;
        Ok(to)
    }

    fn moved(&self, _engine: &Arc<Engine>, _path: &str) {
        self.look_for_requests();
    }

    fn uses(&self, _engine: &Engine, path: &str) -> Option<Vec<Use>> {
        let files = self.read(path).ok()?;
        let mut out = Vec::new();
        for (i, id) in files.deck.slides.iter().enumerate() {
            let blocks = files.slides.get(id)?.all_elements().filter_map(|e: &Element| {
                let Body::Embed { kind, src, view } = &e.body else { return None };
                Some(EmbedRef { kind: kind.clone(), src: src.clone(), view: view.clone() })
            });
            out.extend(blocks.map(|b| Use { place: Some(place(id, i + 1)), ..Use::from(&b) }));
        }
        Some(out)
    }

    async fn place(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        block: &EmbedRef,
        drawn: &EmbedView,
    ) -> Result<String, ToolError> {
        let failed = |why: &str| ToolError::new(home::because("It was not placed.", why));
        let key = doc_key(KIND, path);
        let live = engine.docs.open(&key).await.map_err(|e| failed(&format!("{e:#}")))?;
        let id = {
            let mut txn = live.doc().transact_mut_with("home");
            let files = live::read(&txn).map_err(|e| failed(&e.0))?;
            let slide = add_block(&files, block, &drawn.title).map_err(|e| failed(&e.0))?;
            let mut deck = files.deck;
            deck.slides.push(slide.id.clone());
            if deck.review == ReviewState::Approved {
                deck.review = ReviewState::InReview;
            }
            live::write_one_slide(&mut txn, &slide);
            live::write_deck(&mut txn, &deck);
            slide.id
        };
        // The engine saves it. An error here would have the person place it twice.
        Ok(id)
    }

    async fn cover(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        _dark: bool,
    ) -> Result<Option<Vec<u8>>, ToolError> {
        self.picture(engine, path).await.map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide(elements: Value) -> Slide {
        serde_json::from_value(json!({ "id": "s-1", "layout": "blank", "elements": elements }))
            .unwrap()
    }

    #[test]
    fn a_slide_is_found_by_what_people_read_on_it() {
        let at = json!({ "x": 1, "y": 1, "w": 4, "h": 3 });
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.csv"), "Region,Cost\nNorth,4.2\n").unwrap();
        let slide = slide(json!([
            { "id": "a", "type": "text", "box": at, "text": "**Two** queues" },
            { "id": "b", "zone": "title", "type": "placeholder", "text": "Title" },
            { "id": "c", "type": "group", "box": at, "children": [
                { "id": "d", "type": "shape", "shape": "rect", "box": at, "text": "Inside" }
            ] },
            { "id": "e", "type": "table", "box": at, "rows": [["Step", "Days"], ["Intake", "9"]] },
            { "id": "f", "type": "chart", "box": at, "chart": "column", "exhibit": "Costs",
              "data": { "csv": "a.csv" } },
        ]));
        let words = words_on(&slide, folder.path(), &Facts::default());
        let all = ["Two queues", "Inside", "Step\tDays", "Intake\t9", "Costs", "Region\tCost"];
        assert_eq!(words[..6], all);
        assert_eq!(words[6], "North\t4.2");
    }

    #[test]
    fn an_answer_of_claudes_waits_until_the_thread_goes_on() {
        let said = |who: &str| {
            json!({ "id": who, "author": { "kind": who, "name": "A" }, "body": "Hello",
                    "createdAt": "2026-01-01T00:00:00Z" })
        };
        let thread = |status: &str, comments: Value| -> Thread {
            serde_json::from_value(json!({ "id": "t", "anchor": { "slide": "s-1" },
                "status": status, "comments": comments }))
            .unwrap()
        };
        assert!(answered(&thread("open", json!([said("person"), said("claude")]))));
        assert!(!answered(&thread("open", json!([said("claude"), said("person")]))));
        assert!(!answered(&thread("resolved", json!([said("claude")]))));
    }
}
