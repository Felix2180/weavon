//! Single-pass, allocation-free validator for canonical Pandoc AST JSON.
//!
//! When [`is_canonical_pandoc_json`] returns `true`, the input bytes are
//! guaranteed to be valid UTF-8 whose `from_json_with_limit` decode followed
//! by `to_json` encode produces the exact same bytes. Any non-canonical or
//! invalid input returns `false` so the caller can fall back to the normal
//! decode+encode path, preserving exact normalization and error messages.

mod block;
mod inline;

use std::borrow::Cow;

use super::decimal::Decimal;
use super::haskell::show_double;
use super::swar::{find_special_utf8, starts_with_6, starts_with_10};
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
}
