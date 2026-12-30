//! A pack's rules (`rules.json`): what its brand never says, never draws, and how strictly check
//! holds a deck to the palette and the type scale. Read over the neutral pack's rules.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::check::{folded, has_phrase};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    /// Phrases that read as filler, found on word edges in any case.
    pub phrases: Vec<String>,
    /// Words with one right way to write them, such as a product's name.
    pub terms: Vec<Term>,
    /// Most words an action title may take.
    pub title_words: Option<usize>,
    /// Whether a colour, size or font from outside the pack blocks approval, not only warns.
    pub lock: bool,
    /// Finishes the brand does not use, by their name in an element's `style`, such as `shadow`.
    pub finishes: Vec<String>,
    /// Shapes the brand does not use, such as `roundRect`.
    pub shapes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Term {
    pub say: String,
    /// Other spellings, found on word edges exactly as written.
    pub not: Vec<String>,
}

/// `rules.json` as written: what it leaves out keeps the base's rule.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct File {
    /// Added to the base's phrases.
    phrases: Vec<String>,
    /// Phrases of the base this brand does say.
    allow: Vec<String>,
    terms: Vec<Term>,
    title_words: Option<usize>,
    lock: Option<bool>,
    finishes: Option<Vec<String>>,
    shapes: Option<Vec<String>>,
}

impl Rules {
    /// These rules with a pack's `rules.json` over them.
    pub fn with(&self, text: &str) -> Result<Rules, String> {
        let file: File = serde_json::from_str(text)
            .map_err(|e| format!("`rules.json` could not be read: {e}."))?;
        let mut out = self.clone();
        let plain = |p: &String| folded(p.trim());
        let allow: Vec<String> = file.allow.iter().map(plain).collect();
        out.phrases.retain(|p| !allow.contains(p));
        for phrase in file.phrases.iter().map(plain) {
            if !phrase.is_empty() && !out.phrases.contains(&phrase) {
                out.phrases.push(phrase);
            }
        }
        for term in file.terms {
            if !out.terms.contains(&term) {
                out.terms.push(term);
            }
        }
        out.title_words = file.title_words.or(out.title_words);
        out.lock = file.lock.unwrap_or(out.lock);
        out.finishes = file.finishes.unwrap_or(out.finishes);
        out.shapes = file.shapes.unwrap_or(out.shapes);
        Ok(out)
    }

    /// What is wrong with the words of `text`, each as the end of a sentence about who says them.
    pub fn wording(&self, text: &str) -> Vec<String> {
        let filler = self.phrases.iter().filter(|p| has_phrase(text, p)).map(|phrase| {
            format!("says \u{201c}{phrase}\u{201d}; say the specific thing instead.")
        });
        let terms = self.terms.iter().flat_map(|term| {
            // The right form may hold a wrong one, such as `Lark Claims` and `Claims`.
            let right: Vec<Range<usize>> = words(text, &term.say).collect();
            let wrong = move |not: &&String| {
                let inside =
                    |w: &Range<usize>| right.iter().any(|r| r.start <= w.start && w.end <= r.end);
                words(text, not).any(|w| !inside(&w))
            };
            term.not.iter().filter(wrong).map(|not| {
                format!("says \u{201c}{not}\u{201d}; write \u{201c}{}\u{201d}.", term.say)
            })
        });
        filler.chain(terms).collect()
    }
}

/// Where `word` is in `text` on word edges, exactly as written.
fn words<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let found = text.match_indices(word).filter(|_| !word.is_empty());
    found.map(|(at, _)| at..at + word.len()).filter(move |w| {
        edge(text[..w.start].chars().next_back()) && edge(text[w.end..].chars().next())
    })
}

#[cfg(test)]
mod tests {
    use crate::pack::Pack;

    #[test]
    fn a_packs_rules_go_over_the_neutral_ones() {
        let base = &Pack::neutral().rules;
        assert!(base.phrases.iter().any(|p| p == "deep dive") && !base.lock);
        let own = base
            .with(
                r#"{"phrases":["Synergy "],"allow":["Deep dive"],"titleWords":12,"lock":true,
                "terms":[{"say":"Lark Claims","not":["LarkClaims","Claims"]}],"shapes":["cloud"]}"#,
            )
            .unwrap();
        assert!(!own.phrases.iter().any(|p| p == "deep dive"));
        assert_eq!((own.title_words, own.lock, &own.finishes), (Some(12), true, &base.finishes));
        let said = own.wording("A deep dive into synergy");
        assert_eq!(said, ["says \u{201c}synergy\u{201d}; say the specific thing instead."]);
        assert!(own.wording("Lark Claims reclaims time").is_empty());
        let said = own.wording("LarkClaims is live");
        assert_eq!(said, ["says \u{201c}LarkClaims\u{201d}; write \u{201c}Lark Claims\u{201d}."]);
        // The same file twice changes nothing, and a curly apostrophe is an apostrophe.
        let text = r#"{"phrases":["Let’s circle back","deep dive"],"allow":["it’s important to note"],
            "terms":[{"say":"Lark","not":["Lark Inc","Larks"]}]}"#;
        let once = base.with(text).unwrap();
        assert_eq!(once.with(text).unwrap(), once);
        assert_eq!(once.phrases.len(), base.phrases.len());
        assert_eq!(once.wording("Let's circle back").len(), 1);
        assert_eq!(once.wording("Lark Inc grew, and Lark did").len(), 1);
        assert!(base.with("[").unwrap_err().contains("rules.json"));
    }
}
