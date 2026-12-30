//! What exported files hold: blocks of another canvas, standard fonts and the talk track.

use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use canvas_engine::embed::{EmbedRequest, EmbedView, NativeChart};
use canvas_engine::yrs::Doc;
use canvas_engine::{Engine, EngineConfig, Module, Persist, ToolError, ToolOutput, ToolSpec};
use deck_canvas::packs::Places;
use deck_canvas::{DeckModule, Packs};
use serde_json::{Value, json};
use tokio::sync::Barrier;

/// Blocks that answer only once all four have been asked for.
static TOGETHER: LazyLock<Barrier> = LazyLock::new(|| Barrier::new(4));

/// A canvas of sheets, whose blocks are a chart, a table or a drawing by what the view names.
struct Sheets;

impl Persist for Sheets {
    fn load(&self, _: &str, _: &Doc) -> anyhow::Result<()> {
        Ok(())
    }
    fn save(&self, _: &str, _: &Doc) -> anyhow::Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }
    fn watch_paths(&self, _: &str) -> Vec<PathBuf> {
        Vec::new()
    }
    fn merge_from_disk(&self, _: &str, _: &Doc, _: &[PathBuf]) -> anyhow::Result<()> {
        Ok(())
    }
}

#[canvas_engine::async_trait]
impl Module for Sheets {
    fn kind(&self) -> &'static str {
        "sheet"
    }
    fn owns(&self, path: &str) -> bool {
        path.ends_with(".sheet")
    }
    fn persist(&self) -> Arc<dyn Persist> {
        Arc::new(Sheets)
    }
    fn tools(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn call(&self, _: &Arc<Engine>, _: &str, _: Value) -> Result<ToolOutput, ToolError> {
        Err(ToolError::new("no tools"))
    }
    async fn embed(&self, _: &Arc<Engine>, asked: &EmbedRequest) -> Result<EmbedView, ToolError> {
        let view = asked.view.as_deref().unwrap_or_default();
        if view == "together" {
            TOGETHER.wait().await;
        }
        let secret = if view == "leaky" { "/root/plans" } else { "" };
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}"><rect width="50" height="50" fill="#123456"/><text x="4" y="16">{secret}</text></svg>"##,
            asked.width, asked.height
        );
        let rows = json!([["Quarter", "Hours"], ["Q1", 1250], ["Q2", 1900]]);
        Ok(EmbedView {
            video: None,
            svg,
            title: "Hours per quarter".into(),
            live: vec![format!("sheet:{}", asked.src)],
            rows: ["chart", "table", "together"]
                .contains(&view)
                .then(|| serde_json::from_value(rows).unwrap()),
            chart: (view == "chart").then(|| "line".into()),
            native_chart: ["money", "money-pie", "secret-source"].contains(&view).then(|| {
                NativeChart {
                    title: Some("Revenue by quarter".into()),
                    chart: if view == "money-pie" { "pie" } else { "column" }.into(),
                    rows: serde_json::from_value(json!([
                        ["", "Revenue"],
                        ["Q1", 1250],
                        ["Q2", 1900]
                    ]))
                    .unwrap(),
                    units: Some("$k".into()),
                    labels: true,
                    source: Some(
                        if view == "secret-source" { "/root/plans" } else { "Finance" }.into(),
                    ),
                    ..NativeChart::default()
                }
            }),
            problem: None,
        })
    }
}

fn engine(root: &std::path::Path) -> Arc<Engine> {
    let mut config = EngineConfig::from_env("deck-canvas-test", "0.0.0", "test", 0);
    config.root = root.to_path_buf();
    config.state_dir = root.join(".deck-canvas");
    let packs = Packs::read(&Places::default());
    let fonts = packs.fonts();
    let deck = Arc::new(DeckModule::new(root.to_path_buf(), packs));
    Engine::new(config, vec![deck, Arc::new(Sheets)], fonts).unwrap()
}

async fn call(engine: &Arc<Engine>, name: &str, args: Value) -> Value {
    let message = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
    canvas_engine::mcp::handle(engine, message).await.unwrap()["result"].clone()
}

