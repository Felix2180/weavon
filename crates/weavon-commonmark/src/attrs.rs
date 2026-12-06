//! Thin wrapper delegating attribute parsing and merging to
//! `weavon-commonmark-cold`.

pub(crate) use weavon_commonmark_cold::attrs::{Pairs, merge};

pub(crate) fn parse_attributes(text: &str, pos: usize) -> Option<(usize, Pairs)> {
    weavon_commonmark_cold::attrs::parse_attributes(text, pos, crate::scan::unescape)
}
