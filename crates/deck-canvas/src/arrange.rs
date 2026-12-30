//! Claude's tools that work on several elements at once: `arrange` moves, sizes, lines up, spaces,
//! orders and groups elements of a slide where they are drawn, and `restyle` changes named styles
//! on many elements, across slides, as one change to take or leave.

use std::collections::BTreeMap;
use std::sync::Arc;

use canvas_engine::tools::arg_opt_str;
use canvas_engine::{Engine, ToolError, ToolOutput, ToolSpec, doc_key};
use deck_model::layout::{ItemKind, PAGE_H, PAGE_W, Scene, group, settle_beside, ungroup};
use deck_model::model::{End, Rect};
use deck_model::web::file::PX;
use deck_model::web::{file, style};
use deck_model::{Body, Element, Place, Slide};
use serde_json::{Value, json};

use crate::build::{change, check_slide, names};
use crate::live;
use crate::module::{DeckModule, KIND, deck_path, path_schema, random};
use crate::suggest::{self, Kind, with_route, with_version};
use crate::versions::{Target, map_forward};

pub fn specs() -> Vec<ToolSpec> {
    let point = json!({
        "type": "object",
        "properties": { "x": { "type": "number" }, "y": { "type": "number" } }
    });
    vec![
        ToolSpec::new(
            "arrange",
            "Move, size, line up, space out, order or group elements of a slide, whatever puts them where they are now. Several can go in one call, done in the order of the arguments here. An element of a row or grid that is moved leaves its room free, unless `close_gap`. Pixels of the 1280 by 720 slide. Returns where each element is then.",
            with_version(json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slide": { "description": "The slide's id, number or title.", "type": ["string", "integer"] },
                    "elements": { "type": "array", "items": { "type": "string" }, "description": "The ids of the elements." },
                    "put_back": { "type": "boolean", "description": "true puts them back where the row, grid or zone has them." },
                    "size": { "type": "object", "properties": { "w": { "type": "number" }, "h": { "type": "number" } }, "description": "The size each gets." },
                    "to": { "description": "Where the top left corner of them all goes.", "type": "object", "properties": point["properties"] },
                    "by": { "description": "How far they move.", "type": "object", "properties": point["properties"] },
                    "align": { "type": "string", "enum": ["left", "center", "right", "top", "middle", "bottom"] },
                    "with": { "type": "string", "description": "What they line up with: an element's id, or `slide`. Without it, each other." },
                    "space": { "type": "string", "enum": ["across", "down"], "description": "Even gaps, in the order they stand in." },
                    "gap": { "type": "number", "description": "The gap for `space`. Without it, the outer two stay." },
                    "close_gap": { "type": "boolean", "description": "Whether the others of its row fill the room a moved element left." },
                    "order": { "type": "string", "enum": ["front", "back", "forward", "backward"], "description": "Drawing order; in a row, the place in it." },
                    "group": { "type": "boolean", "description": "true makes them one group, false takes groups apart." }
                },
                "required": ["path", "slide", "elements"]
            })),
        ),
        ToolSpec::new(
            "restyle",
            "Change styles on many elements at once, on any slides, as one change that the person takes or leaves whole. Picks elements that fit all that is given of `elements`, `type`, `zone`, `class` and `tag`; what comes from a class rule is better changed in the slide's `<style>`.",
            with_route(json!({
                "type": "object",
                "properties": {
                    "path": path_schema(),
                    "slides": { "type": "array", "items": { "type": ["string", "integer"] }, "description": "Ids or numbers. Without it, every slide." },
                    "elements": { "type": "array", "items": { "type": "string" } },
                    "type": { "type": "string", "description": "Such as text, shape, table, chart or box." },
                    "zone": { "type": "string" },
                    "class": { "type": "string" },
                    "tag": { "type": "string", "description": "Such as h1 or p." },
                    "set": { "type": "string", "description": "Styles as in a `style` attribute, such as `font-size: var(--body-sm); color: #1f4e79`. Also `anchor` (top, middle or bottom), and `line`, `weight` and `dash` of a line." },
                    "unset": { "type": "array", "items": { "type": "string" }, "description": "Names of styles to take off, so the class, layout or pack decides." }
                },
                "required": ["path"]
            })),
        ),
    ]
}

