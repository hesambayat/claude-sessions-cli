//! The picker's screen as styled lines. Pure: no terminal, so it is unit-tested.

use std::collections::{HashMap, HashSet};

use crate::live::Attention;
use crate::search::Snippet;
use crate::text::{ago, fit, fit_end, short_path, size, width};
use crate::transcripts::Session;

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

/// One result: a session, and the match in its conversation when there is one.
pub struct Row<'a> {
    pub session: &'a Session,
    pub snippet: Option<&'a Snippet>,
}

/// What the picker shows.
pub struct Screen<'a> {
    pub query: &'a str,
    pub rows: &'a [Row<'a>],
    /// How many sessions matched (more than `rows` can hold).
    pub total: usize,
    pub indexed: usize,
    pub selected: usize,
    /// A running session's state, by session id.
    pub live: &'a HashMap<String, Attention>,
    /// The sessions known to run in the background.
    pub background: &'a HashSet<String>,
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
fn page_size(height: usize) -> usize {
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
        format!("{count} · ↑↓ move · enter open · ^F fork · ^Y copy id · esc quit")
    };
    out.push(vec![(fit(&help, w), Tone::Dim)]);

    let start = first_shown(s.selected, s.height);
    for (index, row) in s.rows.iter().enumerate().skip(start).take(page_size(s.height)) {
        let session = row.session;
        let state = s.live.get(&session.id);
        let state_said = state.map(|state| format!("● {state}"));
        let background = s.background.contains(&session.id).then(|| "bg".to_string());
        let when = Some(ago(session.last_at, s.now)).filter(|w| !w.is_empty());
        let right = [state_said, background, when].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        // The right side gives way first on a narrow terminal: the title says which session.
        let right = fit(&right, w / 2);
        let name = if session.title.is_empty() { session.id.get(..8).unwrap_or(&session.id) } else { &session.title };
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
        detail.extend(detail_line(row, w.saturating_sub(2), s.home));
        out.push(detail);
    }
    if s.rows.is_empty() {
        let none = if s.query.trim().is_empty() { "  No sessions yet." } else { "  No session matches." };
        out.push(vec![(none.into(), Tone::Dim)]);
        // Where an old session went: Claude Code deleted it. Few people know it does.
        let hint = format!("  Claude Code deletes sessions after {} days unused · claude-sessions keep", s.kept_days);
        out.push(vec![(fit(&hint, w), Tone::Dim)]);
    }
    out.truncate(s.height);
    out
}

