//! A deck folder on disk, read into and written from its live document.
//!
//! The folder is the source: `deck.json`, `slides/<id>.html`, `notes/<id>.md`, `comments.json` and
//! `suggestions.json`. A file is
//! rewritten only when its model value changes, so a slide written by hand, by Claude's Edit tool or
//! by a git pull keeps its bytes until someone actually edits it, and an edit to one slide leaves
//! every other slide file byte-identical.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use canvas_engine::Persist;
use canvas_engine::docs::{ORIGIN_DISK, write_atomic};
use canvas_engine::yrs::{Doc, Transact};
use deck_model::comments::{COMMENTS_VERSION, Thread};
use deck_model::suggestions::{SUGGESTIONS_VERSION, Suggestion};
use deck_model::web::file;
use deck_model::{
    Deck, FORMAT_VERSION, PackRef, Slide, is_plain_id, read_deck, read_slide, to_file,
};
use serde_json::Value;

use crate::live::{self, DeckFiles, ListMeta};
use crate::posted::Posted;

/// Reads and writes deck folders under the project root.
pub struct DeckStore {
    root: PathBuf,
    /// For each open deck, what the document and the folder last agreed on (the last load, save or
    /// merge). A save removes the files of slides gone since then, and a merge brings in only what
    /// changed on disk since then.
    base: Mutex<HashMap<String, DeckFiles>>,
    /// Held across a whole save or merge, so the two never interleave on one deck.
    busy: Mutex<()>,
    /// What a person asked Claude in the page.
    pub(crate) posted: Posted,
}

impl DeckStore {
    /// Why an open deck's `comments.json` could not be read, if it could not. `path` is the
    /// deck's project path.
    pub fn comments_problem(&self, path: &str) -> Option<String> {
        self.base(path).and_then(|b| b.comments.problem)
    }

    /// Why an open deck's `suggestions.json` could not be read, if it could not.
    pub fn suggestions_problem(&self, path: &str) -> Option<String> {
        self.base(path).and_then(|b| b.suggestions_meta.problem)
    }

    /// Whether the folder of an open deck holds everything its live document does. A list file that
    /// could not be read takes no new items, so what was written since is not on disk either.
    pub fn holds(&self, path: &str, doc: &Doc) -> anyhow::Result<bool> {
        let _busy = self.busy.lock().unwrap();
        let Some(base) = self.base(path) else { return Ok(false) };
        let of = |doc: &Doc| -> anyhow::Result<DeckFiles> {
            let mut files = on_disk(&live::snapshot(doc)?);
            files.comments = base.comments.clone();
            files.suggestions_meta = base.suggestions_meta.clone();
            Ok(files)
        };
        let files = of(doc)?;
        if files == base {
            return Ok(true);
        }
        // A live document can say the same as its files another way: comments that repeat an id in
        // the file get ids of their own. So the files are read as a document would hold them.
        let fresh = Doc::new();
        live::write(&mut fresh.transact_mut(), &base);
        Ok(files == of(&fresh)?)
    }

    pub fn new(root: PathBuf) -> Self {
        Self {
            posted: Posted::new(root.join(".deck-canvas")),
            root,
            base: Mutex::new(HashMap::new()),
            busy: Mutex::new(()),
        }
    }

    fn folder(&self, key: &str) -> PathBuf {
        self.root.join(key)
    }

    fn base(&self, key: &str) -> Option<DeckFiles> {
        self.base.lock().unwrap().get(key).cloned()
    }

    fn set_base(&self, key: &str, files: DeckFiles) {
        self.base.lock().unwrap().insert(key.to_string(), files);
    }
}

pub(crate) fn slide_path(folder: &Path, id: &str) -> PathBuf {
    folder.join("slides").join(format!("{id}.html"))
}

/// Where version 1 of the format kept a slide.
fn old_path(folder: &Path, id: &str) -> PathBuf {
    folder.join("slides").join(format!("{id}.json"))
}

/// The folder that holds the slides of a deck as they were before they were written as HTML.
pub(crate) const BEFORE: &str = "before-html";

/// Put the old file of a slide aside, once its new one is written. Nothing there is written over.
fn put_aside(folder: &Path, id: &str) -> std::io::Result<()> {
    let old = old_path(folder, id);
    if !old.exists() {
        return Ok(());
    }
    let aside = folder.join(BEFORE);
    std::fs::create_dir_all(&aside)?;
    let names = std::iter::once(format!("{id}.json"));
    let mut names = names.chain((2..).map(|n| format!("{id}-{n}.json")));
    let free = names.find(|name| !aside.join(name).exists()).expect("there is always a next one");
    std::fs::rename(old, aside.join(free))
}

/// Read a slide's file, whichever of the two it is.
fn read_slide_file(folder: &Path, id: &str) -> anyhow::Result<Slide> {
    let name = format!("slides/{id}.html");
    match std::fs::read(slide_path(folder, id)) {
        Ok(bytes) => {
            let read = file::read_file(id, &bytes);
            return Ok(read.map_err(|why| anyhow::anyhow!("{name} could not be read: {why}"))?.0);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => anyhow::bail!("{name} could not be read ({e})"),
    }
    let old = format!("slides/{id}.json");
    let bytes = std::fs::read(old_path(folder, id)).map_err(|e| {
        anyhow::anyhow!("deck.json lists slide `{id}`, but {name} is missing ({e})")
    })?;
    let slide = read_slide(&old, &bytes)?;
    if slide.id != *id {
        anyhow::bail!("{old} says its id is `{}`; it must be `{id}`", slide.id);
    }
    Ok(slide)
}

fn notes_path(folder: &Path, id: &str) -> PathBuf {
    folder.join("notes").join(format!("{id}.md"))
}

const COMMENTS: &str = "comments.json";
const SUGGESTIONS: &str = "suggestions.json";

/// What a list file holds: its items by id, the items this version cannot read (as JSON text), and
/// the rest of the file. A file that cannot be read gives no items and a problem, and is then never
/// written over; the deck still opens.
pub(crate) type List<T> = (BTreeMap<String, T>, BTreeMap<String, String>, ListMeta);

/// What `comments.json` holds.
pub(crate) type Comments = List<Thread>;

/// Read a list file: `name` in the folder, its items under `key`, written by `version` or older.
fn read_list<T: serde::de::DeserializeOwned>(
    folder: &Path,
    name: &str,
    key: &str,
    newest: u32,
    id_of: impl Fn(&T) -> &str,
) -> List<T> {
    let problem = |why: String| {
        (BTreeMap::new(), BTreeMap::new(), ListMeta { problem: Some(why), ..Default::default() })
    };
    let bytes = match std::fs::read(folder.join(name)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Default::default(),
        Err(e) => return problem(format!("{name} could not be read ({e})")),
    };
    let mut file: serde_json::Map<String, Value> = match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) => map,
        Ok(_) => return problem(format!("{name} is not a JSON object")),
        Err(e) => return problem(format!("{name} is not valid JSON ({e}); fix it by hand")),
    };
    let version = file.remove("version").map(|v| v.as_u64().and_then(|v| u32::try_from(v).ok()));
    let version = match version {
        None => None,
        Some(Some(v)) if v <= newest => Some(v),
        Some(_) => {
            return problem(format!(
                "{name} was written by a newer version of deck-canvas, so it is left as it is"
            ));
        }
    };
    let list = match file.remove(key) {
        None => Vec::new(),
        Some(Value::Array(list)) => list,
        Some(_) => return problem(format!("{name} has a `{key}` that is not a list")),
    };
    let (mut items, mut stray) = (BTreeMap::new(), BTreeMap::new());
    for (n, value) in list.into_iter().enumerate() {
        match serde_json::from_value::<T>(value.clone()) {
            Ok(t) if is_plain_id(id_of(&t)) && !items.contains_key(id_of(&t)) => {
                items.insert(id_of(&t).to_string(), t);
            }
            _ => {
                // A key no plain id can take, so a stray never shares a key with a real item.
                stray.insert(format!("stray:{n}"), value.to_string());
            }
        }
    }
    (items, stray, ListMeta { version, extra: file, problem: None })
}

