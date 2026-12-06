use super::*;

impl<'a, 'c> Parser<'a, 'c> {
    pub(super) fn command(
        &mut self,
        name: &str,
        source: &str,
        depth: u32,
        out: &mut Inlines,
        until: Until,
    ) -> R<()> {
        if self
            .peek_raw()
            .is_some_and(|tok| tok.kind() == Kind::Other('*'))
        {
            let star_is_a_mode = citation_mode(name).is_some()
                || multi_citation_mode(name).is_some()
                || matches!(name, "enquote" | "foreignquote" | "hyphenquote");
            if !is_latex_unknown_command(name) && !star_is_a_mode && name != "verb" {
                self.bump();
                self.skip_word_spaces();
            }
        }
        match name {
            "emph" | "textit" | "textsl" => self.wrapped_command(Inline::Emph, true, out),
            "textbf" => self.wrapped_command(Inline::Strong, true, out),
            "underline" | "uline" => self.wrapped_command(Inline::Underline, false, out),
            "sout" => self.wrapped_command(Inline::Strikeout, true, out),
            "textsc" => self.wrapped_command(Inline::SmallCaps, true, out),
            "textsuperscript" => self.wrapped_command(Inline::Superscript, true, out),
            "textsubscript" => self.wrapped_command(Inline::Subscript, true, out),
            "textsf" => self.wrapped_command(
                |content| Inline::span(Attr::new("", vec!["sans-serif".into()], vec![]), content),
                true,
                out,
            ),
            "textrm" => self.wrapped_command(
                |content| Inline::span(Attr::new("", vec!["roman".into()], vec![]), content),
                true,
                out,
            ),
            "em" | "it" | "itshape" | "sl" | "slshape" => {
                self.declaration(until, out, Inline::Emph)
            }
            "bf" | "bfseries" => self.declaration(until, out, Inline::Strong),
            "scshape" => self.declaration(until, out, Inline::SmallCaps),
            "small" | "footnotesize" | "large" | "Large" | "tiny" | "scriptsize" | "normalsize"
            | "huge" | "LARGE" | "Huge" | "rm" | "hfill" | "vfill" | "tt" | "ttfamily"
            | "textup" | "textmd" | "textnormal" | "vbox" | "texttt" | "mbox" | "hbox"
            | "LaTeX" | "TeX" | "ldots" | "dots" | "vdots" | "newline" | "NeedsTeXFormat"
            | "nohyphens" | "textnhtt" | "nhttfamily" => {
                self.text_command(name, source, out, until)
            }
            "url" | "nolinkurl" | "hyperlink" | "hypertarget" | "hyperref" | "href" | "label"
            | "ref" | "vref" | "eqref" | "autoref" | "cref" | "Cref" | "includegraphics" => {
                self.reference_command(name, source, out)
            }
            "alert" | "hl" => {
                if name == "alert" {
                    self.skip_word_spaces();
                    self.skip_overlay();
                }
                let text = self.argument_inlines_untrimmed()?;
                let class = if name == "hl" { "mark" } else { name };
                out.push(Inline::span(
                    Attr::new("", vec![class.into()], vec![]),
                    text,
                ));
                Ok(())
            }
            "lettrine" => {
                self.skip_options()?;
                let initial = self.argument_inlines_untrimmed()?;
                let text = self.argument_inlines_untrimmed()?;
                out.push(Inline::span(
                    Attr::new("", vec!["lettrine".into()], vec![]),
                    initial,
                ));
                out.push(Inline::SmallCaps(text));
                Ok(())
            }
            "passthrough" | "pandocbounded" => {
                let mut content = self.argument_inlines_untrimmed()?;
                if name == "passthrough" {
                    for inline in &mut content {
                        if let Inline::Code(b) = inline {
                            let (_, text) = &mut **b;
                            *text = unescape(text);
                        }
                    }
                }
                out.append(Inlines(content));
                Ok(())
            }
            "faCheck" | "faClose" | "faTimes" | "faRemove" => {
                self.skip_word_spaces();
                out.push_str(if name == "faCheck" { "✓" } else { "✗" });
                Ok(())
            }
            "footnote" | "thanks" => {
                self.skip_options()?;
                self.note_count += 1;
                let previous = self.active_note.replace(self.note_count);
                let content = self.argument_blocks();
                self.active_note = previous;
                out.push(Inline::Note(content?));
                Ok(())
            }
            "enquote" | "foreignquote" | "hyphenquote" => self.quoted_argument(name, out),
            "foreignlanguage" => {
                let language = babel_language(&self.argument_text()?);
                let text = self.argument_inlines_untrimmed()?;
                if let Some(language) = language {
                    out.push(Inline::span(language_attr(language), text));
                } else {
                    out.append(Inlines(text));
                }
                Ok(())
            }
            "textcolor" | "colorbox" | "MakeUppercase" | "uppercase" | "MakeLowercase"
            | "lowercase" | "MakeTitlecase" | "NoCaseChange" | "SI" | "qty" | "si" | "num"
            | "ang" | "SIlist" | "SIrange" | "numlist" | "numrange" | "ensuremath" => {
                self.semantic_command(name, out)
            }
            _ => {
                if self.field.is_none()
                    && let Some(term) = caption_term(name)
                {
                    self.skip_word_spaces();
                    out.push_str(&self.context.term(term));
                    return Ok(());
                }
                if let Some(language) = language_command(name) {
                    let text = self.argument_inlines_untrimmed()?;
                    out.push(Inline::span(language_attr(language), text));
                    return Ok(());
                }
                if acronym_form(name).is_some() {
                    return self.semantic_command(name, out);
                }
                self.other_inline_command(name, source, depth, out)
            }
        }
    }

