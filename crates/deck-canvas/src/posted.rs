//! The requests that a person left for Claude in this engine's own page, kept in a small file that
//! the listening hook reads to wake Claude. A comment that came any other way, such as with a git
//! pull, may be anyone's words, so it is not here and waits for the person's next prompt.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use canvas_engine::docs::write_atomic;
use deck_model::comments::{Comment, Thread};
use serde::{Deserialize, Serialize};

use crate::converse::request_key;
use crate::process::Process;

/// The file, named after the Claude process that the engine serves.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PostedFile {
    /// The engine's process. The file means nothing once that has stopped.
    pub pid: u32,
    pub requests: Vec<PostedRequest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedRequest {
    pub path: String,
    pub thread: String,
    /// The slide it is on, by id.
    pub slide: String,
    /// See [`request_key`].
    pub key: String,
}

/// Where the engine that serves the Claude process `claude` keeps its file.
pub fn posted_file(state_dir: &Path, claude: &Process) -> PathBuf {
    state_dir.join(format!("posted/{claude}.json"))
}

#[derive(Default)]
pub struct Posted {
    state_dir: Option<PathBuf>,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// By deck and thread, what waits.
    threads: BTreeMap<(String, String), PostedRequest>,
    /// The keys of the requests from the page that a tool has given to Claude.
    given: HashSet<String>,
    /// The keys of the requests that await_requests has handed out, wherever they came from.
    handed: HashSet<String>,
    /// The decks that Claude waits on in await_requests now, or None for all of them.
    waits: Vec<Option<String>>,
    /// The decks that were deleted on the page. What waits in them is told of once they are back.
    gone: HashSet<String>,
    /// What the file holds, once there is one.
    written: Option<PostedFile>,
}

impl Posted {
    pub fn new(state_dir: PathBuf) -> Self {
        Self { state_dir: Some(state_dir), now: Default::default() }
    }

    /// The threads of a deck went from `before` to `after` in its files, by a save of what the
    /// page did. With nothing new, what no longer waits is dropped. A thread is a request from the
    /// page when its last words were written or sent to Claude there, or it was opened again there:
    /// deleting a comment can leave someone else's as the last.
    pub fn saved(
        &self,
        path: &str,
        before: &BTreeMap<String, Thread>,
        after: &BTreeMap<String, Thread>,
    ) {
        let mut now = self.now.lock().unwrap();
        now.gone.remove(path);
        now.threads.retain(|(p, id), _| p != path || after.contains_key(id));
        for (id, thread) in after {
            let at = (path.to_string(), id.clone());
            let key = request_key(path, thread);
            let known = now.threads.get(&at).is_some_and(|r| r.key == key);
            let same = before.get(id).is_some_and(|was| {
                let said = |c: &Comment| (c.id.clone(), c.body.clone(), c.to_claude);
                was.status == thread.status
                    && thread
                        .last_word()
                        .is_none_or(|l| was.comments.iter().any(|c| said(c) == said(l)))
            });
            if !thread.needs_claude() {
                // Opened again, it is a request again.
                now.given.remove(&key);
                now.handed.remove(&key);
            }
            if thread.needs_claude() && (known || !same) {
                let slide = thread.anchor.slide.clone();
                now.threads.insert(
                    at,
                    PostedRequest { path: path.into(), thread: id.clone(), slide, key },
                );
            } else {
                now.threads.remove(&at);
            }
        }
        self.write(&mut now);
    }

    /// A deck was deleted or brought back on the page: `there` says whether one is in the project.
    pub(crate) fn look_again(&self, there: impl Fn(&str) -> bool) {
        let mut now = self.now.lock().unwrap();
        let decks: HashSet<_> = now.threads.keys().map(|(path, _)| path.clone()).collect();
        now.gone = decks.into_iter().filter(|path| !there(path)).collect();
        self.write(&mut now);
    }

