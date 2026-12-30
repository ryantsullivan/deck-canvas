//! What the page of all decks asks for: the decks of the project, a picture of each one's first
//! slide, and a new deck to begin in.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use canvas_engine::axum::Json;
use canvas_engine::axum::http::{StatusCode, header};
use canvas_engine::axum::response::{IntoResponse, Response};
use canvas_engine::docs::StillOpen;
use canvas_engine::yrs::Transact;
use canvas_engine::{Engine, ToolError, doc_key};
use deck_export::svg;
use deck_model::layout::{PAGE_H, PAGE_W};
use deck_model::model::{ReadError, Rect};
use deck_model::relayout;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::media::{For, media};
use crate::module::{DeckModule, KIND, deck_path, find_decks, random};
use crate::store::Cover;
use crate::{live, packs, store};

/// How wide the picture of a deck is: sharp on a dense screen at the size of a card.
const COVER_PX: f64 = 640.0;

/// `GET /api/deck/decks`: each deck of the project, the last changed first. A deck that cannot be
/// read is listed with why.
pub(crate) fn decks(root: &Path) -> Value {
    let mut found: Vec<(u64, Value)> = find_decks(root)
        .into_iter()
        .map(|path| {
            let folder = root.join(&path);
            let changed = changed(&folder);
            // Read whole, as opening it does, so that a deck listed as sound opens.
            let deck = match store::read_folder(&folder) {
                Ok(files) => json!({
                    "path": path,
                    "title": files.deck.title,
                    "slides": files.deck.slides.len(),
                    "changed": changed,
                }),
                Err(why) => {
                    let mut deck = cannot_open(&path, &why);
                    deck["path"] = json!(path);
                    deck["changed"] = json!(changed);
                    deck
                }
            };
            (changed, deck)
        })
        .collect();
    found.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
    found.into_iter().map(|(_, deck)| deck).collect()
}

/// Why a deck cannot be opened, in the person's words, and what to say to Claude so that it can be.
pub(crate) fn cannot_open(path: &str, why: &anyhow::Error) -> Value {
    if let Some(ReadError::Newer { .. }) = why.downcast_ref() {
        return json!({
            "problem": "It was made with a newer version of this plugin. Update the plugin to open it."
        });
    }
    json!({
        "problem": "Part of it is damaged. Nothing in its files was changed, and the AI can mend it.",
        "ask": format!("Please mend the deck `{path}` so that it opens again. The problem: {why}."),
    })
}

/// `GET /api/deck/there?deck=<path>`: whether a link still leads to a deck, and if that one cannot
/// be opened, why. One that is open already is, whatever its files hold now.
pub(crate) fn there(engine: &Engine, root: &Path, given: &str) -> Value {
    let Ok(path) = deck_path(&json!({ "path": given })) else { return json!({ "there": false }) };
    if engine.docs.get(&doc_key(KIND, &path)).is_some() {
        return json!({ "there": true });
    }
    let folder = root.join(&path);
    if !folder.join("deck.json").exists() {
        return json!({ "there": false });
    }
    let mut out = match store::read_folder(&folder) {
        Ok(_) => json!({}),
        Err(why) => cannot_open(&path, &why),
    };
    out["there"] = json!(true);
    out
}

/// When a deck last changed on disk, in milliseconds: any of its files, with the data and pictures
/// its slides show, but not what is said about it in comments and suggestions.
fn changed(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let times = entries.filter_map(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "comments.json" || name == "suggestions.json" {
            return None;
        }
        // A link is not followed, so a folder never holds itself.
        let about = entry.metadata().ok()?;
        if about.is_dir() {
            return Some(changed(&entry.path()));
        }
        let at = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(at.as_millis() as u64)
    });
    times.max().unwrap_or(0)
}

/// Make the folder for a new deck, named after its title. Two decks begun at once with one title
/// get a folder each.
fn folder_for(root: &Path, title: &str) -> std::io::Result<String> {
    let words: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .take(60)
        .collect();
    let name = words.split_whitespace().collect::<Vec<_>>().join("-");
    let name = if name.is_empty() { "deck".to_string() } else { name };
    // Windows keeps a few names, such as `con`, for itself.
    let kept = canvas_engine::os::name_problem(&name).is_some();
    let name = if kept { format!("deck-{name}") } else { name };
    let mut path = format!("{name}.deck");
    for n in 2.. {
        match std::fs::create_dir(root.join(&path)) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| path),
        }
        path = format!("{name}-{n}.deck");
    }
    unreachable!("some number is free")
}

