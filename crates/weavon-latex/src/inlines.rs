//! Inline elements.

use std::collections::HashSet;

use weavon_ast::{
    Attr, Block, Citation, CitationMode, Format, Inline, MathType, QuoteType, Target,
};
use weavon_core::{CiteMethod, Diagnostic, LogMessage, MediaItem, Result, WrapOption};
use weavon_layout::Tape;
use weavon_vector::SvgLimits;

use crate::LatexWriter;
use crate::escape::{StringContext, escape_code_cow, escape_url_cow, to_label_cow};
use crate::highlight::{HighlightOutcome, highlight_escape};
use crate::shared::{Dimension, Direction, dimension, inlines_any, show_fl, unescape_uri};

const NBSP: char = '\u{a0}';
const SVG_RASTER_SCALE: f64 = 2.0;

impl LatexWriter<'_> {
    /// Renders a list of inlines directly into `self.out`.
    pub(crate) fn write_inlines(&mut self, inlines: &[Inline]) -> Result<()> {
        if !self.box_lines || !inlines.iter().any(|i| matches!(i, Inline::LineBreak)) {
            return self.write_inline_slice_unboxed(inlines);
        }
        self.write_inline_seq_boxed(inlines.iter())
    }

    fn write_inline_slice_unboxed(&mut self, inlines: &[Inline]) -> Result<()> {
        let len = inlines.len();
        let mut i = 0;
        while i < len && matches!(inlines[i], Inline::LineBreak) {
            self.out.text("\\hfill\\break\n");
            self.empty_line = false;
            i += 1;
        }
        let mut after_break = false;
        let mut previous: Option<&Inline> = None;
        let prefer_ascii = self.options.prefer_ascii;
        let wraps = self.options.wrap_text == WrapOption::WrapAuto;
        let under_depth = self.depth < self.max_depth;
        while i < len {
            // Register-local fast path for contiguous plain ASCII words and spaces.
            if under_depth
                && !prefer_ascii
                && !matches!(previous, Some(Inline::Quoted(..)))
                && let Some(mut fast) = self.out.try_fast_line()
            {
                let mut saw_str = false;
                while i < len {
                    match &inlines[i] {
                        Inline::Str(text) => {
                            if text.is_empty() {
                                saw_str = true;
                                previous = Some(&inlines[i]);
                                after_break = false;
                                i += 1;
                                continue;
                            }
                            if !is_plain_text(text) {
                                break;
                            }
                            if wraps {
                                let followed_by_space = matches!(
                                    inlines.get(i + 1),
                                    Some(Inline::Space | Inline::SoftBreak)
                                );
                                if followed_by_space {
                                    if fast.write_word_space(text) {
                                        saw_str = true;
                                        previous = inlines.get(i + 1);
                                        after_break = false;
                                        i += 2;
                                        continue;
                                    }
                                    break;
                                }
                                if !fast.is_pending_space() && fast.write_word_no_space(text) {
                                    saw_str = true;
                                    previous = Some(&inlines[i]);
                                    after_break = false;
                                    i += 1;
                                    continue;
                                }
                                break;
                            }
                            if fast.write_word_no_space(text) {
                                saw_str = true;
                                previous = Some(&inlines[i]);
                                after_break = false;
                                i += 1;
                                continue;
                            }
                            break;
                        }
                        Inline::Space => {
                            if wraps {
                                fast.push_space();
                                previous = Some(&inlines[i]);
                                after_break = false;
                                i += 1;
                                continue;
                            }
                            if fast.write_word_no_space(" ") {
                                previous = Some(&inlines[i]);
                                after_break = false;
                                i += 1;
                                continue;
                            }
                            break;
                        }
                        Inline::SoftBreak if wraps => {
                            fast.push_space();
                            previous = Some(&inlines[i]);
                            after_break = false;
                            i += 1;
                            continue;
                        }
                        _ => break,
                    }
                }
                if saw_str {
                    self.empty_line = false;
                }
                if i >= len {
                    break;
                }
            }
            let inline = &inlines[i];
            if (matches!(previous, Some(Inline::Quoted(..)))
                || matches!(inline, Inline::Quoted(..)))
                && quote_meets_quote(previous, inline)
            {
                self.out.text_sized("\\,", 2);
            }
            if after_break
                && let Inline::Str(text) = inline
                && text.starts_with(NBSP)
            {
                self.out.text_sized("\\strut ", 7);
            }
            if under_depth {
                match inline {
                    Inline::Str(text) => {
                        self.empty_line = false;
                        if !prefer_ascii && is_plain_text(text) {
                            if let Some(next @ (Inline::Space | Inline::SoftBreak)) =
                                inlines.get(i + 1)
                                && (matches!(next, Inline::Space) || wraps)
                            {
                                self.out.text_sized_space(text, text.len());
                                previous = Some(next);
                                after_break = false;
                                i += 2;
                                continue;
                            }
                            self.out.text_sized(text, text.len());
                        } else {
                            self.write_escaped_text(StringContext::Text, text);
                        }
                        previous = Some(inline);
                        after_break = false;
                        i += 1;
                        continue;
                    }
                    Inline::Space => {
                        self.out.space();
                        previous = Some(inline);
                        after_break = false;
                        i += 1;
                        continue;
                    }
                    Inline::SoftBreak if wraps => {
                        self.out.space();
                        previous = Some(inline);
                        after_break = false;
                        i += 1;
                        continue;
                    }
                    _ => {}
                }
            }
            previous = Some(inline);
            after_break = matches!(inline, Inline::LineBreak);
            self.write_inline(inline)?;
            i += 1;
        }
        Ok(())
    }

    /// Renders a sequence of inlines, for example the lines of a line block
    /// with line breaks between them.
    pub(crate) fn write_inline_seq<'i>(
        &mut self,
        inlines: impl Iterator<Item = &'i Inline>,
    ) -> Result<()> {
        if !self.box_lines {
            return self.write_inline_seq_unboxed(inlines);
        }
        self.write_inline_seq_boxed(inlines)
    }

    fn write_inline_seq_boxed<'i>(
        &mut self,
        inlines: impl Iterator<Item = &'i Inline>,
    ) -> Result<()> {
        let mut items: Vec<&Inline> = inlines.collect();
        // A line break at the end of a boxed cell gives no line.
        while matches!(items.last(), Some(Inline::LineBreak)) {
            items.pop();
        }
        if items.iter().any(|i| matches!(i, Inline::LineBreak)) {
            // A cell of a column with no width cannot break lines: each line is a box.
            self.out.text("\\vtop{");
            for line in items.split(|i| matches!(i, Inline::LineBreak)) {
                self.out.text("\\hbox{\\strut ");
                self.write_inline_seq_unboxed(line.iter().copied())?;
                self.out.text("}");
            }
            self.out.text("}");
            return Ok(());
        }
        self.write_inline_seq_unboxed(items.into_iter())
    }

    fn write_inline_seq_unboxed<'i>(
        &mut self,
        inlines: impl Iterator<Item = &'i Inline>,
    ) -> Result<()> {
        let mut rest = inlines.peekable();
        // `\\` at the start of a paragraph is an error in LaTeX.
        while rest
            .next_if(|inline| matches!(inline, Inline::LineBreak))
            .is_some()
        {
            self.out.text("\\hfill\\break\n");
            // A line break after it needs no strut.
            self.empty_line = false;
        }
        let mut after_break = false;
        let mut previous: Option<&Inline> = None;
        for inline in rest {
            if (matches!(previous, Some(Inline::Quoted(..)))
                || matches!(inline, Inline::Quoted(..)))
                && quote_meets_quote(previous, inline)
            {
                self.out.text_sized("\\,", 2);
            }
            previous = Some(inline);
            if after_break
                && let Inline::Str(text) = inline
                && text.starts_with(NBSP)
            {
                // A tilde after a line break needs a strut to show its space.
                self.out.text_sized("\\strut ", 7);
            }
            after_break = matches!(inline, Inline::LineBreak);
            self.write_inline(inline)?;
        }
        Ok(())
    }

    fn write_command(&mut self, name: &str, inlines: &[Inline]) -> Result<()> {
        self.out.text_parts(&["\\", name, "{"]);
        self.write_inlines(inlines)?;
        self.out.text("}");
        Ok(())
    }

    /// Renders a command of the `soul` package, which needs code and math in
    /// an `\mbox`.
    fn write_soul(&mut self, name: &str, inlines: &[Inline]) -> Result<()> {
        let was_in_soul = self.in_soul;
        self.in_soul = true;
        let result = self.write_command(name, inlines);
        self.in_soul = was_in_soul;
        result
    }

    /// Renders `\emph`, `\textbf`, `\ul` or `\st`. A note that is not one
    /// paragraph goes after the command, and the command starts again after
    /// the note, as in Pandoc.
    fn write_emphasis(&mut self, name: &str, inline: &Inline, inlines: &[Inline]) -> Result<()> {
        if inlines.iter().all(|child| {
            matches!(
                child,
                Inline::Str(_)
                    | Inline::Space
                    | Inline::SoftBreak
                    | Inline::LineBreak
                    | Inline::Code(..)
                    | Inline::Math(..)
                    | Inline::RawInline(..)
            )
        }) {
            return self.write_emphasis_command(name, inlines);
        }
        let key = std::ptr::from_ref(inline) as usize;
        if !self.emphasis_seen.contains(&key) {
            let budget = self.max_depth.saturating_sub(self.depth);
            mark_split_emphasis(
                inline,
                budget,
                &mut self.emphasis_seen,
                &mut self.emphasis_split,
            );
        }
        if !self.emphasis_split.contains(&key) {
            return self.write_emphasis_command(name, inlines);
        }
        let parts = self.emphasis_parts(name, inlines)?;
        for part in parts {
            self.emit(part);
        }
        Ok(())
    }

    fn write_emphasis_command(&mut self, name: &str, inlines: &[Inline]) -> Result<()> {
        if name == "ul" || name == "st" {
            self.write_soul(name, inlines)
        } else {
            self.write_command(name, inlines)
        }
    }

    /// The parts of an emphasis command that a note splits: each segment in
    /// the command, with each note between two segments.
    fn emphasis_parts(&mut self, name: &str, inlines: &[Inline]) -> Result<Vec<Tape>> {
        let soul = name == "ul" || name == "st";
        let mut parts = Vec::new();
        let mut segment = Tape::default();
        let mut start = 0;
        let wrap = |writer: &mut Self, seg: Tape| -> Tape {
            writer
                .record(|w| {
                    w.out.text_parts(&["\\", name, "{"]);
                    w.emit(seg);
                    w.out.text("}");
                    Ok(())
                })
                .unwrap_or_default()
        };
        for (index, child) in inlines.iter().enumerate() {
            let key = std::ptr::from_ref(child) as usize;
            let is_note = matches!(child, Inline::Note(blocks) if is_complex_note(blocks));
            if !is_note && !self.emphasis_split.contains(&key) {
                continue;
            }
            let chunk = self.record(|w| w.write_soul_seq(soul, &inlines[start..index]))?;
            segment.append(&chunk);
            self.out.recycle(chunk);
            start = index + 1;
            if is_note {
                let seg = std::mem::take(&mut segment);
                parts.push(wrap(self, seg));
                parts.push(self.record(|w| w.write_inline(child))?);
                continue;
            }
            let (Inline::Emph(inner)
            | Inline::Strong(inner)
            | Inline::Underline(inner)
            | Inline::Strikeout(inner)) = child
            else {
                continue;
            };
            let inner_name = match child {
                Inline::Emph(_) => "emph",
                Inline::Strong(_) => "textbf",
                Inline::Underline(_) => "ul",
                _ => "st",
            };
            self.enter()?;
            let inner_parts = self.emphasis_parts(inner_name, inner);
            self.leave();
            for (position, part) in inner_parts?.into_iter().enumerate() {
                if position % 2 == 0 {
                    segment.append(&part);
                    self.out.recycle(part);
                } else {
                    let seg = std::mem::take(&mut segment);
                    parts.push(wrap(self, seg));
                    parts.push(part);
                }
            }
        }
        let tail = self.record(|w| w.write_soul_seq(soul, &inlines[start..]))?;
        segment.append(&tail);
        self.out.recycle(tail);
        parts.push(wrap(self, segment));
        Ok(parts)
    }

    fn write_soul_seq(&mut self, soul: bool, inlines: &[Inline]) -> Result<()> {
        let was_in_soul = self.in_soul;
        self.in_soul |= soul;
        let result = self.write_inlines(inlines);
        self.in_soul = was_in_soul;
        result
    }

    fn write_inline(&mut self, inline: &Inline) -> Result<()> {
        if self.skip_notes && matches!(inline, Inline::Note(_)) {
            return Ok(());
        }
        if is_invalid_in_bookmark(inline) {
            self.saw_invalid = true;
            if self.skip_invalid {
                return Ok(());
            }
        }
        if matches!(inline, Inline::Note(_)) {
            self.saw_note = true;
        }
        self.enter()?;
        let outer_saw_invalid = std::mem::replace(&mut self.saw_invalid, false);
        let result = if self.skip_invalid {
            self.out.begin();
            let res = self.write_inline_inner(inline);
            let tape = self.out.end();
            if res.is_ok() && !self.saw_invalid {
                self.emit(tape);
            } else {
                self.out.recycle(tape);
            }
            res
        } else {
            self.write_inline_inner(inline)
        };
        self.saw_invalid |= outer_saw_invalid;
        self.leave();
        result
    }

    fn write_inline_inner(&mut self, inline: &Inline) -> Result<()> {
        // Code and raw text for other formats keep the start of a line, as in Pandoc.
        let keeps_line_start = match inline {
            Inline::LineBreak
            | Inline::Space
            | Inline::SoftBreak
            | Inline::Code(..)
            | Inline::Emph(_)
            | Inline::Strong(_)
            | Inline::Underline(_)
            | Inline::Strikeout(_)
            | Inline::Superscript(_)
            | Inline::Subscript(_)
            | Inline::SmallCaps(_)
            | Inline::Span(..)
            | Inline::Link(..)
            | Inline::Quoted(..)
            | Inline::Cite(..) => true,
            Inline::RawInline(b) => {
                let (format, _) = &**b;
                !self.is_raw_tex(format)
            }
            _ => false,
        };
        if !keeps_line_start {
            self.empty_line = false;
        }
        match inline {
            // Most words have no character that needs an escape.
            Inline::Str(text) if !self.options.prefer_ascii && is_plain_text(text) => {
                self.out.text_sized(text, text.len());
            }
            Inline::Str(text) => {
                self.write_escaped_text(StringContext::Text, text);
            }
            Inline::Emph(inlines) => self.write_emphasis("emph", inline, inlines)?,
            Inline::Strong(inlines) => self.write_emphasis("textbf", inline, inlines)?,
            Inline::Underline(inlines) => {
                self.usage.strikeout = true;
                self.write_emphasis("ul", inline, inlines)?;
            }
            Inline::Strikeout(inlines) => {
                self.usage.strikeout = true;
                self.write_emphasis("st", inline, inlines)?;
            }
            Inline::Superscript(inlines) => self.write_command("textsuperscript", inlines)?,
            Inline::Subscript(inlines) => self.write_command("textsubscript", inlines)?,
            Inline::SmallCaps(inlines) => self.write_command("textsc", inlines)?,
            Inline::Quoted(kind, inlines) => self.write_quoted(*kind, inlines)?,
            Inline::Cite(b) => {
                let (citations, inlines) = &**b;
                self.write_cite(citations, inlines)?;
            }
            Inline::Code(b) => {
                let (attr, code) = &**b;
                self.saw_code = true;
                if self.in_soul {
                    self.out.text("\\mbox{");
                    self.write_code(attr, code);
                    self.out.text("}");
                } else {
                    self.write_code(attr, code);
                }
            }
            Inline::Space => self.out.space(),
            Inline::SoftBreak => match self.options.wrap_text {
                WrapOption::WrapPreserve => self.out.cr(),
                WrapOption::WrapAuto | WrapOption::WrapNone => self.out.space(),
            },
            Inline::LineBreak => {
                if self.empty_line {
                    self.out.text("\\strut \\\\");
                } else {
                    self.out.text("\\\\");
                }
                self.empty_line = true;
                self.out.cr();
            }
            Inline::Math(kind, math) => {
                self.usage.cancel |= uses_cancel(math);
                if *kind == MathType::DisplayMath && has_display_environment(math) {
                    self.out.text(math);
                    return Ok(());
                }
                let math = handle_math_comment(math);
                match kind {
                    MathType::InlineMath if self.in_soul => {
                        self.out.text_parts(&["$", &math, "$"]);
                    }
                    MathType::DisplayMath if self.in_soul => {
                        self.out.text_parts(&["$$", &math, "$$"]);
                    }
                    MathType::InlineMath => self.out.text_parts(&["\\(", &math, "\\)"]),
                    MathType::DisplayMath if self.in_cell => {
                        self.out.text_parts(&["\\(", &math, "\\)"]);
                    }
                    MathType::DisplayMath => self.out.text_parts(&["\\[", &math, "\\]"]),
                }
            }
            Inline::RawInline(b) => {
                let (format, text) = &**b;
                if self.is_raw_tex(format) {
                    self.out.text(text);
                } else {
                    self.warnings
                        .push(LogMessage::InlineNotRendered(weavon_native::show_inline(
                            inline,
                            self.max_depth,
                        )));
                }
            }
            Inline::Link(b) if self.links_as_groups => {
                let (_, inlines, _) = &**b;
                self.out.text("{");
                self.write_inlines(inlines)?;
                self.out.text("}");
            }
            Inline::Link(b) => {
                let (attr, inlines, target) = &**b;
                if self.in_soul && !target.url.starts_with('#') {
                    self.out.text("\\mbox{");
                    self.write_link(attr, inlines, target)?;
                    self.out.text("}");
                } else {
                    self.write_link(attr, inlines, target)?;
                }
            }
            Inline::Image(b) => {
                let (attr, inlines, target) = &**b;
                self.write_image(attr, inlines, target);
            }
            Inline::Note(blocks) => self.write_note(blocks)?,
            Inline::Span(b) => {
                let (attr, inlines) = &**b;
                self.write_span(attr, inlines)?;
            }
        }
        Ok(())
    }

    pub(crate) fn is_raw_tex(&self, format: &Format) -> bool {
        *format == "latex" || *format == "tex" || (self.beamer && *format == "beamer")
    }

    fn write_quoted(&mut self, kind: QuoteType, inlines: &[Inline]) -> Result<()> {
        if self.csquotes {
            let open = match kind {
                QuoteType::DoubleQuote => "\\enquote{",
                QuoteType::SingleQuote => "\\enquote*{",
            };
            self.out.text(open);
            self.write_inlines(inlines)?;
            self.out.text("}");
            return Ok(());
        }
        let (open, close) = match (kind, self.smart) {
            (QuoteType::DoubleQuote, true) => ("``", "''"),
            (QuoteType::DoubleQuote, false) => ("\u{201C}", "\u{201D}"),
            (QuoteType::SingleQuote, true) => ("`", "'"),
            (QuoteType::SingleQuote, false) => ("\u{2018}", "\u{2019}"),
        };
        self.out.text(open);
        if quoted_at_edge(inlines, <[_]>::first) {
            self.out.text("\\,");
        }
        self.write_inlines(inlines)?;
        if quoted_at_edge(inlines, <[_]>::last) {
            self.out.text("\\,");
        }
        self.out.text(close);
        Ok(())
    }

    fn write_code(&mut self, attr: &Attr, code: &str) {
        let protect = if self.in_caption { "\\protect" } else { "" };
        // `\lstinline` cannot be in a moving argument, so a heading and a
        // term get `\texttt`.
        if self.options.listings && !self.in_heading && !self.in_term {
            self.usage.verbatim_in_note |= self.in_note;
            let inline = listings_inline(attr, code);
            self.out.text_parts(&[protect, &inline]);
            return;
        }
        let highlight = if self.in_heading {
            None
        } else {
            self.highlight_into(attr, code, true)
        };
        if highlight == Some(HighlightOutcome::Written) {
            self.usage.highlighting = true;
            self.out.text_parts(&[protect, &self.highlight_buf]);
            return;
        }
        if highlight.is_none()
            && self.options.highlight_style.is_some()
            && !self.in_heading
            && (attr
                .classes
                .iter()
                .any(|class| crate::blocks::is_known_language(class))
                || crate::blocks::has_number_lines(attr))
        {
            self.usage.highlighting = true;
            let escaped = highlight_escape(code);
            self.out
                .text_parts(&[protect, "\\VERB|\\NormalTok{", &escaped, "}|"]);
            return;
        }
        let escaped = escape_code_cow(
            code,
            self.smart,
            self.options.prefer_ascii,
            &mut self.escape_buf,
        );
        self.out.text_parts(&[protect, "\\texttt{", escaped, "}"]);
    }

    fn write_link(&mut self, attr: &Attr, inlines: &[Inline], target: &Target) -> Result<()> {
        self.write_inline_anchor(&attr.id);
        let url = &target.url;
        if let Some(identifier) = url.strip_prefix('#') {
            let label = to_label_cow(identifier);
            if self.in_cite && identifier.starts_with("ref-") {
                self.out.text_parts(&["\\citeproc{", &label, "}{"]);
            } else if self.beamer {
                self.out.text_parts(&["\\hyperlink{", &label, "}{"]);
            } else {
                self.out.text_parts(&["\\hyperref[", &label, "]{"]);
            }
            self.write_inlines(inlines)?;
            self.out.text("}");
        } else {
            let source = escape_url_cow(url);
            let uri_matches = |a: &str, b: &str| {
                if !a.contains('%') && !b.contains('%') {
                    a == b
                } else {
                    unescape_uri(a) == unescape_uri(b)
                }
            };
            match inlines {
                [Inline::Str(text)] if url.is_ascii() && uri_matches(text, url) => {
                    self.usage.url = true;
                    self.out.text_parts(&["\\url{", &source, "}"]);
                }
                [Inline::Str(text)]
                    if url
                        .strip_prefix("mailto:")
                        .is_some_and(|rest| uri_matches(text, rest)) =>
                {
                    self.usage.url = true;
                    self.out.text_parts(&["\\href{", &source, "}{\\nolinkurl{"]);
                    self.write_inlines(inlines)?;
                    self.out.text("}}");
                }
                _ => {
                    self.out.text_parts(&["\\href{", &source, "}{"]);
                    self.write_inlines(inlines)?;
                    self.out.text("}");
                }
            }
        }
        Ok(())
    }

    pub(crate) fn write_inline_anchor(&mut self, identifier: &str) {
        if identifier.is_empty() {
            return;
        }
        let label = to_label_cow(identifier);
        if self.in_heading {
            self.out
                .text_parts(&["\\protect\\hypertarget{", &label, "}{}"]);
        } else {
            self.out
                .text_parts(&["\\protect\\phantomsection\\label{", &label, "}"]);
        }
    }

    fn write_image(&mut self, attr: &Attr, description: &[Inline], target: &Target) {
        let width = dimension(Direction::Width, attr);
        let height = dimension(Direction::Height, attr);
        let mut options: Vec<String> = Vec::new();
        let bounded = width.is_none() && height.is_none();
        if bounded {
            options.push("keepaspectratio".into());
        } else {
            options.push(match &width {
                Some(dim) => format!("width={}", self.show_dim(dim, Direction::Width)),
                None => "width=\\linewidth".into(),
            });
            options.push(match &height {
                Some(dim) => format!("height={}", self.show_dim(dim, Direction::Height)),
                None => "height=\\textheight".into(),
            });
            if width.is_none() || height.is_none() {
                options.push("keepaspectratio".into());
            }
        }
        for key in ["page", "trim"] {
            if let Some(value) = attr.get(key) {
                options.push(format!("{key}={value}"));
            }
        }
        let clip = attr.get("clip").is_some();
        let alt = weavon_core::shared::stringify(description);
        if contains_code(description, self.max_depth.saturating_sub(self.depth)) {
            // Code in an image description also makes a Beamer frame fragile.
            self.saw_code = true;
        }
        let url = &target.url;
        let unescaped = if url.contains("://") {
            url.clone()
        } else {
            weavon_ast::Text::from(unescape_uri(url))
        };
        let rasterized_png = if url.contains("://") {
            None
        } else {
            self.rasterize_media_svg(url.as_str()).or_else(|| {
                (unescaped.as_str() != url.as_str())
                    .then(|| self.rasterize_media_svg(unescaped.as_str()))
                    .flatten()
            })
        };
        let (effective_source, svg) = match rasterized_png {
            Some(png_path) => (weavon_ast::Text::from(png_path), false),
            None => (unescaped, url.to_ascii_lowercase().ends_with(".svg")),
        };
        let source = self.escape(StringContext::Url, &encode_image_path(&effective_source));
        let protect = if self.in_heading { "\\protect" } else { "" };
        let command = if svg { "includesvg" } else { "includegraphics" };
        self.usage.graphics = true;
        self.usage.svg |= svg;
        let joined = options.join(",");
        if bounded {
            self.out
                .text_parts(&[protect, "\\pandocbounded{\\", command, "[", &joined]);
        } else {
            self.out.text_parts(&[protect, "\\", command, "[", &joined]);
        }
        if !description.is_empty() && !svg {
            let escaped = self.escape(StringContext::Text, &alt);
            self.out.text(",alt={");
            for (index, word) in escaped.split_whitespace().enumerate() {
                if index > 0 {
                    self.out.space();
                }
                self.out.text(word);
            }
            self.out.text("}");
        }
        if clip {
            self.out.text(",clip");
        }
        if bounded {
            self.out.text_parts(&["]{", &source, "}}"]);
        } else {
            self.out.text_parts(&["]{", &source, "}"]);
        }
    }

    fn rasterize_media_svg(&mut self, raw_path: &str) -> Option<String> {
        if !self.native {
            return None;
        }
        let media = self.media.as_mut()?;
        let lookup_key = if media.get(raw_path).is_some() {
            raw_path
        } else if let Some(stripped) = raw_path.strip_prefix("./")
            && media.get(stripped).is_some()
        {
            stripped
        } else {
            return None;
        };
        let item = media.get(lookup_key)?;
        let is_svg_mime = item
            .mime_type
            .split(';')
            .next()
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("image/svg+xml"));
        let is_svg_ext = lookup_key.to_ascii_lowercase().ends_with(".svg");
        let is_svg_bytes = {
            let prefix = &item.contents[..item.contents.len().min(1024)];
            std::str::from_utf8(prefix).is_ok_and(|head| head.contains("<svg"))
        };
        if !is_svg_mime && !(is_svg_ext && is_svg_bytes) {
            return None;
        }
        let png_path = companion_png_path(lookup_key);
        if media.get(&png_path).is_some() {
            return Some(png_path);
        }
        let (png_bytes, _width, _height, unsupported) =
            weavon_vector::svg_to_png(&item.contents, SVG_RASTER_SCALE, &SvgLimits::default())
                .ok()?;
        if !unsupported.is_empty() {
            let mut features = Vec::new();
            for feat in &unsupported {
                if !features.contains(&feat.feature.as_str()) {
                    features.push(feat.feature.as_str());
                }
            }
            self.diagnostics.push(Diagnostic::warning(
                "W_SVG_FEATURE_UNSUPPORTED",
                format!(
                    "SVG '{lookup_key}' uses unsupported feature(s) skipped during rasterization: {}",
                    features.join(", ")
                ),
            ));
        }
        media.insert(
            png_path.clone(),
            MediaItem {
                mime_type: "image/png".into(),
                contents: png_bytes,
            },
        );
        Some(png_path)
    }

    fn show_dim(&self, dim: &Dimension, direction: Direction) -> String {
        match dim {
            Dimension::Pixel(pixels) => {
                let dpi = if self.options.dpi > 0 {
                    self.options.dpi
                } else {
                    96
                };
                format!("{}in", show_fl(pixels.floor() / dpi as f64))
            }
            Dimension::Percent(percent) => {
                let base = match direction {
                    Direction::Width => "\\linewidth",
                    Direction::Height => "\\textheight",
                };
                format!("{}{base}", show_fl(percent / 100.0))
            }
            Dimension::Unit(value, unit) => format!("{}{unit}", show_fl(*value)),
        }
    }

    fn write_note(&mut self, blocks: &[Block]) -> Result<()> {
        if self.repeated_head {
            self.out.text("{}");
            return Ok(());
        }
        let nested = self.in_note;
        self.in_note = true;
        let outer_notes = if nested || self.in_minipage {
            None
        } else {
            Some(std::mem::take(&mut self.table_notes))
        };
        if self.in_minipage || nested {
            let saved_notes = std::mem::take(&mut self.table_notes);
            let tape = self.record(|w| {
                w.out.open_nest(2);
                let res = w.write_blocks(blocks);
                w.out.close();
                res
            });
            self.in_note = nested;
            let nested_notes = std::mem::replace(&mut self.table_notes, saved_notes);
            if let Some(outer) = outer_notes {
                self.table_notes = outer;
            }
            let tape = tape?;
            self.next_note_id += 1;
            let id = self.next_note_id;
            self.usage.deferred_notes = true;
            self.table_notes.push((id, tape));
            self.table_notes.extend(nested_notes);
            self.out.text(&format!("\\pandocfootnotemark{{{id}}}"));
            return Ok(());
        }
        let open = if self.beamer && self.incremental {
            "\\footnote<.->[frame]{"
        } else if self.beamer {
            "\\footnote<\\value{beamerpauses}->[frame]{"
        } else {
            "\\footnote{"
        };
        self.out.text(open);
        self.out.open_nest(2);
        let result = self.write_blocks(blocks);
        self.out.close();
        self.in_note = nested;
        let inner_notes = match outer_notes {
            Some(outer) => std::mem::replace(&mut self.table_notes, outer),
            None => Vec::new(),
        };
        result?;
        self.block_notes.extend(inner_notes);
        self.out.text("}");
        Ok(())
    }

    fn write_span(&mut self, attr: &Attr, inlines: &[Inline]) -> Result<()> {
        for (class, command) in CSL_SPANS {
            if attr.has_class(class) {
                if *class == "csl-right-inline" {
                    // No space may come between the margin and the text.
                    self.out.text("%");
                }
                self.out.cr();
                self.out.text_parts(&["\\", command, "{"]);
                self.write_inlines(inlines)?;
                self.out.text("}");
                return Ok(());
            }
        }
        let mut commands: Vec<String> = Vec::new();
        if attr.has_class("csl-no-emph") {
            commands.push("textup".into());
        }
        if attr.has_class("csl-no-strong") || attr.has_class("csl-no-smallcaps") {
            commands.push("textnormal".into());
        }
        match attr.get("dir") {
            Some("rtl") => commands.push("RL".into()),
            Some("ltr") => commands.push("LR".into()),
            _ => {}
        }
        let soul = attr.has_class("mark") && !attr.has_class("underline") && attr.id.is_empty();
        if soul {
            self.usage.strikeout = true;
            commands.push("hl".into());
        }
        if let Some(name) = attr.get("lang").and_then(crate::lang::babel_name) {
            commands.push(format!("foreignlanguage{{{name}}}"));
        }
        self.write_inline_anchor(&attr.id);
        if commands.is_empty() {
            self.out.text("{");
        } else {
            for command in &commands {
                self.out.text_parts(&["\\", command, "{"]);
            }
        }
        let was_in_soul = self.in_soul;
        self.in_soul |= soul;
        let result = self.write_inlines(inlines);
        self.in_soul = was_in_soul;
        result?;
        let closes = commands.len().max(1);
        for _ in 0..closes {
            self.out.text("}");
        }
        Ok(())
    }

    fn write_cite(&mut self, citations: &[Citation], inlines: &[Inline]) -> Result<()> {
        match self.options.cite_method {
            CiteMethod::Citeproc => {
                let was_in_cite = std::mem::replace(&mut self.in_cite, true);
                let res = self.write_inlines(inlines);
                self.in_cite = was_in_cite;
                res
            }
            CiteMethod::Natbib => self.write_natbib(citations),
            CiteMethod::Biblatex => self.write_biblatex(citations),
        }
    }

    /// Renders the optional arguments and the key of one citation.
    fn write_cite_arguments(
        &mut self,
        prefix: &[Inline],
        suffix: &[Inline],
        key: &str,
        biblatex: bool,
    ) -> Result<()> {
        let prefix_tape = self.record(|w| w.write_inlines(prefix))?;
        let suffix_tape = self.record(|w| {
            for piece in clean_suffix(suffix, biblatex, w.citation_lang.as_deref()) {
                match piece {
                    SuffixPiece::Text(text) => {
                        let escaped = w.escape(StringContext::Text, &text);
                        w.out.text(&escaped);
                    }
                    SuffixPiece::Inline(inline) => w.write_inline(inline)?,
                    SuffixPiece::Unwrapped(inlines) => {
                        let mut flat = Vec::new();
                        let budget = w.max_depth.saturating_sub(w.depth);
                        without_emphasis(inlines, &mut flat, budget)?;
                        w.write_inline_seq(flat.into_iter())?;
                    }
                }
            }
            Ok(())
        })?;
        match (prefix_tape.is_empty(), suffix_tape.is_empty()) {
            (true, true) => {
                self.out.recycle(prefix_tape);
                self.out.recycle(suffix_tape);
            }
            (true, false) => {
                self.out.recycle(prefix_tape);
                self.out.text("[");
                self.emit(suffix_tape);
                self.out.text("]");
            }
            (false, _) => {
                self.out.text("[");
                self.emit(prefix_tape);
                self.out.text("][");
                self.emit(suffix_tape);
                self.out.text("]");
            }
        }
        self.out.text_parts(&["{", key, "}"]);
        Ok(())
    }

    fn write_cite_command(
        &mut self,
        command: &str,
        citation: &Citation,
        biblatex: bool,
    ) -> Result<()> {
        self.out.text(command);
        self.write_cite_arguments(&citation.prefix, &citation.suffix, &citation.id, biblatex)
    }

    fn write_natbib(&mut self, citations: &[Citation]) -> Result<()> {
        self.write_natbib_with(citations, None)
    }

    /// Renders natbib citations. `first_mode` replaces the mode of the first citation.
    fn write_natbib_with(
        &mut self,
        citations: &[Citation],
        first_mode: Option<CitationMode>,
    ) -> Result<()> {
        let (Some(first), Some(last)) = (citations.first(), citations.last()) else {
            self.out.text("\\citep{}");
            return Ok(());
        };
        let mode_of = |index: usize, citation: &Citation| match first_mode {
            Some(mode) if index == 0 => mode,
            _ => citation.mode,
        };
        if citations.len() == 1 {
            let command = match mode_of(0, first) {
                CitationMode::AuthorInText => "\\citet",
                CitationMode::SuppressAuthor => "\\citeyearpar",
                CitationMode::NormalCitation => "\\citep",
            };
            return self.write_cite_command(command, first, false);
        }
        let all_normal = citations
            .iter()
            .enumerate()
            .all(|(index, c)| mode_of(index, c) == CitationMode::NormalCitation);
        let inner_affixes = citations.iter().skip(1).any(|c| !c.prefix.is_empty())
            || citations.iter().rev().skip(1).any(|c| !c.suffix.is_empty());
        if all_normal && !inner_affixes {
            let keys: Vec<&str> = citations.iter().map(|c| c.id.as_str()).collect();
            self.out.text("\\citep");
            return self.write_cite_arguments(&first.prefix, &last.suffix, &keys.join(", "), false);
        }
        if mode_of(0, first) == CitationMode::AuthorInText {
            self.out.text_parts(&["\\citeauthor{", &first.id, "}"]);
            self.out.space();
            return self.write_natbib_with(citations, Some(CitationMode::SuppressAuthor));
        }
        self.out.text("\\citetext{");
        for (index, citation) in citations.iter().enumerate() {
            if index > 0 {
                self.out.text("; ");
            }
            let command = match mode_of(index, citation) {
                CitationMode::AuthorInText => "\\citealt",
                CitationMode::SuppressAuthor => "\\citeyear",
                CitationMode::NormalCitation => "\\citealp",
            };
            self.write_cite_command(command, citation, false)?;
        }
        self.out.text("}");
        Ok(())
    }

    fn write_biblatex(&mut self, citations: &[Citation]) -> Result<()> {
        let Some(first) = citations.first() else {
            return Ok(());
        };
        let single = match first.mode {
            CitationMode::AuthorInText => "\\textcite",
            CitationMode::SuppressAuthor => "\\autocite*",
            CitationMode::NormalCitation => "\\autocite",
        };
        if citations.len() == 1 {
            return self.write_cite_command(single, first, true);
        }
        if citations
            .iter()
            .all(|c| c.prefix.is_empty() && c.suffix.is_empty())
        {
            let keys: Vec<&str> = citations.iter().map(|c| c.id.as_str()).collect();
            let joined = keys.join(",");
            self.out.text_parts(&[single, "{", &joined, "}"]);
            return Ok(());
        }
        let plural = match first.mode {
            CitationMode::AuthorInText => "\\textcites",
            CitationMode::SuppressAuthor => "\\autocites*",
            CitationMode::NormalCitation => "\\autocites",
        };
        self.out.text(plural);
        let mut rest = citations.iter().peekable();
        while let Some(citation) = rest.next() {
            let mut keys = citation.id.clone();
            if citation.suffix.is_empty() {
                while let Some(next) = rest.next_if(|c| c.prefix.is_empty() && c.suffix.is_empty())
                {
                    keys.push(',');
                    keys.push_str(&next.id);
                }
            }
            self.write_cite_arguments(&citation.prefix, &citation.suffix, &keys, true)?;
        }
        Ok(())
    }
}

