//! Small builders and views of inlines and blocks that two or more crates need.

use weavon_ast::{Block, Inline, Text};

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

/// Returns the name of the constructor of a block, for example `Para`.
pub fn block_kind_name(block: &Block) -> &'static str {
    match block {
        Block::Plain(_) => "Plain",
        Block::Para(_) => "Para",
        Block::LineBlock(_) => "LineBlock",
        Block::CodeBlock(_) => "CodeBlock",
        Block::RawBlock(_) => "RawBlock",
        Block::BlockQuote(_) => "BlockQuote",
        Block::OrderedList(_) => "OrderedList",
        Block::BulletList(_) => "BulletList",
        Block::DefinitionList(_) => "DefinitionList",
        Block::Header(_) => "Header",
        Block::HorizontalRule => "HorizontalRule",
        Block::Table(_) => "Table",
        Block::Figure(_) => "Figure",
        Block::Div(_) => "Div",
    }
}
