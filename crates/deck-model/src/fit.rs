//! Line breaking and text height, so every renderer breaks lines in the same places and the fit
//! check can say when text runs out of its frame.
//!
//! Widths come from the pack's real fonts (see [`crate::fonts`]). Where nobody added any, as in a
//! unit test, a table of average advances for a sans such as Inter stands in.

use crate::fonts;
use crate::markup::{Paragraph, Run};

/// The least left indent of a bullet paragraph, for each level, in inches. The bullet sits one step
/// to the left of the text.
const BULLET_STEP: f64 = 0.25;
/// Line height as a multiple of the font size.
pub const LINE_HEIGHT: f64 = 1.2;
/// Space before a bullet paragraph, in points.
pub const BULLET_SPACE_PT: f64 = 3.0;
/// The inset of text inside a shape's text rectangle, in inches, on every side.
pub const SHAPE_INSET: f64 = 0.08;

/// The advance of a character in ems.
pub(crate) fn em(c: char) -> f64 {
    match c {
        ' ' => 0.27,
        'i' | 'j' | 'l' | '!' | '|' | '\'' | '.' | ',' | ':' | ';' => 0.26,
        'f' | 't' | 'r' | 'I' | '(' | ')' | '[' | ']' | '-' | '"' => 0.36,
        'm' | 'w' => 0.84,
        'M' | 'W' => 0.92,
        '@' | '%' | '&' => 0.8,
        '0'..='9' | '$' | '#' | '+' | '=' | '<' | '>' | '?' => 0.6,
        'a'..='z' => 0.55,
        'A'..='Z' => 0.68,
        '•' | '·' => 0.4,
        c if c.is_whitespace() => 0.27,
        c if (c as u32) >= 0x2E80 => 1.0,
        _ => 0.6,
    }
}

/// What a run of text is set in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type<'a> {
    pub font: &'a str,
    /// Size in points.
    pub size: f64,
    pub bold: bool,
}

impl Type<'_> {
    /// The same type, in bold when `bold` is set.
    pub fn or_bold(self, bold: bool) -> Self {
        Self { bold: self.bold || bold, ..self }
    }
}

/// The width of a run of text in inches.
pub fn width(text: &str, set: Type<'_>) -> f64 {
    let ems = fonts::width(text, set.font, set.bold)
        .unwrap_or_else(|| text.chars().map(em).sum::<f64>() * if set.bold { 1.05 } else { 1.0 });
    ems * set.size / 72.0
}

/// One laid-out line of a text frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The paragraph's bullet level, 0 for none.
    pub bullet: u8,
    /// The first line of its paragraph, which carries the bullet.
    pub first: bool,
    /// Whether [`BULLET_SPACE_PT`] is before the line.
    pub spaced: bool,
    /// The left indent of the text, in inches.
    pub indent: f64,
    pub runs: Vec<Run>,
    /// The line's width in inches, without trailing spaces.
    pub width: f64,
}

impl Line {
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// Text broken into lines for a frame `frame_w` inches wide.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrapped {
    pub lines: Vec<Line>,
    /// The height of all lines, in inches.
    pub height: f64,
}

/// Whether there is space before a paragraph: a bullet, or what comes after one, so that a list stands
/// as far from the words under it as its bullets do from each other.
pub fn spaced(paragraphs: &[Paragraph], i: usize) -> bool {
    paragraphs[i].bullet > 0 || (i > 0 && paragraphs[i - 1].bullet > 0)
}

/// How far in each level of bullets is, in inches: more for large text, or the bullet would touch the
/// words.
pub fn bullet_step(size: f64) -> f64 {
    BULLET_STEP.max(size / 72.0)
}

/// The left indent of a paragraph with a bullet at a level (1 is the first), in inches.
pub fn indent(bullet: u8, size: f64) -> f64 {
    f64::from(bullet) * bullet_step(size)
}