    /// A tool gives these requests to Claude. Returns the ones that came from the page, as far as is
    /// known: one not saved yet is not among them, and wakes Claude once it is.
    pub(crate) fn give(&self, keys: &[String]) -> HashSet<String> {
        let mut now = self.now.lock().unwrap();
        let here = now.threads.values().map(|r| &r.key).filter(|k| keys.contains(k));
        let here: HashSet<String> = here.cloned().collect();
        now.given.extend(here.iter().cloned());
        self.write(&mut now);
        here
    }

    /// Whether await_requests has not handed this one out yet, noting that it does now.
    pub(crate) fn hand_out(&self, key: &str) -> bool {
        let mut now = self.now.lock().unwrap();
        // Claude has it from here on, also when it is only saved later.
        now.given.insert(key.into());
        let new = now.handed.insert(key.into());
        self.write(&mut now);
        new
    }

    /// Claude waits in await_requests, which gives it the requests itself, until this is dropped.
    pub(crate) fn wait(&self, path: Option<&str>) -> Wait<'_> {
        let path = path.map(String::from);
        let mut now = self.now.lock().unwrap();
        now.waits.push(path.clone());
        self.write(&mut now);
        Wait { posted: self, path }
    }

    /// Whether Claude hears of a request left in this deck now, without a prompt from the person.
    pub fn listened(&self, path: &str) -> bool {
        let waits = |w: &Option<String>| w.as_deref().is_none_or(|w| w == path);
        if self.now.lock().unwrap().waits.iter().any(waits) {
            return true;
        }
        let Some(state_dir) = &self.state_dir else { return false };
        Process::claude().is_some_and(|claude| crate::listen::listening(state_dir, &claude))
    }

    /// Write the file when what it says changed. Failing to only means that Claude is not woken.
    fn write(&self, now: &mut Now) {
        let Some(state_dir) = &self.state_dir else { return };
        let awaited = |path: &str| now.waits.iter().any(|w| w.as_deref().is_none_or(|w| w == path));
        let waiting = now.threads.values().filter(|r| {
            !now.given.contains(&r.key) && !now.gone.contains(&r.path) && !awaited(&r.path)
        });
        let file = PostedFile { pid: std::process::id(), requests: waiting.cloned().collect() };
        if now.written.as_ref() == Some(&file) {
            return;
        }
        let Some(claude) = Process::claude() else { return };
        let path = posted_file(state_dir, &claude);
        let made = std::fs::create_dir_all(path.parent().unwrap_or(state_dir))
            .and_then(|()| canvas_engine::lock::ensure_gitignore(state_dir));
        let bytes = serde_json::to_vec(&file).unwrap_or_default();
        if made.is_ok() && write_atomic(&path, &bytes).is_ok() {
            now.written = Some(file);
        }
    }
}

pub(crate) struct Wait<'a> {
    posted: &'a Posted,
    path: Option<String>,
}

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        let mut now = self.posted.now.lock().unwrap();
        if let Some(at) = now.waits.iter().position(|w| *w == self.path) {
            now.waits.swap_remove(at);
        }
        self.posted.write(&mut now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_deleted_deck_wakes_nobody_until_it_is_back() {
        let dir = tempfile::tempdir().unwrap();
        let posted = Posted::new(dir.path().to_path_buf());
        let thread: Thread = serde_json::from_value(json!({
            "id": "t-1", "anchor": { "slide": "s-1" }, "comments": [{
                "id": "c-1", "author": { "kind": "person", "name": "Pat" }, "body": "Shorter",
                "createdAt": "2026-12-21T10:00:00Z", "toClaude": true
            }]
        }))
        .unwrap();
        posted.saved("a.deck", &BTreeMap::new(), &BTreeMap::from([("t-1".into(), thread)]));
        let waits = || {
            let file = posted_file(dir.path(), &Process::claude().unwrap());
            let file: PostedFile = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            file.requests.len()
        };
        assert_eq!(waits(), 1);
        posted.look_again(|_| false);
        assert_eq!(waits(), 0);
        posted.look_again(|_| true);
        assert_eq!(waits(), 1);
    }
}
