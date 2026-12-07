//! Running sessions: what `claude agents --json --all` lists, each tied to the terminal that
//! shows it (from `ps`, tmux and cmux). Read fresh each time it is needed, never stored.
//!
//! `claude agents --json` is a research preview, so its JSON is read defensively and all
//! knowledge of its shape stays in `parse_agents`. When in doubt, a session counts as running:
//! a running session taken for ended would be started a second time.

use std::collections::{HashMap, HashSet};
use std::fmt;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::system::{QUICK, SLOW, claude_bin, output};
use crate::terminals::{Location, Panes};

/// What a running session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attention {
    Running,
    Idle,
    /// Waiting for an answer or a permission.
    NeedsYou,
}

impl fmt::Display for Attention {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Attention::Running => "running",
            Attention::Idle => "idle",
            Attention::NeedsYou => "needs you",
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveSession {
    pub session_id: String,
    /// The short id `claude attach` takes.
    pub short_id: String,
    pub cwd: String,
    pub background: bool,
    pub attention: Attention,
    /// The terminal that shows it, when one does.
    pub location: Option<Location>,
    pid: Option<u32>,
}

/// Every running session, and the background sessions that have finished (session id -> short
/// id): such a session opens again with `claude attach`, not `claude --resume`.
#[derive(Debug, Default)]
pub struct Live {
    pub sessions: Vec<LiveSession>,
    pub ended_background: HashMap<String, String>,
}

impl Live {
    pub fn get(&self, session_id: &str) -> Option<&LiveSession> {
        self.sessions.iter().find(|s| s.session_id == session_id)
    }

    /// Every session known to run in the background, running or finished. Transcripts do not
    /// say it, so a background session `claude agents` no longer lists is not among them.
    pub fn background(&self) -> HashSet<String> {
        let running = self.sessions.iter().filter(|s| s.background).map(|s| s.session_id.clone());
        running.chain(self.ended_background.keys().cloned()).collect()
    }

    /// Each running session's state, by session id.
    pub fn attention(&self) -> HashMap<String, Attention> {
        self.sessions.iter().map(|s| (s.session_id.clone(), s.attention)).collect()
    }
}

/// Reads what runs now. Fails when `claude agents` cannot be read: then whether a session runs
/// is not known, and nothing may be opened.
pub fn read() -> Result<Live> {
    let json = output(claude_bin(), &["agents", "--json", "--all"], SLOW).context("could not list running sessions")?;
    let mut live = parse_agents(&json)?;
    let ps = output("ps", &["-A", "-o", "pid=,ppid=,tty=,command="], QUICK).unwrap_or_default();
    locate(&mut live.sessions, &parse_ps(&ps), &Panes::read());
    Ok(live)
}

/// `claude agents --json --all`, split into running sessions and finished background ones.
pub fn parse_agents(json: &str) -> Result<Live> {
    let list: Vec<Value> = serde_json::from_str(json).context("claude agents --json did not return a list")?;
    let mut live = Live::default();
    for raw in &list {
        let text = |key: &str| raw.get(key).and_then(Value::as_str);
        let Some(session_id) = text("sessionId") else { continue };
        let pid = raw.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok());
        let status = text("status");
        let state = text("state");
        let short_id = text("id")
            .filter(|id| is_safe_short_id(id))
            .map_or_else(|| session_id.chars().take(8).collect(), str::to_string);
        let background = text("kind") == Some("background");
        // `--all` also lists background sessions that have finished: state "done", or no
        // process and no status. Anything else counts as running.
        if state == Some("done") || (background && pid.is_none() && status.is_none()) {
            if background {
                live.ended_background.insert(session_id.to_string(), short_id);
            }
            continue;
        }
        let waiting = text("waitingFor").is_some_and(|w| !w.is_empty());
        let attention = if waiting || status == Some("waiting") || state == Some("blocked") {
            Attention::NeedsYou
        } else if status == Some("busy") {
            Attention::Running
        } else {
            Attention::Idle
        };
        live.sessions.push(LiveSession {
            session_id: session_id.to_string(),
            short_id,
            cwd: text("cwd").unwrap_or("").to_string(),
            background,
            attention,
            location: None,
            pid,
        });
    }
    Ok(live)
}

/// A short id safe to pass to `claude attach`: letters, digits, `_` and `-`, not first.
fn is_safe_short_id(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('-') && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// One process, from `ps`.
#[derive(Debug, PartialEq)]
pub struct Process {
    pid: u32,
    parent: u32,
    /// Its terminal; None for one without ("??" on macOS, "?" on Linux, "-" elsewhere).
    tty: Option<String>,
    command: String,
}

/// `ps -A -o pid=,ppid=,tty=,command=`.
pub fn parse_ps(ps: &str) -> Vec<Process> {
    ps.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let parent = parts.next()?.parse().ok()?;
            let tty = parts.next()?;
            let tty = match tty {
                t if t.starts_with('?') || t == "-" => None,
                t if t.starts_with("/dev/") => Some(t.to_string()),
                t => Some(format!("/dev/{t}")),
            };
            Some(Process { pid, parent, tty, command: parts.collect::<Vec<_>>().join(" ") })
        })
        .collect()
}

