//! The plugin's Claude Code hooks, run as `deck-canvas-engine hook <event>` with the hook's JSON on
//! stdin. They read the project's files only, never the running engine, so a hook answers in a
//! moment and works whether or not the canvas is open. What they print is told to Claude; with
//! nothing worth saying they print nothing.
//!
//! - `session-start` says when the build is incomplete, and which decks have requests waiting.
//! - `prompt-submit` announces requests from the canvas, once per session and last comment.
//! - `post-tool-use` runs check on the slides a Write or Edit changed.
//! - `listen` waits in the background and wakes Claude for a request (see `listen.rs`).

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use canvas_engine::docs::write_atomic;
use deck_model::check::Level;
use deck_model::comments::Thread;
use deck_model::layout::needs;
use serde_json::{Value, json};

use crate::converse::request_key;
use crate::live::DeckFiles;
use crate::module::{DeckModule, find_decks};
use crate::packs::{self, Packs, Places};
use crate::store::{read_comments, read_folder};

/// The most hook input read. A Write carries the whole file it wrote.
const MAX_INPUT: u64 = 32 * 1024 * 1024;
/// The most findings told after one edit, so a rough draft does not flood the session.
const MAX_FINDINGS: usize = 6;
/// The most characters of a path told in a sentence.
const MAX_NAME: usize = 120;
/// The most characters of one problem or finding.
const MAX_MESSAGE: usize = 500;
/// The sessions whose announcements are remembered.
const MAX_SESSIONS: usize = 8;

/// Run the hook named on the command line, print its answer and return its exit code. A hook never
/// fails the session: input it cannot read is ignored.
pub async fn main(event: &str, root: PathBuf, state_dir: &Path, web: Option<PathBuf>) -> i32 {
    let mut text = String::new();
    let _ = std::io::stdin().take(MAX_INPUT).read_to_string(&mut text);
    let input: Value = serde_json::from_str(&text).unwrap_or_default();
    if event == "listen" {
        // Code 2 wakes Claude with what is on stderr.
        return crate::listen::listen(&input, &root, state_dir).map_or(0, |text| {
            eprintln!("{text}");
            2
        });
    }
    if let Some(out) = run(event, &input, &root, web.as_deref()).await {
        println!("{out}");
    }
    0
}

/// The hook's answer, if it has one.
pub async fn run(event: &str, input: &Value, root: &Path, web: Option<&Path>) -> Option<Value> {
    match event {
        "session-start" => session_start(input, root, web),
        "prompt-submit" => prompt_submit(input, root),
        "post-tool-use" => post_tool_use(input, root).await,
        _ => None,
    }
}

fn context(event: &str, text: String) -> Value {
    json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } })
}

fn session_start(input: &Value, root: &Path, web: Option<&Path>) -> Option<Value> {
    let mut missing = Vec::new();
    if !web.is_some_and(|w| w.join("index.html").is_file()) {
        missing.push("the canvas page (`web/`)");
    }
    if packs::shipped().is_empty() {
        missing.push("the brand packs (`packs/`)");
    }
    let mut said = Vec::new();
    let mut out = json!({});
    if !missing.is_empty() {
        let text = format!(
            "This deck-canvas install is incomplete: {} {} missing. Reinstall or update the plugin.",
            missing.join(" and "),
            if missing.len() == 1 { "is" } else { "are" }
        );
        out["systemMessage"] = json!(text);
        said.push(text);
    }
    // Told afresh whatever this session heard before: a resumed or compacted one may have lost it.
    said.extend(announce(input, root, true));
    if said.is_empty() {
        return None;
    }
    out["hookSpecificOutput"] =
        context("SessionStart", said.join("\n"))["hookSpecificOutput"].take();
    Some(out)
}

fn prompt_submit(input: &Value, root: &Path) -> Option<Value> {
    Some(context("UserPromptSubmit", announce(input, root, false)?))
}

