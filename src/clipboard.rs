//! Copying text: with the system's copy command, else by asking the terminal (OSC 52, which
//! iTerm2, WezTerm, Kitty and Ghostty understand; tmux passes it on with `set -g set-clipboard
//! on`; Terminal.app ignores it).
//!
//! Over SSH the terminal is asked first: a copy command there would fill the remote machine's
//! clipboard, not yours.

use std::io::{Write, stdout};
use std::time::Duration;

use crate::system::feed;

/// A copy command answers at once or not at all; the picker waits meanwhile.
const DEADLINE: Duration = Duration::from_secs(1);

/// The copy commands that can work here: (program and arguments, what it needs set).
#[cfg(target_os = "macos")]
const COMMANDS: &[(&[&str], Option<&str>)] = &[(&["pbcopy"], None)];
#[cfg(not(target_os = "macos"))]
const COMMANDS: &[(&[&str], Option<&str>)] = &[
    (&["wl-copy"], Some("WAYLAND_DISPLAY")),
    (&["xclip", "-selection", "clipboard"], Some("DISPLAY")),
    (&["xsel", "--clipboard", "--input"], Some("DISPLAY")),
];

/// How text was copied: what the user is told.
#[derive(Debug, PartialEq, Eq)]
pub enum Copied {
    /// The system's clipboard has it.
    Clipboard,
    /// The terminal was asked to copy it; whether it did, it does not say.
    Terminal,
}

/// Copies `text`. A copy command that is missing or fails gives way to the next, and the
/// terminal is the last resort.
pub fn copy(text: &str) -> Copied {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if !set("SSH_TTY") && !set("SSH_CONNECTION") {
        for (command, needs) in COMMANDS {
            if needs.is_some_and(|name| !set(name)) {
                continue; // no display to copy to
            }
            let (program, args) = command.split_first().expect("a command has a program");
            if feed(program, args, text.as_bytes(), DEADLINE).is_ok() {
                return Copied::Clipboard;
            }
        }
    }
    let mut out = stdout();
    let _ = write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let _ = out.flush();
    Copied::Terminal
}

/// Standard base64, as OSC 52 takes it.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"4f1c2a9e-1b7d"), "NGYxYzJhOWUtMWI3ZA==");
    }
}
