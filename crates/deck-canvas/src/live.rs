//! How a deck lives in its yrs document, shared by the tools and every canvas page.
//!
//! The document has seven root maps, each holding JSON strings, so the browser reads them with a
//! plain `JSON.parse` and two writers only collide when they change the same element:
//!
//! | Map        | Key                 | Value                                                     |
//! | ---------- | ------------------- | --------------------------------------------------------- |
//! | `deck`     | `json`              | `deck.json`                                               |
//! | `slides`   | slide id            | the slide without its elements; `elements` lists their ids |
//! | `elements` | `<slide>/<element>` | one top-level element (a group holds its children)        |
//! | `notes`    | slide id            | the slide's speaker notes, as Markdown                    |
//! | `threads`  | thread id           | one comment thread from `comments.json`, its comments left out |
//! | `comments` | `<thread>/<comment>` | one comment of a thread                                  |
//! | `suggestions` | suggestion id    | one suggestion from `suggestions.json`                     |
//!
//! An eighth map, `claude`, is the engine's own: how many of Claude's changes can be taken back (see
//! `activity.rs`). It is never saved.
//!
//! Writes set only the values whose JSON changed, so an edit to one element sends one small update
//! to every page. Each comment has its own key, so a reply from the page and one from Claude at the
//! same moment both land, and resolving a thread never races a reply. Each comment's value also
//! holds its place in the thread as `n`, which is not part of `comments.json`; two comments added at
//! once with the same place read in the order they were written (`createdAt`, then id).

use std::collections::BTreeMap;

use canvas_engine::yrs::{Any, Doc, Map, MapRef, Out, ReadTxn, Transact, TransactionMut, WriteTxn};
use deck_model::comments::Thread;
use deck_model::suggestions::Suggestion;
use deck_model::{Deck, Element, Slide};
use serde_json::Value;

/// A whole deck: what the folder holds, in model types.
#[derive(Clone, Debug, PartialEq)]
pub struct DeckFiles {
    pub deck: Deck,
    pub slides: BTreeMap<String, Slide>,
    pub notes: BTreeMap<String, String>,
    /// Comment threads by id, whatever slide they are on.
    pub threads: BTreeMap<String, Thread>,
    /// Threads this version could not read, as their JSON text, kept so a save never drops them.
    pub stray_threads: BTreeMap<String, String>,
    /// What `comments.json` holds besides its threads. The live document does not carry it; the
    /// store keeps it from the last read of the file.
    pub comments: ListMeta,
    /// Claude's open suggestions by id.
    pub suggestions: BTreeMap<String, Suggestion>,
    /// Suggestions this version could not read, as their JSON text.
    pub stray_suggestions: BTreeMap<String, String>,
    /// What `suggestions.json` holds besides its suggestions.
    pub suggestions_meta: ListMeta,
}

/// The rest of a list file (`comments.json`, `suggestions.json`): its version and fields this
/// version does not model, and why it could not be read, if it could not. A file that could not be
/// read is never written over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListMeta {
    pub version: Option<u32>,
    pub extra: deck_model::Extra,
    pub problem: Option<String>,
}

struct Roots {
    deck: MapRef,
    slides: MapRef,
    elements: MapRef,
    notes: MapRef,
    threads: MapRef,
    /// Missing in a document written before comments had their own map; read as none.
    comments: Option<MapRef>,
    /// Missing in a document written before suggestions existed; read as none.
    suggestions: Option<MapRef>,
}

/// The root maps, created when missing. Taken from the transaction: asking the document while a
/// transaction is open would wait for that transaction forever.
fn roots(txn: &mut TransactionMut) -> Roots {
    Roots {
        deck: txn.get_or_insert_map("deck"),
        slides: txn.get_or_insert_map("slides"),
        elements: txn.get_or_insert_map("elements"),
        notes: txn.get_or_insert_map("notes"),
        threads: txn.get_or_insert_map("threads"),
        comments: Some(txn.get_or_insert_map("comments")),
        suggestions: Some(txn.get_or_insert_map("suggestions")),
    }
}

/// The root maps for reading, or `None` before the deck was first written.
fn read_roots<T: ReadTxn>(txn: &T) -> Option<Roots> {
    Some(Roots {
        deck: txn.get_map("deck")?,
        slides: txn.get_map("slides")?,
        elements: txn.get_map("elements")?,
        notes: txn.get_map("notes")?,
        threads: txn.get_map("threads")?,
        comments: txn.get_map("comments"),
        suggestions: txn.get_map("suggestions"),
    })
}

