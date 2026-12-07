//! Where Claude Code keeps its files, and running other programs.
//!
//! Every program this tool runs goes through `output()`: arguments are always passed as a
//! list, never through a shell, so this is the one place to look.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// The home folder, from `$HOME`.
pub fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// Claude Code's folder: `$CLAUDE_CONFIG_DIR` (Claude Code's own setting) or `~/.claude`.
fn config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home()).join(".claude"))
}

/// Where Claude Code keeps transcripts.
pub fn projects_dir() -> PathBuf {
    config_dir().join("projects")
}

/// Claude Code's user settings.
pub fn settings_file() -> PathBuf {
    config_dir().join("settings.json")
}

/// The `claude` command: `$CLAUDE_SESSIONS_CLAUDE_BIN`, else `claude` on `PATH`.
pub fn claude_bin() -> String {
    std::env::var("CLAUDE_SESSIONS_CLAUDE_BIN").unwrap_or_else(|_| "claude".into())
}

/// Runs a program to its end and returns what it printed. Fails when it cannot start or exits
/// with an error, with its error output as the message.
pub fn output(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| format!("could not run {program}"))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("{program} failed: {}", if said.is_empty() { out.status.to_string() } else { said });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Milliseconds since 1970, as transcripts and file times are compared.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
