use super::*;

impl<'a> Parser<'a> {
    /// Reads the inline content of an element whose open tag is the current token.
    pub(super) fn inlines_in(&mut self, tag: &str) -> Parse<Inlines> {
        self.nested(|parser| {
            parser.pos += 1;
            let mut content = Inlines::new();
            while !parser.ends(tag) {
                parser.inline(&mut content)?;
            }
            Ok(content)
        })
    }

    pub(super) fn inline(&mut self, out: &mut Inlines) -> Parse<()> {
        self.step()?;
        let Some(kind) = self.peek() else {
            return Err(Stop::Fail);
        };
        self.furthest_failure = self.furthest_failure.max(self.pos);
        match kind {
            BorrowedTokenKind::Text(text) => {
                self.pos += 1;
                self.text(text, out);
                Ok(())
            }
            BorrowedTokenKind::Comment(_) => {
                self.raw_inline(out);
                Ok(())
            }
            BorrowedTokenKind::Close(name) => {
                if !self.raw_inline_allowed(name) {
                    return Err(Stop::Fail);
                }
                self.raw_inline(out);
                Ok(())
            }
            BorrowedTokenKind::Open(name, attr_range) => {
                let attributes = self.attrs(*attr_range);
                let flag = if self.in_plain {
                    FAILED_IN_PLAIN
                } else {
                    FAILED_IN_PARA
                };
                let (start, before) = (self.pos, out.0.len());
                self.try_rule(flag, |parser| parser.inline_element(name, attributes, out))?;
                if self.spans.is_some()
                    && out.0.len() == before + 1
                    && let Some(inline) = out.0.last()
                    && !matches!(inline, Inline::Str(_) | Inline::Space | Inline::SoftBreak)
                {
                    let kind = weavon_core::NodeKind::of_inline(inline);
                    self.record_span(Some(kind), start);
                }
                Ok(())
            }
        }
    }

    pub(super) fn text(&self, text: &str, out: &mut Inlines) {
        quoted_text_inlines(text, self.mode, self.extensions, self.quote_context, out);
    }

    fn raw_inline_allowed(&self, name: &str) -> bool {
        if self.in_plain {
            !is_block_name(name) && !is_either_name(name)
        } else {
            // An XML declaration is a processing instruction here.
            !is_block_name(name) || name == "?xml"
        }
    }

    /// Consumes one tag or comment as unknown markup inside inline content.
    pub(super) fn raw_inline(&mut self, out: &mut Inlines) {
        if let Some(raw) = self.skip_raw(self.pos + 1) {
            out.push(Inline::raw_inline(Format::new("html"), raw));
        }
    }

    pub(super) fn is_math_script(&self) -> bool {
        match self.peek() {
            Some(BorrowedTokenKind::Open(name, attr_range)) if name == "script" => {
                attribute(self.attrs(*attr_range), "type")
                    .is_some_and(|kind| kind.starts_with("math/tex"))
            }
            _ => false,
        }
    }