/// The stored strings of the maps that hold the deck and what is suggested for it.
pub type Raw = BTreeMap<(&'static str, String), String>;

pub fn raw<T: ReadTxn>(txn: &T) -> Raw {
    let mut out = Raw::new();
    for name in ["deck", "slides", "elements", "notes", "suggestions"] {
        let Some(map) = txn.get_map(name) else { continue };
        for (key, value) in map.iter(txn) {
            if let Out::Any(Any::String(s)) = value {
                out.insert((name, key.to_string()), s.to_string());
            }
        }
    }
    out
}

fn get_str<T: ReadTxn>(map: &MapRef, txn: &T, key: &str) -> Option<String> {
    match map.get(txn, key)? {
        Out::Any(Any::String(s)) => Some(s.to_string()),
        _ => None,
    }
}

fn set_str(map: &MapRef, txn: &mut TransactionMut, key: &str, value: String) {
    if get_str(map, txn, key).as_deref() != Some(value.as_str()) {
        map.insert(txn, key, value);
    }
}

/// Set a JSON value unless the stored one means the same, whatever its key order or spacing, so
/// rewriting a thread the page wrote changes nothing and cannot race the page's next write.
fn set_json(map: &MapRef, txn: &mut TransactionMut, key: &str, value: &Value) {
    let same = get_str(map, txn, key)
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|stored| stored == *value);
    if !same {
        map.insert(txn, key, json(value));
    }
}

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("model values always serialize")
}

fn element_key(slide: &str, element: &str) -> String {
    format!("{slide}/{element}")
}

/// The slide's own fields, with `elements` as a list of ids.
fn slide_meta(slide: &Slide) -> String {
    let mut value = serde_json::to_value(slide).expect("model values always serialize");
    if let Value::Object(map) = &mut value {
        let ids = slide.elements.iter().map(|e| Value::String(e.id.clone())).collect();
        map.insert("elements".into(), Value::Array(ids));
    }
    json(&value)
}

/// Write a whole deck into the document, changing only what differs. Slides, elements and notes
/// that are no longer in `files` are removed.
pub fn write(txn: &mut TransactionMut, files: &DeckFiles) {
    let r = roots(txn);
    set_str(&r.deck, txn, "json", json(&files.deck));
    for (id, slide) in &files.slides {
        write_slide(txn, &r, id, slide);
    }
    let gone: Vec<String> =
        r.slides.keys(txn).filter(|k| !files.slides.contains_key(*k)).map(str::to_string).collect();
    for id in gone {
        remove_slide_in(txn, &r, &id);
    }
    for (id, notes) in &files.notes {
        set_str(&r.notes, txn, id, notes.clone());
    }
    let gone: Vec<String> =
        r.notes.keys(txn).filter(|k| !files.notes.contains_key(*k)).map(str::to_string).collect();
    for id in gone {
        r.notes.remove(txn, &id);
    }
    for thread in files.threads.values() {
        write_thread_in(txn, &r, thread);
    }
    for (id, text) in &files.stray_threads {
        set_str(&r.threads, txn, id, text.clone());
    }
    let gone: Vec<String> = r
        .threads
        .keys(txn)
        .filter(|k| !files.threads.contains_key(*k) && !files.stray_threads.contains_key(*k))
        .map(str::to_string)
        .collect();
    for id in gone {
        remove_thread_in(txn, &r, &id);
    }
    // Comments of a thread that is not in the document (or is kept as text) go too.
    if let Some(map) = &r.comments {
        let gone: Vec<String> = map
            .keys(txn)
            .filter(|k| k.split_once('/').is_none_or(|(t, _)| !files.threads.contains_key(t)))
            .map(str::to_string)
            .collect();
        for key in gone {
            map.remove(txn, &key);
        }
    }
    if let Some(map) = &r.suggestions {
        let suggestions = files.suggestions.values().map(|s| (s.id.clone(), json(s)));
        write_list(txn, map, suggestions, &files.stray_suggestions);
    }
}

/// Set a list map to exactly these items and strays, changing only what differs.
fn write_list(
    txn: &mut TransactionMut,
    map: &MapRef,
    items: impl Iterator<Item = (String, String)>,
    strays: &BTreeMap<String, String>,
) {
    let mut keep = std::collections::BTreeSet::new();
    for (id, text) in items {
        set_str(map, txn, &id, text);
        keep.insert(id);
    }
    for (id, text) in strays {
        set_str(map, txn, id, text.clone());
        keep.insert(id.clone());
    }
    let gone: Vec<String> =
        map.keys(txn).filter(|k| !keep.contains(*k)).map(str::to_string).collect();
    for id in gone {
        map.remove(txn, &id);
    }
}

/// Write one suggestion.
pub fn write_suggestion(txn: &mut TransactionMut, suggestion: &Suggestion) {
    let map = txn.get_or_insert_map("suggestions");
    set_str(&map, txn, &suggestion.id, json(suggestion));
}

/// Remove one suggestion, once it is taken or left whole.
pub fn remove_suggestion(txn: &mut TransactionMut, id: &str) {
    let map = txn.get_or_insert_map("suggestions");
    map.remove(txn, id);
}

/// Write one comment thread.
pub fn write_thread(txn: &mut TransactionMut, thread: &Thread) {
    let r = roots(txn);
    write_thread_in(txn, &r, thread);
}

