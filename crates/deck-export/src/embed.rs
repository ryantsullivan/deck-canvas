//! Embedded blocks of other canvases, as the renderers receive them. The engine draws each block
//! (see the engine's embed contract); this crate only places what it is given, so it stays free of
//! I/O.
//!
//! A block comes from another plugin, so it is never placed as it arrives: [`clean`] parses it and
//! writes back only SVG drawing elements and attributes from an allowlist, with references kept
//! inside the block. Scripts, event handlers, styles, foreign HTML and anything that would load
//! from elsewhere are dropped.

use std::fmt::Write;

use crate::xml::esc;

/// One drawn block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// A self-contained SVG at the frame's size, in CSS pixels.
    pub svg: String,
    /// A short name, used as alt text.
    pub title: String,
}

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

const ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "path",
    "text",
    "tspan",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "mask",
    "pattern",
    "marker",
    "symbol",
    "use",
    "image",
];

const ATTRIBUTES: &[&str] = &[
    "id",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "fx",
    "fy",
    "fr",
    "dx",
    "dy",
    "rotate",
    "width",
    "height",
    "d",
    "points",
    "transform",
    "viewBox",
    "preserveAspectRatio",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "opacity",
    "color",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "text-anchor",
    "dominant-baseline",
    "letter-spacing",
    "text-decoration",
    "offset",
    "stop-color",
    "stop-opacity",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "clip-path",
    "clip-rule",
    "clipPathUnits",
    "mask",
    "maskUnits",
    "maskContentUnits",
    "patternUnits",
    "patternContentUnits",
    "patternTransform",
    "marker-start",
    "marker-mid",
    "marker-end",
    "markerWidth",
    "markerHeight",
    "markerUnits",
    "refX",
    "refY",
    "orient",
    "visibility",
    "display",
    "vector-effect",
    "shape-rendering",
    "paint-order",
    "href",
];

/// A block made safe to place inline, with its own size in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Clean {
    pub svg: String,
    pub width: f64,
    pub height: f64,
}

/// Parse a block and write back only what is on the allowlist. Ids are prefixed with `scope` so
/// two blocks on one slide cannot point at each other's gradients. `None` when the block is not
/// an SVG document with a size.
pub fn clean(svg: &str, scope: &str) -> Option<Clean> {
    // DTDs (and so entities) are refused by the parser's defaults.
    let doc = roxmltree::Document::parse(svg).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG_NS) {
        return None;
    }
    let size = |name: &str| {
        root.attribute(name).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok())
    };
    let (width, height) = match (size("width"), size("height")) {
        (Some(w), Some(h)) => (w, h),
        _ => {
            let view: Vec<f64> = root
                .attribute("viewBox")?
                .split([' ', ','])
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse().ok())
                .collect();
            (*view.get(2)?, *view.get(3)?)
        }
    };
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let scope: String =
        scope.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mut out = String::new();
    write_node(&mut out, root, &scope);
    Some(Clean { svg: out, width, height })
}

fn write_node(out: &mut String, node: roxmltree::Node, scope: &str) {
    if node.is_text() {
        out.push_str(&esc(node.text().unwrap_or_default()));
        return;
    }
    if !node.is_element() {
        return;
    }
    let name = node.tag_name().name();
    if node.tag_name().namespace() != Some(SVG_NS) || !ELEMENTS.contains(&name) {
        return;
    }
    let _ = write!(out, "<{name}");
    if name == "svg" && node.parent_element().is_none() {
        let _ = write!(out, " xmlns=\"{SVG_NS}\"");
    }
    for attr in node.attributes() {
        let key = attr.name();
        let namespace = attr.namespace();
        let plain = namespace.is_none() && ATTRIBUTES.contains(&key);
        let xlink_href = namespace == Some(XLINK_NS) && key == "href";
        if !(plain || xlink_href) {
            continue;
        }
        let Some(value) = clean_value(key, attr.value(), name, scope) else {
            continue;
        };
        let _ = write!(out, " {key}=\"{}\"", esc(&value));
    }
    out.push('>');
    for child in node.children() {
        write_node(out, child, scope);
    }
    let _ = write!(out, "</{name}>");
}