fn refuse(why: impl std::fmt::Display) -> ToolError {
    ToolError::new(format!("Nothing changed: {why}"))
}

impl DeckModule {
    pub(crate) async fn arrange_call(
        &self,
        engine: &Arc<Engine>,
        name: &str,
        args: &Value,
    ) -> Option<Result<ToolOutput, ToolError>> {
        match name {
            "arrange" => Some(self.arrange(engine, args).await),
            "restyle" => Some(self.restyle(engine, args).await),
            _ => None,
        }
    }

    async fn arrange(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let blocked = self.store().suggestions_problem(&path);
        let blocked = blocked.as_deref();
        let ask = Ask::read(args)?;
        // Where things are drawn is worked out before the change, on the slide it is made to.
        let (id, on, scene, start) = {
            let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
            let (id, _) = suggest::target(&files, &path, args.get("slide"))?;
            let route = suggest::route(&files, files.slides.get(&id), Kind::Change, args, blocked)?;
            let on = suggest::base_slide(&files, &id, &route)
                .ok_or_else(|| ToolError::new(format!("`{path}` has no slide `{id}`.")))?;
            let pack = self.pack(&files);
            let mut start = on.clone();
            ask.check(&start)?;
            if ask.put_back {
                start = put_back(&start, &ask.ids);
            }
            let scene = self.lay_out_slide(&path, &start, &pack).await;
            (id, on, scene, start)
        };
        let based_on = arg_opt_str(args, "based_on");
        let (landed, before) = change(&live, |txn, mut files| {
            let route = suggest::route(&files, files.slides.get(&id), Kind::Change, args, blocked)?;
            let current = suggest::base_slide(&files, &id, &route)
                .ok_or_else(|| ToolError::new(format!("`{path}` has no slide `{id}`.")))?;
            if current != on {
                return Err(refuse("the slide changed just now. Call the tool again."));
            }
            let layouts = &self.pack(&files).layouts;
            let now = deck_model::versions::version(&current);
            let t = Target {
                deck: &path,
                current: &current,
                live: files.slides.get(&id),
                made_on: suggest::made_on(&files, &id, &route),
                whole: false,
            };
            // Everything is moved from where it is now, so the change is always one to the slide as
            // it is. A version that was read before then only says that it was read.
            let slide = map_forward(&self.seen, t, based_on.map(|_| now.as_str()), |_| {
                ask.apply(start.clone(), &scene, layouts)
            })?;
            check_slide(&slide)?;
            if slide == current {
                return Err(ToolError::new("Nothing changed: they are there already."));
            }
            let landed = suggest::land_slide(txn, &mut files, slide, None, &route)?;
            Ok((landed, current))
        })?;
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        Ok(self.landed(&path, files, &id, landed, Some(Some(before))).await)
    }