/// The field of a comment's value in the document that holds its place in the thread.
const PLACE: &str = "n";

fn comment_key(thread: &str, comment: &str) -> String {
    format!("{thread}/{comment}")
}

/// The keys of a thread's comments in the `comments` map.
fn comment_keys<T: ReadTxn>(txn: &T, r: &Roots, thread: &str) -> Vec<String> {
    let prefix = format!("{thread}/");
    r.comments.as_ref().map_or_else(Vec::new, |map| {
        map.keys(txn).filter(|k| k.starts_with(&prefix)).map(str::to_string).collect()
    })
}

/// Write a thread: its own fields under its id, each comment under its own key, and drop the
/// comments it no longer has.
fn write_thread_in(txn: &mut TransactionMut, r: &Roots, thread: &Thread) {
    let mut head = to_value(thread);
    head["comments"] = Value::Array(Vec::new());
    set_json(&r.threads, txn, &thread.id, &head);
    let Some(map) = &r.comments else { return };
    let mut keep = std::collections::BTreeSet::new();
    for (n, c) in thread.comments.iter().enumerate() {
        let key = comment_key(&thread.id, &c.id);
        let mut value = to_value(c);
        value[PLACE] = Value::from(n);
        set_json(map, txn, &key, &value);
        keep.insert(key);
    }
    for key in comment_keys(txn, r, &thread.id) {
        if !keep.contains(&key) {
            map.remove(txn, &key);
        }
    }
}

fn remove_thread_in(txn: &mut TransactionMut, r: &Roots, id: &str) {
    r.threads.remove(txn, id);
    if let Some(map) = &r.comments {
        for key in comment_keys(txn, r, id) {
            map.remove(txn, &key);
        }
    }
}

/// A thread's JSON with its comments put back: those inside its own value first (a thread kept
/// as text holds them there), then the ones under their own keys, by place. A comment that does
/// not read is left out.
fn thread_text<T: ReadTxn>(txn: &T, r: &Roots, id: &str) -> Option<String> {
    let text = get_str(&r.threads, txn, id)?;
    let keys = comment_keys(txn, r, id);
    if keys.is_empty() {
        return Some(text);
    }
    let Ok(Value::Object(mut head)) = serde_json::from_str::<Value>(&text) else {
        return Some(text);
    };
    let mut own = match head.remove("comments") {
        Some(Value::Array(list)) => list,
        _ => Vec::new(),
    };
    let map = r.comments.as_ref().expect("keys come from the comments map");
    let mut more: Vec<Value> = keys
        .iter()
        .filter_map(|k| get_str(map, txn, k))
        .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|c| c.is_object())
        .collect();
    let field = |c: &Value, f: &str| c.get(f).and_then(Value::as_str).unwrap_or("").to_string();
    let place = |c: &Value| c.get(PLACE).and_then(Value::as_u64).unwrap_or(u64::MAX);
    more.sort_by_key(|c| (place(c), field(c, "createdAt"), field(c, "id")));
    for mut c in more {
        if let Some(o) = c.as_object_mut() {
            o.remove(PLACE);
        }
        let id = field(&c, "id");
        match own.iter_mut().find(|o| field(o, "id") == id) {
            Some(o) => *o = c,
            None => own.push(c),
        }
    }
    head.insert("comments".into(), Value::Array(own));
    Some(json(&Value::Object(head)))
}

fn read_thread_in<T: ReadTxn>(txn: &T, r: &Roots, id: &str) -> Option<Thread> {
    thread_text(txn, r, id).and_then(|t| serde_json::from_str(&t).ok())
}

/// Write one slide (its fields and every element), removing elements it no longer has.
pub fn write_one_slide(txn: &mut TransactionMut, slide: &Slide) {
    let r = roots(txn);
    write_slide(txn, &r, &slide.id, slide);
}

fn write_slide(txn: &mut TransactionMut, r: &Roots, id: &str, slide: &Slide) {
    set_str(&r.slides, txn, id, slide_meta(slide));
    for element in &slide.elements {
        set_str(&r.elements, txn, &element_key(id, &element.id), json(element));
    }
    let prefix = format!("{id}/");
    let gone: Vec<String> = r
        .elements
        .keys(txn)
        .filter(|k| {
            k.strip_prefix(&prefix).is_some_and(|e| !slide.elements.iter().any(|x| x.id == e))
        })
        .map(str::to_string)
        .collect();
    for key in gone {
        r.elements.remove(txn, &key);
    }
}

/// Remove a slide, its elements and its notes from the document.
pub fn remove_slide(txn: &mut TransactionMut, id: &str) {
    let r = roots(txn);
    remove_slide_in(txn, &r, id);
}

fn remove_slide_in(txn: &mut TransactionMut, r: &Roots, id: &str) {
    r.slides.remove(txn, id);
    r.notes.remove(txn, id);
    let prefix = format!("{id}/");
    let gone: Vec<String> =
        r.elements.keys(txn).filter(|k| k.starts_with(&prefix)).map(str::to_string).collect();
    for key in gone {
        r.elements.remove(txn, &key);
    }
}

