//! iTerm2, through AppleScript: its sessions know their tty, so the one running a session can
//! be found and brought forward.

use anyhow::Result;

use crate::system::{QUICK, SLOW, output};
use crate::terminals::is_device_tty;

const FOCUS_SESSION: &str = r#"
on run argv
  set targetTty to item 1 of argv
  tell application "iTerm2"
    repeat with w in windows
      repeat with t in tabs of w
        repeat with s in sessions of t
          if (tty of s) is targetTty then
            tell w to select
            tell t to select
            tell s to select
            activate
            return "focused"
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return "notfound"
end run"#;

/// Brings forward the iTerm2 session that owns `tty`. False when none does. iTerm2 is only
/// asked when it already runs, so this never launches it.
pub fn focus_session(tty: &str) -> Result<bool> {
    if !cfg!(target_os = "macos") || !is_device_tty(tty) || output("pgrep", &["-x", "iTerm2"], QUICK).is_err() {
        return Ok(false);
    }
    // SLOW: the first time, macOS asks whether this may control iTerm2.
    Ok(output("osascript", &["-e", FOCUS_SESSION, tty], SLOW)?.trim() == "focused")
}