    async fn restyle(&self, engine: &Arc<Engine>, args: &Value) -> Result<ToolOutput, ToolError> {
        let path = deck_path(args)?;
        let live = engine.docs.open(&doc_key(KIND, &path)).await?;
        let blocked = self.store().suggestions_problem(&path);
        let blocked = blocked.as_deref();
        let (set, bad) = style::read(arg_opt_str(args, "set").unwrap_or_default());
        if let Some(bad) = bad.first() {
            return Err(refuse(format!("`{bad}` is not a style.")));
        }
        let unset: Vec<String> = names(args, "unset")
            .iter()
            .map(|name| {
                // Its name in CSS is one for a file; the model may have another.
                let own = style::read(&format!("{name}: x")).0;
                let css = [("background", "fill"), ("background-color", "fill")];
                let css = css.iter().chain(&[
                    ("font-size", "size"),
                    ("font-family", "font"),
                    ("text-align", "align"),
                ]);
                let known = css.into_iter().find(|(css, _)| css == name).map(|(_, own)| *own);
                known.map(str::to_string).or(own.keys().next().cloned()).unwrap_or(name.clone())
            })
            .collect();
        if set.is_empty() && unset.is_empty() {
            return Err(refuse("give `set` or `unset`."));
        }
        let pick = Pick {
            elements: names(args, "elements"),
            kind: arg_opt_str(args, "type").map(str::to_string),
            zone: arg_opt_str(args, "zone").map(str::to_string),
            class: arg_opt_str(args, "class").map(str::to_string),
            tag: arg_opt_str(args, "tag").map(str::to_string),
        };
        if pick.is_empty() {
            return Err(refuse(
                "say which elements: `elements`, `type`, `zone`, `class` or `tag`.",
            ));
        }
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let mut within = Vec::new();
        for given in args.get("slides").and_then(Value::as_array).into_iter().flatten() {
            within.push(crate::build::slide_id(&files, &path, Some(given))?);
        }
        let reach: Vec<String> = files
            .deck
            .slides
            .iter()
            .filter(|id| within.is_empty() || within.contains(id))
            .filter(|id| files.slides.get(*id).is_some_and(|s| pick.on(s).next().is_some()))
            .cloned()
            .collect();
        if let Some(lost) = pick
            .elements
            .iter()
            .find(|id| !reach.iter().any(|s| files.slides[s].element(id).is_some()))
        {
            return Err(refuse(format!("there is no element `{lost}` that fits.")));
        }
        if reach.is_empty() {
            return Err(refuse("no element of those slides fits what was picked."));
        }
        let restyled = |slide: &Slide| {
            let mut slide = slide.clone();
            let ids: Vec<String> = pick.on(&slide).map(|e| e.id.clone()).collect();
            for id in &ids {
                if let Some(e) = slide.element_mut(id) {
                    e.style.retain(|key, _| !unset.contains(key));
                    e.style.extend(set.clone());
                }
            }
            slide
        };
        // What it does to each slide is laid out first, so a value that does not exist is refused.
        let mut found = Vec::new();
        for id in &reach {
            let slide = &files.slides[id];
            let n = files.deck.slides.iter().position(|s| s == id).map_or(0, |i| i + 1);
            let new = self.vet(&path, &files, Some(slide), &restyled(slide)).await?;
            found.extend(new.into_iter().map(|note| format!("Slide {n}: {note}")));
        }
        let (written, suggested) = change(&live, |txn, mut files| {
            suggest::land_batch(txn, &mut files, &reach, args, blocked, |bases| {
                let mut changed = Vec::new();
                for (id, slide) in bases {
                    let after = restyled(slide);
                    if after != *slide {
                        check_slide(&after)?;
                        *slide = after;
                        changed.push(id.clone());
                    }
                }
                Ok(changed)
            })
        })?;
        if written.is_empty() && suggested.is_empty() {
            return Err(refuse("they look like that already."));
        }
        let files = live::snapshot(live.doc()).map_err(|e| ToolError::new(e.0))?;
        let mut out = suggest::batch_report(&path, &files, &written, &suggested);
        let count: usize = reach.iter().map(|id| pick.on(&files.slides[id]).count()).sum();
        out["elements"] = json!(count);
        if !found.is_empty() {
            out["problems"] = json!(found);
        }
        Ok(ToolOutput::json(out))
    }
}

/// Which elements a change is for: those that fit all that is given.
struct Pick {
    elements: Vec<String>,
    kind: Option<String>,
    zone: Option<String>,
    class: Option<String>,
    tag: Option<String>,
}

impl Pick {
    fn is_empty(&self) -> bool {
        self.elements.is_empty()
            && [&self.kind, &self.zone, &self.class, &self.tag].iter().all(|p| p.is_none())
    }

