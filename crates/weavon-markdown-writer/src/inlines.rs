//! Inline elements.

use weavon_ast::{Attr, Citation, CitationMode, Format, Inline, MathType, QuoteType, Target, Text};
use weavon_core::{Extension, LogMessage, Result, WrapOption};
use weavon_layout::{Doc, blankline, cr, empty, literal, space};

use crate::escape::is_interrupting_marker;
use weavon_core::shared::{is_haskell_alphanum, stringify};

use crate::{LinkRef, Variant, W};

enum SpanStyle {
    Underline,
    SmallCaps,
}

enum SpanForm {
    Span(&'static str),
    Delimited(&'static str, &'static str),
    Upper,
}

fn bare_citation_key(key: &str) -> bool {
    let is_key_char = |c| c == '_' || is_haskell_alphanum(c);
    let mut chars = key.trim_end_matches(is_haskell_space).chars().peekable();
    if !chars.next().is_some_and(|c| c == '*' || is_key_char(c)) {
        return false;
    }
    while let Some(c) = chars.next() {
        if is_key_char(c) {
            continue;
        }
        if !":.#$%&-+?<>~/".contains(c) {
            return false;
        }
        if matches!(c, ':' | '/') {
            while chars.next_if_eq(&'/').is_some() {}
        }
        if !chars.next().is_some_and(is_key_char) {
            return false;
        }
    }
    true
}

/// Returns `true` when the inlines after a shortcut reference `[text]` would
/// change its meaning: a link, a citation or a bracket text next to it, or a
/// parenthesis or a colon right after it.
fn continues_reference(rest: &[Inline]) -> bool {
    fn opens_bracket(inline: &Inline) -> bool {
        match inline {
            Inline::Link(..) | Inline::Cite(..) => true,
            Inline::Str(text) => text.starts_with('['),
            Inline::RawInline(b) => {
                let (_, text) = &**b;
                text.starts_with('[')
            }
            _ => false,
        }
    }
    match rest {
        [
            Inline::Space | Inline::SoftBreak | Inline::LineBreak,
            next,
            ..,
        ] => opens_bracket(next),
        [Inline::Str(text), ..] => text.starts_with(['[', '(', ':']),
        [Inline::RawInline(b), ..] => b.1.starts_with(['[', '(', ':']),
        [next, ..] => opens_bracket(next),
        [] => false,
    }
}

/// Returns the parts of the brace form of attributes: `#id`, `.class`, `key="value"`.
fn attr_parts(attr: &Attr) -> Vec<String> {
    let mut parts = Vec::new();
    if !attr.id.is_empty() {
        parts.push(format!("#{}", attr.id));
    }
    for class in attr.classes.iter().filter(|class| !class.is_empty()) {
        parts.push(format!(".{class}"));
    }
    for (key, value) in &attr.attributes {
        parts.push(format!(
            "{key}=\"{}\"",
            value.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    parts
}

/// Returns the attributes in the brace form `{#id .class key="value"}`.
pub(crate) fn attr_text(attr: &Attr) -> Text {
    format!("{{{}}}", attr_parts(attr).join(" ")).into()
}

/// The brace form of attributes, with a line break permitted between parts.
pub(crate) fn attr_doc(attr: &Attr) -> Doc {
    let mut out = literal("{");
    for (index, part) in attr_parts(attr).into_iter().enumerate() {
        if index > 0 {
            out += space();
        }
        out += literal(part);
    }
    out + literal("}")
}

/// Returns the length of the longest run of `c` in `text`.
pub(crate) fn longest_run(text: &str, c: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in text.chars() {
        if ch == c {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

fn superscript_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '+' => '⁺',
        '\u{2212}' => '⁻',
        '-' => '⁻',
        '=' => '⁼',
        '(' => '⁽',
        ')' => '⁾',
        _ => return None,
    })
}

fn subscript_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀',
        '1' => '₁',
        '2' => '₂',
        '3' => '₃',
        '4' => '₄',
        '5' => '₅',
        '6' => '₆',
        '7' => '₇',
        '8' => '₈',
        '9' => '₉',
        '+' => '₊',
        '-' => '₋',
        '\u{2212}' => '₋',
        '=' => '₌',
        '(' => '₍',
        ')' => '₎',
        _ => return None,
    })
}

/// A text whose line breaks are breaks of the layout.
fn lines(text: &str) -> Doc {
    let mut out = empty();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out += cr();
        }
        out += literal(line);
    }
    out
}

/// Returns `true` when the element ends a line or a word for the purpose of
/// line-start escapes.
fn is_separator(inline: Option<&Inline>) -> bool {
    matches!(
        inline,
        None | Some(Inline::Space | Inline::SoftBreak | Inline::LineBreak)
    )
}

