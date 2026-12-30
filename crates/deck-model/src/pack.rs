//! Brand packs: everything visual about a deck, read from the pack's `pack.json` (fonts, type scale,
//! how each role looks, density targets and the layout catalog) and `tokens.json` (colours by role).
//!
//! A pack is read over a base, the neutral pack, and names only what it changes: a pack with colours
//! and fonts alone gets the whole neutral layout catalog in its own look. `docs/PACKS.md` describes
//! the files. Reading one never fails half way: every problem is reported at once, as sentences.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::check::Targets;
use crate::design::{self, Design};
use crate::layout::{Color, Layout, PAGE_H, PAGE_W, Theme, Zone};
use crate::model::{PackRef, Rect};
use crate::rules::Rules;
use crate::web::file::PAGE;
use crate::web::house::House;

/// The pack format this version reads.
const FORMAT: u64 = 1;

/// Layouts the tools and the canvas rely on, with the zones a new slide fills; a pack without one
/// gets the base's.
const NEEDED: &[(&str, &[&str])] =
    &[("cover", &["title"]), ("title-only", &["title", "main"]), ("blank", &[])];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub name: String,
    pub label: String,
    pub version: String,
    pub theme: Theme,
    pub layouts: Vec<Layout>,
    pub targets: Targets,
    #[serde(default)]
    pub rules: Rules,
    /// What the brand asks a reviewer to look for that no rule can check, as Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
}

/// How a role's text looks, by token: which font, size and colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// `heading` or `body`.
    #[serde(default = "body")]
    pub font: String,
    pub size: Size,
    pub color: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default = "left")]
    pub align: String,
    #[serde(default = "top")]
    pub anchor: String,
}

/// A size from the type scale, or in points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Size {
    Points(f64),
    Token(String),
}

fn body() -> String {
    "body".into()
}

fn left() -> String {
    "left".into()
}

fn top() -> String {
    "top".into()
}

/// `pack.json` as written. Keys it does not know are left alone, for later versions.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    deck_pack: Option<u64>,
    name: Option<String>,
    label: Option<String>,
    version: Option<String>,
    page: Option<[f64; 2]>,
    #[serde(default)]
    fonts: Fonts,
    #[serde(default)]
    sizes: Map<String, Value>,
    #[serde(default)]
    roles: BTreeMap<String, Value>,
    #[serde(default)]
    density: Density,
    #[serde(default)]
    frames: BTreeMap<String, Vec<ZoneFile>>,
    #[serde(default)]
    layouts: Vec<LayoutFile>,
    #[serde(default)]
    house: HouseFile,
}

/// How titles look on slides that arrange themselves.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HouseFile {
    title_weight: Option<u16>,
    title_spacing: Option<f64>,
}

#[derive(Default, Deserialize)]
struct Fonts {
    heading: Option<String>,
    body: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Density {
    words: Option<usize>,
    page_words: Option<usize>,
    bold: Option<[f64; 2]>,
    title_lines: Option<usize>,
}

#[derive(Clone, Deserialize)]
struct ZoneFile {
    name: String,
    role: String,
    rect: [f64; 4],
}

#[derive(Deserialize)]
struct LayoutFile {
    name: String,
    label: Option<String>,
    #[serde(default, rename = "use")]
    purpose: String,
    /// Zones shared with other layouts, by the name of the frame that holds them.
    frame: Option<String>,
    #[serde(default)]
    plain: bool,
    #[serde(default)]
    zones: Vec<ZoneFile>,
}

impl Pack {
    /// The pack that ships with the plugin.
    pub fn neutral() -> &'static Pack {
        static NEUTRAL: OnceLock<Pack> = OnceLock::new();
        NEUTRAL.get_or_init(|| {
            let bare = Pack {
                name: String::new(),
                label: String::new(),
                version: String::new(),
                theme: Theme {
                    heading_font: String::new(),
                    body_font: String::new(),
                    text: String::new(),
                    muted: String::new(),
                    accent: String::new(),
                    structure: String::new(),
                    background: String::new(),
                    series: Vec::new(),
                    sizes: Vec::new(),
                    roles: BTreeMap::new(),
                    house: House::default(),
                },
                layouts: Vec::new(),
                targets: Targets {
                    words_max: 0,
                    page_words: 240,
                    bold_min: 0.0,
                    bold_max: 0.0,
                    bold_from: 30,
                    title_lines: 0,
                    plain_layouts: Vec::new(),
                },
                rules: Rules::default()
                    .with(include_str!("../../../packs/neutral/rules.json"))
                    .expect("the neutral rules read"),
                reviewer: None,
            };
            bare.with(
                include_str!("../../../packs/neutral/pack.json"),
                Some(include_str!("../../../packs/neutral/tokens.json")),
            )
            .expect("the neutral pack reads")
        })
    }