    fn on<'a>(&'a self, slide: &'a Slide) -> impl Iterator<Item = &'a Element> {
        let has = |e: &Element, class: &str| {
            e.class.as_deref().is_some_and(|c| c.split_whitespace().any(|c| c == class))
        };
        slide.all_elements().filter(move |e| {
            (self.elements.is_empty() || self.elements.contains(&e.id))
                && self.kind.as_deref().is_none_or(|k| e.body.kind() == k)
                && self.zone.as_deref().is_none_or(|z| e.place.zone() == Some(z))
                && self.tag.as_deref().is_none_or(|t| file::tag(e) == t)
                && self.class.as_deref().is_none_or(|name| has(e, name))
        })
    }
}

/// What a call to `arrange` asks for, in inches.
struct Ask {
    ids: Vec<String>,
    put_back: bool,
    size: (Option<f64>, Option<f64>),
    to: (Option<f64>, Option<f64>),
    by: (f64, f64),
    align: Option<String>,
    with: Option<String>,
    space: Option<String>,
    gap: Option<f64>,
    close_gap: Option<bool>,
    order: Option<String>,
    group: Option<bool>,
}

type Places = BTreeMap<String, Rect>;

impl Ask {
    fn read(args: &Value) -> Result<Self, ToolError> {
        let number = |v: Option<&Value>| v.and_then(Value::as_f64).map(|v| v / PX);
        let pair = |name: &str, a: &str, b: &str| {
            let given = args.get(name);
            (number(given.and_then(|g| g.get(a))), number(given.and_then(|g| g.get(b))))
        };
        let by = pair("by", "x", "y");
        let flag = |name: &str| args.get(name).and_then(Value::as_bool);
        let word = |name: &str| arg_opt_str(args, name).map(str::to_string);
        let ask = Ask {
            ids: names(args, "elements"),
            put_back: flag("put_back") == Some(true),
            size: pair("size", "w", "h"),
            to: pair("to", "x", "y"),
            by: (by.0.unwrap_or(0.0), by.1.unwrap_or(0.0)),
            align: word("align"),
            with: word("with"),
            space: word("space"),
            gap: number(args.get("gap")),
            close_gap: flag("close_gap"),
            order: word("order"),
            group: flag("group"),
        };
        if ask.ids.is_empty() {
            return Err(refuse("name the `elements`."));
        }
        if [ask.size.0, ask.size.1].into_iter().flatten().any(|v| v <= 0.0) {
            return Err(refuse("a size is more than 0."));
        }
        let asks = ask.moves()
            || ask.put_back
            || ask.close_gap.is_some()
            || ask.order.is_some()
            || ask.group.is_some();
        if !asks {
            return Err(refuse("say what to do with them, such as `by`, `align` or `space`."));
        }
        let known = |given: &Option<String>, all: &[&str]| {
            given.as_deref().is_none_or(|g| all.contains(&g))
        };
        if !known(&ask.align, &["left", "center", "right", "top", "middle", "bottom"])
            || !known(&ask.space, &["across", "down"])
            || !known(&ask.order, &["front", "back", "forward", "backward"])
        {
            return Err(refuse("`align`, `space` or `order` has a value it does not take."));
        }
        Ok(ask)
    }

    /// Whether it gives elements places, instead of their order or their group.
    fn moves(&self) -> bool {
        self.size != (None, None)
            || self.to != (None, None)
            || self.by != (0.0, 0.0)
            || self.align.is_some()
            || self.space.is_some()
    }

