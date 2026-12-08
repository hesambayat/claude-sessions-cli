//! What the unit tests share: a session to search or open, and a scratch folder that is
//! removed when the test ends, passed or failed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::transcripts::Session;

/// A session in `/work/app` on `main`; `last_at` orders results.
pub fn session(id: &str, title: &str, text: &str, last_at: u64) -> Session {
    Session {
        id: id.into(),
        title: title.into(),
        cwd: "/work/app".into(),
        branch: "main".into(),
        last_at: Some(last_at),
        size: 0,
        model: String::new(),
        context: None,
        effort: String::new(),
        text: text.into(),
    }
}

/// An empty folder of its own under the system's temporary folder, removed on drop.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("claude-sessions-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        Scratch(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
