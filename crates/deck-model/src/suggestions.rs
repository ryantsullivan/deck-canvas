//! Suggestions: Claude's proposed changes to a slide, or to the order of slides, kept in
//! `suggestions.json` beside the slides until the person takes or leaves them.
//!
//! A suggestion holds the slide as it was (`before`) and as Claude proposes it (`after`). The
//! changes are what differs between the two, keyed so each can be accepted or rejected on its own:
//! see [`keys`], and `slide` for a whole slide added or removed. A change is accepted only while the deck still holds what
//! the suggestion was made against, so a person's edit since is never overwritten.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::comments::Author;
use crate::model::{Body, Deck, Element, Slide};

pub const SUGGESTIONS_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub id: String,
    pub author: Author,
    pub created_at: String,
    /// One plain line, shown with the change.
    pub reason: String,
    /// Suggestions made for one deck-wide request share a batch, to take or leave together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    #[serde(flatten)]
    pub proposal: Proposal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
// A deck holds a handful of suggestions at a time; boxing the slides would buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum Proposal {
    /// A slide changed, added (no `before`) or removed (no `after`).
    Slide {
        slide: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<Slide>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<Slide>,
        /// Where an added slide goes in the deck's order.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
        /// A reason for one change, by key, where it differs from the suggestion's.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        reasons: BTreeMap<String, String>,
    },
    /// The slides in a new order.
    Order { before: Vec<String>, after: Vec<String> },
}

/// One change a suggestion makes, to accept or reject on its own.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub key: String,
    pub what: What,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Added,
    Removed,
    Changed,
}

/// What a box holds, for the kinds that lay it out and whose parts are changes of their own.
fn held(e: &Element) -> Option<&Vec<Element>> {
    match &e.body {
        Body::Box { children, .. } => Some(children),
        _ => None,
    }
}

fn held_mut(e: &mut Element) -> Option<&mut Vec<Element>> {
    match &mut e.body {
        Body::Box { children, .. } => Some(children),
        _ => None,
    }
}

/// The list an element is in, by the id of the box that has it; the slide's own for none.
fn list<'a>(slide: &'a Slide, holder: Option<&str>) -> Option<&'a Vec<Element>> {
    match holder {
        None => Some(&slide.elements),
        Some(id) => held(find(&slide.elements, id)?),
    }
}

fn list_mut<'a>(slide: &'a mut Slide, holder: Option<&str>) -> Option<&'a mut Vec<Element>> {
    match holder {
        None => Some(&mut slide.elements),
        Some(id) => held_mut(find_mut(&mut slide.elements, id)?),
    }
}

/// An element, inside boxes too. What a group holds is part of the group.
fn find<'a>(list: &'a [Element], id: &str) -> Option<&'a Element> {
    list.iter().find_map(|e| if e.id == id { Some(e) } else { find(held(e)?, id) })
}

fn find_mut<'a>(list: &'a mut [Element], id: &str) -> Option<&'a mut Element> {
    for e in list {
        if e.id == id {
            return Some(e);
        }
        if let Some(e) = held_mut(e).and_then(|inner| find_mut(inner, id)) {
            return Some(e);
        }
    }
    None
}

/// The box or group that holds each element.
fn holders(slide: &Slide) -> HashMap<&str, Option<&str>> {
    fn walk<'a>(
        list: &'a [Element],
        over: Option<&'a str>,
        out: &mut HashMap<&'a str, Option<&'a str>>,
    ) {
        for e in list {
            out.insert(&e.id, over);
            walk(e.children(), Some(&e.id), out);
        }
    }
    let mut out = HashMap::new();
    walk(&slide.elements, None, &mut out);
    out
}

/// An element without what it holds.
fn shell(e: &Element) -> Element {
    let mut e = e.clone();
    if let Some(held) = held_mut(&mut e) {
        held.clear();
    }
    e
}

fn ids(list: &[Element]) -> Vec<&str> {
    list.iter().map(|e| e.id.as_str()).collect()
}

fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// The state of one key on a slide, to compare and to copy.
fn state(slide: &Slide, key: &str) -> Value {
    if let Some(id) = key.strip_prefix("arrange:") {
        return list(slide, Some(id)).map_or(Value::Null, |l| json(&ids(l)));
    }
    if let Some(id) = key.strip_prefix("whole:") {
        return find(&slide.elements, id).map_or(Value::Null, json);
    }
    match key {
        "content" => json(&slide.elements),
        "layout" => Value::from(slide.layout.as_str()),
        "arrange" => json(&ids(&slide.elements)),
        "props" => {
            let mut rest = slide.clone();
            rest.id.clear();
            rest.layout.clear();
            rest.elements.clear();
            json(&rest)
        }
        _ => key
            .strip_prefix("element:")
            .and_then(|id| find(&slide.elements, id))
            .map_or(Value::Null, |e| json(&shell(e))),
    }
}

