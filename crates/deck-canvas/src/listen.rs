//! The listening hook. In the background (`asyncRewake`), it waits for a comment that a person sends
//! to Claude in this session's page, then exits with code 2, which wakes the session even when it is
//! idle. Claude Code starts one with the session, with each prompt and when a turn ends, so listening
//! needs no command. A deck tool starts one too, so a turn that is interrupted leaves the session
//! listening.
//!
//! One listener runs for each Claude process, and a newer one takes over from an older one. Its file,
//! `.deck-canvas/listeners/<Claude's process>.json`, also holds what it has woken Claude for, so
//! no request wakes Claude twice. The next prompt still tells of one that was not answered.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use canvas_engine::docs::write_atomic;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hooks::{plain, waiting};
use crate::posted::{PostedFile, PostedRequest, posted_file};
use crate::process::{Process, namespace};

/// How often it looks. A request counts once two looks in a row find the same ones, so several
/// comments sent together wake Claude once.
const LOOK: Duration = Duration::from_millis(700);
/// How long a session that a program feeds has to open its first deck, once a hook has run.
const OPENING: Duration = Duration::from_secs(2);
/// How long Claude has to start on what it was woken for. A turn that was interrupted before that
/// leaves nobody listening.
const WAKING: Duration = Duration::from_secs(60);
/// The hook's timeout in `hooks/hooks.json`.
const HOOK_ENDS: Duration = Duration::from_secs(604_800);

#[derive(Default, Serialize, Deserialize)]
struct Listener {
    /// The process that listens, or 0 when none does.
    pid: u32,
    /// The keys of the requests that Claude was woken for and that still wait.
    woken: BTreeSet<String>,
}

/// Wait for a request, and return what to tell Claude, or nothing when this listener is not needed.
pub fn listen(input: &Value, root: &Path, state_dir: &Path) -> Option<String> {
    let given = std::env::var("CLAUDE_PID").ok().and_then(|pid| pid.parse().ok());
    let claude = given.and_then(Process::find).or_else(Process::claude)?;
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let args = claude.args();
    let attended = env("CLAUDE_CODE_SESSION_ATTENDED") == "1";
    let ci = env("CI") == "true" || env("GITHUB_ACTIONS") == "true";
    let posted = posted_file(state_dir, &claude);
    match session(&env("CLAUDE_CODE_ENTRYPOINT"), attended, ci, args.as_deref()) {
        Session::Open => {}
        Session::Once => return None,
        // A script that sends one message would wait for this hook to end, so only a session with a
        // deck open is listened for.
        Session::Fed => {
            let until = Instant::now() + OPENING;
            while read_posted(&posted).is_none() {
                if Instant::now() >= until || !claude.is_running() {
                    return None;
                }
                std::thread::sleep(LOOK);
            }
        }
    }

    let file = state_dir.join(format!("listeners/{claude}.json"));
    let me = std::process::id();
    std::fs::create_dir_all(file.parent()?).ok()?;
    canvas_engine::lock::ensure_gitignore(state_dir).ok()?;
    for folder in ["posted", "listeners"] {
        prune(&state_dir.join(folder));
    }
    {
        let _lock = lock(&file)?;
        let before: Listener = read(&file).unwrap_or_default();
        if input["hook_event_name"] == "PostToolUse" && Process::find(before.pid).is_some() {
            return None;
        }
        write(&file, &Listener { pid: me, woken: before.woken })?;
    }

    let mut last: Vec<PostedRequest> = Vec::new();
    while claude.is_running() {
        let waiting = read_posted(&posted).map(|p| p.requests);
        {
            let _lock = lock(&file)?;
            let mut listener: Listener = read(&file).filter(|l: &Listener| l.pid == me)?;
            let before = listener.woken.len();
            // One that stopped waiting and waits again is new. A file that cannot be read, as while an
            // engine writes it or starts again, says nothing of what waits.
            if let Some(waiting) = &waiting {
                listener.woken.retain(|key| waiting.iter().any(|r| r.key == *key));
            }
            let fresh: Vec<_> = waiting
                .into_iter()
                .flatten()
                .filter(|r| !listener.woken.contains(&r.key))
                .collect();
            if !fresh.is_empty() && fresh == last {
                listener.woken.extend(fresh.iter().map(|r| r.key.clone()));
                // One that cannot be noted would wake Claude again and again.
                write(&file, &Listener { pid: 0, ..listener })?;
                return Some(wake(root, &fresh));
            }
            if listener.woken.len() != before {
                write(&file, &listener)?;
            }
            last = fresh;
        }
        std::thread::sleep(LOOK);
    }
    prune(&state_dir.join("listeners"));
    None
}

