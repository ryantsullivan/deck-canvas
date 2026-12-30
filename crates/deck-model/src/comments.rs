//! Comment threads: `comments.json` beside the slides. A thread is anchored to a slide, and
//! optionally to one element and a quoted range of its text. Ask AI is a thread whose first
//! comment is addressed to Claude.

use serde::{Deserialize, Serialize};

use crate::Extra;
use crate::ai::{AI, asks_ai};

pub const COMMENTS_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommentsFile {
    #[serde(default = "comments_version")]
    pub version: u32,
    #[serde(default)]
    pub threads: Vec<Thread>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn comments_version() -> u32 {
    COMMENTS_VERSION
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thread {
    pub id: String,
    pub anchor: Anchor,
    #[serde(default)]
    pub status: Status,
    pub comments: Vec<Comment>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub slide: String,
    /// The element the thread is on; none for the slide as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    /// More than one element, for Ask AI on a multiple selection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<String>,
    /// The words the comment is on, inside the element's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    /// The part of a diagram the thread is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A named part of a diagram: its id in the drawing module, and its name when the thread began.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Open,
    Resolved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub author: Author,
    pub body: String,
    /// RFC 3339, UTC.
    pub created_at: String,
    /// Sent with Ask AI, so it waits on Claude whatever it says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_claude: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Author {
    /// `person` or `claude`. The files keep `claude`, whatever name people see, so that decks of
    /// every version read alike.
    pub kind: String,
    pub name: String,
}

impl Author {
    pub fn claude() -> Self {
        Author { kind: "claude".into(), name: AI.into() }
    }

    pub fn is_claude(&self) -> bool {
        self.kind == "claude"
    }
}

impl Thread {
    /// Give comments that repeat an id (a file merged or edited by hand) an id of their own, the
    /// same one on every read, since each comment is stored by its id.
    pub fn repair_ids(&mut self) {
        let mut taken: std::collections::BTreeSet<String> =
            self.comments.iter().map(|c| c.id.clone()).collect();
        let mut seen = std::collections::BTreeSet::new();
        for c in &mut self.comments {
            if !seen.insert(c.id.clone()) {
                let id = (2..).map(|n| format!("{}-{n}", c.id)).find(|id| !taken.contains(id));
                c.id = id.expect("some number is free");
                taken.insert(c.id.clone());
                seen.insert(c.id.clone());
            }
        }
    }

    /// The last comment that says something. One still empty (the composer Ask AI or a reply
    /// opens) is not a word yet.
    pub fn last_word(&self) -> Option<&Comment> {
        self.comments.iter().rev().find(|c| !c.body.trim().is_empty())
    }

    /// Whether the thread waits on Claude: it is open, its last word is a person's, and it was
    /// addressed to Claude (Ask AI or `@ai`) or Claude already took part in it.
    pub fn needs_claude(&self) -> bool {
        if self.status != Status::Open {
            return false;
        }
        let Some(last) = self.last_word() else { return false };
        if last.author.is_claude() {
            return false;
        }
        let to_claude = |c: &Comment| c.to_claude || asks_ai(&c.body);
        to_claude(last)
            || self.comments.first().is_some_and(to_claude)
            || self.comments.iter().any(|c| c.author.is_claude())
    }

    /// When the thread last changed, for ordering: its last comment's time.
    pub fn updated(&self) -> &str {
        self.comments.last().map_or("", |c| c.created_at.as_str())
    }
}

/// The time now in RFC 3339 (UTC, whole seconds), without a date library.
pub fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    rfc3339(secs)
}

/// Now to the millisecond, so things made within one second still sort as they were made.
pub fn now_rfc3339_millis() -> String {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = rfc3339(now.as_secs());
    format!("{}.{:03}Z", secs.trim_end_matches('Z'), now.subsec_millis())
}

/// Seconds since 1970 as `YYYY-MM-DDTHH:MM:SSZ` (Howard Hinnant's days-to-civil).
pub fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn thread(comments: serde_json::Value) -> Thread {
        serde_json::from_value(json!({"id":"t-1","anchor":{"slide":"s-1"},"comments":comments}))
            .unwrap()
    }

    fn c(kind: &str, body: &str) -> serde_json::Value {
        json!({"id":"c","author":{"kind":kind,"name":"Pat"},"body":body,"createdAt":"2026-12-21T10:00:00Z"})
    }

    #[test]
    fn which_threads_wait_on_claude() {
        assert!(!thread(json!([c("person", "Nice")])).needs_claude(), "a note between people");
        assert!(thread(json!([c("person", "@Claude make it a waterfall")])).needs_claude());
        assert!(!thread(json!([c("person", "email@claudecorp.example")])).needs_claude());
        for asks in ["@ai shorter", "Shorter, @AI.", "(@ai)", "@ai"] {
            assert!(thread(json!([c("person", asks)])).needs_claude(), "{asks}");
        }
        for not in ["Ask pat@ai.example", "@ai.example", "@aida look", "@ai-team look", "The AI"] {
            assert!(!thread(json!([c("person", not)])).needs_claude(), "{not}");
        }
        let mut ask = thread(json!([c("person", "Cut to one line")]));
        ask.comments[0].to_claude = true;
        assert!(ask.needs_claude());
        assert!(!thread(json!([c("person", "@claude x"), c("claude", "Done.")])).needs_claude());
        assert!(
            thread(json!([c("person", "@claude x"), c("claude", "Done."), c("person", "Shorter")]))
                .needs_claude(),
            "Claude is in the thread"
        );
        assert!(thread(json!([c("person", "@claude")])).needs_claude(), "a bare mention");
        let mut done = thread(json!([c("person", "@claude x")]));
        done.status = Status::Resolved;
        assert!(!done.needs_claude());
        let mut typing = thread(json!([c("person", "")]));
        typing.comments[0].to_claude = true;
        assert!(!typing.needs_claude(), "still being written");
        let draft = thread(json!([c("person", "@claude x"), c("person", "")]));
        assert!(draft.needs_claude(), "an empty reply draft does not hide the request");
    }

    #[test]
    fn unknown_fields_survive_a_round_trip() {
        let text = json!({"version":1,"threads":[{"id":"t-1","anchor":{"slide":"s-1","element":"e","pin":[1,2]},
            "status":"resolved","comments":[{"id":"c","author":{"kind":"person","name":"Pat"},
            "body":"x","createdAt":"2026-12-21T10:00:00Z","reactions":["+1"]}],"color":"red"}],"later":true});
        let file: CommentsFile = serde_json::from_value(text.clone()).unwrap();
        assert_eq!(file.threads[0].status, Status::Resolved);
        assert_eq!(serde_json::to_value(&file).unwrap(), text);
    }

    #[test]
    fn rfc3339_from_seconds() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_798_243_199), "2026-12-25T23:59:59Z");
        assert!(now_rfc3339().ends_with('Z'));
    }
}
