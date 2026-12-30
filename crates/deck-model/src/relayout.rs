//! Put a slide in another layout: what its zones held goes to the zones of the new one, and each
//! zone left empty gets a placeholder to write in.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::layout::{Layout, Theme, Zone, bounds, boxed, place, shape_fill};
use crate::markup;
use crate::model::{Body, Element, End, Extra, Place, Rect, Slide};

/// Whether a slide does without this zone, so that it gets no placeholder: small print, and the
/// line under an action title. On a cover that line is half of what there is.
fn optional(zone: &Zone, layout: &Layout) -> bool {
    ["tracker", "small"].contains(&&*zone.role) || (zone.role == "lede" && !layout.plain)
}

/// Roles whose zones are made for a few words, so other content is not moved into them.
const WORDS_ONLY: [&str; 11] = [
    "title",
    "cover-title",
    "statement",
    "lede",
    "tracker",
    "heading",
    "label",
    "axis",
    "small",
    "figure",
    "number",
];

fn area(zone: &Zone) -> i64 {
    (zone.rect.w * zone.rect.h * 100.0).round() as i64
}

/// What the placeholder of an empty zone says: what goes there, or else the zone's name in words.
/// `hintFor` in the page (canvas/src/slides.ts) says the same.
fn words(zone: &str) -> String {
    let part = zone.rsplit('-').next().unwrap_or(zone);
    let known = match (zone, part) {
        ("lede", _) => "Subtitle",
        ("band", _) => "Takeaway",
        ("rail", _) => "What it means",
        ("ask", _) => "What you ask for",
        ("next", _) => "What happens next",
        ("gates", _) => "Decisions and dates",
        ("quote", _) => "What they said",
        ("y-axis", _) => "What grows upward",
        ("x-axis", _) => "What grows to the right",
        (_, "head") => "Heading",
        (_, "step") => "Step",
        (_, "number") => "Number",
        (_, "label") => "What it counts",
        (_, "main" | "left" | "right" | "top" | "bottom") => "Text, chart, table or picture",
        (_, "first" | "second" | "third" | "fourth") => "Text",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    plain(zone)
}

/// A zone's name as words.
fn plain(zone: &str) -> String {
    let mut text = zone.replace('-', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// The ids of the boxes nobody has written in, which are hints for the person on the canvas and nothing
/// in a file or a talk. One a line joins, or that was waived to show as it is, counts as content.
pub fn hints(slide: &Slide) -> Vec<&str> {
    let mut ends = HashSet::new();
    joined(&slide.elements, &mut ends);
    let hint = |e: &&Element| {
        untouched(e) && !ends.contains(&*e.id) && e.extra.get("waived") != Some(&Value::Bool(true))
    };
    slide.elements.iter().filter(hint).map(|e| &*e.id).collect()
}

/// A placeholder nobody has written in.
pub(crate) fn untouched(e: &Element) -> bool {
    match (&e.body, &e.place) {
        (Body::Placeholder { text }, Place::Zone { zone, .. }) => {
            // An empty box used to say its zone's name, and later `Text` where it says more now.
            let now = words(zone);
            *text == now || *text == plain(zone) || (text == "Text" && now.starts_with("Text"))
        }
        _ => false,
    }
}

/// What sort of words a role is for. A title, the title of a cover and a statement each say what
/// their slide is about.
fn sort(role: &str) -> &str {
    if ["cover-title", "statement"].contains(&role) { "title" } else { role }
}

/// Whether what the zone `old` held can go to one of the same name in another layout.
fn alike(old: Option<&Zone>, new: &Zone) -> bool {
    let words = |z: &Zone| WORDS_ONLY.contains(&z.role.as_str());
    old.is_none_or(|old| sort(&old.role) == sort(&new.role) || !words(old) && !words(new))
}

/// The zone of `to` for what the zone `old` held: a free one of its role, or else the largest free
/// one that takes such content, or else the largest of those whatever it holds. Words such as a
/// title only go to a zone of their role: among other content they would no longer read as one. A
/// callout takes any text, and nothing but text, and a place for a picture takes no text.
fn home<'a>(
    old: Option<&Zone>,
    to: &'a Layout,
    taken: &[String],
    all_text: bool,
) -> Option<&'a Zone> {
    let free = |z: &&Zone| !taken.contains(&z.name);
    let open = |z: &&Zone| {
        let suits = if all_text { !z.name.starts_with("picture") } else { z.role != "callout" };
        !WORDS_ONLY.contains(&z.role.as_str()) && suits
    };
    let largest =
        |zones: &mut dyn Iterator<Item = &'a Zone>| zones.min_by_key(|z| Reverse(area(z)));
    let words = old.is_some_and(|o| WORDS_ONLY.contains(&o.role.as_str()));
    let same = |z: &&Zone| old.is_some_and(|o| o.role == z.role) && (words || open(z));
    let near = |z: &&Zone| words && old.is_some_and(|o| sort(&o.role) == sort(&z.role));
    let own = largest(&mut to.zones.iter().filter(free).filter(same))
        .or_else(|| largest(&mut to.zones.iter().filter(free).filter(near)));
    if own.is_some() || words {
        return own;
    }
    largest(&mut to.zones.iter().filter(free).filter(open))
        .or_else(|| largest(&mut to.zones.iter().filter(open)))
}

/// The ids that connectors end on, inside groups too.
fn joined<'a>(elements: &'a [Element], out: &mut HashSet<&'a str>) {
    for e in elements {
        match &e.body {
            Body::Connector { from, to, .. } => {
                out.extend([from, to].into_iter().filter_map(|end| match end {
                    End::Element { element } => Some(&**element),
                    End::Point { .. } => None,
                }));
            }
            Body::Group { children } | Body::Box { children, .. } => joined(children, out),
            _ => {}
        }
    }
}

