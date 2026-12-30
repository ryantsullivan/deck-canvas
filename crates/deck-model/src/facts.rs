//! Numbers the slides cite. An optional `facts.json` in the deck folder holds them once; text cites
//! one as `{{fact:hours_saved}}`, so changing the file changes every slide that says it.
//!
//! The file is an object of facts by key, at its root or under `facts`, so the results file of an
//! analysis can be used as it is. A fact is a bare value or an object with its `value`, and
//! optionally its `unit`, `label`, `source` and `display` (the words to write it with).
//!
//! [`fill`] puts the values into a slide before it is laid out, as `{{fact:hours_saved=1,900}}`,
//! which the markup reads as `1,900` and remembers the key of. The slide's own file keeps the
//! citation.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde_json::Value;

use crate::check::{Finding, Level};
use crate::layout::SYMBOLS;
use crate::markup;
use crate::model::{Body, Chart, ChartData, Element, Slide};
use crate::numbers::NumberFormat;

/// The file, in the deck folder.
pub const FILE: &str = "facts.json";

const OPEN: &str = "{{fact:";
const CLOSE: &str = "}}";

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub value: Value,
    pub unit: Option<String>,
    pub label: Option<String>,
    pub source: Option<String>,
    /// How a slide writes it.
    pub text: String,
}

/// The facts of a deck, by key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub facts: BTreeMap<String, Fact>,
    /// Why the file could not be read.
    pub problem: Option<String>,
}

/// What a unit does to the number it is on.
enum Unit<'a> {
    /// Dollars, shortened to millions or thousands on large numbers.
    Dollars,
    /// A share kept as a fraction, so 0.38 is 38%.
    Fraction,
    /// Written on the number, such as `$m` or `%`.
    On(&'a str),
    /// A word after the number.
    Word(&'a str),
    /// A number on its own, which may be a year.
    Plain,
    None,
}

fn unit_of(unit: Option<&str>) -> Unit<'_> {
    match unit.map(str::trim).unwrap_or_default() {
        "" | "date" => Unit::Plain,
        "count" | "people" | "score" | "text" => Unit::None,
        "usd" => Unit::Dollars,
        "pct" => Unit::Fraction,
        "ratio" => Unit::On("x"),
        "fte" => Unit::Word("FTE"),
        u if crate::numbers::spoken_units(Some(u)).is_none() => Unit::On(u),
        u => Unit::Word(u),
    }
}

/// A number with a decimal only where a small one needs it.
fn number(v: f64, units: Option<&str>) -> String {
    let mut format = NumberFormat::of([v], units);
    if v.abs() >= 100.0 {
        format.decimals = 0;
    }
    format.text(v)
}

fn written(value: &Value, unit: Option<&str>) -> String {
    let Some(v) = value.as_f64() else {
        return match value {
            Value::String(s) => s.clone(),
            Value::Bool(b) => (if *b { "Yes" } else { "No" }).into(),
            _ => "\u{2013}".into(),
        };
    };
    match unit_of(unit) {
        Unit::Dollars => {
            let (by, scale) = match v.abs() {
                // From where it would round to a thousand of the unit below.
                a if a >= 999_950_000.0 => (1e9, "$bn"),
                a if a >= 999_500.0 => (1e6, "$m"),
                a if a >= 1e4 => (1e3, "$k"),
                _ => (1.0, "$"),
            };
            let mut format = NumberFormat::of([v / by], Some(scale));
            format.decimals = match by {
                // Cents, where there are any: $0.42 and $4.50.
                1.0 if v.abs() < 100.0 && format.decimals > 0 => format.decimals.max(2),
                1.0 | 1e3 => 0,
                _ => format.decimals.min(1),
            };
            format.text(v / by)
        }
        Unit::Fraction => number(v * 100.0, Some("%")),
        Unit::On(unit) => number(v, Some(unit)),
        Unit::Word(word) => {
            // A symbol such as `ms` is not a plural.
            let one = v == 1.0 && word.ends_with('s') && !SYMBOLS.contains(&word);
            let word = if one { &word[..word.len() - 1] } else { word };
            format!("{} {word}", number(v, None))
        }
        Unit::Plain if NumberFormat::years([v].into_iter()) => v.to_string(),
        Unit::Plain | Unit::None => number(v, None),
    }
}

