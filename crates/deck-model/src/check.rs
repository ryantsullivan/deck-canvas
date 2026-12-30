//! The checks that run on every slide: fit, placeholders, density, bold share, titles, sources,
//! the pack's palette and type scale, and stock phrases. Each finding is one plain sentence that
//! names the element and says what to change, so Claude and the canvas margin show the same text.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::diagram;
use crate::fit::{self, LINE_HEIGHT, Type};
use crate::layout::{Item, ItemKind, Scene, Theme, text_rect};
use crate::markup::Paragraph;
use crate::model::{Chart, ChartData};
use crate::pack::Pack;
use crate::relayout::hints;
use crate::rules::Rules;
use crate::space;
use crate::table::TableScene;
use crate::web::file::PAGE;
use crate::web::scene::Frame;
use crate::{Body, Purpose, Slide};

/// How much a finding matters. Errors block approval; warnings and notes do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub slide: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    /// A short rule name the canvas can group by: `fit`, `placeholder`, `density`, `bold`,
    /// `title`, `source`, `data`, `palette`, `type`, `finish`, `phrase`, `notes`, `model`, `layout`.
    pub rule: &'static str,
    pub level: Level,
    pub message: String,
}

/// The pack's targets for a content slide.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Targets {
    /// Most words on a content slide, titles included.
    pub words_max: usize,
    /// The same for a page of rows and grids, which is there to be read.
    pub page_words: usize,
    /// Bold words as a share of body words: below `bold_min` or above `bold_max` is flagged once a
    /// slide has `bold_from` body words.
    pub bold_min: f64,
    pub bold_max: f64,
    pub bold_from: usize,
    /// Most lines an action title may take in its frame.
    pub title_lines: usize,
    /// Layouts that carry no action title or body, and so skip the content checks.
    pub plain_layouts: Vec<String>,
}

impl Targets {
    /// The neutral pack's targets.
    pub fn neutral() -> Self {
        Pack::neutral().targets.clone()
    }
}

/// What a check needs to know beyond the slide itself.
pub struct Context<'a> {
    pub theme: &'a Theme,
    pub targets: &'a Targets,
    pub rules: &'a Rules,
    pub notes: Option<&'a str>,
    pub purpose: Option<Purpose>,
}

/// Every cell's words, one line each.
/// Below this many pixels to the inch a picture looks soft on a projector.
const SHARP_DPI: f64 = 96.0;

fn table_text(table: &TableScene) -> String {
    table.rows.iter().flat_map(|r| &r.cells).flatten().map(|p| p.plain() + "\n").collect()
}

/// The text frame of an item and the type it is set in, the way every renderer draws it.
pub(crate) fn frame(item: &Item) -> Option<(&[Paragraph], f64, f64, Type<'_>)> {
    match &item.kind {
        ItemKind::Text { paragraphs, style } => {
            Some((paragraphs, item.rect.w, item.rect.h, style.set()))
        }
        ItemKind::Shape { preset, paragraphs, style, .. } => {
            let r = text_rect(preset, item.rect);
            let inset = 2.0 * fit::SHAPE_INSET;
            Some((paragraphs, r.w - inset, r.h - inset, style.set()))
        }
        _ => None,
    }
}

/// How many lines of text overflow the frame, or none when it fits.
pub fn lines_over(paragraphs: &[Paragraph], w: f64, h: f64, set: Type<'_>) -> usize {
    if paragraphs.iter().all(|p| p.runs.iter().all(|r| r.text.trim().is_empty())) {
        return 0;
    }
    let wrapped = fit::wrap(paragraphs, w.max(0.0), set);
    let line_h = set.size * LINE_HEIGHT / 72.0;
    // A hair of slack keeps rounding from flagging text that exactly fills its frame.
    let over = wrapped.height - h.max(0.0) - 0.01;
    if over <= 0.0 { 0 } else { (over / line_h).ceil().max(1.0) as usize }
}

