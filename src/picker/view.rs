//! The picker's screen as styled lines. Pure: no terminal, so it is unit-tested.

use std::collections::{HashMap, HashSet};

use crate::live::Attention;
use crate::search::Snippet;
use crate::text::{ago, days_ago, fit, fit_end, short_path, size, width};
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
    /// Worth a look: an age or a size past the first step.
    Warn,
    /// Past the last step: very old, or very large.
    Alert,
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
        let chosen = index == s.selected;
        out.push(title_line(s, row.session, chosen));
        out.push(detail_line(row, w, s.home, s.now));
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

/// Title and whether it runs (and in the background) on the left; the short id on the right.
fn title_line(s: &Screen, session: &Session, chosen: bool) -> Line {
    let w = s.width;
    let short_id = session.id.get(..8).unwrap_or(&session.id);
    let state = s.live.get(&session.id);
    let said = [state.map(|state| format!("● {state}")), s.background.contains(&session.id).then(|| "[bg]".into())];
    let said = said.into_iter().flatten().collect::<Vec<_>>().join(" ");
    // An untitled session goes by its id already; the id on the right would say it twice.
    let (name, right) = match session.title.is_empty() {
        true => (short_id, Vec::new()),
        false => (session.title.as_str(), vec![(short_id.to_string(), if chosen { Tone::Bold } else { Tone::Plain })]),
    };
    let said = if said.is_empty() { said } else { fit(&format!("  {said}"), w.saturating_sub(2) / 2) };
    let mut left = vec![
        ((if chosen { "▸ " } else { "  " }).into(), Tone::Bold),
        (String::new(), if chosen { Tone::Bold } else { Tone::Plain }),
        (said, if state.is_some() { Tone::Live } else { Tone::Dim }),
    ];
    // The id gives way first on a narrow terminal: the title keeps half the line, or all it needs.
    let keep = width(name).min(w / 2);
    let right = if line_width(&left) + keep + line_width(&right) < w { right } else { Vec::new() };
    let title_room = w.saturating_sub(line_width(&left) + line_width(&right) + usize::from(!right.is_empty()));
    left[1].0 = fit(name, title_room);
    spread(left, right, w)
}

/// Folder and branch, then the match in its context, on the left; how long ago and how large
/// on the right. Folder and branch take at most half of their room, unless the match leaves
/// more: the match is what was searched for.
fn detail_line(row: &Row, w: usize, home: &str, now: u64) -> Line {
    let session = row.session;
    let mut right = Vec::new();
    if let Some(last_at) = session.last_at {
        right.push((ago(Some(last_at), now), age_tone(days_ago(last_at, now))));
        right.push((" | ".into(), Tone::Dim));
    }
    right.push((format!("{:>6}", size(session.size)), size_tone(session.size)));
    // The right side gives way first on a narrow terminal: the title says which session.
    let right = if line_width(&right) < w / 2 { right } else { Vec::new() };
    let room = w.saturating_sub(2 + line_width(&right) + usize::from(!right.is_empty()));

    let mut place = short_path(&session.cwd, home);
    // HEAD is what Claude Code records outside a repository, or on no branch: nothing to say.
    if !session.branch.is_empty() && session.branch != "HEAD" {
        place = format!("{place} ⌥ {}", session.branch);
    }
    let mut left = vec![("  ".to_string(), Tone::Plain)];
    match row.snippet {
        None => left.push((fit(&place, room), Tone::Dim)),
        Some(snippet) => {
            let snippet_width = width(&snippet.before) + width(&snippet.matched) + width(&snippet.after);
            let head_room = (room / 2).max(room.saturating_sub(snippet_width + 3));
            let head = format!("{} · ", fit(&place, head_room.saturating_sub(3)));
            let rest = room.saturating_sub(width(&head));
            let matched = fit(&snippet.matched, rest);
            let spare = rest - width(&matched);
            let before = fit_end(&snippet.before, spare / 2);
            let after = fit(&snippet.after, spare - width(&before));
            left.extend([(head, Tone::Dim), (before, Tone::Dim), (matched, Tone::Match), (after, Tone::Dim)]);
        }
    }
    spread(left, right, w)
}