fn quoted_at_edge(mut inlines: &[Inline], edge: fn(&[Inline]) -> Option<&Inline>) -> bool {
    loop {
        match edge(inlines) {
            Some(Inline::Quoted(..)) => return true,
            Some(Inline::Span(b)) => {
                let (_, children) = &**b;
                inlines = children
            }
            _ => return false,
        }
    }
}

/// The span classes of citation processor output and their commands.
const CSL_SPANS: &[(&str, &str)] = &[
    ("csl-block", "CSLBlock"),
    ("csl-left-margin", "CSLLeftMargin"),
    ("csl-right-inline", "CSLRightInline"),
    ("csl-indent", "CSLIndent"),
];

/// Two quotes that meet need a thin space between them.
fn quote_meets_quote(previous: Option<&Inline>, current: &Inline) -> bool {
    const QUOTES: [char; 4] = ['\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}'];
    let ends_with_quote = match previous {
        Some(Inline::Str(text)) => text.ends_with(QUOTES),
        Some(Inline::Quoted(..)) => true,
        _ => false,
    };
    let starts_with_quote = match current {
        Inline::Str(text) => text.starts_with(QUOTES),
        Inline::Quoted(..) => true,
        _ => false,
    };
    let one_quoted =
        matches!(previous, Some(Inline::Quoted(..))) != matches!(current, Inline::Quoted(..));
    ends_with_quote && starts_with_quote && one_quoted
}

