use super::*;

/// The plain-text fast loop of `inlines_into_loop`. It holds the parser fields
/// that the loop reads, borrowed apart from the parser, and the loop state.
pub(super) struct FastRun<'r> {
    pub(super) tokens: &'r [Tok],
    pub(super) input: &'r str,
    pub(super) input_is_ascii: bool,
    pub(super) code_text: bool,
    pub(super) fast_symbols: bool,
    pub(super) macro_mask: u128,
    pub(super) env_non_empty: bool,
    pub(super) fast_unknown: bool,
    pub(super) native_features: bool,
    pub(super) can_inline_cmd: bool,
    pub(super) can_fast_label: bool,
    pub(super) below_max_depth: bool,
    pub(super) is_bracket: bool,
    pub(super) is_quote: bool,
    pub(super) trim_leading: bool,
    pub(super) lc: (usize, u32, usize),
    pub(super) lc_dirty: bool,
    pub(super) line_offsets: &'r std::cell::OnceCell<Vec<usize>>,
    pub(super) last_line_idx: &'r std::cell::Cell<usize>,
    pub(super) source_name: &'r Text,
    pub(super) pool: &'r TextPool,
    pub(super) context: &'r mut Context,
    pub(super) records_info: bool,
    pub(super) pos: usize,
    pub(super) extra_bumps: usize,
    /// The kind of the last inline of `out`: 0 none, 1 a non-empty `Str`,
    /// 2 `Space`, 3 `SoftBreak`, 4 `LineBreak`, 5 any other.
    pub(super) last_kind: u8,
}

