//! Block elements.

mod code;
mod lists;
#[cfg(test)]
mod tests;

use code::CodeForm;
use lists::list_kind;

use weavon_ast::callout::{CALLOUT_CLASS, Callout};
use weavon_ast::{
    Attr, Block, Caption, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, Text,
};
use weavon_core::{Extension, LogMessage, Result};
use weavon_layout::{
    Doc, blankline, blanklines, chomp, cr, empty, hang, literal, nest, nowrap, prefixed, space,
    vcat,
};

use crate::inlines::{alt_inlines, attr_text, is_haskell_space, longest_run};
use crate::{Variant, W};
use weavon_core::shared::stringify;

/// Returns `true` for two ordered lists with different number styles or
/// delimiters in the output. The reader starts a new list at such a change,
/// so the two lists need no separator.
fn other_number_style(previous: &Block, block: &Block) -> bool {
    let shown = |attributes: &ListAttributes| {
        let style = match attributes.style {
            ListNumberStyle::DefaultStyle => ListNumberStyle::Decimal,
            style => style,
        };
        let delim = match attributes.delim {
            ListNumberDelim::DefaultDelim => ListNumberDelim::Period,
            delim => delim,
        };
        (style, delim)
    };
    match (previous, block) {
        (Block::OrderedList(previous), Block::OrderedList(next)) => {
            let (previous, next) = (shown(&previous.0), shown(&next.0));
            previous != next && ![previous.0, next.0].contains(&ListNumberStyle::Example)
        }
        _ => false,
    }
}

enum BlockSpacing {
    Default,
    ListSeparator,
    BlankAfterPlain,
    TightRaw,
}

/// The text of a raw block, by the way that the writer joins it to the next block.
enum RawBody {
    /// The text with its own newlines.
    Verbatim(Doc),
    /// The text without its final newlines.
    Trimmed(Doc),
    /// A fenced block with the `raw_attribute` form.
    Fence(Doc),
}

/// Reads the callout parts of a div other than its content, or `None` for
/// a div that is not a callout. The box keeps the recursive frame of `div` small.
#[inline(never)]
fn callout_view(attr: &Attr) -> Option<Box<Callout>> {
    if !attr.has_class(CALLOUT_CLASS) {
        return None;
    }
    Callout::from_block(&Block::div(attr.clone(), Vec::new())).map(Box::new)
}

/// Returns `true` when `inlines` contains a `LineBreak` at any inline depth
/// (outside `Note` bodies).
fn has_line_break(inlines: &[Inline]) -> bool {
    let mut stack: Vec<&[Inline]> = vec![inlines];
    while let Some(list) = stack.pop() {
        for inline in list {
            match inline {
                Inline::LineBreak => return true,
                Inline::Emph(c)
                | Inline::Underline(c)
                | Inline::Strong(c)
                | Inline::Strikeout(c)
                | Inline::Superscript(c)
                | Inline::Subscript(c)
                | Inline::SmallCaps(c)
                | Inline::Quoted(_, c) => stack.push(c),
                Inline::Link(b) | Inline::Image(b) => stack.push(&b.1),
                Inline::Span(b) => stack.push(&b.1),
                Inline::Cite(b) => stack.push(&b.1),
                _ => {}
            }
        }
    }
    false
}

/// The marker of a GitHub alert for the first class of a div.
fn alert_kind(class: &str) -> Option<&'static str> {
    Some(match class {
        "note" => "NOTE",
        "tip" => "TIP",
        "important" => "IMPORTANT",
        "warning" => "WARNING",
        "caution" => "CAUTION",
        _ => return None,
    })
}

/// Ends each blank line of HTML text with `&#10;` in place of its line
/// break, because a blank line would end the HTML block in CommonMark.
pub(crate) fn mark_blank_lines(text: &str) -> Text {
    let mut out = Text::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('\n') {
        let (before, after) = rest.split_at(start + 1);
        out.push_str(before);
        let trimmed = after.trim_start_matches(|c| c != '\n' && is_haskell_space(c));
        let (blank, line) = after.split_at(after.len() - trimmed.len());
        out.push_str(blank);
        rest = match line.strip_prefix('\n') {
            Some(next) => {
                out.push_str("&#10;");
                next
            }
            None => line,
        };
    }
    out.push_str(rest);
    out
}

