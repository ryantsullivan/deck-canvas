//! The deck module inside a real engine, driven over MCP the way Claude Code drives it.

use std::sync::Arc;
use std::time::Duration;

use canvas_engine::yrs::Transact;
use canvas_engine::{Engine, EngineConfig};
use deck_canvas::packs::Places;
use deck_canvas::{DeckModule, Packs, live};
use serde_json::{Value, json};

fn engine(root: &std::path::Path) -> Arc<Engine> {
    let mut config = EngineConfig::from_env("deck-canvas-test", "0.0.0", "test", 0);
    config.root = root.to_path_buf();
    config.state_dir = root.join(".deck-canvas");
    let packs = Packs::read(&Places {
        shipped: deck_canvas::packs::shipped(),
        own: vec![root.join("packs")],
        ..Places::default()
    });
    let fonts = packs.fonts();
    Engine::new(config, vec![Arc::new(DeckModule::new(root.to_path_buf(), packs))], fonts).unwrap()
}

async fn call(engine: &Arc<Engine>, name: &str, mut args: Value) -> Value {
    // Tests look into slides as data. What Claude reads by itself has tests of its own.
    match name {
        "read_slide" if args.get("data").is_none() => args["data"] = json!(true),
        "read_deck" if args.get("elements").is_none() => args["elements"] = json!(true),
        _ => {}
    }
    let message = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
    canvas_engine::mcp::handle(engine, message).await.unwrap()["result"].clone()
}

async fn wait_for(mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out");
}

#[tokio::test]
async fn a_new_deck_opens_lists_and_reads_as_an_outline() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());

    let made = call(&engine, "new_deck", json!({"path":"decks/q1.deck","title":"Q1 review"})).await;
    assert_eq!(made["isError"], false, "{made}");
    let out = &made["structuredContent"];
    assert!(out["link"].as_str().unwrap().contains("deck=deck%3Adecks/q1.deck"), "{out}");
    assert_eq!(out["slides"][0]["title"], "Q1 review");
    assert_eq!(out["slides"][0]["layout"], "cover");
    assert!(dir.path().join("decks/q1.deck/deck.json").is_file());

    let again = call(&engine, "new_deck", json!({"path":"decks/q1.deck","title":"Again"})).await;
    assert_eq!(again["isError"], true);

    let listed = call(&engine, "list_decks", json!({})).await;
    assert_eq!(listed["structuredContent"]["decks"], json!(["decks/q1.deck"]));

    let outline = call(&engine, "read_deck", json!({"path":"decks/q1.deck"})).await;
    let slide = &outline["structuredContent"]["slides"][0];
    assert_eq!(slide["n"], 1);
    assert_eq!(
        slide["elements"][0],
        json!({"id":"e-title","type":"text","zone":"title","text":"Q1 review"})
    );

    let missing = call(&engine, "open_deck", json!({"path":"decks/none.deck"})).await;
    assert_eq!(missing["isError"], true);
    assert!(missing["content"][0]["text"].as_str().unwrap().contains("new_deck"));
}

#[tokio::test]
async fn a_box_just_off_the_grid_is_named_when_it_is_placed() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"g.deck","title":"Grid"})).await;
    call(&engine, "set_mode", json!({"path":"g.deck","mode":"direct"})).await;
    let a = json!({"id":"a","type":"text","text":"A","box":{"x":0.64,"y":3.3,"w":3,"h":1}});
    let build = json!({"path":"g.deck","layout":"exhibit","elements":[a]});
    let made = call(&engine, "build_slide", build).await["structuredContent"].clone();
    assert!(made["offGrid"][0].as_str().unwrap().contains("left edge is at 0.64"), "{made}");
    assert_eq!(made["drawn"][0], "a 61,317 288x96 room 74 “A”");
    // It is said once: another edit of the slide leaves the box where it is.
    let b = json!({"id":"b","type":"text","text":"B","box":{"x":0.6,"y":5,"w":3,"h":1}});
    let edit = json!({"path":"g.deck","slide":made["slide"],"set":[b]});
    let edited = call(&engine, "edit_slide", edit).await["structuredContent"].clone();
    assert!(edited["drawn"].as_array().unwrap().len() == 2, "{edited}");
    assert!(edited.get("offGrid").is_none(), "{edited}");
}

#[tokio::test]
async fn an_argument_a_tool_does_not_have_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Q1 review"})).await;
    let edit = json!({"path":"q.deck","slide":1,"mode":"direct","text":"Q2 review"});
    let refused = call(&engine, "edit_slide", edit).await;
    assert_eq!(refused["isError"], true, "{refused}");
    let said = refused["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("has no `text`") && said.contains("`set`"), "{said}");
    let ask = json!({"path":"q.deck","slides":[{"title":"Q2 review"}],"mode":"suggest"});
    let refused = call(&engine, "set_storyline", ask).await;
    assert!(refused["content"][0]["text"].as_str().unwrap().contains("cannot be a suggestion"));
    let listed = call(&engine, "list_decks", json!({"folder":"decks"})).await;
    assert!(listed["content"][0]["text"].as_str().unwrap().contains("`everything`"));
}

#[tokio::test]
async fn canvas_edits_autosave_and_disk_edits_merge() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Plan"})).await;
    let live = engine.docs.open("deck:q.deck").await.unwrap();
    let slide = live::snapshot(live.doc()).unwrap().deck.slides[0].clone();

    // A page types speaker notes: they reach the disk half a second later.
    live::write_notes(&mut live.doc().transact_mut(), &slide, "Open with the ask.\n");
    let notes = dir.path().join(format!("q.deck/notes/{slide}.md"));
    wait_for(|| std::fs::read_to_string(&notes).is_ok_and(|t| t == "Open with the ask.\n")).await;

    // Claude's Edit tool changes the slide file: the live deck follows.
    let file = dir.path().join(format!("q.deck/slides/{slide}.html"));
    let text = std::fs::read_to_string(&file).unwrap().replace(">Plan<", ">Plan for Q2<");
    std::fs::write(&file, text).unwrap();
    wait_for(|| live::snapshot(live.doc()).unwrap().slides[&slide].title() == Some("Plan for Q2"))
        .await;
}

#[tokio::test]
async fn a_slide_embeds_in_another_canvas_and_names_its_views() {
    use canvas_engine::embed::EmbedRef;
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"decks/q1.deck","title":"Q1 & more"})).await;
    let slide = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();

    let reference = |view: Option<&str>| EmbedRef {
        kind: "deck".into(),
        src: "decks/q1.deck".into(),
        view: view.map(String::from),
    };
    // A frame wider than 16:9 centres the slide across it.
    let view = engine.embed(&reference(None), 400.0, 180.0).await;
    assert!(
        view.svg
            .starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"180\"")
    );
    assert!(view.svg.contains("<g transform=\"translate(40 0)\"><svg"), "{}", view.svg);
    assert!(view.svg.contains("Q1 &amp; more"));
    // The box that asks for a subtitle is only for the person on the canvas.
    assert!(!view.svg.contains("Subtitle"), "{}", view.svg);
    assert!(deck_export::embed::clean(&view.svg, "e").is_some());
    assert_eq!(view.title, "Q1 & more, slide 1: Q1 & more");
    assert_eq!(view.live, ["deck:decks/q1.deck"]);
    assert_eq!(engine.embed(&reference(Some(&slide)), 400.0, 180.0).await.svg, view.svg);

    // A missing slide or deck is a quiet placeholder that says why.
    let missing = engine.embed(&reference(Some("s-none")), 400.0, 180.0).await;
    assert!(missing.svg.contains("has no slide `s-none`"), "{}", missing.svg);

    let module = engine.module("deck").unwrap().clone();
    let views = module.embed_views(&engine, "decks/q1.deck").await.unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!((views[0].view.as_str(), views[0].title.as_str()), (slide.as_str(), "1. Q1 & more"));
}

fn png_size(result: &Value) -> (u32, u32) {
    use base64::Engine as _;
    let image =
        result["content"].as_array().unwrap().iter().find(|c| c["type"] == "image").unwrap();
    let png =
        base64::engine::general_purpose::STANDARD.decode(image["data"].as_str().unwrap()).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

#[tokio::test]
async fn look_draws_a_slide_an_element_and_the_embeds_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"a.deck","title":"Source deck"})).await;
    let first = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();

    let whole = call(&engine, "look", json!({"path":"a.deck","slide":1})).await;
    assert_eq!(whole["isError"], false, "{whole}");
    assert_eq!(png_size(&whole), (1280, 720));
    assert_eq!(whole["structuredContent"]["slide"], first.as_str());
    assert_eq!(whole["structuredContent"]["title"], "Source deck");

    let part =
        call(&engine, "look", json!({"path":"a.deck","slide":first,"element":"e-title","scale":2}))
            .await;
    let (w, h) = png_size(&part);
    assert!(w > h && w < 2560, "{w}x{h}");

    let wrong = call(&engine, "look", json!({"path":"a.deck","slide":3})).await;
    assert_eq!(wrong["isError"], true);
    assert!(wrong["content"][0]["text"].as_str().unwrap().contains("has 1 slides"));

    // A deck whose slide embeds the first deck's slide, and a sheet no canvas here can open.
    let b = dir.path().join("b.deck");
    std::fs::create_dir_all(b.join("slides")).unwrap();
    std::fs::write(
        b.join("deck.json"),
        r#"{"version":1,"title":"Host","pack":{"name":"neutral"},"slides":["s-host"]}"#,
    )
    .unwrap();
    std::fs::write(
        b.join("slides/s-host.json"),
        json!({"id":"s-host","layout":"blank","elements":[
            {"id":"e-deck","box":{"x":0.5,"y":0.5,"w":6.0,"h":3.375},"type":"embed","kind":"deck","src":"a.deck"},
            {"id":"e-sheet","box":{"x":7.0,"y":0.5,"w":5.0,"h":3.0},"type":"embed","kind":"sheet","src":"plan.sheet"},
            {"id":"e-chart","box":{"x":0.5,"y":4.2,"w":6.0,"h":3.0},"type":"chart","chart":"column","data":{"csv":"data/hours.csv"}},
            {"id":"e-away","box":{"x":14.0,"y":1.0,"w":2.0,"h":1.0},"type":"text","text":"Off the page"}
        ]})
        .to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(b.join("data")).unwrap();
    std::fs::write(b.join("data/hours.csv"), "Quarter,Hours\nQ1,300\nQ2,\"1,200\"\n").unwrap();
    let host = call(&engine, "look", json!({"path":"b.deck","slide":"s-host"})).await;
    assert_eq!(host["isError"], false, "{host}");
    assert_eq!(host["structuredContent"]["problems"], json!([]));
    assert_eq!(png_size(&host), (1280, 720));

    let chart = call(&engine, "look", json!({"path":"b.deck","slide":1,"element":"e-chart"})).await;
    assert_eq!(chart["isError"], false, "{chart}");
    let away = call(&engine, "look", json!({"path":"b.deck","slide":1,"element":"e-away"})).await;
    assert_eq!(away["isError"], true);
    assert!(away["content"][0]["text"].as_str().unwrap().contains("off the slide"));

    std::fs::remove_file(b.join("data/hours.csv")).unwrap();
    let missing = call(&engine, "look", json!({"path":"b.deck","slide":1})).await;
    let problems = missing["structuredContent"]["problems"].to_string();
    assert!(
        problems.contains("data/hours.csv") && problems.contains("could not be read"),
        "{problems}"
    );
}

#[tokio::test]
async fn a_storyline_becomes_slides_and_edits_touch_only_their_slide() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"p.deck","title":"Pilot"})).await;
    // These checks edit slides with content directly; the suggestion rule has its own test.
    call(&engine, "set_mode", json!({"path":"p.deck","mode":"direct"})).await;
    let cover = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();

    // The ghost deck: the cover keeps its content, two sketch slides are added.
    let story = call(
        &engine,
        "set_storyline",
        json!({"path":"p.deck","thought":" Claims can be paid in two days ","slides":[
            {"id": cover, "title": "Faster claims"},
            {"title": "Claims wait **nine days**"},
            {"title": "Fund the pilot", "layout": "divider"}
        ]}),
    )
    .await;
    assert_eq!(story["isError"], false, "{story}");
    let slides = story["structuredContent"]["slides"].as_array().unwrap().clone();
    assert_eq!(slides.len(), 3);
    assert_eq!(story["structuredContent"]["thought"], "Claims can be paid in two days");
    assert_eq!(slides[0]["title"], "Faster claims");
    assert_eq!(slides[2]["layout"], "divider");
    let why = slides[1]["id"].as_str().unwrap().to_string();
    let ask = slides[2]["id"].as_str().unwrap().to_string();

    // Leaving a slide out of the storyline is refused unless it is removed.
    let dropped = call(
        &engine,
        "set_storyline",
        json!({"path":"p.deck","slides":[{"id": cover, "title":"x"}]}),
    )
    .await;
    assert_eq!(dropped["isError"], true);
    assert!(dropped["content"][0]["text"].as_str().unwrap().contains("would drop out"));

    // Build a page, then patch one element by id.
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"p.deck","slide": why,"layout":"title-only",
        "elements":[
            {"id":"e-title","zone":"title","type":"text","text":"Claims wait **nine days**"},
            {"id":"e-body","zone":"main","type":"text","text":"- Two queues\n- Three re-keys"}
        ],
        "notes": "Open with the wait."}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    let problems = built["structuredContent"]["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{built}");
    assert!(problems[0].as_str().unwrap().contains("is one empty part"), "{built}");
    assert_eq!(built["structuredContent"]["notes"], true);

    let saved = |id: &str| dir.path().join(format!("p.deck/slides/{id}.html"));
    let (why_file, ask_file) = (saved(&why), saved(&ask));
    wait_for(|| std::fs::read_to_string(&why_file).is_ok_and(|t| t.contains("Three re-keys")))
        .await;
    let ask_before = std::fs::read(&ask_file).unwrap();
    let cover_before = std::fs::read(saved(&cover)).unwrap();

    let edited = call(
        &engine,
        "edit_slide",
        json!({"path":"p.deck","slide": 2,
        "set":[{"id":"e-body","zone":"main","type":"text","text":"- One queue"}]}),
    )
    .await;
    assert_eq!(edited["isError"], false, "{edited}");
    wait_for(|| std::fs::read_to_string(&why_file).is_ok_and(|t| t.contains("One queue"))).await;
    assert_eq!(std::fs::read(&ask_file).unwrap(), ask_before);
    assert_eq!(std::fs::read(saved(&cover)).unwrap(), cover_before);

    let bad = call(&engine, "edit_slide", json!({"path":"p.deck","slide": 2,
        "set":[{"id":"e-title","zone":"title","type":"text","text":"dup"},{"id":"e-title","zone":"main","type":"text","text":"dup"}]}))
    .await;
    assert_eq!(bad["isError"], true, "{bad}");
    let unknown = call(
        &engine,
        "build_slide",
        json!({"path":"p.deck","layout":"blank","elements":[{"id":"x","type":"hologram"}]}),
    )
    .await;
    assert!(unknown["content"][0]["text"].as_str().unwrap().contains("hologram"));

    // Order, copies, skips and notes.
    let copy = call(&engine, "duplicate_slide", json!({"path":"p.deck","slide": why})).await;
    let copy_id = copy["structuredContent"]["slide"].as_str().unwrap().to_string();
    assert_eq!(copy["structuredContent"]["n"], 3);
    assert_eq!(copy["structuredContent"]["notes"], true);
    let order = json!([ask, why, copy_id, cover]);
    let moved = call(&engine, "reorder_slides", json!({"path":"p.deck","order": order})).await;
    assert_eq!(moved["structuredContent"]["slides"][0]["id"], ask.as_str());
    let partial = call(&engine, "reorder_slides", json!({"path":"p.deck","order":[ask]})).await;
    assert_eq!(partial["isError"], true);
    let skipped = call(&engine, "skip_slide", json!({"path":"p.deck","slide": copy_id})).await;
    assert_eq!(skipped["structuredContent"]["skipped"], true);
    call(&engine, "set_notes", json!({"path":"p.deck","slide": why,"notes":""})).await;
    let by_title =
        call(&engine, "read_slide", json!({"path":"p.deck","slide":"fund the PILOT"})).await;
    assert_eq!(by_title["structuredContent"]["n"], 1, "{by_title}");
    let twice =
        call(&engine, "read_slide", json!({"path":"p.deck","slide":"Claims wait nine days"})).await;
    assert!(twice["content"][0]["text"].as_str().unwrap().contains("2 slides are titled"));
    let read = call(&engine, "read_slide", json!({"path":"p.deck","slide": why})).await;
    assert_eq!(read["structuredContent"]["notes"], Value::Null);
    assert_eq!(read["structuredContent"]["slide"]["elements"][1]["text"], "- One queue");

    // Removing a slide in the storyline deletes its file on save.
    let removed = call(&engine, "set_storyline", json!({"path":"p.deck",
        "slides":[{"id": ask, "title":"Fund the pilot"},{"id": why, "title":"Claims wait **nine days**"},{"id": cover, "title":"Faster claims"}],
        "remove":[copy_id.clone()]}))
    .await;
    assert_eq!(removed["isError"], false, "{removed}");
    let copy_file = saved(&copy_id);
    wait_for(|| !copy_file.exists()).await;
}

