//! Syntax highlighting with the same results as `skylighting` 0.15, the
//! highlighter of Pandoc 3.13.
//!
//! The crate reads KDE syntax definitions, splits code into typed tokens and
//! formats the tokens as HTML or LaTeX with a highlight style.

mod clean;
mod html;
mod latex;
mod regex;
mod registry;
mod style;
mod syntax;
mod token;
mod tokenizer;
mod xml;

/// The text of a zlib stream that the build made from UTF-8 text of `len`
/// bytes. `None` for a stream that does not decompress.
fn inflate(stream: &[u8], len: usize) -> Option<String> {
    use std::io::Read;
    let mut text = String::with_capacity(len);
    flate2::read::ZlibDecoder::new(stream)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

pub use html::{
    FormatOptions, HtmlAttributes, HtmlBlock, HtmlInline, HtmlVersion, format_html_block,
    format_html_inline, html_block, html_inline, style_css,
};
pub use latex::{format_latex_block, format_latex_inline, style_latex_macros};
pub use registry::{
    HighlightedCode, MAX_DEFINITION_BYTES, MAX_DEFINITION_FILES, MAX_TOTAL_DEFINITION_BYTES,
    Registry, utf8_message,
};
pub use style::{Color, MAX_THEME_BYTES, Style, TokenStyle};
pub use syntax::Syntax;
pub use token::{SourceLine, Token, TokenType};
pub use tokenizer::{HighlightError, highlight, highlight_with_deadline};
