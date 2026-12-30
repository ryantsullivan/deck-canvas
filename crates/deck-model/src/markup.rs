//! The light text markup every text frame uses, the same dialect Claude writes everywhere:
//!
//! - `**semibold**` marks a run as bold,
//! - `[[accent phrase]]` marks a run in the pack's accent colour,
//! - a line starting with `- ` is a bullet, and two leading spaces per level indent it,
//! - `{{fact:key}}` cites a number of `facts.json` (see [`crate::facts`]),
//! - a blank line is kept as an empty paragraph,
//! - `<span class="late">` and the other tags that stand in a line (`b`, `i`, `em`, `strong`, `a`)
//!   set some of the words another way; `<span class="mark good"></span>` is a mark,
//! - a backslash before a marker keeps it as the characters it is.
//!
//! Anything else is plain text. Markers that are not closed are kept as the characters they are.

use crate::facts;

/// One paragraph of a text frame.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Paragraph {
    /// 0 for a plain paragraph, 1 for a bullet, 2 for a bullet one level in, and so on.
    pub bullet: u8,
    pub runs: Vec<Run>,
}

/// A stretch of text with one look.
#[derive(Clone, Debug, PartialEq, Eq, Default, serde::Serialize)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub accent: bool,
    /// The key of the fact this is the value of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
    /// The tags it stands in, as written, the outer one first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl Paragraph {
    /// The paragraph's text without markup.
    pub fn plain(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// Parse a text frame's markup into paragraphs.
pub fn parse(text: &str) -> Vec<Paragraph> {
    text.split('\n')
        .map(|line| {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let indent = line.len() - line.trim_start_matches(' ').len();
            let rest = &line[indent..];
            match rest.strip_prefix("- ") {
                // Nine levels, as many as a slide's text frame has.
                Some(item) => Paragraph { bullet: (indent / 2).min(8) as u8 + 1, runs: runs(item) },
                None => Paragraph { bullet: 0, runs: runs(line) },
            }
        })
        .collect()
}

/// The text without markup, paragraphs joined by newlines.
pub fn plain(text: &str) -> String {
    parse(text).iter().map(Paragraph::plain).collect::<Vec<_>>().join("\n")
}

/// A piece of a line: words, or where a look starts or ends.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Token<'a> {
    Text(String),
    Bold(bool),
    Accent(bool),
    /// An opening tag as it is written, and the closing one.
    Open(&'a str),
    Close,
    Fact(&'a str, &'a str),
}

/// The tags that can stand in a line.
const TAGS: [&str; 6] = ["span", "b", "strong", "i", "em", "a"];

/// The opening tag a text starts with, when it is closed further on.
fn opens(text: &str) -> Option<(&str, &str)> {
    let end = text.find('>')?;
    let tag = &text[..=end];
    let name = tag[1..end].split(char::is_whitespace).next()?;
    let closes = format!("</{name}>");
    (TAGS.contains(&name) && text[end..].contains(&closes)).then_some((tag, name))
}

/// The pieces of a line, in order. A marker counts only when its partner comes later in the line,
/// or when it closes one.
pub(crate) fn tokens(line: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let (mut bold, mut accent) = (false, false);
    let mut open: Vec<&str> = Vec::new();
    let mut current = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        let mut found = None;
        if let Some(after) = rest.strip_prefix('\\') {
            let kept =
                ["**", "[[", "]]", "<", "- ", "\\"].into_iter().find(|m| after.starts_with(m));
            if let Some(kept) = kept.filter(|m| *m != "- " || rest.len() == line.len()) {
                current.push_str(kept);
                rest = &after[kept.len()..];
                continue;
            }
        } else if let Some(after) = rest.strip_prefix("**")
            && (bold || after.contains("**"))
        {
            bold = !bold;
            found = Some((Token::Bold(bold), after));
        } else if !accent
            && let Some(after) = rest.strip_prefix("[[")
            && after.contains("]]")
        {
            accent = true;
            found = Some((Token::Accent(true), after));
        } else if accent && let Some(after) = rest.strip_prefix("]]") {
            accent = false;
            found = Some((Token::Accent(false), after));
        } else if let Some((key, Some(value), after)) = facts::citation(rest) {
            found = Some((Token::Fact(key, value), after));
        } else if rest.starts_with('<') {
            if let Some((tag, name)) = opens(rest) {
                open.push(name);
                found = Some((Token::Open(tag), &rest[tag.len()..]));
            } else if let Some(name) = open.last()
                && let Some(after) =
                    rest.strip_prefix("</").and_then(|r| r.strip_prefix(name)?.strip_prefix('>'))
            {
                open.pop();
                found = Some((Token::Close, after));
            }
        }
        match found {
            Some((token, after)) => {
                if !current.is_empty() {
                    out.push(Token::Text(std::mem::take(&mut current)));
                }
                out.push(token);
                rest = after;
            }
            None => {
                let c = rest.chars().next().expect("rest is not empty");
                current.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !current.is_empty() {
        out.push(Token::Text(current));
    }
    out
}

/// Words with a backslash before each marker in them, so that they read as the characters they are.
pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mark = ["**", "[[", "]]"].into_iter().find(|m| rest.starts_with(m));
        let tag = rest
            .strip_prefix('<')
            .is_some_and(|r| r.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()));
        // One before something that a backslash keeps would keep it too.
        let slash = rest
            .strip_prefix('\\')
            .is_some_and(|r| ["**", "[[", "]]", "<", "\\"].iter().any(|m| r.starts_with(m)));
        if mark.is_some() || tag || slash {
            out.push('\\');
        }
        let n = mark.map_or(c.len_utf8(), str::len);
        out.push_str(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

fn runs(line: &str) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut now = Run::default();
    let mut add = |run: Run| match out.last_mut() {
        Some(last) if last.alike(&run) && last.fact.is_none() && !run.text.is_empty() => {
            last.text.push_str(&run.text)
        }
        _ => out.push(run),
    };
    let mut bare = false;
    for token in tokens(line) {
        let opened = matches!(token, Token::Open(_));
        match token {
            Token::Text(text) => add(Run { text, ..now.clone() }),
            Token::Bold(on) => now.bold = on,
            Token::Accent(on) => now.accent = on,
            Token::Open(tag) => now.tags.push(tag.into()),
            Token::Close => {
                // A mark has no words, and still stands in its place.
                if bare {
                    add(now.clone());
                }
                now.tags.pop();
            }
            Token::Fact(key, value) => {
                add(Run { text: value.into(), fact: Some(key.into()), ..now.clone() })
            }
        }
        bare = opened;
    }
    if out.is_empty() {
        out.push(Run::default());
    }
    out
}

impl Run {
    /// Whether another run looks the same.
    pub fn alike(&self, other: &Run) -> bool {
        self.bold == other.bold
            && self.accent == other.accent
            && self.fact == other.fact
            && self.tags == other.tags
    }
}

/// The text with every word in bold. A line with a loose `**` in it cannot say so, and stays as it is.
pub fn bold(text: &str) -> String {
    let line = |line: &str| {
        if line.matches("**").count() % 2 == 1 {
            return line.to_string();
        }
        let line = line.replace("**", "");
        let level = line.trim_start().strip_prefix("- ").unwrap_or(&line);
        let (mark, words) = line.split_at(line.len() - level.len());
        if words.trim().is_empty() { line } else { format!("{mark}**{words}**") }
    };
    text.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// The words of a text frame without markup, for density and bold-share checks.
pub fn words(text: &str) -> usize {
    plain(text).split_whitespace().count()
}

/// The share of words set in bold, from 0 to 1.
pub fn bold_share(text: &str) -> f64 {
    let paragraphs = parse(text);
    let (mut bold, mut all) = (0usize, 0usize);
    for run in paragraphs.iter().flat_map(|p| &p.runs) {
        let n = run.text.split_whitespace().count();
        all += n;
        if run.bold {
            bold += n;
        }
    }
    if all == 0 { 0.0 } else { bold as f64 / all as f64 }
}

/// Whether words are written from the right, going by their first letter: Hebrew, Arabic and the
/// scripts between them, and their older forms.
pub fn from_right(text: &str) -> bool {
    let first = text.chars().find(|c| c.is_alphabetic());
    first.is_some_and(
        |c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, bold: bool, accent: bool) -> Run {
        Run { text: text.into(), bold, accent, ..Run::default() }
    }

    #[test]
    fn bold_and_accent_runs() {
        let p = &parse("Frees **1,200 hours** a [[quarter]]")[0];
        assert_eq!(
            p.runs,
            [
                run("Frees ", false, false),
                run("1,200 hours", true, false),
                run(" a ", false, false),
                run("quarter", false, true)
            ]
        );
    }

    #[test]
    fn the_first_letter_says_which_side_words_begin() {
        assert!(from_right("**12** ימים להמתנה"));
        assert!(from_right("المطالبات"));
        assert!(!from_right("Claims in עברית"));
        assert!(!from_right("2027"));
    }

    #[test]
    fn bullets_and_levels() {
        let ps = parse("Lead\n- one\n  - one point one\n\n- two");
        let levels: Vec<u8> = ps.iter().map(|p| p.bullet).collect();
        assert_eq!(levels, [0, 1, 2, 0, 1]);
        assert_eq!(ps[2].plain(), "one point one");
        assert_eq!(ps[3].plain(), "");
    }

    #[test]
    fn tags_and_backslashes() {
        let p =
            &parse("On <span class=\"late\">27 **Feb**</span><span class=\"mark\"></span> 1 < 2")
                [0];
        let got: Vec<(&str, bool, usize)> =
            p.runs.iter().map(|r| (r.text.as_str(), r.bold, r.tags.len())).collect();
        assert_eq!(
            got,
            [
                ("On ", false, 0),
                ("27 ", false, 1),
                ("Feb", true, 1),
                ("", false, 1),
                (" 1 < 2", false, 0)
            ]
        );
        for odd in ["a ** b ** c", "[[x]] </b> <i>", "\\** and \\", "1 < 2 <b"] {
            assert_eq!(plain(&escaped(odd)), odd);
        }
        assert_eq!(parse("\\- not a bullet")[0].plain(), "- not a bullet");
    }

    #[test]
    fn unclosed_markers_stay_as_text() {
        assert_eq!(parse("a ** b")[0].runs, [run("a ** b", false, false)]);
        assert_eq!(parse("a [[ b")[0].runs, [run("a [[ b", false, false)]);
        assert_eq!(plain("**bold [[both]]**"), "bold both");
    }

    #[test]
    fn words_and_bold_share() {
        assert_eq!(words("- **Four** words here now"), 4);
        assert!((bold_share("**Two words** and two") - 0.5).abs() < 1e-9);
        assert_eq!(bold_share(""), 0.0);
    }

    #[test]
    fn deep_indents_stop_at_the_ninth_level() {
        let line = format!("{}- deep", " ".repeat(600));
        assert_eq!(parse(&line)[0].bullet, 9);
    }
}