    fn check(&self, slide: &Slide) -> Result<(), ToolError> {
        for id in &self.ids {
            if slide.element(id).is_none() {
                return Err(refuse(format!("slide `{}` has no element `{id}`.", slide.id)));
            }
            let holds = |e: &&Element| {
                matches!(e.body, Body::Group { .. }) && e.children().iter().any(|c| has(c, id))
            };
            let top = |g: &Element| slide.elements.iter().any(|e| e.id == g.id);
            if let Some(g) = slide.all_elements().find(holds) {
                if !top(g) {
                    return Err(refuse(format!(
                        "`{id}` is in the group `{}`, which stands in a box. Move the group, or change its HTML with edit_slide.",
                        g.id
                    )));
                }
                return Err(refuse(format!(
                    "`{id}` is in the group `{}`. Move the group, or take it apart first with `group: false`.",
                    g.id
                )));
            }
        }
        let flows =
            |id: &&String| slide.element(id).is_some_and(|e| matches!(e.place, Place::Flow { .. }));
        if self.group == Some(true)
            && let Some(id) = self.ids.iter().find(flows)
        {
            return Err(refuse(format!(
                "`{id}` stands in rows and columns, which have boxes instead of groups. Put a `<div>` around them with edit_slide."
            )));
        }
        Ok(())
    }

    fn apply(
        &self,
        slide: Slide,
        scene: &Scene,
        layouts: &[deck_model::layout::Layout],
    ) -> Result<Slide, ToolError> {
        self.check(&slide)?;
        let mut slide = slide;
        if self.moves() {
            slide = self.place(slide, scene, layouts)?;
        }
        if let Some(close) = self.close_gap {
            for id in &self.ids {
                let Some(e) = slide.element_mut(id) else { continue };
                match &mut e.place {
                    Place::Flow { moved: Some(moved) } => moved.closed = close,
                    _ => {
                        return Err(refuse(format!(
                            "`{id}` was not moved out of a row, so it leaves no gap."
                        )));
                    }
                }
            }
        }
        if let Some(order) = &self.order {
            reorder(&mut slide.elements, &self.ids, order);
        }
        match self.group {
            Some(true) => {
                let id = deck_model::new_id("e", &|id| slide.element(id).is_some(), random);
                let grouped = group(&slide, &self.ids, &id, layouts);
                if grouped.element(&id).is_none() {
                    return Err(refuse("a group takes two elements or more."));
                }
                slide = grouped;
            }
            Some(false) => {
                let (apart, freed) = ungroup(&slide, &self.ids, layouts);
                if freed.is_empty() {
                    let group = |id: &&String| {
                        slide.element(id).is_some_and(|e| matches!(e.body, Body::Group { .. }))
                    };
                    return Err(refuse(match self.ids.iter().find(group) {
                        Some(id) => format!(
                            "the group `{id}` stands in a box, so its parts have no place without it. Change its HTML with edit_slide."
                        ),
                        None => "none of them is a group.".into(),
                    }));
                }
                slide = apart;
            }
            None => {}
        }
        Ok(slide)
    }

