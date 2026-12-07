use crate::CrateResult as Result;
use weavon_ast::{Attr, Inline, MathType, QuoteType, Target};
use weavon_core::shared::stringify;
use weavon_core::{Extension, LogMessage, WrapOption};
use weavon_layout::{Doc, blankline, cr, hcat, literal, nest, space, vcat};

use super::{Image, Writer};

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let before = prev.is_none_or(|c: char| c.is_whitespace() || "-:/'\"<([{".contains(c));
        let after = chars.peek().is_none_or(|next| {
            next.is_whitespace()
                || "-:/'\">)]}.,;!?".contains(*next)
                || c == '_' && matches!(next, '_' | '*' | '`' | '|')
        });
        let standalone_backtick =
            c == '`' && prev.is_none() && chars.peek().is_some_and(|c| c.is_whitespace());
        if c == '\\'
            || !standalone_backtick
                && "*`_|".contains(c)
                && (after || before && !chars.peek().is_some_and(|c| c.is_whitespace()))
        {
            out.push('\\');
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

fn escape_smart(mut text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    while let Some(c) = text.chars().next() {
        text = weavon_core::shared::str_from(text, c.len_utf8());
        match c {
            '-' | '.' => {
                let run = text.bytes().take_while(|&next| next == c as u8).count();
                text = weavon_core::shared::str_from(text, run);
                let len = run + 1;
                let minimum = if c == '-' { 2 } else { 3 };
                if len >= minimum {
                    for _ in 0..=len - minimum {
                        out.push('\\');
                        out.push(c);
                    }
                    out.extend(std::iter::repeat_n(c, minimum - 1));
                } else {
                    out.extend(std::iter::repeat_n(c, len));
                }
            }
            '"' | '\'' => {
                out.push('\\');
                out.push(c);
            }
            '\u{2019}' => out.push('\''),
            '\u{2026}' => out.push_str("..."),
            '\u{2013}' => out.push_str("--"),
            '\u{2014}' => out.push_str("---"),
            _ => out.push(c),
        }
    }
    out
}

fn wrap(start: &str, body: Doc, end: &str) -> Doc {
    literal(start) + body + literal(end)
}

fn markup(inline: &Inline) -> bool {
    matches!(
        inline,
        Inline::Emph(_)
            | Inline::Underline(_)
            | Inline::Strong(_)
            | Inline::Subscript(_)
            | Inline::Superscript(_)
            | Inline::Code(..)
            | Inline::Math(MathType::InlineMath, _)
            | Inline::Image(..)
            | Inline::Link(..)
    )
}

fn starts(inline: &Inline) -> Option<char> {
    match inline {
        Inline::Str(text) => text.chars().next(),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => Some(' '),
        _ => None,
    }
}

fn ends(inline: &Inline) -> Option<char> {
    match inline {
        Inline::Str(text) => text.chars().next_back(),
        Inline::Space | Inline::SoftBreak | Inline::LineBreak => Some(' '),
        _ => None,
    }
}

impl Writer<'_> {
    pub(super) fn inlines(&mut self, ils: &[Inline], depth: usize) -> Result<Doc> {
        self.inline_sequence(ils.iter(), depth)
    }

    fn inline_sequence<'i>(
        &mut self,
        ils: impl IntoIterator<Item = &'i Inline>,
        depth: usize,
    ) -> Result<Doc> {
        let mut iter = ils.into_iter();
        self.inline_sequence_dyn(&mut iter, depth)
    }

    #[inline(never)]
    fn inline_sequence_dyn(
        &mut self,
        ils: &mut dyn Iterator<Item = &Inline>,
        depth: usize,
    ) -> Result<Doc> {
        self.check_depth(depth)?;
        let mut docs = Vec::new();
        let mut previous = None;
        for inline in ils {
            if let Some(before) = previous {
                let left = markup(inline)
                    && (markup(before)
                        || ends(before)
                            .is_none_or(|c| !(c.is_whitespace() || "-:/<([{\"'".contains(c))));
                let right = markup(before)
                    && starts(inline)
                        .is_none_or(|c| !(c.is_whitespace() || "-:/>)]}.,;!?\"'".contains(c)));
                let note = markup(before) && matches!(inline, Inline::Note(_));
                if left || right || note {
                    docs.push(literal("\\ "));
                }
            }
            docs.push(self.inline(inline, depth + 1)?);
            previous = Some(inline);
        }
        Ok(hcat(docs))
    }

    fn inline(&mut self, inline: &Inline, depth: usize) -> Result<Doc> {
        Ok(match inline {
            Inline::Str(s) => {
                let text = escape(s);
                literal(if self.options.extensions.contains(Extension::Smart) {
                    escape_smart(&text)
                } else {
                    text
                })
            }
            Inline::Space => space(),
            Inline::SoftBreak if self.options.wrap_text == WrapOption::WrapPreserve => cr(),
            Inline::SoftBreak => space(),
            Inline::LineBreak => cr(),
            Inline::Emph(ils)
            | Inline::Strong(ils)
            | Inline::Underline(ils)
            | Inline::Strikeout(ils)
            | Inline::Subscript(ils)
            | Inline::Superscript(ils)
                if self.in_citation =>
            {
                self.inlines(ils, depth)?
            }
            Inline::Emph(ils) | Inline::Underline(ils) => self.styled(ils, depth, "*")?,
            Inline::Strong(ils) => self.styled(ils, depth, "**")?,
            Inline::Strikeout(ils) => wrap("[STRIKEOUT:", literal(escape(&stringify(ils))), "]"),
            Inline::Subscript(ils) => wrap(":sub:`", literal(escape(&stringify(ils))), "`"),
            Inline::Superscript(ils) => wrap(":sup:`", literal(escape(&stringify(ils))), "`"),
            Inline::Span(b) if b.0.has_class("mark") => {
                wrap(":mark:`", self.inlines(&b.1, depth)?, "`")
            }
            Inline::SmallCaps(ils) => self.inlines(ils, depth)?,
            Inline::Span(b) => {
                let (_, ils) = &**b;
                self.inlines(ils, depth)?
            }
            Inline::Cite(b) => {
                let (_, ils) = &**b;
                let was_in_citation = std::mem::replace(&mut self.in_citation, true);
                let body = self.inlines(ils, depth);
                self.in_citation = was_in_citation;
                body?
            }
            Inline::Quoted(kind, ils) => {
                let smart = self.options.extensions.contains(Extension::Smart);
                let (start, end) = match (kind, smart) {
                    (QuoteType::SingleQuote, true) => ("'", "'"),
                    (QuoteType::DoubleQuote, true) => ("\"", "\""),
                    (QuoteType::SingleQuote, false) => ("‘", "’"),
                    (QuoteType::DoubleQuote, false) => ("“", "”"),
                };
                wrap(start, self.inlines(ils, depth)?, end)
            }
            Inline::Code(b) => {
                let (attr, text) = &**b;
                if let Some(role) = attr
                    .get("role")
                    .filter(|_| attr.has_class("interpreted-text"))
                {
                    literal(crate::concat_slices(&[
                        ":",
                        role,
                        ":`",
                        &(text.replace('`', "\\`")),
                        "`",
                    ]))
                } else if text.contains('`') {
                    literal(crate::concat_slices(&[":literal:`", &escape(text), "`"]))
                } else {
                    literal(crate::concat_slices(&["``", text, "``"]))
                }
            }
            Inline::Math(MathType::InlineMath, s) => {
                literal(crate::concat_slices(&[":math:`", s, "`"]))
            }
            Inline::Math(MathType::DisplayMath, s) => {
                let math = if s.contains('\n') {
                    literal(".. math::").above_blank(nest(3, literal(s)))
                } else {
                    literal(crate::concat_slices(&[".. math:: ", s]))
                };
                blankline() + math + blankline()
            }
            Inline::RawInline(b) if b.0 == "rst" => literal(&b.1),
            Inline::RawInline(b) if b.0 == "tex" || b.0 == "latex" => {
                self.raw_tex = true;
                literal(crate::concat_slices(&[":raw-latex:`", &b.1, "`"]))
            }
            Inline::RawInline(..) => {
                let text =
                    weavon_native::show_inline(inline, self.context.limits.max_nesting_depth);
                self.context.report(LogMessage::InlineNotRendered(text));
                Doc::default()
            }
            Inline::Link(b) => {
                let (_, label, target) = &**b;
                if let [Inline::Image(b)] = label.as_slice() {
                    let (a, alt, image) = &**b;
                    self.image(a, alt, image, Some(&target.url))
                } else {
                    self.link(label, target, depth)?
                }
            }
            Inline::Image(b) => {
                let (a, label, target) = &**b;
                self.image(a, label, target, None)
            }
            Inline::Note(blocks) => {
                let number = self.notes.len() + 1;
                self.check_depth(depth)?;
                self.notes.push((blocks.clone(), depth));
                literal(crate::concat_slices(&[
                    " [",
                    &crate::usize_str(number),
                    "]_",
                ]))
            }
        })
    }

    fn styled(&mut self, ils: &[Inline], depth: usize, mark: &str) -> Result<Doc> {
        if let [Inline::Link(..) | Inline::Image(..)] = ils {
            return self.inlines(ils, depth);
        }
        let mut strong = mark == "**";
        let mut plain = Vec::new();
        let mut stack = vec![(ils.iter(), depth)];
        while let Some((iter, depth)) = stack.last_mut() {
            let Some(inline) = iter.next() else {
                stack.pop();
                continue;
            };
            match inline {
                Inline::Emph(inner) | Inline::Underline(inner) | Inline::Strong(inner) => {
                    self.check_depth(*depth)?;
                    let next = *depth + 1;
                    strong |= matches!(inline, Inline::Strong(_));
                    stack.push((inner.iter(), next));
                }
                _ => plain.push(inline),
            }
        }
        let mark = if strong { "**" } else { "*" };
        let mut docs = Vec::new();
        let mut start = 0;
        for (index, inline) in plain.iter().enumerate() {
            if matches!(inline, Inline::Link(..) | Inline::Image(..)) {
                if start < index {
                    let run = plain.get(start..index).unwrap_or_default();
                    let first = usize::from(matches!(run.first(), Some(Inline::Space)));
                    let end = run.len() - usize::from(matches!(run.last(), Some(Inline::Space)));
                    if first > 0 {
                        docs.push(space());
                    }
                    if first < end {
                        docs.push(wrap(
                            mark,
                            self.inline_sequence(
                                run.get(first..end).unwrap_or_default().iter().copied(),
                                depth,
                            )?,
                            mark,
                        ));
                    }
                    if end > 0 && end < run.len() {
                        docs.push(space());
                    }
                }
                docs.push(self.inline(inline, depth)?);
                start = index + 1;
            }
        }
        if start == 0 {
            return Ok(wrap(mark, self.inline_sequence(plain, depth)?, mark));
        }
        if start < plain.len() {
            if matches!(plain[start], Inline::Space) {
                docs.push(space());
                start += 1;
            }
            if start < plain.len() {
                docs.push(wrap(
                    mark,
                    self.inline_sequence(plain[start..].iter().copied(), depth)?,
                    mark,
                ));
            }
        }
        Ok(hcat(docs))
    }

    fn link(&mut self, label: &[Inline], target: &Target, depth: usize) -> Result<Doc> {
        self.check_depth(depth)?;
        let plain = stringify(label);
        let text = hcat(plain.split_inclusive(' ').map(|part| {
            if let Some(word) = part.strip_suffix(' ') {
                literal(word) + space()
            } else {
                literal(part)
            }
        }));
        let url = &target.url;
        if plain == *url || url.strip_prefix("mailto:") == Some(&plain) {
            return Ok(literal(plain));
        }
        if self.options.reference_links
            && !plain.is_empty()
            && self
                .link_urls
                .iter()
                .find(|(k, _)| k == plain.as_str())
                .is_none_or(|(_, old)| old == url.as_str())
        {
            if !self.link_urls.iter().any(|(k, _)| k == plain.as_str()) {
                self.link_urls.push((plain.into_string(), url.to_string()));
                self.links.push(
                    literal(".. _") + text.clone() + literal(crate::concat_slices(&[": ", url])),
                );
            }
            return Ok(wrap("`", text, "`_"));
        }
        Ok(wrap("`", text, &crate::concat_slices(&[" <", url, ">`__"])))
    }

    fn image(&mut self, a: &Attr, label: &[Inline], target: &Target, link: Option<&str>) -> Doc {
        let image = Image {
            attr: a.clone(),
            url: target.url.to_string(),
            target: link.map(str::to_owned),
        };
        let mut name = stringify(label);
        let generated = name.is_empty()
            || self
                .image_ids
                .iter()
                .find(|(k, _)| k == name.as_str())
                .is_some_and(|(_, old)| *old != image);
        if generated {
            self.image_number += 1;
            name = weavon_core::shared::text_owned(crate::concat_slices(&[
                "image",
                &crate::usize_str(self.image_number),
            ]));
        }
        if generated || !self.image_ids.iter().any(|(k, _)| k == name.as_str()) {
            let definition = literal(crate::concat_slices(&[
                ".. |",
                &name,
                "| image:: ",
                &target.url,
            ]));
            let options = image_options(a, None, None, link);
            self.images.push(definition.above(vcat(options)));
            if let Some((_, slot)) = self.image_ids.iter_mut().find(|(k, _)| k == name.as_str()) {
                *slot = image;
            } else {
                self.image_ids.push((name.to_string(), image));
            }
        }
        wrap("|", literal(name), "|")
    }
}