/// One sentence per deck with requests this session has not heard of, or nothing. It says where
/// they are and not what they ask: `get_feedback` returns the words, marked with who wrote them.
fn announce(input: &Value, root: &Path, afresh: bool) -> Option<String> {
    let session = input["session_id"].as_str().unwrap_or("");
    let file = root.join(".deck-canvas/announced.json");
    let mut sessions: Vec<(String, BTreeSet<String>)> =
        std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let before = match sessions.iter().position(|(id, _)| id == session) {
        Some(i) => sessions.remove(i).1,
        None => BTreeSet::new(),
    };
    let told = |key: &str| !afresh && before.contains(key);

    let (mut now, mut lines) = (BTreeSet::new(), Vec::new());
    for deck in find_decks(root) {
        let folder = root.join(&deck);
        let (threads, _, meta) = read_comments(&folder);
        if let Some(why) = meta.problem {
            let key = format!("{deck}#problem#{why}");
            if !told(&key) {
                let (deck, why) = (plain(&deck), one_line(&why));
                lines.push(format!("Requests in `{deck}` cannot be read: {why}."));
            }
            now.insert(key);
        }
        let open: Vec<&Thread> = threads.values().filter(|t| t.needs_claude()).collect();
        let mut fresh = Vec::new();
        for t in open {
            let key = request_key(&deck, t);
            if !told(&key) {
                fresh.push(t);
            }
            now.insert(key);
        }
        if fresh.is_empty() {
            continue;
        }
        let slides: Vec<&str> = fresh.iter().map(|t| t.anchor.slide.as_str()).collect();
        lines.push(waiting(root, &deck, &slides));
    }
    if now != before {
        // Keys of requests since answered go, so the file stays small.
        sessions.push((session.to_string(), now));
        let extra = sessions.len().saturating_sub(MAX_SESSIONS);
        sessions.drain(..extra);
        remember(root, &file, &sessions);
    }
    if lines.is_empty() {
        return None;
    }
    lines.push(
        "The deck-canvas tool get_feedback returns them; each is answered with reply.".into(),
    );
    Some(lines.join("\n"))
}

/// How many requests wait in a deck and on which slides, given the slide id of each.
pub(crate) fn waiting(root: &Path, deck: &str, on: &[&str]) -> String {
    let order = std::fs::read(root.join(deck).join("deck.json"))
        .ok()
        .and_then(|b| deck_model::read_deck("deck.json", &b).ok())
        .map(|d| d.slides)
        .unwrap_or_default();
    let slides: BTreeSet<usize> =
        on.iter().filter_map(|id| order.iter().position(|s| s == id)).map(|i| i + 1).collect();
    let slides: Vec<String> = slides.iter().map(usize::to_string).collect();
    let places = match slides.len() {
        0 => String::new(),
        1 => format!(" on slide {}", slides[0]),
        _ => format!(" on slides {}", slides.join(", ")),
    };
    let deck = plain(deck);
    match on.len() {
        1 => format!("1 request from the canvas waits for you in `{deck}`{places}."),
        n => format!("{n} requests from the canvas wait for you in `{deck}`{places}."),
    }
}

/// A path or file name as it may stand inside a sentence to Claude. Names can come from other people
/// and hold line breaks or backticks, which would let one pass for a message of the plugin's own.
pub(crate) fn plain(name: &str) -> String {
    let mut out: String =
        name.chars().filter(|c| !c.is_control() && *c != '`').take(MAX_NAME).collect();
    if name.chars().count() > MAX_NAME {
        out.push('…');
    }
    out
}

/// A problem or finding on one line, since it may quote what a file holds. A long one loses its
/// middle: it starts with where, and ends with what to do.
fn one_line(message: &str) -> String {
    let all: Vec<char> = message.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if all.len() <= MAX_MESSAGE {
        return all.into_iter().collect();
    }
    let half = MAX_MESSAGE / 2;
    all[..half].iter().chain(&['…']).chain(&all[all.len() - half..]).collect()
}

/// Keep what was announced. Failing to only means that it is announced again.
fn remember(root: &Path, file: &Path, sessions: &[(String, BTreeSet<String>)]) {
    let state = root.join(".deck-canvas");
    if std::fs::create_dir_all(&state).is_ok() {
        let _ = canvas_engine::lock::ensure_gitignore(&state);
        let _ = write_atomic(file, &serde_json::to_vec(sessions).unwrap_or_default());
    }
}