impl W<'_> {
    /// Renders a list of inlines that starts at the start of a line.
    pub(crate) fn inlines(&mut self, inlines: &[Inline]) -> Result<Doc> {
        self.inline_list(inlines, true)
    }

    /// Renders a list of inlines. `line_start` is `true` when the first
    /// element is at the start of a line.
    pub(crate) fn inline_list(&mut self, inlines: &[Inline], line_start: bool) -> Result<Doc> {
        self.inline_list_with_breaks(inlines, line_start, line_start)
    }

    /// Renders a list of inlines where `line_start` applies to the first
    /// element and `breaks_start_line` applies after any `LineBreak`.
    pub(crate) fn inline_list_with_breaks(
        &mut self,
        inlines: &[Inline],
        line_start: bool,
        breaks_start_line: bool,
    ) -> Result<Doc> {
        self.enter()?;
        let result = self.inline_list_inner(inlines, line_start, breaks_start_line);
        self.leave();
        let out = result?;
        let in_list = self.list_level > 0;
        Ok(weavon_layout::freeze_space_before(out, |word| {
            is_interrupting_marker(word, in_list)
        }))
    }

    fn inline_list_inner(
        &mut self,
        inlines: &[Inline],
        line_start: bool,
        breaks_start_line: bool,
    ) -> Result<Doc> {
        let mut out = empty();
        let mut at_start = line_start;
        // The index of the next inline to render; a CriticMarkup form can
        // use more than one inline.
        let mut skip = 0;
        for (index, inline) in inlines.iter().enumerate() {
            if index < skip {
                continue;
            }
            let inline = match inline {
                Inline::LineBreak | Inline::SoftBreak if self.breaks_as_spaces => &Inline::Space,
                _ => inline,
            };
            let next = inlines.get(index + 1);
            if let Some((old, new)) = self.critic_substitution(inline, next) {
                skip = index + 2;
                at_start = false;
                out += self.critic_pair(old, new)?;
                continue;
            }
            if let Some((range, note, end)) = self.critic_comment(inlines, index) {
                skip = end + 1;
                at_start = false;
                out += self.critic_note(range, note)?;
                // The end mark can hold other marks, such as the end of
                // another comment or a bookmark anchor. They stay.
                if let Some(Inline::Span(mark)) = inlines.get(end)
                    && !mark.1.is_empty()
                {
                    out += self.inline_list(&mark.1, false)?;
                }
                continue;
            }
            let doc = match inline {
                Inline::Str(text) => self.render_str(text, at_start, next),
                Inline::SoftBreak
                    if self.opts.wrap_text == WrapOption::WrapPreserve
                        && (!self.in_heading || self.heading_has_breaks)
                        && !(!self.plain() && self.has(Extension::HardLineBreaks)) =>
                {
                    cr()
                }
                Inline::Space | Inline::SoftBreak if self.in_script => literal("\\ "),
                Inline::Space | Inline::SoftBreak => space(),
                Inline::LineBreak => self.line_break(),
                other => self.inline(other, &inlines[index + 1..])?,
            };
            // Pandoc separates math from a following digit or empty text
            // with an HTML comment in each form of the math, also when it
            // converts the math.
            let digit_after = matches!(inline, Inline::Math(..))
                && matches!(next, Some(Inline::Str(s))
                    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()));
            let doc = if !digit_after || self.variant == Variant::Markua {
                doc
            } else {
                self.append_math_separator(doc)
            };
            at_start = matches!(inline, Inline::LineBreak) && breaks_start_line && !self.in_heading;
            out += doc;
        }
        Ok(out)
    }

    #[inline(never)]
    fn render_str(&self, text: &str, at_start: bool, next: Option<&Inline>) -> Doc {
        let upper;
        let text = if self.upper {
            upper = text.to_uppercase();
            &upper
        } else {
            text
        };
        let escaped = self.escape_text(text);
        let mut escaped = if at_start {
            self.escape_line_start(text, escaped, is_separator(next))
        } else {
            escaped
        };
        if text.ends_with('!')
            && matches!(next, Some(Inline::Link(..) | Inline::Span(..)))
            && escaped.ends_with('!')
        {
            let prefix = &escaped[..escaped.len() - 1];
            escaped = format!("{prefix}\\!").into();
        }
        literal(escaped)
    }

    #[inline(never)]
    fn append_math_separator(&mut self, doc: Doc) -> Doc {
        if self.has(Extension::RawAttribute) {
            doc + literal("`<!-- -->`{=html}")
        } else if self.has(Extension::RawHtml) {
            doc + literal(self.separator_comment())
        } else {
            self.messages
                .push(LogMessage::InlineNotRendered(weavon_native::show_inline(
                    &Inline::raw_inline(Format::new("html"), "<!-- -->".into()),
                    self.max_depth,
                )));
            doc
        }
    }

    pub(crate) fn line_break(&self) -> Doc {
        if self.in_heading && self.variant == Variant::Commonmark && !self.plain() {
            return if self.has(Extension::HardLineBreaks) {
                cr()
            } else {
                literal("\\") + cr()
            };
        }
        if self.in_heading {
            return if self.in_script {
                literal("\\ ")
            } else {
                space()
            };
        }
        if self.plain() || self.variant == Variant::Markua || self.has(Extension::HardLineBreaks) {
            return cr();
        }
        if self.variant == Variant::Commonmark || self.has(Extension::EscapedLineBreaks) {
            literal("\\") + cr()
        } else {
            literal("  ") + cr()
        }
    }

    fn inline(&mut self, inline: &Inline, rest: &[Inline]) -> Result<Doc> {
        let plain = self.plain();
        if self.in_toc {
            // An entry of the table of contents has no notes and no links.
            match inline {
                Inline::Note(_) => return Ok(empty()),
                Inline::Link(b) => {
                    let (_, content, _) = &**b;
                    return self.inline_list(content, false);
                }
                _ => {}
            }
        }
        Ok(match inline {
            Inline::Str(_) | Inline::Space | Inline::SoftBreak | Inline::LineBreak => empty(),
            Inline::Emph(content) if matches!(content.as_slice(), [Inline::Emph(_)]) => {
                // Pandoc writes directly nested emphasis as no emphasis.
                match content.as_slice() {
                    [Inline::Emph(inner)] => self.inline_list(inner, false)?,
                    _ => empty(),
                }
            }
            Inline::Emph(content) => {
                let mark = match (plain, self.has(Extension::Gutenberg) && !self.in_math) {
                    (false, _) => "*",
                    (true, true) => "_",
                    (true, false) => "",
                };
                self.delimited(content, mark, mark)?
            }
            Inline::Strong(content) if plain && self.has(Extension::Gutenberg) => {
                let outer = std::mem::replace(&mut self.upper, true);
                let inner = self.delimited(content, "", "");
                self.upper = outer;
                inner?
            }
            Inline::Strong(content) => {
                let mark = if plain { "" } else { "**" };
                self.delimited(content, mark, mark)?
            }
            Inline::Strikeout(content) => {
                if self.variant == Variant::Markua || self.has(Extension::Strikeout) {
                    self.delimited(content, "~~", "~~")?
                } else if self.has(Extension::RawHtml) {
                    self.delimited(content, "<s>", "</s>")?
                } else {
                    self.delimited(content, "", "")?
                }
            }
            Inline::Superscript(content) => self.script(content, true)?,
            Inline::Subscript(content) => self.script(content, false)?,
            Inline::SmallCaps(content) => self.styled_span(SpanStyle::SmallCaps, content)?,
            Inline::Underline(content) if content.is_empty() => empty(),
            Inline::Underline(content) => self.styled_span(SpanStyle::Underline, content)?,
            Inline::Quoted(kind, content) => {
                let inner = self.inline_list(content, false)?;
                self.wrap_quoted(*kind, inner)
            }
            Inline::Cite(b) => {
                let (citations, fallback) = &**b;
                self.cite(citations, fallback)?
            }
            Inline::Code(b) => {
                let (attr, text) = &**b;
                self.code(attr, text)
            }
            Inline::Math(kind, text) => self.math(*kind, text)?,
            Inline::RawInline(b) => {
                let (format, text) = &**b;
                self.inline_raw(inline, format, text)
            }
            Inline::Link(b) => {
                let (attr, content, target) = &**b;
                let collapsed = !self.shortcut_references() || continues_reference(rest);
                self.link(attr, content, target, collapsed)?
            }
            Inline::Image(b) => {
                let (attr, content, target) = &**b;
                self.image(attr, content, target)?
            }
            Inline::Note(blocks) => self.inline_note(inline, blocks)?,
            Inline::Span(b) => {
                let (attr, content) = &**b;
                self.span(attr, content)?
            }
        })
    }

    #[inline(never)]
    fn wrap_quoted(&self, kind: QuoteType, inner: Doc) -> Doc {
        let ascii = self.has(Extension::Smart) || self.variant == Variant::Markua;
        let (open, close) = match (kind, ascii, self.opts.prefer_ascii) {
            (QuoteType::SingleQuote, true, _) => ("'", "'"),
            (QuoteType::DoubleQuote, true, _) => ("\"", "\""),
            (QuoteType::SingleQuote, false, true) => ("&lsquo;", "&rsquo;"),
            (QuoteType::DoubleQuote, false, true) => ("&ldquo;", "&rdquo;"),
            (QuoteType::SingleQuote, false, false) => ("\u{2018}", "\u{2019}"),
            (QuoteType::DoubleQuote, false, false) => ("\u{201C}", "\u{201D}"),
        };
        literal(open) + inner + literal(close)
    }

    #[inline(never)]
    fn inline_raw(&mut self, inline: &Inline, format: &Format, text: &str) -> Doc {
        let name = format.as_str().to_lowercase();
        self.raw_inline(&name, text).unwrap_or_else(|| {
            self.messages
                .push(LogMessage::InlineNotRendered(weavon_native::show_inline(
                    inline,
                    self.max_depth,
                )));
            empty()
        })
    }

    #[inline(never)]
    fn inline_note(&mut self, inline: &Inline, blocks: &[weavon_ast::Block]) -> Result<Doc> {
        let key = crate::note_key(inline);
        let body = if self.note_keys.contains(&key) {
            crate::NoteBody::Inner(key)
        } else {
            // The copy of a deeper tree could overflow the stack.
            let room = self.max_depth.saturating_sub(self.depth);
            if crate::deeper_than(blocks, room) {
                return Err(crate::depth_error());
            }
            #[cfg(test)]
            {
                self.note_copies += 1;
            }
            crate::NoteBody::Owned(blocks.to_vec())
        };
        self.note_count += 1;
        let number = self.note_count;
        self.notes.push(crate::PendingNote {
            body,
            state: crate::NoteState {
                number,
                depth: self.depth,
                upper: self.upper,
                breaks_as_spaces: (self.in_heading && !self.heading_has_breaks)
                    || self.breaks_as_spaces,
            },
        });
        Ok(
            if self.has(Extension::Footnotes) || self.variant == Variant::Markua {
                literal(format!("[^{}{number}]", self.opts.identifier_prefix))
            } else {
                literal(format!("[{}{number}]", self.opts.identifier_prefix))
            },
        )
    }

    /// Renders content between delimiters. Outer breakable spaces and line
    /// breaks go outside non-HTML delimiters, and empty content gives nothing.
    fn delimited(&mut self, content: &[Inline], open: &str, close: &str) -> Result<Doc> {
        if content.is_empty() {
            return Ok(empty());
        }
        let inner = self.inline_list(content, false)?;
        if open.starts_with('<') {
            return Ok(literal(open) + inner + literal(close));
        }
        let (lead, mid, trail) = weavon_layout::split_edges(inner);
        Ok(lead + (literal(open) + mid + literal(close)) + trail)
    }

    /// Returns the attributes with the identifier prefix of the options
    /// before the identifier.
    pub(crate) fn prefixed<'x>(&self, attr: &'x Attr) -> std::borrow::Cow<'x, Attr> {
        if self.opts.identifier_prefix.is_empty() || attr.id.is_empty() {
            return std::borrow::Cow::Borrowed(attr);
        }
        let mut out = attr.clone();
        out.id = format!("{}{}", self.opts.identifier_prefix, attr.id).into();
        std::borrow::Cow::Owned(out)
    }

    /// Returns `true` when links and images take attributes in braces.
    pub(crate) fn link_attributes(&self) -> bool {
        self.has(Extension::LinkAttributes) || self.has(Extension::Attributes)
    }

    fn script(&mut self, content: &[Inline], superscript: bool) -> Result<Doc> {
        let extension = if superscript {
            Extension::Superscript
        } else {
            Extension::Subscript
        };
        if content.is_empty() {
            return Ok(empty());
        }
        let markua = self.variant == Variant::Markua;
        let native = self.has(extension) || self.has(Extension::RawHtml);
        let outer = self.in_script;
        self.in_script = self.variant == Variant::Markdown;
        let result = if markua {
            // Markua always has the delimiters, with the spacing of emphasis.
            let mark = if superscript { "^" } else { "~" };
            self.delimited(content, mark, mark)
        } else if native {
            if self.has(extension) {
                let mark = if superscript { "^" } else { "~" };
                self.delimited(content, mark, mark)
            } else {
                let tag = if superscript { "sup" } else { "sub" };
                self.inline_list(content, false)
                    .map(|inner| literal(format!("<{tag}>")) + inner + literal(format!("</{tag}>")))
            }
        } else {
            self.unicode_script_doc(content, superscript)
        };
        self.in_script = outer;
        result
    }

    /// A superscript or subscript in Unicode characters, or in the form
    /// `^(text)` or `_(text)` when a character has no such form.
    fn unicode_script_doc(&mut self, content: &[Inline], superscript: bool) -> Result<Doc> {
        let map = if superscript {
            superscript_char
        } else {
            subscript_char
        };
        if !self.opts.prefer_ascii
            && let Some(converted) = self.unicode_script(content, map, self.depth)
        {
            return self.inline_list(&converted, false);
        }
        let text = self.inline_list(content, false)?.render(None);
        // Pandoc maps the text of other inlines with the superscript
        // characters, also in a subscript.
        let mapped = {
            let mut out = Text::default();
            let mut ok = true;
            for c in text.chars() {
                if is_haskell_space(c) {
                    out.push(c);
                } else if let Some(m) = superscript_char(c) {
                    out.push(m);
                } else {
                    ok = false;
                    break;
                }
            }
            ok.then_some(out)
        };
        let mark = if superscript { "^(" } else { "_(" };
        Ok(match mapped {
            Some(mapped) => lines(&mapped),
            None => lines(&format!("{mark}{text})")),
        })
    }

    /// The inlines of a superscript or subscript with the Unicode form of
    /// each character, or `None` when an inline or a character has no such
    /// form. A span keeps its attributes.
    fn unicode_script(
        &self,
        content: &[Inline],
        map: fn(char) -> Option<char>,
        depth: usize,
    ) -> Option<Vec<Inline>> {
        if depth > self.max_depth {
            return None;
        }
        let mut out = Vec::with_capacity(content.len());
        for inline in content {
            match inline {
                Inline::Str(text) => {
                    let mut s = Text::default();
                    for c in text.chars() {
                        if is_haskell_space(c) {
                            s.push(c);
                        } else {
                            s.push(map(c)?);
                        }
                    }
                    out.push(Inline::Str(s));
                }
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(inline.clone()),
                Inline::Span(b) => {
                    let (attr, inner) = &**b;
                    out.push(Inline::span(
                        attr.clone(),
                        self.unicode_script(inner, map, depth + 1)?,
                    ));
                }
                _ => return None,
            }
        }
        Some(out)
    }

    /// Renders lines of inlines joined with hard line breaks.
    pub(crate) fn inline_lines(&mut self, parts: &[&[Inline]]) -> Result<Doc> {
        let mut out = empty();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                out += self.line_break();
            }
            out += self.inline_list(part, true)?;
        }
        Ok(out)
    }

    pub(crate) fn code(&self, attr: &Attr, text: &str) -> Doc {
        if self.plain() {
            return literal(text);
        }
        let ticks = "`".repeat(longest_run(text, '`') + 1);
        let pad = if text.contains('`') { " " } else { "" };
        let out = literal(format!("{ticks}{pad}{text}{pad}{ticks}"));
        if self.variant == Variant::Markua {
            return out + self.markua_attrs(attr, "", "").map_or_else(empty, literal);
        }
        if !attr.is_empty()
            && (self.has(Extension::InlineCodeAttributes) || self.has(Extension::Attributes))
        {
            return out + attr_doc(&self.prefixed(attr));
        }
        out
    }

    fn math(&mut self, kind: MathType, text: &str) -> Result<Doc> {
        let display = kind == MathType::DisplayMath;
        if self.variant == Variant::Markua {
            return Ok(if display {
                let text = text.strip_suffix('\n').unwrap_or(text);
                blankline()
                    + literal("{format: latex}")
                    + cr()
                    + literal("```")
                    + cr()
                    + literal(text)
                    + cr()
                    + literal("```")
                    + blankline()
            } else {
                literal(format!("`{text}`$"))
            });
        }
        let text = if display { text } else { text.trim() };
        let syntax = [
            Extension::TexMathGfm,
            Extension::TexMathDollars,
            Extension::TexMathSingleBackslash,
            Extension::TexMathDoubleBackslash,
        ]
        .into_iter()
        .find(|extension| self.has(*extension));
        Ok(match (syntax, display) {
            (None, _) => return self.math_fallback(kind, text),
            (Some(Extension::TexMathGfm), true) => {
                let text = text.trim_matches('\n');
                cr() + literal("``` math") + cr() + literal(text) + cr() + literal("```") + cr()
            }
            (Some(Extension::TexMathGfm), false) => literal(format!("$`{text}`$")),
            (Some(Extension::TexMathDollars), true) => literal(format!("$${text}$$")),
            (Some(Extension::TexMathDollars), false) => literal(format!("${text}$")),
            (Some(Extension::TexMathSingleBackslash), true) => literal(format!("\\[{text}\\]")),
            (Some(Extension::TexMathSingleBackslash), false) => literal(format!("\\({text}\\)")),
            (Some(_), true) => literal(format!("\\\\[{text}\\\\]")),
            (Some(_), false) => literal(format!("\\\\({text}\\\\)")),
        })
    }

    /// Writes math when the format has no math syntax: the conversion of
    /// `weavon-math` as inlines, or the TeX in dollars with a warning.
    fn math_fallback(&mut self, kind: MathType, tex: &str) -> Result<Doc> {
        let display = kind == MathType::DisplayMath;
        let remaining = self.max_depth.saturating_sub(self.depth);
        let inlines = match weavon_math::to_inlines(kind, tex, remaining) {
            Ok(inlines) => inlines,
            Err(error) => {
                self.messages.push(LogMessage::CouldNotConvertTexMath(
                    Text::from(tex),
                    error.detail(tex).into(),
                ));
                let delimiter = if display { "$$" } else { "$" };
                vec![Inline::Str(format!("{delimiter}{tex}{delimiter}").into())]
            }
        };
        let outer_math = std::mem::replace(&mut self.in_math, !display);
        let outer_upper = std::mem::replace(&mut self.upper, false);
        let body = self.inline_list(&inlines, false);
        self.in_math = outer_math;
        self.upper = outer_upper;
        let body = body?;
        Ok(if display { cr() + body + cr() } else { body })
    }

    pub(crate) fn raw_inline(&self, format: &str, text: &str) -> Option<Doc> {
        if self.plain() && format == "plain" {
            return Some(literal(text));
        }
        let own = match self.variant {
            Variant::Commonmark => {
                matches!(format, "markdown" | "commonmark" | "gfm" | "commonmark_x")
            }
            Variant::Markdown => format.starts_with("markdown"),
            _ => false,
        };
        if own {
            return Some(literal(text));
        }
        if self.has(Extension::RawAttribute) {
            let ticks = "`".repeat(longest_run(text, '`') + 1);
            return Some(literal(format!("{ticks}{text}{ticks}{{={format}}}")));
        }
        let html = matches!(format, "html" | "html4" | "html5");
        let tex = matches!(format, "latex" | "tex");
        if html && self.has(Extension::RawHtml) && self.has(Extension::XMdxSafe) {
            return Some(literal(crate::mdx::sanitize_html(text)));
        }
        (html && self.has(Extension::RawHtml) || tex && self.has(Extension::RawTex))
            .then(|| literal(text))
    }

    fn cite(&mut self, citations: &[Citation], fallback: &[Inline]) -> Result<Doc> {
        if !self.has(Extension::Citations) || citations.is_empty() {
            return self.inline_list(fallback, false);
        }
        let first_in_text = citations
            .first()
            .is_some_and(|c| c.mode == CitationMode::AuthorInText);
        let mut parts = Vec::new();
        let mut in_text_suffix = empty();
        for (index, citation) in citations.iter().enumerate() {
            let in_text = index == 0 && first_in_text;
            let mut part = empty();
            if !citation.prefix.is_empty() && !in_text {
                part += self.inline_list(&citation.prefix, false)? + space();
            }
            let dash = if citation.mode == CitationMode::SuppressAuthor {
                "-"
            } else {
                ""
            };
            part += if bare_citation_key(&citation.id) {
                literal(format!("{dash}@{}", citation.id))
            } else {
                literal(format!("{dash}@{{{}}}", citation.id))
            };
            let suffix = citation.suffix.as_slice();
            if in_text {
                // The suffix of an author-in-text citation opens the bracket
                // group of the other citations.
                in_text_suffix = self.inline_list(suffix, false)?;
            } else if !suffix.is_empty() {
                let separated = match suffix.first() {
                    Some(Inline::Space | Inline::SoftBreak) => true,
                    Some(Inline::Str(s)) => s.starts_with([',', ';', ':', '.']),
                    _ => false,
                };
                if !separated {
                    part += space();
                }
                part += self.inline_list(suffix, false)?;
            }
            parts.push(part);
        }
        let join = |parts: Vec<Doc>| {
            let mut out = empty();
            for (index, part) in parts.into_iter().enumerate() {
                if index > 0 {
                    out += literal("; ");
                }
                out += part;
            }
            out
        };
        if !first_in_text {
            return Ok(literal("[") + join(parts) + literal("]"));
        }
        let mut rest = parts.into_iter();
        let key = rest.next().unwrap_or_else(empty);
        let rest = join(rest.collect());
        let group = match (in_text_suffix.is_empty(), rest.is_empty()) {
            (true, true) => return Ok(key),
            (false, false) => in_text_suffix + literal(";") + space() + rest,
            (false, true) => in_text_suffix,
            (true, false) => rest,
        };
        Ok(key + space() + literal("[") + group + literal("]"))
    }

    /// Writes a link. `collapsed` asks for the `[text][]` form of a
    /// reference whose label is its text.
    fn link(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        target: &Target,
        collapsed: bool,
    ) -> Result<Doc> {
        if !self.plain()
            && (self.has(Extension::WikilinksTitleAfterPipe)
                || self.has(Extension::WikilinksTitleBeforePipe))
            && attr.classes.iter().any(|c| c == "wikilink")
        {
            return self.wikilink(attr, content, target);
        }
        if let Some(doc) = self.try_autolink(attr, content, target)? {
            return Ok(doc);
        }
        let images = self.images;
        let links = self.links;
        let outer_no_shortcut = self.no_shortcut;
        if collapsed {
            self.no_shortcut = true;
        }
        let inner = self.inline_list(content, false);
        self.no_shortcut = outer_no_shortcut;
        let inner = inner?;
        let has_nested = self.images != images || self.links != links;
        if !self.plain()
            && self.variant != Variant::Markua
            && !attr.is_empty()
            && !self.link_attributes()
            && self.has(Extension::RawHtml)
            && !self.opts.reference_links
        {
            return self.html_link(attr, content, target);
        }
        Ok(self.link_with_inner(attr, inner, has_nested, target, collapsed))
    }

    #[inline(never)]
    fn wikilink(&mut self, attr: &Attr, content: &[Inline], target: &Target) -> Result<Doc> {
        let after_pipe = self.has(Extension::WikilinksTitleAfterPipe);
        let text = if self.upper {
            Text::from(stringify(content).to_uppercase())
        } else {
            stringify(content)
        };
        let url = &target.url;
        if self.opts.reference_links {
            // The definition takes the Markdown form of the text.
            let label = self.inline_list(content, false)?.render(None);
            let ref_attr = if self.link_attributes() {
                self.prefixed(attr).into_owned()
            } else {
                Attr::default()
            };
            self.add_reference(&label, false, target, attr, ref_attr);
        }
        Ok(literal(if text == *url {
            format!("[[{url}]]")
        } else if after_pipe {
            format!("[[{url}|{text}]]")
        } else {
            format!("[[{text}|{url}]]")
        }))
    }

    #[inline(never)]
    fn try_autolink(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        target: &Target,
    ) -> Result<Option<Doc>> {
        // MDX has no autolinks: `<` starts a component.
        if let [Inline::Str(text)] = content
            && !self.has(Extension::XMdxSafe)
            && let Some(label) = crate::uri::autolink_label(&target.url)
            && attr.id.is_empty()
            && attr.attributes.is_empty()
            && attr.classes.iter().all(|c| c == "uri" || c == "email")
        {
            // The text is compared after the case conversion of its position.
            let upper;
            let shown = if self.upper {
                upper = text.to_uppercase();
                &upper
            } else {
                text
            };
            if label == shown || label == crate::uri::escape_uri(shown) {
                return Ok(Some(match self.variant {
                    Variant::Plain => literal(label),
                    // Markua has no autolink form. The link has no reference.
                    Variant::Markua => {
                        let inner = self.inline_list(content, false)?;
                        self.markua_link(attr, inner, target)
                    }
                    Variant::Markdown | Variant::Commonmark => literal(format!("<{label}>")),
                }));
            }
        }
        Ok(None)
    }

    #[inline(never)]
    fn html_link(&mut self, attr: &Attr, content: &[Inline], target: &Target) -> Result<Doc> {
        let link = Inline::link(attr.clone(), content.to_vec(), target.clone());
        self.html_blocks(&[weavon_ast::Block::Plain(vec![link])])
    }

    pub(crate) fn markua_attrs(&self, attr: &Attr, alt: &str, title: &str) -> Option<Text> {
        let attr = self.prefixed(attr);
        let mut parts = Vec::new();
        if !attr.id.is_empty() {
            parts.push(format!("id: {}", attr.id));
        }
        for class in &attr.classes {
            parts.push(format!("class: {class}"));
        }
        if !alt.is_empty() {
            parts.push(format!("alt: \"{alt}\""));
        }
        if !title.is_empty() {
            parts.push(format!("title: \"{title}\""));
        }
        for (key, value) in &attr.attributes {
            if matches!(key.as_str(), "alt" | "title" | "caption") {
                parts.push(format!("{key}: \"{value}\""));
            } else {
                parts.push(format!("{key}: {value}"));
            }
        }
        (!parts.is_empty()).then(|| format!("{{{}}}", parts.join(", ")).into())
    }

    fn markua_link(&self, attr: &Attr, inner: Doc, target: &Target) -> Doc {
        let attrs = self
            .markua_attrs(attr, "", &target.title)
            .unwrap_or_default();
        literal("[") + inner + literal(format!("]({}){attrs}", target.url))
    }

    /// Writes a link with rendered content: in `plain` the content alone,
    /// else an HTML link, a reference or an inline link. `has_image` is
    /// `true` when the content holds an image, which gives a reference a
    /// numbered label.
    pub(crate) fn link_with_inner(
        &mut self,
        attr: &Attr,
        inner: Doc,
        has_image: bool,
        target: &Target,
        collapsed: bool,
    ) -> Doc {
        if self.plain() {
            if self.opts.reference_links {
                let ref_attr = if !attr.is_empty() && self.link_attributes() {
                    self.prefixed(attr).into_owned()
                } else {
                    Attr::default()
                };
                self.add_reference(&inner.render(None), has_image, target, attr, ref_attr);
            }
            return inner;
        }
        if self.variant == Variant::Markua {
            // Markua writes the inline form also with reference links, but
            // the references still list the link.
            if self.opts.reference_links {
                self.add_reference(
                    &inner.render(None),
                    has_image,
                    target,
                    attr,
                    Attr::default(),
                );
            }
            return self.markua_link(attr, inner, target);
        }
        let original = attr;
        let shown = self.prefixed(attr);
        let attr = &*shown;
        self.links += 1;
        let has_attrs = !attr.is_empty() && self.link_attributes();
        if self.opts.reference_links {
            let label_text = inner.render(None);
            let ref_attr = if has_attrs {
                attr.clone()
            } else {
                Attr::default()
            };
            let label = self.add_reference(&label_text, has_image, target, original, ref_attr);
            return if reference_key(&label) != reference_key(&label_text) {
                literal("[") + inner + literal(format!("][{label}]"))
            } else if collapsed {
                literal("[") + inner + literal("][]")
            } else {
                literal("[") + inner + literal("]")
            };
        }
        let attrs = if has_attrs { attr_doc(attr) } else { empty() };
        literal("[") + inner + literal("](") + destination(target) + literal(")") + attrs
    }

    /// Stores a link reference and returns its label. `attr` gives the
    /// attributes of the element, and `ref_attr` the prefixed attributes that
    /// the definition shows.
    pub(crate) fn add_reference(
        &mut self,
        text: &str,
        numbered: bool,
        target: &Target,
        attr: &Attr,
        ref_attr: Attr,
    ) -> Text {
        let attr_key = if attr.is_empty() {
            Text::default()
        } else {
            attr_text(attr)
        };
        let key = (target.url.clone(), target.title.clone(), attr_key);
        let key_hash = self.hash_value((key.0.as_str(), key.1.as_str(), key.2.as_str()));
        if let Some(idx) = self
            .pending_target_index
            .find(key_hash, |i| self.pending_targets[i].0 == key)
        {
            return self.pending_targets[idx].1.clone();
        }
        let normalized = reference_key(text);
        // A label with a bracket would not read back as a label.
        let text_label = !numbered && valid_label(text);
        let target_hash = self.hash_value((
            normalized.as_str(),
            key.0.as_str(),
            key.1.as_str(),
            key.2.as_str(),
        ));
        let find_target = |w: &Self| {
            w.ref_target_index
                .find(target_hash, |i| {
                    let (l, k, _) = &w.ref_targets[i];
                    l == normalized && k == &key
                })
                .map(|i| w.ref_targets[i].2)
        };
        let (norm_hash, known) = if text_label {
            let norm_hash = self.hash_value(normalized.as_str());
            let known = self
                .ref_label_index
                .find(norm_hash, |i| self.ref_labels[i] == normalized)
                .map(|_| find_target(self));
            (norm_hash, known)
        } else {
            (0, find_target(self).map(Some))
        };
        let label: Text = match known {
            Some(Some(0)) => Text::new(text),
            Some(Some(number)) => format!("{text}{number}").into(),
            Some(None) => {
                let number = self.next_free_number();
                self.ref_targets.push((normalized, key.clone(), number));
                self.ref_target_index.push(target_hash);
                number.to_string().into()
            }
            None if text_label => {
                self.ref_labels.push(normalized.clone());
                self.ref_label_index.push(norm_hash);
                if !text.starts_with('0')
                    && text.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(num) = text.parse::<u64>()
                {
                    self.used_ref_numbers.insert(num);
                }
                self.ref_targets.push((normalized, key.clone(), 0));
                self.ref_target_index.push(target_hash);
                Text::new(text)
            }
            // Numbered labels stay out of `ref_labels`, but `ref_targets`
            // remembers the assigned number so a later block reuses `textN`.
            None => {
                let number = self.next_free_number();
                self.ref_targets.push((normalized, key.clone(), number));
                self.ref_target_index.push(target_hash);
                number.to_string().into()
            }
        };
        self.refs.push(LinkRef {
            label: label.clone(),
            target: target.clone(),
            attr: ref_attr,
        });
        if let Some(idx) = self
            .pending_target_index
            .find(key_hash, |i| self.pending_targets[i].0 == key)
        {
            self.pending_targets[idx].1 = label.clone();
        } else {
            self.pending_targets.push((key, label.clone()));
            self.pending_target_index.push(key_hash);
        }
        label
    }

    /// The next number that no exact-integer text label has, for a numbered label.
    fn next_free_number(&mut self) -> u64 {
        while self.used_ref_numbers.contains(&self.next_ref_number) {
            self.next_ref_number += 1;
        }
        let number = self.next_ref_number;
        self.next_ref_number += 1;
        number
    }

    /// Renders an image in Markdown syntax with rendered alternative text.
    pub(crate) fn image_doc(
        &mut self,
        attr: &Attr,
        inner: Doc,
        has_nested: bool,
        target: &Target,
    ) -> Doc {
        let original = attr;
        let shown = self.prefixed(attr);
        let attr = &*shown;
        let has_attrs = !attr.is_empty() && self.link_attributes();
        if self.plain() {
            if self.opts.reference_links {
                let ref_attr = if has_attrs {
                    attr.clone()
                } else {
                    Attr::default()
                };
                self.add_reference(&inner.render(None), has_nested, target, original, ref_attr);
            }
            return literal("[") + inner + literal("]");
        }
        if self.opts.reference_links {
            let label_text = inner.render(None);
            let ref_attr = if has_attrs {
                attr.clone()
            } else {
                Attr::default()
            };
            let label = self.add_reference(&label_text, has_nested, target, original, ref_attr);
            return if reference_key(&label) != reference_key(&label_text) {
                literal("![") + inner + literal(format!("][{label}]"))
            } else if self.shortcut_references() {
                literal("![") + inner + literal("]")
            } else {
                literal("![") + inner + literal("][]")
            };
        }
        let attrs = if has_attrs { attr_doc(attr) } else { empty() };
        literal("![") + inner + literal("](") + destination(target) + literal(")") + attrs
    }

    fn image(&mut self, attr: &Attr, content: &[Inline], target: &Target) -> Result<Doc> {
        let same_as_url = match content {
            [Inline::Str(text)] => {
                if self.upper {
                    text.to_uppercase() == target.url
                } else {
                    *text == target.url
                }
            }
            _ => false,
        };
        if self.variant == Variant::Markua {
            return self.markua_image(attr, content, target, same_as_url);
        }
        if !attr.is_empty() && !self.link_attributes() && self.has(Extension::RawHtml) {
            return self.html_image(attr, content, target);
        }
        self.images += 1;
        let images = self.images;
        let links = self.links;
        let inner = if same_as_url {
            empty()
        } else {
            self.image_label(|w| w.inline_list(content, false))?
        };
        let has_nested = self.images != images || self.links != links;
        if self.is_wikilink_image(attr) {
            return Ok(self.render_wikilink_image(attr, content, &inner, target, same_as_url));
        }
        Ok(self.image_doc(attr, inner, has_nested, target))
    }

    #[inline(never)]
    fn html_image(&mut self, attr: &Attr, content: &[Inline], target: &Target) -> Result<Doc> {
        // The HTML writer uses only the text of the description.
        let alt_text = if self.upper {
            Text::from(stringify(content).to_uppercase())
        } else {
            stringify(content)
        };
        let alt = alt_inlines(alt_text, content);
        let image = Inline::image(attr.clone(), alt, target.clone());
        self.html_blocks(&[weavon_ast::Block::Plain(vec![image])])
    }

    #[inline(never)]
    fn render_wikilink_image(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        inner: &Doc,
        target: &Target,
        same_as_url: bool,
    ) -> Doc {
        let text = if same_as_url {
            Text::default()
        } else if self.upper {
            Text::from(stringify(content).to_uppercase())
        } else {
            stringify(content)
        };
        self.wikilink_image(attr, inner, &text, target)
    }

    #[inline(never)]
    fn markua_image(
        &mut self,
        attr: &Attr,
        content: &[Inline],
        target: &Target,
        same_as_url: bool,
    ) -> Result<Doc> {
        self.images += 1;
        let before = self.note_count;
        let before_messages = self.messages.len();
        self.image_label_depth += 1;
        let alt_doc = match self.inline_list(content, false) {
            Ok(first) => {
                if self.opts.reference_links {
                    let ref_label = if same_as_url {
                        String::new()
                    } else {
                        first.render(None)
                    };
                    self.add_reference(&ref_label, false, target, attr, Attr::default());
                }
                let added_math_warn = self.messages[before_messages..]
                    .iter()
                    .any(|m| matches!(m, LogMessage::CouldNotConvertTexMath(..)));
                if (self.note_count != before || added_math_warn)
                    && self.image_label_depth <= 3
                    && self.image_label_repeats < 64
                {
                    self.image_label_repeats += 1;
                    let messages = self.messages.len();
                    let repeated = self.inline_list(content, false);
                    let repeated_messages = self.messages.split_off(messages);
                    self.messages
                        .extend(repeated_messages.into_iter().filter(|message| {
                            !matches!(
                                message,
                                LogMessage::BlockNotRendered(_) | LogMessage::InlineNotRendered(_)
                            )
                        }));
                    repeated
                } else {
                    Ok(first)
                }
            }
            Err(error) => Err(error),
        };
        self.image_label_depth -= 1;
        let alt_doc = alt_doc?;
        let alt = alt_doc.render(Some(crate::run_length(self.opts.columns)));
        let attributes = self
            .markua_attrs(attr, &alt, &target.title)
            .map_or_else(empty, |attrs| literal(attrs) + cr());
        Ok(cr() + attributes + literal(format!("![]({})", target.url)) + cr())
    }

    pub(crate) fn is_wikilink_image(&self, attr: &Attr) -> bool {
        !self.plain()
            && (self.has(Extension::WikilinksTitleAfterPipe)
                || self.has(Extension::WikilinksTitleBeforePipe))
            && attr.classes.iter().any(|c| c == "wikilink")
    }

    /// Renders a wikilink image (`![[url|text]]` or `![[text|url]]`).
    pub(crate) fn wikilink_image(
        &mut self,
        attr: &Attr,
        inner: &Doc,
        text: &str,
        target: &Target,
    ) -> Doc {
        let after_pipe = self.has(Extension::WikilinksTitleAfterPipe);
        let url = &target.url;
        if self.opts.reference_links {
            let ref_attr = if self.link_attributes() {
                self.prefixed(attr).into_owned()
            } else {
                Attr::default()
            };
            self.add_reference(&inner.render(None), false, target, attr, ref_attr);
        }
        literal(if text == *url {
            format!("![[{url}]]")
        } else if after_pipe {
            format!("![[{url}|{text}]]")
        } else {
            format!("![[{text}|{url}]]")
        })
    }

    pub(crate) fn image_label(
        &mut self,
        mut render: impl FnMut(&mut Self) -> Result<Doc>,
    ) -> Result<Doc> {
        // Each repeat can double the number of notes in a nested image label.
        const MAX_REPEAT_DEPTH: usize = 3;
        const MAX_LABEL_REPEATS: usize = 64;
        let before = self.note_count;
        let before_messages = self.messages.len();
        self.image_label_depth += 1;
        let result = (|| {
            let label = render(self)?;
            let added_math_warn = self.messages[before_messages..]
                .iter()
                .any(|m| matches!(m, LogMessage::CouldNotConvertTexMath(..)));
            if (self.note_count != before || added_math_warn)
                && self.image_label_depth <= MAX_REPEAT_DEPTH
                && self.image_label_repeats < MAX_LABEL_REPEATS
            {
                self.image_label_repeats += 1;
                // Keep the markers from the first render (except Markua, which
                // uses the second render's markers). The second render reserves
                // note numbers for the repeated definitions and repeats math warnings.
                let messages = self.messages.len();
                let repeated = render(self);
                let repeated_messages = self.messages.split_off(messages);
                self.messages
                    .extend(repeated_messages.into_iter().filter(|message| {
                        !matches!(
                            message,
                            LogMessage::BlockNotRendered(_) | LogMessage::InlineNotRendered(_)
                        )
                    }));
                let second = repeated?;
                if self.variant == Variant::Markua {
                    return Ok(second);
                }
            }
            Ok(label)
        })();
        self.image_label_depth -= 1;
        result
    }

    fn styled_span(&mut self, style: SpanStyle, content: &[Inline]) -> Result<Doc> {
        let native = self.has(Extension::NativeSpans);
        let raw = self.has(Extension::RawHtml);
        let bracketed = self.has(Extension::BracketedSpans);
        let form = match style {
            SpanStyle::Underline if self.plain() => SpanForm::Delimited("", ""),
            SpanStyle::Underline if bracketed => SpanForm::Delimited("[", "]{.underline}"),
            SpanStyle::Underline if native => SpanForm::Span("underline"),
            SpanStyle::Underline if raw => SpanForm::Delimited("<u>", "</u>"),
            SpanStyle::Underline => SpanForm::Delimited("*", "*"),
            SpanStyle::SmallCaps if !self.plain() && (native || raw) => SpanForm::Span("smallcaps"),
            SpanStyle::SmallCaps => SpanForm::Upper,
        };
        match form {
            SpanForm::Span(class) => {
                let attr = Attr::new("", vec![class.into()], Vec::new());
                self.span(&attr, content)
            }
            SpanForm::Delimited(open, close) => {
                if matches!(style, SpanStyle::Underline) && open == "*" {
                    return self.underline_emph_fallback(content);
                }
                self.delimited(content, open, close)
            }
            SpanForm::Upper => {
                let outer = std::mem::replace(&mut self.upper, true);
                let inner = self.inline_list(content, false);
                self.upper = outer;
                inner
            }
        }
    }

    #[inline(never)]
    fn underline_emph_fallback(&mut self, content: &[Inline]) -> Result<Doc> {
        if let [Inline::Emph(inner)] = content {
            return self.inline_list(inner, false);
        }
        let before_notes = self.note_count;
        let before_messages = self.messages.len();
        let first = self.delimited(content, "*", "*")?;
        let added_math_warn = self.messages[before_messages..]
            .iter()
            .any(|m| matches!(m, LogMessage::CouldNotConvertTexMath(..)));
        if (self.note_count != before_notes || added_math_warn)
            && self.image_label_depth < 3
            && self.image_label_repeats < 64
        {
            self.image_label_depth += 1;
            self.image_label_repeats += 1;
            let messages = self.messages.len();
            let second = self.delimited(content, "*", "*");
            let repeated_messages = self.messages.split_off(messages);
            self.messages
                .extend(repeated_messages.into_iter().filter(|message| {
                    !matches!(
                        message,
                        LogMessage::BlockNotRendered(_) | LogMessage::InlineNotRendered(_)
                    )
                }));
            self.image_label_depth -= 1;
            return second;
        }
        Ok(first)
    }

    /// Returns the old and the new text of a substitution: a deletion span
    /// directly before an insertion span, with `x_criticmarkup`.
    fn critic_substitution<'i>(
        &self,
        inline: &'i Inline,
        next: Option<&'i Inline>,
    ) -> Option<(&'i [Inline], &'i [Inline])> {
        if !self.has(Extension::XCriticmarkup) || self.plain() {
            return None;
        }
        Some((
            critic_content(Some(inline), "deletion")?,
            critic_content(next, "insertion")?,
        ))
    }

    /// Returns the range, the text and the index of the end mark of a
    /// comment that CriticMarkup can show, with `x_criticmarkup`: a
    /// `comment-start` span at `index` with the comment text, and the
    /// `comment-end` span of the same comment later in the same list. The
    /// DOCX reader gives these spans for a Word comment. No other comment
    /// mark can be in the range, because CriticMarkup comments do not
    /// overlap. Such a comment keeps its span form.
    fn critic_comment<'i>(
        &self,
        inlines: &'i [Inline],
        index: usize,
    ) -> Option<(&'i [Inline], &'i [Inline], usize)> {
        if !self.has(Extension::XCriticmarkup) || self.plain() {
            return None;
        }
        let Some(Inline::Span(start)) = inlines.get(index) else {
            return None;
        };
        if !start.0.has_class("comment-start") {
            return None;
        }
        let key = comment_key(&start.0)?;
        let rest = inlines.get(index + 1..)?;
        let offset = rest.iter().position(|inline| {
            matches!(inline, Inline::Span(b)
                if b.0.has_class("comment-end") && comment_key(&b.0) == Some(key))
        })?;
        let range = &rest[..offset];
        if has_comment_mark(range) || has_comment_mark(&start.1) {
            return None;
        }
        Some((range, &start.1, index + 1 + offset))
    }

    /// Renders a comment as CriticMarkup: `{==range==}{>>note<<}`, or
    /// `{>>note<<}` when the range is empty. A highlight that covers the
    /// whole range is the `{==…==}` form itself. A highlight of a part of
    /// the range stays a highlight in the range.
    fn critic_note(&mut self, range: &[Inline], note: &[Inline]) -> Result<Doc> {
        let note = literal("{>>") + self.inline_list(note, false)? + literal("<<}");
        if range.is_empty() {
            return Ok(note);
        }
        let range = match range {
            [Inline::Span(b)]
                if b.0.id.is_empty()
                    && b.0.attributes.is_empty()
                    && b.0.classes.as_slice() == ["mark"] =>
            {
                b.1.as_slice()
            }
            range => range,
        };
        let prev_highlight = self.in_critic_highlight;
        self.in_critic_highlight = true;
        let rendered = self.inline_list(range, false);
        self.in_critic_highlight = prev_highlight;
        let range = rendered?;
        Ok(literal("{==") + range + literal("==}") + note)
    }

    /// Renders a CriticMarkup substitution: `{~~old~>new~~}`.
    fn critic_pair(&mut self, old: &[Inline], new: &[Inline]) -> Result<Doc> {
        let old = self.inline_list(old, false)?;
        let new = self.inline_list(new, false)?;
        Ok(literal("{~~") + old + literal("~>") + new + literal("~~}"))
    }

    #[inline(never)]
    fn wrap_markua_span(&self, attr: &Attr, inner: Doc) -> Doc {
        let attrs = self.markua_attrs(attr, "", "").map_or_else(empty, literal);
        literal("`") + inner + literal("`") + attrs
    }

    #[inline(never)]
    fn html_span_open(&self, attr: &Attr) -> Doc {
        crate::html::html_open_tag("span", &self.html_attr_parts(attr))
    }

    #[inline(never)]
    fn wrap_span(&self, attr: &Attr, inner: Doc) -> Doc {
        let before = match attr.classes.first().map(Text::as_str) {
            Some("csl-block" | "csl-left-margin" | "csl-indent") if attr.classes.len() == 1 => cr(),
            _ => empty(),
        };
        if self.plain() {
            return before + inner;
        }
        if self.variant == Variant::Markua {
            return before + self.wrap_markua_span(attr, inner);
        }
        if self.has(Extension::BracketedSpans) {
            return before + literal("[") + inner + literal("]") + attr_doc(&self.prefixed(attr));
        }
        if self.has(Extension::NativeSpans) || self.has(Extension::RawHtml) {
            return before + self.html_span_open(attr) + inner + literal("</span>");
        }
        before + inner
    }

    pub(crate) fn span(&mut self, attr: &Attr, content: &[Inline]) -> Result<Doc> {
        if !self.plain()
            && self.has(Extension::XCriticmarkup)
            && let Some(kind) = critic_kind(attr)
            && !(kind == "mark" && self.in_critic_highlight)
        {
            let (open, close) = critic_marks(kind);
            let inner = self.inline_list(content, false)?;
            return Ok(literal(open) + inner + literal(close));
        }
        if attr.id.is_empty()
            && attr.classes.as_slice() == ["emoji"]
            && matches!(content, [Inline::Str(_)])
        {
            if self.has(Extension::Emoji)
                && let Some(name) = attr.get("data-emoji")
            {
                return Ok(literal(format!(":{name}:")));
            }
            return self.inline_list(content, false);
        }
        if self.has(Extension::Mark)
            && attr.id.is_empty()
            && attr.attributes.is_empty()
            && attr.classes.as_slice() == ["mark"]
        {
            let inner = self.inline_list(content, false)?;
            return Ok(literal("==") + inner + literal("=="));
        }
        if attr.is_empty() {
            return self.inline_list(content, false);
        }
        let inner = self.inline_list(content, false)?;
        Ok(self.wrap_span(attr, inner))
    }
}

