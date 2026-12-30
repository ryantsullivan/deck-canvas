//! Boxes that miss the grid of their slide's layout by a hair. A box given by eye often starts a
//! little beside a zone, which shows next to what is in the zone. Nothing is moved here, as that
//! would break whatever else lines up with the box: whoever placed it is told where the zone is.

use crate::layout::{Layout, PAGE_H, PAGE_W, named};
use crate::model::{Body, Element, Rect, Slide};

/// An edge this close to a zone's was meant to be on it, in inches.
const REACH: f64 = 0.0625;
/// And one this close is on it.
const ON: f64 = 0.005;

/// The edges of a box, each by its name, and whether they are across the page.
fn edges(r: &Rect) -> [(&'static str, bool, f64); 4] {
    [
        ("left", true, r.x),
        ("right", true, r.x + r.w),
        ("top", false, r.y),
        ("bottom", false, r.y + r.h),
    ]
}

/// What to say of the boxes that have an edge just beside the same edge of a zone. A box that has the
/// place it had `before`, on the same layout, was said or was a person's choice. The boxes in a group
/// follow the group and are left out.
pub fn near_misses(slide: &Slide, before: Option<&Slide>, layouts: &[Layout]) -> Vec<String> {
    let Some(layout) = named(layouts, &slide.layout) else { return Vec::new() };
    let page = Rect { x: 0.0, y: 0.0, w: PAGE_W, h: PAGE_H };
    let before = before.filter(|b| b.layout == slide.layout);
    // Lines join what they join, and pictures and drawings may be smaller than their box.
    let drawn = |e: &&Element| {
        use Body::{Connector, Diagram, Icon, Image};
        !matches!(e.body, Connector { .. } | Image { .. } | Icon { .. } | Diagram { .. })
    };
    let boxed = slide.elements.iter().filter(drawn);
    let boxed = boxed.filter_map(|e| Some((e, e.place.own_box()?))).filter(|(e, rect)| {
        let old = before.and_then(|b| b.element(&e.id));
        old.and_then(|b| b.place.own_box()) != Some(rect)
    });
    let mut out = Vec::new();
    for (e, rect) in boxed {
        let misses: Vec<String> = edges(rect)
            .iter()
            // A table is as tall as its rows.
            .filter(|(edge, ..)| *edge != "bottom" || !matches!(e.body, Body::Table(_)))
            .filter_map(|(edge, across, at)| {
                // A thin bar goes against a zone or between two.
                if (if *across { rect.w } else { rect.h }) <= 2.0 * REACH {
                    return None;
                }
                let on = |r: Rect| {
                    edges(&r).iter().any(|(_, way, line)| way == across && (line - at).abs() <= ON)
                };
                if layout.zones.iter().map(|z| z.rect).chain([page]).any(on) {
                    return None;
                }
                let zones = layout.zones.iter().map(|z| {
                    let line = edges(&z.rect).iter().find(|l| l.0 == *edge).map_or(0.0, |l| l.2);
                    (z, line)
                });
                let near = |line: f64| (line - at).abs();
                let (zone, line) = zones.min_by(|a, b| near(a.1).total_cmp(&near(b.1)))?;
                (near(line) <= REACH).then(|| {
                    format!("its {edge} edge is at {at:.2}, that of `{}` at {line:.2}", zone.name)
                })
            })
            .collect();
        if !misses.is_empty() {
            out.push(format!(
                "`{}` is just off the grid of the layout, in inches: {}. Put it on the zone's edge, with what lines up with it, or clearly apart.",
                e.id,
                misses.join("; ")
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::neutral_layouts;
    use serde_json::json;

    #[test]
    fn a_near_miss_is_named_with_the_place_it_was_meant_for() {
        let layouts = neutral_layouts();
        let main = named(&layouts, "exhibit").unwrap().zone("main").unwrap().rect;
        let found = |x: f64, y: f64, w: f64, h: f64| {
            let slide: Slide = serde_json::from_value(json!({"id":"s","layout":"exhibit","elements":[
                {"id":"a","type":"text","text":"A","box":{"x":x + main.x,"y":y + main.y,"w":w,"h":h}},
                {"id":"t","type":"text","text":"T","zone":"title"},
                {"id":"l","type":"connector","from":{"x":main.x + 0.03,"y":3},"to":{"element":"a"}}]}))
            .unwrap();
            let same = near_misses(&slide, Some(&slide), &layouts);
            assert!(same.is_empty(), "what was there before is not told again");
            let other = Slide { layout: "blank".into(), ..slide.clone() };
            let moved = near_misses(&slide, Some(&other), &layouts);
            let new = near_misses(&slide, None, &layouts);
            assert_eq!(moved, new, "another layout has other zones");
            new
        };
        let near = found(0.04, 1.0, main.w - 0.07, 1.0);
        assert_eq!(near.len(), 1);
        let text = &near[0];
        let said = format!("left edge is at {:.2}, that of ", main.x + 0.04);
        assert!(
            text.starts_with("`a`") && text.contains(&said) && text.contains("right edge"),
            "{text}"
        );
        assert!(!text.contains("top"), "{text}");
        // On the grid, or clearly off it.
        assert!(found(0.0, 0.0, main.w, 1.0).is_empty());
        assert!(found(0.3, 1.0, 3.0, 1.0).is_empty());
        // A bar against the outside of the zone is on its edge.
        assert!(found(-0.06, 1.0, 0.06, 1.0).is_empty());
    }
}