/// Whether `key` can be cited: letters, digits, `_`, `-` and `.`.
fn is_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c))
}

impl Fact {
    /// The value as a chart draws it: a share as the percentage it is written as.
    pub fn charted(&self) -> Value {
        match (unit_of(self.unit.as_deref()), self.value.as_f64()) {
            (Unit::Fraction, Some(v)) => Value::from((v * 1e11).round() / 1e9),
            _ => self.value.clone(),
        }
    }
}

impl Facts {
    /// Read the file's value. Entries that are not facts, such as a version, are left out.
    pub fn read(file: &Value) -> Facts {
        let Some(root) = file.as_object() else {
            return Facts::broken("it is not an object of facts by key");
        };
        let nested = root.get("facts").and_then(Value::as_object);
        let whole = nested.is_none();
        let mut facts = BTreeMap::new();
        for (key, entry) in nested.unwrap_or(root) {
            let text = |name: &str| entry.get(name).and_then(Value::as_str).map(str::to_string);
            let value = match entry {
                Value::Object(o) => o.get("value").unwrap_or(&Value::Null),
                bare => bare,
            };
            // One still to be worked out is missing, like one that is not there.
            if matches!(value, Value::Object(_) | Value::Array(_) | Value::Null) {
                continue;
            }
            let value = value.clone();
            if !is_key(key) || (whole && ["version", "schema"].contains(&key.as_str())) {
                continue;
            }
            let unit = text("unit");
            let shown = text("display").filter(|d| !d.trim().is_empty());
            facts.insert(
                key.clone(),
                Fact {
                    text: shown.unwrap_or_else(|| written(&value, unit.as_deref())),
                    value,
                    unit,
                    label: text("label"),
                    source: text("source"),
                },
            );
        }
        Facts { facts, problem: None }
    }

    pub fn broken(why: impl Into<String>) -> Facts {
        Facts { problem: Some(why.into()), ..Facts::default() }
    }

    /// What a slide shows for a key: the fact, or its name in brackets while there is none.
    fn shown(&self, key: &str) -> String {
        match self.facts.get(key) {
            Some(fact) => fact.text.replace(CLOSE, "").replace(['\r', '\n'], " "),
            None => format!("[{}]", key.replace(['_', '.'], " ")),
        }
    }
}

/// A citation found at the start of `text`: its key, the value filled in, and the rest.
pub(crate) fn citation(text: &str) -> Option<(&str, Option<&str>, &str)> {
    let (inner, rest) = text.strip_prefix(OPEN)?.split_once(CLOSE)?;
    let (key, value) = match inner.split_once('=') {
        Some((key, value)) => (key, Some(value)),
        None => (inner, None),
    };
    is_key(key).then_some((key, value, rest))
}