#[tokio::test]
async fn build_tools_refuse_before_writing_and_reach_into_groups() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"g.deck","title":"Groups"})).await;
    // These checks edit slides with content directly; the suggestion rule has its own test.
    call(&engine, "set_mode", json!({"path":"g.deck","mode":"direct"})).await;
    let cover = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();
    let story = call(
        &engine,
        "set_storyline",
        json!({"path":"g.deck","slides":[{"id": cover, "title":"Groups"},{"title":"Second"}]}),
    )
    .await;
    let second = story["structuredContent"]["slides"][1]["id"].as_str().unwrap().to_string();

    // A slide both listed and removed is refused with the deck untouched.
    let both = call(
        &engine,
        "set_storyline",
        json!({"path":"g.deck",
        "slides":[{"id": cover, "title":"Groups"},{"id": second, "title":"Second"}],
        "remove":[cover.clone(), second.clone()]}),
    )
    .await;
    assert_eq!(both["isError"], true, "{both}");
    let outline = call(&engine, "read_deck", json!({"path":"g.deck"})).await;
    assert_eq!(outline["structuredContent"]["slides"].as_array().unwrap().len(), 2, "{outline}");

    // Element ids must be plain, inside groups too.
    let slashed = call(&engine, "build_slide", json!({"path":"g.deck","slide": second,"layout":"blank",
        "elements":[{"id":"g","zone":"main","type":"group","children":[{"id":"a/b","zone":"main","type":"text","text":"x"}]}]}))
    .await;
    assert_eq!(slashed["isError"], true, "{slashed}");
    assert!(slashed["content"][0]["text"].as_str().unwrap().contains("not plain"));

    // A title inside a group is the one a new storyline title rewrites.
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"g.deck","slide": second,"layout":"title-only",
        "elements":[{"id":"g","zone":"main","type":"group","children":[
            {"id":"t","zone":"title","type":"text","text":"Second"},
            {"id":"b","zone":"main","type":"text","text":"Body"}]}]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    call(
        &engine,
        "set_storyline",
        json!({"path":"g.deck",
        "slides":[{"id": cover, "title":"Groups"},{"id": second, "title":"Renamed"}]}),
    )
    .await;
    let read = call(&engine, "read_slide", json!({"path":"g.deck","slide": second})).await;
    let elements = read["structuredContent"]["slide"]["elements"].as_array().unwrap().clone();
    assert_eq!(elements.len(), 1, "{read}");
    assert_eq!(elements[0]["children"][0]["text"], "Renamed");

    // edit_slide replaces and removes group children by id.
    let edited = call(
        &engine,
        "edit_slide",
        json!({"path":"g.deck","slide": second,
        "set":[{"id":"b","zone":"main","type":"text","text":"New body"}],"remove":["t"]}),
    )
    .await;
    assert_eq!(edited["isError"], false, "{edited}");
    let read = call(&engine, "read_slide", json!({"path":"g.deck","slide": second})).await;
    let elements = read["structuredContent"]["slide"]["elements"].as_array().unwrap().clone();
    assert_eq!(elements.len(), 1, "{read}");
    assert_eq!(
        elements[0]["children"],
        json!([{"id":"b","zone":"main","type":"text","text":"New body"}])
    );
}

#[tokio::test]
async fn check_reports_findings_and_guards_approval() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"c.deck","title":"Checks"})).await;
    let long = "word ".repeat(1200);
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"c.deck","layout":"title-only",
        "elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
            {"id":"b","zone":"main","type":"text","text": long},
            {"id":"p","zone":"footnote","type":"placeholder","text":"Source to come"}]}),
    )
    .await;
    let slide = built["structuredContent"]["slide"].as_str().unwrap().to_string();

    let report = call(&engine, "check", json!({"path":"c.deck"})).await;
    assert_eq!(report["isError"], false, "{report}");
    let report = &report["structuredContent"];
    assert_eq!(report["review"], "draft");
    assert!(report["errors"].as_u64().unwrap() >= 1, "{report}");
    let first = &report["findings"][0];
    assert_eq!(first["rule"], "fit");
    assert_eq!(first["element"], "b");
    assert_eq!(report["slides"].as_array().unwrap().len(), 2);
    let one = call(&engine, "check", json!({"path":"c.deck","slide": 2})).await;
    assert_eq!(one["structuredContent"]["slides"].as_array().unwrap().len(), 1);

    let refused =
        call(&engine, "set_review_state", json!({"path":"c.deck","state":"approved"})).await;
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused["content"][0]["text"].as_str().unwrap().contains("not approved"));

    // Skipped slides do not hold approval back.
    call(&engine, "skip_slide", json!({"path":"c.deck","slide": slide})).await;
    let approved =
        call(&engine, "set_review_state", json!({"path":"c.deck","state":"approved"})).await;
    assert_eq!(approved["isError"], false, "{approved}");
    let outline = call(&engine, "check", json!({"path":"c.deck"})).await;
    assert_eq!(outline["structuredContent"]["review"], "approved");
    let bad = call(&engine, "set_review_state", json!({"path":"c.deck","state":"done"})).await;
    assert_eq!(bad["isError"], true);

    // Any later change sends an approved deck back to review.
    call(&engine, "set_notes", json!({"path":"c.deck","slide": 1,"notes":"Open with the ask."}))
        .await;
    let after = call(&engine, "check", json!({"path":"c.deck"})).await;
    assert_eq!(after["structuredContent"]["review"], "inReview");
}

#[tokio::test]
async fn export_writes_pptx_and_png_to_build_and_stops_on_leaks() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"decks/e.deck","title":"Exports"})).await;
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"decks/e.deck","layout":"exhibit",
        "elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
            {"id":"c","zone":"main","type":"chart","chart":"column","source":"Claims system",
             "data":{"rows":[["Quarter","Days"],["Q1",9],["Q2",7]]}},
            {"id":"p","zone":"footnote","type":"placeholder","text":"Q3 to come"}]}),
    )
    .await;
    let second = built["structuredContent"]["slide"].as_str().unwrap().to_string();
    let third = call(
        &engine,
        "build_slide",
        json!({"path":"decks/e.deck","layout":"title-only",
        "elements":[{"id":"t","zone":"title","type":"text","text":"Kept out"}]}),
    )
    .await;
    let third = third["structuredContent"]["slide"].as_str().unwrap().to_string();
    call(&engine, "skip_slide", json!({"path":"decks/e.deck","slide": third})).await;

    let pptx = call(&engine, "export", json!({"path":"decks/e.deck","format":"pptx"})).await;
    assert_eq!(pptx["isError"], false, "{pptx}");
    let out = &pptx["structuredContent"];
    assert_eq!(out["file"], "build/decks/e.pptx");
    assert_eq!(out["slides"], 2, "the skipped slide drops out");
    assert_eq!(out["warnings"][0]["rule"], "placeholder");
    let bytes = std::fs::read(dir.path().join("build/decks/e.pptx")).unwrap();
    assert!(bytes.starts_with(b"PK"));
    assert_eq!(std::fs::read_to_string(dir.path().join("build/.gitignore")).unwrap(), "*\n");

    let png =
        call(&engine, "export", json!({"path":"decks/e.deck","format":"png","slide": 2})).await;
    assert_eq!(png["isError"], false, "{png}");
    let file = png["structuredContent"]["file"].as_str().unwrap().to_string();
    assert_eq!(file, format!("build/decks/e.{second}.png"));
    let png = std::fs::read(dir.path().join(&file)).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 1920);

    let pdf = call(&engine, "export", json!({"path":"decks/e.deck","format":"pdf"})).await;
    assert_eq!(pdf["isError"], false, "{pdf}");
    assert_eq!(pdf["structuredContent"]["file"], "build/decks/e.pdf");
    let pdf = std::fs::read(dir.path().join("build/decks/e.pdf")).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-") && text.contains("/Count 2"), "two shown slides");
    assert!(text.contains("/FontFile2"), "the pack's font is embedded");

    call(
        &engine,
        "set_notes",
        json!({"path":"decks/e.deck","slide": second,"notes":"Lead with **nine days**."}),
    )
    .await;
    let html = call(&engine, "export", json!({"path":"decks/e.deck","format":"html"})).await;
    assert_eq!(html["isError"], false, "{html}");
    let html = std::fs::read_to_string(dir.path().join("build/decks/e.html")).unwrap();
    assert_eq!(html.matches("<section class=\"slide").count(), 2);
    assert_eq!(html.matches("@font-face").count(), 2, "Inter regular and bold");
    assert!(html.contains("<p>Lead with <strong>nine days</strong>.</p>"));

    call(&engine, "new_deck", json!({"path":"decks/t.deck","title":"Titles"})).await;
    // A title the layout leaves off the page still names the slide in the HTML, so it is scanned.
    let hidden = call(
        &engine,
        "build_slide",
        json!({"path":"decks/t.deck","layout":"blank",
        "elements":[{"id":"t","zone":"title","type":"text","text":"From /home/pat/y"}]}),
    )
    .await;
    assert_eq!(hidden["isError"], false, "{hidden}");
    let titled = call(&engine, "export", json!({"path":"decks/t.deck","format":"html"})).await;
    assert!(
        titled["content"][0]["text"].as_str().unwrap().contains("The title of slide"),
        "{titled}"
    );

    // A local path in the speaker notes stops a pptx export, and nothing is written.
    std::fs::remove_file(dir.path().join("build/decks/e.pptx")).unwrap();
    let root = dir.path().display().to_string();
    call(
        &engine,
        "set_notes",
        json!({"path":"decks/e.deck","slide": second,
        "notes": format!("Data in {root}/claims.csv")}),
    )
    .await;
    let stopped = call(&engine, "export", json!({"path":"decks/e.deck","format":"pptx"})).await;
    assert_eq!(stopped["isError"], true, "{stopped}");
    assert!(stopped["content"][0]["text"].as_str().unwrap().contains("local path"));
    assert!(!dir.path().join("build/decks/e.pptx").exists());
    let titled =
        call(&engine, "new_deck", json!({"path":"decks/u.deck","title":"From /home/pat/x"})).await;
    assert_eq!(titled["isError"], false);
    let pdf = call(&engine, "export", json!({"path":"decks/u.deck","format":"pdf"})).await;
    assert!(pdf["content"][0]["text"].as_str().unwrap().contains("title"), "{pdf}");
    let bad = call(&engine, "export", json!({"path":"decks/e.deck","format":"key"})).await;
    assert_eq!(bad["isError"], true);

    // What another canvas draws into an embed is scanned before it goes into a picture.
    let other =
        call(&engine, "new_deck", json!({"path":"decks/f.deck","title":"From /home/pat/notes"}))
            .await;
    let cover = other["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();
    let with_embed = call(
        &engine,
        "build_slide",
        json!({"path":"decks/e.deck","layout":"blank",
        "elements":[{"id":"m","box":{"x":1,"y":1,"w":6,"h":3.4},"type":"embed","kind":"deck",
                     "src":"decks/f.deck","view": cover}]}),
    )
    .await;
    let n = with_embed["structuredContent"]["n"].clone();
    let drawn =
        call(&engine, "export", json!({"path":"decks/e.deck","format":"png","slide": n})).await;
    assert_eq!(drawn["isError"], true, "{drawn}");
    assert!(drawn["content"][0]["text"].as_str().unwrap().contains("The embed `m`"), "{drawn}");
}

#[tokio::test]
async fn a_picture_is_drawn_described_and_written_with_its_vectors() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"p.deck","title":"Pictures"})).await;
    let assets = dir.path().join("p.deck/assets");
    std::fs::create_dir_all(&assets).unwrap();
    let mark = |text: &str| {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><!-- {text} --><rect width="40" height="20" fill="#c00000"/></svg>"##
        )
    };
    std::fs::write(assets.join("mark.svg"), mark("Larkspur")).unwrap();
    let build = json!({"path":"p.deck","layout":"blank","elements":[
        {"id":"m","box":{"x":1,"y":1,"w":4,"h":4},"type":"image","src":"assets/mark.svg","alt":"Mark"},
        {"id":"x","box":{"x":7,"y":1,"w":4,"h":4},"type":"image","src":"assets/gone.png","alt":""}]});
    // A picture that is not there is refused as it is written, and named when it goes later.
    let refused = call(&engine, "build_slide", build.clone()).await;
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused.to_string().contains("`assets/gone.png` could not be read"), "{refused}");
    let gone = assets.join("gone.png");
    image::RgbaImage::new(8, 4).save(&gone).unwrap();
    let built = call(&engine, "build_slide", build).await;
    let n = built["structuredContent"]["n"].clone();
    std::fs::remove_file(&gone).unwrap();

    let png = call(&engine, "look", json!({"path":"p.deck","slide": n,"element":"m"})).await;
    assert_eq!(png["isError"], false, "{png}");
    let found = call(&engine, "check", json!({"path":"p.deck","slide": n})).await;
    let rules: Vec<&str> = found["structuredContent"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["rule"].as_str())
        .collect();
    assert!(rules.contains(&"image") && !rules.contains(&"alt"), "{found}");

    let out = call(&engine, "export", json!({"path":"p.deck","format":"pptx"})).await;
    assert_eq!(out["isError"], false, "{out}");
    let bytes = std::fs::read(dir.path().join("build/p.pptx")).unwrap();
    let names = String::from_utf8_lossy(&bytes);
    for part in ["ppt/media/image1.png", "ppt/media/image1.svg"] {
        assert!(names.contains(part), "{part}");
    }

    // A kind neither PDF nor PowerPoint takes goes in as a PNG; a damaged file is told apart.
    let mut webp = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(8, 4).write_to(&mut webp, image::ImageFormat::WebP).unwrap();
    std::fs::write(assets.join("gone.png"), webp.get_ref()).unwrap();
    let pdf = call(&engine, "export", json!({"path":"p.deck","format":"pdf"})).await;
    assert_eq!(pdf["isError"], false, "{pdf}");
    std::fs::write(assets.join("gone.png"), &webp.get_ref()[..40]).unwrap();
    let found = call(&engine, "check", json!({"path":"p.deck","slide": n})).await;
    assert!(found.to_string().contains("is damaged"), "{found}");

    // Also when a photo inside means PDF gets it as a PNG.
    let path = r#"--><image width="4" height="4"/><!-- /home/pat/brand/mark.svg"#;
    std::fs::write(assets.join("mark.svg"), mark(path)).unwrap();
    for format in ["pptx", "pdf"] {
        let out = call(&engine, "export", json!({"path":"p.deck","format": format})).await;
        assert!(out["content"][0]["text"].as_str().unwrap().contains("`assets/mark.svg`"), "{out}");
    }
}

