//! Where everything on a slide stands, how much room words have left, and what a person would see as
//! a mistake in it: things over each other or over the edge, and large parts left empty.

use serde::Serialize;

use crate::check::{Finding, Level, frame};
use crate::fit::{self, LINE_HEIGHT};
use crate::layout::{Item, ItemKind, PAGE_H, PAGE_W, Scene, text_rect};
use crate::model::Rect;
use crate::web::file::PX;

/// Overlaps smaller than this are how neighbours touch, in inches.
const TOUCH: f64 = 0.03;

/// Where an element is drawn.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stand {
    pub id: String,
    /// `[x, y, w, h]` in inches.
    pub at: [f64; 4],
    /// The height that is left for more words, in inches; less than nothing when they run over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<usize>,
}

fn near(v: f64) -> f64 {
    (v * 100.0).round() / 100.0 + 0.0
}

/// Every element with its place, in drawing order: what it holds comes after it.
pub fn stands(scene: &Scene) -> Vec<Stand> {
    let mut out = Vec::new();
    for item in scene.all() {
        if item.id.contains('#') {
            continue;
        }
        let r = item.rect;
        let words = room(item);
        out.push(Stand {
            id: item.id.clone(),
            at: [near(r.x), near(r.y), near(r.w), near(r.h)],
            left: words.map(|(left, _)| near(left)),
            lines: words.map(|(_, lines)| lines),
        });
    }
    out
}

/// The height left under the words of an item, and how many lines they take.
fn room(item: &Item) -> Option<(f64, usize)> {
    match &item.kind {
        ItemKind::Frame(f) if !f.paras.is_empty() => {
            let deep = if f.turn == 0 { f.room.h } else { f.room.w };
            Some((deep - f.used, f.paras.iter().map(|p| p.lines.len()).sum()))
        }
        ItemKind::Table(t) => Some((t.room - t.height(), t.rows.len())),
        _ => {
            let (paragraphs, w, h, set) = frame(item)?;
            let wrapped = fit::wrap(paragraphs, w.max(0.0), set);
            (!paragraphs.is_empty()).then_some((h - wrapped.height, wrapped.lines.len()))
        }
    }
}

/// Something drawn: where its ink is, and whether what lies under it is hidden.
struct Ink<'a> {
    id: &'a str,
    boxes: Vec<Rect>,
    words: bool,
    covers: Option<Rect>,
    turned: bool,
}

fn owner(id: &str) -> &str {
    id.split('#').next().unwrap_or(id)
}

fn inks(scene: &Scene) -> Vec<Ink<'_>> {
    let mut out = Vec::new();
    for item in scene.leaves() {
        let id = owner(&item.id);
        let mut ink = Ink { id, boxes: Vec::new(), words: false, covers: None, turned: false };
        match &item.kind {
            ItemKind::Frame(f) => {
                ink.words = true;
                ink.turned = f.turn != 0;
                ink.covers = f.paint.fill.is_some().then_some(item.rect);
                if ink.turned {
                    ink.boxes = vec![f.room];
                } else {
                    ink.boxes.extend(f.lines().filter_map(line));
                }
            }
            ItemKind::Grid(g) => {
                ink.words = true;
                ink.boxes = g.cells.iter().flat_map(|c| c.frame.lines()).filter_map(line).collect();
            }
            ItemKind::Text { style, .. } | ItemKind::Shape { style, .. } => {
                if let ItemKind::Shape { preset, fill, .. } = &item.kind {
                    ink.covers = fill.as_ref().filter(|_| preset != "line").map(|_| item.rect);
                }
                let Some((paragraphs, w, h, set)) = frame(item) else { continue };
                ink.words = true;
                let r = match &item.kind {
                    ItemKind::Shape { preset, .. } => {
                        let r = text_rect(preset, item.rect);
                        Rect { x: r.x + fit::SHAPE_INSET, y: r.y + fit::SHAPE_INSET, w, h }
                    }
                    _ => item.rect,
                };
                let wrapped = fit::wrap(paragraphs, w.max(0.0), set);
                let high = set.size * LINE_HEIGHT / 72.0;
                let spare = h - wrapped.height;
                let mut y = r.y
                    + match style.anchor.as_str() {
                        "middle" => spare / 2.0,
                        "bottom" => spare,
                        _ => 0.0,
                    };
                for l in &wrapped.lines {
                    if l.spaced {
                        y += fit::BULLET_SPACE_PT / 72.0;
                    }
                    let room = w - l.width;
                    let x = match style.align.as_str() {
                        "center" => room / 2.0,
                        "right" => room,
                        _ => l.indent,
                    };
                    if l.width > 0.0 {
                        // Letters take the middle of a line, not all of its height.
                        let trim = high * 0.15;
                        ink.boxes.push(Rect {
                            x: r.x + x,
                            y: y + trim,
                            w: l.width,
                            h: high - 2.0 * trim,
                        });
                    }
                    y += high;
                }
            }
            ItemKind::Table(t) => {
                ink.words = true;
                ink.boxes = vec![Rect { h: t.height(), ..item.rect }];
            }
            ItemKind::Image(_) => {
                ink.boxes = vec![item.rect];
                ink.covers = Some(item.rect);
            }
            ItemKind::Chart(_) | ItemKind::Diagram { .. } | ItemKind::Embed { .. } => {
                ink.boxes = vec![item.rect];
            }
            ItemKind::Icon { .. }
            | ItemKind::Connector(_)
            | ItemKind::Group { .. }
            | ItemKind::Placeholder { .. } => continue,
        }
        out.push(ink);
    }
    out
}

