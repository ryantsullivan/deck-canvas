//! The styles of an element between their two forms: the names the model has for them (`color: accent`,
//! `size: body-sm`) and CSS (`color: var(--accent)`, `font-size: var(--body-sm)`).

use serde_json::Value;

use crate::model::Extra;
use crate::web::css::{colour, declarations};

/// The styles whose name in the model is another in CSS.
const NAMES: [(&str, &str); 5] = [
    ("color", "color"),
    ("size", "font-size"),
    ("font", "font-family"),
    ("align", "text-align"),
    ("fill", "background"),
];
/// The styles that CSS has no word for. They are attributes, as `data-anchor`.
pub const OWN: [&str; 5] = ["anchor", "line", "weight", "dash", "route"];

/// A number without the dust of arithmetic.
pub fn n(v: f64) -> String {
    let v = (v * 1e4).round() / 1e4;
    format!("{}", if v == 0.0 { 0.0 } else { v })
}

/// The value of a style of the model as CSS, when it has one there.
fn css_value(key: &str, value: &Value) -> Option<String> {
    let token = |t: &str| {
        let plain = !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        plain.then(|| format!("var(--{t})"))
    };
    match (key, value) {
        ("size", Value::Number(size)) => Some(format!("{}pt", n(size.as_f64()?))),
        ("size", Value::String(t)) => token(t),
        ("font", Value::String(t)) if t == "heading" || t == "body" => token(&format!("font-{t}")),
        ("align", Value::String(a)) if ["left", "center", "right"].contains(&a.as_str()) => {
            Some(a.clone())
        }
        ("fill", Value::String(c)) if c == "none" => Some(c.clone()),
        ("color" | "fill", Value::String(c)) if c.starts_with('#') => Some(c.clone()),
        ("color" | "fill", Value::String(c)) if c != "none" => token(c),
        _ => None,
    }
}

/// The attribute with the styles whose names cannot be part of an attribute's name.
pub const ODD: &str = "data-styles";

/// The styles as the text of a `style` attribute, and those that go in attributes of their own.
pub fn write(style: &Extra) -> (String, Vec<(String, String)>) {
    let (mut css, mut own) = (Vec::new(), Vec::new());
    let mut odd = Extra::new();
    for (key, value) in style {
        let name = NAMES.iter().find(|(k, _)| k == key).map(|(_, css)| *css);
        match (name.and_then(|_| css_value(key, value)), name, value) {
            (Some(v), Some(name), _) => css.push(format!("{name}:{v}")),
            (None, None, Value::String(v)) if OWN.contains(&key.as_str()) => {
                own.push((format!("data-{key}"), v.clone()))
            }
            (None, None, Value::String(v)) if plain(key) && !v.contains(';') => {
                css.push(format!("{key}:{v}"))
            }
            // Something a person wrote by hand, which check names.
            _ if plain(key) => own.push((format!("data-style-{key}"), value.to_string())),
            // The name of an attribute has no capitals, and not every sign.
            _ => drop(odd.insert(key.clone(), value.clone())),
        }
    }
    if !odd.is_empty() {
        own.push((ODD.into(), Value::Object(odd).to_string()));
    }
    (css.join(";"), own)
}

/// Whether a key can be the name of a style.
fn plain(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The name of a token in `var(--name)`.
fn token(value: &str) -> Option<&str> {
    let name = value.strip_prefix("var(--")?.strip_suffix(')')?.trim();
    (!name.contains([',', '(', ' '])).then_some(name)
}

/// The styles of a `style` attribute. What is no style is named.
pub fn read(text: &str) -> (Extra, Vec<String>) {
    let mut out = Extra::new();
    let (all, bad) = declarations(text);
    for (name, value) in all {
        let v = value.as_str();
        let found = match name.as_str() {
            "color" | "background" | "background-color" => {
                let key = if name == "color" { "color" } else { "fill" };
                let color = match v {
                    "none" | "transparent" if key == "fill" => Some("none".into()),
                    _ if v.starts_with('#') => Some(v.to_string()),
                    // A color by name or in parts is kept as `#rrggbb`, so it is not read as a token.
                    _ => token(v).map(Into::into).or_else(|| Some(colour(v)?.to_string())),
                };
                color.map(|c| (key, Value::from(c)))
            }
            "font-size" => {
                let points = |unit: &str, by: f64| {
                    let size: f64 = v.strip_suffix(unit)?.trim().parse().ok()?;
                    let size = (size * by * 1e4).round() / 1e4;
                    (size > 0.0).then(|| match size.fract() == 0.0 {
                        true => Value::from(size as i64),
                        false => Value::from(size),
                    })
                };
                let size = token(v).map(Value::from);
                size.or_else(|| points("px", 0.75))
                    .or_else(|| points("pt", 1.0))
                    .map(|size| ("size", size))
            }
            "font-family" => token(v)
                .and_then(|t| t.strip_prefix("font-"))
                .filter(|t| ["heading", "body"].contains(t))
                .map(|t| ("font", t.into())),
            "text-align" if ["left", "center", "right"].contains(&v) => Some(("align", v.into())),
            _ => None,
        };
        match found {
            Some((key, value)) => out.insert(key.into(), value),
            None => out.insert(name, Value::from(value)),
        };
    }
    (out, bad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn styles_come_back_from_css() {
        let style = json!({
            "color": "accent", "size": "body-sm", "fill": "none", "align": "center", "font": "heading",
            "flex": "1", "padding": "4px 8px", "border": "1px solid var(--line)"
        });
        let style = style.as_object().unwrap().clone();
        let (css, own) = write(&style);
        assert!(css.starts_with("color:var(--accent);font-size:var(--body-sm);background:none"));
        assert!(own.is_empty());
        assert_eq!(read(&css), (style, vec![]));
        let odd = json!({ "size": 10.5, "anchor": "middle", "color": 5, "strokeWidth": 2 })
            .as_object()
            .unwrap()
            .clone();
        let (css, own) = write(&odd);
        assert_eq!(css, "font-size:10.5pt");
        assert_eq!(own[0], ("data-anchor".into(), "middle".into()));
        assert_eq!(own[1], ("data-style-color".into(), "5".into()));
        assert_eq!(own[2], (ODD.into(), "{\"strokeWidth\":2}".into()));
        assert_eq!(read("font-size: 13.5px").0["size"], json!(10.125));
    }
}
