//! Running sessions: what `claude agents --json --all` lists, each tied to the terminal that
//! shows it (from `ps`, tmux and cmux). Read fresh each time it is needed, never stored.
//!
//! `claude agents --json` is a research preview, so its JSON is read defensively and all
//! knowledge of its shape stays in `parse_agents`.

use std::collections::HashMap;

use anyhow::{Context, Result};
use serde_json::Value;

use crate::system::{claude_bin, output};
use crate::terminals::{cmux, tmux};

/// Where a session's terminal is, when one shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// A tmux pane, by its id (`%3`).
    Tmux { pane: String },
    /// A cmux pane, by its refs.
    Cmux(cmux::Pane),
    /// Some other terminal: only Terminal.app can be brought forward by its tty.
    Tty,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveSession {
    pub session_id: String,
    /// The short id `claude attach` takes.
    pub short_id: String,
    pub cwd: String,
    pub background: bool,
    /// "running", "idle" or "needs you".
    pub attention: &'static str,
    /// The terminal that shows it (`/dev/ttys004`), and what it is.
    pub tty: Option<String>,
    pub place: Option<Place>,
    /// How the place is said: "tmux work:1.0", "cmux app", "ttys004".
    pub label: String,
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
}

/// Reads what runs now. Fails when `claude agents` cannot be read: then whether a session runs
/// is not known, and nothing may be opened.
pub fn read() -> Result<Live> {
    let json = output(&claude_bin(), &["agents", "--json", "--all"]).context("could not list running sessions")?;
    let mut live = parse_agents(&json)?;
    let ps = output("ps", &["-A", "-o", "pid=,tty=,command="]).unwrap_or_default();
    locate(&mut live.sessions, &ps, &tmux::panes(), &cmux::panes());
    Ok(live)
}

/// `claude agents --json --all`, split into running sessions and finished background ones.
pub fn parse_agents(json: &str) -> Result<Live> {
    let list: Vec<Value> = serde_json::from_str(json).context("claude agents --json did not return a list")?;
    let mut live = Live::default();
    for raw in &list {
        let text = |key: &str| raw.get(key).and_then(Value::as_str);
        let Some(session_id) = text("sessionId") else { continue };
        let pid = raw.get("pid").and_then(Value::as_u64).map(|p| p as u32);
        let status = text("status");
        let state = text("state");
        let short_id = text("id")
            .filter(|id| !id.starts_with('-') && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .map_or_else(|| session_id.chars().take(8).collect(), str::to_string);
        let background = text("kind") == Some("background");
        // `--all` also lists background sessions that have finished: no process, or state "done".
        if state == Some("done") || (pid.is_none() && status.is_none()) {
            if background {
                live.ended_background.insert(session_id.to_string(), short_id);
            }
            continue;
        }
        let waiting = text("waitingFor").is_some_and(|w| !w.is_empty());
        let attention = if waiting || status == Some("waiting") || state == Some("blocked") {
            "needs you"
        } else if status == Some("busy") {
            "running"
        } else {
            "idle"
        };
        live.sessions.push(LiveSession {
            session_id: session_id.to_string(),
            short_id,
            cwd: text("cwd").unwrap_or("").to_string(),
            background,
            attention,
            tty: None,
            place: None,
            label: String::new(),
            pid,
        });
    }
    Ok(live)
}

/// Ties each session to the terminal that shows it. An interactive session: its own process's
/// tty. A background session: the tty of a `claude attach` naming it and no other session (its
/// own tty belongs to Claude Code's background service, and no window shows it).
/// tmux runs inside a terminal, so a tmux pane is the more exact place; else a cmux pane.
pub fn locate(
    sessions: &mut [LiveSession],
    ps: &str,
    tmux: &HashMap<String, tmux::Pane>,
    cmux: &HashMap<String, cmux::Pane>,
) {
    let rows: Vec<(u32, String, String)> = ps
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let tty = parts.next()?;
            // No terminal: "??" on macOS, "?" on Linux.
            if tty.starts_with('?') || tty == "-" {
                return None;
            }
            let tty = if tty.starts_with("/dev/") { tty.to_string() } else { format!("/dev/{tty}") };
            Some((pid, tty, parts.collect::<Vec<_>>().join(" ")))
        })
        .collect();
    let attaches: Vec<(&str, &str)> = rows
        .iter()
        .filter_map(|(_, tty, command)| {
            // The command itself must be claude (any path to it): `vim claude attach.md` is not.
            let mut words = command.splitn(3, ' ');
            let program = words.next()?;
            let is_claude = program == "claude" || program.ends_with("/claude");
            (is_claude && words.next()? == "attach").then(|| (tty.as_str(), words.next().unwrap_or("").trim()))
        })
        .collect();
    let snapshot: Vec<LiveSession> = sessions.to_vec();
    for session in sessions.iter_mut() {
        session.tty = if session.background {
            attaches
                .iter()
                .find(|(_, target)| names(target, session) && snapshot.iter().filter(|o| names(target, o)).count() == 1)
                .map(|(tty, _)| tty.to_string())
        } else {
            session.pid.and_then(|pid| rows.iter().find(|(p, _, _)| *p == pid)).map(|(_, tty, _)| tty.clone())
        };
        let Some(tty) = &session.tty else { continue };
        (session.place, session.label) = if let Some(pane) = tmux.get(tty) {
            (Some(Place::Tmux { pane: pane.id.clone() }), format!("tmux {}", pane.label))
        } else if let Some(pane) = cmux.get(tty) {
            (Some(Place::Cmux(pane.clone())), format!("cmux {}", pane.label))
        } else {
            (Some(Place::Tty), tty.trim_start_matches("/dev/").to_string())
        };
    }
}