    fn wrapped_command(
        &mut self,
        wrap: fn(Vec<Inline>) -> Inline,
        extract_spaces: bool,
        out: &mut Inlines,
    ) -> R<()> {
        self.require_text_argument()?;
        let mut content = self.argument_inlines_buf()?;
        if extract_spaces {
            push_extracting_spaces_from(out, &mut content, wrap);
            self.recycle_inlines(content);
        } else {
            let exact = self.finish_inlines(content);
            out.push(wrap(exact));
        }
        Ok(())
    }

    pub(super) fn caption_language(&mut self) -> R<()> {
        self.skip_options()?;
        let language = self.argument_text()?;
        translations::switch(self.context, &mut self.translation_tables, &language);
        Ok(())
    }

    pub(super) fn skip_overlay(&mut self) {
        if !self
            .peek_raw()
            .is_some_and(|tok| tok.tag() == KindTag::Other && tok.raw_payload() == u32::from(b'<'))
        {
            return;
        }
        let mut tokens = self.scan();
        let _ = tokens.next();
        let close = tokens
            .take_while(|token| {
                !matches!(
                    token.kind(),
                    Kind::Par | Kind::Newline | Kind::Open | Kind::Close
                )
            })
            .position(|token| token.kind() == Kind::Other('>'));
        if let Some(close) = close {
            for _ in 0..close + 2 {
                self.bump();
            }
            self.skip_word_spaces();
        }
    }

    fn text_command(&mut self, name: &str, source: &str, out: &mut Inlines, until: Until) -> R<()> {
        match name {
            name if is_size_or_fill(name) => {
                if self.raw_tex() && name != "rm" {
                    self.start_record();
                    self.skip_word_spaces();
                    let gap = self.stop_record();
                    let mut raw = Text::with_capacity(source.len() + gap.len());
                    raw.push_str(source);
                    raw.push_str(&gap);
                    out.push(Inline::raw_inline(Format::new("latex"), raw));
                } else {
                    self.skip_word_spaces();
                }
            }
            "tt" | "ttfamily" => {
                self.skip_word_spaces();
                let mut rest = self.inlines(until)?;
                if name == "ttfamily" {
                    let mut trimmed = self.finish_inlines_trimmed(rest);
                    code_inlines_into(&mut trimmed, out);
                } else {
                    code_inlines_into(&mut rest.0, out);
                    self.recycle_inlines(rest);
                }
            }
            "textup" | "textmd" | "textnormal" => {
                let class = match name {
                    "textup" => "upright",
                    "textmd" => "medium",
                    _ => "nodecor",
                };
                let content = self.argument_inlines_untrimmed()?;
                out.push(Inline::span(
                    Attr::new("", vec![class.into()], vec![]),
                    content,
                ));
            }
            "vbox" if self.raw_tex() => self.unknown_inline(source, out)?,
            "vbox" => {
                self.skip_word_spaces();
                if self.peek_raw().is_some_and(|tok| tok.kind() == Kind::Open) {
                    let mut content = self.argument_inlines_buf()?;
                    out.append_from(&mut content);
                    self.recycle_inlines(content);
                }
            }
            "texttt" => {
                self.require_text_argument()?;
                self.code_text += 1;
                let content = self.argument_inlines_buf();
                self.code_text -= 1;
                let mut content = content?;
                code_inlines_into(&mut content.0, out);
                self.recycle_inlines(content);
            }
            "textnhtt" | "nhttfamily" => {
                self.require_text_argument()?;
                let mut content = self.argument_inlines_buf()?;
                code_inlines_into(&mut content.0, out);
                self.recycle_inlines(content);
            }
            "nohyphens" => {
                self.require_text_argument()?;
                let mut content = self.argument_inlines_buf()?;
                out.append_from(&mut content);
                self.recycle_inlines(content);
            }
            "mbox" | "hbox" if self.raw_tex() => self.unknown_inline(source, out)?,
            "mbox" | "hbox" => {
                self.require_text_argument()?;
                let mut content = self.argument_inlines_untrimmed()?;
                walk_inlines_mut(&mut content, |inline| match inline {
                    Inline::Space | Inline::SoftBreak => *inline = Inline::Str(NBSP.into()),
                    Inline::LineBreak => *inline = Inline::Str(Text::default()),
                    _ => {}
                });
                out.append(Inlines(content));
            }
            "LaTeX" => {
                self.skip_word_spaces();
                out.push_str("LaTeX");
            }
            "TeX" => {
                self.skip_word_spaces();
                out.push_str("TeX");
            }
            "ldots" | "dots" | "vdots" => {
                self.skip_word_spaces();
                out.push_str(if name == "vdots" {
                    "\u{22ee}"
                } else {
                    "\u{2026}"
                });
            }
            "newline" => {
                self.skip_word_spaces();
                out.push(Inline::LineBreak);
            }
            "NeedsTeXFormat" => {
                let argument = self.argument_source_text();
                if self.raw_tex() {
                    let mut raw = Text::with_capacity(source.len() + argument.len() + 2);
                    raw.push_str(source);
                    raw.push('{');
                    raw.push_str(&argument);
                    raw.push('}');
                    out.push(Inline::raw_inline(Format::new("latex"), raw));
                }
            }
            _ => return Err(self.stuck("has no text command handler")),
        }
        Ok(())
    }

