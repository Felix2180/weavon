use super::*;

impl<'a> Parser<'a> {
    /// Reads blocks to the end of the input.
    pub(crate) fn document(&mut self) -> Parse<Vec<Block>> {
        let mut out = Vec::new();
        while !self.at_end() {
            self.block(&mut out)?;
        }
        Ok(fix_plains(out, false))
    }

    /// Reads the content of a block container whose open tag is the current token.
    pub(crate) fn blocks_in(&mut self, tag: &str) -> Parse<Vec<Block>> {
        self.nested(|parser| {
            parser.pos += 1;
            let mut out = Vec::new();
            while !parser.ends(tag) {
                parser.block(&mut out)?;
            }
            Ok(out)
        })
    }

    pub(super) fn block(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        if self.spans.is_none() {
            return self.block_untracked(out);
        }
        let (start, before) = (self.pos, out.len());
        let mark = self.spans.as_ref().map(weavon_core::SpanRecorder::mark);
        self.block_untracked(out)?;
        match out.get(before..) {
            Some([block]) => self.record_span(Some(weavon_core::NodeKind::of_block(block)), start),
            _ => {
                if let (Some(recorder), Some(mark)) = (self.spans.as_mut(), mark) {
                    recorder.truncate(mark);
                }
            }
        }
        Ok(())
    }

    fn block_untracked(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        self.step()?;
        let Some(kind) = self.peek() else {
            return Ok(());
        };
        match kind {
            BorrowedTokenKind::Text(text) if is_blank(text) && self.mode == TextMode::Normal => {
                self.pos += 1;
                Ok(())
            }
            BorrowedTokenKind::Open(name, attr_range) => {
                let attributes = self.attrs(*attr_range);
                self.block_element(name, attributes, out)
            }
            BorrowedTokenKind::Close(name) if matches!(name.as_ref(), "html" | "body" | "head") => {
                self.pos += 1;
                Ok(())
            }
            _ => self.plain_or_raw(out),
        }
    }

