//! A one-pass decoder from Pandoc JSON text to the document model.
//!
//! The decoder reads the bytes one time and makes the document directly,
//! without the tape of the parser. It reads only the form that
//! `pandoc -t json` writes: `t` before `c` in each constructor, each key of a
//! record one time, no unknown keys, and no `c` in a constructor without
//! content. For all other text it gives `None`. The caller then reads the
//! text again with the tape parser and the typed decoders, which accept all
//! that Pandoc accepts and give the error texts of `aeson`.
//!
//! So the decoder must never accept text that the tape path refuses, and it
//! must make the same document as the tape path from the text that it accepts.

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::decimal::{Decimal, small_int};
use super::swar::{
    is_special, special_bits, starts_with_6, starts_with_10, starts_with_13, starts_with_14,
    starts_with_16, starts_with_17, starts_with_18,
};
use super::unescape::unescape;
use crate::{
    API_VERSION, Alignment, Attr, Block, Caption, Cell, Citation, CitationMode, ColSpec, ColWidth,
    Format, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, MathType, Meta, MetaValue,
    Pandoc, QuoteType, Row, Table, TableBody, TableFoot, TableHead, Target, Text,
};

/// The largest depth of arrays and objects that this decoder reads. The
/// decoder uses recursion, so a deeper document goes to the tape path, which
/// has small stack frames up to the default depth limit.
const MAX_DEPTH: usize = 128;

/// Fast-path byte prefixes for compact `pandoc -t json` tags and common inlines.
/// Every cursor advance derives from the prefix length so pattern and advance
/// cannot diverge.
const COMPACT_TAG_OPEN: &[u8; 6] = br#"{"t":""#;
const COMPACT_TAG_CONTENT: &[u8; 6] = br#"","c":"#;
const INLINE_SPACE: &[u8; 13] = br#"{"t":"Space"}"#;
const INLINE_SOFTBREAK: &[u8; 17] = br#"{"t":"SoftBreak"}"#;
const COMMA_INLINE_SPACE: &[u8; 14] = br#",{"t":"Space"}"#;
const COMMA_INLINE_SOFTBREAK: &[u8; 18] = br#",{"t":"SoftBreak"}"#;
const INLINE_STR_QUOTE: &[u8; 16] = br#"{"t":"Str","c":""#;
const CLOSE_STR_COMMA_SPACE: &[u8; 16] = br#""},{"t":"Space"}"#;
const BLOCK_PARA: &[u8; 16] = br#"{"t":"Para","c":"#;
const BLOCK_PLAIN: &[u8; 17] = br#"{"t":"Plain","c":"#;
const EMPTY_ATTR_JSON: &[u8; 10] = br#"["",[],[]]"#;
const ROW_FAST_OPEN: &[u8; 13] = br#"[["",[],[]],["#;
const CELL_FAST_P1: &[u8; 16] = br#"[["",[],[]],{"t""#;
const CELL_FAST_P2: &[u8; 16] = br#":"AlignDefault"}"#;
const CELL_FAST_P3: &[u8; 6] = br#"},1,1,"#;
const CELL_PLAIN_OPEN: &[u8; 18] = br#"[{"t":"Plain","c":"#;

/// Returns the index of the first byte of `bytes` that ends the plain part
/// of a string: `"`, `\\` or a control character, which the tape parser
/// refuses.
#[inline]
fn string_stop(bytes: &[u8]) -> Option<usize> {
    super::swar::find_special(bytes, 0)
}

/// Reads a document. `None` means that the tape path must read the text.
pub fn decode_pandoc(text: &str, max_depth: usize) -> Option<Pandoc> {
    let mut decoder = Decoder {
        text,
        bytes: text.as_bytes(),
        pos: 0,
        depth: 0,
        limit: max_depth.min(MAX_DEPTH),
        inline_buffers: Vec::new(),
        block_buffers: Vec::new(),
    };
    let doc = decoder.pandoc()?;
    decoder.only_space_follows().then_some(doc)
}