/// Returns the first class of a span that is a CriticMarkup kind:
/// `insertion`, `deletion`, `mark` or `comment`.
fn critic_kind(attr: &Attr) -> Option<&'static str> {
    attr.classes.iter().find_map(|class| {
        ["insertion", "deletion", "mark", "comment"]
            .into_iter()
            .find(|kind| class == kind)
    })
}

/// Returns the CriticMarkup delimiters of a kind from [`critic_kind`].
fn critic_marks(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "insertion" => ("{++", "++}"),
        "deletion" => ("{--", "--}"),
        "mark" => ("{==", "==}"),
        _ => ("{>>", "<<}"),
    }
}

/// Returns the key that pairs the start and the end mark of a comment:
/// the `comment-id` attribute, or the `id` attribute, or the identifier.
fn comment_key(attr: &Attr) -> Option<&str> {
    attr.get("comment-id")
        .or_else(|| attr.get("id"))
        .or_else(|| (!attr.id.is_empty()).then_some(attr.id.as_str()))
}

/// Returns `true` when the inlines contain a comment mark at any depth.
fn has_comment_mark(inlines: &[Inline]) -> bool {
    struct Finder(bool);
    impl weavon_ast::walk::Visitor for Finder {
        fn inline(&mut self, inline: &Inline) {
            if let Inline::Span(b) = inline
                && (b.0.has_class("comment-start") || b.0.has_class("comment-end"))
            {
                self.0 = true;
            }
        }
    }
    let mut finder = Finder(false);
    for inline in inlines {
        weavon_ast::walk::Walkable::query(inline, &mut finder);
    }
    finder.0
}

