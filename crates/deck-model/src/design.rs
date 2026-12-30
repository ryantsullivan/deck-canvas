//! Reading a design system's tokens as a deck's look. A design system folder and a brand kit name
//! their colours and fonts for screens (`foreground`, `primary`, `font-sans`), each in its own way;
//! this finds the ones a slide needs by the names such systems commonly use. What is not found
//! keeps the neutral pack's look.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::layout::{Color, Theme, mix};

/// Names for each role, the most telling first.
const TEXT: &[&str] = &[
    "text",
    "foreground",
    "ink",
    "fg",
    "text-primary",
    "text-default",
    "on-background",
    "on-surface",
    "body",
    "text-body",
];
const MUTED: &[&str] = &[
    "text-muted",
    // Where a system has this one, its `muted` is a fill.
    "muted-foreground",
    "muted",
    "text-secondary",
    "text-subtle",
    "fg-muted",
    "foreground-muted",
    "on-surface-variant",
    "secondary-text",
];
const ACCENT: &[&str] = &[
    "accent",
    "primary",
    "brand",
    "brand-primary",
    "primary-500",
    "primary-600",
    "accent-primary",
];
const STRUCTURE: &[&str] = &[
    "structure",
    "border-strong",
    "border",
    "rule",
    "divider",
    "outline",
    "line",
    "border-default",
];
const BACKGROUND: &[&str] =
    &["background", "bg", "page", "paper", "surface", "bg-default", "background-default"];

/// Words in a token's path that say what kind of value it is, not which one.
const GROUPS: &[&str] = &[
    "color", "colors", "colour", "colours", "palette", "semantic", "light", "theme", "default",
    "sys", "global",
];

/// Words in a font token's path that say it is for headings, or for other text.
const HEADING: &[&str] = &["heading", "headings", "headline", "display", "title", "titles"];
const BODY: &[&str] = &["body", "sans", "text", "base", "primary", "default", "copy"];

/// Words that make a `font` token something else than a family.
const NOT_A_FAMILY: &[&str] = &[
    "size",
    "sizes",
    "weight",
    "weights",
    "height",
    "leading",
    "spacing",
    "tracking",
    "style",
    "feature",
    "features",
    "variation",
    "settings",
    "transform",
    "decoration",
    "stretch",
    "width",
    "smoothing",
    "color",
];
/// Font values that name no family of their own.
const NO_FAMILY: &[&str] = &[
    "system-ui",
    "sans-serif",
    "serif",
    "ui-sans-serif",
    "ui-serif",
    "inherit",
    "initial",
    "unset",
    "normal",
    "none",
    "auto",
];

/// What a design system says about the look of a slide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Design {
    pub text: Option<Color>,
    pub muted: Option<Color>,
    pub accent: Option<Color>,
    pub structure: Option<Color>,
    pub background: Option<Color>,
    /// Chart colours, each with its number.
    pub series: Vec<(usize, Color)>,
    pub heading_font: Option<String>,
    pub body_font: Option<String>,
}