/// Put the elements both lists have in the order of `from`, among the places they hold now; the
/// rest stay put.
fn arrange(list: &mut [Element], from: &[Element]) {
    let rank = |id: &str| from.iter().position(|e| e.id == id);
    let slots: Vec<usize> = (0..list.len()).filter(|&i| rank(&list[i].id).is_some()).collect();
    let mut moving: Vec<Element> = slots.iter().map(|&i| list[i].clone()).collect();
    moving.sort_by_key(|e| rank(&e.id));
    for (slot, e) in slots.into_iter().zip(moving) {
        list[slot] = e;
    }
}

/// Make `key` on `slide` what it is on `from`.
pub fn copy_key(slide: &mut Slide, key: &str, from: &Slide) {
    if let Some(id) = key.strip_prefix("arrange:") {
        if let (Some(list), Some(from)) = (list_mut(slide, Some(id)), list(from, Some(id))) {
            arrange(list, from);
        }
        return;
    }
    if let Some(id) = key.strip_prefix("whole:") {
        if let (Some(e), Some(from)) = (find_mut(&mut slide.elements, id), find(&from.elements, id))
        {
            *e = from.clone();
        }
        return;
    }
    match key {
        "layout" => slide.layout = from.layout.clone(),
        "content" => slide.elements = from.elements.clone(),
        "arrange" => arrange(&mut slide.elements, &from.elements),
        "props" => {
            // Everything but the id, layout and elements, whatever fields a slide gains later.
            let mut next = from.clone();
            next.id = std::mem::take(&mut slide.id);
            next.layout = std::mem::take(&mut slide.layout);
            next.elements = std::mem::take(&mut slide.elements);
            *slide = next;
        }
        _ => {
            let Some(id) = key.strip_prefix("element:") else { return };
            let theirs = holders(from).get(id).map(|h| h.map(str::to_string));
            let ours = holders(slide).get(id).map(|h| h.map(str::to_string));
            match (ours, theirs) {
                (Some(_), Some(_)) => {
                    let (Some(old), Some(new)) =
                        (find_mut(&mut slide.elements, id), find(&from.elements, id))
                    else {
                        return;
                    };
                    // A box changes and keeps what it holds, which has keys of its own.
                    let kept = held_mut(old).map(std::mem::take);
                    *old = shell(new);
                    match (kept, held_mut(old)) {
                        (Some(kept), Some(now)) => *now = kept,
                        _ => *old = new.clone(),
                    }
                }
                (Some(holder), None) => {
                    if let Some(list) = list_mut(slide, holder.as_deref()) {
                        list.retain(|e| e.id != id);
                    }
                }
                (None, Some(holder)) => {
                    let Some(from) = list(from, holder.as_deref()) else { return };
                    let Some(list) = list_mut(slide, holder.as_deref()) else { return };
                    // After the nearest element before it in `from` that the list holds, else
                    // before the nearest one after it, else at the end.
                    let at = from.iter().position(|x| x.id == id).unwrap_or(0);
                    let on = |x: &Element| list.iter().position(|y| y.id == x.id);
                    let i = from[..at]
                        .iter()
                        .rev()
                        .find_map(|x| on(x).map(|p| p + 1))
                        .or_else(|| from[at + 1..].iter().find_map(on))
                        .unwrap_or(list.len());
                    list.insert(i, from[at].clone());
                }
                (None, None) => {}
            }
        }
    }
}

/// The keys on which two versions of a slide differ, in reading order: `layout`, `element:<id>` for
/// one element (a box without what it holds, whose parts have keys of their own), `arrange` for the
/// order of the slide's elements and `arrange:<id>` for that of a box's, and `props` for the rest.
/// Parts that went from one box to another only make sense together: they are one key, `whole:<id>`
/// for the element that holds both boxes, or `content` for all of the slide's elements.
pub fn keys(before: &Slide, after: &Slide) -> Vec<String> {
    let mut out = Vec::new();
    if before.layout != after.layout {
        out.push("layout".to_string());
    }
    let (was, now) = (holders(before), holders(after));
    let root = |of: &HashMap<&str, Option<&str>>, id: &str| {
        let mut top = id.to_string();
        while let Some(Some(over)) = of.get(top.as_str()) {
            top = over.to_string();
        }
        top
    };
    let mut roots: Vec<String> = Vec::new();
    let mut across = false;
    for (id, _) in was.iter().filter(|(id, over)| now.get(*id).is_some_and(|n| n != *over)) {
        let (from, to) = (root(&was, id), root(&now, id));
        across |= from != to;
        roots.push(from);
    }
    if across {
        out.push("content".to_string());
    } else {
        differ(&before.elements, &after.elements, None, &roots, &mut out);
    }
    if state(before, "props") != state(after, "props") {
        out.push("props".to_string());
    }
    out
}