impl FastRun<'_> {
    /// Reads tokens into `out` until a token needs the general path.
    #[inline(always)]
    pub(super) fn run(&mut self, out: &mut Inlines) {
        let tokens = self.tokens;
        while let Some(&tok) = tokens.get(self.pos) {
            if overlay_may_follow(tokens, self.pos) {
                break;
            }
            let pos = self.pos;
            match tok.tag() {
                KindTag::Word if self.fast_symbols && tok.span.is_source() && !tok.frozen => {
                    if !self.word_token(tok, out) {
                        break;
                    }
                }
                KindTag::Open
                    if self.fast_symbols
                        && self.below_max_depth
                        && tok.span.len() == 1
                        && tokens.get(pos + 1).is_some_and(|next| {
                            next.tag() == KindTag::Close && next.span.len() == 1
                        }) =>
                {
                    self.pos += 2;
                }
                KindTag::Open
                    if self.fast_symbols
                        && self.below_max_depth
                        && tok.span.len() == 1
                        && tokens.get(pos + 1).is_some_and(|mid| {
                            mid.tag() == KindTag::Other
                                && mid.span.is_source()
                                && is_plain_other_payload(
                                    mid.raw_payload(),
                                    tokens,
                                    pos + 1,
                                    false,
                                    false,
                                    self.code_text,
                                )
                        })
                        && tokens.get(pos + 2).is_some_and(|close| {
                            close.tag() == KindTag::Close && close.span.len() == 1
                        }) =>
                {
                    self.one_char_group(out);
                }
                KindTag::Space => self.space_token(out),
                KindTag::Newline => self.newline_token(out),
                KindTag::Comment => {
                    self.pos += 1;
                }
                KindTag::Tilde => {
                    self.pos += 1;
                    push_text(out, self.last_kind, NBSP);
                    self.last_kind = 1;
                }
                KindTag::Symbol
                    if self.fast_symbols
                        && tok.raw_payload() == u32::from(b'/')
                        && (self.macro_mask & (1u128 << b'/')) == 0 =>
                {
                    self.pos += 1;
                }
                KindTag::Symbol
                    if self.fast_symbols
                        && matches!(
                            tok.raw_payload(),
                            0x25 | 0x26 | 0x24 | 0x23 | 0x5F | 0x7B | 0x7D
                        )
                        && (self.macro_mask & (1u128 << tok.raw_payload())) == 0 =>
                {
                    self.symbol_char(tok, out, 1);
                }
                KindTag::Symbol
                    if self.fast_symbols
                        && matches!(tok.raw_payload(), 0x5E | 0x7E | 0x27 | 0x60)
                        && (self.macro_mask & (1u128 << tok.raw_payload())) == 0
                        && tokens.get(pos + 1).is_some_and(|next| {
                            next.tag() == KindTag::Open && next.span.len() == 1
                        })
                        && tokens.get(pos + 2).is_some_and(|close| {
                            close.tag() == KindTag::Close && close.span.len() == 1
                        }) =>
                {
                    self.symbol_char(tok, out, 3);
                }
                KindTag::TextRun if tok.span.is_source() => self.text_run_token(tok, out),
                KindTag::Letters if tok.span.is_source() => self.letters_token(tok, out),
                KindTag::Other
                    if tok.span.is_source()
                        && is_plain_other_payload(
                            tok.raw_payload(),
                            tokens,
                            pos,
                            self.is_bracket,
                            self.is_quote,
                            self.code_text,
                        ) =>
                {
                    self.other_token(tok, out);
                }
                _ => break,
            }
        }
    }

    /// Skips an unknown control word with its arguments, or writes a simple
    /// inline command. Returns `false` when the word needs the general path.
    #[inline(always)]
    fn word_token(&mut self, tok: Tok, out: &mut Inlines) -> bool {
        let tokens = self.tokens;
        let pos = self.pos;
        let word_start = tok.span.byte_start();
        let word_len = tok.span.len();
        let source = &self.input[word_start..word_start + word_len];
        let src_bytes = source.as_bytes();
        if src_bytes.len() >= 2 && src_bytes[0] == b'\\' {
            let w = &src_bytes[1..];
            let b0 = w[0];
            let cannot_expand = (self.macro_mask & (1u128 << b0.min(127))) == 0
                && !(self.env_non_empty && matches!(b0, b'b' | b'e'))
                && (w.len() < 5 || !is_builtin_expandable_prefix(b0, w[1]));
            if cannot_expand
                && self.fast_unknown
                && !known_words::is_maybe_known_word_for(w, self.native_features)
            {
                return self.skip_unknown_command(word_start, word_len, b0);
            }
            if cannot_expand
                && self.can_inline_cmd
                && tokens
                    .get(pos + 1)
                    .is_some_and(|t| t.tag() == KindTag::Open && t.span.len() == 1)
                && let Some((next_pos, added_bumps, new_last)) = try_fast_inline_cmd(
                    w,
                    tokens,
                    self.input,
                    pos + 2,
                    self.code_text,
                    self.can_fast_label,
                    out,
                )
            {
                self.last_kind = new_last;
                self.extra_bumps += added_bumps;
                self.pos = next_pos;
                return true;
            }
        }
        false
    }

    /// Skips an unknown control word, its star, its options and its groups,
    /// and reports them as skipped content. Returns `false` when the command
    /// needs the general path.
    #[inline(always)]
    fn skip_unknown_command(&mut self, word_start: usize, word_len: usize, b0: u8) -> bool {
        let tokens = self.tokens;
        let pos = self.pos;
        // Super-common fast path: `\cmd{}` (e.g. `\textbar{}`) with no further args.
        if let Some(&t1) = tokens.get(pos + 1)
            && t1.tag() == KindTag::Open
            && t1.span.is_source()
            && t1.span.byte_start() == word_start + word_len
            && let Some(&t2) = tokens.get(pos + 2)
            && t2.tag() == KindTag::Close
            && t2.span.is_source()
            && let Some(&next) = tokens.get(pos + 3)
            && next.span.is_source()
            && next.tag() != KindTag::Open
            && !(next.tag() == KindTag::Other && next.raw_payload() == u32::from(b'['))
        {
            let suffix_end = t2.span.byte_start() + t2.span.len();
            self.report_skipped(word_start, suffix_end, next.span.byte_start());
            self.pos += 3;
            return true;
        }
        let mut scan = pos + 1;
        let mut suffix_extra = 0usize;
        if b0.is_ascii_alphabetic() || b0 == b'@' || b0 >= 0x80 {
            while tokens.get(scan).is_some_and(|t| t.tag() == KindTag::Space) {
                scan += 1;
            }
        }
        if tokens
            .get(scan)
            .is_some_and(|t| t.tag() == KindTag::Other && t.raw_payload() == u32::from(b'*'))
        {
            scan += 1;
        }
        let mut closed_ok = true;
        while let Some(&t) = tokens.get(scan) {
            if t.tag() == KindTag::Other && t.raw_payload() == u32::from(b'[') {
                scan += 1;
                let mut nesting = 0usize;
                while let Some(&inner) = tokens.get(scan) {
                    scan += 1;
                    match inner.tag() {
                        KindTag::Open => nesting += 1,
                        KindTag::Close => {
                            nesting = nesting.saturating_sub(1);
                        }
                        KindTag::Other
                            if inner.raw_payload() == u32::from(b']') && nesting == 0 =>
                        {
                            break;
                        }
                        KindTag::TextRun => {
                            suffix_extra += inner.raw_payload() as usize * 2 - 2;
                        }
                        _ => {}
                    }
                }
            } else {
                break;
            }
        }
        if raw_fast::may_start_raw_dimension(tokens, scan, self.input, self.pool) {
            return false;
        }
        while let Some(&t) = tokens.get(scan) {
            if t.tag() == KindTag::Open {
                scan += 1;
                let mut nesting = 0usize;
                let mut closed = false;
                while let Some(&inner) = tokens.get(scan) {
                    scan += 1;
                    match inner.tag() {
                        KindTag::Open => nesting += 1,
                        KindTag::Close if nesting == 0 => {
                            closed = true;
                            break;
                        }
                        KindTag::Close => nesting -= 1,
                        KindTag::TextRun => {
                            suffix_extra += inner.raw_payload() as usize * 2 - 2;
                        }
                        _ => {}
                    }
                }
                if !closed {
                    closed_ok = false;
                    break;
                }
            } else {
                break;
            }
        }
        if closed_ok
            && let Some(&next) = tokens.get(scan)
            && next.span.is_source()
        {
            let suffix_end = if scan == pos + 1 {
                word_start + word_len
            } else {
                let first_suffix = tokens[pos + 1];
                let last_suffix = tokens[scan - 1];
                if first_suffix.span.is_source()
                    && last_suffix.span.is_source()
                    && first_suffix.span.byte_start() == word_start + word_len
                {
                    last_suffix.span.byte_start() + last_suffix.span.len()
                } else {
                    return false;
                }
            };
            self.report_skipped(word_start, suffix_end, next.span.byte_start());
            self.extra_bumps += suffix_extra;
            self.pos = scan;
            return true;
        }
        false
    }

    /// Reports the source from `word_start` to `suffix_end` as skipped content
    /// at the position of the token that starts at `next_start`.
    #[inline(always)]
    fn report_skipped(&mut self, word_start: usize, suffix_end: usize, next_start: usize) {
        if self.records_info {
            let raw = Text::new(&self.input[word_start..suffix_end]);
            let (line, column) = stream::advance_line_cursor(
                self.input,
                self.input_is_ascii,
                &mut self.lc,
                self.line_offsets,
                self.last_line_idx,
                next_start,
            );
            self.lc_dirty = true;
            self.context.report(LogMessage::SkippedContent(
                raw,
                SourcePos::new(self.source_name.clone(), line, column),
            ));
        }
    }

    /// Writes a group of one plain character, `{x}`, as a span.
    #[inline(always)]
    fn one_char_group(&mut self, out: &mut Inlines) {
        let mid = self.tokens[self.pos + 1];
        let mid_start = mid.span.byte_start();
        let s = &self.input[mid_start..mid_start + mid.span.len()];
        out.0.push(Inline::span(
            Attr::default(),
            vec![Inline::Str(Text::new(s))],
        ));
        self.last_kind = 5;
        self.pos += 3;
    }

    #[inline(always)]
    fn space_token(&mut self, out: &mut Inlines) {
        self.pos += 1;
        if self.last_kind == 0 && self.trim_leading {
            return;
        }
        if self.last_kind != 2 && self.last_kind != 3 && self.last_kind != 4 {
            out.0.push(Inline::Space);
            self.last_kind = 2;
        }
    }

    #[inline(always)]
    fn newline_token(&mut self, out: &mut Inlines) {
        self.pos += 1;
        if self.last_kind == 0 && self.trim_leading {
            return;
        }
        if self.last_kind == 2 {
            if let Some(last) = out.0.last_mut() {
                *last = Inline::SoftBreak;
            }
            self.last_kind = 3;
        } else if self.last_kind != 3 && self.last_kind != 4 {
            out.0.push(Inline::SoftBreak);
            self.last_kind = 3;
        }
    }

    /// Writes the character of an escaped symbol token, which takes `len` tokens.
    #[inline(always)]
    fn symbol_char(&mut self, tok: Tok, out: &mut Inlines, len: usize) {
        self.pos += len;
        let ch = tok.raw_payload() as u8 as char;
        if self.last_kind == 1 {
            if let Some(Inline::Str(last)) = out.0.last_mut() {
                last.push(ch);
            }
        } else {
            let mut text = Text::default();
            text.push(ch);
            out.0.push(Inline::Str(text));
            self.last_kind = 1;
        }
    }

    /// Writes the words of a `TextRun` token with a `Space` between them.
    #[inline(always)]
    fn text_run_token(&mut self, tok: Tok, out: &mut Inlines) {
        let start_byte = tok.span.byte_start();
        let end_byte = start_byte + tok.span.len();
        let run = &self.input[start_byte..end_byte];
        let words = tok.raw_payload() as usize;
        self.extra_bumps += words * 2 - 2;
        out.0.reserve(words * 2);
        let run_bytes = run.as_bytes();
        let mut w_start = 0usize;
        let mut first_word = true;
        for (idx, &b) in run_bytes.iter().enumerate() {
            if b == b' ' {
                let word = &run[w_start..idx];
                if first_word {
                    first_word = false;
                    push_text(out, self.last_kind, word);
                } else {
                    out.0.push(Inline::Space);
                    out.0.push(Inline::Str(Text::new(word)));
                }
                w_start = idx + 1;
            }
        }
        let tail = &run[w_start..];
        if first_word {
            push_text(out, self.last_kind, tail);
        } else {
            out.0.push(Inline::Space);
            out.0.push(Inline::Str(Text::new(tail)));
        }
        self.last_kind = 1;
        self.pos += 1;
    }

    /// Writes a `Letters` token, with the `Space` after it or with the plain
    /// text tokens that follow it.
    #[inline(always)]
    fn letters_token(&mut self, tok: Tok, out: &mut Inlines) {
        let start_byte = tok.span.byte_start();
        let tok_end = start_byte + tok.span.len();
        if self
            .tokens
            .get(self.pos + 1)
            .is_some_and(|n| n.tag() == KindTag::Space)
        {
            push_text(out, self.last_kind, &self.input[start_byte..tok_end]);
            out.0.push(Inline::Space);
            self.last_kind = 2;
            self.pos += 2;
            return;
        }
        self.coalesced_text(out, start_byte, tok_end);
    }

    /// Writes a plain `Other` token, with the plain text tokens that follow it.
    #[inline(always)]
    fn other_token(&mut self, tok: Tok, out: &mut Inlines) {
        let start_byte = tok.span.byte_start();
        let tok_end = start_byte + tok.span.len();
        if self
            .tokens
            .get(self.pos + 1)
            .is_none_or(|n| !matches!(n.tag(), KindTag::Letters | KindTag::Other))
        {
            push_text(out, self.last_kind, &self.input[start_byte..tok_end]);
            self.last_kind = 1;
            self.pos += 1;
            return;
        }
        self.coalesced_text(out, start_byte, tok_end);
    }

    /// Writes the source from `start_byte` to the end of the plain text tokens
    /// after the token that ends at `tok_end`.
    #[inline(always)]
    fn coalesced_text(&mut self, out: &mut Inlines, start_byte: usize, tok_end: usize) {
        let (next_pos, end_byte) = coalesce_plain_text(
            self.tokens,
            self.pos + 1,
            tok_end,
            self.is_bracket,
            self.is_quote,
            self.code_text,
        );
        self.pos = next_pos;
        push_text(out, self.last_kind, &self.input[start_byte..end_byte]);
        self.last_kind = 1;
    }
}

/// Appends `text` to the `Str` that ends `out` when `last_kind` is 1, or else
/// pushes a new `Str`.
#[inline(always)]
fn push_text(out: &mut Inlines, last_kind: u8, text: &str) {
    if last_kind == 1 {
        if let Some(Inline::Str(last)) = out.0.last_mut() {
            last.push_str(text);
        }
    } else {
        out.0.push(Inline::Str(Text::new(text)));
    }
}