/// Short id, size, folder and branch, then the match in its context. The first four take at
/// most half the line, unless the match leaves more: the match is what was searched for.
fn detail_line(row: &Row, w: usize, home: &str) -> Line {
    let session = row.session;
    let short_id = session.id.get(..8).unwrap_or(&session.id);
    let mut place = format!("{short_id} · {} · {}", size(session.size), short_path(&session.cwd, home));
    if !session.branch.is_empty() {
        place = format!("{place} · {}", session.branch);
    }
    let Some(snippet) = row.snippet else { return vec![(fit(&place, w), Tone::Dim)] };
    // At most half the line, or more when the snippet is short enough to leave it unused.
    let snippet_width = width(&snippet.before) + width(&snippet.matched) + width(&snippet.after);
    let head_room = (w / 2).max(w.saturating_sub(snippet_width + 3));
    let head = format!("{} · ", fit(&place, head_room.saturating_sub(3)));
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

    const NOW: u64 = 100 * 3_600_000;

    fn session(n: u64) -> Session {
        let mut session = crate::test_support::session(
            &format!("{n}0000000-0000-4000-8000-000000000000"),
            &format!("session {n}"),
            "",
            NOW - n * 3_600_000,
        );
        session.cwd = "/Users/me/Projects/app".into();
        session.size = 3_200_000;
        session
    }

    static NONE: std::sync::LazyLock<HashSet<String>> = std::sync::LazyLock::new(HashSet::new);

    fn screen<'a>(rows: &'a [Row<'a>], live: &'a HashMap<String, Attention>, width: usize) -> Screen<'a> {
        Screen {
            query: "refund",
            rows,
            total: rows.len(),
            indexed: 9,
            selected: 0,
            live,
            background: &NONE,
            message: "",
            home: "/Users/me",
            now: NOW,
            kept_days: 30,
            width,
            height: 20,
        }
    }

    fn shown(screen: &Screen) -> Vec<String> {
        lines(screen).iter().map(|line| line.iter().map(|(text, _)| text.as_str()).collect()).collect()
    }

    #[test]
    fn query_help_then_two_lines_a_result_none_wider_than_the_terminal() {
        let sessions = [session(1), session(2)];
        let snippet =
            Snippet { before: "we fixed the ".into(), matched: "refund".into(), after: " rounding bug".into() };
        let rows =
            [Row { session: &sessions[0], snippet: Some(&snippet) }, Row { session: &sessions[1], snippet: None }];
        let live = HashMap::from([(sessions[0].id.clone(), Attention::Idle)]);
        let mut screen = screen(&rows, &live, 100);
        screen.selected = 1;
        let lines = shown(&screen);
        assert_eq!(lines.len(), 6);
        assert!(lines[0].starts_with("› refund"));
        assert!(lines[1].starts_with("2 of 9 match"));
        assert!(lines[2].starts_with("  session 1") && lines[2].ends_with("● idle · 1h ago"), "{}", lines[2]);
        assert!(
            lines[3].starts_with("  10000000 · 3.2 MB · ~/Projects/app · main · ")
                && lines[3].contains("refund rounding"),
            "{}",
            lines[3]
        );
        assert!(lines[4].starts_with("▸ session 2"));
        assert!(lines.iter().all(|line| width(line) <= 100));
    }

    #[test]
    fn a_short_snippet_leaves_the_folder_and_branch_whole() {
        let mut long = session(1);
        long.cwd = "/Users/me/Projects/a-rather-long-project-name".into();
        long.branch = "feature/a-long-branch-name".into();
        let snippet = Snippet { before: String::new(), matched: "refund".into(), after: " bug".into() };
        let rows = [Row { session: &long, snippet: Some(&snippet) }];
        let live = HashMap::new();
        let lines = shown(&screen(&rows, &live, 110));
        assert_eq!(
            lines[3],
            "  10000000 · 3.2 MB · ~/Projects/a-rather-long-project-name · feature/a-long-branch-name · refund bug"
        );
    }

    #[test]
    fn a_background_session_says_so_running_or_not() {
        let sessions = [session(1), session(2)];
        let rows = [Row { session: &sessions[0], snippet: None }, Row { session: &sessions[1], snippet: None }];
        let live = HashMap::from([(sessions[0].id.clone(), Attention::Running)]);
        let background = HashSet::from([sessions[0].id.clone(), sessions[1].id.clone()]);
        let mut screen = screen(&rows, &live, 80);
        screen.background = &background;
        let lines = shown(&screen);
        assert!(lines[2].ends_with("● running · bg · 1h ago"), "{}", lines[2]);
        assert!(lines[4].ends_with("  bg · 2h ago"), "{}", lines[4]);
    }

    #[test]
    fn wide_characters_and_a_narrow_terminal_still_fit_on_one_line() {
        let mut wide = session(1);
        wide.title = "日本語のセッションの題名がとても長い".into();
        let rows = [Row { session: &wide, snippet: None }];
        let live = HashMap::from([(wide.id.clone(), Attention::NeedsYou)]);
        for width in [20, 30, 80] {
            let lines = shown(&screen(&rows, &live, width));
            assert!(lines.iter().all(|line| crate::text::width(line) <= width), "width {width}: {lines:?}");
        }
        assert_eq!(shown(&screen(&rows, &live, 30))[2], "▸ 日本語のセ…  ● needs you · …");
    }

    #[test]
    fn says_when_nothing_matches_and_where_old_sessions_went() {
        let live = HashMap::new();
        let mut screen = screen(&[], &live, 80);
        screen.query = "zzz";
        let lines = shown(&screen);
        assert_eq!(lines[2], "  No session matches.");
        assert_eq!(lines[3], "  Claude Code deletes sessions after 30 days unused · claude-sessions keep");
    }

    #[test]
    fn scrolls_a_page_at_a_time() {
        assert_eq!(first_shown(4, 12), 0); // 5 results fit in 12 rows
        assert_eq!(first_shown(5, 12), 5);
    }
}