/// The keys on which two lists of elements differ. Those in `whole` are compared with all they hold.
fn differ(
    before: &[Element],
    after: &[Element],
    holder: Option<&str>,
    whole: &[String],
    out: &mut Vec<String>,
) {
    let new = after.iter().filter(|e| !before.iter().any(|b| b.id == e.id));
    for e in before.iter().chain(new) {
        let on = |list: &'_ [Element]| list.iter().position(|x| x.id == e.id);
        let (Some(b), Some(a)) = (on(before), on(after)) else {
            out.push(format!("element:{}", e.id));
            continue;
        };
        let (b, a) = (&before[b], &after[a]);
        if whole.contains(&e.id) {
            out.push(format!("whole:{}", e.id));
            continue;
        }
        if json(&shell(b)) != json(&shell(a)) {
            out.push(format!("element:{}", e.id));
        }
        if let (Some(b), Some(a)) = (held(b), held(a)) {
            differ(b, a, Some(&e.id), whole, out);
        }
    }
    // Order counts only among the elements both keep.
    let kept = |list: &[Element], other: &[Element]| -> Vec<String> {
        let there = |e: &&Element| other.iter().any(|o| o.id == e.id);
        list.iter().filter(there).map(|e| e.id.clone()).collect()
    };
    if kept(before, after) != kept(after, before) {
        out.push(holder.map_or("arrange".to_string(), |id| format!("arrange:{id}")));
    }
}

/// Whether two changes to a slide touch the same thing, each a key on which one of `slides` differs
/// from another: the same key, or one inside what the other adds, removes or changes as a whole.
pub fn meet(a: &str, b: &str, slides: &[&Slide]) -> bool {
    let on = |key: &str| key.split_once(':').map(|(_, id)| id.to_string());
    let within = |inner: &str, outer: &str| {
        let elements = inner.contains(':') || inner == "arrange" || inner == "content";
        if outer == "content" {
            return elements;
        }
        let Some((kind, id)) = outer.split_once(':') else { return false };
        let gone = kind == "element" && slides.iter().any(|s| find(&s.elements, id).is_none());
        let Some(inner) = on(inner).filter(|_| kind == "whole" || gone) else { return false };
        slides.iter().any(|s| {
            find(&s.elements, id).is_some_and(|e| {
                e.id == inner || held(e).is_some_and(|h| find(h, &inner).is_some())
            })
        })
    };
    a == b || within(a, b) || within(b, a)
}

/// The changes a suggestion still makes. An empty list means it is done.
pub fn changes(s: &Suggestion) -> Vec<Change> {
    let reason = |key: &str, reasons: &BTreeMap<String, String>| {
        reasons.get(key).cloned().unwrap_or_else(|| s.reason.clone())
    };
    match &s.proposal {
        Proposal::Slide { before: Some(b), after: Some(a), reasons, .. } => keys(b, a)
            .into_iter()
            .map(|key| {
                let what = match key.strip_prefix("element:") {
                    Some(id) if find(&b.elements, id).is_none() => What::Added,
                    Some(id) if find(&a.elements, id).is_none() => What::Removed,
                    _ => What::Changed,
                };
                Change { reason: reason(&key, reasons), key, what }
            })
            .collect(),
        Proposal::Slide { before: None, after: Some(_), reasons, .. } => {
            vec![Change {
                key: "slide".into(),
                what: What::Added,
                reason: reason("slide", reasons),
            }]
        }
        Proposal::Slide { before: Some(_), after: None, reasons, .. } => {
            vec![Change {
                key: "slide".into(),
                what: What::Removed,
                reason: reason("slide", reasons),
            }]
        }
        Proposal::Slide { before: None, after: None, .. } => Vec::new(),
        Proposal::Order { before, after } if before != after => {
            vec![Change { key: "order".into(), what: What::Changed, reason: s.reason.clone() }]
        }
        Proposal::Order { .. } => Vec::new(),
    }
}

/// The slide a suggestion is about, if it is about one.
pub fn slide_of(s: &Suggestion) -> Option<&str> {
    match &s.proposal {
        Proposal::Slide { slide, .. } => Some(slide),
        Proposal::Order { .. } => None,
    }
}

/// Check that a suggestion is well formed: its slides carry the id it names, and no element id is
/// used twice.
pub fn check(s: &Suggestion) -> Result<(), String> {
    let Proposal::Slide { slide, before, after, .. } = &s.proposal else {
        let Proposal::Order { after, .. } = &s.proposal else { return Ok(()) };
        let mut seen = std::collections::HashSet::new();
        if let Some(id) = after.iter().find(|id| !seen.insert(id.as_str())) {
            return Err(format!("the order lists slide `{id}` twice"));
        }
        return Ok(());
    };
    for version in [before, after].into_iter().flatten() {
        if version.id != *slide {
            return Err(format!(
                "the suggestion is for slide `{slide}` but holds slide `{}`",
                version.id
            ));
        }
        let mut seen = std::collections::HashSet::new();
        if let Some(e) = version.all_elements().find(|e| !seen.insert(e.id.as_str())) {
            return Err(format!("element id `{}` is used twice on slide `{slide}`", e.id));
        }
    }
    Ok(())
}

