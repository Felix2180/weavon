use super::*;

impl<'a, 'c> Parser<'a, 'c> {
    pub(super) fn verbatim(&mut self, name: &str) -> Option<Block> {
        let body = match self.peek_raw().copied() {
            Some(tok) if tok.kind() == Kind::Verbatim => {
                self.bump();
                self.tok_text_cow(&tok)
            }
            _ => std::borrow::Cow::Borrowed(""),
        };
        if name == "comment" {
            return None;
        }
        let (attr, body) = code_attributes(name, &body);
        let trimmed = body.trim_start_matches([' ', '\t']);
        let body = trimmed.strip_prefix('\n').unwrap_or(body);
        let end = body.trim_end_matches([' ', '\t']);
        let body = end.strip_suffix('\n').unwrap_or(body);
        Some(Block::code_block(attr, weavon_ast::Text::new(body)))
    }

    pub(super) fn start_record(&mut self) {
        self.recorders.push(Text::default());
    }

    pub(super) fn start_record_with(&mut self, prefix: &str) {
        self.recorders.push(Text::from(prefix));
    }

    pub(super) fn stop_record(&mut self) -> Text {
        self.recorders.pop().unwrap_or_default()
    }

    /// Consumes an unknown command after its name was peeked: the name, a
    /// star, and each option and argument group. Returns the source text.
    pub(super) fn unknown_command_raw(&mut self) -> R<Text> {
        self.start_record();
        self.unknown_command_tokens(&mut Vec::new());
        Ok(self.stop_record())
    }

    /// Consumes an unknown command and keeps its tokens in `consumed`.
    pub(super) fn unknown_command_tokens(&mut self, consumed: &mut Vec<Tok>) {
        let mut take = |parser: &mut Self| {
            if let Some(tok) = parser.bump() {
                consumed.push(tok);
            }
        };
        take(self);
        while matches!(self.peek_raw().map(|tok| tok.kind()), Some(Kind::Space)) {
            take(self);
        }
        if matches!(
            self.peek_raw().map(|tok| tok.kind()),
            Some(Kind::Other('*'))
        ) {
            take(self);
        }
        loop {
            let close = match self.peek_raw().map(|tok| tok.kind()) {
                Some(Kind::Other('[')) => Kind::Other(']'),
                Some(Kind::Open) => Kind::Close,
                _ => break,
            };
            let mut nesting = 0usize;
            while let Some(tok) = self.peek_raw() {
                let kind = tok.kind();
                take(self);
                match kind {
                    Kind::Open => nesting += 1,
                    Kind::Close => nesting = nesting.saturating_sub(1),
                    _ => {}
                }
                if kind == close && nesting == 0 {
                    break;
                }
            }
        }
    }

    /// A macro definition as raw TeX, when `latex_macros` is off.
    pub(super) fn definition_raw(&mut self) -> Text {
        self.start_record();
        let is_def = self
            .peek_raw()
            .and_then(|tok| self.tok_word(tok))
            .is_some_and(is_def_word);
        if is_def {
            self.bump();
            while let Some(tok) = self.peek_raw() {
                if tok.kind() == Kind::Open {
                    break;
                }
                self.bump();
            }
            self.bump();
            self.tokens_until_close();
        } else {
            self.unknown_command_tokens(&mut Vec::new());
        }
        self.stop_record()
    }

    pub(super) fn raw_tex(&self) -> bool {
        self.extensions.contains(Extension::RawTex)
    }

    pub(super) fn expanded_verb(&mut self, out: &mut Inlines) -> R<bool> {
        if self.has_text_runs {
            self.materialize_all_text_runs();
        }
        let mut tokens = self.scan();
        let Some(Kind::Other(delimiter)) = tokens.next().map(|tok| tok.kind()) else {
            return Ok(false);
        };
        let mut body = Text::default();
        let mut closing = None;
        for (index, token) in tokens.enumerate() {
            let token_text = self.tok_text(token);
            if let Some((before, after)) = token_text.split_once(delimiter)
                && !before.contains('\n')
            {
                body.push_str(before);
                let (tok_line, tok_col) = self.tok_position(token);
                let column = tok_col
                    .saturating_add(u32::try_from(before.chars().count() + 1).unwrap_or(u32::MAX));
                closing = Some((index + 2, tok_line, column, after.to_owned()));
                break;
            }
            if token_text.contains('\n') {
                break;
            }
            body.push_str(token_text);
        }
        let Some((count, line, column, after)) = closing else {
            return Ok(false);
        };
        for _ in 0..count {
            self.bump();
        }
        let rest = tokenize_into_arena(
            &after,
            &mut self.pool,
            self.extensions.contains(Extension::LiterateHaskell),
        )?;
        if !rest.is_empty() {
            self.pending_origins
                .push((self.pending.len(), Origin::Pos(line, column)));
            self.unread(rest);
        }
        out.push(Inline::code(Attr::default(), body));
        Ok(true)
    }