pub(super) fn image_options(
    a: &Attr,
    figure: Option<&Attr>,
    alt: Option<Doc>,
    link: Option<&str>,
) -> Vec<Doc> {
    let mut out = Vec::new();
    if let Some(f) = figure.filter(|a| !a.id.is_empty()) {
        out.push(literal(crate::concat_slices(&["   name: ", &f.id])));
    }
    if let Some(alt) = alt {
        out.push(literal("   :alt: ") + alt);
    }
    if let Some(f) = figure.filter(|a| !a.classes.is_empty()) {
        out.push(literal(crate::concat_slices(&[
            "   :figclass: ",
            &(f.classes.join(" ")),
        ])));
    }
    if !a.id.is_empty() {
        out.push(literal(crate::concat_slices(&["   :name: ", &a.id])));
    }
    match a.classes.as_slice() {
        [align]
            if matches!(
                align.as_str(),
                "align-top" | "align-middle" | "align-bottom"
            ) =>
        {
            out.push(literal(crate::concat_slices(&[
                "   :align: ",
                weavon_core::shared::str_from(align, 6),
            ])));
        }
        [align]
            if matches!(
                align.as_str(),
                "align-left" | "align-center" | "align-right"
            ) => {}
        classes if !classes.is_empty() => {
            out.push(literal(crate::concat_slices(&[
                "   :class: ",
                &(classes.join(" ")),
            ])));
        }
        _ => {}
    }
    for name in ["width", "height"] {
        if let Some(value) = a.get(name) {
            let value = value
                .strip_suffix('%')
                .and_then(|v| v.parse::<f64>().ok())
                .map_or_else(|| value.into(), |p| format!("{p:?}%"));
            out.push(literal(crate::concat_slices(&["   :", name, ": ", &value])));
        }
    }
    if let Some(link) = link {
        out.push(literal(crate::concat_slices(&["   :target: ", link])));
    }
    out
}
