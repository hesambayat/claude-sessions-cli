//! Matching a query against past sessions. Pure: the sessions come from `transcripts`.
//!
//! A query is words, and a session matches when every word is in it somewhere, in any order:
//! you rarely remember how something was said. Words in quotes must appear together, as
//! written. Case, accents and punctuation do not matter (see `normal`). Matches rank by how
//! closely they fit: the words in the title, then the query as said, then the words close
//! together, then anywhere; newest first within each.
//!
//! Each session is put in normal form once, when it is indexed, not on every search.

mod normal;

use crate::system::in_parallel;
use crate::text::collapse_whitespace;
use crate::transcripts::Session;
use normal::{Mapped, normal};

/// Characters of context kept on each side of a match.
const SNIPPET_SIDE: usize = 60;
/// How near (bytes of normal text) the words must be to count as close together.
const NEAR: usize = 120;
/// Occurrences of a word looked at for the others nearby: enough for any real conversation.
const NEAR_TRIES: usize = 1000;

/// A query: the words (or quoted phrases) a session must hold, in normal form.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    terms: Vec<String>,
    /// The whole query as said, for ranking a session that says it that way first.
    phrase: String,
}

impl Query {
    pub fn parse(query: &str) -> Query {
        let mut terms = Vec::new();
        for (n, part) in query.split('"').enumerate() {
            if n % 2 == 1 {
                terms.push(normal(part)); // quoted: one phrase
            } else {
                terms.extend(part.split_whitespace().map(normal));
            }
        }
        terms.retain(|t| !t.is_empty());
        Query { phrase: terms.join(" "), terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether every session that matches `self` also matches `earlier`: each of its words is
    /// part of one of ours. Then `self` need only look through `earlier`'s matches.
    pub fn narrows(&self, earlier: &Query) -> bool {
        !earlier.is_empty() && earlier.terms.iter().all(|old| self.terms.iter().any(|new| new.contains(old.as_str())))
    }
}

/// A session ready to search: its title, id, folder and branch (the header), then its words,
/// all in normal form.
pub struct Indexed {
    pub session: Session,
    /// The header's normal form; fields are kept apart by `\0`, which no query holds.
    header: String,
    /// Where the title and id end in `header`: a match there ranks first.
    names_end: usize,
    words: Mapped,
}

impl Indexed {
    pub fn new(session: Session) -> Indexed {
        let names = format!("{}\0{}", normal(&session.title), normal(&session.id));
        let header = format!("{names}\0{}\0{}", normal(&session.cwd), normal(&session.branch));
        let words = Mapped::new(&session.text);
        Indexed { names_end: names.len(), header, words, session }
    }
}

/// Indexes every session, in parallel: normal form is most of the work. Keeps their order.
pub fn index_all(sessions: Vec<Session>) -> Vec<Indexed> {
    in_parallel(sessions, Indexed::new)
}

/// A match in its context, from the conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    pub before: String,
    pub matched: String,
    pub after: String,
}

/// A session that matched (its place in the index), with where it matched in its
/// conversation (none when only the title, id, folder or branch did: the result shows them).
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

/// A stretch of a session's words in normal form: start and end offsets.
type Span = (usize, usize);

/// How well a session fits, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    /// Every word is in the title or id.
    Named,
    /// The conversation says the query as it was typed.
    Said,
    /// The words are close together in the conversation.
    Near,
    /// The words are all there, but apart.
    Apart,
}