/// One part of a cleaned citation suffix.
#[derive(Debug, PartialEq)]
enum SuffixPiece<'a> {
    /// Text of a `Str`, with locator braces removed.
    Text(String),
    /// Any other inline.
    Inline(&'a Inline),
    /// The contents of emphasis around a locator, which loses each level
    /// of emphasis.
    Unwrapped(&'a [Inline]),
}

fn is_space(piece: &SuffixPiece<'_>) -> bool {
    matches!(
        piece,
        SuffixPiece::Inline(Inline::Space | Inline::SoftBreak)
    )
}

/// Removes a leading comma and locator braces from a citation suffix. For
/// biblatex it also removes a page label.
fn clean_suffix<'a>(
    suffix: &'a [Inline],
    biblatex: bool,
    lang: Option<&str>,
) -> Vec<SuffixPiece<'a>> {
    let mut items: Vec<SuffixPiece<'_>> = suffix
        .iter()
        .map(|inline| match inline {
            Inline::Str(text) => SuffixPiece::Text(text.replace(['{', '}'], "")),
            other => SuffixPiece::Inline(other),
        })
        .collect();
    // The pieces before `start` go away in one drain, so that a long run of
    // spaces costs linear time.
    let mut start = 0;
    if let Some(Inline::Str(text)) = suffix.first()
        && let Some(rest) = text.strip_prefix(',')
    {
        if rest.is_empty() {
            start = after_spaces(&items, 1);
        } else if let Some(first) = items.first_mut() {
            *first = SuffixPiece::Text(rest.replace(['{', '}'], ""));
        }
    }
    if biblatex {
        if let Some(label) = weavon_citeproc::biblatex_page_label(suffix, lang) {
            start = label.inline_index;
            if let Some(Inline::Str(text)) = suffix.get(start) {
                items[start] = SuffixPiece::Text(text[label.byte_offset..].replace(['{', '}'], ""));
            }
        }
        // Biblatex sets the leading locators itself, so their emphasis goes.
        for piece in items.iter_mut().skip(start) {
            match piece {
                SuffixPiece::Text(text) if text == "," => {}
                SuffixPiece::Inline(Inline::Emph(inner) | Inline::Strong(inner))
                    if weavon_core::shared::stringify(inner)
                        .chars()
                        .any(|c| c.is_ascii_digit()) =>
                {
                    *piece = SuffixPiece::Unwrapped(inner);
                }
                other if is_space(other) => {}
                _ => break,
            }
        }
    }
    items.drain(..start);
    items
}