    /// Read a pack over the neutral one.
    pub fn read(pack: &str, tokens: Option<&str>) -> Result<Pack, Vec<String>> {
        Pack::neutral().with(pack, tokens)
    }

    /// What a deck built on this pack records.
    pub fn reference(&self) -> PackRef {
        PackRef { name: self.name.clone(), version: Some(self.version.clone()) }
    }

    pub fn layout(&self, name: &str) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.name == name)
    }

    /// This pack in the colours and fonts of a design system or a brand kit.
    pub fn in_design(&self, design: &Design) -> Pack {
        let mut pack = self.clone();
        design.apply(&mut pack.theme);
        pack
    }

    /// This pack with another's files over it.
    pub fn with(&self, pack: &str, tokens: Option<&str>) -> Result<Pack, Vec<String>> {
        let mut problems = Vec::new();
        let file: File = serde_json::from_str(pack).unwrap_or_else(|e| {
            problems.push(format!("`pack.json` could not be read: {e}."));
            File::default()
        });
        let tokens: Value = tokens.map_or(Value::Null, |text| {
            serde_json::from_str(text).unwrap_or_else(|e| {
                problems.push(format!("`tokens.json` could not be read: {e}."));
                Value::Null
            })
        });
        if !problems.is_empty() {
            return Err(problems);
        }
        if file.deck_pack != Some(FORMAT) {
            problems.push(format!(
                "`deckPack` is the format version; this version of deck-canvas reads {FORMAT}."
            ));
        }
        if file.page.is_some_and(|[w, h]| (w - PAGE_W).abs() > 0.01 || (h - PAGE_H).abs() > 0.01) {
            problems.push(format!("`page` is {PAGE_W} by {PAGE_H} inches; decks have no other."));
        }
        let mut out = self.clone();
        match file.name.as_deref().map(str::trim) {
            Some(name) if named(name) => out.name = name.into(),
            _ => problems.push(
                "`name` is lowercase letters, digits and hyphens, such as `acme-brand`.".into(),
            ),
        }
        out.label = file.label.unwrap_or_else(|| out.name.clone());
        out.version = file.version.unwrap_or_else(|| "0.0.0".into());
        if let Some(font) = file.fonts.heading {
            out.theme.heading_font = font;
        }
        if let Some(font) = file.fonts.body {
            out.theme.body_font = font;
        }
        colors(&tokens, &mut out.theme, &mut problems);
        sizes(&file.sizes, &mut out.theme, &mut problems);
        let mut own = file.roles;
        follow_body(&mut own, file.sizes.contains_key("body"));
        roles(own, &mut out.theme, &mut problems);

        if !file.layouts.is_empty() {
            let own = layouts(&file.frames, file.layouts, &out.theme, &mut problems);
            let mut lent: Vec<Layout> = Vec::new();
            for (name, zones) in NEEDED {
                let Some(layout) = own.iter().find(|l| l.name == *name) else {
                    lent.extend(self.layout(name).cloned());
                    continue;
                };
                for zone in zones.iter().filter(|z| !layout.zones.iter().any(|own| own.name == **z))
                {
                    problems.push(format!(
                        "Layout `{name}` needs a zone named `{zone}`, which new slides fill."
                    ));
                }
            }
            out.layouts = own.into_iter().chain(lent).collect();
        }
        if !out.layouts.iter().any(|l| l.name == PAGE) {
            // Every pack has it: the slide sets its own rows and columns, in the pack's look.
            out.layouts.push(Layout {
                name: PAGE.into(),
                label: "Free page".into(),
                purpose: "Rows, columns and grids of your own under an action title.".into(),
                plain: false,
                zones: Vec::new(),
            });
        }
        let house = &mut out.theme.house;
        house.follow(&out.layouts);
        house.title_weight = file.house.title_weight.unwrap_or(house.title_weight);
        house.title_spacing = file.house.title_spacing.unwrap_or(house.title_spacing);
        if !(100..=900).contains(&house.title_weight) || house.title_spacing.abs() > 0.5 {
            problems.push(
                "`house.titleWeight` is 100 to 900, and `house.titleSpacing` a share of the size from -0.5 to 0.5."
                    .into(),
            );
        }
        let density = file.density;
        let targets = &mut out.targets;
        targets.words_max = density.words.unwrap_or(targets.words_max);
        targets.page_words = density.page_words.unwrap_or(targets.page_words);
        targets.title_lines = density.title_lines.unwrap_or(targets.title_lines);
        if let Some([min, max]) = density.bold {
            if !(0.0..=1.0).contains(&min) || !(min..=1.0).contains(&max) {
                problems.push(
                    "`density.bold` is the least and most share of bold words, such as [0.1, 0.25]."
                        .into(),
                );
            }
            (targets.bold_min, targets.bold_max) = (min, max);
        }
        targets.plain_layouts =
            out.layouts.iter().filter(|l| l.plain).map(|l| l.name.clone()).collect();
        if problems.is_empty() { Ok(out) } else { Err(problems) }
    }
}

