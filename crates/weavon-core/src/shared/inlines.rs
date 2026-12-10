//! Small builders and views of inline lists that two or more crates need.

use weavon_ast::{Inline, Text};

/// Returns the words of `text` as `Str` inlines with one `Space` between two words.
/// Each Unicode white space character separates two words.
pub fn words_to_inlines(text: &str) -> Vec<Inline> {
    words(text.split_whitespace())
}

/// Returns the words of `text` as `Str` inlines with one `Space` between two words.
/// Only an ASCII white space character separates two words.
pub fn ascii_words_to_inlines(text: &str) -> Vec<Inline> {
    words(text.split_ascii_whitespace())
}

fn words<'a>(words: impl Iterator<Item = &'a str>) -> Vec<Inline> {
    let mut out = Vec::new();
    for word in words {
        if !out.is_empty() {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(Text::from(word)));
    }
    out
}
