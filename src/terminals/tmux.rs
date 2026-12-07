//! tmux: its panes and clients, and switching a client to a pane.
//! `-u` on every call: without a UTF-8 locale tmux writes "_" for the tabs in a -F format.

use std::collections::HashMap;

use anyhow::Result;

use crate::system::{QUICK, output};

#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    /// The pane's id (`%3`).
    pub id: String,
    /// `session:window.pane`.
    pub label: String,
}

fn tmux(args: &[&str]) -> Result<String> {
    let mut all = vec!["-u"];
    all.extend_from_slice(args);
    output("tmux", &all, QUICK)
}

/// Every pane by its tty. None when tmux is not installed or has no server: the normal case.
pub fn panes() -> HashMap<String, Pane> {
    let format = "#{pane_id}\t#{pane_tty}\t#{session_name}:#{window_index}.#{pane_index}";
    parse_panes(&tmux(&["list-panes", "-a", "-F", format]).unwrap_or_default())
}

/// The terminal of the tmux client used most recently, if one is attached.
pub fn client_tty() -> Option<String> {
    pick_client(&tmux(&["list-clients", "-F", "#{client_activity}\t#{client_tty}"]).unwrap_or_default())
}

/// Switches `client` to `pane`: session, window and pane in one step.
pub fn switch(client: &str, pane: &str) -> Result<()> {
    tmux(&["switch-client", "-c", client, "-t", pane]).map(drop)
}

/// One pane per line: `<pane_id>\t<pane_tty>\t<label>`.
pub fn parse_panes(listing: &str) -> HashMap<String, Pane> {
    listing
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let (id, tty) = (parts.next()?, parts.next()?);
            let label = parts.next().filter(|l| !l.is_empty()).unwrap_or(id);
            (!id.is_empty() && !tty.is_empty()).then(|| (tty.to_string(), Pane { id: id.into(), label: label.into() }))
        })
        .collect()
}

/// One client per line: `<client_activity>\t<client_tty>`. The most recently active one.
pub fn pick_client(listing: &str) -> Option<String> {
    listing
        .lines()
        .filter_map(|line| {
            let (activity, tty) = line.split_once('\t')?;
            (!tty.is_empty()).then(|| (activity.parse::<u64>().unwrap_or(0), tty.to_string()))
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, tty)| tty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_by_tty_and_the_latest_client() {
        let panes = parse_panes("%3\t/dev/ttys020\twork:1.0\n%4\t/dev/ttys021\t\n\n");
        assert_eq!(panes["/dev/ttys020"], Pane { id: "%3".into(), label: "work:1.0".into() });
        assert_eq!(panes["/dev/ttys021"].label, "%4");
        assert_eq!(pick_client("100\t/dev/ttys001\n300\t/dev/ttys002\n200\t/dev/ttys003"), Some("/dev/ttys002".into()));
        assert_eq!(pick_client(""), None);
    }
}