/// The zone an element fills, sharing its height with the others there. One with a box of its own
/// is drawn in the box, whatever zone it names.
fn fills(e: &Element) -> Option<&str> {
    match &e.place {
        Place::Zone { zone, r#box: None } if !matches!(e.body, Body::Connector { .. }) => {
            Some(zone)
        }
        _ => None,
    }
}

/// The role of a zone of a layout, or of text in none.
fn role<'a>(layout: Option<&'a Layout>, zone: &str) -> &'a str {
    layout.and_then(|l| l.zone(zone)).map_or("body", |z| &z.role)
}

/// What an element with a box of its own was in the zone it names, or none when that says nothing.
/// One that a layout without a title was given is a title all the same.
fn kind(from: Option<&Layout>, zone: &str) -> Option<String> {
    let own = from.and_then(|l| l.zone(zone)).map(|z| z.role.clone());
    own.or_else(|| (zone == "title").then(|| "title".to_string()))
}

/// The role an element has in `to`.
fn now(e: &Element, to: &Layout) -> String {
    role(Some(to), e.place.zone().unwrap_or_default()).to_string()
}

/// Words that leave the zone whose role they were written in keep the look of that role.
fn keep_look(e: &mut Element, old: &str, new: &str, theme: &Theme) {
    if old == new {
        return;
    }
    let shaped = matches!(e.body, Body::Shape { .. });
    // A shape sets its words in the middle, and in a colour that reads on its fill.
    let filled = shaped && shape_fill(e, theme).is_some();
    let keys: &[&str] = match (shaped, filled) {
        (true, true) => &["font", "size"],
        (true, false) => &["font", "size", "color"],
        _ => &["font", "size", "color", "align", "anchor"],
    };
    let Element { body, style, .. } = e;
    let (Body::Text { text } | Body::Shape { text: Some(text), .. }) = body else { return };
    let look = |role: &str| theme.roles.get(role).map(|r| json!(r));
    let (Some(Value::Object(old)), new) = (look(old), look(new).unwrap_or_default()) else {
        return;
    };
    // A style has no weight of its own; bold words are marked in the text.
    if old["bold"] == json!(true) && new["bold"] != json!(true) {
        *text = markup::bold(text);
    }
    for (key, value) in old {
        if keys.contains(&&*key) && new[&key] != value && !style.contains_key(&key) {
            style.insert(key, value);
        }
    }
}