    fn inline_element(
        &mut self,
        name: &'a str,
        attributes: &'a [BorrowedAttr<'a>],
        out: &mut Inlines,
    ) -> Parse<()> {
        match name {
            "br" => {
                self.pos += 1;
                self.skip_close("br");
                out.push(Inline::LineBreak);
                Ok(())
            }
            "em" | "i" => self.wrapped(name, out, Inline::Emph),
            "strong" | "b" => self.wrapped(name, out, Inline::Strong),
            "u" | "ins" => self.wrapped(name, out, Inline::Underline),
            "s" | "strike" | "del" => self.wrapped(name, out, Inline::Strikeout),
            "sub" => self.wrapped(name, out, Inline::Subscript),
            "sup" => self.wrapped(name, out, Inline::Superscript),
            "small" => {
                let attr = Attr::new("", vec![weavon_ast::Text::new(name)], Vec::new());
                self.wrapped(name, out, |content| Inline::span(attr, content))
            }
            "mark" | "kbd" | "dfn" | "abbr" => {
                let mut attr = to_attr(&clean_attributes(attributes));
                attr.classes.insert(0, weavon_ast::Text::new(name));
                let content = self.inlines_or_stop(name)?;
                out.push(Inline::span(attr, content.into_exact()));
                Ok(())
            }
            "bdo" => {
                let direction = attribute(&clean_attributes(attributes), "dir").map(Text::new);
                let content = self.inlines_in(name)?;
                match direction {
                    Some(direction) => {
                        let pair = (Text::new("dir"), direction);
                        let attr = Attr::new("", Vec::new(), vec![pair]);
                        out.push(Inline::span(attr, content.into_exact()));
                    }
                    None => out.append(content),
                }
                Ok(())
            }
            "q" => self.quoted(attributes, out),
            "a" => self.link(attributes, out),
            "img" => self.image(attributes, out),
            "code" | "tt" | "samp" | "var" => self.code(name, attributes, out),
            "span" if self.has(Extension::NativeSpans) => self.span(attributes, out),
            "span" if !self.has(Extension::RawHtml) => {
                let content = self.inlines_in("span")?;
                out.append(content);
                Ok(())
            }
            "svg" if self.has(Extension::RawHtml) => Err(Stop::Fail),
            "svg" => self.svg(attributes, out),
            "script" => self.script_math(attributes, out),
            "input"
                if attribute(attributes, "type")
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("checkbox")) =>
            {
                self.checkbox(attributes, out)
            }
            "style" if self.next_close("style").is_none() => Err(Stop::Fail),
            "math" if self.next_close("math").is_none() => Err(Stop::Fail),
            "style" | "math" => {
                let end = if name == "math" {
                    self.element_end("math")
                } else {
                    self.raw_element_end("style")
                };
                if name == "math"
                    && let Some(math) = self
                        .math(attributes, end)
                        .or_else(|| self.long_division_fallback(attributes, end))
                {
                    self.pos = end;
                    out.push(math);
                    return Ok(());
                }
                if let Some(raw) = self.skip_raw(end) {
                    out.push(Inline::raw_inline(Format::new("html"), raw));
                }
                Ok(())
            }
            _ if self.raw_inline_allowed(name) => {
                self.raw_inline(out);
                Ok(())
            }
            _ => Err(Stop::Fail),
        }
    }

    /// Uses the TeX annotation when present. Otherwise converts the MathML.
    fn math(&self, attributes: &[BorrowedAttr<'_>], end: usize) -> Option<Inline> {
        let tex = self.tex_annotation(end).or_else(|| {
            let first = self.toks.get(self.pos)?.start_byte();
            let last = self.toks.get(end.checked_sub(1)?)?.end_byte();
            let source = self.input.get(first..last)?;
            mathml_str_to_tex(source, &self.xml_limits, true).map(|s| Text::new(&s))
        })?;
        let kind = if attribute(attributes, "display") == Some("block") {
            MathType::DisplayMath
        } else {
            MathType::InlineMath
        };
        Some(Inline::Math(kind, tex))
    }

    /// Keeps the text of unsupported MathML stacks and long division.
    fn long_division_fallback(
        &self,
        attributes: &[BorrowedAttr<'_>],
        end: usize,
    ) -> Option<Inline> {
        let tokens = self.toks.get(self.pos + 1..end)?;
        if !tokens.iter().any(|token| {
            matches!(&token.kind, BorrowedTokenKind::Open(name, _) if matches!(name.as_ref(), "mlongdiv" | "mstack"))
        }) {
            return None;
        }
        let mut content = Inlines::new();
        for token in tokens {
            if let BorrowedTokenKind::Text(text) = &token.kind {
                self.text(text, &mut content);
            }
        }
        let owned_attrs = attributes
            .iter()
            .map(|(k, v)| (Text::new(k.as_ref()), Text::new(v.as_ref())))
            .collect();
        Some(Inline::span(
            Attr::new("", vec![Text::new("math")], owned_attrs),
            content.into_exact(),
        ))
    }

    /// The TeX of the first `annotation` with the encoding
    /// `application/x-tex` in the `math` element from the current token to
    /// `end`.
    fn tex_annotation(&self, end: usize) -> Option<Text> {
        let tokens = self.toks.get(self.pos + 1..end)?;
        let start = tokens.iter().position(|token| {
            matches!(&token.kind, BorrowedTokenKind::Open(name, annotation)
                if name == "annotation"
                    && attribute(self.attrs(*annotation), "encoding") == Some("application/x-tex"))
        })?;
        let mut tex = Text::default();
        for token in tokens.get(start + 1..).unwrap_or_default() {
            match &token.kind {
                BorrowedTokenKind::Close(name) if name == "annotation" => break,
                BorrowedTokenKind::Text(text) => tex.push_str(text),
                _ => {}
            }
        }
        Some(tex)
    }

    /// Reads the inline content of an element that Pandoc does not read a
    /// second way: when the content does not fit, the conversion stops.
    fn inlines_or_stop(&mut self, tag: &str) -> Parse<Inlines> {
        self.furthest_failure = self.pos;
        match self.inlines_in(tag) {
            Err(Stop::Fail) => Err(Stop::Fatal(self.furthest_failure)),
            result => result,
        }
    }

    fn wrapped(
        &mut self,
        tag: &str,
        out: &mut Inlines,
        wrap: impl FnOnce(Vec<Inline>) -> Inline,
    ) -> Parse<()> {
        let content = self.inlines_in(tag)?;
        content.push_wrapped(out, wrap);
        Ok(())
    }

    fn quoted(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        let kind = if self.quote_context == Some(QuoteType::DoubleQuote) {
            QuoteType::SingleQuote
        } else {
            QuoteType::DoubleQuote
        };
        let was = self.quote_context.replace(kind);
        let content = self.inlines_or_stop("q");
        self.quote_context = was;
        let content = content?;
        if self.ended_at_eof {
            return Err(Stop::Fatal(self.toks.len()));
        }
        let clean = clean_attributes(attributes);
        content.push_wrapped(out, |content| {
            let content = match attribute(&clean, "cite") {
                Some(_) => vec![Inline::span(to_attr(&clean), content)],
                None => content,
            };
            Inline::Quoted(kind, content)
        });
        Ok(())
    }

    fn url(&self, url: &str) -> Text {
        let resolved = self
            .base
            .as_ref()
            .and_then(|base| resolve_against(&base.parts(), url));
        escape_uri(resolved.as_deref().unwrap_or(url))
    }

    fn link(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        let clean = clean_attributes(attributes);
        let start = self.pos;
        let is_note_reference = attribute(&clean, "role") == Some("doc-noteref")
            || (self.has(Extension::EpubHtmlExts)
                && (attribute(&clean, "epub:type") == Some("noteref")
                    || attribute(&clean, "type") == Some("noteref")));
        let note_id = attribute(&clean, "href").and_then(|href| href.strip_prefix('#'));
        if let (true, Some(id)) = (is_note_reference, note_id) {
            self.pos = self.element_end("a");
            use std::fmt::Write as _;
            let mut reference = Text::default();
            let _ = write!(reference, "{id}\u{0}{start}");
            self.note_refs += 1;
            out.push(Inline::raw_inline(Format::new(NOTE_REF_FORMAT), reference));
            return Ok(());
        }
        if attribute(&clean, "role") == Some("doc-backlink") {
            self.pos = self.element_end("a");
            return Ok(());
        }
        let content = self.inlines_in("a")?;
        if self.ended_at_eof {
            return Err(Stop::Fail);
        }
        let mut attr = to_attr_excluding(&clean, &["name", "title", "href"]);
        if attr.id.is_empty() {
            attr.id = weavon_ast::Text::new(attribute(&clean, "name").unwrap_or_default());
        }
        let Some(href) = attribute(&clean, "href") else {
            content.push_wrapped(out, |content| Inline::span(attr, content));
            return Ok(());
        };
        let target = Target::new(
            self.url(href),
            attribute(&clean, "title").unwrap_or_default(),
        );
        content.push_wrapped(out, |content| Inline::link(attr, content, target));
        Ok(())
    }

    fn image(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        let clean = clean_attributes(attributes);
        let Some(source) = attribute(&clean, "src") else {
            return Err(Stop::Fail);
        };
        self.pos += 1;
        self.skip_close("img");
        let mut alt = Inlines::new();
        let alt_text = attribute(&clean, "alt").unwrap_or_default();
        text_inlines(alt_text, TextMode::Attribute, Extensions::empty(), &mut alt);
        let target = Target::new(
            self.url(source),
            attribute(&clean, "title").unwrap_or_default(),
        );
        let attr = to_attr_excluding(&clean, &["src", "alt", "title"]);
        out.push(Inline::image(attr, alt.into_exact(), target));
        Ok(())
    }

    fn code(
        &mut self,
        name: &str,
        attributes: &[BorrowedAttr<'_>],
        out: &mut Inlines,
    ) -> Parse<()> {
        let mut attr = to_attr(&clean_attributes(attributes));
        match name {
            "samp" => attr.classes.insert(0, "sample".into()),
            "var" => attr.classes.insert(0, "variable".into()),
            _ => {}
        }
        self.code_depth += 1;
        let content = self.inlines_in(name);
        self.code_depth -= 1;
        let mut content = content?;
        if self.ended_at_eof {
            return Err(Stop::Fail);
        }
        if content.is_empty() {
            return Ok(());
        }
        if self.code_depth > 0 {
            // The outermost code element converts this content in the same
            // walk as its own. A conversion here would make that walk visit
            // this content again, and nested code elements quadratic.
            out.push(Inline::cite(
                Vec::new(),
                vec![Inline::span(attr, content.into_exact())],
            ));
        } else if content.0.len() == 1 && matches!(content.0.first(), Some(Inline::Str(_))) {
            #[cfg(test)]
            CODIFY_VISITS.with(|visits| visits.set(visits.get() + 1));
            if let Some(Inline::Str(text)) = content.0.pop()
                && !text.is_empty()
            {
                out.push(Inline::code(attr, text));
            }
        } else {
            codify_into(&attr, content.0.drain(..), out);
        }
        Ok(())
    }

    fn span(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        let clean = clean_attributes(attributes);
        let attr = to_attr(&clean);
        let content = self.inlines_in("span")?;
        let small_caps = attr.classes.iter().any(|class| class == "smallcaps")
            || attribute(&clean, "style")
                .and_then(|style| style_property(style, "font-variant"))
                .is_some_and(|value| value.eq_ignore_ascii_case("small-caps"));
        out.push(if small_caps {
            Inline::SmallCaps(content.into_exact())
        } else {
            Inline::span(attr, content.into_exact())
        });
        Ok(())
    }

    /// An inline `svg` element is an image with the element as a data URI,
    /// rendered as `tagsoup` does. It uses a single tag for certain empty
    /// elements and escapes text outside `style` and `script`. The image
    /// has the identifier and the classes of the SVG element.
    fn svg(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        let full = to_attr(&clean_attributes(attributes));
        let attr = Attr::new(full.id, full.classes, Vec::new());
        let end = self.element_end("svg");
        let mut raw = String::new();
        let mut index = self.pos;
        while let Some(token) = self.toks.get(index).filter(|_| index < end) {
            let next = self.toks.get(index + 1).filter(|_| index + 1 < end);
            let previous = index.checked_sub(1).and_then(|at| self.toks.get(at));
            match (&token.kind, next) {
                (BorrowedTokenKind::Open(name, attr_range), Some(close))
                    if matches!(&close.kind, BorrowedTokenKind::Close(close) if close == name)
                        && matches!(
                            name.as_ref(),
                            "br" | "col" | "hr" | "img" | "link" | "meta" | "path" | "rect" | "use"
                        ) =>
                {
                    render_open_borrowed(name, self.attrs(*attr_range), &mut raw);
                    raw.pop();
                    raw.push_str(" />");
                    index += 2;
                    continue;
                }
                (BorrowedTokenKind::Text(text), _)
                    if !previous.is_some_and(|token| {
                        matches!(&token.kind, BorrowedTokenKind::Open(name, _) if name == "style" || name == "script")
                    }) =>
                {
                    escape_into(text, &mut raw);
                }
                _ => self.render(index, &mut raw),
            }
            index += 1;
        }
        let closed = matches!(
            self.toks.get(end.wrapping_sub(1)).map(|token| &token.kind),
            Some(BorrowedTokenKind::Close(name)) if name == "svg"
        );
        if !closed {
            raw.push_str("</svg>");
        }
        self.pos = end;
        let mut url = Text::new("data:image/svg+xml;base64,");
        base64_into(raw.as_bytes(), &mut url);
        out.push(Inline::image(attr, Vec::new(), Target::new(url, "")));
        Ok(())
    }

    /// A `script` element with the type `math/tex` is TeX math.
    fn script_math(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        if !self.is_math_script() {
            return Err(Stop::Fail);
        }
        let display =
            attribute(attributes, "type").is_some_and(|kind| kind.contains("mode=display"));
        let end = self.raw_element_end("script");
        let text = match self.toks.get(self.pos + 1).map(|token| &token.kind) {
            Some(BorrowedTokenKind::Text(text)) if end > self.pos + 1 => Text::new(text.trim()),
            _ => Text::default(),
        };
        self.pos = end;
        let kind = if display {
            MathType::DisplayMath
        } else {
            MathType::InlineMath
        };
        out.push(Inline::Math(kind, text));
        Ok(())
    }

    /// A check box inside a list item is a ballot box character and a space.
    fn checkbox(&mut self, attributes: &[BorrowedAttr<'_>], out: &mut Inlines) -> Parse<()> {
        if !self.in_list_item {
            return Err(Stop::Fail);
        }
        self.pos += 1;
        self.skip_close("input");
        let checked = attribute(attributes, "checked").is_some();
        let mark = if checked { "\u{2612}" } else { "\u{2610}" };
        out.push(Inline::Str(weavon_ast::Text::new(mark)));
        out.push(Inline::Space);
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    /// The inlines that `codify` visited on this thread.
    pub(crate) static CODIFY_VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Makes the content of a `code` element code: each run of words and spaces
/// is one `Code`, and an element with formatting keeps its place around it.
/// A `Cite` without citations holds a nested code element (see `code`); the
/// reader makes no other `Cite`.
fn codify(attr: &Attr, inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Inlines::new();
    codify_into(attr, inlines.into_iter(), &mut out);
    out.into_exact()
}

fn codify_into(attr: &Attr, inlines: impl ExactSizeIterator<Item = Inline>, out: &mut Inlines) {
    #[cfg(test)]
    CODIFY_VISITS.with(|visits| visits.set(visits.get() + inlines.len() as u64));
    let mut run = Text::default();
    let flush = |run: &mut Text, out: &mut Inlines| {
        if !run.is_empty() {
            out.push(Inline::code(attr.clone(), std::mem::take(run)));
        }
    };
    for inline in inlines {
        let inner = match inline {
            Inline::Str(text) => {
                run.push_str(&text);
                continue;
            }
            Inline::Space | Inline::SoftBreak => {
                run.push(' ');
                continue;
            }
            Inline::Quoted(..) => {
                run.push_str(&stringify(std::slice::from_ref(&inline)));
                continue;
            }
            Inline::Emph(content) => Inline::Emph(codify(attr, content)),
            Inline::Strong(content) => Inline::Strong(codify(attr, content)),
            Inline::Underline(content) => Inline::Underline(codify(attr, content)),
            Inline::Strikeout(content) => Inline::Strikeout(codify(attr, content)),
            Inline::Superscript(content) => Inline::Superscript(codify(attr, content)),
            Inline::Subscript(content) => Inline::Subscript(codify(attr, content)),
            Inline::SmallCaps(content) => Inline::SmallCaps(codify(attr, content)),
            Inline::Span(b) => {
                let (span, content) = *b;
                Inline::span(span, codify(attr, content))
            }
            Inline::Link(b) => {
                let (link, content, target) = *b;
                Inline::link(link, codify(attr, content), target)
            }
            Inline::Cite(b) if b.0.is_empty() => {
                let (_citations, mut nested) = *b;
                if let Some(Inline::Span(b)) = nested.pop() {
                    let (inner, content) = *b;
                    flush(&mut run, out);
                    codify_into(&inner, content.into_iter(), out);
                }
                continue;
            }
            other => other,
        };
        flush(&mut run, out);
        out.push(inner);
    }
    flush(&mut run, out);
}

/// Writes the standard base64 form of `bytes`.
fn base64_into(bytes: &[u8], out: &mut Text) {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let symbol =
        |index: u32| char::from(ALPHABET.get(index as usize & 63).copied().unwrap_or(b'='));
    for chunk in bytes.chunks(3) {
        let byte = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let group = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        out.push(symbol(group >> 18));
        out.push(symbol(group >> 12));
        out.push(if chunk.len() > 1 {
            symbol(group >> 6)
        } else {
            '='
        });
        out.push(if chunk.len() > 2 { symbol(group) } else { '=' });
    }
}

#[test]
fn writes_base64() {
    let mut out = Text::default();
    base64_into(b"<svg></svg>", &mut out);
    assert_eq!(out, "PHN2Zz48L3N2Zz4=");
    out.clear();
    base64_into(b"ab", &mut out);
    assert_eq!(out, "YWI=");
}
