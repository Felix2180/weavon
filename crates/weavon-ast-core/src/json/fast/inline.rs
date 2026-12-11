//! The decoder of inline lists, inlines and citations.

use super::{
    CLOSE_STR_COMMA_SPACE, COMMA_INLINE_SOFTBREAK, COMMA_INLINE_SPACE, COMPACT_TAG_CONTENT,
    COMPACT_TAG_OPEN, Decoder, INLINE_SOFTBREAK, INLINE_SPACE, INLINE_STR_QUOTE,
};
use crate::json::swar::{
    is_special, special_bits, starts_with_6, starts_with_10, starts_with_13, starts_with_14,
    starts_with_16, starts_with_17, starts_with_18,
};
use crate::{Citation, CitationMode, Inline, MathType, QuoteType, Text};

impl<'a> Decoder<'a> {
    pub(super) fn inlines(&mut self) -> Option<Vec<Inline>> {
        if !self.start()? {
            return Some(Vec::new());
        }
        let mut buffer = self.inline_buffers.pop().unwrap_or_default();
        let can_fast = self.depth < self.limit;
        let bytes = self.bytes;
        let text = self.text;
        let mut pos = self.pos;
        loop {
            if can_fast {
                let tail = bytes.get(pos..)?;
                if starts_with_16(tail, INLINE_STR_QUOTE) {
                    let start = pos + 16;
                    let mut scan = start;
                    let found_end = loop {
                        if let Some((chunk, _)) = bytes[scan..].split_first_chunk::<8>() {
                            let mask = special_bits(u64::from_ne_bytes(*chunk));
                            if mask != 0 {
                                #[cfg(target_endian = "little")]
                                {
                                    break Some(scan + ((mask.trailing_zeros() as usize) >> 3));
                                }
                                #[cfg(not(target_endian = "little"))]
                                {
                                    break chunk
                                        .iter()
                                        .position(|&b| is_special(b))
                                        .map(|i| scan + i);
                                }
                            }
                            scan += 8;
                        } else {
                            break bytes[scan..]
                                .iter()
                                .position(|&b| is_special(b))
                                .map(|i| scan + i);
                        }
                    };
                    let mut fast_done = false;
                    if let Some(end) = found_end
                        && bytes[end] == b'"'
                    {
                        let after = &bytes[end..];
                        if starts_with_16(after, CLOSE_STR_COMMA_SPACE) {
                            let raw = text.get(start..end)?;
                            buffer.push(Inline::Str(Text::new(raw)));
                            buffer.push(Inline::Space);
                            pos = end + 16;
                            match bytes.get(pos) {
                                Some(b',') => {
                                    pos += 1;
                                    continue;
                                }
                                Some(b']') => {
                                    self.pos = pos + 1;
                                    self.depth -= 1;
                                    break;
                                }
                                _ => {
                                    self.pos = pos;
                                    if !self.more(b']')? {
                                        break;
                                    }
                                    pos = self.pos;
                                    continue;
                                }
                            }
                        }
                        if after.get(1) == Some(&b'}') {
                            let raw = text.get(start..end)?;
                            buffer.push(Inline::Str(Text::new(raw)));
                            pos = end + 2;
                            match bytes.get(pos) {
                                Some(b']') => {
                                    self.pos = pos + 1;
                                    self.depth -= 1;
                                    break;
                                }
                                Some(b',') => {
                                    if starts_with_18(&bytes[pos..], COMMA_INLINE_SOFTBREAK) {
                                        pos += 18;
                                        buffer.push(Inline::SoftBreak);
                                    } else {
                                        pos += 1;
                                        continue;
                                    }
                                }
                                _ => {}
                            }
                            fast_done = true;
                        }
                    }
                    if !fast_done {
                        self.pos = pos;
                        self.inline(&mut buffer)?;
                        pos = self.pos;
                        if let Some(after) = bytes.get(pos..) {
                            if starts_with_14(after, COMMA_INLINE_SPACE) {
                                pos += 14;
                                buffer.push(Inline::Space);
                            } else if starts_with_18(after, COMMA_INLINE_SOFTBREAK) {
                                pos += 18;
                                buffer.push(Inline::SoftBreak);
                            }
                        }
                    }
                } else if starts_with_13(tail, INLINE_SPACE) {
                    pos += 13;
                    buffer.push(Inline::Space);
                } else if starts_with_17(tail, INLINE_SOFTBREAK) {
                    pos += 17;
                    buffer.push(Inline::SoftBreak);
                } else {
                    self.pos = pos;
                    self.inline(&mut buffer)?;
                    pos = self.pos;
                }
            } else {
                self.pos = pos;
                self.inline(&mut buffer)?;
                pos = self.pos;
            }
            match bytes.get(pos) {
                Some(b',') => pos += 1,
                Some(b']') => {
                    self.pos = pos + 1;
                    self.depth -= 1;
                    break;
                }
                _ => {
                    self.pos = pos;
                    if !self.more(b']')? {
                        break;
                    }
                    pos = self.pos;
                }
            }
        }
        let mut out = Vec::with_capacity(buffer.len());
        out.append(&mut buffer);
        self.inline_buffers.push(buffer);
        Some(out)
    }

