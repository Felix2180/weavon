use super::*;

impl<'a, 'c> Parser<'a, 'c> {
    pub(super) fn blocks(&mut self, end: End) -> R<Vec<Block>> {
        let mut blocks = if matches!(end, End::Input | End::Environment("document")) {
            Vec::with_capacity((self.input_tokens / 64).min(16_384))
        } else {
            Vec::new()
        };
        self.blocks_into(&mut blocks, end)?;
        Ok(blocks)
    }

    /// The blocks up to `end`. On an error, `blocks` holds the blocks before it.
    pub(super) fn blocks_into(&mut self, blocks: &mut Vec<Block>, end: End) -> R<()> {
        let mut rounds = Rounds::default();
        // The span state of the last round: its start, the block count and
        // the recorder mark before it.
        let mut span_round = None;
        loop {
            if self.spans.is_some() {
                self.finish_span_round(span_round.take(), blocks);
                span_round = self
                    .source_start()
                    .zip(self.spans.as_ref().map(weavon_core::SpanRecorder::mark))
                    .map(|(start, mark)| (start, blocks.len(), mark));
            }
            let Some(kind) = self.peek_kind()? else {
                break;
            };
            self.round(&mut rounds)?;
            if kind == Kind::Word {
                let word = self
                    .peek_raw()
                    .and_then(|tok| self.tok_word_cow(tok))
                    .unwrap_or_default();
                self.check_argument(&word, 1)?;
                if word == "end" {
                    let ahead = self.environment_name_ahead_cow();
                    if matches!(end, End::Environment(n) | End::Item(n) if Some(n) == ahead.as_deref())
                    {
                        break;
                    }
                    return Err(self.stray_end(end));
                }
                if word == "item" && matches!(end, End::Item(_)) {
                    break;
                }
                if word == "begin" {
                    let environment = self.environment_name_ahead_cow().unwrap_or_default();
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
                        let prev_len = blocks.len();
                        if let Err(err) = self.group(|parser| {
                            parser.environment(
                                &environment,
                                class,
                                blocks,
                                matches!(end, End::Item(_)),
                            )
                        }) {
                            blocks.truncate(prev_len);
                            return Err(err);
                        }
                    }
                    continue;
                }
                if self.block_command(&word, blocks)? {
                    continue;
                }
                self.paragraph(blocks)?;
                continue;
            }
            match kind {
                Kind::Par
                    if self
                        .peek_raw()
                        .is_some_and(|tok| self.tok_text(tok) == "\\par") =>
                {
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
                        .map_or(Stop::Unexpected(Text::default()), |tok| {
                            self.error_at(tok, &message)
                        }));
                }
                Kind::Close if self.depth == self.top_depth => return Err(self.unexpected()),
                Kind::Close => {
                    self.bump();
                }
                Kind::Open if self.group_holds_block() => {
                    let control_group = self
                        .bump()
                        .is_some_and(|tok| self.tok_text(&tok).starts_with("\\begingroup"));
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
        self.finish_span_round(span_round, blocks);
        Ok(())
    }

    /// Records the span of the block that the last round of `blocks_into`
    /// made. A round that made no block removes its records. A round that
    /// made several blocks, for example `\begin{document}`, keeps the
    /// records of its blocks and records no node of its own.
    fn finish_span_round(
        &mut self,
        round: Option<(usize, usize, weavon_core::spans::RecorderMark)>,
        blocks: &[Block],
    ) {
        let Some((start, count, mark)) = round else {
            return;
        };
        match blocks.get(count..) {
            Some([block]) => self.record_span(weavon_core::NodeKind::of_block(block), start),
            Some([_, _, ..]) => {}
            _ => {
                if let Some(recorder) = self.spans.as_mut() {
                    recorder.truncate(mark);
                }
            }
        }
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
                    Some(tok) if tok.kind() != Kind::Open => self.error_at(
                        tok,
                        &format!("unexpected {}\n{expecting}", self.tok_text(tok)),
                    ),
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
            .map_or(Stop::Unexpected(Text::default()), |tok| {
                let spelling = self.diagnostic_spelling(tok, self.scan().nth(1));
                self.error_at(tok, &format!("unexpected {spelling}"))
            })
    }

    pub(super) fn diagnostic_spelling(&self, tok: &Tok, next: Option<&Tok>) -> Text {
        let raw_text = self.tok_text(tok);
        let text = if tok.tag() == KindTag::TextRun {
            raw_text.split(' ').next().unwrap_or(raw_text)
        } else {
            raw_text
        };
        match tok.kind() {
            Kind::Par | Kind::Newline if text.starts_with('\n') => "\n".into(),
            Kind::Word | Kind::Par => match next.filter(|next| next.kind() == Kind::Space) {
                Some(space) => {
                    let mut out = Text::new(text);
                    out.push_str(self.tok_text(space));
                    out
                }
                None => weavon_ast::Text::new(text),
            },
            _ => weavon_ast::Text::new(text),
        }
    }

    /// A paragraph. It consumes one token at least, so that each loop
    /// that calls it ends.
    fn paragraph(&mut self, blocks: &mut Vec<Block>) -> R<()> {
        let before = self.bumps;
        let mut inlines = self.take_inlines();
        let read = self.inlines_into_trimmed(&mut inlines, Until::Paragraph);
        let trimmed = self.finish_inlines_trimmed(inlines);
        if !trimmed.is_empty() {
            blocks.push(Block::Para(trimmed));
        }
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
            if let Some(Block::Header(b)) = blocks.last_mut() {
                b.1.classes.push("unlisted".into());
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
                        Some(tok) if self.is_word(tok, "end") => {
                            return Err(self.error_at(tok, "unexpected \\end"));
                        }
                        Some(tok) if tok.kind() == Kind::Open => {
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
                if matches!(body.as_slice(), [Block::Header(b)] if b.1.id == label) {
                    blocks.extend(body);
                } else {
                    blocks.push(Block::div(Attr::new(label, vec![], vec![]), body));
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
                    for part in split_on_word(tokens, "and", self.input, &self.pool) {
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
                    let value = MetaValue::MetaInlines(vec![Inline::Str(Text::new(
                        filename.to_string_lossy().as_ref(),
                    ))]);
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
                blocks.push(Block::div(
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
                    blocks.push(Block::raw_block(Format::new("latex"), raw));
                }
                Ok(true)
            }
            "hskip" | "kern" if self.raw_tex() && self.field.is_none() => {
                let source = self
                    .bump()
                    .map(|token| self.tok_text_cow(&token))
                    .unwrap_or_default();
                let mut content = self.take_inlines();
                if let Err(err) = self.skip_dimension(name, &source, &mut content) {
                    self.recycle_inlines(content);
                    return Err(err);
                }
                if matches!(
                    self.scan()
                        .find(|tok| tok.kind() != Kind::Space)
                        .map(|tok| tok.kind()),
                    None | Some(Kind::Newline | Kind::Par)
                ) && let [Inline::RawInline(b)] = content.0.as_mut_slice()
                {
                    let (_, text) = &mut **b;
                    blocks.push(Block::raw_block(Format::new("latex"), std::mem::take(text)));
                    self.recycle_inlines(content);
                } else {
                    let read = self.inlines_into_trimmed(&mut content, Until::Paragraph);
                    let trimmed = self.finish_inlines_trimmed(content);
                    if !trimmed.is_empty() {
                        blocks.push(Block::Para(trimmed));
                    }
                    read?;
                }
                Ok(true)
            }
            "endinput" if !self.raw_tex() => {
                self.finished = true;
                Ok(true)
            }
            "subfile" if self.raw_tex() => {
                let raw = self.unknown_command_raw()?;
                blocks.push(Block::raw_block(Format::new("latex"), raw));
                Ok(true)
            }
            "subfile" => {
                let depth = self.bump().map_or(0, |tok| u32::from(tok.depth));
                self.skip_options()?;
                self.include_file(depth, true)?;
                Ok(true)
            }
            "include" if !self.raw_tex() => {
                let depth = self.bump().map_or(0, |tok| u32::from(tok.depth));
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
                    .map_or_else(Text::default, |tokens| self.tokens_text(&tokens));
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
                        .map(|bytes| Text::new(String::from_utf8_lossy(&bytes)))
                });
                if let Some(text) = text {
                    blocks.push(Block::code_block(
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
                    blocks.push(Block::raw_block(Format::new("latex"), raw));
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
                blocks.push(Block::div(attr, self.argument_blocks()?));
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
                    body = vec![Block::div(language_attr(language), body)];
                }
                if let Some(citations) = citation {
                    body.push(Block::Para(vec![Inline::cite(citations, vec![])]));
                }
                blocks.push(Block::BlockQuote(body));
                Ok(true)
            }
            "DeclareTitlecaseExclusions" => {
                self.bump();
                self.titlecase_exclusions = self
                    .argument_text()?
                    .split(',')
                    .map(|word| Text::from(word.trim().to_lowercase()))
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
                    let origin = self.tok_origin(&tok);
                    self.definition(name, origin)?;
                }
                Ok(true)
            }
            _ if is_definition(name) => {
                let raw = self.definition_raw();
                blocks.push(Block::raw_block(Format::new("latex"), raw));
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
                    self.peek_raw().map(|tok| tok.kind()),
                    None | Some(Kind::Par | Kind::Newline)
                );
                if alone {
                    let raw = if consumed
                        .iter()
                        .skip(1)
                        .any(|tok| self.expands_raw_token(tok))
                    {
                        let expanded = self.expand_tokens(consumed)?;
                        self.tokens_text(&expanded)
                    } else {
                        raw
                    };
                    blocks.push(Block::raw_block(Format::new("latex"), raw));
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
        if self
            .peek_raw()
            .is_some_and(|tok| self.is_word(tok, "label"))
        {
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
        blocks.push(Block::header(level, attr, title));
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
        let slice = &self.sections[first.min(unit)..=unit];
        let mut out = Text::with_capacity(slice.len() * 4);
        use std::fmt::Write;
        for (i, &val) in slice.iter().enumerate() {
            if i > 0 {
                out.push('.');
            }
            let _ = write!(out, "{val}");
        }
        Some(out)
    }

    pub(super) fn include_file(&mut self, depth: u32, subfile: bool) -> R<()> {
        let argument = self.argument_text_with(false, |tok| tok.kind() != Kind::Comment)?;
        if self.field.is_some() {
            return Ok(());
        }
        let name = argument.trim();
        let pos = self.position_of_next();
        let path = if std::path::Path::new(name).extension().is_some() {
            Text::new(name)
        } else {
            let mut p = Text::new(name);
            p.push_str(".tex");
            p
        };
        let remaining = self.max_input_bytes.saturating_sub(self.included_bytes);
        let bytes = match self.context.read_file_limited(&path, remaining) {
            Ok(bytes) => bytes,
            Err(weavon_core::Error::Io(ref msg)) if msg.contains("is larger than ") => {
                return Err(Stop::InputLimit);
            }
            Err(_) => {
                let warning = LogMessage::CouldNotLoadIncludeFile(path, pos);
                if self.cell_copies > 0 {
                    self.context.report(warning.clone());
                }
                self.context.report(warning);
                return Ok(());
            }
        };
        self.included_bytes = self
            .included_bytes
            .checked_add(bytes.len())
            .filter(|&total| total <= self.max_input_bytes)
            .ok_or(Stop::InputLimit)?;
        let text = String::from_utf8_lossy(&bytes).replace('\r', "");
        let mut temp_pool = TextPool::with_max_bytes(self.max_input_bytes);
        let mut tokens = tokenize_for_include(
            &text,
            &mut temp_pool,
            self.extensions.contains(Extension::LiterateHaskell),
        )?;
        if subfile
            && let Some(begin) = tokens.iter().enumerate().find_map(|(index, tok)| {
                tok.is_word("begin", &text, &temp_pool)
                    .then(|| after_document(&tokens[index + 1..], &text, &temp_pool))
                    .flatten()
                    .map(|length| index + 1 + length)
            })
        {
            let end = tokens[begin..]
                .iter()
                .rposition(|tok| tok.is_word("end", &text, &temp_pool))
                .filter(|&index| {
                    after_document(&tokens[begin + index + 1..], &text, &temp_pool).is_some()
                })
                .map_or(tokens.len(), |index| begin + index);
            tokens.truncate(end);
            tokens.drain(..begin);
        }
        self.pool
            .commit_source_tokens(&text, &temp_pool, &mut tokens)?;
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
            if kind == Kind::Word {
                let name = self
                    .peek_raw()
                    .and_then(|tok| self.tok_word_cow(tok))
                    .unwrap_or_default();
                if name == "begin" && self.environment_name_ahead().as_deref() == Some("document") {
                    return Ok(());
                }
                let mut ignored = Vec::new();
                if is_definition(&name) && !self.is_active_definition(&name) {
                    blocks.push(Block::raw_block(
                        Format::new("latex"),
                        self.definition_raw(),
                    ));
                    continue;
                }
                if name == "begin"
                    && let Some(environment) = self.environment_name_ahead()
                    && environment_class(&environment, false).kind == EnvironmentKind::FileContents
                {
                    self.known_environment(
                        &environment,
                        EnvironmentKind::FileContents,
                        &mut ignored,
                        false,
                    )?;
                    continue;
                }
                if self.block_command(&name, &mut ignored)? {
                    continue;
                }
            }
            self.nested(|parser| parser.inline(&mut Inlines::default(), Until::Paragraph))?;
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
        let mut rest = self.inlines(until)?;
        push_extracting_spaces_from(out, &mut rest, wrap);
        self.recycle_inlines(rest);
        Ok(())
    }
}

pub(super) fn trim_number(value: f64) -> Text {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    weavon_ast::Text::new(text)
}

fn split_on_word(tokens: Vec<Tok>, word: &str, input: &str, pool: &TextPool) -> Vec<Vec<Tok>> {
    let mut parts = vec![Vec::new()];
    for tok in tokens {
        if tok.is_word(word, input, pool) {
            parts.push(Vec::new());
        } else if let Some(part) = parts.last_mut() {
            part.push(tok);
        }
    }
    parts
}

/// The heading level of a sectioning command before the shift of `\part`
/// and `\chapter`.
#[inline]
pub(super) fn sectioning_level(name: &str) -> Option<i64> {
    if !matches!(name.as_bytes().first(), Some(b'p' | b'c' | b's')) {
        return None;
    }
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
