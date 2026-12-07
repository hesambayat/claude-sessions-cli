//! Moving a session to the Trash: its transcript (`<id>.jsonl`) and its folder (`<id>/`, with
//! subagent transcripts and large tool results), in whichever project folder they are. They go
//! where the desktop's own Trash is, so it can restore them: macOS's `trash` (Finder's Put
//! Back), or on Linux `gio trash` or trash-cli's `trash-put` (the freedesktop.org Trash).
//!
//! Invariant: only the files of exactly one session, found by at least MIN_PREFIX characters of
//! its id, and never while it runs: Claude Code would keep writing into the Trash.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::live::Live;
use crate::system::output;
use crate::transcripts::{is_session_id, project_listings};

pub const MIN_PREFIX: usize = 8;

/// The commands that move files to the Trash here, the first one found is used.
#[cfg(target_os = "macos")]
const TRASH_COMMANDS: &[&[&str]] = &[&["/usr/bin/trash"]]; // macOS 15 and newer
#[cfg(not(target_os = "macos"))]
const TRASH_COMMANDS: &[&[&str]] = &[&["gio", "trash"], &["trash-put"]];

fn not_installed(error: &anyhow::Error) -> bool {
    error.root_cause().downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Moves `paths` to the Trash with the first command that is installed.
fn move_to_trash(paths: &[&str]) -> Result<()> {
    for command in TRASH_COMMANDS {
        let (program, first) = command.split_first().expect("a command has a program");
        let args: Vec<&str> = first.iter().chain(paths).copied().collect();
        match output(program, &args) {
            Ok(_) => return Ok(()),
            // Not installed: try the next one. Installed but failed: that is the answer.
            Err(error) if not_installed(&error) => continue,
            Err(error) => return Err(error),
        }
    }
    let names: Vec<String> = TRASH_COMMANDS.iter().map(|c| c.join(" ")).collect();
    bail!("no Trash command found: install one of {}", names.join(", "))
}

/// The sessions whose id starts with `prefix` (any case): session id -> its files.
pub fn session_files(listings: &[(PathBuf, Vec<String>)], prefix: &str) -> BTreeMap<String, Vec<PathBuf>> {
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
    let hex = prefix.chars().filter(|c| *c != '-').count();
    if hex < MIN_PREFIX || !prefix.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        bail!("not a session id (at least {MIN_PREFIX} characters of one): {prefix}");
    }
    let found = session_files(&project_listings(projects), prefix);
    let mut sessions = found.into_iter();
    let Some((id, files)) = sessions.next() else { bail!("not found: {prefix}") };
    if sessions.next().is_some() {
        bail!("{prefix} matches more than one session: give more of its id");
    }
    if live.get(&id).is_some() {
        bail!("still running, not moved: {id}");
    }
    let paths: Vec<&str> = files.iter().filter_map(|p| p.to_str()).collect();
    move_to_trash(&paths)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aa9d7fc7-4621-4ac4-93dd-bf8227cf0fc3";
    const B: &str = "aa9d7fc8-0000-4000-8000-000000000000";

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
    fn refuses_short_or_odd_ids_and_running_sessions() {
        let none = Live::default();
        let projects = Path::new("/nonexistent");
        assert!(trash("abc", projects, &none).unwrap_err().to_string().starts_with("not a session id"));
        assert!(trash("../../etc", projects, &none).is_err());
        assert!(trash("ffffffff", projects, &none).unwrap_err().to_string().starts_with("not found"));

        let projects = std::env::temp_dir().join(format!("claude-sessions-trash-test-{}", std::process::id()));
        std::fs::create_dir_all(projects.join("proj")).unwrap();
        let transcript = projects.join("proj").join(format!("{A}.jsonl"));
        std::fs::write(&transcript, "{}").unwrap();
        let live = crate::live::parse_agents(&format!(r#"[{{"sessionId":"{A}","pid":1,"status":"idle"}}]"#)).unwrap();
        let refused = trash("aa9d7fc7", &projects, &live);
        let kept = transcript.exists();
        std::fs::remove_dir_all(&projects).unwrap();
        assert!(refused.unwrap_err().to_string().starts_with("still running"));
        assert!(kept, "a running session's transcript is left where it is");
    }
}