/// Set one slide's notes. Notes with no text are removed.
pub fn write_notes(txn: &mut TransactionMut, id: &str, notes: &str) {
    let r = roots(txn);
    if notes.trim().is_empty() {
        r.notes.remove(txn, id);
    } else {
        set_str(&r.notes, txn, id, notes.to_string());
    }
}

/// Write `deck.json`.
pub fn write_deck(txn: &mut TransactionMut, deck: &Deck) {
    let r = roots(txn);
    set_str(&r.deck, txn, "json", json(deck));
}

/// Bring changes made on disk into the document, three-way: `base` is what the document and the
/// disk last agreed on (the last load, save or merge), `disk` is the folder now. Only what changed
/// on disk since `base` is written, field by field and element by element, so edits made in the
/// document since then (not saved yet) are kept. Where both changed the same value, the disk wins.
pub fn merge(txn: &mut TransactionMut, base: &DeckFiles, disk: &DeckFiles) {
    let r = roots(txn);
    if disk.deck != base.deck {
        let doc_deck = get_str(&r.deck, txn, "json").and_then(|t| serde_json::from_str(&t).ok());
        let merged = merge_fields(
            &to_value(&base.deck),
            doc_deck.as_ref().unwrap_or(&to_value(&disk.deck)),
            &to_value(&disk.deck),
            &["slides", "skipped"],
        );
        set_str(&r.deck, txn, "json", json(&merged));
    }
    let ids: std::collections::BTreeSet<&String> =
        base.slides.keys().chain(disk.slides.keys()).collect();
    for id in ids {
        match (base.slides.get(id), disk.slides.get(id)) {
            (Some(b), Some(d)) if b == d => {}
            (None, Some(d)) => write_slide(txn, &r, id, d),
            (Some(_), None) => remove_slide_in(txn, &r, id),
            (Some(b), Some(d)) => merge_slide(txn, &r, id, b, d),
            (None, None) => {}
        }
    }
    let ids: std::collections::BTreeSet<&String> =
        base.notes.keys().chain(disk.notes.keys()).collect();
    for id in ids {
        match (base.notes.get(id), disk.notes.get(id)) {
            (b, d) if b == d => {}
            (_, Some(d)) => set_str(&r.notes, txn, id, d.clone()),
            (Some(_), None) => {
                r.notes.remove(txn, id);
            }
            (None, None) => {}
        }
    }
    // Threads merge comment by comment: the disk's copy where the disk changed it, plus the
    // comments the document added since `base` (a reply not saved yet). A comments file that could
    // not be read changes nothing.
    if disk.comments.problem.is_none() {
        let ids: std::collections::BTreeSet<&String> =
            base.threads.keys().chain(disk.threads.keys()).collect();
        for id in ids {
            match (base.threads.get(id), disk.threads.get(id)) {
                (b, d) if b == d => {}
                (b, Some(d)) => {
                    let doc = read_thread_in(txn, &r, id);
                    write_thread_in(txn, &r, &merge_thread(b, doc.as_ref(), d));
                }
                (Some(_), None) => remove_thread_in(txn, &r, id),
                (None, None) => {}
            }
        }
        // Threads this version cannot read follow the disk whole.
        if base.stray_threads != disk.stray_threads {
            for id in base.stray_threads.keys().filter(|k| !disk.stray_threads.contains_key(*k)) {
                remove_thread_in(txn, &r, id);
            }
            for (id, text) in &disk.stray_threads {
                set_str(&r.threads, txn, id, text.clone());
            }
        }
    }
    // A suggestion follows the disk whole where the disk changed it.
    if let (None, Some(map)) = (&disk.suggestions_meta.problem, &r.suggestions) {
        let ids: std::collections::BTreeSet<&String> =
            base.suggestions.keys().chain(disk.suggestions.keys()).collect();
        for id in ids {
            match (base.suggestions.get(id), disk.suggestions.get(id)) {
                (b, d) if b == d => {}
                (_, Some(d)) => set_str(map, txn, id, json(d)),
                (Some(_), None) => {
                    map.remove(txn, id);
                }
                (None, None) => {}
            }
        }
        if base.stray_suggestions != disk.stray_suggestions {
            for id in
                base.stray_suggestions.keys().filter(|k| !disk.stray_suggestions.contains_key(*k))
            {
                map.remove(txn, id);
            }
            for (id, text) in &disk.stray_suggestions {
                set_str(map, txn, id, text.clone());
            }
        }
    }
}

/// The disk's thread with the comments only the document has (added since `base`) after it. The
/// status is the disk's when the disk changed it, the document's otherwise.
fn merge_thread(base: Option<&Thread>, doc: Option<&Thread>, disk: &Thread) -> Thread {
    let mut out = disk.clone();
    let known =
        |id: &str, t: Option<&Thread>| t.is_some_and(|t| t.comments.iter().any(|c| c.id == id));
    if let Some(doc) = doc {
        for c in &doc.comments {
            if !known(&c.id, Some(disk)) && !known(&c.id, base) {
                out.comments.push(c.clone());
            }
        }
        if base.map(|b| b.status) == Some(disk.status) {
            out.status = doc.status;
        }
    }
    out
}

