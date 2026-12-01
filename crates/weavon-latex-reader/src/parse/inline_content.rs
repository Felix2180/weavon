use super::*;

impl<'c> Parser<'c> {
    pub(super) fn inlines(&mut self, until: Until) -> R<Inlines> {
        let mut out = Inlines::default();
        let previous = self.restricted_inlines;
        self.restricted_inlines |= matches!(until, Until::Argument | Until::Bracket);
        let result = self.inlines_into(&mut out, until);
        self.restricted_inlines = previous;
        result?;
        Ok(out)
    }

    /// The inlines up to `until`. On an error, `out` holds the inlines before it.
    pub(super) fn inlines_into(&mut self, out: &mut Inlines, until: Until) -> R<()> {
        let mut rounds = Rounds::default();
        while let Some(kind) = self.peek_kind()? {
            self.round(&mut rounds)?;
            match (until, &kind) {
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
                        if tok.text == "\\par" {
                            self.skip_word_spaces();
                            return Err(self.unexpected_word());
                        }
                        if tok.text.bytes().filter(|&byte| byte == b'\n').count() > 1 {
                            self.stop_at(tok.line + 2, 1, "unexpected ()")?;
                        }
                    }
                    continue;
                }
                (Until::Paragraph | Until::Quote(_), Kind::Open) if self.group_holds_block() => {
                    break;
                }
                (Until::Paragraph | Until::Quote(_), Kind::Word(name))
                    if self.starts_block(name) =>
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
            .is_some_and(|tok| tok.kind == Kind::Other(c))
    }

    fn starts_block(&self, name: &str) -> bool {
        match name {
            "begin" => self
                .environment_name_ahead()
                .is_none_or(|environment| !is_inline_environment(&environment)),
            "end" => true,
            "textcolor" | "colorbox" => self.color_holds_block(),
            "write" => self.write_stream(),
            _ => is_latex_block_only(name),
        }
    }

    pub(super) fn write_stream(&self) -> bool {
        self.ahead().nth(1).is_some_and(|tok| tok.text == "18")
            && self
                .ahead()
                .nth(2)
                .is_some_and(|tok| tok.kind == Kind::Open)
    }

    pub(super) fn inline(&mut self, out: &mut Inlines, until: Until) -> R<()> {
        if let Some(name) = self.field_definition_name() {
            self.start_record();
            let result = self.consume_field_definition(&name);
            let raw = self.stop_record();
            result?;
            out.push(Inline::RawInline(Format::new("latex"), raw));
            return Ok(());
        }
        if let Some(Tok {
            kind: Kind::Word(name),
            ..
        }) = self.peek_raw()
        {
            if matches!(until, Until::Argument | Until::Bracket) && is_latex_block_only(name) {
                return Err(self.block_in_argument());
            }
            self.check_argument(name, 1)?;
        }
        let Some(tok) = self.bump() else {
            return Ok(());
        };
        match tok.kind {
            Kind::Letters(text) => out.push_str(&text),
            Kind::Space => out.push(Inline::Space),
            Kind::Newline | Kind::Par => out.push(Inline::SoftBreak),
            Kind::Comment | Kind::Close => {}
            Kind::Tilde => out.push_str(NBSP),
            Kind::Open => {
                let inner = if self.whole_group_after(0) {
                    self.group(Self::argument_inlines_untrimmed)?
                } else {
                    self.group(|parser| {
                        parser.inlines(if until == Until::Argument {
                            Until::Argument
                        } else {
                            Until::Close
                        })
                    })?
                    .0
                };
                self.close_group()?;
                if !inner.is_empty() {
                    match self.field {
                        Some(FieldOptions {
                            keep_brace_spans: false,
                        }) => out.append(Inlines(inner)),
                        Some(FieldOptions {
                            keep_brace_spans: true,
                        }) => {
                            let mut attr = Attr::default();
                            if inner.iter().any(|inline| matches!(inline, Inline::Str(text)
                                if text.split([' ', '-']).any(|word| word.starts_with(char::is_lowercase))))
                            {
                                attr.classes.push("nocase".into());
                            }
                            out.push(Inline::Span(attr, inner));
                        }
                        None => out.push(Inline::Span(Attr::default(), inner)),
                    }
                } else if tok.text.starts_with("\\begingroup") {
                    self.star();
                    self.raw_inline_suffix(false)?;
                }
            }
            Kind::Dollar => self.dollar_math(out)?,
            Kind::Tab => out.push_str("&"),
            Kind::Param(_) if self.field.is_some() && tok.text.len() > 1 => {
                return Err(self.error_at(&tok, "unexpected macro parameter"));
            }
            Kind::Param(_) => {
                if self.field.is_none() {
                    self.context.report(LogMessage::ParsingUnescaped(
                        "#".into(),
                        SourcePos::new(self.source_name.as_str(), tok.line, tok.column),
                    ));
                }
                out.push_str("#");
            }
            Kind::Sup => out.push_str("^"),
            Kind::Sub => out.push_str("_"),
            Kind::Other(c) => self.punctuation(c, out, until)?,
            Kind::Symbol('!' | ':' | ';') => {
                self.unknown_inline(&tok.text, out)?;
            }
            Kind::Symbol(c) => self.symbol(c, out)?,
            Kind::Verb(text) => out.push(Inline::Code(Attr::default(), text)),
            Kind::InlineCode(language, text) => out.push(Inline::Code(
                Attr::new("", language.into_iter().collect(), vec![]),
                text,
            )),
            Kind::Verbatim(text) => out.push(Inline::Code(Attr::default(), text)),
            Kind::Word(ref name) if name == "end" => {
                return Err(self.error_at(&tok, "unexpected \\end"));
            }
            Kind::Word(ref name)
                if name == "begin"
                    && matches!(until, Until::Close | Until::Argument | Until::Bracket)
                    && self
                        .environment_name_ahead_of_argument()
                        .is_none_or(|environment| !is_inline_environment(&environment)) =>
            {
                return Err(self.error_at(&tok, "unexpected \\begin"));
            }
            Kind::Word(name) if self.is_active_definition(&name) => {
                self.definition(
                    &name,
                    SourcePos::new(self.source_name.as_str(), tok.line, tok.column),
                )?;
            }
            Kind::Word(name) => {
                self.nested(|parser| parser.command(&name, &tok.text, tok.depth, out, until))?
            }
        }
        Ok(())
    }

