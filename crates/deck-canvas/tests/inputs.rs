//! Input files read and brought into a deck, over MCP the way Claude Code does it.

use std::path::Path;
use std::sync::Arc;

use canvas_engine::{Engine, EngineConfig};
use deck_canvas::packs::{Places, shipped};
use deck_canvas::{DeckModule, Packs};
use deck_export::xlsx::{Cell, workbook};
use serde_json::{Value, json};

fn engine(root: &Path) -> Arc<Engine> {
    let mut config = EngineConfig::from_env("deck-canvas-test", "0.0.0", "test", 0);
    config.root = root.to_path_buf();
    config.state_dir = root.join(".deck-canvas");
    let packs = Packs::read(&Places { shipped: shipped(), ..Places::default() });
    let fonts = packs.fonts();
    let module = Arc::new(DeckModule::new(root.to_path_buf(), packs));
    Engine::new(config, vec![module], fonts).unwrap()
}

/// Call a tool that is to work, and return its answer.
async fn call(engine: &Arc<Engine>, name: &str, args: Value) -> Value {
    let out = raw(engine, name, args).await;
    assert_eq!(out["isError"], false, "{out}");
    out["structuredContent"].clone()
}

/// Call a tool that is to refuse, and return why.
async fn refused(engine: &Arc<Engine>, name: &str, args: Value) -> String {
    let out = raw(engine, name, args).await;
    assert_eq!(out["isError"], true, "{out}");
    out["content"][0]["text"].as_str().unwrap().to_string()
}

async fn raw(engine: &Arc<Engine>, name: &str, args: Value) -> Value {
    let message = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
    canvas_engine::mcp::handle(engine, message).await.unwrap()["result"].clone()
}

fn put(root: &Path, file: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A workbook with one sheet, `Sheet1`: hours saved by quarter, and a total.
fn hours() -> Vec<u8> {
    let text = |t: &str| Cell::Text(t.into());
    workbook(&[
        vec![text("Quarter"), text("Hours saved"), text("Cost, $k")],
        vec![text("Q1"), Cell::Number(1240.5), Cell::Number(38.0)],
        vec![text("Q2"), Cell::Number(1910.0), Cell::Number(41.25)],
        vec![text("Total"), Cell::Number(3150.5), Cell::Number(79.25)],
    ])
    .unwrap()
}

#[tokio::test]
async fn a_chart_shows_the_numbers_of_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    put(dir.path(), "inputs/Hours 2026.xlsx", hours());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Hours"})).await;

    let read = call(&engine, "read_input", json!({"file":"inputs/Hours 2026.xlsx"})).await;
    assert_eq!(read["sheet"], "Sheet1");
    assert_eq!(read["range"], "A1:C4");
    assert!(read["csv"].as_str().unwrap().contains("Q1,1240.5,38\n"), "{read}");

    let ask = json!({"path":"q.deck","file":"inputs/Hours 2026.xlsx","range":"Sheet1!A1:C3"});
    let kept = call(&engine, "bring_input", ask.clone()).await;
    assert_eq!(
        kept,
        json!({
            "csv": "data/hours-2026-sheet1.csv",
            "header": ["Quarter", "Hours saved", "Cost, $k"],
            "rows": 2,
            "source": "Hours 2026.xlsx, Sheet1!A1:C3"
        })
    );
    // The same rows again are the same file.
    assert_eq!(call(&engine, "bring_input", ask).await, kept);

    let slide = json!({"path":"q.deck","layout":"exhibit","elements":[
        {"id":"e-title","type":"text","zone":"title","text":"Hours saved grew by half"},
        {"id":"e-chart","type":"chart","zone":"main","chart":"column","data":{"csv":kept["csv"]},"source":kept["source"]}
    ]});
    let made = call(&engine, "build_slide", slide).await;
    assert_eq!(made["problems"], json!([]), "{made}");
    let look = raw(&engine, "look", json!({"path":"q.deck","slide":2})).await;
    assert_eq!(look["isError"], false, "{look}");
    let file = std::fs::read_to_string(dir.path().join("q.deck/data/hours-2026-sheet1.csv"));
    let rows = deck_model::csv::parse(&file.unwrap()).unwrap();
    let series = deck_model::layout::chart_series(&rows).unwrap().series;
    assert_eq!(series[0].values, [Some(1240.5), Some(1910.0)]);
    assert_eq!(series[1].values, [Some(38.0), Some(41.25)]);
}

