//! A brand pack drafted from a PowerPoint file, such as a template or a past deck: its colours,
//! fonts, title style and layouts, and the file itself without its slides for exports to start from.
//! What a file cannot say, such as when to pick a layout, is left for whoever finishes the draft.

use std::collections::HashSet;

use deck_inputs::package::{all, attr, child, parse};
use deck_model::layout::{PAGE_H, PAGE_W, Theme, contrast, role_style};
use deck_model::model::Rect;
use deck_model::pack::Pack;
use roxmltree::Node;
use serde_json::{Map, Value, json};

use crate::media;
use crate::pptx::write;
use crate::pptx_look::{Ground, Look};
use crate::pptx_template::{Template, TemplateLayout};

/// The files of a drafted pack.
pub struct Draft {
    /// `pack.json`.
    pub pack: Value,
    /// `tokens.json`.
    pub tokens: Value,
    /// `template.pptx`, when the file's slides are as large as those of a deck.
    pub template: Option<Vec<u8>>,
    /// What to look over, as plain sentences.
    pub notes: Vec<String>,
}

/// A zone of a layout: its name, its role and its place.
type Zone = (String, &'static str, Rect);

/// Draft a pack from a `.pptx` or `.potx`, or say what is wrong with the file.
pub fn draft(bytes: &[u8], name: &str, label: &str) -> Result<Draft, String> {
    let mut template = Template::of_any_size(bytes)?;
    template.tell_apart()?;
    let mut notes = Vec::new();
    let text = |part: &str| -> Result<String, String> {
        let bytes = template.base.parts.get(part).map(|(bytes, _)| bytes.clone());
        String::from_utf8(bytes.unwrap_or_default()).map_err(|_| format!("has a damaged `{part}`"))
    };
    let master = text(&template.base.masters[0].0)?;
    let master = parse(&master)?;
    let theme = text(&template.base.theme)?;
    let theme = parse(&theme)?;
    let look = Look::read(theme.root_element(), master.root_element());

    let mut colors = Map::new();
    colors.insert("$type".into(), json!("color"));
    let mut add = |role: &str, from: &str| {
        let hex = look.color(from)?;
        colors.insert(role.into(), json!({ "$value": hex }));
        Some(hex.to_string())
    };
    let ink = add("text", "tx1");
    let named = add("background", "bg1").unwrap_or_else(|| "#ffffff".into());
    let accent = add("accent", "accent1");
    // The master may have another background than the one its colours name.
    let page = match look.ground(master.root_element()) {
        Some(Ground::Color(own)) => own,
        _ => named,
    };
    colors.insert("background".into(), json!({ "$value": page }));
    for (what, color) in [("text", ink), ("accent", accent)] {
        if let Some(color) = color.filter(|color| contrast(color, &page) < 3.0) {
            notes.push(format!(
                "The {what} color {color} is hard to read on the page {page}; choose a stronger one."
            ));
        }
    }
    let series: Map<String, Value> = (1..=6)
        .filter_map(|n| {
            Some((n.to_string(), json!({ "$value": look.color(&format!("accent{n}"))? })))
        })
        .collect();
    if !series.is_empty() {
        colors.insert("series".into(), Value::Object(series));
    }

    let mut pack = json!({ "deckPack": 1, "name": name, "label": label, "version": "0.1.0" });
    let fonts: Map<String, Value> = [("heading", "majorFont"), ("body", "minorFont")]
        .into_iter()
        .filter_map(|(key, kind)| Some((key.to_string(), json!(font(theme.root_element(), kind)?))))
        .collect();
    if !fonts.is_empty() {
        pack["fonts"] = Value::Object(fonts);
    }
    let cover = template.layouts.iter().find(|l| l.kind == "title");
    let cover = cover.map(|l| text(&l.part)).transpose()?;
    let cover = cover.as_deref().map(parse).transpose()?;
    let cover = cover.as_ref().map(|c| c.root_element());
    title_styles(master.root_element(), cover, &look, template.page, &mut pack, &mut notes);

    let mut names = HashSet::new();
    let list: Vec<Value> =
        template.layouts.iter().filter_map(|l| layout(l, template.page, &mut names)).collect();
    if list.is_empty() {
        notes.push(
            "Its layouts have no places for content, so the pack has the neutral ones.".into(),
        );
    } else {
        pack["layouts"] = json!(list);
        notes.push(
            "The `use` of each layout is a guess from its shape; say when to pick it, and remove those nobody should."
                .into(),
        );
    }

    // Another background than the page: a picture, a pattern or a colour.
    let page = Ground::Color(page);
    let apart = template.layouts.iter().filter(|l| l.ground.as_ref().is_some_and(|g| *g != page));
    let apart: Vec<String> = apart.map(|l| format!("\"{}\"", l.name)).collect();
    if !apart.is_empty() {
        notes.push(format!(
            "These layouts have a background of their own, which exports show and the canvas does not: {}. Look over text on them in an exported file.",
            apart.join(", ")
        ));
    }

    let tokens = json!({ "color": colors });
    let read = |pack: &Value| {
        Pack::read(&pack.to_string(), Some(&tokens.to_string()))
            .map_err(|why| format!("gives a pack that cannot be used: {}", why.join(" ")))
    };
    let theme = read(&pack)?.theme;
    for (role, what) in [("title", "titles"), ("cover-title", "titles of covers and sections")] {
        let color = role_style(&theme, role).color;
        if contrast(&color, &theme.background) < 3.0 {
            pack["roles"][role]["color"] = json!("text");
            notes.push(format!(
                "The {what} are {color} in the file, which cannot be read on the page {}, so they are in the color of text here.",
                theme.background
            ));
        }
    }
    read(&pack)?;

    let blank = if template.fits() {
        let written =
            write(label, None, &Theme::neutral(), &[], Some(&template), &[], media::none());
        Some(written.map_err(|e| format!("could not be written without its slides: {e}"))?.bytes)
    } else {
        let (w, h) = template.page;
        notes.push(format!(
            "Its slides are {w:.2} by {h:.2} inches, so the layouts were fitted to {PAGE_W:.2} by {PAGE_H:.2} and exports do not start from it. Set its slide size to widescreen and draft again to change that."
        ));
        None
    };
    Ok(Draft { pack, tokens, template: blank, notes })
}

/// The theme's font for headings (`majorFont`) or for the rest (`minorFont`).
fn font(theme: Node, kind: &str) -> Option<String> {
    let face = child(all(theme, kind).next()?, "latin").and_then(|l| attr(l, "typeface"))?;
    Some(face.trim().to_string()).filter(|f| !f.is_empty() && !f.starts_with('+'))
}

/// The titles of a master, and those of its first slide where they differ, as the pack has them.
fn title_styles(
    master: Node,
    cover: Option<Node>,
    look: &Look,
    page: (f64, f64),
    pack: &mut Value,
    notes: &mut Vec<String>,
) {
    // Its boxes grow to the size of a deck's slides, and so does its type.
    let grown = (PAGE_W / page.0).min(PAGE_H / page.1);
    let size = |style: Option<Node>| {
        let size = attr(child(style?, "defRPr")?, "sz")?.parse::<f64>().ok()? / 100.0;
        Some((size * grown * 2.0).round() / 2.0)
    };
    let base = all(master, "titleStyle").next().and_then(|s| child(s, "lvl1pPr"));
    let mut title = Map::from_iter([("bold".to_string(), json!(false))]);
    let mut face = title_style(base, look, &mut title);
    let (own, anchor) = title_holder(master).unwrap_or_default();
    face = title_style(own, look, &mut title).or(face);
    if let Some(face) = &face {
        pack["fonts"]["heading"] = json!(face);
    }
    title.extend(anchored(anchor));
    let set = size(own).or_else(|| size(base)).filter(|s| (16.0..=44.0).contains(s));
    if let Some(size) = set {
        pack["sizes"] = json!({ "title": size });
    }
    let mut first = title.clone();
    if let Some((own, anchor)) = cover.and_then(title_holder) {
        // A pack has one font for headings, so one for the cover alone is only told.
        let other = title_style(own, look, &mut first).filter(|own| Some(own) != face.as_ref());
        notes.extend(other.map(|own| {
            format!("The cover's title is in `{own}` in the file, and in the pack's font for headings here.")
        }));
        first.extend(anchored(anchor));
        let set = size(own).filter(|s| (20.0..=66.0).contains(s));
        first.extend(set.map(|size| ("size".to_string(), json!(size))));
    }
    pack["roles"] = json!({ "title": title, "cover-title": first });
}

/// The title of a master or layout: how it styles the first level of its text, and its anchor.
fn title_holder<'a, 'i: 'a>(of: Node<'a, 'i>) -> Option<(Option<Node<'a, 'i>>, Option<&'a str>)> {
    let shape = all(of, "sp").find(|s| {
        let kind = all(*s, "ph").next().and_then(|ph| attr(ph, "type"));
        matches!(kind, Some("title" | "ctrTitle"))
    })?;
    let own = all(shape, "lstStyle").next().and_then(|s| child(s, "lvl1pPr"));
    Some((own, all(shape, "bodyPr").next().and_then(|b| attr(b, "anchor"))))
}

