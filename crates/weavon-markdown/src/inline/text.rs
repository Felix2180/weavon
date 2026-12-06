use super::*;
use weavon_core::options::Abbreviations;

/// Lookup table of ASCII bytes that end a plain `str_run`.
/// Non-ASCII bytes (`>= 0x80`) are always `false`, so scanning raw bytes never
/// stops inside a multi-byte UTF-8 sequence.
pub(super) const SPECIAL_BYTE: [bool; 256] = {
    let mut table = [false; 256];
    let special = b" \t\n\\*_`[]!^~<$&@\"'-.=:";
    let mut i = 0;
    while i < special.len() {
        table[special[i] as usize] = true;
        i += 1;
    }
    table
};

impl Inl<'_, '_> {
    pub(super) fn str_run(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        // A bare URI can start at each letter or digit after another character.
        let uris = self.ext(Extension::AutolinkBareUris);
        let critic = self.ext(Extension::XCriticmarkup);
        let bytes = self.s.bytes();
        let hi = self.s.hi;
        let mut i = self.s.next_pos(start);
        if !uris {
            if critic {
                while i < hi {
                    let b = bytes[i];
                    if SPECIAL_BYTE[usize::from(b)] || b == b'{' {
                        break;
                    }
                    i += 1;
                }
            } else {
                while i < hi && !SPECIAL_BYTE[usize::from(bytes[i])] {
                    i += 1;
                }
            }
        } else {
            let mut prev_alnum = is_alnum(self.s.char_before(i));
            while i < hi {
                let b = bytes[i];
                if b < 0x80 {
                    if SPECIAL_BYTE[usize::from(b)] || (critic && b == b'{') {
                        break;
                    }
                    let cur_alnum = b.is_ascii_alphanumeric();
                    if cur_alnum && !prev_alnum {
                        break;
                    }
                    prev_alnum = cur_alnum;
                    i += 1;
                } else {
                    let Some(c) = self.s.char_at(i) else {
                        break;
                    };
                    let cur_alnum = c.is_alphanumeric();
                    if cur_alnum && !prev_alnum {
                        break;
                    }
                    prev_alnum = cur_alnum;
                    i += c.len_utf8();
                }
            }
        }
        self.i = i;
        let slice = self.s.all.get(start..i).unwrap_or("");
        if let Some(Inline::Str(prev)) = out.last_mut() {
            prev.push_str(slice);
        } else {
            out.push(Inline::Str(Text::new(slice)));
        }
    }

    pub(super) fn whitespace(&mut self, out: &mut Vec<Inline>) {
        let start = self.i;
        let bytes = self.s.bytes();
        let hi = self.s.hi;
        while self.i < hi && matches!(bytes[self.i], b' ' | b'\t') {
            self.i += 1;
        }
        if self.cur_byte() == Some(b'\n') {
            if self.i - start >= 2 && self.text_at(self.i + 1) {
                self.i += 1;
                self.skip_spaces();
                return out.push(Inline::LineBreak);
            }
            return self.newline(out);
        }
        out.push(Inline::Space);
    }

    /// Tells whether text follows at `k`, so that a line break before `k`
    /// is not at the end. A window in brackets or in a native span ends
    /// before its closer, so text always follows it.
    fn text_at(&self, k: usize) -> bool {
        k < self.s.len() || self.window != Window::Text
    }

    fn skip_spaces(&mut self) {
        let bytes = self.s.bytes();
        let hi = self.s.hi;
        while self.i < hi && matches!(bytes[self.i], b' ' | b'\t') {
            self.i += 1;
        }
    }

    pub(super) fn newline(&mut self, out: &mut Vec<Inline>) {
        let before = self.prev();
        self.i += 1;
        self.skip_spaces();
        // A soft break at the end of a bracket is dropped; a native span
        // ends before its closing tag, so it keeps the break.
        if self.i >= self.s.len() && self.window != Window::Element {
            return;
        }
        if self.ext(Extension::HardLineBreaks) {
            return out.push(Inline::LineBreak);
        }
        if self.ext(Extension::IgnoreLineBreaks) {
            return;
        }
        if self.ext(Extension::EastAsianLineBreaks)
            && before.is_some_and(is_east_asian)
            && self.cur().is_some_and(is_east_asian)
        {
            return out.push(Inline::raw_inline(Format::new(NOTHING), Text::default()));
        }
        out.push(Inline::SoftBreak);
    }

    pub(super) fn escapable(&self, c: char) -> bool {
        if self.ext(Extension::AllSymbolsEscapable) {
            !c.is_alphanumeric() && !c.is_whitespace() || c == ' '
        } else {
            "\\`*_{}[]()>#+-.!".contains(c)
                || (self.ext(Extension::AngleBracketsEscapable) && (c == '<' || c == '>'))
        }
    }