/// Break paragraphs into lines at spaces, and inside a word only when the word alone is wider
/// than the frame.
pub fn wrap(paragraphs: &[Paragraph], frame_w: f64, set: Type<'_>) -> Wrapped {
    let mut lines = Vec::new();
    let w = |r: &Run| width(&r.text, set.or_bold(r.bold));
    for (i, p) in paragraphs.iter().enumerate() {
        let apart = spaced(paragraphs, i);
        let indent = indent(p.bullet, set.size);
        let room = (frame_w - indent).max(0.0);
        let mut line: Vec<Run> = Vec::new();
        let mut line_w = 0.0;
        let mut first = true;
        let mut flush = |line: &mut Vec<Run>, line_w: &mut f64, first: &mut bool| {
            // Trailing spaces do not count toward the width and are dropped.
            if let Some(last) = line.last_mut() {
                last.text.truncate(last.text.trim_end().len());
            }
            line.retain(|r| !r.text.is_empty());
            let width = line.iter().map(w).sum();
            lines.push(Line {
                bullet: p.bullet,
                first: *first,
                spaced: *first && apart,
                indent,
                runs: std::mem::take(line),
                width,
            });
            *line_w = 0.0;
            *first = false;
        };
        for word in joined(&p.runs) {
            let word_w: f64 = word.iter().map(w).sum();
            // The spaces after a word may hang over the edge.
            let last = word.last().expect("a word has a piece");
            let hang = w(last) - width(last.text.trim_end(), set.or_bold(last.bold));
            if line_w + word_w - hang > room && !line.is_empty() {
                flush(&mut line, &mut line_w, &mut first);
            }
            if word_w - hang <= room {
                line_w += word_w;
                word.into_iter().for_each(|piece| push(&mut line, piece));
                continue;
            }
            // A word wider than the frame breaks between characters.
            for piece in word {
                let mut part = String::new();
                for c in piece.text.chars() {
                    part.push(c);
                    if line_w + width(part.trim_end(), set.or_bold(piece.bold)) > room
                        && (part.chars().count() > 1 || !line.is_empty())
                    {
                        let c = part.pop().unwrap();
                        push(&mut line, Run { text: std::mem::take(&mut part), ..piece.clone() });
                        flush(&mut line, &mut line_w, &mut first);
                        part.push(c);
                    }
                }
                let rest = Run { text: part, ..piece };
                line_w += w(&rest);
                push(&mut line, rest);
            }
        }
        flush(&mut line, &mut line_w, &mut first);
    }
    let line_h = set.size * LINE_HEIGHT / 72.0;
    let spaces = lines.iter().filter(|l| l.spaced).count() as f64;
    let height = lines.len() as f64 * line_h + spaces * BULLET_SPACE_PT / 72.0;
    Wrapped { lines, height }
}

/// The words of a paragraph, each the pieces of it that look different: a full stop after a bold
/// word belongs to it.
pub(crate) fn joined(runs: &[Run]) -> Vec<Vec<Run>> {
    let mut out: Vec<Vec<Run>> = Vec::new();
    let mut before = [' '; 2];
    for run in runs {
        for word in words(&run.text, before) {
            let piece = Run { text: word.to_string(), ..run.clone() };
            match out.last_mut() {
                Some(last) if !word.starts_with(|c| breaks(before, c)) => last.push(piece),
                _ => out.push(vec![piece]),
            }
            for c in word.chars() {
                before = [before[1], c];
            }
        }
    }
    out
}

/// Whether a character is of a script written without spaces: Chinese or Japanese.
pub fn unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
        | '\u{F900}'..='\u{FAFF}')
}

/// Whether a character is Thai, which has no spaces between words either. Where they end takes a
/// dictionary, so a phrase wraps like one long word.
pub fn thai(c: char) -> bool {
    // Without the sign of its currency, which goes with numbers.
    matches!(c, '\u{0E00}'..='\u{0E3E}' | '\u{0E40}'..='\u{0E7F}')
}