/// Read the tokens of a design system: DTCG groups of `{ "$value": … }`, or plain values.
pub fn read(tokens: &Value) -> Design {
    let leaves = leaves(tokens);
    let raw = by_path(&leaves);
    let mut colors: BTreeMap<String, (Color, f64)> = BTreeMap::new();
    let mut fonts: Vec<(&Leaf<'_>, String)> = Vec::new();
    // A slide is light unless the system's own light colours are dark.
    for leaf in leaves.iter().filter(|l| !is_dark(l.path.iter().map(String::as_str))) {
        let Some(value) = resolve(leaf.value, &raw, 0) else { continue };
        if let Some(color) = color_of(&value) {
            // One that cannot be seen is no colour.
            if color.1 > 0.0 {
                colors.entry(role_name(&leaf.path)).or_insert(color);
            }
        } else if let Some(font) = font_of(leaf, &value) {
            fonts.push((leaf, font));
        }
    }
    // `primary`, or a palette's `primary.main`. When no name has either, `light` is the theme.
    let find = |names: &[&str]| {
        let named = |ends: &[&str]| {
            let mut all =
                names.iter().flat_map(|n| ends.iter().map(move |end| format!("{n}{end}")));
            all.find_map(|name| colors.get(&name))
        };
        named(&["", "-main"]).or_else(|| named(&["-light"]))
    };
    // A slide's colours are solid, so one that lets the page through is mixed with it.
    let solid = |(color, alpha): &(Color, f64), page: &str| mix(color, page, 1.0 - alpha);
    let background = find(BACKGROUND).map(|c| solid(c, "#ffffff"));
    let page = background.as_deref().unwrap_or("#ffffff");
    let pick = |names: &[&str]| find(names).map(|c| solid(c, page));
    // Where a system pairs `accent` with the text on it and has a `primary`, `accent` is a fill.
    let fill = colors.contains_key("accent-foreground");
    let brand = if fill { find(&["primary"]).map(|c| solid(c, page)) } else { None };
    let mut series: Vec<(usize, Color)> = colors
        .iter()
        .filter_map(|(name, color)| {
            let n = ["series-", "chart-", "data-", "categorical-", "dataviz-", "chart-series-"]
                .iter()
                .find_map(|p| name.strip_prefix(p)?.parse().ok())?;
            Some((n, solid(color, page)))
        })
        .collect();
    series.sort_by_key(|(n, _)| *n);
    series.dedup_by_key(|(n, _)| *n);
    let has = |l: &Leaf<'_>, word: &str| l.words().any(|own| own == word);
    let heads = |l: &Leaf<'_>| HEADING.iter().any(|word| has(l, word));
    let font = |words: &[&str], heading: bool| {
        let named = |word: &&str| {
            fonts.iter().find(|(l, _)| heads(l) == heading && has(l, word)).map(|(_, f)| f.clone())
        };
        words.iter().find_map(named)
    };
    let plain = || fonts.iter().find(|(l, _)| !heads(l)).map(|(_, f)| f.clone());
    Design {
        text: pick(TEXT),
        muted: pick(MUTED),
        accent: brand.or_else(|| pick(ACCENT)),
        structure: pick(STRUCTURE),
        background,
        series,
        heading_font: font(HEADING, true),
        body_font: font(BODY, false).or_else(plain),
    }
}

/// Whether a group of colours names this role as a fill, by naming the text that goes on it.
pub(crate) fn is_fill(colors: &Value, role: &str) -> bool {
    let has = |name: &str| colors.as_object().is_some_and(|c| c.keys().any(|k| hyphens(k) == name));
    has(&format!("{role}-foreground")) && (role != "accent" || has("primary"))
}

/// The colour a token's value is or points to among these tokens, mixed with the page where it lets
/// the page through.
pub(crate) fn color_in(tokens: &Value, value: &Value, page: &str) -> Option<Color> {
    let leaves = leaves(tokens);
    let (color, alpha) = color_of(&resolve(value, &by_path(&leaves), 0)?)?;
    Some(mix(&color, page, 1.0 - alpha))
}

fn leaves(tokens: &Value) -> Vec<Leaf<'_>> {
    let mut leaves = Vec::new();
    gather(tokens, &mut Vec::new(), None, &mut leaves);
    leaves
}

/// Whether a token belongs to the dark theme. As the last word, `dark` is a shade.
fn is_dark<'a>(path: impl DoubleEndedIterator<Item = &'a str>) -> bool {
    path.rev().skip(1).any(|p| p == "dark")
}

fn by_path<'a>(leaves: &[Leaf<'a>]) -> BTreeMap<String, &'a Value> {
    leaves.iter().map(|l| (l.path.join("."), l.value)).collect()
}

impl Design {
    pub fn is_empty(&self) -> bool {
        *self == Design::default()
    }

    /// What this says, and what another says where this is silent.
    pub fn over(self, under: &Design) -> Design {
        let or = |own: Option<String>, other: &Option<String>| own.or_else(|| other.clone());
        let mut series: BTreeMap<usize, Color> = under.series.iter().cloned().collect();
        series.extend(self.series);
        Design {
            text: or(self.text, &under.text),
            muted: or(self.muted, &under.muted),
            accent: or(self.accent, &under.accent),
            structure: or(self.structure, &under.structure),
            background: or(self.background, &under.background),
            series: series.into_iter().collect(),
            heading_font: or(self.heading_font, &under.heading_font),
            body_font: or(self.body_font, &under.body_font),
        }
    }