    pub(super) fn escape(&mut self, out: &mut Vec<Inline>) {
        let next = self.peek(1);
        if self.ext(Extension::TexMathDoubleBackslash)
            && next == Some('\\')
            && matches!(self.s.byte(self.i + 2), Some(b'(' | b'['))
            && self.backslash_math(2, out)
        {
            return;
        }
        if self.ext(Extension::TexMathSingleBackslash)
            && matches!(next, Some('(' | '['))
            && self.backslash_math(1, out)
        {
            return;
        }
        match next {
            None if self.ext(Extension::EscapedLineBreaks)
                && !(self.p.no_trailing_newline && self.window == Window::Text) =>
            {
                self.i += 1;
                out.push(Inline::LineBreak);
            }
            Some('\n') if self.ext(Extension::EscapedLineBreaks) && self.text_at(self.i + 2) => {
                self.i += 2;
                self.skip_spaces();
                out.push(Inline::LineBreak);
            }
            Some(' ') if self.ext(Extension::AllSymbolsEscapable) => {
                self.i += 2;
                out.push(Inline::Str("\u{a0}".into()));
            }
            Some('.') if self.ext(Extension::Smart) => {
                self.i += 2;
                self.p.has_escaped_period = true;
                let mut t = Text::default();
                t.push(ESCAPED_PERIOD);
                t.push('.');
                out.push(Inline::Str(t));
            }
            Some(c) if self.escapable(c) => {
                self.i += 1 + c.len_utf8();
                let mut t = Text::default();
                t.push(c);
                out.push(Inline::Str(t));
            }
            Some(c) if c.is_alphabetic() && self.ext(Extension::RawTex) => {
                if self.raw_tex(out) {
                    return;
                }
                self.i += 1;
                out.push(Inline::Str("\\".into()));
            }
            _ => {
                self.i += 1;
                out.push(Inline::Str("\\".into()));
            }
        }
    }

    /// Reads raw TeX with `weavon_latex_reader::raw_tex_inline`. An
    /// environment reaches its end; a command reads a bounded text.
    fn raw_tex(&mut self, out: &mut Vec<Inline>) -> bool {
        let start = self.i;
        let (text, raw) = if self.starts_with("\\begin{") {
            let Some(close) = self.find(Find::Char('}'), start + 7) else {
                return false;
            };
            let env = self.slice(start + 7, close);
            let after = self.s.all.get(close + 1..).unwrap_or("");
            let pos = if crate::block::checks_nesting(env, after) {
                self.checked_env_end(env, start)
            } else {
                self.env_end(env, start, close)
            };
            let Some(pos) = pos else {
                return false;
            };
            let text = self.slice(start, pos + env.len() + 6);
            let Some(mut raw) = weavon_latex_reader::raw_tex_inline(text) else {
                return false;
            };
            // The markers before `pos` are in TeX comments, so the
            // environment ends at `pos`.
            if matches!(raw.kind, RawKind::Environment { .. }) {
                raw.len = text.len();
                raw.text = Text::new(text);
            }
            (text, raw)
        } else {
            if self.starts_with("\\end")
                && !self.s.char_at(start + 4).is_some_and(char::is_alphabetic)
            {
                return false;
            }
            // A short text first: most commands end in it. A command that
            // fails there or reaches its end reads the long text, when a
            // closing brace can follow.
            let short_end = self.s.ceil_char_boundary(start + 64);
            let short = self.slice(start, short_end);
            let long_helps = short_end < self.s.hi && self.find(Find::Char('}'), start).is_some();
            match weavon_latex_reader::raw_tex_inline(short) {
                Some(raw) if raw.len < short.len() || !long_helps => (short, raw),
                None if !long_helps => return false,
                _ => {
                    let long_end = self.s.ceil_char_boundary(start + RAW_TEX_WINDOW);
                    let text = self.slice(start, long_end);
                    let Some(raw) = weavon_latex_reader::raw_tex_inline(text) else {
                        return false;
                    };
                    (text, raw)
                }
            }
        };
        if matches!(
            raw.kind,
            RawKind::Environment { math: false } | RawKind::Command(CommandClass::Block)
        ) && self.window != Window::Text
        {
            // The inline text of a link, a span or a note ends at raw TeX
            // that is a block, as at a block tag.
            self.s.hi = self.i;
            self.p.block_tag_cuts += 1;
            return true;
        }
        let content = if raw.kind == RawKind::Definition {
            self.p.define_macros(&raw.text);
            raw.text
        } else {
            let mut expanded = self.p.expand_raw_inline(&raw.text);
            if expanded != raw.text {
                let trimmed = raw.text.trim_end_matches([' ', '\t']);
                if !expanded.ends_with(char::is_whitespace) {
                    expanded.push_str(&raw.text[trimmed.len()..]);
                }
            }
            expanded
        };
        if raw.len > text.len() || !text.is_char_boundary(raw.len) {
            return false;
        }
        self.i = start + raw.len;
        self.word_end = (self.i, false);
        out.push(Inline::raw_inline(Format::new("tex"), content));
        true
    }