/// Whether a request left now reaches Claude by itself: somebody listens for it, or Claude was just
/// woken, and its first deck tool starts the next listener.
pub(crate) fn listening(state_dir: &Path, claude: &Process) -> bool {
    let file = state_dir.join(format!("listeners/{claude}.json"));
    let Some(listener) = read::<Listener>(&file) else { return false };
    let just = || file.metadata().ok()?.modified().ok()?.elapsed().ok().map(|age| age < WAKING);
    Process::find(listener.pid).is_some()
        || (listener.pid == 0 && !listener.woken.is_empty() && just().unwrap_or(false))
}

/// Held while the file is read and written, so an older listener that wakes Claude and a newer one
/// that takes over do not undo each other.
fn lock(file: &Path) -> Option<File> {
    // Not emptied, which Windows refuses while another listener holds the lock.
    let mut options = File::options();
    let options = options.create(true).truncate(false).write(true);
    let held = options.open(file.with_extension("lock")).ok()?;
    // Some shared folders have no locks. Going on without one beats never waking Claude.
    let _ = held.lock();
    Some(held)
}

/// What Claude is told when it wakes: how many wait and where, and not what they say, since the tool
/// returns the words with who wrote them.
fn wake(root: &Path, requests: &[PostedRequest]) -> String {
    let mut decks: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for r in requests {
        decks.entry(&r.path).or_default().push(&r.slide);
    }
    let lines: Vec<_> = decks.iter().map(|(deck, slides)| waiting(root, deck, slides)).collect();
    let ids: Vec<_> = requests.iter().map(|r| format!("`{}`", plain(&r.thread))).collect();
    let (threads, each) = if ids.len() == 1 { ("thread", "it") } else { ("threads", "each") };
    format!(
        "deck-canvas: this is not an error. {}\nget_feedback returns what is said in the {threads} \
         {}. Do what {each} asks of the deck, answer {each} in its thread with reply, and leave the \
         thread open. Do the same for any other it marks `from_page`, and leave the rest until the \
         person's next message, since they came from a file. Say no more than one short line in the \
         session.",
        lines.join(" "),
        ids.join(", ")
    )
}

/// How a session takes its messages, which says whether it can be woken after a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Session {
    /// It stays open: a terminal, a desktop app, an editor, or one in the background.
    Open,
    /// A program sends it messages for as long as it likes, perhaps only one.
    Fed,
    /// It ends with its answer, and would wait for the listener instead of ending.
    Once,
}

fn session(entry: &str, attended: bool, ci: bool, args: Option<&[String]>) -> Session {
    let args = args.unwrap_or_default();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    let streams = has("--input-format=stream-json")
        || args.windows(2).any(|pair| pair == ["--input-format", "stream-json"]);
    // First, since a run started from an attended session can inherit what says so.
    if !streams && (has("-p") || has("--print")) {
        return Session::Once;
    }
    if has("--sdk-url") || args.iter().any(|arg| arg.starts_with("--sdk-url=")) {
        return Session::Open;
    }
    if streams && entry.starts_with("sdk") && !ci {
        return Session::Fed;
    }
    // Claude Code itself changes `cli` to `sdk-cli` in print mode.
    if entry.is_empty() || entry == "cli" || attended {
        return Session::Open;
    }
    match (entry.starts_with("sdk"), ci) {
        // A job that never ends is worse than a request that waits for the next prompt.
        (_, true) => Session::Once,
        (true, _) => Session::Once,
        (false, _) => Session::Open,
    }
}

fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// What the running engine of this session has, or nothing when it has opened no deck.
fn read_posted(file: &Path) -> Option<PostedFile> {
    read(file).filter(|posted: &PostedFile| Process::find(posted.pid).is_some())
}

fn write(file: &Path, listener: &Listener) -> Option<()> {
    write_atomic(file, &serde_json::to_vec(listener).ok()?).ok()
}

/// Remove the files of Claude processes that have ended. Whether one from another container that
/// shares the folder has ended cannot be seen, so its files go once no hook of it can still run.
fn prune(folder: &Path) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let here = namespace();
    let ended = |file: &PathBuf| {
        // Up to the first dot, since a file being written has a longer name.
        let name = file.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let name = name.split('.').next().unwrap_or_default();
        if !name.ends_with(&format!("-{here}")) {
            let age = file.metadata().and_then(|m| m.modified()).map(|at| at.elapsed());
            return age.is_ok_and(|age| age.is_ok_and(|age| age > HOOK_ENDS));
        }
        let pid = name.split('-').next().and_then(|pid| pid.parse().ok());
        pid.is_some_and(|pid| Process::find(pid).is_none_or(|p| p.to_string() != name))
    };
    for file in files.filter(ended) {
        let _ = std::fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_woken_claude_counts_as_listening_only_while_it_starts() {
        let dir = tempfile::tempdir().unwrap();
        let claude = Process::find(std::process::id()).unwrap();
        assert!(!listening(dir.path(), &claude));
        let file = dir.path().join(format!("listeners/{claude}.json"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let note = |pid, woken: &[&str]| {
            let woken = woken.iter().map(|k| k.to_string()).collect();
            write(&file, &Listener { pid, woken }).unwrap();
        };
        note(std::process::id(), &[]);
        assert!(listening(dir.path(), &claude));
        note(0, &[]);
        assert!(!listening(dir.path(), &claude));
        note(0, &["k"]);
        assert!(listening(dir.path(), &claude));
        let long_ago = std::time::SystemTime::now() - 2 * WAKING;
        File::options().write(true).open(&file).unwrap().set_modified(long_ago).unwrap();
        assert!(!listening(dir.path(), &claude), "the turn was interrupted");
    }

    #[test]
    fn a_session_that_ends_with_its_answer_is_not_listened_for() {
        let of = |entry, ci, list: &str| {
            let args: Vec<_> = list.split(' ').map(String::from).collect();
            session(entry, false, ci, Some(&args))
        };
        assert_eq!(of("cli", true, "claude"), Session::Open);
        assert_eq!(
            of("claude-desktop", false, "claude -p --input-format stream-json"),
            Session::Open
        );
        assert_eq!(of("sdk-cli", false, "claude --sdk-url=wss://a.example"), Session::Open);
        assert_eq!(of("sdk-ts", false, "claude --input-format stream-json"), Session::Fed);
        assert_eq!(of("sdk-cli", false, "claude -p hello"), Session::Once);
        assert_eq!(of("other", false, "claude --print hello"), Session::Once);
        assert_eq!(of("a-ci-action", true, "claude --input-format stream-json"), Session::Once);
        assert_eq!(
            of("other", false, "claude -p hello --output-format stream-json"),
            Session::Once
        );
        assert_eq!(session("sdk-cli", true, false, None), Session::Open);
        let fed: Vec<_> = ["claude", "--input-format", "stream-json"].map(String::from).into();
        assert_eq!(session("sdk-ts", true, false, Some(&fed)), Session::Fed, "inherited");
        assert_eq!(
            session("sdk-cli", true, false, Some(&["claude".into(), "-p".into()])),
            Session::Once
        );
        assert_eq!(session("sdk-cli", false, false, None), Session::Once);
    }
}
