//! The HTML a slide is kept in: a short list of tags, read by a small reader of our own. Anything
//! outside the list is refused, with its name, or kept as it is when it comes from a file.

use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    El(El),
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct El {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
}

/// The tags a slide is written with. `docs/SLIDES.md` says what each is for.
pub const TAGS: &[&str] = &[
    "section",
    "style",
    "div",
    "header",
    "footer",
    "aside",
    "h1",
    "h2",
    "h3",
    "p",
    "ul",
    "li",
    "span",
    "b",
    "strong",
    "i",
    "em",
    "a",
    "br",
    "table",
    "colgroup",
    "col",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    "img",
    "chart",
    "diagram",
    "connector",
    "block",
    "other",
];
/// The tags that stand in a line of words.
pub const INLINE: &[&str] = &["span", "b", "strong", "i", "em", "a"];
const VOID: &[&str] = &[
    "br", "img", "col", "area", "base", "embed", "hr", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
const MAX_DEPTH: usize = 40;

impl El {
    pub fn new(tag: &str) -> Self {
        Self { tag: tag.into(), ..Self::default() }
    }

    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.attrs.push((name.into(), value.into()));
        self
    }

    pub fn push(&mut self, el: El) {
        self.kids.push(Node::El(el));
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        match self.attrs.iter_mut().find(|(n, _)| n == name) {
            Some((_, v)) => *v = value.into(),
            None => self.attrs.push((name.into(), value.into())),
        }
    }

    pub fn els(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| match k {
            Node::El(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    /// Every element inside, at any depth, in order, this one first.
    pub fn all(&self) -> Vec<&El> {
        let mut out = vec![self];
        for e in self.els() {
            out.extend(e.all());
        }
        out
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for k in &self.kids {
            match k {
                Node::Text(t) => out.push_str(t),
                Node::El(e) if e.tag == "br" => out.push('\n'),
                Node::El(e) => out.push_str(&e.text()),
            }
        }
        out
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        self.put(&mut out);
        out
    }

    /// Whether an inline element in this one is a thing of its own, as the parts of a row are.
    fn apart(&self, e: &El) -> bool {
        e.attr("id").is_some() && !INLINE.contains(&self.tag.as_str())
    }

    fn put(&self, out: &mut String) {
        let _ = write!(out, "<{}", self.tag);
        for (n, v) in &self.attrs {
            match v.is_empty() {
                true => {
                    let _ = write!(out, " {n}");
                }
                false => {
                    let _ = write!(out, " {n}=\"{}\"", escape(v).replace('"', "&quot;"));
                }
            }
        }
        out.push('>');
        if VOID.contains(&self.tag.as_str()) {
            return;
        }
        // What only arranges others has each of them on a line of its own, so that a change to one
        // of them is a change to its lines.
        let block = |e: &El| !INLINE.contains(&e.tag.as_str()) && e.tag != "br";
        let open = !matches!(self.tag.as_str(), "tr" | "li" | "p")
            && self.kids.iter().all(|k| matches!(k, Node::El(e) if block(e) || self.apart(e)));
        for (i, k) in self.kids.iter().enumerate() {
            if open {
                out.push('\n');
            }
            match k {
                Node::Text(t) if raw(&self.tag) => out.push_str(t),
                Node::Text(t) if data(&self.tag) => out.push_str(&escape(t)),
                Node::Text(t) => {
                    // At the end of a line a space would be lost.
                    let edge = |k: Option<&Node>| match k {
                        None => !INLINE.contains(&self.tag.as_str()),
                        Some(Node::El(e)) => ends_line(&e.tag),
                        Some(Node::Text(_)) => false,
                    };
                    let mut t = spelled(t);
                    if t.starts_with(' ') && edge(i.checked_sub(1).and_then(|i| self.kids.get(i))) {
                        t.replace_range(..1, "&#32;");
                    }
                    if t.ends_with(' ') && edge(self.kids.get(i + 1)) {
                        t.truncate(t.len() - 1);
                        t.push_str("&#32;");
                    }
                    out.push_str(&t);
                }
                Node::El(e) => e.put(out),
            }
        }
        if open && !self.kids.is_empty() {
            out.push('\n');
        }
        let _ = write!(out, "</{}>", self.tag);
    }
}

/// Whether the words of a tag are its own language, and not HTML.
fn raw(tag: &str) -> bool {
    matches!(tag, "style" | "script")
}

/// Whether spaces and line breaks in a tag are kept: its words are data.
fn data(tag: &str) -> bool {
    matches!(tag, "chart" | "other")
}

/// Whether a line of words ends at a tag.
fn ends_line(tag: &str) -> bool {
    tag == "br" || !(INLINE.contains(&tag) || tag == "img")
}

/// Text as it is written: a space that would be lost beside another is spelled out.
fn spelled(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in escape(text).chars() {
        match c {
            ' ' if out.ends_with(' ') => out.push_str("&#32;"),
            '\t' => out.push_str("&#9;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.into();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let found = end.and_then(|end| Some((named(&rest[1..end])?, end + 1)));
        // An `&` that names no character is what it looks like, as in a browser.
        let (c, taken) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[taken..];
    }
    out.push_str(rest);
    out
}

/// The character that stands between `&` and `;` by its name or its number.
fn named(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "rarr" => '→',
        "middot" => '·',
        "bull" => '•',
        _ => {
            let n = name.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            };
            return char::from_u32(code?).filter(|c| !c.is_control() || *c == '\t');
        }
    })
}

/// What was read that this version does not know: tags it keeps as they are.
#[derive(Debug, Default)]
pub struct Read {
    pub el: El,
    pub strange: Vec<String>,
}

/// Read a file with one element at the top. A tag that is not on the list is an error.
pub fn parse(text: &str) -> Result<El, String> {
    let read = keep(text)?;
    match read.strange.first() {
        None => Ok(read.el),
        Some(tag) => Err(refusal(tag)),
    }
}

/// What to say of a tag that is not on the list, or of an attribute that would run something, whose
/// name begins with an @.
pub fn refusal(tag: &str) -> String {
    if let Some(attr) = tag.strip_prefix('@') {
        return format!("{attr} is not used in slides: a slide never runs code.");
    }
    let instead = match tag {
        "ol" => "Write a <ul>, or give each item a <span class=\"number\">.",
        "svg" | "canvas" | "path" => {
            "Use a <chart>, an icon (<span data-icon=\"name\">), or the draw tool."
        }
        "u" | "s" | "sup" | "sub" | "small" | "mark" | "code" => "Use a <span> with a style.",
        "h4" | "h5" | "h6" | "article" | "main" | "nav" | "figure" | "figcaption"
        | "blockquote" => "Use a <div> with a class.",
        "link" | "script" | "iframe" | "object" | "embed" => "A slide loads and runs nothing.",
        _ => return format!("<{tag}> is not used in slides. These are: {}.", TAGS.join(", ")),
    };
    format!("<{tag}> is not used in slides. {instead}")
}

/// Read some elements of a slide, one after another.
pub fn parts(text: &str) -> Result<Vec<Node>, String> {
    Ok(parse(&format!("<section>{text}</section>"))?.kids)
}

/// Read a file with one element at the top, and name the tags in it that are not on the list.
pub fn keep(text: &str) -> Result<Read, String> {
    let mut strange = Vec::new();
    let mut open: Vec<El> = vec![El::new("")];
    let mut rest = text;
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            add_text(open.last_mut().expect("the top"), rest, "")?;
            break;
        };
        add_text(open.last_mut().expect("the top"), &rest[..at], &rest[at..])?;
        rest = &rest[at..];
        if let Some(inside) = rest.strip_prefix("<!--") {
            rest = &inside[inside.find("-->").ok_or("A comment does not end.")? + 3..];
        } else if rest.get(..9).is_some_and(|s| s.eq_ignore_ascii_case("<!doctype")) {
            rest = &rest[rest.find('>').ok_or("The first line does not end.")? + 1..];
        } else if let Some(close) = rest.strip_prefix("</") {
            let end = close.find('>').ok_or("A closing tag does not end.")?;
            let tag = close[..end].trim().to_ascii_lowercase();
            let el = open.pop().expect("the top");
            if el.tag != tag || open.is_empty() {
                return Err(format!(
                    "</{tag}> closes nothing that is open here (<{}> is).",
                    el.tag
                ));
            }
            open.last_mut().expect("the top").kids.push(Node::El(el));
            rest = &close[end + 1..];
        } else {
            let (mut el, closed, after) = tag(rest, &mut strange)?;
            rest = after;
            if !TAGS.contains(&el.tag.as_str()) && !strange.contains(&el.tag) {
                strange.push(el.tag.clone());
            }
            if raw(&el.tag) && !closed {
                let close = format!("</{}", el.tag);
                let ends = |at: &usize| {
                    let there = rest.get(*at..at + close.len());
                    there.is_some_and(|s| s.eq_ignore_ascii_case(&close))
                };
                let end = rest.match_indices("</").map(|(at, _)| at).find(ends);
                let end = end.ok_or_else(|| format!("<{}> is never closed.", el.tag))?;
                if end > 0 {
                    el.kids.push(Node::Text(rest[..end].into()));
                }
                rest = &rest[end..];
                rest = &rest[rest.find('>').ok_or("A closing tag does not end.")? + 1..];
                open.last_mut().expect("the top").kids.push(Node::El(el));
                continue;
            }
            if closed || VOID.contains(&el.tag.as_str()) {
                open.last_mut().expect("the top").kids.push(Node::El(el));
            } else {
                open.push(el);
                if open.len() > MAX_DEPTH {
                    return Err("The page nests too deep.".into());
                }
            }
        }
    }
    if open.len() > 1 {
        return Err(format!("<{}> is never closed.", open.last().expect("one").tag));
    }
    let mut tops = open.remove(0).kids.into_iter().filter_map(|k| match k {
        Node::El(e) => Some(Ok(e)),
        Node::Text(t) if t.trim().is_empty() => None,
        Node::Text(t) => Some(Err(format!("“{}” is outside the page.", t.trim()))),
    });
    let first = tops.next().ok_or("The page is empty.")??;
    match tops.next() {
        None => Ok(Read { el: first, strange }),
        Some(_) => Err("A page has one element at the top, and this has more.".into()),
    }
}