    /// Put what was found over a theme. Colours a design system rarely names, such as those of
    /// charts, are made from the ones it does.
    pub fn apply(&self, theme: &mut Theme) {
        let set = |to: &mut String, from: &Option<String>| {
            if let Some(from) = from {
                to.clone_from(from);
            }
        };
        set(&mut theme.text, &self.text);
        set(&mut theme.background, &self.background);
        if self.text.is_some() || self.background.is_some() {
            theme.muted = mix(&theme.text, &theme.background, 0.35);
            theme.structure = mix(&theme.text, &theme.background, 0.45);
        }
        set(&mut theme.muted, &self.muted);
        set(&mut theme.accent, &self.accent);
        set(&mut theme.structure, &self.structure);
        // One font named for either kind of text sets both.
        set(
            &mut theme.heading_font,
            self.heading_font.as_ref().map_or(&self.body_font, |_| &self.heading_font),
        );
        set(
            &mut theme.body_font,
            self.body_font.as_ref().map_or(&self.heading_font, |_| &self.body_font),
        );
        if self.accent.is_some() {
            let (accent, muted, page) = (&theme.accent, &theme.muted, &theme.background);
            theme.series = vec![
                accent.clone(),
                mix(accent, page, 0.5),
                muted.clone(),
                mix(accent, &theme.text, 0.45),
                mix(muted, page, 0.45),
                mix(accent, page, 0.75),
            ];
        }
        // Each chart colour goes in its own place, and one numbered past the last at the end.
        let first = usize::from(self.series.iter().all(|(n, _)| *n > 0));
        for (n, color) in &self.series {
            match theme.series.get_mut(n - first) {
                Some(place) => place.clone_from(color),
                None => theme.series.push(color.clone()),
            }
        }
    }
}

struct Leaf<'a> {
    /// The keys down to the value, in lowercase, with `camelCase` and `_` written with hyphens.
    path: Vec<String>,
    value: &'a Value,
    /// The nearest `$type`.
    kind: Option<&'a str>,
}

impl Leaf<'_> {
    fn words(&self) -> impl Iterator<Item = &str> {
        self.path.iter().flat_map(|p| p.split('-'))
    }
}

fn gather<'a>(
    node: &'a Value,
    path: &mut Vec<String>,
    kind: Option<&'a str>,
    out: &mut Vec<Leaf<'a>>,
) {
    let Value::Object(map) = node else {
        if !path.is_empty() {
            out.push(Leaf { path: path.clone(), value: node, kind });
        }
        return;
    };
    let kind = map.get("$type").or_else(|| map.get("type")).and_then(Value::as_str).or(kind);
    if let Some(value) = map.get("$value").or_else(|| map.get("value")) {
        match value {
            // A typography token holds a font among its parts.
            Value::Object(parts) if !parts.contains_key("components") => {
                gather(value, path, None, out);
            }
            _ => out.push(Leaf { path: path.clone(), value, kind }),
        }
        return;
    }
    for (key, value) in map.iter().filter(|(k, _)| !k.starts_with('$')) {
        path.push(hyphens(key));
        gather(value, path, kind, out);
        path.pop();
    }
}

fn hyphens(key: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in key.trim().chars() {
        if c.is_uppercase() && lower {
            out.push('-');
        }
        lower = c.is_lowercase() || c.is_ascii_digit();
        out.extend(if matches!(c, '_' | ' ' | '/' | '.') {
            vec!['-']
        } else {
            c.to_lowercase().collect()
        });
    }
    out
}

/// A colour's name without the words that only say it is one.
fn role_name(path: &[String]) -> String {
    let words: Vec<&str> =
        path.iter().flat_map(|p| p.split('-')).filter(|w| !w.is_empty()).collect();
    // As the last word, `light` is a shade: `primary.light` is not `primary`.
    let shade = words.last().filter(|w| **w == "light");
    let words = words.iter().filter(|w| !GROUPS.contains(w)).chain(shade);
    words.copied().collect::<Vec<_>>().join("-")
}

