//! The inline parse of the native-only syntax: Obsidian embeds and tags,
//! and CriticMarkup. Each method needs its `x_` extension, which the
//! caller checks.

use super::*;
use crate::native::{Embed, critic_span, is_tag_char, is_tag_name, tag_span};

impl Inl<'_> {
    /// Parses an Obsidian embed `![[target#heading|alias]]` at the current
    /// position (`x_embeds`). The text must be on one line and have no other
    /// bracket.
    pub(super) fn embed(&mut self) -> Option<Vec<Inline>> {
        if !self.starts_with("![[") {
            return None;
        }
        let from = self.i + 3;
        let close = self.find(Find::Char(']'), from)?;
        if self.s.get(close + 1) != Some(&']') {
            return None;
        }
        let before_close = |k: Option<usize>| k.is_some_and(|k| k < close);
        if before_close(self.find(Find::Char('['), from))
            || before_close(self.find(Find::Char('\n'), from))
        {
            return None;
        }
        let embed = Embed::parse(&self.text(from, close))?;
        let label = embed.alias.clone().unwrap_or_else(|| embed.target.clone());
        let label = self.sub(&label, true);
        self.i = close + 2;
        Some(vec![embed.into_inline(label)])
    }

    /// Parses an Obsidian tag `#name` at the current position (`x_tags`). A
    /// tag starts the text or follows white space, and it is not in a link.
    pub(super) fn tag(&mut self) -> Option<Vec<Inline>> {
        if self.in_link || !self.prev().is_none_or(char::is_whitespace) {
            return None;
        }
        let mut end = self.i + 1;
        while self.s.get(end).copied().is_some_and(is_tag_char) {
            end += 1;
        }
        while end > self.i + 1 && self.s.get(end - 1) == Some(&'/') {
            end -= 1;
        }
        let name = self.text(self.i + 1, end);
        if !is_tag_name(&name) {
            return None;
        }
        self.i = end;
        Some(vec![tag_span(name)])
    }

    /// Parses a CriticMarkup element at the current position
    /// (`x_criticmarkup`): `{++insertion++}`, `{--deletion--}`,
    /// `{~~old~>new~~}`, `{==highlight==}` or `{>>comment<<}`. An element
    /// with no closer is no element.
    pub(super) fn critic(&mut self) -> Option<Vec<Inline>> {
        let (closer, class) = match (self.peek(1)?, self.peek(2)?) {
            ('+', '+') => ("++}", "insertion"),
            ('-', '-') => ("--}", "deletion"),
            ('~', '~') => ("~~}", "deletion"),
            ('=', '=') => ("==}", "mark"),
            ('>', '>') => ("<<}", "comment"),
            _ => return None,
        };
        let from = self.i + 3;
        let close = self.find_pattern(closer, from)?;
        let out = if closer == "~~}" {
            let arrow = self.find_pattern("~>", from).filter(|&k| k + 2 <= close)?;
            let old = self.sub_window(from..arrow, false, Window::Content);
            let new = self.sub_window(arrow + 2..close, false, Window::Content);
            vec![critic_span("deletion", old), critic_span("insertion", new)]
        } else {
            let content = self.sub_window(from..close, false, Window::Content);
            vec![critic_span(class, content)]
        };
        self.i = close + 3;
        Some(out)
    }
}
