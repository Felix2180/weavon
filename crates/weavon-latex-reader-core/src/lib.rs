//! Hot LaTeX tokenizer, token stream, and inline parser core compiled at
//! `opt-level = "s"` in `dist` builds.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]
#![allow(
    missing_docs,
    reason = "this crate is an internal split of `weavon-latex-reader`; the public items that `weavon-latex-reader` re-exports have docs"
)]

pub mod inlines;
pub mod parse;
pub mod scope;
pub mod tokens;

/// Options for parsing one bibliography field.
#[derive(Clone, Copy, Debug, Default)]
pub struct FieldOptions {
    /// Keep TeX groups as spans. A span with a lowercase word gets the `nocase` class.
    pub keep_brace_spans: bool,
}