#[tokio::test]
async fn requests_wait_on_claude_until_answered() {
    use deck_model::comments::Thread;
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"r.deck","title":"Requests"})).await;
    let cover = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();

    // The canvas writes an Ask AI thread into the live deck.
    let ask: Thread = serde_json::from_value(json!({"id":"t-1","anchor":{"slide": cover,"element":"e-title","quote":"Requests"},
        "comments":[{"id":"c-1","author":{"kind":"person","name":"Pat"},"body":"Make this an action title",
                     "createdAt":"2026-12-21T10:00:00Z","toClaude":true}]}))
    .unwrap();
    let live = engine.docs.open(&canvas_engine::doc_key("deck", "r.deck")).await.unwrap();
    live::write_thread(&mut live.doc().transact_mut(), &ask);

    let feedback = call(&engine, "get_feedback", json!({})).await;
    assert_eq!(feedback["isError"], false, "{feedback}");
    let req = &feedback["structuredContent"]["requests"][0];
    assert_eq!(
        (req["deck"].as_str(), req["thread"].as_str(), req["n"].as_u64()),
        (Some("r.deck"), Some("t-1"), Some(1))
    );
    assert_eq!(req["elements"], json!(["e-title"]));
    assert_eq!(req["quote"], "Requests");

    // The page says that Claude has it.
    let seen = || {
        use canvas_engine::yrs::{Map, ReadTxn};
        let txn = live.doc().transact();
        txn.get_map("claude").and_then(|m| m.get(&txn, "seen/t-1")).map(|v| v.to_string(&txn))
    };
    assert_eq!(seen().as_deref(), Some("c-1"));

    let first = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":1})).await;
    assert_eq!(first["structuredContent"]["count"], 1);
    let again = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":1})).await;
    assert_eq!(again["structuredContent"]["timedOut"], true, "handed out once");

    let replied =
        call(&engine, "reply", json!({"path":"r.deck","thread":"t-1","body":"Retitled it."})).await;
    assert_eq!(replied["isError"], false, "{replied}");
    assert_eq!(
        call(&engine, "get_feedback", json!({"path":"r.deck"})).await["structuredContent"]["count"],
        0
    );
    let comments = dir.path().join("r.deck/comments.json");
    wait_for(|| std::fs::read_to_string(&comments).is_ok_and(|t| t.contains("Retitled it."))).await;

    // A person's answer written on disk (a git pull, or the Edit tool) wakes the thread again.
    let mut file: Value =
        serde_json::from_str(&std::fs::read_to_string(&comments).unwrap()).unwrap();
    file["threads"][0]["comments"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"c-9","author":{"kind":"person","name":"Pat"},
        "body":"Shorter, please","createdAt":"2026-12-21T11:00:00Z"}));
    std::fs::write(&comments, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
    let woke = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":5})).await;
    assert_eq!(woke["structuredContent"]["count"], 1, "{woke}");
    assert_eq!(seen().as_deref(), Some("c-9"));
    assert_eq!(woke["structuredContent"]["requests"][0]["comments"][2]["body"], "Shorter, please");

    let resolved = call(&engine, "resolve", json!({"path":"r.deck","thread":"t-1"})).await;
    assert_eq!(resolved["structuredContent"]["status"], "resolved");
    assert_eq!(seen(), None, "opened again it is a new question");
    let missing = call(&engine, "reply", json!({"path":"r.deck","thread":"t-9","body":"x"})).await;
    assert_eq!(missing["isError"], true);

    // A deck nobody has open is read from its folder.
    std::fs::create_dir_all(dir.path().join("closed.deck/slides")).unwrap();
    std::fs::write(
        dir.path().join("closed.deck/deck.json"),
        r#"{"version":1,"title":"Closed","pack":{"name":"neutral"},"slides":[]}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("closed.deck/comments.json"), r#"{"version":1,"threads":[{"id":"t-2","anchor":{"slide":"s-x"},
        "comments":[{"id":"c","author":{"kind":"person","name":"Lee"},"body":"@claude add a source","createdAt":"2026-12-21T09:00:00Z"}]}]}"#).unwrap();
    let all = call(&engine, "get_feedback", json!({})).await;
    let decks: Vec<&str> = all["structuredContent"]["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["deck"].as_str().unwrap())
        .collect();
    assert_eq!(decks, vec!["closed.deck"], "{all}");

    // A broken comments file is reported, not skipped quietly, and hides no other deck.
    std::fs::create_dir_all(dir.path().join("broken.deck")).unwrap();
    std::fs::write(
        dir.path().join("broken.deck/deck.json"),
        r#"{"version":1,"title":"B","pack":{"name":"neutral"},"slides":[]}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("broken.deck/comments.json"), "{ <<<<<<<").unwrap();
    let all = call(&engine, "get_feedback", json!({})).await;
    assert_eq!(all["structuredContent"]["count"], 1, "{all}");
    assert!(
        all["structuredContent"]["problems"][0].as_str().unwrap().contains("broken.deck"),
        "{all}"
    );
    let refused =
        call(&engine, "reply", json!({"path":"broken.deck","thread":"t-1","body":"x"})).await;
    assert!(
        refused["content"][0]["text"].as_str().unwrap().contains("not valid JSON"),
        "{refused}"
    );

    // A request handed out while its text was still being typed comes back once it changes.
    let mut typing: Thread = serde_json::from_value(json!({"id":"t-3","anchor":{"slide": cover},
        "comments":[{"id":"c-1","author":{"kind":"person","name":"Pat"},"body":"Make th","createdAt":"2026-12-21T12:00:00Z","toClaude":true}]}))
    .unwrap();
    live::write_thread(&mut live.doc().transact_mut(), &typing);
    let early = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":1})).await;
    assert_eq!(early["structuredContent"]["count"], 1);
    typing.comments[0].body = "Make this a waterfall".into();
    live::write_thread(&mut live.doc().transact_mut(), &typing);
    let full = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":1})).await;
    assert_eq!(
        full["structuredContent"]["requests"][0]["comments"][0]["body"],
        "Make this a waterfall"
    );
}

/// The threads that the listening hook would wake Claude for.
fn posted(root: &std::path::Path) -> Vec<String> {
    use deck_canvas::posted::{PostedFile, posted_file};
    use deck_canvas::process::Process;
    let file = posted_file(&root.join(".deck-canvas"), &Process::claude().unwrap());
    let file: PostedFile = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(file.pid, std::process::id());
    file.requests.into_iter().map(|r| r.thread).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_requests_from_the_page_that_no_tool_gave_out_wake_claude() {
    use deck_model::comments::{Comment, Status, Thread};
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"r.deck","title":"Requests"})).await;
    let cover = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();
    let live = engine.docs.open(&canvas_engine::doc_key("deck", "r.deck")).await.unwrap();
    assert!(posted(dir.path()).is_empty());

    let said = |id: &str, body: &str, to_claude: bool| -> Comment {
        serde_json::from_value(json!({"id":id,"author":{"kind":"person","name":"Pat"},"body":body,
            "createdAt":"2026-12-21T10:00:00Z","toClaude":to_claude}))
        .unwrap()
    };
    let thread = |id: &str, comments: Vec<Comment>| -> Thread {
        serde_json::from_value(json!({"id":id,"anchor":{"slide": cover},"comments":comments}))
            .unwrap()
    };
    let write = |t: &Thread| live::write_thread(&mut live.doc().transact_mut(), t);
    let now = |id: &str| live::snapshot(live.doc()).unwrap().threads.get(id).cloned();

    // One from a git pull waits for the person's next prompt.
    let pulled = json!({"version":1,"threads":[thread("t-0", vec![said("c-0", "Pulled", true)])]});
    std::fs::write(dir.path().join("r.deck/comments.json"), pulled.to_string()).unwrap();
    wait_for(|| now("t-0").is_some()).await;
    // A note between people is not for Claude, and one sent to Claude is.
    write(&thread("t-1", vec![said("c-1", "Nice", false)]));
    write(&thread("t-2", vec![said("c-2", "Cut this to one line", true)]));
    wait_for(|| !posted(dir.path()).is_empty()).await;
    assert_eq!(posted(dir.path()), ["t-2"], "only the page's own, to Claude");
    let list = call(&engine, "get_feedback", json!({})).await["structuredContent"].take();
    let from: Vec<_> = list["requests"].as_array().unwrap().iter().collect();
    let from = from.iter().map(|r| (r["thread"].as_str().unwrap(), r["from_page"] == true));
    assert_eq!(
        from.collect::<std::collections::BTreeMap<_, _>>(),
        [("t-0", false), ("t-2", true)].into()
    );
    assert!(posted(dir.path()).is_empty(), "Claude has it already");

    // A reply under Claude's answer waits again.
    call(&engine, "reply", json!({"path":"r.deck","thread":"t-2","body":"Done."})).await;
    let mut answered = now("t-2").unwrap();
    answered.comments.push(said("c-3", "Shorter still", false));
    write(&answered);
    wait_for(|| posted(dir.path()) == ["t-2"]).await;
    call(&engine, "reply", json!({"path":"r.deck","thread":"t-2","body":"Shorter."})).await;
    wait_for(|| posted(dir.path()).is_empty()).await;

    // One that await_requests hands over does not wake Claude as well.
    let waits = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":10}));
    let asks = async {
        tokio::time::sleep(Duration::from_millis(700)).await;
        write(&thread("t-3", vec![said("c-4", "@claude add a source", false)]));
    };
    // The pulled one is handed over first, so ask for it before.
    call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":1})).await;
    let (got, ()) = tokio::join!(waits, asks);
    assert_eq!(got["structuredContent"]["requests"][0]["thread"], "t-3", "{got}");
    let saved = dir.path().join("r.deck/comments.json");
    wait_for(|| std::fs::read_to_string(&saved).is_ok_and(|t| t.contains("add a source"))).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(posted(dir.path()).is_empty());

    // A save that stops halfway, here at `deck.json`, does not lose one.
    let (deck, aside) = (dir.path().join("r.deck/deck.json"), dir.path().join("aside.json"));
    std::fs::rename(&deck, &aside).unwrap();
    std::fs::create_dir(&deck).unwrap();
    write(&thread("t-4", vec![said("c-5", "Add a date", true)]));
    wait_for(|| std::fs::read_to_string(&saved).is_ok_and(|t| t.contains("Add a date"))).await;
    std::fs::remove_dir(&deck).unwrap();
    std::fs::rename(&aside, &deck).unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(posted(dir.path()), ["t-4"]);
    call(&engine, "get_feedback", json!({})).await;

    // One closed and opened again is a request again.
    let mut again = now("t-3").unwrap();
    again.status = Status::Resolved;
    write(&again);
    wait_for(|| std::fs::read_to_string(&saved).is_ok_and(|t| t.contains("resolved"))).await;
    again.status = Status::Open;
    write(&again);
    wait_for(|| posted(dir.path()) == ["t-3"]).await;
    let got = call(&engine, "await_requests", json!({"path":"r.deck","timeout_sec":1})).await;
    assert_eq!(got["structuredContent"]["requests"][0]["thread"], "t-3", "{got}");
}

#[tokio::test]
async fn data_selection_and_deck_copies() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Data"})).await;
    // These checks edit slides with content directly; the suggestion rule has its own test.
    call(&engine, "set_mode", json!({"path":"d.deck","mode":"direct"})).await;
    let built = call(&engine, "build_slide", json!({"path":"d.deck","layout":"exhibit","elements":[
        {"id":"t","zone":"title","type":"text","text":"Hours fall"},
        {"id":"c","zone":"main","type":"chart","chart":"column","source":"Study","data":{"rows":[["Q","H"],["Q1",1]]}},
        {"id":"tb","box":{"x":1,"y":6,"w":4,"h":1},"type":"table","rows":[["A"]]}]}))
    .await;
    assert_eq!(built["isError"], false, "{built}");

    let set = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"c","rows":[["Q","H"],["Q1",4],["Q2",6]]}),
    )
    .await;
    assert_eq!(set["isError"], false, "{set}");
    let read = call(&engine, "read_slide", json!({"path":"d.deck","slide":2})).await;
    assert_eq!(
        read["structuredContent"]["slide"]["elements"][1]["data"]["rows"][2],
        json!(["Q2", 6])
    );
    let bad = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"c","rows":[["Q","H"]]}),
    )
    .await;
    assert_eq!(bad["isError"], true, "a header alone is refused");
    std::fs::create_dir_all(dir.path().join("d.deck/data")).unwrap();
    std::fs::write(dir.path().join("d.deck/data/h.csv"), "Q,H\nQ1,3\n").unwrap();
    let csv = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"c","csv":"data/h.csv"}),
    )
    .await;
    assert_eq!(csv["isError"], false, "{csv}");
    let missing = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"c","csv":"data/none.csv"}),
    )
    .await;
    assert_eq!(missing["isError"], true);
    let table = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"tb","rows":[["Team","Hours"],["Intake",12]]}),
    )
    .await;
    assert_eq!(table["isError"], false, "{table}");
    let read = call(&engine, "read_slide", json!({"path":"d.deck","slide":2})).await;
    assert_eq!(
        read["structuredContent"]["slide"]["elements"][2]["rows"][1],
        json!(["Intake", "12"])
    );
    let text =
        call(&engine, "set_data", json!({"path":"d.deck","slide":2,"element":"t","rows":[["x"]]}))
            .await;
    assert!(text["content"][0]["text"].as_str().unwrap().contains("has no data"));

    // The canvas shares its selection through awareness.
    let none = call(&engine, "get_selection", json!({})).await;
    assert_eq!(none["structuredContent"]["selection"], Value::Null);
    let live = engine.docs.open(&canvas_engine::doc_key("deck", "d.deck")).await.unwrap();
    let slide = read["structuredContent"]["slide"]["id"].as_str().unwrap().to_string();
    live.awareness()
        .set_local_state(json!({"selection":{"slide": slide,"elements":["c"],"quote":null,"at":5}}))
        .unwrap();
    let sel = call(&engine, "get_selection", json!({})).await;
    assert_eq!(sel["structuredContent"]["n"], 2, "{sel}");
    assert_eq!(sel["structuredContent"]["elements"][0]["id"], "c");

    // A copy keeps slides, notes and data, but not comments.
    std::fs::write(dir.path().join("d.deck/comments.json"), r#"{"version":1,"threads":[]}"#)
        .unwrap();
    let copy = call(
        &engine,
        "duplicate_deck",
        json!({"path":"d.deck","to":"copies/e.deck","title":"Data, again"}),
    )
    .await;
    assert_eq!(copy["isError"], false, "{copy}");
    assert_eq!(copy["structuredContent"]["title"], "Data, again");
    assert_eq!(copy["structuredContent"]["slides"].as_array().unwrap().len(), 2);
    assert!(dir.path().join("copies/e.deck/data/h.csv").exists());
    assert!(!dir.path().join("copies/e.deck/comments.json").exists());
    let again =
        call(&engine, "duplicate_deck", json!({"path":"d.deck","to":"copies/e.deck"})).await;
    assert_eq!(again["isError"], true);
    let nested =
        call(&engine, "duplicate_deck", json!({"path":"d.deck","to":"d.deck/v2.deck"})).await;
    assert_eq!(nested["isError"], true);
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("out")).unwrap();
        let to = json!({"path":"d.deck","to":"out/x.deck"});
        let linked = call(&engine, "duplicate_deck", to).await;
        let said = linked["content"][0]["text"].as_str().unwrap();
        assert!(said.contains("outside the project"), "{linked}");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }
    let ragged = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"tb","rows":[["A","B"],["1"]]}),
    )
    .await;
    assert_eq!(ragged["isError"], false, "{ragged}");
    let read = call(&engine, "read_slide", json!({"path":"d.deck","slide":2})).await;
    let tb = read["structuredContent"]["slide"]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "tb")
        .unwrap()
        .clone();
    assert_eq!(tb["rows"][1], json!(["1", ""]), "{tb}");
    for rows in [json!([]), json!([[]])] {
        let empty = call(
            &engine,
            "set_data",
            json!({"path":"d.deck","slide":2,"element":"tb","rows": rows}),
        )
        .await;
        assert_eq!(empty["isError"], true, "{empty}");
    }
    let flat = call(
        &engine,
        "set_data",
        json!({"path":"d.deck","slide":2,"element":"c","rows":[["Q","H"],"Q1,4"]}),
    )
    .await;
    assert!(flat["content"][0]["text"].as_str().unwrap().contains("list of cells"), "{flat}");
}