    fn semantic_command(&mut self, name: &str, out: &mut Inlines) -> R<()> {
        match name {
            "textcolor" | "colorbox" => {
                let attr = self.color_attributes(name)?;
                out.push(Inline::span(attr, self.argument_inlines_untrimmed()?));
            }
            name if acronym_form(name).is_some() => {
                let form = acronym_form(name).unwrap_or_default();
                let label = self.argument_text()?;
                let display = if form.starts_with("plural") {
                    let mut plural = label.clone();
                    plural.push('s');
                    plural
                } else {
                    label.clone()
                };
                let attr = Attr::new(
                    "",
                    vec![],
                    vec![
                        ("acronym-label".into(), label),
                        ("acronym-form".into(), form.into()),
                    ],
                );
                out.push(Inline::span(attr, vec![Inline::Str(display)]));
            }
            "MakeUppercase" | "uppercase" | "MakeLowercase" | "lowercase" | "MakeTitlecase" => {
                let options = self.bracket_tokens().unwrap_or_default();
                self.case_depth += 1;
                let content = self.argument_inlines_untrimmed();
                self.case_depth -= 1;
                let mut content = content?;
                let title = name == "MakeTitlecase";
                let all_words = title
                    && self.tokens_text(&options).split(',').any(|option| {
                        option.split_once('=').is_some_and(|(key, value)| {
                            key.trim() == "words" && value.trim() == "all"
                        })
                    });
                let upper = matches!(name, "MakeUppercase" | "uppercase");
                let mut first = true;
                change_case(
                    &mut content,
                    &mut |text| {
                        if title {
                            if (first
                                || all_words
                                    && !self
                                        .titlecase_exclusions
                                        .contains(text.as_str().to_lowercase().as_str()))
                                && let Some((index, ch)) =
                                    text.char_indices().find(|(_, ch)| ch.is_alphabetic())
                            {
                                let upper: Text = ch.to_uppercase().collect();
                                text.replace_range(index..index + ch.len_utf8(), &upper);
                            }
                            if text.chars().any(char::is_alphabetic) {
                                first = false;
                            }
                        } else if upper {
                            *text = Text::from(text.as_str().to_uppercase());
                        } else {
                            *text = Text::from(text.as_str().to_lowercase());
                        }
                    },
                    self.case_depth == 0,
                );
                out.append(Inlines(content));
            }
            "NoCaseChange" => {
                let content = self.argument_inlines_untrimmed()?;
                if self.case_depth == 0 {
                    out.append(Inlines(content));
                } else {
                    out.push(Inline::span(
                        Attr::new("", vec![], vec![(CASE_PROTECTION.into(), Text::default())]),
                        content,
                    ));
                }
            }
            "SI" | "qty" | "si" | "num" | "ang" | "SIlist" | "SIrange" | "numlist" | "numrange" => {
                self.measurement(name, out)?
            }
            "ensuremath" => {
                let text = self.argument_text()?;
                out.push(Inline::Math(MathType::InlineMath, text.trim().into()));
            }
            _ => return Err(self.stuck("has no semantic command handler")),
        }
        Ok(())
    }

