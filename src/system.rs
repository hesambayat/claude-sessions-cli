//! The machine this runs on: where Claude Code keeps its files, and running other programs.
//!
//! Every program this tool runs goes through `output()`: arguments are always passed as a list,
//! never through a shell, and every run has a deadline, so a program that hangs (an `osascript`
//! waiting for a permission prompt, a `claude` stuck on the network) cannot hang this tool.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

/// How long a program may take. `claude agents` can be slow on a cold start; the rest are quick.
pub const QUICK: Duration = Duration::from_secs(5);
pub const SLOW: Duration = Duration::from_secs(20);

/// The home folder, for showing paths as `~/…`. Empty when `$HOME` is not set.
pub fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// Claude Code's folder: `$CLAUDE_CONFIG_DIR` (Claude Code's own setting), else `~/.claude`.
/// Without either, there is no telling where it is: an empty `$HOME` would otherwise turn
/// `~/.claude` into `.claude` in whatever folder this runs in.
fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        Some(home) => Ok(PathBuf::from(home).join(".claude")),
        None => bail!("cannot find Claude Code's folder: neither CLAUDE_CONFIG_DIR nor HOME is set"),
    }
}

/// Where Claude Code keeps transcripts.
pub fn projects_dir() -> Result<PathBuf> {
    Ok(config_dir()?.join("projects"))
}

/// Claude Code's user settings.
pub fn settings_file() -> Result<PathBuf> {
    Ok(config_dir()?.join("settings.json"))
}

/// The `claude` command: `$CLAUDE_SESSIONS_CLAUDE_BIN`, else `claude` on `PATH`.
pub fn claude_bin() -> String {
    std::env::var("CLAUDE_SESSIONS_CLAUDE_BIN").unwrap_or_else(|_| "claude".into())
}

/// Runs a program to its end within `deadline` and returns what it printed. Fails when it
/// cannot start, exits with an error (its error output is the message), or runs too long (it
/// is then killed).
pub fn output(program: impl AsRef<OsStr>, args: &[impl AsRef<OsStr>], deadline: Duration) -> Result<String> {
    let program = program.as_ref();
    let name = program.to_string_lossy().into_owned();
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("could not run {name}"))?;
    let too_long = || anyhow::anyhow!("{name} did not finish within {} seconds", deadline.as_secs_f32());
    // Read both pipes while waiting: a program that fills a pipe would otherwise wait forever.
    // Each pipe's bytes come back on a channel, so they too are waited for only until the
    // deadline: a process the program left running can hold its pipes open after it exits.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = sender.send(bytes);
        });
        receiver
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as _));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as _));
    let started = Instant::now();
    let status = wait(&mut child, &name, deadline)?;
    let rest = || deadline.saturating_sub(started.elapsed());
    let stdout = stdout.recv_timeout(rest()).map_err(|_| too_long())?;
    let stderr = stderr.recv_timeout(rest()).map_err(|_| too_long())?;
    if !status.success() {
        let said = String::from_utf8_lossy(&stderr).trim().to_string();
        bail!("{name} failed: {}", if said.is_empty() { status.to_string() } else { said });
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// Runs a program with `input` as what it reads, within `deadline`. What it prints is not read:
/// a clipboard program (xclip) can leave a process behind holding its output open.
pub fn feed(program: &str, args: &[&str], input: &[u8], deadline: Duration) -> Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("could not run {program}"))?;
    let written = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(input));
    // stdin is dropped by now: closed, so the program sees the end of its input.
    if let Err(error) = written {
        let _ = child.kill();
        let _ = child.wait(); // never left behind unreaped
        return Err(error).with_context(|| format!("could not write to {program}"));
    }
    let status = wait(&mut child, program, deadline)?;
    if !status.success() {
        bail!("{program} failed: {status}");
    }
    Ok(())
}

/// Waits for `child` until `deadline`; past it, kills it and fails.
fn wait(child: &mut Child, name: &str, deadline: Duration) -> Result<ExitStatus> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if started.elapsed() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{name} did not finish within {} seconds", deadline.as_secs_f32());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Whether `error` says the program is not installed.
pub fn not_installed(error: &anyhow::Error) -> bool {
    error.root_cause().downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// `work` applied to every item, spread over the machine's cores; results keep the items'
/// order. A panic in `work` is a bug, and is passed on.
pub fn in_parallel<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    let per_thread = items.len().div_ceil(threads).max(1);
    let mut chunks: Vec<Vec<T>> = Vec::new();
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        chunks.push(items.by_ref().take(per_thread).collect());
    }
    let work = &work;
    thread::scope(|scope| {
        let workers: Vec<_> = chunks
            .into_iter()
            .map(|chunk| scope.spawn(move || chunk.into_iter().map(work).collect::<Vec<R>>()))
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

/// Milliseconds since 1970, as transcripts and file times are compared.
pub fn now_ms() -> u64 {
    millis(SystemTime::now())
}

/// A time as milliseconds since 1970; 0 for one before it.
pub fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_returns_what_a_program_printed_and_its_error_when_it_fails() {
        assert_eq!(output("sh", &["-c", "printf hello"], QUICK).unwrap(), "hello");
        let failed = output("sh", &["-c", "echo nope >&2; exit 3"], QUICK).unwrap_err();
        assert_eq!(failed.to_string(), "sh failed: nope");
        assert!(not_installed(&output("no-such-program-here", &[] as &[&str], QUICK).unwrap_err()));
    }

    #[test]
    fn a_program_that_hangs_is_killed_at_its_deadline() {
        let started = Instant::now();
        let error = output("sleep", &["10"], Duration::from_millis(200)).unwrap_err();
        assert!(error.to_string().contains("did not finish"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_process_left_holding_the_output_open_does_not_outlast_the_deadline() {
        let started = Instant::now();
        let error = output("sh", &["-c", "sleep 10 & echo started"], Duration::from_millis(300)).unwrap_err();
        assert!(error.to_string().contains("did not finish"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn feed_gives_a_program_its_input() {
        feed("sh", &["-c", "[ \"$(cat)\" = hello ]"], b"hello", QUICK).unwrap();
        assert!(feed("sh", &["-c", "[ \"$(cat)\" = hello ]"], b"bye", QUICK).is_err());
    }

    #[test]
    fn in_parallel_keeps_the_order() {
        let squares = in_parallel((0..1000).collect(), |n: u64| n * n);
        assert_eq!(squares, (0..1000).map(|n| n * n).collect::<Vec<_>>());
        assert!(in_parallel(Vec::<u8>::new(), |n| n).is_empty());
    }

    #[test]
    fn a_program_that_prints_more_than_a_pipe_holds_still_finishes() {
        let printed = output("sh", &["-c", "head -c 1000000 /dev/zero | tr '\\0' x"], QUICK).unwrap();
        assert_eq!(printed.len(), 1_000_000);
    }
}
