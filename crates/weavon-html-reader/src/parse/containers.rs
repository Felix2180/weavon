use super::*;

impl<'a> Parser<'a> {
    /// A `div` with the class `line-block`: lines that `br` elements separate.
    pub(super) fn line_block(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let content = self.inlines_in("div")?;
        let mut lines: Vec<Vec<Inline>> = Vec::new();
        let mut line = Inlines::new();
        for inline in content.into_exact() {
            if inline == Inline::LineBreak {
                lines.push(std::mem::take(&mut line).into_exact());
            } else {
                line.0.push(inline);
            }
        }
        lines.push(line.into_exact());
        let lines = lines
            .into_iter()
            .map(|line| {
                // A newline inside a line is not kept.
                let mut line = Inlines(line).trimmed().into_exact();
                line.retain(|inline| *inline != Inline::SoftBreak);
                line
            })
            .collect();
        out.push(Block::LineBlock(lines));
        Ok(())
    }

    pub(super) fn figure(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(_, attr_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let attributes = self.attrs(*attr_range);
        let attr = to_attr(&clean_attributes(attributes));
        let (content, caption) = self.nested(|parser| {
            parser.pos += 1;
            let mut content = Vec::new();
            let mut caption = Vec::new();
            while !parser.ends("figure") {
                if matches!(
                    parser.peek(),
                    Some(BorrowedTokenKind::Open(name, _)) if name == "figcaption"
                ) {
                    caption.append(&mut parser.blocks_in("figcaption")?);
                } else {
                    parser.block(&mut content)?;
                }
            }
            Ok((content, caption))
        })?;
        let caption = Caption {
            short: None,
            long: caption,
        };
        out.push(Block::figure(attr, caption, content));
        Ok(())
    }

    pub(super) fn pre(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(_, pre_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let pre_attributes = self.attrs(*pre_range);
        let code = match self.toks.get(self.pos + 1).map(|token| &token.kind) {
            Some(BorrowedTokenKind::Open(name, code_range)) if name == "code" => {
                Some(self.attrs(*code_range))
            }
            _ => None,
        };
        let Some(code_attributes) = code else {
            // Without a `code` element first, the content is read as blocks.
            // White space stays: see `TextMode::Pre`.
            let was = std::mem::replace(&mut self.mode, TextMode::Pre);
            let content = self.blocks_in("pre");
            self.mode = was;
            out.append(&mut content?);
            return Ok(());
        };
        let clean = clean_attributes_iter(
            pre_attributes
                .iter()
                .chain(code_attributes.iter())
                .map(|(k, v)| (k.as_ref(), v.as_ref())),
        );
        let mut attr = to_attr(&clean);
        for class in &mut attr.classes {
            if let Some(language) = class.strip_prefix("language-") {
                *class = weavon_ast::Text::new(language);
            }
        }
        let end = self.element_end("pre");
        let slice = self.toks.get(self.pos..end).unwrap_or_default();
        let cap: usize = slice
            .iter()
            .filter_map(|token| match &token.kind {
                BorrowedTokenKind::Text(piece) => Some(piece.len()),
                _ => None,
            })
            .sum();
        let mut text = Text::with_capacity(cap);
        for token in slice {
            if let BorrowedTokenKind::Text(piece) = &token.kind {
                text.push_str(piece);
            }
        }
        if text.ends_with('\n') {
            text.pop();
        }
        self.pos = end;
        out.push(Block::code_block(attr, text));
        Ok(())
    }

    pub(super) fn list(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let Some(BorrowedTokenKind::Open(name, attr_range)) = self.peek() else {
            return Err(Stop::Fail);
        };
        let attributes = self.attrs(*attr_range);
        let ordered = name == "ol";
        let clean = clean_attributes(attributes);
        let items = self.nested(|parser| {
            parser.pos += 1;
            let mut items: Vec<Vec<Block>> = Vec::new();
            while !parser.ends(name) {
                parser.step()?;
                match parser.peek() {
                    Some(BorrowedTokenKind::Open(tag, item_range)) if tag == "li" => {
                        let item_attributes = parser.attrs(*item_range);
                        let start = parser.pos;
                        let item = parser.list_item(item_attributes)?;
                        parser.record_span(Some(weavon_core::NodeKind::Item), start);
                        items.push(item);
                    }
                    Some(BorrowedTokenKind::Text(text)) if is_blank(text) => parser.pos += 1,
                    Some(BorrowedTokenKind::Comment(_)) => parser.pos += 1,
                    Some(BorrowedTokenKind::Close(_)) => return Err(Stop::Fail),
                    _ => {
                        let mut blocks = Vec::new();
                        parser.block(&mut blocks)?;
                        match items.last_mut() {
                            Some(last) => last.append(&mut blocks),
                            None if !blocks.is_empty() => items.push(blocks),
                            None => {}
                        }
                    }
                }
            }
            if parser.ended_at_eof {
                return Err(Stop::Fail);
            }
            Ok(items)
        })?;
        let items = items
            .into_iter()
            .map(|item| fix_plains(item, true))
            .collect();
        out.push(if ordered {
            Block::ordered_list(list_attributes(&clean), items)
        } else {
            Block::BulletList(items)
        });
        Ok(())
    }

    fn list_item(&mut self, attributes: &[BorrowedAttr<'_>]) -> Parse<Vec<Block>> {
        let was = std::mem::replace(&mut self.in_list_item, true);
        let content = self.blocks_in("li");
        self.in_list_item = was;
        let mut content = content?;
        let id = Text::new(attribute(&clean_attributes(attributes), "id").unwrap_or_default());
        if id.is_empty() {
            return Ok(content);
        }
        let attr = Attr::new(id, Vec::new(), Vec::new());
        match content.first_mut() {
            Some(Block::Plain(inlines)) => {
                let inner = std::mem::take(inlines);
                inlines.push(Inline::span(attr, inner));
                Ok(content)
            }
            _ => Ok(vec![Block::div(attr, content)]),
        }
    }

    pub(super) fn definition_list(&mut self, out: &mut Vec<Block>) -> Parse<()> {
        let mut visited: Vec<usize> = Vec::new();
        let items = self.nested(|parser| parser.definition_items(&mut visited));
        if items == Err(Stop::Fail) {
            // The rest of a definition list does not depend on its open tag.
            // A later list that reaches one of these parts fails in the same way.
            for index in visited {
                if let Some(flags) = self.failed.get_mut(index) {
                    *flags |= FAILED_DEFINITION_PART;
                }
            }
        }
        out.push(Block::DefinitionList(items?));
        Ok(())
    }

    /// Returns true when an earlier definition list failed after it read
    /// the `dt` or `dd` element at the current token.
    fn definition_part_failed(&mut self, visited: &mut Vec<usize>) -> bool {
        visited.push(self.pos);
        self.failed
            .get(self.pos)
            .is_some_and(|flags| flags & FAILED_DEFINITION_PART != 0)
    }

    fn definition_items(&mut self, visited: &mut Vec<usize>) -> Parse<Vec<DefinitionItem>> {
        self.pos += 1;
        let mut items: Vec<DefinitionItem> = Vec::new();
        loop {
            if self.ends_definition_list() {
                return Ok(items);
            }
            self.skip_to_definition_part();
            let mut term = Inlines::new();
            let mut terms = 0usize;
            while self.at_open("dt") {
                self.step()?;
                if self.definition_part_failed(visited) {
                    return Err(Stop::Fail);
                }
                let part = self.inlines_in("dt")?.trimmed();
                if terms > 0 {
                    term.0.push(Inline::LineBreak);
                }
                term.append(part);
                terms += 1;
                self.skip_to_definition_part();
            }
            if terms == 0 {
                return Err(Stop::Fail);
            }
            let mut definitions = Vec::new();
            while self.at_open("dd") {
                self.step()?;
                if self.definition_part_failed(visited) {
                    return Err(Stop::Fail);
                }
                let content = self.blocks_in("dd")?;
                definitions.push(fix_plains(content, true));
                self.skip_to_definition_part();
            }
            if definitions.is_empty() {
                return Err(Stop::Fail);
            }
            items.push((term.into_exact(), definitions));
        }
    }

    /// Returns true at the end of the input or at the close tag of a
    /// definition list, which it consumes.
    fn ends_definition_list(&mut self) -> bool {
        match self.peek() {
            Some(BorrowedTokenKind::Close(name)) if name == "dl" => {
                self.pos += 1;
                true
            }
            _ => false,
        }
    }

    fn at_open(&self, tag: &str) -> bool {
        matches!(self.peek(), Some(BorrowedTokenKind::Open(name, _)) if name == tag)
    }

    /// Moves to the next `dt` or `dd` open tag or to the `dl` close tag.
    fn skip_to_definition_part(&mut self) {
        if self.next_definition_part.is_empty() {
            self.next_definition_part = next_definition_parts(self.toks);
        }
        if let Some(&next) = self.next_definition_part.get(self.pos) {
            self.pos = next;
        }
    }
}

/// Makes each `Plain` a `Para` when the list has a block that needs a
/// paragraph next to it, as Pandoc does for the document, a block quote, a
/// list item and a definition.
pub(crate) fn fix_plains(mut blocks: Vec<Block>, in_list: bool) -> Vec<Block> {
    let needs_paragraphs = blocks.iter().any(|block| match block {
        Block::Para(_) | Block::CodeBlock(..) | Block::Header(..) | Block::BlockQuote(_) => true,
        Block::BulletList(_) | Block::OrderedList(..) | Block::DefinitionList(_) => !in_list,
        _ => false,
    });
    if needs_paragraphs {
        for block in &mut blocks {
            if let Block::Plain(inlines) = block {
                *block = Block::Para(std::mem::take(inlines));
            }
        }
    }
    blocks
}

/// The attributes of an ordered list: the start number and the number style.
fn list_attributes(clean: &[(&str, &str)]) -> ListAttributes {
    let start = attribute(clean, "start")
        .and_then(read_integer)
        .unwrap_or(1);
    let from_type = attribute(clean, "type").and_then(|kind| match kind {
        "1" => Some(ListNumberStyle::Decimal),
        "a" => Some(ListNumberStyle::LowerAlpha),
        "A" => Some(ListNumberStyle::UpperAlpha),
        "i" => Some(ListNumberStyle::LowerRoman),
        "I" => Some(ListNumberStyle::UpperRoman),
        _ => None,
    });
    let from_class = || {
        attribute(clean, "class")
            .unwrap_or_default()
            .split_whitespace()
            .find_map(style_from_name)
    };
    let from_style = || {
        attribute(clean, "style")
            .and_then(|style| {
                style_property(style, "list-style-type")
                    .or_else(|| style_property(style, "list-style"))
            })
            .and_then(|name| style_from_name(&name))
    };
    ListAttributes {
        start,
        style: from_type
            .or_else(from_class)
            .or_else(from_style)
            .unwrap_or(ListNumberStyle::DefaultStyle),
        delim: ListNumberDelim::DefaultDelim,
    }
}

fn style_from_name(name: &str) -> Option<ListNumberStyle> {
    match name {
        "decimal" => Some(ListNumberStyle::Decimal),
        "lower-alpha" => Some(ListNumberStyle::LowerAlpha),
        "upper-alpha" => Some(ListNumberStyle::UpperAlpha),
        "lower-roman" => Some(ListNumberStyle::LowerRoman),
        "upper-roman" => Some(ListNumberStyle::UpperRoman),
        _ => None,
    }
}