/// The parts of a package our own writer made, by name.
fn parts(file: &[u8]) -> Vec<(String, Vec<u8>)> {
    let two = |at: usize| u16::from_le_bytes([file[at], file[at + 1]]) as usize;
    let mut out = Vec::new();
    let mut at = 0;
    while file[at..].starts_with(b"PK\x03\x04") {
        let (method, packed) = (two(at + 8), two(at + 18) + (two(at + 20) << 16));
        let name = at + 30;
        let data = name + two(at + 26) + two(at + 28);
        let bytes = &file[data..data + packed];
        let mut plain = Vec::new();
        match method {
            0 => plain.extend_from_slice(bytes),
            _ => {
                flate2::read::DeflateDecoder::new(bytes).read_to_end(&mut plain).unwrap();
            }
        }
        out.push((String::from_utf8(file[name..name + two(at + 26)].to_vec()).unwrap(), plain));
        at = data + packed;
    }
    out
}

#[tokio::test]
async fn blocks_are_asked_for_together_across_slides() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Plan"})).await;
    let embed = |id: &str, x: f64| {
        json!({"id":id,"box":{"x":x,"y":1.0,"w":5.0,"h":3.0},"type":"embed","kind":"sheet",
            "src":"plan.sheet","view":"together"})
    };
    for _ in 0..2 {
        let slide = json!({"path":"d.deck","layout":"blank","elements":[embed("e-a", 0.5), embed("e-b", 6.5)]});
        let built = call(&engine, "build_slide", slide).await;
        assert_eq!(built["isError"], false, "{built}");
    }
    // Asked for in turn, each would wait for the others until its time is up, and be left out.
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pptx"})).await;
    assert_eq!(done["isError"], false, "{done}");
    let file = dir.path().join(done["structuredContent"]["file"].as_str().unwrap());
    let parts = parts(&std::fs::read(file).unwrap());
    for slide in ["ppt/slides/slide2.xml", "ppt/slides/slide3.xml"] {
        let xml = &parts.iter().find(|(n, _)| n == slide).expect(slide).1;
        assert_eq!(String::from_utf8_lossy(xml).matches("<a:tbl>").count(), 2, "{slide}");
    }
}

#[tokio::test]
async fn a_block_with_rows_is_a_chart_or_a_table_and_any_other_a_picture() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Plan"})).await;
    let embed = |id: &str, x: f64, kind: &str, view: &str| {
        json!({"id":id,"box":{"x":x,"y":1.0,"w":2.8,"h":3.0},"type":"embed","kind":kind,
            "src":"plan.sheet","view":view})
    };
    let slide = json!({"path":"d.deck","layout":"blank","elements":[
        embed("e-chart", 0.5, "sheet", "chart"),
        embed("e-table", 3.6, "sheet", "table"),
        embed("e-shot", 6.7, "sheet", "shot"),
        embed("e-other", 9.8, "motion", "clip"),
        {"id":"line","type":"connector","from":{"element":"e-chart"},"to":{"element":"e-table"}}]});
    let built = call(&engine, "build_slide", slide).await;
    assert_eq!(built["isError"], false, "{built}");
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pptx"})).await;
    assert_eq!(done["isError"], false, "{done}");

    let file = dir.path().join(done["structuredContent"]["file"].as_str().unwrap());
    let parts = parts(&std::fs::read(file).unwrap());
    let part = |name: &str| &parts.iter().find(|(n, _)| n == name).expect(name).1;
    let slide = String::from_utf8(part("ppt/slides/slide2.xml").clone()).unwrap();
    let chart = String::from_utf8(part("ppt/charts/chart1.xml").clone()).unwrap();
    assert!(chart.contains("<c:lineChart>") && chart.contains("1900"));
    assert!(slide.contains("Hours per quarter") && slide.contains("<a:tbl>"));
    assert!(slide.contains("1250") && slide.contains("<p:pic>"));
    assert!(part("ppt/media/image1.png").starts_with(b"\x89PNG"));

    // Each keeps its reference, so an import can make it live again.
    for (tag, view) in
        [("graphicFrame", "chart"), ("graphicFrame", "table"), ("pic", "shot"), ("sp", "clip")]
    {
        let at = slide.find(&format!("src=\"plan.sheet\" view=\"{view}\"")).expect(view);
        let shape = slide[..at].rfind("<p:nv").unwrap();
        let name = if tag == "graphicFrame" { "nvGraphicFramePr" } else { "nv" };
        assert!(slide[shape..].starts_with(&format!("<p:{name}")), "{view}");
        assert!(slide[..shape].ends_with(&format!("<p:{tag}>")), "{view}");
    }
    // A connector holds on to them, and a table it ends at is as tall as the block was.
    assert!(slide.contains("<a:stCxn") && slide.contains("<a:endCxn"));
    let table = &slide[slide.find("name=\"e-table\"").unwrap()..];
    assert!(table[..table.find("<a:tbl>").unwrap()].contains("cy=\"2743200\""));
    assert_eq!(slide.matches("descr=\"Hours per quarter\"").count(), 3);
    let said = done.to_string();
    assert!(
        said.contains("the embedded motion block")
            && said.contains("Install the motion")
            && !said.contains("the embedded sheet")
    );

    // What a block shows is scanned before it goes into the file.
    let leaky = json!({"path":"d.deck","layout":"blank","elements":[
        embed("e-leaky", 0.5, "sheet", "leaky")]});
    call(&engine, "build_slide", leaky).await;
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pptx"})).await;
    assert_eq!(done["isError"], true);
    assert!(done.to_string().contains("The embed `e-leaky` shows"), "{done}");
}