/// Whether a name is one a pack, layout or zone can have.
pub fn named(name: &str) -> bool {
    let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.len() <= 64
        && name.starts_with(word)
        && name.ends_with(word)
        && name.chars().all(|c| word(c) || c == '-')
}

/// A colour token's value: the DTCG `{ "$value": "#..." }`, or the bare string.
fn value(token: &Value) -> Option<&Value> {
    if token.is_string() { Some(token) } else { token.get("$value") }
}

/// The colours of a pack's own roles, by name.
struct Colors<'a> {
    tokens: &'a Value,
    problems: &'a mut Vec<String>,
}

impl Colors<'_> {
    /// A colour as `#rrggbb`, which may point to another token, over the page where it lets the page
    /// through.
    fn hex(&mut self, name: &str, token: &Value, page: &str) -> Option<Color> {
        // A group of shades is not a colour of the role.
        let value = value(token)?;
        let found = design::color_in(self.tokens, value, page);
        if found.is_none() {
            self.problems.push(format!(
                "Color `{name}` in `tokens.json` is not a color such as `#rrggbb`, or points to one that is not there."
            ));
        }
        found
    }
}

fn colors(tokens: &Value, theme: &mut Theme, problems: &mut Vec<String>) {
    let Some(color) = tokens.get("color") else { return };
    let mut own = Colors { tokens, problems };
    let page = color.get("background").and_then(|t| own.hex("background", t, "#ffffff"));
    if let Some(page) = page {
        theme.background = page;
    }
    let page = &theme.background;
    for (role, to) in [
        ("text", &mut theme.text),
        ("muted", &mut theme.muted),
        ("accent", &mut theme.accent),
        ("structure", &mut theme.structure),
        ("good", &mut theme.house.good),
        ("mid", &mut theme.house.mid),
        ("bad", &mut theme.house.bad),
    ] {
        // The colour a design system means was found when its look was read.
        if design::is_fill(color, role) {
            continue;
        }
        if let Some(hex) = color.get(role).and_then(|token| own.hex(role, token, page)) {
            *to = hex;
        }
    }
    let Some(series) = color.get("series").and_then(Value::as_object) else { return };
    let mut list = BTreeMap::new();
    for (n, token) in series.iter().filter(|(k, _)| !k.starts_with('$')) {
        let name = format!("series.{n}");
        match n.parse::<usize>() {
            Ok(n) if n > 0 => list.extend(own.hex(&name, token, page).map(|hex| (n, hex))),
            _ => {
                own.problems.push(format!("Color `{name}` is numbered from 1, such as `series.1`."))
            }
        }
    }
    if !list.is_empty() {
        theme.series = list.into_values().collect();
    }
}

/// The type scale: the base's sizes with the pack's over them, largest first.
fn sizes(own: &Map<String, Value>, theme: &mut Theme, problems: &mut Vec<String>) {
    for (token, value) in own {
        let Some(size) = value.as_f64().filter(|s| (4.0..=400.0).contains(s)) else {
            problems.push(format!("Size `{token}` is a number of points from 4 to 400."));
            continue;
        };
        match theme.sizes.iter_mut().find(|(t, _)| t == token) {
            Some((_, s)) => *s = size,
            None => theme.sizes.push((token.clone(), size)),
        }
    }
    theme.sizes.sort_by(|(_, a), (_, b)| b.total_cmp(a));
}

/// The points of Title and body look as a pack has its body text, unless it says otherwise. They stay
/// larger only in a pack that leaves the size of the body alone.
fn follow_body(own: &mut BTreeMap<String, Value>, sized: bool) {
    if own.contains_key("points") {
        return;
    }
    let mut points = own.get("body").cloned().unwrap_or_else(|| serde_json::json!({}));
    if let Value::Object(points) = &mut points
        && sized
    {
        points.entry("size").or_insert_with(|| "body".into());
    }
    if points.as_object().is_none_or(|p| !p.is_empty()) {
        own.insert("points".into(), points);
    }
}

