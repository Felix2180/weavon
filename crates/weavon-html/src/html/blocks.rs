use super::*;

use weavon_ast::callout::{CALLOUT_CLASS, Callout, CalloutCollapse};

impl Html<'_> {
    /// Writes blocks, one after the other on separate lines. Pandoc joins
    /// blocks with a forced line break and leaves out a block that gives no
    /// HTML, for example an empty paragraph.
    pub(crate) fn blocks(&mut self, blocks: &[Block], depth: usize) -> Result<()> {
        if self.slides.is_some() && blocks.iter().any(slides::is_pause) {
            self.block_content(blocks, depth, "\n", &[])
        } else {
            self.lines(blocks, depth, "\n", &[])
        }
    }

    /// As `blocks`, with `separator` between the blocks and `extra` after
    /// the own attributes of each block.
    pub(super) fn lines(
        &mut self,
        blocks: &[Block],
        depth: usize,
        separator: &str,
        extra: &[(String, String)],
    ) -> Result<()> {
        let mut first = true;
        for block in blocks {
            if !self.block_present(block) {
                self.report_skipped_block(block);
                continue;
            }
            if !first {
                if separator == "\n" {
                    self.out.newline();
                } else {
                    self.out.text(separator);
                }
            }
            first = false;
            self.block_with(block, depth, extra.to_vec())?;
            // Outside the section path too, a section div writes the pending notes after it.
            if self.block_level == 1 && matches!(block, Block::Div(b) if b.0.has_class("section")) {
                self.flush_notes(ReferenceLocation::EndOfBlock, "")?;
            }
        }
        Ok(())
    }

    /// Returns `false` for a block that gives no HTML at all.
    pub(super) fn block_present(&self, block: &Block) -> bool {
        match block {
            Block::Plain(inlines) => self.inlines_present(inlines),
            Block::Para(inlines) => {
                self.inlines_present(inlines)
                    || (inlines.is_empty()
                        && self.options.extensions.contains(Extension::EmptyParagraphs))
            }
            Block::RawBlock(b) => {
                let (format, text) = &**b;
                self.raw_accepted(format) || self.raw_math(format, text)
            }
            Block::Div(b) if self.hide_slide_notes(&b.0) => {
                let (attr, content) = &**b;
                !matches!(div_part(self, attr, content), DivPart::Block)
            }
            _ => true,
        }
    }

    #[inline(never)]
    fn code_block(&mut self, attr: &Attr, code: &str, extra: Attrs) -> Result<()> {
        let literate = self.options.extensions.contains(Extension::LiterateHaskell)
            && attr.has_class("haskell")
            && attr.has_class("literate");
        let code = if literate {
            let mut prefixed = String::new();
            for line in code.split_terminator('\n') {
                prefixed.push_str("> ");
                prefixed.push_str(line);
                prefixed.push('\n');
            }
            Cow::Owned(prefixed)
        } else {
            Cow::Borrowed(code)
        };
        if self.revealjs() && self.options.highlight_method == HighlightMethod::Idiomatic {
            self.revealjs_code_block(attr, &code, &extra);
            return Ok(());
        }
        if self.options.highlight_style.is_some() {
            let mut cb_buf = [0u8; 32];
            let id: &str = if attr.id.is_empty() {
                self.code_blocks += 1;
                let mut n = self.code_blocks;
                let mut digits = [0u8; 20];
                let mut at = digits.len();
                loop {
                    at -= 1;
                    digits[at] = b'0' + (n % 10) as u8;
                    n /= 10;
                    if n == 0 {
                        break;
                    }
                }
                let dlen = digits.len() - at;
                cb_buf[0] = b'c';
                cb_buf[1] = b'b';
                cb_buf[2..2 + dlen].copy_from_slice(&digits[at..]);
                std::str::from_utf8(&cb_buf[..2 + dlen]).unwrap_or_default()
            } else {
                attr.id.as_str()
            };
            let highlight_attr = if literate {
                let mut attr = attr.clone();
                for class in &mut attr.classes {
                    if class == "haskell" {
                        *class = "literatehaskell".into();
                    }
                }
                Cow::Owned(attr)
            } else {
                Cow::Borrowed(attr)
            };
            if self.highlighted_block(&highlight_attr, &code, id, &extra)? {
                return Ok(());
            }
        }
        if extra.is_empty()
            && attr.id.is_empty()
            && attr.attributes.is_empty()
            && attr.classes.len() <= 1
        {
            let class = attr
                .classes
                .first()
                .map(Text::as_str)
                .filter(|c| !c.is_empty());
            let wraps = self.wraps();
            let limit = if wraps {
                usize::try_from(self.options.columns).unwrap_or(72)
            } else {
                usize::MAX
            };
            let mut code_buf = std::mem::take(&mut self.code_buf);
            weavon_html_core::write_plain_code_block_fast(
                &mut self.out,
                &mut code_buf,
                class,
                &code,
                wraps,
                limit,
            );
            self.code_buf = code_buf;
            return Ok(());
        } else {
            let mut attrs = self.attrs(attr);
            attrs.extend(extra);
            self.open("pre", &attrs);
        }
        self.out.text_sized("<code>", 6);
        // Pandoc does not count the code text when it decides a line
        // break in the start tag: the text is a nested part of the layout.
        self.out.open_flush();
        self.out
            .text_parts(&[&escape_attribute_borrowed(&code), "</code></pre>"]);
        self.out.close();
        Ok(())
    }

    pub(super) fn hide_slide_notes(&self, attr: &Attr) -> bool {
        self.slides.is_some() && !self.html5() && attr.has_class("notes")
    }

    pub(super) fn report_skipped_block(&self, block: &Block) {
        match block {
            Block::RawBlock(..) => {
                self.warnings
                    .borrow_mut()
                    .push(LogMessage::BlockNotRendered(weavon_native::show_block(
                        block,
                        self.max_depth,
                    )));
            }
            Block::Plain(inlines) | Block::Para(inlines) => {
                for inline in inlines {
                    if matches!(inline, Inline::RawInline(..)) {
                        self.report_skipped_inline(inline);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn report_skipped_inline(&self, inline: &Inline) {
        self.warnings
            .borrow_mut()
            .push(LogMessage::InlineNotRendered(weavon_native::show_inline(
                inline,
                self.max_depth,
            )));
    }

    /// Returns `true` when an inline of the list gives HTML.
    fn inlines_present(&self, inlines: &[Inline]) -> bool {
        inlines.iter().any(|inline| {
            !matches!(inline, Inline::RawInline(b)
                if !self.raw_accepted(&b.0) && !self.raw_math(&b.0, &b.1))
        })
    }

    fn block(&mut self, block: &Block, depth: usize) -> Result<()> {
        self.block_with(block, depth, Attrs::new())
    }

    /// Writes a block. `extra` are attributes after the own attributes of
    /// its outer element; a block without an element drops them.
    pub(super) fn block_with(&mut self, block: &Block, depth: usize, extra: Attrs) -> Result<()> {
        let depth = self.enter(depth)?;
        // `div` counts its own level.
        let container = !matches!(block, Block::Div(..));
        self.block_level += usize::from(container);
        let result = self.render_block(block, depth, extra);
        self.block_level -= usize::from(container);
        result
    }

    /// Writes a block; `block_with` keeps the level count.
    fn render_block(&mut self, block: &Block, depth: usize, extra: Attrs) -> Result<()> {
        match block {
            Block::Plain(inlines) => self.inlines(inlines, depth)?,
            Block::Para(inlines) if self.plain_paragraphs => self.inlines(inlines, depth)?,
            Block::Para(inlines) => {
                if extra.is_empty() {
                    self.out.text_sized("<p>", 3);
                    self.inlines(inlines, depth)?;
                    self.out.text_sized("</p>", 4);
                } else {
                    self.inline_element("p", &extra, |w| w.inlines(inlines, depth))?;
                }
            }
            Block::LineBlock(lines) => self.line_block(lines, depth, extra)?,
            Block::CodeBlock(b) => {
                let (attr, code) = &**b;
                self.code_block(attr, code, extra)?
            }
            Block::RawBlock(b) => {
                let (format, text) = &**b;
                if !self.raw(format, text, depth)? {
                    self.report_skipped_block(block);
                }
            }
            Block::BlockQuote(blocks) => {
                if self.slides.is_some()
                    && let [list @ (Block::OrderedList(..) | Block::BulletList(_))] =
                        blocks.as_slice()
                {
                    self.push_incremental(!self.incremental);
                    let result = self.render_block(list, depth, extra);
                    self.pop_incremental();
                    return result;
                }
                self.block_element("blockquote", &extra, |w| w.blocks(blocks, depth))?;
            }
            Block::OrderedList(b) => {
                let (list_attrs, items) = &**b;
                self.ordered_list(list_attrs, items, depth, extra)?;
            }
            Block::BulletList(items) => self.bullet_list(items, depth, extra)?,
            Block::DefinitionList(items) => self.definition_list(items, depth, extra)?,
            Block::Header(b) => {
                let (level, attr, inlines) = &**b;
                let number = self.loose_number(attr);
                self.header(*level, attr, extra, number.as_ref(), inlines, depth)?;
            }
            Block::HorizontalRule => self.void("hr", &extra),
            Block::Table(table) => self.table(table, depth, extra)?,
            Block::Figure(b) => {
                let (attr, caption, content) = &**b;
                self.figure(attr, caption, content, depth, extra)?;
            }
            Block::Div(b) => {
                let (attr, content) = &**b;
                self.div(attr, content, depth, false, extra)?
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn line_block(&mut self, lines: &[Vec<Inline>], depth: usize, extra: Attrs) -> Result<()> {
        let mut attrs = vec![("class".to_owned(), "line-block".to_owned())];
        attrs.extend(extra);
        self.inline_element("div", &attrs, |w| {
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    w.out.text("<br />");
                    w.out.cr();
                }
                w.inlines(line, depth)?;
            }
            Ok(())
        })
    }

    #[inline(never)]
    fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
        depth: usize,
        extra: Attrs,
    ) -> Result<()> {
        let no_dl_class = !(self.incremental && !self.revealjs()) && extra.is_empty();
        let no_item_class = !(self.incremental && self.revealjs());
        if no_dl_class
            && no_item_class
            && self.slides.is_none()
            && !self.obfuscating
            && depth + 3 < self.max_depth
        {
            let wraps = self.wraps();
            let limit = if wraps {
                usize::try_from(self.options.columns).unwrap_or(72)
            } else {
                usize::MAX
            };
            let mut buf = std::mem::take(&mut self.math_buf);
            let handled = weavon_html_core::try_render_simple_deflist_fast(
                &mut self.out,
                &mut buf,
                items,
                wraps,
                limit,
            );
            self.math_buf = buf;
            if handled {
                return Ok(());
            }
        }
        if no_dl_class {
            self.out.text_sized("<dl>", 4);
        } else {
            let mut attrs = self.list_class();
            attrs.extend(extra);
            self.open("dl", &attrs);
        }
        self.out.newline();
        for (term, definitions) in items {
            self.out.cr();
            if no_item_class {
                self.out.text_sized("<dt>", 4);
                self.inlines(term, depth)?;
                self.out.text_sized("</dt>", 5);
            } else {
                let class = self.list_item_class();
                self.inline_element("dt", &class, |w| w.inlines(term, depth))?;
            }
            self.out.newline();
            for definition in definitions {
                self.out.cr();
                if no_item_class
                    && self.slides.is_none()
                    && let [Block::Plain(inlines)] = definition.as_slice()
                    && self.inlines_present(inlines)
                {
                    let def_depth = self.enter(depth)?;
                    self.out.text_sized("<dd>", 4);
                    self.out.newline();
                    self.block_level += 1;
                    let res = self.inlines(inlines, def_depth);
                    self.block_level -= 1;
                    res?;
                    self.out.newline();
                    self.out.text_sized("</dd>", 5);
                } else {
                    let class = self.list_item_class();
                    self.block_element("dd", &class, |w| w.blocks(definition, depth))?;
                }
            }
            self.out.newline();
        }
        self.out.cr();
        self.out.text_sized("</dl>", 5);
        Ok(())
    }

    pub(super) fn div(
        &mut self,
        attr: &Attr,
        content: &[Block],
        depth: usize,
        sections: bool,
        extra: Attrs,
    ) -> Result<()> {
        self.wrote_bibliography |= attr.has_class("csl-bib-body");
        if self.native
            && let Some(callout) = callout_view(attr)
        {
            return self.callout(&callout, content, depth, extra);
        }
        if let (false, Some("section"), Some((Block::Header(b), rest))) = (
            sections,
            attr.classes.first().map(Text::as_str),
            content.split_first(),
        ) {
            let (level, heading, inlines) = &**b;
            let section = LooseSection {
                level: *level,
                heading,
                inlines,
                rest,
                rest_spans: None,
            };
            return self.loose_section(attr, &section, depth, extra);
        }
        // Pandoc writes a wrapper div with one block as that block, with the
        // attributes of the div after its own. On the section path, one
        // section that holds all blocks is one block; the attributes go to
        // each unit of the section that has no element.
        let one_section = || {
            sections
                && matches!(content.first(), Some(Block::Header(..)))
                && self.section_spans(content).first() == Some(&content.len())
        };
        if wrapper_value(attr) == Some("1") && (content.len() == 1 || one_section()) {
            let attrs = self.wrapper_attrs(attr, extra);
            if sections {
                return self.section_units(content, None, depth, "\n", &attrs);
            }
            return match content {
                [child] if self.block_present(child) => self.block_with(child, depth, attrs),
                [child] => {
                    self.report_skipped_block(child);
                    Ok(())
                }
                _ => Ok(()),
            };
        }
        let outer = self.block_level;
        let notes = self.slides.is_some() && attr.has_class("notes");
        if notes && !self.html5() {
            return Ok(());
        }
        // Pandoc computes the attributes after the content, so their
        // warnings come after those of the content.
        let (element, later) = self.warn_later(|w| w.div_element(attr, extra, notes));
        if let Some((name, attrs)) = &element {
            self.open(name, attrs);
            self.out.newline();
        }
        if !attr.has_class("section") {
            self.block_level += 1;
        }
        let outer_plain = self.plain_paragraphs;
        self.plain_paragraphs = outer_plain || has_div_rule(attr, DivRule::Entry);
        let incremental = !notes
            && (attr.has_class("incremental")
                || (!attr.has_class("nonincremental") && self.incremental));
        self.push_incremental(incremental);
        let separator = if has_div_rule(attr, DivRule::Columns) {
            ""
        } else {
            "\n"
        };
        // The table of contents goes into a div that is not a section only
        // when the div holds one unit: one block, or one heading with its
        // section (`src/toc.jsonl`).
        let hidden = self.toc_hidden;
        if self.options.table_of_contents && self.options.template.is_some() {
            self.toc_hidden = hidden || self.section_unit_count(content) != 1;
        }
        let pauses = self.slides.is_some() && content.iter().any(slides::is_pause);
        let body = match (sections, pauses) {
            (true, true) => self.section_content(content, None, depth, separator, &[]),
            (true, false) => self.section_units(content, None, depth, separator, &[]),
            (false, true) => self.block_content(content, depth, separator, &[]),
            (false, false) => self.lines(content, depth, separator, &[]),
        };
        self.toc_hidden = hidden;
        self.block_level = outer;
        self.plain_paragraphs = outer_plain;
        self.pop_incremental();
        body?;
        if let Some((name, _)) = element {
            self.out.newline();
            self.close(name);
        }
        self.report_later(later);
        Ok(())
    }

    /// Writes a callout in native mode. A callout that can fold is a
    /// `details` element with a `summary` title. Other callouts, and each
    /// callout in HTML4, are an `aside` (HTML4: `div`) with a title `div`.
    /// A separate frame keeps these locals off the recursive frame of `div`.
    #[inline(never)]
    fn callout(
        &mut self,
        callout: &Callout,
        content: &[Block],
        depth: usize,
        extra: Attrs,
    ) -> Result<()> {
        let kind = callout.kind.as_str();
        let mut classes = vec![Text::from("callout"), format!("callout-{kind}").into()];
        classes.extend(callout.extra_classes.iter().cloned());
        let mut pairs = vec![(Text::from("data-callout"), Text::from(kind))];
        pairs.extend(callout.extra_attrs.iter().cloned());
        // The attributes come after the content in Pandoc, and so do their warnings.
        let (mut attrs, later) =
            self.warn_later(|w| w.attrs(&Attr::new(callout.id.clone(), classes, pairs)));
        attrs.extend(extra);
        let title = match &callout.title {
            Some(title) => self.escape(title),
            None => self.escape(&callout.kind.title()),
        };
        let title_class = [("class".to_owned(), "callout-title".to_owned())];
        let name = match callout.collapse {
            CalloutCollapse::Open | CalloutCollapse::Closed if self.html5() => {
                self.tag_start("details", &attrs);
                if callout.collapse == CalloutCollapse::Open {
                    self.out.text(" open");
                }
                self.out.text(">");
                self.out.newline();
                self.text_element("summary", &title_class, &title);
                "details"
            }
            _ => {
                let name = if self.html5() { "aside" } else { "div" };
                self.open(name, &attrs);
                self.out.newline();
                self.text_element("div", &title_class, &title);
                name
            }
        };
        self.out.newline();
        let outer = self.block_level;
        self.block_level += 1;
        // The headings of a callout are not in the table of contents.
        let hidden = self.toc_hidden;
        if self.options.table_of_contents && self.options.template.is_some() {
            self.toc_hidden = true;
        }
        let body_class = [("class".to_owned(), "callout-body".to_owned())];
        let body = self.block_element("div", &body_class, |w| w.lines(content, depth, "\n", &[]));
        self.toc_hidden = hidden;
        self.block_level = outer;
        body?;
        self.out.newline();
        self.close(name);
        self.report_later(later);
        Ok(())
    }

    /// Returns the attributes of a wrapper div without its `wrapper` pair.
    #[inline(never)]
    fn wrapper_attrs(&self, attr: &Attr, extra: Attrs) -> Attrs {
        let pairs = attr
            .attributes
            .iter()
            .filter(|(key, _)| key != "wrapper")
            .cloned()
            .collect();
        let own = Attr::new(attr.id.clone(), attr.classes.clone(), pairs);
        let mut attrs = self.attrs(&own);
        attrs.extend(extra);
        attrs
    }

    /// Returns the element and the attributes of a div, or `None` when the
    /// div gives its content without an element. A separate frame keeps
    /// these locals off the recursive frame of `div`.
    #[inline(never)]
    fn div_element(&self, attr: &Attr, extra: Attrs, notes: bool) -> Option<(&'static str, Attrs)> {
        if notes {
            let mut attrs = self.attrs(attr);
            attrs.extend(extra);
            if self.revealjs() {
                return Some(("aside", attrs));
            }
            attrs.push(("role".into(), "note".into()));
            return Some(("div", attrs));
        }
        let attr = if self.slides.is_some()
            && (attr.has_class("incremental") || attr.has_class("nonincremental"))
        {
            let mut attr = attr.clone();
            attr.classes
                .retain(|class| !matches!(class.as_str(), "incremental" | "nonincremental"));
            if attr.id.is_empty()
                && attr.classes.is_empty()
                && attr.attributes.is_empty()
                && extra.is_empty()
            {
                return None;
            }
            std::borrow::Cow::Owned(attr)
        } else {
            std::borrow::Cow::Borrowed(attr)
        };
        let (name, attr) = if attr.has_class("section") && self.html5() {
            let classes = attr
                .classes
                .iter()
                .filter(|c| *c != "section")
                .cloned()
                .collect();
            (
                "section",
                Attr::new(attr.id.clone(), classes, attr.attributes.clone()),
            )
        } else {
            ("div", attr.into_owned())
        };
        let mut attrs = self.div_attrs(&attr);
        attrs.extend(extra);
        Some((name, attrs))
    }

    /// Returns the attributes of a `div` element with the rules of its
    /// special names. A pair that a rule adds comes last, so an own pair with
    /// the same key wins with a warning, as in Pandoc.
    #[inline(never)]
    fn div_attrs(&self, attr: &Attr) -> Attrs {
        let mut pairs = attr.attributes.clone();
        if has_div_rule(attr, DivRule::Column) {
            let (widths, mut rest): (Vec<_>, Vec<_>) =
                pairs.into_iter().partition(|(key, _)| key == "width");
            rest.extend(
                widths
                    .into_iter()
                    .map(|(_, value)| (Text::from("style"), format!("width:{value};").into())),
            );
            pairs = rest;
        }
        if self.html5() {
            for (rule, role) in [(DivRule::BibBody, "list"), (DivRule::Entry, "listitem")] {
                if has_div_rule(attr, rule) {
                    pairs.push((Text::from("role"), Text::from(role)));
                }
            }
        }
        self.attrs(&Attr::new(attr.id.clone(), attr.classes.clone(), pairs))
    }

    fn raw_accepted(&self, format: &Format) -> bool {
        format == "html"
            || format == "html4"
            || (self.html5() && format == "html5")
            || (self.slides.is_some() && SlideFormat::from_name(format.as_str()).is_some())
            || match self.version {
                Version::Epub2 => format == "epub" || format == "epub2",
                Version::Epub3 => format == "epub" || format == "epub3",
                _ => false,
            }
    }

    /// Returns `true` for raw TeX that the writer shows as display math: a
    /// math environment with a math method that can show it.
    fn raw_math(&self, format: &Format, text: &str) -> bool {
        (format == "tex" || format == "latex")
            && !matches!(
                self.options.html_math_method,
                HtmlMathMethod::PlainMath | HtmlMathMethod::GladTex
            )
            && starts_math_environment(text)
    }

    /// Writes raw content that the format accepts, or raw TeX math.
    /// Returns `false` when the writer writes nothing.
    pub(super) fn raw(&mut self, format: &Format, text: &str, depth: usize) -> Result<bool> {
        if self.raw_accepted(format) {
            self.out.text(text);
            Ok(true)
        } else if self.raw_math(format, text) {
            self.math(MathType::DisplayMath, text, depth)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn list_items(&mut self, items: &[Vec<Block>], depth: usize) -> Result<()> {
        let no_li_class = !(self.incremental && self.revealjs());
        let start = if no_li_class
            && self.slides.is_none()
            && !self.obfuscating
            && depth + 3 < self.max_depth
        {
            let cfg = weavon_html_core::FastInlineConfig {
                wraps: self.wraps(),
                can_nest: depth + 3 < self.max_depth,
                html5: self.html5(),
                in_link: self.in_link,
                in_cite: self.in_cite,
                plain_fragment_ok: !self.revealjs() && self.options.identifier_prefix.is_empty(),
            };
            weavon_html_core::try_render_plain_list_items_fast(
                &mut self.out,
                items,
                cfg,
                !self.incremental && depth + 5 < self.max_depth,
            )
        } else {
            0
        };
        for item in &items[start..] {
            self.out.cr();
            if no_li_class
                && self.slides.is_none()
                && let [Block::Plain(inlines)] = item.as_slice()
                && task_marker(item).is_none()
                && self.inlines_present(inlines)
            {
                let item_depth = self.enter(depth)?;
                self.out.text_sized("<li>", 4);
                self.block_level += 1;
                let res = self.inlines(inlines, item_depth);
                self.block_level -= 1;
                res?;
                self.out.text_sized("</li>", 5);
            } else {
                let class = self.list_item_class();
                self.inline_element("li", &class, |w| w.task_item(item, depth))?;
            }
        }
        Ok(())
    }

    /// Returns the first attribute of a list: the class `incremental`, or none.
    fn list_class(&self) -> Attrs {
        if self.incremental && !self.revealjs() {
            vec![("class".to_owned(), "incremental".to_owned())]
        } else {
            Attrs::new()
        }
    }

    pub(super) fn list(
        &mut self,
        name: &str,
        attrs: &[(String, String)],
        body: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.open(name, attrs);
        self.out.newline();
        body(self)?;
        self.out.cr();
        self.close(name);
        Ok(())
    }

    #[inline(never)]
    fn bullet_list(&mut self, items: &[Vec<Block>], depth: usize, extra: Attrs) -> Result<()> {
        if extra.is_empty()
            && !self.incremental
            && self.slides.is_none()
            && !self.obfuscating
            && depth + 5 < self.max_depth
        {
            let wraps = self.wraps();
            let limit = if wraps {
                usize::try_from(self.options.columns).unwrap_or(72)
            } else {
                usize::MAX
            };
            let mut buf = std::mem::take(&mut self.math_buf);
            let handled = weavon_html_core::try_render_simple_list_fast(
                &mut self.out,
                &mut buf,
                "<ul>",
                "</ul>",
                items,
                wraps,
                limit,
                true,
            );
            self.math_buf = buf;
            if handled {
                return Ok(());
            }
        }
        let tasks = items.iter().all(|item| task_marker(item).is_some());
        let mut attrs = self.list_class();
        if tasks {
            attrs.push(("class".to_owned(), "task-list".to_owned()));
        }
        attrs.extend(extra);
        self.list("ul", &attrs, |w| w.list_items(items, depth))
    }

    fn task_item(&mut self, item: &[Block], depth: usize) -> Result<()> {
        let Some((first, rest)) = item.split_first() else {
            return self.blocks(item, depth);
        };
        let (Block::Plain(inlines) | Block::Para(inlines)) = first else {
            return self.blocks(item, depth);
        };
        let Some(checked) = task_marker(item) else {
            return self.blocks(item, depth);
        };
        let para = matches!(first, Block::Para(_));
        if para {
            self.out.text("<p>");
        }
        self.out.text("<label>");
        if checked {
            self.void(
                "input",
                &[
                    ("type".into(), "checkbox".into()),
                    ("checked".into(), String::new()),
                ],
            );
        } else {
            self.void("input", &[("type".into(), "checkbox".into())]);
        }
        self.inlines(inlines.get(2..).unwrap_or_default(), depth)?;
        self.out.text("</label>");
        if para {
            self.out.text("</p>");
        }
        if self.slides.is_some() {
            self.stream_then_lines(|w| w.blocks(rest, depth))?;
        } else {
            for block in rest {
                self.out.cr();
                self.block(block, depth)?;
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn ordered_list(
        &mut self,
        list_attrs: &ListAttributes,
        items: &[Vec<Block>],
        depth: usize,
        extra: Attrs,
    ) -> Result<()> {
        if list_attrs.start == 1
            && list_attrs.style != ListNumberStyle::Example
            && !(self.incremental && !self.revealjs())
            && extra.is_empty()
        {
            let style = match list_attrs.style {
                ListNumberStyle::DefaultStyle => None,
                ListNumberStyle::Example | ListNumberStyle::Decimal => {
                    Some(("1", "list-style-type: decimal"))
                }
                ListNumberStyle::LowerRoman => Some(("i", "list-style-type: lower-roman")),
                ListNumberStyle::UpperRoman => Some(("I", "list-style-type: upper-roman")),
                ListNumberStyle::LowerAlpha => Some(("a", "list-style-type: lower-alpha")),
                ListNumberStyle::UpperAlpha => Some(("A", "list-style-type: upper-alpha")),
            };
            if !self.incremental
                && self.slides.is_none()
                && !self.obfuscating
                && depth + 5 < self.max_depth
            {
                let open_tag = match style {
                    None => Some("<ol>"),
                    Some(("1", _)) if self.html5() => Some("<ol type=\"1\">"),
                    Some(("a", _)) if self.html5() => Some("<ol type=\"a\">"),
                    Some(("A", _)) if self.html5() => Some("<ol type=\"A\">"),
                    Some(("i", _)) if self.html5() => Some("<ol type=\"i\">"),
                    Some(("I", _)) if self.html5() => Some("<ol type=\"I\">"),
                    _ => None,
                };
                if let Some(open_tag) = open_tag {
                    let wraps = self.wraps();
                    let limit = if wraps {
                        usize::try_from(self.options.columns).unwrap_or(72)
                    } else {
                        usize::MAX
                    };
                    let mut buf = std::mem::take(&mut self.math_buf);
                    let handled = weavon_html_core::try_render_simple_list_fast(
                        &mut self.out,
                        &mut buf,
                        open_tag,
                        "</ol>",
                        items,
                        wraps,
                        limit,
                        true,
                    );
                    self.math_buf = buf;
                    if handled {
                        return Ok(());
                    }
                }
            }
            match style {
                None => self.open_empty("ol"),
                Some((letter, _)) if self.html5() => self.open_str("ol", &[("type", letter)]),
                Some((_, css)) => self.open_str("ol", &[("style", css)]),
            }
            self.out.newline();
            self.list_items(items, depth)?;
            self.out.cr();
            self.close("ol");
            return Ok(());
        }
        let mut attrs = self.list_class();
        if list_attrs.start != 1 {
            attrs.push(("start".into(), list_attrs.start.to_string()));
        }
        if list_attrs.style == ListNumberStyle::Example {
            attrs.push(("class".into(), "example".into()));
        }
        let style = match list_attrs.style {
            ListNumberStyle::DefaultStyle => None,
            ListNumberStyle::Example | ListNumberStyle::Decimal => Some(("1", "decimal")),
            ListNumberStyle::LowerRoman => Some(("i", "lower-roman")),
            ListNumberStyle::UpperRoman => Some(("I", "upper-roman")),
            ListNumberStyle::LowerAlpha => Some(("a", "lower-alpha")),
            ListNumberStyle::UpperAlpha => Some(("A", "upper-alpha")),
        };
        if let Some((letter, css)) = style {
            if self.html5() {
                attrs.push(("type".into(), letter.into()));
            } else {
                attrs.push(("style".into(), format!("list-style-type: {css}")));
            }
        }
        attrs.extend(extra);
        self.list("ol", &attrs, |w| w.list_items(items, depth))
    }

    /// Writes a caption: the inlines of a single plain block, or the blocks.
    pub(crate) fn caption_body(&mut self, caption: &Caption, depth: usize) -> Result<()> {
        match caption.long.as_slice() {
            [Block::Plain(inlines)] => self.inlines(inlines, depth),
            blocks => self.blocks(blocks, depth),
        }
    }

    #[inline(never)]
    fn figure(
        &mut self,
        attr: &Attr,
        caption: &Caption,
        content: &[Block],
        depth: usize,
        extra: Attrs,
    ) -> Result<()> {
        let mut attrs = if self.html5() {
            Attrs::new()
        } else {
            vec![("class".to_owned(), "float".to_owned())]
        };
        // The attributes come after the content in Pandoc, and so do their warnings.
        let (own, later) = self.warn_later(|w| w.attrs(attr));
        attrs.extend(own);
        attrs.extend(extra);
        let name = if self.html5() { "figure" } else { "div" };
        self.block_element(name, &attrs, |w| {
            w.blocks(content, depth)?;
            if !caption.long.is_empty() {
                w.out.newline();
                if w.html5() {
                    let mut attrs = Attrs::new();
                    if w.caption_repeats_alt(caption, content) {
                        attrs.push(("aria-hidden".into(), "true".into()));
                    }
                    w.inline_element("figcaption", &attrs, |w| w.caption_body(caption, depth))?;
                } else {
                    let attrs = [("class".to_owned(), "figcaption".to_owned())];
                    w.inline_element("div", &attrs, |w| w.caption_body(caption, depth))?;
                }
            }
            Ok(())
        })?;
        self.report_later(later);
        Ok(())
    }

    fn caption_repeats_alt(&self, caption: &Caption, content: &[Block]) -> bool {
        let [Block::Plain(inlines)] = content else {
            return false;
        };
        let [Inline::Image(b)] = inlines.as_slice() else {
            return false;
        };
        let (image_attr, alt, _) = &**b;
        let shown_alt = image_attr
            .get("alt")
            .map_or_else(|| stringify(alt), Text::new);
        shown_alt == stringify_blocks(&caption.long)
    }
}

/// What a name with a special meaning does to a div. `tools/classes.py`
/// found the names with the oracle and records their matrix in `classes.jsonl`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DivRule {
    /// The div is never the section of its first heading.
    NoSection,
    /// As `NoSection`, and its units are joined with no separator.
    Columns,
    /// As `NoSection`, and each `width` pair becomes a `style` pair at the end.
    Column,
    /// HTML5 adds `role="list"`. The identifier `refs` has this rule too.
    BibBody,
    /// HTML5 adds `role="listitem"`, and each paragraph inside is plain text.
    Entry,
}

/// The classes with a special meaning on a div.
const DIV_CLASSES: &[(&str, DivRule)] = &[
    ("cell", DivRule::NoSection),
    ("column", DivRule::Column),
    ("columns", DivRule::Columns),
    ("csl-bib-body", DivRule::BibBody),
    ("csl-entry", DivRule::Entry),
    ("fragment", DivRule::NoSection),
];

/// Reads the callout parts of a div other than its content, or `None` for
/// a div that is not a callout. The box keeps the recursive frame of `div` small.
#[inline(never)]
fn callout_view(attr: &Attr) -> Option<Box<Callout>> {
    if !attr.has_class(CALLOUT_CLASS) {
        return None;
    }
    Callout::from_block(&Block::div(attr.clone(), Vec::new())).map(Box::new)
}

/// Returns the value of the first `wrapper` pair.
fn wrapper_value(attr: &Attr) -> Option<&str> {
    attr.attributes
        .iter()
        .find_map(|(key, value)| (key == "wrapper").then_some(value.as_str()))
}

/// Returns `true` when a name of the div has the rule.
fn has_div_rule(attr: &Attr, rule: DivRule) -> bool {
    (rule == DivRule::BibBody && attr.id == "refs")
        || attr
            .classes
            .iter()
            .any(|class| DIV_CLASSES.contains(&(class.as_str(), rule)))
}

/// Returns `true` for a div that is never the section of its first heading.
/// The class `section` cancels the rule.
pub(super) fn never_a_section(attr: &Attr) -> bool {
    !attr.has_class("section")
        && [DivRule::NoSection, DivRule::Columns, DivRule::Column]
            .into_iter()
            .any(|rule| has_div_rule(attr, rule))
}

/// Returns `true` for a `csl-no-*` class.
pub(super) fn is_csl_style_class(class: &str) -> bool {
    matches!(class, "csl-no-emph" | "csl-no-strong" | "csl-no-smallcaps")
}

/// Returns `true` for a CSL class that makes a span a `div`.
pub(super) fn is_csl_block_class(class: &str) -> bool {
    matches!(
        class,
        "csl-block" | "csl-left-margin" | "csl-right-inline" | "csl-indent"
    )
}

/// Returns the styles of the `csl-no-*` classes, in the fixed order of Pandoc:
/// emphasis, strong emphasis, small capitals. A repeated class counts once.
pub(super) fn csl_styles(classes: &[Text]) -> String {
    [
        ("csl-no-emph", "font-style:normal;"),
        ("csl-no-strong", "font-weight:normal;"),
        ("csl-no-smallcaps", "font-variant:normal;"),
    ]
    .iter()
    .filter(|(class, _)| classes.iter().any(|c| c == class))
    .map(|(_, style)| *style)
    .collect()
}

/// Returns the smallest heading level in the document, if there is a heading.
/// The walk uses a stack, so it does not recurse.
pub(super) fn min_heading_level(blocks: &[Block]) -> Option<i64> {
    let mut min: Option<i64> = None;
    let mut stack: Vec<&Block> = blocks.iter().collect();
    let mut inline_stack: Vec<&Inline> = Vec::new();
    loop {
        if let Some(inline) = inline_stack.pop() {
            match inline {
                Inline::Note(blocks) => stack.extend(blocks.iter()),
                Inline::Emph(c)
                | Inline::Underline(c)
                | Inline::Strong(c)
                | Inline::Strikeout(c)
                | Inline::Superscript(c)
                | Inline::Subscript(c)
                | Inline::SmallCaps(c)
                | Inline::Quoted(_, c) => push_containers(&mut inline_stack, c.iter()),
                Inline::Cite(b) => {
                    let (_, c) = &**b;
                    push_containers(&mut inline_stack, c.iter())
                }
                Inline::Link(b) | Inline::Image(b) => {
                    let (_, c, _) = &**b;
                    push_containers(&mut inline_stack, c.iter())
                }
                Inline::Span(b) => {
                    let (_, c) = &**b;
                    push_containers(&mut inline_stack, c.iter())
                }
                _ => {}
            }
            continue;
        }
        let Some(block) = stack.pop() else { break };
        match block {
            Block::Header(b) => {
                let (level, _, inlines) = &**b;
                min = Some(min.map_or(*level, |m| m.min(*level)));
                push_containers(&mut inline_stack, inlines.iter());
            }
            Block::Plain(inlines) | Block::Para(inlines) => {
                push_containers(&mut inline_stack, inlines.iter())
            }
            Block::LineBlock(lines) => push_containers(&mut inline_stack, lines.iter().flatten()),
            Block::BlockQuote(blocks) => stack.extend(blocks.iter()),
            Block::Div(b) => {
                let (_, blocks) = &**b;
                stack.extend(blocks.iter())
            }
            Block::BulletList(items) => {
                stack.extend(items.iter().flatten());
            }
            Block::OrderedList(b) => {
                let (_, items) = &**b;
                stack.extend(items.iter().flatten());
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    push_containers(&mut inline_stack, term.iter());
                    stack.extend(definitions.iter().flatten());
                }
            }
            Block::Figure(b) => {
                let (_, caption, blocks) = &**b;
                stack.extend(caption.long.iter());
                stack.extend(blocks.iter());
            }
            Block::Table(table) => {
                stack.extend(table.caption.long.iter());
                let rows = table
                    .head
                    .rows
                    .iter()
                    .chain(
                        table
                            .bodies
                            .iter()
                            .flat_map(|b| b.head.iter().chain(b.body.iter())),
                    )
                    .chain(table.foot.rows.iter());
                for row in rows {
                    for cell in &row.cells {
                        stack.extend(cell.content.iter());
                    }
                }
            }
            Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
        }
    }
    min
}

/// Adds the inlines that can hold a note to the stack.
fn push_containers<'a>(stack: &mut Vec<&'a Inline>, inlines: impl IntoIterator<Item = &'a Inline>) {
    stack.extend(inlines.into_iter().filter(|inline| {
        !matches!(
            inline,
            Inline::Str(_)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Code(..)
                | Inline::Math(..)
                | Inline::RawInline(..)
        )
    }));
}

/// Returns `Some(checked)` when the item starts with a task box: `☐` or `☒` and a space.
fn task_marker(item: &[Block]) -> Option<bool> {
    let (Block::Plain(inlines) | Block::Para(inlines)) = item.first()? else {
        return None;
    };
    match inlines.as_slice() {
        [Inline::Str(marker)] | [Inline::Str(marker), Inline::Space, ..] => match marker.as_str() {
            "\u{2610}" => Some(false),
            "\u{2612}" => Some(true),
            _ => None,
        },
        _ => None,
    }
}