async fn post_tool_use(input: &Value, root: &Path) -> Option<Value> {
    let given = Path::new(input["tool_input"]["file_path"].as_str()?);
    let file = root.join(given).canonicalize().ok()?;
    let rel = file.strip_prefix(root.canonicalize().ok()?).ok()?.to_path_buf();
    // The outermost folder ending in `.deck` is the deck, as `find_decks` sees it.
    let deck: PathBuf = {
        let parts: Vec<_> = rel.components().collect();
        let end = parts[..parts.len() - 1]
            .iter()
            .position(|c| c.as_os_str().to_string_lossy().ends_with(".deck"))?;
        parts[..=end].iter().collect()
    };
    let inside = crate::slashed(rel.strip_prefix(&deck).ok()?);
    let deck = crate::slashed(&deck);
    if !root.join(&deck).join("deck.json").is_file() {
        return None;
    }
    let text = match read_folder(&root.join(&deck)) {
        Err(e) => format!(
            "`{}` cannot be opened after this edit: {}. The canvas keeps its last good copy until the file is fixed.",
            plain(&deck),
            one_line(&e.to_string())
        ),
        Ok(files) => checked(&deck, &inside, &files, root).await?,
    };
    Some(context("PostToolUse", text))
}

/// Whether a path a slide names is the file `inside` the deck, however it is spelled.
fn same_file(named: &str, inside: &str) -> bool {
    let parts = |p| Path::new(p).components().filter(|c| *c != Component::CurDir);
    parts(named).eq(parts(inside))
}

/// What check finds on the slides that read the file edited, errors first, in one short message.
async fn checked(deck: &str, inside: &str, files: &DeckFiles, root: &Path) -> Option<String> {
    let name = plain(deck);
    let list = match inside {
        "comments.json" => files.comments.problem.as_ref(),
        "suggestions.json" => files.suggestions_meta.problem.as_ref(),
        _ => None,
    };
    if let Some(why) = list {
        return Some(format!("In `{name}`, {}.", one_line(why)));
    }
    let slide = inside
        .strip_prefix("slides/")
        .and_then(|f| f.strip_suffix(".html").or_else(|| f.strip_suffix(".json")));
    let notes = inside.strip_prefix("notes/").and_then(|f| f.strip_suffix(".md"));
    if let Some(id) = slide
        && !files.slides.contains_key(id)
    {
        return Some(format!(
            "`{}` is not listed in `slides` in `{name}/deck.json`, so it is not in the deck.",
            plain(inside)
        ));
    }
    if inside == deck_model::facts::FILE
        && let Some(why) = crate::module::read_facts(&root.join(deck)).problem
    {
        return Some(format!("`{name}/facts.json` could not be read: {}.", one_line(&why)));
    }
    let ids: Vec<String> = files
        .deck
        .slides
        .iter()
        .filter(|id| match slide.or(notes) {
            Some(slide) => *id == slide,
            // The order, the pack and the purpose bear on every slide.
            None if inside == "deck.json" => true,
            // So do the facts: a slide may type a number it does not cite.
            None if inside == deck_model::facts::FILE => true,
            None => files.slides.get(*id).is_some_and(|s| {
                let needs = needs(s);
                [needs.csvs, needs.modules, needs.pictures]
                    .iter()
                    .flatten()
                    .any(|f| same_file(f, inside))
            }),
        })
        .cloned()
        .collect();
    let module = DeckModule::new(root.to_path_buf(), Packs::read(&Places::find(root)));
    let mut findings = module.findings(deck, files, &ids, &module.pack(files)).await;
    findings.retain(|f| f.level != Level::Note);
    // What the file edited is about comes first.
    let facts = inside == deck_model::facts::FILE;
    findings.sort_by_key(|f| (facts && f.rule != "facts", f.level));
    if findings.is_empty() {
        return None;
    }
    let mut lines = vec![format!("Check on `{name}` after this edit:")];
    for f in findings.iter().take(MAX_FINDINGS) {
        let n = files.deck.slides.iter().position(|s| *s == f.slide).map_or(0, |i| i + 1);
        let level = if f.level == Level::Error { "error" } else { "warning" };
        lines.push(format!("- Slide {n} (`{}`), {level}: {}", f.slide, one_line(&f.message)));
    }
    if findings.len() > MAX_FINDINGS {
        lines.push(format!(
            "- And {} more; the check tool lists them all.",
            findings.len() - MAX_FINDINGS
        ));
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_keeps_its_start_and_its_end() {
        assert_eq!(one_line("two\nlines"), "two lines");
        let long = one_line(&format!("Slide `a` says {}; fill it.", "x".repeat(900)));
        assert!(long.starts_with("Slide `a`") && long.ends_with("; fill it."), "{long}");
        assert_eq!(long.chars().count(), MAX_MESSAGE + 1);
    }
}
