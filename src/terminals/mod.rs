//! The terminals a session can run in: which one shows a tty, and bringing it to the front.
//!
//! tmux, cmux and WezTerm list their panes with each pane's tty; Terminal.app and iTerm2 find
//! a tab by its tty through AppleScript. Any other terminal is named, so the user knows where
//! to look, but cannot be brought forward.

pub mod cmux;
pub mod iterm2;
pub mod terminal_app;
pub mod tmux;
pub mod wezterm;

use std::collections::HashMap;

use anyhow::{Result, bail};

/// What shows a terminal. tmux runs inside another terminal, so a tmux pane is the most exact
/// answer; then a cmux or WezTerm pane; else only the tty is known.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Tmux(tmux::Pane),
    Cmux(cmux::Pane),
    WezTerm(wezterm::Pane),
    /// Some other terminal: Terminal.app and iTerm2 can be brought forward by the tty.
    Tty,
}

/// Every pane that tmux, cmux and WezTerm know, by its tty.
#[derive(Debug, Default)]
pub struct Panes {
    pub tmux: HashMap<String, tmux::Pane>,
    pub cmux: HashMap<String, cmux::Pane>,
    pub wezterm: HashMap<String, wezterm::Pane>,
}

impl Panes {
    pub fn read() -> Panes {
        Panes { tmux: tmux::panes(), cmux: cmux::panes(), wezterm: wezterm::panes() }
    }
}

/// A terminal (`/dev/ttys004`), what shows it, and the app that owns it when known (from
/// the processes above the session: "Ghostty", "iTerm").
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub tty: String,
    pub place: Place,
    pub app: Option<String>,
}

impl Location {
    pub fn of(tty: &str, panes: &Panes, app: Option<String>) -> Location {
        let place = if let Some(pane) = panes.tmux.get(tty) {
            Place::Tmux(pane.clone())
        } else if let Some(pane) = panes.cmux.get(tty) {
            Place::Cmux(pane.clone())
        } else if let Some(pane) = panes.wezterm.get(tty) {
            Place::WezTerm(pane.clone())
        } else {
            Place::Tty
        };
        Location { tty: tty.to_string(), place, app }
    }

    /// How it is said: "tmux work:1.0", "cmux app", "WezTerm pane 5", "Ghostty (ttys004)".
    pub fn label(&self) -> String {
        let tty = self.tty.trim_start_matches("/dev/");
        match (&self.place, &self.app) {
            (Place::Tmux(pane), _) => format!("tmux {}", pane.label),
            (Place::Cmux(pane), _) => format!("cmux {}", pane.label),
            (Place::WezTerm(pane), _) => format!("WezTerm pane {}", pane.id),
            (Place::Tty, Some(app)) => format!("{app} ({tty})"),
            (Place::Tty, None) => tty.to_string(),
        }
    }
}

/// Whether `tty` is a terminal device's path, safe to hand to AppleScript.
pub fn is_device_tty(tty: &str) -> bool {
    tty.strip_prefix("/dev/tty").is_some_and(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
}

/// Brings the Terminal.app tab or iTerm2 session that owns `tty` forward. False when neither does.
fn raise_tab(tty: &str) -> Result<bool> {
    Ok(terminal_app::focus_tab(tty)? || iterm2::focus_session(tty)?)
}

/// Brings the terminal at `location` to the front. Returns what happened, to tell the user.
pub fn focus(location: &Location) -> Result<String> {
    let label = location.label();
    match &location.place {
        Place::Cmux(pane) => {
            cmux::focus(pane)?;
            Ok(format!("Focused {label}."))
        }
        Place::WezTerm(pane) => Ok(if wezterm::focus(pane)? {
            format!("Focused {label}.")
        } else {
            format!("Switched WezTerm to {label}.")
        }),
        Place::Tmux(pane) => {
            let Some(client) = tmux::client_tty() else {
                bail!("it is in tmux, but no terminal is attached to tmux (run: tmux attach)")
            };
            tmux::switch(&client, &pane.id)?;
            // tmux switched; the window holding the tmux client is raised if it can be.
            Ok(if raise_tab(&client)? { format!("Focused {label}.") } else { format!("Switched tmux to {label}.") })
        }
        Place::Tty if raise_tab(&location.tty)? => Ok(format!("Focused {label}.")),
        Place::Tty => bail!("it runs in {label}, which cannot be brought forward from here"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmux_wins_then_cmux_then_wezterm_and_a_bare_tty_is_said_with_its_app() {
        let panes = Panes {
            tmux: HashMap::from([("/dev/ttys001".into(), tmux::Pane { id: "%3".into(), label: "work:1.0".into() })]),
            cmux: HashMap::from([
                ("/dev/ttys001".into(), cmux::Pane { workspace: "w:1".into(), id: "pane:1".into(), label: "a".into() }),
                ("/dev/ttys002".into(), cmux::Pane { workspace: "w:2".into(), id: "pane:2".into(), label: "b".into() }),
            ]),
            wezterm: HashMap::from([
                ("/dev/ttys002".into(), wezterm::Pane { id: 9, tab: 1 }),
                ("/dev/ttys003".into(), wezterm::Pane { id: 5, tab: 2 }),
            ]),
        };
        let label = |tty: &str, app: Option<&str>| Location::of(tty, &panes, app.map(str::to_string)).label();
        assert_eq!(label("/dev/ttys001", None), "tmux work:1.0");
        assert_eq!(label("/dev/ttys002", None), "cmux b");
        assert_eq!(label("/dev/ttys003", None), "WezTerm pane 5");
        assert_eq!(label("/dev/ttys004", Some("Ghostty")), "Ghostty (ttys004)");
        assert_eq!(label("/dev/ttys004", None), "ttys004");
    }

    #[test]
    fn only_a_device_path_goes_to_applescript() {
        assert!(is_device_tty("/dev/ttys004"));
        assert!(!is_device_tty("/dev/pts/3"));
        assert!(!is_device_tty("/dev/ttys004\" & do shell script \"x"));
    }
}
