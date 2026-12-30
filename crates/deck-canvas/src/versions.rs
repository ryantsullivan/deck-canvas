//! The slide versions Claude has seen, so a write based on one can be mapped forward
//! (`deck_model::versions`). Reads and write reports hand out a slide's `version`; a write that
//! carries it as `based_on` is applied to that version and rebased onto the slide as it is now.

use std::collections::{HashMap, VecDeque};

use canvas_engine::ToolError;
use deck_model::Slide;
use deck_model::suggestions::{describe, keys, meet};
use deck_model::versions::{changed_since, rebase, version};

/// How many slide versions are kept, across decks; the oldest go first.
const KEEP: usize = 512;

#[derive(Default)]
pub(crate) struct Seen {
    order: VecDeque<String>,
    slides: HashMap<String, Slide>,
}

fn key(deck: &str, slide: &str, version: &str) -> String {
    format!("{deck}\n{slide}\n{version}")
}

impl Seen {
    /// Keep a slide as Claude saw it, and give its version.
    pub(crate) fn record(&mut self, deck: &str, slide: &Slide) -> String {
        let v = version(slide);
        let k = key(deck, &slide.id, &v);
        if !self.slides.contains_key(&k) {
            self.order.push_back(k.clone());
            self.slides.insert(k, slide.clone());
            while self.order.len() > KEEP {
                if let Some(old) = self.order.pop_front() {
                    self.slides.remove(&old);
                }
            }
        }
        v
    }

    fn get(&self, deck: &str, slide: &str, version: &str) -> Option<&Slide> {
        self.slides.get(&key(deck, slide, version))
    }
}

/// What a write knows of the slide it changes.
pub(crate) struct Target<'a> {
    pub deck: &'a str,
    /// What the write lands on: the slide, or Claude's pending suggestion for it.
    pub current: &'a Slide,
    /// The slide as the person has it, when it is in the deck.
    pub live: Option<&'a Slide>,
    /// The slide Claude's pending suggestion was made against, when the write goes on that suggestion.
    pub made_on: Option<&'a Slide>,
    /// A full replacement: anything the person changed since its version clashes.
    pub whole: bool,
}

/// Make a write's slide: `op` applied to the slide as it is now, or, with `based_on` naming an
/// older version, applied to that version and mapped forward onto `current`. Reads report the
/// slide as the person has it, so a version of that slide counts as current too. With no `based_on`, a
/// write must not touch what the person changed since the pending suggestion was made, as nothing says
/// it has seen that.
pub(crate) fn map_forward(
    seen: &std::sync::Mutex<Seen>,
    t: Target,
    based_on: Option<&str>,
    op: impl FnOnce(Slide) -> Result<Slide, ToolError>,
) -> Result<Slide, ToolError> {
    let up_to_date = |v: &str| v == version(t.current) || t.live.is_some_and(|l| v == version(l));
    let id = &t.current.id;
    let named = |keys: Vec<String>| keys.iter().map(|k| describe(k)).collect::<Vec<_>>().join(", ");
    let Some(v) = based_on.filter(|v| !up_to_date(v)) else {
        let ours = op(t.current.clone())?;
        if let (None, Some(made_on), Some(live)) = (based_on, t.made_on, t.live) {
            let theirs = keys(made_on, live);
            let clash: Vec<String> = keys(t.current, &ours)
                .into_iter()
                .filter(|k| theirs.iter().any(|t| meet(k, t, &[made_on, live, &ours])))
                .collect();
            if !clash.is_empty() {
                return Err(ToolError::new(format!(
                    "Nothing changed: the person changed {} on slide `{id}` after your open suggestion. Read the slide with `suggested: true`, redo the change on what it holds now, and pass its `version` as `based_on`.",
                    named(clash)
                )));
            }
        }
        return Ok(ours);
    };
    let base = seen.lock().expect("versions lock").get(t.deck, id, v).cloned();
    let Some(base) = base else {
        return Err(ToolError::new(format!(
            "Nothing changed: slide `{id}` changed since version `{v}`, and that version is no longer known. Read the slide again and redo the change."
        )));
    };
    let theirs = t.live.unwrap_or(t.current);
    let refuse = |clash: Vec<String>| {
        ToolError::new(format!(
            "Nothing changed: since version `{v}` of slide `{id}`, {} changed too. Read the slide again and redo the change on what it holds now.",
            named(clash)
        ))
    };
    if t.whole {
        let changed = changed_since(&base, theirs, t.current);
        if !changed.is_empty() {
            return Err(refuse(changed));
        }
    }
    let ours = op(base.clone())?;
    rebase(&base, &ours, theirs, t.current).map_err(refuse)
}