/// Returns the content of a span of the CriticMarkup kind `kind`.
fn critic_content<'i>(inline: Option<&'i Inline>, kind: &str) -> Option<&'i [Inline]> {
    match inline {
        Some(Inline::Span(b)) if critic_kind(&b.0) == Some(kind) => Some(&b.1),
        _ => None,
    }
}

/// Returns `true` when a text can be the label of a reference: it is not
/// empty and has no brackets, or it is one pair of brackets around a text
/// without brackets, as `[@key]`.
/// The form in which two reference labels are equal: lower case, with each
/// run of white space as one space, as Pandoc compares them (oracle: `A B`,
/// `A  B`, `A\tB` and `a\u{a0}b` are one label; `Straße` and `STRASSE`
/// are two).
pub(crate) fn reference_key(label: &str) -> Text {
    label
        .split(is_haskell_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .into()
}

/// The white space of Haskell's `isSpace`.
pub(crate) fn is_haskell_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'..='\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}'
            | '\u{205f}' | '\u{3000}'
    )
}

fn valid_label(text: &str) -> bool {
    let inner = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .filter(|inner| !inner.is_empty())
        .unwrap_or(text);
    !text.trim_matches(is_haskell_space).is_empty() && !inner.contains(['[', ']'])
}

/// The alternative text of an image for the HTML writer: one `Str` with the
/// text of `content`, or nothing for empty content. The HTML writer uses only
/// the text, so the result is the same as for `content`.
pub(crate) fn alt_inlines(text: Text, content: &[Inline]) -> Vec<Inline> {
    if content.is_empty() {
        Vec::new()
    } else {
        vec![Inline::Str(text)]
    }
}