fn anchored(anchor: Option<&str>) -> Option<(String, Value)> {
    let to = match anchor? {
        "t" => "top",
        "ctr" => "middle",
        "b" => "bottom",
        _ => return None,
    };
    Some(("anchor".into(), json!(to)))
}

/// What a level of text sets of a title's look. Returns the font it names outright, if it does.
fn title_style(style: Option<Node>, look: &Look, title: &mut Map<String, Value>) -> Option<String> {
    let mut face_of = None;
    let style = style?;
    let mut set = |key: &str, value: Value| title.insert(key.into(), value);
    match attr(style, "algn") {
        Some("ctr") => set("align", json!("center")),
        Some("r") => set("align", json!("right")),
        Some("l") => set("align", json!("left")),
        _ => None,
    };
    let run = child(style, "defRPr")?;
    if let Some(bold) = attr(run, "b") {
        set("bold", json!(["1", "true"].contains(&bold)));
    }
    if let Some(fill) = child(run, "solidFill") {
        let named = child(fill, "schemeClr").filter(|c| !c.has_children());
        let token = match named.and_then(|c| attr(c, "val")) {
            Some("tx1") => Some("text".to_string()),
            Some("accent1") => Some("accent".into()),
            Some(name) if name.starts_with("accent") => Some(name.replace("accent", "series-")),
            _ => look.fill(fill),
        };
        if let Some(token) = token {
            set("color", json!(token));
        }
    }
    match child(run, "latin").and_then(|l| attr(l, "typeface")).map(str::trim) {
        Some("+mn-lt") => {
            set("font", json!("body"));
        }
        Some("+mj-lt") => {
            set("font", json!("heading"));
        }
        Some(face) if !face.is_empty() && !face.starts_with('+') => {
            set("font", json!("heading"));
            face_of = Some(face.to_string());
        }
        _ => {}
    }
    face_of
}

