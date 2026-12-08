//! The picker's screen as styled lines. Pure: no terminal, so it is unit-tested.

use std::collections::{HashMap, HashSet};

use crate::live::Attention;
use crate::search::Snippet;
use crate::text::{ago, fit, fit_end, model_name, short_path, size, tokens, width};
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
    /// The sessions are still being read: nothing listed yet is not "no sessions".
    pub loading: bool,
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
        out.push(detail_line(row, w, s.home));
    }
    if s.rows.is_empty() && !s.loading {
        let none = if s.query.trim().is_empty() { "  No sessions yet." } else { "  No session matches." };
        out.push(vec![(none.into(), Tone::Dim)]);
        // Where an old session went: Claude Code deleted it. Few people know it does.
        let hint = format!("  Claude Code deletes sessions after {} days unused · claude-sessions keep", s.kept_days);
        out.push(vec![(fit(&hint, w), Tone::Dim)]);
    }
    out.truncate(s.height);
    out
}

/// Title and short id on the left; on the right whether it runs (and in the background) and
/// when it was last used, all in the colour of its state.
fn title_line(s: &Screen, session: &Session, chosen: bool) -> Line {
    let w = s.width;
    let short_id = session.id.get(..8).unwrap_or(&session.id);
    let state = s.live.get(&session.id);
    let background = s.background.contains(&session.id);
    let said = match (state, background) {
        (Some(state), true) => format!("● {state} [bg]"),
        (Some(state), false) => format!("● {state}"),
        (None, true) => "[bg]".into(),
        (None, false) => String::new(),
    };
    let right = [said, ago(session.last_at, s.now)].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>();
    // The right side gives way first on a narrow terminal: the title says which session.
    let right = fit(&right.join(" · "), w / 2);
    let tone = match state {
        Some(Attention::Running) => Tone::Live,
        Some(Attention::Idle) => Tone::Warn,
        Some(Attention::NeedsYou) => Tone::Alert,
        None => Tone::Dim,
    };
    // An untitled session goes by its id already: the id after it would say it twice.
    let (name, id) = match session.title.is_empty() {
        true => (short_id, String::new()),
        false => (session.title.as_str(), format!("  {short_id}")),
    };
    let room = w.saturating_sub(2 + width(&right) + usize::from(!right.is_empty()));
    // The id gives way before the title: the title keeps half the line, or all it needs.
    let id = if width(name).min(room / 2) + width(&id) <= room { id } else { String::new() };
    let title = fit(name, room.saturating_sub(width(&id)));
    let left = vec![
        ((if chosen { "▸ " } else { "  " }).into(), Tone::Bold),
        (title, if chosen { Tone::Bold } else { Tone::Plain }),
        (id, Tone::Dim),
    ];
    let right = if right.is_empty() { Vec::new() } else { vec![(right, tone)] };
    spread(left, right, w)
}

/// Folder and branch, then where it matched; or, when nothing is searched for, its size,
/// model and context. Folder and branch take at most half the line, unless the rest leaves
/// more.
fn detail_line(row: &Row, w: usize, home: &str) -> Line {
    let session = row.session;
    let room = w.saturating_sub(2);
    let mut place = short_path(&session.cwd, home);
    // HEAD is what Claude Code records outside a repository, or on no branch: nothing to say.
    if !session.branch.is_empty() && session.branch != "HEAD" {
        place = format!("{place} ⌥ {}", session.branch);
    }
    let mut line = vec![("  ".to_string(), Tone::Plain)];
    let Some(snippet) = row.snippet else {
        let mut details = vec![(format!("  {}", size(session.size)), size_tone(session.size))];
        if !session.model.is_empty() {
            let model = [model_name(&session.model), session.effort.clone()].join(" ");
            details.push((format!("  {}", model.trim_end()), Tone::Dim));
        }
        if let Some(context) = session.context {
            // ⛀: tokens, as coins; how full the window is, Claude Code does not record.
            details.push((format!("  ⛀ {}", tokens(context)), context_tone(context)));
        }
        // The details give way on a narrow terminal: where it ran says more.
        let details = if line_width(&details) <= room / 2 { details } else { Vec::new() };
        line.push((fit(&place, room - line_width(&details)), Tone::Dim));
        line.extend(details);
        return line;
    };
    let snippet_width = width(&snippet.before) + width(&snippet.matched) + width(&snippet.after);
    let head_room = (room / 2).max(room.saturating_sub(snippet_width + 2));
    let head = format!("{}  ", fit(&place, head_room.saturating_sub(2)));
    let rest = room.saturating_sub(width(&head));
    let matched = fit(&snippet.matched, rest);
    let spare = rest - width(&matched);
    let before = fit_end(&snippet.before, spare / 2);
    let after = fit(&snippet.after, spare - width(&before));
    line.extend([(head, Tone::Dim), (before, Tone::Dim), (matched, Tone::Match), (after, Tone::Dim)]);
    line
}

