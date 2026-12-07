//! How long Claude Code keeps sessions: `cleanupPeriodDays` in its user settings. When Claude
//! Code starts, it deletes transcripts not used for that many days (30 if it is not set).
//!
//! Only that one key is ever written. The file is read whole and must be a JSON object; its
//! other keys keep their values and order, and it is replaced in one step (a temporary file
//! renamed over it), so a failed write never leaves half a file.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

pub const KEY: &str = "cleanupPeriodDays";
/// Claude Code's own default.
pub const DEFAULT_DAYS: u64 = 30;

/// The days set in `settings`, or None when it is not set (then Claude Code keeps 30).
pub fn days(settings: &Path) -> Result<Option<u64>> {
    Ok(read(settings)?.get(KEY).and_then(Value::as_u64))
}

/// Sets the days, keeping everything else in the file as it was.
pub fn set_days(settings: &Path, days: u64) -> Result<()> {
    if days == 0 {
        // Claude Code rejects 0: it once meant "write no transcripts at all".
        bail!("{KEY} must be at least 1; for a very long time use a large number, such as 3650");
    }
    let mut object = read(settings)?;
    object.insert(KEY.into(), days.into());
    let text = format!("{}\n", serde_json::to_string_pretty(&Value::Object(object))?);
    let temporary = settings.with_extension("json.claude-sessions-tmp");
    if let Some(dir) = settings.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&temporary, text).with_context(|| format!("could not write {}", temporary.display()))?;
    fs::rename(&temporary, settings).with_context(|| format!("could not replace {}", settings.display()))
}

/// The settings as a JSON object: empty when the file does not exist; an error when it is not
/// an object, so a file this cannot read is never overwritten.
fn read(settings: &Path) -> Result<Map<String, Value>> {
    let text = match fs::read_to_string(settings) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error).with_context(|| format!("could not read {}", settings.display())),
    };
    match serde_json::from_str(&text) {
        Ok(Value::Object(object)) => Ok(object),
        _ => bail!("{} is not a JSON object, so it was left alone", settings.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("claude-sessions-retention-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn sets_only_its_key_and_keeps_the_rest_in_order() {
        let file = scratch("keep");
        fs::write(&file, r#"{"zeta": 1, "hooks": {"Stop": []}, "cleanupPeriodDays": 30, "alpha": true}"#).unwrap();
        assert_eq!(days(&file).unwrap(), Some(30));
        set_days(&file, 365).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(days(&file).unwrap(), Some(365));
        let order: Vec<usize> =
            ["zeta", "hooks", "cleanupPeriodDays", "alpha"].iter().map(|k| text.find(k).unwrap()).collect();
        assert!(order.is_sorted(), "keys moved: {text}");
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_missing_file_is_created_and_an_unreadable_one_left_alone() {
        let file = scratch("missing");
        assert_eq!(days(&file).unwrap(), None);
        set_days(&file, 90).unwrap();
        assert_eq!(days(&file).unwrap(), Some(90));
        fs::write(&file, "{ not json").unwrap();
        assert!(set_days(&file, 90).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
        assert!(set_days(&file, 0).is_err());
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