    pub(super) fn unknown_inline(&mut self, source: &str, out: &mut Inlines) -> R<()> {
        let skip_spaces = source
            .as_bytes()
            .get(1)
            .is_some_and(|ch| ch.is_ascii_alphabetic() || *ch == b'@');
        let spaces_after_option = matches!(
            source,
            "\\linebreak" | "\\nolinebreak" | "\\pagebreak" | "\\nopagebreak"
        );
        if !self.finished
            && self.recorders.is_empty()
            && self.pending.is_empty()
            && self.skips.is_empty()
            && self.copies == 0
        {
            let raw_tex = self.raw_tex();
            let start_pos = self.position;
            let start_bumps = self.bumps;
            let zero_copy_ok = if raw_tex {
                if skip_spaces {
                    self.skip_word_spaces();
                }
                self.star();
                self.try_raw_inline_suffix_zero_copy(spaces_after_option)?
            } else {
                self.skip_raw_inline_suffix_fast(skip_spaces, spaces_after_option)?;
                true
            };
            if zero_copy_ok {
                let end_pos = self.position;
                if raw_tex || self.field.is_none() {
                    let raw = if end_pos == start_pos {
                        Text::new(source)
                    } else if self.tokens[start_pos].span.is_source()
                        && self.tokens[end_pos - 1].span.is_source()
                    {
                        let first = self.tokens[start_pos];
                        let last = self.tokens[end_pos - 1];
                        let rest_start = first.span.byte_start();
                        let rest_end = last.span.byte_start() + last.span.len();
                        if start_pos > 0
                            && self.tokens[start_pos - 1].span.is_source()
                            && self.tokens[start_pos - 1].span.byte_start()
                                + self.tokens[start_pos - 1].span.len()
                                == rest_start
                            && self.tokens[start_pos - 1].span.len() == source.len()
                            && (std::ptr::eq(
                                self.input
                                    [self.tokens[start_pos - 1].span.byte_start()..rest_start]
                                    .as_ptr(),
                                source.as_ptr(),
                            ) || &self.input
                                [self.tokens[start_pos - 1].span.byte_start()..rest_start]
                                == source)
                        {
                            Text::new(
                                &self.input[self.tokens[start_pos - 1].span.byte_start()..rest_end],
                            )
                        } else {
                            let rest = &self.input[rest_start..rest_end];
                            let mut s = Text::with_capacity(source.len() + rest.len());
                            s.push_str(source);
                            s.push_str(rest);
                            s
                        }
                    } else {
                        let rest = self.tokens_text(&self.tokens[start_pos..end_pos]);
                        let mut s = Text::with_capacity(source.len() + rest.len());
                        s.push_str(source);
                        s.push_str(&rest);
                        s
                    };
                    if raw_tex {
                        out.push(Inline::raw_inline(Format::new("latex"), raw));
                    } else {
                        let pos = if let Some(&next) = self.tokens.get(end_pos)
                            && next.span.is_source()
                        {
                            let (line, column) = self.offset_line_column(next.span.byte_start());
                            SourcePos::new(self.source_name.clone(), line, column)
                        } else {
                            self.position_of_next()
                        };
                        self.context.report(LogMessage::SkippedContent(raw, pos));
                    }
                }
                return Ok(());
            }
            self.position = start_pos;
            self.bumps = start_bumps;
        }
        self.start_record_with(source);
        if skip_spaces {
            self.skip_word_spaces();
        }
        self.star();
        let result = self.raw_inline_suffix(spaces_after_option);
        let raw = self.stop_record();
        result?;
        if self.raw_tex() {
            out.push(Inline::raw_inline(Format::new("latex"), raw));
        } else if self.field.is_none() {
            self.context
                .report(LogMessage::SkippedContent(raw, self.position_of_next()));
        }
        Ok(())
    }