#[tokio::test]
async fn a_diagram_module_draws_and_reports_its_problems() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"g.deck","title":"Flow"})).await;
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"g.deck","layout":"exhibit","elements":[
        {"id":"t","zone":"title","type":"text","text":"Approvals take most of the week"},
        {"id":"d","zone":"main","type":"diagram","module":"flow","rows":"data/steps.csv"}]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    let deck = dir.path().join("g.deck");
    std::fs::create_dir_all(deck.join("diagrams")).unwrap();
    std::fs::create_dir_all(deck.join("data")).unwrap();
    std::fs::write(deck.join("data/steps.csv"), "Step,Days\nIntake,1\nApprovals,4\n").unwrap();
    let module = r#"export default function Flow({ rows, tokens }) {
  return (
    <svg viewBox="0 0 960 300">
      <g id="intake" anchor="Intake">
        <rect x={40} y={110} width={240} height={90} rx={10} fill={tokens.accent} />
        <text id="intake-label" x={160} y={150} textAnchor="middle" fill={tokens.background} fontSize={22} fontWeight="bold">{rows[1][0]}</text>
        <text id="intake-days" x={160} y={180} textAnchor="middle" fill={tokens.background} fontSize={18}>{rows[1][1] + " day"}</text>
      </g>
      <g id="handoff" anchor="Hand-off">
        <line x1={280} y1={155} x2={440} y2={155} stroke={tokens.muted} strokeWidth={3} markerEnd="arrow" />
      </g>
      <g id="approvals" anchor="Approvals lane">
        <rect x={440} y={60} width={480} height={190} rx={10} fill="none" stroke={tokens.structure} strokeWidth={2} strokeDasharray="6 4" />
        <text id="approvals-label" x={680} y={140} textAnchor="middle" fontSize={22} fontWeight="bold">Approvals</text>
        <text id="approvals-days" x={680} y={175} textAnchor="middle" fontSize={18}>{rows[2][1] + " days"}{"\n"}three sign-offs</text>
      </g>
    </svg>
  );
}
"#;
    std::fs::write(deck.join("diagrams/flow.jsx"), module).unwrap();
    let look = call(&engine, "look", json!({"path":"g.deck","slide":2})).await;
    assert_eq!(look["isError"], false, "{look}");
    assert_eq!(look["structuredContent"]["problems"], json!([]), "{look}");
    if let Ok(out) = std::env::var("DIAGRAM_PNG") {
        let data =
            look["content"].as_array().unwrap().iter().find(|c| c["type"] == "image").unwrap();
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD
            .decode(data["data"].as_str().unwrap())
            .unwrap();
        std::fs::write(out, png).unwrap();
    }

    std::fs::write(
        deck.join("diagrams/flow.jsx"),
        module.replace("{tokens.accent}", "\"#ff0000\""),
    )
    .unwrap();
    let broken = call(&engine, "look", json!({"path":"g.deck","slide":2})).await;
    let problems = broken["structuredContent"]["problems"].to_string();
    assert!(problems.contains("line 5") && problems.contains("tokens.accent"), "{problems}");
    let checked = call(&engine, "check", json!({"path":"g.deck"})).await;
    assert!(checked.to_string().contains("fix its module"), "{checked}");
}

#[tokio::test]
async fn draw_checks_first_keeps_drafts_and_edits_by_label() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"h.deck","title":"Flow"})).await;
    call(
        &engine,
        "build_slide",
        json!({"path":"h.deck","layout":"exhibit","elements":[
        {"id":"t","zone":"title","type":"text","text":"Two steps"}]}),
    )
    .await;
    let good = r#"export default function Steps({ tokens }) {
  const W = 300
  return (
    <svg viewBox="0 0 800 200">
      <g id="one" anchor="Step one">
        <rect x={20} y={40} width={W} height={100} rx={8} fill={tokens.accent} />
        <text id="one-label" x={170} y={98} textAnchor="middle" fill={tokens.background}>Collect</text>
      </g>
      <g id="two" anchor="Step two">
        <rect x={420} y={40} width={W} height={100} rx={8} fill={tokens.series2} />
        <text id="two-label" x={570} y={98} textAnchor="middle">Decide</text>
      </g>
    </svg>
  );
}
"#;
    let bad = good.replace("{tokens.series2}", "\"#00ff00\"");

    let sid =
        call(&engine, "read_slide", json!({"path":"h.deck","slide":2})).await["structuredContent"]
            ["slide"]["id"]
            .as_str()
            .unwrap()
            .to_string();
    let draft = dir.path().join(format!(".deck-canvas/drafts/h.deck/{sid}/flow.jsx"));
    let module = dir.path().join(format!("h.deck/diagrams/{sid}-flow.jsx"));

    // A module that breaks the contract changes nothing and is kept as a draft.
    let refused = call(
        &engine,
        "draw",
        json!({"path":"h.deck","slide":2,"element":"flow","zone":"main","source":bad}),
    )
    .await;
    assert_eq!(refused["isError"], true);
    let text = refused["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("line 10") && text.contains("draft is kept"), "{text}");
    assert!(draft.exists());
    assert_eq!(std::fs::read_to_string(dir.path().join(".deck-canvas/.gitignore")).unwrap(), "*\n");
    let read = call(&engine, "read_slide", json!({"path":"h.deck","slide":2})).await;
    assert_eq!(read["structuredContent"]["slide"]["elements"].as_array().unwrap().len(), 1);

    // The draft of the new diagram is fixed with a quoted edit and published in its zone.
    let fix = json!([{"old":"\"#00ff00\"","new":"{tokens.series2}"}]);
    let unplaced = call(
        &engine,
        "edit_drawing",
        json!({"path":"h.deck","slide":2,"element":"flow","draft":true,"edits":fix}),
    )
    .await;
    assert!(
        unplaced["content"][0]["text"].as_str().unwrap().contains("needs a `zone`"),
        "{unplaced}"
    );
    let drawn = call(
        &engine,
        "edit_drawing",
        json!({"path":"h.deck","slide":2,"element":"flow","draft":true,"zone":"main","edits":fix}),
    )
    .await;
    assert_eq!(drawn["isError"], false, "{drawn}");
    assert_eq!(drawn["structuredContent"]["module"], format!("diagrams/{sid}-flow.jsx"));
    assert_eq!(drawn["structuredContent"]["drawing"]["parts"][1]["anchor"], "Step two");
    assert_eq!(drawn["structuredContent"]["problems"], json!([]), "{drawn}");
    assert_eq!(std::fs::read_to_string(&module).unwrap(), good);
    assert!(!draft.exists());
    let read = call(&engine, "read_slide", json!({"path":"h.deck","slide":2})).await;
    let rev = read["structuredContent"]["slide"]["elements"][1]["rev"].clone();
    assert!(rev.is_string(), "{read}");

    // A broken edit leaves the published module alone; the draft carries on from there.
    let broke = call(
        &engine,
        "edit_drawing",
        json!({"path":"h.deck","slide":2,"element":"flow",
        "edits":[{"old":"fill={tokens.accent}","new":"fill=\"red\""}]}),
    )
    .await;
    assert_eq!(broke["isError"], true);
    assert_eq!(std::fs::read_to_string(&module).unwrap(), good);
    let mended = call(
        &engine,
        "edit_drawing",
        json!({"path":"h.deck","slide":2,"element":"flow","draft":true,
        "edits":[{"old":"fill=\"red\"","new":"fill={tokens.muted}"}]}),
    )
    .await;
    assert_eq!(mended["isError"], false, "{mended}");

    // Labels change by id, nothing else in the file moves, and open pages see a new revision.
    let relabel = call(
        &engine,
        "edit_drawing",
        json!({"path":"h.deck","slide":2,"element":"flow",
        "labels":[{"id":"two-label","text":"Decide and sign"}]}),
    )
    .await;
    assert_eq!(relabel["isError"], false, "{relabel}");
    assert_eq!(relabel["structuredContent"]["drawing"]["labels"][1]["text"], "Decide and sign");
    let now = std::fs::read_to_string(&module).unwrap();
    assert_eq!(
        now,
        good.replace("fill={tokens.accent}", "fill={tokens.muted}")
            .replace(">Decide<", ">Decide and sign<")
    );
    let read = call(&engine, "read_slide", json!({"path":"h.deck","slide":2})).await;
    assert_ne!(read["structuredContent"]["slide"]["elements"][1]["rev"], rev);
    let missing = call(
        &engine,
        "edit_drawing",
        json!({"path":"h.deck","slide":2,"element":"flow",
        "labels":[{"id":"three-label","text":"x"}]}),
    )
    .await;
    assert!(
        missing["content"][0]["text"].as_str().unwrap().contains("no label with id"),
        "{missing}"
    );

    // One module draws one diagram.
    let taken = call(
        &engine,
        "draw",
        json!({"path":"h.deck","slide":1,"element":"other","zone":"main",
        "module":format!("{sid}-flow"),"source":good}),
    )
    .await;
    assert!(taken["content"][0]["text"].as_str().unwrap().contains("already draws"), "{taken}");
    assert_eq!(std::fs::read_to_string(&module).unwrap(), now);

    let text_el =
        call(&engine, "draw", json!({"path":"h.deck","slide":2,"element":"t","source":good})).await;
    assert!(text_el["content"][0]["text"].as_str().unwrap().contains("not a diagram"), "{text_el}");

    // A diagrams folder that links out of the project is refused.
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        call(&engine, "new_deck", json!({"path":"k.deck","title":"Linked"})).await;
        std::os::unix::fs::symlink(outside.path(), dir.path().join("k.deck/diagrams")).unwrap();
        let linked = call(&engine, "draw", json!({"path":"k.deck","slide":1,"element":"d","box":{"x":1,"y":2,"w":6,"h":3},"source":good})).await;
        let said = linked["content"][0]["text"].as_str().unwrap();
        assert!(said.contains("outside the project"), "{linked}");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap_or("")
}

#[tokio::test]
async fn claude_edits_become_suggestions_once_a_slide_has_content() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"s.deck","title":"Pilot"})).await;
    // Building a new slide in a draft deck lands directly.
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"s.deck","layout":"title-only","elements":[
        {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
        {"id":"b","zone":"main","type":"text","text":"Most of the wait is hand-offs."}]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    assert!(built["structuredContent"].get("suggestion").is_none(), "{built}");
    let slide = built["structuredContent"]["slide"].as_str().unwrap().to_string();

    // Changing a slide with content is a suggestion, which needs its reason.
    let edit = json!({"path":"s.deck","slide": slide,
        "set":[{"id":"b","zone":"main","type":"text","text":"Hand-offs take six of the nine days."}]});
    let refused = call(&engine, "edit_slide", edit.clone()).await;
    assert_eq!(refused["isError"], true);
    assert!(text(&refused).contains("reason"), "{refused}");
    let mut with_reason = edit.clone();
    with_reason["reason"] = json!("Lead with the number.");
    let suggested = call(&engine, "edit_slide", with_reason).await;
    assert_eq!(suggested["isError"], false, "{suggested}");
    let s = &suggested["structuredContent"]["suggestion"];
    let id = s["id"].as_str().unwrap().to_string();
    assert_eq!(s["changes"][0]["key"], "element:b", "{s}");
    let read = call(&engine, "read_slide", json!({"path":"s.deck","slide": slide})).await;
    assert_eq!(
        read["structuredContent"]["slide"]["elements"][1]["text"], "Most of the wait is hand-offs.",
        "the slide itself waits for the person"
    );
    assert_eq!(read["structuredContent"]["openSuggestion"], id.as_str());

    // Claude can read, see and check the slide as its suggestion has it.
    let with = json!({"path":"s.deck","slide": slide,"suggested": true});
    let read = call(&engine, "read_slide", with.clone()).await;
    assert_eq!(
        read["structuredContent"]["slide"]["elements"][1]["text"],
        "Hand-offs take six of the nine days."
    );
    assert_eq!(read["structuredContent"]["version"].as_str().map(str::is_empty), Some(false));
    // The person's own later edit to another part shows in it too.
    let title = |text: &str| {
        json!({"path":"s.deck","slide": slide,"mode":"direct",
        "set":[{"id":"t","zone":"title","type":"text","text": text}]})
    };
    let theirs = call(&engine, "edit_slide", title("Claims wait nine days for a reader")).await;
    assert_eq!(theirs["isError"], false, "{theirs}");
    let read = call(&engine, "read_slide", with.clone()).await;
    let elements = &read["structuredContent"]["slide"]["elements"];
    assert_eq!(elements[0]["text"], "Claims wait nine days for a reader");
    assert_eq!(elements[1]["text"], "Hand-offs take six of the nine days.");
    let now = call(&engine, "look", json!({"path":"s.deck","slide": slide})).await;
    let then = call(&engine, "look", with).await;
    assert_ne!(now["content"][1]["data"], then["content"][1]["data"], "the pictures differ");
    let long = "Hand-offs take six of the nine days. ".repeat(80);
    let over = json!({"path":"s.deck","slide": slide,"reason":"Say more.",
        "set":[{"id":"long","box":{"x":1,"y":4,"w":3,"h":1},"type":"text","text": long}]});
    assert_eq!(call(&engine, "edit_slide", over).await["isError"], false);
    let errors = |r: &Value| r["structuredContent"]["errors"].as_u64().unwrap();
    let now = call(&engine, "check", json!({"path":"s.deck","slide": slide})).await;
    let then =
        call(&engine, "check", json!({"path":"s.deck","slide": slide,"suggested": true})).await;
    assert_eq!((errors(&now), errors(&then) > 0), (0, true), "{then}");
    let undo = json!({"path":"s.deck","slide": slide,"remove":["long"],"reason":"Too long."});
    assert_eq!(call(&engine, "edit_slide", undo).await["isError"], false);
    let none = call(&engine, "look", json!({"path":"s.deck","slide": 1,"suggested": true})).await;
    assert!(text(&none).contains("no open suggestion"), "{none}");

    // A second edit stacks onto the same suggestion, each change with its reason.
    let second = call(
        &engine,
        "edit_slide",
        json!({"path":"s.deck","slide": slide,"layout":"exhibit",
        "reason":"Room for the chart."}),
    )
    .await;
    assert_eq!(second["structuredContent"]["suggestion"]["id"], id.as_str(), "{second}");
    let listed = call(&engine, "list_suggestions", json!({"path":"s.deck"})).await;
    let list = listed["structuredContent"]["suggestions"].as_array().unwrap().clone();
    assert_eq!(list.len(), 1, "{listed}");
    let changes = list[0]["changes"].as_array().unwrap();
    let reason_of =
        |key: &str| changes.iter().find(|c| c["key"] == key).map(|c| c["reason"].clone()).unwrap();
    assert_eq!(reason_of("element:b"), "Lead with the number.");
    assert_eq!(reason_of("layout"), "Room for the chart.");

    // Suggestions save beside the deck.
    let file = dir.path().join("s.deck/suggestions.json");
    wait_for(|| std::fs::read_to_string(&file).is_ok_and(|t| t.contains(&id))).await;

    // Approval waits until every suggestion is taken or left.
    let approve =
        call(&engine, "set_review_state", json!({"path":"s.deck","state":"approved"})).await;
    assert_eq!(approve["isError"], true);
    assert!(text(&approve).contains("suggestion"), "{approve}");

    // Accept one change, reject the rest.
    let took = call(
        &engine,
        "resolve_suggestion",
        json!({"path":"s.deck","action":"accept","id": id,"key":"element:b"}),
    )
    .await;
    assert_eq!(took["isError"], false, "{took}");
    let read = call(&engine, "read_slide", json!({"path":"s.deck","slide": slide})).await;
    assert_eq!(
        read["structuredContent"]["slide"]["elements"][1]["text"],
        "Hand-offs take six of the nine days."
    );
    assert_eq!(read["structuredContent"]["slide"]["layout"], "title-only");
    let left =
        call(&engine, "resolve_suggestion", json!({"path":"s.deck","action":"reject","id": id}))
            .await;
    assert_eq!(left["isError"], false, "{left}");
    assert_eq!(left["structuredContent"]["open"].as_array().unwrap().len(), 0);
    let read = call(&engine, "read_slide", json!({"path":"s.deck","slide": slide})).await;
    assert_eq!(read["structuredContent"]["slide"]["layout"], "title-only");
}