fn line(l: &crate::web::scene::Line) -> Option<Rect> {
    let seen: Vec<_> = l.bits.iter().filter(|b| !b.text.trim().is_empty()).collect();
    let (first, last) = (seen.first()?, seen.last()?);
    let high = (first.size / 72.0).min(l.h) * 0.85;
    Some(Rect { x: first.x, y: l.base - high * 0.85, w: last.x + last.w - first.x, h: high })
}

/// How far two boxes go over each other, across and down.
fn over(a: &Rect, b: &Rect) -> (f64, f64) {
    ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x), (a.y + a.h).min(b.y + b.h) - a.y.max(b.y))
}

fn meet(a: &Rect, b: &Rect) -> bool {
    let (w, h) = over(a, b);
    w > TOUCH && h > TOUCH
}

/// Things over each other and over the edge of the slide.
pub fn collisions(scene: &Scene) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let mut push = |element: &str, message: String| {
        if !out.iter().any(|f| f.message == message) {
            out.push(Finding {
                slide: scene.slide.clone(),
                element: Some(element.into()),
                rule: "place",
                level: Level::Warning,
                message,
            });
        }
    };
    let all = inks(scene);
    // What sees another's words or hides them; a box may hold others, and those lie on it on purpose.
    for (i, a) in all.iter().enumerate() {
        for b in all[i + 1..].iter().filter(|b| b.id != a.id) {
            let hit = |x: &Ink, y: &Ink| x.boxes.iter().any(|p| y.boxes.iter().any(|q| meet(p, q)));
            let hidden = b.covers.is_some_and(|c| a.boxes.iter().any(|p| meet(p, &c)));
            if hidden {
                push(b.id, format!("`{}` lies over `{}` and hides part of it.", b.id, a.id));
            } else if hit(a, b) && !(a.covers.is_some() && !a.words) {
                push(b.id, format!("`{}` and `{}` are drawn over each other.", a.id, b.id));
            }
        }
    }
    for item in scene.leaves() {
        let ItemKind::Connector(c) = &item.kind else { continue };
        let ends: Vec<&str> =
            [&c.start, &c.end].into_iter().flatten().map(|g| g.element.as_str()).collect();
        for ink in all.iter().filter(|i| i.words && !ends.contains(&i.id)) {
            let crossed = c.points.windows(2).any(|p| {
                let ((x0, y0), (x1, y1)) = (p[0], p[1]);
                ink.boxes.iter().any(|b| crosses((x0, y0), (x1, y1), b))
            });
            if crossed {
                push(
                    &item.id,
                    format!("The line `{}` runs through the words of `{}`.", item.id, ink.id),
                );
            }
        }
    }
    for item in &scene.all() {
        let r = item.rect;
        let past = (r.x + r.w - PAGE_W).max(r.y + r.h - PAGE_H).max(-r.x).max(-r.y);
        if past > 0.02 && !item.id.contains('#') {
            push(
                &item.id,
                format!(
                    "`{}` goes {:.0} px over the edge of the slide.",
                    item.id,
                    (past * PX).ceil()
                ),
            );
        }
    }
    out
}

/// Whether a stretch of a line goes through a box, more than along its side.
fn crosses(p: (f64, f64), q: (f64, f64), b: &Rect) -> bool {
    let inner = Rect { x: b.x + TOUCH, y: b.y + TOUCH, w: b.w - 2.0 * TOUCH, h: b.h - 2.0 * TOUCH };
    if inner.w <= 0.0 || inner.h <= 0.0 {
        return false;
    }
    let (mut from, mut to) = (0f64, 1f64);
    for (at, d, lo, hi) in
        [(p.0, q.0 - p.0, inner.x, inner.x + inner.w), (p.1, q.1 - p.1, inner.y, inner.y + inner.h)]
    {
        if d.abs() < 1e-9 {
            if at < lo || at > hi {
                return false;
            }
            continue;
        }
        let (a, b) = ((lo - at) / d, (hi - at) / d);
        from = from.max(a.min(b));
        to = to.min(a.max(b));
    }
    from < to
}