    /// Direct slice scan of optional word spaces, optional `*`, and `[...]` /
    /// `{...}` suffix groups for `unknown_inline` when `!raw_tex` and reading
    /// directly from `self.tokens`.
    fn skip_raw_inline_suffix_fast(
        &mut self,
        skip_spaces: bool,
        spaces_after_option: bool,
    ) -> R<()> {
        let tokens = &self.tokens;
        let start_pos = self.position;
        let mut pos = start_pos;
        let mut extra_bumps = 0usize;
        if skip_spaces {
            while tokens
                .get(pos)
                .is_some_and(|tok| tok.tag() == KindTag::Space)
            {
                pos += 1;
            }
        }
        if tokens
            .get(pos)
            .is_some_and(|tok| tok.tag() == KindTag::Other && tok.raw_payload() == u32::from(b'*'))
        {
            pos += 1;
        }
        while let Some(&tok) = tokens.get(pos) {
            match tok.tag() {
                KindTag::Open => {
                    pos += 1;
                    let mut nesting = 0usize;
                    let mut closed = false;
                    while let Some(&t) = tokens.get(pos) {
                        pos += 1;
                        match t.tag() {
                            KindTag::Open => nesting += 1,
                            KindTag::Close if nesting == 0 => {
                                closed = true;
                                break;
                            }
                            KindTag::Close => nesting -= 1,
                            KindTag::TextRun => {
                                extra_bumps += t.raw_payload() as usize * 2 - 2;
                            }
                            _ => {}
                        }
                    }
                    if !closed {
                        if pos > start_pos {
                            if self.spans.is_some() {
                                let last = tokens[pos - 1];
                                if last.depth == 0 && last.span.is_source() {
                                    self.source_end = last.span.byte_start() + last.span.len();
                                }
                            }
                            self.bumps += (pos - start_pos) + extra_bumps;
                            self.position = pos;
                            self.expansion_call = None;
                        }
                        self.ends_inside("unexpected end of input")?;
                        return Ok(());
                    }
                }
                KindTag::Other if tok.raw_payload() == u32::from(b'[') => {
                    pos += 1;
                    let mut nesting = 0usize;
                    while let Some(&t) = tokens.get(pos) {
                        pos += 1;
                        match t.tag() {
                            KindTag::Open => nesting += 1,
                            KindTag::Close => nesting = nesting.saturating_sub(1),
                            KindTag::Other
                                if t.raw_payload() == u32::from(b']') && nesting == 0 =>
                            {
                                break;
                            }
                            KindTag::TextRun => {
                                extra_bumps += t.raw_payload() as usize * 2 - 2;
                            }
                            _ => {}
                        }
                    }
                    if spaces_after_option {
                        while tokens.get(pos).is_some_and(|t| {
                            matches!(
                                t.tag(),
                                KindTag::Space | KindTag::Newline | KindTag::Comment
                            )
                        }) {
                            pos += 1;
                        }
                    }
                }
                _ => break,
            }
        }
        if pos > start_pos {
            if self.spans.is_some() {
                let last = tokens[pos - 1];
                if last.depth == 0 && last.span.is_source() {
                    self.source_end = last.span.byte_start() + last.span.len();
                }
            }
            self.bumps += (pos - start_pos) + extra_bumps;
            self.position = pos;
            self.expansion_call = None;
        }
        Ok(())
    }