struct Decoder<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    /// The number of open arrays and objects.
    depth: usize,
    limit: usize,
    /// Free buffers for the items of inline lists. A list fills one buffer
    /// and then moves the items to a vector of the exact length in one copy,
    /// so no list vector grows.
    inline_buffers: Vec<Vec<Inline>>,
    /// Free buffers for the items of block lists, as for `inline_buffers`.
    block_buffers: Vec<Vec<Block>>,
}

impl<'a> Decoder<'a> {
    #[inline]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline(always)]
    fn skip_space(&mut self) {
        if let Some(&b) = self.bytes.get(self.pos)
            && b <= b' '
        {
            self.skip_space_slow();
        }
    }

    #[cold]
    #[inline(never)]
    fn skip_space_slow(&mut self) {
        while let Some(b' ' | b'\n' | b'\r' | b'\t') = self.peek() {
            self.pos += 1;
        }
    }

    fn only_space_follows(&mut self) -> bool {
        self.skip_space();
        self.pos == self.bytes.len()
    }

    /// Reads `byte` after optional white space.
    #[inline(always)]
    fn byte(&mut self, byte: u8) -> Option<()> {
        if self.bytes.get(self.pos) == Some(&byte) {
            self.pos += 1;
            return Some(());
        }
        self.skip_space();
        if self.peek() == Some(byte) {
            self.pos += 1;
            Some(())
        } else {
            None
        }
    }

    /// Reads the `[` or `{` of a new array or object.
    #[inline(always)]
    fn open(&mut self, byte: u8) -> Option<()> {
        if self.depth >= self.limit {
            return None;
        }
        self.byte(byte)?;
        self.depth += 1;
        Some(())
    }

    /// Reads the `]` or `}` of the last open array or object.
    #[inline(always)]
    fn close(&mut self, byte: u8) -> Option<()> {
        self.byte(byte)?;
        self.depth -= 1;
        Some(())
    }

    #[inline(always)]
    fn comma(&mut self) -> Option<()> {
        self.byte(b',')
    }