    fn backslash_math(&mut self, slashes: usize, out: &mut Vec<Inline>) -> bool {
        let Some(open) = self.s.byte(self.i + slashes) else {
            return false;
        };
        let (close, kind) = if open == b'(' {
            (')', MathType::InlineMath)
        } else {
            (']', MathType::DisplayMath)
        };
        let mut closer = Text::with_capacity(slashes + 1);
        for _ in 0..slashes {
            closer.push('\\');
        }
        closer.push(close);
        let start = self.i + slashes + 1;
        let Some(pos) = self.find_pattern(&closer, start) else {
            return false;
        };
        let body = self.slice(start, pos);
        self.i = pos + closer.len();
        let body = self.p.expand_math(body.trim_matches(SPACE));
        out.push(Inline::Math(kind, body));
        true
    }

    /// Returns the first `\end{env}` after `from`. One pass collects the
    /// positions of each `\end{...}` by environment name.
    /// Returns the position of the first `\end{env}` at or after `from`
    /// that no TeX comment of raw TeX starting at `start` holds.
    fn env_end(&mut self, env: &str, start: usize, from: usize) -> Option<usize> {
        if self.ix.tables.borrow().env_ends.is_none() {
            let ends = self.widened(Self::env_ends);
            self.ix.tables.borrow_mut().env_ends = Some(ends);
        }
        let end = env.len() + 6;
        let tables = self.ix.tables.borrow();
        let list = tables.env_ends.as_ref()?.get(env)?;
        let mut index = list.partition_point(|e| e.at < from);
        // A sign after the start of the raw TeX starts a comment that holds
        // this marker and each later marker on the line.
        if let Some(first) = list.get(index)
            && first.comment.is_some_and(|sign| sign >= start)
        {
            index = first.next_plain;
        }
        list.get(index)
            .map(|e| e.at)
            .filter(|p| p + end <= self.s.hi)
    }

    /// Returns the position of the `\end{env}` that ends the environment
    /// whose `\begin` is at `start`, when its content holds only whole
    /// environments, as `checks_nesting` asks.
    fn checked_env_end(&mut self, env: &str, start: usize) -> Option<usize> {
        let all = self.s.all;
        let end = self
            .ix
            .tables
            .borrow_mut()
            .environments
            .get_or_insert_with(|| crate::block::TexText::new(all))
            .env_end(start, env)?;
        (end <= self.s.hi).then(|| end - env.len() - 6)
    }

    fn env_ends(&mut self) -> FastHashMap<Text, Vec<EnvEnd>> {
        // The comment signs of the text, each with the end of its line.
        let bytes = self.s.bytes();
        crate::step(bytes.len());
        let mut signs: Vec<(usize, usize)> = Vec::new();
        let mut line_signs = 0;
        let mut k = 0;
        while let Some(&b) = bytes.get(k) {
            match b {
                // A backslash escapes the next byte, but not a line end.
                b'\\' if bytes.get(k + 1) != Some(&b'\n') => k += 1,
                b'%' => signs.push((k, usize::MAX)),
                b'\n' => {
                    for sign in signs.get_mut(line_signs..).unwrap_or(&mut []) {
                        sign.1 = k;
                    }
                    line_signs = signs.len();
                }
                _ => {}
            }
            k += 1;
        }
        let mut ends: FastHashMap<Text, Vec<EnvEnd>> = FastHashMap::default();
        let mut k = 0;
        while let Some(pos) = self.find_pattern("\\end{", k) {
            let name_start = pos + 5;
            let close = self.find(Find::Char('}'), name_start);
            // A name that holds the next `\end{` names no environment,
            // so names do not overlap.
            let next = self.find_pattern("\\end{", name_start);
            if let Some(close) = close
                && next.is_none_or(|next| next > close)
            {
                let last = signs.partition_point(|s| s.0 < pos);
                let comment = last
                    .checked_sub(1)
                    .and_then(|i| signs.get(i))
                    .filter(|s| s.1 > pos)
                    .map(|s| s.0);
                ends.entry(self.text(name_start, close))
                    .or_default()
                    .push(EnvEnd {
                        at: pos,
                        comment,
                        next_plain: 0,
                    });
            }
            k = pos + 1;
        }
        for list in ends.values_mut() {
            let mut next = list.len();
            for (i, e) in list.iter_mut().enumerate().rev() {
                e.next_plain = next;
                if e.comment.is_none() {
                    next = i;
                }
            }
        }
        ends
    }

    pub(super) fn dollar_math(&mut self, out: &mut Vec<Inline>) -> bool {
        let Some(span) = self.math_span(self.i) else {
            return false;
        };
        self.i = span.end;
        let body_str = self.slice(span.body.start, span.body.end);
        let inline = if span.display {
            let body = self.p.expand_math(body_str.trim_matches(SPACE));
            Inline::Math(MathType::DisplayMath, body)
        } else {
            let slice = if span.after_comment {
                body_str.trim_end_matches(SPACE)
            } else {
                body_str
            };
            let body = self.p.expand_math(slice);
            Inline::Math(MathType::InlineMath, body)
        };
        out.push(inline);
        true
    }

