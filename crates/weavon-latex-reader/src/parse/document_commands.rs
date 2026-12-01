use super::*;

impl<'c> Parser<'c> {
    pub(super) fn blocks(&mut self, end: End) -> R<Vec<Block>> {
        let mut blocks = Vec::new();
        self.blocks_into(&mut blocks, end)?;
        Ok(blocks)
    }

    /// The blocks up to `end`. On an error, `blocks` holds the blocks before it.
    pub(super) fn blocks_into(&mut self, blocks: &mut Vec<Block>, end: End) -> R<()> {
        let mut rounds = Rounds::default();
        while let Some(kind) = self.peek_kind()? {
            self.round(&mut rounds)?;
            if let Kind::Word(name) = &kind {
                self.check_argument(name, 1)?;
            }
            match kind {
                Kind::Par if self.peek_raw().is_some_and(|tok| tok.text == "\\par") => {
                    self.bump();
                    self.star();
                    self.skip_options()?;
                }
                Kind::Par | Kind::Space | Kind::Newline | Kind::Comment => {
                    self.bump();
                }
                Kind::Close if end == End::Close => break,
                Kind::Close if let End::Environment(name) | End::Item(name) = end => {
                    let message = format!("unexpected }}\nexpecting \\end{{{name}}}");
                    return Err(self
                        .peek_raw()
                        .map_or(Stop::Unexpected(Text::new()), |tok| {
                            self.error_at(tok, &message)
                        }));
                }
                Kind::Close if self.depth == self.top_depth => return Err(self.unexpected()),
                Kind::Close => {
                    self.bump();
                }
                Kind::Word(name) if name == "end" => {
                    let ahead = self.environment_name_ahead();
                    if matches!(end, End::Environment(n) | End::Item(n) if Some(n) == ahead.as_deref())
                    {
                        break;
                    }
                    return Err(self.stray_end(end));
                }
                Kind::Word(name) if name == "item" && matches!(end, End::Item(_)) => break,
                Kind::Word(name) if name == "begin" => {
                    let environment = self.environment_name_ahead().unwrap_or_default();
                    if environment == "document"
                        && (matches!(end, End::Item(_))
                            || self.copies == self.cell_copies && self.copies > 0)
                    {
                        return Err(Stop::NestedDocument);
                    }
                    let class = self.classify_environment(&environment);
                    if class.kind == EnvironmentKind::Math {
                        self.paragraph(blocks)?;
                    } else {
                        let mut parsed = Vec::new();
                        self.group(|parser| {
                            parser.environment(
                                &environment,
                                class,
                                &mut parsed,
                                matches!(end, End::Item(_)),
                            )
                        })?;
                        blocks.extend(parsed);
                    }
                }
                Kind::Word(name) if self.block_command(&name, blocks)? => {}
                Kind::Open if self.group_holds_block() => {
                    let control_group = self
                        .bump()
                        .is_some_and(|tok| tok.text.starts_with("\\begingroup"));
                    // The control words delimit an inline group only.
                    // When the body has blocks, they leave definitions in scope.
                    let inner = if control_group {
                        self.nested(|parser| parser.blocks(End::Close))?
                    } else {
                        self.group(|parser| parser.blocks(End::Close))?
                    };
                    self.close_group()?;
                    blocks.extend(inner);
                }
                _ => self.paragraph(blocks)?,
            }
        }
        Ok(())
    }

    /// The parse error of Pandoc for an `\end` that closes no open
    /// environment: inside an environment it names the environment after
    /// the `\end{...}`; at the top level it shows the token.
    fn stray_end(&mut self, end: End) -> Stop {
        match end {
            End::Environment(name) | End::Item(name) => {
                self.bump();
                let expecting = format!("expecting \\end{{{name}}}");
                self.skip_spaces();
                match self.peek_raw() {
                    Some(tok) if tok.kind != Kind::Open => {
                        self.error_at(tok, &format!("unexpected {}\n{expecting}", tok.text))
                    }
                    _ => {
                        self.argument_tokens();
                        let SourcePos { line, column, .. } = self.position_of_next();
                        self.error_at_position(line, column, &expecting)
                    }
                }
            }
            End::Input if self.copies == 0 => self.unexpected(),
            End::Input | End::Close => self.unexpected_word(),
        }
    }