#[tokio::test]
async fn a_chart_in_dollars_stays_one_with_its_units_and_source() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Plan"})).await;
    let embed = |id: &str, x: f64, view: &str| {
        json!({"id":id,"box":{"x":x,"y":1.0,"w":5.5,"h":4.0},"type":"embed","kind":"sheet",
            "src":"plan.sheet","view":view})
    };
    let slide = json!({"path":"d.deck","layout":"blank","elements":[
        embed("e-money", 0.5, "money"), embed("e-pie", 6.8, "money-pie")]});
    call(&engine, "build_slide", slide).await;
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pptx"})).await;
    assert_eq!(done["isError"], false, "{done}");
    let file = std::fs::read(dir.path().join("build/d.pptx")).unwrap();
    let parts = parts(&file);
    let part = |name: &str| {
        let (_, bytes) = parts.iter().find(|(n, _)| n == name).expect(name);
        String::from_utf8(bytes.clone()).unwrap()
    };
    let slide = part("ppt/slides/slide2.xml");
    assert_eq!(slide.matches("Revenue by quarter").count(), 2);
    assert_eq!(slide.matches("Source: Finance").count(), 2);
    assert!(!slide.contains("<p:pic>") && slide.contains("view=\"money\""));
    for chart in ["ppt/charts/chart1.xml", "ppt/charts/chart2.xml"] {
        assert!(part(chart).contains("&quot;$&quot;#,##0&quot;k&quot;"), "{chart}");
    }

    // Its words are scanned too, though the picture does not show them.
    let secret =
        json!({"path":"d.deck","layout":"blank","elements":[embed("e-s", 0.5, "secret-source")]});
    call(&engine, "build_slide", secret).await;
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pptx"})).await;
    assert!(done.to_string().contains("The embed `e-s` shows"), "{done}");
}

#[tokio::test]
async fn standard_fonts_fit_every_slide_again() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Fonts"})).await;
    let text = |id: &str, y: f64, h: f64, words: &str| json!({"id":id,"box":{"x":1.0,"y":y,"w":4.0,"h":h},"type":"text","text":words});
    let long = "Claims wait nine days because every form is checked by hand";
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"d.deck","layout":"blank","elements":[
            text("snug", 1.0, 0.62, long), text("short", 2.0, 0.6, "Nine days"),
            text("full", 3.0, 0.3, &long.repeat(3))]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");

    let mut sizes = Vec::new();
    for fonts in ["pack", "standard"] {
        let args = json!({"path":"d.deck","format":"pptx","fonts":fonts});
        let out = call(&engine, "export", args).await;
        assert_eq!(out["isError"], false, "{out}");
        let notes = out["structuredContent"]["notes"].to_string();
        assert_eq!(notes.contains("`full` runs past its frame"), fonts == "standard", "{notes}");
        assert!(!notes.contains("`snug`") && !notes.contains("`short`"), "{notes}");
        let file = std::fs::read(dir.path().join("build/d.pptx")).unwrap();
        let parts = parts(&file);
        let text = |name: &str| {
            let (_, bytes) = parts.iter().find(|(n, _)| n == name).unwrap();
            String::from_utf8(bytes.clone()).unwrap()
        };
        let theme = text("ppt/theme/theme1.xml");
        assert_eq!(theme.contains("typeface=\"Arial\""), fonts == "standard");
        let slide = text("ppt/slides/slide2.xml");
        let size = |words: &str| -> u32 {
            let before = &slide[..slide.find(words).unwrap()];
            let at = before.rfind(" sz=\"").unwrap() + 5;
            before[at..].split('"').next().unwrap().parse().unwrap()
        };
        sizes.push((size("Claims wait"), size("Nine days")));
    }
    assert_eq!(sizes[0].0, sizes[0].1);
    assert!(sizes[1].0 < sizes[0].0, "{sizes:?}");
    assert_eq!(sizes[1].0, sizes[1].1, "text that looked alike still does");
}