/// Where an element keeps what it was before a layout without a place for it, so that the next
/// layout with one takes it as it was.
const FROM: &str = "from";

/// What an element was in the zone it was in.
#[derive(Serialize, Deserialize)]
struct Was {
    zone: Zone,
    /// The box it was left in. One that was moved since is where the person wants it.
    left: Rect,
    /// The style it was given to look as it did.
    #[serde(default)]
    given: Extra,
    /// Its words before they were marked bold, if they were.
    #[serde(default)]
    text: Option<String>,
}

impl Was {
    /// Leave an element in the box it is drawn in, as it looks there.
    fn leave(e: &mut Element, zone: &Zone, left: Rect, to: &Layout, theme: &Theme) {
        let (text, own) = (e.text().map(str::to_string), e.style.clone());
        e.place.put(left);
        rename(e, &zone.role, to);
        let new = now(e, to);
        keep_look(e, &zone.role, &new, theme);
        let mut given = e.style.clone();
        given.retain(|key, _| !own.contains_key(key));
        let text = text.filter(|text| e.text() != Some(text));
        e.extra.insert(FROM.into(), json!(Was { zone: zone.clone(), left, given, text }));
    }

    /// What an element that was left where it is was, or none.
    fn of(e: &Element) -> Option<Was> {
        let from: Was = serde_json::from_value(e.extra.get(FROM)?.clone()).ok()?;
        let (a, b) = (from.left, *e.place.own_box()?);
        let near = [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() < 0.01);
        near.then_some(from)
    }

