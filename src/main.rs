//! claude-sessions: search every past Claude Code session from any terminal, and open one here.
//!
//! Exit codes: 0 done; 1 nothing matched (`--list`, as grep) or a session was not moved
//! (`rm`); 2 an error, or arguments clap refused.

#[cfg(not(unix))]
compile_error!("claude-sessions runs on macOS and Linux: opening a session replaces the process (exec)");

mod clipboard;
mod live;
mod open;
mod picker;
mod retention;
mod search;
mod system;
mod terminals;
#[cfg(test)]
mod test_support;
mod text;
mod transcripts;
mod trash;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::search::{Query, index_all, search};
use crate::system::{home, now_ms, projects_dir, settings_file};
use crate::text::{ago, printable, short_path};
use crate::transcripts::Session;

const AFTER_HELP: &str = "\
In the picker:
  type        search titles, ids, folders, branches and the conversations: every word, in
              any order; \"quoted words\" together
  ↑ ↓         move (also ^P ^N)
  enter       open: a running session comes to the front where it runs (tmux, cmux,
              WezTerm, iTerm2 or Terminal.app); an ended one resumes here, in its folder
              (claude --resume)
  ^F          fork: continue it here under a new id (claude --resume --fork-session)
  ^Y          copy the session's id
  ^U          clear the query
  esc, ^C     quit

Colours (NO_COLOR turns them off):
  state       running green, idle yellow, needs you red
  size        under 10 MB dim, 10 to 100 MB yellow, over 100 MB red
  context     under 200k tokens dim, 200k to 500k yellow, over 500k red

Claude Code deletes sessions it has not used for 30 days, unless told otherwise: see
claude-sessions keep. A query that starts with - or is a command's name (rm, keep, help) goes
after --: claude-sessions -- keep going";

#[derive(Parser)]
#[command(version, about, after_help = AFTER_HELP, args_conflicts_with_subcommands = true)]
struct Cli {
    /// Words to search for, all of them, in any order; "quoted words" must appear together.
    /// Case, accents and punctuation do not matter. Empty lists the newest.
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
    /// Moves each session's transcript and its folder to the Trash, where your desktop's Trash
    /// can restore them. An id can be 8 or more of its first characters. A running session is
    /// never moved.
    Rm {
        #[arg(required = true, value_name = "ID")]
        ids: Vec<String>,
    },
    /// Show or change how long Claude Code keeps sessions
    ///
    /// Claude Code deletes sessions it has not used for this many days (30 unless set), each
    /// time it starts. This sets cleanupPeriodDays in its settings.json and changes nothing else.
    Keep {
        /// Days to keep sessions for, 1 to 36500 (100 years). Without it, the current value is shown.
        #[arg(value_name = "DAYS", value_parser = clap::value_parser!(u64).range(1..=36_500))]
        days: Option<u64>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Rm { ids }) => remove(&ids),
        Some(Command::Keep { days }) => keep(days),
        None => {
            let query = cli.query.join(" ");
            // Piped, or asked to: plain rows. Else the picker, which needs a terminal both ways.
            if cli.list || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                list(&query)
            } else {
                picker::run(query).map(|said| {
                    if let Some(said) = said {
                        println!("{}", printable(&said));
                    }
                    ExitCode::SUCCESS
                })
            }
        }
    };
    result.unwrap_or_else(|error| {
        eprintln!("claude-sessions: {}", printable(&format!("{error:#}")));
        ExitCode::from(2)
    })
}

/// The matches as plain rows. Fails (exit 1) when nothing matched, as grep does.
fn list(query: &str) -> Result<ExitCode> {
    let index = index_all(transcripts::past_sessions(&projects_dir()?));
    let results = search(&index, None, &Query::parse(query), usize::MAX);
    let sessions: Vec<&Session> = results.hits.iter().map(|hit| &index[hit.index].session).collect();
    let mut out = std::io::stdout().lock();
    for row in rows(&sessions, &home(), now_ms()) {
        // A closed pipe (`| head`) ends the listing; it is not an error.
        if writeln!(out, "{row}").is_err() {
            break;
        }
    }
    Ok(if sessions.is_empty() { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// One tab-separated line a session: id, when, title, folder. Every field is printable and
/// has no tab, so a row is always one line of four fields.
fn rows(sessions: &[&Session], home: &str, now: u64) -> Vec<String> {
    let field = |text: &str| printable(text).replace('\t', " ");
    sessions
        .iter()
        .map(|s| [s.id.clone(), ago(s.last_at, now), field(&s.title), field(&short_path(&s.cwd, home))].join("\t"))
        .collect()
}

/// Moves each session to the Trash. Every id is checked first; then which sessions run is read
/// once, before any is moved; without a reading, none is.
fn remove(ids: &[String]) -> Result<ExitCode> {
    for id in ids {
        trash::check_prefix(id)?;
    }
    let live = live::read()?;
    let projects = projects_dir()?;
    let mut failed = false;
    for id in ids {
        match trash::trash(id, &projects, &live) {
            Ok(full) => println!("trashed: {full}"),
            Err(error) => {
                eprintln!("claude-sessions: {}", printable(&format!("{error:#}")));
                failed = true;
            }
        }
    }
    Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Shows or sets how long Claude Code keeps sessions.
fn keep(days: Option<u64>) -> Result<ExitCode> {
    let settings = settings_file()?;
    match days {
        Some(days) => {
            retention::set_days(&settings, days)?;
            println!("Claude Code now keeps sessions for {days} days ({}).", settings.display());
            println!("Sessions it already deleted are gone; settings set by your organisation still win.");
        }
        None => {
            let (days, how) = match retention::days(&settings)? {
                Some(days) => (days, format!("set in {}", settings.display())),
                None => (retention::DEFAULT_DAYS, "the default".into()),
            };
            println!("Claude Code deletes sessions it has not used for {days} days ({how}).");
            if days < 365 {
                println!("To keep them longer: claude-sessions keep 365");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("claude-sessions").chain(args.iter().copied()))
    }

    #[test]
    fn the_command_line_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn words_are_a_query_and_command_names_are_commands_unless_after_dashes() {
        assert_eq!(parse(&["refund", "rounding"]).unwrap().query, ["refund", "rounding"]);
        assert!(matches!(parse(&["keep"]).unwrap().command, Some(Command::Keep { days: None })));
        assert!(matches!(parse(&["keep", "365"]).unwrap().command, Some(Command::Keep { days: Some(365) })));
        let dashed = parse(&["--", "keep", "going"]).unwrap();
        assert!(dashed.command.is_none());
        assert_eq!(dashed.query, ["keep", "going"]);
    }

    #[test]
    fn out_of_range_days_and_rm_without_ids_are_refused() {
        assert!(parse(&["keep", "0"]).is_err());
        assert!(parse(&["keep", "36501"]).is_err());
        assert!(parse(&["rm"]).is_err());
        let listed = parse(&["--list", "rm", "x"]).unwrap();
        assert!(listed.command.is_none() && listed.query == ["rm", "x"], "after a flag, words are the query");
    }

    #[test]
    fn a_row_is_one_line_of_four_fields_whatever_the_title_holds() {
        let mut session = test_support::session("aa9d7fc7-4621-4ac4-93dd-bf8227cf0fc3", "a\tb\nc\x1b[31m", "", 1);
        session.cwd = "/Users/me/x\ty".into();
        let rows = rows(&[&session], "/Users/me", 1);
        assert_eq!(rows, ["aa9d7fc7-4621-4ac4-93dd-bf8227cf0fc3\tjust now\ta b c [31m\t~/x y"]);
    }
}