#[tokio::test]
async fn the_talk_track_is_a_script_with_numbers_in() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Claims"})).await;
    let facts = json!({"facts":{"days":{"value":9,"unit":"days"}}});
    std::fs::write(dir.path().join("d.deck/facts.json"), facts.to_string()).unwrap();
    let built = call(
        &engine,
        "build_slide",
        json!({"path":"d.deck","layout":"title-only",
            "notes":"Claims wait {{fact:days}}.\n\n- **Two** are ours",
            "elements":[{"id":"t","zone":"title","type":"text","text":"The wait"},
                {"id":"b","box":{"x":1.0,"y":3.0,"w":4.0,"h":1.0},"type":"text","text":"Ours",
                 "build":1}]}),
    )
    .await;
    assert_eq!(built["isError"], false, "{built}");
    let out = call(&engine, "export", json!({"path":"d.deck","format":"script"})).await;
    let done = &out["structuredContent"];
    assert_eq!(done["file"], "build/d.script.md", "{out}");
    assert_eq!(done["notes"], json!(["There are no speaker notes for slide 1 (Claims)."]));
    let script = std::fs::read_to_string(dir.path().join("build/d.script.md")).unwrap();
    let slide = "## 2. The wait\n\n_About 5 seconds · 1 step to bring in_\n\n\
> Claims wait 9 days.\n\n- **Two** are ours\n";
    assert!(script.contains(slide), "{script}");

    let args = json!({"path":"d.deck","slide":2,"notes":"See /root/plans/talk.md"});
    call(&engine, "set_notes", args).await;
    let out = call(&engine, "export", json!({"path":"d.deck","format":"script"})).await;
    assert_eq!(out["isError"], true, "{out}");
}

#[tokio::test]
async fn numbers_of_a_chart_with_no_room_are_said_before_sharing() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"d.deck","title":"Plan"})).await;
    let mut rows = vec![json!(["", "A"])];
    rows.extend((0..40).map(|i| json!([format!("Region {i}"), 1_234_567 + i])));
    let slide = json!({"path":"d.deck","layout":"blank","elements":[{"id":"e-many",
        "box":{"x":1.0,"y":1.0,"w":4.0,"h":2.0},"type":"chart","chart":"column","labels":true,
        "source":"Finance","data":{"rows":rows}}]});
    call(&engine, "build_slide", slide).await;
    let checked = call(&engine, "check", json!({"path":"d.deck"})).await.to_string();
    assert!(checked.contains("Chart `e-many`: ") && checked.contains("no room"), "{checked}");
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pdf"})).await;
    assert!(done.to_string().contains("Chart `e-many`: "), "{done}");
    // A slide of charts with a held axis is named once.
    let chart = |id: &str, x: f64| {
        json!({"id":id,"box":{"x":x,"y":1.0,"w":5.0,"h":4.0},"type":"chart","chart":"stackedColumn",
            "labels":true,"source":"Finance","data":{"rows":[["","A","B","C"],["Q1",400,-90,60],["Q2",300,-80,50]]}})
    };
    let slide =
        json!({"path":"d.deck","layout":"blank","elements":[chart("e-a", 0.5), chart("e-b", 6.5)]});
    call(&engine, "build_slide", slide).await;
    let done = call(&engine, "export", json!({"path":"d.deck","format":"pptx"})).await.to_string();
    assert!(done.contains("a chart on slide 3 in PowerPoint"), "{done}");
}