/// The `claude attach <target>` clients that have a terminal: (process, target).
fn attach_clients(processes: &[Process]) -> Vec<(&Process, &str)> {
    processes
        .iter()
        .filter(|p| p.tty.is_some())
        .filter_map(|p| {
            // The command itself must be claude (any path to it): `vim claude attach.md` is not.
            let mut words = p.command.splitn(3, ' ');
            let program = words.next()?;
            let is_claude = program == "claude" || program.ends_with("/claude");
            (is_claude && words.next()? == "attach").then(|| (p, words.next().unwrap_or("").trim()))
        })
        .collect()
}

/// The app that owns the terminal `process` runs in: the nearest process above it that has no
/// terminal of its own (the terminal emulator, or sshd), by its name. None when there is none
/// below the system's first process.
fn terminal_app(process: &Process, processes: &[Process]) -> Option<String> {
    let mut current = process;
    for _ in 0..64 {
        let parent = processes.iter().find(|p| p.pid == current.parent && p.pid > 1)?;
        if parent.tty.is_none() {
            return Some(program_name(&parent.command));
        }
        current = parent;
    }
    None
}

/// A program's name as people say it: a macOS app by its bundle ("Ghostty" for
/// `/Applications/Ghostty.app/Contents/MacOS/ghostty`), else the command's file name.
fn program_name(command: &str) -> String {
    if let Some(end) = command.find(".app/Contents/MacOS/") {
        return command[..end].rsplit('/').next().unwrap_or("").to_string();
    }
    let program = command.split_whitespace().next().unwrap_or("");
    program.rsplit('/').next().unwrap_or(program).trim_end_matches(':').to_string()
}

/// Ties each session to the terminal that shows it. An interactive session: its own process's
/// tty. A background session: the tty of a `claude attach` naming it and no other session (its
/// own tty belongs to Claude Code's background service, and no window shows it).
pub fn locate(sessions: &mut [LiveSession], processes: &[Process], panes: &Panes) {
    // An attach that names more than one session shows neither: which one it shows is unknown.
    let attaches: Vec<(&Process, &str)> = attach_clients(processes)
        .into_iter()
        .filter(|(_, target)| sessions.iter().filter(|s| attach_names(target, s)).count() == 1)
        .collect();
    for session in sessions.iter_mut() {
        let shown_by = if session.background {
            attaches.iter().find(|(_, target)| attach_names(target, session)).map(|(process, _)| *process)
        } else {
            session.pid.and_then(|pid| processes.iter().find(|p| p.pid == pid))
        };
        session.location = shown_by.and_then(|process| {
            let tty = process.tty.as_deref()?;
            Some(Location::of(tty, panes, terminal_app(process, processes)))
        });
    }
}