    fn block_in_argument(&mut self) -> Stop {
        self.bump();
        self.skip_word_spaces();
        if self.peek_raw().is_some_and(|tok| tok.kind == Kind::Open) {
            let mut depth = self.depth;
            for tok in self.scan() {
                match tok.kind {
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

    fn punctuation(&mut self, c: char, out: &mut Inlines, until: Until) -> R<()> {
        if self.code_text > 0 {
            out.push_str(&c.to_string());
            return Ok(());
        }
        let next_is = |parser: &Self, wanted: char| {
            parser
                .peek_raw()
                .is_some_and(|tok| tok.kind == Kind::Other(wanted))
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
                let inner = self.nested(|parser| parser.inlines(Until::Quote(kind)))?;
                if next_is(self, '\'') {
                    self.bump();
                    if kind == QuoteType::DoubleQuote {
                        self.bump();
                    }
                    out.push(Inline::Quoted(kind, inner.0));
                } else {
                    out.push_str(if kind == QuoteType::DoubleQuote {
                        "\u{201c}"
                    } else {
                        "\u{2018}"
                    });
                    out.append(inner);
                }
            }
            '\'' if next_is(self, '\'') && !matches!(until, Until::Quote(_)) => {
                self.bump();
                out.push_str("\u{201d}");
            }
            '\'' => out.push_str("\u{2019}"),
            c => out.push_str(&c.to_string()),
        }
        Ok(())
    }

    fn symbol(&mut self, c: char, out: &mut Inlines) -> R<()> {
        match c {
            '%' | '&' | '$' | '#' | '_' | '{' | '}' => out.push_str(&c.to_string()),
            ',' => out.push_str("\u{2006}"),
            '-' => out.push_str("\u{ad}"),
            ' ' | '\n' | '\t' => {
                out.push_str(NBSP);
                while self
                    .peek_raw()
                    .is_some_and(|tok| matches!(tok.kind, Kind::Space | Kind::Newline))
                {
                    self.bump();
                }
            }
            '\\' => {
                self.skip_spaces();
                if self
                    .peek_raw()
                    .is_some_and(|tok| tok.kind == Kind::Par && tok.text.matches('\n').count() > 1)
                {
                    self.bump();
                    self.skip_spaces();
                } else {
                    self.bracket_tokens();
                }
                out.push(Inline::LineBreak);
            }
            '(' => {
                let text = self.math_until(|kind| *kind == Kind::Symbol(')'))?;
                out.push(Inline::Math(MathType::InlineMath, text));
            }
            '[' => {
                let text = self.math_until(|kind| *kind == Kind::Symbol(']'))?;
                out.push(Inline::Math(MathType::DisplayMath, text));
            }
            '^' | '~'
                if self.code_text > 0
                    && self.peek_raw().is_some_and(|tok| tok.kind == Kind::Close) =>
            {
                out.push_str(&c.to_string());
            }
            '\'' | '`' | '^' | '"' | '~' | '=' | '.' => self.accent(c, out)?,
            _ => {}
        }
        Ok(())
    }

    fn dollar_math(&mut self, out: &mut Inlines) -> R<()> {
        if self.peek_raw().is_some_and(|tok| tok.kind == Kind::Dollar) {
            if self.field.is_none()
                && self.macros.is_empty()
                && !self.scan().skip(1).any(|tok| tok.kind == Kind::Dollar)
            {
                self.bump();
                out.push(Inline::Math(MathType::InlineMath, Text::new()));
                return Ok(());
            }
            self.bump();
            let text = self.math_until(|kind| *kind == Kind::Dollar)?;
            if !self.peek_raw().is_some_and(|tok| tok.kind == Kind::Dollar) {
                return Err(self.unexpected());
            }
            self.bump();
            out.push(Inline::Math(MathType::DisplayMath, text));
        } else {
            let text = self.math_until(|kind| *kind == Kind::Dollar)?;
            out.push(Inline::Math(MathType::InlineMath, text));
        }
        Ok(())
    }

    /// The source text up to a closing token, which it consumes.
    fn math_until(&mut self, closes: impl Fn(&Kind) -> bool) -> R<Text> {
        let previous = self.math_mode.replace(true);
        let result = self.math_tokens_until(closes);
        self.math_mode = previous;
        result
    }

    fn math_tokens_until(&mut self, closes: impl Fn(&Kind) -> bool) -> R<Text> {
        let mut text = Text::new();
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
            if groups == 0 && closes(&tok.kind) {
                break;
            }
            match tok.kind {
                Kind::Open => groups += 1,
                Kind::Close => groups = groups.saturating_sub(1),
                _ => {}
            }
            if previous_word && matches!(tok.kind, Kind::Letters(_)) {
                text.push(' ');
            }
            previous_word = tok.depth > 0 && matches!(tok.kind, Kind::Word(_));
            text.push_str(&tok.text);
            if matches!(tok.kind, Kind::Symbol(' ' | '\n' | '\t')) {
                escaped_space_end = text.len();
            }
        }
        text.truncate(text.trim_end().len().max(escaped_space_end));
        Ok(text.trim_start().to_owned())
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
        let grouped = self.peek_raw().is_some_and(|tok| tok.kind == Kind::Open);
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
                tok.kind,
                Kind::Word(_) | Kind::Symbol(_) | Kind::Open | Kind::Tilde
            )
        };
        if grouped && tokens.len() > 1 && tokens.iter().any(markup) {
            // The argument is read as inlines, and the accent
            // goes on the first character of a leading `Str` only.
            let mut inlines = self.inlines_of(tokens)?;
            if let Some(Inline::Str(text)) = inlines.first_mut() {
                let mut chars = text.chars();
                if let Some(base) = chars.next() {
                    *text = format!("{}{}", nfc(&format!("{base}{combining}")), chars.as_str());
                }
            }
            out.append(Inlines(inlines));
            return Ok(());
        }
        let text = match tokens.as_slice() {
            [
                Tok {
                    kind: Kind::Word(word),
                    ..
                },
            ] => {
                if !grouped {
                    self.skip_word_spaces();
                }
                letter_symbol(word).map_or_else(|| tokens_text(&tokens), Text::from)
            }
            _ => tokens_text(&tokens),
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
                    '~' | '\'' | '`' | '^' => out.push_str(&accent.to_string()),
                    _ => out.push_str(&combining.to_string()),
                }
            }
            return Ok(());
        };
        out.push_str(&nfc(&format!("{base}{combining}")));
        out.push_str(chars.as_str());
        Ok(())
    }
}

/// Moves the spaces at the ends of `content` out of the element, as the
/// `extractSpaces` rule of Pandoc does for `\emph{ x }`.
pub(super) fn push_extracting_spaces(
    out: &mut Inlines,
    mut content: Vec<Inline>,
    wrap: impl FnOnce(Vec<Inline>) -> Inline,
) {
    let is_space = |inline: &Inline| matches!(inline, Inline::Space | Inline::SoftBreak);
    let lead = content.first().filter(|inline| is_space(inline)).cloned();
    if lead.is_some() {
        content.remove(0);
    }
    let trail = if content.last().is_some_and(is_space) {
        content.pop()
    } else {
        None
    };
    if let Some(space) = lead {
        out.push(space);
    }
    out.push(wrap(content));
    if let Some(space) = trail {
        out.push(space);
    }
}

pub(super) fn letter_symbol(name: &str) -> Option<&'static str> {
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