#[tokio::test]
async fn a_suggestion_moves_on_with_the_slide_when_claude_writes_again() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"s.deck","title":"Pilot"})).await;
    let words = |id: &str, zone: &str, text: &str| json!({"id": id,"zone": zone,"type":"text","text": text});
    let note = json!({"id":"n","box":{"x":1,"y":5,"w":3,"h":1},"type":"text","text":"Draft"});
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"s.deck","layout":"title-only","elements":[
            words("t","title","Claims wait"), words("b","main","Mostly hand-offs.")]}),
    )
    .await;
    let slide = built["structuredContent"]["slide"].as_str().unwrap().to_string();
    let edit = |mut args: Value| {
        args["path"] = json!("s.deck");
        args["slide"] = json!(slide);
        call(&engine, "edit_slide", args)
    };
    let first = edit(json!({"reason":"Say how long.","set":[
        words("t","title","Claims wait nine days"), words("b","main","Six days are hand-offs.")]}))
    .await;
    assert_eq!(first["isError"], false, "{first}");
    let suggested = first["structuredContent"]["version"].as_str().unwrap().to_string();
    // Then the person rewrites the title Claude had a change for, and adds a note.
    let theirs =
        edit(json!({"mode":"direct","set":[words("t","title","Claims sit too long"), note]})).await;
    assert_eq!(theirs["isError"], false, "{theirs}");

    // A write that does not say what it is based on must not undo what the person did since.
    let blind = call(
        &engine,
        "build_slide",
        json!({"path":"s.deck","slide": slide,"layout":"title-only","reason":"Again.","elements":[
            words("t","title","Claims wait nine days"), words("b","main","Six days.")]}),
    )
    .await;
    assert_eq!(blind["isError"], true, "{blind}");
    assert!(text(&blind).contains("has content. Give its `version`"), "{blind}");

    // An edit based on the suggestion as Claude left it still lands on that suggestion.
    let more = edit(json!({"reason":"Sharper.","based_on": suggested,
        "set":[words("b","main","Hand-offs take six days.")]}))
    .await;
    assert_eq!(more["isError"], false, "{more}");

    // Claude writes back what it reads, with one more change, and takes the note away.
    let read =
        call(&engine, "read_slide", json!({"path":"s.deck","slide": slide,"suggested": true}))
            .await;
    let mut elements = read["structuredContent"]["slide"]["elements"].as_array().unwrap().clone();
    assert_eq!(elements.len(), 3, "{read}");
    let seen = read["structuredContent"]["version"].as_str().unwrap().to_string();
    elements[1]["text"] = json!("Six of nine days are hand-offs.");
    let again = call(
        &engine,
        "build_slide",
        json!({"path":"s.deck","slide": slide,"layout":"title-only","reason":"Both numbers.","based_on":seen,
        "elements": elements}),
    )
    .await;
    assert_eq!(again["isError"], false, "{again}");
    let gone = edit(json!({"reason":"The note is done.","remove":["n"]})).await;
    assert_eq!(gone["isError"], false, "{gone}");
    let s = &gone["structuredContent"]["suggestion"];
    let keys: Vec<&str> =
        s["changes"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["element:b", "element:n"], "the title is the person's: {s}");

    // The version of that read is of what it showed, the note and all, wherever the slide is now.
    let late = edit(json!({"reason":"Tidy.","remove":["n"],"based_on": seen})).await;
    assert!(!text(&late).contains("no element"), "{late}");

    // Nothing in it is out of date, so all of it can go in.
    let took = call(
        &engine,
        "resolve_suggestion",
        json!({"path":"s.deck","action":"accept","id": s["id"]}),
    )
    .await;
    assert_eq!(took["structuredContent"]["open"], json!([]), "{took}");
    let read = call(&engine, "read_slide", json!({"path":"s.deck","slide": slide})).await;
    let elements = read["structuredContent"]["slide"]["elements"].as_array().unwrap();
    assert_eq!(elements.len(), 2, "{read}");
    assert_eq!(elements[0]["text"], "Claims sit too long");
    assert_eq!(elements[1]["text"], "Six of nine days are hand-offs.");
}

#[tokio::test]
async fn a_change_to_a_deleted_slide_leaves_nothing_to_read() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Pilot"})).await;
    let title = json!([{"id":"t","zone":"title","type":"text","text":"Costs"}]);
    let made = call(
        &engine,
        "build_slide",
        json!({"path":"d.deck","layout":"title-only","elements": title}),
    )
    .await;
    let slide = made["structuredContent"]["slide"].as_str().unwrap();
    let edit = json!({"path":"d.deck","slide": slide,"reason":"Shorter.","layout":"blank"});
    assert_eq!(call(&engine, "edit_slide", edit.clone()).await["isError"], false);
    let read = call(&engine, "read_deck", json!({"path":"d.deck"})).await;
    let cover = &read["structuredContent"]["slides"][0]["id"];
    let gone = call(
        &engine,
        "set_storyline",
        json!({"path":"d.deck","slides":[{"id": cover,"title":"Pilot"}],"remove":[slide],"mode":"direct"}),
    )
    .await;
    assert_eq!(gone["isError"], false, "{gone}");
    for tool in ["read_slide", "look", "check"] {
        let args = json!({"path":"d.deck","slide": slide,"suggested": true});
        let out = call(&engine, tool, args).await;
        assert_eq!(out["isError"], true, "{tool}: {out}");
    }
    assert_eq!(call(&engine, "edit_slide", edit).await["isError"], true);
}

#[tokio::test]
async fn a_slide_only_suggested_can_be_read_seen_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"n.deck","title":"Pilot"})).await;
    let made = call(
        &engine,
        "build_slide",
        json!({"path":"n.deck","layout":"title-only","mode":"suggest","reason":"The cost is missing.",
        "elements":[{"id":"t","zone":"title","type":"text","text":"The pilot costs 85,000"}]}),
    )
    .await;
    assert_eq!(made["isError"], false, "{made}");
    let slide = made["structuredContent"]["slide"].as_str().unwrap();
    for tool in ["read_slide", "look", "check"] {
        let out = call(&engine, tool, json!({"path":"n.deck","slide": slide})).await;
        assert_eq!(out["isError"], false, "{tool}: {out}");
    }
}

#[tokio::test]
async fn a_suggested_slide_keeps_its_place_when_one_goes_in_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"p.deck","title":"Pilot"})).await;
    let cover = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();
    let build = |text: &str, mode: &str, after: String| {
        json!({"path":"p.deck","layout":"title-only","mode":mode,"reason":"More.","after":after,
            "elements":[{"id":"t","zone":"title","type":"text","text":text}]})
    };
    let one = call(&engine, "build_slide", build("One", "direct", cover.clone())).await;
    let one = one["structuredContent"]["slide"].as_str().unwrap().to_string();
    let two = call(&engine, "build_slide", build("Two", "suggest", one)).await;
    let suggestion = two["structuredContent"]["suggestion"]["id"].as_str().unwrap().to_string();
    call(&engine, "build_slide", build("Zero", "direct", cover)).await;
    let done = call(
        &engine,
        "resolve_suggestion",
        json!({"path":"p.deck","id":suggestion,"action":"accept"}),
    )
    .await;
    assert_eq!(done["isError"], false, "{done}");
    let outline = call(&engine, "read_deck", json!({"path":"p.deck"})).await;
    let titles: Vec<&str> = outline["structuredContent"]["slides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Pilot", "Zero", "One", "Two"]);
}

#[tokio::test]
async fn a_deck_in_review_takes_new_slides_and_order_as_suggestions() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"r.deck","title":"Pilot"})).await;
    let cover = made["structuredContent"]["slides"][0]["id"].as_str().unwrap().to_string();
    let story = call(
        &engine,
        "set_storyline",
        json!({"path":"r.deck","slides":[
        {"id": cover, "title":"Pilot"},{"title":"Second"}]}),
    )
    .await;
    let second = story["structuredContent"]["slides"][1]["id"].as_str().unwrap().to_string();
    // In a draft, reordering lands directly.
    let moved =
        call(&engine, "reorder_slides", json!({"path":"r.deck","order":[second, cover]})).await;
    assert!(moved["structuredContent"].get("suggestion").is_none(), "{moved}");
    call(&engine, "set_review_state", json!({"path":"r.deck","state":"inReview"})).await;

    // In review, a direct write is refused, and the storyline has no suggestion form.
    let direct = call(
        &engine,
        "reorder_slides",
        json!({"path":"r.deck","order":[cover, second],"mode":"direct"}),
    )
    .await;
    assert_eq!(direct["isError"], true, "{direct}");
    let story = call(
        &engine,
        "set_storyline",
        json!({"path":"r.deck","slides":[
        {"id": cover, "title":"Pilot"},{"id": second, "title":"Second"}]}),
    )
    .await;
    assert_eq!(story["isError"], true, "{story}");

    let order = call(
        &engine,
        "reorder_slides",
        json!({"path":"r.deck","order":[cover, second],
        "reason":"Open with the cover.","batch":"tidy"}),
    )
    .await;
    assert_eq!(order["isError"], false, "{order}");
    assert_eq!(order["structuredContent"]["slides"][0]["id"], second.as_str());
    let added = call(
        &engine,
        "build_slide",
        json!({"path":"r.deck","layout":"title-only",
        "reason":"A closing ask.","batch":"tidy","elements":[
        {"id":"t","zone":"title","type":"text","text":"Fund the pilot"}]}),
    )
    .await;
    assert_eq!(added["isError"], false, "{added}");
    let new_id = added["structuredContent"]["slide"].as_str().unwrap().to_string();
    assert_eq!(added["structuredContent"]["suggestion"]["changes"][0]["what"], "added", "{added}");
    let outline = call(&engine, "read_deck", json!({"path":"r.deck"})).await;
    assert_eq!(outline["structuredContent"]["slides"].as_array().unwrap().len(), 2);

    // The suggested slide is named by its id, and edits to it stay in its suggestion.
    let edited = call(
        &engine,
        "edit_slide",
        json!({"path":"r.deck","slide": new_id,
        "set":[{"id":"t","zone":"title","type":"text","text":"Fund the pilot in March"}],
        "reason":"Name the month."}),
    )
    .await;
    assert_eq!(edited["isError"], false, "{edited}");
    assert_eq!(
        edited["structuredContent"]["suggestion"]["id"],
        added["structuredContent"]["suggestion"]["id"]
    );
    let other = call(
        &engine,
        "edit_slide",
        json!({"path":"r.deck","slide": new_id,"batch":"other",
        "set":[{"id":"t","zone":"title","type":"text","text":"x"}],"reason":"Try another."}),
    )
    .await;
    assert_eq!(other["isError"], true, "{other}");
    assert!(text(&other).contains("batch `tidy`"), "{other}");
    let direct = call(
        &engine,
        "edit_slide",
        json!({"path":"r.deck","slide": new_id,"mode":"direct",
        "set":[{"id":"t","zone":"title","type":"text","text":"x"}]}),
    )
    .await;
    assert_eq!(direct["isError"], true, "{direct}");

    // The batch goes in together: the order first, then the new slide at the end.
    let took = call(
        &engine,
        "resolve_suggestion",
        json!({"path":"r.deck","action":"accept","batch":"tidy"}),
    )
    .await;
    assert_eq!(took["isError"], false, "{took}");
    assert_eq!(took["structuredContent"]["skipped"].as_array().unwrap().len(), 0, "{took}");
    let outline = call(&engine, "read_deck", json!({"path":"r.deck"})).await;
    let ids: Vec<&str> = outline["structuredContent"]["slides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [cover.as_str(), second.as_str(), new_id.as_str()]);

    // Suggest mode makes even a new slide in a draft a suggestion.
    call(&engine, "set_review_state", json!({"path":"r.deck","state":"draft"})).await;
    call(&engine, "set_mode", json!({"path":"r.deck","mode":"suggest"})).await;
    let new = call(
        &engine,
        "duplicate_slide",
        json!({"path":"r.deck","slide": 1,"reason":"A copy to try a variant."}),
    )
    .await;
    assert_eq!(new["isError"], false, "{new}");
    assert!(new["structuredContent"]["suggestion"].is_object(), "{new}");

    // While the suggestions file cannot be read, no suggestion is made that could not be saved.
    std::fs::write(dir.path().join("r.deck/suggestions.json"), "{ <<<<<<<").unwrap();
    let mut seen = false;
    for _ in 0..200 {
        let listed = call(&engine, "list_suggestions", json!({"path":"r.deck"})).await;
        if listed["structuredContent"].get("problems").is_some() {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(seen, "the broken file is noticed");
    let refused = call(
        &engine,
        "edit_slide",
        json!({"path":"r.deck","slide": 1,
        "set":[{"id":"t","zone":"title","type":"text","text":"x"}],"reason":"Shorter."}),
    )
    .await;
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(text(&refused).contains("cannot be saved"), "{refused}");
}

#[tokio::test]
async fn a_tweak_moves_every_property_it_binds() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"k.deck","title":"Knobs"})).await;
    for title in ["One", "Two"] {
        call(
            &engine,
            "build_slide",
            json!({"path":"k.deck","layout":"title-only","elements":[
            {"id":"t","zone":"title","type":"text","text": title,"style":{"size":28}},
            {"id":"b","zone":"main","type":"text","text":"Body"}]}),
        )
        .await;
    }
    let bad = call(&engine, "add_tweak", json!({"path":"k.deck","label":"Title size",
        "control":{"kind":"slider","min":20,"max":40},"binds":[{"zone":"rail","prop":"style.size"}]}))
    .await;
    assert_eq!(bad["isError"], true, "{bad}");
    assert!(text(&bad).contains("matches nothing"), "{bad}");

    let added = call(&engine, "add_tweak", json!({"path":"k.deck","label":"Title size",
        "control":{"kind":"slider","min":20,"max":40,"unit":"pt"},"binds":[{"zone":"title","prop":"style.size"}]}))
    .await;
    assert_eq!(added["isError"], false, "{added}");
    let tweak = &added["structuredContent"]["tweak"];
    assert_eq!(tweak["value"], 28, "the knob reads where the deck stands");
    let id = tweak["id"].as_str().unwrap().to_string();
    let outline = call(&engine, "read_deck", json!({"path":"k.deck"})).await;
    assert_eq!(outline["structuredContent"]["tweaks"][0]["id"], id.as_str(), "{outline}");

    // On slides with content the move is one batch of suggestions, the cover's included, so the
    // batch takes or leaves the whole move.
    let refused = call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 34})).await;
    assert!(text(&refused).contains("reason"), "{refused}");
    let why = "Bigger titles read from the back.";
    let moved =
        call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 34,"reason": why}))
            .await;
    assert_eq!(moved["isError"], false, "{moved}");
    let m = &moved["structuredContent"];
    assert_eq!(m["suggestions"].as_array().unwrap().len(), 3, "{m}");
    assert_eq!(m["suggestions"][0]["batch"], id.as_str());
    let outline = call(&engine, "read_deck", json!({"path":"k.deck"})).await;
    assert_eq!(outline["structuredContent"]["tweaks"][0]["value"], 28);

    // Moving it back before anyone accepts takes the suggestions back, except on the cover,
    // whose title had no size of its own and now would.
    let back =
        call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 28,"reason": why}))
            .await;
    assert_eq!(back["structuredContent"]["withdrawn"].as_array().map(Vec::len), Some(2), "{back}");

    assert_eq!(back["structuredContent"]["suggestions"].as_array().unwrap().len(), 1, "{back}");
    call(&engine, "resolve_suggestion", json!({"path":"k.deck","action":"reject","batch": id}))
        .await;

    // A slide holding another suggestion of yours keeps the move out until it is resolved.
    let other = call(
        &engine,
        "edit_slide",
        json!({"path":"k.deck","slide": 2,"reason":"Shorter.",
        "set":[{"id":"b","zone":"main","type":"text","text":"Short"}]}),
    )
    .await;
    let other_id = other["structuredContent"]["suggestion"]["id"].as_str().unwrap().to_string();
    let blocked =
        call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 34,"reason": why}))
            .await;
    assert!(text(&blocked).contains("no batch"), "{blocked}");
    let listed = call(&engine, "list_suggestions", json!({"path":"k.deck"})).await;
    assert_eq!(
        listed["structuredContent"]["suggestions"].as_array().unwrap().len(),
        1,
        "nothing was written"
    );
    call(&engine, "resolve_suggestion", json!({"path":"k.deck","action":"reject","id": other_id}))
        .await;
    call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 34,"reason": why})).await;
    let took =
        call(&engine, "resolve_suggestion", json!({"path":"k.deck","action":"accept","batch": id}))
            .await;
    assert_eq!(took["isError"], false, "{took}");
    let slide = call(&engine, "read_slide", json!({"path":"k.deck","slide": 3})).await;
    assert_eq!(slide["structuredContent"]["slide"]["elements"][0]["style"]["size"], 34, "{slide}");
    let outline = call(&engine, "read_deck", json!({"path":"k.deck"})).await;
    assert_eq!(outline["structuredContent"]["tweaks"][0]["value"], 34, "the knob follows");

    // In direct mode the move lands at once; out of range changes nothing.
    call(&engine, "set_mode", json!({"path":"k.deck","mode":"direct"})).await;
    let moved = call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 24})).await;
    assert_eq!(moved["structuredContent"]["written"].as_array().unwrap().len(), 3, "{moved}");
    assert_eq!(moved["structuredContent"]["tweak"]["value"], 24);
    let out = call(&engine, "set_tweak", json!({"path":"k.deck","id": id,"value": 99})).await;
    assert_eq!(out["isError"], true, "{out}");

    let gone = call(&engine, "remove_tweak", json!({"path":"k.deck","id": id})).await;
    assert_eq!(gone["isError"], false, "{gone}");
    let outline = call(&engine, "read_deck", json!({"path":"k.deck"})).await;
    assert!(outline["structuredContent"].get("tweaks").is_none());
    let slide = call(&engine, "read_slide", json!({"path":"k.deck","slide": 2})).await;
    assert_eq!(
        slide["structuredContent"]["slide"]["elements"][0]["style"]["size"], 24,
        "slides keep the value"
    );
}