fn roles(own: BTreeMap<String, Value>, theme: &mut Theme, problems: &mut Vec<String>) {
    for (name, value) in own {
        // A role the base has is changed key by key.
        let mut whole = theme.roles.get(&name).map_or(Value::Null, |r| serde_json::json!(r));
        match (&mut whole, value) {
            (Value::Object(whole), Value::Object(own)) => whole.extend(own),
            (whole, value) => *whole = value,
        }
        let role: Role = match serde_json::from_value(whole) {
            Ok(role) => role,
            Err(e) => {
                problems.push(format!("Role `{name}` could not be read: {e}."));
                continue;
            }
        };
        let size = match &role.size {
            Size::Points(p) => (4.0..=400.0).contains(p),
            Size::Token(t) => theme.size(t).is_some(),
        };
        let one_of = |word: &str, words: &[&str]| words.contains(&word);
        for (key, ok) in [
            ("size", size),
            ("color", theme.color(&role.color).is_some()),
            ("font", one_of(&role.font, &["heading", "body"])),
            ("align", one_of(&role.align, &["left", "center", "right"])),
            ("anchor", one_of(&role.anchor, &["top", "middle", "bottom"])),
        ] {
            if !ok {
                problems
                    .push(format!("Role `{name}` has a `{key}` that is not one of the pack's."));
            }
        }
        theme.roles.insert(name, role);
    }
}