/// Text with every stretch of spaces, tabs and line breaks as one space.
pub fn one_space(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            ' ' | '\t' | '\n' | '\r' if out.ends_with(' ') => {}
            ' ' | '\t' | '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn add_text(el: &mut El, text: &str, next: &str) -> Result<(), String> {
    if data(&el.tag) {
        el.kids.push(Node::Text(unescape(text)));
        return Ok(());
    }
    // Spaces, tabs and line breaks beside each other are one space, as in a browser, and none at
    // either end of a line.
    let text = one_space(text);
    let mut text = text.as_str();
    let inline = INLINE.contains(&el.tag.as_str());
    let starts = match el.kids.last() {
        None => !inline,
        Some(Node::El(e)) => ends_line(&e.tag),
        Some(Node::Text(_)) => false,
    };
    if starts {
        text = text.trim_start_matches(' ');
    }
    let ends = match next.strip_prefix('<') {
        None => true,
        Some(next) if next.starts_with('/') => !inline,
        Some(next) => {
            let end = next.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(next.len());
            end > 0 && ends_line(&next[..end].to_ascii_lowercase())
        }
    };
    if ends {
        text = text.trim_end_matches(' ');
    }
    if !text.is_empty() {
        match el.kids.last_mut() {
            // A comment stood between them.
            Some(Node::Text(before)) => before.push_str(&unescape(text)),
            _ => el.kids.push(Node::Text(unescape(text))),
        }
    }
    Ok(())
}