/// Up to 3 days bright, under a month dim, under 3 months yellow, older red. In days as shown,
/// so "3d ago" is bright and "4d ago" dim.
fn age_tone(days: u64) -> Tone {
    match days {
        0..=3 => Tone::Plain,
        4..30 => Tone::Dim,
        30..90 => Tone::Warn,
        _ => Tone::Alert,
    }
}

/// Under 10 MB dim, 10 to 100 MB yellow, over 100 MB red: most sessions take a few MB, so
/// colour marks the large ones. In sizes as shown: 9,950,000 bytes shows as "10 MB",
/// 100,500,000 as "100 MB" (a half rounds to even).
fn size_tone(bytes: u64) -> Tone {
    match bytes {
        ..9_950_000 => Tone::Dim,
        9_950_000..=100_500_000 => Tone::Warn,
        _ => Tone::Alert,
    }
}

/// `left`, then `right` against the last column. Together they must fit in `w`.
fn spread(mut left: Line, right: Line, w: usize) -> Line {
    if !right.is_empty() {
        let gap = w.saturating_sub(line_width(&left) + line_width(&right)).max(1);
        left.push((" ".repeat(gap), Tone::Plain));
        left.extend(right);
    }
    left
}

fn line_width(line: &Line) -> usize {
    line.iter().map(|(text, _)| width(text)).sum()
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
        assert!(lines[2].starts_with("  session 1  ● idle  ") && lines[2].ends_with(" 10000000"), "{}", lines[2]);
        assert!(
            lines[3].starts_with("  ~/Projects/app ⌥ main · ") && lines[3].contains("refund rounding"),
            "{}",
            lines[3]
        );
        assert!(lines[3].ends_with(" 1h ago | 3.2 MB"), "{}", lines[3]);
        assert!(lines[4].starts_with("▸ session 2") && lines[4].ends_with(" 20000000"));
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
            "  ~/Projects/a-rather-long-project-name ⌥ feature/a-long-branch-name · refund bug              1h ago | 3.2 MB"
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
        assert!(lines[2].starts_with("▸ session 1  ● running [bg]  "), "{}", lines[2]);
        assert!(lines[4].starts_with("  session 2  [bg]  "), "{}", lines[4]);
    }

    #[test]
    fn no_branch_outside_a_repository_and_no_id_twice_for_an_untitled_session() {
        let mut untitled = session(1);
        untitled.title.clear();
        untitled.branch = "HEAD".into();
        let rows = [Row { session: &untitled, snippet: None }];
        let live = HashMap::new();
        let lines = shown(&screen(&rows, &live, 60));
        assert_eq!(lines[2], "▸ 10000000");
        assert!(lines[3].starts_with("  ~/Projects/app ") && !lines[3].contains("HEAD"), "{}", lines[3]);
    }

    #[test]
    fn ages_and_sizes_are_coloured_by_the_steps_they_are_shown_in() {
        let tones = [0, 3, 4, 29, 30, 89, 90].map(age_tone);
        use Tone::*;
        assert_eq!(tones, [Plain, Plain, Dim, Dim, Warn, Warn, Alert]);
        let sizes = [9_949_999, 9_950_000, 100_500_000, 100_500_001];
        assert_eq!(sizes.map(size), ["9.9 MB", "10 MB", "100 MB", "101 MB"]);
        assert_eq!(sizes.map(size_tone), [Dim, Warn, Warn, Alert]);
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
        assert_eq!(shown(&screen(&rows, &live, 30))[2], "▸ 日本語のセッシ…  ● needs you");
        assert!(shown(&screen(&rows, &live, 60))[2].ends_with("  ● needs you 10000000"));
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