/// Whether an attach target names this session, by the rules `claude attach` uses.
fn names(target: &str, session: &LiveSession) -> bool {
    let wanted = target.to_lowercase();
    let id = session.session_id.to_lowercase();
    !wanted.is_empty()
        && (wanted == session.short_id.to_lowercase() || wanted == id || (wanted.len() >= 4 && id.starts_with(&wanted)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENTS: &str = r#"[
        {"sessionId":"11111111-0000-4000-8000-000000000000","pid":10,"status":"busy","kind":"interactive","cwd":"/a"},
        {"sessionId":"22222222-0000-4000-8000-000000000000","id":"bg2","pid":20,"status":"idle","kind":"background","waitingFor":"permission"},
        {"sessionId":"33333333-0000-4000-8000-000000000000","id":"bg3","state":"done","kind":"background"},
        {"sessionId":"44444444-0000-4000-8000-000000000000","pid":40,"kind":"interactive"},
        {"no":"id"}
    ]"#;

    #[test]
    fn parse_agents_splits_running_from_finished_background() {
        let live = parse_agents(AGENTS).unwrap();
        let states: Vec<(&str, &str)> = live.sessions.iter().map(|s| (s.short_id.as_str(), s.attention)).collect();
        assert_eq!(states, [("11111111", "running"), ("bg2", "needs you"), ("44444444", "idle")]);
        assert_eq!(live.ended_background.get("33333333-0000-4000-8000-000000000000").map(String::as_str), Some("bg3"));
        assert!(parse_agents("{}").is_err());
    }

    #[test]
    fn locate_finds_tmux_then_cmux_then_a_bare_tty_and_attach_clients() {
        let mut live = parse_agents(AGENTS).unwrap();
        let ps = "10 ttys001 claude\n20 ? claude --bg\n40 ttys003 /usr/local/bin/claude\n99 ttys009 /opt/bin/claude attach bg2\n98 ttys008 vim claude attach.md";
        let tmux =
            HashMap::from([("/dev/ttys001".to_string(), tmux::Pane { id: "%3".into(), label: "work:1.0".into() })]);
        let cmux = HashMap::from([(
            "/dev/ttys009".to_string(),
            cmux::Pane { workspace: "workspace:1".into(), pane: "pane:1".into(), label: "app".into() },
        )]);
        locate(&mut live.sessions, ps, &tmux, &cmux);
        let labels: Vec<&str> = live.sessions.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["tmux work:1.0", "cmux app", "ttys003"]);
        assert_eq!(
            live.sessions[1].tty.as_deref(),
            Some("/dev/ttys009"),
            "a background session is where attach shows it"
        );
    }
}