/// Why a change cannot be accepted as it stands.
fn stale_reason(
    s: &Suggestion,
    key: &str,
    deck: &Deck,
    slides: &BTreeMap<String, Slide>,
) -> Option<String> {
    if let Err(why) = check(s) {
        return Some(why);
    }
    match &s.proposal {
        Proposal::Slide { slide, before: Some(b), after: Some(_), .. } => match slides.get(slide) {
            None => Some(format!("slide `{slide}` is no longer in the deck")),
            Some(cur) if state(cur, key) != state(b, key) || inside_differs(s, key, cur, b) => {
                Some(format!(
                    "{} on slide `{slide}` changed after the suggestion was made",
                    describe(key)
                ))
            }
            Some(_) => None,
        },
        Proposal::Slide { slide, before: None, .. } => (slides.contains_key(slide)
            || deck.slides.contains(slide))
        .then(|| format!("the deck already has a slide `{slide}`")),
        Proposal::Slide { slide, before: Some(b), after: None, .. } => match slides.get(slide) {
            Some(cur) if cur != b => {
                Some(format!("slide `{slide}` changed after the suggestion was made"))
            }
            _ => None,
        },
        // The slides both orders hold must still be in the order the suggestion saw.
        Proposal::Order { before, .. } => {
            let now: Vec<&String> = deck.slides.iter().filter(|id| before.contains(id)).collect();
            let then: Vec<&String> = before.iter().filter(|id| deck.slides.contains(id)).collect();
            (now != then)
                .then(|| "the slides were reordered after the suggestion was made".to_string())
        }
    }
}

/// Whether what an element holds is not what the suggestion saw when it takes the element away: that
/// goes with it, and an edit to it since would be lost.
fn inside_differs(s: &Suggestion, key: &str, cur: &Slide, b: &Slide) -> bool {
    let Proposal::Slide { after: Some(a), .. } = &s.proposal else { return false };
    let Some(id) = key.strip_prefix("element:") else { return false };
    find(&a.elements, id).is_none() && find(&cur.elements, id) != find(&b.elements, id)
}

/// What a key is about, in words.
pub fn describe(key: &str) -> String {
    match key.split_once(':') {
        Some(("arrange", id)) => format!("the order in `{id}`"),
        Some((_, id)) => format!("`{id}`"),
        None => format!("the {key}"),
    }
}

/// The changes that can no longer be accepted, with why: the deck moved on since.
pub fn stale(
    s: &Suggestion,
    deck: &Deck,
    slides: &BTreeMap<String, Slide>,
) -> Vec<(String, String)> {
    changes(s)
        .into_iter()
        .filter_map(|c| Some((c.key.clone(), stale_reason(s, &c.key, deck, slides)?)))
        .collect()
}

/// Accept one change: apply it to the deck and drop it from the suggestion. Refused, with nothing
/// changed, when the deck no longer holds what the suggestion was made against.
pub fn accept(
    s: &mut Suggestion,
    key: &str,
    deck: &mut Deck,
    slides: &mut BTreeMap<String, Slide>,
) -> Result<(), String> {
    if !changes(s).iter().any(|c| c.key == key) {
        return Err(format!("suggestion `{}` makes no change `{key}`", s.id));
    }
    if let Some(why) = stale_reason(s, key, deck, slides) {
        return Err(format!("{why}; reject it, or ask for a new suggestion"));
    }
    match &mut s.proposal {
        Proposal::Slide { slide, before: Some(b), after: Some(a), .. } => {
            let cur = slides.get_mut(slide.as_str()).ok_or("the slide is gone")?;
            copy_key(cur, key, a);
            copy_key(b, key, a);
        }
        Proposal::Slide { slide, before, after: Some(a), at, .. } => {
            let i = at.unwrap_or(deck.slides.len()).min(deck.slides.len());
            deck.slides.insert(i, slide.clone());
            slides.insert(slide.clone(), a.clone());
            *before = Some(a.clone());
        }
        Proposal::Slide { slide, before, after: None, .. } => {
            deck.slides.retain(|id| id != slide);
            deck.skipped.retain(|id| id != slide);
            slides.remove(slide.as_str());
            *before = None;
        }
        Proposal::Order { before, after } => {
            // Slides added since keep their place at the end; slides removed since drop out.
            let mut order: Vec<String> =
                after.iter().filter(|id| deck.slides.contains(id)).cloned().collect();
            order.extend(deck.slides.iter().filter(|id| !after.contains(id)).cloned());
            deck.slides = order;
            *before = after.clone();
        }
    }
    Ok(())
}

/// Reject one change: drop it from the suggestion and leave the deck as it is.
pub fn reject(s: &mut Suggestion, key: &str) -> Result<(), String> {
    if !changes(s).iter().any(|c| c.key == key) {
        return Err(format!("suggestion `{}` makes no change `{key}`", s.id));
    }
    match &mut s.proposal {
        Proposal::Slide { before: Some(b), after: Some(a), .. } => copy_key(a, key, b),
        Proposal::Slide { before, after, .. } => *after = before.clone(),
        Proposal::Order { before, after } => *after = before.clone(),
    }
    Ok(())
}

