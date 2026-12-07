//! Matching a query against past sessions. Pure: the sessions come from `transcripts`.
//!
//! Each session is lower-cased once, when it is indexed, not on every search: a search then
//! only scans text it already has.

use crate::text::collapse_whitespace;
use crate::transcripts::Session;

/// Characters of context kept on each side of a match.
const SNIPPET_SIDE: usize = 60;

/// A session ready to search: its title, id, folder and branch (the header) and its words,
/// lower-cased so that every byte offset matches the original text.
pub struct Indexed {
    pub session: Session,
    folded: String,
    header_len: usize,
}

impl Indexed {
    pub fn new(session: Session) -> Indexed {
        let header = format!("{}\n{}\n{}\n{}\n", session.title, session.id, session.cwd, session.branch);
        let folded = fold_case(&format!("{header}{}", session.text));
        Indexed { session, folded, header_len: header.len() }
    }

    /// Whether the title or id holds `needle`: such a match ranks first.
    fn names(&self, needle: &str) -> bool {
        let title_and_id = self.session.title.len() + 1 + self.session.id.len();
        self.folded[..title_and_id].contains(needle)
    }
}

/// Indexes every session, in parallel: lower-casing is most of the work. Keeps their order.
pub fn index_all(sessions: Vec<Session>) -> Vec<Indexed> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    let per_thread = sessions.len().div_ceil(threads).max(1);
    let mut chunks: Vec<Vec<Session>> = Vec::new();
    let mut rest = sessions;
    while !rest.is_empty() {
        let tail = rest.split_off(per_thread.min(rest.len()));
        chunks.push(std::mem::replace(&mut rest, tail));
    }
    std::thread::scope(|scope| {
        let workers: Vec<_> = chunks
            .into_iter()
            .map(|chunk| scope.spawn(|| chunk.into_iter().map(Indexed::new).collect::<Vec<_>>()))
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("indexing does not panic")).collect()
    })
}

/// A match in its context, from the conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    pub before: String,
    pub matched: String,
    pub after: String,
}

/// A session that matched (its place in the index), with the latest match in its conversation
/// (none when only the title, id, folder or branch matched: the result shows those anyway).
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub index: usize,
    pub snippet: Option<Snippet>,
}

/// What a search found.
#[derive(Debug, Default)]
pub struct Results {
    /// Every match, best first: the index of each.
    pub matching: Vec<usize>,
    /// The first `limit` matches, with their snippets.
    pub hits: Vec<Hit>,
}

