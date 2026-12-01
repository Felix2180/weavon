use super::*;

impl<'c> Parser<'c> {
    pub(super) fn verbatim(&mut self, name: &str) -> Option<Block> {
        let body = match self.peek_raw().map(|tok| tok.kind.clone()) {
            Some(Kind::Verbatim(body)) => {
                self.bump();
                body
            }
            _ => Text::new(),
        };
        if name == "comment" {
            return None;
        }
        let (attr, body) = code_attributes(name, &body);
        let trimmed = body.trim_start_matches([' ', '\t']);
        let body = trimmed.strip_prefix('\n').unwrap_or(body);
        let end = body.trim_end_matches([' ', '\t']);
        let body = end.strip_suffix('\n').unwrap_or(body);
        Some(Block::CodeBlock(attr, body.to_owned()))
    }

    pub(super) fn start_record(&mut self) {
        self.recorders.push(Text::new());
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
        while matches!(self.peek_raw().map(|tok| &tok.kind), Some(Kind::Space)) {
            take(self);
        }
        if matches!(self.peek_raw().map(|tok| &tok.kind), Some(Kind::Other('*'))) {
            take(self);
        }
        loop {
            let close = match self.peek_raw().map(|tok| &tok.kind) {
                Some(Kind::Other('[')) => Kind::Other(']'),
                Some(Kind::Open) => Kind::Close,
                _ => break,
            };
            let mut nesting = 0usize;
            while let Some(tok) = self.peek_raw() {
                let kind = tok.kind.clone();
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
            .is_some_and(|tok| matches!(&tok.kind, Kind::Word(word) if is_def_word(word)));
        if is_def {
            self.bump();
            while let Some(tok) = self.peek_raw() {
                if tok.kind == Kind::Open {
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

    pub(super) fn expanded_verb(&mut self, out: &mut Inlines) -> bool {
        let mut tokens = self.scan();
        let Some(Kind::Other(delimiter)) = tokens.next().map(|tok| tok.kind.clone()) else {
            return false;
        };
        let mut body = Text::new();
        let mut closing = None;
        for (index, token) in tokens.enumerate() {
            if let Some((before, after)) = token.text.split_once(delimiter)
                && !before.contains('\n')
            {
                body.push_str(before);
                let column = token
                    .column
                    .saturating_add(u32::try_from(before.chars().count() + 1).unwrap_or(u32::MAX));
                closing = Some((index + 2, token.line, column, after.to_owned()));
                break;
            }
            if token.text.contains('\n') {
                break;
            }
            body.push_str(&token.text);
        }
        let Some((count, line, column, after)) = closing else {
            return false;
        };
        for _ in 0..count {
            self.bump();
        }
        let mut rest = tokenize(&after, self.extensions.contains(Extension::LiterateHaskell));
        for token in &mut rest {
            if token.line == 1 {
                token.column = token.column.saturating_add(column.saturating_sub(1));
            }
            token.line = token.line.saturating_add(line.saturating_sub(1));
        }
        self.unread(rest);
        out.push(Inline::Code(Attr::default(), body));
        true
    }

    pub(super) fn unknown_inline(&mut self, source: &str, out: &mut Inlines) -> R<()> {
        self.start_record();
        if source
            .as_bytes()
            .get(1)
            .is_some_and(|ch| ch.is_ascii_alphabetic() || *ch == b'@')
        {
            self.skip_word_spaces();
        }
        self.star();
        let spaces_after_option = matches!(
            source,
            "\\linebreak" | "\\nolinebreak" | "\\pagebreak" | "\\nopagebreak"
        );
        let result = self.raw_inline_suffix(spaces_after_option);
        let rest = self.stop_record();
        result?;
        if self.raw_tex() {
            out.push(Inline::RawInline(
                Format::new("latex"),
                format!("{source}{rest}"),
            ));
        } else if self.field.is_none() {
            self.context.report(LogMessage::SkippedContent(
                format!("{source}{rest}"),
                self.position_of_next(),
            ));
        }
        Ok(())
    }

    pub(super) fn raw_inline_suffix(&mut self, spaces_after_option: bool) -> R<()> {
        let mut rounds = Rounds::default();
        let initial_gap = if self.raw_tex() {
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
            match self.peek_raw().map(|tok| &tok.kind) {
                Some(Kind::Other('[')) => {
                    if self.raw_tex() && !self.closed_raw_option(0) {
                        break;
                    }
                    if self.bracket_tokens().is_some() && spaces_after_option {
                        self.skip_spaces();
                    }
                }
                Some(Kind::Open) => {
                    self.bump();
                    let recorded = self.recorders.iter().map(Text::len).collect::<Vec<_>>();
                    let (body, closed) = self.tokens_until_close_or_end();
                    if !closed {
                        self.ends_inside("unexpected end of input")?;
                    }
                    if self.raw_tex() && body.iter().any(|tok| self.expands_raw_token(tok)) {
                        let body = self.expand_tokens(body)?;
                        let body = tokens_text(&body);
                        for (recorder, length) in self.recorders.iter_mut().zip(recorded) {
                            recorder.truncate(length);
                            recorder.push_str(&body);
                            if closed {
                                recorder.push('}');
                            }
                        }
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
            .take_while(|tok| !matches!(tok.kind, Kind::Newline | Kind::Par))
            .any(|tok| match tok.kind {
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
/// becomes its quotation marks in the code text.
pub(super) fn code_inlines(content: Vec<Inline>) -> Inlines {
    let mut out = Inlines::default();
    let mut code = Text::new();
    code_into(content, &mut code, &mut out);
    flush_code(&mut code, &mut out);
    out
}

fn flush_code(code: &mut Text, out: &mut Inlines) {
    if !code.is_empty() {
        out.push(Inline::Code(Attr::default(), std::mem::take(code)));
    }
}

fn code_into(content: Vec<Inline>, code: &mut Text, out: &mut Inlines) {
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
                code_into(inner, code, out);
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
            Inline::Span(attr, inner) => {
                container(code, out, Inline::Span(attr, code_inlines(inner).0));
            }
            Inline::Link(attr, inner, target) => {
                container(code, out, Inline::Link(attr, code_inlines(inner).0, target));
            }
            Inline::Image(attr, inner, target) => {
                container(
                    code,
                    out,
                    Inline::Image(attr, code_inlines(inner).0, target),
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
                ("lstlisting", "label", _) => attr.id = value.to_owned(),
                _ => {}
            }
            attr.attributes.push((key.to_owned(), value.to_owned()));
        }
    }
    if name == "minted"
        && let Some((language, rest)) = body
            .trim_start_matches([' ', '\t'])
            .strip_prefix('{')
            .and_then(|rest| rest.split_once('}'))
    {
        body = rest;
        attr.classes.push(language.trim().to_owned());
    }
    (attr, body)
}
