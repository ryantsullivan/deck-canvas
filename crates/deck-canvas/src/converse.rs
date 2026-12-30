//! The converse tools: comments and Ask AI requests that wait on Claude, and Claude's answers
//! in their threads. A request is a thread whose last word is a person's and that was addressed to
//! Claude (see [`Thread::needs_claude`]).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use canvas_engine::tools::arg_str;
use canvas_engine::yrs::{Map, Transact, WriteTxn};
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::comments::{Author, Comment, Status, Thread, now_rfc3339_millis};
use serde_json::{Value, json};

use crate::build::ORIGIN_CLAUDE;
use crate::live;
use crate::module::{DeckModule, KIND, deck_path, path_schema, random};

fn thread_schema() -> Value {
    json!({ "type": "string", "description": "The thread's id, as get_feedback lists it." })
}

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "get_feedback",
            "Comments and Ask AI requests waiting on you, in one deck or every deck in the project, oldest first, each with its slide, element and quoted words; `from_page` marks those made in this session's canvas. Handle each, then answer in its thread with reply.",
            json!({
                "type": "object",
                "properties": { "path": path_schema() }
            }),
        )
        .read_only(),
        ToolSpec::new(
            "await_requests",
            "Wait until the person leaves a comment or Ask AI request for you, or until the timeout. Returns only requests not returned before. Used by /deck-canvas:watch between prompts.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "timeout_sec": { "type": "integer", "minimum": 1, "maximum": 600, "description": "Seconds to wait; default 60." }
                }
            }),
        )
        .read_only(),
        ToolSpec::new(
            "reply",
            "Answer in a comment thread: say what you changed, or why you did not.",
            json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "thread": thread_schema(),
                    "body": { "type": "string", "minLength": 1 }
                },
                "required": ["path", "thread", "body"]
            }),
        ),
        ToolSpec::new(
            "resolve",
            "Resolve a comment thread. Only when the person asked you to, or the thread was your own note and it is done; a reviewer's thread is theirs to close.",
            json!({
                "type": "object",
                "properties": { "path": path_schema(), "thread": thread_schema() },
                "required": ["path", "thread"]
            }),
        ),
    ]
}

/// One request, as Claude reads it.
fn request(path: &str, order: &[String], t: &Thread) -> Value {
    let n = order.iter().position(|s| *s == t.anchor.slide).map(|i| i + 1);
    let mut elements: Vec<&String> = t.anchor.element.iter().collect();
    elements.extend(t.anchor.elements.iter().filter(|e| Some(*e) != t.anchor.element.as_ref()));
    json!({
        "deck": path,
        "thread": t.id,
        "slide": t.anchor.slide,
        "n": n,
        "elements": elements,
        "quote": t.anchor.quote,
        "part": t.anchor.part,
        "comments": t.comments.iter().map(|c| json!({
            "author": c.author.name,
            "claude": c.author.is_claude(),
            "body": c.body,
            "createdAt": c.created_at,
        })).collect::<Vec<_>>(),
    })
}

/// A request is handed out once per last comment and its text, so a person's "thanks" does not
/// wake the watch loop again and again, while a comment still being typed when it was handed out
/// comes back once it changes.
pub(crate) fn request_key(path: &str, t: &Thread) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let last = t.last_word();
    last.map(|c| c.body.as_str()).hash(&mut h);
    format!("{path}#{}#{}#{:x}", t.id, last.map_or("", |c| c.id.as_str()), h.finish())
}

/// Where the live document's `claude` map holds the last comment that Claude has of a thread.
fn seen_key(thread: &str) -> String {
    format!("seen/{thread}")
}

/// Say in the live documents which requests Claude has now, each by its last comment, so that the page
/// tells the person that theirs was seen. A deck that nobody has open needs no word.
fn say_seen<'a>(engine: &Engine, given: impl Iterator<Item = &'a (String, Vec<String>, Thread)>) {
    for (path, _, t) in given {
        let Some(live) = engine.docs.get(&doc_key(KIND, path)) else { continue };
        let Some(last) = t.last_word() else { continue };
        let key = seen_key(&t.id);
        let mut txn = live.doc().transact_mut_with("claude-seen");
        let map = txn.get_or_insert_map("claude");
        let known = map.get(&txn, &key).map(|v| v.to_string(&txn));
        if known.as_deref() != Some(last.id.as_str()) {
            map.insert(&mut txn, key, last.id.as_str());
        }
    }
}

type Found = (Vec<(String, Vec<String>, Thread)>, Vec<String>);

