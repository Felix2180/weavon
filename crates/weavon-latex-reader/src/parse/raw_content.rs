use super::*;

impl<'a, 'c> Cold<'_, 'a, 'c> {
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

    /// Consumes an unknown command after its name was peeked: the name, a
    /// star, and each option and argument group. Returns the source text.
    pub(super) fn unknown_command_raw(&mut self) -> R<Text> {
        self.start_record();
        self.unknown_command_tokens(&mut Vec::new());
        Ok(self.stop_record())
    }

    /// Consumes an unknown command and keeps its tokens in `consumed`.
    pub(super) fn unknown_command_tokens(&mut self, consumed: &mut Vec<Tok>) {
        if let Some(tok) = self.bump() {
            consumed.push(tok);
        }
        while matches!(self.peek_raw().map(|tok| tok.kind()), Some(Kind::Space)) {
            if let Some(tok) = self.bump() {
                consumed.push(tok);
            }
        }
        if matches!(
            self.peek_raw().map(|tok| tok.kind()),
            Some(Kind::Other('*'))
        ) && let Some(tok) = self.bump()
        {
            consumed.push(tok);
        }
        while matches!(
            self.peek_raw().map(|tok| tok.kind()),
            Some(Kind::Other('['))
        ) {
            let mut nesting = 0usize;
            while let Some(tok) = self.peek_raw() {
                let kind = tok.kind();
                if let Some(tok) = self.bump() {
                    consumed.push(tok);
                }
                match kind {
                    Kind::Open => nesting += 1,
                    Kind::Close => nesting = nesting.saturating_sub(1),
                    _ => {}
                }
                if kind == Kind::Other(']') && nesting == 0 {
                    break;
                }
            }
        }
        self.consume_raw_dimension(Some(consumed));
        while matches!(self.peek_raw().map(|tok| tok.kind()), Some(Kind::Open)) {
            let mut nesting = 0usize;
            while let Some(tok) = self.peek_raw() {
                let kind = tok.kind();
                if let Some(tok) = self.bump() {
                    consumed.push(tok);
                }
                match kind {
                    Kind::Open => nesting += 1,
                    Kind::Close => nesting = nesting.saturating_sub(1),
                    _ => {}
                }
                if kind == Kind::Close && nesting == 0 {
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
        let lhs = self.extensions.contains(Extension::LiterateHaskell);
        let rest = tokenize_into_arena(&after, &mut self.pool, lhs)?;
        if !rest.is_empty() {
            let pending_len = self.pending.len();
            self.pending_origins
                .push((pending_len, Origin::Pos(line, column)));
            self.unread(rest);
        }
        out.push(Inline::code(Attr::default(), body));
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
            if self
                .peek_raw()
                .is_some_and(|tok| tok.kind() == Kind::Other('['))
            {
                if raw_tex && !self.closed_raw_option(0) {
                    break;
                }
                if self.skip_bracket_tokens() && spaces_after_option {
                    self.skip_spaces();
                }
            } else {
                break;
            }
        }
        self.consume_raw_dimension(None);
        let mut group_rounds = Rounds::default();
        loop {
            self.round(&mut group_rounds)?;
            if self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open) {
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
            } else {
                break;
            }
        }
        Ok(())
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
    let mut minted_number_lines = false;
    if let Some((options, rest)) = split_balanced_bracket(body) {
        body = rest;
        for (key, value) in key_value_options(options) {
            match (name, key, value) {
                ("lstlisting", "language", _) => attr.classes.push(listings_language(value)),
                ("Verbatim" | "lstlisting", "numbers", "left") => {
                    attr.classes.insert(0, "numberLines".into());
                }
                ("minted", "linenos", "true") => minted_number_lines = true,
                ("lstlisting", "label", _) => attr.id = weavon_ast::Text::new(value),
                _ => {}
            }
            let attr_key = if key == "firstnumber" {
                "startFrom"
            } else {
                key
            };
            attr.attributes.push((
                weavon_ast::Text::new(attr_key),
                weavon_ast::Text::new(value),
            ));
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
    if minted_number_lines {
        attr.classes.push("numberLines".into());
    }
    (attr, body)
}

fn split_balanced_bracket(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('[')?;
    let mut brace_depth = 0usize;
    let mut escaped = false;
    for (offset, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            ']' if brace_depth == 0 => return Some((&inner[..offset], &inner[offset + 1..])),
            _ => {}
        }
    }
    None
}
