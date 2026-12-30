//! Slide files made to do harm, or broken by accident: each is refused with a reason or drawn, soon
//! and without a crash, and nothing in one can run.

use std::time::{Duration, Instant};

use deck_model::layout::{Theme, lay_out, neutral_layouts};
use deck_model::web::file;

fn no_file(_: &str) -> Result<Vec<Vec<serde_json::Value>>, String> {
    Err("no file".into())
}

/// Read a file and lay it out: how many things it draws, or why it is refused.
fn open(bytes: &[u8]) -> Result<usize, String> {
    let start = Instant::now();
    let read = file::read_file("s-one", bytes).map(|(slide, _)| {
        let scene = lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &no_file);
        for item in scene.all() {
            let r = item.rect;
            assert!([r.x, r.y, r.w, r.h].iter().all(|n| n.is_finite()), "{}: {r:?}", item.id);
        }
        // What was read is written, and reads again.
        file::read_file("s-one", file::write(&slide).as_bytes()).expect("its own file reads");
        scene.all().len()
    });
    let took = start.elapsed();
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(80)]).into_owned();
    assert!(took < Duration::from_secs(10), "{took:?}: {start}");
    read
}

fn page(inner: &str) -> Vec<u8> {
    format!("<section>{inner}</section>").into_bytes()
}

#[test]
fn what_cannot_be_a_slide_is_refused() {
    let deep = "<div>".repeat(50_000);
    let closed = format!("{}{}", "<div>".repeat(5_000), "</div>".repeat(5_000));
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("nothing", Vec::new()),
        ("bytes", vec![0xff, 0xfe, 0x00, 0x80]),
        ("too large", vec![b'a'; file::MOST + 1]),
        ("deep", page(&deep)),
        ("deep and closed", page(&closed)),
        ("no end", b"<section><p>a".to_vec()),
        ("a broken tag", b"<section><p class=\"a</section>".to_vec()),
    ];
    for (what, bytes) in cases {
        assert!(open(&bytes).is_err(), "{what} is refused");
    }
}

#[test]
fn numbers_out_of_all_measure_are_drawn_or_refused() {
    let cases = [
        "<div style=\"width:1e300px;height:1e300px;padding:1e300px\"><p>a</p></div>",
        "<div style=\"width:-1e30px;margin:-1e30px;border:1e30px solid #000\"><p>a</p></div>",
        "<div style=\"width:NaNpx;height:infpx\"><p>a</p></div>",
        "<p style=\"font-size:1e30px\">a word</p><p style=\"font-size:0px\">none</p>",
        "<div style=\"display:grid;grid-template-columns:repeat(1000000000,1fr)\"><p>a</p></div>",
        "<div style=\"display:grid\"><p style=\"grid-column:30000 / span 30000\">a</p></div>",
        "<div style=\"display:grid\"><p style=\"grid-column:-99999999999;grid-row:99999999999\">a</p></div>",
        "<table><tr><td colspan=\"4294967295\" rowspan=\"4294967295\">a</td></tr></table>",
        "<table><tr><td colspan=\"-1\" rowspan=\"0\">a</td></tr></table>",
        "<div data-box=\"1e300 1e300 -5 NaN\"><p>a</p></div>",
        "<div data-moved=\"NaN inf 1e300 -1\"><p>a</p></div>",
        "<connector from=\"1e300 1e300\" to=\"NaN NaN\"></connector>",
        "<chart type=\"column\">A,B\nx,1e308\ny,-1e308</chart>",
    ];
    for inner in cases {
        // Either is fine; what counts is that it ends, and that every place is a number.
        let _ = open(&page(inner));
    }
}

#[test]
fn a_file_that_is_long_in_one_way_still_ends() {
    let many = |one: &str, n: usize| page(&one.repeat(n));
    let _ = open(&many("<p>word</p>", 1_500));
    let _ = open(&page(&format!("<p>{}</p>", "a".repeat(50_000))));
    let _ = open(&page(&format!("<p>{}</p>", "<b>a</b> ".repeat(4_000))));
    let _ = open(&page(&format!("<table>{}</table>", "<tr><td>a</td></tr>".repeat(800))));
    let rules: String = (0..3_000).map(|i| format!(".c{i} {{ color:#111 }}")).collect();
    let _ = open(&page(&format!("<style>{rules}</style>{}", "<p class=\"c9\">a</p>".repeat(300))));
}

/// A file keeps what the deck does not know, so that nothing is lost, but says so and never draws it.
#[test]
fn what_would_run_is_named_and_not_drawn() {
    for inner in [
        "<script>alert(1)</script>",
        "<p onclick=\"alert(1)\">a</p>",
        "<p ONCLICK=\"alert(1)\">a</p>",
        "<iframe src=\"https://bad.example/alert\"></iframe>",
        "<svg onload=\"alert(1)\"></svg>",
        "<p style=\"background:url(https://bad.example/alert.png)\">a</p>",
        "<style>@import \"https://bad.example/alert.css\";</style><p>a</p>",
    ] {
        let Ok((slide, notes)) = file::read_file("s-one", &page(inner)) else { continue };
        let scene = lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &no_file);
        let named = !notes.is_empty()
            || !scene.notes.is_empty()
            || slide.all_elements().any(|e| e.extra.contains_key("attrs"));
        assert!(named, "{inner} is named");
        assert!(!format!("{:?}", scene.items).contains("alert"), "{inner}: {:?}", scene.items);
    }
}

