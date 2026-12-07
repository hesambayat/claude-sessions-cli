//! How long Claude Code keeps sessions: `cleanupPeriodDays` in its user settings. When Claude
//! Code starts, it deletes transcripts not used for that many days (30 if it is not set).
//!
//! Only that one key is ever written. The file is read whole and must be a JSON object; its
//! other keys keep their values and order. It is replaced in one step (a temporary file beside
//! it, renamed over it), so a failed write never leaves half a file. A symlinked settings file
//! (a dotfiles repository) is written through, and keeps its permissions: it may hold secrets.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

pub const KEY: &str = "cleanupPeriodDays";
/// Claude Code's own default.
pub const DEFAULT_DAYS: u64 = 30;

/// The days set in `settings`, or None when it is not set (then Claude Code keeps
/// DEFAULT_DAYS). An error when it is set to something that is not a whole number of days.
pub fn days(settings: &Path) -> Result<Option<u64>> {
    match read(settings)?.get(KEY) {
        None => Ok(None),
        Some(value) => match value.as_u64() {
            Some(days) => Ok(Some(days)),
            None => bail!("{KEY} in {} is not a whole number of days: {value}", settings.display()),
        },
    }
}

/// Sets the days, keeping everything else in the file as it was.
pub fn set_days(settings: &Path, days: u64) -> Result<()> {
    if days == 0 {
        // Claude Code rejects 0: it once meant "write no transcripts at all".
        bail!("{KEY} must be at least 1; for a very long time use a large number, such as 3650");
    }
    let target = resolve(settings);
    let mut object = read(&target)?;
    object.insert(KEY.into(), days.into());
    let text = format!("{}\n", serde_json::to_string_pretty(&Value::Object(object))?);
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    }
    replace(&target, text.as_bytes()).with_context(|| format!("could not write {}", target.display()))
}

/// The file a symlink points to (followed to the end), or `path` itself.
fn resolve(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Writes `bytes` to a new file beside `target`, with `target`'s permissions, then renames it
/// over `target`. The new file is removed when anything fails.
fn replace(target: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = target.with_extension(format!("json.claude-sessions-{}", std::process::id()));
    let written = (|| -> Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        if let Ok(old) = fs::metadata(target) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, target)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The settings as a JSON object: empty when the file does not exist; an error when it is not
/// an object, so a file this cannot read is never overwritten.
fn read(settings: &Path) -> Result<Map<String, Value>> {
    let text = match fs::read_to_string(settings) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error).with_context(|| format!("could not read {}", settings.display())),
    };
    let left_alone = || format!("{} is not a JSON object, so it was left alone", settings.display());
    match serde_json::from_str(&text).with_context(left_alone)? {
        Value::Object(object) => Ok(object),
        _ => bail!(left_alone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Scratch;

    #[test]
    fn sets_only_its_key_and_keeps_the_rest_in_order() {
        let scratch = Scratch::new();
        let file = scratch.path().join("settings.json");
        fs::write(&file, r#"{"zeta": 1, "hooks": {"Stop": []}, "cleanupPeriodDays": 30, "alpha": true}"#).unwrap();
        assert_eq!(days(&file).unwrap(), Some(30));
        set_days(&file, 365).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(days(&file).unwrap(), Some(365));
        let order: Vec<usize> =
            ["zeta", "hooks", "cleanupPeriodDays", "alpha"].iter().map(|k| text.find(k).unwrap()).collect();
        assert!(order.is_sorted(), "keys moved: {text}");
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn a_missing_file_is_created_and_an_unreadable_one_left_alone() {
        let scratch = Scratch::new();
        let file = scratch.path().join("new").join("settings.json");
        assert_eq!(days(&file).unwrap(), None);
        set_days(&file, 90).unwrap();
        assert_eq!(days(&file).unwrap(), Some(90));
        fs::write(&file, "{ not json").unwrap();
        let error = set_days(&file, 90).unwrap_err();
        assert!(format!("{error:#}").contains("left alone"), "{error:#}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
        assert!(set_days(&file, 0).is_err());
    }

    #[test]
    fn a_value_that_is_not_a_number_of_days_is_an_error_not_the_default() {
        let scratch = Scratch::new();
        let file = scratch.path().join("settings.json");
        fs::write(&file, r#"{"cleanupPeriodDays": "365"}"#).unwrap();
        assert!(days(&file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_is_written_through_and_keeps_its_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let scratch = Scratch::new();
        let real = scratch.path().join("dotfiles-settings.json");
        let link = scratch.path().join("settings.json");
        fs::write(&real, r#"{"env": {"TOKEN": "x"}}"#).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&real, &link).unwrap();
        set_days(&link, 365).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link is still a link");
        assert_eq!(days(&real).unwrap(), Some(365));
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
