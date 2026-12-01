use super::*;

use weavon_ast::callout::{CALLOUT_CLASS, Callout, CalloutCollapse};

impl Html<'_> {
    /// Renders blocks, one after the other on separate lines. Pandoc joins
    /// blocks with a forced line break and leaves out a block that gives no
    /// HTML, for example an empty paragraph.
    pub(crate) fn blocks(&mut self, blocks: &[Block], depth: usize) -> Result<Doc> {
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
    ) -> Result<Doc> {
        let mut doc = empty();
        let mut first = true;
        for block in blocks {
            if !self.block_present(block) {
                self.report_skipped_block(block);
                continue;
            }
            if !first {
                doc += lit(separator);
            }
            first = false;
            doc += self.block_with(block, depth, extra.to_vec())?;
            // Outside the section path too, a section div writes the pending notes after it.
            if self.block_level == 1
                && matches!(block, Block::Div(attr, _) if attr.has_class("section"))
            {
                self.flush_notes(&mut doc, ReferenceLocation::EndOfBlock, "")?;
            }
        }
        Ok(doc)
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
            Block::RawBlock(format, text) => {
                self.raw_accepted(format) || self.raw_math(format, text)
            }
            Block::Div(attr, content) if self.hide_slide_notes(attr) => {
                !matches!(div_part(self, attr, content), DivPart::Block)
            }
            _ => true,
        }
    }

    #[inline(never)]
    fn code_block(&mut self, attr: &Attr, code: &str, extra: Attrs) -> Result<Doc> {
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
            return Ok(self.revealjs_code_block(attr, &code, &extra));
        }
        let id = if attr.id.is_empty() {
            self.code_blocks += 1;
            format!("cb{}", self.code_blocks)
        } else {
            attr.id.clone()
        };
        let highlight_attr = if literate && self.options.highlight_style.is_some() {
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
        if let Some(doc) = self.highlighted_block(&highlight_attr, &code, &id, &extra)? {
            return Ok(doc);
        }
        let mut attrs = self.attrs(attr);
        attrs.extend(extra);
        let mut doc = self.open("pre", &attrs);
        doc += lit_static("<code>");
        // Pandoc does not count the code text when it decides a line
        // break in the start tag: the text is a nested part of the layout.
        doc += flush(lit(&format!(
            "{}</code></pre>",
            escape_attribute(&code, false)
        )));
        Ok(doc)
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
            !matches!(inline, Inline::RawInline(format, text)
                if !self.raw_accepted(format) && !self.raw_math(format, text))
        })
    }

    fn block(&mut self, block: &Block, depth: usize) -> Result<Doc> {
        self.block_with(block, depth, Attrs::new())
    }

    /// Renders a block. `extra` are attributes after the own attributes of
    /// its outer element; a block without an element drops them.
    pub(super) fn block_with(&mut self, block: &Block, depth: usize, extra: Attrs) -> Result<Doc> {
        let depth = self.enter(depth)?;
        // `div` counts its own level.
        let container = !matches!(block, Block::Div(..));
        self.block_level += usize::from(container);
        let doc = self.render_block(block, depth, extra);
        self.block_level -= usize::from(container);
        doc
    }

    /// Renders a block; `block_with` keeps the level count.
    fn render_block(&mut self, block: &Block, depth: usize, extra: Attrs) -> Result<Doc> {
        Ok(match block {
            Block::Plain(inlines) => self.inlines(inlines, depth)?,
            Block::Para(inlines) if self.plain_paragraphs => self.inlines(inlines, depth)?,
            Block::Para(inlines) => {
                let body = self.inlines(inlines, depth)?;
                self.inline_element("p", &extra, body)
            }
            Block::LineBlock(lines) => self.line_block(lines, depth, extra)?,
            Block::CodeBlock(attr, code) => self.code_block(attr, code, extra)?,
            Block::RawBlock(format, text) => self.raw(format, text, depth)?.unwrap_or_else(|| {
                self.report_skipped_block(block);
                empty()
            }),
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
                let body = self.blocks(blocks, depth)?;
                self.block_element("blockquote", &extra, body)
            }
            Block::OrderedList(list_attrs, items) => {
                self.ordered_list(list_attrs, items, depth, extra)?
            }
            Block::BulletList(items) => self.bullet_list(items, depth, extra)?,
            Block::DefinitionList(items) => self.definition_list(items, depth, extra)?,
            Block::Header(level, attr, inlines) => {
                let number = self.loose_number(attr);
                self.header(*level, attr, extra, number.as_ref(), inlines, depth)?
            }
            Block::HorizontalRule => self.void("hr", &extra),
            Block::Table(table) => self.table(table, depth, extra)?,
            Block::Figure(attr, caption, content) => {
                self.figure(attr, caption, content, depth, extra)?
            }
            Block::Div(attr, content) => self.div(attr, content, depth, false, extra)?,
        })
    }

    #[inline(never)]
    fn line_block(&mut self, lines: &[Vec<Inline>], depth: usize, extra: Attrs) -> Result<Doc> {
        let mut body = empty();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                body += lit_static("<br />");
                body += cr();
            }
            body += self.inlines(line, depth)?;
        }
        let mut attrs = vec![("class".to_owned(), "line-block".to_owned())];
        attrs.extend(extra);
        Ok(self.inline_element("div", &attrs, body))
    }

    #[inline(never)]
    fn definition_list(
        &mut self,
        items: &[(Vec<Inline>, Vec<Vec<Block>>)],
        depth: usize,
        extra: Attrs,
    ) -> Result<Doc> {
        let mut body = empty();
        for (term, definitions) in items {
            body += cr();
            let term = self.inlines(term, depth)?;
            body += self.inline_element("dt", &self.list_item_class(), term);
            body += lit_static("\n");
            for definition in definitions {
                body += cr();
                let content = self.blocks(definition, depth)?;
                body += self.block_element("dd", &self.list_item_class(), content);
            }
            body += lit_static("\n");
        }
        let mut attrs = self.list_class();
        attrs.extend(extra);
        let mut doc = self.open("dl", &attrs);
        doc += lit_static("\n");
        doc += body;
        doc += cr();
        doc += lit_static("</dl>");
        Ok(doc)
    }

    pub(super) fn div(
        &mut self,
        attr: &Attr,
        content: &[Block],
        depth: usize,
        sections: bool,
        extra: Attrs,
    ) -> Result<Doc> {
        self.wrote_bibliography |= attr.has_class("csl-bib-body");
        if self.native
            && let Some(callout) = callout_view(attr)
        {
            return self.callout(&callout, content, depth, extra);
        }
        if let (false, Some("section"), Some((Block::Header(level, heading, inlines), rest))) = (
            sections,
            attr.classes.first().map(Text::as_str),
            content.split_first(),
        ) {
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
                    Ok(empty())
                }
                _ => Ok(empty()),
            };
        }
        let outer = self.block_level;
        let notes = self.slides.is_some() && attr.has_class("notes");
        if notes && !self.html5() {
            return Ok(empty());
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
        let body = body?;
        Ok(self.div_element(attr, extra, notes, body))
    }

    /// Renders a callout in native mode. A callout that can fold is a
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
    ) -> Result<Doc> {
        let outer = self.block_level;
        self.block_level += 1;
        // The headings of a callout are not in the table of contents.
        let hidden = self.toc_hidden;
        if self.options.table_of_contents && self.options.template.is_some() {
            self.toc_hidden = true;
        }
        let body = self.lines(content, depth, "\n", &[]);
        self.toc_hidden = hidden;
        self.block_level = outer;
        let body = self.block_element(
            "div",
            &[("class".to_owned(), "callout-body".to_owned())],
            body?,
        );
        let kind = callout.kind.as_str();
        let mut classes = vec![Text::from("callout"), format!("callout-{kind}")];
        classes.extend(callout.extra_classes.iter().cloned());
        let mut pairs = vec![(Text::from("data-callout"), Text::from(kind))];
        pairs.extend(callout.extra_attrs.iter().cloned());
        let mut attrs = self.attrs(&Attr::new(callout.id.clone(), classes, pairs));
        attrs.extend(extra);
        let title = match &callout.title {
            Some(title) => lit(&self.escape(title)),
            None => lit(&self.escape(&callout.kind.title())),
        };
        let title_class = [("class".to_owned(), "callout-title".to_owned())];
        let (name, mut doc, title) = match callout.collapse {
            CalloutCollapse::Open | CalloutCollapse::Closed if self.html5() => {
                let mut start = self.tag_start("details", &attrs);
                if callout.collapse == CalloutCollapse::Open {
                    start += lit_static(" open");
                }
                start += lit_static(">");
                (
                    "details",
                    start,
                    self.inline_element("summary", &title_class, title),
                )
            }
            _ => {
                let name = if self.html5() { "aside" } else { "div" };
                (
                    name,
                    self.open(name, &attrs),
                    self.inline_element("div", &title_class, title),
                )
            }
        };
        doc += lit_static("\n");
        doc += title;
        doc += lit_static("\n");
        doc += body;
        doc += lit(&format!("\n</{name}>"));
        Ok(doc)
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

    /// Puts the rendered content of a div into its element. A separate frame
    /// keeps these locals off the recursive frame of `div`.
    #[inline(never)]
    fn div_element(&self, attr: &Attr, extra: Attrs, notes: bool, body: Doc) -> Doc {
        if notes {
            let mut attrs = self.attrs(attr);
            attrs.extend(extra);
            if self.revealjs() {
                return self.block_element("aside", &attrs, body);
            }
            attrs.push(("role".into(), "note".into()));
            return self.block_element("div", &attrs, body);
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
                return body;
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
        self.block_element(name, &attrs, body)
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
                    .map(|(_, value)| (Text::from("style"), format!("width:{value};"))),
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

    pub(super) fn raw(&mut self, format: &Format, text: &str, depth: usize) -> Result<Option<Doc>> {
        if self.raw_accepted(format) {
            Ok(Some(lit(text)))
        } else if self.raw_math(format, text) {
            self.math(MathType::DisplayMath, text, depth).map(Some)
        } else {
            Ok(None)
        }
    }

    fn list_items(&mut self, items: &[Vec<Block>], depth: usize) -> Result<Doc> {
        let mut body = empty();
        for item in items {
            body += cr();
            let content = self.task_item(item, depth)?;
            body += self.inline_element("li", &self.list_item_class(), content);
        }
        Ok(body)
    }

    /// Returns the first attribute of a list: the class `incremental`, or none.
    fn list_class(&self) -> Attrs {
        if self.incremental && !self.revealjs() {
            vec![("class".to_owned(), "incremental".to_owned())]
        } else {
            Attrs::new()
        }
    }

    pub(super) fn list(&self, name: &str, attrs: &[(String, String)], body: Doc) -> Doc {
        let mut doc = self.open(name, attrs);
        doc += lit_static("\n");
        doc += body;
        doc += cr();
        doc += lit(&format!("</{name}>"));
        doc
    }

    #[inline(never)]
    fn bullet_list(&mut self, items: &[Vec<Block>], depth: usize, extra: Attrs) -> Result<Doc> {
        let tasks = items.iter().all(|item| task_marker(item).is_some());
        let body = self.list_items(items, depth)?;
        let mut attrs = self.list_class();
        if tasks {
            attrs.push(("class".to_owned(), "task-list".to_owned()));
        }
        attrs.extend(extra);
        Ok(self.list("ul", &attrs, body))
    }

    fn task_item(&mut self, item: &[Block], depth: usize) -> Result<Doc> {
        let Some((first, rest)) = item.split_first() else {
            return self.blocks(item, depth);
        };
        let (Block::Plain(inlines) | Block::Para(inlines)) = first else {
            return self.blocks(item, depth);
        };
        let Some(checked) = task_marker(item) else {
            return self.blocks(item, depth);
        };
        let mut label = if checked {
            self.void(
                "input",
                &[
                    ("type".into(), "checkbox".into()),
                    ("checked".into(), String::new()),
                ],
            )
        } else {
            self.void("input", &[("type".into(), "checkbox".into())])
        };
        label += self.inlines(inlines.get(2..).unwrap_or_default(), depth)?;
        let mut doc = self.inline_element("label", &[], label);
        if matches!(first, Block::Para(_)) {
            doc = self.inline_element("p", &[], doc);
        }
        if self.slides.is_some() {
            then_lines(&mut doc, self.blocks(rest, depth)?);
        } else {
            for block in rest {
                doc += cr();
                doc += self.block(block, depth)?;
            }
        }
        Ok(doc)
    }

    #[inline(never)]
    fn ordered_list(
        &mut self,
        list_attrs: &ListAttributes,
        items: &[Vec<Block>],
        depth: usize,
        extra: Attrs,
    ) -> Result<Doc> {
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
        let body = self.list_items(items, depth)?;
        Ok(self.list("ol", &attrs, body))
    }

    /// Renders a caption: the inlines of a single plain block, or the blocks.
    pub(crate) fn caption_body(&mut self, caption: &Caption, depth: usize) -> Result<Doc> {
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
    ) -> Result<Doc> {
        let mut body = self.blocks(content, depth)?;
        if !caption.long.is_empty() {
            let caption_doc = self.caption_body(caption, depth)?;
            body += lit_static("\n");
            if self.html5() {
                let mut attrs = Attrs::new();
                if self.caption_repeats_alt(caption, content) {
                    attrs.push(("aria-hidden".into(), "true".into()));
                }
                body += self.inline_element("figcaption", &attrs, caption_doc);
            } else {
                let attrs = [("class".to_owned(), "figcaption".to_owned())];
                body += self.inline_element("div", &attrs, caption_doc);
            }
        }
        let mut attrs = if self.html5() {
            Attrs::new()
        } else {
            vec![("class".to_owned(), "float".to_owned())]
        };
        attrs.extend(self.attrs(attr));
        attrs.extend(extra);
        let name = if self.html5() { "figure" } else { "div" };
        Ok(self.block_element(name, &attrs, body))
    }

    fn caption_repeats_alt(&self, caption: &Caption, content: &[Block]) -> bool {
        let [Block::Plain(inlines)] = content else {
            return false;
        };
        let [Inline::Image(_, alt, _)] = inlines.as_slice() else {
            return false;
        };
        stringify(alt) == stringify_blocks(&caption.long)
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
    Callout::from_block(&Block::Div(attr.clone(), Vec::new())).map(Box::new)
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
                | Inline::Quoted(_, c)
                | Inline::Cite(_, c)
                | Inline::Link(_, c, _)
                | Inline::Image(_, c, _)
                | Inline::Span(_, c) => push_containers(&mut inline_stack, c.iter()),
                _ => {}
            }
            continue;
        }
        let Some(block) = stack.pop() else { break };
        match block {
            Block::Header(level, _, inlines) => {
                min = Some(min.map_or(*level, |m| m.min(*level)));
                push_containers(&mut inline_stack, inlines.iter());
            }
            Block::Plain(inlines) | Block::Para(inlines) => {
                push_containers(&mut inline_stack, inlines.iter())
            }
            Block::LineBlock(lines) => push_containers(&mut inline_stack, lines.iter().flatten()),
            Block::BlockQuote(blocks) | Block::Div(_, blocks) => stack.extend(blocks.iter()),
            Block::OrderedList(_, items) | Block::BulletList(items) => {
                stack.extend(items.iter().flatten());
            }
            Block::DefinitionList(items) => {
                for (term, definitions) in items {
                    push_containers(&mut inline_stack, term.iter());
                    stack.extend(definitions.iter().flatten());
                }
            }
            Block::Figure(_, caption, blocks) => {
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