/// Whether an attach target names this session, by the rules `claude attach` uses: its short
/// id, its full id, or 4 or more first characters of it.
fn attach_names(target: &str, session: &LiveSession) -> bool {
    let wanted = target.to_lowercase();
    let id = session.session_id.to_lowercase();
    !wanted.is_empty()
        && (wanted == session.short_id.to_lowercase() || wanted == id || (wanted.len() >= 4 && id.starts_with(&wanted)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminals::Place;

    const AGENTS: &str = r#"[
        {"sessionId":"11111111-0000-4000-8000-000000000000","pid":10,"status":"busy","kind":"interactive","cwd":"/a"},
        {"sessionId":"22222222-0000-4000-8000-000000000000","id":"bg2","pid":20,"status":"idle","kind":"background","waitingFor":"permission"},
        {"sessionId":"33333333-0000-4000-8000-000000000000","id":"bg3","state":"done","kind":"background"},
        {"sessionId":"44444444-0000-4000-8000-000000000000","pid":40,"kind":"interactive"},
        {"sessionId":"55555555-0000-4000-8000-000000000000","id":"bg5","kind":"background"},
        {"sessionId":"66666666-0000-4000-8000-000000000000","kind":"interactive"},
        {"no":"id"}
    ]"#;

    fn located(ps: &str) -> Vec<Option<String>> {
        let mut live = parse_agents(AGENTS).unwrap();
        locate(&mut live.sessions, &parse_ps(ps), &Panes::default());
        live.sessions.iter().map(|s| s.location.as_ref().map(|l| l.tty.clone())).collect()
    }

    #[test]
    fn parse_agents_splits_running_from_finished_background() {
        let live = parse_agents(AGENTS).unwrap();
        let states: Vec<(&str, Attention)> = live.sessions.iter().map(|s| (s.short_id.as_str(), s.attention)).collect();
        assert_eq!(
            states,
            [
                ("11111111", Attention::Running),
                ("bg2", Attention::NeedsYou),
                ("44444444", Attention::Idle),
                ("66666666", Attention::Idle),
            ],
            "an interactive entry with no process or status still counts as running"
        );
        let ended: Vec<&str> = {
            let mut ids: Vec<&str> = live.ended_background.values().map(String::as_str).collect();
            ids.sort_unstable();
            ids
        };
        assert_eq!(ended, ["bg3", "bg5"]);
        let mut background: Vec<String> = live.background().into_iter().map(|id| id[..2].to_string()).collect();
        background.sort_unstable();
        assert_eq!(background, ["22", "33", "55"], "running and finished background sessions");
        assert!(parse_agents("{}").is_err());
    }

    #[test]
    fn an_unsafe_short_id_falls_back_to_the_session_ids_start() {
        let live =
            parse_agents(r#"[{"sessionId":"abcdef12-0000-4000-8000-000000000000","id":"--rm","pid":1}]"#).unwrap();
        assert_eq!(live.sessions[0].short_id, "abcdef12");
    }

    #[test]
    fn ps_rows_from_macos_and_linux_with_and_without_a_terminal() {
        let rows = parse_ps(
            "10 1 ttys001 claude\n11 1 pts/3 /usr/bin/claude --x\n12 1 ?? daemon\n13 1 ? kworker\n14 1 - init\nnot a row",
        );
        let ttys: Vec<Option<&str>> = rows.iter().map(|p| p.tty.as_deref()).collect();
        assert_eq!(ttys, [Some("/dev/ttys001"), Some("/dev/pts/3"), None, None, None]);
    }

    #[test]
    fn a_session_is_where_its_process_or_its_only_attach_runs() {
        let ps = "10 1 ttys001 claude\n20 1 ? claude --bg\n40 1 pts/3 /usr/local/bin/claude\n\
                  99 1 ttys009 /opt/bin/claude attach bg2\n98 1 ttys008 vim claude attach bg2";
        assert_eq!(
            located(ps),
            [Some("/dev/ttys001".into()), Some("/dev/ttys009".into()), Some("/dev/pts/3".into()), None]
        );
        let by_prefix = "99 1 ttys009 claude attach 2222";
        assert_eq!(located(by_prefix)[1].as_deref(), Some("/dev/ttys009"), "4 characters of the id name it");
        let too_short = "99 1 ttys009 claude attach 222";
        assert_eq!(located(too_short)[1], None);
    }

    #[test]
    fn an_attach_that_names_two_sessions_shows_neither() {
        let agents = r#"[
            {"sessionId":"abcd1111-0000-4000-8000-000000000000","id":"x1","pid":1,"status":"idle","kind":"background"},
            {"sessionId":"abcd2222-0000-4000-8000-000000000000","id":"x2","pid":2,"status":"idle","kind":"background"}
        ]"#;
        let mut live = parse_agents(agents).unwrap();
        locate(&mut live.sessions, &parse_ps("9 1 ttys009 claude attach abcd"), &Panes::default());
        assert!(live.sessions.iter().all(|s| s.location.is_none()));
    }

    #[test]
    fn a_located_session_knows_its_tmux_pane() {
        let mut live = parse_agents(AGENTS).unwrap();
        let panes = Panes {
            tmux: HashMap::from([(
                "/dev/ttys001".into(),
                crate::terminals::tmux::Pane { id: "%3".into(), label: "work:1.0".into() },
            )]),
            ..Panes::default()
        };
        locate(&mut live.sessions, &parse_ps("10 1 ttys001 claude"), &panes);
        let location = live.sessions[0].location.as_ref().unwrap();
        assert!(matches!(&location.place, Place::Tmux(pane) if pane.id == "%3"));
    }

    #[test]
    fn the_terminal_app_is_the_nearest_process_above_without_a_terminal() {
        let mut live = parse_agents(AGENTS).unwrap();
        let ps = "1 0 ?? /sbin/launchd\n\
                  500 1 ?? /Applications/Ghostty.app/Contents/MacOS/ghostty\n\
                  501 500 ttys004 /usr/bin/login -flp me\n\
                  502 501 ttys004 -fish\n\
                  10 502 ttys004 claude\n\
                  600 1 ?? sshd: me@pts/3\n\
                  40 600 pts/3 /usr/local/bin/claude";
        locate(&mut live.sessions, &parse_ps(ps), &Panes::default());
        let labels: Vec<Option<String>> =
            live.sessions.iter().map(|s| s.location.as_ref().map(crate::terminals::Location::label)).collect();
        assert_eq!(labels, [Some("Ghostty (ttys004)".into()), None, Some("sshd (pts/3)".into()), None]);
        assert_eq!(
            program_name("/Applications/Visual Studio Code.app/Contents/MacOS/Electron --x"),
            "Visual Studio Code"
        );
        assert_eq!(program_name("/usr/libexec/gnome-terminal-server"), "gnome-terminal-server");
    }
}