    /// Opens an array. Returns `false` for an empty array, which is then closed.
    #[inline(always)]
    fn start(&mut self) -> Option<bool> {
        self.open(b'[')?;
        match self.bytes.get(self.pos) {
            Some(b']') => {
                self.pos += 1;
                self.depth -= 1;
                return Some(false);
            }
            Some(&b) if b > b' ' => return Some(true),
            _ => {}
        }
        self.skip_space();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Some(false);
        }
        Some(true)
    }

    /// Reads the text after an item of an array or an entry of an object:
    /// `true` for a comma, `false` for the end, which closes the container.
    #[inline(always)]
    fn more(&mut self, close: u8) -> Option<bool> {
        match self.bytes.get(self.pos) {
            Some(b',') => {
                self.pos += 1;
                return Some(true);
            }
            Some(&byte) if byte == close => {
                self.pos += 1;
                self.depth -= 1;
                return Some(false);
            }
            _ => {}
        }
        self.skip_space();
        match self.peek() {
            Some(b',') => {
                self.pos += 1;
                Some(true)
            }
            Some(byte) if byte == close => {
                self.pos += 1;
                self.depth -= 1;
                Some(false)
            }
            _ => None,
        }
    }

    /// Reads an array with `item` for each item.
    fn list<T>(&mut self, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut out = Vec::new();
        if self.start()? {
            loop {
                out.push(item(self)?);
                if !self.more(b']')? {
                    break;
                }
            }
        }
        Some(out)
    }

    fn inlines(&mut self) -> Option<Vec<Inline>> {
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

    fn blocks(&mut self) -> Option<Vec<Block>> {
        if !self.start()? {
            return Some(Vec::new());
        }
        let mut buffer = self.block_buffers.pop().unwrap_or_default();
        let can_fast = self.depth < self.limit;
        loop {
            let mut matched = false;
            if can_fast {
                let tail = self.bytes.get(self.pos..)?;
                let is_para = starts_with_16(tail, BLOCK_PARA);
                if is_para || starts_with_17(tail, BLOCK_PLAIN) {
                    self.pos += if is_para { 16 } else { 17 };
                    self.depth += 1;
                    let inlines = self.inlines()?;
                    self.end()?;
                    buffer.push(if is_para {
                        Block::Para(inlines)
                    } else {
                        Block::Plain(inlines)
                    });
                    matched = true;
                }
            }
            if !matched {
                self.block(&mut buffer)?;
            }
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    break;
                }
                _ => {
                    if !self.more(b']')? {
                        break;
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(buffer.len());
        out.append(&mut buffer);
        self.block_buffers.push(buffer);
        Some(out)
    }

    /// Reads a string literal with the rules of the tape parser.
    fn string(&mut self) -> Option<Cow<'a, str>> {
        self.byte(b'"')?;
        let start = self.pos;
        let mut escaped = false;
        loop {
            self.pos += string_stop(self.bytes.get(self.pos..)?)?;
            match self.peek()? {
                b'"' => break,
                b'\\' => {
                    escaped = true;
                    self.pos += 2;
                }
                _ => return None,
            }
        }
        // `start` and `self.pos` are next to ASCII bytes, so they are character boundaries.
        let raw = self.text.get(start..self.pos)?;
        self.pos += 1;
        if escaped {
            unescape(raw).map(|t| Cow::Owned(t.into_string()))
        } else {
            Some(Cow::Borrowed(raw))
        }
    }

    fn text(&mut self) -> Option<Text> {
        if self.bytes.get(self.pos) == Some(&b'"') {
            self.pos += 1;
        } else {
            self.byte(b'"')?;
        }
        let start = self.pos;
        #[cfg(target_endian = "little")]
        if let Some((first, _)) = self.bytes[start..].split_first_chunk::<8>() {
            let mask = special_bits(u64::from_ne_bytes(*first));
            if mask != 0 {
                let end = start + ((mask.trailing_zeros() as usize) >> 3);
                if self.bytes[end] == b'"' {
                    let raw = self.text.get(start..end)?;
                    self.pos = end + 1;
                    return Some(Text::new(raw));
                }
            }
        }
        let mut escaped = false;
        loop {
            self.pos += string_stop(self.bytes.get(self.pos..)?)?;
            match self.peek()? {
                b'"' => break,
                b'\\' => {
                    escaped = true;
                    self.pos += 2;
                }
                _ => return None,
            }
        }
        // `start` and `self.pos` are next to ASCII bytes, so they are character boundaries.
        let raw = self.text.get(start..self.pos)?;
        self.pos += 1;
        if escaped {
            unescape(raw)
        } else {
            Some(Text::new(raw))
        }
    }

    /// Reads a key and the `:` after it. The key must be `name`.
    fn key(&mut self, name: &str) -> Option<()> {
        if self.string()? != name {
            return None;
        }
        self.byte(b':')
    }

    /// Reads a number literal with the rules of the tape parser and returns its text.
    fn number(&mut self) -> Option<&'a str> {
        self.skip_space();
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek()? {
            b'0' => {
                self.pos += 1;
                if self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    return None;
                }
            }
            b'1'..=b'9' => self.digits(),
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            self.required_digits()?;
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            self.required_digits()?;
        }
        self.text.get(start..self.pos)
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    fn required_digits(&mut self) -> Option<()> {
        if !self.peek()?.is_ascii_digit() {
            return None;
        }
        self.digits();
        Some(())
    }

    #[inline]
    fn int(&mut self) -> Option<i64> {
        self.skip_space();
        if let Some(&b) = self.bytes.get(self.pos)
            && b.is_ascii_digit()
            && matches!(self.bytes.get(self.pos + 1), Some(b',' | b']' | b'}'))
        {
            self.pos += 1;
            return Some(i64::from(b - b'0'));
        }
        let text = self.number()?;
        small_int(text).or_else(|| Decimal::parse(text).to_i64())
    }

    /// Reads a `Double` as the typed decoder does: a number, `null`, `"+inf"` or `"-inf"`.
    fn double(&mut self) -> Option<f64> {
        self.skip_space();
        match self.peek()? {
            b'n' => {
                self.word(b"null")?;
                Some(f64::NAN)
            }
            b'"' => match &*self.string()? {
                "+inf" => Some(f64::INFINITY),
                "-inf" => Some(f64::NEG_INFINITY),
                _ => None,
            },
            _ => self.number().map(|text| Decimal::parse(text).to_f64()),
        }
    }

    fn word(&mut self, word: &[u8]) -> Option<()> {
        self.skip_space();
        if !self.bytes.get(self.pos..)?.starts_with(word) {
            return None;
        }
        self.pos += word.len();
        Some(())
    }

    fn bool(&mut self) -> Option<bool> {
        self.skip_space();
        match self.peek()? {
            b't' => self.word(b"true").map(|()| true),
            b'f' => self.word(b"false").map(|()| false),
            _ => None,
        }
    }

    /// Reads `{"t":NAME` and the end of the object or `,"c":`. Returns the
    /// name and `true` when the content follows; the caller then reads it and
    /// calls `end`.
    fn tag(&mut self) -> Option<(Cow<'a, str>, bool)> {
        if let Some(found) = self.compact_tag() {
            return Some(found);
        }
        self.open(b'{')?;
        self.key("t")?;
        let name = self.string()?;
        if self.more(b'}')? {
            self.key("c")?;
            Some((name, true))
        } else {
            Some((name, false))
        }
    }

    /// Reads `{"t":"NAME"}` or `{"t":"NAME","c":` without white space and
    /// without escapes in the name, the form of `pandoc -t json`. Gives
    /// `None` and reads nothing for all other text.
    #[inline]
    fn compact_tag(&mut self) -> Option<(Cow<'a, str>, bool)> {
        if self.depth >= self.limit {
            return None;
        }
        self.skip_space();
        let tail = self.bytes.get(self.pos..)?;
        if !starts_with_6(tail, COMPACT_TAG_OPEN) {
            return None;
        }
        let start = self.pos + 6;
        let end = start + string_stop(&tail[6..])?;
        let after_name = self.bytes.get(end..)?;
        let (content, next) =
            if after_name.len() >= 2 && after_name[0] == b'"' && after_name[1] == b'}' {
                (false, end + 2)
            } else if starts_with_6(after_name, COMPACT_TAG_CONTENT) {
                (true, end + 6)
            } else {
                return None;
            };
        // `start` and `end` are next to ASCII bytes, so they are character boundaries.
        let name = self.text.get(start..end)?;
        self.pos = next;
        if content {
            self.depth += 1;
        }
        Some((Cow::Borrowed(name), content))
    }

    /// Reads the `}` after the content of a constructor.
    fn end(&mut self) -> Option<()> {
        self.close(b'}')
    }

    /// Reads a constructor without content, as `{"t":NAME}`.
    fn bare(&mut self) -> Option<Cow<'a, str>> {
        match self.tag()? {
            (name, false) => Some(name),
            (_, true) => None,
        }
    }

    fn pair(&mut self) -> Option<(Text, Text)> {
        self.open(b'[')?;
        let first = self.text()?;
        self.comma()?;
        let second = self.text()?;
        self.close(b']')?;
        Some((first, second))
    }

    fn attr(&mut self) -> Option<Attr> {
        if self.depth + 2 <= self.limit
            && self
                .bytes
                .get(self.pos..)
                .is_some_and(|tail| starts_with_10(tail, EMPTY_ATTR_JSON))
        {
            self.pos += 10;
            return Some(Attr::default());
        }
        self.open(b'[')?;
        let id = self.text()?;
        self.comma()?;
        let classes = self.list(Self::text)?;
        self.comma()?;
        let attributes = self.list(Self::pair)?;
        self.close(b']')?;
        Some(Attr {
            id,
            classes,
            attributes,
        })
    }

    /// Reads a field array of two items: an attribute and a text.
    fn attr_text(&mut self) -> Option<(Attr, Text)> {
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let text = self.text()?;
        self.close(b']')?;
        Some((attr, text))
    }

    /// Reads a field array of two items: a format and a text.
    fn format_text(&mut self) -> Option<(Format, Text)> {
        self.open(b'[')?;
        let format = Format(self.text()?);
        self.comma()?;
        let text = self.text()?;
        self.close(b']')?;
        Some((format, text))
    }

    /// Reads a field array of two items: an attribute and inlines.
    fn attr_inlines(&mut self) -> Option<(Attr, Vec<Inline>)> {
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let inlines = self.inlines()?;
        self.close(b']')?;
        Some((attr, inlines))
    }

    /// Reads a field array of two items: an attribute and blocks.
    fn attr_blocks(&mut self) -> Option<(Attr, Vec<Block>)> {
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let blocks = self.blocks()?;
        self.close(b']')?;
        Some((attr, blocks))
    }

    /// Reads the fields of a link or an image.
    fn link(&mut self) -> Option<(Attr, Vec<Inline>, Target)> {
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let inlines = self.inlines()?;
        self.comma()?;
        let (url, title) = self.pair()?;
        self.close(b']')?;
        Some((attr, inlines, Target { url, title }))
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

    /// Reads a block and puts it at the end of `out`, as `inline` does.
    fn block(&mut self, out: &mut Vec<Block>) -> Option<()> {
        if self.depth < self.limit
            && let Some(tail) = self.bytes.get(self.pos..)
            && starts_with_6(tail, COMPACT_TAG_OPEN)
        {
            let rest = &tail[6..];
            match rest.first().copied() {
                Some(b'H')
                    if rest.len() >= 12
                        && starts_with_6(rest, b"Header")
                        && starts_with_6(&rest[6..], COMPACT_TAG_CONTENT) =>
                {
                    self.pos += 18;
                    self.depth += 1;
                    self.open(b'[')?;
                    let level = self.int()?;
                    self.comma()?;
                    let attr = self.attr()?;
                    self.comma()?;
                    let inlines = self.inlines()?;
                    self.close(b']')?;
                    out.push(Block::header(level, attr, inlines));
                    return self.end();
                }
                Some(b'B') if starts_with_16(rest, br#"BulletList","c":"#) => {
                    self.pos += 22;
                    self.depth += 1;
                    out.push(Block::BulletList(self.list(Self::blocks)?));
                    return self.end();
                }
                Some(b'D')
                    if rest.len() >= 9
                        && &rest[..3] == b"Div"
                        && starts_with_6(&rest[3..], COMPACT_TAG_CONTENT) =>
                {
                    self.pos += 15;
                    self.depth += 1;
                    let (attr, blocks) = self.attr_blocks()?;
                    out.push(Block::div(attr, blocks));
                    return self.end();
                }
                Some(b'T')
                    if rest.len() >= 11
                        && &rest[..5] == b"Table"
                        && starts_with_6(&rest[5..], COMPACT_TAG_CONTENT) =>
                {
                    self.pos += 17;
                    self.depth += 1;
                    out.push(Block::Table(self.table()?));
                    return self.end();
                }
                Some(b'C')
                    if rest.len() >= 15
                        && starts_with_10(rest, br#"CodeBlock""#)
                        && starts_with_6(&rest[9..], COMPACT_TAG_CONTENT) =>
                {
                    self.pos += 21;
                    self.depth += 1;
                    let (attr, text) = self.attr_text()?;
                    out.push(Block::code_block(attr, text));
                    return self.end();
                }
                _ => {}
            }
        }
        let (name, content) = self.tag()?;
        if !content {
            if name != "HorizontalRule" {
                return None;
            }
            out.push(Block::HorizontalRule);
            return Some(());
        }
        match name.as_bytes() {
            b"Plain" => out.push(Block::Plain(self.inlines()?)),
            b"Para" => out.push(Block::Para(self.inlines()?)),
            b"LineBlock" => out.push(Block::LineBlock(self.list(Self::inlines)?)),
            b"CodeBlock" => {
                let (attr, text) = self.attr_text()?;
                out.push(Block::code_block(attr, text));
            }
            b"RawBlock" => {
                let (format, text) = self.format_text()?;
                out.push(Block::raw_block(format, text));
            }
            b"BlockQuote" => out.push(Block::BlockQuote(self.blocks()?)),
            b"OrderedList" => {
                self.open(b'[')?;
                let attributes = self.list_attributes()?;
                self.comma()?;
                let items = self.list(Self::blocks)?;
                self.close(b']')?;
                out.push(Block::ordered_list(attributes, items));
            }
            b"BulletList" => out.push(Block::BulletList(self.list(Self::blocks)?)),
            b"DefinitionList" => out.push(Block::DefinitionList(self.list(Self::definition)?)),
            b"Header" => {
                self.open(b'[')?;
                let level = self.int()?;
                self.comma()?;
                let attr = self.attr()?;
                self.comma()?;
                let inlines = self.inlines()?;
                self.close(b']')?;
                out.push(Block::header(level, attr, inlines));
            }
            b"Table" => out.push(Block::Table(self.table()?)),
            b"Figure" => {
                self.open(b'[')?;
                let attr = self.attr()?;
                self.comma()?;
                let caption = self.caption()?;
                self.comma()?;
                let blocks = self.blocks()?;
                self.close(b']')?;
                out.push(Block::figure(attr, caption, blocks));
            }
            b"Div" => {
                let (attr, blocks) = self.attr_blocks()?;
                out.push(Block::div(attr, blocks));
            }
            _ => return None,
        }
        self.end()
    }

    fn definition(&mut self) -> Option<(Vec<Inline>, Vec<Vec<Block>>)> {
        self.open(b'[')?;
        let term = self.inlines()?;
        self.comma()?;
        let definitions = self.list(Self::blocks)?;
        self.close(b']')?;
        Some((term, definitions))
    }

    fn list_attributes(&mut self) -> Option<ListAttributes> {
        self.open(b'[')?;
        let start = self.int()?;
        self.comma()?;
        let style = match &*self.bare()? {
            "DefaultStyle" => ListNumberStyle::DefaultStyle,
            "Example" => ListNumberStyle::Example,
            "Decimal" => ListNumberStyle::Decimal,
            "LowerRoman" => ListNumberStyle::LowerRoman,
            "UpperRoman" => ListNumberStyle::UpperRoman,
            "LowerAlpha" => ListNumberStyle::LowerAlpha,
            "UpperAlpha" => ListNumberStyle::UpperAlpha,
            _ => return None,
        };
        self.comma()?;
        let delim = match &*self.bare()? {
            "DefaultDelim" => ListNumberDelim::DefaultDelim,
            "Period" => ListNumberDelim::Period,
            "OneParen" => ListNumberDelim::OneParen,
            "TwoParens" => ListNumberDelim::TwoParens,
            _ => return None,
        };
        self.close(b']')?;
        Some(ListAttributes {
            start,
            style,
            delim,
        })
    }

    fn caption(&mut self) -> Option<Caption> {
        self.open(b'[')?;
        self.skip_space();
        let short = if self.peek() == Some(b'n') {
            self.word(b"null")?;
            None
        } else {
            Some(self.inlines()?)
        };
        self.comma()?;
        let long = self.blocks()?;
        self.close(b']')?;
        Some(Caption { short, long })
    }

    fn alignment(&mut self) -> Option<Alignment> {
        if self.depth < self.limit
            && let Some(tail) = self.bytes.get(self.pos..)
        {
            if starts_with_16(tail, br#"{"t":"AlignDefau"#) && tail.get(16..20) == Some(b"lt\"}") {
                self.pos += 20;
                return Some(Alignment::AlignDefault);
            }
            if starts_with_17(tail, br#"{"t":"AlignLeft"}"#) {
                self.pos += 17;
                return Some(Alignment::AlignLeft);
            }
            if starts_with_18(tail, br#"{"t":"AlignRight"}"#) {
                self.pos += 18;
                return Some(Alignment::AlignRight);
            }
            if starts_with_16(tail, br#"{"t":"AlignCente"#) && tail.get(16..19) == Some(b"r\"}") {
                self.pos += 19;
                return Some(Alignment::AlignCenter);
            }
        }
        Some(match &*self.bare()? {
            "AlignLeft" => Alignment::AlignLeft,
            "AlignRight" => Alignment::AlignRight,
            "AlignCenter" => Alignment::AlignCenter,
            "AlignDefault" => Alignment::AlignDefault,
            _ => return None,
        })
    }

    fn col_spec(&mut self) -> Option<ColSpec> {
        self.open(b'[')?;
        let align = self.alignment()?;
        self.comma()?;
        let width = if self.depth < self.limit
            && let Some(tail) = self.bytes.get(self.pos..)
            && starts_with_16(tail, br#"{"t":"ColWidthDe"#)
            && tail.get(16..23) == Some(b"fault\"}")
        {
            self.pos += 23;
            ColWidth::ColWidthDefault
        } else {
            match self.tag()? {
                (name, false) if name == "ColWidthDefault" => ColWidth::ColWidthDefault,
                (name, true) if name == "ColWidth" => {
                    let width = self.double()?;
                    self.end()?;
                    ColWidth::ColWidth(width)
                }
                _ => return None,
            }
        };
        self.close(b']')?;
        Some(ColSpec { align, width })
    }

    /// Reads the content of the constructor `Table` into a box, as the typed decoder does.
    fn table(&mut self) -> Option<Box<Table>> {
        self.open(b'[')?;
        let mut table = Box::<Table>::default();
        table.attr = self.attr()?;
        self.comma()?;
        table.caption = self.caption()?;
        self.comma()?;
        table.col_specs = self.list(Self::col_spec)?;
        self.comma()?;
        let (attr, rows) = self.attr_rows()?;
        table.head = TableHead { attr, rows };
        self.comma()?;
        table.bodies = self.list(Self::table_body)?;
        self.comma()?;
        let (attr, rows) = self.attr_rows()?;
        table.foot = TableFoot { attr, rows };
        self.close(b']')?;
        Some(table)
    }

    /// Reads a table head or a table foot: an attribute and rows.
    fn attr_rows(&mut self) -> Option<(Attr, Vec<Row>)> {
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let rows = self.list(Self::row)?;
        self.close(b']')?;
        Some((attr, rows))
    }

    fn table_body(&mut self) -> Option<TableBody> {
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let row_head_columns = self.int()?;
        self.comma()?;
        let head = self.list(Self::row)?;
        self.comma()?;
        let body = self.list(Self::row)?;
        self.close(b']')?;
        Some(TableBody {
            attr,
            row_head_columns,
            head,
            body,
        })
    }

    fn row(&mut self) -> Option<Row> {
        if self.depth + 3 <= self.limit
            && self
                .bytes
                .get(self.pos..)
                .is_some_and(|tail| starts_with_13(tail, ROW_FAST_OPEN))
        {
            self.pos += 13;
            self.depth += 2;
            let cells = if self.bytes.get(self.pos) == Some(&b']') {
                self.pos += 1;
                self.depth -= 1;
                Vec::new()
            } else {
                let mut cells = Vec::with_capacity(4);
                loop {
                    cells.push(self.cell()?);
                    match self.bytes.get(self.pos) {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            self.depth -= 1;
                            break;
                        }
                        _ => {
                            if !self.more(b']')? {
                                break;
                            }
                        }
                    }
                }
                cells
            };
            self.close(b']')?;
            return Some(Row {
                attr: Attr::default(),
                cells,
            });
        }
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let cells = self.list(Self::cell)?;
        self.close(b']')?;
        Some(Row { attr, cells })
    }

    fn cell(&mut self) -> Option<Cell> {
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
                let inlines = self.inlines()?;
                if self.bytes.get(self.pos..self.pos + 3) == Some(b"}]]") {
                    self.pos += 3;
                    self.depth -= 3;
                    return Some(Cell {
                        attr: Attr::default(),
                        align: Alignment::AlignDefault,
                        row_span: 1,
                        col_span: 1,
                        content: vec![Block::Plain(inlines)],
                    });
                }
                self.end()?;
                let mut content = vec![Block::Plain(inlines)];
                while self.more(b']')? {
                    self.block(&mut content)?;
                }
                self.close(b']')?;
                return Some(Cell {
                    attr: Attr::default(),
                    align: Alignment::AlignDefault,
                    row_span: 1,
                    col_span: 1,
                    content,
                });
            }
            let content = self.blocks()?;
            self.close(b']')?;
            return Some(Cell {
                attr: Attr::default(),
                align: Alignment::AlignDefault,
                row_span: 1,
                col_span: 1,
                content,
            });
        }
        self.open(b'[')?;
        let attr = self.attr()?;
        self.comma()?;
        let align = self.alignment()?;
        self.comma()?;
        let row_span = self.int()?;
        self.comma()?;
        let col_span = self.int()?;
        self.comma()?;
        let content = self.blocks()?;
        self.close(b']')?;
        Some(Cell {
            attr,
            align,
            row_span,
            col_span,
            content,
        })
    }

    fn meta_value(&mut self) -> Option<MetaValue> {
        let (name, true) = self.tag()? else {
            return None;
        };
        let value = match &*name {
            "MetaMap" => MetaValue::MetaMap(self.meta_map()?),
            "MetaList" => MetaValue::MetaList(self.list(Self::meta_value)?),
            "MetaBool" => MetaValue::MetaBool(self.bool()?),
            "MetaString" => MetaValue::MetaString(self.text()?),
            "MetaInlines" => MetaValue::MetaInlines(self.inlines()?),
            "MetaBlocks" => MetaValue::MetaBlocks(self.blocks()?),
            _ => return None,
        };
        self.end()?;
        Some(value)
    }

    /// Reads a map of metadata. Two equal keys go to the tape path, where the first one wins.
    fn meta_map(&mut self) -> Option<BTreeMap<Text, MetaValue>> {
        self.open(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Some(map);
        }
        loop {
            let key = self.text()?;
            self.byte(b':')?;
            let value = self.meta_value()?;
            if map.insert(key, value).is_some() {
                return None;
            }
            if !self.more(b'}')? {
                break;
            }
        }
        Some(map)
    }

    /// Reads the document object: each of the three keys one time, in any order.
    fn pandoc(&mut self) -> Option<Pandoc> {
        self.open(b'{')?;
        let (mut version, mut meta, mut blocks) = (false, None, None);
        loop {
            let key = self.string()?;
            self.byte(b':')?;
            match &*key {
                "pandoc-api-version" if !version => {
                    let numbers = self.list(Self::int)?;
                    if numbers.get(..2)? != &API_VERSION[..2] {
                        return None;
                    }
                    version = true;
                }
                "meta" if meta.is_none() => meta = Some(Meta(self.meta_map()?)),
                "blocks" if blocks.is_none() => blocks = Some(self.blocks()?),
                _ => return None,
            }
            if !self.more(b'}')? {
                break;
            }
        }
        if !version {
            return None;
        }
        Some(Pandoc {
            meta: meta?,
            blocks: blocks?,
        })
    }
}