/// A workbook of two sheets, each with a name `Hours` of its own, and rows 2 and 3 hidden.
fn hidden_rows() -> Vec<u8> {
    let mut zip = deck_export::zip::Zip::new();
    let rel = |id: &str, kind: &str, to: &str| {
        format!(r#"<Relationship Id="{id}" Type="http://x.example/{kind}" Target="{to}"/>"#)
    };
    let rels = |inner: String| format!("<Relationships>{inner}</Relationships>");
    let sheet = r#"<worksheet><sheetData><row><c><v>1</v></c></row>
<row hidden="1"><c><v>2</v></c></row><row hidden="1"><c><v>3</v></c></row></sheetData></worksheet>"#;
    let book = r#"<workbook xmlns:r="r"><sheets><sheet name="A" r:id="r1"/><sheet name="B" r:id="r2"/>
<sheet name="C" r:id="r3"/></sheets><definedNames><definedName name="Hours" localSheetId="0">A!$A$1</definedName>
<definedName name="Hours" localSheetId="1">B!$A$1:$A$3</definedName></definedNames></workbook>"#;
    let sheets = rel("r1", "worksheet", "a.xml") + &rel("r2", "worksheet", "a.xml");
    let sheets = sheets + &rel("r3", "worksheet", "lost.xml");
    for (name, body) in [
        ("_rels/.rels", rels(rel("r1", "officeDocument", "xl/workbook.xml"))),
        ("xl/_rels/workbook.xml.rels", rels(sheets)),
        ("xl/workbook.xml", book.into()),
        ("xl/a.xml", sheet.into()),
    ] {
        zip.add(name, body.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

#[tokio::test]
async fn hidden_rows_shared_names_and_lost_sheets_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Inputs"})).await;
    put(dir.path(), "h.xlsx", hidden_rows());
    let ask = json!({"path":"q.deck","file":"h.xlsx","range":"A!A2:A3"});
    assert!(refused(&engine, "bring_input", ask).await.contains("all hidden"));
    let ask = json!({"path":"q.deck","file":"h.xlsx","range":"A!A2:A3","hidden":true});
    assert_eq!(call(&engine, "bring_input", ask).await["rows"], 1);

    let hours = json!({"file":"h.xlsx","range":"hours"});
    assert!(refused(&engine, "read_input", hours).await.contains("which `sheet`: `A`, `B`"));
    let hours = json!({"file":"h.xlsx","range":"hours","sheet":"B","hidden":true});
    assert_eq!(call(&engine, "read_input", hours).await["csv"], "1\n2\n3\n");

    let all = call(&engine, "read_input", json!({"file":"h.xlsx"})).await;
    assert_eq!(all["sheets"][0]["firstRows"], "1\n");
    assert!(all["sheets"][2]["problem"].as_str().unwrap().contains("is missing"), "{all}");
}

#[tokio::test]
async fn csv_text_and_pictures_are_inputs_too() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Inputs"})).await;

    // Saved by an older spreadsheet program, in the Windows Western set.
    put(dir.path(), "in/sites.csv", b"Site,Days\r\nZ\xfcrich,\"1,200\"\r\nLeeds,9\r\n");
    let ask = json!({"path":"q.deck","file":"in/sites.csv","range":"A1:B2","name":"Site days"});
    let kept = call(&engine, "bring_input", ask).await;
    assert_eq!(kept["csv"], "data/site-days.csv");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("q.deck/data/site-days.csv")).unwrap(),
        "Site,Days\nZürich,\"1,200\"\n"
    );

    // Saved where the comma is the decimal sign; blank lines keep their place.
    put(dir.path(), "in/eu.csv", "Plan\n\nQuarter;Hours;Share\nQ1;1240,5;12,5%\n");
    let ask = json!({"path":"q.deck","file":"in/eu.csv","range":"A3:C4"});
    let kept = call(&engine, "bring_input", ask).await;
    assert_eq!(kept["source"], "eu.csv, A3:C4");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("q.deck/data/eu.csv")).unwrap(),
        "Quarter,Hours,Share\nQ1,1240.5,12.5\n"
    );

    let memo: String = (1..=3000).map(|n| format!("Line {n} of the memo\n")).collect();
    put(dir.path(), "in/memo.md", &memo);
    let first = call(&engine, "read_input", json!({"file":"in/memo.md"})).await;
    let next = first["next"].as_u64().unwrap();
    let rest = call(&engine, "read_input", json!({"file":"in/memo.md","from":next})).await;
    let both = [&first, &rest].map(|p| p["text"].as_str().unwrap()).concat();
    assert_eq!(both, memo);
    assert!(rest.get("next").is_none());

    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>"#;
    put(dir.path(), "in/Logo v1.2.svg", svg);
    let seen = call(&engine, "read_input", json!({"file":"in/Logo v1.2.svg"})).await;
    assert_eq!(seen["picture"], json!({ "width": 40.0, "height": 20.0 }));
    let kept =
        call(&engine, "bring_input", json!({"path":"q.deck","file":"in/Logo v1.2.svg"})).await;
    assert_eq!(kept["src"], "assets/logo-v1-2.svg");
}

