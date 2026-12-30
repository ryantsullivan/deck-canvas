//! The talk track: the speaker notes as a script to rehearse with, in Markdown, so it reads well as
//! it is and prints from any editor. Each slide has its line to say, its points, how long they take
//! to say and what comes next.

use std::fmt::Write;

use deck_model::fit::{thai, unspaced};
use deck_model::markup::{self, Paragraph};

/// How fast people speak to a room, in words a minute.
const PACE: f64 = 130.0;

pub struct ScriptSlide<'a> {
    /// The slide's title without markup.
    pub title: Option<&'a str>,
    /// Speaker notes in the light markup.
    pub notes: Option<&'a str>,
    /// How many times to press before the next slide, for elements that come in on a step.
    pub steps: usize,
}

/// Text that Markdown would read as marks, kept as the characters it is.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\`*_[]<>#|~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    // A line that starts like a list or a rule.
    let marker = text.trim_start_matches(|c: char| c.is_ascii_digit());
    match marker.chars().next() {
        Some('.' | ')') if marker.len() < text.len() => {
            out.insert(text.len() - marker.len(), '\\');
        }
        Some('-' | '+' | '=') if marker.len() == text.len() => out.insert(0, '\\'),
        _ => {}
    }
    out
}

/// A paragraph's words in Markdown, bold where they are bold.
fn words(p: &Paragraph) -> String {
    let mut out = String::new();
    // Bold words are one phrase where their colour changes too.
    for runs in p.runs.chunk_by(|a, b| a.bold == b.bold) {
        let whole: String = runs.iter().map(|r| r.text.as_str()).collect();
        if !runs[0].bold {
            out.push_str(&whole);
            continue;
        }
        // The marks go against letters and digits, with the spaces and the punctuation around them
        // outside: Markdown does not take a mark between punctuation and a letter for one.
        let outside = |c: char| !c.is_alphanumeric();
        let inner = whole.trim_matches(outside);
        if inner.is_empty() {
            out.push_str(&whole);
            continue;
        }
        let start = whole.len() - whole.trim_start_matches(outside).len();
        let (before, after) = (&whole[..start], &whole[start + inner.len()..]);
        let _ = write!(out, "{before}\u{2}{inner}\u{2}{after}");
    }
    escaped(out.trim()).replace('\u{2}', "**")
}

/// How many words notes are. In a script without spaces, two characters stand for one, or four
/// in Thai, which is about as long to say.
fn count(notes: &str) -> usize {
    let plain = markup::plain(notes);
    let characters = plain.chars().filter(|c| unspaced(*c)).count();
    let in_thai = plain.chars().filter(|c| thai(*c)).count();
    let spaced = plain.split(|c: char| c.is_whitespace() || unspaced(c) || thai(c));
    spaced.filter(|w| w.chars().any(char::is_alphanumeric)).count()
        + characters.div_ceil(2)
        + in_thai.div_ceil(4)
}

/// How long `words` take to say, in the words a person would use.
fn time(words: usize) -> String {
    let seconds = words as f64 / PACE * 60.0;
    if seconds < 55.0 {
        // To the nearest five seconds, and never none.
        return format!("{} seconds", ((seconds / 5.0).round() as usize * 5).max(5));
    }
    let halves = (seconds / 30.0).round() as usize;
    match (halves / 2, halves % 2) {
        (1, 0) => "1 minute".into(),
        (minutes, 0) => format!("{minutes} minutes"),
        (minutes, _) => format!("{minutes}½ minutes"),
    }
}

/// The slides without notes, by their place in the talk.
pub fn silent(slides: &[ScriptSlide]) -> Vec<usize> {
    let empty = |s: &ScriptSlide| s.notes.is_none_or(|n| count(n) == 0);
    slides.iter().enumerate().filter(|(_, s)| empty(s)).map(|(i, _)| i + 1).collect()
}