pub(crate) fn read_comments(folder: &Path) -> Comments {
    let mut list: Comments =
        read_list(folder, COMMENTS, "threads", COMMENTS_VERSION, |t: &Thread| t.id.as_str());
    list.0.values_mut().for_each(Thread::repair_ids);
    list
}

pub(crate) fn read_suggestions(folder: &Path) -> List<Suggestion> {
    read_list(folder, SUGGESTIONS, "suggestions", SUGGESTIONS_VERSION, |s: &Suggestion| {
        s.id.as_str()
    })
}

/// A list file: the items in the order given, then the items this version could not read, with
/// the rest of the file as it was.
fn list_file<T: serde::Serialize>(
    items: Vec<&T>,
    strays: &BTreeMap<String, String>,
    meta: &ListMeta,
    key: &str,
    newest: u32,
) -> Value {
    let mut values: Vec<Value> =
        items.into_iter().map(|t| serde_json::to_value(t).expect("items serialize")).collect();
    values.extend(strays.values().filter_map(|t| serde_json::from_str(t).ok()));
    let mut out = serde_json::Map::new();
    out.insert("version".into(), Value::from(meta.version.unwrap_or(newest)));
    out.insert(key.into(), Value::Array(values));
    for (k, v) in &meta.extra {
        out.insert(k.clone(), v.clone());
    }
    Value::Object(out)
}

/// `comments.json` for these threads, oldest first (by first comment, then id).
fn comments_file(files: &DeckFiles) -> Value {
    let mut list: Vec<&Thread> = files.threads.values().collect();
    list.sort_by(|a, b| {
        let first =
            |t: &Thread| t.comments.first().map(|c| c.created_at.clone()).unwrap_or_default();
        first(a).cmp(&first(b)).then_with(|| a.id.cmp(&b.id))
    });
    list_file(list, &files.stray_threads, &files.comments, "threads", COMMENTS_VERSION)
}

/// `suggestions.json` for these suggestions, oldest first.
fn suggestions_file(files: &DeckFiles) -> Value {
    let mut list: Vec<&Suggestion> = files.suggestions.values().collect();
    list.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
    list_file(
        list,
        &files.stray_suggestions,
        &files.suggestions_meta,
        "suggestions",
        SUGGESTIONS_VERSION,
    )
}

/// Write a list file: left alone while it could not be read, removed when its last item goes,
/// otherwise written when its value changed.
fn write_list_file(
    path: &Path,
    file: Option<Value>,
    problem: bool,
    had_items: bool,
    written: &mut Vec<PathBuf>,
) -> anyhow::Result<()> {
    if problem {
        // Left as it is until someone fixes it by hand.
        return Ok(());
    }
    match file {
        None => {
            if had_items {
                let _ = std::fs::remove_file(path);
            }
        }
        Some(file) => {
            let mut bytes = serde_json::to_vec_pretty(&file)?;
            bytes.push(b'\n');
            if write_if_different(path, &bytes, &file, |b| serde_json::from_slice(b).ok())? {
                written.push(path.to_path_buf());
            }
        }
    }
    Ok(())
}