    fn other_inline_command(
        &mut self,
        name: &str,
        source: &str,
        depth: u32,
        out: &mut Inlines,
    ) -> R<()> {
        if let Some(&b0) = name.as_bytes().first()
            && b0.is_ascii_uppercase()
            && name.len() >= 2
            && !matches!(b0, b'A' | b'C' | b'O' | b'P' | b'T')
        {
            return self.unknown_inline(source, out);
        }
        match name {
            "centering" | "noindent" if !self.raw_tex() => {
                self.star();
                self.skip_options()?;
                self.skip_group();
            }
            "footnotemark" => {
                let key = self
                    .bracket_tokens()
                    .map_or_else(Text::default, |tokens| self.tokens_text(&tokens));
                if self.field.is_some() {
                    out.push(Inline::Str(Text::default()));
                } else {
                    let index = self.footnote_text.len();
                    self.footnote_text.push(None);
                    self.footnote_marks.insert(key, index);
                    let mut idx_text = Text::default();
                    let _ = std::fmt::Write::write_fmt(&mut idx_text, format_args!("{index}"));
                    out.push(Inline::raw_inline(Format::new(FOOTNOTE_MARK), idx_text));
                }
            }
            "footnotetext" => {
                let key = self
                    .bracket_tokens()
                    .map_or_else(Text::default, |tokens| self.tokens_text(&tokens));
                let content = self.argument_blocks()?;
                if let Some(&index) = self.footnote_marks.get(&key) {
                    self.footnote_text[index] = Some(content);
                }
            }
            "pandocfootnotemark" => {
                let key = self
                    .argument_tokens()
                    .map_or_else(Text::default, |tokens| self.tokens_text(&tokens));
                if self.field.is_some() {
                    out.push(Inline::Str(Text::default()));
                } else {
                    let index = if let Some(&existing) = self.footnote_marks.get(&key) {
                        existing
                    } else {
                        let index = self.footnote_text.len();
                        self.footnote_text.push(None);
                        self.footnote_marks.insert(key, index);
                        index
                    };
                    let mut idx_text = Text::default();
                    let _ = std::fmt::Write::write_fmt(&mut idx_text, format_args!("{index}"));
                    out.push(Inline::raw_inline(Format::new(FOOTNOTE_MARK), idx_text));
                }
            }
            "pandocfootnotetext" => {
                let key = self
                    .argument_tokens()
                    .map_or_else(Text::default, |tokens| self.tokens_text(&tokens));
                let content = self.argument_blocks()?;
                if let Some(&index) = self.footnote_marks.get(&key) {
                    self.footnote_text[index] = Some(content);
                } else {
                    let index = self.footnote_text.len();
                    self.footnote_text.push(Some(content));
                    self.footnote_marks.insert(key, index);
                }
            }
            "c" | "v" | "u" | "H" | "r" | "k" | "d" | "b" | "t" => {
                let accent = name.chars().next().unwrap_or('b');
                self.accent(accent, out)?;
            }
            "verb" if depth > 0 && self.expanded_verb(out)? => {}
            "verb" => match self.peek_raw() {
                Some(tok) if matches!(tok.kind(), Kind::Verb { .. }) => {}
                Some(tok)
                    if matches!(tok.kind(), Kind::Newline | Kind::Par)
                        && self.tok_text(tok).starts_with('\n') =>
                {
                    return Err(self.error_at(tok, "unexpected \n"));
                }
                Some(tok) => {
                    let (line, _) = self.tok_position(tok);
                    self.stop_at(line + 1, 1, "unexpected ()")?;
                }
                None => self.ends_inside("unexpected ()")?,
            },
            "lstinline" | "mintinline" => {}
            "hskip" | "vskip" | "kern" => self.skip_dimension(name, source, out)?,
            "include" if self.field.is_some() => self.include_file(depth, false)?,
            "today" if self.field.is_some() => self.unknown_inline(source, out)?,
            "input" if self.raw_tex() => self.unknown_inline(source, out)?,
            "input" => {
                self.skip_options()?;
                self.include_file(depth, false)?;
            }
            "today" => {
                self.skip_word_spaces();
                let fixed = self
                    .context
                    .host()
                    .environment_variable("SOURCE_DATE_EPOCH")
                    .and_then(|text| text.trim().parse::<i64>().ok());
                let seconds = fixed.unwrap_or_else(|| {
                    let time = self.context.host().current_time();
                    time.unix_seconds + i64::from(time.utc_offset_minutes) * 60
                });
                out.push_str(&iso_date(seconds));
            }
            "nocite" => {
                let mut cite = Inlines::default();
                self.citation(source, CitationMode::NormalCitation, false, &mut cite)?;
                let mut inlines = match self.meta.0.remove("nocite") {
                    Some(MetaValue::MetaInlines(inlines)) => Inlines(inlines),
                    _ => Inlines::default(),
                };
                inlines.append(cite);
                self.meta
                    .insert(Text::from("nocite"), MetaValue::MetaInlines(inlines.0));
            }
            "texorpdfstring" => {
                let content = self.argument_inlines()?;
                self.argument_tokens();
                out.append(Inlines(content));
            }
            "char" if self.raw_tex() => {
                self.start_record();
                self.char_code();
                let rest = self.stop_record();
                let mut raw = Text::with_capacity(source.len() + rest.len());
                raw.push_str(source);
                raw.push_str(&rest);
                out.push(Inline::raw_inline(Format::new("latex"), raw));
            }
            "char" => {
                self.skip_options()?;
                self.char_code();
            }
            "ifdim" => {
                self.skip_word_spaces();
                let mut raw = Text::from(source);
                let mut rounds = Rounds::default();
                loop {
                    self.round(&mut rounds)?;
                    self.expand()?;
                    let Some(tok) = self.bump() else {
                        self.ends_inside("unexpected end of input")?;
                        break;
                    };
                    raw.push_str(self.tok_text(&tok));
                    if self.is_word(&tok, "fi") {
                        self.skip_word_spaces();
                        break;
                    }
                }
                out.push(Inline::raw_inline(Format::new("latex"), raw));
            }
            "footcite" => {
                let mut cite = Inlines::default();
                self.citation(source, CitationMode::NormalCitation, true, &mut cite)?;
                cite.push_str(".");
                out.push(Inline::Note(vec![Block::Para(cite.0)]));
            }
            "begin" => {
                let environment = self.argument_text()?;
                let class = self.classify_environment(&environment);
                if class.kind == EnvironmentKind::Math {
                    self.group(|parser| parser.inline_environment(&environment, out))?;
                } else {
                    self.block_environment_in_inlines(source, &environment, class, out)?;
                }
            }
            _ => {
                if let Some(text) = letter_symbol(name) {
                    self.skip_word_spaces();
                    out.push_str(text);
                } else if let Some(mode) = citation_mode(name) {
                    let starred = self
                        .peek_raw()
                        .is_some_and(|tok| tok.kind() == Kind::Other('*'));
                    let star = citation_star(name);
                    let mode = if starred && star == Star::SuppressAuthor {
                        CitationMode::SuppressAuthor
                    } else {
                        mode
                    };
                    self.citation(source, mode, star == Star::NotInRaw, out)?;
                } else if let Some(first_mode) = multi_citation_mode(name) {
                    self.multi_citation(source, name, first_mode, out)?;
                } else {
                    self.unknown_inline(source, out)?;
                }
            }
        }
        Ok(())
    }

