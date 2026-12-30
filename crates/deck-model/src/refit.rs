//! Fitting a slide again after its fonts change, such as for people who do not have the brand's:
//! text that the new font makes longer than its frame gets a smaller size, and text of the same size
//! on the slide goes with it, so that things that looked alike still do.

use crate::check::{frame, lines_over};
use crate::fit::{self, LINE_HEIGHT, Type};
use crate::layout::{Item, ItemKind, Scene};
use crate::table::{CELL_X, CELL_Y, TableScene};

/// How far text may shrink, as a share of its size. Past this it is cut, not squeezed.
const LEAST: f64 = 0.8;
/// Sizes go down by half a point, which is what PowerPoint offers.
const STEP: f64 = 0.5;

/// Sizes to try for text of `size`, largest first.
fn sizes(size: f64) -> impl Iterator<Item = f64> {
    // A hair over, as 1 - 0.8 is a little under 0.2.
    let steps = (size * (1.0 - LEAST) / STEP + 1e-6).floor() as usize;
    (0..=steps).map(move |i| size - STEP * i as f64)
}

fn each(items: &mut [Item], with: &mut dyn FnMut(&mut Item)) {
    for item in items {
        with(item);
        if let ItemKind::Group { items, .. } = &mut item.kind {
            each(items, with);
        }
    }
}

impl TableScene {
    /// Set the text at `size` in the columns there are, and the rows as tall as it needs.
    fn set_at(&mut self, size: f64) {
        self.style.size = size;
        let line = size * LINE_HEIGHT / 72.0;
        for r in 0..self.rows.len() {
            let tall = (0..self.columns.len()).map(|c| {
                let style = self.cell_style(r, c);
                let room = (self.columns[c] - 2.0 * CELL_X).max(0.0);
                fit::wrap(&self.rows[r].cells[c], room, style.set()).height
            });
            self.rows[r].height = tall.fold(line, f64::max) + 2.0 * CELL_Y;
        }
    }
}

/// The largest size of those tried that fits, with every word whole if there is one.
fn largest(was: f64, fits: &dyn Fn(f64) -> bool, whole: &dyn Fn(f64) -> bool) -> Option<f64> {
    sizes(was).find(|s| fits(*s) && whole(*s)).or_else(|| sizes(was).find(|s| fits(*s)))
}