    /// Finds the math span that starts with the `$` at `at` in the window:
    /// A display span with content, or an inline span with no space after
    /// the opener, no space before the closer (outside a TeX comment), no
    /// digit after it and no blank line in it. The inline parse and the
    /// bracket index use this check, so that they agree. The finds and the
    /// comment ends are cached, so the scans of one text take linear time.
    pub(super) fn math_span(&mut self, at: usize) -> Option<MathSpan> {
        if self.s.byte(at + 1) == Some(b'$') {
            let start = at + 2;
            let k = self.find(Find::DoubleDollar, start)?;
            if start == k {
                return None;
            }
            return Some(MathSpan {
                display: true,
                body: start..k,
                after_comment: false,
                end: k + 2,
            });
        }
        if self.s.char_at(at + 1).is_none_or(char::is_whitespace) {
            return None;
        }
        let start = at + 1;
        // Fast path for single-line inline math without escapes or comments
        // (avoids initializing `TokenIndex` over the paragraph).
        let bytes = self.s.bytes();
        let scan_end = self.s.hi.min(start + 256);
        let mut p = start;
        while p < scan_end {
            match bytes[p] {
                b'$' => {
                    let k = p;
                    let before = self.s.char_before(k);
                    if k == start
                        || before.is_some_and(char::is_whitespace)
                        || self.s.byte(k + 1).is_some_and(|b| b.is_ascii_digit())
                    {
                        return None;
                    }
                    crate::step(k - start + 1);
                    return Some(MathSpan {
                        display: false,
                        body: start..k,
                        after_comment: false,
                        end: k + 1,
                    });
                }
                b'\\' | b'%' | b'\n' | b'{' | b'}' => break,
                _ => p += 1,
            }
        }
        let MathEnd {
            dollar: k,
            after_comment,
        } = self.widened(|inl| inl.inline_math_end(start))?;
        if k >= self.s.hi {
            return None;
        }
        if self.find(Find::BlankLine, start).is_some_and(|b| b < k) {
            return None;
        }
        let before = self.s.char_before(k);
        let prev_is_backslash = before.is_some_and(|ch| {
            k.checked_sub(ch.len_utf8() + 1)
                .and_then(|j| self.s.byte(j))
                == Some(b'\\')
        });
        if k == start
            || (!after_comment && before.is_some_and(char::is_whitespace) && !prev_is_backslash)
            || self.s.byte(k + 1).is_some_and(|b| b.is_ascii_digit())
        {
            return None;
        }
        Some(MathSpan {
            display: false,
            body: start..k,
            after_comment,
            end: k + 1,
        })
    }

    fn inline_math_end(&mut self, mut from: usize) -> Option<MathEnd> {
        let tables = Rc::clone(&self.ix.tables);
        let mut comments = Vec::new();
        let end = loop {
            let Some(at) = self.find_in_buffer(Find::MathBoundary, from) else {
                break None;
            };
            if self.s.byte(at) == Some(b'$') {
                break Some(MathEnd {
                    dollar: at,
                    after_comment: at == from && !comments.is_empty(),
                });
            }
            if self.s.byte(at) == Some(b'{') {
                let Some(end) = self.math_group_end(at) else {
                    break None;
                };
                from = end + 1;
                continue;
            }
            if let Some(&end) = tables.borrow().math_comments.get(&at) {
                break end;
            }
            comments.push(at);
            let Some(newline) = self.find_in_buffer(Find::Char('\n'), at + 1) else {
                break None;
            };
            from = newline + 1;
        };
        tables
            .borrow_mut()
            .math_comments
            .extend(comments.into_iter().map(|at| (at, end)));
        end
    }

    /// Finds the matching brace without rescanning nested groups.
    fn math_group_end(&mut self, start: usize) -> Option<usize> {
        let tables = Rc::clone(&self.ix.tables);
        if let Some(result) = tables.borrow().math_braces.get(&start) {
            return *result;
        }
        let mut opens = vec![start];
        let mut from = start + 1;
        while let Some(at) = self.find_in_buffer(Find::MathBrace, from) {
            from = at + 1;
            match self.s.byte(at) {
                Some(b'{') => opens.push(at),
                Some(b'}') => {
                    if let Some(open) = opens.pop() {
                        tables.borrow_mut().math_braces.insert(open, Some(at));
                    }
                    if opens.is_empty() {
                        return Some(at);
                    }
                }
                Some(b'%') => {
                    let Some(newline) = self.find_in_buffer(Find::Char('\n'), from) else {
                        break;
                    };
                    from = newline + 1;
                }
                _ => {}
            }
        }
        tables
            .borrow_mut()
            .math_braces
            .extend(opens.into_iter().map(|open| (open, None)));
        None
    }

    pub(super) fn entity(&mut self, out: &mut Vec<Inline>) -> bool {
        let limit = self.s.ceil_char_boundary(self.i + 40);
        let window = self.slice(self.i, limit);
        let Some((text, byte_len)) = entity_at(window) else {
            return false;
        };
        self.i += byte_len;
        out.push(Inline::Str(text));
        true
    }

    pub(super) fn emoji(&mut self, out: &mut Vec<Inline>) -> bool {
        let mut k = self.i + 1;
        while self
            .s
            .byte(k)
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
        {
            k += 1;
        }
        if self.s.byte(k) != Some(b':') || k == self.i + 1 {
            return false;
        }
        let name_str = self.slice(self.i + 1, k);
        let Some(symbol) = weavon_core::shared::emoji_from_alias(name_str) else {
            return false;
        };
        let name = Text::new(name_str);
        self.i = k + 1;
        let attr = Attr::new("", vec!["emoji".into()], vec![("data-emoji".into(), name)]);
        out.push(Inline::span(attr, vec![Inline::Str(symbol.into())]));
        true
    }
}

