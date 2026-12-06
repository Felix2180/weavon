use weavon_ast::{Attr, Format, Inline, MathType, Target};
use weavon_core::shared::emoji_from_alias;

use super::links::{CharClass, classify};
use super::{Kind, Node, Parser, Run, delim_spec, gfm_math_braces, is_word_char, strip_math_ticks};
use crate::scan;
use crate::scan::{
    is_ascii_punct, scan_email_autolink, scan_entity, scan_html_tag, scan_uri_autolink,
};

impl<'a, 'e> Parser<'a, 'e> {
    pub(super) fn node_depth(&self, index: usize) -> usize {
        match self.nodes.get(index) {
            Some(Node {
                kind: Kind::Inline(_, d) | Kind::Many(_, d),
                ..
            }) => *d,
            _ => 0,
        }
    }

    pub(super) fn run(&mut self) {
        while self.pos < self.s.len() {
            crate::steps::add(1);
            self.token_start = self.pos;
            if !self.parse_one() {
                let start = self.pos;
                self.pos += self.char_at(self.pos).map_or(1, char::len_utf8);
                if self.positions.is_none() && !self.config().autolink {
                    self.plain_run();
                } else {
                    let word = self.char_at(start).is_some_and(is_word_char);
                    while self.pos < self.s.len()
                        && !self.is_special(self.pos)
                        && (self.positions.is_none()
                            || word && self.char_at(self.pos).is_some_and(is_word_char))
                    {
                        crate::steps::add(1);
                        self.pos += self.char_at(self.pos).map_or(1, char::len_utf8);
                    }
                }
                let text = self.slice(start, self.pos);
                self.append_text(text);
            }
        }
    }

    /// Moves over plain text and over each run of spaces in it that does
    /// not end the line. `parse_one` makes such a run text of the same
    /// node, so one slice holds them all. Without `autolink` each special
    /// character is ASCII, so the byte scan stops at a character boundary.
    fn plain_run(&mut self) {
        let s = self.s;
        let len = s.len();
        let special = &self.config().special;
        let mut pos = self.pos;
        loop {
            while pos < len && !special[usize::from(s[pos])] {
                crate::steps::add(1);
                pos += 1;
            }
            if pos >= len {
                self.pos = pos;
                return;
            }
            match s[pos] {
                b' ' => {
                    let sp_start = pos;
                    while pos < len && s[pos] == b' ' {
                        pos += 1;
                    }
                    if pos < len && s[pos] == b'\n' {
                        self.pos = sp_start;
                        return;
                    }
                    crate::steps::add((pos - sp_start) as u64);
                }
                b'.' if !(pos + 2 < len && s[pos + 1] == b'.' && s[pos + 2] == b'.') => {
                    crate::steps::add(1);
                    pos += 1;
                }
                b'-' if !(pos + 1 < len && s[pos + 1] == b'-') => {
                    crate::steps::add(1);
                    pos += 1;
                }
                _ => {
                    self.pos = pos;
                    return;
                }
            }
        }
    }

    fn is_special(&self, pos: usize) -> bool {
        let c = self.config();
        if c.special.get(usize::from(self.byte(pos))) == Some(&true) {
            return true;
        }
        c.autolink && {
            let here = self.char_at(pos);
            matches!(here, Some('.' | '-' | '+'))
                || (here.is_some_and(is_word_char)
                    && !self.char_before(pos).is_some_and(is_word_char))
        }
    }

