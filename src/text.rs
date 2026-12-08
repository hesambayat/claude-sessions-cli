//! Short forms of times and paths, and text made safe and narrow enough for one terminal line.
//!
//! Widths are terminal columns, not characters: a CJK character or an emoji takes two.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// "3m ago", "just now"; empty when the time is not known. Both times are in milliseconds.
pub fn ago(timestamp: Option<u64>, now: u64) -> String {
    let Some(timestamp) = timestamp else { return String::new() };
    let minutes = rounded(now.saturating_sub(timestamp), 60_000);
    if minutes < 1 {
        return "just now".into();
    }
    if minutes < 60 {
        return format!("{minutes}m ago");
    }
    let hours = rounded(minutes, 60);
    if hours < 48 {
        return format!("{hours}h ago");
    }
    format!("{}d ago", rounded(hours, 24))
}

fn rounded(total: u64, unit: u64) -> u64 {
    (total + unit / 2) / unit
}

/// A size as people read it: "812B", "4.2KB", "38MB", "1.1GB" (1 KB is 1000 bytes, as
/// Finder and most tools on Linux count).
pub fn size(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 9.95 { format!("{value:.0}{}", units[unit]) } else { format!("{value:.1}{}", units[unit]) }
}

/// A model as people say it: "claude-opus-5-5" is "opus 5.5", "claude-3-5-sonnet-20241022"
/// "sonnet 3.5". The release date and a context note ("[1m]") are left out. A name in another
/// shape is kept as it is.
pub fn model_name(id: &str) -> String {
    let bare = id.split('[').next().unwrap_or(id);
    let Some(rest) = bare.strip_prefix("claude-") else { return id.to_string() };
    let parts: Vec<&str> = rest.split('-').collect();
    let numeric = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit());
    let family: Vec<&str> = parts.iter().copied().filter(|p| !numeric(p)).collect();
    let version: Vec<&str> = parts.iter().copied().filter(|p| numeric(p) && p.len() < 8).collect();
    match (family.as_slice(), version.is_empty()) {
        ([family], false) => format!("{family} {}", version.join(".")),
        _ => id.to_string(),
    }
}

/// A count of tokens, short: "812", "24k", "216k", "1.2M".
pub fn tokens(count: u64) -> String {
    match count {
        ..1_000 => count.to_string(),
        1_000..999_500 => format!("{}k", (count + 500) / 1_000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

/// `path` with the home folder written as `~`.
pub fn short_path(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// `text` safe to print: control and format characters (escape sequences, bidi overrides,
/// zero-width marks) become spaces, so text from a transcript cannot move the cursor or
/// reorder a line.
pub fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || is_format(c) { ' ' } else { c }).collect()
}

/// Unicode's format characters that change how a line shows: bidi controls and zero-width marks.
fn is_format(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Runs of whitespace as single spaces, keeping one at either end if there was one there.
pub fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if space {
        out.push(' ');
    }
    out
}

/// How many terminal columns `text` takes.
pub fn width(text: &str) -> usize {
    text.width()
}

/// `text`, made printable and cut to at most `max` columns, with `…` when cut.
pub fn fit(text: &str, max: usize) -> String {
    cut(&printable(text), max, false)
}

/// The end of `text`, made printable and cut to at most `max` columns, with `…` in front when cut.
pub fn fit_end(text: &str, max: usize) -> String {
    cut(&printable(text), max, true)
}

fn cut(text: &str, max: usize, keep_end: bool) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut kept = Vec::new();
    let mut used = 1; // the ellipsis
    let chars: Box<dyn Iterator<Item = char>> =
        if keep_end { Box::new(text.chars().rev()) } else { Box::new(text.chars()) };
    for c in chars {
        let w = c.width().unwrap_or(0);
        if used + w > max {
            break;
        }
        used += w;
        kept.push(c);
    }
    if keep_end {
        kept.reverse();
        format!("…{}", kept.into_iter().collect::<String>())
    } else {
        format!("{}…", kept.into_iter().collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_reads_like_a_person_would_say_it() {
        let now = 10 * 24 * 3_600_000;
        assert_eq!(ago(None, now), "");
        assert_eq!(ago(Some(now - 10_000), now), "just now");
        assert_eq!(ago(Some(now + 60_000), now), "just now", "a clock ahead of ours is not the future");
        assert_eq!(ago(Some(now - 5 * 60_000), now), "5m ago");
        assert_eq!(ago(Some(now - 3 * 3_600_000), now), "3h ago");
        assert_eq!(ago(Some(now - 3 * 24 * 3_600_000), now), "3d ago");
    }

    #[test]
    fn sizes_read_like_a_file_manager_says_them() {
        let said: Vec<String> = [0, 812, 4_200, 38_000_000, 999_999, 1_100_000_000].map(size).to_vec();
        assert_eq!(said, ["0B", "812B", "4.2KB", "38MB", "1.0MB", "1.1GB"]);
    }

    #[test]
    fn models_and_tokens_read_short() {
        let names = [
            "claude-opus-5-5",
            "claude-opus-5[1m]",
            "claude-3-5-sonnet-20241022",
            "claude-haiku-4-5-20251001",
            "gpt-x",
        ];
        assert_eq!(names.map(model_name), ["opus 5.5", "opus 5", "sonnet 3.5", "haiku 4.5", "gpt-x"]);
        let counts = [812, 24_400, 215_597, 999_499, 999_500, 1_240_000];
        assert_eq!(counts.map(tokens), ["812", "24k", "216k", "999k", "1.0M", "1.2M"]);
    }

    #[test]
    fn short_path_only_shortens_the_home_folder_itself() {
        assert_eq!(short_path("/Users/me/app", "/Users/me"), "~/app");
        assert_eq!(short_path("/Users/me", "/Users/me"), "~");
        assert_eq!(short_path("/Users/meg/app", "/Users/me"), "/Users/meg/app");
        assert_eq!(short_path("/anything", ""), "/anything");
    }

    #[test]
    fn printable_drops_escapes_and_bidi_controls() {
        assert_eq!(printable("a\x1b[2Jb\tc"), "a [2Jb c");
        assert_eq!(printable("x\u{202E}y\u{200B}z"), "x y z");
        assert_eq!(printable("\u{9b}31m"), " 31m", "a C1 escape");
    }

    #[test]
    fn fit_counts_terminal_columns() {
        assert_eq!(fit("hello", 10), "hello");
        assert_eq!(fit("hello world", 6), "hello…");
        assert_eq!(fit("héllo wörld", 6), "héllo…");
        assert_eq!(fit("日本語のセッション", 7), "日本語…", "wide characters take two columns");
        assert!(width(&fit("日本語のセッション", 8)) <= 8);
        assert_eq!(fit("x", 0), "");
        assert_eq!(fit_end("hello world", 6), "…world");
    }

    #[test]
    fn collapse_whitespace_keeps_one_space_at_the_ends() {
        assert_eq!(collapse_whitespace("  a \n\t b  "), " a b ");
        assert_eq!(collapse_whitespace("ab"), "ab");
    }
}
