//! Moving a session to the Trash: its transcript (`<id>.jsonl`) and its folder (`<id>/`, with
//! subagent transcripts and large tool results), in whichever project folder they are. They go
//! where the desktop's own Trash is, so it can restore them: macOS's `trash` (Finder's Put
//! Back), or on Linux `gio trash` or trash-cli's `trash-put` (the freedesktop.org Trash).
//!
//! Invariant: only the files of exactly one session, found by at least MIN_PREFIX characters of
//! its id, and never while it runs: Claude Code would keep writing into the Trash.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::live::Live;
use crate::system::{SLOW, not_installed, output};
use crate::transcripts::{is_session_id, project_listings};

/// The fewest characters of an id that `rm` takes.
const MIN_PREFIX: usize = 8;

/// The commands that move files to the Trash here, the first one found is used.
#[cfg(target_os = "macos")]
const TRASH_COMMANDS: &[&[&str]] = &[&["/usr/bin/trash"]]; // macOS 15 and newer
#[cfg(not(target_os = "macos"))]
const TRASH_COMMANDS: &[&[&str]] = &[&["gio", "trash"], &["trash-put"]];

/// Moves `paths` to the Trash with the first command that is installed, or with
/// `$CLAUDE_SESSIONS_TRASH_BIN` when it is set (it takes the paths and nothing else).
fn move_to_trash(paths: &[PathBuf]) -> Result<()> {
    let chosen = std::env::var("CLAUDE_SESSIONS_TRASH_BIN").ok().map(|bin| vec![bin]);
    let defaults = TRASH_COMMANDS.iter().map(|c| c.iter().map(|w| (*w).to_string()).collect());
    let commands: Vec<Vec<String>> = chosen.map_or_else(|| defaults.collect(), |c| vec![c]);
    for command in &commands {
        let (program, first) = command.split_first().expect("a command has a program");
        let args: Vec<OsString> = first.iter().map(OsString::from).chain(paths.iter().map(OsString::from)).collect();
        match output(program, &args, SLOW) {
            Ok(_) => return Ok(()),
            // Not installed: try the next one. Installed but failed: that is the answer.
            Err(error) if not_installed(&error) => continue,
            Err(error) => return Err(error),
        }
    }
    if cfg!(target_os = "macos") {
        bail!("no Trash command found: moving to the Trash needs macOS 15 or newer (/usr/bin/trash)");
    }
    let names: Vec<String> = commands.iter().map(|c| c.join(" ")).collect();
    bail!("no Trash command found: install one of {}", names.join(", "))
}

/// Fails unless `prefix` can be the start of a session id: hex digits and dashes, with at least
/// MIN_PREFIX digits. Checked before anything else is done.
pub fn check_prefix(prefix: &str) -> Result<()> {
    let digits = prefix.chars().filter(|c| *c != '-').count();
    if digits < MIN_PREFIX || !prefix.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        bail!("not a session id (at least {MIN_PREFIX} characters of one): {prefix}");
    }
    Ok(())
}

/// The sessions whose id starts with `prefix` (any case): session id -> its files.
fn session_files(listings: &[(PathBuf, Vec<String>)], prefix: &str) -> BTreeMap<String, Vec<PathBuf>> {
    let wanted = prefix.to_lowercase();
    let mut found: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (dir, names) in listings {
        for name in names {
            let id = name.strip_suffix(".jsonl").unwrap_or(name);
            if is_session_id(id) && id.to_lowercase().starts_with(&wanted) {
                found.entry(id.to_string()).or_default().push(dir.join(name));
            }
        }
    }
    found
}

/// Moves one session to the Trash and returns its full id.
pub fn trash(prefix: &str, projects: &Path, live: &Live) -> Result<String> {
    check_prefix(prefix)?;
    let found = session_files(&project_listings(projects), prefix);
    let mut sessions = found.into_iter();
    let Some((id, files)) = sessions.next() else { bail!("not found: {prefix}") };
    if sessions.next().is_some() {
        bail!("{prefix} matches more than one session: give more of its id");
    }
    if live.get(&id).is_some() {
        bail!("still running, not moved: {id}");
    }
    move_to_trash(&files)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Scratch;

    const A: &str = "aa9d7fc7-4621-4ac4-93dd-bf8227cf0fc3";
    const B: &str = "aa9d7fc8-0000-4000-8000-000000000000";

    /// A projects folder holding the transcripts of `ids`.
    fn projects(ids: &[&str]) -> Scratch {
        let scratch = Scratch::new();
        std::fs::create_dir_all(scratch.path().join("proj")).unwrap();
        for id in ids {
            std::fs::write(scratch.path().join("proj").join(format!("{id}.jsonl")), "{}").unwrap();
        }
        scratch
    }

    #[test]
    fn finds_a_sessions_transcript_and_folder_by_prefix_across_projects() {
        let listings = vec![
            (PathBuf::from("/p/one"), vec![format!("{A}.jsonl"), A.into(), format!("{B}.jsonl"), "memory".into()]),
            (PathBuf::from("/p/two"), vec![format!("{A}.jsonl")]),
        ];
        let found = session_files(&listings, "AA9D7FC7");
        assert_eq!(found.len(), 1);
        assert_eq!(found[A].len(), 3);
        assert_eq!(session_files(&listings, "aa9d7fc").len(), 2, "a shorter prefix can match more than one");
    }

    #[test]
    fn refuses_what_is_not_the_start_of_one_session_id() {
        let none = Live::default();
        let error = |prefix: &str, projects: &Path| trash(prefix, projects, &none).unwrap_err().to_string();
        assert!(error("abc", Path::new("/nonexistent")).starts_with("not a session id"));
        assert!(error("../../etc", Path::new("/nonexistent")).starts_with("not a session id"));
        assert!(error("ffffffff", Path::new("/nonexistent")).starts_with("not found"));
        let two = projects(&[A, B]);
        assert!(error("aa9d7fc", two.path()).starts_with("not a session id"), "7 digits are too few");
        let two_long = projects(&["aa9d7fc7-0000-4000-8000-000000000000", A]);
        assert!(error("aa9d7fc7", two_long.path()).contains("more than one session"));
    }

    #[test]
    fn a_running_session_is_never_moved() {
        let one = projects(&[A]);
        let live = crate::live::parse_agents(&format!(r#"[{{"sessionId":"{A}","pid":1,"status":"idle"}}]"#)).unwrap();
        let refused = trash("aa9d7fc7", one.path(), &live);
        assert!(refused.unwrap_err().to_string().starts_with("still running"));
        assert!(one.path().join("proj").join(format!("{A}.jsonl")).exists());
    }
}
