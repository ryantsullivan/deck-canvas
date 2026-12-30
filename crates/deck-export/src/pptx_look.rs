//! The colours of a PowerPoint theme, and what is behind the text of a layout.

use std::collections::HashMap;

use deck_inputs::package::{all, attr, child};
use roxmltree::Node;

/// The colours of a theme, as a master names them.
pub(crate) struct Look {
    /// By the theme's names, such as `dk1` or `accent1`.
    colors: HashMap<String, String>,
    /// The colour each of the master's names stands for, such as `tx1` for `dk1`.
    map: HashMap<String, String>,
    /// Whether each of the theme's backgrounds is one colour.
    even: Vec<bool>,
}

/// What is behind the slides of a layout.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ground {
    Color(String),
    /// A picture, a pattern or a run of colours.
    Mixed,
}

impl Look {
    pub(crate) fn read(theme: Node, master: Node) -> Look {
        let mut colors = HashMap::new();
        let scheme = all(theme, "clrScheme").next();
        for slot in scheme.into_iter().flat_map(|s| s.children()).filter(Node::is_element) {
            let value = slot.children().find(Node::is_element);
            let hex = value.and_then(|v| attr(v, "lastClr").or_else(|| attr(v, "val")));
            if let Some(hex) = hex.and_then(color) {
                colors.insert(slot.tag_name().name().into(), hex);
            }
        }
        let fills = all(theme, "bgFillStyleLst").next();
        let fills = fills.into_iter().flat_map(|f| f.children()).filter(Node::is_element);
        let even = fills.map(|f| f.tag_name().name() == "solidFill").collect();
        Look { colors, map: child(master, "clrMap").map(names).unwrap_or_default(), even }
    }

    /// The same for a layout, which may have names of its own for the colours.
    pub(crate) fn on(mut self, layout: Node) -> Look {
        let own = child(layout, "clrMapOvr").and_then(|o| child(o, "overrideClrMapping"));
        self.map = own.map(names).unwrap_or(self.map);
        self
    }

    pub(crate) fn color(&self, name: &str) -> Option<&str> {
        let name = self.map.get(name).map_or(name, String::as_str);
        self.colors.get(name).map(String::as_str)
    }

    /// The colour of a fill. None for one that is mixed from another.
    pub(crate) fn fill(&self, fill: Node) -> Option<String> {
        let from = fill.children().find(Node::is_element).filter(|c| !c.has_children())?;
        self.base(from)
    }

    fn base(&self, from: Node) -> Option<String> {
        let value = attr(from, "lastClr").or_else(|| attr(from, "val"))?;
        match from.tag_name().name() {
            "schemeClr" => self.color(value).map(String::from),
            "srgbClr" | "sysClr" => color(value),
            _ => None,
        }
    }

    /// The background a layout or master sets, if it sets one. A shade of a colour is close enough
    /// to tell whether text can be read on it.
    pub(crate) fn ground(&self, of: Node) -> Option<Ground> {
        let ground = child(child(of, "cSld")?, "bg")?;
        let fill = child(ground, "bgPr").and_then(|p| child(p, "solidFill"));
        // The theme's backgrounds are counted from 1001.
        let even = |r: &Node| {
            let at = attr(*r, "idx").and_then(|i| i.parse::<usize>().ok()?.checked_sub(1001));
            at.and_then(|at| self.even.get(at)).copied().unwrap_or(false)
        };
        let from = fill.or_else(|| child(ground, "bgRef").filter(even));
        let shade = from.and_then(|fill| {
            let from = fill.children().find(Node::is_element)?;
            let part = |name| {
                let value = attr(child(from, name)?, "val")?.trim_end_matches('%');
                value.parse::<f64>().ok().map(|v| v / 100_000.0)
            };
            let (times, more) = (part("lumMod").unwrap_or(1.0), part("lumOff").unwrap_or(0.0));
            let hex = self.base(from)?;
            let channel = |at: usize| {
                let v = f64::from(u8::from_str_radix(&hex[at..at + 2], 16).ok()?);
                Some((v * times + 255.0 * more).round().clamp(0.0, 255.0) as u8)
            };
            Some(format!("#{:02x}{:02x}{:02x}", channel(1)?, channel(3)?, channel(5)?))
        });
        Some(shade.map_or(Ground::Mixed, Ground::Color))
    }
}

/// The colour each name stands for, in a master's own list or a layout's.
pub(crate) fn names(list: Node) -> HashMap<String, String> {
    list.attributes().map(|a| (a.name().into(), a.value().into())).collect()
}

/// A colour as the canvas writes it.
fn color(hex: &str) -> Option<String> {
    let whole = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    whole.then(|| format!("#{}", hex.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use roxmltree::Document;

    #[test]
    fn a_background_is_found_through_the_names_of_the_master() {
        let theme = Document::parse(
            "<t><clrScheme><dk1><sysClr val=\"windowText\" lastClr=\"000000\"/></dk1><lt2><srgbClr val=\"102A43\"/></lt2></clrScheme><bgFillStyleLst><solidFill/><gradFill/></bgFillStyleLst></t>",
        )
        .unwrap();
        let on = |bg: &str| {
            let own = "<clrMapOvr><overrideClrMapping bg1=\"dk1\"/></clrMapOvr>";
            let own = if bg.contains("bg1") { own } else { "" };
            let text = format!(
                "<m><cSld>{bg}</cSld><clrMap tx1=\"dk1\" bg2=\"lt2\" bg1=\"lt2\"/>{own}</m>"
            );
            let master = Document::parse(&text).unwrap();
            let root = master.root_element();
            Look::read(theme.root_element(), root).on(root).ground(root)
        };
        let color = |hex: &str| Some(Ground::Color(hex.into()));
        assert_eq!(on(""), None);
        let named = |idx: u32, name: &str| {
            on(&format!("<bg><bgRef idx=\"{idx}\"><schemeClr val=\"{name}\"/></bgRef></bg>"))
        };
        assert_eq!(named(1001, "bg2"), color("#102a43"));
        assert_eq!(named(1002, "bg2"), Some(Ground::Mixed));
        assert_eq!(named(1001, "bg1"), color("#000000"));
        let shade =
            "<schemeClr val=\"tx1\"><lumMod val=\"50000\"/><lumOff val=\"50000\"/></schemeClr>";
        let shade = format!("<bg><bgPr><solidFill>{shade}</solidFill></bgPr></bg>");
        assert_eq!(on(&shade), color("#808080"));
        assert_eq!(on("<bg><bgPr><blipFill/></bgPr></bg>"), Some(Ground::Mixed));
    }
}