/// What a hand-written slide says, as it is read, and as it is read again from its own file.
fn said(inner: &str) -> Vec<String> {
    let (slide, _) = file::read_file("s-one", &page(inner)).expect("it reads");
    let (again, _) =
        file::read_file("s-one", file::write(&slide).as_bytes()).expect("its own file");
    assert_eq!(slide, again, "{}", file::write(&slide));
    slide.all_elements().filter_map(|e| e.text().map(str::to_string)).collect()
}

#[test]
fn an_and_sign_that_names_no_character_stays() {
    for text in ["R&D costs; travel", "&eacute;", "a & b;", "&#xZZ;", "&;"] {
        let shown = deck_model::markup::plain(&said(&format!("<p id=\"p\">{text}</p>"))[0]);
        assert_eq!(shown, text);
    }
}

#[test]
fn colors_by_name_are_kept_and_emptied_words_stay_words() {
    let slide = |inner: &str| file::read_file("s-one", &page(inner)).expect("it reads").0;
    for (color, hex) in
        [("white", "#ffffff"), ("rgb(255, 0, 10)", "#ff000a"), ("#123456", "#123456")]
    {
        let s = slide(&format!("<p id=\"p\" style=\"color:{color}\">Go</p>"));
        assert_eq!(s.element("p").unwrap().style["color"], hex);
        assert!(file::write(&s).contains(&format!("color:{hex}")));
    }
    let mut s = slide("<div id=\"row\"><div id=\"a\">One</div><div id=\"b\">Two</div></div>");
    s.element_mut("a").unwrap().body = deck_model::Body::Text { text: String::new() };
    let again = file::read_file("s-one", file::write(&s).as_bytes()).unwrap().0;
    assert_eq!(again.element("a").unwrap().text(), Some(""), "{}", file::write(&s));
}

#[test]
fn what_a_group_holds_is_drawn_or_named() {
    let read = |inner: &str| file::read_file("s-one", &page(inner)).expect("it reads");
    let drawn = |slide: &deck_model::Slide, id: &str| {
        let scene = lay_out(slide, &neutral_layouts(), &Theme::neutral(), &no_file);
        scene.all().iter().any(|i| i.id == id)
    };
    let group = "<div id=\"g\" data-group data-box=\"96 96 300 200\">";
    let (slide, notes) = read(&format!("{group}<p id=\"p\">Total cost</p></div>"));
    assert!(drawn(&slide, "p") && notes.is_empty(), "{notes:?}");
    let placed = "<p id=\"q\" data-box=\"96 96 100 40\">Placed</p>";
    let (_, notes) = read(&format!("{group}<p id=\"p\">Total cost</p>{placed}</div>"));
    assert!(notes.iter().any(|n| n.contains("`p` in the group `g`")), "{notes:?}");
}

#[test]
fn what_was_dragged_off_a_dragged_card_is_drawn_once() {
    let (slide, _) = file::read_file(
        "s-one",
        &page(
            "<div id=\"row\" style=\"display:flex;gap:16px\">\
             <div id=\"card\" data-moved=\"600 300 300 200\"><h3 id=\"h\">Head</h3>\
             <p id=\"note\" data-moved=\"620 400 200 40\">A note</p></div>\
             <div id=\"other\"><p id=\"o\">Other</p></div></div>",
        ),
    )
    .expect("it reads");
    let scene = lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &no_file);
    let notes: Vec<_> = scene.all().into_iter().filter(|i| i.id == "note").collect();
    assert_eq!(notes.len(), 1);
    let drawn = format!("{:?}", notes[0].kind);
    assert_eq!(drawn.matches("A note").count(), 1, "{drawn}");
}

#[test]
fn a_rule_with_many_names_does_not_hold_up_a_deep_page() {
    let (before, after) = ("<div>".repeat(36), "</div>".repeat(36));
    let names = format!(".x {}p", "div ".repeat(18));
    let css = format!("<style>{names}{{color:#111111}} div>div p{{color:#222222}}</style>");
    let html = page(&format!("{css}{before}<p id=\"p\">Deep</p>{after}"));
    // The larger frames of a test build take more room than the thread of a test has.
    let work = std::thread::Builder::new().stack_size(16 << 20).spawn(move || open(&html));
    assert!(work.unwrap().join().unwrap().is_ok());
}

#[test]
fn a_rule_finds_what_stands_above_as_a_browser_does() {
    let color = |rule: &str| {
        let inner = "<div class=\"a\"><div class=\"b\"><div class=\"c\"><p id=\"p\">x</p></div></div></div>";
        let html = format!("<style>{rule}{{color:#123456}}</style>{inner}");
        let (slide, _) = file::read_file("s-one", &page(&html)).unwrap();
        let scene = lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &no_file);
        format!("{scene:?}").contains("#123456")
    };
    for (rule, fits) in [
        ("p", true),
        (".a p", true),
        (".a>p", false),
        (".c>p", true),
        (".a>.b p", true),
        (".a .c>p", true),
        (".b>.a p", false),
        (".a>.c>p", false),
        ("div>div>.c>p", true),
        (".c .b p", false),
    ] {
        assert_eq!(color(rule), fits, "{rule}");
    }
}

