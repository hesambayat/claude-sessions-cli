//! WezTerm (https://wezterm.org): its panes, and bringing one to the front, through
//! `wezterm cli`. `--no-auto-start`: asking must never start a WezTerm that is not running.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use crate::system::{QUICK, output};

const BUNDLED: &str = "/Applications/WezTerm.app/Contents/MacOS/wezterm";

#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    pub id: u64,
    pub tab: u64,
}

/// `wezterm` on PATH, else the macOS app's own.
fn bin() -> &'static str {
    if cfg!(target_os = "macos") && Path::new(BUNDLED).exists() { BUNDLED } else { "wezterm" }
}

fn cli(args: &[&str]) -> Result<String> {
    let mut all = vec!["cli", "--no-auto-start"];
    all.extend_from_slice(args);
    output(bin(), &all, QUICK)
}

/// Every pane by its tty. None when WezTerm is not installed or not running: the normal case.
pub fn panes() -> HashMap<String, Pane> {
    cli(&["list", "--format", "json"]).map(|json| parse_list(&json)).unwrap_or_default()
}

/// Selects the pane's tab and the pane, and on macOS brings WezTerm to the front. Returns
/// whether its window was raised.
pub fn focus(pane: &Pane) -> Result<bool> {
    cli(&["activate-tab", "--tab-id", &pane.tab.to_string()])?;
    cli(&["activate-pane", "--pane-id", &pane.id.to_string()])?;
    if !cfg!(target_os = "macos") {
        return Ok(false);
    }
    output("open", &["-b", "com.github.wez.wezterm"], QUICK)?;
    Ok(true)
}

/// `wezterm cli list --format json` as tty (`/dev/ttys012`) -> pane. Read loosely: a shape it
/// does not know yields no panes.
pub fn parse_list(json: &str) -> HashMap<String, Pane> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(json) else { return HashMap::new() };
    list.iter()
        .filter_map(|pane| {
            let tty = pane.get("tty_name")?.as_str().filter(|t| !t.is_empty())?;
            let tty = if tty.starts_with("/dev/") { tty.to_string() } else { format!("/dev/{tty}") };
            let id = pane.get("pane_id")?.as_u64()?;
            let tab = pane.get("tab_id")?.as_u64()?;
            Some((tty, Pane { id, tab }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_by_tty_and_a_shape_it_does_not_know_gives_none() {
        let json = r#"[
            {"window_id":0,"tab_id":2,"pane_id":5,"workspace":"default","title":"claude","tty_name":"/dev/ttys012"},
            {"window_id":0,"tab_id":3,"pane_id":6,"tty_name":"pts/4"},
            {"window_id":0,"tab_id":4,"pane_id":7,"tty_name":null},
            {"window_id":0,"tab_id":5,"tty_name":"/dev/ttys013"}
        ]"#;
        let panes = parse_list(json);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes["/dev/ttys012"], Pane { id: 5, tab: 2 });
        assert_eq!(panes["/dev/pts/4"], Pane { id: 6, tab: 3 });
        assert!(parse_list("").is_empty());
        assert!(parse_list(r#"{"panes":[]}"#).is_empty());
    }
}