    /// `unexpected \NAME` at the next token.
    pub(super) fn unexpected_word(&self) -> Stop {
        self.peek_raw()
            .map_or(Stop::Unexpected(Text::new()), |tok| {
                let spelling = self.diagnostic_spelling(tok, self.scan().nth(1));
                self.error_at(tok, &format!("unexpected {spelling}"))
            })
    }

    pub(super) fn diagnostic_spelling(&self, tok: &Tok, next: Option<&Tok>) -> Text {
        match tok.kind {
            Kind::Par | Kind::Newline if tok.text.starts_with('\n') => "\n".into(),
            Kind::Word(_) | Kind::Par => match next.filter(|next| next.kind == Kind::Space) {
                Some(space) => format!("{}{}", tok.text, space.text),
                None => tok.text.clone(),
            },
            _ => tok.text.clone(),
        }
    }

    /// A paragraph. It consumes one token at least, so that each loop
    /// that calls it ends.
    fn paragraph(&mut self, blocks: &mut Vec<Block>) -> R<()> {
        let before = self.bumps;
        let mut inlines = Inlines::default();
        let read = self.inlines_into(&mut inlines, Until::Paragraph);
        inlines.flush_into(blocks);
        read?;
        if self.bumps == before {
            self.bump();
        }
        Ok(())
    }

