//! Markdown restrictions on Beamer overlays in raw TeX commands.

use std::borrow::Cow;
use weavon_ast::{Text, ucd};
use weavon_latex_reader::RawTex;

fn valid_overlay(body: &str) -> bool {
    if matches!(
        body,
        "beamer" | "handout" | "trans" | "article" | "second" | "presentation"
    ) {
        return true;
    }
    let mut has_nonletter = false;
    for c in body.chars() {
        if !ucd::is_letter(c) {
            if !ucd::is_number(c) && !matches!(c, ' ' | '\t' | '+' | '-' | ',' | ':' | '@' | '|') {
                return false;
            }
            has_nonletter = true;
        }
    }
    has_nonletter
}

/// The TeX scanner accepts any single-line angle group. Hide invalid openers
/// from the scanner. Each replacement keeps the original byte offsets.
fn overlay_input(text: &str) -> Cow<'_, str> {
    let mut input = Cow::Borrowed(text);
    for (open, _) in text.match_indices('<') {
        let rest = &text[open + 1..];
        if let Some(close) = rest.find(['<', '>', '\r', '\n'])
            && (rest.as_bytes()[close] == b'<'
                || (rest.as_bytes()[close] == b'>' && !valid_overlay(&rest[..close])))
        {
            input.to_mut().replace_range(open..open + 1, "!");
        }
    }
    input
}

fn parse_command(text: &str) -> Option<RawTex> {
    let input = overlay_input(text);
    let mut raw = weavon_latex_reader::raw_tex_inline(&input)?;
    if matches!(input, Cow::Owned(_)) {
        raw.text = Text::new(text.get(..raw.len)?);
    }
    Some(raw)
}

fn prefix(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub(super) fn inline_command(text: &str) -> Option<RawTex> {
    if !text.strip_prefix('\\')?.starts_with(char::is_alphabetic) {
        return None;
    }
    let short = prefix(text, 64);
    crate::step(short.len());
    let raw = parse_command(short);
    if short.len() == text.len() {
        return raw;
    }
    // A short window can end inside an overlay, even when the scanner
    // accepts the command before it. Look for its closer in the full window.
    let partial_overlay = short
        .rsplit_once('<')
        .is_some_and(|(_, tail)| !tail.contains(['>', '\r', '\n']));
    if !partial_overlay && raw.as_ref().is_some_and(|r| r.len < short.len()) {
        return raw;
    }
    let window = prefix(text, crate::inline::RAW_TEX_WINDOW);
    crate::step(window.len());
    if window.contains('}') || (partial_overlay && window[short.len()..].contains('>')) {
        parse_command(window)
    } else {
        raw
    }
}

pub(super) fn block_commands(text: &str) -> Option<(usize, usize)> {
    let input = overlay_input(text);
    let (end, raw) = weavon_latex_reader::raw_tex_block(&input)?;
    Some((end, raw.len()))
}