    /// Reads an inline and puts it at the end of `out`. The value goes
    /// directly into `out`, because a return value of this size costs copies.
    fn inline(&mut self, out: &mut Vec<Inline>) -> Option<()> {
        if self.depth < self.limit
            && let Some(tail) = self.bytes.get(self.pos..)
            && starts_with_6(tail, COMPACT_TAG_OPEN)
        {
            let rest = &tail[6..];
            match rest.first().copied() {
                Some(b'S') => {
                    if starts_with_10(rest, br#"Span","c":"#) {
                        self.pos += 16;
                        self.depth += 1;
                        let (attr, inlines) = self.attr_inlines()?;
                        out.push(Inline::span(attr, inlines));
                        return self.end();
                    }
                    if rest.len() >= 12
                        && starts_with_6(rest, b"Strong")
                        && starts_with_6(&rest[6..], COMPACT_TAG_CONTENT)
                    {
                        self.pos += 18;
                        self.depth += 1;
                        out.push(Inline::Strong(self.inlines()?));
                        return self.end();
                    }
                    if rest.len() >= 9
                        && &rest[..3] == b"Str"
                        && starts_with_6(&rest[3..], COMPACT_TAG_CONTENT)
                    {
                        self.pos += 15;
                        self.depth += 1;
                        out.push(Inline::Str(self.text()?));
                        return self.end();
                    }
                }
                Some(b'E') if starts_with_10(rest, br#"Emph","c":"#) => {
                    self.pos += 16;
                    self.depth += 1;
                    out.push(Inline::Emph(self.inlines()?));
                    return self.end();
                }
                Some(b'C') if starts_with_10(rest, br#"Code","c":"#) => {
                    self.pos += 16;
                    self.depth += 1;
                    let (attr, text) = self.attr_text()?;
                    out.push(Inline::code(attr, text));
                    return self.end();
                }
                Some(b'L') if starts_with_10(rest, br#"Link","c":"#) => {
                    self.pos += 16;
                    self.depth += 1;
                    let (attr, inlines, target) = self.link()?;
                    out.push(Inline::link(attr, inlines, target));
                    return self.end();
                }
                Some(b'M') if starts_with_10(rest, br#"Math","c":"#) => {
                    self.pos += 16;
                    self.depth += 1;
                    self.open(b'[')?;
                    let kind = match self.bare()?.as_bytes() {
                        b"DisplayMath" => MathType::DisplayMath,
                        b"InlineMath" => MathType::InlineMath,
                        _ => return None,
                    };
                    self.comma()?;
                    let text = self.text()?;
                    self.close(b']')?;
                    out.push(Inline::Math(kind, text));
                    return self.end();
                }
                Some(b'N') if starts_with_10(rest, br#"Note","c":"#) => {
                    self.pos += 16;
                    self.depth += 1;
                    out.push(Inline::Note(self.blocks()?));
                    return self.end();
                }
                _ => {}
            }
        }
        let (name, content) = self.tag()?;
        if !content {
            out.push(match name.as_bytes() {
                b"Space" => Inline::Space,
                b"SoftBreak" => Inline::SoftBreak,
                b"LineBreak" => Inline::LineBreak,
                _ => return None,
            });
            return Some(());
        }
        match name.as_bytes() {
            b"Str" => out.push(Inline::Str(self.text()?)),
            b"Emph" => out.push(Inline::Emph(self.inlines()?)),
            b"Underline" => out.push(Inline::Underline(self.inlines()?)),
            b"Strong" => out.push(Inline::Strong(self.inlines()?)),
            b"Strikeout" => out.push(Inline::Strikeout(self.inlines()?)),
            b"Superscript" => out.push(Inline::Superscript(self.inlines()?)),
            b"Subscript" => out.push(Inline::Subscript(self.inlines()?)),
            b"SmallCaps" => out.push(Inline::SmallCaps(self.inlines()?)),
            b"Quoted" => {
                self.open(b'[')?;
                let kind = match self.bare()?.as_bytes() {
                    b"SingleQuote" => QuoteType::SingleQuote,
                    b"DoubleQuote" => QuoteType::DoubleQuote,
                    _ => return None,
                };
                self.comma()?;
                let inlines = self.inlines()?;
                self.close(b']')?;
                out.push(Inline::Quoted(kind, inlines));
            }
            b"Cite" => {
                self.open(b'[')?;
                let citations = self.list(Self::citation)?;
                self.comma()?;
                let inlines = self.inlines()?;
                self.close(b']')?;
                out.push(Inline::cite(citations, inlines));
            }
            b"Code" => {
                let (attr, text) = self.attr_text()?;
                out.push(Inline::code(attr, text));
            }
            b"Math" => {
                self.open(b'[')?;
                let kind = match self.bare()?.as_bytes() {
                    b"DisplayMath" => MathType::DisplayMath,
                    b"InlineMath" => MathType::InlineMath,
                    _ => return None,
                };
                self.comma()?;
                let text = self.text()?;
                self.close(b']')?;
                out.push(Inline::Math(kind, text));
            }
            b"RawInline" => {
                let (format, text) = self.format_text()?;
                out.push(Inline::raw_inline(format, text));
            }
            b"Link" => {
                let (attr, inlines, target) = self.link()?;
                out.push(Inline::link(attr, inlines, target));
            }
            b"Image" => {
                let (attr, inlines, target) = self.link()?;
                out.push(Inline::image(attr, inlines, target));
            }
            b"Note" => out.push(Inline::Note(self.blocks()?)),
            b"Span" => {
                let (attr, inlines) = self.attr_inlines()?;
                out.push(Inline::span(attr, inlines));
            }
            _ => return None,
        }
        self.end()
    }