/// The link destination with the title.
fn destination(target: &Target) -> Doc {
    let url = crate::url_text(&target.url);
    if target.title.is_empty() {
        literal(url)
    } else {
        literal(url) + literal(format!(" \"{}\"", target.title))
    }
}

#[cfg(test)]
mod tests {
    use weavon_ast::{Attr, Block, Inline};
    use weavon_core::{WriterOptions, default_extensions};

    use crate::{Variant, W};

    /// Nested emphasis, `n` levels of `Emph` and `Strong` in turn, with a
    /// space at each end of the innermost text.
    fn nested(n: usize) -> Vec<Inline> {
        let mut inner = vec![Inline::Space, Inline::Str("x".into()), Inline::Space];
        for level in 0..n {
            inner = vec![if level % 2 == 0 {
                Inline::Emph(inner)
            } else {
                Inline::Strong(inner)
            }];
        }
        inner
    }

    #[test]
    fn deeply_nested_delimited_inlines_render_linearly() {
        std::thread::Builder::new()
            .stack_size(1 << 28)
            .spawn(|| {
                for n in [1000, 4000] {
                    let list = nested(n);
                    let options = options("markdown");
                    let mut w = W::new(&options, Variant::Markdown, 2 * n + 10);
                    let text = w
                        .inline_list(&list, true)
                        .map(|doc| weavon_layout::nowrap(doc).render(None));
                    assert!(
                        text.is_ok_and(|t| t.starts_with(" **")
                            && t.ends_with("** ")
                            && t.contains('x')),
                        "{n}"
                    );
                    std::mem::forget(list);
                }
            })
            .map(|thread| thread.join().is_ok())
            .map_or_else(|_| unreachable!("the thread starts"), |ok| assert!(ok));
    }

