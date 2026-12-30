//! Who an exported file names as its author: the person at this computer.

use std::path::Path;
use std::process::{Command, Stdio};

/// The longest name that is taken, in characters.
const LONGEST: usize = 100;

/// The person's name: what `DECK_CANVAS_AUTHOR` says, or else the name git signs their commits in
/// this project with. `None` when neither says, or when the setting is empty: the file then names
/// no author.
pub(crate) fn author(root: &Path) -> Option<String> {
    named(std::env::var("DECK_CANVAS_AUTHOR").ok(), root)
}

fn named(setting: Option<String>, root: &Path) -> Option<String> {
    match setting {
        Some(name) => plain(&name),
        // A cloud session can commit under Claude's name, which is not the person's.
        None => git_name(root).filter(|name| !name.eq_ignore_ascii_case("claude")),
    }
}

fn git_name(root: &Path) -> Option<String> {
    let mut git = Command::new("git");
    // Without it a console window opens for a moment on Windows (CREATE_NO_WINDOW).
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut git, 0x0800_0000);
    git.arg("-C").arg(root).args(["config", "--get", "user.name"]);
    let said = git.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    said.status.success().then(|| plain(&String::from_utf8_lossy(&said.stdout)))?
}

/// A name on one line, without what a file could not hold.
fn plain(name: &str) -> Option<String> {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().take(LONGEST).collect();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_comes_first_then_the_name_in_git() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(dir.path())
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Pat Sample"]);
        assert_eq!(named(None, dir.path()).as_deref(), Some("Pat Sample"));
        assert_eq!(named(Some(" Lee\nSample ".into()), dir.path()).as_deref(), Some("Lee Sample"));
        assert_eq!(named(Some(String::new()), dir.path()), None, "an empty setting names nobody");
        git(&["config", "user.name", "Claude"]);
        assert_eq!(named(None, dir.path()), None, "not the person's name");
    }
}