/// Follow a reference such as `{color.brand.500}` or `var(--brand)` to what it stands for, inside
/// a colour function too.
fn resolve(value: &Value, raw: &BTreeMap<String, &Value>, depth: usize) -> Option<Value> {
    let Some(text) = value.as_str().map(str::trim) else { return Some(value.clone()) };
    let mut fallback = None;
    let to = if let Some(name) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        name.split('.').map(hyphens).collect::<Vec<_>>().join(".")
    } else if let Some(at) = text.find("var(--") {
        let (before, rest) = text.split_at(at);
        let mut open = 0;
        let end = rest.find(|c| {
            open += i32::from(c == '(') - i32::from(c == ')');
            c == ')' && open == 0
        })?;
        let (inner, after) = (&rest[6..end], &rest[end + 1..]);
        if !before.is_empty() || !after.is_empty() {
            if depth >= 8 {
                return None;
            }
            let part = resolve(&json!(&rest[..=end]), raw, depth + 1)?;
            let whole = format!("{before}{}{after}", part.as_str()?);
            return resolve(&json!(whole), raw, depth + 1);
        }
        let (name, other) = inner.split_once(',').map_or((inner, None), |(n, o)| (n, Some(o)));
        fallback = other.map(|text| json!(text.trim()));
        hyphens(name.trim())
    } else {
        return Some(value.clone());
    };
    // A path may leave out the groups it is in, such as the theme, which is then the light one.
    let inside = format!(".{to}");
    let all = || raw.iter().filter(|(k, _)| k.ends_with(&inside));
    let light = || all().find(|(k, _)| !is_dark(k.split('.')));
    let found = raw.get(&to).copied();
    let found = found.or_else(|| light().or_else(|| all().next()).map(|(_, value)| *value));
    if depth >= 8 {
        return None;
    }
    let found = found.and_then(|next| resolve(next, raw, depth + 1));
    found.or_else(|| resolve(&fallback?, raw, depth + 1))
}

fn font_of(leaf: &Leaf<'_>, value: &Value) -> Option<String> {
    let about = |words: &[&str]| words.iter().any(|w| leaf.words().any(|own| own == *w));
    let family = about(&["family", "typeface"])
        || leaf.kind == Some("fontFamily")
        || (about(&["font", "fonts"]) && !about(NOT_A_FAMILY));
    if !family || about(&["mono", "code", "monospace"]) {
        return None;
    }
    let first = match value {
        Value::Array(list) => list.first()?.as_str()?,
        value => value.as_str()?.split(',').next()?,
    };
    let name = first.trim().trim_matches(['"', '\'']).trim();
    let own = name.starts_with(|c: char| c.is_alphabetic())
        && !name.contains(['(', '{', ';', '<'])
        && !NO_FAMILY.contains(&name);
    own.then(|| name.to_string())
}

fn color_of(value: &Value) -> Option<(Color, f64)> {
    match value {
        Value::String(text) => translucent(text),
        // The colour object of newer token files, which may carry a hex value too.
        Value::Object(map) => {
            let alpha = map.get("alpha").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.0, 1.0);
            if let Some(hex) = map.get("hex").and_then(Value::as_str) {
                return Some((color(hex)?, alpha));
            }
            let part = |v: &Value| if v == "none" { Some(0.0) } else { v.as_f64() };
            let parts: Vec<f64> =
                map.get("components")?.as_array()?.iter().map(part).collect::<Option<_>>()?;
            let [a, b, c] = parts[..] else { return None };
            let text = match map.get("colorSpace")?.as_str()? {
                "srgb" => format!("rgb({}% {}% {}%)", a * 100.0, b * 100.0, c * 100.0),
                "hsl" => format!("hsl({a} {b}% {c}%)"),
                "oklch" => format!("oklch({a} {b} {c})"),
                _ => return None,
            };
            Some((color(&text)?, alpha))
        }
        _ => None,
    }
}

/// A CSS colour as `#rrggbb`: hex, `rgb()`, `hsl()` and `oklch()`. Any transparency is dropped,
/// because a slide's colours are solid.
pub fn color(text: &str) -> Option<Color> {
    translucent(text).map(|(color, _)| color)
}

