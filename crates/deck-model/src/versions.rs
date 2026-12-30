//! Slide versions: a short hash of a slide's file, which reads hand to Claude and writes carry back
//! as `based_on`, and the rebase that maps a write made against an older version forward onto the
//! slide as it is now.
//!
//! A write's changes are the keys on which its result differs from the version it was based on;
//! the person's are the keys on which the slide now differs from that version (keys as in
//! [`crate::suggestions::keys`]). Where the two sets do not
//! meet, the write's changes are copied onto the slide as it is now, and the person's stay. Where
//! they meet, the write is refused, naming what the person changed.

use crate::model::{Slide, to_file};
use crate::suggestions::{copy_key, keys, meet};

/// The version of a slide: 12 hex digits of a 64-bit FNV-1a hash of its file.
pub fn version(slide: &Slide) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in to_file(slide) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:012x}", h & 0xffff_ffff_ffff)
}

/// Map `ours`, made from `base`, onto `onto`. `theirs` is the slide as the person left it (the same
/// as `onto`, unless Claude's own pending suggestion is what the write lands on). A key both
/// changed clashes unless both made it the same; on a clash, the keys.
pub fn rebase(
    base: &Slide,
    ours: &Slide,
    theirs: &Slide,
    onto: &Slide,
) -> Result<Slide, Vec<String>> {
    let mine = keys(base, ours);
    let changed = changed_since(base, theirs, onto);
    let agrees = |k: &str| {
        let mut probe = theirs.clone();
        copy_key(&mut probe, k, ours);
        probe == *theirs
    };
    let clash: Vec<String> = changed
        .iter()
        .filter(|k| mine.iter().any(|m| meet(m, k, &[base, ours, theirs]) && !agrees(m)))
        .cloned()
        .collect();
    if !clash.is_empty() {
        return Err(clash);
    }
    let mut out = onto.clone();
    for key in &mine {
        copy_key(&mut out, key, ours);
    }
    Ok(out)
}

/// The keys the person changed since `base`. When `base` is Claude's pending suggestion as it once
/// was, `theirs` also differs from it by what is only suggested; `onto`, which holds the suggestion,
/// does not, so only a key on which both differ is the person's.
pub fn changed_since(base: &Slide, theirs: &Slide, onto: &Slide) -> Vec<String> {
    let now = keys(base, onto);
    keys(base, theirs).into_iter().filter(|k| now.contains(k)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn slide(v: serde_json::Value) -> Slide {
        serde_json::from_value(v).unwrap()
    }

    fn base() -> Slide {
        slide(json!({"id":"s","layout":"title-only","elements":[
            {"id":"t","zone":"title","type":"text","text":"Claims wait"},
            {"id":"b","zone":"main","type":"text","text":"Body"}]}))
    }

    #[test]
    fn a_version_changes_with_the_slide() {
        let a = base();
        let mut b = base();
        assert_eq!(version(&a), version(&b));
        assert_eq!(version(&a).len(), 12);
        b.layout = "exhibit".into();
        assert_ne!(version(&a), version(&b));
    }

    #[test]
    fn edits_to_different_elements_both_stay() {
        let base = base();
        let mut ours = base.clone();
        ours.element_mut("b").unwrap().body = deck_body("Hand-offs take six days");
        let mut current = base.clone();
        current.element_mut("t").unwrap().body = deck_body("Claims wait nine days");
        current.layout = "exhibit".into();
        let out = rebase(&base, &ours, &current, &current).unwrap();
        assert_eq!(out.element("t").unwrap().text(), Some("Claims wait nine days"));
        assert_eq!(out.element("b").unwrap().text(), Some("Hand-offs take six days"));
        assert_eq!(out.layout, "exhibit");
    }

    #[test]
    fn an_edit_to_the_same_element_is_refused() {
        let base = base();
        let mut ours = base.clone();
        ours.element_mut("b").unwrap().body = deck_body("Ours");
        let mut current = base.clone();
        current.element_mut("b").unwrap().body = deck_body("Theirs");
        assert_eq!(rebase(&base, &ours, &current, &current).unwrap_err(), ["element:b"]);
        // The same change made twice is no clash.
        assert!(rebase(&base, &current, &current, &current).is_ok());
    }

    #[test]
    fn a_pending_suggestion_is_not_the_persons_change() {
        let live = base();
        // Claude suggested a body, then the person changed the title.
        let mut suggested = live.clone();
        suggested.element_mut("b").unwrap().body = deck_body("Suggested");
        let mut theirs = live.clone();
        theirs.element_mut("t").unwrap().body = deck_body("Claims sit");
        let mut onto = theirs.clone();
        onto.element_mut("b").unwrap().body = deck_body("Suggested");
        assert_eq!(changed_since(&suggested, &theirs, &onto), ["element:t"]);
        let mut ours = suggested.clone();
        ours.element_mut("b").unwrap().body = deck_body("Better");
        let out = rebase(&suggested, &ours, &theirs, &onto).unwrap();
        assert_eq!(out.element("t").unwrap().text(), Some("Claims sit"));
        assert_eq!(out.element("b").unwrap().text(), Some("Better"));
        ours.element_mut("t").unwrap().body = deck_body("Ours");
        assert_eq!(rebase(&suggested, &ours, &theirs, &onto).unwrap_err(), ["element:t"]);
    }

    #[test]
    fn an_element_the_person_removed_stays_removed_unless_we_changed_it() {
        let base = base();
        let mut current = base.clone();
        current.elements.retain(|e| e.id != "b");
        let mut ours = base.clone();
        ours.layout = "exhibit".into();
        let out = rebase(&base, &ours, &current, &current).unwrap();
        assert!(out.element("b").is_none());
        ours.element_mut("b").unwrap().body = deck_body("Ours");
        assert!(rebase(&base, &ours, &current, &current).is_err());
    }

    fn deck_body(text: &str) -> crate::model::Body {
        crate::model::Body::Text { text: text.into() }
    }
}