fn layouts(
    frames: &BTreeMap<String, Vec<ZoneFile>>,
    list: Vec<LayoutFile>,
    theme: &Theme,
    problems: &mut Vec<String>,
) -> Vec<Layout> {
    let mut names = HashSet::new();
    let mut out = Vec::new();
    for file in list {
        let name = file.name;
        if !named(&name) || !names.insert(name.clone()) {
            problems.push(format!(
                "Layout `{name}` needs a name of its own, in lowercase letters, digits and hyphens."
            ));
        }
        let mut shared = Vec::new();
        if let Some(frame) = &file.frame {
            match frames.get(frame) {
                Some(zones) => shared.clone_from(zones),
                None => problems.push(format!(
                    "Layout `{name}` names a frame `{frame}` that the pack does not have."
                )),
            }
        }
        // A zone of the layout's own stands in for the frame's zone of the same name.
        shared.retain(|z| !file.zones.iter().any(|own| own.name == z.name));
        let mut zones: Vec<Zone> = Vec::new();
        for z in shared.into_iter().chain(file.zones) {
            let [x, y, w, h] = z.rect;
            let what = format!("Zone `{}` of layout `{name}`", z.name);
            let slack = 0.01;
            if !(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0)
                || x + w > PAGE_W + slack
                || y + h > PAGE_H + slack
            {
                problems.push(format!(
                    "{what} is not on the page; `rect` is [x, y, width, height] in inches."
                ));
            }
            if !named(&z.name) || zones.iter().any(|o| o.name == z.name) {
                problems.push(format!(
                    "{what} needs a name of its own, in lowercase letters, digits and hyphens."
                ));
            }
            if !theme.roles.contains_key(&z.role) {
                problems
                    .push(format!("{what} has a role `{}` that the pack does not have.", z.role));
            }
            zones.push(Zone { name: z.name, rect: Rect { x, y, w, h }, role: z.role });
        }
        if zones.is_empty() {
            problems.push(format!("Layout `{name}` has no zones."));
        }
        out.push(Layout {
            label: file.label.unwrap_or_else(|| name.clone()),
            name,
            purpose: file.purpose,
            plain: file.plain,
            zones,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether two zones cover some of the same page.
    fn overlap(a: &Rect, b: &Rect) -> bool {
        let slack = 0.005;
        a.x + a.w > b.x + slack
            && b.x + b.w > a.x + slack
            && a.y + a.h > b.y + slack
            && b.y + b.h > a.y + slack
    }

    #[test]
    fn the_neutral_pack_has_the_full_catalog() {
        let pack = Pack::neutral();
        assert!(pack.layouts.len() >= 25, "{} layouts", pack.layouts.len());
        for layout in &pack.layouts {
            assert!(!layout.label.is_empty() && layout.purpose.ends_with('.'), "{}", layout.name);
            let titled = layout.plain || layout.zone("title").is_some() || layout.name == PAGE;
            assert!(titled, "{}", layout.name);
            for (i, a) in layout.zones.iter().enumerate() {
                // One line of the zone's text fits its box.
                let line = crate::layout::role_style(&pack.theme, &a.role).size * 1.2 / 72.0;
                assert!(line <= a.rect.h + 0.005, "{}: {} is too short", layout.name, a.name);
                for b in &layout.zones[i + 1..] {
                    assert!(
                        !overlap(&a.rect, &b.rect),
                        "{}: {} and {}",
                        layout.name,
                        a.name,
                        b.name
                    );
                }
            }
        }
        assert_eq!(pack.targets.plain_layouts, ["cover", "divider", "closing", "blank"]);
    }

    #[test]
    fn a_pack_names_only_what_it_changes() {
        let pack = Pack::read(
            r##"{"deckPack":1,"name":"larkspur","version":"2.1.0","fonts":{"heading":"Lark Serif"},
                "sizes":{"title":28},"roles":{"title":{"bold":false,"color":"structure"}},
                "density":{"bold":[0.1,0.3]}}"##,
            Some(r##"{"color":{"$type":"color","accent":{"$value":"#7A3E9D"},"series":{"2":{"$value":"#222222"},"1":"#111111"}}}"##),
        )
        .unwrap();
        let neutral = Pack::neutral();
        assert_eq!((pack.label.as_str(), pack.version.as_str()), ("larkspur", "2.1.0"));
        assert_eq!(pack.layouts, neutral.layouts);
        assert_eq!(
            (pack.theme.accent.as_str(), &pack.theme.text),
            ("#7a3e9d", &neutral.theme.text)
        );
        assert_eq!(pack.theme.series, ["#111111", "#222222"]);
        let title = crate::layout::role_style(&pack.theme, "title");
        assert_eq!((title.font.as_str(), title.size, title.bold), ("Lark Serif", 28.0, false));
        assert_eq!(title.color, pack.theme.structure);
        assert_eq!((pack.targets.bold_min, pack.targets.words_max), (0.1, 220));
    }

    #[test]
    fn the_points_of_title_and_body_follow_the_body_of_a_pack() {
        let points = |rest: &str| {
            let pack =
                Pack::read(&format!(r#"{{"deckPack":1,"name":"own"{rest}}}"#), None).unwrap();
            let main = pack.layout("title-only").unwrap().zone("main").unwrap().role.clone();
            crate::layout::role_style(&pack.theme, &main)
        };
        assert_eq!(points("").size, 18.0);
        assert_eq!(points(r#","sizes":{"body":12}"#).size, 12.0);
        let own = points(r#","roles":{"body":{"color":"structure"}}"#);
        assert_eq!((own.size, own.color), (18.0, Pack::neutral().theme.structure.clone()));
        assert_eq!(points(r#","sizes":{"body":12},"roles":{"points":{"size":20}}"#).size, 20.0);
    }

    #[test]
    fn a_layout_catalog_of_its_own_keeps_the_layouts_the_tools_need() {
        let pack = Pack::read(
            r#"{"deckPack":1,"name":"own","frames":{"page":[{"name":"title","role":"title","rect":[1,1,10,1]}]},
                "layouts":[{"name":"exhibit","frame":"page","zones":[{"name":"main","role":"body","rect":[1,2,10,4]}]},
                           {"name":"cover","plain":true,"zones":[{"name":"title","role":"cover-title","rect":[1,2,10,2]}]}]}"#,
            None,
        )
        .unwrap();
        let names: Vec<&str> = pack.layouts.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["exhibit", "cover", "title-only", "blank", "page"]);
        assert_eq!(pack.layout("exhibit").unwrap().zones.len(), 2);
        assert_eq!(pack.targets.plain_layouts, ["cover", "blank"]);
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let problems = Pack::read(
            r#"{"deckPack":2,"name":"Bad Name","page":[10,7.5],"sizes":{"title":0},
                "roles":{"title":{"color":"teal"}},"density":{"bold":[0.5,0.1]},
                "layouts":[{"name":"a","frame":"none","zones":[{"name":"main","role":"odd","rect":[12,0,3,1]}]}]}"#,
            Some(r##"{"color":{"accent":{"$value":"teal"},"series":{"x":"#111111"}}}"##),
        )
        .unwrap_err();
        for word in [
            "deckPack",
            "name",
            "page",
            "`accent`",
            "series.x",
            "Size `title`",
            "`color`",
            "density.bold",
            "frame `none`",
            "not on the page",
            "role `odd`",
        ] {
            assert!(problems.iter().any(|p| p.contains(word)), "{word}: {problems:?}");
        }
        assert!(Pack::read("{", None).unwrap_err()[0].contains("could not be read"));
    }
}