/// A CSS colour, and how much of it covers what is behind it, from 0 to 1. Also the bare
/// `222 47% 11%` that some systems put inside `hsl()` where the colour is used.
fn translucent(text: &str) -> Option<(Color, f64)> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let long: String = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => hex.into(),
            _ => return None,
        };
        let alpha = long.get(6..8).map_or(Some(255), |a| u8::from_str_radix(a, 16).ok())?;
        return Some((format!("#{}", &long[..6]), f64::from(alpha) / 255.0));
    }
    let (name, inside) = match text.split_once('(') {
        Some((name, rest)) => (name, rest.strip_suffix(')')?),
        None if text.matches('%').count() == 2 => ("hsl", &*text),
        None => return None,
    };
    let parts: Vec<&str> = inside.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() < 3 {
        return None;
    }
    // A number, or a percentage of `whole`.
    let num = |i: usize, whole: f64| -> Option<f64> {
        let part: &str = parts[i];
        if part == "none" {
            return Some(0.0);
        }
        let n = match part.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok()? / 100.0 * whole,
            None => part.strip_suffix("deg").unwrap_or(part).parse().ok()?,
        };
        n.is_finite().then_some(n)
    };
    let hex = |rgb: [f64; 3]| {
        let [r, g, b] = rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    // One that is filled in where the colour is used, such as `<alpha-value>`, counts as solid.
    let alpha = parts.get(3).and_then(|_| num(3, 1.0)).map_or(1.0, |a| a.clamp(0.0, 1.0));
    let color = match name {
        "rgb" | "rgba" => {
            Some(hex([num(0, 255.0)? / 255.0, num(1, 255.0)? / 255.0, num(2, 255.0)? / 255.0]))
        }
        "hsl" | "hsla" => {
            let (h, s, l) = (num(0, 360.0)?, num(1, 100.0)? / 100.0, num(2, 100.0)? / 100.0);
            let a = s * l.min(1.0 - l);
            let f = |n: f64| {
                let k = (n + h.rem_euclid(360.0) / 30.0) % 12.0;
                l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
            };
            Some(hex([f(0.0), f(8.0), f(4.0)]))
        }
        "oklch" => {
            let (l, c, h) = (num(0, 1.0)?, num(1, 0.4)?, num(2, 360.0)?.to_radians());
            let (a, b) = (c * h.cos(), c * h.sin());
            let cube = |v: f64| v * v * v;
            let long = cube(l + 0.396_337_777_4 * a + 0.215_803_757_3 * b);
            let mid = cube(l - 0.105_561_345_8 * a - 0.063_854_172_8 * b);
            let short = cube(l - 0.089_484_177_5 * a - 1.291_485_548 * b);
            let gamma = |v: f64| {
                if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
            };
            Some(hex([
                gamma(4.076_741_662_1 * long - 3.307_711_591_3 * mid + 0.230_969_929_2 * short),
                gamma(-1.268_438_004_6 * long + 2.609_757_401_1 * mid - 0.341_319_396_5 * short),
                gamma(-0.004_196_086_3 * long - 0.703_418_614_7 * mid + 1.707_614_701 * short),
            ]))
        }
        _ => None,
    };
    color.map(|color| (color, alpha))
}

/// The custom properties of a stylesheet's light theme as tokens, for a system that has no token
/// file: `--color-accent: #0b5d4b;` becomes `{"color-accent": "#0b5d4b"}`. The first value of a
/// name counts, because the themes that change it come after.
pub fn css(text: &str) -> Value {
    let mut out = Map::new();
    let mut rest = text;
    let mut plain = String::new();
    while let Some(at) = rest.find("/*") {
        plain.push_str(&rest[..at]);
        rest = rest[at..].find("*/").map_or("", |end| &rest[at + end + 2..]);
    }
    plain.push_str(rest);
    // Whether each block that is open is for the dark theme.
    let mut dark: Vec<bool> = Vec::new();
    for part in plain.split_inclusive(['{', '}', ';']) {
        let (text, end) = part.split_at(part.len() - usize::from(part.ends_with(['{', '}', ';'])));
        if end == "{" {
            let inside = dark.last().is_some_and(|d| *d);
            dark.push(inside || for_dark(text));
            continue;
        }
        let light = !dark.last().is_some_and(|d| *d);
        let own = text.trim().strip_prefix("--").and_then(|p| p.split_once(':'));
        if let Some((name, value)) = own.filter(|_| light) {
            out.entry(hyphens(name)).or_insert_with(|| json!(value.trim()));
        }
        if end == "}" {
            dark.pop();
        }
    }
    Value::Object(out)
}