    /// Tries the parser for the character at the position. Returns `false` when
    /// the character is plain text.
    fn parse_one(&mut self) -> bool {
        let b = self.peek();
        match b {
            b'\n' => {
                self.parse_newline();
                true
            }
            b' ' | b'\t' if b == b' ' || self.positions.is_some() => {
                let start = self.pos;
                while self.peek() == b' ' || self.positions.is_some() && self.peek() == b'\t' {
                    self.pos += 1;
                }
                if self.peek() == b'\n' {
                    let hard = self.pos - start >= 2;
                    self.pos += 1;
                    self.append_inline(if hard || self.config().hard_line_breaks {
                        Inline::LineBreak
                    } else {
                        Inline::SoftBreak
                    });
                } else {
                    self.append_text(self.slice(start, self.pos));
                }
                true
            }
            b'\\' => {
                self.parse_backslash();
                true
            }
            b'`' => {
                self.parse_backticks();
                true
            }
            b'[' => self.parse_open_bracket(),
            b']' => {
                self.close_bracket();
                true
            }
            b'!' => {
                let wiki = self.config().wiki_after || self.config().wiki_before;
                if self.byte(self.pos + 1) == b'['
                    && !(wiki && self.byte(self.pos + 2) == b'[')
                    && !(self.config().footnotes && self.note_label_at(self.pos + 1).is_some())
                {
                    self.pos += 2;
                    let node = self.append(Kind::Bracket("!["));
                    self.push_bracket(node, true, self.pos);
                } else {
                    self.pos += 1;
                    self.append_text("!");
                }
                true
            }
            b'<' => {
                self.parse_lt();
                true
            }
            b'&' => {
                match scan_entity(self.s, self.pos) {
                    Some((end, text)) => {
                        self.pos = end;
                        // An entity is one token for attributes.
                        self.append(Kind::Token(text));
                    }
                    None => {
                        self.pos += 1;
                        self.append_text("&");
                    }
                }
                true
            }
            b'_' if self.config().autolink && self.parse_bare_autolink() => true,
            b'*' | b'_' | b'~' | b'^' | b'\'' | b'"' => self.parse_delims(b),
            b'.' if self.config().smart => {
                if self.s.get(self.pos..self.pos + 3) == Some(b"...") {
                    self.pos += 3;
                    self.append_text("\u{2026}");
                    true
                } else {
                    false
                }
            }
            b'-' if self.config().smart => self.parse_dashes(),
            b'$' => self.parse_math(),
            b':' if self.config().emoji => self.parse_emoji() || self.parse_bare_autolink(),
            b'{' if self.config().attributes => {
                let Some((end, pairs)) = crate::attrs::parse_attributes(self.text, self.pos) else {
                    return false;
                };
                self.pos = end;
                self.split_last_token();
                if self.tail.is_some() {
                    self.append(Kind::Attrs(pairs));
                }
                true
            }
            _ if self.config().autolink => self.parse_bare_autolink(),
            _ => false,
        }
    }

    fn parse_newline(&mut self) {
        self.pos += 1;
        let hard = self.config().hard_line_breaks;
        self.append_inline(if hard {
            Inline::LineBreak
        } else {
            Inline::SoftBreak
        });
    }

    fn parse_backslash(&mut self) {
        let next = self.byte(self.pos + 1);
        if next == b'\n' {
            self.pos += 2;
            self.append_inline(Inline::LineBreak);
        } else if is_ascii_punct(next) {
            self.pos += 2;
            let mut s = weavon_ast::Text::default();
            s.push(next as char);
            self.append_inline(Inline::Str(s));
        } else {
            self.pos += 1;
            self.append_text("\\");
        }
    }

    fn backtick_closer(&mut self, len: usize, after: usize) -> Option<usize> {
        if self.backtick_runs.is_none() {
            // The runs as (length, start), sorted: the runs of one length are
            // next to each other, in source order.
            let mut runs: Vec<(usize, usize)> = Vec::new();
            let mut p = 0;
            while p < self.s.len() {
                crate::steps::add(1);
                if self.byte(p) == b'`' {
                    let start = p;
                    while self.byte(p) == b'`' {
                        p += 1;
                    }
                    let escaped = start > 0 && self.byte(start - 1) == b'\\';
                    let _ = escaped;
                    runs.push((p - start, start));
                } else {
                    p += 1;
                }
            }
            runs.sort_unstable();
            self.backtick_runs = Some(runs);
        }
        let runs = self.backtick_runs.as_ref()?;
        let index = runs.partition_point(|&run| run < (len, after));
        runs.get(index)
            .filter(|&&(run_len, _)| run_len == len)
            .map(|&(_, start)| start)
    }

    fn parse_backticks(&mut self) {
        let start = self.pos;
        while self.peek() == b'`' {
            self.pos += 1;
        }
        let len = self.pos - start;
        match self.backtick_closer(len, self.pos) {
            Some(close) => {
                let raw = self.slice(self.pos, close);
                self.pos = close + len;
                if self.config().raw_attribute
                    && let Some((end, format)) = self.scan_raw_attribute(self.pos)
                {
                    self.pos = end;
                    let raw = self.config().raw_text(&format, raw);
                    self.append_inline(Inline::raw_inline(Format::new(format), raw));
                    return;
                }
                let code = normalize_code(raw);
                self.append_inline(Inline::code(Attr::default(), code));
            }
            None => {
                let ticks = self.slice(start, self.pos).to_owned();
                self.append(Kind::Token(ticks));
            }
        }
    }

