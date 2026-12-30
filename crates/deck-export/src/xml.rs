//! The little XML writing the parts need.

/// Escape text for an element body or a double-quoted attribute. Characters XML 1.0 cannot hold
/// (most control characters) are dropped.
pub fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// A `#rrggbb` colour as the `RRGGBB` OOXML wants.
pub fn hex(color: &str) -> String {
    color.trim_start_matches('#').to_ascii_uppercase()
}

/// The XML declaration every part starts with.
pub const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped_and_control_characters_dropped() {
        assert_eq!(esc("a < b & \"c\"\u{1}\n"), "a &lt; b &amp; &quot;c&quot;\n");
        assert_eq!(hex("#2f5d8a"), "2F5D8A");
    }
}
