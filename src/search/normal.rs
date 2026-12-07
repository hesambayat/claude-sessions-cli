//! The form text is matched in: lower case, no accents, and every run of whitespace or
//! punctuation one space. "Café  checkout-API" and "cafe checkout api" are the same.
//!
//! Normal text is shorter than the original, so offsets differ. `Mapped` keeps a mark every
//! MARK_EVERY bytes, which maps an offset in the normal text back to the original quickly:
//! a snippet is cut from the original, as the user wrote it.

use unicode_normalization::char::{decompose_canonical, is_combining_mark};

/// Bytes of normal text between two marks: little memory, and a short walk to map an offset.
const MARK_EVERY: usize = 4096;

/// Appends the normal form of `c` to `out`. `space` says whether `out` ends in the space
/// that stands for whitespace or punctuation (true at the start, so none leads).
fn push(c: char, out: &mut String, space: &mut bool) {
    if is_combining_mark(c) {
        return; // an accent written as its own character
    }
    if !c.is_alphanumeric() {
        if !*space {
            out.push(' ');
            *space = true;
        }
        return;
    }
    for lower in c.to_lowercase() {
        decompose_canonical(lower, |part| {
            if !is_combining_mark(part) {
                out.push(part);
            }
        });
    }
    *space = false;
}

/// The normal form of `text`, with no space at either end.
pub fn normal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars() {
        push(c, &mut out, &mut space);
    }
    out.truncate(out.trim_end().len());
    out
}

/// Text in normal form, and where it came from in the original.
pub struct Mapped {
    pub text: String,
    /// (offset in `text`, offset in the original, `space` there), at character boundaries.
    marks: Vec<(usize, usize, bool)>,
}

impl Mapped {
    pub fn new(original: &str) -> Mapped {
        let mut text = String::with_capacity(original.len());
        let mut marks = vec![(0, 0, true)];
        let mut space = true;
        for (at, c) in original.char_indices() {
            if text.len() >= marks.last().map_or(0, |m| m.0) + MARK_EVERY {
                marks.push((text.len(), at, space));
            }
            push(c, &mut text, &mut space);
        }
        Mapped { text, marks }
    }

    /// The offset in `original` of the first character whose normal form starts at or after
    /// `target` (an offset in `self.text`) and is not empty: the rest of a punctuation run
    /// and accents written on their own belong to the character before them. The original's
    /// length when there is none.
    pub fn to_original(&self, original: &str, target: usize) -> usize {
        let mark = self.marks[self.marks.partition_point(|m| m.0 <= target) - 1];
        let (mut at, mut space) = (mark.0, mark.2);
        let mut scratch = String::new();
        for (offset, c) in original[mark.1..].char_indices() {
            scratch.clear();
            push(c, &mut scratch, &mut space);
            if at >= target && !scratch.is_empty() {
                return mark.1 + offset;
            }
            at += scratch.len();
        }
        original.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_accents_punctuation_and_spacing_do_not_matter() {
        assert_eq!(normal("  Café  Checkout-API!\n\n"), "cafe checkout api");
        assert_eq!(normal("İstanbul ÉCOLE naïve"), "istanbul ecole naive");
        assert_eq!(normal("cafe\u{301}"), "cafe", "an accent written as its own character");
        assert_eq!(normal("fix/refunds_v2"), "fix refunds v2");
        assert_eq!(normal("日本語のテスト"), "日本語のテスト");
        assert_eq!(normal("--"), "");
    }

    #[test]
    fn an_offset_in_normal_text_maps_back_to_where_it_was_written() {
        let original = format!("{}Café  **refund**, then tax", "É ".repeat(5000));
        let mapped = Mapped::new(&original);
        assert!(mapped.marks.len() > 1, "long enough to need more than one mark");
        let start = mapped.text.find("refund").unwrap();
        let from = mapped.to_original(&original, start);
        let to = mapped.to_original(&original, start + "refund then".len());
        assert_eq!(&original[from..to], "refund**, then");
        assert_eq!(mapped.to_original(&original, mapped.text.len()), original.len());
        let accented = "cafe\u{301} au lait";
        let mapped = Mapped::new(accented);
        let end = mapped.to_original(accented, "cafe".len());
        assert_eq!(&accented[..end], "cafe\u{301}", "an accent stays with its letter");
    }
}
