//! What opening a session does.
//!
//! Invariant: a session with a live process is never started a second time. Whether it runs is
//! read at the moment it is opened, not when the picker started: a running one is brought to the
//! front where it runs (a background one no terminal shows is attached here); only one with no
//! process is resumed here. A fork is a new session, so it is safe either way.
//!
//! A race remains: a session resumed elsewhere between that reading and the `exec` here (by
//! another picker, or by hand) runs twice. The window is the few calls that read what runs.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::live::{self, Live, LiveSession};
use crate::system::claude_bin;
use crate::terminals;
use crate::transcripts::Session;

/// What opening did, or has left to do.
#[derive(Debug)]
pub enum Opened {
    /// A running session was brought to the front: what to tell the user.
    Focused(String),
    /// `claude <args>` is to run here, in `cwd`: see `exec_here`.
    Run { cwd: String, args: Vec<String> },
}

/// Opens `session` (or forks it), reading what runs now. Fails, opening nothing, when that
/// cannot be read, when its terminal cannot be brought forward, or when its folder is gone.
pub fn open(session: &Session, fork: bool, home: &str) -> Result<Opened> {
    let live = if fork {
        Live::default() // a fork is a new session: what runs does not matter
    } else {
        live::read().context("cannot tell whether it is running, so it was not opened")?
    };
    match plan(session, &live, fork, home) {
        Plan::Focus(running) => {
            // It stays running where it is; a fork continues it here without starting it twice.
            let Some(location) = &running.location else {
                bail!("it is running, but no terminal shows it; ^F continues it here as a fork")
            };
            terminals::focus(location)
                .map(Opened::Focused)
                .map_err(|error| anyhow::anyhow!("{error:#}; ^F continues it here as a fork"))
        }
        Plan::Here { cwd, args } => {
            if !Path::new(&cwd).is_dir() {
                bail!("its folder is gone: {cwd}");
            }
            Ok(Opened::Run { cwd, args })
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Plan<'a> {
    /// Bring its terminal to the front.
    Focus(&'a LiveSession),
    /// Run `claude <args>` here, in `cwd`.
    Here { cwd: String, args: Vec<String> },
}

/// What opening `session` (or forking it) does, given what runs now.
pub fn plan<'a>(session: &Session, live: &'a Live, fork: bool, home: &str) -> Plan<'a> {
    let here = |cwd: &str, args: &[&str]| Plan::Here {
        cwd: if cwd.is_empty() { home.to_string() } else { cwd.to_string() },
        args: args.iter().map(|a| a.to_string()).collect(),
    };
    if fork {
        return here(&session.cwd, &["--resume", &session.id, "--fork-session"]);
    }
    if let Some(running) = live.get(&session.id) {
        if running.background && running.location.is_none() {
            return here(&running.cwd, &["attach", &running.short_id]);
        }
        return Plan::Focus(running);
    }
    // A finished background session reopens the way its stop message says: attach.
    if let Some(short_id) = live.ended_background.get(&session.id) {
        return here(&session.cwd, &["attach", short_id]);
    }
    here(&session.cwd, &["--resume", &session.id])
}

/// Replaces this process with `claude <args>` in `cwd`: it gets the terminal, and its exit code
/// is ours. Returns only when it could not start, with why.
pub fn exec_here(cwd: &str, args: &[String]) -> anyhow::Error {
    let error = Command::new(claude_bin()).args(args).current_dir(cwd).exec();
    anyhow::Error::new(error).context("could not start claude")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::{locate, parse_agents, parse_ps};
    use crate::terminals::Panes;

    fn session(id: &str) -> Session {
        let mut session = crate::test_support::session(id, "t", "", 1);
        session.cwd = "/work".into();
        session
    }

    const LIVE: &str = r#"[
        {"sessionId":"aaaaaaaa-0000-4000-8000-000000000000","pid":1,"status":"idle","kind":"interactive","cwd":"/work"},
        {"sessionId":"bbbbbbbb-0000-4000-8000-000000000000","id":"bg1","pid":2,"status":"idle","kind":"background","cwd":"/bg"},
        {"sessionId":"cccccccc-0000-4000-8000-000000000000","id":"bg2","state":"done","kind":"background"}
    ]"#;

    #[test]
    fn a_running_session_is_never_resumed_only_focused_or_attached() {
        let live = parse_agents(LIVE).unwrap();
        let interactive = session("aaaaaaaa-0000-4000-8000-000000000000");
        assert!(matches!(plan(&interactive, &live, false, "/home"), Plan::Focus(s) if s.session_id == interactive.id));
        let background = session("bbbbbbbb-0000-4000-8000-000000000000");
        assert_eq!(
            plan(&background, &live, false, "/home"),
            Plan::Here { cwd: "/bg".into(), args: vec!["attach".into(), "bg1".into()] }
        );
    }

    #[test]
    fn an_ended_session_resumes_here_and_a_finished_background_one_attaches() {
        let live = parse_agents(LIVE).unwrap();
        let ended = session("dddddddd-0000-4000-8000-000000000000");
        assert_eq!(
            plan(&ended, &live, false, "/home"),
            Plan::Here { cwd: "/work".into(), args: vec!["--resume".into(), ended.id.clone()] }
        );
        let finished = session("cccccccc-0000-4000-8000-000000000000");
        assert_eq!(
            plan(&finished, &live, false, "/home"),
            Plan::Here { cwd: "/work".into(), args: vec!["attach".into(), "bg2".into()] }
        );
    }

    #[test]
    fn a_fork_is_always_a_new_session_here() {
        let live = parse_agents(LIVE).unwrap();
        let running = session("aaaaaaaa-0000-4000-8000-000000000000");
        let Plan::Here { args, .. } = plan(&running, &live, true, "/home") else { panic!("a fork runs here") };
        assert_eq!(args, ["--resume", running.id.as_str(), "--fork-session"]);
    }

    #[test]
    fn a_background_session_an_attach_already_shows_is_focused_not_attached_again() {
        let mut live = parse_agents(LIVE).unwrap();
        locate(&mut live.sessions, &parse_ps("9 1 ttys009 claude attach bg1"), &Panes::default());
        let background = session("bbbbbbbb-0000-4000-8000-000000000000");
        assert!(matches!(plan(&background, &live, false, "/home"), Plan::Focus(_)));
    }

    #[test]
    fn a_session_with_no_folder_runs_in_the_home_folder() {
        let mut no_folder = session("dddddddd-0000-4000-8000-000000000000");
        no_folder.cwd.clear();
        let Plan::Here { cwd, .. } = plan(&no_folder, &Live::default(), false, "/home") else { panic!("ended") };
        assert_eq!(cwd, "/home");
    }
}
