//! The deck folder as people and git see it: several writers on one live deck, when it is saved,
//! what lands in the project, and what survives of a file this version does not fully know.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use canvas_engine::yrs::updates::decoder::Decode;
use canvas_engine::yrs::{Doc, ReadTxn, StateVector, Transact, Update};
use canvas_engine::{Engine, EngineConfig};
use deck_canvas::packs::{Places, shipped};
use deck_canvas::{DeckModule, Packs, live};
use deck_model::model::Body;
use serde_json::{Value, json};

fn engine(root: &Path) -> Arc<Engine> {
    let mut config = EngineConfig::from_env("deck-canvas-test", "0.0.0", "test", 0);
    config.root = root.to_path_buf();
    config.state_dir = root.join(".deck-canvas");
    let packs = Packs::read(&Places { shipped: shipped(), ..Places::default() });
    let fonts = packs.fonts();
    Engine::new(config, vec![Arc::new(DeckModule::new(root.to_path_buf(), packs))], fonts).unwrap()
}

/// Call a tool and give its whole result, refused or not.
async fn send(engine: &Arc<Engine>, name: &str, args: Value) -> Value {
    let message = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
    canvas_engine::mcp::handle(engine, message).await.unwrap()["result"].clone()
}

/// Call a tool that must work, and give its structured answer.
async fn call(engine: &Arc<Engine>, name: &str, args: Value) -> Value {
    let out = send(engine, name, args).await;
    assert_ne!(out["isError"], true, "{name}: {out}");
    out["structuredContent"].clone()
}

async fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..100 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// A deck of titled slides, saved, with Claude's edits going straight in. Gives the slide ids.
async fn deck(engine: &Arc<Engine>, folder: &Path, titles: &[&str]) -> Vec<String> {
    let path = folder.file_name().unwrap().to_str().unwrap();
    let made = call(engine, "new_deck", json!({"path": path, "title": "Plan"})).await;
    call(engine, "set_mode", json!({"path": path, "mode": "direct"})).await;
    let cover = made["slides"][0]["id"].as_str().unwrap().to_string();
    let mut slides = vec![json!({"id": cover, "title": titles[0]})];
    slides.extend(titles[1..].iter().map(|t| json!({ "title": t })));
    let story = call(engine, "set_storyline", json!({"path": path, "slides": slides})).await;
    let ids: Vec<String> = story["slides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect();
    let last = folder.join("deck.json");
    wait_for("the deck is saved", || {
        let text = read(&last);
        let titled = |(id, title): (&String, &&str)| {
            text.contains(id.as_str())
                && read(&folder.join(format!("slides/{id}.html"))).contains(title)
        };
        text.contains("\"direct\"") && ids.iter().zip(titles).all(titled)
    })
    .await;
    ids
}

/// An open page: its own copy of the live document, which sends what it changes.
struct Page {
    doc: Doc,
}

impl Page {
    fn open(live: &Doc) -> Page {
        let doc = Doc::new();
        for map in ["deck", "slides", "elements", "notes", "threads"] {
            doc.get_or_insert_map(map);
        }
        let state = live.transact().encode_state_as_update_v1(&StateVector::default());
        doc.transact_mut().apply_update(Update::decode_v1(&state).unwrap()).unwrap();
        Page { doc }
    }

    /// Give a slide another title, and return the update the page sends.
    fn retitle(&self, slide: &str, title: &str) -> Vec<u8> {
        let before = self.doc.transact().state_vector();
        let mut changed = live::snapshot(&self.doc).unwrap().slides[slide].clone();
        let id = changed.elements[0].id.clone();
        changed.element_mut(&id).unwrap().body = Body::Text { text: title.into() };
        live::write_one_slide(&mut self.doc.transact_mut(), &changed);
        self.doc.transact().encode_state_as_update_v1(&before)
    }
}

#[tokio::test]
async fn four_writers_merge_into_one_live_deck() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let folder = dir.path().join("q.deck");
    let ids = deck(&engine, &folder, &["One", "Two", "Three", "Four"]).await;
    let live = engine.docs.open("deck:q.deck").await.unwrap();
    let slide_file = |n: usize| folder.join(format!("slides/{}.html", ids[n]));

    // All four write before any of it is saved or merged. The page has the deck as it was open.
    let page = Page::open(live.doc());
    let typed = page.retitle(&ids[0], "From the page");
    // Claude's Edit tool, on a slide file.
    std::fs::write(slide_file(2), read(&slide_file(2)).replace("Three", "From the editor"))
        .unwrap();
    // A git pull: two files at once, one of them `deck.json`.
    std::fs::write(slide_file(3), read(&slide_file(3)).replace("Four", "From the pull")).unwrap();
    let list = folder.join("deck.json");
    std::fs::write(&list, read(&list).replace("\"Plan\"", "\"Plan, pulled\"")).unwrap();
    // A tool.
    let set = json!([{"id": live::snapshot(live.doc()).unwrap().slides[&ids[1]].elements[0].id,
        "zone": "title", "type": "text", "text": "From a tool"}]);
    call(&engine, "edit_slide", json!({"path": "q.deck", "slide": ids[1], "set": set})).await;
    live.doc().transact_mut().apply_update(Update::decode_v1(&typed).unwrap()).unwrap();

    let expected = ["From the page", "From a tool", "From the editor", "From the pull"];
    let merged = |files: &live::DeckFiles| {
        files.deck.title == "Plan, pulled"
            && files.deck.slides == ids
            && ids.iter().zip(expected).all(|(id, t)| files.slides[id].title() == Some(t))
    };
    wait_for("the live deck has all four", || merged(&live::snapshot(live.doc()).unwrap())).await;
    wait_for("the folder has all four", || {
        deck_canvas::store::read_folder(&folder).is_ok_and(|files| merged(&files))
    })
    .await;
}

