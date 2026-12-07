//! Single-pass, allocation-free validator for canonical Pandoc AST JSON.
//!
//! When [`is_canonical_pandoc_json`] returns `true`, the input bytes are
//! guaranteed to be valid UTF-8 whose `from_json_with_limit` decode followed
//! by `to_json` encode produces the exact same bytes. Any non-canonical or
//! invalid input returns `false` so the caller can fall back to the normal
//! decode+encode path, preserving exact normalization and error messages.

use std::borrow::Cow;

use super::decimal::Decimal;
use super::haskell::show_double;
use super::swar::{
    HIGHS, find_special_utf8, is_special, special_bits, starts_with_6, starts_with_10,
    starts_with_13, starts_with_14, starts_with_16, starts_with_17, starts_with_18,
};
use super::unescape::unescape;
use crate::API_VERSION;

/// Recursion depth cap, matching `fast.rs` so validation stays stack-safe.
const MAX_DEPTH: usize = 128;

const CANONICAL_HEADER: &[u8] = br#"{"pandoc-api-version":[1,23,1,2],"meta":"#;
const _: () = assert!(
    API_VERSION[0] == 1 && API_VERSION[1] == 23 && API_VERSION[2] == 1 && API_VERSION[3] == 2
);

const EMPTY_ATTR: &[u8; 10] = br#"["",[],[]]"#;
const INLINE_STR_QUOTE: &[u8; 16] = br#"{"t":"Str","c":""#;
const CLOSE_STR_COMMA_SPACE: &[u8; 16] = br#""},{"t":"Space"}"#;
const INLINE_SPACE: &[u8; 13] = br#"{"t":"Space"}"#;
const INLINE_SOFTBREAK: &[u8; 17] = br#"{"t":"SoftBreak"}"#;
const COMMA_INLINE_SPACE: &[u8; 14] = br#",{"t":"Space"}"#;
const COMMA_INLINE_SOFTBREAK: &[u8; 18] = br#",{"t":"SoftBreak"}"#;
const BLOCK_PARA: &[u8; 16] = br#"{"t":"Para","c":"#;
const BLOCK_PLAIN: &[u8; 17] = br#"{"t":"Plain","c":"#;
const TAG_OPEN: &[u8; 6] = br#"{"t":""#;
const TAG_CONTENT: &[u8; 6] = br#"","c":"#;
const ROW_FAST_OPEN: &[u8; 13] = br#"[["",[],[]],["#;
const CELL_FAST_P1: &[u8; 16] = br#"[["",[],[]],{"t""#;
const CELL_FAST_P2: &[u8; 16] = br#":"AlignDefault"}"#;
const CELL_FAST_P3: &[u8; 6] = br#"},1,1,"#;
const CELL_PLAIN_OPEN: &[u8; 18] = br#"[{"t":"Plain","c":"#;

/// Returns `true` when `bytes` is a complete, canonical Pandoc AST JSON
/// document within `max_depth` whose decode-then-encode output is guaranteed
/// byte-for-byte identical to `bytes`.
///
/// No leading BOM, no extraneous whitespace, and no trailing bytes (including
/// trailing newlines) are accepted; callers with an optional single trailing
/// `\n` should strip it before calling.
pub fn is_canonical_pandoc_json(bytes: &[u8], max_depth: usize) -> bool {
    let limit = max_depth.min(MAX_DEPTH);
    if limit < 2 || !bytes.starts_with(CANONICAL_HEADER) {
        return false;
    }
    let mut validator = Validator {
        bytes,
        pos: CANONICAL_HEADER.len(),
        depth: 1,
        limit,
    };
    validator.meta_map()
        && validator.eat_bytes(br#","blocks":"#)
        && validator.blocks()
        && validator.close(b'}')
        && validator.pos == bytes.len()
}

struct Validator<'a> {
    bytes: &'a [u8],
    pos: usize,
    depth: usize,
    limit: usize,
}