#[tokio::test]
async fn a_write_based_on_an_older_version_is_mapped_forward() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"v.deck","title":"Versions"})).await;
    call(&engine, "set_mode", json!({"path":"v.deck","mode":"direct"})).await;
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"v.deck","layout":"title-only","elements":[
        {"id":"t","zone":"title","type":"text","text":"Claims wait"},
        {"id":"b","zone":"main","type":"text","text":"Body"}]}),
    )
    .await;
    let id = built["structuredContent"]["slide"].as_str().unwrap().to_string();
    let read = call(&engine, "read_slide", json!({"path":"v.deck","slide": id})).await;
    let v = read["structuredContent"]["version"].as_str().unwrap().to_string();
    assert_eq!(built["structuredContent"]["version"], v.as_str(), "a write reports the version");

    // The person retitles the slide in the canvas while Claude works on the body.
    let live = engine.docs.open("deck:v.deck").await.unwrap();
    let mut slide = live::snapshot(live.doc()).unwrap().slides[&id].clone();
    slide.element_mut("t").unwrap().body =
        deck_model::Body::Text { text: "Claims wait nine days".into() };
    live::write_one_slide(&mut live.doc().transact_mut(), &slide);

    let edited = call(
        &engine,
        "edit_slide",
        json!({"path":"v.deck","slide": id,"based_on": v,
        "set":[{"id":"b","zone":"main","type":"text","text":"Hand-offs take six days"}]}),
    )
    .await;
    assert_eq!(edited["isError"], false, "{edited}");
    let now = call(&engine, "read_slide", json!({"path":"v.deck","slide": id})).await;
    let elements = &now["structuredContent"]["slide"]["elements"];
    assert_eq!(elements[0]["text"], "Claims wait nine days", "the person's edit stays");
    assert_eq!(elements[1]["text"], "Hand-offs take six days");

    // A change to the part the person changed is refused, naming it.
    let clash = call(
        &engine,
        "edit_slide",
        json!({"path":"v.deck","slide": id,"based_on": v,
        "set":[{"id":"t","zone":"title","type":"text","text":"Claims wait too long"}]}),
    )
    .await;
    assert_eq!(clash["isError"], true, "{clash}");
    assert!(text(&clash).contains("`t`"), "{clash}");
    let unknown = call(
        &engine,
        "build_slide",
        json!({"path":"v.deck","slide": id,"based_on":"000000000000",
        "layout":"blank","elements":[]}),
    )
    .await;
    assert!(text(&unknown).contains("no longer known"), "{unknown}");
    // A full replacement clashes with anything the person changed since.
    let whole = call(
        &engine,
        "build_slide",
        json!({"path":"v.deck","slide": id,"based_on": v,
        "layout":"title-only","elements":[{"id":"t2","zone":"title","type":"text","text":"New"}]}),
    )
    .await;
    assert!(text(&whole).contains("`t`"), "{whole}");
    let after = call(&engine, "read_slide", json!({"path":"v.deck","slide": id})).await;
    assert_eq!(after["structuredContent"]["slide"], now["structuredContent"]["slide"]);
    // Making the change the person already made is no clash.
    let same = call(
        &engine,
        "edit_slide",
        json!({"path":"v.deck","slide": id,"based_on": v,
        "set":[{"id":"t","zone":"title","type":"text","text":"Claims wait nine days"}]}),
    )
    .await;
    assert_eq!(same["isError"], false, "{same}");

    // In suggest mode, a second edit based on the read version stacks on Claude's own suggestion.
    call(&engine, "set_mode", json!({"path":"v.deck","mode":"suggest"})).await;
    let read = call(&engine, "read_slide", json!({"path":"v.deck","slide": id})).await;
    let v = read["structuredContent"]["version"].as_str().unwrap().to_string();
    for text in ["First", "Second"] {
        let s = call(
            &engine,
            "edit_slide",
            json!({"path":"v.deck","slide": id,"based_on": v,
            "reason":"Try it.","set":[{"id":"b","zone":"main","type":"text","text": text}]}),
        )
        .await;
        assert_eq!(s["isError"], false, "{s}");
    }
}

#[tokio::test]
async fn a_page_built_on_an_older_title_of_a_sketch_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let made = call(&engine, "new_deck", json!({"path":"k.deck","title":"Sketches"})).await;
    let cover = &made["structuredContent"]["slides"][0]["id"];
    let ask = json!({"path":"k.deck","slides":[
        {"id": cover, "title":"Sketches"}, {"title":"Claims wait"}]});
    call(&engine, "set_storyline", ask).await;
    let read = async || {
        let deck = call(&engine, "read_deck", json!({"path":"k.deck"})).await;
        let slides = deck["structuredContent"]["slides"].as_array().unwrap().clone();
        slides.into_iter().find(|s| s["title"].as_str().unwrap().starts_with("Claims")).unwrap()
    };
    let sketch = read().await;
    let id = sketch["id"].as_str().unwrap().to_string();

    // The person retitles the sketch while Claude builds the pages before it.
    let live = engine.docs.open("deck:k.deck").await.unwrap();
    let mut slide = live::snapshot(live.doc()).unwrap().slides[&id].clone();
    let title = slide.elements.iter_mut().find(|e| e.is_title()).unwrap();
    title.body = deck_model::Body::Text { text: "Claims wait nine days".into() };
    live::write_one_slide(&mut live.doc().transact_mut(), &slide);

    let build = |version: Value, title: &str| {
        call(
            &engine,
            "build_slide",
            json!({"path":"k.deck","slide": id,"based_on": version,"mode":"direct","look":false,
            "layout":"title-only","elements":[{"id":"t","zone":"title","type":"text","text":title}]}),
        )
    };
    let late = build(sketch["version"].clone(), "Claims wait").await;
    assert_eq!(late["isError"], true, "{late}");
    assert_eq!(read().await["title"], "Claims wait nine days");
    let again = build(read().await["version"].clone(), "Claims wait nine days").await;
    assert_eq!(again["isError"], false, "{again}");
}

#[tokio::test]
async fn a_slide_takes_a_transition_and_steps_and_keeps_them_through_other_edits() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"p.deck","title":"Pilot"})).await;
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"p.deck","layout":"title-only","transition":{"kind":"push","ms":500},
        "elements":[{"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
            {"id":"m","zone":"main","type":"text","text":"Then two","build":1}]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    let id = built["structuredContent"]["slide"].as_str().unwrap().to_string();
    let file = dir.path().join(format!("p.deck/slides/{id}.html"));
    let read = || -> Value {
        let slide =
            std::fs::read(&file).ok().and_then(|b| deck_model::web::file::read_file(&id, &b).ok());
        slide.map_or(Value::Null, |(slide, _)| json!(slide))
    };
    wait_for(|| read()["transition"] == json!({"kind":"push","ms":500})).await;
    assert_eq!(read()["elements"][1]["build"], 1);

    let edit = |more: Value| {
        let mut args = json!({"path":"p.deck","slide": id,"mode":"direct"});
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let layout = call(&engine, "edit_slide", edit(json!({"layout":"exhibit"}))).await;
    assert_eq!(layout["isError"], false, "{layout}");
    wait_for(|| read()["layout"] == "exhibit").await;
    assert_eq!(read()["transition"]["kind"], "push");
    for bad in [json!({"kind":"spin"}), json!({"kind":"fade","ms":9}), json!("fade")] {
        let refused = call(&engine, "edit_slide", edit(json!({"transition": bad}))).await;
        assert_eq!(refused["isError"], true, "{refused}");
    }
    for bad in [json!("1"), json!(1.5), json!(-1)] {
        let set = json!([{"id":"m","zone":"main","type":"text","text":"Then two","build":bad}]);
        let refused = call(&engine, "edit_slide", edit(json!({"set": set}))).await;
        assert_eq!(refused["isError"], true, "{refused}");
    }
    call(&engine, "edit_slide", edit(json!({"transition":{"kind":"none"}}))).await;
    wait_for(|| read()["transition"].is_null() && read()["layout"] == "exhibit").await;
}

#[tokio::test]
async fn read_pack_lists_the_layouts_with_their_zones() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"p.deck","title":"Plan"})).await;
    let read = call(&engine, "read_pack", json!({"path":"p.deck"})).await;
    let out = &read["structuredContent"];
    assert_eq!(out["pack"], "neutral");
    let layouts = out["layouts"].as_array().unwrap();
    assert!(layouts.len() >= 25);
    let band = layouts.iter().find(|l| l["name"] == "exhibit-band").unwrap();
    assert_eq!(band["zones"]["band"], "callout, 12.13 x 0.75 in");
    assert_eq!(out["sizes"]["title"], 24.0);
}

#[tokio::test]
async fn a_deck_changes_pack_and_records_its_version() {
    let dir = tempfile::tempdir().unwrap();
    let write = |version: &str| {
        let folder = dir.path().join("packs/lark");
        std::fs::create_dir_all(&folder).unwrap();
        let pack = json!({"deckPack":1,"name":"lark","label":"Larkspur","version":version,
            "layouts":[{"name":"exhibit","use":"A chart","zones":[
                {"name":"title","role":"title","rect":[1,1,9,1]},
                {"name":"main","role":"body","rect":[1,2,9,4]}]}]});
        std::fs::write(folder.join("pack.json"), pack.to_string()).unwrap();
    };
    write("1.0.0");
    let first = engine(dir.path());
    let packs = call(&first, "read_pack", json!({})).await["structuredContent"].clone();
    assert_eq!(packs["packs"][0], json!({"pack":"lark","label":"Larkspur","version":"1.0.0"}));
    assert_eq!(packs["packs"][1]["pack"], "neutral");
    let named = call(&first, "read_pack", json!({"pack":"lark"})).await;
    assert_eq!(named["structuredContent"]["label"], "Larkspur");

    call(&first, "new_deck", json!({"path":"p.deck","title":"Plan"})).await;
    call(
        &first,
        "build_slide",
        json!({"path":"p.deck","layout":"two-columns","elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"}]}),
    )
    .await;
    let refused = call(&first, "set_pack", json!({"path":"p.deck","pack":"gone"})).await;
    let why = refused["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("`gone` is not installed") && why.contains("lark, neutral"), "{why}");
    call(&first, "set_mode", json!({"path":"p.deck","mode":"suggest"})).await;
    let kept = call(&first, "set_pack", json!({"path":"p.deck","pack":"lark"})).await;
    assert!(kept.to_string().contains("cannot be a suggestion"), "{kept}");
    let same = call(&first, "set_pack", json!({"path":"p.deck"})).await;
    assert_eq!(same["isError"], false, "{same}");
    call(&first, "set_mode", json!({"path":"p.deck","mode":"direct"})).await;
    let moved = call(&first, "set_pack", json!({"path":"p.deck","pack":"lark"})).await;
    let moved = &moved["structuredContent"];
    assert_eq!(moved["pack"], json!({"name":"lark","version":"1.0.0"}));
    assert_eq!(moved["was"]["name"], "neutral");
    assert!(moved["problems"][0].as_str().unwrap().starts_with("Slide 2: "), "{moved}");

    // Check stays quiet until a newer version of the pack is installed.
    let checked = call(&first, "check", json!({"path":"p.deck"})).await;
    assert!(!checked.to_string().contains("built on version"), "{checked}");
    first.docs.flush_all().await;
    drop(first);
    write("1.1.0");
    let next = engine(dir.path());
    let checked = call(&next, "check", json!({"path":"p.deck"})).await;
    let note = &checked["structuredContent"]["findings"];
    assert!(note.to_string().contains("built on version 1.0.0"), "{note}");
    call(&next, "set_pack", json!({"path":"p.deck"})).await;
    let checked = call(&next, "check", json!({"path":"p.deck"})).await;
    assert!(!checked.to_string().contains("built on version"), "{checked}");
}