/// Whether a rule is for the dark theme alone: `.dark`, but not `:not(.dark)` or `:root, .dark`.
fn for_dark(rule: &str) -> bool {
    rule.split(',').all(|selector| {
        let mut parts = selector.split(":not(");
        let first = parts.next().is_some_and(|p| p.contains("dark"));
        first || parts.any(|p| p.split_once(')').is_some_and(|(_, rest)| rest.contains("dark")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_design_systems_own_names_are_understood() {
        let d = read(&json!({
            "color": {
                "$type": "color",
                "brand": {"500": {"$value": "#5B3A86"}},
                "primary": {"$value": "{color.brand.500}"},
                "foreground": {"$value": "rgb(20 20 30 / 90%)"},
                "mutedForeground": {"$value": "hsl(240, 5%, 40%)"},
                "surface": {"$value": "#fff"},
                "chart": {"2": {"$value": "#c9a9dd"}, "1": {"$value": "#7a3e9d"}},
                "dark": {"foreground": {"$value": "#ffffff"}}
            },
            "typography": {
                "display": {"$type": "typography", "$value": {"fontFamily": ["Lark Serif", "serif"], "fontSize": "40px"}}
            },
            "font": {"mono": {"$value": "Lark Mono"}, "sans": {"$value": "'Lark Sans Variable', system-ui"}}
        }));
        assert_eq!(d.accent.as_deref(), Some("#5b3a86"));
        assert_eq!(d.text.as_deref(), Some("#2c2c35"), "mixed with the page it lets through");
        assert_eq!(d.muted.as_deref(), Some("#61616b"));
        assert_eq!(d.background.as_deref(), Some("#ffffff"));
        assert_eq!(d.series, [(1, "#7a3e9d".into()), (2, "#c9a9dd".into())]);
        assert_eq!(d.heading_font.as_deref(), Some("Lark Serif"));
        assert_eq!(d.body_font.as_deref(), Some("Lark Sans Variable"));
    }

    #[test]
    fn a_stylesheet_stands_in_for_a_token_file() {
        let d = read(&css(
            "/* Lark; { */ :root { --brand-raw: oklch(0.5 0 0); --color-accent: var(--brand-raw);\n --font-heading: \"Lark Serif\", serif; }\n .dark { --color-accent: #fff }",
        ));
        assert_eq!(d.accent.as_deref(), Some("#636363"));
        assert_eq!(d.heading_font.as_deref(), Some("Lark Serif"));
        assert!(read(&css("p { color: red }")).is_empty());
        let dark_first = read(&css(
            "@media (prefers-color-scheme: dark) { :root { --text: #eee } } :root:not(.dark) { --text: #111 }",
        ));
        assert_eq!(dark_first.text.as_deref(), Some("#111111"));
        assert_eq!(read(&css(":root, .dark { --text: #222 }")).text.as_deref(), Some("#222222"));
    }

    #[test]
    fn what_is_not_named_follows_from_what_is() {
        let mut theme = Theme::neutral();
        let neutral = theme.clone();
        Design::default().apply(&mut theme);
        assert_eq!(theme, neutral);
        read(&json!({"accent": "#0b5d4b"})).apply(&mut theme);
        assert_eq!((&theme.accent, &theme.text), (&"#0b5d4b".to_string(), &neutral.text));
        assert_eq!(theme.series[0], "#0b5d4b");
        assert_eq!(theme.series.len(), 6);
    }

    #[test]
    fn a_fill_and_a_shade_are_not_the_brand_color() {
        let d = read(&css(
            ":root { --primary-hsl: 0 100% 50%; --primary: hsl(var(--primary-hsl) / <alpha-value>); --accent: #f5f5f5;
              --accent-foreground: #171717; --muted: #f5f5f5; --muted-foreground: 0 0% 40%; --border: rgba(0, 0, 0, 0.1); --page: #0000 }",
        ));
        assert_eq!(d.accent.as_deref(), Some("#ff0000"));
        assert_eq!(d.muted.as_deref(), Some("#666666"));
        assert_eq!(d.structure.as_deref(), Some("#e6e6e6"));
        assert_eq!(d.background, None);
        let shades = json!({"palette": {"primary": {"light": "#cfe0f1", "main": "#2b5a87", "dark": "#173a5a"}}});
        assert_eq!(read(&shades).accent.as_deref(), Some("#2b5a87"));
        let themes = json!({"background": {"light": "#fafafa", "dark": "#111111"}});
        assert_eq!(read(&themes).background.as_deref(), Some("#fafafa"));
        let parts =
            json!({"primary": {"$value": {"colorSpace": "srgb", "components": [1, 0.2, "none"]}}});
        assert_eq!(read(&parts).accent.as_deref(), Some("#ff3300"));
    }

    #[test]
    fn the_plainest_name_wins() {
        let d = read(&css(
            ":root { --text-light: #ffffff; --text-primary: #111111; --font-heading-default: Lark Serif; --font-sans: Lark Sans }",
        ));
        assert_eq!(d.text.as_deref(), Some("#111111"));
        assert_eq!(d.body_font.as_deref(), Some("Lark Sans"));
        assert_eq!(d.heading_font.as_deref(), Some("Lark Serif"));
    }

    #[test]
    fn a_light_slide_takes_nothing_from_the_dark_theme() {
        let d = read(&json!({
            "light": {"brand": {"$value": "#0b5d4b"}, "primary": {"$value": "{brand}"}},
            "dark": {"brand": {"$value": "#6fd0b4"}, "ink": {"$value": "#ffffff"}}
        }));
        assert_eq!((d.accent.as_deref(), d.text), (Some("#0b5d4b"), None));
        // A ramp called `dark` is there to be pointed to.
        let ramp = json!({"color": {"dark": {"900": "#101418"}, "text": "{color.dark.900}"}});
        assert_eq!(read(&ramp).text.as_deref(), Some("#101418"));
    }

    #[test]
    fn a_deck_folder_goes_over_its_kit() {
        let kit = read(
            &json!({"accent": "#0b5d4b", "muted": "#777777", "chart-2": "#aa0000", "font-heading": "Lark Serif", "font-sans": "Lark Sans"}),
        );
        let own = css(":root { --text: oklch(0 0 none); --accent: var(--brand, var(--b, #224466));
              --font-body-settings: normal; --default-font-family: system-ui }");
        let mut theme = Theme::neutral();
        read(&own).over(&kit).apply(&mut theme);
        assert_eq!((&*theme.text, &*theme.accent), ("#000000", "#224466"));
        // The kit's own colours stay, and those made from others follow what changed.
        assert_eq!((&*theme.muted, &*theme.series[1]), ("#777777", "#aa0000"));
        assert_eq!((&*theme.series[0], &*theme.structure), ("#224466", "#737373"));
        assert_eq!((&*theme.heading_font, &*theme.body_font), ("Lark Serif", "Lark Sans"));
    }

    #[test]
    fn a_chart_color_keeps_its_place() {
        let neutral = Theme::neutral();
        let mut theme = neutral.clone();
        read(&json!({"chart-3": "#0b5d4b"})).apply(&mut theme);
        assert_eq!(theme.series[2], "#0b5d4b");
        assert_eq!(theme.series[..2], neutral.series[..2]);
        assert_eq!(theme.series.len(), neutral.series.len());
        read(&json!({"data-0": "#111111", "data-900": "#222222"})).apply(&mut theme);
        assert_eq!((&*theme.series[0], &**theme.series.last().unwrap()), ("#111111", "#222222"));
    }

    #[test]
    fn a_reference_to_itself_ends() {
        assert!(read(&json!({"accent": "{accent}", "text": "{gone}"})).is_empty());
    }
}