/// Read a deck folder from disk. Every slide in `deck.json`'s order must have its file.
pub fn read_folder(folder: &Path) -> anyhow::Result<DeckFiles> {
    let deck_file = folder.join("deck.json");
    let bytes = std::fs::read(&deck_file).map_err(|e| {
        anyhow::anyhow!("there is no deck at {} ({e}); create one with new_deck", folder.display())
    })?;
    let mut deck = read_deck("deck.json", &bytes)?;
    // The next save writes the slides of an older deck as they are kept now.
    deck.version = FORMAT_VERSION;
    let mut slides = BTreeMap::new();
    let mut notes = BTreeMap::new();
    for id in &deck.slides {
        if !is_plain_id(id) {
            anyhow::bail!("deck.json lists a slide id `{id}` that cannot name a file");
        }
        let slide = read_slide_file(folder, id)?;
        if let Some(e) = slide.elements.iter().find(|e| e.id.is_empty() || e.id.contains('/')) {
            anyhow::bail!(
                "slide `{id}` has an element id `{}`; element ids cannot be empty or hold `/`",
                e.id
            );
        }
        slides.insert(id.clone(), slide);
        match std::fs::read(notes_path(folder, id)) {
            Ok(bytes) => {
                let text = text_of(&bytes).ok_or_else(|| {
                    anyhow::anyhow!("notes/{id}.md is not UTF-8 text; save it as UTF-8")
                })?;
                notes.insert(id.clone(), text);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => anyhow::bail!("could not read notes/{id}.md: {e}"),
        }
    }
    let (threads, stray_threads, comments) = read_comments(folder);
    let (suggestions, stray_suggestions, suggestions_meta) = read_suggestions(folder);
    Ok(DeckFiles {
        deck,
        slides,
        notes,
        threads,
        stray_threads,
        comments,
        suggestions,
        stray_suggestions,
        suggestions_meta,
    })
}

/// The text of a file, with one kind of line end: Git on Windows may check it out with another.
pub(crate) fn text_of(bytes: &[u8]) -> Option<String> {
    Some(std::str::from_utf8(bytes).ok()?.replace("\r\n", "\n"))
}

/// Write `bytes` to `path` unless the file there already holds the same model value. Returns true
/// when it wrote.
fn write_if_different<T: PartialEq>(
    path: &Path,
    bytes: &[u8],
    value: &T,
    parse: impl Fn(&[u8]) -> Option<T>,
) -> std::io::Result<bool> {
    if let Ok(old) = std::fs::read(path)
        && (old == bytes || parse(&old).as_ref() == Some(value))
    {
        return Ok(false);
    }
    write_atomic(path, bytes)?;
    Ok(true)
}

/// Write a deck folder, changing only the files whose model value changed: the slides `deck.json`
/// lists, their notes, then `deck.json` itself, so a folder is never left listing a slide whose file
/// is missing. Slides and notes in `base` but gone now have their files removed. Returns the files
/// written.
pub fn write_folder(
    folder: &Path,
    files: &DeckFiles,
    base: Option<&DeckFiles>,
) -> anyhow::Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for id in &files.deck.slides {
        if !is_plain_id(id) {
            anyhow::bail!("the slide id `{id}` cannot name a file; use letters, digits, - and _");
        }
    }
    let files = &on_disk(files);
    // The slides whose text changed. One too large to be read again stops the save before anything is
    // written, unless it is as it is on disk, which one of the first format can be.
    let mut changed: BTreeMap<&str, Option<String>> = BTreeMap::new();
    for id in &files.deck.slides {
        let Some(slide) = files.slides.get(id) else { continue };
        // A slide that is as it was read or saved last needs no look at its file.
        if base.is_some_and(|b| b.slides.get(id) == Some(slide)) && slide_path(folder, id).exists()
        {
            continue;
        }
        let text = file::write(slide);
        let fits = text.len() <= file::MOST;
        if !fits && read_slide_file(folder, id).ok().as_ref() != Some(slide) {
            return Err(too_large(&format!("`{id}`")));
        }
        changed.insert(id, fits.then_some(text));
    }
    for id in &files.deck.slides {
        let Some(slide) = files.slides.get(id) else { continue };
        let path = slide_path(folder, id);
        let text = changed.get(id.as_str());
        if let Some(Some(text)) = text
            && write_if_different(&path, text.as_bytes(), slide, |b| {
                file::read_file(id, b).ok().map(|(slide, _)| slide)
            })?
        {
            written.push(path);
        }
        // One that stays in the first format keeps its file.
        if text != Some(&None) {
            put_aside(folder, id)?;
        }
        if let Some(text) = files.notes.get(id) {
            let path = notes_path(folder, id);
            if write_if_different(&path, text.as_bytes(), text, text_of)? {
                written.push(path);
            }
        }
    }
    let none = |f: &DeckFiles| f.threads.is_empty() && f.stray_threads.is_empty();
    write_list_file(
        &folder.join(COMMENTS),
        (!none(files)).then(|| comments_file(files)),
        files.comments.problem.is_some(),
        base.is_some_and(|b| !none(b) && b.comments.problem.is_none()),
        &mut written,
    )?;
    let none = |f: &DeckFiles| f.suggestions.is_empty() && f.stray_suggestions.is_empty();
    write_list_file(
        &folder.join(SUGGESTIONS),
        (!none(files)).then(|| suggestions_file(files)),
        files.suggestions_meta.problem.is_some(),
        base.is_some_and(|b| !none(b) && b.suggestions_meta.problem.is_none()),
        &mut written,
    )?;
    let path = folder.join("deck.json");
    if write_if_different(&path, &to_file(&files.deck), &files.deck, |b| {
        read_deck("deck.json", b).ok()
    })? {
        written.push(path);
    }
    if let Some(base) = base {
        for id in &base.deck.slides {
            if !files.deck.slides.contains(id) && is_plain_id(id) {
                let _ = std::fs::remove_file(slide_path(folder, id));
                let _ = std::fs::remove_file(old_path(folder, id));
                let _ = std::fs::remove_file(notes_path(folder, id));
            } else if base.notes.contains_key(id) && !files.notes.contains_key(id) {
                // Notes emptied in the canvas: remove the file rather than keep an empty one.
                let _ = std::fs::remove_file(notes_path(folder, id));
            }
        }
    }
    Ok(written)
}

/// Why slides cannot be saved. `ids` is their list, for a person to read.
fn too_large(ids: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "slide {ids} holds more than {} MB, which is more than a slide can; put the rows of a large chart in a CSV file",
        file::MOST >> 20
    )
}

/// The folder in a deck with slides that were too large to be saved as part of it.
pub(crate) const LARGE: &str = "too-large";

/// Put slides that became too large to save back as they are on disk, and leave out new ones, so that
/// the rest of the deck can be saved. Returns their ids and what their files would hold.
fn hold_back(files: &mut DeckFiles, base: Option<&DeckFiles>) -> Vec<(String, String)> {
    let before = |id: &String| base.and_then(|b| b.slides.get(id));
    let large: Vec<_> = (files.slides.iter())
        // One that the deck does not list is not written, so it stops nothing.
        .filter(|(id, slide)| files.deck.slides.contains(id) && before(id) != Some(*slide))
        .map(|(id, slide)| (id.clone(), file::write(slide)))
        .filter(|(_, text)| text.len() > file::MOST)
        .collect();
    for (id, _) in &large {
        match before(id) {
            Some(slide) => files.slides.insert(id.clone(), slide.clone()),
            None => files.slides.remove(id),
        };
    }
    large
}

/// What a save puts on disk: `deck.json` listing only slides the deck holds, those slides, and
/// their notes. A listed id with no slide (two pages raced on a delete) is left out rather than
/// blocking every save.
pub fn on_disk(files: &DeckFiles) -> DeckFiles {
    let mut deck = files.deck.clone();
    deck.slides.retain(|id| files.slides.contains_key(id));
    deck.skipped.retain(|id| deck.slides.contains(id));
    let slides =
        deck.slides.iter().filter_map(|id| Some((id.clone(), files.slides.get(id)?.clone())));
    let notes =
        deck.slides.iter().filter_map(|id| Some((id.clone(), files.notes.get(id)?.clone())));
    // Threads stay even when their slide is gone: nothing a person wrote is lost.
    DeckFiles {
        slides: slides.collect(),
        notes: notes.collect(),
        threads: files.threads.clone(),
        stray_threads: files.stray_threads.clone(),
        comments: files.comments.clone(),
        // Suggestions stay too: one for a slide that is gone shows as stale.
        suggestions: files.suggestions.clone(),
        stray_suggestions: files.stray_suggestions.clone(),
        suggestions_meta: files.suggestions_meta.clone(),
        deck,
    }
}