/// An attribute value with its references scoped, or `None` when it points outside the block.
fn clean_value(key: &str, value: &str, element: &str, scope: &str) -> Option<String> {
    match key {
        "id" => return Some(format!("{scope}-{value}")),
        "href" => {
            let v = value.trim();
            if let Some(target) = v.strip_prefix('#') {
                return Some(format!("#{scope}-{target}"));
            }
            let image =
                ["data:image/png;base64,", "data:image/jpeg;base64,", "data:image/gif;base64,"];
            return (element == "image" && image.iter().any(|p| v.starts_with(p)))
                .then(|| v.to_string());
        }
        _ => {}
    }
    // Paint and clip values may point at a definition: only `url(#id)`.
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find("url(") {
        out.push_str(&rest[..at]);
        let inner = &rest[at + 4..];
        let end = inner.find(')')?;
        let target = inner[..end].trim().trim_matches(['"', '\'']);
        let id = target.strip_prefix('#')?;
        let _ = write!(out, "url(#{scope}-{id})");
        rest = &inner[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: &str = "xmlns=\"http://www.w3.org/2000/svg\"";

    fn cleaned(body: &str) -> String {
        clean(&format!("<svg {NS} width=\"100\" height=\"50\">{body}</svg>"), "e").unwrap().svg
    }

    #[test]
    fn drawing_is_kept_and_ids_are_scoped() {
        let svg = cleaned(
            r##"<defs><linearGradient id="g"><stop offset="0" stop-color="#fff"/></linearGradient></defs><rect fill="url(#g)" width="10" height="5"/><use href="#g"/><text x="1">a &amp; b</text>"##,
        );
        assert!(svg.starts_with(&format!("<svg {NS} width=\"100\" height=\"50\">")));
        assert!(svg.contains("<linearGradient id=\"e-g\">"));
        assert!(svg.contains("fill=\"url(#e-g)\"") && svg.contains("href=\"#e-g\""));
        assert!(svg.contains(">a &amp; b</text>"));
    }

    #[test]
    fn anything_that_runs_or_loads_is_dropped() {
        let svg = cleaned(concat!(
            r#"<script>x()</script><rect x="1" onclick="x()" width="2" height="2"/>"#,
            r#"<image href = "https://x.example/t.png"/><style>@import "https://x.example/a.css";</style>"#,
            r##"<a href="#a"><set attributeName="href" to="https://x.example"/></a>"##,
            r#"<rect fill="url(https://x.example/f)" style="fill:red" class="host"/>"#,
            r#"<foreignObject><div xmlns="http://www.w3.org/1999/xhtml" onclick="x()"/></foreignObject>"#,
        ));
        for banned in
            ["script", "onclick", "x.example", "style", "set ", "class", "foreignObject", "<a"]
        {
            assert!(!svg.contains(banned), "{banned} in {svg}");
        }
        assert!(svg.contains("<rect x=\"1\" width=\"2\" height=\"2\"></rect>"), "{svg}");
    }

    #[test]
    fn markup_that_is_not_well_formed_is_refused() {
        let svg = format!(r#"<svg {NS} width="1" height="1"><rect x="1"onclick="x()"/></svg>"#);
        assert!(clean(&svg, "e").is_none());
    }

    #[test]
    fn only_sized_svg_documents_are_accepted() {
        assert!(clean("<div/>", "e").is_none());
        assert!(clean("<svg/>", "e").is_none(), "no namespace");
        assert!(clean(&format!("<svg {NS}/>"), "e").is_none(), "no size");
        assert!(clean("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\">&a;</svg>", "e").is_none());
        let c = clean(&format!("<svg {NS} viewBox=\"0 0 30 20\"/>"), "e").unwrap();
        assert_eq!((c.width, c.height), (30.0, 20.0));
    }
}
