//! Matching a query against past sessions. Pure: the sessions come from `transcripts`.

use crate::transcripts::Session;

/// Characters of context kept on each side of a match.
const SNIPPET_SIDE: usize = 60;

/// A match in its context, from the conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    pub before: String,
    pub matched: String,
    pub after: String,
}

/// A session that matched, with the latest match in its conversation (none when only the
/// title, id, folder or branch matched: the result shows those anyway).
#[derive(Debug, Clone)]
pub struct Found<'a> {
    pub session: &'a Session,
    pub snippet: Option<Snippet>,
}

/// Sessions whose title, id, folder, branch or words contain the query (one phrase, any case).
/// A match in the title or id ranks first; within a rank, newest first. An empty query lists
/// the newest. Returns how many matched, and the first `limit` of them.
pub fn search<'a>(sessions: &'a [Session], query: &str, limit: usize) -> (usize, Vec<Found<'a>>) {
    let needle = fold_case(query.trim());
    let mut found = Vec::new();
    for session in sessions {
        let header = header_of(session);
        let mut rank = 0;
        let mut last = None; // byte offset of the latest match in the conversation
        if !needle.is_empty() {
            let haystack = fold_case(&format!("{header}{}", session.text));
            let mut matched = false;
            for (index, _) in haystack.match_indices(&needle) {
                matched = true;
                if index >= header.len() {
                    last = Some(index - header.len());
                }
            }
            if !matched {
                continue;
            }
            if !fold_case(&format!("{}\n{}", session.title, session.id)).contains(&needle) {
                rank = 1;
            }
        }
        found.push((rank, session, last));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.last_at.cmp(&a.1.last_at)));
    let total = found.len();
    let results = found
        .into_iter()
        .take(limit)
        .map(|(_, session, last)| Found {
            session,
            snippet: last.map(|index| snippet_at(&session.text, index, needle.len())),
        })
        .collect();
    (total, results)
}

/// What a search matches besides the conversation. A snippet is only taken after it.
fn header_of(session: &Session) -> String {
    format!("{}\n{}\n{}\n{}\n", session.title, session.id, session.cwd, session.branch)
}

/// Lower case that keeps every byte offset in place: a character whose lower case is not one
/// character of the same length (İ becomes i plus a combining dot) is kept as it is, so a match
/// found in the folded text cuts the original text at the same place.
pub fn fold_case(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) if l.len_utf8() == c.len_utf8() => l,
                _ => c,
            }
        })
        .collect()
}

/// The match at byte `index` (`len` bytes) with up to SNIPPET_SIDE characters each side.
fn snippet_at(text: &str, index: usize, len: usize) -> Snippet {
    let start = text[..index].char_indices().rev().nth(SNIPPET_SIDE - 1).map_or(0, |(i, _)| i);
    let end = text[index + len..].char_indices().nth(SNIPPET_SIDE).map_or(text.len(), |(i, _)| index + len + i);
    let spaced = |t: &str| {
        let mut out = String::new();
        let mut space = false;
        for c in t.chars() {
            if c.is_whitespace() {
                space = true;
            } else {
                if space {
                    out.push(' ');
                }
                space = false;
                out.push(c);
            }
        }
        if space {
            out.push(' ');
        }
        out
    };
    let before = spaced(&text[start..index]);
    let after = spaced(&text[index + len..end]);
    Snippet {
        before: format!("{}{}", if start > 0 { "…" } else { "" }, before.trim_start()),
        matched: spaced(&text[index..index + len]),
        after: format!("{}{}", after.trim_end(), if end < text.len() { "…" } else { "" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, title: &str, text: &str, last_at: u64) -> Session {
        Session {
            id: id.into(),
            title: title.into(),
            cwd: "/work/app".into(),
            branch: "main".into(),
            last_at: Some(last_at),
            text: text.into(),
        }
    }

    #[test]
    fn title_matches_rank_first_then_newest_first() {
        let sessions = [
            session("a", "other", "we talked about Refunds here", 3),
            session("b", "refund bug", "nothing", 1),
            session("c", "misc", "refund again", 2),
        ];
        let (total, results) = search(&sessions, "REFUND", 10);
        assert_eq!(total, 3);
        let ids: Vec<&str> = results.iter().map(|f| f.session.id.as_str()).collect();
        assert_eq!(ids, ["b", "a", "c"]);
        assert_eq!(results[0].snippet, None, "only the title matched");
        let snippet = results[1].snippet.as_ref().unwrap();
        assert_eq!(
            (snippet.before.as_str(), snippet.matched.as_str(), snippet.after.as_str()),
            ("we talked about ", "Refund", "s here")
        );
    }

    #[test]
    fn an_empty_query_lists_the_newest_and_limit_cuts() {
        let sessions = [session("a", "x", "", 1), session("b", "y", "", 2)];
        let (total, results) = search(&sessions, "  ", 1);
        assert_eq!(total, 2);
        assert_eq!(results[0].session.id, "b");
    }

    #[test]
    fn snippets_cut_long_context_and_keep_offsets_with_odd_case() {
        let text = format!("{} İstanbul refund {}", "x ".repeat(80), "y ".repeat(80));
        let sessions = [session("a", "t", &text, 1)];
        let (_, results) = search(&sessions, "istanbul refund", 1);
        assert!(results.is_empty(), "İ does not fold to i, so this does not match");
        let (_, results) = search(&sessions, "refund", 1);
        let snippet = results[0].snippet.as_ref().unwrap();
        assert!(snippet.before.starts_with('…') && snippet.before.ends_with("İstanbul "));
        assert_eq!(snippet.matched, "refund");
        assert!(snippet.after.ends_with('…'));
    }
}