    /// `n` notes, each in a paragraph of the note before it.
    fn note_chain(n: usize) -> Vec<Block> {
        let mut body = vec![Block::Para(vec![Inline::Str("end".into())])];
        for _ in 0..n {
            body = vec![Block::Para(vec![
                Inline::Str("n".into()),
                Inline::Note(body),
            ])];
        }
        body
    }

    #[test]
    fn nested_notes_are_copied_and_walked_once() {
        std::thread::Builder::new()
            .stack_size(1 << 28)
            .spawn(|| {
                for n in [1_000, 8_000] {
                    let blocks = note_chain(n);
                    let options = options("markdown");
                    let mut w = W::new(&options, Variant::Markdown, 4 * n + 10);
                    crate::NOTE_WALK.with(|count| count.set(0));
                    let text = w.document_doc(&blocks).map(|doc| doc.render(None));
                    let walked = crate::NOTE_WALK.with(std::cell::Cell::get);
                    let text = text.unwrap_or_default();
                    assert!(text.starts_with("n[^1]\n\n[^1]: n[^2]\n"), "{n}");
                    assert!(text.trim_end().ends_with(&format!("[^{n}]: end")), "{n}");
                    // The writer copies and checks the first note only. The
                    // inner notes take their content from it.
                    assert_eq!(w.note_copies, 1, "{n}");
                    // The depth check walks the 2n lists of the chain once,
                    // and each note finds its inner note in its own 2 lists.
                    // A walk for each inner note would visit about n² lists.
                    assert!(walked <= 4 * n + 8, "{n}: {walked} lists");
                    std::mem::forget(blocks);
                }
            })
            .map(|thread| thread.join().is_ok())
            .map_or_else(|_| unreachable!("the thread starts"), |ok| assert!(ok));
    }