    /// `\char65` drops the command and its decimal code, as Pandoc does.
    /// A code with letters after it (`\char65x`) stays text.
    pub(super) fn skip_dimension(&mut self, name: &str, source: &str, out: &mut Inlines) -> R<()> {
        self.start_record();
        let result: R<()> = (|| {
            if name == "kern" {
                self.skip_options()?;
            }
            self.tex_length()?;
            if name != "kern" {
                for keyword in ["plus", "minus"] {
                    let next = self.scan().find(|tok| tok.kind() != Kind::Space);
                    if next.is_some_and(|tok| {
                        let t = self.tok_text(tok);
                        t == keyword
                            || (tok.tag() == KindTag::TextRun
                                && t.split(' ').next() == Some(keyword))
                    }) {
                        self.skip_word_spaces();
                        self.bump();
                        self.tex_length()?;
                    }
                }
            }
            Ok(())
        })();
        let captured = self.stop_record();
        result?;
        if self.raw_tex() {
            let mut raw = Text::with_capacity(source.len() + captured.len());
            raw.push_str(source);
            raw.push_str(&captured);
            out.push(Inline::raw_inline(Format::new("latex"), raw));
        }
        Ok(())
    }
}

#[inline]
pub(super) fn is_latex_block_only(name: &str) -> bool {
    let bytes = name.as_bytes();
    let Some(&b0) = bytes.first() else {
        return false;
    };
    if !matches!(
        b0,
        b'a' | b'b'
            | b'c'
            | b'd'
            | b'e'
            | b'f'
            | b'g'
            | b'i'
            | b'l'
            | b'm'
            | b'n'
            | b'p'
            | b'r'
            | b's'
            | b't'
            | b'u'
            | b'D'
            | b'E'
    ) || bytes.last() == Some(&b'k')
        || (b0 == b't' && bytes.get(1) == Some(&b'e'))
    {
        return false;
    }
    is_block_only(name) || matches!(name, "minisec" | "endinput" | "subfile" | "epigraph")
}

pub(super) fn is_latex_unknown_command(name: &str) -> bool {
    is_unknown_command(name)
        && !is_latex_block_only(name)
        && !matches!(
            name,
            "vdots"
                | "lettrine"
                | "alert"
                | "hl"
                | "passthrough"
                | "pandocbounded"
                | "faCheck"
                | "faClose"
                | "faTimes"
                | "faRemove"
        )
}