/// What the cover of a new deck has beside its title.
#[derive(Clone, Copy, PartialEq)]
pub enum Cover {
    /// Nothing: Claude writes the rest.
    Plain,
    /// A box for each other line the layout has room for, for a person to write in.
    WithHints,
}

/// Create a new deck folder with one cover slide. Refuses a folder that already holds a deck.
pub fn create_folder(
    folder: &Path,
    title: &str,
    pack: PackRef,
    slide_id: &str,
    cover: Cover,
) -> anyhow::Result<()> {
    if folder.join("deck.json").exists() {
        anyhow::bail!("{} already holds a deck; open it instead", folder.display());
    }
    let mut deck = Deck::new(title, &pack.name);
    deck.pack = pack;
    deck.slides.push(slide_id.to_string());
    let mut first: Slide = serde_json::from_value(serde_json::json!({
        "id": slide_id,
        "layout": "cover",
        "elements": [{ "id": "e-title", "zone": "title", "type": "text", "text": title }]
    }))?;
    if cover == Cover::WithHints {
        // The neutral pack, which a deck made on the page starts with, has this line.
        let line = serde_json::json!({ "id": "e-lede", "zone": "lede", "type": "placeholder", "text": "Subtitle" });
        first.elements.push(serde_json::from_value(line)?);
    }
    let files = DeckFiles {
        deck,
        slides: BTreeMap::from([(slide_id.to_string(), first)]),
        notes: BTreeMap::new(),
        threads: BTreeMap::new(),
        stray_threads: BTreeMap::new(),
        comments: Default::default(),
        suggestions: BTreeMap::new(),
        stray_suggestions: BTreeMap::new(),
        suggestions_meta: Default::default(),
    };
    std::fs::create_dir_all(folder)?;
    write_folder(folder, &files, None)?;
    Ok(())
}

impl Persist for DeckStore {
    fn load(&self, key: &str, doc: &Doc) -> anyhow::Result<()> {
        let files = read_folder(&self.folder(key))?;
        live::write(&mut doc.transact_mut_with(ORIGIN_DISK), &files);
        self.posted.saved(key, &files.threads, &files.threads);
        self.set_base(key, files);
        Ok(())
    }