/// What taking or leaving suggestions comes to: the deck after it, what each suggestion still asks,
/// and the changes that could not go in.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub deck: Deck,
    pub slides: BTreeMap<String, Slide>,
    /// Every suggestion settled, with the settled changes dropped (one with no changes left is
    /// done), and any other whose place in the deck moved.
    pub suggestions: Vec<Suggestion>,
    pub done: Vec<Settled>,
    pub skipped: Vec<Skipped>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settled {
    pub id: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skipped {
    pub id: String,
    pub key: String,
    pub why: String,
}

/// Accept or reject suggestions together: every change of each that can go in, or only `key`. The
/// tools and the canvas both settle suggestions here, so they always come to the same deck. `others`
/// are the suggestions left open: a slide going in moves the place of the ones to add after it.
pub fn resolve(
    mut targets: Vec<Suggestion>,
    others: Vec<Suggestion>,
    key: Option<&str>,
    accept_it: bool,
    deck: &Deck,
    slides: &BTreeMap<String, Slide>,
) -> Outcome {
    // Order suggestions go in before slide suggestions, so a batch always goes in the same way,
    // however its suggestions were timed.
    let rank = |s: &Suggestion| !matches!(s.proposal, Proposal::Order { .. });
    targets.sort_by(|a, b| (rank(a), &a.created_at, &a.id).cmp(&(rank(b), &b.created_at, &b.id)));
    let (mut deck, mut slides) = (deck.clone(), slides.clone());
    let (mut done, mut skipped) = (Vec::new(), Vec::new());
    let mut moved = others.clone();
    for n in 0..targets.len() {
        let (s, later) = targets[n..].split_first_mut().expect("n is in range");
        let adds = matches!(&s.proposal, Proposal::Slide { before: None, .. });
        let keys: Vec<String> = match key {
            Some(k) => vec![k.to_string()],
            None => changes(s).into_iter().map(|c| c.key).collect(),
        };
        let removes = matches!(&s.proposal, Proposal::Slide { after: None, .. });
        for key in keys {
            let was = slide_of(s).and_then(|id| deck.slides.iter().position(|x| x == id));
            let result =
                if accept_it { accept(s, &key, &mut deck, &mut slides) } else { reject(s, &key) };
            let id = s.id.clone();
            match result {
                Ok(()) => {
                    if accept_it && adds {
                        make_room(s, &deck, later.iter_mut().chain(&mut moved));
                    }
                    if let (true, true, Some(i)) = (accept_it, removes, was) {
                        close_up(i, later.iter_mut().chain(&mut moved));
                    }
                    done.push(Settled { id, key })
                }
                Err(why) => skipped.push(Skipped { id, key, why }),
            }
        }
    }
    targets.extend(moved.into_iter().zip(others).filter(|(now, was)| now != was).map(|(s, _)| s));
    Outcome { deck, slides, suggestions: targets, done, skipped }
}

/// A slide went in: move the place of every slide still to add that comes after it. Two for the
/// same place go in as they were made.
fn make_room<'a>(added: &Suggestion, deck: &Deck, open: impl Iterator<Item = &'a mut Suggestion>) {
    let Some(i) = deck.slides.iter().position(|id| Some(id.as_str()) == slide_of(added)) else {
        return;
    };
    for s in open {
        let after = (&s.created_at, &s.id) > (&added.created_at, &added.id);
        if let Proposal::Slide { before: None, at: Some(at), .. } = &mut s.proposal
            && (*at > i || (*at == i && after))
        {
            *at += 1;
        }
    }
}

