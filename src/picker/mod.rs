//! The interactive picker: type to search, move with the arrows, Enter opens, ^F forks.
//! The screen is drawn by `view`, keys are read by `keys`; this module runs the terminal.

mod keys;
mod view;

use std::collections::HashMap;
use std::io::{Write, stdout};

use anyhow::Result;
use crossterm::event::{self, Event};
use crossterm::style::{Attribute, Color, ContentStyle, PrintStyledContent, StyledContent};
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{cursor, queue};

use crate::live::{self, Live};
use crate::open::{self, Plan};
use crate::retention;
use crate::search::search;
use crate::system::{home, now_ms, projects_dir, settings_file};
use crate::terminals;
use crate::transcripts::{Session, past_sessions};
use keys::Action;
use view::{Line, Screen, Tone};

/// Results kept for the list: enough to scroll through, few enough to draw at once.
const LIMIT: usize = 200;

/// The terminal in raw mode on the alternate screen, put back as it was when dropped, also on
/// an error or a panic.
struct Raw;

impl Raw {
    fn enter() -> Result<Raw> {
        terminal::enable_raw_mode()?;
        queue!(stdout(), EnterAlternateScreen, cursor::Hide)?;
        stdout().flush()?;
        Ok(Raw)
    }

    fn restore() {
        let _ = queue!(stdout(), cursor::Show, LeaveAlternateScreen);
        let _ = stdout().flush();
        let _ = terminal::disable_raw_mode();
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        Raw::restore();
    }
}

/// What a key press leads to.
enum Outcome {
    /// Keep picking.
    Stay,
    /// Leave, saying this line (if any) after the screen is put back.
    Leave(Option<String>),
}

struct Picker {
    sessions: Vec<Session>,
    query: String,
    selected: usize,
    /// A running session's state, by session id, as of the last reading.
    live: HashMap<String, &'static str>,
    message: String,
    home: String,
    kept_days: u64,
}

/// Runs the picker. Returns a line to say once it has left the screen, if any. Opening a
/// session here replaces this process with claude, so that does not return.
pub fn run(query: String) -> Result<Option<String>> {
    let _raw = Raw::enter()?;
    let mut p = Picker {
        sessions: Vec::new(),
        query,
        selected: 0,
        live: HashMap::new(),
        message: "Reading your sessions…".into(),
        home: home(),
        kept_days: retention::DEFAULT_DAYS,
    };
    p.draw()?;
    p.sessions = past_sessions(&projects_dir());
    p.kept_days = retention::days(&settings_file()).ok().flatten().unwrap_or(retention::DEFAULT_DAYS);
    if let Ok(live) = live::read() {
        p.mark_live(&live);
    }
    p.message.clear();
    loop {
        p.draw()?;
        let action = match event::read()? {
            Event::Key(key) => keys::action(key),
            _ => None, // a resize redraws
        };
        let outcome = match action {
            Some(Action::Quit) => Outcome::Leave(None),
            Some(Action::Open) => p.open(false)?,
            Some(Action::Fork) => p.open(true)?,
            Some(other) => p.apply(other),
            None => Outcome::Stay,
        };
        if let Outcome::Leave(said) = outcome {
            return Ok(said);
        }
    }
}

impl Picker {
    fn mark_live(&mut self, live: &Live) {
        self.live = live.sessions.iter().map(|s| (s.session_id.clone(), s.attention)).collect();
    }

    fn apply(&mut self, action: Action) -> Outcome {
        let count = search(&self.sessions, &self.query, LIMIT).1.len();
        match action {
            Action::Move(step) if count > 0 => {
                self.selected = (self.selected as isize + step).rem_euclid(count as isize) as usize;
            }
            Action::Move(_) => {}
            Action::Type(c) => self.query.push(c),
            Action::Erase => {
                self.query.pop();
            }
            Action::Clear => self.query.clear(),
            Action::Quit | Action::Open | Action::Fork => {}
        }
        if !matches!(action, Action::Move(_)) {
            self.selected = 0; // a new query: back to its best match
        }
        self.message.clear();
        Outcome::Stay
    }

    /// Opens the selected session (see the invariant in `open`). One that cannot be opened is
    /// said on screen, and picking goes on.
    fn open(&mut self, fork: bool) -> Result<Outcome> {
        let (_, results) = search(&self.sessions, &self.query, LIMIT);
        let Some(found) = results.get(self.selected) else { return Ok(Outcome::Stay) };
        let session = found.session.clone();
        self.message = if fork { "Forking…" } else { "Opening…" }.into();
        self.draw()?;
        // Read again now: the picker may have been open a while.
        let live = match live::read() {
            Ok(live) => live,
            Err(error) => {
                return Ok(self.say(format!("Cannot tell whether it is running, so it was not opened: {error:#}")));
            }
        };
        self.mark_live(&live);
        match open::plan(&session, &live, fork, &self.home) {
            Plan::Focus(running) => Ok(match terminals::focus(running) {
                Ok(said) => Outcome::Leave(Some(said)),
                Err(error) => self.say(format!("It is running, but could not be brought forward: {error:#}")),
            }),
            Plan::Here { cwd, args } => {
                Raw::restore(); // claude gets the terminal as the shell left it
                open::exec_here(&cwd, &args)?;
                unreachable!("exec_here returns only with an error")
            }
        }
    }

    fn say(&mut self, message: String) -> Outcome {
        self.message = message;
        Outcome::Stay
    }

    fn draw(&self) -> Result<()> {
        let (width, height) = terminal::size().map(|(w, h)| (w as usize, h as usize)).unwrap_or((80, 24));
        let (total, results) = search(&self.sessions, &self.query, LIMIT);
        let live = |id: &str| self.live.get(id).copied();
        let lines = view::lines(&Screen {
            query: &self.query,
            results: &results,
            total,
            indexed: self.sessions.len(),
            selected: self.selected,
            live: &live,
            message: &self.message,
            home: &self.home,
            now: now_ms(),
            kept_days: self.kept_days,
            width,
            height,
        });
        let mut out = stdout();
        queue!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        for (row, line) in lines.iter().enumerate() {
            queue!(out, cursor::MoveTo(0, row as u16))?;
            draw_line(&mut out, line)?;
        }
        out.flush()?;
        Ok(())
    }
}

fn draw_line(out: &mut impl Write, line: &Line) -> Result<()> {
    // NO_COLOR (https://no-color.org) turns colours off; bold, dim and the cursor stay.
    let colour = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    for (text, tone) in line {
        let mut style = ContentStyle::new();
        match tone {
            Tone::Plain => {}
            Tone::Bold => style.attributes.set(Attribute::Bold),
            Tone::Dim => style.attributes.set(Attribute::Dim),
            Tone::Cursor => style.attributes.set(Attribute::Reverse),
            Tone::Live if colour => style.foreground_color = Some(Color::Green),
            Tone::Match if colour => style.foreground_color = Some(Color::Yellow),
            Tone::Live | Tone::Match => style.attributes.set(Attribute::Bold),
        }
        queue!(out, PrintStyledContent(StyledContent::new(style, text.as_str())))?;
    }
    Ok(())
}