/// A layout of the file as one of a pack. None when nothing can be put on it.
fn layout(from: &TemplateLayout, page: (f64, f64), names: &mut HashSet<String>) -> Option<Value> {
    // Text that runs down the page is not written here.
    if from.kind.to_lowercase().contains("vert") {
        return None;
    }
    let scale = (PAGE_W / page.0, PAGE_H / page.1);
    let place = |r: &Rect| {
        let (x, y) = ((r.x * scale.0).clamp(0.0, PAGE_W), (r.y * scale.1).clamp(0.0, PAGE_H));
        let (w, h) =
            (r.w * scale.0 + (r.x * scale.0).min(0.0), r.h * scale.1 + (r.y * scale.1).min(0.0));
        let round = |v: f64| (v * 100.0).floor() / 100.0;
        let rect = Rect {
            x: round(x),
            y: round(y),
            w: round(w.min(PAGE_W - x)),
            h: round(h.min(PAGE_H - y)),
        };
        (rect.w >= 0.3 && rect.h >= 0.15).then_some(rect)
    };
    let title = from.holders.iter().find(|h| h.title).and_then(|h| place(h.rect.as_ref()?));
    let rest = from.holders.iter().filter(|h| !h.title);
    let rest: Vec<(&str, Rect)> =
        rest.filter_map(|h| Some((&*h.kind, place(h.rect.as_ref()?)?))).collect();
    let opens = ["title", "secHead"].contains(&&*from.kind);
    let mut zones: Vec<Zone> = Vec::new();
    zones.extend(title.map(|r| ("title".into(), if opens { "cover-title" } else { "title" }, r)));
    if opens {
        // The line under the title, never the place of a picture.
        let is = |wanted: &str| rest.iter().position(|(kind, _)| *kind == wanted);
        let lede = is("subTitle").or_else(|| is("body"));
        zones.extend(lede.map(|at| ("lede".into(), "lede", rest[at].1)));
        let others = rest.iter().enumerate().filter(|(at, _)| Some(*at) != lede);
        zones.extend(others.zip(2..).map(|((_, (_, r)), n)| (format!("text-{n}"), "body", *r)));
    } else {
        let rest = rest.into_iter().map(|(kind, r)| (kind == "subTitle", r)).collect();
        content(title.as_ref(), rest, &mut zones);
    }
    let only = from.kind == "titleOnly";
    if let Some(t) = title.filter(|_| only && !zones.iter().any(|z| z.1 == "body")) {
        // The free space under the title, or over one at the foot of the slide, is where the
        // content goes.
        let under = t.y + t.h + 0.2;
        let (mut y, mut end) = if 6.75 - under >= 1.0 { (under, 6.75) } else { (0.45, t.y - 0.2) };
        // It keeps clear of a line under the title, a footnote and the like.
        let middle = (y + end) / 2.0;
        for (_, _, r) in zones.iter().filter(|z| z.0 != "title") {
            if r.y >= end || r.y + r.h <= y {
                continue;
            }
            if r.y + r.h / 2.0 < middle {
                y = y.max(r.y + r.h + 0.1);
            } else {
                end = end.min(r.y - 0.1);
            }
        }
        if end - y >= 1.0 {
            zones.push(("main".into(), "body", Rect { x: t.x, y, w: t.w, h: end - y }));
        }
    }
    if zones.is_empty() {
        return None;
    }

    let known = match &*from.kind {
        "title" if title.is_some() => Some("cover"),
        "titleOnly" if title.is_some() && zones.iter().any(|z| z.0 == "main") => Some("title-only"),
        _ => None,
    };
    let own = slug(&from.name);
    // A pack's own `cover`, `title-only` and `blank` have to be what new slides expect of them.
    let own =
        if ["cover", "title-only", "blank"].contains(&&*own) { format!("{own}-2") } else { own };
    let first = known.map_or(own.clone(), String::from);
    let mut name = if names.contains(&first) { own } else { first };
    let stem = if name.is_empty() { "layout".to_string() } else { name.clone() };
    let mut n = 1;
    while name.is_empty() || names.contains(&name) {
        n += 1;
        name = format!("{stem}-{n}");
    }
    names.insert(name.clone());

    let purpose = match (&*from.kind, zones.iter().filter(|z| z.1 == "body").count()) {
        ("title", _) => "The first slide, with the title of the deck.".to_string(),
        ("secHead", _) => "The start of a section.".into(),
        ("titleOnly", _) => "A title over free space, for a drawing or an exhibit.".into(),
        (_, 0) => "A slide with little on it, such as a statement.".into(),
        (_, 1) => "One exhibit or text under the title.".into(),
        (_, n) => format!("{n} exhibits or texts that belong together."),
    };
    let zones: Vec<Value> = zones
        .iter()
        .map(|(name, role, r)| json!({ "name": name, "role": role, "rect": [r.x, r.y, r.w, r.h] }))
        .collect();
    let label = if from.name.trim().is_empty() { &name } else { from.name.trim() };
    let mut out = json!({ "name": name, "label": label, "use": purpose, "zones": zones });
    if opens || title.is_none() {
        out["plain"] = json!(true);
    }
    Some(out)
}

