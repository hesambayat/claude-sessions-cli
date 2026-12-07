//! Short forms of times and paths, and text made safe and narrow enough for one terminal line.

/// "3m ago", "just now"; empty when the time is not known. Both times are in milliseconds.
pub fn ago(timestamp: Option<u64>, now: u64) -> String {
    let Some(timestamp) = timestamp else { return String::new() };
    let minutes = (now.saturating_sub(timestamp) as f64 / 60_000.0).round() as u64;
    if minutes < 1 {
        return "just now".into();
    }
    if minutes < 60 {
        return format!("{minutes}m ago");
    }
    let hours = (minutes as f64 / 60.0).round() as u64;
    if hours < 48 {
        return format!("{hours}h ago");
    }
    format!("{}d ago", (hours as f64 / 24.0).round() as u64)
}

/// `path` with the home folder written as `~`.
pub fn short_path(path: &str, home: &str) -> String {
    if !home.is_empty() && (path == home || path.starts_with(&format!("{home}/"))) {
        format!("~{}", &path[home.len()..])
    } else {
        path.to_string()
    }
}

/// `text` without control characters: a transcript can hold any, and they would move the cursor.
pub fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The length of `text` in characters, as a terminal counts most of them.
pub fn width(text: &str) -> usize {
    text.chars().count()
}

/// `text` cut to at most `max` characters, with `…` when cut.
pub fn fit(text: &str, max: usize) -> String {
    let text = printable(text);
    if width(&text) <= max {
        return text;
    }
    if max == 0 {
        return String::new();
    }
    let mut cut: String = text.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

/// The end of `text`, cut to at most `max` characters, with `…` in front when cut.
pub fn fit_end(text: &str, max: usize) -> String {
    let text = printable(text);
    let count = width(&text);
    if count <= max {
        return text;
    }
    if max == 0 {
        return String::new();
    }
    let tail: String = text.chars().skip(count - (max - 1)).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_reads_like_a_person_would_say_it() {
        let now = 10 * 24 * 3_600_000;
        assert_eq!(ago(None, now), "");
        assert_eq!(ago(Some(now - 10_000), now), "just now");
        assert_eq!(ago(Some(now - 5 * 60_000), now), "5m ago");
        assert_eq!(ago(Some(now - 3 * 3_600_000), now), "3h ago");
        assert_eq!(ago(Some(now - 3 * 24 * 3_600_000), now), "3d ago");
    }

    #[test]
    fn short_path_only_shortens_the_home_folder_itself() {
        assert_eq!(short_path("/Users/me/app", "/Users/me"), "~/app");
        assert_eq!(short_path("/Users/me", "/Users/me"), "~");
        assert_eq!(short_path("/Users/meg/app", "/Users/me"), "/Users/meg/app");
    }

    #[test]
    fn fit_cuts_by_characters_and_drops_control_characters() {
        assert_eq!(fit("hello", 10), "hello");
        assert_eq!(fit("hello world", 6), "hello…");
        assert_eq!(fit("a\x1b[2Jb", 10), "a [2Jb");
        assert_eq!(fit("héllo wörld", 6), "héllo…");
        assert_eq!(fit("x", 0), "");
        assert_eq!(fit_end("hello world", 6), "…world");
    }
}
