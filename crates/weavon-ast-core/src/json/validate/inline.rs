//! The validator of inline lists, inlines and citations.

use super::{
    CLOSE_STR_COMMA_SPACE, COMMA_INLINE_SOFTBREAK, COMMA_INLINE_SPACE, INLINE_SOFTBREAK,
    INLINE_SPACE, INLINE_STR_QUOTE, TAG_CONTENT, TAG_OPEN, Validator,
};
use crate::json::swar::{
    HIGHS, is_special, special_bits, starts_with_6, starts_with_10, starts_with_13, starts_with_14,
    starts_with_16, starts_with_17, starts_with_18,
};

impl<'a> Validator<'a> {
    pub(super) fn inlines(&mut self) -> bool {
        if !self.open(b'[') {
            return false;
        }
        if self.eat(b']') {
            self.depth -= 1;
            return true;
        }
        let can_leaf = self.depth < self.limit;
        let bytes = self.bytes;
        let list_start = self.pos;
        let mut pos = list_start;
        let mut any_non_ascii = 0u64;
        loop {
            if can_leaf {
                let tail = &bytes[pos..];
                if starts_with_16(tail, INLINE_STR_QUOTE) {
                    pos += 16;
                    let start = pos;
                    let end = loop {
                        if let Some((chunk, _)) = bytes[pos..].split_first_chunk::<8>() {
                            let word = u64::from_ne_bytes(*chunk);
                            any_non_ascii |= word & HIGHS;
                            let mask = special_bits(word);
                            if mask != 0 {
                                #[cfg(target_endian = "little")]
                                {
                                    break pos + ((mask.trailing_zeros() as usize) >> 3);
                                }
                                #[cfg(not(target_endian = "little"))]
                                {
                                    let Some(rel) = chunk.iter().position(|&b| is_special(b))
                                    else {
                                        return false;
                                    };
                                    break pos + rel;
                                }
                            }
                            pos += 8;
                        } else {
                            let mut found = None;
                            for (i, &b) in bytes[pos..].iter().enumerate() {
                                if is_special(b) {
                                    found = Some(pos + i);
                                    break;
                                }
                                any_non_ascii |= u64::from(b & 0x80);
                            }
                            match found {
                                Some(idx) => break idx,
                                None => return false,
                            }
                        }
                    };
                    let special = bytes[end];
                    if special == b'"' {
                        let after = &bytes[end..];
                        if starts_with_16(after, CLOSE_STR_COMMA_SPACE) {
                            pos = end + 16;
                            match bytes.get(pos) {
                                Some(b',') => {
                                    pos += 1;
                                    continue;
                                }
                                Some(b']') => {
                                    self.pos = pos + 1;
                                    self.depth -= 1;
                                    return any_non_ascii == 0
                                        || std::str::from_utf8(&bytes[list_start..self.pos])
                                            .is_ok();
                                }
                                _ => return false,
                            }
                        }
                        if after.get(1) == Some(&b'}') {
                            pos = end + 2;
                            match bytes.get(pos) {
                                Some(b']') => {
                                    self.pos = pos + 1;
                                    self.depth -= 1;
                                    return any_non_ascii == 0
                                        || std::str::from_utf8(&bytes[list_start..self.pos])
                                            .is_ok();
                                }
                                Some(b',') => {
                                    if starts_with_18(&bytes[pos..], COMMA_INLINE_SOFTBREAK) {
                                        pos += 18;
                                    } else {
                                        pos += 1;
                                        continue;
                                    }
                                }
                                _ => return false,
                            }
                        } else {
                            return false;
                        }
                    } else if special == b'\\' {
                        if any_non_ascii != 0 && std::str::from_utf8(&bytes[start..end]).is_err() {
                            return false;
                        }
                        self.pos = end;
                        if !self.skip_canonical_escape(end)
                            || !self.skip_canonical_string_body()
                            || !self.eat(b'}')
                        {
                            return false;
                        }
                        pos = self.pos;
                        let after = &bytes[pos..];
                        if starts_with_14(after, COMMA_INLINE_SPACE) {
                            pos += 14;
                        } else if starts_with_18(after, COMMA_INLINE_SOFTBREAK) {
                            pos += 18;
                        }
                    } else {
                        return false;
                    }
                } else if starts_with_13(tail, INLINE_SPACE) {
                    pos += 13;
                } else if starts_with_17(tail, INLINE_SOFTBREAK) {
                    pos += 17;
                } else {
                    self.pos = pos;
                    if !self.inline() {
                        return false;
                    }
                    pos = self.pos;
                }
            } else {
                self.pos = pos;
                if !self.inline() {
                    return false;
                }
                pos = self.pos;
            }
            match bytes.get(pos) {
                Some(b',') => pos += 1,
                Some(b']') => {
                    self.pos = pos + 1;
                    self.depth -= 1;
                    return any_non_ascii == 0
                        || std::str::from_utf8(&bytes[list_start..self.pos]).is_ok();
                }
                _ => return false,
            }
        }
    }