/// Sessions whose title, id, folder, branch or words contain the query (one phrase, any case).
/// A match in the title or id ranks first; within a rank, newest first. An empty query lists
/// the newest. Only the sessions in `within` are looked at, when given: the matches of a query
/// that this one contains, since a session that did not match it cannot match this.
pub fn search(index: &[Indexed], within: Option<&[usize]>, query: &str, limit: usize) -> Results {
    let needle = fold_case(query.trim());
    let candidates: Box<dyn Iterator<Item = usize>> = match within {
        Some(within) => Box::new(within.iter().copied()),
        None => Box::new(0..index.len()),
    };
    // (named, index, byte offset of the latest match in the conversation)
    let mut found: Vec<(bool, usize, Option<usize>)> = Vec::new();
    for i in candidates {
        let entry = &index[i];
        if needle.is_empty() {
            found.push((true, i, None));
            continue;
        }
        let Some(last) = entry.folded.rmatch_indices(&needle).next().map(|(at, _)| at) else { continue };
        let in_words = (last >= entry.header_len).then(|| last - entry.header_len);
        found.push((entry.names(&needle), i, in_words));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(index[b.1].session.last_at.cmp(&index[a.1].session.last_at)));
    let hits = found
        .iter()
        .take(limit)
        .map(|&(_, i, last)| Hit {
            index: i,
            snippet: last.map(|at| snippet_at(&index[i].session.text, at, needle.len())),
        })
        .collect();
    Results { matching: found.into_iter().map(|(_, i, _)| i).collect(), hits }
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
    let before = collapse_whitespace(&text[start..index]);
    let after = collapse_whitespace(&text[index + len..end]);
    Snippet {
        before: format!("{}{}", if start > 0 { "…" } else { "" }, before.trim_start()),
        matched: collapse_whitespace(&text[index..index + len]),
        after: format!("{}{}", after.trim_end(), if end < text.len() { "…" } else { "" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::session;

    fn index(sessions: Vec<Session>) -> Vec<Indexed> {
        sessions.into_iter().map(Indexed::new).collect()
    }

    fn ids(index: &[Indexed], results: &Results) -> Vec<String> {
        results.hits.iter().map(|h| index[h.index].session.id.clone()).collect()
    }

    fn snippet(results: &Results, at: usize) -> (String, String, String) {
        let s = results.hits[at].snippet.clone().expect("a snippet");
        (s.before, s.matched, s.after)
    }

    #[test]
    fn title_matches_rank_first_then_newest_first() {
        let index = index(vec![
            session("a", "other", "we talked about Refunds here", 3),
            session("b", "refund bug", "nothing", 1),
            session("c", "misc", "refund again", 2),
        ]);
        let results = search(&index, None, "REFUND", 10);
        assert_eq!(results.matching.len(), 3);
        assert_eq!(ids(&index, &results), ["b", "a", "c"]);
        assert_eq!(results.hits[0].snippet, None, "only the title matched");
        assert_eq!(snippet(&results, 1), ("we talked about ".into(), "Refund".into(), "s here".into()));
    }

    #[test]
    fn a_folder_or_branch_match_ranks_after_the_title_and_has_no_snippet() {
        let mut in_folder = session("a", "x", "", 9);
        in_folder.cwd = "/work/refunds".into();
        let index = index(vec![in_folder, session("b", "refunds", "", 1)]);
        let results = search(&index, None, "refunds", 10);
        assert_eq!(ids(&index, &results), ["b", "a"]);
        assert_eq!(results.hits[1].snippet, None);
    }

    #[test]
    fn an_empty_query_lists_the_newest_and_limit_cuts() {
        let index = index(vec![session("a", "x", "", 1), session("b", "y", "", 2)]);
        let results = search(&index, None, "  ", 1);
        assert_eq!(results.matching.len(), 2);
        assert_eq!(ids(&index, &results), ["b"]);
    }

    #[test]
    fn the_snippet_is_the_latest_match() {
        let index = index(vec![session("a", "t", "first refund, then the last refund here", 1)]);
        let results = search(&index, None, "refund", 1);
        assert_eq!(snippet(&results, 0), ("first refund, then the last ".into(), "refund".into(), " here".into()));
    }

    #[test]
    fn snippets_cut_long_context_and_keep_offsets_with_odd_case() {
        let text = format!("{} İstanbul refund {}", "x ".repeat(80), "y ".repeat(80));
        let index = index(vec![session("a", "t", &text, 1)]);
        assert!(search(&index, None, "istanbul refund", 1).hits.is_empty(), "İ does not fold to i");
        let (before, matched, after) = snippet(&search(&index, None, "refund", 1), 0);
        assert!(before.starts_with('…') && before.ends_with("İstanbul "));
        assert_eq!(matched, "refund");
        assert!(after.ends_with('…'));
    }

    #[test]
    fn multibyte_text_at_the_snippet_edge_does_not_split_a_character() {
        let text = format!("{}refund{}", "é".repeat(200), "日".repeat(200));
        let index = index(vec![session("a", "t", &text, 1)]);
        let (before, _, after) = snippet(&search(&index, None, "refund", 1), 0);
        assert_eq!(before, format!("…{}", "é".repeat(SNIPPET_SIDE)));
        assert_eq!(after, format!("{}…", "日".repeat(SNIPPET_SIDE)));
    }

    #[test]
    fn searching_within_earlier_matches_finds_the_same_as_searching_all() {
        let index = index(vec![
            session("a", "x", "refund rounding", 3),
            session("b", "y", "refund window", 2),
            session("c", "z", "rounding only", 1),
        ]);
        let wide = search(&index, None, "refund", 10);
        let narrowed = search(&index, Some(&wide.matching), "refund rounding", 10);
        assert_eq!(narrowed.hits, search(&index, None, "refund rounding", 10).hits);
        assert_eq!(ids(&index, &narrowed), ["a"]);
    }
}