    /// Zero-copy scan of `raw_inline_suffix` for `raw_tex` when reading directly
    /// from contiguous source tokens with no pending/recorded buffers. Returns
    /// `Ok(false)` if any group contains an expandable token or is unclosed,
    /// signaling the caller to fall back to the full recording path.
    fn try_raw_inline_suffix_zero_copy(&mut self, spaces_after_option: bool) -> R<bool> {
        let mut rounds = Rounds::default();
        let initial_gap = self.bracket_gap().map_or(0, |(gap, _)| gap);
        if initial_gap > 0 && self.closed_raw_option(initial_gap) {
            for _ in 0..initial_gap {
                self.bump();
            }
        }
        loop {
            self.round(&mut rounds)?;
            match self.tokens.get(self.position).map(|tok| tok.kind()) {
                Some(Kind::Other('[')) => {
                    if !self.closed_raw_option(0) {
                        break;
                    }
                    if self.skip_bracket_tokens() && spaces_after_option {
                        self.skip_spaces();
                    }
                }
                Some(Kind::Open) => {
                    let mut p = self.position + 1;
                    let mut nesting = 0usize;
                    let mut closed = false;
                    while let Some(&tok) = self.tokens.get(p) {
                        if !tok.span.is_source() {
                            return Ok(false);
                        }
                        match tok.kind() {
                            Kind::Open => nesting += 1,
                            Kind::Close if nesting == 0 => {
                                p += 1;
                                closed = true;
                                break;
                            }
                            Kind::Close => nesting -= 1,
                            Kind::Word | Kind::Symbol(_) if self.expands_raw_token(&tok) => {
                                return Ok(false);
                            }
                            _ => {}
                        }
                        p += 1;
                    }
                    if !closed {
                        return Ok(false);
                    }
                    self.bumps += p - self.position;
                    self.position = p;
                    self.expansion_call = None;
                }
                _ => break,
            }
        }
        Ok(true)
    }