    #[test]
    fn nested_notes_keep_the_numbers_of_pandoc() {
        // `pandoc -f native -t markdown`: the inner notes of the first note
        // come after the second note.
        let note = |inlines: Vec<Inline>| Inline::Note(vec![Block::Para(inlines)]);
        let s = |text: &str| Inline::Str(text.into());
        let blocks = vec![Block::Para(vec![
            s("a"),
            note(vec![s("b"), note(vec![s("c"), note(vec![s("d")])])]),
            s("e"),
            note(vec![s("f"), note(vec![s("g")])]),
        ])];
        let options = options("markdown");
        let mut w = W::new(&options, Variant::Markdown, 128);
        let text = w.document_doc(&blocks).map(|doc| doc.render(None));
        assert_eq!(
            text.unwrap_or_default(),
            "a[^1]e[^2]\n\n[^1]: b[^3]\n\n[^2]: f[^4]\n\n[^3]: c[^5]\n\n[^4]: g\n\n[^5]: d\n"
        );
    }

    #[test]
    fn a_note_counts_the_nesting_depth_of_its_position() {
        let quotes = |n: usize, inner: Vec<Block>| {
            (0..n).fold(inner, |inner, _| vec![Block::BlockQuote(inner)])
        };
        let body = quotes(100, vec![Block::Para(vec![Inline::Str("x".into())])]);
        let options = options("markdown");
        // The note alone is within the limit.
        let alone = vec![Block::Para(vec![Inline::Note(body.clone())])];
        assert!(
            W::new(&options, Variant::Markdown, 128)
                .document_doc(&alone)
                .is_ok()
        );
        // Behind 60 quotes, the note content goes past the limit.
        let deep = quotes(60, alone);
        let result = W::new(&options, Variant::Markdown, 128).document_doc(&deep);
        assert!(result.is_err_and(|e| e.to_string().contains("nested too deeply")));
    }

