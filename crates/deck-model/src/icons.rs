//! The icons a slide can use, by name: Lucide's, drawn as one stroked path, so they take any colour
//! and export as a native shape. `scripts/icons.mjs` writes the list.

use crate::diagram::{self, Drawing, Node, Paint};
use crate::layout::Color;
use crate::model::Rect;

/// One line per icon in name order: its name, a tab, and its path in a 24 by 24 box, or `=` and
/// the name it is another name for.
static ICONS: &str = include_str!("../assets/icons.txt");

/// The side of the box icons are drawn in, and the width of their line there.
const SIZE: f64 = 24.0;
const WIDTH: f64 = 1.5;

fn lines() -> impl Iterator<Item = (&'static str, &'static str)> {
    ICONS.lines().filter_map(|l| l.split_once('\t'))
}

fn path(name: &str) -> Option<&'static str> {
    let of = |name: &str| lines().find(|(n, _)| *n == name).map(|(_, d)| d);
    let d = of(name)?;
    d.strip_prefix('=').map_or(Some(d), of)
}

/// The drawing of an icon in one colour, or a sentence that says which names come close.
pub fn drawing(name: &str, color: Color) -> Result<Drawing, String> {
    let Some(d) = path(name) else {
        let near = near(name);
        return Err(if near.is_empty() {
            format!(
                "there is no icon `{name}`; icons go by their Lucide names, such as `shield-check`"
            )
        } else {
            format!("there is no icon `{name}`; close ones are {}", near.join(", "))
        });
    };
    let paint = Paint { stroke: Some(color), width: WIDTH, round: true, ..Paint::default() };
    let segments = diagram::path(d, 0.0, 0.0)?;
    Ok(Drawing {
        view: Rect { x: 0.0, y: 0.0, w: SIZE, h: SIZE },
        nodes: vec![Node::Path { id: Some(name.into()), segments, paint }],
    })
}

/// Icons to pick from: up to `most` whose name, or another name they go by, holds every word of
/// `query`, each with the path to draw it by in a 24 by 24 box. The closest names come first.
pub fn search(query: &str, most: usize) -> Vec<(&'static str, &'static str)> {
    let query = query.to_lowercase();
    let words: Vec<&str> =
        query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut found: Vec<_> = lines()
        .filter(|(n, _)| words.iter().all(|w| n.contains(w)))
        .map(|(n, d)| {
            let exact = words.iter().filter(|w| n.split('-').any(|part| part == **w)).count();
            ((std::cmp::Reverse(exact), n.len(), n), d)
        })
        .collect();
    if !words.is_empty() {
        found.sort();
    }
    let mut out: Vec<(&str, &str)> = Vec::new();
    for ((.., name), d) in found {
        let Some(d) = d.strip_prefix('=').map_or(Some(d), path) else { continue };
        // One drawing is offered once, whatever names it goes by.
        if out.len() < most && !out.iter().any(|(_, seen)| *seen == d) {
            out.push((name, d));
        }
    }
    out
}

/// Up to six icons that share the most words with `name`, the shortest names first.
fn near(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let words: Vec<&str> =
        name.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).collect();
    let mut found: Vec<(usize, &str)> = lines()
        .map(|(n, _)| (n.split('-').filter(|part| words.contains(part)).count(), n))
        .filter(|(shared, _)| *shared > 0)
        .collect();
    found.sort_by_key(|(shared, n)| (std::cmp::Reverse(*shared), n.len(), *n));
    found.iter().take(6).map(|(_, n)| format!("`{n}`")).collect()
}

/// The square an icon is drawn in: the largest that fits its box, in the middle.
pub fn square(r: Rect) -> Rect {
    let side = r.w.min(r.h);
    Rect { x: r.x + (r.w - side) / 2.0, y: r.y + (r.h - side) / 2.0, w: side, h: side }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_reads_and_every_other_name_leads_to_one() {
        let mut n = 0;
        for (name, _) in lines() {
            let drawn = drawing(name, "#000000".into());
            let Ok(Drawing { nodes, .. }) = drawn else { panic!("{name}: {drawn:?}") };
            let (l, t, r, b) = diagram::extent(&nodes[0]);
            assert!(l >= -0.5 && t >= -0.5 && r <= 24.5 && b <= 24.5, "{name}: {l} {t} {r} {b}");
            n += 1;
        }
        assert!(n > 1500);
    }

    #[test]
    fn a_search_finds_whole_words_first_and_each_drawing_once() {
        let names = |q: &str, n| search(q, n).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names("Shield check", 5)[0], "shield-check");
        assert_eq!(names("user", 3)[0], "user");
        assert_eq!(names("", 40).len(), 40);
        assert!(names("zzz", 5).is_empty());
        let all = search("chart", 200);
        let drawings: std::collections::HashSet<_> = all.iter().map(|(_, d)| d).collect();
        assert_eq!(drawings.len(), all.len());
    }

    #[test]
    fn an_unknown_name_brings_close_ones() {
        let why = drawing("shield-tick", "#000000".into()).unwrap_err();
        assert!(why.contains("`shield`"), "{why}");
        assert!(drawing("zzz", "#000000".into()).unwrap_err().contains("Lucide"));
    }
}