    fn inline(&mut self) -> bool {
        let Some(tail) = self.bytes.get(self.pos..) else {
            return false;
        };
        if self.depth >= self.limit || !starts_with_6(tail, TAG_OPEN) {
            return false;
        }
        let rest = &tail[6..];
        match rest.first().copied() {
            Some(b'E') if starts_with_10(rest, br#"Emph","c":"#) => {
                self.pos += 16;
                self.depth += 1;
                return self.inlines() && self.close(b'}');
            }
            Some(b'S') => {
                if starts_with_10(rest, br#"Span","c":"#) {
                    self.pos += 16;
                    self.depth += 1;
                    return self.attr_inlines() && self.close(b'}');
                }
                if rest.len() >= 12
                    && starts_with_6(rest, b"Strong")
                    && starts_with_6(&rest[6..], TAG_CONTENT)
                {
                    self.pos += 18;
                    self.depth += 1;
                    return self.inlines() && self.close(b'}');
                }
            }
            Some(b'C') if starts_with_10(rest, br#"Code","c":"#) => {
                self.pos += 16;
                self.depth += 1;
                return self.attr_text() && self.close(b'}');
            }
            Some(b'L') if starts_with_10(rest, br#"Link","c":"#) => {
                self.pos += 16;
                self.depth += 1;
                return self.link() && self.close(b'}');
            }
            Some(b'M') if starts_with_10(rest, br#"Math","c":"#) => {
                self.pos += 16;
                self.depth += 1;
                let ok = self.open(b'[')
                    && matches!(self.bare_tag(), Some(b"DisplayMath" | b"InlineMath"))
                    && self.eat(b',')
                    && self.skip_canonical_string()
                    && self.close(b']');
                return ok && self.close(b'}');
            }
            Some(b'N') if starts_with_10(rest, br#"Note","c":"#) => {
                self.pos += 16;
                self.depth += 1;
                return self.blocks() && self.close(b'}');
            }
            _ => {}
        }
        let Some((name, content)) = self.read_tag() else {
            return false;
        };
        if !content {
            return matches!(name, b"Space" | b"SoftBreak" | b"LineBreak");
        }
        let ok = match name {
            b"Str" => self.skip_canonical_string(),
            b"Emph" | b"Underline" | b"Strong" | b"Strikeout" | b"Superscript" | b"Subscript"
            | b"SmallCaps" => self.inlines(),
            b"Quoted" => {
                self.open(b'[')
                    && matches!(self.bare_tag(), Some(b"SingleQuote" | b"DoubleQuote"))
                    && self.eat(b',')
                    && self.inlines()
                    && self.close(b']')
            }
            b"Cite" => {
                self.open(b'[')
                    && self.list(Self::citation)
                    && self.eat(b',')
                    && self.inlines()
                    && self.close(b']')
            }
            b"Code" => self.attr_text(),
            b"Math" => {
                self.open(b'[')
                    && matches!(self.bare_tag(), Some(b"DisplayMath" | b"InlineMath"))
                    && self.eat(b',')
                    && self.skip_canonical_string()
                    && self.close(b']')
            }
            b"RawInline" => self.pair(),
            b"Link" | b"Image" => self.link(),
            b"Note" => self.blocks(),
            b"Span" => self.attr_inlines(),
            _ => false,
        };
        ok && self.close(b'}')
    }

    fn citation(&mut self) -> bool {
        self.open(b'{')
            && self.eat_bytes(br#""citationId":"#)
            && self.skip_canonical_string()
            && self.eat_bytes(br#","citationPrefix":"#)
            && self.inlines()
            && self.eat_bytes(br#","citationSuffix":"#)
            && self.inlines()
            && self.eat_bytes(br#","citationMode":"#)
            && matches!(
                self.bare_tag(),
                Some(b"AuthorInText" | b"SuppressAuthor" | b"NormalCitation")
            )
            && self.eat_bytes(br#","citationNoteNum":"#)
            && self.skip_canonical_int()
            && self.eat_bytes(br#","citationHash":"#)
            && self.skip_canonical_int()
            && self.close(b'}')
    }
}