#[tokio::test]
async fn what_cannot_be_read_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Inputs"})).await;
    put(dir.path(), "a.xlsx", hours());
    put(dir.path(), "locked.xlsx", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    put(dir.path(), "old.xls", b"x");
    put(dir.path(), "empty.csv", b"");
    let why = async |args: Value| refused(&engine, "read_input", args).await;
    assert!(why(json!({"file":"../a.xlsx"})).await.contains("inside the project"));
    assert!(why(json!({"file":"none.xlsx"})).await.contains("could not be read"));
    assert!(why(json!({"file":"locked.xlsx"})).await.contains("password"));
    assert!(why(json!({"file":"old.xls"})).await.contains("save it as .xlsx"));
    assert!(why(json!({"file":"empty.csv"})).await.contains("is empty"));
    assert!(why(json!({"file":"a.xlsx","sheet":"Q9"})).await.contains("it has `Sheet1`"));
    assert!(why(json!({"file":"a.xlsx","range":"budget"})).await.contains("neither a range"));
    assert!(why(json!({"file":"a.xlsx","range":"H1:J9"})).await.contains("`H1:J9` of `a.xlsx`"));
    let nowhere = json!({"path":"none.deck","file":"a.xlsx"});
    assert!(refused(&engine, "bring_input", nowhere).await.contains("new_deck"));
    #[cfg(unix)]
    {
        let away = tempfile::tempdir().unwrap();
        put(away.path(), "b.xlsx", hours());
        std::os::unix::fs::symlink(away.path().join("b.xlsx"), dir.path().join("b.xlsx")).unwrap();
        assert!(why(json!({"file":"b.xlsx"})).await.contains("outside the project"));
    }
}

/// A memo with a heading, a sentence and a small table.
fn memo() -> Vec<u8> {
    let mut zip = deck_export::zip::Zip::new();
    let p = |text: &str| format!("<p><r><t>{text}</t></r></p>");
    let tc = |text: &str| format!("<tc>{}</tc>", p(text));
    let table = format!(
        "<tbl><tr>{}{}</tr><tr>{}{}</tr></tbl>",
        tc("Queue"),
        tc("Days"),
        tc("Intake"),
        tc("9")
    );
    let head = r#"<p><pPr><outlineLvl val="0"/></pPr><r><t>Why now</t></r></p>"#;
    let body = [head, &p("Claims wait nine days."), &table].concat();
    let rel = r#"<Relationships><Relationship Id="d" Type="http://x.example/officeDocument" Target="word/document.xml"/></Relationships>"#;
    zip.add("_rels/.rels", rel.as_bytes()).unwrap();
    let body = format!("<document><body>{body}</body></document>");
    zip.add("word/document.xml", body.as_bytes()).unwrap();
    zip.finish().unwrap()
}

#[tokio::test]
async fn a_memo_and_a_sheet_become_a_deck_that_reads_back_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine(dir.path());
    put(dir.path(), "in/memo.docx", memo());
    put(dir.path(), "in/hours.xlsx", hours());
    call(&engine, "new_deck", json!({"path":"q.deck","title":"Claims"})).await;

    let read = call(&engine, "read_input", json!({"file":"in/memo.docx"})).await;
    assert_eq!(
        read["text"],
        "## Why now\n\nClaims wait nine days.\n\n[table-1]\n\n| Queue | Days |\n| --- | --- |\n| Intake | 9 |"
    );
    let ask = json!({"path":"q.deck","file":"in/memo.docx","item":"table-1"});
    let table = call(&engine, "bring_input", ask).await;
    assert_eq!(table["csv"], "data/memo-table-1.csv");
    assert_eq!(table["source"], "memo.docx, table 1");
    let ask = json!({"path":"q.deck","file":"in/hours.xlsx","range":"A1:C3"});
    let rows = call(&engine, "bring_input", ask).await;
    let slide = json!({"path":"q.deck","layout":"exhibit","notes":"Say why.","elements":[
        {"id":"e-title","type":"text","zone":"title","text":"Hours saved grew by half"},
        {"id":"e-chart","type":"chart","zone":"main","chart":"column","data":{"csv":rows["csv"]},"source":rows["source"]}
    ]});
    call(&engine, "build_slide", slide).await;

    // The exported deck, read as an input, has the numbers of the sheet.
    let out = call(&engine, "export", json!({"path":"q.deck","format":"pptx"})).await;
    let file = out["file"].as_str().unwrap();
    let deck = call(&engine, "read_input", json!({"file": file, "from": 2})).await;
    let text = deck["text"].as_str().unwrap();
    // The title is one in PowerPoint too, not a text box that looks like it.
    assert!(text.starts_with("## Slide 2: Hours saved grew by half\n"), "{text}");
    assert!(text.contains("| Q1 | 1240.5 | 38 |\n| Q2 | 1910 | 41.25 |"), "{text}");
    assert!(text.ends_with("Notes: Say why."), "{text}");
    let chart = call(&engine, "read_input", json!({"file": file, "item": "chart-1"})).await;
    assert_eq!(chart["chart"], "column");

    let why = refused(&engine, "read_input", json!({"file":"in/memo.docx","item":"chart-1"})).await;
    assert!(why.contains("it has `table-1`"), "{why}");
    let ask = json!({"path":"q.deck","file":"in/memo.docx"});
    assert!(refused(&engine, "bring_input", ask).await.contains("which `item`"));
}
