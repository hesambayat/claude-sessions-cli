//! The interactive picker: type to search, move with the arrows, Enter opens, ^F forks.
//! The screen is drawn by `view`, keys are read by `keys`; this module runs the terminal.

mod keys;
mod view;

use std::collections::{HashMap, HashSet};
use std::io::{Write, stdout};
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use crossterm::style::{Attribute, Color, ContentStyle, PrintStyledContent, StyledContent};
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{cursor, queue};

use crate::clipboard::{self, Copied};
use crate::live::{self, Attention};
use crate::open::{self, Opened};
use crate::retention;
use crate::search::{Indexed, Query, Results, index_all, search};
use crate::system::{home, now_ms, projects_dir, settings_file};
use crate::text::{collapse_whitespace, printable};
use crate::transcripts::past_sessions;
use keys::Action;
use view::{Line, Row, Screen, Tone};

/// The frames of the spinner shown while the sessions are read.
const SPINNER: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";

/// Results kept for the list: enough to scroll through, few enough to draw at once.
const LIMIT: usize = 200;

/// The terminal in raw mode on the alternate screen, put back as it was when dropped, also on
/// an error or a panic (then before the panic is printed, so it can be read).
struct Raw;

impl Raw {
    fn enter() -> Result<Raw> {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            Raw::restore();
            previous(info);
        }));
        terminal::enable_raw_mode()?;
        let raw = Raw; // from here on, a failure puts the terminal back
        // Bracketed paste: a pasted newline is text, not Enter, so a paste never opens a session.
        queue!(stdout(), EnterAlternateScreen, EnableBracketedPaste, cursor::Hide)?;
        stdout().flush()?;
        Ok(raw)
    }

    fn restore() {
        let _ = queue!(stdout(), DisableBracketedPaste, cursor::Show, LeaveAlternateScreen);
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
    index: Vec<Indexed>,
    query: String,
    /// The query `results` are for; None before a search.
    searched: Option<Query>,
    results: Results,
    selected: usize,
    /// A running session's state, by session id, as read when the picker started.
    live: HashMap<String, Attention>,
    /// The sessions known to run in the background, as read when the picker started.
    background: HashSet<String>,
    message: String,
    /// While the sessions are read: the list is not empty, it is not there yet.
    loading: bool,
    home: String,
    kept_days: u64,
    /// NO_COLOR (https://no-color.org) turns colours off; bold, dim and the cursor stay.
    colour: bool,
}

/// Runs the picker. Returns a line to say once it has left the screen, if any. Opening a
/// session here replaces this process with claude, so that does not return.
pub fn run(query: String) -> Result<Option<String>> {
    let projects = projects_dir()?;
    let settings = settings_file()?;
    let _raw = Raw::enter()?;
    let mut p = Picker {
        index: Vec::new(),
        query,
        searched: None,
        results: Results::default(),
        selected: 0,
        live: HashMap::new(),
        background: HashSet::new(),
        message: String::new(),
        loading: true,
        home: home(),
        kept_days: retention::DEFAULT_DAYS,
        colour: std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()),
    };
    // The transcripts and what runs are read on their own threads, both at once; meanwhile a
    // spinner says the picker is reading, not that there is nothing.
    let (index, live) = std::thread::scope(|scope| -> Result<_> {
        let live = scope.spawn(live::read);
        let index = scope.spawn(|| index_all(past_sessions(&projects)));
        for frame in SPINNER.chars().cycle() {
            if index.is_finished() && live.is_finished() {
                break;
            }
            p.message = format!("{frame} Reading your sessions…");
            p.draw()?;
            std::thread::sleep(Duration::from_millis(80));
        }
        let index = index.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        Ok((index, live.join().ok().and_then(Result::ok)))
    })?;
    p.loading = false;
    p.index = index;
    if let Some(live) = live {
        p.live = live.attention();
        p.background = live.background();
    }
    p.kept_days = retention::days(&settings).ok().flatten().unwrap_or(retention::DEFAULT_DAYS);
    p.message.clear();
    p.refresh();
    loop {
        p.draw()?;
        // Every key already typed is handled before the next draw: a paste searches once.
        let mut next = Some(event::read()?);
        while let Some(event) = next {
            if let Outcome::Leave(said) = p.handle(event)? {
                return Ok(said);
            }
            next = if event::poll(Duration::ZERO)? { Some(event::read()?) } else { None };
        }
        p.refresh();
    }
}