#[tokio::test]
async fn a_change_is_saved_half_a_second_after_the_last_one_and_not_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let folder = dir.path().join("q.deck");
    let ids = deck(&engine, &folder, &["One"]).await;
    let live = engine.docs.open("deck:q.deck").await.unwrap();
    let notes = folder.join(format!("notes/{}.md", ids[0]));

    // Typing holds the save back: it goes on for longer than the wait, and nothing is written.
    for n in 0..8 {
        live::write_notes(&mut live.doc().transact_mut(), &ids[0], &"word ".repeat(n + 1));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!notes.exists(), "saved while the typing went on, after {n}");
    }
    let last = std::time::Instant::now();
    wait_for("the notes are saved", || read(&notes) == "word ".repeat(8)).await;
    assert!(last.elapsed() < Duration::from_secs(2), "saved {:?} later", last.elapsed());

    // Whole files only: nothing half-written or temporary is left beside them.
    for at in ["", "slides", "notes"] {
        for entry in std::fs::read_dir(folder.join(at)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(
                name.ends_with(".json")
                    || name.ends_with(".html")
                    || name.ends_with(".md")
                    || ["slides", "notes"].contains(&&*name),
                "{at}/{name} was left behind"
            );
        }
    }

    // The watcher sees the engine's own write and leaves the document alone.
    let state = live.doc().transact().state_vector();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(live.doc().transact().state_vector(), state, "its own save was merged back in");
}

#[tokio::test]
async fn git_sees_the_deck_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).current_dir(dir.path()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let engine = engine(dir.path());
    let ids = deck(&engine, &dir.path().join("q.deck"), &["One", "Two"]).await;
    call(&engine, "export", json!({"path": "q.deck", "format": "pptx"})).await;
    // A drawing that breaks the contract is kept as a draft.
    let source = "export default function Flow() { return <svg viewBox=\"0 0 9 9\"><nope/></svg> }";
    let drawing = json!({"path": "q.deck", "slide": ids[1], "element": "flow", "zone": "main", "source": source});
    let drawn = send(&engine, "draw", drawing).await;
    assert_eq!(drawn["isError"], true);

    assert!(dir.path().join(".deck-canvas/drafts").is_dir());
    assert!(dir.path().join("build").is_dir());
    let seen = git(&["status", "--porcelain", "--untracked-files=all"]);
    assert!(!seen.is_empty());
    for line in seen.lines() {
        assert!(line.starts_with("?? q.deck/"), "git sees {line}");
    }
}

