//! The words of a slide between their two forms: the light markup that the model keeps, and the tags of
//! the file.

use crate::markup::{Token, escaped, tokens};
use crate::web::html::{El, INLINE, Node, parts};

/// The words of one line as tags.
pub fn line(text: &str) -> Vec<Node> {
    /// What is open: a tag as an element, with the marker it came from.
    struct Open {
        el: El,
        mark: u8,
    }
    let mut open = vec![Open { el: El::new(""), mark: 0 }];
    fn close(open: &mut Vec<Open>, mark: u8) {
        // Markers may overlap, and tags may not: what opened later opens again.
        let Some(at) = open.iter().rposition(|o| o.mark == mark).filter(|at| *at > 0) else {
            return;
        };
        let later = open.split_off(at);
        let mut again = Vec::new();
        let mut inner: Option<El> = None;
        for (i, mut o) in later.into_iter().enumerate().rev() {
            if i > 0 {
                again.push(Open { el: El { kids: Vec::new(), ..o.el.clone() }, mark: o.mark });
            }
            if let Some(inner) = inner.take().filter(|e| !e.kids.is_empty()) {
                o.el.push(inner);
            }
            inner = Some(o.el);
        }
        if let Some(el) = inner.filter(|e| !e.kids.is_empty() || mark == 3) {
            open.last_mut().expect("the line").el.push(el);
        }
        open.extend(again.into_iter().rev());
    }
    let accent = || El::new("span").with("class", "accent");
    for token in tokens(text) {
        let top = &mut open.last_mut().expect("the line").el;
        match token {
            Token::Text(t) => top.kids.push(Node::Text(t)),
            Token::Fact(key, value) => {
                let mut fact = El::new("span").with("data-fact", key);
                fact.kids.push(Node::Text(value.into()));
                top.push(fact);
            }
            Token::Bold(true) => open.push(Open { el: El::new("b"), mark: 1 }),
            Token::Bold(false) => close(&mut open, 1),
            Token::Accent(true) => open.push(Open { el: accent(), mark: 2 }),
            Token::Accent(false) => close(&mut open, 2),
            Token::Open(tag) => {
                let name = tag[1..tag.len() - 1].split_whitespace().next().unwrap_or("span");
                let read = parts(&format!("{tag}</{name}>")).ok();
                let el = read.and_then(|mut kids| match kids.pop() {
                    Some(Node::El(e)) => Some(e),
                    _ => None,
                });
                open.push(Open { el: el.unwrap_or_else(|| El::new("span")), mark: 3 });
            }
            Token::Close => close(&mut open, 3),
        }
    }
    while open.len() > 1 {
        let mark = open.last().expect("one").mark;
        close(&mut open, mark);
    }
    join(open.remove(0).el.kids)
}

/// Texts beside each other as one.
fn join(kids: Vec<Node>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for k in kids {
        match (out.last_mut(), k) {
            (Some(Node::Text(a)), Node::Text(b)) => a.push_str(&b),
            (_, k) => out.push(k),
        }
    }
    out
}

/// Lines with a break between them.
fn broken(lines: &[&str]) -> Vec<Node> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push(Node::El(El::new("br")));
        }
        out.extend(line(l));
    }
    out
}

/// The level of a line's bullet, 0 for none, and its words.
fn bullet(line: &str) -> (usize, &str) {
    let rest = line.trim_start_matches(' ');
    match rest.strip_prefix("- ") {
        Some(words) => (((line.len() - rest.len()) / 2).min(8) + 1, words),
        None => (0, line),
    }
}

/// A list of the lines from the first on that are at least this deep.
fn list<'a>(lines: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>, level: usize) -> El {
    let mut ul = El::new("ul");
    while let Some((depth, words)) = lines.peek().map(|l| bullet(l)).filter(|(d, _)| *d >= level) {
        if depth == level {
            let mut li = El::new("li");
            li.kids = line(words);
            ul.push(li);
            lines.next();
            continue;
        }
        let inner = list(lines, level + 1);
        match ul.kids.last_mut() {
            Some(Node::El(li)) => li.push(inner),
            _ => {
                let mut li = El::new("li");
                li.push(inner);
                ul.push(li);
            }
        }
    }
    ul
}

/// The words of an element as what goes inside its tag, and the tag they need when it is not the one
/// they were given: lists are a `ul`, or a `div` with a `ul` in it.
pub fn inside(text: &str) -> (Option<&'static str>, Vec<Node>) {
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if lines.iter().all(|l| bullet(l).0 == 0) {
        return (None, broken(&lines));
    }
    let mut kids = Vec::new();
    let mut rest = lines.iter().copied().peekable();
    while let Some(next) = rest.peek() {
        if bullet(next).0 > 0 {
            kids.push(Node::El(list(&mut rest, 1)));
            continue;
        }
        let mut plain = Vec::new();
        while let Some(l) = rest.next_if(|l| bullet(l).0 == 0) {
            plain.push(l);
        }
        let mut p = El::new("p");
        p.kids = broken(&plain);
        kids.push(Node::El(p));
    }
    match &kids[..] {
        [Node::El(ul)] => (Some("ul"), ul.kids.clone()),
        _ => (Some("div"), kids),
    }
}

/// An opening tag as it is written.
fn opening(el: &El) -> String {
    let bare = El { kids: Vec::new(), ..el.clone() }.write();
    bare[..bare.len() - el.tag.len() - 3].to_string()
}

/// Whether a tag in a line has no marker of its own in the light markup, which then has the tag.
pub fn is_tag(e: &El) -> bool {
    let strong = matches!(e.tag.as_str(), "b" | "strong") && e.attrs.is_empty();
    let accent = matches!(&e.attrs[..], [(n, v)] if n == "class" && v == "accent");
    let fact = e.attr("data-fact").is_some();
    INLINE.contains(&e.tag.as_str()) && !(strong || fact || accent && e.tag == "span")
}

