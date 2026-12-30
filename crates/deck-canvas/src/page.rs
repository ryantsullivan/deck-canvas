//! Slides as Claude writes them: HTML in, and what a write says back. Markup from Claude is read
//! strictly, so nothing it wrote is quietly left out, and nothing on the slide goes unless the call
//! names it. A file from elsewhere is read kindly by the store instead, which keeps what it does not
//! know.

use std::collections::HashSet;

use canvas_engine::ToolError;
use deck_model::comments::Status;
use deck_model::layout::{Layout, Scene, Theme, is_mistake};
use deck_model::space::stands;
use deck_model::web::css::Sheet;
use deck_model::web::file::{self, PX};
use deck_model::web::house;
use deck_model::web::html::{self, El, Node};
use deck_model::{Body, Element, Slide, markup, relayout};
use serde_json::Value;

use crate::live::DeckFiles;

/// The slide as HTML, the way its file has it.
pub(crate) fn write(slide: &Slide) -> String {
    file::write(slide)
}

fn refuse(why: impl std::fmt::Display) -> ToolError {
    ToolError::new(format!("Nothing changed: {why}"))
}

/// What is wrong with a slide that was read from markup, but for what was so in `before` too.
fn faults(slide: &Slide, notes: &[String], before: Option<&(Slide, Vec<String>)>) -> Vec<String> {
    let strange = |s: &Slide| -> Vec<String> {
        let own = s.extra.get("attrs").into_iter().map(|a| ("the slide".to_string(), a));
        let all =
            s.all_elements().filter_map(|e| Some((format!("`{}`", e.id), e.extra.get("attrs")?)));
        own.chain(all)
            .flat_map(|(on, attrs)| {
                let names = attrs.as_object().into_iter().flatten().map(|(name, _)| name.clone());
                names.map(move |n| {
                    let instead = match n.as_str() {
                        "shape" | "data-shape" | "line" | "route" => {
                            "; a connector is straight or has bends by `data-route`: straight or elbow"
                        }
                        _ => "",
                    };
                    format!("{on} has the attribute `{n}`, which slides do not use{instead}")
                })
            })
            .collect()
    };
    let mut out: Vec<String> = notes.iter().cloned().chain(strange(slide)).collect();
    if let Some((slide, notes)) = before {
        let was = strange(slide);
        out.retain(|n| !notes.contains(n) && !was.contains(n));
    }
    out
}

/// The slide in some markup: a `<section>`, or what goes in one.
pub(crate) fn read(
    id: &str,
    text: &str,
    layout: Option<&str>,
    house: &Sheet,
    before: Option<&Slide>,
) -> Result<Slide, ToolError> {
    let text = text.trim();
    let whole = text.starts_with("<section");
    let mut el = match whole {
        true => html::parse(text),
        false => html::parse(&format!("<section>{text}</section>")),
    }
    .map_err(refuse)?;
    if let Some(layout) = layout {
        el.set("data-layout", layout);
    }
    let mut taken = HashSet::new();
    if let Some(before) = before {
        taken = before.all_elements().map(|e| e.id.clone()).collect();
        same_ids(&mut el, before);
    }
    let (slide, notes) = file::slide(id, &el, house, &taken);
    let faults = faults(&slide, &notes, None);
    if !faults.is_empty() {
        return Err(refuse(sentence(&faults)));
    }
    Ok(slide)
}

fn sentence(faults: &[String]) -> String {
    let more = faults.len().saturating_sub(8);
    let mut out = faults.iter().take(8).cloned().collect::<Vec<_>>().join("; ");
    if more > 0 {
        out.push_str(&format!("; and {more} more"));
    }
    out + "."
}