/// Fit the text of a scene to its frames. Returns the ids of what still runs past its frame at the
/// smallest size it may have, which keeps that size.
pub fn refit(scene: &mut Scene) -> Vec<String> {
    let mut over = Vec::new();
    // The size each size of the slide becomes.
    let mut becomes: Vec<(f64, f64)> = Vec::new();
    each(&mut scene.items, &mut |item| {
        let (was, size) = if let ItemKind::Table(table) = &item.kind {
            let was = table.style.size;
            let at = |size| {
                let mut table = table.clone();
                if size != was {
                    table.set_at(size);
                }
                table
            };
            let fits = |size| at(size).height() <= table.room + 0.01;
            (was, largest(was, &fits, &|size| !at(size).breaks_words()))
        } else if let Some((paragraphs, w, h, set)) = frame(item) {
            let at = |size| Type { size, ..set };
            let fits = |size| lines_over(paragraphs, w, h, at(size)) == 0;
            let whole = |size| !fit::breaks_words(paragraphs, w, at(size));
            (set.size, largest(set.size, &fits, &whole))
        } else if let ItemKind::Frame(f) = &item.kind {
            // Its boxes were laid out in the new font already, and grew where they could.
            if f.spills() {
                over.push(item.id.clone());
            }
            return;
        } else {
            return;
        };
        let size = size.unwrap_or_else(|| {
            over.push(item.id.clone());
            sizes(was).last().unwrap_or(was)
        });
        match becomes.iter_mut().find(|(from, _)| *from == was) {
            Some((_, to)) => *to = to.min(size),
            None => becomes.push((was, size)),
        }
    });
    // Smaller text does not end up larger than what was above it.
    becomes.sort_by(|a, b| b.0.total_cmp(&a.0));
    for i in 1..becomes.len() {
        becomes[i].1 = becomes[i].1.min(becomes[i - 1].1);
    }
    let size = |was: f64| becomes.iter().find(|(from, _)| *from == was).map_or(was, |b| b.1);
    let mut taller: Vec<(String, f64)> = Vec::new();
    each(&mut scene.items, &mut |item| match &mut item.kind {
        ItemKind::Text { style, .. } | ItemKind::Shape { style, .. } => {
            style.size = size(style.size);
        }
        ItemKind::Table(table) if size(table.style.size) != table.style.size => {
            table.set_at(size(table.style.size));
            taller.push((item.id.clone(), table.height() - item.rect.h));
            item.rect.h = table.height();
        }
        _ => {}
    });
    each(&mut scene.items, &mut |item| {
        if let ItemKind::Connector(line) = &mut item.kind {
            for (id, by) in &taller {
                line.follow(id, *by);
            }
            item.rect = line.bounds();
        }
    });
    over
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::layout::{Theme, lay_out, neutral_layouts};

    fn scene(elements: Value) -> Scene {
        let slide =
            serde_json::from_value(json!({"id":"s","layout":"blank","elements":elements})).unwrap();
        let theme =
            Theme { heading_font: "Arial".into(), body_font: "Arial".into(), ..Theme::neutral() };
        lay_out(&slide, &neutral_layouts(), &theme, &|_: &str| Err(String::new()))
    }

    fn size(scene: &Scene, id: &str) -> f64 {
        match &scene.leaves().into_iter().find(|i| i.id == id).unwrap().kind {
            ItemKind::Text { style, .. } | ItemKind::Shape { style, .. } => style.size,
            ItemKind::Table(table) => table.style.size,
            _ => panic!("{id}"),
        }
    }

    #[test]
    fn text_shrinks_to_its_frame_and_its_like_goes_with_it() {
        let text = |id: &str, x: f64, words: &str, size: &str| {
            json!({"id":id,"box":{"x":x,"y":1.0,"w":3.0,"h":0.55},"type":"text","text":words,
                "style":{"size":size}})
        };
        let long = "Claims wait nine days because every form is checked by hand, twice, first here and then there";
        let mut s = scene(json!([
            text("a", 0.5, long, "body-sm"),
            text("b", 4.0, "Short", "body-sm"),
            text("c", 8.0, "Short", "small")
        ]));
        let (body, small) = (size(&s, "a"), size(&s, "c"));
        let ItemKind::Text { paragraphs, style } = &s.items[0].kind else { panic!() };
        assert!(lines_over(paragraphs, 3.0, 0.55, style.set()) > 0, "the test text is too short");
        assert!(refit(&mut s).is_empty());
        assert!(size(&s, "a") < body && size(&s, "a") >= body * LEAST);
        assert_eq!(size(&s, "a"), size(&s, "b"));
        assert_eq!(size(&s, "c"), small);

        // What fits stays, and what cannot is named.
        assert!(refit(&mut s).is_empty());
        let mut s = scene(json!([text("a", 0.5, &long.repeat(4), "body-sm")]));
        assert_eq!(refit(&mut s), ["a"]);
    }

    #[test]
    fn text_fits_inside_the_outline_and_keeps_its_order() {
        let mut s = scene(json!([
            {"id":"d","box":{"x":1.0,"y":1.0,"w":2.4,"h":1.0},"type":"shape","shape":"diamond",
                "text":"Is it paid?","style":{"size":"body-sm"}},
            {"id":"n","box":{"x":5.0,"y":1.0,"w":3.0,"h":1.0},"type":"text","text":"Short",
                "style":{"size":"small"}}
        ]));
        for (id, was) in [("d", 20.0), ("n", 18.0)] {
            let item = s.items.iter_mut().find(|i| i.id == id).unwrap();
            match &mut item.kind {
                ItemKind::Text { style, .. } | ItemKind::Shape { style, .. } => style.size = was,
                _ => panic!(),
            }
        }
        let over = refit(&mut s);
        let (_, w, h, set) = frame(&s.items[0]).unwrap();
        assert!(w < 1.2 && h < 0.5 && size(&s, "d") < 20.0);
        let ItemKind::Shape { paragraphs, .. } = &s.items[0].kind else { panic!() };
        assert_eq!(lines_over(paragraphs, w, h, set) == 0, over.is_empty());
        assert!(size(&s, "n") <= size(&s, "d"));
        assert_eq!(sizes(20.0).last(), Some(16.0));
    }

    #[test]
    fn words_stay_whole_where_a_size_allows_it() {
        let word = |text: &str| {
            let mut s = scene(json!([{"id":"w","box":{"x":1.0,"y":1.0,"w":2.0,"h":3.0},
                "type":"text","text":text}]));
            let ItemKind::Text { paragraphs, style } = &mut s.items[0].kind else { panic!() };
            // Just wider than the frame at the size it has.
            let one = Type { size: 1.0, ..style.set() };
            let wide = fit::width("Underwriting", one);
            style.size = 2.1 / wide;
            assert_eq!(lines_over(paragraphs, 2.0, 3.0, style.set()), 0);
            let was = style.size;
            assert!(refit(&mut s).is_empty());
            size(&s, "w") / was
        };
        let shrunk = word("Underwriting");
        assert!((LEAST..1.0).contains(&shrunk), "{shrunk}");
        // One no size keeps whole stays as large as it was.
        assert_eq!(word("Underwritingunderwriting"), 1.0);
        // Scripts without spaces wrap between characters.
        assert_eq!(word(&"\u{4F60}\u{597D}".repeat(8)), 1.0);
    }

    #[test]
    fn a_table_shrinks_to_the_frame_it_was_given() {
        let row = ["Intake", "The form is read and checked for the documents a claim needs"];
        let mut s = scene(json!([{"id":"t","box":{"x":1.0,"y":1.0,"w":4.0,"h":3.4},"type":"table",
            "rows":[row, row, row, row, row, row]},
            {"id":"like","box":{"x":6.0,"y":1.0,"w":4.0,"h":3.4},"type":"table","rows":[row]}]));
        let before = size(&s, "t");
        let ItemKind::Table(t) = &s.items[0].kind else { panic!() };
        let room = t.height() * 0.93;
        let ItemKind::Table(t) = &mut s.items[0].kind else { panic!() };
        t.room = room;
        assert!(refit(&mut s).is_empty());
        assert!(size(&s, "t") < before);
        assert!(s.items[0].rect.h <= room + 0.01);
        assert_eq!(size(&s, "like"), size(&s, "t"));
    }
}