pub(crate) fn is_block_only(name: &str) -> bool {
    sectioning_level(name).is_some()
        || matches!(
            name,
            "item"
                | "rule"
                | "title"
                | "author"
                | "date"
                | "maketitle"
                | "caption"
                | "documentclass"
                | "bibliography"
                | "addbibresource"
                | "bibliographystyle"
                | "usepackage"
                | "listoffigures"
                | "listoftables"
                | "newtheorem"
                | "theoremstyle"
                | "addtocounter"
                | "graphicspath"
                | "setmainlanguage"
                | "setdefaultlanguage"
                | "lstinputlisting"
                | "raggedright"
                | "parbox"
                | "include"
                | "ExplSyntaxOn"
                | "ExplSyntaxOff"
                | "DeclareTitlecaseExclusions"
                | "blockquote"
                | "blockcquote"
                | "foreignblockquote"
        )
}

pub(super) fn is_stream_noop(name: &str) -> bool {
    matches!(name, "xspace" | "expandafter")
}

fn is_size_or_fill(name: &str) -> bool {
    matches!(
        name,
        "small"
            | "footnotesize"
            | "large"
            | "Large"
            | "tiny"
            | "scriptsize"
            | "normalsize"
            | "huge"
            | "LARGE"
            | "Huge"
            | "rm"
            | "hfill"
            | "vfill"
    )
}

pub(super) fn babel_language(name: &str) -> Option<&'static str> {
    match name {
        "french" => Some("fr"),
        "german" => Some("de-DE-1901"),
        "ngerman" => Some("de-DE"),
        "swissgerman" => Some("de-CH-1901"),
        "nswissgerman" => Some("de-CH"),
        "italian" => Some("it"),
        "english" => Some("en"),
        "spanish" => Some("es"),
        _ => None,
    }
}

#[inline]
fn language_command(name: &str) -> Option<&'static str> {
    if name.len() < 10 {
        return None;
    }
    match name.strip_prefix("text")? {
        "german" => Some("de"),
        language => babel_language(language),
    }
}

pub(super) fn language_attr(language: &str) -> Attr {
    Attr::new("", vec![], vec![("lang".into(), language.into())])
}

/// A command that the reader does not know. With `raw_tex`, it is raw TeX.
pub(crate) fn is_unknown_command(name: &str) -> bool {
    acronym_form(name).is_none()
        && language_command(name).is_none()
        && caption_term(name).is_none()
        && !matches!(
            name,
            "emph"
                | "textit"
                | "textsl"
                | "textbf"
                | "underline"
                | "uline"
                | "sout"
                | "textsc"
                | "textsuperscript"
                | "textsubscript"
                | "textsf"
                | "textrm"
                | "em"
                | "it"
                | "itshape"
                | "sl"
                | "slshape"
                | "bf"
                | "bfseries"
                | "texttt"
                | "textnhtt"
                | "nhttfamily"
                | "nohyphens"
                | "tt"
                | "ttfamily"
                | "scshape"
                | "textup"
                | "textmd"
                | "textnormal"
                | "vbox"
                | "nolinkurl"
                | "hyperlink"
                | "hyperref"
                | "hypertarget"
                | "textcolor"
                | "colorbox"
                | "gls"
                | "Gls"
                | "glspl"
                | "ac"
                | "foreignquote"
                | "hyphenquote"
                | "foreignlanguage"
                | "vref"
                | "MakeUppercase"
                | "MakeLowercase"
                | "MakeTitlecase"
                | "NoCaseChange"
                | "uppercase"
                | "lowercase"
                | "SI"
                | "SIrange"
                | "si"
                | "qty"
                | "ang"
                | "num"
                | "numlist"
                | "numrange"
                | "SIlist"
                | "ensuremath"
                | "footnotemark"
                | "footnotetext"
                | "pandocfootnotemark"
                | "pandocfootnotetext"
                | "t"
                | "lstinline"
                | "mintinline"
                | "hskip"
                | "vskip"
                | "kern"
                | "mbox"
                | "hbox"
                | "LaTeX"
                | "TeX"
                | "ldots"
                | "newline"
                | "NeedsTeXFormat"
                | "dots"
                | "footnote"
                | "thanks"
                | "url"
                | "href"
                | "label"
                | "caption"
                | "ref"
                | "eqref"
                | "autoref"
                | "cref"
                | "Cref"
                | "pageref"
                | "includegraphics"
                | "c"
                | "v"
                | "u"
                | "H"
                | "r"
                | "k"
                | "d"
                | "b"
                | "verb"
                | "input"
                | "include"
                | "today"
                | "nocite"
                | "enquote"
                | "texorpdfstring"
                | "char"
                | "ifdim"
                | "footcite"
                | "begin"
                | "end"
                | "item"
        )
        && !is_size_or_fill(name)
        && !is_block_only(name)
        && letter_symbol(name).is_none()
        && citation_mode(name).is_none()
        && multi_citation_mode(name).is_none()
}

const CASE_PROTECTION: &str = r"\NoCaseChange";