/// Where deleted decks wait to be brought back.
fn deleted_in(engine: &Engine) -> PathBuf {
    engine.config.state_dir.join("deleted")
}

/// Why something did not happen, after what that is, in plain sentences.
pub(crate) fn because(failed: &str, why: &str) -> String {
    let (first, rest) = why.split_at(why.chars().next().map_or(0, char::len_utf8));
    let said = format!("{failed} {}{rest}", first.to_uppercase());
    format!("{}.", said.trim_end_matches('.'))
}

/// What the page gets: the answer, or why not after what did not happen.
fn answer(done: Result<Value, ToolError>, failed: &str) -> Response {
    match done {
        Ok(answer) => Json(answer).into_response(),
        Err(ToolError(why)) => (StatusCode::CONFLICT, because(failed, &why)).into_response(),
    }
}

/// The folder for a copy of the deck at `path`, beside it. One that is `open` is not free, even when its
/// files were removed.
fn place_for_copy(root: &Path, path: &str, open: impl Fn(&str) -> bool) -> String {
    let stem = path.strip_suffix(".deck").unwrap_or(path);
    let mut to = format!("{stem}-copy.deck");
    for n in 2.. {
        if !root.join(&to).exists() && !open(&to) {
            break;
        }
        to = format!("{stem}-copy-{n}.deck");
    }
    to
}

impl DeckModule {
    /// Make a deck folder with a cover slide in it.
    pub(crate) async fn create(
        &self,
        path: &str,
        title: &str,
        pack: &str,
        cover: Cover,
    ) -> Result<(), ToolError> {
        let title = title.trim().to_string();
        if title.is_empty() {
            return Err(ToolError::new("Give the deck a title."));
        }
        let pack = self
            .packs_now()
            .pick(pack)
            .map_err(|e| ToolError::new(format!("No deck was made. {}", e.0)))?
            .pack
            .reference();
        let folder = self.root().join(path);
        let slide = deck_model::new_id("s", &|_| false, random);
        tokio::task::spawn_blocking(move || {
            store::create_folder(&folder, &title, pack, &slide, cover)
        })
        .await
        .map_err(|e| ToolError::new(e.to_string()))??;
        Ok(())
    }

    /// `POST /api/deck/new` with `{ title }`: a new deck at the top of the project, as `{ path }`.
    pub(crate) async fn new_for_page(&self, ask: &Value) -> Response {
        let title = ask.get("title").and_then(Value::as_str).unwrap_or_default();
        let path = match folder_for(self.root(), title) {
            Ok(path) => path,
            Err(e) => {
                let why = format!("No deck was made: its folder could not be created ({e}).");
                return (StatusCode::CONFLICT, why).into_response();
            }
        };
        match self.create(&path, title, packs::NEUTRAL, Cover::WithHints).await {
            Ok(()) => Json(json!({ "path": path })).into_response(),
            Err(e) => {
                // Only an empty folder goes.
                let _ = std::fs::remove_dir(self.root().join(&path));
                (StatusCode::CONFLICT, e.0).into_response()
            }
        }
    }

    /// `POST /api/deck/rename` with `{ deck, title }`: another title. The folder keeps its name, as links
    /// and other files lead to it.
    pub(crate) async fn rename_for_page(&self, engine: &Arc<Engine>, ask: &Value) -> Response {
        let title = ask.get("title").and_then(Value::as_str).unwrap_or_default();
        let renamed = match deck_path(&json!({ "path": ask.get("deck") })) {
            Ok(path) => self.retitle(engine, &path, title).await,
            Err(e) => Err(ToolError::new(because("The deck was not renamed.", &e.0))),
        };
        match renamed {
            Ok(()) => Json(json!({})).into_response(),
            Err(e) => (StatusCode::CONFLICT, e.0).into_response(),
        }
    }

