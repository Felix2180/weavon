use super::*;

impl<'a, 'c> Parser<'a, 'c> {
    pub(super) fn inlines(&mut self, until: Until) -> R<Inlines> {
        let mut out = self.take_inlines();
        let previous = self.restricted_inlines;
        self.restricted_inlines |= matches!(until, Until::Argument | Until::Bracket);
        let result = self.inlines_into(&mut out, until);
        self.restricted_inlines = previous;
        if let Err(err) = result {
            self.recycle_inlines(out);
            return Err(err);
        }
        Ok(out)
    }

    /// The inlines up to `until`. On an error, `out` holds the inlines before it.
    pub(super) fn inlines_into(&mut self, out: &mut Inlines, until: Until) -> R<()> {
        self.inlines_into_inner(out, until, false)
    }

    /// Like `inlines_into`, dropping leading spaces/newlines while `out` is empty
    /// because the caller immediately trims the resulting list.
    pub(super) fn inlines_into_trimmed(&mut self, out: &mut Inlines, until: Until) -> R<()> {
        self.inlines_into_inner(out, until, true)
    }

    fn inlines_into_inner(&mut self, out: &mut Inlines, until: Until, trim_leading: bool) -> R<()> {
        let mut rounds = Rounds::default();
        let is_bracket = until == Until::Bracket;
        let is_quote = matches!(until, Until::Quote(_));
        loop {
            // Tight inner fast loop for contiguous plain-text & whitespace source tokens:
            // skips `peek_kind`, `expand`, `round`, and per-token field reloads.
            if !self.finished
                && self.pending.is_empty()
                && self.skips.is_empty()
                && self.recorders.is_empty()
            {
                let tokens = &self.tokens;
                let input = self.input;
                let input_is_ascii = self.input_is_ascii;
                let code_text = self.code_text > 0;
                let fast_symbols = self.spans.is_none() && self.field.is_none();
                let macro_mask = if self.extensions.contains(Extension::LatexMacros) {
                    self.macros.active_first_byte_mask()
                } else {
                    0
                };
                let env_non_empty = !self.environments.is_empty();
                let fast_unknown = fast_symbols
                    && !self.extensions.contains(Extension::RawTex)
                    && self.copies == 0
                    && self.depth < self.max_depth
                    && self.flags.is_empty();
                let mut lc = self.line_cursor.get();
                let mut lc_dirty = false;
                let line_offsets = &self.line_offsets;
                let last_line_idx = &self.last_line_idx;
                let source_name = &self.source_name;
                let context = &mut *self.context;
                let mut pos = self.position;
                let mut extra_bumps = 0usize;
                let mut last_kind: u8 = match out.0.last() {
                    None => 0,
                    Some(Inline::Str(s)) if !s.is_empty() => 1,
                    Some(Inline::Space) => 2,
                    Some(Inline::SoftBreak) => 3,
                    Some(Inline::LineBreak) => 4,
                    Some(_) => 5,
                };
                while let Some(&tok) = tokens.get(pos) {
                    match tok.tag() {
                        KindTag::Word if fast_unknown && tok.span.is_source() && !tok.frozen => {
                            let word_start = tok.span.byte_start();
                            let word_len = tok.span.len();
                            let source = &input[word_start..word_start + word_len];
                            let src_bytes = source.as_bytes();
                            if src_bytes.len() >= 2 && src_bytes[0] == b'\\' {
                                let w = &src_bytes[1..];
                                let b0 = w[0];
                                let cannot_expand = (macro_mask & (1u128 << b0.min(127))) == 0
                                    && !(env_non_empty && matches!(b0, b'b' | b'e'))
                                    && (w.len() < 5
                                        || !expansion::is_builtin_expandable_prefix(b0, w[1]));
                                if cannot_expand && !inline_commands::is_maybe_known_word(w) {
                                    let mut scan = pos + 1;
                                    let mut suffix_extra = 0usize;
                                    if b0.is_ascii_alphabetic() || b0 == b'@' {
                                        while tokens
                                            .get(scan)
                                            .is_some_and(|t| t.tag() == KindTag::Space)
                                        {
                                            scan += 1;
                                        }
                                    }
                                    if tokens.get(scan).is_some_and(|t| {
                                        t.tag() == KindTag::Other
                                            && t.raw_payload() == u32::from(b'*')
                                    }) {
                                        scan += 1;
                                    }
                                    let mut closed_ok = true;
                                    while let Some(&t) = tokens.get(scan) {
                                        match t.tag() {
                                            KindTag::Open => {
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
                                                            suffix_extra +=
                                                                inner.raw_payload() as usize * 2
                                                                    - 2;
                                                        }
                                                        _ => {}
                                                    }
                                                }
                                                if !closed {
                                                    closed_ok = false;
                                                    break;
                                                }
                                            }
                                            KindTag::Other
                                                if t.raw_payload() == u32::from(b'[') =>
                                            {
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
                                                            if inner.raw_payload()
                                                                == u32::from(b']')
                                                                && nesting == 0 =>
                                                        {
                                                            break;
                                                        }
                                                        KindTag::TextRun => {
                                                            suffix_extra +=
                                                                inner.raw_payload() as usize * 2
                                                                    - 2;
                                                        }
                                                        _ => {}
                                                    }
                                                }
                                            }
                                            _ => break,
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
                                                && first_suffix.span.byte_start()
                                                    == word_start + word_len
                                            {
                                                last_suffix.span.byte_start()
                                                    + last_suffix.span.len()
                                            } else {
                                                break;
                                            }
                                        };
                                        let raw = Text::new(&input[word_start..suffix_end]);
                                        let (line, column) = stream::advance_line_cursor(
                                            input,
                                            input_is_ascii,
                                            &mut lc,
                                            line_offsets,
                                            last_line_idx,
                                            next.span.byte_start(),
                                        );
                                        lc_dirty = true;
                                        context.report(LogMessage::SkippedContent(
                                            raw,
                                            SourcePos::new(source_name.clone(), line, column),
                                        ));
                                        extra_bumps += suffix_extra;
                                        pos = scan;
                                        continue;
                                    }
                                }
                            }
                            break;
                        }
                        KindTag::Space => {
                            pos += 1;
                            if last_kind == 0 && trim_leading {
                                continue;
                            }
                            if last_kind != 2 && last_kind != 3 && last_kind != 4 {
                                out.0.push(Inline::Space);
                                last_kind = 2;
                            }
                        }
                        KindTag::Newline => {
                            pos += 1;
                            if last_kind == 0 && trim_leading {
                                continue;
                            }
                            if last_kind == 2 {
                                if let Some(last) = out.0.last_mut() {
                                    *last = Inline::SoftBreak;
                                }
                                last_kind = 3;
                            } else if last_kind != 3 && last_kind != 4 {
                                out.0.push(Inline::SoftBreak);
                                last_kind = 3;
                            }
                        }
                        KindTag::Comment => {
                            pos += 1;
                        }
                        KindTag::Tilde => {
                            pos += 1;
                            if last_kind == 1 {
                                if let Some(Inline::Str(last)) = out.0.last_mut() {
                                    last.push_str(NBSP);
                                }
                            } else {
                                out.0.push(Inline::Str(Text::new(NBSP)));
                                last_kind = 1;
                            }
                        }
                        KindTag::Symbol
                            if fast_symbols
                                && tok.raw_payload() == u32::from(b'/')
                                && (macro_mask & (1u128 << b'/')) == 0 =>
                        {
                            pos += 1;
                        }
                        KindTag::Symbol
                            if fast_symbols
                                && matches!(
                                    tok.raw_payload(),
                                    0x25 | 0x26 | 0x24 | 0x23 | 0x5F | 0x7B | 0x7D
                                )
                                && (macro_mask & (1u128 << tok.raw_payload())) == 0 =>
                        {
                            pos += 1;
                            let ch = tok.raw_payload() as u8 as char;
                            if last_kind == 1 {
                                if let Some(Inline::Str(last)) = out.0.last_mut() {
                                    last.push(ch);
                                }
                            } else {
                                let mut text = Text::default();
                                text.push(ch);
                                out.0.push(Inline::Str(text));
                                last_kind = 1;
                            }
                        }
                        KindTag::TextRun if tok.span.is_source() => {
                            let start_byte = tok.span.byte_start();
                            let end_byte = start_byte + tok.span.len();
                            let run = &input[start_byte..end_byte];
                            let words = tok.raw_payload() as usize;
                            extra_bumps += words * 2 - 2;
                            out.0.reserve(words * 2);
                            let mut iter = run.split(' ');
                            if let Some(first) = iter.next() {
                                if last_kind == 1 {
                                    if let Some(Inline::Str(last)) = out.0.last_mut() {
                                        last.push_str(first);
                                    }
                                } else {
                                    out.0.push(Inline::Str(Text::new(first)));
                                }
                                for word in iter {
                                    out.0.push(Inline::Space);
                                    out.0.push(Inline::Str(Text::new(word)));
                                }
                                last_kind = 1;
                            }
                            pos += 1;
                        }
                        KindTag::Letters if tok.span.is_source() => {
                            let start_byte = tok.span.byte_start();
                            let tok_end = start_byte + tok.span.len();
                            if tokens
                                .get(pos + 1)
                                .is_some_and(|n| n.tag() == KindTag::Space)
                            {
                                let slice = &input[start_byte..tok_end];
                                if last_kind == 1 {
                                    if let Some(Inline::Str(last)) = out.0.last_mut() {
                                        last.push_str(slice);
                                    }
                                } else {
                                    out.0.push(Inline::Str(Text::new(slice)));
                                }
                                out.0.push(Inline::Space);
                                last_kind = 2;
                                pos += 2;
                                continue;
                            }
                            let (next_pos, end_byte) = coalesce_plain_text(
                                tokens,
                                pos + 1,
                                tok_end,
                                is_bracket,
                                is_quote,
                                code_text,
                            );
                            pos = next_pos;
                            let slice = &input[start_byte..end_byte];
                            if last_kind == 1 {
                                if let Some(Inline::Str(last)) = out.0.last_mut() {
                                    last.push_str(slice);
                                }
                            } else {
                                out.0.push(Inline::Str(Text::new(slice)));
                                last_kind = 1;
                            }
                        }
                        KindTag::Other
                            if tok.span.is_source()
                                && is_plain_other_payload(
                                    tok.raw_payload(),
                                    tokens,
                                    pos,
                                    is_bracket,
                                    is_quote,
                                    code_text,
                                ) =>
                        {
                            let start_byte = tok.span.byte_start();
                            let (next_pos, end_byte) = coalesce_plain_text(
                                tokens,
                                pos + 1,
                                start_byte + tok.span.len(),
                                is_bracket,
                                is_quote,
                                code_text,
                            );
                            pos = next_pos;
                            let slice = &input[start_byte..end_byte];
                            if last_kind == 1 {
                                if let Some(Inline::Str(last)) = out.0.last_mut() {
                                    last.push_str(slice);
                                }
                            } else {
                                out.0.push(Inline::Str(Text::new(slice)));
                                last_kind = 1;
                            }
                        }
                        _ => break,
                    }
                }
                if lc_dirty {
                    self.line_cursor.set(lc);
                }
                if pos > self.position {
                    self.bumps += (pos - self.position) + extra_bumps;
                    self.position = pos;
                    self.expansion_call = None;
                }
                if fast_symbols
                    && let Some(&tok) = self.tokens.get(pos)
                    && tok.tag() == KindTag::Word
                    && tok.span.is_source()
                    && !tok.frozen
                {
                    let start_byte = tok.span.byte_start();
                    let source = &self.input[start_byte..start_byte + tok.span.len()];
                    if self.word_bytes_cannot_expand(source.as_bytes()) {
                        self.round(&mut rounds)?;
                        let name = source.strip_prefix('\\').unwrap_or(source);
                        if matches!(until, Until::Paragraph | Until::Quote(_))
                            && self.starts_block(name)
                        {
                            break;
                        }
                        self.inline_word(tok, source, name, out, until)?;
                        continue;
                    }
                }
            }
            let Some(kind) = self.peek_kind()? else {
                break;
            };
            self.round(&mut rounds)?;
            match (until, kind) {
                (
                    Until::Close | Until::Argument | Until::Quote(_) | Until::Bracket,
                    Kind::Close,
                ) => {
                    break;
                }
                (Until::Bracket, Kind::Other(']')) => break,
                (Until::Paragraph, Kind::Close) if self.depth == self.top_depth => {
                    return Err(self.unexpected());
                }
                (Until::Paragraph, Kind::Close) => break,
                (Until::Quote(QuoteType::DoubleQuote), Kind::Other('\''))
                    if self.next_is_other_after('\'') =>
                {
                    break;
                }
                (Until::Quote(QuoteType::SingleQuote), Kind::Other('\''))
                    if !self.next_is_other_after('\'') =>
                {
                    break;
                }
                (Until::Paragraph | Until::Quote(_), Kind::Par) => break,
                (Until::Argument | Until::Bracket, Kind::Par) => {
                    if let Some(tok) = self.bump() {
                        let text = self.tok_text(&tok);
                        if text == "\\par" {
                            self.skip_word_spaces();
                            return Err(self.unexpected_word());
                        }
                        if text.bytes().filter(|&byte| byte == b'\n').count() > 1 {
                            let (line, _) = self.tok_position(&tok);
                            self.stop_at(line + 2, 1, "unexpected ()")?;
                        }
                    }
                    continue;
                }
                (Until::Paragraph | Until::Quote(_), Kind::Open) if self.group_holds_block() => {
                    break;
                }
                (_, Kind::Word) if self.spans.is_none() && self.field.is_none() => {
                    if let Some(&tok) = self.peek_raw() {
                        let source = self.tok_text_cow(&tok);
                        let name = source.strip_prefix('\\').unwrap_or(&source);
                        if matches!(until, Until::Paragraph | Until::Quote(_))
                            && self.starts_block(name)
                        {
                            break;
                        }
                        self.inline_word(tok, &source, name, out, until)?;
                        continue;
                    }
                }
                (Until::Paragraph | Until::Quote(_), Kind::Word)
                    if self
                        .peek_raw()
                        .and_then(|tok| self.tok_word(tok))
                        .is_some_and(|name| self.starts_block(name)) =>
                {
                    break;
                }
                _ => {}
            }
            self.inline(out, until)?;
        }
        Ok(())
    }

    pub(super) fn next_is_other_after(&self, c: char) -> bool {
        self.ahead()
            .nth(1)
            .is_some_and(|tok| tok.kind() == Kind::Other(c))
    }

    fn starts_block(&self, name: &str) -> bool {
        match name {
            "begin" => self
                .environment_name_ahead_cow()
                .is_none_or(|environment| !is_inline_environment(&environment)),
            "end" => true,
            "textcolor" | "colorbox" => self.color_holds_block(),
            "write" => self.write_stream(),
            _ => is_latex_block_only(name),
        }
    }

    pub(super) fn write_stream(&self) -> bool {
        self.ahead()
            .nth(1)
            .is_some_and(|tok| self.tok_text(tok) == "18")
            && self
                .ahead()
                .nth(2)
                .is_some_and(|tok| tok.kind() == Kind::Open)
    }

    pub(super) fn inline(&mut self, out: &mut Inlines, until: Until) -> R<()> {
        let Some(start) = self.source_start() else {
            return self.inline_untracked(out, until);
        };
        let before = out.0.len();
        self.inline_untracked(out, until)?;
        if out.0.len() == before + 1
            && let Some(inline) = out.0.last()
            && !matches!(inline, Inline::Str(_) | Inline::Space | Inline::SoftBreak)
        {
            let kind = weavon_core::NodeKind::of_inline(inline);
            self.record_span(kind, start);
        }
        Ok(())
    }

    #[inline]
    fn inline_word(
        &mut self,
        tok: Tok,
        source: &str,
        name: &str,
        out: &mut Inlines,
        until: Until,
    ) -> R<()> {
        if matches!(until, Until::Argument | Until::Bracket) && is_latex_block_only(name) {
            return Err(self.block_in_argument());
        }
        self.check_argument(name, 1)?;
        if !self.finished
            && self.pending.is_empty()
            && self.skips.is_empty()
            && self.recorders.is_empty()
            && self.spans.is_none()
        {
            self.last_origin = None;
            self.position += 1;
            self.expansion_call = None;
            self.bumps += 1;
        } else {
            self.bump();
        }
        if name == "end" {
            return Err(self.error_at(&tok, "unexpected \\end"));
        }
        if name == "begin"
            && matches!(until, Until::Close | Until::Argument | Until::Bracket)
            && self
                .environment_name_ahead_of_argument()
                .is_none_or(|environment| !is_inline_environment(&environment))
        {
            return Err(self.error_at(&tok, "unexpected \\begin"));
        }
        if self.is_active_definition(name) {
            let origin = self.tok_origin(&tok);
            self.definition(name, origin)?;
        } else {
            let depth = u32::from(tok.depth);
            self.nested(|parser| parser.command(name, source, depth, out, until))?;
        }
        Ok(())
    }

    fn inline_untracked(&mut self, out: &mut Inlines, until: Until) -> R<()> {
        if self.field.is_some()
            && let Some(name) = self.field_definition_name()
        {
            self.start_record();
            let result = self.consume_field_definition(&name);
            let raw = self.stop_record();
            result?;
            out.push(Inline::raw_inline(Format::new("latex"), raw));
            return Ok(());
        }
        if let Some(&tok) = self.peek_raw()
            && tok.kind() == Kind::Word
        {
            let source = self.tok_text_cow(&tok);
            let name = source.strip_prefix('\\').unwrap_or(&source);
            return self.inline_word(tok, &source, name, out, until);
        }
        let Some(tok) = self.bump() else {
            return Ok(());
        };
        match tok.kind() {
            Kind::Letters => out.push_str(self.tok_text(&tok)),
            Kind::Space => out.push(Inline::Space),
            Kind::Newline | Kind::Par => out.push(Inline::SoftBreak),
            Kind::Comment | Kind::Close => {}
            Kind::Tilde => out.push_str(NBSP),
            Kind::Open => {
                let mut inner_buf = if self.whole_group_after(0) {
                    self.group(Self::argument_inlines_buf)?
                } else {
                    self.group(|parser| {
                        parser.inlines(if until == Until::Argument {
                            Until::Argument
                        } else {
                            Until::Close
                        })
                    })?
                };
                if let Err(err) = self.close_group() {
                    self.recycle_inlines(inner_buf);
                    return Err(err);
                }
                if !inner_buf.0.is_empty() {
                    match self.field {
                        Some(FieldOptions {
                            keep_brace_spans: false,
                        }) => {
                            out.append_from(&mut inner_buf);
                            self.recycle_inlines(inner_buf);
                        }
                        Some(FieldOptions {
                            keep_brace_spans: true,
                        }) => {
                            let mut attr = Attr::default();
                            if inner_buf.0.iter().any(|inline| matches!(inline, Inline::Str(text)
                                if text.split([' ', '-']).any(|word| word.starts_with(char::is_lowercase))))
                            {
                                attr.classes.push("nocase".into());
                            }
                            let inner = self.finish_inlines(inner_buf);
                            out.push(Inline::span(attr, inner));
                        }
                        None => {
                            let inner = self.finish_inlines(inner_buf);
                            out.push(Inline::span(Attr::default(), inner));
                        }
                    }
                } else {
                    self.recycle_inlines(inner_buf);
                    if self.tok_text(&tok).starts_with("\\begingroup") {
                        self.star();
                        self.raw_inline_suffix(false)?;
                    }
                }
            }
            Kind::Dollar => self.dollar_math(out)?,
            Kind::Tab => out.push_char('&'),
            Kind::Param(_) if self.field.is_some() && tok.span.len() > 1 => {
                return Err(self.error_at(&tok, "unexpected macro parameter"));
            }
            Kind::Param(_) => {
                if self.field.is_none() {
                    let (line, column) = self.tok_position(&tok);
                    self.context.report(LogMessage::ParsingUnescaped(
                        "#".into(),
                        SourcePos::new(self.source_name.as_str(), line, column),
                    ));
                }
                out.push_char('#');
            }
            Kind::Sup => out.push_char('^'),
            Kind::Sub => out.push_char('_'),
            Kind::Other(c) => self.punctuation(c, out, until)?,
            Kind::Symbol('!' | ':' | ';') => {
                let source = self.tok_text_cow(&tok);
                self.unknown_inline(&source, out)?;
            }
            Kind::Symbol(c) => self.symbol(c, out)?,
            Kind::Verb { .. } => {
                let body = Text::new(self.verb_body(&tok));
                out.push(Inline::code(Attr::default(), body));
            }
            Kind::InlineCode(idx) => {
                let (language, text) = self.pool.inline_code(self.input, idx);
                out.push(Inline::code(
                    Attr::new("", language.map(Text::new).into_iter().collect(), vec![]),
                    Text::new(text),
                ));
            }
            Kind::Verbatim => {
                let body = Text::new(self.tok_text(&tok));
                out.push(Inline::code(Attr::default(), body));
            }
            Kind::Word => {}
        }
        Ok(())
    }

    fn block_in_argument(&mut self) -> Stop {
        self.bump();
        self.skip_word_spaces();
        if self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open) {
            let mut depth = self.depth;
            for tok in self.scan() {
                match tok.kind() {
                    Kind::Open => {
                        depth += 1;
                        if depth > self.max_depth {
                            return Stop::TooDeep;
                        }
                    }
                    Kind::Close => {
                        depth -= 1;
                        if depth == self.depth {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        self.unexpected_word()
    }

    #[inline]
    fn punctuation(&mut self, c: char, out: &mut Inlines, until: Until) -> R<()> {
        if self.code_text > 0 {
            out.push_char(c);
            return Ok(());
        }
        let next_is = |parser: &Self, wanted: char| {
            parser
                .peek_raw()
                .is_some_and(|tok| tok.kind() == Kind::Other(wanted))
        };
        match c {
            '-' if next_is(self, '-') => {
                self.bump();
                if next_is(self, '-') {
                    self.bump();
                    out.push_str("\u{2014}");
                } else {
                    out.push_str("\u{2013}");
                }
            }
            '`' if self.extensions.contains(Extension::Smart) => {
                let kind = if next_is(self, '`') {
                    self.bump();
                    QuoteType::DoubleQuote
                } else {
                    QuoteType::SingleQuote
                };
                let mut inner = self.nested(|parser| parser.inlines(Until::Quote(kind)))?;
                if next_is(self, '\'') {
                    self.bump();
                    if kind == QuoteType::DoubleQuote {
                        self.bump();
                    }
                    let exact = self.finish_inlines(inner);
                    out.push(Inline::Quoted(kind, exact));
                } else {
                    out.push_str(if kind == QuoteType::DoubleQuote {
                        "\u{201c}"
                    } else {
                        "\u{2018}"
                    });
                    out.append_from(&mut inner);
                    self.recycle_inlines(inner);
                }
            }
            '\'' if next_is(self, '\'') && !matches!(until, Until::Quote(_)) => {
                self.bump();
                out.push_str("\u{201d}");
            }
            '\'' => out.push_str("\u{2019}"),
            c => out.push_char(c),
        }
        Ok(())
    }

    fn symbol(&mut self, c: char, out: &mut Inlines) -> R<()> {
        match c {
            '%' | '&' | '$' | '#' | '_' | '{' | '}' => out.push_char(c),
            ',' => out.push_str("\u{2006}"),
            '-' => out.push_str("\u{ad}"),
            ' ' | '\n' | '\t' => {
                out.push_str(NBSP);
                while self
                    .peek_raw()
                    .is_some_and(|tok| matches!(tok.kind(), Kind::Space | Kind::Newline))
                {
                    self.bump();
                }
            }
            '\\' => {
                self.skip_spaces();
                if self.peek_raw().is_some_and(|tok| {
                    tok.kind() == Kind::Par
                        && self.tok_text(tok).bytes().filter(|&b| b == b'\n').count() > 1
                }) {
                    self.bump();
                    self.skip_spaces();
                } else {
                    self.bracket_tokens();
                }
                out.push(Inline::LineBreak);
            }
            '(' => {
                let text = self.math_until(|kind| kind == Kind::Symbol(')'))?;
                out.push(Inline::Math(MathType::InlineMath, text));
            }
            '[' => {
                let text = self.math_until(|kind| kind == Kind::Symbol(']'))?;
                out.push(Inline::Math(MathType::DisplayMath, text));
            }
            '^' | '~'
                if self.code_text > 0
                    && self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Close) =>
            {
                out.push_char(c);
            }
            '\'' | '`' | '^' | '"' | '~' | '=' | '.' => self.accent(c, out)?,
            _ => {}
        }
        Ok(())
    }

    fn dollar_math(&mut self, out: &mut Inlines) -> R<()> {
        if self
            .peek_raw()
            .is_some_and(|tok| tok.kind() == Kind::Dollar)
        {
            if self.field.is_none()
                && self.macros.is_empty()
                && !self.scan().skip(1).any(|tok| tok.kind() == Kind::Dollar)
            {
                self.bump();
                out.push(Inline::Math(MathType::InlineMath, Text::default()));
                return Ok(());
            }
            self.bump();
            let text = self.math_until(|kind| kind == Kind::Dollar)?;
            if !self
                .peek_raw()
                .is_some_and(|tok| tok.kind() == Kind::Dollar)
            {
                return Err(self.unexpected());
            }
            self.bump();
            out.push(Inline::Math(MathType::DisplayMath, text));
        } else {
            let text = self.math_until(|kind| kind == Kind::Dollar)?;
            out.push(Inline::Math(MathType::InlineMath, text));
        }
        Ok(())
    }

    /// The source text up to a closing token, which it consumes.
    fn math_until(&mut self, closes: impl Fn(Kind) -> bool) -> R<Text> {
        let previous = self.math_mode.replace(true);
        let result = self.math_tokens_until(closes);
        self.math_mode = previous;
        result
    }

    fn math_tokens_until(&mut self, closes: impl Fn(Kind) -> bool) -> R<Text> {
        let mut text = Text::default();
        let mut previous_word = false;
        let mut escaped_space_end = 0;
        let mut groups = 0usize;
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            self.expand()?;
            let Some(tok) = self.bump() else {
                if self.field.is_some() {
                    return Err(self.unexpected());
                }
                self.ends_inside("unexpected end of input")?;
                break;
            };
            if groups == 0 && closes(tok.kind()) {
                break;
            }
            match tok.kind() {
                Kind::Open => groups += 1,
                Kind::Close => groups = groups.saturating_sub(1),
                _ => {}
            }
            if previous_word && tok.kind() == Kind::Letters {
                text.push(' ');
            }
            previous_word = tok.depth > 0 && tok.kind() == Kind::Word;
            text.push_str(self.tok_text(&tok));
            if matches!(tok.kind(), Kind::Symbol(' ' | '\n' | '\t')) {
                escaped_space_end = text.len();
            }
        }
        text.truncate(text.trim_end().len().max(escaped_space_end));
        Ok(weavon_ast::Text::new(text.trim_start()))
    }

    pub(super) fn accent(&mut self, accent: char, out: &mut Inlines) -> R<()> {
        let combining = match accent {
            '\'' => '\u{301}',
            '`' => '\u{300}',
            '^' => '\u{302}',
            '"' => '\u{308}',
            '~' => '\u{303}',
            '=' => '\u{304}',
            '.' => '\u{307}',
            'c' => '\u{327}',
            'v' => '\u{30c}',
            'u' => '\u{306}',
            'H' => '\u{30b}',
            'r' => '\u{30a}',
            'k' => '\u{328}',
            'd' => '\u{323}',
            't' => '\u{361}',
            _ => '\u{331}',
        };
        self.skip_spaces();
        self.expand()?;
        let grouped = self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open);
        let tokens = self.argument_tokens().unwrap_or_default();
        let tokens = self.expand_tokens(tokens)?;
        let ends = match_groups(&tokens);
        let mut from = 0;
        let mut to = tokens.len();
        while to > from && ends.get(&from) == Some(&(to - 1)) {
            from += 1;
            to -= 1;
        }
        let tokens: Vec<_> = tokens.into_iter().skip(from).take(to - from).collect();
        let markup = |tok: &Tok| {
            matches!(
                tok.kind(),
                Kind::Word | Kind::Symbol(_) | Kind::Open | Kind::Tilde
            )
        };
        if grouped && tokens.len() > 1 && tokens.iter().any(markup) {
            // The argument is read as inlines, and the accent
            // goes on the first character of a leading `Str` only.
            let mut inlines = self.inlines_of(tokens)?;
            if let Some(Inline::Str(text)) = inlines.first_mut() {
                let mut chars = text.chars();
                if let Some(base) = chars.next() {
                    let mut combined = Text::default();
                    combined.push(base);
                    combined.push(combining);
                    let mut accented = Text::new(nfc(&combined));
                    accented.push_str(chars.as_str());
                    *text = accented;
                }
            }
            out.append(Inlines(inlines));
            return Ok(());
        }
        let text = match tokens.as_slice() {
            [tok] if tok.kind() == Kind::Word => {
                let word = self.tok_word_cow(tok).unwrap_or_default();
                if !grouped {
                    self.skip_word_spaces();
                }
                letter_symbol(&word).map_or_else(|| self.tokens_text(&tokens), Text::from)
            }
            _ => self.tokens_text(&tokens),
        };
        let mut chars = text.chars();
        let Some(base) = chars
            .next()
            .filter(|_| !(grouped && text.trim().is_empty()))
        else {
            // Pandoc gives the character of a symbol accent, and the
            // combining mark of the other accents.
            if grouped || self.field.is_some() {
                match accent {
                    '~' | '\'' | '`' | '^' => out.push_char(accent),
                    _ => out.push_char(combining),
                }
            }
            return Ok(());
        };
        out.push_str(&nfc(&format!("{base}{combining}")));
        out.push_str(chars.as_str());
        Ok(())
    }
}