#[test]
fn a_large_file_is_read_in_a_time_that_grows_with_it() {
    let start = Instant::now();
    let _ = file::read_file("s-one", &page(&"<p>a</p>".repeat(100_000)));
    let _ = file::read_file("s-one", &page(&format!("<p>{}</p>", "&".repeat(900_000))));
    let _ = file::read_file("s-one", &page(&"<style>a</style>".repeat(50_000)));
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

#[test]
fn the_foot_of_a_table_is_its_last_rows_and_no_part_of_one_is_lost() {
    let read = |inner: &str| file::read_file("s-one", &page(inner)).expect("it reads");
    let row = |a: &str| format!("<tr><td>{a}</td><td>1</td></tr>");
    let (slide, notes) = read(&format!(
        "<table id=\"t\"><tfoot>{}</tfoot><tbody>{}</tbody></table>",
        row("Total"),
        row("Rent")
    ));
    let deck_model::Body::Table(t) = &slide.element("t").unwrap().body else { panic!() };
    assert_eq!(t.rows.iter().map(|r| r[0].text.as_str()).collect::<Vec<_>>(), ["Rent", "Total"]);
    assert!(notes.is_empty(), "{notes:?}");
    let caption = format!("<table id=\"t\"><caption>Costs</caption>{}</table>", row("Rent"));
    let (slide, notes) = read(&caption);
    assert!(notes.iter().any(|n| n.contains("<caption>")), "{notes:?}");
    assert!(file::write(&slide).contains("<caption>Costs</caption>"));
}

#[test]
fn a_later_display_takes_back_an_earlier_one() {
    let tops = |style: &str| {
        let css = "<style>.row{display:flex} .off{display:none}</style>";
        let html = format!("{css}<div {style}><p id=\"a\">One</p><p id=\"b\">Two</p></div>");
        let (slide, _) = file::read_file("s-one", &page(&html)).unwrap();
        let scene = lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &no_file);
        let all = scene.all();
        ["a", "b"].map(|id| all.iter().find(|i| i.id == id).map(|i| i.rect.y))
    };
    let [a, b] = tops("class=\"row\"");
    assert_eq!(a, b);
    assert_eq!(tops("class=\"off\""), [None, None]);
    for style in ["class=\"row\" style=\"display:block\"", "class=\"off\" style=\"display:block\""]
    {
        let [a, b] = tops(style);
        assert!(a.unwrap() < b.unwrap(), "{style}");
    }
}

#[test]
fn new_words_in_a_table_are_not_hidden_under_a_merged_cell() {
    let html = "<table id=\"t\"><tr><th colspan=\"2\">Quarter</th></tr><tr><td>1</td><td>2</td></tr></table>";
    let (mut slide, _) = file::read_file("s-one", &page(html)).unwrap();
    let deck_model::Body::Table(t) = &mut slide.element_mut("t").unwrap().body else { panic!() };
    let across = |t: &deck_model::model::Table| t.rows[0][0].look.as_ref().and_then(|l| l.across);
    let rows = |rows: &[&[&str]]| -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    };
    t.refill(rows(&[&["Quarter", ""], &["3", "4"]]));
    assert_eq!(across(t), Some(2));
    t.refill(rows(&[&["Q1", "Q2"], &["3", "4"]]));
    assert_eq!(across(t), None);
    let again = file::read_file("s-one", file::write(&slide).as_bytes()).unwrap().0;
    let deck_model::Body::Table(t) = &again.element("t").unwrap().body else { panic!() };
    assert_eq!(t.rows[0][1].text, "Q2");
}

#[test]
fn a_badge_among_turned_words_stands_where_the_words_run() {
    let badge = "<span style=\"background:#ffee00;padding:2px 6px\">7</span>";
    let html = format!(
        "<div id=\"lane\" style=\"writing-mode:sideways-lr;width:60px;height:220px\">Lane words {badge}</div>"
    );
    let (slide, _) = file::read_file("s-one", &page(&html)).unwrap();
    let scene = lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &no_file);
    let all = scene.all();
    let item = all.iter().find(|i| i.id == "lane").unwrap();
    let deck_model::layout::ItemKind::Frame(f) = &item.kind else { panic!("{:?}", item.kind) };
    assert_eq!(f.turn, 270);
    let (line, mark) = (&f.paras[0].lines[0], &f.marks[0]);
    let words = line.bits.iter().find(|b| b.text.contains("Lane")).unwrap();
    assert!(mark.rect.x >= words.x + words.w - 0.1 && mark.rect.w < 0.5, "{mark:?} {words:?}");
    assert!((mark.rect.y - line.y).abs() < 0.1, "{mark:?} {line:?}");
    assert!((mark.paras[0].lines[0].base - line.base).abs() < 0.02, "{mark:?} {line:?}");
}