fn to_value(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("model values always serialize")
}

/// Merge two changed copies of a JSON object against their common `base`: each field takes the
/// disk's value where the disk changed it, and the document's otherwise. The fields in `lists`
/// hold ids and merge as lists (see [`merge_ids`]).
fn merge_fields(base: &Value, doc: &Value, disk: &Value, lists: &[&str]) -> Value {
    let empty = serde_json::Map::new();
    let (b, o, d) = (
        base.as_object().unwrap_or(&empty),
        doc.as_object().unwrap_or(&empty),
        disk.as_object().unwrap_or(&empty),
    );
    // Keys in the document's order, then keys only the disk has.
    let mut keys: Vec<&String> = o.keys().collect();
    keys.extend(d.keys().filter(|k| !o.contains_key(*k)));
    let mut out = serde_json::Map::new();
    for key in keys {
        let value = if lists.contains(&key.as_str()) {
            Some(merge_ids(b.get(key), o.get(key), d.get(key)))
        } else if d.get(key) != b.get(key) {
            d.get(key).cloned()
        } else {
            o.get(key).cloned()
        };
        if let Some(value) = value {
            out.insert(key.clone(), value);
        }
    }
    Value::Object(out)
}

/// Merge a list of ids: when the disk changed it, the disk's order, without the ids the document
/// removed and with the ids the document added (in its order) at the end; otherwise the
/// document's list.
fn merge_ids(base: Option<&Value>, doc: Option<&Value>, disk: Option<&Value>) -> Value {
    let ids = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    };
    let (b, o, d) = (ids(base), ids(doc), ids(disk));
    if d == b {
        return Value::from(o);
    }
    let mut out: Vec<String> =
        d.into_iter().filter(|id| !(b.contains(id) && !o.contains(id))).collect();
    for id in o {
        if !b.contains(&id) && !out.contains(&id) {
            out.push(id);
        }
    }
    Value::from(out)
}

fn merge_slide(txn: &mut TransactionMut, r: &Roots, id: &str, base: &Slide, disk: &Slide) {
    for element in &disk.elements {
        if base.elements.iter().find(|e| e.id == element.id) != Some(element) {
            set_str(&r.elements, txn, &element_key(id, &element.id), json(element));
        }
    }
    for element in &base.elements {
        if disk.elements.iter().all(|e| e.id != element.id) {
            r.elements.remove(txn, &element_key(id, &element.id));
        }
    }
    let (base_meta, disk_meta) = (slide_meta(base), slide_meta(disk));
    if base_meta == disk_meta {
        return;
    }
    let parse = |t: &str| serde_json::from_str::<Value>(t).unwrap_or_default();
    let doc_meta =
        get_str(&r.slides, txn, id).map(|t| parse(&t)).unwrap_or_else(|| parse(&disk_meta));
    let merged = merge_fields(&parse(&base_meta), &doc_meta, &parse(&disk_meta), &["elements"]);
    set_str(&r.slides, txn, id, json(&merged));
}

/// Something in the document that could not be read back into the model. The page wrote it, so
/// the message names what to fix.
#[derive(Debug)]
pub struct ReadProblem(pub String);

impl std::fmt::Display for ReadProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReadProblem {}

/// Read `deck.json` from the document.
pub fn read_deck<T: ReadTxn>(txn: &T) -> Result<Deck, ReadProblem> {
    let text = read_roots(txn)
        .and_then(|r| get_str(&r.deck, txn, "json"))
        .ok_or_else(|| ReadProblem("the deck has no deck.json".into()))?;
    serde_json::from_str(&text).map_err(|e| ReadProblem(format!("deck.json: {e}")))
}

/// Read one slide, with its elements in order.
pub fn read_slide<T: ReadTxn>(txn: &T, id: &str) -> Result<Option<Slide>, ReadProblem> {
    match read_roots(txn) {
        Some(r) => read_slide_in(txn, &r, id),
        None => Ok(None),
    }
}