    fn scan_raw_attribute(&self, pos: usize) -> Option<(usize, weavon_ast::Text)> {
        if self.byte(pos) != b'{' {
            return None;
        }
        let mut p = pos + 1;
        while scan::is_space_or_tab(self.byte(p)) || self.byte(p) == b'\n' {
            p += 1;
        }
        if self.byte(p) != b'=' {
            return None;
        }
        p += 1;
        let start = p;
        while self.char_at(p).is_some_and(is_word_char) {
            p += self.char_at(p).map_or(1, char::len_utf8);
        }
        if p == start {
            return None;
        }
        let format = weavon_ast::Text::new(self.slice(start, p));
        while scan::is_space_or_tab(self.byte(p)) || self.byte(p) == b'\n' {
            p += 1;
        }
        (self.byte(p) == b'}').then_some((p + 1, format))
    }

    fn parse_lt(&mut self) {
        let start = self.pos;
        if let Some(end) = scan_uri_autolink(self.s, start + 1) {
            let url = self.slice(start + 1, end);
            let text = crate::builder::text(url);
            let target = Target::new(url, "");
            self.pos = end + 1;
            self.append_inline(Inline::link(Attr::default(), text, target));
            return;
        }
        if let Some(end) = scan_email_autolink(self.s, start + 1) {
            let email = self.slice(start + 1, end);
            let text = crate::builder::text(email);
            let mut url = weavon_ast::Text::new("mailto:");
            url.push_str(email);
            self.pos = end + 1;
            self.append_inline(Inline::link(Attr::default(), text, Target::new(url, "")));
            return;
        }
        if let Some(end) = scan_html_tag(self.s, start, &mut self.memo) {
            let raw = self.config().raw_text("html", self.slice(start, end));
            self.pos = end;
            self.append_inline(Inline::raw_inline(Format::new("html"), raw));
            return;
        }
        self.pos += 1;
        self.append_text("<");
    }

    fn parse_delims(&mut self, ch: u8) -> bool {
        let Some(spec) = delim_spec(self.config(), ch) else {
            return false;
        };
        let start = self.pos;
        while self.peek() == ch {
            self.pos += 1;
        }
        let count = self.pos - start;
        let before = classify(self.char_before(start));
        let after = classify(self.char_at(self.pos));
        let preceded_ws = before == CharClass::Space;
        let followed_ws = after == CharClass::Space;
        let preceded_punct = !spec.ignore_punct && before == CharClass::Symbol;
        let followed_punct = !spec.ignore_punct && !followed_ws && after != CharClass::Word;
        let left = !followed_ws && (!followed_punct || preceded_ws || preceded_punct);
        let right = !preceded_ws && (!preceded_punct || followed_ws || followed_punct);
        let can_open = left
            && (spec.intraword || !right || preceded_punct)
            && !(ch == b'\'' && self.bracket_end == Some(start));
        let can_close = right && (spec.intraword || !left || followed_punct);
        self.has_delims = true;
        self.append(Kind::Delim(Run {
            ch,
            count,
            orig: count,
            can_open,
            can_close,
            spec,
        }));
        true
    }

    fn parse_dashes(&mut self) -> bool {
        let start = self.pos;
        while self.peek() == b'-' {
            self.pos += 1;
        }
        let n = self.pos - start;
        if n < 2 {
            self.pos = start;
            return false;
        }
        let (em, en) = if n.is_multiple_of(3) {
            (n / 3, 0)
        } else if n.is_multiple_of(2) {
            (0, n / 2)
        } else if n % 3 == 2 {
            ((n - 2) / 3, 1)
        } else {
            ((n - 4) / 3, 2)
        };
        let mut text = "\u{2014}".repeat(em);
        text.push_str(&"\u{2013}".repeat(en));
        self.append_owned_text(text);
        true
    }