/// Splits raw citation text into `Str`, `Space`, and `SoftBreak` inlines with exact capacity.
pub(super) fn raw_content(raw: &str) -> Vec<Inline> {
    let bytes = raw.as_bytes();
    // Fast count of tokens (words + separators).
    let mut tokens = 0usize;
    let mut i = 0usize;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\n') {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'\n') {
            i += 1;
        }
        tokens += 1;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\n') {
            i += 1;
        }
        if i < bytes.len() {
            tokens += 1;
        }
    }
    let mut out = Vec::with_capacity(tokens);
    let mut i = 0usize;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\n') {
        i += 1;
    }
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'\n') {
            i += 1;
        }
        out.push(Inline::Str(Text::new(&raw[start..i])));
        let mut has_nl = false;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\n') {
            if bytes[i] == b'\n' {
                has_nl = true;
            }
            i += 1;
        }
        if i < bytes.len() {
            out.push(if has_nl {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        }
    }
    out
}

pub(super) fn trim_inlines(mut xs: Vec<Inline>) -> Vec<Inline> {
    while matches!(xs.first(), Some(Inline::Space | Inline::SoftBreak)) {
        xs.remove(0);
    }
    while matches!(xs.last(), Some(Inline::Space | Inline::SoftBreak)) {
        xs.pop();
    }
    xs
}

fn is_east_asian(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

/// Decodes the HTML character reference at the start of `s` and returns its text and byte length.
pub(super) fn entity_at(s: &str) -> Option<(Text, usize)> {
    let rest = s.strip_prefix('&')?;
    let semi = rest.find(';')?;
    let name = rest.get(..semi)?;
    let text = if let Some(num) = name.strip_prefix('#') {
        let (digits, hex) = match num.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, true),
            None => (num, false),
        };
        let mut t = Text::default();
        t.push(weavon_core::shared::numeric_entity(digits, hex)?);
        t
    } else {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let mut key = Text::with_capacity(name.len() + 1);
        key.push_str(name);
        key.push(';');
        Text::new(weavon_core::shared::named_entity(&key)?)
    };
    Some((text, semi + 2))
}