    fn save(&self, key: &str, doc: &Doc) -> anyhow::Result<Vec<PathBuf>> {
        let _busy = self.busy.lock().unwrap();
        let mut files = live::snapshot(doc)?;
        // The rest of comments.json, and whether it could be read, come from the last read.
        let base = self.base(key);
        let large = hold_back(&mut files, base.as_ref());
        files.comments = base.as_ref().map(|b| b.comments.clone()).unwrap_or_default();
        files.suggestions_meta =
            base.as_ref().map(|b| b.suggestions_meta.clone()).unwrap_or_default();
        // A list file that cannot be read was not written, so what it last held stays the base:
        // once it is fixed, what was settled since is not taken for something the fix added.
        let mut now = on_disk(&files);
        let before = base.as_ref().map(|b| b.threads.clone()).unwrap_or_default();
        if let Some(b) = base {
            if now.comments.problem.is_some() {
                (now.threads, now.stray_threads) = (b.threads, b.stray_threads);
            }
            if now.suggestions_meta.problem.is_some() {
                (now.suggestions, now.stray_suggestions) = (b.suggestions, b.stray_suggestions);
            }
        }
        // Kept beside the deck first: the save can take what was moved to them off other slides.
        for (id, text) in &large {
            let aside = self.folder(key).join(LARGE);
            std::fs::create_dir_all(&aside)?;
            let notes = files.notes.get(id).map(|notes| (format!("{id}.md"), notes));
            for (name, text) in [(format!("{id}.html"), text)].into_iter().chain(notes) {
                let path = aside.join(name);
                if std::fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
                    write_atomic(&path, text.as_bytes())?;
                }
            }
        }
        // Requests that this save writes came from the page: one from a file is in the base already.
        // Noted first, since a write that stops halfway can leave them in a file.
        self.posted.saved(key, &before, &now.threads);
        let written = write_folder(&self.folder(key), &files, self.base(key).as_ref())?;
        self.set_base(key, now);
        if !large.is_empty() {
            let ids: Vec<_> = large.iter().map(|(id, _)| format!("`{id}`")).collect();
            return Err(too_large(&ids.join(", ")).context(format!(
                "the rest of the deck is saved, and what did not fit is in `{LARGE}/`"
            )));
        }
        Ok(written)
    }

    fn watch_paths(&self, key: &str) -> Vec<PathBuf> {
        vec![self.folder(key)]
    }

    fn merge_from_disk(&self, key: &str, doc: &Doc, _changed: &[PathBuf]) -> anyhow::Result<()> {
        // Three-way: only what changed on disk since the last load, save or merge is written into
        // the document, so edits a page made since then and not yet saved are kept. A folder
        // caught halfway through a git checkout fails to read and is merged on the next change.
        let _busy = self.busy.lock().unwrap();
        let disk = read_folder(&self.folder(key))?;
        let base = self.base(key).unwrap_or_else(|| disk.clone());
        live::merge(&mut doc.transact_mut_with(ORIGIN_DISK), &base, &disk);
        // While a list file does not read, the last good read stays the base for its items, so
        // the merge after it is fixed sees what the fix removed.
        let mut next = disk.clone();
        if disk.comments.problem.is_some() {
            next.threads = base.threads.clone();
            next.stray_threads = base.stray_threads.clone();
        }
        if disk.suggestions_meta.problem.is_some() {
            next.suggestions = base.suggestions.clone();
            next.stray_suggestions = base.stray_suggestions.clone();
        }
        let fixed = |was: &ListMeta, now: &ListMeta| was.problem.is_some() && now.problem.is_none();
        let fixed = fixed(&base.comments, &disk.comments)
            || fixed(&base.suggestions_meta, &disk.suggestions_meta);
        self.posted.saved(key, &next.threads, &next.threads);
        self.set_base(key, next);
        drop(_busy);
        if fixed {
            // Write what changed in the document while the file could not take it.
            self.save(key, doc)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn neutral() -> PackRef {
        PackRef { name: "neutral".into(), version: None }
    }

    fn deck_with_two_slides(dir: &Path) -> PathBuf {
        let folder = dir.join("q1.deck");
        create_folder(&folder, "Q1 review", neutral(), "s-1", Cover::Plain).unwrap();
        let mut files = read_folder(&folder).unwrap();
        let mut second = files.slides["s-1"].clone();
        second.id = "s-2".into();
        files.slides.insert("s-2".into(), second);
        files.deck.slides.push("s-2".into());
        write_folder(&folder, &files, None).unwrap();
        folder
    }

    #[test]
    fn a_slide_too_large_to_read_again_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let before = std::fs::read(slide_path(&folder, "s-2")).unwrap();
        let mut files = read_folder(&folder).unwrap();
        let slide = files.slides.get_mut("s-2").unwrap();
        slide.elements[0].body = deck_model::Body::Text { text: "word ".repeat(file::MOST / 4) };
        let refused = write_folder(&folder, &files, None).unwrap_err().to_string();
        assert!(refused.contains("`s-2`") && refused.contains("CSV"), "{refused}");
        assert_eq!(std::fs::read(slide_path(&folder, "s-2")).unwrap(), before);
        read_folder(&folder).unwrap();
        // One of the first format that is too large stays as it is, and holds up no other slide.
        let slide = &files.slides["s-2"];
        std::fs::remove_file(slide_path(&folder, "s-2")).unwrap();
        std::fs::write(old_path(&folder, "s-2"), serde_json::to_vec(slide).unwrap()).unwrap();
        let mut files = read_folder(&folder).unwrap();
        let other = files.slides.get_mut("s-1").unwrap();
        other.elements[0].body = deck_model::Body::Text { text: "Changed".into() };
        write_folder(&folder, &files, None).unwrap();
        assert!(old_path(&folder, "s-2").exists() && !slide_path(&folder, "s-2").exists());
        assert_eq!(read_folder(&folder).unwrap().slides, files.slides);
        // Its notes are saved too.
        files.notes.insert("s-2".into(), "Say this".into());
        write_folder(&folder, &files, None).unwrap();
        assert_eq!(read_folder(&folder).unwrap().notes["s-2"], "Say this");
        // One that cannot be saved stops the save before anything is written.
        let mut third = files.slides["s-2"].clone();
        third.id = "s-3".into();
        files.slides.insert("s-3".into(), third);
        files.deck.slides = ["s-2", "s-3", "s-1"].map(String::from).into();
        files.deck.title = "New title".into();
        assert!(write_folder(&folder, &files, None).unwrap_err().to_string().contains("`s-3`"));
        let back = read_folder(&folder).unwrap();
        assert_eq!((back.deck.title.as_str(), back.deck.slides.len()), ("Q1 review", 2));
    }

    #[test]
    fn comments_round_trip_and_go_when_the_last_thread_does() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let mut files = read_folder(&folder).unwrap();
        assert!(files.threads.is_empty());
        let thread: Thread = serde_json::from_value(serde_json::json!({"id":"t-1","anchor":{"slide":"gone"},
            "comments":[{"id":"c","author":{"kind":"person","name":"Pat"},"body":"x","createdAt":"2026-12-21T10:00:00Z"}]}))
        .unwrap();
        files.threads.insert("t-1".into(), thread);
        let written = write_folder(&folder, &files, None).unwrap();
        assert_eq!(written, [folder.join(COMMENTS)]);
        let back = read_folder(&folder).unwrap();
        assert_eq!(back.threads, files.threads, "a thread on a deleted slide is kept");
        assert_eq!(on_disk(&back).threads.len(), 1);
        let base = back.clone();
        files.threads.clear();
        write_folder(&folder, &files, Some(&base)).unwrap();
        assert!(!folder.join(COMMENTS).exists());
        // Threads this version cannot read and the rest of the file survive a save.
        let odd = r#"{"version":1,"threads":[{"id":"a/b"},{"id":"t-1","anchor":{"slide":"s-1"},"comments":[]}],"later":{"x":1}}"#;
        std::fs::write(folder.join(COMMENTS), odd).unwrap();
        let mut back = read_folder(&folder).unwrap();
        assert_eq!((back.threads.len(), back.stray_threads.len()), (1, 1));
        back.threads.get_mut("t-1").unwrap().status = deck_model::comments::Status::Resolved;
        write_folder(&folder, &back, None).unwrap();
        let saved: Value =
            serde_json::from_slice(&std::fs::read(folder.join(COMMENTS)).unwrap()).unwrap();
        assert_eq!(saved["later"], serde_json::json!({"x":1}));
        assert_eq!(saved["threads"][1], serde_json::json!({"id":"a/b"}));
        assert_eq!(saved["threads"][0]["status"], "resolved");

        // Comments that repeat an id all stay.
        let c = |id: &str, body: &str| serde_json::json!({"id":id,"author":{"kind":"person","name":"Pat"},"body":body,"createdAt":"2026-12-21T10:00:00Z"});
        let twice = serde_json::json!({"threads":[{"id":"t-1","anchor":{"slide":"s-1"},
            "comments":[c("c","One"), c("c-2","Two"), c("c","Three")]}]});
        std::fs::write(folder.join(COMMENTS), twice.to_string()).unwrap();
        let doc = Doc::new();
        live::write(&mut doc.transact_mut(), &read_folder(&folder).unwrap());
        let kept = live::snapshot(&doc).unwrap().threads.remove("t-1").unwrap().comments;
        let kept: Vec<_> = kept.iter().map(|c| (c.id.as_str(), c.body.as_str())).collect();
        assert_eq!(kept, [("c", "One"), ("c-2", "Two"), ("c-3", "Three")]);

        // A file that does not read, or comes from a newer version, opens the deck with no threads
        // and is never written over.
        for text in ["{ <<<<<<< broken", r#"{"version":9,"threads":[]}"#] {
            std::fs::write(folder.join(COMMENTS), text).unwrap();
            let mut files = read_folder(&folder).unwrap();
            assert!(files.comments.problem.is_some(), "{text}");
            files.threads.insert("t-2".into(), back.threads["t-1"].clone());
            write_folder(&folder, &files, None).unwrap();
            assert_eq!(std::fs::read_to_string(folder.join(COMMENTS)).unwrap(), text);
        }
    }

    #[test]
    fn suggestions_round_trip_beside_the_slides() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let mut files = read_folder(&folder).unwrap();
        let mut after = files.slides["s-1"].clone();
        after.layout = "title-only".into();
        let s: Suggestion = serde_json::from_value(serde_json::json!({
            "id":"g-1","author":{"kind":"claude","name":"Claude"},"createdAt":"2026-12-21T10:00:00Z",
            "reason":"A quieter layout","kind":"slide","slide":"s-1",
            "before": files.slides["s-1"], "after": after}))
        .unwrap();
        files.suggestions.insert("g-1".into(), s);
        let written = write_folder(&folder, &files, None).unwrap();
        assert_eq!(written, [folder.join(SUGGESTIONS)]);
        let back = read_folder(&folder).unwrap();
        assert_eq!(back.suggestions, files.suggestions);
        let base = back.clone();
        files.suggestions.clear();
        write_folder(&folder, &files, Some(&base)).unwrap();
        assert!(!folder.join(SUGGESTIONS).exists());
        std::fs::write(folder.join(SUGGESTIONS), "{ broken").unwrap();
        let mut files = read_folder(&folder).unwrap();
        assert!(files.suggestions_meta.problem.is_some());
        files.suggestions = base.suggestions.clone();
        write_folder(&folder, &files, None).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join(SUGGESTIONS)).unwrap(), "{ broken");
    }

    #[test]
    fn a_fix_to_a_broken_list_file_merges_against_the_last_good_read() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let mut files = read_folder(&folder).unwrap();
        let g = |id: &str| -> Suggestion {
            serde_json::from_value(serde_json::json!({
                "id": id,"author":{"kind":"claude","name":"Claude"},"createdAt":"2026-12-21T10:00:00Z",
                "reason":"Order","kind":"order","before":["s-1","s-2"],"after":["s-2","s-1"]}))
            .unwrap()
        };
        files.suggestions.insert("g-1".into(), g("g-1"));
        files.suggestions.insert("g-2".into(), g("g-2"));
        write_folder(&folder, &files, None).unwrap();
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        std::fs::write(folder.join(SUGGESTIONS), "{ broken").unwrap();
        store.merge_from_disk("q1.deck", &doc, &[]).unwrap();
        assert!(store.suggestions_problem("q1.deck").is_some());
        assert_eq!(live::snapshot(&doc).unwrap().suggestions.len(), 2, "kept while broken");
        // The fix keeps only g-2: the document drops g-1, and a save does not bring it back.
        files.suggestions.remove("g-1");
        std::fs::remove_file(folder.join(SUGGESTIONS)).unwrap();
        write_folder(&folder, &files, None).unwrap();
        store.merge_from_disk("q1.deck", &doc, &[]).unwrap();
        let now = live::snapshot(&doc).unwrap();
        assert_eq!(now.suggestions.keys().collect::<Vec<_>>(), ["g-2"]);
        store.save("q1.deck", &doc).unwrap();
        assert_eq!(read_folder(&folder).unwrap().suggestions.len(), 1);
    }

    #[test]
    fn a_suggestion_settled_while_the_list_file_is_broken_stays_settled() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let mut files = read_folder(&folder).unwrap();
        for id in ["g-1", "g-2"] {
            let s = serde_json::from_value(serde_json::json!({
                "id": id,"author":{"kind":"claude","name":"Claude"},"createdAt":"2026-12-21T10:00:00Z",
                "reason":"Order","kind":"order","before":["s-1","s-2"],"after":["s-2","s-1"]}))
            .unwrap();
            files.suggestions.insert(id.into(), s);
        }
        write_folder(&folder, &files, None).unwrap();
        let good = std::fs::read(folder.join(SUGGESTIONS)).unwrap();
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        std::fs::write(folder.join(SUGGESTIONS), "{ broken").unwrap();
        store.merge_from_disk("q1.deck", &doc, &[]).unwrap();

        live::remove_suggestion(&mut doc.transact_mut(), "g-1");
        store.save("q1.deck", &doc).unwrap();
        // The file comes back as it was: the settled suggestion does not.
        std::fs::write(folder.join(SUGGESTIONS), good).unwrap();
        store.merge_from_disk("q1.deck", &doc, &[]).unwrap();
        let left = |files: DeckFiles| files.suggestions.into_keys().collect::<Vec<_>>();
        assert_eq!(left(live::snapshot(&doc).unwrap()), ["g-2"]);
        assert_eq!(left(read_folder(&folder).unwrap()), ["g-2"], "and the file agrees");
    }

    #[test]
    fn the_rest_of_a_deck_is_saved_while_a_slide_is_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        let start = read_folder(&folder).unwrap();
        let mut now = start.clone();
        let mut large = start.slides["s-1"].clone();
        let mut long = large.elements[0].clone();
        long.id = "e-long".into();
        long.body = deck_model::Body::Text { text: "word ".repeat(300_000) };
        large.elements.push(long);
        now.slides.insert("s-1".into(), large.clone());
        large.id = "s-3".into();
        now.slides.insert("s-3".into(), large);
        now.deck.slides.push("s-3".into());
        now.deck.title = "New title".into();
        now.notes.insert("s-2".into(), "Say this".into());
        now.notes.insert("s-3".into(), "And this".into());
        live::merge(&mut doc.transact_mut(), &start, &now);

        for _ in 0..2 {
            let told = format!("{:#}", store.save("q1.deck", &doc).unwrap_err());
            assert!(told.contains("`s-1`, `s-3`") && told.contains("the rest"), "{told}");
            let disk = read_folder(&folder).unwrap();
            assert_eq!((disk.deck.title.as_str(), disk.deck.slides.len()), ("New title", 2));
            assert_eq!((&disk.slides, disk.notes["s-2"].as_str()), (&start.slides, "Say this"));
            let aside = std::fs::read_to_string(folder.join(LARGE).join("s-3.html")).unwrap();
            assert_eq!(aside, file::write(&now.slides["s-3"]));
            let aside = std::fs::read_to_string(folder.join(LARGE).join("s-3.md")).unwrap();
            assert_eq!(aside, "And this");
            // Reading back what was written takes nothing from the open deck.
            store.merge_from_disk("q1.deck", &doc, &[]).unwrap();
            assert_eq!(live::snapshot(&doc).unwrap().slides, now.slides);
            assert_eq!(live::snapshot(&doc).unwrap().deck.slides, now.deck.slides);
            assert!(!store.holds("q1.deck", &doc).unwrap());
        }
        // One that the deck does not list any more stops nothing.
        let mut without = now.clone();
        without.deck.slides = vec!["s-2".into()];
        assert_eq!(hold_back(&mut without, Some(&start)), []);
        // Once they fit, all of it is saved.
        for id in ["s-1", "s-3"] {
            now.slides.get_mut(id).unwrap().elements.pop();
        }
        let had = live::snapshot(&doc).unwrap();
        live::merge(&mut doc.transact_mut(), &had, &now);
        store.save("q1.deck", &doc).unwrap();
        assert_eq!(read_folder(&folder).unwrap().slides, now.slides);
    }

    #[test]
    fn what_is_not_on_disk_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        assert!(store.holds("q1.deck", &doc).unwrap());
        live::write_notes(&mut doc.transact_mut(), "s-1", "Say why.\n");
        assert!(!store.holds("q1.deck", &doc).unwrap());
        store.save("q1.deck", &doc).unwrap();
        assert!(store.holds("q1.deck", &doc).unwrap());

        // A comment has nowhere to go while its file cannot be read.
        std::fs::write(folder.join(COMMENTS), "<<<<<<< ours").unwrap();
        store.merge_from_disk("q1.deck", &doc, &[]).unwrap();
        assert!(store.holds("q1.deck", &doc).unwrap());
        let c = serde_json::json!({"id":"c","author":{"kind":"person","name":"Pat"},"body":"x",
            "createdAt":"2026-12-21T10:00:00Z"});
        let thread = |comments: Value| -> Thread {
            serde_json::from_value(serde_json::json!({"id":"t-1","anchor":{"slide":"s-1"},
                "comments":comments}))
            .unwrap()
        };
        live::write_thread(&mut doc.transact_mut(), &thread(serde_json::json!([c])));
        store.save("q1.deck", &doc).unwrap();
        assert!(!store.holds("q1.deck", &doc).unwrap());
        std::fs::remove_file(folder.join(COMMENTS)).unwrap();
        store.merge_from_disk("q1.deck", &doc, &[]).unwrap();
        assert!(store.holds("q1.deck", &doc).unwrap());

        // Two comments with one id in the file: the document tells them apart, and nothing waits.
        let twice = serde_json::json!({ "threads": [thread(serde_json::json!([c, c]))] });
        std::fs::write(folder.join(COMMENTS), twice.to_string()).unwrap();
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        assert!(store.holds("q1.deck", &doc).unwrap());
    }

    #[test]
    fn a_new_deck_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let files = read_folder(&folder).unwrap();
        assert_eq!(files.deck.title, "Q1 review");
        assert_eq!(files.slides["s-1"].title(), Some("Q1 review"));
        assert!(create_folder(&folder, "Again", neutral(), "s-9", Cover::Plain).is_err());
    }

    #[test]
    fn editing_one_slide_leaves_the_others_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        // A hand-written file with its own formatting.
        let hand = "<section  data-layout=cover>\n<h1 id='e-title' data-zone=title>Q1 review</h1>\n</section>";
        std::fs::write(folder.join("slides/s-2.html"), hand).unwrap();
        let deck_bytes = std::fs::read(folder.join("deck.json")).unwrap();

        let mut files = read_folder(&folder).unwrap();
        files.slides.get_mut("s-1").unwrap().layout = "title-only".into();
        let written = write_folder(&folder, &files, None).unwrap();
        assert_eq!(written, [folder.join("slides/s-1.html")]);
        assert_eq!(std::fs::read_to_string(folder.join("slides/s-2.html")).unwrap(), hand);
        assert_eq!(std::fs::read(folder.join("deck.json")).unwrap(), deck_bytes);
    }

    /// Copy a folder with what is in it.
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let to = to.join(entry.file_name());
            match entry.file_type().unwrap().is_dir() {
                true => copy(&entry.path(), &to),
                false => drop(std::fs::copy(entry.path(), to).unwrap()),
            }
        }
    }

    #[test]
    fn an_older_deck_keeps_everything_when_its_slides_become_html() {
        let old = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/older");
        for deck in ["charts", "made", "readme", "sample", "shapes"] {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("old.deck");
            copy(&old.join(format!("{deck}.deck")), &folder);
            let mut was = BTreeMap::new();
            for entry in std::fs::read_dir(folder.join("slides")).unwrap().flatten() {
                was.insert(entry.file_name(), std::fs::read(entry.path()).unwrap());
            }
            let deck_was = std::fs::read(folder.join("deck.json")).unwrap();
            let store = DeckStore::new(dir.path().to_path_buf());
            let doc = Doc::new();
            store.load("old.deck", &doc).unwrap();
            assert!(store.holds("old.deck", &doc).unwrap(), "opening it asks for no save");
            assert_eq!(std::fs::read(folder.join("deck.json")).unwrap(), deck_was);
            let before = live::snapshot(&doc).unwrap();
            // The first save after a change writes every slide the new way and keeps the old files.
            let first = before.deck.slides[0].clone();
            live::write_notes(&mut doc.transact_mut(), &first, "Hello.\n");
            store.save("old.deck", &doc).unwrap();
            let mut after = read_folder(&folder).unwrap();
            assert_eq!(after.notes.remove(&first).as_deref(), Some("Hello.\n"));
            let kept = DeckFiles { notes: after.notes.clone(), ..before.clone() };
            for (id, slide) in &kept.slides {
                assert_eq!(&after.slides[id], slide, "{deck}/{id}");
            }
            assert_eq!(after, kept, "{deck}");
            for (name, bytes) in was {
                assert!(!folder.join("slides").join(&name).exists());
                assert_eq!(std::fs::read(folder.join(BEFORE).join(&name)).unwrap(), bytes);
            }
            assert_eq!(store.save("old.deck", &doc).unwrap(), [] as [PathBuf; 0]);
        }
    }

    #[test]
    fn a_file_put_aside_takes_no_other_s_place() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let files = read_folder(&folder).unwrap();
        for text in ["one", "two", "three"] {
            std::fs::write(folder.join("slides/s-1.json"), text).unwrap();
            write_folder(&folder, &files, None).unwrap();
        }
        let aside = |name: &str| std::fs::read_to_string(folder.join(BEFORE).join(name)).unwrap();
        assert_eq!(
            [aside("s-1.json"), aside("s-1-2.json"), aside("s-1-3.json")],
            ["one", "two", "three"]
        );
        assert_eq!(read_folder(&folder).unwrap(), files);
    }

    #[test]
    fn the_document_round_trips_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        live::write_notes(&mut doc.transact_mut(), "s-2", "Open with the number.\n");
        let written = store.save("q1.deck", &doc).unwrap();
        assert_eq!(written, [folder.join("notes/s-2.md")]);
        assert_eq!(read_folder(&folder).unwrap(), live::snapshot(&doc).unwrap());
    }

    #[test]
    fn a_slide_removed_in_the_document_loses_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        std::fs::create_dir_all(folder.join("notes")).unwrap();
        std::fs::write(folder.join("notes/s-2.md"), "x").unwrap();
        // A stray file nobody opened stays.
        std::fs::write(folder.join("slides/s-stray.json"), "{}").unwrap();
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        {
            let mut txn = doc.transact_mut();
            let mut deck = live::read_deck(&txn).unwrap();
            deck.slides.retain(|s| s != "s-2");
            live::write_deck(&mut txn, &deck);
            live::remove_slide(&mut txn, "s-2");
        }
        store.save("q1.deck", &doc).unwrap();
        assert!(!folder.join("slides/s-2.html").exists());
        assert!(!folder.join("notes/s-2.md").exists());
        assert!(folder.join("slides/s-stray.json").exists());
        assert_eq!(read_folder(&folder).unwrap().deck.slides, ["s-1"]);
    }

    #[test]
    fn disk_edits_merge_into_the_document() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        let path = folder.join("slides/s-2.html");
        let text = std::fs::read_to_string(&path).unwrap().replace("Q1 review", "Edited on disk");
        std::fs::write(&path, text).unwrap();
        store.merge_from_disk("q1.deck", &doc, &[path]).unwrap();
        let files = live::snapshot(&doc).unwrap();
        assert_eq!(files.slides["s-2"].title(), Some("Edited on disk"));
        assert_eq!(files.slides["s-1"].title(), Some("Q1 review"));
    }

    #[test]
    fn a_disk_edit_keeps_unsaved_canvas_edits() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        // The canvas adds a slide and retitles s-1, not saved yet.
        {
            let mut txn = doc.transact_mut();
            let mut deck = live::read_deck(&txn).unwrap();
            let mut files = live::read(&txn).unwrap();
            let mut third = files.slides["s-1"].clone();
            third.id = "s-3".into();
            deck.slides.push("s-3".into());
            live::write_deck(&mut txn, &deck);
            live::write_one_slide(&mut txn, &third);
            let s1 = files.slides.get_mut("s-1").unwrap();
            s1.element_mut("e-title").unwrap().body =
                deck_model::Body::Text { text: "Canvas title".into() };
            live::write_one_slide(&mut txn, s1);
        }
        // Meanwhile a git pull changes s-2 on disk.
        let path = folder.join("slides/s-2.html");
        let text = std::fs::read_to_string(&path).unwrap().replace("Q1 review", "Pulled");
        std::fs::write(&path, text).unwrap();
        store.merge_from_disk("q1.deck", &doc, &[path]).unwrap();
        let files = live::snapshot(&doc).unwrap();
        assert_eq!(files.deck.slides, ["s-1", "s-2", "s-3"]);
        assert_eq!(files.slides["s-1"].title(), Some("Canvas title"));
        assert_eq!(files.slides["s-2"].title(), Some("Pulled"));
    }

    #[test]
    fn a_deck_json_pull_keeps_a_slide_the_canvas_added() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let store = DeckStore::new(dir.path().to_path_buf());
        let doc = Doc::new();
        store.load("q1.deck", &doc).unwrap();
        {
            let mut txn = doc.transact_mut();
            let mut deck = live::read_deck(&txn).unwrap();
            let mut third = live::read_slide(&txn, "s-1").unwrap().unwrap();
            third.id = "s-3".into();
            deck.slides.push("s-3".into());
            live::write_deck(&mut txn, &deck);
            live::write_one_slide(&mut txn, &third);
        }
        let path = folder.join("deck.json");
        let text = std::fs::read_to_string(&path).unwrap().replace("Q1 review", "Q1 review, final");
        std::fs::write(&path, text).unwrap();
        store.merge_from_disk("q1.deck", &doc, &[path]).unwrap();
        let files = live::snapshot(&doc).unwrap();
        assert_eq!(files.deck.title, "Q1 review, final");
        assert_eq!(files.deck.slides, ["s-1", "s-2", "s-3"]);
    }

    #[test]
    fn a_listed_slide_with_no_content_does_not_block_saves() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        let mut files = read_folder(&folder).unwrap();
        files.deck.slides.push("s-gone".into());
        files.slides.get_mut("s-1").unwrap().layout = "title-only".into();
        write_folder(&folder, &files, None).unwrap();
        assert_eq!(read_folder(&folder).unwrap().deck.slides, ["s-1", "s-2"]);
    }

    #[test]
    fn notes_read_the_same_with_the_line_ends_of_windows() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        std::fs::create_dir_all(folder.join("notes")).unwrap();
        std::fs::write(folder.join("notes/s-1.md"), "Say why.\r\n\r\nThen how.\r\n").unwrap();
        let files = read_folder(&folder).unwrap();
        assert_eq!(files.notes["s-1"], "Say why.\n\nThen how.\n");
        assert_eq!(write_folder(&folder, &files, None).unwrap(), [] as [PathBuf; 0]);
    }

    #[test]
    fn unreadable_notes_stop_the_read_instead_of_being_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        std::fs::create_dir_all(folder.join("notes")).unwrap();
        std::fs::write(folder.join("notes/s-1.md"), [0xff, 0xfe, 0x41]).unwrap();
        let err = read_folder(&folder).unwrap_err().to_string();
        assert!(err.contains("not UTF-8"), "{err}");
        assert!(folder.join("notes/s-1.md").exists());
    }

    #[test]
    fn a_failed_slide_write_leaves_no_deck_json() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("x.deck");
        std::fs::create_dir_all(folder.join("slides/s-1.html")).unwrap(); // a folder in the way
        assert!(create_folder(&folder, "X", neutral(), "s-1", Cover::Plain).is_err());
        assert!(!folder.join("deck.json").exists());
    }

    #[test]
    fn missing_and_mismatched_slide_files_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let folder = deck_with_two_slides(dir.path());
        std::fs::remove_file(folder.join("slides/s-2.html")).unwrap();
        let err = read_folder(&folder).unwrap_err().to_string();
        assert!(err.contains("slides/s-2.html is missing"), "{err}");
        assert!(
            read_folder(&dir.path().join("none.deck"))
                .unwrap_err()
                .to_string()
                .contains("new_deck")
        );
    }
}