impl Picker {
    fn handle(&mut self, event: Event) -> Result<Outcome> {
        let action = match event {
            Event::Key(key) => keys::action(key),
            Event::Paste(text) => Some(Action::Paste(text)),
            _ => None, // a resize redraws
        };
        let Some(action) = action else { return Ok(Outcome::Stay) };
        self.message.clear();
        match action {
            Action::Quit => return Ok(Outcome::Leave(None)),
            Action::Open => return self.open(false),
            Action::Fork => return self.open(true),
            Action::Move(step) => {
                let count = self.results.hits.len();
                if count > 0 {
                    self.selected = (self.selected as isize + step).rem_euclid(count as isize) as usize;
                }
            }
            Action::Type(c) => self.query.push(c),
            // One line, as typed: whitespace and line breaks become single spaces.
            Action::Paste(text) => self.query.push_str(&collapse_whitespace(&printable(&text))),
            Action::Erase => {
                self.query.pop();
            }
            Action::Clear => self.query.clear(),
            Action::CopyId => self.copy_id(),
        }
        Ok(Outcome::Stay)
    }

    /// Searches again if the query changed since the last search, back at its best match. A
    /// query that contains the last one looks only through the last one's matches.
    fn refresh(&mut self) {
        let query = Query::parse(&self.query);
        if self.searched.as_ref() == Some(&query) {
            return;
        }
        let narrower = self.searched.as_ref().is_some_and(|last| query.narrows(last));
        let within = narrower.then_some(self.results.matching.as_slice());
        self.results = search(&self.index, within, &query, LIMIT);
        self.searched = Some(query);
        self.selected = 0;
    }

    /// Copies the selected session's full id, and says so.
    fn copy_id(&mut self) {
        self.refresh();
        let Some(hit) = self.results.hits.get(self.selected) else { return };
        let id = &self.index[hit.index].session.id;
        self.message = match clipboard::copy(id) {
            Copied::Clipboard => format!("Copied {id}"),
            Copied::Terminal => format!("Asked the terminal to copy {id}"),
        };
    }

    /// Opens the selected session (see the invariant in `open`). One that cannot be opened is
    /// said on screen, and picking goes on.
    fn open(&mut self, fork: bool) -> Result<Outcome> {
        self.refresh();
        let Some(hit) = self.results.hits.get(self.selected) else { return Ok(Outcome::Stay) };
        let session = self.index[hit.index].session.clone();
        self.message = if fork { "Forking…" } else { "Opening…" }.into();
        self.draw()?;
        match open::open(&session, fork, &self.home) {
            Ok(Opened::Focused(said)) => Ok(Outcome::Leave(Some(said))),
            Ok(Opened::Run { cwd, args }) => {
                Raw::restore(); // claude gets the terminal as the shell left it
                Err(open::exec_here(&cwd, &args))
            }
            Err(error) => {
                self.message = format!("{error:#}");
                Ok(Outcome::Stay)
            }
        }
    }

    fn draw(&self) -> Result<()> {
        let (width, height) = terminal::size().map_or((80, 24), |(w, h)| (usize::from(w), usize::from(h)));
        let rows: Vec<Row> = self
            .results
            .hits
            .iter()
            .map(|hit| Row { session: &self.index[hit.index].session, snippet: hit.snippet.as_ref() })
            .collect();
        let lines = view::lines(&Screen {
            query: &self.query,
            rows: &rows,
            total: self.results.matching.len(),
            indexed: self.index.len(),
            selected: self.selected,
            live: &self.live,
            background: &self.background,
            message: &self.message,
            loading: self.loading,
            home: &self.home,
            now: now_ms(),
            kept_days: self.kept_days,
            width,
            height,
        });
        let mut out = stdout();
        queue!(out, cursor::MoveTo(0, 0), Clear(ClearType::All))?;
        for (row, line) in (0u16..).zip(&lines) {
            queue!(out, cursor::MoveTo(0, row))?;
            draw_line(&mut out, line, self.colour)?;
        }
        out.flush()?;
        Ok(())
    }
}

fn draw_line(out: &mut impl Write, line: &Line, colour: bool) -> Result<()> {
    for (text, tone) in line {
        let mut style = ContentStyle::new();
        match tone {
            Tone::Plain => {}
            Tone::Bold => style.attributes.set(Attribute::Bold),
            Tone::Dim => style.attributes.set(Attribute::Dim),
            Tone::Cursor => style.attributes.set(Attribute::Reverse),
            Tone::Live if colour => style.foreground_color = Some(Color::Green),
            Tone::Match | Tone::Warn if colour => style.foreground_color = Some(Color::Yellow),
            Tone::Alert if colour => style.foreground_color = Some(Color::Red),
            Tone::Live | Tone::Match | Tone::Alert => style.attributes.set(Attribute::Bold),
            Tone::Warn => {}
        }
        queue!(out, PrintStyledContent(StyledContent::new(style, text.as_str())))?;
    }
    Ok(())
}