    fn block_element(
        &mut self,
        name: &'a str,
        attributes: &'a [BorrowedAttr<'a>],
        out: &mut Vec<Block>,
    ) -> Parse<()> {
        if self.has(Extension::EpubHtmlExts) && (is_block_name(name) || is_either_name(name)) {
            let clean = clean_attributes(attributes);
            let kinds = attribute(&clean, "epub:type").unwrap_or_default();
            let rule: Option<BlockRule<Self>> = match kinds {
                "footnote" | "rearnote" => Some(Self::epub_note),
                "footnotes" | "rearnotes" => Some(Self::epub_notes_division),
                "toc" => Some(Self::epub_contents),
                _ if matches!(name, "section" | "aside" | "nav" | "article")
                    && kinds.contains("chapter") =>
                {
                    Some(Self::epub_chapter)
                }
                _ => None,
            };
            if let Some(rule) = rule {
                return self.attempt(out, rule);
            }
        }
        let divs = self.has(Extension::NativeDivs);
        match name {
            "html" | "body" => {
                self.set_lang(attributes);
                self.pos += 1;
                Ok(())
            }
            "!DOCTYPE" => {
                self.pos += 1;
                Ok(())
            }
            "head" => {
                self.head();
                Ok(())
            }
            "p" => self.attempt(out, Self::para),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.attempt(out, Self::header),
            "blockquote" => {
                let content = self.blocks_in("blockquote")?;
                out.push(Block::BlockQuote(fix_plains(content, false)));
                Ok(())
            }
            "pre" => self.attempt(out, Self::pre),
            "ul" | "ol" => self.attempt(out, Self::list),
            "dl" => self.attempt(out, Self::definition_list),
            "hr" => {
                self.pos += 1;
                self.skip_close("hr");
                out.push(Block::HorizontalRule);
                Ok(())
            }
            "table" => self.attempt(out, crate::table::table),
            // A `div` with the class `line-block` and other attributes is
            // unknown markup, also with `native_divs`.
            "div"
                if self.has(Extension::LineBlocks)
                    && attribute(&clean_attributes(attributes), "class") == Some("line-block") =>
            {
                if attributes.len() == 1 {
                    self.attempt(out, Self::line_block)
                } else {
                    self.raw_block(out);
                    Ok(())
                }
            }
            "div" | "section" | "header" | "aside" | "main"
                if divs || attribute(attributes, "role") == Some("doc-endnotes") =>
            {
                self.attempt(out, Self::div)
            }
            "figure" => self.attempt(out, Self::figure),
            "script" if self.is_math_script() => self.plain_or_raw(out),
            "iframe" => self.iframe(attributes, out),
            "script" | "style" | "textarea" => {
                let end = match name {
                    "script" => self.raw_element_end("script"),
                    "style" => self.raw_element_end("style"),
                    _ => self.raw_element_end("textarea"),
                };
                if let Some(raw) = self.skip_raw_escaped(end, name == "textarea") {
                    out.push(Block::raw_block(Format::new("html"), raw));
                }
                Ok(())
            }
            _ => self.plain_or_raw(out),
        }
    }

    pub(super) fn iframe(
        &mut self,
        attributes: &[BorrowedAttr<'_>],
        out: &mut Vec<Block>,
    ) -> Parse<()> {
        let Some(src) = attribute(attributes, "src") else {
            return self.plain_or_raw(out);
        };
        if self.has(Extension::RawHtml) {
            return self.plain_or_raw(out);
        }
        let start = self.pos;
        let mut end = start + 1;
        while match self.toks.get(end).map(|token| &token.kind) {
            Some(BorrowedTokenKind::Comment(_)) => true,
            Some(BorrowedTokenKind::Text(text)) => is_blank(text),
            _ => false,
        } {
            end += 1;
            self.step()?;
        }
        match self.toks.get(end).map(|token| &token.kind) {
            Some(BorrowedTokenKind::Close(name)) if name == "iframe" => {}
            None => {}
            _ => return self.plain_or_raw(out),
        }
        if src.is_empty() {
            self.skip_iframe(start, end);
            return Ok(());
        }
        let outcome = match self.iframes.entry(start) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let resolved = self
                    .base
                    .as_ref()
                    .and_then(|base| resolve_against(&base.parts(), src));
                let Some(read) = &mut self.read_iframe else {
                    return self.plain_or_raw(out);
                };
                let depth = self.max_depth.saturating_sub(self.depth + 1);
                entry.insert(read(resolved.as_deref().unwrap_or(src), depth))
            }
        };
        self.logs
            .extend(outcome.logs.iter().cloned().map(|log| (start, log)));
        if outcome.block.is_some() {
            // Insert the child after this document has resolved its headings
            // and notes. The child has its own identifiers and note references.
            use std::fmt::Write as _;
            let mut idx = Text::default();
            let _ = write!(idx, "{start}");
            out.push(Block::raw_block(Format::new(IFRAME_FORMAT), idx));
        } else {
            self.skip_iframe(start, end);
        }
        self.pos = (end + 1).min(self.toks.len());
        Ok(())
    }

    fn skip_iframe(&mut self, start: usize, end: usize) {
        let mut raw = String::new();
        self.render(start, &mut raw);
        raw.push_str("</iframe>");
        let position = self.position(end.min(self.toks.len() - 1));
        self.logs
            .push((start, LogMessage::SkippedContent(Text::new(&raw), position)));
        self.pos = (end + 1).min(self.toks.len());
    }

    pub(crate) fn resolve_iframes(&self, blocks: &mut Vec<Block>) {
        if self.iframes.is_empty() {
            return;
        }
        weavon_ast::walk::walk_blocks_mut(blocks, |block| {
            if let Block::RawBlock(b) = block
                && b.0.0 == IFRAME_FORMAT
                && let Ok(index) = b.1.parse::<usize>()
                && let Some(child) = self
                    .iframes
                    .get(&index)
                    .and_then(|entry| entry.block.as_ref())
            {
                *block = child.clone();
            }
        });
    }

    /// Runs a block rule. When the rule fails, the tag is unknown markup.
    fn attempt(
        &mut self,
        out: &mut Vec<Block>,
        rule: fn(&mut Self, &mut Vec<Block>) -> Parse<()>,
    ) -> Parse<()> {
        let saved = out.len();
        match self.try_rule(FAILED_BLOCK, |parser| rule(parser, out)) {
            Ok(()) => {}
            Err(Stop::Fail) => {
                out.truncate(saved);
                self.raw_block(out);
            }
            Err(stop) => {
                out.truncate(saved);
                return Err(stop);
            }
        }
        Ok(())
    }

    /// Reads inlines as a `Plain` block, or one tag as unknown markup.
    fn plain_or_raw(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let start = self.pos;
        let was_plain = std::mem::replace(&mut self.in_plain, true);
        let mut inlines = Inlines::new();
        let result = loop {
            if self.at_end() {
                break Ok(());
            }
            match self.inline(&mut inlines) {
                Ok(()) => {}
                Err(Stop::Fail) => break Ok(()),
                Err(stop) => break Err(stop),
            }
        };
        self.in_plain = was_plain;
        result?;
        if self.pos == start {
            self.raw_block(out);
            return Ok(());
        }
        let inlines = inlines.trimmed();
        if !inlines.is_empty() {
            out.push(Block::Plain(inlines.into_exact()));
        }
        Ok(())
    }

    /// Consumes one tag as unknown markup at block level.
    fn raw_block(&mut self, out: &mut Vec<Block>) {
        let silent = match self.peek() {
            Some(BorrowedTokenKind::Open(name, _)) => matches!(name.as_ref(), "!DOCTYPE" | "?xml"),
            _ => false,
        };
        if silent {
            self.pos += 1;
            return;
        }
        if let Some(raw) = self.skip_raw(self.pos + 1) {
            out.push(Block::raw_block(Format::new("html"), raw));
        }
    }

    pub(super) fn skip_close(&mut self, name: &str) {
        if matches!(self.peek(), Some(BorrowedTokenKind::Close(close)) if close == name) {
            self.pos += 1;
        }
    }

    fn para(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let content = self.inlines_in("p")?.trimmed();
        if !content.is_empty() || self.has(Extension::EmptyParagraphs) {
            out.push(Block::Para(content.into_exact()));
        }
        Ok(())
    }

    fn header(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, attr_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let attributes = self.attrs(*attr_range);
        let level = name
            .strip_prefix('h')
            .and_then(|digits| digits.parse::<i64>().ok())
            .ok_or(Stop::Fail)?;
        let clean = clean_attributes(attributes);
        let mut attr = to_attr(&clean);
        // A heading does not take its `epub:type` values as classes.
        let types =
            attribute(&clean, "epub:type").map_or(0, |types| types.split_whitespace().count());
        attr.classes.truncate(attr.classes.len() - types);
        let content = self.inlines_in(name)?.trimmed();
        let closed = matches!(
            self.toks.get(self.pos.wrapping_sub(1)).map(|token| &token.kind),
            Some(BorrowedTokenKind::Close(close)) if close == name
        );
        self.heading_ends
            .push(if closed { self.pos - 1 } else { self.pos });
        out.push(Block::header(level, attr, content.into_exact()));
        Ok(())
    }

    fn div(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, attr_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let attributes = self.attrs(*attr_range);
        let clean = clean_attributes(attributes);
        let mut attr = to_attr(&clean);
        if attribute(&clean, "role") == Some("doc-endnotes") {
            return self.endnotes(name, attr, out);
        }
        match name.as_ref() {
            "section" | "header" | "aside" => {
                attr.classes.insert(0, weavon_ast::Text::new(name.as_ref()))
            }
            "main" if attr.get("role").is_none() => {
                attr.attributes.insert(0, ("role".into(), "main".into()));
            }
            _ => {}
        }
        let content = self.blocks_in(name)?;
        out.push(Block::div(attr, content));
        Ok(())
    }

    /// A block or either element whose `epub:type` is exactly `footnote` or
    /// `rearnote`: its blocks are the note with its identifier, also without
    /// `native_divs`.
    fn epub_note(&mut self, _out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, attr_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let attributes = self.attrs(*attr_range);
        let id = Text::new(attribute(&clean_attributes(attributes), "id").unwrap_or_default());
        let first = self.heading_ends.len();
        let content = self.blocks_in(name)?;
        let headings = first..self.heading_ends.len();
        self.notes.push((id, content, headings));
        Ok(())
    }

    /// A block or either element whose `epub:type` is exactly `footnotes` or
    /// `rearnotes`: a `Div` without the element name as a class, also
    /// without `native_divs`, and nothing when it has no blocks.
    fn epub_notes_division(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, attr_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let attributes = self.attrs(*attr_range);
        let attr = to_attr(&clean_attributes(attributes));
        self.endnotes(name, attr, out)
    }

    /// A block or either element whose `epub:type` is exactly `toc`: Pandoc
    /// drops it with its content.
    fn epub_contents(&mut self, _out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, _)) = self.peek() else {
            return Err(Stop::Fail);
        };
        self.blocks_in(name)?;
        Ok(())
    }

    /// A `section`, `aside`, `nav` or `article` whose `epub:type` contains
    /// `chapter`: its blocks without a `Div`.
    fn epub_chapter(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, _)) = self.peek() else {
            return Err(Stop::Fail);
        };
        out.append(&mut self.blocks_in(name)?);
        Ok(())
    }

    /// The section of the notes that the HTML writer of Pandoc makes: each
    /// list item with an identifier is a note. The rest stays in a `Div`.
    fn endnotes(&mut self, name: &str, attr: Attr, out: &mut Vec<Block>) -> Parse<()> {
        let content = self.nested(|parser| {
            parser.pos += 1;
            let mut content = Vec::new();
            while !parser.ends(name) {
                parser.step()?;
                match parser.peek() {
                    Some(BorrowedTokenKind::Open(tag, _)) if tag == "ol" => {
                        parser.attempt(&mut content, Self::note_list)?;
                    }
                    Some(BorrowedTokenKind::Open(tag, _)) if tag == "hr" => {
                        parser.pos += 1;
                        parser.skip_close("hr");
                    }
                    _ => parser.block(&mut content)?,
                }
            }
            Ok(content)
        })?;
        if !content.is_empty() {
            out.push(Block::div(attr, content));
        }
        Ok(())
    }

    /// The `ol` of a note section. Each item with an identifier is a note.
    /// Blocks before the first item are dropped. After an item, a block is
    /// dropped; inline content fails the list, except inline content that
    /// starts with a tag and that an item follows. The list needs its close
    /// tag. When the list fails, its tags are unknown markup.
    fn note_list(&mut self, _out: &mut Vec<Block>) -> Parse<()> {
        self.nested(|parser| {
            parser.pos += 1;
            let mut after_item = false;
            while !parser.ends("ol") {
                parser.step()?;
                match parser.peek() {
                    Some(BorrowedTokenKind::Open(item, attr_range)) if item == "li" => {
                        let attributes = parser.attrs(*attr_range);
                        let id = Text::new(
                            attribute(&clean_attributes(attributes), "id").unwrap_or_default(),
                        );
                        let first = parser.heading_ends.len();
                        let content = parser.blocks_in("li")?;
                        if !id.is_empty() {
                            let headings = first..parser.heading_ends.len();
                            parser.notes.push((id, content, headings));
                        }
                        after_item = true;
                    }
                    Some(BorrowedTokenKind::Text(text)) if is_blank(text) => parser.pos += 1,
                    Some(BorrowedTokenKind::Comment(_)) => parser.pos += 1,
                    Some(BorrowedTokenKind::Close(_)) => return Err(Stop::Fail),
                    other => {
                        let text = matches!(other, Some(BorrowedTokenKind::Text(_)));
                        let mut blocks = Vec::new();
                        parser.block(&mut blocks)?;
                        let inline = blocks.iter().any(|block| matches!(block, Block::Plain(_)));
                        let item_next = matches!(
                            parser.peek(),
                            Some(BorrowedTokenKind::Open(item, _)) if item == "li"
                        );
                        if after_item && inline && (text || !item_next) {
                            return Err(Stop::Fail);
                        }
                    }
                }
            }
            if parser.ended_at_eof {
                return Err(Stop::Fail);
            }
            Ok(())
        })
    }

    fn set_lang(&mut self, attributes: &[BorrowedAttr<'_>]) {
        if let Some(lang) = attribute(&clean_attributes(attributes), "lang") {
            let mut inlines = Inlines::new();
            text_inlines(lang, TextMode::Attribute, Extensions::empty(), &mut inlines);
            self.set_meta("lang", MetaValue::MetaInlines(inlines.into_exact()), true);
        }
    }

    fn set_meta(&mut self, key: &str, value: MetaValue, replace: bool) {
        let known = self
            .meta_index
            .get(key)
            .and_then(|index| self.meta.get_mut(*index));
        let Some(entry) = known else {
            self.meta_index
                .insert(weavon_ast::Text::new(key), self.meta.len());
            self.meta.push((weavon_ast::Text::new(key), value));
            return;
        };
        if replace {
            entry.1 = value;
            return;
        }
        match &mut entry.1 {
            MetaValue::MetaList(list) => list.push(value),
            old => {
                let first = std::mem::replace(old, MetaValue::MetaList(Vec::new()));
                *old = MetaValue::MetaList(vec![first, value]);
            }
        }
    }

    /// Reads the `head` element at the current token: the title, the `meta`
    /// elements with a name and a content, and the `base` element.
    fn head(&mut self) {
        self.pos += 1;
        while let Some(kind) = self.peek() {
            match kind {
                BorrowedTokenKind::Close(name) if name == "head" => {
                    self.pos += 1;
                    return;
                }
                BorrowedTokenKind::Open(name, _) if name == "body" => return,
                BorrowedTokenKind::Close(name) if name == "td" || name == "th" => return,
                BorrowedTokenKind::Open(name, attr_range) => {
                    let attributes = self.attrs(*attr_range);
                    // A title needs its close tag inside the head element.
                    let closed_title = name == "title"
                        && match (self.next_close("title"), self.next_close("head")) {
                            (Some(title_end), Some(head_end)) => title_end < head_end,
                            (Some(_), None) => true,
                            (None, _) => false,
                        };
                    self.pos += 1;
                    let clean = clean_attributes(attributes);
                    match name.as_ref() {
                        "title" if closed_title => {
                            // The title ends at the first open tag. A comment
                            // or a close tag before it is raw HTML.
                            let mut inlines = Inlines::new();
                            let mut failed = false;
                            loop {
                                match self.peek() {
                                    // The close tag of a table cell ends the
                                    // head, and the title has no value.
                                    Some(BorrowedTokenKind::Close(name))
                                        if name == "td" || name == "th" =>
                                    {
                                        return;
                                    }
                                    Some(BorrowedTokenKind::Text(text)) => {
                                        self.pos += 1;
                                        self.text(text, &mut inlines);
                                    }
                                    Some(BorrowedTokenKind::Comment(_)) => {
                                        self.raw_inline(&mut inlines);
                                    }
                                    // The close tag of a block: the title has no value.
                                    Some(BorrowedTokenKind::Close(name))
                                        if is_block_name(name)
                                            && !matches!(
                                                name.as_ref(),
                                                "title" | "script" | "style" | "?xml"
                                            ) =>
                                    {
                                        failed = true;
                                        break;
                                    }
                                    Some(BorrowedTokenKind::Close(name)) if name != "title" => {
                                        self.raw_inline(&mut inlines);
                                    }
                                    _ => break,
                                }
                            }
                            if !failed {
                                let title = MetaValue::MetaInlines(inlines.trimmed().into_exact());
                                self.set_meta("title", title, true);
                            }
                        }
                        "meta" => {
                            let name = attribute(&clean, "name").unwrap_or_default();
                            if !name.is_empty() {
                                let content = attribute(&clean, "content").unwrap_or_default();
                                let mut inlines = Inlines::new();
                                text_inlines(
                                    content,
                                    TextMode::Attribute,
                                    Extensions::empty(),
                                    &mut inlines,
                                );
                                let value = MetaValue::MetaInlines(inlines.into_exact());
                                self.set_meta(name, value, false);
                            }
                        }
                        "base" => {
                            if let Some(href) = attribute(&clean, "href") {
                                self.base = uri_parts(href).map(|parts| BaseUri::new(&parts));
                            }
                        }
                        _ => {}
                    }
                }
                _ => self.pos += 1,
            }
        }
    }
}