/// Whether a line may break before a character, given the two that come before it: after spaces,
/// after a dash between letters or numbers as browsers and PowerPoint do, and around a character of
/// a script without spaces, which keeps the punctuation that belongs to it.
fn breaks([first, a]: [char; 2], b: char) -> bool {
    let opens =
        |c: char| "([{\u{201C}\u{2018}\u{3008}\u{300A}\u{300C}\u{300E}\u{3010}\u{FF08}".contains(c);
    match (a, b) {
        (_, ' ') => false,
        (' ', _) => true,
        // Not after the one of a negative number.
        ('-' | '\u{2010}' | '\u{2013}' | '\u{2014}', _) => {
            (first.is_alphanumeric() || unspaced(b)) && b.is_alphanumeric()
        }
        _ => (unspaced(a) || unspaced(b)) && (b.is_alphanumeric() || opens(b)) && !opens(a),
    }
}

/// Whether a word is wider than its frame, and so broken between characters. A phrase in Thai is
/// not one word, so only what is between its characters counts.
pub(crate) fn breaks_words(paragraphs: &[Paragraph], w: f64, set: Type<'_>) -> bool {
    let wide = |word: &Vec<Run>| -> f64 {
        let (mut widest, mut stretch) = (0.0f64, 0.0);
        for run in word {
            for (i, part) in run.text.trim_end().split(thai).enumerate() {
                if i > 0 {
                    stretch = 0.0;
                }
                stretch += width(part, set.or_bold(set.bold || run.bold));
                widest = widest.max(stretch);
            }
        }
        widest
    };
    paragraphs
        .iter()
        .any(|p| joined(&p.runs).iter().any(|word| indent(p.bullet, set.size) + wide(word) > w))
}

/// The pieces of a text a line may break between, each with the spaces after it.
///
/// `before` is what the two characters ahead of the text are.
fn words(text: &str, mut before: [char; 2]) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        before = [before[1], rest.chars().next()?];
        let next = rest.char_indices().skip(1).find(|(_, c)| {
            let found = breaks(before, *c);
            // What comes next goes on from the last of this one.
            if !found {
                before = [before[1], *c];
            }
            found
        });
        let (word, tail) = rest.split_at(next.map_or(rest.len(), |(at, _)| at));
        rest = tail;
        Some(word)
    })
}