#[tokio::test]
async fn ids_stay_through_restyling_reordering_and_a_reload() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("q.deck");
    let of = |files: &live::DeckFiles, slide: &str| -> Vec<String> {
        files.slides[slide].elements.iter().map(|e| e.id.clone()).collect()
    };
    let (ids, before) = {
        let engine = engine(dir.path());
        let ids = deck(&engine, &folder, &["One", "Two"]).await;
        call(&engine, "edit_slide", json!({"path": "q.deck", "slide": ids[1], "set": [
            {"id": "e-a", "type": "text", "text": "A", "box": {"x": 1.0, "y": 2.0, "w": 3.0, "h": 1.0}},
            {"id": "e-b", "type": "shape", "shape": "rect", "box": {"x": 5.0, "y": 2.0, "w": 3.0, "h": 1.0}},
        ]}))
        .await;
        let live = engine.docs.open("deck:q.deck").await.unwrap();
        let before = of(&live::snapshot(live.doc()).unwrap(), &ids[1]);
        assert_eq!(before.len(), 3);

        call(
            &engine,
            "edit_slide",
            json!({"path": "q.deck", "slide": ids[1], "set": [
                {"id": "e-b", "type": "shape", "shape": "rect", "style": {"fill": "accent"},
                 "box": {"x": 5.0, "y": 3.0, "w": 2.0, "h": 1.0}},
            ]}),
        )
        .await;
        let order = json!([ids[1], ids[0]]);
        call(&engine, "reorder_slides", json!({"path": "q.deck", "order": order})).await;
        let file = folder.join(format!("slides/{}.html", ids[1]));
        let list = folder.join("deck.json");
        wait_for("the restyled, reordered deck is saved", || {
            let list = read(&list);
            read(&file).contains("background:var(--accent)")
                && list.find(&ids[1]) < list.find(&ids[0])
        })
        .await;
        (ids, before)
    };

    // Another engine opens the deck from disk.
    let engine = engine(dir.path());
    let live = engine.docs.open("deck:q.deck").await.unwrap();
    let files = live::snapshot(live.doc()).unwrap();
    assert_eq!(files.deck.slides, [ids[1].clone(), ids[0].clone()]);
    assert_eq!(of(&files, &ids[1]), before);
}

#[tokio::test]
async fn what_this_version_does_not_know_is_reported_and_kept() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("q.deck");
    let ids = deck(&engine(dir.path()), &folder, &["One"]).await;
    // A newer version wrote an element, a field and a file this one has never heard of.
    let file = folder.join(format!("slides/{}.html", ids[0]));
    let video = r#"<video id="e-v" data-zone="main" src="a.mp4" loop></video>"#;
    let written = read(&file).replace("<section", "<section data-mood=\"calm\"");
    std::fs::write(&file, written.replace("</section>", &format!("{video}\n</section>"))).unwrap();
    std::fs::write(folder.join("future.bin"), [0, 159, 146, 150]).unwrap();

    let engine = engine(dir.path());
    let opened = call(&engine, "open_deck", json!({"path": "q.deck"})).await;
    let problems = opened["slides"][0]["problems"].to_string();
    assert!(problems.contains("`video`"), "{opened}");

    // A tool cannot add another, inside a group either.
    let nested = json!([{"id": "g", "type": "group", "zone": "main", "children": [
        {"id": "e-w", "zone": "main", "type": "video", "src": "a.mp4"}]}]);
    let add = json!({"path": "q.deck", "slide": ids[0], "set": nested});
    let refused = send(&engine, "edit_slide", add).await;
    assert!(refused.to_string().contains("which decks do not have"), "{refused}");

    // Editing the title writes the slide again, with all of it still there.
    let all = call(&engine, "read_deck", json!({"path": "q.deck", "elements": true})).await;
    let title = all["slides"][0]["elements"][0]["id"].clone();
    call(
        &engine,
        "edit_slide",
        json!({"path": "q.deck", "slide": ids[0], "set": [
        {"id": title, "zone": "title", "type": "text", "text": "Changed"}]}),
    )
    .await;
    wait_for("the edit is saved", || read(&file).contains("Changed")).await;
    let after = read(&file);
    assert!(after.contains(video) && after.contains("data-mood=\"calm\""), "{after}");
    assert_eq!(std::fs::read(folder.join("future.bin")).unwrap(), [0, 159, 146, 150]);
}
