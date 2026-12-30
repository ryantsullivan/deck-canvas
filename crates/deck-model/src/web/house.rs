//! The house style: how the parts of a slide look before it says anything itself. The rules are the
//! same for every pack; its fonts, colours, sizes and margins fill them in.

use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::layout::{Color, Layout, PAGE_H, PAGE_W, Theme, contrast, mix};
use crate::web::css::Sheet;
use crate::web::file::PX;
use crate::web::style::n;

const RULES: &str = include_str!("house.css");

/// What a pack says of slides that arrange themselves, beyond its colours, fonts and sizes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct House {
    pub title_weight: u16,
    /// Between the letters of a title, in ems.
    pub title_spacing: f64,
    pub good: Color,
    pub mid: Color,
    pub bad: Color,
    /// The margins in inches: top, right, bottom, left.
    pub margin: [f64; 4],
    /// The room for the words above the title, and for the title.
    pub eyebrow: f64,
    pub title: f64,
}

impl Default for House {
    fn default() -> Self {
        Self {
            title_weight: 400,
            title_spacing: -0.012,
            good: "#4d8063".into(),
            mid: "#cda24a".into(),
            bad: "#b2463c".into(),
            margin: [0.25, 0.6, 0.3, 0.6],
            eyebrow: 0.25,
            title: 1.05,
        }
    }
}

impl House {
    /// Take the margins from the pack's layout for an action title over free space, so that a title
    /// stands in the same place on every slide of a deck.
    pub fn follow(&mut self, layouts: &[Layout]) {
        let Some(layout) = layouts.iter().find(|l| l.name == "title-only") else { return };
        let Some((title, main)) = layout.zone("title").zip(layout.zone("main")) else { return };
        let (title, main) = (title.rect, main.rect);
        // A title beside the body, or under it, is a layout that this one cannot follow.
        if main.y < title.y + title.h || title.y <= 0.0 {
            return;
        }
        let tracker = layouts.iter().find_map(|l| l.zone("tracker")).map(|z| z.rect);
        let above = tracker.filter(|t| t.y + t.h <= title.y + 0.05).map_or(title.y / 2.0, |t| t.y);
        let foot = layout.zone("footnote").map_or(main.y + main.h, |z| z.rect.y + z.rect.h);
        let right = PAGE_W - (title.x + title.w).max(main.x + main.w);
        let near = |v: f64| (v.max(0.0) * 100.0).round() / 100.0;
        self.margin = [above, right, PAGE_H - foot, title.x].map(near);
        self.eyebrow = near(title.y - above);
        self.title = near(main.y - title.y);
    }
}

/// The names that a slide can use for its colours besides those a pack sets, with what they are here.
pub fn shades(theme: &Theme) -> Vec<(&'static str, Color)> {
    let h = &theme.house;
    let page = &theme.background;
    let on = |fill: &str| match contrast(page, fill) > contrast(&theme.text, fill) {
        true => page.clone(),
        false => theme.text.clone(),
    };
    // The colour of trouble, dark enough to read as words.
    let mut words = h.bad.clone();
    for _ in 0..10 {
        if contrast(&words, page) >= 4.5 {
            break;
        }
        words = mix(&words, &theme.text, 0.15);
    }
    vec![
        ("good", h.good.clone()),
        ("mid", h.mid.clone()),
        ("bad", h.bad.clone()),
        ("bad-words", words),
        ("bad-pale", mix(&h.bad, page, 0.92)),
        ("line", mix(&theme.structure, page, 0.77)),
        ("pale", mix(&theme.structure, page, 0.94)),
        ("on-structure", on(&theme.structure)),
        ("on-accent", on(&theme.accent)),
        ("step-1", mix(&theme.structure, page, 0.88)),
        ("step-2", mix(&theme.accent, page, 0.77)),
        ("step-3", theme.accent.clone()),
    ]
}

/// The text sizes that a slide can name, in points: the pack's, and those it leaves out.
pub fn sizes(theme: &Theme) -> Vec<(String, f64)> {
    let mut all = theme.sizes.clone();
    let has = |name: &str| theme.sizes.iter().any(|(t, _)| t == name);
    let chart = theme.size("chart").unwrap_or(11.0);
    let more = [
        ("title", 24.0),
        ("lede", 16.0),
        ("body", 14.0),
        ("body-sm", 12.0),
        ("chart", chart),
        ("read", chart),
        ("label", 10.0),
        ("small", 9.0),
    ];
    for (name, size) in more {
        if !has(name) {
            all.push((name.into(), size));
        }
    }
    all.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    all
}

/// The house style in the look of a theme, as text.
pub fn text(theme: &Theme) -> String {
    let h = &theme.house;
    let mut out = String::from("section {");
    let mut set = |name: &str, value: String| {
        let _ = write!(out, " --{name}: {value};");
    };
    set("font-heading", theme.heading_font.clone());
    set("font-body", theme.body_font.clone());
    for (name, color) in theme.colors() {
        set(&name, color);
    }
    for (name, color) in shades(theme) {
        set(name, color);
    }
    for (name, size) in sizes(theme) {
        set(&name, format!("{}pt", n(size)));
    }
    set("title-weight", h.title_weight.to_string());
    set("title-spacing", format!("{}em", n(h.title_spacing)));
    set("title-height", format!("{}px", n(h.title * PX)));
    set("eyebrow-height", format!("{}px", n(h.eyebrow * PX)));
    let margin = h.margin.map(|m| format!("{}px", n(m * PX))).join(" ");
    let _ = write!(out, " padding: {margin} }}\n{RULES}");
    out
}

/// How many looks stay read: decks of different packs can be open side by side.
const KEPT: usize = 4;

/// The house style in the look of a theme, read. The last few are kept.
pub fn sheet(theme: &Theme) -> Rc<Sheet> {
    thread_local! {
        static LAST: RefCell<Vec<(Theme, Rc<Sheet>)>> = const { RefCell::new(Vec::new()) };
    }
    LAST.with_borrow_mut(|last| {
        if let Some(at) = last.iter().position(|(of, _)| of == theme) {
            last[..=at].rotate_right(1);
        } else {
            let sheet = Rc::new(Sheet::default().with(&text(theme)).shared());
            debug_assert_eq!(sheet.problems(), Vec::<String>::new());
            last.insert(0, (theme.clone(), sheet));
            last.truncate(KEPT);
        }
        last[0].1.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::css::{Css, Seen};
    use crate::web::html;

    #[test]
    fn the_house_style_reads_in_any_look() {
        let mut theme = Theme::neutral();
        assert_eq!(theme.house.margin, [0.25, 0.6, 0.3, 0.6]);
        theme.background = "#101010".into();
        theme.text = "#ffffff".into();
        let sheet = sheet(&theme);
        let el = html::parse("<section><h1>A</h1><p class=\"late\">B</p></section>").unwrap();
        let top = [Seen { el: &el, at: 0, of: 1 }];
        let page = sheet.css(&top, &Css::page());
        assert_eq!(page.fill.as_deref(), Some("#101010"));
        let late = el.els().nth(1).unwrap();
        let css = sheet.css(&[top[0], Seen { el: late, at: 1, of: 2 }], &page);
        assert!(contrast(&css.words.color, "#101010") >= 4.5);
        assert_eq!(sheet.problems(), Vec::<String>::new());
    }
}