    /// The slide with the elements at their new places.
    fn place(
        &self,
        slide: Slide,
        scene: &Scene,
        layouts: &[deck_model::layout::Layout],
    ) -> Result<Slide, ToolError> {
        let mut drawn = Places::new();
        for id in &self.ids {
            let rect = drawn_at(scene, id).ok_or_else(|| {
                refuse(format!("`{id}` is not drawn, so it has no place to move from."))
            })?;
            drawn.insert(id.clone(), rect);
        }
        let mut now = drawn.clone();
        for r in now.values_mut() {
            r.w = self.size.0.unwrap_or(r.w);
            r.h = self.size.1.unwrap_or(r.h);
        }
        let around = bounds(now.values());
        let by = (
            self.by.0 + self.to.0.map_or(0.0, |x| x - around.x),
            self.by.1 + self.to.1.map_or(0.0, |y| y - around.y),
        );
        for r in now.values_mut() {
            (r.x, r.y) = (r.x + by.0, r.y + by.1);
        }
        if let Some(side) = &self.align {
            let to = match self.with.as_deref() {
                Some("slide") => Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H },
                Some(id) => {
                    now.get(id).copied().or_else(|| drawn_at(scene, id)).ok_or_else(|| {
                        refuse(format!("there is no element `{id}` to line up with."))
                    })?
                }
                None if now.len() < 2 => {
                    return Err(refuse("say what one element lines up `with`: an id, or `slide`."));
                }
                None => bounds(now.values()),
            };
            for r in now.values_mut() {
                match side.as_str() {
                    "left" => r.x = to.x,
                    "center" => r.x = to.x + (to.w - r.w) / 2.0,
                    "right" => r.x = to.x + to.w - r.w,
                    "top" => r.y = to.y,
                    "middle" => r.y = to.y + (to.h - r.h) / 2.0,
                    _ => r.y = to.y + to.h - r.h,
                }
            }
        }
        if let Some(way) = &self.space {
            space(&mut now, way == "across", self.gap)?;
        }
        let mut slide = settle_beside(&slide, &self.ids, layouts);
        // Where each was before any of them took along what stands on it.
        let given: Places = drawn
            .iter()
            .map(|(id, from)| (id.clone(), place_of(&slide, scene, id).unwrap_or(*from)))
            .collect();
        for id in &self.ids {
            let (from, to, given) = (drawn[id], now[id], given[id]);
            let Some(e) = slide.element_mut(id) else { continue };
            let by = (to.x - from.x, to.y - from.y);
            if let Body::Connector { from: a, to: b, .. } = &mut e.body {
                let mut free = false;
                for end in [a, b] {
                    if let End::Point { x, y } = end {
                        free = true;
                        (*x, *y) = (round(*x + by.0), round(*y + by.1));
                    }
                }
                if !free {
                    return Err(refuse(format!(
                        "`{id}` runs between what it joins, so it moves with that."
                    )));
                }
                continue;
            }
            let at = Rect {
                x: round(given.x + by.0),
                y: round(given.y + by.1),
                w: round(if to.w == from.w { given.w } else { to.w }),
                h: round(if to.h == from.h { given.h } else { to.h }),
            };
            if matches!(e.place, Place::Flow { .. }) {
                carry(e, from, by, &self.ids);
            }
            e.place.put(at);
        }
        Ok(slide)
    }
}

fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4 + 0.0
}

fn has(e: &Element, id: &str) -> bool {
    e.id == id || e.children().iter().any(|c| has(c, id))
}

fn bounds<'a>(rects: impl Iterator<Item = &'a Rect> + Clone) -> Rect {
    let low = |f: fn(&Rect) -> f64| rects.clone().map(f).fold(f64::INFINITY, f64::min);
    let high = |f: fn(&Rect) -> f64| rects.clone().map(f).fold(f64::NEG_INFINITY, f64::max);
    let (x, y) = (low(|r| r.x), low(|r| r.y));
    Rect { x, y, w: high(|r| r.x + r.w) - x, h: high(|r| r.y + r.h) - y }
}

fn drawn_at(scene: &Scene, id: &str) -> Option<Rect> {
    scene.all().into_iter().find(|i| i.id == id).map(|i| i.rect)
}

/// The place an element was given to fill, which a table or a picture may be drawn smaller in.
fn place_of(slide: &Slide, scene: &Scene, id: &str) -> Option<Rect> {
    if let Some(own) = slide.element(id).and_then(|e| e.place.own_box()) {
        return Some(*own);
    }
    let item = scene.all().into_iter().find(|i| i.id == id)?;
    Some(match &item.kind {
        ItemKind::Table(t) => Rect { h: t.room, ..item.rect },
        ItemKind::Image(p) => p.room,
        _ => item.rect,
    })
}