    /// Give the deck at `path` another title. An error says what did not happen.
    pub(crate) async fn retitle(
        &self,
        engine: &Arc<Engine>,
        path: &str,
        title: &str,
    ) -> Result<(), ToolError> {
        let renamed = async {
            let title = title.trim();
            if title.is_empty() {
                return Err(ToolError::new("Give the deck a title."));
            }
            // One that is still open would be written again without its data and pictures.
            if !self.root().join(path).join("deck.json").exists() {
                return Err(ToolError::new(format!("There is no `{path}` any more.")));
            }
            let key = doc_key(KIND, path);
            let live = engine.docs.open(&key).await?;
            {
                let mut txn = live.doc().transact_mut_with("home");
                let mut deck = live::read_deck(&txn).map_err(|e| ToolError::new(e.0))?;
                deck.title = title.to_string();
                live::write_deck(&mut txn, &deck);
            }
            Ok(key)
        };
        let not = |failed: &str, why: ToolError| ToolError::new(because(failed, &why.0));
        let key = renamed.await.map_err(|e| not("The deck was not renamed.", e))?;
        let saved = engine.docs.flush(&key).await.map_err(ToolError::from);
        saved.map_err(|e| not("The title is new, but it is not saved yet.", e))
    }

    /// `POST /api/deck/copy` with `{ deck, title }`: a copy beside it with that title, as `{ path }`.
    pub(crate) async fn copy_for_page(&self, engine: &Arc<Engine>, ask: &Value) -> Response {
        let copied = async {
            let path = deck_path(&json!({ "path": ask.get("deck") }))?;
            // Two copies made at once take a name each.
            static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());
            let _turn = ONE_AT_A_TIME.lock().await;
            let open = |to: &str| engine.docs.get(&doc_key(KIND, to)).is_some();
            let to = place_for_copy(self.root(), &path, open);
            let args = json!({ "path": path, "to": to, "title": ask.get("title") });
            self.duplicate_deck(engine, &args).await?;
            Ok(json!({ "path": to }))
        };
        answer(copied.await, "The deck was not copied.")
    }

    /// `POST /api/deck/delete` with `{ deck }`: its folder goes to the state folder, and the answer has the
    /// `name` that `POST /api/deck/restore` with `{ name }` brings it back by.
    pub(crate) async fn delete_for_page(&self, engine: &Arc<Engine>, ask: &Value) -> Response {
        let deleted = async {
            let path = deck_path(&json!({ "path": ask.get("deck") }))?;
            let taken = engine.docs.take_away(&doc_key(KIND, &path), &deleted_in(engine)).await;
            self.look_for_requests();
            match taken {
                Ok(name) => Ok(json!({ "name": name })),
                Err(e) if e.is::<StillOpen>() => {
                    Err(ToolError::new("It is open in another tab. Close it there first."))
                }
                Err(e) => Err(e.into()),
            }
        };
        answer(deleted.await, "The deck was not deleted.")
    }

    /// Claude is not woken for a request in a deck that is gone.
    pub(crate) fn look_for_requests(&self) {
        let there = |path: &str| self.root().join(path).join("deck.json").exists();
        self.store().posted.look_again(there);
    }

    pub(crate) async fn restore_for_page(&self, engine: &Arc<Engine>, ask: &Value) -> Response {
        let name = ask.get("name").and_then(Value::as_str).unwrap_or_default();
        let back = engine.docs.put_back(name, &deleted_in(engine)).await;
        self.look_for_requests();
        answer(back.map(|()| json!({})).map_err(ToolError::from), "The deck did not come back.")
    }

    /// `GET /api/deck/cover?deck=<path>&v=<changed>`: a picture of the first slide a talk shows,
    /// or the first of all. `v` is only there so that a changed deck has another address.
    pub(crate) async fn cover(
        &self,
        engine: &Arc<Engine>,
        q: &HashMap<String, String>,
    ) -> Response {
        let made = async {
            let path = deck_path(&json!({ "path": q.get("deck") }))?;
            self.picture(engine, &path).await
        };
        match made.await {
            // Data and pictures the slide reads can change under the same address.
            Ok(png) => (
                [
                    (header::CONTENT_TYPE, "image/png"),
                    (header::CACHE_CONTROL, "private, max-age=60"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                png,
            )
                .into_response(),
            Err(ToolError(why)) => (StatusCode::NOT_FOUND, why).into_response(),
        }
    }

    /// The first slide a talk of the deck at `path` shows, or the first of all, as a PNG.
    pub(crate) async fn picture(
        &self,
        engine: &Arc<Engine>,
        path: &str,
    ) -> Result<Vec<u8>, ToolError> {
        let _held = self.shelf.hold();
        let folder = self.root().join(path);
        let read = folder.clone();
        let files = tokio::task::spawn_blocking(move || store::read_folder(&read))
            .await
            .map_err(|e| ToolError::new(e.to_string()))??;
        let ids = &files.deck.slides;
        let first = ids.iter().find(|id| !files.deck.skipped.contains(id)).or(ids.first());
        let slide = first
            .and_then(|id| files.slides.get(id))
            .ok_or_else(|| ToolError::new("The deck has no slides."))?;
        let pack = self.packs().drawn(&self.pack(&files));
        let mut scene = self.lay_out_slide(path, slide, &pack).await;
        let hints = relayout::hints(slide);
        scene.items.retain(|i| !hints.contains(&&*i.id));
        let page = Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H };
        let media = media(engine, self.fonts(), &folder, &scene, &page, For::Render).await;
        let picture = svg::view(&scene, &pack.theme, &page, COVER_PX, &media);
        let fonts = self.fonts();
        tokio::task::spawn_blocking(move || {
            canvas_engine::render::svg_to_png(&picture, &fonts, 1.0)
        })
        .await
        .map_err(|e| ToolError::new(e.to_string()))?
        .map_err(|e| ToolError::new(format!("The slide could not be drawn: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_deck_is_named_after_its_title() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            folder_for(root.path(), "Q3 review: what's next?").unwrap(),
            "q3-review-what-s-next.deck"
        );
        assert_eq!(folder_for(root.path(), " ../ ").unwrap(), "deck.deck");
        let kept = if cfg!(windows) { "deck-con.deck" } else { "con.deck" };
        assert_eq!(folder_for(root.path(), "Con").unwrap(), kept);
        assert_eq!(folder_for(root.path(), "Deck").unwrap(), "deck-2.deck");
        assert_eq!(folder_for(root.path(), "Deck").unwrap(), "deck-3.deck");
    }

    #[test]
    fn a_copy_goes_beside_the_deck() {
        let root = tempfile::tempdir().unwrap();
        let none = |_: &str| false;
        assert_eq!(place_for_copy(root.path(), "team/a.deck", none), "team/a-copy.deck");
        std::fs::create_dir_all(root.path().join("team/a-copy.deck")).unwrap();
        assert_eq!(place_for_copy(root.path(), "team/a.deck", none), "team/a-copy-2.deck");
        let open = |to: &str| to == "team/a-copy-2.deck";
        assert_eq!(place_for_copy(root.path(), "team/a.deck", open), "team/a-copy-3.deck");
    }

    #[test]
    fn decks_are_listed_by_when_they_changed_and_a_broken_one_says_why() {
        let root = tempfile::tempdir().unwrap();
        for (name, title) in [("a.deck", "First"), ("team/b.deck", "Second")] {
            let pack = deck_model::model::Deck::new("", "neutral").pack;
            store::create_folder(&root.path().join(name), title, pack, "s-1", Cover::Plain)
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::create_dir(root.path().join("c.deck")).unwrap();
        std::fs::write(root.path().join("c.deck/deck.json"), "{").unwrap();
        let list = decks(root.path());
        assert_eq!(list[0]["path"], "c.deck");
        assert!(list[0]["problem"].is_string());
        assert_eq!(list[1]["title"], "Second");
        assert_eq!(list[1]["path"], "team/b.deck");
        assert_eq!(list[1]["slides"], 1);
        assert_eq!(list[2]["title"], "First");

        // What a slide shows counts as the deck; a slide that is missing keeps it from opening.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(root.path().join("a.deck/facts.json"), "{}").unwrap();
        std::fs::remove_file(root.path().join("team/b.deck/slides/s-1.html")).unwrap();
        let list = decks(root.path());
        assert_eq!(list[0]["title"], "First");
        assert!(list[2]["problem"].as_str().unwrap().contains("damaged"));
        assert!(list[2]["ask"].as_str().unwrap().contains("s-1"));
    }
}