/// Give what a slide already had the id it had, where a rewrite leaves the id out: first what says the
/// same, then what says nearly the same. Comments point at ids, so an element must not take the id of
/// another one.
fn same_ids(new: &mut El, before: &Slide) {
    let Ok(old) = html::parse(&write(before)) else { return };
    let given: HashSet<String> =
        new.all().iter().filter_map(|e| e.attr("id").map(str::to_string)).collect();
    let mut old: Vec<Known> = known(&old);
    old.retain(|k| k.id.as_ref().is_some_and(|id| !given.contains(id)) && !k.words.is_empty());
    let mut fresh = known(new);
    for near in [false, true] {
        for k in fresh.iter_mut().filter(|k| k.id.is_none() && !k.words.is_empty()) {
            let at = old.iter().position(|o| {
                let alike = if near { alike(&o.words, &k.words) } else { o.words == k.words };
                o.at == k.at && alike
            });
            if let Some(at) = at {
                k.id = old.remove(at).id;
            }
        }
    }
    let mut ids = fresh.into_iter().map(|k| k.id);
    set_ids(new, &mut ids);
}

/// An element as a rewrite is compared by: where it stands and what it says.
struct Known {
    id: Option<String>,
    at: [String; 4],
    words: Vec<String>,
}

fn known(el: &El) -> Vec<Known> {
    fn walk(el: &El, parent: Option<&El>, out: &mut Vec<Known>) {
        let name = |e: Option<&El>| {
            let class = e.and_then(|e| e.attr("class")).unwrap_or_default();
            [e.map_or_else(String::new, |e| e.tag.clone()), class.to_string()]
        };
        let ([tag, class], [on, on_class]) = (name(Some(el)), name(parent));
        out.push(Known {
            id: el.attr("id").map(str::to_string),
            at: [tag, class, on, on_class],
            words: el.text().split_whitespace().map(str::to_string).collect(),
        });
        for e in el.els() {
            walk(e, Some(el), out);
        }
    }
    let mut out = Vec::new();
    walk(el, None, &mut out);
    out
}

/// Whether most words of two texts are the same.
fn alike(a: &[String], b: &[String]) -> bool {
    let mut rest: Vec<&String> = b.iter().collect();
    let mut same = 0;
    for w in a {
        if let Some(at) = rest.iter().position(|r| *r == w) {
            rest.swap_remove(at);
            same += 1;
        }
    }
    same * 2 > a.len().max(b.len())
}

fn set_ids(el: &mut El, ids: &mut impl Iterator<Item = Option<String>>) {
    if let Some(Some(id)) = ids.next() {
        el.set("id", id);
    }
    for kid in &mut el.kids {
        if let Node::El(e) = kid {
            set_ids(e, ids);
        }
    }
}

/// Where new elements go.
#[derive(Clone, Debug, Default)]
pub(crate) enum Spot {
    #[default]
    Last,
    Into(String),
    Before(String),
    After(String),
}

/// Changes to a slide in its own markup.
#[derive(Clone, Debug, Default)]
pub(crate) struct Edit {
    /// Whole elements, each in the place of the one with its id, or new.
    pub html: Option<String>,
    /// Words of the slide's markup to put others for: `old` and `new`.
    pub edits: Vec<Value>,
    pub remove: Vec<String>,
    pub spot: Spot,
}

/// The slide with an edit made to its markup.
pub(crate) fn edit(base: &Slide, edit: &Edit, house: &Sheet) -> Result<Slide, ToolError> {
    let text = write(base);
    let changed = crate::draw::apply_edits(&text, &edit.edits)
        .map_err(|e| refuse(e.replace("the module", "the slide's HTML") + "."))?;
    let was = html::keep(&text).map_err(refuse)?;
    let now = html::keep(&changed).map_err(refuse)?;
    if let Some(new) = now.strange.iter().find(|t| !was.strange.contains(t)) {
        return Err(refuse(html::refusal(new)));
    }
    let mut tree = now.el;
    let mut new = edit.html.as_deref().map(parts).transpose()?.unwrap_or_default();
    // Each goes right after the same element, so the last one goes there first.
    if matches!(edit.spot, Spot::After(_)) {
        new.reverse();
    }
    for node in new {
        put(&mut tree, node, &edit.spot)?;
    }
    for id in &edit.remove {
        // A box that was taken out took what was in it along.
        if take(&mut tree, id).is_none() && base.element(id).is_none() {
            return Err(refuse(format!("slide `{}` has no element `{id}`.", base.id)));
        }
    }
    let ids = |s: &Slide| s.all_elements().map(|e| e.id.clone()).collect::<HashSet<_>>();
    let before = file::slide(&base.id, &was.el, house, &HashSet::new());
    let (slide, notes) = file::slide(&base.id, &tree, house, &ids(base));
    let faults = faults(&slide, &notes, Some(&before));
    if !faults.is_empty() {
        return Err(refuse(sentence(&faults)));
    }
    Ok(slide)
}