fn change_case(
    inlines: &mut Vec<Inline>,
    change: &mut impl FnMut(&mut Text),
    remove_protection: bool,
) {
    let mut out = Inlines::default();
    for mut inline in std::mem::take(inlines) {
        match &mut inline {
            Inline::Span(b) if b.0.attributes.iter().any(|(key, _)| key == CASE_PROTECTION) => {
                if remove_protection {
                    out.append(Inlines(std::mem::take(&mut b.1)));
                    continue;
                }
            }
            Inline::Str(text) => change(text),
            Inline::Emph(children)
            | Inline::Strong(children)
            | Inline::Underline(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children) => {
                change_case(children, change, remove_protection);
            }
            Inline::Span(b) => {
                let (_, children) = &mut **b;
                change_case(children, change, remove_protection);
            }
            Inline::Link(b) | Inline::Image(b) => {
                let (_, children, _) = &mut **b;
                change_case(children, change, remove_protection);
            }
            Inline::Cite(b) => {
                let (_, children) = &mut **b;
                change_case(children, change, remove_protection);
            }
            _ => {}
        }
        out.push(inline);
    }
    *inlines = out.0;
}

#[inline]
fn acronym_form(name: &str) -> Option<&'static str> {
    if !matches!(name.as_bytes().first(), Some(b'a' | b'A' | b'g' | b'G')) {
        return None;
    }
    Some(match name {
        "gls" | "Gls" | "ac" => "singular+short",
        "glspl" | "Glspl" | "acp" => "plural+short",
        "glsdesc" | "Glsdesc" | "acrlong" | "Acrlong" => "singular+long",
        "acrfull" | "Acrfull" => "singular+full",
        "acrshort" | "Acrshort" => "singular+abbrv",
        _ => return None,
    })
}

const KNOWN_WORDS: &[&str] = &[
    // starts_block / is_latex_block_only / is_block_only / sectioning_level
    "begin",
    "end",
    "textcolor",
    "colorbox",
    "write",
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
    "item",
    "rule",
    "title",
    "author",
    "date",
    "maketitle",
    "caption",
    "documentclass",
    "bibliography",
    "addbibresource",
    "bibliographystyle",
    "usepackage",
    "listoffigures",
    "listoftables",
    "newtheorem",
    "theoremstyle",
    "addtocounter",
    "graphicspath",
    "setmainlanguage",
    "setdefaultlanguage",
    "lstinputlisting",
    "raggedright",
    "parbox",
    "include",
    "ExplSyntaxOn",
    "ExplSyntaxOff",
    "DeclareTitlecaseExclusions",
    "blockquote",
    "blockcquote",
    "foreignblockquote",
    "minisec",
    "endinput",
    "subfile",
    "epigraph",
    // definitions / xparse
    "newcommand",
    "renewcommand",
    "providecommand",
    "DeclareRobustCommand",
    "def",
    "gdef",
    "edef",
    "xdef",
    "global",
    "let",
    "newenvironment",
    "renewenvironment",
    "provideenvironment",
    "DeclareMathOperator",
    "NewDocumentCommand",
    "RenewDocumentCommand",
    "ProvideDocumentCommand",
    "DeclareDocumentCommand",
    "NewDocumentEnvironment",
    "RenewDocumentEnvironment",
    "ProvideDocumentEnvironment",
    "DeclareDocumentEnvironment",
    "NewExpandableDocumentCommand",
    "RenewExpandableDocumentCommand",
    "ProvideExpandableDocumentCommand",
    "DeclareExpandableDocumentCommand",
    "NewCommandCopy",
    "RenewCommandCopy",
    "DeclareCommandCopy",
    "NewEnvironmentCopy",
    "RenewEnvironmentCopy",
    "DeclareEnvironmentCopy",
    // command()
    "emph",
    "textit",
    "textsl",
    "textbf",
    "underline",
    "uline",
    "sout",
    "textsc",
    "textsuperscript",
    "textsubscript",
    "textsf",
    "textrm",
    "em",
    "it",
    "itshape",
    "sl",
    "slshape",
    "bf",
    "bfseries",
    "scshape",
    "small",
    "footnotesize",
    "large",
    "Large",
    "tiny",
    "scriptsize",
    "normalsize",
    "huge",
    "LARGE",
    "Huge",
    "rm",
    "hfill",
    "vfill",
    "tt",
    "ttfamily",
    "textup",
    "textmd",
    "textnormal",
    "vbox",
    "texttt",
    "mbox",
    "hbox",
    "LaTeX",
    "TeX",
    "ldots",
    "dots",
    "vdots",
    "newline",
    "NeedsTeXFormat",
    "nohyphens",
    "textnhtt",
    "nhttfamily",
    "url",
    "nolinkurl",
    "hyperlink",
    "hypertarget",
    "hyperref",
    "href",
    "label",
    "ref",
    "vref",
    "eqref",
    "autoref",
    "cref",
    "Cref",
    "includegraphics",
    "alert",
    "hl",
    "lettrine",
    "passthrough",
    "pandocbounded",
    "faCheck",
    "faClose",
    "faTimes",
    "faRemove",
    "footnote",
    "thanks",
    "enquote",
    "foreignquote",
    "hyphenquote",
    "foreignlanguage",
    "MakeUppercase",
    "uppercase",
    "MakeLowercase",
    "lowercase",
    "MakeTitlecase",
    "NoCaseChange",
    "SI",
    "qty",
    "si",
    "num",
    "ang",
    "SIlist",
    "SIrange",
    "numlist",
    "numrange",
    "ensuremath",
    // caption_term
    "figurename",
    "tablename",
    "contentsname",
    "refname",
    "abstractname",
    "proofname",
    "lstlistingname",
    "bibname",
    "chaptername",
    "partname",
    "listfigurename",
    "listtablename",
    "indexname",
    "prefacename",
    "pagename",
    "seename",
    "glossaryname",
    "enclname",
    "ccname",
    "headtoname",
    // language_command
    "textfrench",
    "textgerman",
    "textngerman",
    "textswissgerman",
    "textnswissgerman",
    "textitalian",
    "textenglish",
    "textspanish",
    // acronym_form
    "gls",
    "Gls",
    "ac",
    "glspl",
    "Glspl",
    "acp",
    "glsdesc",
    "Glsdesc",
    "acrlong",
    "Acrlong",
    "acrfull",
    "Acrfull",
    "acrshort",
    "Acrshort",
    // other_inline_command
    "centering",
    "noindent",
    "footnotemark",
    "footnotetext",
    "pandocfootnotemark",
    "pandocfootnotetext",
    "c",
    "v",
    "u",
    "H",
    "r",
    "k",
    "d",
    "b",
    "t",
    "verb",
    "lstinline",
    "mintinline",
    "hskip",
    "vskip",
    "kern",
    "input",
    "today",
    "nocite",
    "texorpdfstring",
    "char",
    "ifdim",
    "footcite",
    // letter_symbol
    "ss",
    "o",
    "O",
    "ae",
    "AE",
    "oe",
    "OE",
    "aa",
    "AA",
    "l",
    "L",
    "i",
    "j",
    "textbackslash",
    "copyright",
    "textcopyright",
    "textregistered",
    "textdegree",
    "textasciitilde",
    "textasciicircum",
    "textless",
    "textgreater",
    "textquoteleft",
    "textquoteright",
    "textquotedblleft",
    "textquotedblright",
    "guillemotleft",
    "guillemotright",
    "S",
    "P",
    "pounds",
    "euro",
    "hyp",
    "bshyp",
    "fshyp",
    "dothyp",
    "colonhyp",
    "textbullet",
    "slash",
    // citation_mode / multi_citation_mode
    "cite",
    "citep",
    "citealp",
    "parencite",
    "autocite",
    "Cite",
    "Parencite",
    "Autocite",
    "citet",
    "citealt",
    "textcite",
    "Textcite",
    "Citet",
    "Citep",
    "citeauthor",
    "citeyear",
    "citeyearpar",
    "cites",
    "Cites",
    "parencites",
    "Parencites",
    "autocites",
    "Autocites",
    "supercites",
    "footcites",
    "textcites",
    "Textcites",
    // unknown_inline special spaces_after_option + pageref
    "linebreak",
    "nolinebreak",
    "pagebreak",
    "nopagebreak",
    "pageref",
];

