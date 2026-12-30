//! The skills and the reviewer agent say what the engine really does: the tools, arguments, element
//! types, layouts and drawing modules they name are checked against the code.

use std::path::{Path, PathBuf};

use canvas_engine::Module;
use deck_canvas::{DeckModule, Packs};
use deck_model::Body;
use deck_model::diagram::{self, Node};
use deck_model::layout::{Theme, neutral_layouts};
use deck_model::model::ChartKind;
use deck_model::pack::Pack;
use deck_model::web::{file, house};
use serde_json::Value;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn markdown(dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            markdown(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            let name = path.strip_prefix(repo()).unwrap().to_string_lossy().into_owned();
            out.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// Every skill, reference and agent file, by its path in the repo.
fn docs() -> Vec<(String, String)> {
    let mut out = Vec::new();
    markdown(&repo().join("skills"), &mut out);
    markdown(&repo().join("agents"), &mut out);
    assert!(out.len() > 8, "the skills are where the test looks");
    out
}

/// The text of each inline code span, fenced blocks left out.
fn spans(text: &str) -> Vec<String> {
    let mut fenced = false;
    let prose: Vec<&str> = text
        .lines()
        .filter(|l| {
            let fence = l.trim_start().starts_with("```");
            fenced ^= fence;
            !fenced && !fence
        })
        .collect();
    prose.join("\n").split('`').skip(1).step_by(2).map(str::to_string).collect()
}

fn blocks(text: &str, language: &str) -> Vec<String> {
    let open = format!("```{language}\n");
    text.split(&open).skip(1).map(|b| b.split("\n```").next().unwrap().to_string()).collect()
}

fn snake(word: &str) -> bool {
    word.contains('_') && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

#[test]
fn the_tools_and_arguments_named_exist() {
    let tools = DeckModule::new(repo(), Packs::default()).tools();
    // Arguments named on their own, so any underscored word that is no tool is caught.
    let arguments: Vec<&String> = tools
        .iter()
        .filter_map(|t| t.input_schema["properties"].as_object())
        .flat_map(|p| p.keys())
        .collect();
    for (file, text) in docs() {
        for span in spans(&text) {
            let (name, args) = match span.split_once(" {") {
                Some((name, args)) => (name, args.strip_suffix('}').map(str::to_string)),
                None => (span.as_str(), None),
            };
            let tool = tools.iter().find(|t| t.name == name);
            if snake(name) {
                let known = tool.is_some() || arguments.iter().any(|a| *a == name);
                assert!(known, "{file} names `{name}`, which is no tool or argument");
            }
            let (Some(tool), Some(args)) = (tool, args) else { continue };
            for arg in args.split(',') {
                let arg = arg.split(':').next().unwrap().trim();
                assert!(
                    tool.input_schema["properties"].get(arg).is_some(),
                    "{file} gives `{name}` an argument `{arg}` it does not take"
                );
            }
        }
        for full in text.split("mcp__plugin_deck-canvas_engine__").skip(1) {
            let name: String =
                full.chars().take_while(|c| c.is_ascii_lowercase() || *c == '_').collect();
            let known = name.is_empty() || tools.iter().any(|t| t.name == name);
            assert!(known, "{file} names the tool `{name}`, which does not exist");
        }
    }
}

#[test]
fn the_reviewer_can_only_read() {
    let tools = DeckModule::new(repo(), Packs::default()).tools();
    let text = std::fs::read_to_string(repo().join("agents/deck-reviewer.md")).unwrap();
    let list = text.lines().find_map(|l| l.strip_prefix("tools: ")).expect("a tools line");
    for given in list.split(", ") {
        match given.strip_prefix("mcp__plugin_deck-canvas_engine__") {
            Some(name) => {
                let tool = tools.iter().find(|t| t.name == name).expect(name);
                assert!(tool.read_only, "`{name}` can change the deck");
            }
            None => assert!(["Read", "Grep", "Glob"].contains(&given), "`{given}` can write"),
        }
    }
}

#[test]
fn the_slides_and_layouts_shown_are_real() {
    let guide =
        std::fs::read_to_string(repo().join("skills/deck-canvas/references/slides.md")).unwrap();
    let theme = Theme::neutral();
    let examples = blocks(&guide, "html");
    assert!(examples.len() >= 2);
    for example in examples {
        let (slide, notes) = file::read("s-one", &example, &house::sheet(&theme)).expect(&example);
        assert!(notes.is_empty(), "{notes:?}\n{example}");
        assert!(slide.all_elements().all(|e| !matches!(e.body, Body::Unknown { .. })));
        assert!(slide.all_elements().all(|e| !e.extra.contains_key("attrs")), "{example}");
    }
    let kinds = guide.split("`type` is ").nth(1).expect("the chart kinds are listed");
    for kind in kinds.split('.').next().unwrap().replace(" or ", ", ").split(',') {
        let _: ChartKind = serde_json::from_value(kind.trim().into()).expect(kind);
    }
    let layouts = neutral_layouts();
    let section = guide.split("| The slide says").nth(1).expect("the layouts are described");
    let section = section.split("`tracker`").next().unwrap();
    let named = spans(section);
    assert!(named.len() > 10, "the section names layouts");
    for name in named {
        assert!(layouts.iter().any(|l| l.name == name), "there is no layout `{name}`");
    }
}

/// The words a slide shows: its tags and styles left out.
fn words(html: &str) -> usize {
    let (head, body) = html.split_once("</style>").expect("a page has its styles first");
    let body = body.split("class=\"foot\"").next().unwrap();
    let mut text = String::new();
    for piece in body.split('<').skip(1) {
        text.push(' ');
        text.push_str(piece.split_once('>').map_or("", |(_, t)| t));
    }
    assert!(head.contains("<style>"));
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

#[test]
fn each_recipe_has_a_finished_page_that_keeps_its_limits() {
    let folder = repo().join("skills/deck-canvas/pages");
    let mut seen = 0;
    for entry in std::fs::read_dir(&folder).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        seen += 1;
        let recipe = std::fs::read_to_string(&path).unwrap();
        let page = std::fs::read_to_string(path.with_extension("html")).expect("its page");
        let (slide, notes) = file::read("s-one", &page, &house::sheet(&Theme::neutral())).unwrap();
        assert!(notes.is_empty(), "{}: {notes:?}", path.display());
        let strange = slide.all_elements().find(|e| e.extra.contains_key("attrs"));
        assert!(strange.is_none(), "{}: {strange:?}", path.display());
        let limit = recipe.split("at most ").nth(1).expect("a word limit");
        let limit: usize = limit.split(' ').next().unwrap().parse().unwrap();
        let count = words(&page);
        assert!(count <= limit, "{} has {count} words, over {limit}", path.display());
    }
    assert!(seen >= 3, "{seen} recipes");
}

#[test]
fn the_pack_files_shown_can_be_read() {
    let text = std::fs::read_to_string(repo().join("skills/pack/references/files.md")).unwrap();
    let [pack, tokens, rules] = blocks(&text, "json").try_into().expect("the three files");
    let pack = Pack::read(&pack, Some(&tokens)).unwrap();
    assert_eq!((pack.name.as_str(), pack.targets.words_max), ("larkspur", 120));
    assert!(pack.layout("exhibit-band").is_some());
    let rules = pack.rules.with(&rules).unwrap();
    assert!(rules.lock && !rules.wording("Open the claims portal").is_empty());
}

#[test]
fn the_drawing_modules_shown_pass_the_check_and_fit_their_drawing() {
    let mut seen = 0;
    for (file, text) in docs() {
        for source in blocks(&text, "jsx") {
            seen += 1;
            let rows: Option<&[Vec<Value>]> = None;
            let drawing = diagram::compile(&source, &Theme::neutral(), rows)
                .unwrap_or_else(|p| panic!("{file}: {p:?}\n{source}"));
            for node in &drawing.nodes {
                let Node::Group { anchor, .. } = node else { panic!("{file}: a part is a group") };
                let (x0, y0, x1, y1) = diagram::extent(node);
                let v = &drawing.view;
                assert!(
                    x0 >= v.x && y0 >= v.y && x1 <= v.x + v.w && y1 <= v.y + v.h,
                    "{file}: {anchor:?} runs out of the drawing: {x0} {y0} {x1} {y1}"
                );
            }
        }
    }
    assert!(seen >= 5, "{seen} modules");
}