impl DeckModule {
    /// Threads waiting on Claude, as (deck, slide order, thread), oldest last word first, and the
    /// decks whose comments could not be read. Open decks are read live; the rest from their
    /// folders. One unreadable deck never hides the requests in the others.
    async fn requests(&self, engine: &Arc<Engine>, path: Option<&str>) -> Found {
        let paths = match path {
            Some(p) => vec![p.to_string()],
            None => crate::module::find_decks(self.root()),
        };
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        for p in paths {
            let key = doc_key(KIND, &p);
            let live = match engine.docs.get(&key) {
                Some(live) => Some(live),
                None if path.is_some() => match engine.docs.open(&key).await {
                    Ok(live) => Some(live),
                    Err(e) => {
                        problems.push(format!("`{p}` could not be opened: {e}"));
                        continue;
                    }
                },
                None => None,
            };
            let (order, threads): (Vec<String>, BTreeMap<String, Thread>) = match live {
                Some(live) => {
                    let store = self.store();
                    for why in [store.comments_problem(&p), store.suggestions_problem(&p)]
                        .into_iter()
                        .flatten()
                    {
                        problems.push(format!("`{p}`: {why}."));
                    }
                    match live::snapshot(live.doc()) {
                        Ok(files) => (files.deck.slides, files.threads),
                        Err(e) => {
                            problems.push(format!("`{p}` could not be read: {e}."));
                            continue;
                        }
                    }
                }
                None => {
                    // A deck nobody has open: its comments file and slide order are enough.
                    let folder = self.root().join(&p);
                    let (threads, _, meta) = crate::store::read_comments(&folder);
                    if let Some(why) = meta.problem {
                        problems.push(format!("`{p}`: {why}."));
                    }
                    let order = std::fs::read(folder.join("deck.json"))
                        .ok()
                        .and_then(|b| deck_model::read_deck("deck.json", &b).ok())
                        .map(|d| d.slides)
                        .unwrap_or_default();
                    (order, threads)
                }
            };
            for t in threads.into_values().filter(Thread::needs_claude) {
                out.push((p.clone(), order.clone(), t));
            }
        }
        out.sort_by(|a, b| a.2.updated().cmp(b.2.updated()));
        (out, problems)
    }

    pub(crate) async fn converse_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        if !specs().iter().any(|s| s.name == name) {
            return None;
        }
        Some(self.converse(engine, name, args).await)
    }

    async fn converse(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Result<ToolOutput, ToolError> {
        let path = match args.get("path") {
            Some(_) => Some(deck_path(args)?),
            None => None,
        };
        match name {
            "get_feedback" => {
                let (found, problems) = self.requests(engine, path.as_deref()).await;
                let keys: Vec<_> = found.iter().map(|(p, _, t)| request_key(p, t)).collect();
                let here = self.store().posted.give(&keys);
                say_seen(engine, found.iter());
                let list: Vec<Value> = found
                    .iter()
                    .zip(&keys)
                    .map(|((p, o, t), key)| {
                        let mut request = request(p, o, t);
                        request["from_page"] = json!(here.contains(key));
                        request
                    })
                    .collect();
                Ok(ToolOutput::json(
                    json!({ "count": list.len(), "requests": list, "problems": problems }),
                ))
            }
            "await_requests" => {
                let secs =
                    args.get("timeout_sec").and_then(Value::as_u64).unwrap_or(60).clamp(1, 600);
                let until = Instant::now() + Duration::from_secs(secs);
                let _wait = self.store().posted.wait(path.as_deref());
                loop {
                    let (found, problems) = self.requests(engine, path.as_deref()).await;
                    let new: Vec<_> = found
                        .iter()
                        .filter(|(p, _, t)| self.store().posted.hand_out(&request_key(p, t)))
                        .collect();
                    if !new.is_empty() {
                        say_seen(engine, new.iter().copied());
                        let fresh: Vec<Value> =
                            new.iter().map(|(p, o, t)| request(p, o, t)).collect();
                        return Ok(ToolOutput::json(
                            json!({ "count": fresh.len(), "timedOut": false, "requests": fresh, "problems": problems }),
                        ));
                    }
                    if Instant::now() >= until {
                        return Ok(ToolOutput::json(
                            json!({ "count": 0, "timedOut": true, "requests": [], "problems": problems }),
                        ));
                    }
                    let wait = until.saturating_duration_since(Instant::now());
                    tokio::time::sleep(wait.min(Duration::from_millis(500))).await;
                }
            }
            "reply" | "resolve" => {
                let path = deck_path(args)?;
                let id = arg_str(args, "thread")?.to_string();
                let body = match name {
                    "reply" => Some(arg_str(args, "body")?.trim().to_string()),
                    _ => None,
                };
                if body.as_deref() == Some("") {
                    return Err(ToolError::new("A reply needs a body."));
                }
                let key = doc_key(KIND, &path);
                let live = engine.docs.open(&key).await?;
                if let Some(why) = self.store().comments_problem(&path) {
                    return Err(ToolError::new(format!(
                        "Nothing was changed: {why}, so a reply could not be saved."
                    )));
                }
                let thread = {
                    let mut txn = live.doc().transact_mut_with(ORIGIN_CLAUDE);
                    let files = live::read(&txn).map_err(|e| ToolError::new(e.0))?;
                    let Some(mut thread) = files.threads.get(&id).cloned() else {
                        return Err(ToolError::new(format!(
                            "`{path}` has no comment thread `{id}`; get_feedback lists them."
                        )));
                    };
                    match body {
                        Some(body) => {
                            let cid = deck_model::new_id(
                                "c",
                                &|c| thread.comments.iter().any(|x| x.id == c),
                                random,
                            );
                            thread.comments.push(Comment {
                                id: cid,
                                author: Author::claude(),
                                body,
                                created_at: now_rfc3339_millis(),
                                to_claude: false,
                                extra: Default::default(),
                            });
                        }
                        None => {
                            thread.status = Status::Resolved;
                            // Opened again it is a new question.
                            let map = txn.get_or_insert_map("claude");
                            map.remove(&mut txn, &seen_key(&id));
                        }
                    }
                    live::write_thread(&mut txn, &thread);
                    thread
                };
                Ok(ToolOutput::json(json!({
                    "deck": path,
                    "thread": thread.id,
                    "status": thread.status,
                    "comments": thread.comments.len(),
                })))
            }
            other => Err(ToolError::new(format!("deck-canvas has no tool `{other}`."))),
        }
    }
}
