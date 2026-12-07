//! cmux (https://cmux.com): its panes, and bringing one to the front, through its CLI.
//! cmux answers programs started outside it only when its socket access allows them
//! (Settings, Automation); otherwise it reports no panes.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use crate::system::{QUICK, output};

const BUNDLED: &str = "/Applications/cmux.app/Contents/Resources/bin/cmux";

#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    pub workspace: String,
    /// The pane's ref (`pane:1`).
    pub id: String,
    /// The workspace's title, as the user named it.
    pub label: String,
}

fn bin() -> Option<String> {
    std::env::var("CLAUDE_SESSIONS_CMUX_BIN").ok().or_else(|| Path::new(BUNDLED).exists().then(|| BUNDLED.into()))
}

/// Every terminal pane by its tty. None when cmux is not installed, not running, or refuses us.
pub fn panes() -> HashMap<String, Pane> {
    bin()
        .and_then(|bin| output(&bin, &["tree", "--json"], QUICK).ok())
        .map(|json| parse_tree(&json))
        .unwrap_or_default()
}

/// Selects the pane's workspace, focuses the pane, and brings cmux to the front.
pub fn focus(pane: &Pane) -> Result<()> {
    let bin = bin().ok_or_else(|| anyhow::anyhow!("cmux is not installed"))?;
    output(&bin, &["workspace", "select", &pane.workspace], QUICK)?;
    output(&bin, &["focus-pane", "--pane", &pane.id, "--workspace", &pane.workspace], QUICK)?;
    output("open", &["-b", "com.cmuxterm.app"], QUICK).map(drop)
}

/// The list under `key`, or none.
fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// `cmux tree --json` as tty (`/dev/ttysNNN`) -> pane, for terminal surfaces. Read loosely: a
/// shape it does not know yields no panes.
pub fn parse_tree(json: &str) -> HashMap<String, Pane> {
    let mut panes = HashMap::new();
    let Ok(tree) = serde_json::from_str::<Value>(json) else { return panes };
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    for window in list(&tree, "windows") {
        for workspace in list(window, "workspaces") {
            for pane in list(workspace, "panes") {
                for surface in list(pane, "surfaces") {
                    let tty = text(surface, "tty");
                    let is_tty =
                        tty.strip_prefix("tty").is_some_and(|n| n.trim_start_matches('s').parse::<u32>().is_ok());
                    if text(surface, "type") != "terminal" || !is_tty {
                        continue;
                    }
                    let title = text(workspace, "title");
                    panes.insert(
                        format!("/dev/{tty}"),
                        Pane {
                            workspace: text(workspace, "ref"),
                            id: text(pane, "ref"),
                            label: if title.is_empty() { text(workspace, "ref") } else { title },
                        },
                    );
                }
            }
        }
    }
    panes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_surfaces_by_tty_with_their_workspace_and_pane() {
        let json = r#"{"windows":[{"workspaces":[
            {"ref":"workspace:1","title":"app","panes":[{"ref":"pane:1","surfaces":[
                {"type":"terminal","tty":"ttys026"},{"type":"browser","tty":null},{"type":"terminal","tty":"../x"}]}]},
            {"ref":"workspace:2","title":"","panes":[{"ref":"pane:2","surfaces":[{"type":"terminal","tty":"ttys027"}]}]}]}]}"#;
        let panes = parse_tree(json);
        assert_eq!(panes.len(), 2);
        assert_eq!(
            panes["/dev/ttys026"],
            Pane { workspace: "workspace:1".into(), id: "pane:1".into(), label: "app".into() }
        );
        assert_eq!(panes["/dev/ttys027"].label, "workspace:2", "an untitled workspace goes by its ref");
        assert!(parse_tree("").is_empty());
        assert!(parse_tree(r#"{"windows":3}"#).is_empty());
    }
}