#[inline(always)]
fn is_plain_other_payload(
    p: u32,
    tokens: &[Tok],
    pos: usize,
    is_bracket: bool,
    is_quote: bool,
    code_text: bool,
) -> bool {
    if (is_bracket && p == u32::from(b']')) || (is_quote && p == u32::from(b'\'')) {
        return false;
    }
    if !code_text {
        if p == u32::from(b'\'') || p == u32::from(b'`') {
            return false;
        }
        if p == u32::from(b'-')
            && tokens
                .get(pos + 1)
                .is_some_and(|t| t.tag() == KindTag::Other && t.raw_payload() == u32::from(b'-'))
        {
            return false;
        }
    }
    true
}

#[inline]
fn coalesce_plain_text(
    tokens: &[Tok],
    mut pos: usize,
    mut end_byte: usize,
    is_bracket: bool,
    is_quote: bool,
    code_text: bool,
) -> (usize, usize) {
    while let Some(&next) = tokens.get(pos) {
        if !next.span.is_source() || next.span.byte_start() != end_byte {
            break;
        }
        match next.tag() {
            KindTag::Letters => {
                end_byte += next.span.len();
                pos += 1;
            }
            KindTag::Other
                if is_plain_other_payload(
                    next.raw_payload(),
                    tokens,
                    pos,
                    is_bracket,
                    is_quote,
                    code_text,
                ) =>
            {
                end_byte += next.span.len();
                pos += 1;
            }
            _ => break,
        }
    }
    (pos, end_byte)
}