/// What stands on a box at a place of its own moves as far as the box.
fn carry(e: &mut Element, on: Rect, by: (f64, f64), but: &[String]) {
    // What a group holds has places of its own in it, not on the page.
    let Body::Box { children, .. } = &mut e.body else { return };
    for c in children {
        // It is moved by itself, and takes along what stands on it.
        if but.contains(&c.id) {
            continue;
        }
        carry(c, on, by, but);
        let stands =
            |x: f64, y: f64| (on.x..=on.x + on.w).contains(&x) && (on.y..=on.y + on.h).contains(&y);
        if let Place::Flow { moved: Some(m) } = &mut c.place
            && stands(m.at.x + m.at.w / 2.0, m.at.y + m.at.h / 2.0)
        {
            (m.at.x, m.at.y) = (round(m.at.x + by.0), round(m.at.y + by.1));
        }
        // The ends of a line that join nothing are places on the page too.
        if let Body::Connector { from, to, .. } = &mut c.body {
            for end in [from, to] {
                if let End::Point { x, y } = end
                    && stands(*x, *y)
                {
                    (*x, *y) = (round(*x + by.0), round(*y + by.1));
                }
            }
        }
    }
}

/// Even gaps between boxes, in the order they stand in: `gap` wide from the first on, or as wide as
/// the outer two leave.
fn space(places: &mut Places, across: bool, gap: Option<f64>) -> Result<(), ToolError> {
    let least = if gap.is_some() { 2 } else { 3 };
    if places.len() < least {
        return Err(refuse(format!("spacing them out takes {least} elements or more.")));
    }
    let (at, size) = if across {
        ((|r: &Rect| r.x) as fn(&Rect) -> f64, (|r: &Rect| r.w) as fn(&Rect) -> f64)
    } else {
        ((|r: &Rect| r.y) as fn(&Rect) -> f64, (|r: &Rect| r.h) as fn(&Rect) -> f64)
    };
    let middle = |r: &Rect| at(r) + size(r) / 2.0;
    let mut order: Vec<String> = places.keys().cloned().collect();
    order.sort_by(|a, b| middle(&places[a]).total_cmp(&middle(&places[b])));
    let (first, last) = (places[&order[0]], places[&order[order.len() - 1]]);
    let taken: f64 = places.values().map(size).sum();
    let gap = gap.unwrap_or_else(|| {
        (at(&last) + size(&last) - at(&first) - taken) / (order.len() - 1) as f64
    });
    let mut next = at(&first);
    for id in &order {
        let r = places.get_mut(id).expect("it is one of them");
        if across {
            r.x = next;
        } else {
            r.y = next;
        }
        next += size(r) + gap;
    }
    Ok(())
}

/// The picked elements one step on among what stands beside them, or all the way.
fn reorder(list: &mut [Element], ids: &[String], to: &str) {
    for e in list.iter_mut() {
        if let Body::Box { children, .. } = &mut e.body {
            reorder(children, ids, to);
        }
    }
    let is = |e: &Element| ids.contains(&e.id);
    match to {
        "front" => list.sort_by_key(is),
        "back" => list.sort_by_key(|e| !is(e)),
        // Read from the end they move towards, so those already there stay put.
        "forward" => {
            for i in (0..list.len().saturating_sub(1)).rev() {
                if is(&list[i]) && !is(&list[i + 1]) {
                    list.swap(i, i + 1);
                }
            }
        }
        _ => {
            for i in 1..list.len() {
                if is(&list[i]) && !is(&list[i - 1]) {
                    list.swap(i, i - 1);
                }
            }
        }
    }
}

/// The slide with these elements where their row, grid or zone has them. Others of the zone go back
/// too: they share its room, and would be drawn over.
fn put_back(slide: &Slide, ids: &[String]) -> Slide {
    let mut slide = slide.clone();
    let astray = |e: &Element| match &e.place {
        Place::Zone { zone, r#box: Some(_) } if ids.contains(&e.id) => Some(zone.clone()),
        _ => None,
    };
    let zones: Vec<String> = slide.elements.iter().filter_map(astray).collect();
    for e in &mut slide.elements {
        if let Place::Zone { zone, r#box } = &mut e.place
            && zones.contains(zone)
        {
            *r#box = None;
        }
    }
    for id in ids {
        if let Some(Element { place: Place::Flow { moved }, .. }) = slide.element_mut(id) {
            *moved = None;
        }
    }
    slide
}