/// Sessions that hold every word of `query`, best fit first (see the module's head). An empty
/// query lists the newest. Only the sessions in `within` are looked at, when given: the
/// matches of a query this one narrows (`Query::narrows`).
pub fn search(index: &[Indexed], within: Option<&[usize]>, query: &Query, limit: usize) -> Results {
    let candidates: Box<dyn Iterator<Item = usize>> = match within {
        Some(within) => Box::new(within.iter().copied()),
        None => Box::new(0..index.len()),
    };
    let mut found: Vec<(Fit, usize, Option<Span>)> = Vec::new(); // (fit, index, what to show)
    for i in candidates {
        if query.is_empty() {
            found.push((Fit::Named, i, None));
        } else if let Some((fit, span)) = fit(&index[i], query) {
            found.push((fit, i, span));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(index[b.1].session.last_at.cmp(&index[a.1].session.last_at)));
    let hits = found
        .iter()
        .take(limit)
        .map(|&(_, i, span)| Hit { index: i, snippet: span.map(|span| snippet(&index[i], span)) })
        .collect();
    Results { matching: found.into_iter().map(|(_, i, _)| i).collect(), hits }
}

/// How `entry` fits `query`, and the span of its words to show; None when a word is missing.
fn fit(entry: &Indexed, query: &Query) -> Option<(Fit, Option<Span>)> {
    let words = &entry.words.text;
    if !query.terms.iter().all(|t| words.contains(t.as_str()) || entry.header.contains(t.as_str())) {
        return None;
    }
    let named = query.terms.iter().all(|t| entry.header[..entry.names_end].contains(t.as_str()));
    let (fit, span) = if let Some(at) = words.rfind(&query.phrase) {
        (Fit::Said, Some((at, at + query.phrase.len())))
    } else if let Some(span) = near(words, &query.terms) {
        (Fit::Near, Some(span))
    } else {
        // Apart: show the last place the first word that is in the conversation was said.
        let shown = query.terms.iter().find_map(|t| words.rfind(t.as_str()).map(|at| (at, at + t.len())));
        (Fit::Apart, shown)
    };
    Some((if named { Fit::Named } else { fit }, span))
}

/// The latest span of `words` where every term is within NEAR bytes of the first term.
fn near(words: &str, terms: &[String]) -> Option<Span> {
    let (first, rest) = terms.split_first()?;
    if rest.is_empty() {
        return None; // one word: Said already found it, if it is there
    }
    for (at, _) in words.rmatch_indices(first.as_str()).take(NEAR_TRIES) {
        let from = boundary(words, at.saturating_sub(NEAR));
        let to = boundary(words, (at + first.len() + NEAR).min(words.len()));
        let region = &words[from..to];
        let places: Option<Vec<(usize, usize)>> =
            rest.iter().map(|t| region.find(t.as_str()).map(|p| (from + p, from + p + t.len()))).collect();
        if let Some(places) = places {
            let start = places.iter().map(|p| p.0).min().unwrap_or(at).min(at);
            let end = places.iter().map(|p| p.1).max().unwrap_or(at).max(at + first.len());
            return Some((start, end));
        }
    }
    None
}

/// The nearest character boundary at or before `at`.
fn boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The span (in normal text) as the user wrote it, with up to SNIPPET_SIDE characters each side.
fn snippet(entry: &Indexed, (from, to): Span) -> Snippet {
    let text = &entry.session.text;
    let index = entry.words.to_original(text, from);
    let end = entry.words.to_original(text, to).max(index);
    let start = text[..index].char_indices().rev().nth(SNIPPET_SIDE - 1).map_or(0, |(i, _)| i);
    let last = text[end..].char_indices().nth(SNIPPET_SIDE).map_or(text.len(), |(i, _)| end + i);
    let before = collapse_whitespace(&text[start..index]);
    let after = collapse_whitespace(&text[end..last]);
    Snippet {
        before: format!("{}{}", if start > 0 { "…" } else { "" }, before.trim_start()),
        matched: collapse_whitespace(&text[index..end]).trim().to_string(),
        after: format!("{}{}", after.trim_end(), if last < text.len() { "…" } else { "" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::session;

    fn index(sessions: Vec<Session>) -> Vec<Indexed> {
        sessions.into_iter().map(Indexed::new).collect()
    }

    fn find(index: &[Indexed], query: &str) -> Results {
        search(index, None, &Query::parse(query), 10)
    }

    fn ids(index: &[Indexed], query: &str) -> Vec<String> {
        find(index, query).hits.iter().map(|h| index[h.index].session.id.clone()).collect()
    }

    fn matched(index: &[Indexed], query: &str) -> Option<String> {
        find(index, query).hits.first()?.snippet.as_ref().map(|s| s.matched.clone())
    }

    /// The session the README's matching table is about.
    fn checkout() -> Vec<Indexed> {
        let mut s = session(
            "4f1c2a9e-1b7d-4c3e-9a51-2d8e6f0b7c11",
            "Checkout fixes",
            "Fix the refund rounding bug in checkout-api. Also see İstanbul Café orders.\n\n\
             Done: the  refund  fix moved after tax.",
            1,
        );
        s.cwd = "/work/backend".into();
        s.branch = "fix/refunds".into();
        index(vec![s])
    }

    #[test]
    fn every_word_in_any_order_with_case_accents_and_punctuation_ignored() {
        let index = checkout();
        let matches = |q: &str| !ids(&index, q).is_empty();
        for query in [
            "refund",
            "REFUND",
            "fund",
            "refund rounding",
            "rounding refund",
            "refund   rounding",
            "checkout-api",
            "checkout api",
            "cafe",
            "CAFÉ",
            "istanbul",
            "the refund fix",
            "orders done",
            "tax checkout",
            "backend refunds",
            "4f1c2a9e",
            "\"refund rounding\"",
        ] {
            assert!(matches(query), "{query} should match");
        }
        for query in ["refnd", "refund pizza", "\"rounding refund\"", "\"tax checkout\""] {
            assert!(!matches(query), "{query} should not match");
        }
    }

    #[test]
    fn the_title_then_the_query_as_said_then_near_then_apart_and_newest_within_each() {
        let index = index(vec![
            session("apart", "x", &format!("refund {} rounding", "filler ".repeat(40)), 9),
            session("near", "x", "the rounding of each refund", 8),
            session("said-old", "x", "a refund rounding issue", 1),
            session("said-new", "x", "the Refund-Rounding bug", 2),
            session("named", "Refund rounding", "", 0),
            session("missing", "x", "refund only", 10),
        ]);
        assert_eq!(ids(&index, "refund rounding"), ["named", "said-new", "said-old", "near", "apart"]);
    }

    #[test]
    fn the_snippet_shows_the_match_as_it_was_written() {
        let index = checkout();
        assert_eq!(matched(&index, "refund rounding").as_deref(), Some("refund rounding"));
        assert_eq!(matched(&index, "cafe orders").as_deref(), Some("Café orders"));
        assert_eq!(matched(&index, "refund tax").as_deref(), Some("refund fix moved after tax"));
        let results = find(&index, "backend");
        assert_eq!(results.hits[0].snippet, None, "only the folder matched");
    }

    #[test]
    fn an_empty_query_lists_the_newest_and_limit_cuts() {
        let index = index(vec![session("a", "x", "", 1), session("b", "y", "", 2)]);
        let results = search(&index, None, &Query::parse("  \" \" "), 1);
        assert_eq!(results.matching.len(), 2);
        assert_eq!(index[results.hits[0].index].session.id, "b");
    }

    #[test]
    fn snippets_cut_long_context_without_splitting_a_character() {
        let text = format!("{}refund{}", "é".repeat(200), "日".repeat(200));
        let index = index(vec![session("a", "t", &text, 1)]);
        let snippet = find(&index, "refund").hits[0].snippet.clone().unwrap();
        assert_eq!(snippet.before, format!("…{}", "é".repeat(SNIPPET_SIDE)));
        assert_eq!(snippet.after, format!("{}…", "日".repeat(SNIPPET_SIDE)));
    }

    #[test]
    fn a_query_narrows_an_earlier_one_when_each_earlier_word_is_part_of_a_new_one() {
        let q = Query::parse;
        assert!(q("refund roun").narrows(&q("refund ro")));
        assert!(q("rounding refund").narrows(&q("refund")));
        assert!(!q("refund").narrows(&q("refund rounding")));
        assert!(!q("refun").narrows(&q("refund")));
        assert!(!q("x").narrows(&q("")));
        let index = index(vec![
            session("a", "x", "refund rounding", 3),
            session("b", "y", "refund window", 2),
            session("c", "z", "rounding only", 1),
        ]);
        let wide = find(&index, "refund");
        let narrowed = search(&index, Some(&wide.matching), &q("refund rounding"), 10);
        assert_eq!(narrowed.hits, find(&index, "refund rounding").hits);
    }
}