fn parts(text: &str) -> Result<Vec<Node>, ToolError> {
    let text = text.trim();
    if text.starts_with("<section") {
        return Err(refuse("a whole `<section>` replaces the slide, which build_slide does."));
    }
    html::parts(text).map_err(refuse)
}

fn is(node: &Node, id: &str) -> bool {
    matches!(node, Node::El(e) if e.attr("id") == Some(id))
}

/// The element in a tree that `find` picks a child of, with the place of that child.
fn holder<'a>(tree: &'a mut El, id: &str) -> Option<(&'a mut El, usize)> {
    if let Some(at) = tree.kids.iter().position(|k| is(k, id)) {
        return Some((tree, at));
    }
    tree.kids.iter_mut().find_map(|k| match k {
        Node::El(e) => holder(e, id),
        Node::Text(_) => None,
    })
}

/// Take an element out of a tree.
fn take(tree: &mut El, id: &str) -> Option<Node> {
    let (el, at) = holder(tree, id)?;
    Some(el.kids.remove(at))
}

/// Put an element in the place of the one with its id, or where new ones go. What it holds comes
/// along from wherever it was.
fn put(tree: &mut El, node: Node, spot: &Spot) -> Result<(), ToolError> {
    let el = match &node {
        Node::Text(t) if t.trim().is_empty() => return Ok(()),
        Node::Text(t) => {
            return Err(refuse(format!("“{}” is in no element; give it a tag.", t.trim())));
        }
        Node::El(el) => el,
    };
    if el.tag == "style" {
        match tree.kids.iter().position(|k| matches!(k, Node::El(e) if e.tag == "style")) {
            Some(at) => tree.kids[at] = node,
            None => tree.kids.insert(0, node),
        }
        return Ok(());
    }
    let own = el.attr("id").map(str::to_string);
    let inner: Vec<String> = el
        .all()
        .iter()
        .filter_map(|e| e.attr("id"))
        .filter(|id| Some(*id) != own.as_deref())
        .map(str::to_string)
        .collect();
    let there = own.as_deref().and_then(|id| holder(tree, id).map(|_| id.to_string()));
    if let Some(id) = there {
        // Its place is kept with a mark while what it takes in leaves where it was.
        let (el, at) = holder(tree, &id).expect("it is there");
        el.kids[at] = Node::El(El::new("span").with("id", id.clone()));
        for id in &inner {
            take(tree, id);
        }
        let (el, at) = holder(tree, &id)
            .ok_or_else(|| refuse(format!("`{id}` cannot go into something it holds.")))?;
        el.kids[at] = node;
        return Ok(());
    }
    let none = |id: &str| refuse(format!("there is no element `{id}` for the new one to go by."));
    let line = || Node::Text("\n".into());
    if let Spot::Into(by) | Spot::Before(by) | Spot::After(by) = spot {
        if inner.contains(by) {
            return Err(refuse(format!("the new element holds `{by}`, so it cannot go by it.")));
        }
        for id in &inner {
            take(tree, id);
        }
    }
    match spot {
        // A new box takes the place of the first of what goes into it.
        Spot::Last if inner.iter().any(|id| holder(tree, id).is_some()) => {
            let first = inner.iter().find(|id| holder(tree, id).is_some()).expect("one is there");
            let (el, at) = holder(tree, first).expect("it is there");
            el.kids[at] = Node::El(El::new("span").with("id", "\u{0}"));
            for id in &inner {
                take(tree, id);
            }
            if let Some((el, at)) = holder(tree, "\u{0}") {
                el.kids[at] = node;
            }
        }
        Spot::Last => {
            tree.kids.push(node);
            tree.kids.push(line());
        }
        Spot::Into(id) => {
            let (el, at) = holder(tree, id).ok_or_else(|| none(id))?;
            if let Node::El(e) = &mut el.kids[at] {
                e.kids.push(node);
            }
        }
        Spot::Before(id) | Spot::After(id) => {
            let (el, at) = holder(tree, id).ok_or_else(|| none(id))?;
            el.kids.insert(at + usize::from(matches!(spot, Spot::After(_))), node);
        }
    }
    Ok(())
}