/// Moves the spaces at the ends of `content` out of the element, as the
/// `extractSpaces` rule of Pandoc does for `\emph{ x }`, leaving `content`
/// empty with capacity intact for scratch reuse.
pub(super) fn push_extracting_spaces_from(
    out: &mut Inlines,
    content: &mut Inlines,
    wrap: impl FnOnce(Vec<Inline>) -> Inline,
) {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    let len = content.0.len();
    let has_lead = content.0.first().is_some_and(is_space);
    let lead = if has_lead {
        Some(content.0[0].clone())
    } else {
        None
    };
    let start = usize::from(has_lead);
    let trail = if len > start && content.0.last().is_some_and(is_space) {
        content.0.pop()
    } else {
        None
    };
    let exact = if content.0.len() <= start {
        content.0.clear();
        Vec::new()
    } else if start == 0 {
        content.drain_exact()
    } else {
        let mut exact = Vec::with_capacity(content.0.len() - start);
        exact.extend(content.0.drain(start..));
        content.0.clear();
        exact
    };
    if let Some(space) = lead {
        out.push(space);
    }
    out.push(wrap(exact));
    if let Some(space) = trail {
        out.push(space);
    }
}

#[inline]
pub(super) fn letter_symbol(name: &str) -> Option<&'static str> {
    let bytes = name.as_bytes();
    let &b0 = bytes.first()?;
    if b0 == b't' && bytes.len() < 8 {
        return None;
    }
    if !matches!(
        b0,
        b'a' | b'A'
            | b'b'
            | b'c'
            | b'd'
            | b'e'
            | b'f'
            | b'g'
            | b'h'
            | b'i'
            | b'j'
            | b'l'
            | b'L'
            | b'o'
            | b'O'
            | b'p'
            | b'P'
            | b's'
            | b'S'
            | b't'
    ) {
        return None;
    }
    Some(match name {
        "ss" => "\u{df}",
        "o" => "\u{f8}",
        "O" => "\u{d8}",
        "ae" => "\u{e6}",
        "AE" => "\u{c6}",
        "oe" => "\u{153}",
        "OE" => "\u{152}",
        "aa" => "\u{e5}",
        "AA" => "\u{c5}",
        "l" => "\u{142}",
        "L" => "\u{141}",
        "i" => "\u{131}",
        "j" => "\u{237}",
        "textbackslash" => "\\",
        "copyright" | "textcopyright" => "\u{a9}",
        "textregistered" => "®",
        "textdegree" => "°",
        "textasciitilde" => "~",
        "textasciicircum" => "^",
        "textless" => "<",
        "textgreater" => ">",
        "textquoteleft" => "‘",
        "textquoteright" => "’",
        "textquotedblleft" => "“",
        "textquotedblright" => "”",
        "guillemotleft" => "«",
        "guillemotright" => "»",
        "S" => "§",
        "P" => "¶",
        "pounds" => "£",
        "euro" => "€",
        "hyp" => "-",
        "bshyp" => "\\\u{00ad}",
        "fshyp" => "/\u{00ad}",
        "dothyp" => ".\u{00ad}",
        "colonhyp" => ":\u{00ad}",
        "textbullet" => "•",
        "slash" => "/",
        _ => return None,
    })
}