/// `text` with each citation replaced by what `with` gives for its key.
fn replace<'a>(text: &'a str, with: impl Fn(&str) -> String) -> Cow<'a, str> {
    if !text.contains(OPEN) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        out.push_str(&rest[..at]);
        match citation(&rest[at..]) {
            Some((key, _, after)) => {
                out.push_str(&with(key));
                rest = after;
            }
            None => {
                out.push_str(OPEN);
                rest = &rest[at + OPEN.len()..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The words a reader sees: `text` with its citations as plain values.
pub fn say(text: &str, facts: &Facts) -> String {
    replace(text, |key| facts.shown(key)).into_owned()
}

/// Every text of an element, with whether it takes markup.
fn texts(element: &mut Element, each: &mut dyn FnMut(&mut String, bool)) {
    let mut some = |t: &mut Option<String>, marked| {
        if let Some(t) = t {
            each(t, marked);
        }
    };
    match &mut element.body {
        Body::Text { text } | Body::Placeholder { text } => each(text, true),
        Body::Shape { text, .. } => some(text, true),
        Body::Image { alt, .. } => each(alt, false),
        Body::Table(table) => {
            table.rows.iter_mut().flatten().for_each(|cell| each(cell, true));
        }
        Body::Chart(chart) => {
            some(&mut chart.exhibit, true);
            some(&mut chart.source, true);
            chart.targets.iter_mut().for_each(|t| some(&mut t.label, false));
            chart.growth.iter_mut().for_each(|g| some(&mut g.label, false));
        }
        Body::Group { children } | Body::Box { children, .. } => {
            children.iter_mut().for_each(|c| texts(c, each));
        }
        _ => {}
    }
}

/// The charts of an element.
fn charts(element: &mut Element, each: &mut dyn FnMut(&mut Chart)) {
    match &mut element.body {
        Body::Chart(chart) => each(chart),
        Body::Group { children } | Body::Box { children, .. } => {
            children.iter_mut().for_each(|c| charts(c, each));
        }
        _ => {}
    }
}

/// What a chart points at by its name: the categories and series it picks out or compares.
fn names(chart: &mut Chart, each: &mut dyn FnMut(&mut String)) {
    let ends = chart.growth.iter_mut().flat_map(|g| {
        [Some(&mut g.from), Some(&mut g.to), g.series.as_mut()].into_iter().flatten()
    });
    chart.highlight.iter_mut().chain(ends).for_each(each);
}

/// The cells of the charts of an element that are given in place.
fn cells(element: &mut Element, each: &mut dyn FnMut(&Value)) {
    charts(element, &mut |chart| {
        if let ChartData::Rows { rows } = &chart.data {
            rows.iter().flatten().for_each(&mut *each);
        }
    });
}

/// Fill a chart's rows: the names of its categories and series as words, and a cell that is one
/// citation as its number.
pub fn fill_rows(rows: &mut [Vec<Value>], facts: &Facts) {
    for (r, row) in rows.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            let Value::String(s) = &*cell else { continue };
            let whole = citation(s.trim()).filter(|(_, _, rest)| rest.is_empty());
            let fact = whole.and_then(|(key, _, _)| facts.facts.get(key));
            *cell = match fact {
                Some(fact) if r > 0 && c > 0 => fact.charted(),
                _ => Value::String(say(s, facts)),
            };
        }
    }
}

/// The keys a slide cites, in order, each once.
pub fn cited(slide: &Slide) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut look = |text: &str| {
        let mut rest = text;
        while let Some(at) = rest.find(OPEN) {
            rest = &rest[at..];
            if let Some((key, _, _)) = citation(rest)
                && !out.iter().any(|k| k == key)
            {
                out.push(key.to_string());
            }
            rest = &rest[OPEN.len()..];
        }
    };
    // Reading walks the same places filling writes to.
    for element in &mut slide.elements.clone() {
        texts(element, &mut |text, _| look(text));
        charts(element, &mut |chart| names(chart, &mut |name| look(name)));
        cells(element, &mut |cell| {
            if let Value::String(s) = cell {
                look(s);
            }
        });
    }
    out
}

/// Whether anything in the slide cites a fact.
pub fn cites(slide: &Slide) -> bool {
    !cited(slide).is_empty()
}

/// The slide with its citations filled in. A chart cell that is one citation takes the number.
pub fn fill<'a>(slide: &'a Slide, facts: &Facts) -> Cow<'a, Slide> {
    if !cites(slide) {
        return Cow::Borrowed(slide);
    }
    let mut slide = slide.clone();
    for element in &mut slide.elements {
        texts(element, &mut |text, marked| {
            *text = replace(text, |key| match marked {
                true => format!("{OPEN}{key}={}{CLOSE}", facts.shown(key)),
                false => facts.shown(key),
            })
            .into_owned();
        });
        charts(element, &mut |chart| {
            if let ChartData::Rows { rows } = &mut chart.data {
                fill_rows(rows, facts);
            }
            names(chart, &mut |name| *name = say(name, facts));
        });
    }
    Cow::Owned(slide)
}