fn read_slide_in<T: ReadTxn>(txn: &T, r: &Roots, id: &str) -> Result<Option<Slide>, ReadProblem> {
    let Some(meta) = get_str(&r.slides, txn, id) else { return Ok(None) };
    let mut value: Value =
        serde_json::from_str(&meta).map_err(|e| ReadProblem(format!("slide {id}: {e}")))?;
    let ids: Vec<String> = match value.get_mut("elements").map(Value::take) {
        Some(Value::Array(ids)) => {
            ids.into_iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
        }
        _ => Vec::new(),
    };
    // Elements stored for the slide but missing from its list (two pages raced on a move and an
    // edit) are kept, after the listed ones, rather than dropped on the next save. A listed id
    // with no element was removed.
    let prefix = format!("{id}/");
    let mut stored: Vec<String> = r
        .elements
        .keys(txn)
        .filter_map(|k| k.strip_prefix(&prefix).map(str::to_string))
        .filter(|e| !ids.contains(e))
        .collect();
    stored.sort();
    let mut elements = Vec::with_capacity(ids.len() + stored.len());
    for eid in ids.iter().chain(stored.iter()) {
        if !deck_model::is_plain_id(eid) {
            return Err(ReadProblem(format!(
                "slide {id} has an element id `{eid}` that is not plain"
            )));
        }
        let Some(text) = get_str(&r.elements, txn, &element_key(id, eid)) else { continue };
        let element: Element = serde_json::from_str(&text)
            .map_err(|e| ReadProblem(format!("slide {id}, element {eid}: {e}")))?;
        elements.push(serde_json::to_value(element).expect("model values always serialize"));
    }
    value["elements"] = Value::Array(elements);
    serde_json::from_value(value).map(Some).map_err(|e| ReadProblem(format!("slide {id}: {e}")))
}

/// Read the whole deck: `deck.json`, every slide in the document and every note.
pub fn read<T: ReadTxn>(txn: &T) -> Result<DeckFiles, ReadProblem> {
    let deck = read_deck(txn)?;
    let r = read_roots(txn).ok_or_else(|| ReadProblem("the deck has no slides map".into()))?;
    let mut slides = BTreeMap::new();
    let ids: Vec<String> = r.slides.keys(txn).map(str::to_string).collect();
    for id in ids {
        if !deck_model::is_plain_id(&id) {
            return Err(ReadProblem(format!(
                "a slide id `{id}` is not plain: use letters, digits, - and _"
            )));
        }
        if let Some(slide) = read_slide_in(txn, &r, &id)? {
            slides.insert(id, slide);
        }
    }
    let mut notes = BTreeMap::new();
    let ids: Vec<String> = r.notes.keys(txn).map(str::to_string).collect();
    for id in ids {
        if let Some(text) = get_str(&r.notes, txn, &id) {
            notes.insert(id, text);
        }
    }
    // An item that does not read is kept as its text, so one bad thread never stops the deck.
    let (threads, stray_threads) = read_threads(txn, &r);
    let (suggestions, stray_suggestions) = match &r.suggestions {
        Some(map) => read_list(txn, map, |s: &Suggestion| s.id.as_str()),
        None => Default::default(),
    };
    Ok(DeckFiles {
        deck,
        slides,
        notes,
        threads,
        stray_threads,
        comments: ListMeta::default(),
        suggestions,
        stray_suggestions,
        suggestions_meta: ListMeta::default(),
    })
}

/// Every thread by id with its comments, and the ones that do not read (or whose id is not plain)
/// as text.
fn read_threads<T: ReadTxn>(
    txn: &T,
    r: &Roots,
) -> (BTreeMap<String, Thread>, BTreeMap<String, String>) {
    let (mut items, mut strays) = (BTreeMap::new(), BTreeMap::new());
    let ids: Vec<String> = r.threads.keys(txn).map(str::to_string).collect();
    for id in ids {
        let Some(text) = thread_text(txn, r, &id) else { continue };
        match serde_json::from_str::<Thread>(&text) {
            Ok(t) if t.id == id && deck_model::is_plain_id(&id) => {
                items.insert(id, t);
            }
            _ => {
                strays.insert(id, text);
            }
        }
    }
    (items, strays)
}

/// The items of a list map by id, and the ones that do not read (or whose id is not plain) as text.
fn read_list<T: ReadTxn, V: serde::de::DeserializeOwned>(
    txn: &T,
    map: &MapRef,
    id_of: impl Fn(&V) -> &str,
) -> (BTreeMap<String, V>, BTreeMap<String, String>) {
    let (mut items, mut strays) = (BTreeMap::new(), BTreeMap::new());
    let ids: Vec<String> = map.keys(txn).map(str::to_string).collect();
    for id in ids {
        let Some(text) = get_str(map, txn, &id) else { continue };
        match serde_json::from_str::<V>(&text) {
            Ok(item) if id_of(&item) == id && deck_model::is_plain_id(&id) => {
                items.insert(id, item);
            }
            _ => {
                strays.insert(id, text);
            }
        }
    }
    (items, strays)
}