/// Under 200k tokens dim, 200k to 500k yellow, over 500k red: the larger the context, the
/// more each turn costs and the sooner Claude Code compacts it.
fn context_tone(tokens: u64) -> Tone {
    match tokens {
        ..200_000 => Tone::Dim,
        200_000..=500_000 => Tone::Warn,
        _ => Tone::Alert,
    }
}

/// Under 10 MB dim, 10 to 100 MB yellow, over 100 MB red: most sessions take a few MB, so
/// colour marks the large ones. In sizes as shown: 9,950,000 bytes shows as "10MB",
/// 100,500,000 as "100MB" (a half rounds to even).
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
        session.model = "claude-opus-5-5".into();
        session.context = Some(215_597);
        session.effort = "medium".into();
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
            loading: false,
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
        assert!(
            lines[2].starts_with("  session 1  10000000 ") && lines[2].ends_with(" ● idle · 1h ago"),
            "{}",
            lines[2]
        );
        assert_eq!(lines[3], "  ~/Projects/app ⌥ main  we fixed the refund rounding bug");
        assert!(lines[4].starts_with("▸ session 2  20000000 ") && lines[4].ends_with(" 2h ago"), "{}", lines[4]);
        assert_eq!(lines[5], "  ~/Projects/app ⌥ main  3.2MB  opus 5.5 medium  ⛀ 216k");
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
        let lines = shown(&screen(&rows, &live, 90));
        assert_eq!(lines[3], "  ~/Projects/a-rather-long-project-name ⌥ feature/a-long-branch-name  refund bug");
    }

    #[test]
    fn the_state_its_colour_and_background_are_on_the_right() {
        let sessions = [session(1), session(2), session(3)];
        let rows = sessions.each_ref().map(|session| Row { session, snippet: None });
        let live = HashMap::from([
            (sessions[0].id.clone(), Attention::Running),
            (sessions[2].id.clone(), Attention::NeedsYou),
        ]);
        let background = HashSet::from([sessions[0].id.clone(), sessions[1].id.clone()]);
        let mut screen = screen(&rows, &live, 80);
        screen.background = &background;
        let lines = lines(&screen);
        let right = |line: &Line| line.last().cloned().unwrap();
        assert_eq!(right(&lines[2]), ("● running [bg] · 1h ago".into(), Tone::Live));
        assert_eq!(right(&lines[4]), ("[bg] · 2h ago".into(), Tone::Dim));
        assert_eq!(right(&lines[6]), ("● needs you · 3h ago".into(), Tone::Alert));
    }

    #[test]
    fn no_branch_outside_a_repository_and_no_id_twice_for_an_untitled_session() {
        let mut untitled = session(1);
        untitled.title.clear();
        untitled.branch = "HEAD".into();
        untitled.model.clear();
        untitled.context = None;
        untitled.effort.clear();
        let rows = [Row { session: &untitled, snippet: None }];
        let live = HashMap::new();
        let lines = shown(&screen(&rows, &live, 60));
        assert!(lines[2].starts_with("▸ 10000000 ") && lines[2].ends_with(" 1h ago"), "{}", lines[2]);
        assert_eq!(lines[3], "  ~/Projects/app  3.2MB", "no branch, model or context to say");
    }

    #[test]
    fn sizes_are_coloured_by_the_steps_they_are_shown_in() {
        use Tone::*;
        let sizes = [9_949_999, 9_950_000, 100_500_000, 100_500_001];
        assert_eq!(sizes.map(size), ["9.9MB", "10MB", "100MB", "101MB"]);
        assert_eq!(sizes.map(size_tone), [Dim, Warn, Warn, Alert]);
        assert_eq!([199_999, 200_000, 500_000, 500_001].map(context_tone), [Dim, Warn, Warn, Alert]);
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
        let wide = shown(&screen(&rows, &live, 70));
        assert!(wide[2].starts_with("▸ 日本語のセッションの題名がとても長い  10000000 "), "{}", wide[2]);
    }

    #[test]
    fn says_when_nothing_matches_and_where_old_sessions_went() {
        let live = HashMap::new();
        let mut screen = screen(&[], &live, 80);
        screen.query = "zzz";
        let lines = shown(&screen);
        assert_eq!(lines[2], "  No session matches.");
        assert_eq!(lines[3], "  Claude Code deletes sessions after 30 days unused · claude-sessions keep");
        screen.loading = true;
        screen.message = "⠋ Reading your sessions…";
        assert_eq!(shown(&screen)[1..], ["⠋ Reading your sessions…"], "not \"no session\" while reading");
    }

    #[test]
    fn scrolls_a_page_at_a_time() {
        assert_eq!(first_shown(4, 12), 0); // 5 results fit in 12 rows
        assert_eq!(first_shown(5, 12), 5);
    }
}