    pub(super) fn raw_inline_suffix(&mut self, spaces_after_option: bool) -> R<()> {
        let mut rounds = Rounds::default();
        let raw_tex = self.raw_tex();
        let initial_gap = if raw_tex {
            self.bracket_gap().map_or(0, |(gap, _)| gap)
        } else {
            0
        };
        if initial_gap > 0 && self.closed_raw_option(initial_gap) {
            for _ in 0..initial_gap {
                self.bump();
            }
        }
        loop {
            self.round(&mut rounds)?;
            match self.peek_raw().map(|tok| tok.kind()) {
                Some(Kind::Other('[')) => {
                    if raw_tex && !self.closed_raw_option(0) {
                        break;
                    }
                    if self.skip_bracket_tokens() && spaces_after_option {
                        self.skip_spaces();
                    }
                }
                Some(Kind::Open) => {
                    self.bump();
                    if raw_tex {
                        let recorded = self.recorders.iter().map(Text::len).collect::<Vec<_>>();
                        let (body, closed) = self.tokens_until_close_or_end();
                        if !closed {
                            self.ends_inside("unexpected end of input")?;
                        }
                        if body.iter().any(|tok| self.expands_raw_token(tok)) {
                            let body = self.expand_tokens(body)?;
                            let body = self.tokens_text(&body);
                            for (recorder, length) in self.recorders.iter_mut().zip(recorded) {
                                recorder.truncate(length);
                                recorder.push_str(&body);
                                if closed {
                                    recorder.push('}');
                                }
                            }
                        }
                    } else if !self.skip_until_close_or_end() {
                        self.ends_inside("unexpected end of input")?;
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn closed_raw_option(&self, offset: usize) -> bool {
        let mut depth = 0usize;
        self.scan()
            .skip(offset + 1)
            .take(MAX_OPTION_TOKENS)
            .take_while(|tok| !matches!(tok.kind(), Kind::Newline | Kind::Par))
            .any(|tok| match tok.kind() {
                Kind::Open => {
                    depth += 1;
                    false
                }
                Kind::Close => {
                    depth = depth.saturating_sub(1);
                    false
                }
                Kind::Other(']') => depth == 0,
                _ => false,
            })
    }
}

/// `\texttt`: text becomes code, also inside each container; a quotation
/// becomes its quotation marks in the code text. Drains `content` directly
/// into `out` so the caller can recycle the scratch vector.
pub(super) fn code_inlines_into(content: &mut Vec<Inline>, out: &mut Inlines) {
    if content.len() == 1 && matches!(content.first(), Some(Inline::Str(_))) {
        if let Some(Inline::Str(text)) = content.pop()
            && !text.is_empty()
        {
            out.push(Inline::code(Attr::default(), text));
        }
        return;
    }
    let mut code = Text::default();
    code_into(content.drain(..), &mut code, out);
    flush_code(&mut code, out);
}

fn code_inlines(content: Vec<Inline>) -> Inlines {
    let mut out = Inlines::default();
    let mut code = Text::default();
    code_into(content.into_iter(), &mut code, &mut out);
    flush_code(&mut code, &mut out);
    out
}

fn flush_code(code: &mut Text, out: &mut Inlines) {
    if !code.is_empty() {
        out.push(Inline::code(Attr::default(), std::mem::take(code)));
    }
}

fn code_into(content: impl Iterator<Item = Inline>, code: &mut Text, out: &mut Inlines) {
    let container = |code: &mut Text, out: &mut Inlines, inline: Inline| {
        flush_code(code, out);
        out.push(inline);
    };
    for inline in content {
        match inline {
            Inline::Str(text) => code.push_str(&text),
            Inline::Space | Inline::SoftBreak => code.push(' '),
            Inline::Quoted(kind, inner) => {
                let (open, close) = match kind {
                    QuoteType::DoubleQuote => ('\u{201c}', '\u{201d}'),
                    QuoteType::SingleQuote => ('\u{2018}', '\u{2019}'),
                };
                code.push(open);
                code_into(inner.into_iter(), code, out);
                code.push(close);
            }
            Inline::Emph(inner) => container(code, out, Inline::Emph(code_inlines(inner).0)),
            Inline::Strong(inner) => container(code, out, Inline::Strong(code_inlines(inner).0)),
            Inline::SmallCaps(inner) => {
                container(code, out, Inline::SmallCaps(code_inlines(inner).0));
            }
            Inline::Underline(inner) => {
                container(code, out, Inline::Underline(code_inlines(inner).0));
            }
            Inline::Strikeout(inner) => {
                container(code, out, Inline::Strikeout(code_inlines(inner).0));
            }
            Inline::Superscript(inner) => {
                container(code, out, Inline::Superscript(code_inlines(inner).0));
            }
            Inline::Subscript(inner) => {
                container(code, out, Inline::Subscript(code_inlines(inner).0));
            }
            Inline::Span(b) => {
                let (attr, inner) = *b;
                container(code, out, Inline::span(attr, code_inlines(inner).0));
            }
            Inline::Link(b) => {
                let (attr, inner, target) = *b;
                container(code, out, Inline::link(attr, code_inlines(inner).0, target));
            }
            Inline::Image(b) => {
                let (attr, inner, target) = *b;
                container(
                    code,
                    out,
                    Inline::image(attr, code_inlines(inner).0, target),
                );
            }
            Inline::Note(blocks) => {
                let blocks = blocks
                    .into_iter()
                    .map(|block| match block {
                        Block::Para(inner) => Block::Para(code_inlines(inner).0),
                        Block::Plain(inner) => Block::Plain(code_inlines(inner).0),
                        other => other,
                    })
                    .collect();
                container(code, out, Inline::Note(blocks));
            }
            other => container(code, out, other),
        }
    }
}

/// The options of `lstlisting` (`[language=X]`) and of `minted` (`{X}`) at
pub(super) fn listing_extension(path: &str) -> Option<&'static str> {
    match std::path::Path::new(path).extension()?.to_str()? {
        "tex" | "ltx" => Some("latex"),
        "py" => Some("python"),
        "rs" => Some("rust"),
        "c" | "h" => Some("c"),
        "cpp" | "cc" | "hpp" => Some("cpp"),
        _ => None,
    }
}

/// the start of the verbatim body.
pub(super) fn code_attributes<'a>(name: &str, body: &'a str) -> (Attr, &'a str) {
    if name == "code" {
        return (
            Attr::new("", vec!["haskell".into(), "literate".into()], vec![]),
            body,
        );
    }
    let mut attr = Attr::default();
    if !matches!(name, "Verbatim" | "lstlisting" | "minted") {
        return (attr, body);
    }
    let mut body = body;
    if let Some((options, rest)) = body.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        body = rest;
        for (key, value) in key_value_options(options) {
            match (name, key, value) {
                ("lstlisting", "language", _) => attr.classes.push(listings_language(value)),
                ("lstlisting", "numbers", "left") => attr.classes.insert(0, "numberLines".into()),
                ("lstlisting", "label", _) => attr.id = weavon_ast::Text::new(value),
                _ => {}
            }
            attr.attributes
                .push((weavon_ast::Text::new(key), weavon_ast::Text::new(value)));
        }
    }
    if name == "minted"
        && let Some((language, rest)) = body
            .trim_start_matches([' ', '\t'])
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'))
    {
        body = rest;
        attr.classes.push(weavon_ast::Text::new(language.trim()));
    }
    (attr, body)
}
