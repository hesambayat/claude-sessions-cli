//! The terminals a session can run in, and bringing one to the front.

pub mod cmux;
pub mod terminal_app;
pub mod tmux;

use anyhow::{Result, bail};

use crate::live::{LiveSession, Place};

/// Brings a running session's terminal to the front. Returns what happened, to tell the user.
pub fn focus(session: &LiveSession) -> Result<String> {
    let Some(tty) = &session.tty else { bail!("no terminal shows it") };
    match &session.place {
        Some(Place::Cmux(pane)) => {
            cmux::focus(pane)?;
            Ok(format!("Focused {}.", session.label))
        }
        Some(Place::Tmux { pane }) => {
            let Some(client) = tmux::client_tty() else {
                bail!("it is in tmux, but no terminal is attached to tmux (run: tmux attach)")
            };
            tmux::switch(&client, pane)?;
            // tmux switched; the window holding the tmux client is raised if it is Terminal.app.
            Ok(if terminal_app::focus_tab(&client)? {
                format!("Focused {}.", session.label)
            } else {
                format!("Switched tmux to {}.", session.label)
            })
        }
        _ if terminal_app::focus_tab(tty)? => Ok(format!("Focused {}.", session.label)),
        _ => bail!("it runs in {}, and only Terminal.app, tmux and cmux can be brought forward", session.label),
    }
}