/// Whether a box is level with this stretch of the page, for more than a hair of it.
fn beside(a: &Rect, from: f64, to: f64) -> bool {
    let both = (a.y + a.h).min(to) - a.y.max(from);
    both > 0.2 * a.h.min(to - from)
}

/// Boxes in rows from the top, each from the left.
fn in_rows(mut boxes: Vec<Rect>) -> Vec<Rect> {
    boxes.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut out: Vec<Rect> = Vec::new();
    while let Some(first) = boxes.first().copied() {
        let level = |r: &Rect| beside(r, first.y, first.y + first.h);
        let (mut row, rest): (Vec<Rect>, Vec<Rect>) = boxes.into_iter().partition(level);
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        out.extend(row);
        boxes = rest;
    }
    out
}

/// Name the places for content the way the neutral layouts do, so a slide keeps its content when its
/// deck changes pack.
fn content(title: Option<&Rect>, rest: Vec<(bool, Rect)>, zones: &mut Vec<Zone>) {
    let mut bodies: Vec<Rect> = Vec::new();
    let mut short: Vec<Rect> = Vec::new();
    for (sub, r) in rest {
        let under = title.is_some_and(|t| r.y >= t.y && r.y - (t.y + t.h) < 0.4);
        let taken = zones.iter().any(|z| z.0 == "lede");
        if !taken && (sub || (r.h <= 0.7 && r.w > PAGE_W * 0.6 && under)) {
            zones.push(("lede".into(), "lede", r));
        } else if r.h <= 0.6 && r.y > 6.2 && !zones.iter().any(|z| z.0 == "footnote") {
            zones.push(("footnote".into(), "small", r));
        } else if r.h <= 0.9 {
            short.push(r);
        } else {
            bodies.push(r);
        }
    }
    let bodies = in_rows(bodies);
    let short = in_rows(short);
    let beside = |a: &Rect, b: &Rect| beside(a, b.y, b.y + b.h);
    let names: Vec<String> = match &bodies[..] {
        [_] => vec!["main".into()],
        [a, b] if !beside(a, b) => vec!["top".into(), "bottom".into()],
        [a, b] if a.w > b.w * 1.4 => vec!["main".into(), "rail".into()],
        [a, b] if b.w > a.w * 1.4 => vec!["rail".into(), "main".into()],
        [_, _] => vec!["left".into(), "right".into()],
        [a, b, c, d] if beside(a, b) && beside(c, d) && !beside(a, c) => {
            ["top-left", "top-right", "bottom-left", "bottom-right"].map(String::from).into()
        }
        all if all.len() <= 4 && all.iter().all(|r| beside(&all[0], r)) => {
            let row = ["first", "second", "third", "fourth"];
            row[..all.len()].iter().map(ToString::to_string).collect()
        }
        all => (1..=all.len())
            .map(|n| if n == 1 { "main".into() } else { format!("text-{n}") })
            .collect(),
    };
    let mut loose = 0;
    for r in short {
        let over = bodies.iter().position(|b| {
            let gap = b.y - (r.y + r.h);
            (-0.1..0.4).contains(&gap) && (b.x - r.x).abs() < 0.3
        });
        let head =
            over.map(|i| format!("{}-head", names[i])).filter(|n| !zones.iter().any(|z| z.0 == *n));
        zones.push(match head {
            Some(name) => (name, "heading", r),
            None => {
                loose += 1;
                (format!("label-{loose}"), "label", r)
            }
        });
    }
    zones.extend(names.into_iter().zip(bodies).map(|(name, r)| (name, "body", r)));
}