/// Collects the inlines with each level of `Emph` and `Strong` removed.
fn without_emphasis<'i>(
    inlines: &'i [Inline],
    out: &mut Vec<&'i Inline>,
    budget: usize,
) -> Result<()> {
    let budget = budget.checked_sub(1).ok_or_else(crate::too_deep)?;
    for inline in inlines {
        match inline {
            Inline::Emph(inner) | Inline::Strong(inner) => without_emphasis(inner, out, budget)?,
            other => out.push(other),
        }
    }
    Ok(())
}

/// The index of the first piece at or after `from` that is not a space.
fn after_spaces(items: &[SuffixPiece<'_>], from: usize) -> usize {
    let rest = items.get(from..).unwrap_or_default();
    from + rest.iter().take_while(|piece| is_space(piece)).count()
}

/// Returns `true` when inlines hold code, down to `depth` levels.
fn contains_code(inlines: &[Inline], depth: usize) -> bool {
    inlines_any(
        inlines,
        depth,
        &|inline| matches!(inline, Inline::Code(..)),
        &|block| matches!(block, Block::CodeBlock(..)),
    )
}

/// `true` for a note that is not one paragraph.
fn is_complex_note(blocks: &[Block]) -> bool {
    !matches!(blocks, [] | [Block::Plain(_) | Block::Para(_)])
}

/// Visits an emphasis command and the emphasis commands in it. Each one that
/// holds a note that is not one paragraph goes into `split`. Returns `true`
/// when `inline` goes into `split`.
fn mark_split_emphasis(
    inline: &Inline,
    budget: usize,
    seen: &mut HashSet<usize>,
    split: &mut HashSet<usize>,
) -> bool {
    let (Inline::Emph(inlines)
    | Inline::Strong(inlines)
    | Inline::Underline(inlines)
    | Inline::Strikeout(inlines)) = inline
    else {
        return matches!(inline, Inline::Note(blocks) if is_complex_note(blocks));
    };
    let key = std::ptr::from_ref(inline) as usize;
    seen.insert(key);
    let Some(budget) = budget.checked_sub(1) else {
        return false;
    };
    let mut holds = false;
    for child in inlines {
        holds |= mark_split_emphasis(child, budget, seen, split);
    }
    if holds {
        split.insert(key);
    }
    holds
}

/// Notes, images and spans with an identifier cannot be in a PDF bookmark.
pub(crate) fn is_invalid_in_bookmark(inline: &Inline) -> bool {
    match inline {
        Inline::Note(_) | Inline::Image(..) => true,
        Inline::Span(b) => {
            let (attr, _) = &**b;
            !attr.id.is_empty()
        }
        _ => false,
    }
}

/// `true` when math uses a command of the `cancel` package: `\\cancel`,
/// `\\bcancel` or `\\xcancel` (not `\\cancelto`).
fn uses_cancel(math: &str) -> bool {
    math.split('\\').skip(1).any(|rest| {
        let name_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        matches!(&rest[..name_end], "cancel" | "bcancel" | "xcancel")
    })
}

/// Returns `true` if the math already starts with a display environment.
fn has_display_environment(math: &str) -> bool {
    let name = math
        .trim_start()
        .strip_prefix("\\begin{")
        .and_then(|tail| tail.split_once('}'));
    matches!(
        name.map(|(name, _)| name),
        Some(
            "equation"
                | "equation*"
                | "align"
                | "align*"
                | "gather"
                | "gather*"
                | "multline"
                | "multline*"
                | "flalign"
                | "flalign*"
                | "alignat"
                | "alignat*"
                | "eqnarray"
                | "dmath"
                | "dmath*"
                | "dgroup"
                | "dgroup*"
                | "subequations"
                | "displaymath"
        )
    )
}

/// Math that ends in a comment needs a newline before the closing delimiter.
fn handle_math_comment(math: &str) -> String {
    let last_line = math.rsplit('\n').next().unwrap_or(math);
    let mut previous = ' ';
    let mut comment = false;
    for c in last_line.chars() {
        if c == '%' && previous != '\\' {
            comment = true;
            break;
        }
        previous = c;
    }
    if comment {
        format!("{math}\n")
    } else {
        math.to_owned()
    }
}

/// Companion PNG path for a MediaBag SVG path (`media/diagram-1.svg` -> `media/diagram-1.png`).
fn companion_png_path(path: &str) -> String {
    if path.len() >= 4 && path[path.len() - 4..].eq_ignore_ascii_case(".svg") {
        format!("{}.png", &path[..path.len() - 4])
    } else {
        format!("{path}.png")
    }
}

/// Percent-encodes the characters of an image path that Pandoc encodes.
fn encode_image_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if "[]^`{|}".contains(c) {
            out.push_str(&format!("%{:02X}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

fn listings_inline(attr: &Attr, code: &str) -> String {
    let delimiter = "!\"'()*,-./:;?@_|~"
        .chars()
        .find(|c| !code.contains(*c))
        .unwrap_or('!');
    let mut escaped = String::with_capacity(code.len());
    for c in code.chars() {
        if "\\{}%~_&#^".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    let options: Vec<_> = crate::blocks::listings_language(attr)
        .map(|language| format!("language={language}"))
        .into_iter()
        .chain(
            crate::blocks::listings_attributes(attr).map(|(key, value)| format!("{key}={value}")),
        )
        .collect();
    let options = if options.is_empty() {
        String::new()
    } else {
        format!("[{}]", options.join(", "))
    };
    format!("\\passthrough{{\\lstinline{options}{delimiter}{escaped}{delimiter}}}")
}

/// Returns `true` when the text has only characters that the escape of
/// [`StringContext::Text`] keeps unchanged in every position.
const PLAIN_LATEX: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = b'0';
    while b <= b'9' {
        table[b as usize] = true;
        b += 1;
    }
    let mut b = b'A';
    while b <= b'Z' {
        table[b as usize] = true;
        b += 1;
    }
    let mut b = b'a';
    while b <= b'z' {
        table[b as usize] = true;
        b += 1;
    }
    let extra = *b" .,;:()*+=/@";
    let mut i = 0;
    while i < extra.len() {
        table[extra[i] as usize] = true;
        i += 1;
    }
    table
};

#[inline]
pub(crate) fn is_plain_text(text: &str) -> bool {
    text.bytes().all(|byte| PLAIN_LATEX[usize::from(byte)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_comments_get_a_newline() {
        assert_eq!(handle_math_comment("x % c"), "x % c\n");
        assert_eq!(handle_math_comment("x \\% c"), "x \\% c");
        assert_eq!(handle_math_comment("a % b\nc"), "a % b\nc");
    }

    #[test]
    fn citation_suffixes_lose_a_leading_comma_and_page_labels() {
        let text = |t: &str| SuffixPiece::Text(t.into());
        let suffix = vec![
            Inline::Str(",".into()),
            Inline::Space,
            Inline::Str("p.\u{a0}3".into()),
        ];
        assert_eq!(clean_suffix(&suffix, false, None), vec![text("p.\u{a0}3")]);
        assert_eq!(clean_suffix(&suffix, true, None), vec![text("3")]);
        let spaced = vec![Inline::Space, Inline::Str("{p.}".into())];
        assert_eq!(
            clean_suffix(&spaced, false, None),
            vec![SuffixPiece::Inline(&Inline::Space), text("p.")]
        );
        let labelled = vec![
            Inline::Space,
            Inline::Str("page".into()),
            Inline::Space,
            Inline::Str("3".into()),
        ];
        assert_eq!(clean_suffix(&labelled, true, None), vec![text("3")]);
        let comma_word = vec![Inline::Str(",x".into())];
        assert_eq!(clean_suffix(&comma_word, false, None), vec![text("x")]);
    }
}