    /// Put an element in a zone as it was before it was left. What the person changed since stays.
    fn back(self, e: &mut Element, zone: &str) {
        let text = match &mut e.body {
            Body::Text { text } | Body::Shape { text: Some(text), .. } => Some(text),
            _ => None,
        };
        if let (Some(text), Some(old)) = (text, &self.text)
            && *text == markup::bold(old)
        {
            text.clone_from(old);
        }
        e.style.retain(|key, value| self.given.get(key) != Some(value));
        e.place = Place::Zone { zone: zone.into(), r#box: None };
        e.extra.remove(FROM);
    }
}

/// Name the zone in `to` that an element with a box of its own belongs to: a title is still the
/// title of its slide, and to words of another kind a zone of the same name means nothing.
fn rename(e: &mut Element, old: &str, to: &Layout) {
    let Place::Zone { zone, r#box } = &mut e.place else { return };
    if to.zone(zone).is_some_and(|z| sort(&z.role) == sort(old)) {
        return;
    }
    let new = match sort(old) {
        "title" => match to.zones.iter().find(|z| sort(&z.role) == "title") {
            Some(z) => Some(z.name.clone()),
            None => to.zone("title").is_none().then(|| "title".to_string()),
        },
        _ => None,
    };
    let words = |role: &str| WORDS_ONLY.contains(&role);
    let same = to.zone(zone).is_none_or(|z| !words(&z.role)) && !words(old);
    match (new, *r#box) {
        (Some(new), _) => *zone = new,
        (None, Some(own)) if !same => e.place = Place::Box { r#box: own },
        _ => {}
    }
}

/// Whether an element, or one in a group, is in a zone of this name.
fn names(e: &Element, zone: &str) -> bool {
    let inside = |children: &[Element]| children.iter().any(|c| names(c, zone));
    e.place.zone() == Some(zone) || matches!(&e.body, Body::Group { children } if inside(children))
}

/// What a group holds, in the boxes it is drawn in, so that no layout matters to it any more. What
/// is drawn nowhere gets a place under the rest, and a title still says that it is one.
fn settle(children: &[Element], from: Option<&Layout>, to: &Layout, theme: &Theme) -> Vec<Element> {
    let drawn = boxed(place(children, from, &mut Vec::new()));
    let all = bounds(drawn.iter().filter_map(|e| e.place.own_box().copied()));
    let mut under = all.unwrap_or(Rect { x: 0.0, y: 0.0, w: 4.0, h: 0.0 });
    let settled = children.iter().map(|child| {
        let found = drawn.iter().find(|d| d.id == child.id);
        let mut e = found.unwrap_or(child).clone();
        if found.is_none() && e.place.zone().is_some() {
            under = Rect { y: under.y + under.h, h: 0.5, ..under };
            e.place.put(under);
        }
        if let (Some(zone), Some(own)) = (e.place.zone(), e.place.own_box().copied()) {
            let (kind, old) = (kind(from, zone), role(from, zone).to_string());
            match kind {
                Some(kind) if sort(&kind) == "title" => rename(&mut e, &kind, to),
                _ => e.place = Place::Box { r#box: own },
            }
            let new = now(&e, to);
            keep_look(&mut e, &old, &new, theme);
        }
        if let Body::Group { children } = &mut e.body {
            *children = settle(children, from, to, theme);
        }
        e
    });
    settled.collect()
}

/// The slide in the layout `to`, from the layout `from`, both of the pack `theme` is of. It is
/// unchanged when it is in it already. What had a box of its own keeps it, and what the new layout
/// has no zone for stays where it was drawn.
pub fn relayout(slide: &Slide, from: Option<&Layout>, to: &Layout, theme: &Theme) -> Slide {
    if slide.layout == to.name && !slide.elements.is_empty() {
        return slide.clone();
    }
    let drawn = place(&slide.elements, from, &mut Vec::new());
    let mut ends = HashSet::new();
    joined(&slide.elements, &mut ends);
    // Placeholders nobody wrote in make way for those of the new layout, unless a line needs them.
    let kept = slide.elements.iter().filter(|e| !untouched(e) || ends.contains(&*e.id));
    let mut elements: Vec<Element> = kept.cloned().collect();
    for e in &mut elements {
        if let Body::Group { children } = &mut e.body {
            *children = settle(children, from, to, theme);
        }
    }

    let old = |name: &str| from.and_then(|l| l.zone(name));
    let stays = |name: &str| to.zone(name).is_some_and(|new| alike(old(name), new));
    let mut taken: Vec<String> = Vec::new();
    let mut moving: Vec<String> = Vec::new();
    for zone in elements.iter().filter_map(fills) {
        let list = if stays(zone) { &mut taken } else { &mut moving };
        if !list.iter().any(|z| z == zone) {
            list.push(zone.to_string());
        }
    }
    let wordy = |e: &Element| matches!(e.body, Body::Text { .. } | Body::Placeholder { .. });
    // The largest zone chooses first, so the main content keeps the most room.
    moving.sort_by_key(|name| Reverse(old(name).map_or(0, area)));
    let mut homes: Vec<(String, Option<String>)> = Vec::new();
    for name in moving {
        let mut held = elements.iter().filter(|e| fills(e) == Some(&*name));
        let new = home(old(&name), to, &taken, held.all(wordy)).map(|z| z.name.clone());
        taken.extend(new.clone());
        homes.push((name, new));
    }
    // Then what a layout before this one had no place for.
    let mut left: Vec<(usize, Was)> =
        elements.iter().enumerate().filter_map(|(at, e)| Some((at, Was::of(e)?))).collect();
    left.sort_by_key(|(_, was)| Reverse(area(&was.zone)));
    let mut back: HashMap<usize, (Was, String)> = HashMap::new();
    let mut shared: Vec<(String, String)> = Vec::new();
    // Zones that held something else than words, which a callout does not take.
    let mixed: HashSet<String> = left
        .iter()
        .filter(|(at, _)| !wordy(&elements[*at]))
        .map(|(_, was)| was.zone.name.clone())
        .collect();
    for (at, was) in left {
        let name = &was.zone.name;
        // What was in one zone goes to one zone again.
        let new = match shared.iter().find(|(old, _)| old == name) {
            Some((_, new)) => Some(new.clone()),
            None => {
                let own =
                    to.zone(name).filter(|z| alike(Some(&was.zone), z) && !taken.contains(name));
                let new = own.or_else(|| home(Some(&was.zone), to, &taken, !mixed.contains(name)));
                new.map(|z| z.name.clone())
            }
        };
        if let Some(new) = new {
            shared.push((name.clone(), new.clone()));
            taken.push(new.clone());
            back.insert(at, (was, new));
        }
    }

    for (at, e) in elements.iter_mut().enumerate() {
        if let Some((was, zone)) = back.remove(&at) {
            was.back(e, &zone);
            continue;
        }
        let Some(name) = fills(e).map(str::to_string) else {
            // It has a box of its own, or no place at all.
            if let Some(zone) = e.place.zone().map(str::to_string)
                && let Some(kind) = kind(from, &zone)
            {
                rename(e, &kind, to);
                let new = now(e, to);
                keep_look(e, role(from, &zone), &new, theme);
            }
            // What was moved since it was left is where the person wants it.
            if Was::of(e).is_none() {
                e.extra.remove(FROM);
            }
            continue;
        };
        if stays(&name) {
            continue;
        }
        let new = homes.iter().find(|(n, _)| *n == name).and_then(|(_, new)| new.clone());
        if let Some(new) = new {
            e.place = Place::Zone { zone: new, r#box: None };
        } else if let (Some(at), Some(zone)) =
            (drawn.iter().find(|(d, ..)| d.id == e.id), old(&name))
        {
            let put = boxed(vec![at.clone()]).remove(0);
            if let Some(own) = put.place.own_box() {
                Was::leave(e, zone, *own, to, theme);
            }
        }
    }

    for zone in &to.zones {
        // A slide has one title, wherever it was dragged.
        let there = sort(&zone.role) == "title" && elements.iter().any(|e| names(e, &zone.name));
        if there || taken.contains(&zone.name) || optional(zone, to) {
            continue;
        }
        let name = format!("e-{}", zone.name);
        // The id of a placeholder that made way is free again.
        let gone = |id: &str| {
            slide.elements.iter().any(|e| e.id == id) && !elements.iter().any(|e| e.id == id)
        };
        let used = |id: &str| {
            elements.iter().any(|e| e.id == id) || (slide.element(id).is_some() && !gone(id))
        };
        let mut ids = std::iter::once(name.clone()).chain((2..).map(|n| format!("{name}-{n}")));
        let id = ids.find(|id| !used(id)).expect("ids never run out");
        elements.push(Element::new(
            id,
            Place::Zone { zone: zone.name.clone(), r#box: None },
            Body::Placeholder { text: words(&zone.name) },
        ));
    }
    Slide { layout: to.name.clone(), elements, ..slide.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{named, neutral_layouts};

    fn slide(layout: &str, elements: serde_json::Value) -> Slide {
        serde_json::from_value(serde_json::json!({
            "id": "s", "layout": layout, "elements": elements
        }))
        .unwrap()
    }

    fn to(slide: &Slide, name: &str) -> Slide {
        let layouts = neutral_layouts();
        relayout(
            slide,
            named(&layouts, &slide.layout),
            named(&layouts, name).unwrap(),
            &Theme::neutral(),
        )
    }

    fn zones(slide: &Slide) -> Vec<(&str, &str)> {
        slide.elements.iter().map(|e| (&*e.id, e.place.zone().unwrap_or("none"))).collect()
    }

    fn sorted(slide: &Slide) -> Vec<(&str, &str)> {
        let mut all = zones(slide);
        all.sort_unstable();
        all
    }

    #[test]
    fn a_new_slide_has_a_placeholder_in_each_zone() {
        let layouts = neutral_layouts();
        let empty = slide("title-only", serde_json::json!([]));
        for layout in &layouts {
            let made = to(&empty, &layout.name);
            assert_eq!(made.layout, layout.name);
            let expected = layout.zones.iter().filter(|z| !optional(z, layout)).count();
            assert_eq!(made.elements.len(), expected, "{}", layout.name);
            // Nobody wrote in them, so all make way for those of the next layout.
            let next = to(&made, "title-only");
            assert_eq!(sorted(&next), sorted(&to(&empty, "title-only")), "{}", layout.name);
        }
    }

    #[test]
    fn content_moves_to_the_zones_of_the_new_layout() {
        let before = slide(
            "exhibit-rail",
            serde_json::json!([
                {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
                {"id":"r","zone":"rail","type":"text","text":"Why it matters"},
                {"id":"x","zone":"main","type":"table","rows":[["a"],["b"]]},
                {"id":"n","box":{"x":1.0,"y":1.0,"w":1.0,"h":1.0},"type":"text","text":"Free"}]),
        );
        let after = to(&before, "two-by-two");
        // Nothing the person wrote is lost or stacked while a zone is free.
        let kept: Vec<&str> = after.elements.iter().map(|e| &*e.id).take(4).collect();
        assert_eq!(kept, ["t", "r", "x", "n"]);
        assert_eq!(after.elements[0].place.zone(), Some("title"));
        assert_ne!(after.elements[1].place.zone(), after.elements[2].place.zone());
        assert_eq!(after.elements[3], before.elements[3]);
        let layouts = neutral_layouts();
        let drawn = place(&after.elements, named(&layouts, "two-by-two"), &mut Vec::new()).len();
        assert_eq!(drawn, after.elements.len());

        // A title stays where it was drawn when the layout has no zone for one.
        let blank = to(&before, "blank");
        assert_eq!(blank.elements.len(), 4);
        assert_eq!(blank.elements[0].place.own_box().map(|b| b.x), Some(0.6));
        assert_eq!(zones(&blank)[1..3], [("r", "main"), ("x", "main")]);
        // Nor does a chart go where only a line of words fits.
        assert_eq!(to(&before, "cover").elements[2].place.own_box().map(|b| b.h > 2.0), Some(true));
        assert_eq!(to(&before, "exhibit-rail"), before);
        // A gap somebody named is content; only the empty zone's own words are not.
        let gap = |text: &str| {
            let e = serde_json::json!([{"id":"g","zone":"rail","type":"placeholder","text":text}]);
            to(&slide("exhibit-rail", e), "statement").element("g").is_some()
        };
        assert!(gap("The cost of a day's delay") && !gap("What it means"));
    }

    #[test]
    fn a_group_keeps_what_it_holds() {
        let before = slide(
            "exhibit-rail",
            serde_json::json!([{"id":"g","zone":"rail","type":"group","children":[
                {"id":"a","zone":"rail","type":"text","text":"Up"},
                {"id":"b","zone":"main","type":"text","text":"Down"}]}]),
        );
        let Body::Group { children } = &to(&before, "statement").elements[0].body.clone() else {
            panic!("still a group");
        };
        assert!(children.iter().all(|c| c.place.own_box().is_some()));
    }

    #[test]
    fn content_has_a_zone_to_itself_where_one_is_empty() {
        let rail = slide(
            "exhibit-rail",
            serde_json::json!([
                {"id":"m","zone":"main","type":"placeholder","text":"Text"},
                {"id":"r","zone":"rail","type":"text","text":"Why it matters"}]),
        );
        assert_eq!(zones(&to(&rail, "exhibit"))[0], ("r", "main"));
        // What was dragged out of its zone leaves the zone to others.
        let dragged = slide(
            "two-exhibits",
            serde_json::json!([
                {"id":"l","zone":"left","box":{"x":1.0,"y":3.0,"w":4.0,"h":3.0},"type":"text","text":"Left"},
                {"id":"r","zone":"right","type":"text","text":"Right"}]),
        );
        let after = to(&dragged, "exhibit-rail");
        assert_eq!(after.element("r").unwrap().place.zone(), Some("main"));
        assert_eq!(after.element("l").unwrap().place, dragged.elements[0].place);
        // Nor does a paragraph or a chart go where a number is.
        let full = slide(
            "exhibit-rail",
            serde_json::json!([
                {"id":"m","zone":"main","type":"text","text":"What"},
                {"id":"r","zone":"rail","type":"text","text":"Why"}]),
        );
        let card = to(&full, "scorecard");
        let layouts = neutral_layouts();
        let roles = card.elements[..2].iter().map(|e| {
            named(&layouts, "scorecard").unwrap().zone(e.place.zone().unwrap()).map(|z| &*z.role)
        });
        assert!(roles.flatten().all(|role| role != "number"));
    }

    #[test]
    fn nothing_comes_loose_and_a_title_still_looks_like_one() {
        let before = slide(
            "exhibit-rail",
            serde_json::json!([
                {"id":"t","zone":"title","type":"text","text":"Claims wait nine days"},
                {"id":"e-rail","zone":"rail","type":"placeholder","text":"What it means"},
                {"id":"b","box":{"x":1.0,"y":3.0,"w":1.0,"h":1.0},"type":"shape","shape":"rect"},
                {"id":"c","type":"connector","from":{"element":"b"},"to":{"element":"e-rail"}},
                {"id":"g","zone":"main","type":"group","children":[
                    {"id":"lost","zone":"gone","type":"text","text":"Kept"},
                    {"id":"in","box":{"x":1.0,"y":3.0,"w":2.0,"h":1.0},"type":"group","children":[
                        {"id":"deep","zone":"rail","type":"text","text":"Deep"}]}]}]),
        );
        let after = to(&before, "blank");
        assert!(after.element("e-rail").is_some(), "a line ends on it");
        let title = after.element("t").unwrap();
        assert_eq!(
            (&title.style["size"], &title.style["font"]),
            (&json!("title"), &json!("heading"))
        );
        let Body::Group { children } = &after.element("g").unwrap().body else { panic!("a group") };
        assert_eq!(children[0].id, "lost");
        assert!(children[0].place.own_box().unwrap().h > 0.0, "it shows again");
        let Body::Group { children } = &children[1].body else { panic!("a group in it") };
        assert!(children[0].place.own_box().is_some());
        // A cover's subtitle nobody wrote is not asked for on a slide that does without.
        let cover = to(&slide("title-only", json!([])), "cover");
        assert!(cover.elements.iter().any(|e| e.place.zone() == Some("lede")));
        assert!(!to(&cover, "exhibit").elements.iter().any(|e| e.place.zone() == Some("lede")));
    }

    #[test]
    fn a_title_comes_back_and_words_keep_their_kind() {
        let title = |s: &Slide| s.elements.iter().filter(|e| names(e, "title")).count();
        let before = slide(
            "exhibit",
            serde_json::json!([{"id":"t","zone":"title","type":"text","text":"Claims **wait**"}]),
        );
        let blank = to(&before, "blank");
        let Body::Text { text } = &blank.elements[0].body else { panic!("a text") };
        assert_eq!(text, "**Claims wait**");
        let back = to(&blank, "exhibit");
        assert_eq!(back.elements[0], before.elements[0], "as it was");
        assert_eq!(title(&back), 1);
        // What a person made bold stays bold.
        let body = |text: &str| {
            slide("exhibit", json!([{"id":"b","zone":"main","type":"text","text":text}]))
        };
        let mut left = to(&body("Hello"), "blank");
        left.elements[0].body = Body::Text { text: "**Hello**".into() };
        assert_eq!(to(&left, "exhibit").elements[0], body("**Hello**").elements[0]);
        // Also when the brand changed in between.
        let (layouts, mut brand) = (neutral_layouts(), Theme::neutral());
        brand.roles.get_mut("title").unwrap().color = "accent".into();
        let layout = |name| named(&layouts, name);
        let back = relayout(&blank, layout("blank"), layout("exhibit").unwrap(), &brand);
        assert_eq!(back.elements[0], before.elements[0]);
        // In another layout it is that one's title, and once moved it stays put.
        assert_eq!(to(&blank, "cover").elements[0].place, before.elements[0].place);
        let mut moved = blank.clone();
        moved.elements[0].place.put(Rect { x: 1.0, y: 5.0, w: 6.0, h: 1.0 });
        let moved = to(&to(&moved, "quote"), "exhibit");
        assert_eq!(moved.title(), Some("**Claims wait**"));
        assert_eq!((title(&moved), moved.elements[0].place.own_box().unwrap().y), (1, 5.0));
        // What a person changed in the meantime stays changed.
        let mut edited = blank.clone();
        edited.elements[0].body = Body::Text { text: "Claims move".into() };
        edited.elements[0].style.insert("color".into(), json!("accent"));
        let edited = to(&edited, "exhibit").elements[0].clone();
        assert_eq!(
            (edited.text(), &edited.style["color"]),
            (Some("Claims move"), &json!("accent"))
        );
        assert!(!edited.style.contains_key("size"));
        // In a group too, and dragged somewhere else.
        let grouped = slide(
            "exhibit",
            serde_json::json!([{"id":"g","box":{"x":1.0,"y":1.0,"w":6.0,"h":1.0},"type":"group","children":[
                {"id":"t","zone":"title","type":"text","text":"Claims wait"}]}]),
        );
        let moved = to(&grouped, "two-by-two");
        assert_eq!((title(&moved), moved.title()), (1, grouped.title()));

        // Who said it is small print, not the statement.
        let quote = slide(
            "quote",
            serde_json::json!([
                {"id":"q","zone":"quote","type":"text","text":"It took nine days."},
                {"id":"w","zone":"title","type":"text","text":"A customer"}]),
        );
        let said = to(&quote, "statement");
        assert_eq!(said.element("q").unwrap().place.zone(), Some("title"));
        assert_eq!(said.element("w").unwrap().place.zone(), Some("lede"));
        let asked = to(&to(&quote, "blank"), "exhibit");
        assert!(!asked.elements[..2].iter().any(|e| names(e, "title") && e.id == "w"));
        let divider = to(&quote, "divider");
        assert_eq!(divider.elements.iter().filter(|e| names(e, "title")).count(), 1);
        assert!(!names(divider.element("w").unwrap(), "title"));
        assert_eq!(to(&before, "quote").elements[0].place.zone(), Some("quote"));

        // Text is not put where the picture goes, and a shape's words stay as large.
        let two = slide(
            "two-exhibits",
            serde_json::json!([
                {"id":"l","zone":"left","type":"text","text":"Left"},
                {"id":"r","zone":"right","type":"text","text":"Right"}]),
        );
        let beside = to(&two, "picture-left");
        assert!(!beside.elements[..2].iter().any(|e| e.place.zone() == Some("picture")));
        let card = slide(
            "scorecard",
            serde_json::json!([{"id":"n","zone":"first-number","type":"shape","shape":"rect","text":"42%"}]),
        );
        let n = to(&card, "exhibit").elements[0].clone();
        assert!(n.style.contains_key("size") && !n.style.contains_key("color"), "{:?}", n.style);
    }

    #[test]
    fn only_boxes_nobody_wrote_in_are_hints() {
        let cover = slide(
            "cover",
            serde_json::json!([
                {"id":"t","zone":"title","type":"text","text":"Title"},
                {"id":"l","zone":"lede","type":"placeholder","text":"Subtitle"},
                {"id":"o","zone":"first-head","type":"placeholder","text":"First head"},
                {"id":"w","zone":"main","type":"placeholder","text":"Text","waived":true},
                {"id":"m","zone":"main","type":"placeholder","text":"Hours from finance"},
                {"id":"j","zone":"rail","type":"placeholder","text":"What it means"},
                {"id":"c","type":"connector","from":{"element":"j"},"to":{"x":1,"y":1}}]),
        );
        assert_eq!(hints(&cover), ["l", "o"]);
    }
}