fn words(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// Text to compare phrases in: lower case, with straight apostrophes.
pub(crate) fn folded(text: &str) -> String {
    text.to_lowercase().replace('\u{2019}', "'")
}

/// Whether `phrase`, which is `folded`, appears in `text` on word edges, ignoring case.
pub(crate) fn has_phrase(text: &str, phrase: &str) -> bool {
    let text = folded(text);
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    text.match_indices(phrase).any(|(at, _)| {
        edge(text[..at].chars().next_back()) && edge(text[at + phrase.len()..].chars().next())
    })
}

/// The smallest type that is still read, in points.
const LEAST_PT: f64 = 8.0;

fn broken(what: &str, word: &str) -> String {
    format!("{what} breaks \u{201c}{word}\u{201d} in two; give it more width, or a shorter word.")
}

/// Whether a style asks for something: present, and not switched off.
fn is_set(value: Option<&Value>) -> bool {
    !matches!(value, None | Some(Value::Null | Value::Bool(false)))
        && value.and_then(Value::as_str) != Some("none")
}

/// Every finding for one slide, most serious first.
pub fn check_slide(slide: &Slide, scene: &Scene, cx: &Context<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut push = |element: Option<&str>, rule, level, message: String| {
        out.push(Finding {
            slide: slide.id.clone(),
            element: element.map(String::from),
            rule,
            level,
            message,
        })
    };
    for problem in slide.problems() {
        push(None, "model", Level::Error, problem);
    }
    for note in &scene.notes {
        push(None, "layout", Level::Warning, note.clone());
    }

    // Stock phrases and wrong spellings, said of what holds them.
    let words_of = |text: &str, what: &str| {
        let said = cx.rules.wording(text);
        said.into_iter().map(|end| format!("{what} {end}")).collect::<Vec<_>>().into_iter()
    };
    // What the brand locks blocks approval.
    let outside = |level| if cx.rules.lock { Level::Error } else { level };
    let content = !cx.targets.plain_layouts.contains(&slide.layout);
    let title_id =
        slide.all_elements().find(|e| e.is_title() && e.text().is_some()).map(|e| e.id.as_str());
    let (mut total, mut body, mut bold) = (0usize, 0usize, 0usize);
    for item in scene.leaves() {
        // A chart's exhibit title and source are items of their own (`c#exhibit`); findings
        // name the chart, which is what the person and the tools can select.
        let (owner, part) = match item.id.split_once('#') {
            Some((owner, part)) => (owner, Some(part)),
            None => (item.id.as_str(), None),
        };
        let what = match part {
            Some("exhibit") => format!("The exhibit title of `{owner}`"),
            Some("source") => format!("The source line of `{owner}`"),
            Some(other) => format!("The {other} of `{owner}`"),
            None => format!("`{owner}`"),
        };
        if let ItemKind::Chart(chart) = &item.kind {
            let known = |h: &String| {
                chart.categories.contains(h) || chart.series.iter().any(|s| s.name == *h)
            };
            for h in chart.spec.highlight.iter().filter(|h| !known(h)) {
                push(
                    Some(owner),
                    "data",
                    Level::Warning,
                    format!(
                        "Chart `{owner}` highlights “{h}”, which none of its rows or series is called."
                    ),
                );
            }
        }
        if let ItemKind::Placeholder { label, .. } = &item.kind {
            match slide.element(owner).map(|e| &e.body) {
                Some(Body::Placeholder { .. }) | None => {}
                Some(Body::Chart(_)) => push(
                    Some(owner),
                    "data",
                    Level::Error,
                    format!("Chart `{owner}` has no data to draw ({label}); fix its rows or CSV."),
                ),
                Some(Body::Image { src, .. }) => push(
                    Some(owner),
                    "image",
                    Level::Error,
                    format!(
                        "Image `{owner}` is not drawn: `{src}` is not a picture a slide can show ({label})."
                    ),
                ),
                Some(Body::Icon { icon }) => push(
                    Some(owner),
                    "icon",
                    Level::Error,
                    format!(
                        "Icon `{owner}` is not drawn: there is no icon `{icon}`; pick another name."
                    ),
                ),
                Some(Body::Table(_)) => push(
                    Some(owner),
                    "data",
                    Level::Error,
                    format!("Table `{owner}` has no rows; give it some or take it out."),
                ),
                Some(Body::Diagram { module, .. }) if module.is_empty() => push(
                    Some(owner),
                    "diagram",
                    Level::Error,
                    format!("Diagram `{owner}` is not drawn yet; `draw` it by its id."),
                ),
                Some(Body::Diagram { .. }) => push(
                    Some(owner),
                    "diagram",
                    Level::Error,
                    format!("Diagram `{owner}` is not drawn ({label}); fix its module."),
                ),
                Some(_) => push(
                    Some(owner),
                    "placeholder",
                    Level::Warning,
                    format!("{what} is drawn as a placeholder ({label}) in this version."),
                ),
            }
        }
        if let ItemKind::Image(picture) = &item.kind {
            if picture.alt.trim().is_empty() {
                push(
                    Some(owner),
                    "alt",
                    Level::Warning,
                    format!(
                        "{what} has no `alt` text; say what it shows for people who cannot see it."
                    ),
                );
            }
            // An SVG is sharp at any size.
            let (crop_x, _) = picture.crop(&item.rect);
            let density = picture.width * (1.0 - 2.0 * crop_x) / item.rect.w;
            if density < SHARP_DPI && !picture.src.to_lowercase().ends_with(".svg") {
                push(
                    Some(owner),
                    "sharp",
                    Level::Warning,
                    format!(
                        "{what} shows {density:.0} pixels to the inch and will look soft; use a larger picture or a smaller box."
                    ),
                );
            }
            continue;
        }
        if let ItemKind::Table(table) = &item.kind {
            let text = table_text(table);
            words_of(&text, &what).for_each(|m| push(Some(owner), "phrase", Level::Note, m));
            total += words(&text);
            let over = table.height() - table.room;
            if over > 0.01 {
                push(
                    Some(owner),
                    "fit",
                    Level::Error,
                    format!(
                        "{what} is {over:.1} in taller than its place; cut rows or words, or split it over two slides."
                    ),
                );
            }
            continue;
        }
        if let ItemKind::Grid(grid) = &item.kind {
            let text: String = grid.cells.iter().map(|c| c.frame.text() + "\n").collect();
            words_of(&text, &what).for_each(|m| push(Some(owner), "phrase", Level::Note, m));
            total += words(&text);
            if let Some(word) = grid.cells.iter().find_map(|c| c.frame.broken()) {
                push(Some(owner), "fit", Level::Error, broken(&what, &word));
            }
            continue;
        }
        if let ItemKind::Frame(f) = &item.kind {
            let text = f.text();
            words_of(&text, &what).for_each(|m| push(Some(owner), "phrase", Level::Note, m));
            total += words(&text);
            if f.spills() {
                push(
                    Some(owner),
                    "fit",
                    Level::Error,
                    format!(
                        "{what} needs {:.2} in more room for its words; cut some, or make it taller.",
                        f.used - f.room.h
                    ),
                );
            }
            if let Some(word) = f.broken() {
                push(Some(owner), "fit", Level::Error, broken(&what, &word));
            }
            if f.lines().flat_map(|l| &l.bits).any(|b| b.size < LEAST_PT && !b.text.is_empty()) {
                push(
                    Some(owner),
                    "type",
                    Level::Warning,
                    format!("{what} has words smaller than {LEAST_PT} pt, which nobody reads."),
                );
            }
            if Some(owner) == title_id {
                let n = words(&text);
                if let Some(most) = cx.rules.title_words.filter(|most| content && n > *most) {
                    push(
                        Some(owner),
                        "title",
                        Level::Warning,
                        format!("The title has {n} words; keep an action title to {most}."),
                    );
                }
                let lines = f.lines().count();
                if content && lines > cx.targets.title_lines {
                    push(
                        Some(owner),
                        "title",
                        Level::Warning,
                        format!(
                            "The title takes {lines} lines; keep an action title to {}.",
                            cx.targets.title_lines
                        ),
                    );
                }
            } else {
                let bits = || f.lines().flat_map(|l| &l.bits);
                // Words that are all bold are a label or a heading, not emphasis.
                if bits().any(|b| b.weight < 600) {
                    body += bits().map(|b| words(&b.text)).sum::<usize>();
                    bold +=
                        bits().filter(|b| b.weight >= 600).map(|b| words(&b.text)).sum::<usize>();
                }
            }
            continue;
        }
        let Some((paragraphs, w, h, set)) = frame(item) else { continue };
        let over = lines_over(paragraphs, w, h, set);
        if over > 0 {
            push(
                Some(owner),
                "fit",
                Level::Error,
                format!(
                    "{what} runs {over} line{} past its frame; cut words rather than shrink the type.",
                    if over == 1 { "" } else { "s" }
                ),
            );
        }
        let text: String = paragraphs.iter().map(|p| p.plain() + "\n").collect();
        words_of(&text, &what).for_each(|m| push(Some(owner), "phrase", Level::Note, m));
        total += words(&text);
        if part.is_none() && Some(owner) == title_id {
            let n = words(&text);
            if let Some(most) = cx.rules.title_words.filter(|most| content && n > *most) {
                push(
                    Some(&item.id),
                    "title",
                    Level::Warning,
                    format!("The title has {n} words; keep an action title to {most}."),
                );
            }
            let lines = fit::wrap(paragraphs, w, set).lines.len();
            if content && lines > cx.targets.title_lines {
                push(
                    Some(&item.id),
                    "title",
                    Level::Warning,
                    format!(
                        "The title takes {lines} lines; keep an action title to {}.",
                        cx.targets.title_lines
                    ),
                );
            }
        } else if !set.bold && part.is_none() {
            for run in paragraphs.iter().flat_map(|p| &p.runs) {
                let n = words(&run.text);
                body += n;
                if run.bold {
                    bold += n;
                }
            }
        }
    }

    if content {
        if title_id.is_none() {
            push(
                None,
                "title",
                Level::Warning,
                match slide.layout == PAGE {
                    true => "The slide has no action title; write one sentence in an `h1`.".into(),
                    false => "The slide has no action title; put one sentence in the `title` zone."
                        .into(),
                },
            );
        }
        let most = match slide.layout == PAGE {
            true => cx.targets.page_words,
            false => cx.targets.words_max,
        };
        if total > most {
            push(
                None,
                "density",
                Level::Warning,
                format!(
                    "The slide has {total} words, more than the pack's {most}; cut or split it."
                ),
            );
        }
        if body >= cx.targets.bold_from {
            let share = bold as f64 / body as f64;
            let pct = |x: f64| (x * 100.0).round();
            if share > cx.targets.bold_max || share < cx.targets.bold_min {
                push(
                    None,
                    "bold",
                    Level::Warning,
                    format!(
                        "{}% of the body is bold; the pack aims for {} to {}%.",
                        pct(share),
                        pct(cx.targets.bold_min),
                        pct(cx.targets.bold_max)
                    ),
                );
            }
        }
        if cx.purpose == Some(Purpose::Present) && cx.notes.is_none_or(|n| n.trim().is_empty()) {
            push(
                None,
                "notes",
                Level::Warning,
                "The deck is for presenting and this slide has no speaker notes.".into(),
            );
        }
    }

    out.extend(space::collisions(scene));
    let mut push = |element: Option<&str>, rule, level, message: String| {
        let (slide, element) = (slide.id.clone(), element.map(String::from));
        out.push(Finding { slide, element, rule, level, message })
    };
    // Colours that the slide's own rules name by their value.
    let known = cx.theme.colors();
    let styles = slide.css.iter().map(String::as_str).chain(
        slide.all_elements().flat_map(|e| &e.style).filter_map(|(k, v)| {
            v.as_str().filter(|_| !["color", "fill", "line"].contains(&k.as_str()))
        }),
    );
    let mut strange: Vec<String> = Vec::new();
    for hex in styles.flat_map(hexes) {
        if !known.iter().any(|(_, c)| c.eq_ignore_ascii_case(&hex)) && !strange.contains(&hex) {
            strange.push(hex);
        }
    }
    if !strange.is_empty() {
        push(
            None,
            "palette",
            outside(Level::Warning),
            format!(
                "The slide's styles use {}, not in the pack's palette; use a color such as `var(--accent)`.",
                strange.join(", ")
            ),
        );
    }

    let hints = hints(slide);
    for e in slide.all_elements() {
        let id = Some(e.id.as_str());
        match &e.body {
            // A slide does without a subtitle, and an empty one is in no file and no talk.
            Body::Placeholder { .. }
                if e.place.zone() == Some("lede") && hints.contains(&&*e.id) => {}
            Body::Placeholder { text } if e.extra.get("waived") != Some(&Value::Bool(true)) => {
                push(
                    id,
                    "placeholder",
                    Level::Warning,
                    format!(
                        "`{}` is a placeholder (\u{201c}{text}\u{201d}); fill it, or waive it to export as it is.",
                        e.id
                    ),
                )
            }
            Body::Chart(chart) if as_begun(chart) => push(
                id,
                "placeholder",
                Level::Warning,
                format!(
                    "Chart `{}` still has the names it began with, such as \u{201c}First\u{201d}; write over them.",
                    e.id
                ),
            ),
            Body::Table(t) if t.rows.iter().flatten().all(|cell| cell.trim().is_empty()) => push(
                id,
                "placeholder",
                Level::Warning,
                format!("Table `{}` is empty; fill it, or delete it.", e.id),
            ),
            Body::Chart(chart) if chart.source.as_deref().is_none_or(|s| s.trim().is_empty()) => {
                push(
                    id,
                    "source",
                    Level::Warning,
                    format!("Chart `{}` has no source; every data slide names one.", e.id),
                )
            }
            _ => {}
        }
        for key in ["color", "fill", "line"] {
            let Some(hex) = e.style.get(key).and_then(Value::as_str).filter(|v| v.starts_with('#'))
            else {
                continue;
            };
            let Some(hex) = cx.theme.color(hex) else { continue };
            if !cx.theme.colors().iter().any(|(_, c)| c.eq_ignore_ascii_case(&hex)) {
                push(
                    id,
                    "palette",
                    outside(Level::Warning),
                    format!(
                        "`{}` uses {hex} for {key}, which is not in the pack's palette; use a color token.",
                        e.id
                    ),
                );
            }
        }
        if let Some(font) = e.style.get("font").and_then(Value::as_str)
            && !["heading", "body"].contains(&font)
        {
            push(
                id,
                "type",
                outside(Level::Warning),
                format!(
                    "`{}` asks for the font \u{201c}{font}\u{201d}; type is set in the pack's `heading` or `body` font.",
                    e.id
                ),
            );
        }
        for finish in cx.rules.finishes.iter().filter(|f| is_set(e.style.get(*f))) {
            push(
                id,
                "finish",
                outside(Level::Warning),
                format!("`{}` has a {finish}, a finish the pack does not use; take it out.", e.id),
            );
        }
        if let Body::Shape { shape, .. } = &e.body
            && cx.rules.shapes.contains(shape)
        {
            push(
                id,
                "finish",
                outside(Level::Warning),
                format!("`{}` is a `{shape}`, a shape the pack does not use; pick another.", e.id),
            );
        }
        if let Some(size) = e.style.get("size").and_then(Value::as_f64)
            && !cx.theme.sizes.iter().any(|(_, s)| *s == size)
        {
            push(
                id,
                "type",
                outside(Level::Note),
                format!(
                    "`{}` sets type to {size} pt, off the pack's scale; use a size token such as `body-sm`.",
                    e.id
                ),
            );
        }
    }
    out.sort_by_key(|f| f.level);
    out
}

/// The colours written as `#rgb` or `#rrggbb` in some styles.
fn hexes(css: &str) -> impl Iterator<Item = String> {
    css.split('#').skip(1).filter_map(|rest| {
        let hex: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
        match hex.len() {
            3 => Some(hex.chars().flat_map(|c| [c, c]).collect()),
            6 => Some(hex),
            _ => None,
        }
        .map(|hex: String| format!("#{}", hex.to_ascii_lowercase()))
    })
}

/// Whether a chart still names what a new one on the canvas does (`NEW_CHART` in
/// canvas/src/insert.ts).
fn as_begun(chart: &Chart) -> bool {
    let ChartData::Rows { rows } = &chart.data else { return false };
    let names: Vec<_> = rows.iter().map(|r| r.first().and_then(Value::as_str)).collect();
    names == ["Category", "First", "Second", "Third"].map(Some)
}

/// Something that must never leave the machine in an export, with how to name it in a finding.
#[derive(Clone, Debug, PartialEq)]
pub enum Secret {
    /// A token that opens the canvas.
    Token(String),
    /// An absolute folder on this machine, such as the project's; matched at a path boundary.
    Path(String),
}

/// The least run of key characters after a prefix, and the prefixes. They stand between spaces, because
/// a compiled file has nothing between its texts: a prefix would run into the next one and look like
/// a key to whoever searches the file.
const KEY_PREFIXES: &[(usize, &str)] =
    &[(30, " ghp_ gho_ ghs_ github_pat_ sk- "), (20, " xoxb- xoxp- "), (16, " AKIA ")];

fn key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether `text` holds a key-shaped string: a known prefix at a word start, followed by enough
/// key characters, whatever punctuation comes after.
fn has_key(text: &str) -> bool {
    let mut prefixes = KEY_PREFIXES
        .iter()
        .flat_map(|(min, all)| all.split_ascii_whitespace().map(move |prefix| (prefix, min)));
    prefixes.any(|(prefix, min)| {
        text.match_indices(prefix).any(|(at, _)| {
            let starts = text[..at].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
            let run: Vec<char> =
                text[at + prefix.len()..].chars().take_while(|c| key_char(*c)).collect();
            starts
                && run.len() >= *min
                && (prefix != "AKIA"
                    || run.len() == 16
                        && run.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
        })
    })
}

/// Whether `path` appears in `text` as a whole folder: followed by a separator, the end, or a
/// character that cannot continue a folder name. Windows takes its paths in small letters or capitals.
fn has_path(text: &str, path: &str) -> bool {
    let path = path.trim_end_matches(['/', '\\']);
    let windows = path.get(1..2) == Some(":") || path.starts_with("\\\\") || path.starts_with("//");
    let (text, path) = if windows {
        (&*text.to_ascii_lowercase(), &*path.to_ascii_lowercase())
    } else {
        (text, path)
    };
    !path.is_empty()
        && text.match_indices(path).any(|(at, _)| {
            // `https://files/team` is a web address, not the folder `//files/team`.
            let before = &text[..at];
            if path.starts_with("//") && (before.ends_with("http:") || before.ends_with("https:")) {
                return false;
            }
            let mut rest = text[at + path.len()..].chars();
            match rest.next() {
                None => true,
                // `repo.` ends a sentence; `repo.v2` is another folder.
                Some('.') => rest.next().is_none_or(|c| !key_char(c)),
                Some(c) => c == '/' || c == '\\' || !key_char(c),
            }
        })
}

/// Why `text` must not leave the machine in an export, or none when it is clean: one of the
/// `secrets` given, a home-folder path, a link with a token, a private key or a key-shaped string.
pub fn leak(text: &str, secrets: &[Secret]) -> Option<String> {
    for secret in secrets {
        match secret {
            Secret::Token(t) if t.len() >= 8 && text.contains(t.as_str()) => {
                return Some("the canvas link's token".into());
            }
            Secret::Path(p) if has_path(text, p) => {
                return Some("a local path on this machine".into());
            }
            _ => {}
        }
    }
    let small = text.to_ascii_lowercase();
    for path in ["/home/", "/Users/", "/root/", "C:\\Users\\", "C:/Users/"] {
        if text.contains(path) || path.starts_with("C:") && small.contains(&path.to_lowercase()) {
            return Some(format!("a local path ({path}\u{2026})"));
        }
    }
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY") {
        return Some("a private key".into());
    }
    if text.contains("?token=") || text.contains("&token=") {
        return Some("a link with a token".into());
    }
    has_key(text).then(|| "something shaped like an access key".into())
}

/// Leaks in what an export of this slide would hold: its text, chart labels, embed references,
/// element ids (they name the shapes) and notes.
pub fn leaks(scene: &Scene, notes: Option<&str>, secrets: &[Secret]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut look = |element: Option<&str>, text: &str| {
        if let Some(why) = leak(text, secrets) {
            let owner = element.map(|e| e.split_once('#').map_or(e, |(o, _)| o).to_string());
            let place = match &owner {
                Some(e) => format!("`{e}`"),
                None => "The speaker notes".into(),
            };
            out.push(Finding {
                slide: scene.slide.clone(),
                element: owner,
                rule: "leak",
                level: Level::Error,
                message: format!("{place} holds {why}; take it out before exporting."),
            });
        }
    };
    for item in scene.all() {
        let mut text = format!("{}\n", item.id);
        match &item.kind {
            ItemKind::Text { paragraphs, .. } | ItemKind::Shape { paragraphs, .. } => {
                text.extend(paragraphs.iter().map(|p| p.plain() + "\n"));
            }
            ItemKind::Chart(chart) => {
                text.push_str(&chart.categories.join("\n"));
                for s in &chart.series {
                    text.push('\n');
                    text.push_str(&s.name);
                }
                let spec = &chart.spec;
                let extras =
                    [&spec.units, &spec.line_units, &spec.exhibit, &spec.source].into_iter();
                let extras = extras
                    .chain(spec.targets.iter().map(|t| &t.label))
                    .chain(spec.growth.iter().map(|g| &g.label));
                for extra in extras {
                    text.push('\n');
                    text.push_str(extra.as_deref().unwrap_or(""));
                }
            }
            ItemKind::Embed { canvas, src, view } => {
                text.push_str(&format!("{canvas}\n{src}\n{}", view.as_deref().unwrap_or("")));
            }
            ItemKind::Diagram { drawing } => {
                for (id, anchor) in diagram::anchors(drawing) {
                    text.push_str(&format!("{id}\n{anchor}\n"));
                }
                for label in diagram::labels(drawing) {
                    text.push_str(&format!("{}\n{}\n", label.id, label.lines.join("\n")));
                }
            }
            ItemKind::Table(table) => text.push_str(&table_text(table)),
            ItemKind::Placeholder { label, .. } => text.push_str(label),
            ItemKind::Image(picture) => text.push_str(&picture.alt),
            ItemKind::Frame(f) => frame_text(f, &mut text),
            ItemKind::Grid(g) => {
                for c in &g.cells {
                    frame_text(&c.frame, &mut text);
                    text.push('\n');
                }
            }
            ItemKind::Connector(c) => {
                text.push_str(c.label.as_ref().map_or("", |l| &l.text));
            }
            ItemKind::Icon { .. } | ItemKind::Group { .. } => {}
        }
        look(Some(&item.id), &text);
    }
    if let Some(notes) = notes {
        look(None, notes);
    }
    out
}

/// All that a box says: its words, those of the marks among them, and where its links go.
fn frame_text(f: &Frame, text: &mut String) {
    text.push_str(&f.text());
    let marks = || f.marks.iter().flat_map(|m| &m.paras).flat_map(|p| &p.lines);
    marks().flat_map(|l| &l.bits).for_each(|b| text.push_str(&b.text));
    let links = f.lines().chain(marks()).flat_map(|l| &l.bits).filter_map(|b| b.href.as_deref());
    links.for_each(|h| text.extend(["\n", h]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{lay_out, neutral_layouts};
    use serde_json::json;

    fn run(slide: Value, notes: Option<&str>, purpose: Option<Purpose>) -> Vec<Finding> {
        let slide: Slide = serde_json::from_value(slide).unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        let targets = Targets::neutral();
        check_slide(
            &slide,
            &scene,
            &Context {
                theme: &theme,
                targets: &targets,
                rules: &Pack::neutral().rules,
                notes,
                purpose,
            },
        )
    }

    fn rules(findings: &[Finding]) -> Vec<&str> {
        findings.iter().map(|f| f.rule).collect()
    }

    #[test]
    fn a_clean_content_slide_has_no_findings() {
        let found = run(
            json!({"id":"s-1","layout":"title-only","elements":[
                {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
                {"id":"b","zone":"main","type":"text","text":"- Two queues\n- Three re-keys"}]}),
            None,
            None,
        );
        assert_eq!(found, vec![]);
    }

    #[test]
    fn overflow_names_the_frame_and_the_lines_over() {
        let long = "word ".repeat(1200);
        let found = run(
            json!({"id":"s-1","layout":"title-only","elements":[
                {"id":"t","zone":"title","type":"text","text":"A title"},
                {"id":"b","zone":"main","type":"text","text": long}]}),
            None,
            None,
        );
        let fit = found.iter().find(|f| f.rule == "fit").expect("fit finding");
        assert_eq!(fit.element.as_deref(), Some("b"));
        assert_eq!(fit.level, Level::Error);
        assert!(fit.message.contains("lines past its frame"), "{}", fit.message);
        assert!(rules(&found).contains(&"density"));
        assert_eq!(found[0].level, Level::Error, "errors sort first");
    }

    const TYPE: Type<'_> = Type { font: "Inter", size: 14.0, bold: false };

    #[test]
    fn lines_over_counts_whole_lines() {
        let p = crate::markup::parse("one\ntwo\nthree");
        let line = 14.0 * LINE_HEIGHT / 72.0;
        assert_eq!(lines_over(&p, 5.0, line * 3.0, TYPE), 0);
        assert_eq!(lines_over(&p, 5.0, line * 2.0, TYPE), 1);
        assert_eq!(lines_over(&p, 5.0, line * 0.5, TYPE), 3);
        assert_eq!(lines_over(&crate::markup::parse(""), 1.0, 0.0, TYPE), 0);
    }

    #[test]
    fn placeholders_sources_titles_and_notes() {
        let found = run(
            json!({"id":"s-1","layout":"exhibit","elements":[
                {"id":"p","zone":"main","type":"placeholder","text":"Q3 hours from finance"},
                {"id":"c","zone":"main","type":"chart","chart":"column","data":{"rows":[["Q","H"],["Q1",1]]}}]}),
            Some("  "),
            Some(Purpose::Present),
        );
        let r = rules(&found);
        for rule in ["placeholder", "source", "title", "notes"] {
            assert!(r.contains(&rule), "{rule} missing from {r:?}");
        }
        let waived = run(
            json!({"id":"s-1","layout":"blank","elements":[
                {"id":"p","box":{"x":1,"y":1,"w":3,"h":1},"type":"placeholder","text":"x","waived":true}]}),
            None,
            Some(Purpose::Present),
        );
        assert_eq!(waived, vec![], "a waived placeholder on a plain layout is quiet");
    }

    #[test]
    fn a_locked_pack_blocks_what_is_not_its_own() {
        let slide: Slide = serde_json::from_value(serde_json::json!({
            "id":"s","layout":"exhibit","elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait nine days in all"},
            {"id":"b","zone":"main","type":"shape","shape":"roundRect","text":"Sort",
             "style":{"fill":"#ff00ff","size":13.5,"font":"Comic Neue","shadow":true,"glow":"none"}}]}))
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err(String::new()));
        let targets = Targets::neutral();
        let find = |rules: &Rules| -> Vec<(&'static str, Level, String)> {
            let cx =
                Context { theme: &theme, targets: &targets, rules, notes: None, purpose: None };
            let all = check_slide(&slide, &scene, &cx).into_iter();
            all.filter(|f| f.element.is_some()).map(|f| (f.rule, f.level, f.message)).collect()
        };
        let neutral = Pack::neutral().rules.clone();
        let open = find(&neutral);
        assert!(open.iter().all(|(_, level, _)| *level != Level::Error), "{open:?}");
        assert!(open.iter().any(|(rule, _, m)| *rule == "finish" && m.contains("a shadow")));
        assert!(!open.iter().any(|(_, _, m)| m.contains("glow")));
        let own = neutral.with(r#"{"lock":true,"titleWords":5,"shapes":["roundRect"]}"#).unwrap();
        let locked = find(&own);
        let errors = |rule| locked.iter().filter(|f| f.0 == rule && f.1 == Level::Error).count();
        assert_eq!((errors("palette"), errors("type"), errors("finish")), (1, 2, 2), "{locked:?}");
        let title = locked.iter().find(|f| f.0 == "title").unwrap();
        assert!(title.2.contains("has 6 words; keep an action title to 5"), "{title:?}");
    }

    #[test]
    fn bold_share_palette_type_and_phrases() {
        let heavy = "**bold words here** and more ".repeat(10);
        let found = run(
            json!({"id":"s-1","layout":"title-only","elements":[
                {"id":"t","zone":"title","type":"text","text":"A title"},
                {"id":"b","zone":"main","type":"text","text": heavy,
                 "style":{"color":"#ff0000","size":13}},
                {"id":"x","box":{"x":1,"y":6,"w":4,"h":1},"type":"text","text":"A real game-changer.",
                 "style":{"color":"#2F5D8A"}}]}),
            None,
            None,
        );
        let r = rules(&found);
        assert!(r.contains(&"bold"), "{r:?}");
        assert!(r.contains(&"type"), "{r:?}");
        assert!(r.contains(&"phrase"), "{r:?}");
        let palette: Vec<_> = found.iter().filter(|f| f.rule == "palette").collect();
        assert_eq!(palette.len(), 1, "the accent hex in any case is in the palette");
        assert_eq!(palette[0].element.as_deref(), Some("b"));
    }

    #[test]
    fn grouped_titles_chart_parts_and_drawn_placeholders() {
        let grouped = run(
            json!({"id":"s-1","layout":"title-only","elements":[
                {"id":"g","zone":"main","type":"group","children":[
                    {"id":"t","zone":"title","type":"text","text":"Inside a group"}]}]}),
            None,
            None,
        );
        assert!(!grouped.iter().any(|f| f.message.contains("no action title")), "{grouped:?}");

        let rows: Vec<Value> =
            (0..30).map(|n| json!([format!("Row {n}"), "A deep dive"])).collect();
        let tall = run(
            json!({"id":"s-1","layout":"exhibit","elements":[
                {"id":"t","zone":"title","type":"text","text":"A title"},
                {"id":"b","zone":"main","type":"table","rows": rows}]}),
            None,
            None,
        );
        let fit = tall.iter().find(|f| f.rule == "fit").expect("the table runs over");
        assert!(fit.message.contains("in taller than its place"), "{}", fit.message);
        assert_eq!(tall.iter().filter(|f| f.rule == "phrase").count(), 1, "{tall:?}");

        let long = "A very long exhibit title that wraps ".repeat(8);
        let chart = run(
            json!({"id":"s-1","layout":"exhibit","elements":[
                {"id":"t","zone":"title","type":"text","text":"A title"},
                {"id":"c","zone":"main","type":"chart","chart":"column","exhibit": long,
                 "source":"Finance","data":{"rows":[["Q","H"],["Q1",1]]}},
                {"id":"m","zone":"main","type":"chart","chart":"column","source":"x","data":{"csv":"gone.csv"}}]}),
            None,
            None,
        );
        let fit = chart.iter().find(|f| f.rule == "fit").expect("exhibit overflow");
        assert_eq!(fit.element.as_deref(), Some("c"));
        assert!(fit.message.starts_with("The exhibit title of `c`"), "{}", fit.message);
        let data = chart.iter().find(|f| f.rule == "data").expect("missing data");
        assert_eq!((data.element.as_deref(), data.level), (Some("m"), Level::Error));
    }

    #[test]
    fn leaks_are_found_in_the_words_over_a_chart() {
        for extra in [
            json!({"targets":[{"value":1,"label":"/home/pat/plan"}]}),
            json!({"growth":[{"from":"Q1","to":"Q2","label":"/home/pat/plan"}]}),
        ] {
            let mut el = json!({"id":"c","zone":"main","type":"chart","chart":"column",
                "data":{"rows":[["Q","H"],["Q1",1],["Q2",2]]}});
            el.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let slide: Slide =
                serde_json::from_value(json!({"id":"s","layout":"exhibit","elements":[el]}))
                    .unwrap();
            let theme = Theme::neutral();
            let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
            assert_eq!(leaks(&scene, None, &[]).len(), 1);
        }
    }

    #[test]
    fn leaks_are_found_in_text_charts_and_notes() {
        let secrets =
            vec![Secret::Token("tok3n-abcdef123".into()), Secret::Path("/srv/work/repo".into())];
        assert_eq!(leak("Hours saved per quarter", &secrets), None);
        assert_eq!(leak("sk-ant is a prefix", &secrets), None);
        assert!(leak("see /srv/work/repo/notes.md", &secrets).unwrap().contains("local path"));
        assert!(leak("in /srv/work/repo.", &secrets).is_some());
        assert_eq!(leak("see /srv/work/repo-archive/x", &secrets), None, "another folder");
        assert!(leak("/w/d/data.csv", &[Secret::Path("/w/d".into())]).is_some(), "short roots");
        let windows = [Secret::Path(r"D:\Work\Repo".into()), Secret::Path("//files/team".into())];
        assert!(leak(r"d:\work\repo\numbers.xlsx", &windows).is_some(), "in any case");
        assert!(leak("//FILES/Team/numbers.xlsx", &windows).is_some());
        assert_eq!(leak(r"d:\work\repository", &windows), None);
        assert_eq!(leak("https://files/team/plan", &windows), None, "a web address");
        assert!(leak("file://files/team/numbers.xlsx", &windows).is_some());
        assert!(leak(r"c:\users\pat\numbers.xlsx", &[]).is_some());
        assert!(leak("open ?token=x", &[]).is_some());
        assert!(leak("tok3n-abcdef123", &secrets).unwrap().contains("token"));
        assert!(leak("C:/Users/pat/deck", &[]).is_some());
        assert!(KEY_PREFIXES.iter().all(|(_, all)| all.starts_with(' ') && all.ends_with(' ')));
        let key = format!("ghp_{}", "a".repeat(36));
        for text in
            [format!("key {key}"), format!("Use {key}."), format!("https://x.example/{key}?")]
        {
            assert!(leak(&text, &[]).is_some(), "{text}");
        }
        assert_eq!(leak(&format!("bghp_{}", "a".repeat(36)), &[]), None, "not at a word start");
        assert!(leak("key:AKIAABCDEFGHIJKLMNOP!", &[]).is_some());
        assert_eq!(leak("AKIAABCDEFGHIJKLMNOPQ", &[]), None, "too long for that key shape");
        assert!(leak("-----BEGIN RSA PRIVATE KEY-----", &[]).is_some());

        let slide: Slide = serde_json::from_value(json!({"id":"s-1","layout":"title-only","elements":[
            {"id":"t","zone":"title","type":"text","text":"From /home/pat/data.csv"},
            {"id":"c","zone":"main","type":"chart","chart":"column","source":"/Users/pat/x.xlsx",
             "data":{"rows":[["Q","H"],["Q1",1]]}},
            {"id":"e","box":{"x":1,"y":6,"w":2,"h":1},"type":"embed","kind":"/root/x","src":"a.sheet"}]}))
        .unwrap();
        let theme = Theme::neutral();
        let scene = lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err("none".into()));
        let found = leaks(&scene, Some("ask /root/ for it"), &[]);
        let at: Vec<_> = found.iter().map(|f| f.element.as_deref()).collect();
        // The chart's source line and the chart itself both name `c`.
        assert_eq!(at, vec![Some("t"), Some("c"), Some("c"), Some("e"), None], "{found:?}");
    }

    #[test]
    fn phrases_match_on_word_edges() {
        assert!(has_phrase("This is Seamless.", "seamless"));
        assert!(!has_phrase("seamlessly", "seamless"));
        assert!(has_phrase("It\u{2019}s important to note", "it's important to note"));
    }

    #[test]
    fn a_chart_or_table_as_it_began_is_flagged() {
        let found = |element: Value| {
            let slide = json!({"id":"s","layout":"blank","elements":[element]});
            run(slide, None, None).into_iter().any(|f| f.rule == "placeholder")
        };
        let frame = json!({"x":1,"y":1,"w":6,"h":3});
        let chart = |name: &str| {
            json!({"id":"c","type":"chart","chart":"column","box":frame,"data":{"rows":
                [["Category","Series"],[name,3],["Second",5],["Third",8]]}})
        };
        assert!(found(chart("First")));
        assert!(!found(chart("Intake")));
        let table =
            |cell: &str| json!({"id":"t","type":"table","box":frame,"rows":[["",""],["",cell]]});
        assert!(found(table(" ")));
        assert!(!found(table("Queue")));
    }

    #[test]
    fn long_titles_are_flagged() {
        let title = "A title that keeps going and going well past where an action title should stop and then goes on further still to make a third line, and a fourth, because nobody stopped it from rambling on";
        let found = run(
            json!({"id":"s-1","layout":"title-only","elements":[
                {"id":"t","zone":"title","type":"text","text": title}]}),
            None,
            None,
        );
        assert!(rules(&found).contains(&"title"), "{found:?}");
    }
}