/// How a number counts, so that only like is held against like.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Counts {
    Money,
    Percent,
    Plain,
    /// With a unit on the number, such as `x`.
    With(&'static str),
}

/// A number typed in text.
#[derive(Clone, Debug, PartialEq)]
struct Typed<'a> {
    said: &'a str,
    value: f64,
    counts: Counts,
    /// Half of the last place it is written to.
    slack: f64,
}

/// Whether what comes after a number is its unit, word for word, as one or several.
fn counts(after: &str, unit: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
        words
            .map(|w| w.strip_suffix('s').filter(|w| !w.is_empty()).unwrap_or(w).to_lowercase())
            .collect()
    };
    let unit = words(unit);
    !unit.is_empty() && after.starts_with([' ', '\u{a0}', '-']) && words(after).starts_with(&unit)
}

/// The numbers in plain text, leaving out years (unless a word such as `unit` counts them) and numbers inside names such as `Q4`.
fn typed<'t>(text: &'t str, unit: Option<&str>) -> Vec<Typed<'t>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find(|c: char| c.is_ascii_digit()).map(|i| at + i) {
        let digit = |c: char| c.is_ascii_digit() || ".,".contains(c);
        let end = text[start..].find(|c| !digit(c)).map_or(text.len(), |i| start + i);
        let digits = text[start..end].trim_end_matches(['.', ',']);
        let end = start + digits.len();
        at = end;
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Ok(value) = digits.replace(',', "").parse::<f64>() else { continue };
        let after = &text[end..];
        let word: String = after.chars().take_while(|c| c.is_alphabetic()).collect();
        let (scale, long, suffix) = match word.as_str() {
            "k" | "K" => (1e3, 1, ""),
            "m" | "M" => (1e6, 1, ""),
            "bn" | "B" => (1e9, word.len(), ""),
            "tn" => (1e12, 2, ""),
            "x" => (1.0, 1, "x"),
            "pp" => (1.0, 2, "pp"),
            // `1.7 million`: a scale in words stands apart.
            "" => match after.strip_prefix([' ', '\u{a0}']).map(|w| (w, after.len() - w.len())) {
                Some((words, gap)) => {
                    let word: String = words.chars().take_while(|c| c.is_alphabetic()).collect();
                    let scale = match word.as_str() {
                        "thousand" => 1e3,
                        "million" => 1e6,
                        "billion" | "bn" => 1e9,
                        "trillion" => 1e12,
                        _ => 1.0,
                    };
                    (scale, if scale > 1.0 { gap + word.len() } else { 0 }, "")
                }
                None => (1.0, 0, ""),
            },
            _ => continue,
        };
        let money = before.is_some_and(|c| "$€£¥₹".contains(c));
        let percent = after.starts_with('%');
        if !money
            && !percent
            && suffix.is_empty()
            && digits.len() == 4
            && (1900.0..=2100.0).contains(&value)
            && !unit.is_some_and(|u| counts(after, u))
        {
            continue;
        }
        let decimals = digits.split_once('.').map_or(0, |(_, d)| d.len());
        let first = start - before.filter(|_| money).map_or(0, char::len_utf8);
        out.push(Typed {
            said: &text[first..end + long + usize::from(percent)],
            value: value * scale,
            counts: match (money, percent, suffix) {
                (true, _, _) => Counts::Money,
                (_, true, _) => Counts::Percent,
                (_, _, "") => Counts::Plain,
                _ => Counts::With(suffix),
            },
            slack: 0.5 * scale * 10f64.powi(-(decimals as i32)),
        });
    }
    out
}

