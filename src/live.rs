//! Running sessions: what `claude agents --json --all` lists, each tied to the terminal that
//! shows it (from `ps`, tmux and cmux). Read fresh each time it is needed, never stored.
//!
//! `claude agents --json` is a research preview, so its JSON is read defensively and all
//! knowledge of its shape stays in `parse_agents`. When in doubt, a session counts as running:
//! a running session taken for ended would be started a second time.

use std::collections::HashMap;
use std::fmt;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::system::{QUICK, SLOW, claude_bin, output};
use crate::terminals::{Location, cmux, tmux};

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
    let ps = output("ps", &["-A", "-o", "pid=,tty=,command="], QUICK).unwrap_or_default();
    locate(&mut live.sessions, &parse_ps(&ps), &tmux::panes(), &cmux::panes());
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

/// One process with a terminal, from `ps`.
#[derive(Debug, PartialEq)]
pub struct Process {
    pid: u32,
    tty: String,
    command: String,
}

/// `ps -A -o pid=,tty=,command=`: the processes that have a terminal.
pub fn parse_ps(ps: &str) -> Vec<Process> {
    ps.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let tty = parts.next()?;
            // No terminal: "??" on macOS, "?" on Linux, "-" elsewhere.
            if tty.starts_with('?') || tty == "-" {
                return None;
            }
            let tty = if tty.starts_with("/dev/") { tty.to_string() } else { format!("/dev/{tty}") };
            Some(Process { pid, tty, command: parts.collect::<Vec<_>>().join(" ") })
        })
        .collect()
}

/// The `claude attach <target>` clients: (tty, target).
fn attach_clients(processes: &[Process]) -> Vec<(&str, &str)> {
    processes
        .iter()
        .filter_map(|p| {
            // The command itself must be claude (any path to it): `vim claude attach.md` is not.
            let mut words = p.command.splitn(3, ' ');
            let program = words.next()?;
            let is_claude = program == "claude" || program.ends_with("/claude");
            (is_claude && words.next()? == "attach").then(|| (p.tty.as_str(), words.next().unwrap_or("").trim()))
        })
        .collect()
}

/// Ties each session to the terminal that shows it. An interactive session: its own process's
/// tty. A background session: the tty of a `claude attach` naming it and no other session (its
/// own tty belongs to Claude Code's background service, and no window shows it).
pub fn locate(
    sessions: &mut [LiveSession],
    processes: &[Process],
    tmux: &HashMap<String, tmux::Pane>,
    cmux: &HashMap<String, cmux::Pane>,
) {
    // An attach that names more than one session shows neither: which one it shows is unknown.
    let attaches: Vec<(&str, &str)> = attach_clients(processes)
        .into_iter()
        .filter(|(_, target)| sessions.iter().filter(|s| attach_names(target, s)).count() == 1)
        .collect();
    for session in sessions.iter_mut() {
        let tty = if session.background {
            attaches.iter().find(|(_, target)| attach_names(target, session)).map(|(tty, _)| *tty)
        } else {
            session.pid.and_then(|pid| processes.iter().find(|p| p.pid == pid)).map(|p| p.tty.as_str())
        };
        session.location = tty.map(|tty| Location::of(tty, tmux, cmux));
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
        locate(&mut live.sessions, &parse_ps(ps), &HashMap::new(), &HashMap::new());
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
        assert!(parse_agents("{}").is_err());
    }

    #[test]
    fn an_unsafe_short_id_falls_back_to_the_session_ids_start() {
        let live =
            parse_agents(r#"[{"sessionId":"abcdef12-0000-4000-8000-000000000000","id":"--rm","pid":1}]"#).unwrap();
        assert_eq!(live.sessions[0].short_id, "abcdef12");
    }

    #[test]
    fn ps_rows_from_macos_and_linux_without_a_terminal_are_skipped() {
        let rows = parse_ps(
            "10 ttys001 claude\n11 pts/3 /usr/bin/claude --x\n12 ?? daemon\n13 ? kworker\n14 - init\nnot a row",
        );
        let ttys: Vec<&str> = rows.iter().map(|p| p.tty.as_str()).collect();
        assert_eq!(ttys, ["/dev/ttys001", "/dev/pts/3"]);
    }

    #[test]
    fn a_session_is_where_its_process_or_its_only_attach_runs() {
        let ps = "10 ttys001 claude\n20 ? claude --bg\n40 pts/3 /usr/local/bin/claude\n\
                  99 ttys009 /opt/bin/claude attach bg2\n98 ttys008 vim claude attach bg2";
        assert_eq!(
            located(ps),
            [Some("/dev/ttys001".into()), Some("/dev/ttys009".into()), Some("/dev/pts/3".into()), None]
        );
        let by_prefix = "99 ttys009 claude attach 2222";
        assert_eq!(located(by_prefix)[1].as_deref(), Some("/dev/ttys009"), "4 characters of the id name it");
        let too_short = "99 ttys009 claude attach 222";
        assert_eq!(located(too_short)[1], None);
    }

    #[test]
    fn an_attach_that_names_two_sessions_shows_neither() {
        let agents = r#"[
            {"sessionId":"abcd1111-0000-4000-8000-000000000000","id":"x1","pid":1,"status":"idle","kind":"background"},
            {"sessionId":"abcd2222-0000-4000-8000-000000000000","id":"x2","pid":2,"status":"idle","kind":"background"}
        ]"#;
        let mut live = parse_agents(agents).unwrap();
        locate(&mut live.sessions, &parse_ps("9 ttys009 claude attach abcd"), &HashMap::new(), &HashMap::new());
        assert!(live.sessions.iter().all(|s| s.location.is_none()));
    }

    #[test]
    fn a_located_session_knows_its_tmux_pane() {
        let mut live = parse_agents(AGENTS).unwrap();
        let tmux = HashMap::from([("/dev/ttys001".into(), tmux::Pane { id: "%3".into(), label: "work:1.0".into() })]);
        locate(&mut live.sessions, &parse_ps("10 ttys001 claude"), &tmux, &HashMap::new());
        let location = live.sessions[0].location.as_ref().unwrap();
        assert!(matches!(&location.place, Place::Tmux(pane) if pane.id == "%3"));
    }
}