/// Read the whole deck in a fresh read transaction.
pub fn snapshot(doc: &Doc) -> Result<DeckFiles, ReadProblem> {
    read(&doc.transact())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> DeckFiles {
        let mut deck = Deck::new("Q1 review", "neutral");
        deck.slides = vec!["s-1".into(), "s-2".into()];
        let slide = |id: &str, title: &str| -> Slide {
            serde_json::from_value(serde_json::json!({
                "id": id,
                "layout": "title-only",
                "elements": [
                    { "id": "e-t", "zone": "title", "type": "text", "text": title },
                    { "id": "e-b", "zone": "main", "type": "text", "text": "- one\n- two" }
                ]
            }))
            .unwrap()
        };
        DeckFiles {
            deck,
            slides: BTreeMap::from([
                ("s-1".into(), slide("s-1", "First")),
                ("s-2".into(), slide("s-2", "Second")),
            ]),
            notes: BTreeMap::from([("s-1".into(), "Say this.\n".into())]),
            threads: BTreeMap::new(),
            stray_threads: BTreeMap::new(),
            comments: ListMeta::default(),
            suggestions: BTreeMap::new(),
            stray_suggestions: BTreeMap::new(),
            suggestions_meta: ListMeta::default(),
        }
    }

    #[test]
    fn a_deck_round_trips_through_the_document() {
        let doc = Doc::new();
        let files = sample();
        write(&mut doc.transact_mut(), &files);
        assert_eq!(snapshot(&doc).unwrap(), files);
    }

    #[test]
    fn changing_one_element_sends_only_that_element() {
        let doc = Doc::new();
        let mut files = sample();
        write(&mut doc.transact_mut(), &files);
        let before = doc.transact().state_vector();
        if let Some(deck_model::Body::Text { text }) =
            files.slides.get_mut("s-2").unwrap().element_mut("e-t").map(|e| &mut e.body)
        {
            *text = "Second, sharper".into();
        }
        write(&mut doc.transact_mut(), &files);
        // The update holds one new value: the changed element, about 100 bytes of JSON.
        let update = doc.transact().encode_state_as_update_v1(&before);
        assert!(update.len() < 200, "update is {} bytes", update.len());
        assert_eq!(snapshot(&doc).unwrap(), files);
    }

    #[test]
    fn removed_slides_take_their_elements_and_notes() {
        let doc = Doc::new();
        let mut files = sample();
        write(&mut doc.transact_mut(), &files);
        files.slides.remove("s-1");
        files.notes.remove("s-1");
        files.deck.slides.retain(|s| s != "s-1");
        write(&mut doc.transact_mut(), &files);
        let txn = doc.transact();
        let r = read_roots(&txn).unwrap();
        assert!(r.elements.keys(&txn).all(|k| !k.starts_with("s-1/")));
        drop(txn);
        assert_eq!(snapshot(&doc).unwrap(), files);
    }

    #[test]
    fn id_lists_merge_three_ways() {
        let v = |ids: &[&str]| Value::from(ids.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let (base, doc, disk) = (v(&["a", "b", "c"]), v(&["a", "c", "d"]), v(&["c", "b", "a"]));
        // Disk reordered; the document removed b and added d.
        assert_eq!(merge_ids(Some(&base), Some(&doc), Some(&disk)), v(&["c", "a", "d"]));
        // Disk unchanged: the document's list.
        assert_eq!(merge_ids(Some(&base), Some(&doc), Some(&base)), doc);
    }

    #[test]
    fn fields_take_the_disk_only_where_the_disk_changed() {
        let base = serde_json::json!({"title": "A", "layout": "x", "slides": ["s1"]});
        let doc = serde_json::json!({"title": "A", "layout": "y", "slides": ["s1", "s2"]});
        let disk = serde_json::json!({"title": "B", "layout": "x", "slides": ["s1"]});
        let merged = merge_fields(&base, &doc, &disk, &["slides"]);
        assert_eq!(
            merged,
            serde_json::json!({"title": "B", "layout": "y", "slides": ["s1", "s2"]})
        );
    }

    #[test]
    fn a_bad_element_names_where_it_is() {
        let doc = Doc::new();
        write(&mut doc.transact_mut(), &sample());
        {
            let mut txn = doc.transact_mut();
            let r = roots(&mut txn);
            r.elements.insert(&mut txn, "s-2/e-t", "{");
        }
        let err = snapshot(&doc).unwrap_err();
        assert!(err.0.starts_with("slide s-2, element e-t"), "{err}");
    }

    #[test]
    fn threads_merge_comment_by_comment_and_bad_ones_are_kept() {
        let t = |comments: &[&str]| -> Thread {
            let list: Vec<Value> = comments
                .iter()
                .map(|id| serde_json::json!({"id": id, "author":{"kind":"person","name":"Pat"},"body":"x","createdAt":"2026-12-21T10:00:00Z"}))
                .collect();
            serde_json::from_value(
                serde_json::json!({"id":"t-1","anchor":{"slide":"s-1"},"comments": list}),
            )
            .unwrap()
        };
        // The document added a reply (c-2) while the disk added c-3: both stay.
        let merged =
            merge_thread(Some(&t(&["c-1"])), Some(&t(&["c-1", "c-2"])), &t(&["c-1", "c-3"]));
        let ids: Vec<&str> = merged.comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["c-1", "c-3", "c-2"]);
        // A comment the disk removed is not brought back.
        let merged =
            merge_thread(Some(&t(&["c-1", "c-2"])), Some(&t(&["c-1", "c-2"])), &t(&["c-1"]));
        assert_eq!(merged.comments.len(), 1);

        let doc = Doc::new();
        let mut files = sample();
        files.stray_threads.insert("t-bad".into(), "{\"id\":\"t-bad\"}".into());
        write(&mut doc.transact_mut(), &files);
        let back = snapshot(&doc).unwrap();
        assert_eq!(
            back.stray_threads, files.stray_threads,
            "a bad thread neither blocks nor is lost"
        );
    }

    #[test]
    fn a_reply_and_a_resolve_at_the_same_moment_both_land() {
        use canvas_engine::yrs::updates::decoder::Decode;
        use canvas_engine::yrs::{StateVector, Update};
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "t-1", "anchor": {"slide": "s-1"},
            "comments": [{"id":"c-1","author":{"kind":"person","name":"Pat"},"body":"x","createdAt":"2026-12-21T10:00:00Z"}]
        }))
        .unwrap();
        let mut files = sample();
        files.threads.insert("t-1".into(), thread.clone());
        let (engine, page) = (Doc::new(), Doc::new());
        write(&mut engine.transact_mut(), &files);
        let sync = |from: &Doc, to: &Doc| {
            let update = from.transact().encode_state_as_update_v1(&StateVector::default());
            to.transact_mut().apply_update(Update::decode_v1(&update).unwrap()).unwrap();
        };
        sync(&engine, &page);
        // Claude replies in the engine while the person replies and resolves in the page.
        let mut claude = thread.clone();
        claude.comments.push(serde_json::from_value(serde_json::json!({"id":"c-2","author":{"kind":"claude","name":"Claude"},"body":"Done.","createdAt":"2026-12-21T10:01:00Z"})).unwrap());
        write_thread(&mut engine.transact_mut(), &claude);
        let mut person = thread.clone();
        person.status = deck_model::comments::Status::Resolved;
        person.comments.push(serde_json::from_value(serde_json::json!({"id":"c-3","author":{"kind":"person","name":"Pat"},"body":"Thanks","createdAt":"2026-12-21T10:01:30Z"})).unwrap());
        write_thread(&mut page.transact_mut(), &person);
        sync(&engine, &page);
        sync(&page, &engine);
        for doc in [&engine, &page] {
            let t = &snapshot(doc).unwrap().threads["t-1"];
            let ids: Vec<&str> = t.comments.iter().map(|c| c.id.as_str()).collect();
            assert_eq!(ids, ["c-1", "c-2", "c-3"]);
            assert_eq!(t.status, deck_model::comments::Status::Resolved);
        }
    }

    #[test]
    fn suggestions_live_in_the_document_and_follow_the_disk() {
        let doc = Doc::new();
        let mut files = sample();
        let mut after = files.slides["s-1"].clone();
        after.layout = "exhibit".into();
        let g: Suggestion = serde_json::from_value(serde_json::json!({
            "id":"g-1","author":{"kind":"claude","name":"Claude"},"createdAt":"2026-12-21T10:00:00Z",
            "reason":"Room for the chart","kind":"slide","slide":"s-1",
            "before": files.slides["s-1"], "after": after}))
        .unwrap();
        files.suggestions.insert("g-1".into(), g.clone());
        files.stray_suggestions.insert("g-bad".into(), "{\"id\":\"g-bad\"}".into());
        write(&mut doc.transact_mut(), &files);
        assert_eq!(snapshot(&doc).unwrap(), files);

        // Taken in the canvas, then the disk drops a suggestion too: the document follows.
        remove_suggestion(&mut doc.transact_mut(), "g-1");
        assert!(snapshot(&doc).unwrap().suggestions.is_empty());
        write_suggestion(&mut doc.transact_mut(), &g);
        let base = files.clone();
        let mut disk = files.clone();
        disk.suggestions.clear();
        merge(&mut doc.transact_mut(), &base, &disk);
        let back = snapshot(&doc).unwrap();
        assert!(back.suggestions.is_empty());
        assert_eq!(back.stray_suggestions.len(), 1);
    }

    #[test]
    fn a_document_without_suggestions_still_reads() {
        let doc = Doc::new();
        let files = sample();
        write(&mut doc.transact_mut(), &files);
        // A document from before suggestions: the same maps but that one.
        let old = Doc::new();
        {
            let mut txn = old.transact_mut();
            for name in ["deck", "slides", "elements", "notes", "threads", "comments"] {
                let from = doc.transact().get_map(name).unwrap();
                let to = txn.get_or_insert_map(name);
                let pairs: Vec<(String, String)> = {
                    let t = doc.transact();
                    from.keys(&t).map(|k| (k.to_string(), get_str(&from, &t, k).unwrap())).collect()
                };
                for (k, v) in pairs {
                    to.insert(&mut txn, k, v);
                }
            }
        }
        assert_eq!(snapshot(&old).unwrap(), files);
    }
}