#[tokio::test]
async fn slides_follow_the_facts_they_cite() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"f.deck","title":"Facts"})).await;
    let file = dir.path().join("f.deck/facts.json");
    let write = |hours: u32| {
        let facts =
            json!({"hours": {"value": hours, "unit": "hours", "label": "Hours saved per month"}});
        std::fs::write(&file, facts.to_string()).unwrap();
    };
    write(1900);
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"f.deck","layout":"title-only","notes":"Say {{fact:hours}} slowly.",
        "elements":[
            {"id":"t","zone":"title","type":"text","text":"It frees {{fact:hours}} a month"},
            {"id":"b","zone":"main","type":"text","text":"Of 9,000 hours, and {{fact:cost}}"}]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    let outline = call(&engine, "read_deck", json!({"path":"f.deck"})).await;
    let outline = &outline["structuredContent"];
    assert_eq!(outline["facts"]["hours"], "1,900 hours", "{outline}");
    // The deck's own file keeps the citation.
    assert_eq!(outline["slides"][1]["title"], "It frees {{fact:hours}} a month");

    let findings = |report: &Value| -> Vec<Value> {
        let all = report["structuredContent"]["findings"].as_array().unwrap();
        all.iter().filter(|f| f["rule"] == "facts").cloned().collect()
    };
    let found = findings(&call(&engine, "check", json!({"path":"f.deck"})).await);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0]["message"].as_str().unwrap().contains("`cost`"), "{found:?}");
    assert_eq!((&found[0]["level"], &found[0]["element"]), (&json!("error"), &json!("b")));

    let out = dir.path().join("build/f.html");
    for (hours, shown) in [(1900, "1,900 hours"), (2100, "2,100 hours")] {
        write(hours);
        let done = call(&engine, "export", json!({"path":"f.deck","format":"html"})).await;
        assert_eq!(done["isError"], false, "{done}");
        let html = std::fs::read_to_string(&out).unwrap();
        assert!(html.contains(&format!("Say {shown} slowly")), "notes");
        assert!(html.contains(&format!("It frees {shown} a month")), "title");
        assert!(html.contains("[cost]") && !html.contains("{{fact:"));
    }
    std::fs::write(&file, "{").unwrap();
    let found = findings(&call(&engine, "check", json!({"path":"f.deck"})).await);
    assert!(found[0]["message"].as_str().unwrap().contains("not JSON"), "{found:?}");

    write(1900);
    // A chart takes a cited number where only a number will do.
    let point = json!({"type":"chart","chart":"scatter","id":"c","zone":"main",
        "data":{"rows":[["Team","Size","Hours"],["A",1,2]]}});
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"f.deck","layout":"title-only","elements":[point]}),
    )
    .await;
    let slide = &built["structuredContent"]["slide"];
    let rows = json!([["Team", "Size", "Hours"], ["A", 3, "{{fact:hours}}"]]);
    let set = json!({"path":"f.deck","slide":slide,"element":"c","rows":rows,"mode":"direct"});
    let set = call(&engine, "set_data", set).await;
    assert_eq!(set["isError"], false, "{set}");
}

#[tokio::test]
async fn a_pack_is_drafted_from_a_past_deck() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"old.deck","title":"Last year's plan"})).await;
    let old = call(&engine, "export", json!({"path":"old.deck","format":"pptx"})).await;
    let file = old["structuredContent"]["file"].as_str().unwrap();
    let ask = json!({"file":file,"name":"lark","label":"Larkspur"});
    let made = call(&engine, "draft_pack", ask.clone()).await;
    assert_eq!(made["isError"], false, "{made}");
    let made = &made["structuredContent"];
    assert_eq!(made["files"][2], "packs/lark/template.pptx", "{made}");
    assert!(made["layouts"].as_array().unwrap().iter().any(|l| l["name"] == "two-columns"));

    // Decks can use it at once, and nothing of the old deck is in it.
    let new =
        call(&engine, "new_deck", json!({"path":"new.deck","title":"Plan","pack":"lark"})).await;
    assert_eq!(new["isError"], false, "{new}");
    let out = call(&engine, "export", json!({"path":"new.deck","format":"pptx"})).await;
    assert!(!out.to_string().contains("template.pptx"), "{out}");
    let again = call(&engine, "draft_pack", ask).await;
    assert!(again.to_string().contains("installed already"), "{again}");
    let wrong = call(&engine, "draft_pack", json!({"file":"new.deck/deck.json","name":"b"})).await;
    assert!(wrong.to_string().contains("No pack was made"), "{wrong}");
    assert!(!dir.path().join("packs/b").exists());
}

#[tokio::test]
async fn a_deck_is_drawn_checked_and_exported_in_its_own_pack() {
    let dir = tempfile::tempdir().unwrap();
    let example =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/packs/larkspur");
    let folder = dir.path().join("packs/larkspur");
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["pack.json", "tokens.json"] {
        std::fs::copy(example.join(file), folder.join(file)).unwrap();
    }
    let engine = engine(dir.path());

    let refused =
        call(&engine, "new_deck", json!({"path":"x.deck","title":"X","pack":"other"})).await;
    assert_eq!(refused["isError"], true);
    let why = refused["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("`other` is not installed") && why.contains("larkspur"), "{why}");
    assert!(!dir.path().join("x.deck").exists());

    call(&engine, "new_deck", json!({"path":"p.deck","title":"Plan","pack":"larkspur"})).await;
    let read = call(&engine, "read_pack", json!({"path":"p.deck"})).await;
    assert_eq!(read["structuredContent"]["colors"]["accent"], "#5b3a86", "{read}");
    let words = "claim ".repeat(190);
    call(
        &engine,
        "build_slide",
        json!({"path":"p.deck","layout":"title-only","elements":[
        {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
        {"id":"m","zone":"main","type":"text","text": words, "style":{"size":"body-sm"}}]}),
    )
    .await;
    let checked = call(&engine, "check", json!({"path":"p.deck"})).await;
    assert!(checked.to_string().contains("more than the pack's 180"), "{checked}");
    let out = call(&engine, "export", json!({"path":"p.deck","format":"html"})).await;
    let html = dir.path().join(out["structuredContent"]["file"].as_str().unwrap());
    let html = std::fs::read_to_string(html).unwrap();
    assert!(html.contains("#5b3a86") && !html.contains("#2f5d8a"));

    // The export starts from the pack's template, and says when it cannot.
    let plain = call(&engine, "export", json!({"path":"p.deck","format":"pptx"})).await;
    let plain = &plain["structuredContent"];
    let file = dir.path().join(plain["file"].as_str().unwrap());
    let template = folder.join("template.pptx");
    std::fs::copy(file, &template).unwrap();
    // The engine finds a pack's template when it starts.
    let engine = self::engine(dir.path());
    let export = async || {
        let out = call(&engine, "export", json!({"path":"p.deck","format":"pptx"})).await;
        out["structuredContent"].clone()
    };
    assert!(!export().await.to_string().contains("template.pptx"));
    std::fs::write(&template, "not a file").unwrap();
    let told = export().await.to_string();
    assert!(told.contains("`template.pptx` is damaged, or is not"), "{told}");

    // A deck whose pack is not installed is drawn in the neutral one, and says so.
    let file = dir.path().join("q.deck/deck.json");
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Q"})).await;
    let text = std::fs::read_to_string(&file).unwrap().replace("\"neutral\"", "\"gone\"");
    std::fs::write(&file, text).unwrap();
    for _ in 0..200 {
        let out = call(&engine, "read_deck", json!({"path":"q.deck"})).await;
        if out.to_string().contains("`gone` is not installed") {
            // So do the tools whose answer or file shows the neutral look.
            for (tool, args) in [
                ("look", json!({"path":"q.deck","slide":1})),
                ("check", json!({"path":"q.deck"})),
                ("export", json!({"path":"q.deck","format":"pptx"})),
                ("set_review_state", json!({"path":"q.deck","state":"approved"})),
            ] {
                let out = call(&engine, tool, args).await.to_string();
                assert!(out.contains("`gone` is not installed"), "{tool}: {out}");
            }
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("read_deck did not say the pack is missing");
}

#[tokio::test]
async fn every_tool_says_what_it_does_and_what_it_takes() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let ask = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"});
    let listed = canvas_engine::mcp::handle(&engine, ask).await.unwrap()["result"].clone();
    let tools = listed["tools"].as_array().unwrap();
    let names: std::collections::BTreeSet<&str> =
        tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), tools.len(), "a tool name is used twice");
    // At least one of each group: open, read, storyline, build, converse, check and share.
    for name in [
        "open_deck",
        "read_deck",
        "set_storyline",
        "build_slide",
        "await_requests",
        "check",
        "export",
    ] {
        assert!(names.contains(name), "{name} is missing");
    }
    for tool in tools {
        let name = &tool["name"];
        assert!(tool["description"].as_str().unwrap().len() > 30, "{name}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        let known = tool["inputSchema"]["properties"].as_object();
        for field in tool["inputSchema"]["required"].as_array().into_iter().flatten() {
            let field = field.as_str().unwrap();
            assert!(known.is_some_and(|k| k.contains_key(field)), "{name} needs `{field}`");
        }
    }
}

#[tokio::test]
async fn a_block_from_the_page_of_all_files_gets_a_slide_at_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    for (path, title) in [("a.deck", "The plan"), ("team/b.deck", "Costs")] {
        call(&engine, "new_deck", json!({ "path": path, "title": title })).await;
    }
    let deck = engine.module("deck").unwrap();
    let files = deck.files().unwrap();
    let block =
        canvas_engine::EmbedRef { kind: "deck".into(), src: "team/b.deck".into(), view: None };
    let request = json!({ "src": "team/b.deck", "width": 960, "height": 540 });
    let drawn = deck.embed(&engine, &serde_json::from_value(request).unwrap()).await.unwrap();
    let at = files.place(&engine, "a.deck", &block, &drawn).await.unwrap();
    engine.docs.flush("deck:a.deck").await.unwrap();
    let about = files.about(&engine, "a.deck").unwrap();
    assert_eq!(about.size.as_deref(), Some("2 slides"));
    let uses = files.uses(&engine, "a.deck").unwrap();
    assert_eq!(uses.len(), 1);
    assert_eq!((&*uses[0].path, &*uses[0].place.as_ref().unwrap().at), ("team/b.deck", &*at));
    assert_eq!(uses[0].place.as_ref().unwrap().words, "slide 2");
    let said = files.passages(&engine, "a.deck").unwrap();
    assert!(said[0].text.contains("The plan") && said[1].text.contains(&drawn.title), "{said:?}");

    let copy = files.copy(&engine, "team/b.deck", "Costs copy").await.unwrap();
    assert_eq!(copy, "team/costs-copy.deck");
    assert_eq!(files.about(&engine, &copy).unwrap().title, "Costs copy");
}

/// A slide of rows and cards, written the way Claude writes one.
const CARDS: &str = r#"<style>.row{display:flex;gap:16px} .card{flex:1;background:var(--pale);padding:16px;height:300px}</style>
<h1 id="t">Claims wait nine days</h1>
<div id="row" class="row">
<div id="a" class="card"><h3 id="ah">Two queues</h3><p id="ap">Each hands off by email.</p></div>
<div id="b" class="card"><h3 id="bh">Three re-keys</h3><p id="bp">Nobody owns the wait.</p></div>
<div id="c" class="card"><h3 id="ch">One queue</h3><p id="cp">It takes two days.</p></div>
</div>"#;

/// Read a slide as Claude does: what is said of it, and its markup.
async fn read(engine: &Arc<Engine>, path: &str, slide: &Value) -> (Value, String) {
    let out = call(engine, "read_slide", json!({"path":path,"slide":slide,"data":false})).await;
    let (head, html) = text(&out).split_once('\n').unwrap();
    (serde_json::from_str(head).unwrap(), html.to_string())
}

async fn cards(engine: &Arc<Engine>, mode: &str) -> (Value, Value) {
    call(engine, "new_deck", json!({"path":"h.deck","title":"Claims"})).await;
    call(engine, "set_mode", json!({"path":"h.deck","mode":mode})).await;
    let built = call(engine, "build_slide", json!({"path":"h.deck","html":CARDS})).await;
    assert_eq!(built["isError"], false, "{built}");
    (built["structuredContent"]["slide"].clone(), built)
}

#[tokio::test]
async fn a_slide_is_written_as_html_and_answers_with_its_picture_and_places() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (id, built) = cards(&engine, "direct").await;
    assert_eq!(built["content"][1]["type"], "image");
    let drawn = built["structuredContent"]["drawn"].to_string();
    assert!(drawn.contains("“Two queues”") && drawn.contains("\"b "), "{drawn}");
    // The text of an answer has no indents to pay for.
    assert!(!text(&built).contains('\n'), "{built}");
    let quiet = json!({"path":"h.deck","html":"<h1>One</h1>","look":false});
    assert_eq!(call(&engine, "build_slide", quiet).await["content"].as_array().unwrap().len(), 1);

    let (head, html) = read(&engine, "h.deck", &id).await;
    assert_eq!(head["slide"], id);
    assert!(html.starts_with("<section") && html.contains("<p id=\"cp\">It takes two days.</p>"));
    let edit = |args: Value| {
        let mut all = json!({"path":"h.deck","slide":id});
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        call(&engine, "edit_slide", all)
    };
    // Words of the markup, a whole element, a new one beside it, and one taken out.
    let edited = edit(json!({
        "edits":[{"old":"two days","new":"three days"}],
        "html":"<p id=\"ap\">Each hands off by phone.</p><p>Both close at five.</p>",
        "after":"ah","remove":["bp"]
    }))
    .await;
    assert_eq!(edited["isError"], false, "{edited}");
    let (_, html) = read(&engine, "h.deck", &id).await;
    let at = |words: &str| html.find(words).unwrap_or_else(|| panic!("{words} in {html}"));
    assert!(at("Two queues") < at("Both close at five") && at("close at five") < at("by phone"));
    assert!(html.contains("three days") && !html.contains("Nobody owns"));

    // A box around what is there takes it along.
    let boxed = edit(json!({"html":"<div id=\"pair\" class=\"row\"><div id=\"b\" class=\"card\"><h3 id=\"bh\">Three re-keys</h3></div></div>","into":"row"})).await;
    assert_eq!(boxed["isError"], false, "{boxed}");
    let (_, html) = read(&engine, "h.deck", &id).await;
    assert_eq!(html.matches("id=\"b\"").count(), 1, "{html}");
    assert!(html.find("id=\"pair\"") < html.find("id=\"b\""));
}