pub fn write(title: &str, slides: &[ScriptSlide]) -> String {
    let all: usize = slides.iter().filter_map(|s| s.notes).map(count).sum();
    let many =
        if slides.len() == 1 { "1 slide".into() } else { format!("{} slides", slides.len()) };
    let mut out = format!("# {}\n\nTalk track for {many}", escaped(title.trim()));
    if all > 0 {
        let _ = write!(out, ", about {} at {PACE} words a minute", time(all));
    }
    out.push_str(".\n");
    let name = |i: usize| {
        let title = slides[i].title.map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "));
        title.filter(|t| !t.is_empty()).map_or("Untitled slide".into(), |t| escaped(&t))
    };
    for (i, slide) in slides.iter().enumerate() {
        let _ = write!(out, "\n## {}. {}\n\n", i + 1, name(i));
        let notes = slide.notes.unwrap_or("");
        let mut cues = Vec::new();
        if count(notes) > 0 {
            cues.push(format!("About {}", time(count(notes))));
        }
        match slide.steps {
            0 => {}
            1 => cues.push("1 step to bring in".into()),
            n => cues.push(format!("{n} steps to bring in")),
        }
        if !cues.is_empty() {
            let _ = write!(out, "_{}_\n\n", cues.join(" · "));
        }
        if count(notes) == 0 {
            out.push_str("No notes for this slide yet.\n");
        }
        // The first line is the one to say, when it is not a point already.
        let mut first = true;
        // The levels of the points this one is under, so that none is skipped: Markdown takes a
        // point set too far in for code.
        let mut under: Vec<u8> = Vec::new();
        for p in markup::parse(notes) {
            let text = words(&p);
            if text.is_empty() {
                continue;
            }
            match p.bullet {
                0 => {
                    if !first {
                        out.push('\n');
                    }
                    let _ = writeln!(out, "{}{text}", if first { "> " } else { "" });
                    under.clear();
                }
                level => {
                    if !first && under.is_empty() {
                        out.push('\n');
                    }
                    under.retain(|above| *above < level);
                    let _ = writeln!(out, "{}- {text}", "  ".repeat(under.len()));
                    under.push(level);
                }
            }
            first = false;
        }
        if i + 1 < slides.len() {
            let _ = write!(out, "\n_Next: {}_\n", name(i + 1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide<'a>(title: Option<&'a str>, notes: Option<&'a str>, steps: usize) -> ScriptSlide<'a> {
        ScriptSlide { title, notes, steps }
    }

    #[test]
    fn a_script_has_the_line_the_points_the_time_and_what_is_next() {
        let slides = [
            slide(
                Some("Claims wait nine days"),
                Some(
                    "Open with **the wait** itself.\n\n- It is 9 days_today\n    - 1. of 3\nThen stop.",
                ),
                2,
            ),
            slide(None, Some("- One point\n- 2026. A year"), 0),
            slide(Some("The *ask*\nin full"), Some(" \n"), 1),
        ];
        let out = write("Claims #1", &slides);
        let expected = "# Claims \\#1\n\nTalk track for 3 slides, about 10 seconds at 130 words a minute.\n\
\n## 1. Claims wait nine days\n\n_About 5 seconds · 2 steps to bring in_\n\n\
> Open with **the wait** itself.\n\n- It is 9 days\\_today\n  - 1\\. of 3\n\nThen stop.\n\n_Next: Untitled slide_\n\
\n## 2. Untitled slide\n\n_About 5 seconds_\n\n- One point\n- 2026\\. A year\n\n_Next: The \\*ask\\* in full_\n\
\n## 3. The \\*ask\\* in full\n\n_1 step to bring in_\n\nNo notes for this slide yet.\n";
        assert_eq!(out, expected);
        assert_eq!(silent(&slides), [3]);
    }

    #[test]
    fn bold_stays_one_phrase_and_other_scripts_take_their_time() {
        let bold = words(&markup::parse("**[[9 days]], not 4**, *then* 5")[0]);
        assert_eq!(bold, "**9 days, not 4**, \\*then\\* 5");
        assert_eq!(words(&markup::parse("**50%**of **(a) b.**")[0]), "**50**%of (**a) b**.");
        assert_eq!(count(&"\u{4F60}\u{597D}".repeat(130)), 130);
        assert_eq!(count(&"\u{0E01}".repeat(260)), 65);
        assert_eq!(count("- two words, \u{2014} no more"), 4);
    }

    #[test]
    fn points_nest_by_what_they_are_under() {
        let notes = "Say it\n  - a\n  - b\n      - c\n      - d\n- e";
        let out = write("T", &[slide(None, Some(notes), 0)]);
        assert!(out.ends_with("> Say it\n\n- a\n- b\n  - c\n  - d\n- e\n"), "{out}");
    }

    #[test]
    fn times_are_said_the_way_people_say_them() {
        let said = [1, 65, 130, 195, 1300].map(time);
        assert_eq!(said, ["5 seconds", "30 seconds", "1 minute", "1½ minutes", "10 minutes"]);
    }
}
