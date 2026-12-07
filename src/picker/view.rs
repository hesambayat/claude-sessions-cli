//! The picker's screen as styled lines. Pure: no terminal, so it is unit-tested.

use crate::search::Found;
use crate::text::{ago, fit, fit_end, short_path, width};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Plain,
    Bold,
    Dim,
    /// A running session's state.
    Live,
    /// The match in a snippet.
    Match,
    /// The text cursor.
    Cursor,
}

pub type Line = Vec<(String, Tone)>;

/// What the picker shows.
pub struct Screen<'a> {
    pub query: &'a str,
    pub results: &'a [Found<'a>],
    pub total: usize,
    pub indexed: usize,
    pub selected: usize,
    /// A running session's state ("idle", "running", "needs you"), by session id.
    pub live: &'a dyn Fn(&str) -> Option<&'static str>,
    /// A line said in place of the key help: a failure, or "Opening…".
    pub message: &'a str,
    pub home: &'a str,
    pub now: u64,
    /// How long Claude Code keeps sessions, in days.
    pub kept_days: u64,
    pub width: usize,
    pub height: usize,
}

const HEADER_ROWS: usize = 2;
const ROWS_PER_RESULT: usize = 2;

/// How many results fit under the header.
pub fn page_size(height: usize) -> usize {
    (height.saturating_sub(HEADER_ROWS) / ROWS_PER_RESULT).max(1)
}

/// The first result shown, so the selected one is on screen: it scrolls a page at a time.
pub fn first_shown(selected: usize, height: usize) -> usize {
    let page = page_size(height);
    selected / page * page
}

/// The lines, none wider than `width`, at most `height` of them.
pub fn lines(s: &Screen) -> Vec<Line> {
    let w = s.width;
    let mut out: Vec<Line> = vec![vec![
        ("› ".into(), Tone::Bold),
        (fit_end(s.query, w.saturating_sub(3)), Tone::Plain),
        (" ".into(), Tone::Cursor),
    ]];
    let help = if !s.message.is_empty() {
        s.message.to_string()
    } else {
        let count = if s.query.trim().is_empty() {
            format!("newest of {}", s.indexed)
        } else {
            format!("{} of {} match", s.total, s.indexed)
        };
        format!("{count} · ↑↓ move · enter open · ^F fork · esc quit")
    };
    out.push(vec![(fit(&help, w), Tone::Dim)]);

    let start = first_shown(s.selected, s.height);
    for (index, found) in s.results.iter().enumerate().skip(start).take(page_size(s.height)) {
        let session = found.session;
        let state = (s.live)(&session.id);
        let right = match state {
            Some(state) => format!("● {state} · {}", ago(session.last_at, s.now)),
            None => ago(session.last_at, s.now),
        };
        let name = if session.title.is_empty() { &session.id[..8] } else { &session.title };
        let title = fit(name, w.saturating_sub(3 + width(&right)));
        let gap = " ".repeat(w.saturating_sub(2 + width(&title) + width(&right)).max(1));
        let chosen = index == s.selected;
        out.push(vec![
            ((if chosen { "▸ " } else { "  " }).into(), Tone::Bold),
            (title, if chosen { Tone::Bold } else { Tone::Plain }),
            (gap, Tone::Plain),
            (right, if state.is_some() { Tone::Live } else { Tone::Dim }),
        ]);
        let mut detail = vec![("  ".to_string(), Tone::Plain)];
        detail.extend(detail_line(found, w.saturating_sub(2), s.home));
        out.push(detail);
    }
    if s.results.is_empty() {
        let none = if s.query.trim().is_empty() { "  No sessions yet." } else { "  No session matches." };
        out.push(vec![(none.into(), Tone::Dim)]);
        // Where an old session went: Claude Code deleted it. Few people know it does.
        let hint = format!("  Claude Code deletes sessions after {} days unused · claude-sessions keep", s.kept_days);
        out.push(vec![(fit(&hint, w), Tone::Dim)]);
    }
    out.truncate(s.height);
    out
}

/// Folder and branch, then the match in its context. The folder takes at most half the line:
/// the match is what was searched for.
fn detail_line(found: &Found, w: usize, home: &str) -> Line {
    let session = found.session;
    let mut place = short_path(&session.cwd, home);
    if !session.branch.is_empty() {
        place = format!("{place} · {}", session.branch);
    }
    let Some(snippet) = &found.snippet else { return vec![(fit(&place, w), Tone::Dim)] };
    let head = format!("{} · ", fit(&place, (w / 2).saturating_sub(3)));
    let room = w.saturating_sub(width(&head));
    let matched = fit(&snippet.matched, room);
    let left = room - width(&matched);
    let before = fit_end(&snippet.before, left / 2);
    let after = fit(&snippet.after, left - width(&before));
    vec![(head, Tone::Dim), (before, Tone::Dim), (matched, Tone::Match), (after, Tone::Dim)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::Snippet;
    use crate::transcripts::Session;

    const NOW: u64 = 100 * 3_600_000;

    fn session(n: u64) -> Session {
        Session {
            id: format!("{n}0000000-0000-4000-8000-000000000000"),
            title: format!("session {n}"),
            cwd: "/Users/me/Projects/app".into(),
            branch: "main".into(),
            last_at: Some(NOW - n * 3_600_000),
            text: String::new(),
        }
    }

    fn plain(line: &Line) -> String {
        line.iter().map(|(text, _)| text.as_str()).collect()
    }

    #[test]
    fn query_help_then_two_lines_a_result_none_wider_than_the_terminal() {
        let sessions = [session(1), session(2)];
        let snippet =
            Snippet { before: "we fixed the ".into(), matched: "refund".into(), after: " rounding bug".into() };
        let results =
            [Found { session: &sessions[0], snippet: Some(snippet) }, Found { session: &sessions[1], snippet: None }];
        let first = sessions[0].id.clone();
        let live = move |id: &str| (id == first).then_some("idle");
        let screen = Screen {
            query: "refund",
            results: &results,
            total: 2,
            indexed: 9,
            selected: 1,
            live: &live,
            message: "",
            home: "/Users/me",
            now: NOW,
            kept_days: 30,
            width: 60,
            height: 20,
        };
        let lines: Vec<String> = lines(&screen).iter().map(plain).collect();
        assert_eq!(lines.len(), 6);
        assert!(lines[0].starts_with("› refund"));
        assert!(lines[1].starts_with("2 of 9 match"));
        assert!(lines[2].starts_with("  session 1") && lines[2].ends_with("● idle · 1h ago"), "{}", lines[2]);
        assert!(lines[3].contains("~/Projects/app · main · ") && lines[3].contains("refund rounding"), "{}", lines[3]);
        assert!(lines[4].starts_with("▸ session 2"));
        for line in &lines {
            assert!(width(line) <= 60, "too wide: {line}");
        }
    }

    #[test]
    fn says_when_nothing_matches_and_scrolls_a_page_at_a_time() {
        let none = |_: &str| None;
        let screen = Screen {
            query: "zzz",
            results: &[],
            total: 0,
            indexed: 3,
            selected: 0,
            live: &none,
            message: "",
            home: "",
            now: NOW,
            kept_days: 30,
            width: 80,
            height: 10,
        };
        let shown: Vec<String> = lines(&screen).iter().map(plain).collect();
        assert_eq!(shown[2], "  No session matches.");
        assert_eq!(shown[3], "  Claude Code deletes sessions after 30 days unused · claude-sessions keep");
        assert_eq!(first_shown(4, 12), 0); // 5 results fit in 12 rows
        assert_eq!(first_shown(5, 12), 5);
    }
}