    /// Reads a record `Citation`: each of the six keys one time, in any order.
    fn citation(&mut self) -> Option<Citation> {
        self.open(b'{')?;
        if let Some(tail) = self.bytes.get(self.pos..)
            && starts_with_13(tail, br#""citationId":"#)
        {
            self.pos += 13;
            let id = self.text()?;
            self.word(br#","citationPrefix":"#)?;
            let prefix = self.inlines()?;
            self.word(br#","citationSuffix":"#)?;
            let suffix = self.inlines()?;
            self.word(br#","citationMode":"#)?;
            let mode = match &*self.bare()? {
                "AuthorInText" => CitationMode::AuthorInText,
                "SuppressAuthor" => CitationMode::SuppressAuthor,
                "NormalCitation" => CitationMode::NormalCitation,
                _ => return None,
            };
            self.word(br#","citationNoteNum":"#)?;
            let note_num = self.int()?;
            self.word(br#","citationHash":"#)?;
            let hash = self.int()?;
            self.close(b'}')?;
            return Some(Citation {
                id,
                prefix,
                suffix,
                mode,
                note_num,
                hash,
            });
        }
        let (mut id, mut prefix, mut suffix) = (None, None, None);
        let (mut mode, mut note_num, mut hash) = (None, None, None);
        loop {
            let key = self.string()?;
            self.byte(b':')?;
            match &*key {
                "citationId" if id.is_none() => id = Some(self.text()?),
                "citationPrefix" if prefix.is_none() => prefix = Some(self.inlines()?),
                "citationSuffix" if suffix.is_none() => suffix = Some(self.inlines()?),
                "citationMode" if mode.is_none() => {
                    mode = Some(match &*self.bare()? {
                        "AuthorInText" => CitationMode::AuthorInText,
                        "SuppressAuthor" => CitationMode::SuppressAuthor,
                        "NormalCitation" => CitationMode::NormalCitation,
                        _ => return None,
                    });
                }
                "citationNoteNum" if note_num.is_none() => note_num = Some(self.int()?),
                "citationHash" if hash.is_none() => hash = Some(self.int()?),
                _ => return None,
            }
            if !self.more(b'}')? {
                break;
            }
        }
        Some(Citation {
            id: id?,
            prefix: prefix?,
            suffix: suffix?,
            mode: mode?,
            note_num: note_num?,
            hash: hash?,
        })
    }
}
