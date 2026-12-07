//! The terminals a session can run in: which one shows a tty, and bringing it to the front.

pub mod cmux;
pub mod terminal_app;
pub mod tmux;

use std::collections::HashMap;

use anyhow::{Result, bail};

/// What shows a terminal. tmux runs inside another terminal, so a tmux pane is the more exact
/// answer; then a cmux pane; else only the tty is known.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Tmux(tmux::Pane),
    Cmux(cmux::Pane),
    /// Some other terminal: only Terminal.app can be brought forward by its tty.
    Tty,
}

/// A terminal (`/dev/ttys004`) and what shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    pub tty: String,
    pub place: Place,
}

impl Location {
    /// Where `tty` is, given every tmux and cmux pane by its tty.
    pub fn of(tty: &str, tmux: &HashMap<String, tmux::Pane>, cmux: &HashMap<String, cmux::Pane>) -> Location {
        let place = if let Some(pane) = tmux.get(tty) {
            Place::Tmux(pane.clone())
        } else if let Some(pane) = cmux.get(tty) {
            Place::Cmux(pane.clone())
        } else {
            Place::Tty
        };
        Location { tty: tty.to_string(), place }
    }

    /// How it is said: "tmux work:1.0", "cmux app", "ttys004".
    pub fn label(&self) -> String {
        match &self.place {
            Place::Tmux(pane) => format!("tmux {}", pane.label),
            Place::Cmux(pane) => format!("cmux {}", pane.label),
            Place::Tty => self.tty.trim_start_matches("/dev/").to_string(),
        }
    }
}

/// Brings the terminal at `location` to the front. Returns what happened, to tell the user.
pub fn focus(location: &Location) -> Result<String> {
    let label = location.label();
    match &location.place {
        Place::Cmux(pane) => {
            cmux::focus(pane)?;
            Ok(format!("Focused {label}."))
        }
        Place::Tmux(pane) => {
            let Some(client) = tmux::client_tty() else {
                bail!("it is in tmux, but no terminal is attached to tmux (run: tmux attach)")
            };
            tmux::switch(&client, &pane.id)?;
            // tmux switched; the window holding the tmux client is raised if it is Terminal.app.
            Ok(if terminal_app::focus_tab(&client)? {
                format!("Focused {label}.")
            } else {
                format!("Switched tmux to {label}.")
            })
        }
        Place::Tty if terminal_app::focus_tab(&location.tty)? => Ok(format!("Focused {label}.")),
        Place::Tty => bail!("it runs in {label}, and only Terminal.app, tmux and cmux can be brought forward"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tmux_pane_wins_over_cmux_and_a_bare_tty_is_said_by_name() {
        let tmux = HashMap::from([("/dev/ttys001".into(), tmux::Pane { id: "%3".into(), label: "work:1.0".into() })]);
        let cmux = HashMap::from([
            (
                "/dev/ttys001".into(),
                cmux::Pane { workspace: "workspace:1".into(), id: "pane:1".into(), label: "a".into() },
            ),
            (
                "/dev/ttys002".into(),
                cmux::Pane { workspace: "workspace:2".into(), id: "pane:2".into(), label: "b".into() },
            ),
        ]);
        let labels: Vec<String> = ["/dev/ttys001", "/dev/ttys002", "/dev/ttys003"]
            .iter()
            .map(|t| Location::of(t, &tmux, &cmux).label())
            .collect();
        assert_eq!(labels, ["tmux work:1.0", "cmux b", "ttys003"]);
    }
}
