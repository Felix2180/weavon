//! Single-pass, allocation-free validator for canonical Pandoc AST JSON.
//!
//! When [`is_canonical_pandoc_json`] returns `true`, the input bytes are
//! guaranteed to be valid UTF-8 whose `from_json_with_limit` decode followed
//! by `to_json` encode produces the exact same bytes. Any non-canonical or
//! invalid input returns `false` so the caller can fall back to the normal
//! decode+encode path, preserving exact normalization and error messages.

use std::borrow::Cow;

use super::decode::Decimal;
use super::haskell::show_double;
use super::parse::unescape;
use super::swar::{
    find_special, special_bits, starts_with_6, starts_with_8, starts_with_10, starts_with_16,
};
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
const INLINE_SPACE: &[u8] = br#"{"t":"Space"}"#;
const INLINE_SOFTBREAK: &[u8] = br#"{"t":"SoftBreak"}"#;
const COMMA_INLINE_SPACE: &[u8] = br#",{"t":"Space"}"#;
const COMMA_INLINE_SOFTBREAK: &[u8] = br#",{"t":"SoftBreak"}"#;
const BLOCK_PARA: &[u8; 16] = br#"{"t":"Para","c":"#;
const BLOCK_PLAIN_16: &[u8; 16] = br#"{"t":"Plain","c""#;
const TAG_OPEN: &[u8; 6] = br#"{"t":""#;
const TAG_CONTENT: &[u8; 6] = br#"","c":"#;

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
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut validator = Validator {
        text,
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
    text: &'a str,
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
            let Some(idx) = find_special(self.bytes, self.pos) else {
                return false;
            };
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
        let idx = find_special(self.bytes, start)?;
        match self.bytes[idx] {
            b'"' => {
                self.pos = idx + 1;
                self.text.get(start..idx).map(Cow::Borrowed)
            }
            b'\\' => {
                if !self.skip_canonical_escape(idx) || !self.skip_canonical_string_body() {
                    return None;
                }
                let raw = self.text.get(start..self.pos - 1)?;
                unescape(raw).ok().map(|t| Cow::Owned(t.into_string()))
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
        let Some(tok) = self.text.get(start..self.pos) else {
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
        let end = find_special(self.bytes, start)?;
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
        let mut pos = self.pos;
        loop {
            if can_leaf {
                let tail = &bytes[pos..];
                if starts_with_16(tail, INLINE_STR_QUOTE) {
                    pos += 16;
                    // Fast path for unescaped words whose closing quote falls in the first 8 bytes.
                    #[cfg(target_endian = "little")]
                    if let Some((first, _)) = bytes[pos..].split_first_chunk::<8>() {
                        let mask = special_bits(u64::from_ne_bytes(*first));
                        if mask != 0 {
                            let end = pos + ((mask.trailing_zeros() as usize) >> 3);
                            if bytes[end] == b'"' {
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
                                            return true;
                                        }
                                        _ => return false,
                                    }
                                }
                                if after.get(1) == Some(&b'}') {
                                    pos = end + 2;
                                    if bytes[pos..].starts_with(COMMA_INLINE_SOFTBREAK) {
                                        pos += COMMA_INLINE_SOFTBREAK.len();
                                    }
                                    match bytes.get(pos) {
                                        Some(b',') => {
                                            pos += 1;
                                            continue;
                                        }
                                        Some(b']') => {
                                            self.pos = pos + 1;
                                            self.depth -= 1;
                                            return true;
                                        }
                                        _ => return false,
                                    }
                                }
                                return false;
                            }
                        }
                    }
                    self.pos = pos;
                    if !self.skip_canonical_string_body() || !self.eat(b'}') {
                        return false;
                    }
                    pos = self.pos;
                    let after = &bytes[pos..];
                    if after.starts_with(COMMA_INLINE_SPACE) {
                        pos += COMMA_INLINE_SPACE.len();
                    } else if after.starts_with(COMMA_INLINE_SOFTBREAK) {
                        pos += COMMA_INLINE_SOFTBREAK.len();
                    }
                } else if tail.len() >= INLINE_SPACE.len()
                    && starts_with_8(tail, br#"{"t":"Sp"#)
                    && &tail[8..INLINE_SPACE.len()] == br#"ace"}"#
                {
                    pos += INLINE_SPACE.len();
                } else if tail.starts_with(INLINE_SOFTBREAK) {
                    pos += INLINE_SOFTBREAK.len();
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
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn inline(&mut self) -> bool {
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
                } else if starts_with_16(tail, BLOCK_PLAIN_16) && tail.get(16) == Some(&b':') {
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
        matches!(
            self.bare_tag(),
            Some(b"AlignLeft" | b"AlignRight" | b"AlignCenter" | b"AlignDefault")
        )
    }

    fn col_spec(&mut self) -> bool {
        if !self.open(b'[') || !self.alignment() || !self.eat(b',') {
            return false;
        }
        let width_ok = match self.read_tag() {
            Some((b"ColWidthDefault", false)) => true,
            Some((b"ColWidth", true)) => self.skip_canonical_double() && self.close(b'}'),
            _ => false,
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
        self.open(b'[')
            && self.attr()
            && self.eat(b',')
            && self.list(Self::cell)
            && self.close(b']')
    }

    fn cell(&mut self) -> bool {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::json::{from_json, parse, to_json};

    const H: &str = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":"#;

    #[test]
    fn accepts_all_oracle_conformance_outputs() {
        let files = [
            include_str!("../../../../conformance/expected/json/nodes.json"),
            include_str!("../../../../conformance/expected/json/roundtrip.json"),
            include_str!("../../../../conformance/expected/json/strings.json"),
            include_str!("../../../../conformance/expected/json/numbers.json"),
            include_str!("../../../../conformance/expected/json/keys.json"),
        ];
        let mut checked = 0;
        for file in files {
            let (tree, _) = parse::parse(file, 16).unwrap();
            let units = tree.root().lookup("units").unwrap();
            for (name, unit) in units.entries() {
                let Some(stdout) = unit.lookup("stdout").and_then(|v| v.as_str()) else {
                    continue;
                };
                if !stdout.starts_with(r#"{"pandoc-api-version":[1,23,1,2],"#) {
                    continue;
                }
                let body = stdout.strip_suffix('\n').unwrap_or(stdout);
                let roundtripped = to_json(&from_json(body).unwrap());
                let is_fixed_point = roundtripped == body;
                assert_eq!(
                    is_canonical_pandoc_json(body.as_bytes(), 1024),
                    is_fixed_point,
                    "validator disagreed with roundtrip fixed-point for oracle unit {name}: {body}"
                );
                checked += 1;
            }
        }
        assert!(checked >= 550, "only checked {checked} oracle units");
    }

    #[test]
    fn rejects_non_canonical_forms_and_accepts_canonical_counterparts() {
        let canonical = [
            format!(r#"{H}[]}}"#),
            format!(
                r#"{H}[{{"t":"Header","c":[9223372036854775807,["",[],[]],[]]}},{{"t":"Header","c":[-9223372036854775808,["",[],[]],[]]}},{{"t":"Header","c":[0,["",[],[]],[]]}}]}}"#
            ),
            format!(
                concat!(
                    r#"{}[{{"t":"Para","c":[{{"t":"Str","c":"a\"\\/\n\r\t\u0000\u0008\u000c\u001f"#,
                    "\u{7f}",
                    r#""}}]}}]}}"#,
                ),
                H,
            ),
            r#"{"pandoc-api-version":[1,23,1,2],"meta":{"a\n":{"t":"MetaBool","c":true},"a ":{"t":"MetaBool","c":false},"b":{"t":"MetaString","c":"ok"}},"blocks":[]}"#.to_owned(),
            format!(
                r#"{H}[{{"t":"Table","c":[["",[],[]],[null,[]],[[{{"t":"AlignDefault"}},{{"t":"ColWidth","c":0.25}}],[{{"t":"AlignLeft"}},{{"t":"ColWidth","c":null}}],[{{"t":"AlignRight"}},{{"t":"ColWidth","c":"+inf"}}],[{{"t":"AlignCenter"}},{{"t":"ColWidth","c":"-inf"}}],[{{"t":"AlignDefault"}},{{"t":"ColWidth","c":1.0e-3}}]],[["",[],[]],[]],[],[["",[],[]],[]]]}}]}}"#
            ),
        ];
        for text in &canonical {
            assert!(
                is_canonical_pandoc_json(text.as_bytes(), 1024),
                "should accept: {text}"
            );
            assert_eq!(to_json(&from_json(text).unwrap()), *text);
        }

        let non_canonical: Vec<&[u8]> = vec![
            // Whitespace & BOM & trailing bytes
            br#" {"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]} "#,
            b"{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":[]}\n",
            b"\xef\xbb\xbf{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":[]}",
            br#"{"pandoc-api-version": [1,23,1,2],"meta":{},"blocks":[]}"#,
            // Older or rewritten API versions
            br#"{"pandoc-api-version":[1,23,1],"meta":{},"blocks":[]}"#,
            br#"{"pandoc-api-version":[1,23],"meta":{},"blocks":[]}"#,
            br#"{"pandoc-api-version":[1,22,2],"meta":{},"blocks":[]}"#,
            // Reordered top-level keys
            br#"{"meta":{},"pandoc-api-version":[1,23,1,2],"blocks":[]}"#,
            // Unsorted or duplicate MetaMap keys
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{"b":{"t":"MetaBool","c":true},"a":{"t":"MetaBool","c":false}},"blocks":[]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{"a":{"t":"MetaBool","c":true},"a":{"t":"MetaBool","c":false}},"blocks":[]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{"a ":{"t":"MetaBool","c":false},"a\n":{"t":"MetaBool","c":true}},"blocks":[]}"#,
            // Reordered t/c or extra c on bare tag
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"c":[],"t":"Para"}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"HorizontalRule","c":5}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Space","c":[]}]}]}"#,
            // Non-canonical string escapes
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"a\/b"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\b"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\f"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\u000a"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\u0009"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\u000d"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\u000F"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\u0020"}]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Str","c":"\u00e9"}]}]}"#,
            // Unescaped control char & invalid UTF-8
            b"{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":[{\"t\":\"Para\",\"c\":[{\"t\":\"Str\",\"c\":\"\x01\"}]}]}",
            b"{\"pandoc-api-version\":[1,23,1,2],\"meta\":{},\"blocks\":[{\"t\":\"Para\",\"c\":[{\"t\":\"Str\",\"c\":\"\xff\"}]}]}",
            // Non-canonical ints
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[-0,["",[],[]],[]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[1.0,["",[],[]],[]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[1e0,["",[],[]],[]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[9223372036854775808,["",[],[]],[]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Header","c":[-9223372036854775809,["",[],[]],[]]}]}"#,
            // Non-canonical ColWidth floats
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidth","c":1.00}]],[["",[],[]],[]],[],[["",[],[]],[]]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidth","c":1e5}]],[["",[],[]],[]],[],[["",[],[]],[]]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidth","c":-0.0}]],[["",[],[]],[]],[],[["",[],[]],[]]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidth","c":1e23}]],[["",[],[]],[]],[],[["",[],[]],[]]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidth","c":0.001}]],[["",[],[]],[]],[],[["",[],[]],[]]]}]}"#,
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Table","c":[["",[],[]],[null,[]],[[{"t":"AlignDefault"},{"t":"ColWidth","c":1e309}]],[["",[],[]],[]],[],[["",[],[]],[]]]}]}"#,
            // Reordered Citation keys
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Cite","c":[[{"citationPrefix":[],"citationId":"k","citationSuffix":[],"citationMode":{"t":"NormalCitation"},"citationNoteNum":1,"citationHash":0}],[]]}]}]}"#,
            // Unknown tag & invalid JSON
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Nonsense"}]}"#,
            b"{",
            b"",
        ];
        for bytes in non_canonical {
            assert!(
                !is_canonical_pandoc_json(bytes, 1024),
                "should reject: {:?}",
                String::from_utf8_lossy(bytes)
            );
        }
    }

    #[test]
    fn respects_max_depth_limit() {
        let nested = |levels: usize| {
            format!(
                "{H}[{}{{\"t\":\"HorizontalRule\"}}{}]}}",
                r#"{"t":"BlockQuote","c":["#.repeat(levels),
                "]}".repeat(levels)
            )
        };
        assert!(is_canonical_pandoc_json(nested(2).as_bytes(), 7));
        assert!(!is_canonical_pandoc_json(nested(2).as_bytes(), 6));
        assert!(is_canonical_pandoc_json(nested(62).as_bytes(), 1024));
        assert!(!is_canonical_pandoc_json(nested(63).as_bytes(), 1024));
        // Empty doc has depth 2 (`{` + `[1,23,1,2]` / `{}` / `[]`).
        let empty = format!("{H}[]]}}");
        assert!(!is_canonical_pandoc_json(empty.as_bytes(), 1));
        assert!(is_canonical_pandoc_json(
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#,
            2
        ));
        assert!(!is_canonical_pandoc_json(
            br#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[]}"#,
            1
        ));
    }
}