/// The light markup of what is in a line, with its breaks as new lines.
pub fn markup(kids: &[Node]) -> String {
    /// The markers that open and close the look of what is inside, by the tags around it.
    fn walk(kids: &[Node], around: &mut Vec<(String, String)>, bold: bool, out: &mut String) {
        for k in kids {
            match k {
                Node::Text(t) => {
                    let start = out.is_empty() || out.ends_with('\n');
                    // A dash that starts a line would make it a bullet.
                    if start && bullet(t).0 > 0 {
                        out.push('\\');
                    }
                    out.push_str(&escaped(&t.replace('\n', " ")));
                }
                Node::El(e) if e.tag == "br" => {
                    around.iter().rev().for_each(|(_, close)| out.push_str(close));
                    out.push('\n');
                    around.iter().for_each(|(open, _)| out.push_str(open));
                }
                Node::El(e) => {
                    let strong = matches!(e.tag.as_str(), "b" | "strong") && e.attrs.is_empty();
                    let accent = e.tag == "span"
                        && matches!(&e.attrs[..], [(n, v)] if n == "class" && v == "accent");
                    let within = |mark: &str| around.iter().any(|(open, _)| open == mark);
                    let marks = match (strong, accent) {
                        (true, _) if bold || e.kids.is_empty() => None,
                        (true, _) => Some(("**".into(), "**".into())),
                        (_, true) if within("[[") || e.kids.is_empty() => None,
                        (_, true) => Some(("[[".into(), "]]".into())),
                        _ => Some((opening(e), format!("</{}>", e.tag))),
                    };
                    let Some((open, close)) = marks else {
                        walk(&e.kids, around, bold, out);
                        continue;
                    };
                    out.push_str(&open);
                    around.push((open, close.clone()));
                    walk(&e.kids, around, bold || strong, out);
                    around.pop();
                    out.push_str(&close);
                }
            }
        }
    }
    let mut out = String::new();
    walk(kids, &mut Vec::new(), false, &mut out);
    out
}

/// Whether nothing but words, their looks and breaks is in there.
pub fn is_line(kids: &[Node]) -> bool {
    kids.iter().all(|k| match k {
        Node::Text(_) => true,
        Node::El(e) => e.tag == "br" || INLINE.contains(&e.tag.as_str()) && is_line(&e.kids),
    })
}

/// The markup of a list, when its items hold only words and lists.
pub fn of_list(ul: &El) -> Option<String> {
    fn walk(ul: &El, level: usize, out: &mut Vec<String>) -> Option<()> {
        for k in &ul.kids {
            let Node::El(li) = k else { return None };
            if li.tag != "li" || !li.attrs.is_empty() {
                return None;
            }
            let words = li.kids.iter().take_while(|k| !matches!(k, Node::El(e) if e.tag == "ul"));
            let words: Vec<Node> = words.cloned().collect();
            let lists = &li.kids[words.len()..];
            if !is_line(&words) || words.iter().any(|k| matches!(k, Node::El(e) if e.tag == "br")) {
                return None;
            }
            if !words.is_empty() || lists.is_empty() {
                out.push(format!("{}- {}", "  ".repeat(level), markup(&words)));
            }
            for l in lists {
                let Node::El(l) = l else { return None };
                if l.tag != "ul" || !l.attrs.is_empty() {
                    return None;
                }
                walk(l, level + 1, out)?;
            }
        }
        Some(())
    }
    let mut out = Vec::new();
    walk(ul, 0, &mut out)?;
    (!out.is_empty()).then(|| out.join("\n"))
}

/// The markup of bare paragraphs and lists one after another, when at least one is a list.
pub fn of_blocks(kids: &[Node]) -> Option<String> {
    let mut out = Vec::new();
    let mut lists = 0;
    for k in kids {
        let Node::El(e) = k else { return None };
        if !e.attrs.is_empty() {
            return None;
        }
        match e.tag.as_str() {
            "p" if is_line(&e.kids) => out.push(markup(&e.kids)),
            "ul" => {
                lists += 1;
                out.push(of_list(e)?);
            }
            _ => return None,
        }
    }
    (lists > 0).then(|| out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(text: &str) {
        let (tag, kids) = inside(text);
        let el = El { tag: tag.unwrap_or("p").into(), attrs: Vec::new(), kids };
        let read = crate::web::html::parse(&el.write()).unwrap();
        let back = match tag {
            None => markup(&read.kids),
            Some("ul") => of_list(&read).unwrap(),
            Some(_) => of_blocks(&read.kids).unwrap(),
        };
        assert_eq!(back, text, "{}", el.write());
    }

    #[test]
    fn words_come_back_from_their_tags() {
        for text in [
            "",
            "Frees **1,200 hours** a [[quarter]]",
            "**All [[of]] it**\nand  more",
            "- one\n- **two**\n  - two point one\n- three",
            "Lead\n\n- one\nAfter",
            "By <span class=\"late\">27 **Feb**</span> <span class=\"mark good\"></span>",
            "\\- a dash, \\** and \\<b> 1 < 2 & {{fact:saved}}",
        ] {
            there_and_back(text);
        }
    }

    #[test]
    fn markers_that_overlap_become_tags_that_do_not() {
        let mut p = El::new("p");
        p.kids = line("**a [[b** c]]");
        assert_eq!(
            p.write(),
            "<p><b>a <span class=\"accent\">b</span></b><span class=\"accent\"> c</span></p>"
        );
        let two = crate::web::html::parse("<p><b>a<br>b</b> c</p>").unwrap();
        assert_eq!(markup(&two.kids), "**a**\n**b** c");
    }
}