impl<'a> Validator<'a> {
    #[inline]
    fn eat(&mut self, byte: u8) -> bool {
        if self.bytes.get(self.pos) == Some(&byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_bytes(&mut self, lit: &[u8]) -> bool {
        if self
            .bytes
            .get(self.pos..)
            .is_some_and(|tail| tail.starts_with(lit))
        {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn open(&mut self, byte: u8) -> bool {
        if self.depth >= self.limit || self.bytes.get(self.pos) != Some(&byte) {
            return false;
        }
        self.pos += 1;
        self.depth += 1;
        true
    }

    fn close(&mut self, byte: u8) -> bool {
        if self.bytes.get(self.pos) != Some(&byte) {
            return false;
        }
        self.pos += 1;
        self.depth -= 1;
        true
    }

    /// Validates a JSON string literal whose bytes match `encode::write_string`
    /// verbatim: only `\"`, `\\`, `\n`, `\r`, `\t`, and lowercase `\u00xx`
    /// for other control bytes `< 0x20`.
    fn skip_canonical_string(&mut self) -> bool {
        self.eat(b'"') && self.skip_canonical_string_body()
    }

    #[inline]
    fn skip_canonical_string_body(&mut self) -> bool {
        loop {
            let start = self.pos;
            let Some((idx, non_ascii)) = find_special_utf8(self.bytes, start) else {
                return false;
            };
            if non_ascii && std::str::from_utf8(&self.bytes[start..idx]).is_err() {
                return false;
            }
            match self.bytes[idx] {
                b'"' => {
                    self.pos = idx + 1;
                    return true;
                }
                b'\\' => {
                    if !self.skip_canonical_escape(idx) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn skip_canonical_escape(&mut self, backslash_pos: usize) -> bool {
        match self.bytes.get(backslash_pos + 1).copied() {
            Some(b'"' | b'\\' | b'n' | b'r' | b't') => {
                self.pos = backslash_pos + 2;
                true
            }
            Some(b'u') => {
                let Some(&[b'0', b'0', h1, h2]) =
                    self.bytes.get(backslash_pos + 2..backslash_pos + 6)
                else {
                    return false;
                };
                let valid_h1 = h1 == b'0' || h1 == b'1';
                let valid_h2 = matches!(h2, b'0'..=b'9' | b'a'..=b'f');
                let short_escape = h1 == b'0' && matches!(h2, b'9' | b'a' | b'd');
                if valid_h1 && valid_h2 && !short_escape {
                    self.pos = backslash_pos + 6;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Validates a canonical `MetaMap` key and returns its decoded value for
    /// strictly ascending order comparison (zero allocation when unescaped).
    fn read_canonical_key(&mut self) -> Option<Cow<'a, str>> {
        if !self.eat(b'"') {
            return None;
        }
        let start = self.pos;
        let (idx, _) = find_special_utf8(self.bytes, start)?;
        match self.bytes[idx] {
            b'"' => {
                self.pos = idx + 1;
                std::str::from_utf8(&self.bytes[start..idx])
                    .ok()
                    .map(Cow::Borrowed)
            }
            b'\\' => {
                if std::str::from_utf8(&self.bytes[start..idx]).is_err()
                    || !self.skip_canonical_escape(idx)
                    || !self.skip_canonical_string_body()
                {
                    return None;
                }
                let raw = std::str::from_utf8(&self.bytes[start..self.pos - 1]).ok()?;
                unescape(raw).map(|t| Cow::Owned(t.into_string()))
            }
            _ => None,
        }
    }

    /// Validates a canonical `i64` literal as emitted by `encode.rs`.
    #[inline]
    fn skip_canonical_int(&mut self) -> bool {
        if let Some(&b) = self.bytes.get(self.pos)
            && b.is_ascii_digit()
            && matches!(self.bytes.get(self.pos + 1), Some(b',' | b']' | b'}'))
        {
            self.pos += 1;
            return true;
        }
        self.skip_canonical_int_slow()
    }

    #[cold]
    #[inline(never)]
    fn skip_canonical_int_slow(&mut self) -> bool {
        let neg = self.eat(b'-');
        let start = self.pos;
        match self.bytes.get(self.pos).copied() {
            Some(b'0') => {
                if neg {
                    return false;
                }
                self.pos += 1;
                !self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit)
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    self.pos += 1;
                }
                let digits = &self.bytes[start..self.pos];
                if digits.len() < 19 {
                    true
                } else if digits.len() == 19 {
                    let max: &[u8] = if neg {
                        b"9223372036854775808"
                    } else {
                        b"9223372036854775807"
                    };
                    digits <= max
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Validates a canonical `f64` literal (`ColWidth`) as emitted by `encode.rs`.
    fn skip_canonical_double(&mut self) -> bool {
        if self.eat_bytes(b"null") || self.eat_bytes(br#""+inf""#) || self.eat_bytes(br#""-inf""#) {
            return true;
        }
        let start = self.pos;
        let _ = self.eat(b'-');
        match self.bytes.get(self.pos).copied() {
            Some(b'0') => {
                self.pos += 1;
                if self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    return false;
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    self.pos += 1;
                }
            }
            _ => return false,
        }
        if self.eat(b'.') {
            if !self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                return false;
            }
            while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
        }
        if self.eat(b'e') || self.eat(b'E') {
            let _ = self.eat(b'+') || self.eat(b'-');
            if !self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                return false;
            }
            while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
        }
        let Ok(tok) = std::str::from_utf8(&self.bytes[start..self.pos]) else {
            return false;
        };
        let val = Decimal::parse(tok).to_f64();
        val.is_finite() && show_double(val) == tok
    }

    /// Reads `{"t":"NAME"}` or `{"t":"NAME","c":`.
    /// When the second tuple item is `true`, `self.depth` has been incremented
    /// and the caller must finish with `self.close(b'}')`.
    #[inline]
    fn read_tag(&mut self) -> Option<(&'a [u8], bool)> {
        let tail = self.bytes.get(self.pos..)?;
        if self.depth >= self.limit || !starts_with_6(tail, TAG_OPEN) {
            return None;
        }
        let start = self.pos + 6;
        let (end, _) = find_special_utf8(self.bytes, start)?;
        let after = self.bytes.get(end..)?;
        if after.len() >= 2 && after[0] == b'"' && after[1] == b'}' {
            self.pos = end + 2;
            Some((&self.bytes[start..end], false))
        } else if starts_with_6(after, TAG_CONTENT) {
            self.pos = end + 6;
            self.depth += 1;
            Some((&self.bytes[start..end], true))
        } else {
            None
        }
    }

    fn bare_tag(&mut self) -> Option<&'a [u8]> {
        match self.read_tag()? {
            (name, false) => Some(name),
            (_, true) => None,
        }
    }

    fn list(&mut self, item: fn(&mut Self) -> bool) -> bool {
        if !self.open(b'[') {
            return false;
        }
        if self.eat(b']') {
            self.depth -= 1;
            return true;
        }
        loop {
            if !item(self) {
                return false;
            }
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn pair(&mut self) -> bool {
        self.open(b'[')
            && self.skip_canonical_string()
            && self.eat(b',')
            && self.skip_canonical_string()
            && self.close(b']')
    }

    fn attr(&mut self) -> bool {
        if self.depth + 2 <= self.limit
            && self
                .bytes
                .get(self.pos..)
                .is_some_and(|tail| starts_with_10(tail, EMPTY_ATTR))
        {
            self.pos += 10;
            return true;
        }
        self.open(b'[')
            && self.skip_canonical_string()
            && self.eat(b',')
            && self.list(Self::skip_canonical_string)
            && self.eat(b',')
            && self.list(Self::pair)
            && self.close(b']')
    }

    fn attr_text(&mut self) -> bool {
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.skip_canonical_string()
            && self.close(b']')
    }

    fn attr_inlines(&mut self) -> bool {
        self.open(b'[') && self.attr() && self.eat(b',') && self.inlines() && self.close(b']')
    }

    fn attr_blocks(&mut self) -> bool {
        self.open(b'[') && self.attr() && self.eat(b',') && self.blocks() && self.close(b']')
    }

    fn link(&mut self) -> bool {
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.inlines()
            && self.eat(b',')
            && self.pair()
            && self.close(b']')
    }

    fn inlines(&mut self) -> bool {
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

    fn blocks(&mut self) -> bool {
        if !self.open(b'[') {
            return false;
        }
        if self.eat(b']') {
            self.depth -= 1;
            return true;
        }
        let can_fast = self.depth < self.limit;
        loop {
            let matched = if can_fast {
                let tail = &self.bytes[self.pos..];
                if starts_with_16(tail, BLOCK_PARA) {
                    self.pos += 16;
                    true
                } else if starts_with_17(tail, BLOCK_PLAIN) {
                    self.pos += 17;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if matched {
                self.depth += 1;
                if !self.inlines() || !self.close(b'}') {
                    return false;
                }
            } else if !self.block() {
                return false;
            }
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn block(&mut self) -> bool {
        let Some(tail) = self.bytes.get(self.pos..) else {
            return false;
        };
        if self.depth >= self.limit || !starts_with_6(tail, TAG_OPEN) {
            return false;
        }
        let rest = &tail[6..];
        match rest.first().copied() {
            Some(b'H')
                if rest.len() >= 12
                    && starts_with_6(rest, b"Header")
                    && starts_with_6(&rest[6..], TAG_CONTENT) =>
            {
                self.pos += 18;
                self.depth += 1;
                let ok = self.open(b'[')
                    && self.skip_canonical_int()
                    && self.eat(b',')
                    && self.attr()
                    && self.eat(b',')
                    && self.inlines()
                    && self.close(b']');
                return ok && self.close(b'}');
            }
            Some(b'B') if starts_with_16(rest, br#"BulletList","c":"#) => {
                self.pos += 22;
                self.depth += 1;
                return self.list(Self::blocks) && self.close(b'}');
            }
            Some(b'D')
                if rest.len() >= 9
                    && &rest[..3] == b"Div"
                    && starts_with_6(&rest[3..], TAG_CONTENT) =>
            {
                self.pos += 15;
                self.depth += 1;
                return self.attr_blocks() && self.close(b'}');
            }
            Some(b'T')
                if rest.len() >= 11
                    && &rest[..5] == b"Table"
                    && starts_with_6(&rest[5..], TAG_CONTENT) =>
            {
                self.pos += 17;
                self.depth += 1;
                return self.table() && self.close(b'}');
            }
            Some(b'C')
                if rest.len() >= 15
                    && starts_with_10(rest, br#"CodeBlock""#)
                    && starts_with_6(&rest[9..], TAG_CONTENT) =>
            {
                self.pos += 21;
                self.depth += 1;
                return self.attr_text() && self.close(b'}');
            }
            _ => {}
        }
        let Some((name, content)) = self.read_tag() else {
            return false;
        };
        if !content {
            return name == b"HorizontalRule";
        }
        let ok = match name {
            b"Plain" | b"Para" => self.inlines(),
            b"LineBlock" => self.list(Self::inlines),
            b"CodeBlock" => self.attr_text(),
            b"RawBlock" => self.pair(),
            b"BlockQuote" => self.blocks(),
            b"OrderedList" => {
                self.open(b'[')
                    && self.list_attributes()
                    && self.eat(b',')
                    && self.list(Self::blocks)
                    && self.close(b']')
            }
            b"BulletList" => self.list(Self::blocks),
            b"DefinitionList" => self.list(Self::definition),
            b"Header" => {
                self.open(b'[')
                    && self.skip_canonical_int()
                    && self.eat(b',')
                    && self.attr()
                    && self.eat(b',')
                    && self.inlines()
                    && self.close(b']')
            }
            b"Table" => self.table(),
            b"Figure" => {
                self.open(b'[')
                    && self.attr()
                    && self.eat(b',')
                    && self.caption()
                    && self.eat(b',')
                    && self.blocks()
                    && self.close(b']')
            }
            b"Div" => self.attr_blocks(),
            _ => false,
        };
        ok && self.close(b'}')
    }

    fn definition(&mut self) -> bool {
        self.open(b'[')
            && self.inlines()
            && self.eat(b',')
            && self.list(Self::blocks)
            && self.close(b']')
    }

    fn list_attributes(&mut self) -> bool {
        self.open(b'[')
            && self.skip_canonical_int()
            && self.eat(b',')
            && matches!(
                self.bare_tag(),
                Some(
                    b"DefaultStyle"
                        | b"Example"
                        | b"Decimal"
                        | b"LowerRoman"
                        | b"UpperRoman"
                        | b"LowerAlpha"
                        | b"UpperAlpha"
                )
            )
            && self.eat(b',')
            && matches!(
                self.bare_tag(),
                Some(b"DefaultDelim" | b"Period" | b"OneParen" | b"TwoParens")
            )
            && self.close(b']')
    }

    fn caption(&mut self) -> bool {
        self.open(b'[')
            && (self.eat_bytes(b"null") || self.inlines())
            && self.eat(b',')
            && self.blocks()
            && self.close(b']')
    }

    fn alignment(&mut self) -> bool {
        let Some(tail) = self.bytes.get(self.pos..) else {
            return false;
        };
        if self.depth >= self.limit {
            return false;
        }
        if starts_with_16(tail, br#"{"t":"AlignDefau"#) && tail.get(16..20) == Some(b"lt\"}") {
            self.pos += 20;
            return true;
        }
        if starts_with_17(tail, br#"{"t":"AlignLeft"}"#) {
            self.pos += 17;
            return true;
        }
        if starts_with_18(tail, br#"{"t":"AlignRight"}"#) {
            self.pos += 18;
            return true;
        }
        if starts_with_16(tail, br#"{"t":"AlignCente"#) && tail.get(16..19) == Some(b"r\"}") {
            self.pos += 19;
            return true;
        }
        false
    }

    fn col_spec(&mut self) -> bool {
        if !self.open(b'[') || !self.alignment() || !self.eat(b',') {
            return false;
        }
        let width_ok = if let Some(tail) = self.bytes.get(self.pos..)
            && self.depth < self.limit
            && starts_with_16(tail, br#"{"t":"ColWidthDe"#)
            && tail.get(16..23) == Some(b"fault\"}")
        {
            self.pos += 23;
            true
        } else if let Some(tail) = self.bytes.get(self.pos..)
            && self.depth < self.limit
            && starts_with_16(tail, br#"{"t":"ColWidth","#)
            && tail.get(16..20) == Some(b"\"c\":")
        {
            self.pos += 20;
            self.depth += 1;
            self.skip_canonical_double() && self.close(b'}')
        } else {
            false
        };
        width_ok && self.close(b']')
    }

    fn table(&mut self) -> bool {
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.caption()
            && self.eat(b',')
            && self.list(Self::col_spec)
            && self.eat(b',')
            && self.attr_rows()
            && self.eat(b',')
            && self.list(Self::table_body)
            && self.eat(b',')
            && self.attr_rows()
            && self.close(b']')
    }

    fn attr_rows(&mut self) -> bool {
        self.open(b'[') && self.attr() && self.eat(b',') && self.list(Self::row) && self.close(b']')
    }

    fn table_body(&mut self) -> bool {
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.skip_canonical_int()
            && self.eat(b',')
            && self.list(Self::row)
            && self.eat(b',')
            && self.list(Self::row)
            && self.close(b']')
    }

    fn row(&mut self) -> bool {
        if self.depth + 3 <= self.limit
            && self
                .bytes
                .get(self.pos..)
                .is_some_and(|tail| starts_with_13(tail, ROW_FAST_OPEN))
        {
            self.pos += 13;
            self.depth += 2;
            if self.eat(b']') {
                self.depth -= 1;
                return self.close(b']');
            }
            loop {
                if !self.cell() {
                    return false;
                }
                match self.bytes.get(self.pos) {
                    Some(b',') => self.pos += 1,
                    Some(b']') => {
                        self.pos += 1;
                        self.depth -= 1;
                        return self.close(b']');
                    }
                    _ => return false,
                }
            }
        }
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.list(Self::cell)
            && self.close(b']')
    }

    fn cell(&mut self) -> bool {
        if self.depth + 3 <= self.limit
            && let Some(tail) = self.bytes.get(self.pos..)
            && starts_with_16(tail, CELL_FAST_P1)
            && starts_with_16(&tail[16..], CELL_FAST_P2)
            && starts_with_6(&tail[31..], CELL_FAST_P3)
        {
            self.pos += 37;
            self.depth += 1;
            if self.depth + 2 <= self.limit
                && let Some(btail) = self.bytes.get(self.pos..)
                && starts_with_18(btail, CELL_PLAIN_OPEN)
            {
                self.pos += 18;
                self.depth += 2;
                if !self.inlines() {
                    return false;
                }
                if self.bytes.get(self.pos..self.pos + 3) == Some(b"}]]") {
                    self.pos += 3;
                    self.depth -= 3;
                    return true;
                }
                if !self.close(b'}') {
                    return false;
                }
                loop {
                    match self.bytes.get(self.pos) {
                        Some(b',') => {
                            self.pos += 1;
                            if !self.block() {
                                return false;
                            }
                        }
                        Some(b']') => {
                            self.pos += 1;
                            self.depth -= 1;
                            return self.close(b']');
                        }
                        _ => return false,
                    }
                }
            }
            return self.blocks() && self.close(b']');
        }
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.alignment()
            && self.eat(b',')
            && self.skip_canonical_int()
            && self.eat(b',')
            && self.skip_canonical_int()
            && self.eat(b',')
            && self.blocks()
            && self.close(b']')
    }

    fn meta_value(&mut self) -> bool {
        let Some((name, true)) = self.read_tag() else {
            return false;
        };
        let ok = match name {
            b"MetaMap" => self.meta_map(),
            b"MetaList" => self.list(Self::meta_value),
            b"MetaBool" => self.eat_bytes(b"true") || self.eat_bytes(b"false"),
            b"MetaString" => self.skip_canonical_string(),
            b"MetaInlines" => self.inlines(),
            b"MetaBlocks" => self.blocks(),
            _ => false,
        };
        ok && self.close(b'}')
    }

    fn meta_map(&mut self) -> bool {
        if !self.open(b'{') {
            return false;
        }
        if self.eat(b'}') {
            self.depth -= 1;
            return true;
        }
        let mut prev_key: Option<Cow<'a, str>> = None;
        loop {
            let Some(key) = self.read_canonical_key() else {
                return false;
            };
            if let Some(prev) = &prev_key
                && *prev >= key
            {
                return false;
            }
            prev_key = Some(key);
            if !self.eat(b':') || !self.meta_value() {
                return false;
            }
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return true;
                }
                _ => return false,
            }
        }
    }
}
