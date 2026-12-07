//! claude-sessions: search every past Claude Code session from any terminal, and open one here.

mod live;
mod open;
mod picker;
mod search;
mod system;
mod terminals;
mod text;
mod transcripts;
mod trash;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::system::{home, now_ms, projects_dir};
use crate::text::{ago, printable, short_path};

const AFTER_HELP: &str = "\
In the picker:
  type        search titles, ids, folders, branches and the conversations
  ↑ ↓         move (also ^P ^N)
  enter       open: a running session comes to the front where it runs (cmux, tmux or
              Terminal.app); an ended one resumes here, in its folder (claude --resume)
  ^F          fork: continue it here under a new id (claude --resume --fork-session)
  ^U          clear the query
  esc, ^C     quit

Claude Code deletes transcripts after cleanupPeriodDays (30 by default), so older sessions
are not found. A query that starts with - goes after --: claude-sessions -- -x";

#[derive(Parser)]
#[command(version, about, after_help = AFTER_HELP, args_conflicts_with_subcommands = true)]
struct Cli {
    /// Words to search for, as one phrase in any case. Empty lists the newest.
    query: Vec<String>,

    /// Print the matches instead of picking: id, when, title, folder, tab-separated.
    #[arg(short, long)]
    list: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Move sessions to the Trash
    ///
    /// Moves each session's transcript to the Trash; Finder's Put Back restores it. An id can
    /// be its first 8 characters. A running session is never moved.
    Rm {
        #[arg(required = true, value_name = "ID")]
        ids: Vec<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Rm { ids }) => remove(&ids),
        None => {
            let query = cli.query.join(" ");
            // Piped, or asked to: plain rows. Else the picker, which needs a terminal both ways.
            if cli.list || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                list(&query)
            } else {
                picker::run(query).map(|said| {
                    if let Some(said) = said {
                        println!("{said}");
                    }
                    ExitCode::SUCCESS
                })
            }
        }
    };
    result.unwrap_or_else(|error| {
        eprintln!("claude-sessions: {error:#}");
        ExitCode::FAILURE
    })
}

/// The matches as plain rows. Fails (exit 1) when nothing matched, as grep does.
fn list(query: &str) -> Result<ExitCode> {
    let sessions = transcripts::past_sessions(&projects_dir());
    let (_, results) = search::search(&sessions, query, usize::MAX);
    let (home, now) = (home(), now_ms());
    let mut out = std::io::stdout().lock();
    for found in &results {
        let s = found.session;
        let row = [s.id.clone(), ago(s.last_at, now), printable(&s.title), short_path(&s.cwd, &home)];
        // A closed pipe (`| head`) ends the listing; it is not an error.
        if writeln!(out, "{}", row.join("\t")).is_err() {
            break;
        }
    }
    Ok(if results.is_empty() { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Moves each session to the Trash. Which sessions run is read once, before any is moved;
/// without a reading, none is.
fn remove(ids: &[String]) -> Result<ExitCode> {
    let live = live::read()?;
    let projects = projects_dir();
    let mut failed = false;
    for id in ids {
        match trash::trash(id, &projects, &live) {
            Ok(full) => println!("trashed: {full}"),
            Err(error) => {
                eprintln!("claude-sessions: {error:#}");
                failed = true;
            }
        }
    }
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