/// The start of what an element says, to know it by.
pub(crate) fn words(e: &Element, most: usize) -> Option<String> {
    let text = match &e.body {
        Body::Table(t) => {
            t.rows.iter().flatten().find_map(|c| (!c.text.is_empty()).then(|| c.text.clone()))?
        }
        Body::Chart(c) => c.exhibit.clone()?,
        Body::Image { alt, .. } => alt.clone(),
        _ => e.text()?.to_string(),
    };
    let plain = markup::plain(&text).split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.is_empty() {
        return None;
    }
    let short: String = plain.chars().take(most).collect();
    Some(if short.len() < plain.len() { format!("{}…", short.trim_end()) } else { short })
}

/// Refuse a write that takes content off a slide, or leaves a comment about nothing, unless `named`
/// says so. `before` is the slide the write was made on.
pub(crate) fn keep_all(
    files: &DeckFiles,
    before: &Slide,
    after: &Slide,
    named: &[String],
) -> Result<(), ToolError> {
    if named.iter().any(|n| n == "*") {
        return Ok(());
    }
    let there: HashSet<&str> = after.all_elements().map(|e| e.id.as_str()).collect();
    let hints = relayout::hints(before);
    // The same content under another id is still on the slide.
    let mut fresh: Vec<&Element> =
        after.all_elements().filter(|e| before.element(&e.id).is_none()).collect();
    let mut lost: Vec<(&str, String)> = Vec::new();
    let mut gone: Vec<&str> = named.iter().map(String::as_str).collect();
    for e in before.all_elements() {
        if gone.contains(&e.id.as_str()) {
            gone.extend(e.children().iter().map(|c| c.id.as_str()));
            continue;
        }
        if there.contains(e.id.as_str()) || hints.contains(&&*e.id) {
            continue;
        }
        let about = words(e, 40).map_or_else(String::new, |w| format!(" “{w}”"));
        let comments = files
            .threads
            .values()
            .filter(|t| {
                t.status == Status::Open
                    && t.anchor.slide == before.id
                    && (t.anchor.element.as_deref() == Some(&e.id)
                        || t.anchor.elements.contains(&e.id))
            })
            .count();
        if comments > 0 {
            lost.push((&e.id, format!("`{}`{about}, which has an open comment", e.id)));
            continue;
        }
        let same = |new: &&Element| match (&e.body, &new.body) {
            (Body::Diagram { module: a, .. }, Body::Diagram { module: b, .. }) => a == b,
            (Body::Text { text: a } | Body::Shape { text: Some(a), .. }, _) => {
                new.text().is_some_and(|b| markup::plain(b) == markup::plain(a))
            }
            (a, b) => a == b,
        };
        let bare = match &e.body {
            Body::Box { .. } | Body::Group { .. } => true,
            Body::Shape { text, .. } => text.as_deref().is_none_or(str::is_empty),
            Body::Connector { label, .. } => label.is_none(),
            _ => false,
        };
        if bare {
            continue;
        }
        match fresh.iter().position(same) {
            Some(at) => {
                fresh.remove(at);
            }
            None => lost.push((&e.id, format!("`{}` ({}){about}", e.id, e.body.kind()))),
        }
    }
    if lost.is_empty() {
        return Ok(());
    }
    let what: Vec<&str> = lost.iter().take(12).map(|(_, w)| w.as_str()).collect();
    let more = lost.len().saturating_sub(12);
    let ids: Vec<&str> = lost.iter().map(|(id, _)| *id).collect();
    Err(refuse(format!(
        "this would take out {}{}. Keep them with their ids, or say that they go: `remove`: {}, or [\"*\"] for all that is not in what you give",
        what.join(", "),
        if more > 0 { format!(" and {more} more") } else { String::new() },
        serde_json::to_string(&ids).unwrap_or_default(),
    )))
}