/// The largest part of the page that nothing stands in, when it is large enough to look unfinished,
/// in words.
pub fn empty(scene: &Scene) -> Option<String> {
    const COLS: usize = 40;
    const ROWS: usize = 22;
    let (cw, ch) = (PAGE_W / COLS as f64, PAGE_H / ROWS as f64);
    let mut taken = vec![[false; COLS]; ROWS];
    let mut any = false;
    let mut mark = |r: &Rect| {
        for (y, row) in taken.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                let at = Rect { x: x as f64 * cw, y: y as f64 * ch, w: cw, h: ch };
                let (w, h) = over(&at, r);
                *cell |= w > 0.0 && h > 0.0;
            }
        }
    };
    for ink in inks(scene) {
        any = true;
        ink.boxes.iter().chain(&ink.covers).for_each(&mut mark);
    }
    for item in scene.leaves() {
        match &item.kind {
            ItemKind::Icon { .. } | ItemKind::Placeholder { .. } | ItemKind::Connector(_) => {
                mark(&item.rect)
            }
            ItemKind::Frame(f) if !f.paint.is_bare() => mark(&item.rect),
            _ => {}
        }
    }
    if !any {
        return None;
    }
    // The largest empty rectangle, by the heights of the empty columns over each row.
    let mut high = [0usize; COLS];
    let mut best = (0usize, Rect::default());
    for (y, row) in taken.iter().enumerate() {
        for x in 0..COLS {
            high[x] = if row[x] { 0 } else { high[x] + 1 };
        }
        for from in 0..COLS {
            let mut low = usize::MAX;
            for (to, up) in high.iter().enumerate().skip(from) {
                low = low.min(*up);
                if low == 0 {
                    break;
                }
                let area = low * (to - from + 1);
                if area > best.0 {
                    let r = Rect {
                        x: from as f64 * cw,
                        y: (y + 1 - low) as f64 * ch,
                        w: (to - from + 1) as f64 * cw,
                        h: low as f64 * ch,
                    };
                    best = (area, r);
                }
            }
        }
    }
    let (area, r) = best;
    let share = area as f64 / (COLS * ROWS) as f64;
    (share > 0.3).then(|| {
        format!(
            "{:.0}% of the slide is one empty part, {:.0} by {:.0} px from {:.0},{:.0}. Give what is there more room, or add what is missing.",
            share * 100.0,
            r.w * PX,
            r.h * PX,
            r.x * PX,
            r.y * PX
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::layout::{Theme, lay_out, neutral_layouts};
    use crate::model::Slide;

    fn scene(elements: serde_json::Value) -> Scene {
        let slide = json!({ "id": "s", "layout": "title-only", "elements": elements });
        let slide: Slide = serde_json::from_value(slide).unwrap();
        lay_out(&slide, &neutral_layouts(), &Theme::neutral(), &|_: &str| Err("none".into()))
    }

    #[test]
    fn says_what_lies_over_what() {
        let s = scene(json!([
            {"id":"t","zone":"title","type":"text","text":"A title"},
            {"id":"a","box":{"x":1,"y":2,"w":4,"h":0.4},"type":"text","text":"Some words here"},
            {"id":"b","box":{"x":1.2,"y":2.05,"w":4,"h":0.4},"type":"text","text":"Other words"},
            {"id":"c","box":{"x":1,"y":4,"w":3,"h":1},"type":"shape","shape":"rect"},
            {"id":"d","box":{"x":1.2,"y":4.2,"w":2,"h":0.4},"type":"text","text":"On the shape"},
            {"id":"e","box":{"x":12,"y":6,"w":3,"h":1},"type":"shape","shape":"rect"}
        ]));
        let found: Vec<String> = collisions(&s).into_iter().map(|f| f.message).collect();
        assert_eq!(
            found,
            [
                "`a` and `b` are drawn over each other.",
                "`e` goes 161 px over the edge of the slide."
            ]
        );
        let at = stands(&s);
        assert_eq!(at[1].at, [1.0, 2.0, 4.0, 0.4]);
        assert_eq!(at[1].lines, Some(1));
        assert!(at[1].left.is_some_and(|l| l > 0.1 && l < 0.2), "{:?}", at[1]);
        assert!(empty(&s).is_some());
    }
}