#[inline(always)]
const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h
}

const KNOWN_WORD_FILTER: [u64; 32] = {
    let mut bits = [0u64; 32];
    let mut i = 0;
    while i < KNOWN_WORDS.len() {
        let h = fnv1a_64(KNOWN_WORDS[i].as_bytes());
        let b1 = (h as usize) & 2047;
        let b2 = ((h >> 11) as usize) & 2047;
        bits[b1 >> 6] |= 1u64 << (b1 & 63);
        bits[b2 >> 6] |= 1u64 << (b2 & 63);
        i += 1;
    }
    bits
};

/// Fast conservative Bloom filter over every control word that has special
/// handling in inline, block, definition, or argument-grammar dispatch.
/// Returning `false` guarantees the command goes straight to `unknown_inline`
/// without `spaces_after_option`.
#[inline(always)]
pub(super) fn is_maybe_known_word(bytes: &[u8]) -> bool {
    let h = fnv1a_64(bytes);
    let b1 = (h as usize) & 2047;
    let b2 = ((h >> 11) as usize) & 2047;
    (KNOWN_WORD_FILTER[b1 >> 6] & (1u64 << (b1 & 63))) != 0
        && (KNOWN_WORD_FILTER[b2 >> 6] & (1u64 << (b2 & 63))) != 0
}

#[cfg(test)]
mod filter_tests {
    use super::*;

    #[test]
    fn known_word_filter_has_no_false_negatives() {
        for &word in KNOWN_WORDS {
            assert!(
                is_maybe_known_word(word.as_bytes()),
                "known word {word:?} missed Bloom filter"
            );
        }
    }
}