/// Add a piece to a line, joining it to the last run when they look the same.
fn push(line: &mut Vec<Run>, piece: Run) {
    match line.last_mut() {
        Some(last) if last.alike(&piece) => last.text.push_str(&piece.text),
        _ => line.push(piece),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::parse;

    #[test]
    fn scripts_without_spaces_break_between_characters() {
        let text = "\u{4F60}\u{597D}\u{3002}Under **writing**\u{300C}\u{4F60}\u{300D}.";
        let words: Vec<String> = joined(&parse(text)[0].runs)
            .iter()
            .map(|w| w.iter().map(|r| r.text.as_str()).collect())
            .collect();
        let whole = ["\u{4F60}", "\u{597D}\u{3002}Under ", "writing\u{300C}\u{4F60}\u{300D}."];
        assert_eq!(words, whole);
        let paragraphs = parse("\u{4F60}\u{597D}Underwriting");
        let set = Type { font: "Arial", size: 20.0, bold: false };
        let room = width("Underwriting", set) + 0.1;
        assert!(!breaks_words(&parse(&"\u{0E01}".repeat(90)), room, set));
        for long in ["\u{0E3F}1,250,000,000,000", "\u{0E01}Under**writing**again"] {
            assert!(breaks_words(&parse(long), room, set), "{long}");
        }
        assert!(!breaks_words(&paragraphs, room, set));
        let lines = super::wrap(&paragraphs, room, set).lines;
        assert_eq!(lines[1].runs[0].text, "Underwriting");
    }

    #[test]
    fn words_joined_by_a_dash_break_after_it() {
        let pieces =
            |text: &str| -> Vec<String> { super::words(text, [' '; 2]).map(Into::into).collect() };
        assert_eq!(pieces("well-**known** ABC-12"), ["well-**known** ", "ABC-", "12"]);
        assert_eq!(
            pieces("from -5 to 2020\u{2013}21"),
            ["from ", "-5 ", "to ", "2020\u{2013}", "21"]
        );
        assert_eq!(pieces("one - two --all"), ["one ", "- ", "two ", "--all"]);
        assert_eq!(
            pieces("\u{4F60}\u{2014}\u{2014}\u{597D}"),
            ["\u{4F60}\u{2014}\u{2014}", "\u{597D}"]
        );
        for across in ["well-**known**", "**well**-known", "**well-**known"] {
            assert_eq!(joined(&parse(across)[0].runs).len(), 2, "{across}");
        }
    }

    fn wrap(paragraphs: &[Paragraph], w: f64, size: f64, bold: bool) -> Wrapped {
        super::wrap(paragraphs, w, Type { font: "Inter", size, bold })
    }

    #[test]
    fn a_full_stop_stays_with_the_word_before_it() {
        let text = "Frees **1,900 hours**.";
        let set = |bold| Type { font: "Inter", size: 14.0, bold };
        let whole: f64 = width("Frees ", set(false)) + width("1,900 hours", set(true));
        let wrapped = wrap(&parse(text), whole + 0.001, 14.0, false);
        let lines: Vec<String> =
            wrapped.lines.iter().map(|l| l.runs.iter().map(|r| &*r.text).collect()).collect();
        assert_eq!(lines, ["Frees 1,900", "hours."]);
    }

    #[test]
    fn short_text_stays_on_one_line() {
        let w = wrap(&parse("A **short** title"), 10.0, 24.0, false);
        assert_eq!(w.lines.len(), 1);
        assert_eq!(w.lines[0].runs.len(), 3);
        assert_eq!(w.lines[0].text(), "A short title");
        assert!((w.height - 24.0 * 1.2 / 72.0).abs() < 1e-9);
    }

    #[test]
    fn long_text_breaks_at_spaces_and_keeps_every_word() {
        let text = "Automating intake frees nineteen hundred hours a quarter by the fourth quarter";
        let w = wrap(&parse(text), 4.0, 24.0, true);
        assert!(w.lines.len() >= 3, "{:?}", w.lines);
        assert!(w.lines.iter().all(|l| l.width <= 4.0 + 1e-9));
        let joined: Vec<String> = w.lines.iter().map(Line::text).collect();
        assert_eq!(joined.join(" "), text);
        assert!(w.lines[0].first && !w.lines[1].first);
    }

    #[test]
    fn bullets_indent_and_add_space() {
        let w = wrap(&parse("Lead\n- one\n  - two"), 6.0, 14.0, false);
        let indents: Vec<f64> = w.lines.iter().map(|l| l.indent).collect();
        assert_eq!(indents, [0.0, 0.25, 0.5]);
        // Large text has its bullets further from the words.
        let large = wrap(&parse("- one"), 6.0, 36.0, false);
        assert_eq!(large.lines[0].indent, 0.5);
        let line_h = 14.0 * 1.2 / 72.0;
        assert!((w.height - (3.0 * line_h + 2.0 * 3.0 / 72.0)).abs() < 1e-9);
        // What comes after a list is as far from it.
        let after = wrap(&parse("- one\nSo\nit is"), 6.0, 14.0, false);
        let apart: Vec<bool> = after.lines.iter().map(|l| l.spaced).collect();
        assert_eq!(apart, [true, true, false]);
    }

    #[test]
    fn a_word_wider_than_the_frame_breaks_inside() {
        let w = wrap(&parse("Supercalifragilisticexpialidocious"), 1.0, 24.0, false);
        assert!(w.lines.len() > 1);
        assert_eq!(
            w.lines.iter().map(Line::text).collect::<String>(),
            "Supercalifragilisticexpialidocious"
        );
        assert!(w.lines.iter().all(|l| l.width <= 1.0 + 1e-9 || l.text().chars().count() == 1));
    }

    #[test]
    fn empty_paragraphs_keep_their_line() {
        let w = wrap(&parse("a\n\nb"), 5.0, 14.0, false);
        assert_eq!(w.lines.len(), 3);
        assert!(w.lines[1].runs.is_empty());
    }
}
