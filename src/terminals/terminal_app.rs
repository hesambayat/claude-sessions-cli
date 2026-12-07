//! Terminal.app, through AppleScript: the one terminal whose tab can be found by its tty.

use anyhow::Result;

use crate::system::{QUICK, SLOW, output};

const FOCUS_TAB: &str = r#"
on run argv
  set targetTty to item 1 of argv
  tell application "Terminal"
    repeat with w in windows
      repeat with t in tabs of w
        if (tty of t) is targetTty then
          if miniaturized of w then set miniaturized of w to false
          set selected tab of w to t
          set index of w to 1
          activate
          return "focused"
        end if
      end repeat
    end repeat
  end tell
  return "notfound"
end run"#;

/// Brings forward the Terminal.app tab that owns `tty`. False when none does. Terminal.app is
/// only asked when it already runs, so this never launches it.
pub fn focus_tab(tty: &str) -> Result<bool> {
    if !cfg!(target_os = "macos") {
        return Ok(false);
    }
    let valid =
        tty.strip_prefix("/dev/tty").is_some_and(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
    if !valid || output("pgrep", &["-x", "Terminal"], QUICK).is_err() {
        return Ok(false);
    }
    Ok(output("osascript", &["-e", FOCUS_TAB, tty], SLOW)?.trim() == "focused")
}
