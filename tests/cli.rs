//! The command line end to end: the built binary, run against a made-up Claude Code folder
//! and a stand-in `claude`, never the real ones. The picker needs a terminal and is covered
//! by its unit tests; everything else a script or a person can type is here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const REFUND: &str = "4f1c2a9e-1b7d-4c3e-9a51-2d8e6f0b7c11";
const COOKIE: &str = "c27b9f04-3e18-4d6a-8f2c-5a0b1e9d7346";

/// A Claude Code folder with two sessions, and a `claude` that reports `REFUND` as running.
/// Removed when dropped.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("claude-sessions-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = dir.join("config/projects/-work-app");
        fs::create_dir_all(&project).unwrap();
        let said = |text: &str| {
            format!(r#"{{"type":"user","cwd":"/work/app","gitBranch":"main","message":{{"content":"{text}"}}}}"#)
        };
        fs::write(project.join(format!("{REFUND}.jsonl")), said("Refunds are off by a cent")).unwrap();
        fs::write(project.join(format!("{COOKIE}.jsonl")), said("The login test waits for the cookie")).unwrap();
        let claude = dir.join("claude");
        let running = format!(r#"[{{"sessionId":"{REFUND}","pid":1,"status":"idle","kind":"interactive"}}]"#);
        fs::write(&claude, format!("#!/bin/sh\n[ \"$1\" = agents ] && echo '{running}'\n")).unwrap();
        make_executable(&claude);
        Fixture { dir }
    }

    fn config(&self) -> PathBuf {
        self.dir.join("config")
    }

    /// Runs claude-sessions with `args`, its output piped (so never the picker).
    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_claude-sessions"));
        command
            .args(args)
            .env("CLAUDE_CONFIG_DIR", self.config())
            .env("CLAUDE_SESSIONS_CLAUDE_BIN", self.dir.join("claude"))
            .env("CLAUDE_SESSIONS_CMUX_BIN", "/nonexistent")
            .env("HOME", &self.dir);
        command
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn list_prints_one_row_a_match_and_exits_1_when_none_does() {
    let fixture = Fixture::new("list");
    let found = fixture.run(&["--list", "cookie"]);
    assert_eq!(found.status.code(), Some(0), "{}", stderr(&found));
    let rows: Vec<Vec<String>> =
        stdout(&found).lines().map(|row| row.split('\t').map(str::to_string).collect()).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0], COOKIE);
    assert_eq!(rows[0][2], "The login test waits for the cookie");
    assert_eq!(rows[0][3], "/work/app");

    let piped = fixture.run(&["refunds"]);
    assert!(stdout(&piped).starts_with(REFUND), "piped output lists without --list");

    let none = fixture.run(&["--list", "nothing like this"]);
    assert_eq!(none.status.code(), Some(1));
    assert!(stdout(&none).is_empty());
}

#[test]
fn keep_shows_the_default_then_sets_it_and_keeps_other_settings() {
    let fixture = Fixture::new("keep");
    let settings = fixture.config().join("settings.json");
    fs::write(&settings, r#"{"theme": "dark"}"#).unwrap();
    let shown = fixture.run(&["keep"]);
    assert!(stdout(&shown).contains("30 days (the default)"), "{}", stdout(&shown));
    assert!(stdout(&shown).contains("claude-sessions keep 365"));

    let set = fixture.run(&["keep", "365"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr(&set));
    let written: serde_json::Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(written, serde_json::json!({"theme": "dark", "cleanupPeriodDays": 365}));
    assert!(!stdout(&fixture.run(&["keep"])).contains("keep 365"), "no advice to keep longer than now");

    assert_eq!(fixture.run(&["keep", "0"]).status.code(), Some(2), "clap refuses it");
}

#[test]
fn rm_checks_every_id_before_asking_what_runs_and_never_moves_a_running_session() {
    let fixture = Fixture::new("rm");
    let bad = fixture.command(&["rm", "abc"]).env("CLAUDE_SESSIONS_CLAUDE_BIN", "/nonexistent").output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
    assert!(stderr(&bad).contains("not a session id"), "the id, not the missing claude: {}", stderr(&bad));

    let running = fixture.run(&["rm", &REFUND[..8]]);
    assert_eq!(running.status.code(), Some(1));
    assert!(stderr(&running).contains("still running"), "{}", stderr(&running));
    assert!(fixture.config().join(format!("projects/-work-app/{REFUND}.jsonl")).exists());

    let unknown = fixture.run(&["rm", "ffffffff"]);
    assert!(stderr(&unknown).contains("not found"), "{}", stderr(&unknown));
}

#[test]
fn rm_hands_the_transcript_and_the_sessions_folder_to_the_trash() {
    let fixture = Fixture::new("rm-moves");
    let project = fixture.config().join("projects/-work-app");
    fs::create_dir_all(project.join(COOKIE).join("subagents")).unwrap();
    let handed = fixture.dir.join("handed");
    let trash = fixture.dir.join("trash");
    fs::write(&trash, format!("#!/bin/sh\nfor path; do echo \"$path\" >> '{}'; done\n", handed.display())).unwrap();
    make_executable(&trash);
    let moved = fixture.command(&["rm", COOKIE]).env("CLAUDE_SESSIONS_TRASH_BIN", &trash).output().unwrap();
    assert_eq!(moved.status.code(), Some(0), "{}", stderr(&moved));
    assert_eq!(stdout(&moved).trim(), format!("trashed: {COOKIE}"));
    let mut paths: Vec<String> = fs::read_to_string(&handed).unwrap().lines().map(str::to_string).collect();
    paths.sort();
    let expected = [project.join(COOKIE), project.join(format!("{COOKIE}.jsonl"))];
    assert_eq!(paths, expected.map(|p| p.display().to_string()));

    fs::write(&trash, "#!/bin/sh\necho 'trash is full' >&2; exit 1\n").unwrap();
    let failed = fixture.command(&["rm", COOKIE]).env("CLAUDE_SESSIONS_TRASH_BIN", &trash).output().unwrap();
    assert_eq!(failed.status.code(), Some(1));
    assert!(stderr(&failed).contains("trash is full"), "{}", stderr(&failed));
}

#[test]
fn rm_moves_nothing_when_what_runs_cannot_be_read() {
    let fixture = Fixture::new("rm-blind");
    let blind =
        fixture.command(&["rm", &COOKIE[..8]]).env("CLAUDE_SESSIONS_CLAUDE_BIN", "/nonexistent").output().unwrap();
    assert_eq!(blind.status.code(), Some(2));
    assert!(stderr(&blind).contains("could not list running sessions"), "{}", stderr(&blind));
    assert!(fixture.config().join(format!("projects/-work-app/{COOKIE}.jsonl")).exists());
}

#[test]
fn without_home_or_a_config_folder_it_says_so_instead_of_using_the_current_folder() {
    let fixture = Fixture::new("no-home");
    let output = fixture
        .command(&["keep", "365"])
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("HOME")
        .current_dir(&fixture.dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("neither CLAUDE_CONFIG_DIR nor HOME is set"), "{}", stderr(&output));
    assert!(!fixture.dir.join(".claude").exists());
}

#[test]
fn help_and_version_answer() {
    let fixture = Fixture::new("help");
    let help = fixture.run(&["--help"]);
    assert!(stdout(&help).contains("In the picker:"));
    let version = fixture.run(&["--version"]);
    assert_eq!(stdout(&version).trim(), format!("claude-sessions {}", env!("CARGO_PKG_VERSION")));
}