/// The words of a label or key that carry its meaning, by their first letters, so that `saves`
/// and `saved` are the same.
fn stems(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4 && !w.chars().all(|c| c.is_ascii_digit()))
        .map(|w| w.to_lowercase().chars().take(4).collect())
        .filter(|w: &String| !["with", "from", "that", "this", "than"].contains(&w.as_str()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The number typed where a fact stands for the same thing with another value.
fn disagrees<'t>(text: &'t str, key: &str, fact: &Fact) -> Option<&'t str> {
    let v = fact.value.as_f64()?;
    let unit = fact.unit.as_deref().map(str::trim).filter(|u| !u.is_empty());
    // What the fact is worth as it is written, such as $1.8m for 1,800,000 dollars.
    let shown = typed(&fact.text, unit).into_iter().next()?;
    let v = match unit_of(fact.unit.as_deref()) {
        Unit::Dollars => v,
        Unit::Fraction => v * 100.0,
        _ => shown.value * v.signum(),
    };
    let about = stems(fact.label.as_deref().unwrap_or(key));
    let here = stems(text);
    let shared = about.iter().filter(|w| here.contains(w)).count();
    if about.is_empty() || shared * 3 < about.len() * 2 {
        return None;
    }
    let numbers = typed(text, unit);
    let same = |t: &&Typed| {
        t.counts == shown.counts && (t.value - v.abs()).abs() <= t.slack.max(shown.slack) + 1e-9
    };
    if numbers.iter().any(|t| same(&t)) {
        return None;
    }
    // Far from the fact, it is more likely about something else.
    let near = |t: &&Typed| t.counts == shown.counts && (t.value - v.abs()).abs() <= v.abs() * 0.25;
    numbers.iter().find(near).map(|t| t.said)
}