/// Decodes HTML character references in `s`, borrowing when no `&` appears.
pub(crate) fn decode_entities_cow(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('&') {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(decode_entities(s).into_string())
}

/// Decodes the HTML character references in a string.
pub(crate) fn decode_entities(s: &str) -> Text {
    if !s.contains('&') {
        return Text::new(s);
    }
    let mut out = Text::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(rest.get(..pos).unwrap_or(""));
        let tail = rest.get(pos..).unwrap_or("");
        if let Some((text, byte_len)) = entity_at(tail) {
            out.push_str(&text);
            rest = tail.get(byte_len..).unwrap_or("");
        } else {
            out.push('&');
            rest = tail.get(1..).unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

/// Removes backslashes before escaped ASCII punctuation, borrowing when no `\` appears.
pub(crate) fn unescape_cow(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('\\') {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(unescape(s).into_string())
}

/// Removes the backslash before each escaped ASCII punctuation character.
pub(crate) fn unescape(s: &str) -> Text {
    if !s.contains('\\') {
        return Text::new(s);
    }
    let mut out = Text::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// Merges adjacent `Str` inlines and white space, and removes white space at the ends.
pub(crate) fn normalize(xs: Vec<Inline>) -> Vec<Inline> {
    let mut out = join_white_space(xs);
    let lead = out
        .iter()
        .take_while(|x| matches!(x, Inline::Space | Inline::SoftBreak))
        .count();
    out.drain(..lead);
    while matches!(out.last(), Some(Inline::Space | Inline::SoftBreak)) {
        out.pop();
    }
    out
}

/// Merges adjacent `Str` inlines and runs of white space, as `normalize`
/// does, without trimming the ends. The merge works in place.
pub(super) fn join_white_space(mut xs: Vec<Inline>) -> Vec<Inline> {
    join_in_place(&mut xs);
    // The document keeps the list, so it gives back the capacity that the
    // parse and the merge left empty. A shrink in place of a small list can
    // keep its block of memory, so a small list is a copy.
    if xs.capacity() > xs.len() {
        if xs.len() > 512 {
            xs.shrink_to_fit();
        } else {
            let mut exact = Vec::with_capacity(xs.len());
            exact.extend(xs);
            return exact;
        }
    }
    xs
}

/// Merges adjacent `Str` inlines and runs of white space in place.
pub(super) fn join_in_place(xs: &mut Vec<Inline>) {
    // Fast scan: if no empty `Str`, no adjacent `Str`s, and no adjacent
    // whitespace items exist, nothing needs merging.
    let mut needs_work = false;
    let mut prev_kind = 0u8; // 0 = other, 1 = Str, 2 = ws
    for item in xs.iter() {
        match item {
            Inline::Str(s) => {
                if s.is_empty() || prev_kind == 1 {
                    needs_work = true;
                    break;
                }
                prev_kind = 1;
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => {
                if prev_kind == 2 {
                    needs_work = true;
                    break;
                }
                prev_kind = 2;
            }
            _ => prev_kind = 0,
        }
    }
    if !needs_work {
        return;
    }
    // `dedup_by` gives each element with the last element that it keeps.
    xs.dedup_by(|x, last| match (last, x) {
        (Inline::Str(a), Inline::Str(b)) => {
            a.push_str(b);
            true
        }
        (last @ Inline::Space, x @ (Inline::SoftBreak | Inline::LineBreak)) => {
            std::mem::swap(last, x);
            true
        }
        (Inline::Space, Inline::Space)
        | (Inline::SoftBreak | Inline::LineBreak, Inline::Space)
        | (Inline::SoftBreak, Inline::SoftBreak) => true,
        (_, Inline::Str(b)) => b.is_empty(),
        _ => false,
    });
    // Only the first element can be an empty `Str`, because `dedup_by`
    // keeps the first element. A `Str` after it merges into it.
    if matches!(xs.first(), Some(Inline::Str(a)) if a.is_empty()) {
        xs.remove(0);
    }
}

/// Tells whether the text of a raw HTML element is one comment. Only such
/// an element goes away with `--strip-comments` (oracle: the comment in
/// `<pre><!-- c --></pre>` stays).
pub(crate) fn is_one_comment(text: &str) -> bool {
    text.trim_matches(SPACE)
        .strip_prefix("<!--")
        .and_then(|rest| rest.find("-->").map(|end| end + 3 == rest.len()))
        .unwrap_or(false)
}

/// Tells whether a block is a raw HTML element that is one comment.
pub(crate) fn is_comment_block(block: &Block) -> bool {
    matches!(block, Block::RawBlock(b) if b.0.as_str() == "html" && is_one_comment(&b.1))
}

/// Removes each raw HTML element that is one comment from `xs` and from the
/// inline lists in it (`--strip-comments`). The white space around a removed
/// comment joins: a line break takes a soft break and a space, and a soft
/// break takes a space (oracle: `a <!-- c --> b`, `baz<!-- bim -->boop`).
/// The blocks of a note are stripped when the note is read.
pub(crate) fn strip_comments(xs: Vec<Inline>) -> Vec<Inline> {
    let strip = |c: Vec<Inline>| strip_comments(c);
    let strip_text = |c: Vec<Inline>| {
        let had = c.iter().any(
            |x| matches!(x, Inline::RawInline(b) if b.0.as_str() == "html" && is_one_comment(&b.1)),
        );
        let c = strip_comments(c);
        if had { normalize(c) } else { c }
    };
    let mut out: Vec<Inline> = Vec::with_capacity(xs.len());
    let mut removed = false;
    for x in xs {
        crate::step(1);
        out.push(match x {
            Inline::RawInline(b) if b.0.as_str() == "html" && is_one_comment(&b.1) => {
                removed = true;
                continue;
            }
            Inline::Emph(c) => Inline::Emph(strip(c)),
            Inline::Underline(c) => Inline::Underline(strip(c)),
            Inline::Strong(c) => Inline::Strong(strip(c)),
            Inline::Strikeout(c) => Inline::Strikeout(strip(c)),
            Inline::Superscript(c) => Inline::Superscript(strip(c)),
            Inline::Subscript(c) => Inline::Subscript(strip(c)),
            Inline::SmallCaps(c) => Inline::SmallCaps(strip(c)),
            Inline::Quoted(kind, c) => Inline::Quoted(kind, strip(c)),
            // Oracle: link text loses the white space at its ends.
            Inline::Link(b) => {
                let (attr, c, target) = *b;
                Inline::link(attr, strip_text(c), target)
            }
            Inline::Image(b) => {
                let (attr, c, target) = *b;
                Inline::image(attr, strip_text(c), target)
            }
            Inline::Span(b) => {
                let (attr, c) = *b;
                Inline::span(attr, strip(c))
            }
            // Oracle probes: the paragraph of an inline note keeps the white
            // space at its ends (`x^[ <!-- c --> b]`). A referenced note was
            // stripped when it was read, so a second strip keeps it.
            Inline::Note(blocks) => Inline::Note(
                blocks
                    .into_iter()
                    .filter(|b| !is_comment_block(b))
                    .map(|b| match b {
                        Block::Para(c) => Block::Para(strip(c)),
                        Block::Plain(c) => Block::Plain(strip(c)),
                        other => other,
                    })
                    .collect(),
            ),
            Inline::Cite(b) => {
                let (citations, c) = *b;
                Inline::cite(
                    citations
                        .into_iter()
                        .map(|mut citation| {
                            citation.prefix = strip(std::mem::take(&mut citation.prefix));
                            citation.suffix = strip(std::mem::take(&mut citation.suffix));
                            citation
                        })
                        .collect(),
                    strip(c),
                )
            }
            other => other,
        });
    }
    if !removed {
        return out;
    }
    let mut joined: Vec<Inline> = Vec::with_capacity(out.len());
    let rank = |x: &Inline| match x {
        Inline::Space => 1,
        Inline::SoftBreak => 2,
        Inline::LineBreak => 3,
        _ => 0,
    };
    for x in out {
        match (joined.last_mut(), x) {
            (Some(Inline::Str(a)), Inline::Str(b)) => a.push_str(&b),
            (Some(last), x) if rank(last) > 0 && rank(&x) > 0 => {
                if rank(&x) > rank(last) {
                    *last = x;
                }
            }
            (_, x) => joined.push(x),
        }
    }
    joined
}

/// Merges adjacent `Str` inlines and spaces in `xs[mark..]` in place, then
/// moves them out into a new exact-capacity `Vec<Inline>`.
pub(super) fn drain_merged(xs: &mut Vec<Inline>, mark: usize) -> Vec<Inline> {
    if xs.len() == mark + 1
        && let Some(item) = xs.pop()
    {
        return match item {
            Inline::Str(ref s) if s.is_empty() => Vec::new(),
            other => vec![other],
        };
    }
    let mut write = mark;
    let mut read = mark;
    while read < xs.len() {
        if matches!(&xs[read], Inline::Str(b) if b.is_empty()) {
            read += 1;
            continue;
        }
        if write > mark {
            let (head, tail) = xs.split_at_mut(read);
            match (&mut head[write - 1], &tail[0]) {
                (Inline::Str(a), Inline::Str(b)) => {
                    a.push_str(b);
                    read += 1;
                    continue;
                }
                (Inline::Space, Inline::Space) => {
                    read += 1;
                    continue;
                }
                _ => {}
            }
        }
        if write != read {
            xs.swap(write, read);
        }
        write += 1;
        read += 1;
    }
    xs.truncate(write);
    let len = write - mark;
    let mut out = Vec::with_capacity(len);
    if mark == 0 {
        out.append(xs);
    } else {
        out.extend(xs.drain(mark..));
    }
    out
}

/// Merges adjacent `Str` inlines and white space, without trimming the ends.
pub(crate) fn merge(xs: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::with_capacity(xs.len());
    for x in xs {
        match (out.last_mut(), x) {
            (Some(Inline::Str(a)), Inline::Str(b)) => a.push_str(&b),
            (Some(Inline::Space), Inline::Space) => {}
            (_, Inline::Str(b)) if b.is_empty() => {}
            (_, x) => out.push(x),
        }
    }
    out
}

/// The last characters and fast lookup index of the abbreviations, so that
/// most words need no hash lookup and sentence-ending words avoid SipHash.
pub(crate) struct AbbreviationEnds {
    ends: Vec<char>,
    ascii: [bool; 128],
    first_ascii: [bool; 128],
    bloom: [u64; 16],
    max_len: usize,
    fast_set: crate::inline::FastHashSet<Text>,
    /// The empty text is an abbreviation.
    empty: bool,
    /// True when `b'.'` is the sole ending character of all abbreviations.
    only_dot: bool,
}

impl Default for AbbreviationEnds {
    fn default() -> Self {
        AbbreviationEnds {
            ends: Vec::new(),
            ascii: [false; 128],
            first_ascii: [false; 128],
            bloom: [0u64; 16],
            max_len: 0,
            fast_set: crate::inline::FastHashSet::default(),
            empty: false,
            only_dot: false,
        }
    }
}

#[inline]
fn abbrev_bloom_hash(bytes: &[u8]) -> u64 {
    let mut h = (bytes.len() as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    for &b in bytes {
        h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h ^ (h >> 32)
}

impl AbbreviationEnds {
    pub(crate) fn new(abbreviations: &Abbreviations) -> Self {
        let mut result = Self::default();
        for abbreviation in abbreviations.iter() {
            if abbreviation.len() > result.max_len {
                result.max_len = abbreviation.len();
            }
            if let Some(&first) = abbreviation.as_bytes().first()
                && first < 128
            {
                result.first_ascii[usize::from(first)] = true;
            }
            let h = abbrev_bloom_hash(abbreviation.as_bytes());
            let b1 = (h as usize) & 1023;
            let b2 = ((h >> 10) as usize) & 1023;
            result.bloom[b1 >> 6] |= 1u64 << (b1 & 63);
            result.bloom[b2 >> 6] |= 1u64 << (b2 & 63);
            match abbreviation.chars().next_back() {
                Some(c) if c.is_ascii() => result.ascii[c as usize] = true,
                Some(c) => result.ends.push(c),
                None => result.empty = true,
            }
            result.fast_set.insert(Text::new(abbreviation));
        }
        result.ends.sort_unstable();
        result.ends.dedup();
        result.only_dot = !result.empty
            && result.ends.is_empty()
            && result
                .ascii
                .iter()
                .enumerate()
                .all(|(i, &v)| v == (i == usize::from(b'.')));
        result
    }

    #[inline(always)]
    pub(crate) fn is_only_dot(&self) -> bool {
        self.only_dot
    }

    #[inline]
    pub(crate) fn may_end_ascii(&self, b: u8) -> bool {
        if b.is_ascii_alphanumeric() || b == b'.' {
            self.ascii[usize::from(b)]
        } else {
            self.empty
        }
    }

    #[inline]
    pub(crate) fn has_empty(&self) -> bool {
        self.empty
    }

    #[inline]
    pub(crate) fn contains(&self, word: &str) -> bool {
        if word.len() > self.max_len {
            return false;
        }
        let bytes = word.as_bytes();
        if let Some(&first) = bytes.first()
            && first < 128
            && !self.first_ascii[usize::from(first)]
        {
            return false;
        }
        let h = abbrev_bloom_hash(bytes);
        let b1 = (h as usize) & 1023;
        let b2 = ((h >> 10) as usize) & 1023;
        if (self.bloom[b1 >> 6] & (1u64 << (b1 & 63))) == 0
            || (self.bloom[b2 >> 6] & (1u64 << (b2 & 63))) == 0
        {
            return false;
        }
        self.fast_set.contains(word)
    }

    /// Tells whether the last word of `s`, as `join_abbreviations` takes it,
    /// can be an abbreviation. The word is empty when `s` ends with another
    /// character than a letter, a digit or a period.
    #[inline]
    fn may_end(&self, s: &str) -> bool {
        let Some(&last) = s.as_bytes().last() else {
            return self.empty;
        };
        if last < 128 {
            self.may_end_ascii(last)
        } else {
            match s.chars().next_back() {
                Some(c) if c.is_alphanumeric() => self.ends.contains(&c),
                _ => self.empty,
            }
        }
    }
}

/// Joins an abbreviation and the next word with a non-breaking space, also
/// inside the elements that a window parses with its own text. The join
/// works in place.
pub(crate) fn join_abbreviations(
    mut xs: Vec<Inline>,
    _abbreviations: &Abbreviations,
    ends: &AbbreviationEnds,
) -> Vec<Inline> {
    let only_dot = ends.only_dot;
    let len = xs.len();
    let mut read = 0usize;
    let mut first_join: Option<usize> = None;
    while read < len {
        match &mut xs[read] {
            Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::Quoted(_, inner) => {
                *inner = join_abbreviations(std::mem::take(inner), _abbreviations, ends);
            }
            Inline::Str(s) => {
                let maybe = if only_dot {
                    s.as_bytes().last() == Some(&b'.')
                } else {
                    ends.may_end(s)
                };
                if maybe
                    && matches!(xs.get(read + 1), Some(Inline::Space))
                    && !matches!(xs.get(read + 2), Some(Inline::Cite(..) | Inline::Note(_)))
                {
                    let Some(Inline::Str(s)) = xs.get(read) else {
                        unreachable!()
                    };
                    if ends.contains(abbrev_tail(s)) {
                        first_join = Some(read);
                        break;
                    }
                }
            }
            _ => {}
        }
        read += 1;
    }
    let Some(start_join) = first_join else {
        return xs;
    };
    let mut write = start_join;
    read = start_join;
    while read < xs.len() {
        if read > start_join
            && let Some(
                Inline::Emph(inner)
                | Inline::Strong(inner)
                | Inline::Strikeout(inner)
                | Inline::Superscript(inner)
                | Inline::Subscript(inner)
                | Inline::Quoted(_, inner),
            ) = xs.get_mut(read)
        {
            *inner = join_abbreviations(std::mem::take(inner), _abbreviations, ends);
        }
        let joins = if read == start_join {
            true
        } else {
            match xs.get(read) {
                Some(Inline::Str(s))
                    if (if only_dot {
                        s.as_bytes().last() == Some(&b'.')
                    } else {
                        ends.may_end(s)
                    }) && matches!(xs.get(read + 1), Some(Inline::Space))
                        && !matches!(
                            xs.get(read + 2),
                            Some(Inline::Cite(..) | Inline::Note(_))
                        ) =>
                {
                    ends.contains(abbrev_tail(s))
                }
                _ => false,
            }
        };
        let at = read;
        read += 1;
        if joins {
            // The space goes, and the next word joins when it is a `Str`.
            read += 1;
            let next = match xs.get_mut(read) {
                Some(Inline::Str(next)) => {
                    read += 1;
                    std::mem::take(next)
                }
                _ => Text::default(),
            };
            if let Some(Inline::Str(s)) = xs.get_mut(at) {
                s.push('\u{a0}');
                s.push_str(&next);
            }
        }
        if write != at {
            xs.swap(write, at);
        }
        write += 1;
    }
    xs.truncate(write);
    xs
}

#[inline]
fn abbrev_tail(s: &str) -> &str {
    if s.is_ascii() {
        let bytes = s.as_bytes();
        let mut start = bytes.len();
        while start > 0 {
            let b = bytes[start - 1];
            if b.is_ascii_alphanumeric() || b == b'.' {
                start -= 1;
            } else {
                break;
            }
        }
        s.get(start..).unwrap_or(s)
    } else {
        s.rsplit(|c: char| !c.is_alphanumeric() && c != '.')
            .next()
            .unwrap_or(s)
    }
}