/// A name in lowercase letters, digits and hyphens.
fn slug(name: &str) -> String {
    let lower = name.to_lowercase();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    words
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(40)
        .collect::<String>()
        .trim_matches('-')
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pptx_template::{Holder, tests::brand};
    use deck_model::layout::neutral_layouts;

    fn read(draft: &Draft) -> Pack {
        Pack::read(&draft.pack.to_string(), Some(&draft.tokens.to_string())).unwrap()
    }

    /// A part whose placeholders leave their look to the master's styles.
    fn plain(text: &str) -> String {
        let mut parts = text.split("<a:lstStyle>");
        let first = parts.next().unwrap().to_string();
        parts.fold(first, |out, part| out + part.split_once("</a:lstStyle>").unwrap().1)
    }

    #[test]
    fn a_draft_is_a_pack_with_the_look_and_layouts_of_the_file() {
        let made = draft(&brand(|_, text| text), "lark", "Larkspur").unwrap();
        let (pack, neutral) = (read(&made), Pack::neutral());
        assert_eq!((&*pack.name, &*pack.label), ("lark", "Larkspur"));
        assert_eq!(pack.theme.accent, neutral.theme.accent);
        assert_eq!(pack.theme.series, neutral.theme.series);
        assert_eq!(pack.theme.heading_font, neutral.theme.heading_font);
        assert_eq!(pack.theme.size("title"), neutral.theme.size("title"));
        // The names of the zones are the ones the neutral layouts use, in the same places.
        for name in ["two-columns", "four-exhibits", "exhibit-rail"] {
            let label = &neutral.layout(name).unwrap().label;
            let own = pack.layouts.iter().find(|l| {
                l.label == *label || (name == "exhibit-rail" && l.label == "EXHIBIT - with rail")
            });
            let own = own.unwrap_or_else(|| panic!("{name}: {:?}", made.pack["layouts"]));
            for zone in neutral.layout(name).unwrap().zones.iter().filter(|z| z.role == "body") {
                let same = own.zone(&zone.name).unwrap_or_else(|| panic!("{name} {}", zone.name));
                assert!((same.rect.x - zone.rect.x).abs() < 0.02, "{name} {}", zone.name);
            }
        }
        // The template has no slides, and can be used.
        let template = made.template.unwrap();
        assert!(Template::read(&template).is_ok());
        let parts = crate::zip::tests::entries(&template);
        assert!(!parts.iter().any(|(name, _)| name.starts_with("ppt/slides/")));
    }

    #[test]
    fn a_file_with_smaller_slides_gives_its_look_but_no_template() {
        let small = brand(|name, text| match name {
            "ppt/presentation.xml" => text.replace(
                "sldSz cx=\"12191695\" cy=\"6858000\"",
                "sldSz cx=\"9144000\" cy=\"5143500\"",
            ),
            _ => text,
        });
        let made = draft(&small, "lark", "Larkspur").unwrap();
        assert!(made.template.is_none());
        assert!(
            made.notes.iter().any(|n| n.contains("10.00 by 5.62") || n.contains("10.00 by 5.63")),
            "{:?}",
            made.notes
        );
        read(&made);
        assert!(draft(b"no", "lark", "Larkspur").err().unwrap().contains("not an Office file"));
    }

    #[test]
    fn names_are_plain() {
        assert_eq!(slug("1_Title & Two  Content"), "1-title-two-content");
        assert_eq!(slug("標題"), "");
    }

    #[test]
    fn rows_are_read_from_the_left_and_free_space_keeps_clear() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let (left, right) = (rect(0.6, 1.26, 5.0, 4.0), rect(7.0, 1.24, 5.0, 4.0));
        assert_eq!(in_rows(vec![right, left]), [left, right]);
        let holder = |kind: &str, r: Rect| Holder {
            tag: String::new(),
            kind: kind.into(),
            title: kind == "title",
            rect: Some(r),
        };
        let only = TemplateLayout {
            part: String::new(),
            name: "Title Only".into(),
            kind: "titleOnly".into(),
            holders: vec![
                holder("title", rect(0.6, 0.5, 12.0, 0.85)),
                holder("subTitle", rect(0.6, 1.4, 12.0, 0.5)),
                holder("body", rect(0.6, 6.4, 12.0, 0.3)),
            ],
            running: Vec::new(),
            ground: None,
        };
        let made = layout(&only, (PAGE_W, PAGE_H), &mut HashSet::new()).unwrap();
        let zones = made["zones"].as_array().unwrap();
        let main = &zones.iter().find(|z| z["name"] == "main").unwrap()["rect"];
        let at = |i: usize| main[i].as_f64().unwrap();
        assert!(at(1) >= 1.99 && at(1) + at(3) <= 6.31, "{main}");
    }

    #[test]
    fn titles_and_the_page_are_as_the_master_draws_them() {
        let made = brand(|name, text| match name {
            "ppt/slideLayouts/slideLayout1.xml" => {
                plain(&text).replace("<p:sldLayout ", "<p:sldLayout type=\"title\" ")
            }
            "ppt/slideMasters/slideMaster1.xml" => {
                let text = plain(&text);
                let (head, style) = text.split_once("<p:titleStyle>").unwrap();
                let own = "<p:titleStyle><a:lvl1pPr algn=\"ctr\"><a:defRPr sz=\"3000\"><a:solidFill><a:schemeClr val=\"lt1\"/></a:solidFill><a:latin typeface=\"Lark Serif\"/></a:defRPr></a:lvl1pPr>";
                let rest = style.split_once("</a:lvl1pPr>").unwrap().1;
                let from = head.find("<p:bg>").unwrap();
                let to = head.find("</p:bg>").unwrap();
                let ground = "<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"102040\"/></a:solidFill><a:effectLst/></p:bgPr>";
                format!("{}{ground}{}{own}{rest}", &head[..from], &head[to..])
            }
            _ => text,
        });
        let made = draft(&made, "lark", "Larkspur").unwrap();
        let pack = read(&made);
        assert_eq!(pack.theme.background, "#102040");
        assert!(made.notes.iter().any(|n| n.contains("text color")), "{:?}", made.notes);
        assert!(!made.notes.iter().any(|n| n.contains("background of their own")));
        for role in ["title", "cover-title"] {
            let title = &made.pack["roles"][role];
            assert!(!made.notes.iter().any(|n| n.starts_with("The titles are")));
            assert_eq!((&title["align"], &title["bold"]), (&json!("center"), &json!(false)));
            assert_eq!(title["color"], json!(Pack::neutral().theme.background));
        }
        assert_eq!(pack.theme.heading_font, "Lark Serif");
    }

    #[test]
    fn a_cover_of_its_own_does_not_change_the_other_slides() {
        let own = "<a:lstStyle><a:lvl1pPr><a:defRPr><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill><a:latin typeface=\"Lark Display\"/></a:defRPr></a:lvl1pPr></a:lstStyle>";
        let made = brand(|name, text| match name {
            "ppt/slideLayouts/slideLayout1.xml" => {
                let (first, rest) = text.split_once("<a:lstStyle>").unwrap();
                let rest = rest.split_once("</a:lstStyle>").unwrap().1;
                format!("{first}{own}{rest}")
                    .replace("<p:sldLayout ", "<p:sldLayout type=\"title\" ")
            }
            _ => text,
        });
        let made = draft(&made, "lark", "Larkspur").unwrap();
        assert_eq!(read(&made).theme.heading_font, Pack::neutral().theme.heading_font);
        assert_eq!(made.pack["roles"]["cover-title"]["color"], "text");
        for told in ["`Lark Display`", "titles of covers and sections are #ffffff"] {
            assert!(made.notes.iter().any(|n| n.contains(told)), "{told}: {:?}", made.notes);
        }
    }

    #[test]
    fn what_is_unusual_in_a_file_is_kept_or_told() {
        let odd = brand(|name, text| {
            match name {
            "ppt/slideMasters/slideMaster1.xml" => {
                let text = plain(&text);
                let at = text.find("<p:titleStyle>").unwrap();
                let (head, style) = text.split_at(at);
                let from = style.find("<a:srgbClr val=\"").unwrap() + 16;
                format!("{head}{}123456{}", &style[..from], &style[from + 6..])
            }
            // The cover, on a dark page.
            "ppt/slideLayouts/slideLayout1.xml" => text.replacen(
                "<p:spTree>",
                "<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"102040\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>",
                1,
            ),
            // One whose title is at the foot of the slide.
            "ppt/slideLayouts/slideLayout2.xml" => {
                let holder = text.find("type=\"title\"").unwrap();
                let from = holder + text[holder..].find("<a:off ").unwrap();
                let to = from + text[from..].find("</a:xfrm>").unwrap();
                format!(
                    "{}<a:off x=\"548640\" y=\"6217920\"/><a:ext cx=\"9144000\" cy=\"548640\"/>{}",
                    &text[..from],
                    &text[to..]
                )
                .replace("<p:sldLayout ", "<p:sldLayout type=\"titleOnly\" ")
            }
            "ppt/slideLayouts/slideLayout4.xml" | "ppt/slideLayouts/slideLayout5.xml" => {
                let from = text.find("<p:cSld name=\"").unwrap() + 14;
                let to = from + text[from..].find('"').unwrap();
                format!("{}Same{}", &text[..from], &text[to..])
            }
            _ => text,
        }
        });
        let made = draft(&odd, "lark", "Larkspur").unwrap();
        let pack = read(&made);
        assert_eq!(made.pack["roles"]["title"]["color"], "#123456");
        let cover = &neutral_layouts()[0].label;
        let told = made.notes.iter().find(|n| n.contains("background of their own")).unwrap();
        assert!(told.contains(&format!("\"{cover}\"")) && !told.contains("Same"), "{told}");
        let foot = pack.layout("title-only").unwrap();
        let (title, main) = (foot.zone("title").unwrap().rect, foot.zone("main").unwrap().rect);
        assert!(main.h > 4.0 && main.y + main.h < title.y, "{main:?}");
        // Two layouts of one name are told apart in the pack and in the template alike.
        let template = Template::read(made.template.as_ref().unwrap()).unwrap();
        for label in ["Same", "Same 2"] {
            assert_eq!(pack.layouts.iter().filter(|l| l.label == label).count(), 1, "{label}");
            assert_eq!(template.layouts.iter().filter(|l| l.name == label).count(), 1, "{label}");
        }
    }
}