impl W<'_> {
    /// Renders a list of blocks.
    pub(crate) fn block_list(&mut self, blocks: &[Block]) -> Result<Doc> {
        self.enter()?;
        let mut out = empty();
        for (index, block) in blocks.iter().enumerate() {
            let previous = index.checked_sub(1).and_then(|i| blocks.get(i));
            let next = blocks.get(index + 1);
            out += self.block_with_spacing(previous, block, next)?;
        }
        self.leave();
        Ok(out)
    }

    pub(crate) fn block_with_spacing(
        &mut self,
        previous: Option<&Block>,
        block: &Block,
        next: Option<&Block>,
    ) -> Result<Doc> {
        Ok(match (block, self.block_spacing(previous, block, next)) {
            (_, BlockSpacing::ListSeparator) => {
                let sep = if self.has(Extension::XMdxSafe) {
                    "{/* */}"
                } else if self.has(Extension::RawHtml) {
                    "<!-- -->"
                } else {
                    "&nbsp;"
                };
                literal(sep) + blankline() + self.block(block)?
            }
            (Block::Plain(inlines), BlockSpacing::BlankAfterPlain) => {
                self.inlines(inlines)? + blankline()
            }
            (Block::RawBlock(b), BlockSpacing::TightRaw) => {
                let (format, text) = &**b;
                self.raw_block(block, &format.as_str().to_lowercase(), text, true)
            }
            (Block::RawBlock(b), _)
                if !b.1.is_empty()
                    && !b.1.ends_with('\n')
                    && next.is_some_and(|next| {
                        !matches!(next, Block::RawBlock(..) | Block::Plain(_))
                    }) =>
            {
                let (format, text) = &**b;
                // Pandoc adds a line end to a raw block before another
                // block, and the message about a dropped block shows it.
                let shown = Block::raw_block(format.clone(), format!("{text}\n").into());
                self.raw_block(&shown, &format.as_str().to_lowercase(), text, false)
            }
            _ => self.block(block)?,
        })
    }

    fn block_spacing(
        &self,
        previous: Option<&Block>,
        block: &Block,
        next: Option<&Block>,
    ) -> BlockSpacing {
        match block {
            Block::Plain(_)
                if next.is_some_and(|next| {
                    !matches!(next, Block::RawBlock(..))
                        && (self.list_level == 0
                            || self.round_trip && matches!(next, Block::Plain(_))
                            || matches!(next, Block::DefinitionList(_))
                                && (self.has(Extension::DefinitionLists)
                                    || self.variant == Variant::Markua)
                            || matches!(next, Block::Div(..)) && self.has(Extension::FencedDivs))
                }) =>
            {
                BlockSpacing::BlankAfterPlain
            }
            Block::RawBlock(..)
                if self.variant != Variant::Commonmark
                    && matches!(next, Some(Block::RawBlock(..) | Block::Plain(_))) =>
            {
                BlockSpacing::TightRaw
            }
            _ => {
                if !matches!(self.variant, Variant::Plain | Variant::Markua)
                    && let Some(previous_block) = previous
                    && let Some(previous) = list_kind(previous_block)
                    && !(self.round_trip && other_number_style(previous_block, block))
                    && (list_kind(block) == Some(previous)
                        || matches!(block, Block::CodeBlock(b) if matches!(self.code_form(&b.0), CodeForm::Indented)))
                {
                    BlockSpacing::ListSeparator
                } else {
                    BlockSpacing::Default
                }
            }
        }
    }
    fn block(&mut self, block: &Block) -> Result<Doc> {
        if matches!(block, Block::Div(..)) {
            return self.block_node(block);
        }
        let outer = std::mem::take(&mut self.div_count);
        let out = self.block_node(block);
        self.div_count = outer;
        out
    }

    fn block_node(&mut self, block: &Block) -> Result<Doc> {
        Ok(match block {
            Block::Plain(inlines) => self.inlines(inlines)? + cr(),
            Block::Para(inlines) => self.inlines(inlines)? + blankline(),
            Block::LineBlock(lines) => self.line_block(lines)?,
            Block::CodeBlock(b) => {
                let (attr, text) = &**b;
                self.code_block(attr, text)
            }
            Block::RawBlock(b) => {
                let (format, text) = &**b;
                self.raw_block(block, &format.as_str().to_lowercase(), text, false)
            }
            Block::BlockQuote(blocks) => {
                let inner = self.block_list(blocks)?;
                if self.has(Extension::LiterateHaskell) {
                    literal(" > ") + prefixed(" > ", inner) + blankline()
                } else if self.plain() {
                    literal("  ") + nest(2, inner) + blankline()
                } else {
                    literal("> ") + prefixed("> ", inner) + blankline()
                }
            }
            Block::OrderedList(b) => {
                let (attrs, items) = &**b;
                self.ordered_list(attrs, items)?
            }
            Block::BulletList(items) => self.bullet_list(items)?,
            Block::DefinitionList(items) => self.definition_list(items)?,
            Block::Header(b) => {
                let (level, attr, inlines) = &**b;
                self.header(*level, attr, inlines)?
            }
            Block::HorizontalRule if self.variant == Variant::Markua => {
                blankline() + literal("* * *") + blankline()
            }
            Block::HorizontalRule => {
                let width = crate::run_length(self.opts.columns);
                blankline() + literal("-".repeat(width)) + blankline()
            }
            Block::Table(table) => self.table(block, table)?,
            Block::Figure(b) => {
                let (attr, caption, blocks) = &**b;
                self.figure(block, attr, caption, blocks)?
            }
            Block::Div(b) => {
                let (attr, blocks) = &**b;
                self.div(attr, blocks, None)?
            }
        })
    }

    fn line_block(&mut self, lines: &[Vec<Inline>]) -> Result<Doc> {
        if self.plain() {
            let mut out = empty();
            for (index, line) in lines.iter().enumerate() {
                if index > 0 {
                    out += cr();
                }
                if line.is_empty() {
                    out += blankline();
                } else {
                    out += self.inlines(line)?;
                }
            }
            return Ok(out + blankline());
        }
        if self.has(Extension::LineBlocks) {
            let mut docs = Vec::new();
            for line in lines {
                let content = self.inline_list(line, false)?;
                docs.push(hang(2, literal("| "), content));
            }
            return Ok(vcat(docs) + blankline());
        }
        let parts: Vec<&[Inline]> = lines.iter().map(Vec::as_slice).collect();
        Ok(self.inline_lines(&parts)? + blankline())
    }

    fn raw_block(&mut self, block: &Block, format: &str, text: &str, tight: bool) -> Doc {
        match self.raw_body(format, text) {
            Some(RawBody::Fence(body)) => body + cr(),
            Some(RawBody::Trimmed(body)) if tight => body + cr(),
            Some(RawBody::Verbatim(body)) if tight || text.ends_with('\n') => body + literal("\n"),
            Some(RawBody::Verbatim(body) | RawBody::Trimmed(body)) => body + blankline(),
            None => {
                self.messages
                    .push(LogMessage::BlockNotRendered(weavon_native::show_block(
                        block,
                        self.max_depth,
                    )));
                empty()
            }
        }
    }

    /// The text of a raw block without the separator after it, or `None`
    /// when the format drops the block.
    fn raw_body(&self, format: &str, text: &str) -> Option<RawBody> {
        let sanitized;
        let text = if self.has(Extension::XMdxSafe) && matches!(format, "html" | "html4" | "html5")
        {
            sanitized = crate::mdx::sanitize_html(text);
            sanitized.as_str()
        } else {
            text
        };
        let marked;
        let text = if self.has(Extension::MarkdownAttribute)
            && matches!(format, "html" | "html4" | "html5")
            && let Some(changed) = crate::html::mark_last_open_tag(text)
        {
            marked = changed;
            marked.as_str()
        } else {
            text
        };
        if self.plain() && format == "plain" {
            return Some(RawBody::Trimmed(literal(text.trim_end_matches('\n'))));
        }
        let own = !self.plain()
            && (self.variant != Variant::Markua && format == "markdown"
                || self.variant == Variant::Markdown && format.starts_with("markdown")
                || self.variant == Variant::Commonmark
                    && matches!(format, "commonmark" | "gfm" | "commonmark_x"));
        let html = matches!(format, "html" | "html4" | "html5");
        let tex = matches!(format, "latex" | "tex");
        if self.variant == Variant::Commonmark {
            if html && self.dialect != crate::Dialect::Llm {
                let text = mark_blank_lines(text);
                return Some(RawBody::Trimmed(literal(text.trim_end_matches('\n'))));
            }
            if own {
                return Some(RawBody::Trimmed(literal(text.trim_end_matches('\n'))));
            }
        } else if own || html && self.has(Extension::RawHtml) || tex && self.has(Extension::RawTex)
        {
            return Some(RawBody::Verbatim(literal(text)));
        }
        if self.has(Extension::RawAttribute) {
            let ticks = "`".repeat((longest_run(text, '`') + 1).max(3));
            return Some(RawBody::Fence(
                literal(format!("{ticks}{{={format}}}"))
                    + cr()
                    + literal(text)
                    + cr()
                    + literal(ticks),
            ));
        }
        None
    }

    fn header(&mut self, level: i64, attr: &Attr, inlines: &[Inline]) -> Result<Doc> {
        let has_lb = self.variant == Variant::Commonmark && has_line_break(inlines);
        let gutenberg = self.plain() && self.has(Extension::Gutenberg);
        self.in_heading = true;
        self.heading_has_breaks = has_lb;
        let upper = self.upper;
        self.upper = upper || gutenberg && level == 1;
        let raw_contents = self.inline_list(inlines, true);
        self.upper = upper;
        self.heading_has_breaks = false;
        self.in_heading = false;
        let raw_contents = raw_contents?;
        let contents = nowrap(raw_contents.clone());
        if gutenberg && level == 1 {
            return Ok(blanklines(3) + contents + blanklines(2));
        }
        if gutenberg && level == 2 {
            return Ok(blanklines(2) + contents + blankline());
        }
        if self.plain() {
            if self.has(Extension::LiterateHaskell)
                && !(self.opts.setext_headers && (1..=2).contains(&level))
            {
                self.messages.push(LogMessage::AtxHeadingInLhs(
                    level,
                    Text::from(raw_contents.render(None).trim_matches(' ')),
                ));
            }
            return Ok(contents + blankline());
        }
        if self.variant == Variant::Markua {
            if (self.opts.setext_headers || has_lb) && (1..=2).contains(&level) {
                let suffix = self.markua_attrs(attr, "", "").unwrap_or_default();
                let mark = if level == 1 { "=" } else { "-" };
                let width = contents.offset();
                return Ok(contents
                    + literal(suffix)
                    + cr()
                    + literal(mark.repeat(width))
                    + blankline());
            }
            let attributes = self.markua_attrs(attr, "", "").map_or_else(empty, literal) + cr();
            let hashes = "#".repeat(crate::run_length(level));
            return Ok(attributes + literal(format!("{hashes} ")) + contents + blankline());
        }
        let gfm_ids = self.has(Extension::GfmAutoIdentifiers);
        let auto = (self.has(Extension::AutoIdentifiers) || gfm_ids).then(|| {
            let base = weavon_core::shared::auto_identifier(inlines, self.ext);
            self.heading_ids.unique(&base)
        });
        let bare = attr.classes.is_empty() && attr.attributes.is_empty();
        let show_id = !attr.id.is_empty() && (!bare || auto.as_deref() != Some(attr.id.as_str()));
        let mut shown = attr.clone();
        if show_id {
            shown.id = format!("{}{}", self.opts.identifier_prefix, attr.id).into();
        } else {
            shown.id.clear();
        }
        let attr_ext = self.has(Extension::HeaderAttributes) || self.has(Extension::Attributes);
        let suffix = if self.has(Extension::MmdHeaderIdentifiers) && !shown.is_empty() {
            format!(" [{}]", attr.id)
        } else if attr_ext && !shown.is_empty() {
            format!(" {}", attr_text(&shown))
        } else {
            String::new()
        };
        if (self.opts.setext_headers || has_lb) && (1..=2).contains(&level) {
            let mark = if level == 1 { "=" } else { "-" };
            let width = contents.offset();
            return Ok(contents
                + literal(suffix)
                + cr()
                + literal(mark.repeat(width))
                + blankline());
        }
        if self.has(Extension::LiterateHaskell) {
            // Literate Haskell does not allow `#` in column 1.
            self.messages.push(LogMessage::AtxHeadingInLhs(
                level,
                Text::from(raw_contents.render(None).trim_matches(' ')),
            ));
            return Ok(contents + blankline());
        }
        let hashes = "#".repeat(crate::run_length(level));
        Ok(literal(format!("{hashes} ")) + contents + literal(suffix) + blankline())
    }

    #[inline(never)]
    fn html_div_open(&self, attr: &Attr, markdown_attr: bool) -> Doc {
        let parts = if markdown_attr {
            let names = Attr::new(attr.id.clone(), attr.classes.clone(), Vec::new());
            let others = Attr::new(Text::default(), Vec::new(), attr.attributes.clone());
            let mut parts = self.html_attr_parts(&names);
            parts.push("markdown=\"1\"".to_owned());
            parts.extend(self.html_attr_parts(&others));
            parts
        } else {
            self.html_attr_parts(attr)
        };
        crate::html::html_open_tag("div", &parts)
    }

    #[inline(never)]
    fn markua_div_wrap(attr: &Attr, inner: Doc) -> Doc {
        if attr.has_class("blurb") {
            prefixed("B> ", inner) + blankline()
        } else if attr.has_class("aside") {
            prefixed("A> ", inner) + blankline()
        } else {
            inner + blankline()
        }
    }

    fn div(&mut self, attr: &Attr, blocks: &[Block], caption: Option<&[Block]>) -> Result<Doc> {
        if self.variant == Variant::Markua {
            let inner = self.div_contents(blocks, caption)?;
            return Ok(Self::markua_div_wrap(attr, inner));
        }
        if self.dialect != crate::Dialect::Standard
            && let Some(callout) = callout_view(attr)
        {
            return self.callout(&callout, blocks);
        }
        // The HTML writer wraps a highlighted code block in this div.
        if attr.classes.first().is_some_and(|c| c == "sourceCode")
            && let [Block::CodeBlock(b)] = blocks
            && b.0.classes.first().is_some_and(|c| c == "sourceCode")
        {
            let (code, text) = &**b;
            return Ok(self.code_block(code, text));
        }
        if self.variant != Variant::Markua
            && self.has(Extension::Alerts)
            && let Some(kind) = attr.classes.first().and_then(|c| alert_kind(c))
            && let [Block::Div(b), rest @ ..] = blocks
            && b.0.id.is_empty()
            && b.0.attributes.is_empty()
            && b.0.classes == ["title"]
        {
            let outer = std::mem::take(&mut self.div_count);
            let inner = literal(format!("[!{kind}]")) + cr() + self.block_list(rest)?;
            self.div_count += outer + 2;
            return Ok(literal("> ") + prefixed("> ", inner) + blankline());
        }
        if self.has(Extension::FencedDivs) {
            let outer = std::mem::take(&mut self.div_count);
            let inner = self.div_contents(blocks, caption);
            let count = self.div_count;
            self.div_count = outer + count + 1;
            let inner = inner?;
            let fence = ":".repeat(3 + count);
            let info = if self.variant == Variant::Markdown
                && attr.id.is_empty()
                && attr.attributes.is_empty()
                && attr.classes.len() == 1
            {
                attr.classes[0].clone()
            } else {
                attr_text(&self.prefixed(attr))
            };
            return Ok(literal(format!("{fence} {info}"))
                + cr()
                + chomp(inner)
                + cr()
                + literal(fence)
                + blankline());
        }
        if !self.has(Extension::NativeDivs)
            && !self.has(Extension::MarkdownInHtmlBlocks)
            && self.has(Extension::MarkdownAttribute)
            && self.has(Extension::RawHtml)
        {
            let inner = self.div_contents(blocks, caption)?;
            return Ok(self.html_div_open(attr, true)
                + blankline()
                + inner
                + blankline()
                + literal("</div>")
                + blankline());
        }
        let html_divs =
            self.variant == Variant::Commonmark || self.has(Extension::MarkdownInHtmlBlocks);
        if self.has(Extension::NativeDivs) || html_divs && self.has(Extension::RawHtml) {
            let inner = self.div_contents(blocks, caption)?;
            return Ok(self.html_div_open(attr, false)
                + blankline()
                + inner
                + blankline()
                + literal("</div>")
                + blankline());
        }
        Ok(self.div_contents(blocks, caption)? + blankline())
    }

    fn div_contents(&mut self, blocks: &[Block], caption: Option<&[Block]>) -> Result<Doc> {
        let body = self.block_list(blocks)?;
        if let Some(caption) = caption {
            let attr = Attr::new("", vec!["caption".into()], Vec::new());
            Ok(body.above_blank(self.div(&attr, caption, None)?))
        } else {
            Ok(body)
        }
    }

    fn figure(
        &mut self,
        figure: &Block,
        attr: &Attr,
        caption: &Caption,
        blocks: &[Block],
    ) -> Result<Doc> {
        let image = match blocks {
            [Block::Plain(inlines)] => match inlines.as_slice() {
                [Inline::Image(b)] => {
                    let (image_attr, alt, target) = &**b;
                    Some((image_attr, alt, target))
                }
                _ => None,
            },
            _ => None,
        };
        if self.plain() {
            if self.has(Extension::ImplicitFigures)
                && let Some((image_attr, _, target)) = image
                && attr.is_empty()
                && image_attr.is_empty()
            {
                let caption_doc =
                    self.image_label(|w| Ok(w.caption_lines(&caption.long, (false, true))?.doc))?;
                let inner = if caption_doc.render(None) == target.url.as_str() {
                    empty()
                } else {
                    caption_doc
                };
                if self.opts.reference_links {
                    self.add_reference(
                        &inner.render(None),
                        false,
                        target,
                        image_attr,
                        Attr::default(),
                    );
                }
                return Ok(literal("[") + inner + literal("]") + blankline());
            }
            if self.has(Extension::RawHtml) {
                return Ok(self.html_blocks(std::slice::from_ref(figure))? + blankline());
            }
            if self.has(Extension::FencedDivs) || self.has(Extension::NativeDivs) {
                let mut attr = attr.clone();
                attr.classes.insert(0, "figure".into());
                let caption = (!caption.long.is_empty()).then_some(caption.long.as_slice());
                return self.div(&attr, blocks, caption);
            }
            if !self.has(Extension::ImplicitFigures) {
                // The content and the caption make one list of blocks: a
                // final plain block of the content is a paragraph only at
                // the top level.
                let content = self.block_list(blocks)?;
                let promote = self.list_level == 0
                    && matches!(blocks.last(), Some(Block::Plain(_)))
                    && !matches!(caption.long.first(), None | Some(Block::RawBlock(..)));
                let gap = if promote { blankline() } else { empty() };
                let out = content + gap + self.block_list(&caption.long)?;
                return Ok(if out.is_empty() {
                    empty()
                } else {
                    out + blankline()
                });
            }
            let out = self.block_list(blocks)?;
            return Ok(if out.is_empty() {
                empty()
            } else {
                out + blankline()
            });
        }
        // Without link attributes the figure identifier and the image
        // attributes have no Markdown form.
        let attrs_fit = |image_attr: &Attr| {
            self.link_attributes() || attr.id.is_empty() && image_attr.is_empty()
        };
        if let Some((image_attr, alt, target)) = image
            && self.has(Extension::ImplicitFigures)
            && image_attr.id.is_empty()
            && attr.classes.is_empty()
            && attr.attributes.is_empty()
            && attrs_fit(image_attr)
        {
            let mut target = target.clone();
            if let Some(title) = target.title.strip_prefix("fig:") {
                target.title = Text::from(title);
            }
            let target = &target;
            let mut new_attr = image_attr.clone();
            new_attr.id = attr.id.clone();
            let alt_text = stringify(alt);
            if !alt.is_empty() && alt_text != self.caption_text(&caption.long)? {
                new_attr
                    .attributes
                    .insert(0, (Text::from("alt"), alt_text.clone()));
            }
            if !new_attr.is_empty() && !self.link_attributes() && self.has(Extension::RawHtml) {
                // The alternative text needs an attribute: Pandoc writes the
                // image alone in HTML. The HTML writer uses only the text of
                // the alternative text, and a copy of a deep tree would
                // overflow the stack.
                let image = Inline::image(
                    image_attr.clone(),
                    alt_inlines(alt_text, alt),
                    target.clone(),
                );
                return Ok(self.html_blocks(&[Block::Plain(vec![image])])? + blankline());
            }
            let caption_doc =
                self.image_label(|w| Ok(w.caption_lines(&caption.long, (false, true))?.doc))?;
            return Ok(self.image_doc(&new_attr, caption_doc, target) + blankline());
        }
        if self.has(Extension::RawHtml) {
            return Ok(self.html_blocks(std::slice::from_ref(figure))? + blankline());
        }
        if self.has(Extension::FencedDivs) || self.has(Extension::NativeDivs) {
            let mut attr = attr.clone();
            attr.classes.insert(0, "figure".into());
            let caption = (!caption.long.is_empty()).then_some(caption.long.as_slice());
            return self.div(&attr, blocks, caption);
        }
        let mut out = self.block_list(blocks)?;
        if !self.has(Extension::ImplicitFigures) && !caption.long.is_empty() {
            out = out.above_blank(self.block_list(&caption.long)?);
        }
        if self.variant == Variant::Markua {
            return Ok(Self::markua_div_wrap(attr, out + blankline()));
        }
        Ok(if out.is_empty() {
            empty()
        } else {
            out + blankline()
        })
    }
}