    fn parse_math(&mut self) -> bool {
        if !self.config().math_dollars {
            return false;
        }
        let display = self.byte(self.pos + 1) == b'$';
        let mut p = self.pos + if display { 2 } else { 1 };
        if !display && classify(self.char_at(p)) == CharClass::Space {
            return false;
        }
        let content_start = p;
        let mut depth = 0usize;
        let mut steps = 0usize;
        let content_end;
        loop {
            steps += 1;
            if steps > 1000 && depth > 1000 {
                return false;
            }
            match self.s.get(p) {
                None => return false,
                Some(b'$') if depth == 0 => {
                    if display {
                        if self.byte(p + 1) == b'$' {
                            content_end = p;
                            p += 2;
                            break;
                        }
                        p += 1;
                    } else {
                        content_end = p;
                        p += 1;
                        break;
                    }
                }
                Some(b'\\') => p += 1 + self.char_at(p + 1).map_or(0, char::len_utf8),
                Some(b'%') => {
                    while let Some(&b) = self.s.get(p) {
                        p += 1;
                        if b == b'\n' {
                            break;
                        }
                    }
                }
                Some(b'{') => {
                    depth += 1;
                    if depth > 1000 {
                        return false;
                    }
                    p += 1;
                }
                Some(b'}') => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                    p += 1;
                }
                Some(_) => p += 1,
            }
        }
        let content = self.slice(content_start, content_end);
        if display {
            self.pos = p;
            self.append_inline(Inline::Math(
                MathType::DisplayMath,
                weavon_ast::Text::new(content),
            ));
            return true;
        }
        if content.is_empty()
            || content.ends_with([' ', '\t', '\n', '\r'])
            || self.char_at(p).is_some_and(|c| c.is_ascii_digit())
        {
            return false;
        }
        self.pos = p;
        let content = if self.config().math_gfm {
            let cleaned = gfm_math_braces(&strip_math_ticks(content.to_owned()));
            weavon_ast::Text::new(&cleaned)
        } else {
            weavon_ast::Text::new(content)
        };
        self.append_inline(Inline::Math(MathType::InlineMath, content));
        true
    }

    fn parse_emoji(&mut self) -> bool {
        let start = self.pos + 1;
        let mut p = start;
        while let Some(c) = self.char_at(p) {
            crate::steps::add(1);
            if is_word_char(c) || matches!(c, '_' | '+' | '-') {
                p += c.len_utf8();
            } else {
                break;
            }
        }
        if p == start || self.byte(p) != b':' {
            return false;
        }
        let alias = self.slice(start, p);
        let Some(emoji) = emoji_from_alias(alias) else {
            return false;
        };
        self.pos = p + 1;
        self.append_inline(Inline::span(
            Attr::new(
                "",
                vec!["emoji".into()],
                vec![("data-emoji".into(), alias.into())],
            ),
            crate::builder::text(emoji),
        ));
        true
    }
}

/// Normalizes the content of a code span: line endings become spaces, and one
/// space is removed from each end when both ends have one.
fn normalize_code(raw: &str) -> weavon_ast::Text {
    if !raw.contains(['\n', '\r']) {
        let trimmed = if raw.len() >= 2
            && raw.starts_with(' ')
            && raw.ends_with(' ')
            && !raw.bytes().all(|b| b == b' ')
        {
            raw.get(1..raw.len() - 1).unwrap_or("")
        } else {
            raw
        };
        return weavon_ast::Text::new(trimmed);
    }
    let mut text = weavon_ast::Text::default();
    for c in raw.chars() {
        text.push(if c == '\n' || c == '\r' { ' ' } else { c });
    }
    if text.len() >= 2
        && text.starts_with(' ')
        && text.ends_with(' ')
        && !text.bytes().all(|b| b == b' ')
    {
        weavon_ast::Text::new(text.get(1..text.len() - 1).unwrap_or(""))
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_ticks() {
        assert_eq!(strip_math_ticks("``".into()), "``");
        assert_eq!(strip_math_ticks("``a`b``".into()), "a`b");
        assert_eq!(strip_math_ticks("` `".into()), " ");
        assert_eq!(strip_math_ticks("`a".into()), "`a");
    }

    #[test]
    fn code_normalization() {
        assert_eq!(normalize_code(" a "), "a");
        assert_eq!(normalize_code("  "), "  ");
        assert_eq!(normalize_code("a\nb"), "a b");
        assert_eq!(normalize_code(" a"), " a");
    }
}