/// The slide at `i` left: every slide still to add that comes after it moves back.
fn close_up<'a>(i: usize, open: impl Iterator<Item = &'a mut Suggestion>) {
    for s in open {
        if let Proposal::Slide { before: None, at: Some(at), .. } = &mut s.proposal
            && *at > i
        {
            *at -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn taking_a_slide_out_moves_the_ones_to_add_back() {
        let (_, slides) = deck();
        let mut d = Deck::new("D", "neutral");
        d.slides = ["s-1", "b", "c"].map(String::from).to_vec();
        let gone = suggest(Some(base()), None);
        let mut add = suggest(None, Some(Slide { id: "n".into(), ..base() }));
        add.id = "g-2".into();
        if let Proposal::Slide { slide, at, .. } = &mut add.proposal {
            *slide = "n".into();
            *at = Some(2);
        }
        let out = resolve(vec![gone], vec![add], None, true, &d, &slides);
        assert_eq!(out.deck.slides, ["b", "c"]);
        let add = out.suggestions.into_iter().find(|s| s.id == "g-2").expect("it moved");
        let out = resolve(vec![add], vec![], None, true, &out.deck, &out.slides);
        assert_eq!(out.deck.slides, ["b", "n", "c"]);
    }

    #[test]
    fn slides_for_one_place_go_in_as_they_were_made() {
        let add = |id: &str, slide: &str, time: &str| -> Suggestion {
            serde_json::from_value(json!({"id":id,"author":{"kind":"claude","name":"Claude"},
                "createdAt":time,"reason":"More","kind":"slide","slide":slide,"at":1,
                "after":{"id":slide,"layout":"exhibit","elements":[]}}))
            .unwrap()
        };
        let (a, b) =
            (add("g-9", "a", "2026-12-21T10:00:00Z"), add("g-1", "b", "2026-12-21T10:00:01Z"));
        let mut deck = Deck::new("D", "neutral");
        deck.slides = vec!["x".into(), "y".into()];
        let none = BTreeMap::new();
        let all = resolve(vec![b.clone(), a.clone()], vec![], None, true, &deck, &none);
        assert_eq!(all.deck.slides, ["x", "a", "b", "y"]);
        // One at a time, in either order.
        for (first, second) in [(&a, &b), (&b, &a)] {
            let one = resolve(vec![first.clone()], vec![second.clone()], None, true, &deck, &none);
            let left = one.suggestions.iter().find(|s| s.id == second.id).unwrap_or(second);
            let two = resolve(vec![left.clone()], vec![], None, true, &one.deck, &one.slides);
            assert_eq!(two.deck.slides, ["x", "a", "b", "y"]);
        }
    }

    #[test]
    fn an_element_moving_between_groups_is_one_change() {
        let groups = |one: Value, two: Value| {
            slide(
                json!([{"id":"g1","zone":"main","type":"group","children":one},{"id":"g2","zone":"rail","type":"group","children":two}]),
            )
        };
        let x = json!([{"id":"x","zone":"main","type":"text","text":"X"}]);
        let s = suggest(Some(groups(x.clone(), json!([]))), Some(groups(json!([]), x)));
        assert_eq!(check(&s), Ok(()));
        let one: Vec<String> = changes(&s).into_iter().map(|c| c.key).collect();
        assert_eq!(one, ["content"], "taken or left together");
        let slides = BTreeMap::from([("s-1".to_string(), base())]);
        assert!(!stale(&s, &Deck::new("D", "neutral"), &slides).is_empty(), "never offered");
    }

    /// A page of two boxes, the first with words and a card.
    fn page() -> Slide {
        slide(json!([
            {"id":"left","type":"box","children":[
                {"id":"a","type":"text","text":"A"},
                {"id":"card","type":"box","children":[{"id":"n","type":"text","text":"12"}]},
                {"id":"b","type":"text","text":"B"}]},
            {"id":"right","type":"box","children":[{"id":"c","type":"text","text":"C"}]}]))
    }

    fn within<'a>(slide: &'a mut Slide, id: &str) -> &'a mut Vec<Element> {
        list_mut(slide, Some(id)).unwrap()
    }

    #[test]
    fn what_a_box_holds_changes_on_its_own() {
        let mut after = page();
        after.element_mut("n").unwrap().body = Body::Text { text: "14".into() };
        after.element_mut("card").unwrap().class = Some("key".into());
        within(&mut after, "left").swap(0, 2);
        within(&mut after, "right").clear();
        let new: Element =
            serde_json::from_value(json!({"id":"d","type":"text","text":"D"})).unwrap();
        within(&mut after, "right").push(new);
        let s = suggest(Some(page()), Some(after.clone()));
        let found: Vec<(String, What)> = changes(&s).into_iter().map(|c| (c.key, c.what)).collect();
        let expected = [
            ("element:card", What::Changed),
            ("element:n", What::Changed),
            ("arrange:left", What::Changed),
            ("element:c", What::Removed),
            ("element:d", What::Added),
        ];
        assert_eq!(found, expected.map(|(k, w)| (k.to_string(), w)));

        // Each goes in by itself, and all of them together make the slide that was suggested.
        let mut now = page();
        copy_key(&mut now, "element:card", &after);
        assert_eq!(now.element("n").unwrap().text(), Some("12"));
        assert_eq!(now.element("card").unwrap().class.as_deref(), Some("key"));
        for key in keys(&page(), &after) {
            copy_key(&mut now, &key, &after);
        }
        assert_eq!(now, after);

        // An edit to another part of the same box does not stand in the way.
        let (mut d, mut slides) = deck();
        let mut theirs = page();
        theirs.element_mut("a").unwrap().body = Body::Text { text: "Theirs".into() };
        slides.insert("s-1".into(), theirs);
        let mut s = s;
        accept(&mut s, "element:n", &mut d, &mut slides).unwrap();
        assert_eq!(slides["s-1"].element("n").unwrap().text(), Some("14"));
        assert_eq!(slides["s-1"].element("a").unwrap().text(), Some("Theirs"));
    }

    #[test]
    fn a_part_that_goes_to_another_box_goes_with_both() {
        let mut inside = page();
        let b = within(&mut inside, "left").remove(2);
        within(&mut inside, "card").push(b);
        assert_eq!(keys(&page(), &inside), ["whole:left"]);
        let mut across = page();
        let a = within(&mut across, "left").remove(0);
        within(&mut across, "right").push(a);
        assert_eq!(keys(&page(), &across), ["content"]);
        for (key, after) in [("whole:left", inside), ("content", across)] {
            let mut now = page();
            copy_key(&mut now, key, &after);
            assert_eq!(now, after);
        }
    }

    #[test]
    fn taking_a_box_away_does_not_take_a_new_edit_in_it() {
        let mut after = page();
        after.elements.remove(0);
        let s = suggest(Some(page()), Some(after.clone()));
        let (d, mut slides) = deck();
        let mut theirs = page();
        theirs.element_mut("n").unwrap().body = Body::Text { text: "Theirs".into() };
        assert!(meet("element:left", "element:n", &[&page(), &after, &theirs]));
        assert!(!meet("element:right", "element:n", &[&page(), &after, &theirs]));
        slides.insert("s-1".into(), theirs);
        assert_eq!(stale(&s, &d, &slides).len(), 1);
    }

    fn slide(elements: Value) -> Slide {
        serde_json::from_value(json!({"id":"s-1","layout":"exhibit","elements": elements})).unwrap()
    }

    fn base() -> Slide {
        slide(json!([
            {"id":"t","zone":"title","type":"text","text":"Hours fall"},
            {"id":"b","zone":"main","type":"text","text":"- One\n- Two"},
            {"id":"x","zone":"rail","type":"text","text":"Aside"}
        ]))
    }

    fn suggest(before: Option<Slide>, after: Option<Slide>) -> Suggestion {
        serde_json::from_value(json!({
            "id":"g-1","author":{"kind":"claude","name":"Claude"},"createdAt":"2026-12-21T10:00:00Z",
            "reason":"Tighten the slide","kind":"slide","slide":"s-1",
            "before": before, "after": after, "reasons": {"element:x": "The aside repeats the title"}
        }))
        .unwrap()
    }

    fn deck() -> (Deck, BTreeMap<String, Slide>) {
        let mut d = Deck::new("D", "neutral");
        d.slides = vec!["s-0".into(), "s-1".into()];
        let mut slides = BTreeMap::new();
        slides.insert("s-0".to_string(), Slide { id: "s-0".into(), ..base() });
        slides.insert("s-1".to_string(), base());
        (d, slides)
    }

    fn proposed() -> Slide {
        let mut a = base();
        a.layout = "exhibit-rail".into();
        a.elements[0] = serde_json::from_value(
            json!({"id":"t","zone":"title","type":"text","text":"Hours fall by a third"}),
        )
        .unwrap();
        a.elements.remove(2);
        a.elements.push(
            serde_json::from_value(
                json!({"id":"s","zone":"footnote","type":"text","text":"Source: study"}),
            )
            .unwrap(),
        );
        a
    }

    #[test]
    fn changes_are_keyed_with_their_reasons_and_round_trip() {
        let s = suggest(Some(base()), Some(proposed()));
        let c = changes(&s);
        let keys: Vec<&str> = c.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["layout", "element:t", "element:x", "element:s"]);
        assert_eq!(c[2].what, What::Removed);
        assert_eq!(c[2].reason, "The aside repeats the title");
        assert_eq!(c[3].what, What::Added);
        assert_eq!(c[1].reason, "Tighten the slide");
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains("\"kind\":\"slide\""), "{text}");
        assert_eq!(serde_json::from_str::<Suggestion>(&text).unwrap(), s);
    }

    #[test]
    fn accept_and_reject_one_change_at_a_time() {
        let (mut d, mut slides) = deck();
        let mut s = suggest(Some(base()), Some(proposed()));
        accept(&mut s, "element:t", &mut d, &mut slides).unwrap();
        assert_eq!(slides["s-1"].elements[0].text(), Some("Hours fall by a third"));
        assert_eq!(slides["s-1"].layout, "exhibit");
        reject(&mut s, "element:x").unwrap();
        accept(&mut s, "element:s", &mut d, &mut slides).unwrap();
        // The new element lands after the one before it in the proposal.
        let ids: Vec<&str> = slides["s-1"].elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["t", "b", "x", "s"]);
        let left: Vec<String> = changes(&s).into_iter().map(|c| c.key).collect();
        assert_eq!(left, ["layout"]);
        assert!(accept(&mut s, "element:t", &mut d, &mut slides).is_err(), "already taken");
        accept(&mut s, "layout", &mut d, &mut slides).unwrap();
        assert!(changes(&s).is_empty());
        // The rest of the slide goes in as one change.
        let mut a = slides["s-1"].clone();
        a.transition = Some(serde_json::from_value(json!({"kind":"fade"})).unwrap());
        a.extra.insert("tracker".into(), json!("Diagnosis"));
        let mut s = suggest(Some(slides["s-1"].clone()), Some(a));
        accept(&mut s, "props", &mut d, &mut slides).unwrap();
        assert!(changes(&s).is_empty());
        assert_eq!(slides["s-1"].extra["tracker"], "Diagnosis");
        assert_eq!(slides["s-1"].layout, "exhibit-rail");
    }

    #[test]
    fn a_person_edit_since_makes_that_change_stale() {
        let (mut d, mut slides) = deck();
        let mut s = suggest(Some(base()), Some(proposed()));
        slides.get_mut("s-1").unwrap().elements[0] = serde_json::from_value(
            json!({"id":"t","zone":"title","type":"text","text":"Pat's title"}),
        )
        .unwrap();
        let stale_keys = stale(&s, &d, &slides);
        assert_eq!(stale_keys.len(), 1);
        assert_eq!(stale_keys[0].0, "element:t");
        let err = accept(&mut s, "element:t", &mut d, &mut slides).unwrap_err();
        assert!(err.contains("changed after"), "{err}");
        assert_eq!(slides["s-1"].elements[0].text(), Some("Pat's title"));
        // Other changes still go in.
        accept(&mut s, "layout", &mut d, &mut slides).unwrap();
    }

    #[test]
    fn placement_and_arrangement_keep_other_elements_where_they_are() {
        let (mut d, mut slides) = deck();
        let mut a = base();
        a.elements.insert(
            1,
            serde_json::from_value(json!({"id":"n1","zone":"main","type":"text","text":"A"}))
                .unwrap(),
        );
        a.elements.insert(
            2,
            serde_json::from_value(json!({"id":"n2","zone":"main","type":"text","text":"B"}))
                .unwrap(),
        );
        let mut s = suggest(Some(base()), Some(a));
        // The second new element goes in first: it lands after the title, not at the top.
        accept(&mut s, "element:n2", &mut d, &mut slides).unwrap();
        let ids: Vec<&str> = slides["s-1"].elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["t", "n2", "b", "x"]);
        assert!(!changes(&s).iter().any(|c| c.key == "arrange"), "{:?}", changes(&s));

        // Moving b above t, with x removed: accepting the order leaves x where it is.
        let (mut d, mut slides) = deck();
        let mut a = base();
        a.elements.remove(2);
        a.elements.swap(0, 1);
        let mut s = suggest(Some(base()), Some(a));
        accept(&mut s, "arrange", &mut d, &mut slides).unwrap();
        let ids: Vec<&str> = slides["s-1"].elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["b", "t", "x"]);
    }

    #[test]
    fn badly_formed_suggestions_are_refused() {
        let (mut d, mut slides) = deck();
        let mut a = base();
        a.id = "s-9".into();
        let mut s = suggest(Some(base()), Some(a));
        assert!(check(&s).unwrap_err().contains("holds slide"));
        assert!(accept(&mut s, "props", &mut d, &mut slides).is_err());
        let mut a = base();
        a.elements.push(a.elements[1].clone());
        assert!(check(&suggest(Some(base()), Some(a))).unwrap_err().contains("used twice"));
        let mut a = base();
        let x = a.elements.remove(2);
        a.elements[1] =
            serde_json::from_value(json!({"id":"b","zone":"main","type":"group","children":[x]}))
                .unwrap();
        assert_eq!(keys(&base(), &a), ["content"], "a group and what goes into it go in together");
    }

    #[test]
    fn whole_slides_and_order() {
        let (mut d, mut slides) = deck();
        let new = Slide { id: "s-2".into(), ..base() };
        let mut add: Suggestion = suggest(None, Some(new.clone()));
        if let Proposal::Slide { slide, at, .. } = &mut add.proposal {
            *slide = "s-2".into();
            *at = Some(1);
        }
        assert_eq!(changes(&add)[0].what, What::Added);
        accept(&mut add, "slide", &mut d, &mut slides).unwrap();
        assert_eq!(d.slides, ["s-0", "s-2", "s-1"]);
        assert!(changes(&add).is_empty());

        let mut cut = suggest(Some(base()), None);
        accept(&mut cut, "slide", &mut d, &mut slides).unwrap();
        assert_eq!(d.slides, ["s-0", "s-2"]);
        assert!(!slides.contains_key("s-1"));

        let mut order = Suggestion {
            proposal: Proposal::Order {
                before: vec!["s-0".into(), "s-1".into()],
                after: vec!["s-1".into(), "s-0".into()],
            },
            ..suggest(None, None)
        };
        // s-1 went since and s-2 came: the order keeps what the deck holds.
        accept(&mut order, "order", &mut d, &mut slides).unwrap();
        assert_eq!(d.slides, ["s-0", "s-2"]);
        // A reorder by the person since makes an order stale.
        let mut late = Suggestion {
            proposal: Proposal::Order {
                before: vec!["s-0".into(), "s-2".into()],
                after: vec!["s-2".into(), "s-0".into()],
            },
            ..suggest(None, None)
        };
        d.slides.reverse();
        assert!(accept(&mut late, "order", &mut d, &mut slides).unwrap_err().contains("reordered"));
        d.slides.reverse();
        let mut twice = suggest(None, Some(Slide { id: "s-0".into(), ..base() }));
        if let Proposal::Slide { slide, .. } = &mut twice.proposal {
            *slide = "s-0".into();
        }
        assert!(
            accept(&mut twice, "slide", &mut d, &mut slides).unwrap_err().contains("already has")
        );

        let mut again = Suggestion {
            proposal: Proposal::Order {
                before: d.slides.clone(),
                after: vec!["s-2".into(), "s-0".into()],
            },
            ..suggest(None, None)
        };
        reject(&mut again, "order").unwrap();
        assert!(changes(&again).is_empty());
    }
}