/// What is wrong between a slide, its notes and the facts: citations of facts that are not there,
/// and typed numbers that disagree with one.
pub fn findings(slide: &Slide, notes: Option<&str>, facts: &Facts) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut push = |element: Option<&str>, level, message| {
        out.push(Finding {
            slide: slide.id.clone(),
            element: element.map(str::to_string),
            rule: "facts",
            level,
            message,
        });
    };
    let mut places: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for element in &mut slide.elements.clone() {
        let mut said = Vec::new();
        texts(element, &mut |text, marked| {
            // Each paragraph and cell stands for itself. Cited numbers are out of the comparison.
            let text = replace(text, |key| format!("{OPEN}{key}{CLOSE}"));
            said.extend(
                text.lines().map(|l| if marked { markup::plain(l) } else { l.to_string() }),
            );
        });
        charts(element, &mut |chart| names(chart, &mut |name| said.push(name.clone())));
        cells(element, &mut |cell| {
            if let Value::String(s) = cell {
                said.push(s.clone());
            }
        });
        places.push((Some(element.id.clone()), said));
    }
    places.push((None, notes.map(|n| n.lines().map(markup::plain).collect()).unwrap_or_default()));
    for (element, said) in &places {
        let what = match element {
            Some(id) => format!("`{id}`"),
            None => "The speaker notes".into(),
        };
        let mut told: Vec<&str> = Vec::new();
        for line in said {
            let mut rest = line.as_str();
            while let Some(at) = rest.find(OPEN) {
                rest = &rest[at..];
                if citation(rest).is_none() {
                    let start: String = rest.chars().take(40).collect();
                    let message = format!(
                        "{what} has `{start}`, which is not a citation; write `{OPEN}key{CLOSE}`, with letters, digits, `_`, `-` and `.` in the key."
                    );
                    push(element.as_deref(), Level::Error, message);
                }
                if let Some((key, _, _)) = citation(rest)
                    && !facts.facts.contains_key(key)
                    && !told.contains(&key)
                {
                    told.push(key);
                    let why = match &facts.problem {
                        Some(why) => format!("{FILE} could not be read: {why}"),
                        None => format!("{FILE} does not have it; add it there"),
                    };
                    let cites = if element.is_some() { "cites" } else { "cite" };
                    let message = format!("{what} {cites} the fact `{key}`, but {why}.");
                    push(element.as_deref(), Level::Error, message);
                }
                rest = &rest[OPEN.len()..];
            }
        }
        for (key, fact) in &facts.facts {
            let line = said.iter().find_map(|l| {
                // Beside the fact itself, another number is there to be compared with it.
                if l.contains(&format!("{OPEN}{key}{CLOSE}")) {
                    return None;
                }
                let bare = replace(l, |_| String::new());
                disagrees(&bare, key, fact).map(str::to_string)
            });
            if let Some(number) = line {
                let say = if element.is_some() { "says" } else { "say" };
                let message = format!(
                    "{what} {say} {number}, but the fact `{key}` is {}; write `{OPEN}{key}{CLOSE}` so the slide follows it.",
                    fact.text
                );
                push(element.as_deref(), Level::Warning, message);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ItemKind, Rows, Sources, Theme, lay_out, neutral_layouts};
    use serde_json::json;

    fn facts() -> Facts {
        Facts::read(&json!({
            "version": 1,
            "hours_saved": {"value": 1900, "unit": "hours", "label": "Hours saved per month",
                "source": "Time study, 2026"},
            "teams": 12,
            "adoption": {"value": 0.384, "unit": "pct", "label": "Colleagues using the assistant"},
            "value.run_rate": {"value": 1_840_000, "unit": "usd", "label": "Yearly value"},
            "go_live": {"value": "March 2027"},
            "cost": {"value": 2.4, "unit": "$m", "display": "about $2.4m"},
            "roi": {"value": 2.4, "unit": "ratio", "label": "Return on investment"},
            "list": [1, 2]
        }))
    }

    fn slide(elements: Value) -> Slide {
        serde_json::from_value(json!({"id":"s","layout":"title-only","elements":elements})).unwrap()
    }

    fn text(t: &str) -> Slide {
        slide(json!([{"id":"t","zone":"main","type":"text","text":t}]))
    }

    #[test]
    fn a_name_a_chart_points_at_is_a_citation_too() {
        let s = slide(json!([{"id":"c","zone":"main","type":"chart","chart":"bar",
            "highlight":["{{fact:gone}}"],"data":{"csv":"data/x.csv"}}]));
        assert_eq!(cited(&s), ["gone"]);
        assert!(findings(&s, None, &facts())[0].message.contains("`gone`"));
    }

    #[test]
    fn what_stands_in_a_box_of_a_page_cites_facts_too() {
        let html = "<section><div id=\"card\"><p id=\"p\">It saves {{fact:hours_saved}}</p>\
            <chart id=\"c\" type=\"bar\" highlight=\"{{fact:gone}}\" data=\"data/x.csv\"></chart>\
            </div></section>";
        let (s, _) = crate::web::file::read_file("s", html.as_bytes()).unwrap();
        assert_eq!(cited(&s), ["hours_saved", "gone"]);
        let scene = lay_out(&s, &neutral_layouts(), &Theme::neutral(), &With(facts()));
        let drawn = scene.all().iter().any(|i| format!("{:?}", i.kind).contains("1,900"));
        assert!(drawn, "{scene:?}");
    }

    #[test]
    fn a_fact_is_written_the_way_its_unit_is_read() {
        let f = facts();
        let said = |key: &str| f.facts[key].text.as_str();
        assert_eq!(said("hours_saved"), "1,900 hours");
        assert_eq!(said("teams"), "12");
        assert_eq!(said("adoption"), "38.4%");
        assert_eq!(said("value.run_rate"), "$1.8m");
        assert_eq!(said("go_live"), "March 2027");
        assert_eq!(said("cost"), "about $2.4m");
        assert_eq!(f.facts.len(), 7, "a list and the version are not facts");
        assert_eq!(written(&json!(1), Some("days")), "1 day");
        assert_eq!(written(&json!(950_000), Some("usd")), "$950k");
        assert_eq!(written(&json!(31), Some("fte")), "31 FTE");
        assert_eq!(written(&json!(2.4), Some("ratio")), "2.4x");
        // The results file of an analysis keeps its facts one level down.
        let nested =
            Facts::read(&json!({"project":{"value":1},"facts":{"version":2,"a":{"value":3}}}));
        assert_eq!(nested.facts.keys().collect::<Vec<_>>(), ["a", "version"]);
        assert!(Facts::read(&json!([1])).problem.is_some());
        assert_eq!(written(&json!(0.42), Some("usd")), "$0.42");
        assert_eq!(written(&json!(4.5), Some("usd")), "$4.50");
        assert_eq!(written(&json!(4200), Some("usd")), "$4,200");
        assert_eq!(written(&json!(0.001), Some("usd")), "$0.001");
        assert_eq!(written(&json!(999_999), Some("usd")), "$1m");
        assert_eq!(written(&json!(999_999_999), Some("usd")), "$1bn");
        assert_eq!(written(&json!(2027), Some("date")), "2027");
        assert_eq!(written(&json!(2027), Some("count")), "2,027");
        assert_eq!(written(&json!(1), Some("ms")), "1 ms");
        // Still to be worked out.
        assert!(Facts::read(&json!({"a": {"value": null, "unit": "hours"}})).facts.is_empty());
    }

    struct With(Facts);
    impl Sources for With {
        fn rows(&self, _: &str) -> Result<Rows, String> {
            Err("none".into())
        }
        fn facts(&self) -> Facts {
            self.0.clone()
        }
    }

    #[test]
    fn changing_a_fact_changes_every_slide_that_cites_it() {
        let slides = [
            text("Saves **{{fact:hours_saved}}** a month"),
            slide(json!([{"id":"t","zone":"main","type":"table",
                "rows":[["Measure","Value"],["Hours","{{fact:hours_saved}}"]]}])),
            slide(
                json!([{"id":"g","box":{"x":1.0,"y":1.0,"w":5.0,"h":3.0},"type":"group","children":[
                {"id":"k","box":{"x":0.0,"y":0.0,"w":5.0,"h":3.0},"type":"shape","shape":"rect",
                 "text":"{{fact:hours_saved}}"}]}]),
            ),
        ];
        let mut f = facts();
        for expected in ["1,900 hours", "2,100 hours"] {
            for s in &slides {
                let scene = lay_out(s, &neutral_layouts(), &Theme::neutral(), &With(f.clone()));
                let mut said = String::new();
                let mut cites = 0;
                for item in scene.all() {
                    let paragraphs: Vec<_> = match &item.kind {
                        ItemKind::Text { paragraphs, .. } | ItemKind::Shape { paragraphs, .. } => {
                            paragraphs.iter().collect()
                        }
                        ItemKind::Table(t) => {
                            t.rows.iter().flat_map(|r| &r.cells).flatten().collect()
                        }
                        _ => vec![],
                    };
                    for run in paragraphs.iter().flat_map(|p| &p.runs) {
                        said.push_str(&run.text);
                        cites += usize::from(run.fact.as_deref() == Some("hours_saved"));
                    }
                }
                assert!(said.contains(expected) && cites == 1, "{said}");
            }
            f = Facts::read(&json!({"hours_saved": {"value": 2100, "unit": "hours"}}));
        }
    }

    #[test]
    fn a_chart_takes_facts_as_numbers() {
        let s = slide(json!([{"id":"c","zone":"main","type":"chart","chart":"column",
            "exhibit":"Of {{fact:hours_saved}}","targets":[{"value":5,"label":"{{fact:teams}} teams"}],
            "highlight":["{{fact:teams}}"],"growth":[{"from":"Share","to":"{{fact:teams}}"}],
            "data":{"rows":[["Q","{{fact:go_live}}"],["{{fact:teams}}","{{fact:hours_saved}}"],["Share","{{fact:adoption}}"]]}}]));
        let filled = fill(&s, &facts());
        let Body::Chart(c) = &filled.elements[0].body else { panic!() };
        assert_eq!(c.targets[0].label.as_deref(), Some("12 teams"));
        assert_eq!(markup::plain(c.exhibit.as_deref().unwrap()), "Of 1,900 hours");
        let ChartData::Rows { rows } = &c.data else { panic!() };
        assert_eq!(rows[0][1], json!("March 2027"));
        // A category's name is text, and what points at it follows it.
        assert_eq!(
            (&rows[1][0], &c.highlight[0], &c.growth[0].to),
            (&json!("12"), &"12".into(), &"12".into())
        );
        assert_eq!((&rows[1][1], rows[2][1].as_f64()), (&json!(1900), Some(38.4)));
        assert!(matches!(fill(&text("no facts"), &facts()), Cow::Borrowed(_)));
    }

    #[test]
    fn a_missing_fact_shows_and_is_an_error() {
        let s = text("Saves {{fact:days_saved}} and {{fact:not a key}}");
        assert_eq!(cited(&s), ["days_saved"]);
        let filled = fill(&s, &facts());
        assert_eq!(
            markup::plain(filled.elements[0].text().unwrap()),
            "Saves [days saved] and {{fact:not a key}}"
        );
        let found = findings(&s, Some("Say {{fact:gone}}"), &facts());
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].level == Level::Error && found[0].message.contains("`days_saved`"));
        assert!(found[1].message.contains("is not a citation"), "{found:?}");
        assert!(found[2].message.starts_with("The speaker notes cite "));
        let broken = findings(&s, None, &Facts::broken("line 3"));
        assert!(broken[0].message.contains("could not be read: line 3"));
    }

    #[test]
    fn a_typed_number_that_disagrees_is_flagged() {
        let found = |t: &str| {
            let list = findings(&text(t), None, &facts());
            list.into_iter().map(|f| f.message).collect::<Vec<_>>().join("\n")
        };
        let said = found("The assistant saves 1,850 hours per month");
        assert!(said.contains("says 1,850, but the fact `hours_saved` is 1,900 hours"), "{said}");
        assert_eq!(found("The assistant saves 1,900 hours per month"), "");
        assert_eq!(found("The assistant saves 1.9k hours per month"), "");
        assert_eq!(found("It saves {{fact:hours_saved}} hours per month, 1,850 before"), "");
        assert!(found("41% of colleagues are using the assistant").contains("says 41%"));
        assert_eq!(found("38% of colleagues are using the assistant"), "", "rounded");
        assert!(found("The yearly value is $1.7m").contains("is $1.8m"));
        assert!(found("Hours saved per month reach 2000 hours").contains("says 2000"));
        assert_eq!(found("Hours saved per month reach 1900 hours, up from 1,700"), "");
        assert_eq!(found("Hours saved per month, plan of 2027"), "");
        assert!(counts(" hours a month", "hours") && counts(" hour", "hours"));
        assert!(!counts(" had", "h") && !counts(".", "s") && !counts(" plan", "s"));
        assert!(counts(" person-days saved", "person-days") && !counts(". Hours", "hours"));
        assert!(counts(" hours per month", "hours per month"));
        assert!(found("The yearly value is $1.7 million").contains("says $1.7 million"));
        assert_eq!(found("The yearly value is $1.8 million"), "");
        assert!(found("Return on the investment is 2.1x").contains("is 2.4x"));
        // Another number about something else, a year, or a name.
        assert_eq!(found("Hours saved per month in the first team: 300"), "");
        assert_eq!(found("Hours saved per month in 2026 and Q4"), "");
        assert_eq!(found("We hired 1,850 people"), "");
    }
}