/// What a slide's layout found that is a mistake in what was written, and was not so before.
pub(crate) fn no_mistakes(
    scene: &Scene,
    before: Option<&Scene>,
    theme: &Theme,
) -> Result<(), ToolError> {
    let old = |n: &String| before.is_some_and(|b| b.notes.contains(n));
    let new: Vec<String> =
        scene.notes.iter().filter(|n| is_mistake(n) && !old(n)).cloned().collect();
    if new.is_empty() {
        return Ok(());
    }
    let mut said = new.join(" ");
    if said.contains("this pack") {
        let colors: Vec<String> = theme
            .colors()
            .into_iter()
            .map(|(name, _)| name.to_string())
            .chain(house::shades(theme).into_iter().map(|(name, _)| name.to_string()))
            .collect();
        let sizes: Vec<String> = house::sizes(theme).into_iter().map(|(name, _)| name).collect();
        said.push_str(&format!(
            " Its colors are {}, and its sizes {}: write `var(--name)`. An exact color or size, such as `#1f4e79` or `13px`, goes too.",
            colors.join(", "),
            sizes.join(", ")
        ));
    }
    Err(refuse(said))
}

/// Refuse a layout that the pack does not have.
pub(crate) fn known_layout(name: &str, layouts: &[Layout]) -> Result<(), ToolError> {
    if name == file::PAGE || layouts.iter().any(|l| l.name == name) {
        return Ok(());
    }
    let all: Vec<&str> = layouts.iter().map(|l| l.name.as_str()).collect();
    Err(refuse(format!(
        "this pack has no layout `{name}`. It has {}. Without a layout, rows and grids arrange the slide.",
        all.join(", ")
    )))
}

/// Where each element is drawn, a line for each: its id, `x,y`, its size, the height left for more
/// words where there is any or they run over, and how it begins. All in pixels of the slide.
pub(crate) fn places(scene: &Scene, slide: &Slide) -> Vec<String> {
    let px = |v: f64| (v * PX).round() + 0.0;
    stands(scene)
        .into_iter()
        .map(|s| {
            let [x, y, w, h] = s.at.map(px);
            let mut line = format!("{} {x},{y} {w}x{h}", s.id);
            if let Some(left) = s.left.map(px).filter(|l| l.abs() >= 2.0) {
                line.push_str(&format!(" room {left}"));
            }
            if let Some(words) = slide.element(&s.id).and_then(|e| words(e, 18)) {
                line.push_str(&format!(" “{words}”"));
            }
            line
        })
        .collect()
}

/// The classes a slide uses that no rule names, which are often a slip.
pub(crate) fn unstyled(slide: &Slide, house: &Sheet) -> Option<String> {
    let sheet = house.with(slide.css.as_deref().unwrap_or(""));
    let known: HashSet<&str> = sheet.classes().collect();
    let mut out: Vec<&str> = Vec::new();
    let all = slide.all_elements().filter_map(|e| e.class.as_deref());
    for class in all.flat_map(str::split_whitespace) {
        if !known.contains(class) && !out.contains(&class) {
            out.push(class);
        }
    }
    (!out.is_empty()).then(|| format!("No rule says how these classes look: {}.", out.join(", ")))
}