#[tokio::test]
async fn a_write_with_a_mistake_or_a_loss_is_refused_and_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (id, built) = cards(&engine, "direct").await;
    let version = built["structuredContent"]["version"].clone();
    let before = read(&engine, "h.deck", &id).await.1;
    for (html, says) in [
        ("<h1>A</h1><video src=\"a.mp4\"></video>", "<video> is not used in slides"),
        ("<h1>A</h1><p onclick=\"go()\">B</p>", "never runs code"),
        ("<h1>A</h1><svg></svg>", "draw tool"),
        ("<h1>A</h1><p style=\"color:var(--sky)\">B</p>", "sky"),
        ("<h1>A</h1><p tabindex=\"1\">B</p>", "tabindex"),
        ("<h1>A</h1><img src=\"assets/none.png\" alt=\"\">", "assets/none.png"),
        ("<h1>A</h1><span data-icon=\"no-such-icon\"></span>", "no-such-icon"),
        ("<style>h1{position:sticky}</style><h1>A</h1>", "position"),
    ] {
        let said = call(&engine, "build_slide", json!({"path":"h.deck","html":html})).await;
        assert_eq!(said["isError"], true, "{html}: {said}");
        assert!(text(&said).contains(says), "{html}: {}", text(&said));
    }
    let build = |args: Value| {
        let mut all = json!({"path":"h.deck","slide":id});
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        call(&engine, "build_slide", all)
    };
    let blind = build(json!({"html":"<h1 id=\"t\">New</h1>"})).await;
    assert!(text(&blind).contains("Give its `version`"), "{blind}");
    let less = CARDS.replace("<p id=\"cp\">It takes two days.</p>", "");
    let lost = build(json!({"html":less,"based_on":version})).await;
    assert!(text(&lost).contains("`cp` (text) “It takes two days.”"), "{lost}");
    assert_eq!(read(&engine, "h.deck", &id).await.1, before, "nothing changed");
    let named = build(json!({"html":less,"based_on":version,"remove":["cp"]})).await;
    assert_eq!(named["isError"], false, "{named}");
}

#[tokio::test]
async fn arrange_moves_lines_up_spaces_and_puts_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (id, _) = cards(&engine, "direct").await;
    let arrange = |args: Value| {
        let mut all = json!({"path":"h.deck","slide":id});
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        call(&engine, "arrange", all)
    };
    // `id x,y WxH …`
    let place = |out: &Value, id: &str| -> Vec<f64> {
        let lines = out["structuredContent"]["drawn"].as_array().expect("places").clone();
        let line = lines.iter().filter_map(Value::as_str).find(|l| l.split(' ').next() == Some(id));
        let mut parts = line.unwrap().split(' ').skip(1);
        let mut pair = |by: char| {
            let (a, b) = parts.next().unwrap().split_once(by).unwrap();
            [a.parse().unwrap(), b.parse().unwrap()]
        };
        [pair(','), pair('x')].concat()
    };
    let moved = arrange(json!({"elements":["b"],"to":{"x":700,"y":380},"size":{"w":200}})).await;
    assert_eq!(moved["isError"], false, "{moved}");
    assert_eq!(place(&moved, "b")[..3], [700.0, 380.0, 200.0]);
    let lined = arrange(json!({"elements":["a","b","c"],"align":"top"})).await;
    assert_eq!(place(&lined, "a")[1], place(&lined, "b")[1]);
    let spaced = arrange(json!({"elements":["a","b","c"],"space":"across","gap":10})).await;
    let [a, b] = ["a", "b"].map(|id| place(&spaced, id));
    assert!((a[0] + a[2] + 10.0 - b[0]).abs() <= 1.0, "{spaced}");
    // A card taken along with words that stand on it at a place of their own: each moves as far.
    let on_card = arrange(json!({"elements":["ap"],"to":{"x":a[0] + 20.0,"y":a[1] + 60.0}})).await;
    let was = ["a", "ap"].map(|id| place(&on_card, id));
    for ids in [["a", "ap"], ["ap", "a"]] {
        let both = arrange(json!({"elements":ids,"by":{"x":30}})).await;
        for (id, was) in ["a", "ap"].iter().zip(&was) {
            assert!((place(&both, id)[0] - was[0] - 30.0).abs() <= 1.0, "{ids:?} {both} {was:?}");
        }
        arrange(json!({"elements":ids,"by":{"x":-30}})).await;
    }
    let back = arrange(json!({"elements":["a","ap","b","c"],"put_back":true})).await;
    let (_, html) = read(&engine, "h.deck", &id).await;
    assert!(!html.contains("data-moved"), "{back} {html}");
    let later = arrange(json!({"elements":["a"],"order":"forward"})).await;
    assert!(place(&later, "b")[0] < place(&later, "a")[0], "{later}");
    for (args, says) in [
        (json!({"elements":["a"]}), "say what to do"),
        (json!({"elements":["none"],"by":{"x":1}}), "no element `none`"),
        (json!({"elements":["a","b"],"group":true}), "<div>"),
        (json!({"elements":["a"],"align":"left"}), "lines up `with`"),
    ] {
        let said = arrange(args).await;
        assert!(text(&said).contains(says), "{said}");
    }
    // Boxes on an old layout: grouped, moved as one, and taken apart.
    let shape = |id: &str, x: u32| json!({"id":id,"type":"shape","shape":"rect","text":id,"box":{"x":x,"y":2,"w":2,"h":1}});
    let old = json!({"path":"h.deck","layout":"blank","elements":[shape("p",1),shape("q",4)]});
    let old = call(&engine, "build_slide", old).await["structuredContent"]["slide"].clone();
    let on = |args: Value| {
        let mut all = json!({"path":"h.deck","slide":old});
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        call(&engine, "arrange", all)
    };
    let grouped = on(json!({"elements":["p","q"],"group":true,"by":{"x":96}})).await;
    let data = call(&engine, "read_slide", json!({"path":"h.deck","slide":old})).await;
    let group = data["structuredContent"]["slide"]["elements"][0].clone();
    assert_eq!((&group["type"], &group["box"]["x"]), (&json!("group"), &json!(2.0)), "{grouped}");
    let inner = on(json!({"elements":["p"],"by":{"x":9}})).await;
    assert!(text(&inner).contains("is in the group"), "{inner}");
    let apart = on(json!({"elements":[group["id"]],"group":false})).await;
    assert_eq!(place(&apart, "q")[0], 480.0, "{apart}");
}

#[tokio::test]
async fn restyle_changes_many_slides_as_one_change() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (first, _) = cards(&engine, "direct").await;
    call(&engine, "build_slide", json!({"path":"h.deck","html":CARDS})).await;
    call(&engine, "set_mode", json!({"path":"h.deck","mode":"suggest"})).await;
    let restyle = |args: Value| {
        let mut all = json!({"path":"h.deck","reason":"Calmer headings.","batch":"calm"});
        all.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        call(&engine, "restyle", all)
    };
    for (args, says) in [
        (json!({"tag":"h3","set":"color:var(--sky)"}), "sky"),
        (json!({"set":"color:var(--accent)"}), "which elements"),
        (json!({"tag":"h3"}), "`set` or `unset`"),
        (json!({"class":"none","set":"color:var(--accent)"}), "fits"),
    ] {
        let said = restyle(args).await;
        assert!(said["isError"] == true && text(&said).contains(says), "{said}");
    }
    // A tag that goes without saying in the model is found too.
    let plain = restyle(json!({"tag":"p","set":"font-weight:600","batch":"plain"})).await;
    assert_eq!(plain["structuredContent"]["elements"], 6, "{plain}");
    let args = json!({"path":"h.deck","batch":"plain","action":"reject"});
    call(&engine, "resolve_suggestion", args).await;
    let done = restyle(json!({"tag":"h3","set":"color:var(--accent);font-size:12pt"})).await;
    let out = &done["structuredContent"];
    assert_eq!(out["suggestions"].as_array().map(Vec::len), Some(2), "{done}");
    assert_eq!(out["elements"], 6, "{done}");
    let taken = call(
        &engine,
        "resolve_suggestion",
        json!({"path":"h.deck","batch":"calm","action":"accept"}),
    )
    .await;
    assert_eq!(taken["isError"], false, "{taken}");
    let (_, html) = read(&engine, "h.deck", &first).await;
    assert_eq!(html.matches("color:var(--accent);font-size:12pt").count(), 3, "{html}");
}

#[tokio::test]
async fn claude_takes_back_its_last_change_and_leaves_the_persons() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (id, _) = cards(&engine, "direct").await;
    let undo = || call(&engine, "undo_change", json!({"path":"h.deck"}));
    let edit = |old: &str, new: &str| {
        let edits = json!([{"old":old,"new":new}]);
        call(&engine, "edit_slide", json!({"path":"h.deck","slide":id,"edits":edits}))
    };
    let original = read(&engine, "h.deck", &id).await.1;
    edit("Two queues", "Two long queues").await;
    // The person changes another card of the same row.
    let live = engine.docs.open("deck:h.deck").await.unwrap();
    let type_over = |id: &Value, part: &str, words: &str| {
        let mut slide = live::snapshot(live.doc()).unwrap().slides[id.as_str().unwrap()].clone();
        slide.element_mut(part).unwrap().body = deck_model::Body::Text { text: words.into() };
        live::write_one_slide(&mut live.doc().transact_mut(), &slide);
    };
    type_over(&id, "cp", "It takes one day.");
    let undone = undo().await;
    assert_eq!(undone["structuredContent"]["undone"], "edit_slide", "{undone}");
    let now = read(&engine, "h.deck", &id).await.1;
    assert_eq!(now, original.replace("It takes two days.", "It takes one day."));

    // The same words changed by both: the person's stay, and Claude is told.
    edit("Two queues", "Two long queues").await;
    type_over(&id, "ah", "Two slow queues");
    let left = undo().await;
    assert!(text(&left).contains("the person changed `ah`"), "{left}");
    assert!(read(&engine, "h.deck", &id).await.1.contains("Two slow queues"));

    // A suggestion, then the slide it was made on, then the deck's first slide stays: that was
    // made by new_deck, which is no change to take back.
    call(&engine, "set_mode", json!({"path":"h.deck","mode":"suggest"})).await;
    let args = json!({"path":"h.deck","slide":id,"reason":"Shorter.","edits":[{"old":"Three re-keys","new":"Re-keys"}]});
    let made = call(&engine, "edit_slide", args).await;
    assert!(made["structuredContent"]["suggestion"].is_object(), "{made}");
    assert_eq!(undo().await["isError"], false);
    let list = call(&engine, "list_suggestions", json!({"path":"h.deck"})).await;
    assert_eq!(list["structuredContent"]["suggestions"], json!([]), "{list}");
    let kept = undo().await;
    assert!(text(&kept).contains("the person changed slide"), "{kept}");
    assert!(text(&undo().await).contains("Nothing to take back"));
}

#[tokio::test]
async fn look_shows_all_slides_on_one_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (id, _) = cards(&engine, "direct").await;
    let sheet = call(&engine, "look", json!({"path":"h.deck"})).await;
    assert_eq!(sheet["structuredContent"]["slides"], 2, "{}", text(&sheet));
    let (w, h) = png_size(&sheet);
    assert!(w <= 1568 && h < 500, "{w} by {h}");
    let titles: Vec<Value> = (0..33).map(|n| json!({"title":format!("Page {n}")})).collect();
    let mut story = vec![json!({"id":id,"title":"Claims"})];
    story.extend(titles);
    let cover =
        call(&engine, "read_deck", json!({"path":"h.deck"})).await["structuredContent"]["slides"]
            [0]["id"]
            .clone();
    story.insert(0, json!({"id":cover,"title":"Claims"}));
    call(&engine, "set_storyline", json!({"path":"h.deck","slides":story})).await;
    let first = call(&engine, "look", json!({"path":"h.deck"})).await;
    assert_eq!(first["structuredContent"]["next"], 31, "{}", text(&first));
    let rest = call(&engine, "look", json!({"path":"h.deck","from":31})).await;
    assert!(rest["structuredContent"].get("next").is_none());
    let wrong = call(&engine, "look", json!({"path":"h.deck","element":"t"})).await;
    assert!(text(&wrong).contains("give `slide` too"), "{wrong}");
}

#[tokio::test]
async fn another_layout_takes_the_content_of_the_matching_zones() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"h.deck","title":"Claims"})).await;
    call(&engine, "set_mode", json!({"path":"h.deck","mode":"direct"})).await;
    let built = json!({"path":"h.deck","layout":"title-only","elements":[
        {"id":"t","zone":"title","type":"text","text":"Claims wait"},
        {"id":"b","zone":"main","type":"text","text":"- Two queues\n- Three re-keys"}]});
    let id = call(&engine, "build_slide", built).await["structuredContent"]["slide"].clone();
    let edit = json!({"path":"h.deck","slide":id,"layout":"two-columns","edits":[{"old":"Three re-keys","new":"Re-keys"}]});
    let edited = call(&engine, "edit_slide", edit).await;
    assert_eq!(edited["isError"], false, "{edited}");
    let data = call(&engine, "read_slide", json!({"path":"h.deck","slide":id})).await;
    let slide = &data["structuredContent"]["slide"];
    assert_eq!(slide["layout"], "two-columns");
    assert_eq!(slide["elements"][1]["zone"], "left", "{slide}");
    assert_eq!(slide["elements"][1]["text"], "- Two queues\n- Re-keys");
}

#[tokio::test]
async fn a_rewrite_keeps_the_ids_of_what_stays() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"h.deck","title":"Sites"})).await;
    let html = |list: &str| format!("<h1>Two sites are live</h1><div class=\"col\">{list}</div>");
    let first = html("<p>Austin is live</p><p>Boise is live since July</p><p>Denver waits</p>");
    let made = call(&engine, "build_slide", json!({"path":"h.deck","html":first})).await;
    let version = made["structuredContent"]["version"].clone();
    let texts = |read: &Value| -> Vec<(String, String)> {
        let html = read["content"][0]["text"].as_str().unwrap();
        let ids = html.split("<p id=\"").skip(1);
        ids.map(|p| {
            let (id, rest) = p.split_once("\">").unwrap();
            (id.into(), rest.split('<').next().unwrap().into())
        })
        .collect()
    };
    let read = || call(&engine, "read_slide", json!({"path":"h.deck","slide":2}));
    let before = texts(&read().await);
    let id = |of: &[(String, String)], word: &str| {
        of.iter().find(|(_, t)| t.starts_with(word)).map(|(id, _)| id.clone())
    };

    // A line put first and one reworded: what was there keeps its id, and the new line has its own.
    let next = html(
        "<p>Reno is next</p><p>Austin is live</p><p>Boise is live since June</p><p>Denver waits</p>",
    );
    let args = json!({"path":"h.deck","slide":2,"html":next,"based_on":version,"mode":"direct"});
    let done = call(&engine, "build_slide", args).await;
    assert!(done["isError"] != true, "{done}");
    let after = texts(&read().await);
    for word in ["Austin", "Boise", "Denver"] {
        assert_eq!(id(&before, word), id(&after, word), "{before:?} {after:?}");
    }
    assert!(before.iter().all(|(old, _)| Some(old) != id(&after, "Reno").as_ref()));

    // What is really gone is named, with the way to say so.
    let version = done["structuredContent"]["version"].clone();
    let args = json!({"path":"h.deck","slide":2,"html":html("<p>Austin is live</p>"),
        "based_on":version,"mode":"direct"});
    let refused = call(&engine, "build_slide", args).await;
    let said = refused["content"][0]["text"].as_str().unwrap();
    assert!(said.contains("Denver waits") && said.contains("[\"*\"]"), "{said}");
    assert!(!said.contains("Austin"), "{said}");
}

#[tokio::test]
async fn new_elements_stand_in_the_order_they_were_given() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    let (id, _) = cards(&engine, "direct").await;
    for spot in ["after", "before", "into"] {
        let by = if spot == "into" { "c" } else { "cp" };
        let html = "<p>First</p><p>Second</p><p>Third</p>";
        let mut args = json!({"path":"h.deck","slide":id,"html":html});
        args[spot] = json!(by);
        let done = call(&engine, "edit_slide", args).await;
        assert_eq!(done["isError"], false, "{done}");
        let now = read(&engine, "h.deck", &id).await.1;
        let at = ["First", "Second", "Third"].map(|w| now.find(w).unwrap());
        assert!(at.is_sorted(), "{spot}: {now}");
        call(&engine, "undo_change", json!({"path":"h.deck"})).await;
    }
}
