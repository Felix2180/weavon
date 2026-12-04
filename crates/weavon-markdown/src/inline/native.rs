//! The inline parse of the native-only syntax: Obsidian embeds and tags,
//! and CriticMarkup. Each method needs its `x_` extension, which the
//! caller checks.

use super::*;
use crate::native::{Embed, critic_span, is_tag_char, is_tag_name, tag_span};

impl Inl<'_, '_> {
    /// Parses an Obsidian embed `![[target#heading|alias]]` at the current
    /// position (`x_embeds`). The text must be on one line and have no other
    /// bracket.
    pub(super) fn embed(&mut self, out: &mut Vec<Inline>) -> bool {
        if !self.starts_with("![[") {
            return false;
        }
        let from = self.i + 3;
        let Some(close) = self.find(Find::Char(']'), from) else {
            return false;
        };
        if self.s.byte(close + 1) != Some(b']') {
            return false;
        }
        let before_close = |k: Option<usize>| k.is_some_and(|k| k < close);
        if before_close(self.find(Find::Char('['), from))
            || before_close(self.find(Find::Char('\n'), from))
        {
            return false;
        }
        let Some(embed) = Embed::parse(self.slice(from, close)) else {
            return false;
        };
        let label = embed.alias.clone().unwrap_or_else(|| embed.target.clone());
        let label = self.sub(&label, true);
        self.i = close + 2;
        out.push(embed.into_inline(label));
        true
    }

    /// Parses an Obsidian tag `#name` at the current position (`x_tags`). A
    /// tag starts the text or follows white space, and it is not in a link.
    pub(super) fn tag(&mut self, out: &mut Vec<Inline>) -> bool {
        if self.in_link || !self.prev().is_none_or(char::is_whitespace) {
            return false;
        }
        let mut end = self.i + 1;
        while let Some(c) = self.s.char_at(end) {
            if !is_tag_char(c) {
                break;
            }
            end += c.len_utf8();
        }
        while end > self.i + 1 && self.s.byte(end - 1) == Some(b'/') {
            end -= 1;
        }
        let name_str = self.slice(self.i + 1, end);
        if !is_tag_name(name_str) {
            return false;
        }
        let name = Text::new(name_str);
        self.i = end;
        out.push(tag_span(name));
        true
    }

    /// Parses a CriticMarkup element at the current position
    /// (`x_criticmarkup`): `{++insertion++}`, `{--deletion--}`,
    /// `{~~old~>new~~}`, `{==highlight==}` or `{>>comment<<}`. An element
    /// with no closer is no element.
    pub(super) fn critic(&mut self, out: &mut Vec<Inline>) -> bool {
        let (Some(b1), Some(b2)) = (self.s.byte(self.i + 1), self.s.byte(self.i + 2)) else {
            return false;
        };
        let (closer, class) = match (b1, b2) {
            (b'+', b'+') => ("++}", "insertion"),
            (b'-', b'-') => ("--}", "deletion"),
            (b'~', b'~') => ("~~}", "deletion"),
            (b'=', b'=') => ("==}", "mark"),
            (b'>', b'>') => ("<<}", "comment"),
            _ => return false,
        };
        let from = self.i + 3;
        let Some(close) = self.find_pattern(closer, from) else {
            return false;
        };
        if closer == "~~}" {
            let Some(arrow) = self.find_pattern("~>", from).filter(|&k| k + 2 <= close) else {
                return false;
            };
            let old = self.sub_window(from..arrow, false, Window::Content);
            let new = self.sub_window(arrow + 2..close, false, Window::Content);
            out.push(critic_span("deletion", old));
            out.push(critic_span("insertion", new));
        } else {
            let content = self.sub_window(from..close, false, Window::Content);
            out.push(critic_span(class, content));
        }
        self.i = close + 3;
        true
    }
}
