//! Hot syntax highlighting tokenizer and fast regex engine compiled at
//! `opt-level = "s"` for `weavon-highlight`.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

#[doc(hidden)]
pub mod regex;
#[doc(hidden)]
pub mod syntax;
pub mod token;
#[doc(hidden)]
pub mod tokenizer;

pub use syntax::Syntax;
pub use token::{SourceLine, Token, TokenType};
pub use tokenizer::{HighlightError, RegexHooks, SliceSessionCore, SyntaxLookup};