fn tag<'a>(text: &'a str, strange: &mut Vec<String>) -> Result<(El, bool, &'a str), String> {
    let mut rest = &text[1..];
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let name = rest[..end].to_ascii_lowercase();
    if name.is_empty() {
        let shown: String = rest.chars().take(20).collect();
        return Err(format!("“<{shown}” is not a tag. Write &lt; for the sign itself."));
    }
    let mut el = El::new(&name);
    rest = &rest[end..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            return Ok((el, true, after));
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Ok((el, false, after));
        }
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c)))
            .unwrap_or(rest.len());
        let attr = rest[..end].to_ascii_lowercase();
        if attr.is_empty() {
            return Err(format!("<{name}> cannot be read."));
        }
        if attr.starts_with("on") {
            // Kept in the file it came from, and refused in what a tool writes.
            strange.push(format!("@{attr}"));
        }
        rest = rest[end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
            if let Some(quote) = quote {
                let end = after[1..]
                    .find(quote)
                    .ok_or_else(|| format!("The value of {attr} does not end."))?;
                value = unescape(&after[1..=end]);
                rest = &after[end + 2..];
            } else {
                let end = after.find(|c: char| c.is_whitespace() || c == '>');
                let end = end.ok_or_else(|| format!("The value of {attr} does not end."))?;
                value = unescape(&after[..end]);
                rest = &after[end..];
            }
        }
        if el.attr(&attr).is_some() {
            return Err(format!("<{name}> has {attr} twice."));
        }
        el.attrs.push((attr, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back_the_same() {
        let text = "<section class=\"a\"><style>.a > p { flex:1 }</style>\n<div id=x>\n  <p>One  <b>two</b>, 3 &lt; 4<br>five </p> <!-- a note --> <span id=\"y\"></span></div></section>";
        let el = parse(text).unwrap();
        let p = el.els().nth(1).unwrap().els().next().unwrap();
        assert_eq!(p.kids[0], Node::Text("One ".into()));
        assert_eq!(p.kids[4], Node::Text("five".into()));
        let once = el.write();
        assert_eq!(parse(&once).unwrap(), el);
        assert_eq!(parse(&once).unwrap().write(), once);
        let mut odd = El::new("p");
        odd.kids =
            vec![Node::Text("  a  b\tc ".into()), Node::El(El::new("br")), Node::Text(" d".into())];
        assert_eq!(parse(&odd.write()).unwrap(), odd);
    }

    #[test]
    fn what_a_slide_cannot_hold_is_named_or_kept() {
        for (html, says) in [
            ("<section><script>if (a<b) x()</script></section>", "script"),
            ("<section><p onclick=\"x()\">a</p></section>", "onclick"),
            ("<section><ol><li>a</li></ol></section>", "<ul>"),
            ("<section><p>a</section>", "closes nothing"),
        ] {
            assert!(parse(html).unwrap_err().contains(says), "{html}");
        }
        let read = keep("<section><marquee dir=\"up\">a</marquee></section>").unwrap();
        assert_eq!(read.strange, ["marquee"]);
    }
}