    fn options(format: &str) -> WriterOptions {
        let mut options = WriterOptions::default();
        options.extensions = default_extensions(format);
        options
    }

    #[test]
    fn reference_links_lookup_is_linear_at_scale() {
        use weavon_ast::Target;
        let mut opts = options("markdown");
        opts.reference_links = true;

        // 1. Many distinct links + repeated targets in one document.
        let n = 4_000usize;
        let mut inlines = Vec::with_capacity(n * 2);
        for i in 0..n {
            if i > 0 {
                inlines.push(Inline::Space);
            }
            inlines.push(Inline::link(
                Attr::default(),
                vec![Inline::Str(format!("link-{i}").into())],
                Target::new(format!("https://example.com/{i}"), ""),
            ));
        }
        let blocks = vec![Block::Para(inlines)];
        let mut w = W::new(&opts, Variant::Markdown, 128);
        let rendered = w.document_doc(&blocks).expect("render").render(None);
        assert!(rendered.contains("[link-0]"));
        assert!(rendered.contains(&format!("[link-{}]: https://example.com/{}", n - 1, n - 1)));
        let pending_probes = w.pending_target_index.probes.get();
        let label_probes = w.ref_label_index.probes.get();
        let target_probes = w.ref_target_index.probes.get();
        assert!(
            pending_probes <= 4 * n && label_probes <= 4 * n && target_probes <= 4 * n,
            "expected O(1) lookups per reference link for n={n}: pending={pending_probes}, label={label_probes}, target={target_probes}"
        );

        // 2. Many colliding text labels plus pre-claimed numeric labels to exercise
        //    both `ref_targets` and `next_free_number`.
        let m = 2_000usize;
        let mut colliding = Vec::with_capacity(m * 3);
        for i in 1..=500usize {
            colliding.push(Inline::link(
                Attr::default(),
                vec![Inline::Str(i.to_string().into())],
                Target::new(format!("https://num.example/{i}"), ""),
            ));
            colliding.push(Inline::Space);
        }
        for i in 0..m {
            if i > 0 {
                colliding.push(Inline::Space);
            }
            colliding.push(Inline::link(
                Attr::default(),
                vec![Inline::Str("same".into())],
                Target::new(format!("https://same.example/{i}"), ""),
            ));
        }
        let blocks2 = vec![Block::Para(colliding)];
        let mut w2 = W::new(&opts, Variant::Markdown, 128);
        let rendered2 = w2.document_doc(&blocks2).expect("render").render(None);
        assert!(rendered2.contains("[500]: https://num.example/500"));
        assert!(rendered2.contains("[501]: https://same.example/1"));
        let total = 500 + m;
        assert!(
            w2.ref_label_index.probes.get() <= 6 * total
                && w2.ref_target_index.probes.get() <= 6 * total
                && w2.pending_target_index.probes.get() <= 6 * total,
            "expected linear probes under colliding labels: label={}, target={}, pending={}",
            w2.ref_label_index.probes.get(),
            w2.ref_target_index.probes.get(),
            w2.pending_target_index.probes.get()
        );
    }
}