    /// Handles a command that makes a block. Returns false for other commands.
    fn block_command(&mut self, name: &str, blocks: &mut Vec<Block>) -> R<bool> {
        if name == "minisec" {
            self.bump();
            self.skip_word_spaces();
            self.star();
            let title = self.argument_inlines_untrimmed()?;
            self.heading(6, None, title, blocks)?;
            if let Some(Block::Header(_, attr, _)) = blocks.last_mut() {
                attr.classes.push("unlisted".into());
            }
            return Ok(true);
        }
        if let Some(base) = sectioning_level(name) {
            self.bump();
            self.skip_word_spaces();
            let star = self.star();
            self.skip_options()?;
            let title = self.argument_inlines_untrimmed()?;
            self.heading(
                base + self.level_offset,
                (!star).then_some(base),
                title,
                blocks,
            )?;
            return Ok(true);
        }
        match name {
            "rule" => {
                self.bump();
                self.star();
                self.skip_options()?;
                for _ in 0..2 {
                    self.skip_spaces();
                    match self.peek_raw() {
                        Some(tok) if tok.is_word("end") => {
                            return Err(self.error_at(tok, "unexpected \\end"));
                        }
                        Some(Tok {
                            kind: Kind::Open, ..
                        }) => {
                            self.bump();
                            if !self.tokens_until_close_or_end().1 {
                                self.ends_inside("unexpected ()")?;
                            }
                        }
                        _ => {
                            if self.argument_tokens().is_none() {
                                self.ends_inside("unexpected end of input")?;
                            }
                        }
                    }
                }
                blocks.push(Block::HorizontalRule);
                Ok(true)
            }
            "hypertarget" => {
                self.bump();
                self.star();
                let label = self.argument_text()?;
                let body = self.argument_blocks()?;
                if matches!(body.as_slice(), [Block::Header(_, attr, _)] if attr.id == label) {
                    blocks.extend(body);
                } else {
                    blocks.push(Block::Div(Attr::new(label, vec![], vec![]), body));
                }
                Ok(true)
            }
            "title" | "author" | "date" => {
                self.bump();
                self.star();
                self.skip_options()?;
                let tokens = self.argument_tokens().unwrap_or_default();
                let value = if name == "author" {
                    let mut authors = Vec::new();
                    for part in split_on_word(tokens, "and") {
                        authors.push(MetaValue::MetaInlines(self.inlines_of(part)?));
                    }
                    MetaValue::MetaList(authors)
                } else {
                    MetaValue::MetaInlines(self.inlines_of(tokens)?)
                };
                self.append_meta(name, value);
                Ok(true)
            }
            "caption" => {
                self.bump();
                self.star();
                let short = if self.bracket_gap().is_some_and(|(_, line_end)| line_end) {
                    None
                } else {
                    self.bracket_inlines()?
                };
                self.skip_blank();
                let long = self.argument_inlines()?;
                if let Some(float) = self.floats.last_mut() {
                    float.caption = Some((short, long));
                }
                Ok(true)
            }
            "item" | "raggedright" => {
                self.bump();
                self.skip_word_spaces();
                self.star();
                if name == "item" {
                    self.skip_options()?;
                }
                Ok(true)
            }
            "bibliography" | "addbibresource" => {
                self.bump();
                self.star();
                self.skip_options()?;
                let names = self.argument_text()?;
                for name in names
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    let filename = std::path::Path::new(name).with_extension("bib");
                    let value = MetaValue::MetaInlines(vec![Inline::Str(
                        filename.to_string_lossy().into_owned(),
                    )]);
                    self.meta
                        .0
                        .entry("bibliography".into())
                        .and_modify(|entries| {
                            if let MetaValue::MetaList(entries) = entries {
                                entries.push(value.clone());
                            }
                        })
                        .or_insert_with(|| MetaValue::MetaList(vec![value]));
                }
                Ok(true)
            }
            "epigraph" => {
                self.bump();
                let mut content = self.argument_blocks()?;
                content.extend(self.argument_blocks()?);
                blocks.push(Block::Div(
                    Attr::new("", vec![name.into()], vec![]),
                    content,
                ));
                Ok(true)
            }
            "parbox" => {
                self.bump();
                self.star();
                self.skip_options()?;
                self.argument_tokens();
                blocks.extend(self.argument_blocks()?);
                Ok(true)
            }
            "write" if self.write_stream() => {
                self.start_record();
                self.bump();
                self.bump();
                self.argument_tokens();
                let raw = self.stop_record();
                if self.raw_tex() {
                    blocks.push(Block::RawBlock(Format::new("latex"), raw));
                }
                Ok(true)
            }
            "hskip" | "kern" if self.raw_tex() && self.field.is_none() => {
                let source = self.bump().map_or_else(Text::new, |token| token.text);
                let mut content = Inlines::default();
                self.skip_dimension(name, &source, &mut content)?;
                if matches!(
                    self.scan()
                        .find(|tok| tok.kind != Kind::Space)
                        .map(|tok| &tok.kind),
                    None | Some(Kind::Newline | Kind::Par)
                ) && let [Inline::RawInline(_, text)] = content.0.as_mut_slice()
                {
                    blocks.push(Block::RawBlock(Format::new("latex"), std::mem::take(text)));
                } else {
                    self.inlines_into(&mut content, Until::Paragraph)?;
                    content.flush_into(blocks);
                }
                Ok(true)
            }
            "endinput" if !self.raw_tex() => {
                self.finished = true;
                Ok(true)
            }
            "subfile" if self.raw_tex() => {
                let raw = self.unknown_command_raw()?;
                blocks.push(Block::RawBlock(Format::new("latex"), raw));
                Ok(true)
            }
            "subfile" => {
                let depth = self.bump().map_or(0, |tok| tok.depth);
                self.skip_options()?;
                self.include_file(depth, true)?;
                Ok(true)
            }
            "include" if !self.raw_tex() => {
                let depth = self.bump().map_or(0, |tok| tok.depth);
                self.star();
                self.skip_options()?;
                self.include_file(depth, false)?;
                Ok(true)
            }
            "newtheorem" | "theoremstyle" => {
                self.theorem_definition(name)?;
                Ok(true)
            }
            "lstinputlisting" => {
                self.bump();
                let options = self
                    .bracket_tokens()
                    .map_or_else(Text::new, |tokens| tokens_text(&tokens));
                let path = self.argument_text()?;
                let mut attr = code_attributes("lstlisting", &format!("[{options}]")).0;
                if attr.classes.is_empty()
                    && let Some(class) = listing_extension(&path)
                {
                    attr.classes.push(class.into());
                }
                let limit =
                    usize::try_from(self.context.limits.max_input_size).unwrap_or(usize::MAX);
                let text = self.file_contents.get(&path).cloned().or_else(|| {
                    self.context
                        .read_file_limited(&path, limit)
                        .ok()
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                });
                if let Some(text) = text {
                    blocks.push(Block::CodeBlock(
                        attr,
                        text.trim_end_matches(['\r', '\n']).into(),
                    ));
                } else {
                    self.context.report(LogMessage::CouldNotLoadIncludeFile(
                        path,
                        self.position_of_next(),
                    ));
                }
                Ok(true)
            }
            "setmainlanguage" | "setdefaultlanguage" => {
                self.bump();
                self.caption_language()?;
                Ok(true)
            }
            "graphicspath" => {
                self.bump();
                self.expand()?;
                self.star();
                self.argument_tokens();
                Ok(true)
            }
            "maketitle" | "bibliographystyle" | "usepackage" | "listoffigures" | "listoftables"
            | "addtocounter" | "include" => {
                let raw = self.unknown_command_raw()?;
                if self.raw_tex() && (!self.in_preamble || name == "maketitle") {
                    blocks.push(Block::RawBlock(Format::new("latex"), raw));
                }
                Ok(true)
            }
            "documentclass" => {
                self.unknown_command_raw()?;
                if !self.in_preamble {
                    self.preamble(blocks)?;
                }
                Ok(true)
            }
            "textcolor" | "colorbox" if self.color_holds_block() => {
                self.bump();
                let attr = self.color_attributes(name)?;
                blocks.push(Block::Div(attr, self.argument_blocks()?));
                Ok(true)
            }
            "blockquote" | "blockcquote" | "foreignblockquote" => {
                self.bump();
                self.skip_word_spaces();
                let language = if name == "foreignblockquote" {
                    babel_language(&self.argument_text()?)
                } else {
                    None
                };
                let citation = if name == "blockcquote" {
                    let first = self.bracket_inlines()?;
                    let second = if first.is_some() {
                        self.bracket_inlines()?
                    } else {
                        None
                    };
                    let keys = self.argument_text()?;
                    Some(key_group(
                        CitationMode::NormalCitation,
                        (first, second),
                        &keys,
                    ))
                } else {
                    None
                };
                let attribution = if citation.is_none() {
                    let text = self.bracket_inlines()?;
                    if text.is_some() {
                        self.bracket_inlines()?;
                    }
                    text
                } else {
                    None
                };
                let mut body = self.argument_blocks()?;
                if let Some(text) = attribution.filter(|text| !text.is_empty()) {
                    body.push(Block::Para(text));
                }
                if let Some(language) = language {
                    body = vec![Block::Div(language_attr(language), body)];
                }
                if let Some(citations) = citation {
                    body.push(Block::Para(vec![Inline::Cite(citations, vec![])]));
                }
                blocks.push(Block::BlockQuote(body));
                Ok(true)
            }
            "DeclareTitlecaseExclusions" => {
                self.bump();
                self.titlecase_exclusions = self
                    .argument_text()?
                    .split(',')
                    .map(|word| word.trim().to_lowercase())
                    .collect();
                Ok(true)
            }
            "ExplSyntaxOn" | "ExplSyntaxOff" if !self.raw_tex() => {
                self.bump();
                self.skip_spaces();
                Ok(true)
            }
            _ if self.is_active_definition(name) => {
                if let Some(tok) = self.bump() {
                    let pos = SourcePos::new(self.source_name.as_str(), tok.line, tok.column);
                    self.definition(name, pos)?;
                }
                Ok(true)
            }
            _ if is_definition(name) => {
                let raw = self.definition_raw();
                blocks.push(Block::RawBlock(Format::new("latex"), raw));
                Ok(true)
            }
            _ if self.raw_tex()
                && is_latex_unknown_command(name)
                && !self.is_active_definition(name) =>
            {
                self.start_record();
                let mut consumed = Vec::new();
                self.unknown_command_tokens(&mut consumed);
                let raw = self.stop_record();
                let alone = matches!(
                    self.peek_raw().map(|tok| &tok.kind),
                    None | Some(Kind::Par | Kind::Newline)
                );
                if alone {
                    let raw = if consumed
                        .iter()
                        .skip(1)
                        .any(|tok| self.expands_raw_token(tok))
                    {
                        tokens_text(&self.expand_tokens(consumed)?)
                    } else {
                        raw
                    };
                    blocks.push(Block::RawBlock(Format::new("latex"), raw));
                    return Ok(true);
                }
                self.unread(consumed);
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    pub(super) fn append_meta(&mut self, name: &str, value: MetaValue) {
        use std::collections::btree_map::Entry;
        match self.meta.0.entry(name.into()) {
            Entry::Vacant(entry) => {
                entry.insert(value);
            }
            Entry::Occupied(mut entry) => match entry.get_mut() {
                MetaValue::MetaList(values) => match value {
                    MetaValue::MetaList(more) => values.extend(more),
                    value => values.push(value),
                },
                current => {
                    let previous = std::mem::replace(current, MetaValue::MetaList(Vec::new()));
                    *current = MetaValue::MetaList(vec![previous, value]);
                }
            },
        }
    }

    /// A heading. `numbered` is the LaTeX level of a numbered section
    /// (`-1` for `\part`, `0` for `\chapter`); a label directly after it
    /// gets the section number for `\ref`.
    fn heading(
        &mut self,
        level: i64,
        numbered: Option<i64>,
        title: Vec<Inline>,
        blocks: &mut Vec<Block>,
    ) -> R<()> {
        let mut attr = Attr::default();
        if numbered.is_none() {
            attr.classes.push("unnumbered".into());
        }
        let number = numbered.and_then(|unit| self.count_section(unit));
        self.skip_blank();
        if self.peek_raw().is_some_and(|tok| tok.is_word("label")) {
            self.bump();
            attr.id = self.argument_text()?;
            self.identifiers.register(&attr.id);
            if let Some(number) = number {
                self.section_numbers.insert(attr.id.clone(), number);
            }
        }
        if attr.id.is_empty() && self.extensions.contains(Extension::AutoIdentifiers) {
            attr.id = self
                .identifiers
                .unique(&auto_identifier(&title, self.extensions));
        }
        blocks.push(Block::Header(level, attr, title));
        Ok(())
    }

    /// Counts a numbered section of LaTeX level `unit` and gives its number,
    /// as Pandoc prints it for `\ref`: from the chapter when a chapter was
    /// counted, else from the section (`0.1` for a first `\subsection`).
    /// A part has no number.
    fn count_section(&mut self, unit: i64) -> Option<Text> {
        let unit = usize::try_from(unit).ok()?.min(self.sections.len() - 1);
        self.sections[unit] = self.sections[unit].saturating_add(1);
        self.sections[unit + 1..].fill(0);
        if unit == 0 {
            self.float_counts = [0; 2];
        }
        let first = usize::from(self.sections[0] == 0);
        let parts: Vec<Text> = self.sections[first.min(unit)..=unit]
            .iter()
            .map(u64::to_string)
            .collect();
        Some(parts.join("."))
    }

    pub(super) fn include_file(&mut self, depth: u32, subfile: bool) -> R<()> {
        let argument = self.argument_text_with(false, |tok| tok.kind != Kind::Comment)?;
        if self.field.is_some() {
            return Ok(());
        }
        let name = argument.trim();
        let pos = self.position_of_next();
        let path = if std::path::Path::new(name).extension().is_some() {
            name.to_owned()
        } else {
            format!("{name}.tex")
        };
        let limit = usize::try_from(self.context.limits.max_input_size).unwrap_or(usize::MAX);
        let Ok(bytes) = self.context.read_file_limited(&path, limit) else {
            let warning = LogMessage::CouldNotLoadIncludeFile(path, pos);
            if self.cell_copies > 0 {
                self.context.report(warning.clone());
            }
            self.context.report(warning);
            return Ok(());
        };
        let text = String::from_utf8_lossy(&bytes).replace('\r', "");
        let mut tokens = tokenize(&text, self.extensions.contains(Extension::LiterateHaskell));
        let mut groups = 0usize;
        if let Some(end) = tokens.iter().position(|tok| {
            match tok.kind {
                Kind::Open => groups += 1,
                Kind::Close => groups = groups.saturating_sub(1),
                _ => {}
            }
            groups == 0 && tok.is_word("endinput")
        }) {
            tokens.truncate(end);
        }
        if subfile
            && let Some(begin) = tokens.iter().enumerate().find_map(|(index, tok)| {
                tok.is_word("begin")
                    .then(|| after_document(&tokens[index + 1..]))
                    .flatten()
                    .map(|length| index + 1 + length)
            })
        {
            let end = tokens[begin..]
                .iter()
                .rposition(|tok| tok.is_word("end"))
                .filter(|&index| after_document(&tokens[begin + index + 1..]).is_some())
                .map_or(tokens.len(), |index| begin + index);
            tokens.truncate(end);
            tokens.drain(..begin);
        }
        self.push_tokens(&path, depth, tokens)
    }

    /// The preamble after `\documentclass`: definitions and metadata count,
    /// other content does not.
    fn preamble(&mut self, blocks: &mut Vec<Block>) -> R<()> {
        let outer = std::mem::replace(&mut self.in_preamble, true);
        let preamble = self.preamble_items(blocks);
        self.in_preamble = outer;
        preamble
    }

    fn preamble_items(&mut self, blocks: &mut Vec<Block>) -> R<()> {
        let mut rounds = Rounds::default();
        loop {
            self.round(&mut rounds)?;
            let Some(kind) = self.peek_kind()? else {
                return Ok(());
            };
            if kind == Kind::Word("begin".into())
                && self.environment_name_ahead().as_deref() == Some("document")
            {
                return Ok(());
            }
            let mut ignored = Vec::new();
            match kind {
                Kind::Word(name) if is_definition(&name) && !self.is_active_definition(&name) => {
                    blocks.push(Block::RawBlock(Format::new("latex"), self.definition_raw()));
                }
                Kind::Word(name)
                    if name == "begin"
                        && let Some(environment) = self.environment_name_ahead()
                        && environment_class(&environment, false).kind
                            == EnvironmentKind::FileContents =>
                {
                    self.known_environment(
                        &environment,
                        EnvironmentKind::FileContents,
                        &mut ignored,
                        false,
                    )?;
                }
                Kind::Word(name) if self.block_command(&name, &mut ignored)? => {}
                _ => {
                    self.nested(|parser| parser.inline(&mut Inlines::default(), Until::Paragraph))?;
                }
            }
        }
    }

    /// Wraps the rest of the group in an element, for a declaration such as `\bf`.
    pub(super) fn declaration(
        &mut self,
        until: Until,
        out: &mut Inlines,
        wrap: impl FnOnce(Vec<Inline>) -> Inline,
    ) -> R<()> {
        self.skip_word_spaces();
        let rest = self.inlines(until)?;
        push_extracting_spaces(out, rest.0, wrap);
        Ok(())
    }
}

pub(super) fn trim_number(value: f64) -> Text {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_owned()
}

fn split_on_word(tokens: Vec<Tok>, word: &str) -> Vec<Vec<Tok>> {
    let mut parts = vec![Vec::new()];
    for tok in tokens {
        if tok.is_word(word) {
            parts.push(Vec::new());
        } else if let Some(part) = parts.last_mut() {
            part.push(tok);
        }
    }
    parts
}

/// The heading level of a sectioning command before the shift of `\part`
/// and `\chapter`.
pub(super) fn sectioning_level(name: &str) -> Option<i64> {
    Some(match name {
        "part" => -1,
        "chapter" => 0,
        "section" => 1,
        "subsection" => 2,
        "subsubsection" => 3,
        "paragraph" => 4,
        "subparagraph" => 5,
        _ => return None,
    })
}
