//! Hot compact HTML tag lexer for `weavon-tagsoup`.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

use weavon_core::shared::named_entity;

/// A contiguous range of attributes inside [`CompactTokens::attrs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AttrRange {
    /// Start index in [`CompactTokens::attrs`].
    pub start: u32,
    /// Number of attributes in the range.
    pub len: u32,
}

impl AttrRange {
    /// Returns the attribute slice range as `Range<usize>`.
    #[inline]
    pub fn as_range(self) -> std::ops::Range<usize> {
        let start = self.start as usize;
        start..start.saturating_add(self.len as usize)
    }

    /// Returns `true` when the range has no attributes.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len == 0
    }

    /// Returns the number of attributes in the range.
    #[inline]
    pub fn len(self) -> usize {
        self.len as usize
    }
}

#[inline]
fn to_byte_span(start: usize, end: usize) -> (u32, u32) {
    (
        u32::try_from(start).unwrap_or(u32::MAX),
        u32::try_from(end).unwrap_or(u32::MAX),
    )
}

/// High bit of [`TextSpan::start`]: `0` = slice of source input, `1` = slice of `CompactTokens::arena`.
const ARENA_BIT: u32 = 1 << 31;

/// Sentinel length marking a wide span whose `(start, len)` lives in `CompactTokens::wide_spans`.
const WIDE_SPAN_LEN: u32 = u32::MAX;

/// Maximum byte offset directly representable in a compact [`TextSpan`] (`2 GiB - 1`).
const MAX_COMPACT_OFFSET: usize = (ARENA_BIT - 1) as usize;

/// Maximum byte length directly representable in a compact [`TextSpan`] (`4 GiB - 2`).
const MAX_COMPACT_LEN: usize = (WIDE_SPAN_LEN - 1) as usize;

/// Compact `Copy` byte span into either the source input or [`CompactTokens::arena`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextSpan {
    start: u32,
    len: u32,
}

impl TextSpan {
    /// An empty span resolving to `""`.
    pub const EMPTY: Self = Self { start: 0, len: 0 };

    #[inline]
    pub(crate) fn source(start: usize, len: usize) -> Self {
        debug_assert!(start <= MAX_COMPACT_OFFSET && len <= MAX_COMPACT_LEN);
        Self {
            start: (start as u32) & !ARENA_BIT,
            len: len as u32,
        }
    }

    #[inline]
    pub(crate) fn arena(start: usize, len: usize) -> Self {
        debug_assert!(start <= MAX_COMPACT_OFFSET && len <= MAX_COMPACT_LEN);
        Self {
            start: (start as u32) | ARENA_BIT,
            len: len as u32,
        }
    }

    #[inline]
    fn is_wide(self) -> bool {
        self.len == WIDE_SPAN_LEN
    }

    /// Returns `true` when this span borrows directly from the source input.
    #[inline]
    pub fn is_source(self) -> bool {
        (self.start & ARENA_BIT) == 0
    }

    /// Returns the byte length of the text.
    #[inline]
    pub fn len(self) -> usize {
        self.len as usize
    }

    /// Returns `true` when the span is empty.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len == 0
    }

    /// Resolves this span against `input` and `arena`.
    #[inline(always)]
    pub fn resolve<'a>(self, input: &'a str, arena: &'a str) -> &'a str {
        if self.len == 0 || self.is_wide() {
            return "";
        }
        let start = (self.start & !ARENA_BIT) as usize;
        let end = start + self.len as usize;
        if (self.start & ARENA_BIT) == 0 {
            input.get(start..end).unwrap_or("")
        } else {
            arena.get(start..end).unwrap_or("")
        }
    }
}

#[inline]
fn encode_span(
    start: usize,
    len: usize,
    is_arena: bool,
    wide_spans: &mut Vec<(usize, usize)>,
) -> TextSpan {
    if len == 0 {
        return TextSpan::EMPTY;
    }
    if start <= MAX_COMPACT_OFFSET && len <= MAX_COMPACT_LEN {
        if is_arena {
            TextSpan::arena(start, len)
        } else {
            TextSpan::source(start, len)
        }
    } else {
        let idx = wide_spans.len();
        debug_assert!(idx <= MAX_COMPACT_OFFSET);
        wide_spans.push((start, len));
        let tag = if is_arena { ARENA_BIT } else { 0 };
        TextSpan {
            start: (idx as u32) | tag,
            len: WIDE_SPAN_LEN,
        }
    }
}

/// Token discriminant for [`CompactToken`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CompactKind {
    /// An open tag.
    Open = 0,
    /// A close tag.
    Close = 1,
    /// Plain or entity-decoded text.
    Text = 2,
    /// A comment.
    Comment = 3,
}

/// Borrowed view of a [`CompactToken`]'s kind and resolved `&str` content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactTokenView<'a> {
    /// An open tag with its attribute range.
    Open(&'a str, AttrRange),
    /// A close tag.
    Close(&'a str),
    /// Text.
    Text(&'a str),
    /// A comment.
    Comment(&'a str),
}

/// A `Copy` attribute pair inside [`CompactTokens::attrs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompactAttr {
    /// Attribute key span.
    pub key: TextSpan,
    /// Attribute value span.
    pub value: TextSpan,
}

/// A `Copy`, zero-drop token stored in [`CompactTokens::tokens`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactToken {
    /// Tag name, text content, or comment content.
    pub text: TextSpan,
    /// Start and end byte offsets `(start, end)` of the token in the input.
    pub bytes: (u32, u32),
    attr_start: u32,
    /// Low 30 bits = attribute count; top 2 bits = [`CompactKind`].
    attr_len_and_kind: u32,
}

const KIND_SHIFT: u32 = 30;
const ATTR_LEN_MASK: u32 = (1 << KIND_SHIFT) - 1;

impl CompactToken {
    #[inline]
    fn new(kind: CompactKind, text: TextSpan, bytes: (u32, u32), attrs: AttrRange) -> Self {
        Self {
            text,
            bytes,
            attr_start: attrs.start,
            attr_len_and_kind: (u32::from(kind as u8) << KIND_SHIFT) | (attrs.len & ATTR_LEN_MASK),
        }
    }

    /// Returns the token kind discriminant.
    #[inline]
    pub fn kind(self) -> CompactKind {
        match self.attr_len_and_kind >> KIND_SHIFT {
            0 => CompactKind::Open,
            1 => CompactKind::Close,
            2 => CompactKind::Text,
            _ => CompactKind::Comment,
        }
    }

    /// Returns the attribute range for an `Open` token.
    #[inline]
    pub fn attr_range(self) -> AttrRange {
        AttrRange {
            start: self.attr_start,
            len: self.attr_len_and_kind & ATTR_LEN_MASK,
        }
    }

    /// Returns the start byte offset of this token in the input.
    #[inline]
    pub fn start_byte(self) -> usize {
        self.bytes.0 as usize
    }

    /// Returns the end byte offset of this token in the input.
    #[inline]
    pub fn end_byte(self) -> usize {
        self.bytes.1 as usize
    }
}

/// Compact `Copy`-element token stream with a single arena for decoded entities
/// and canonicalized names. Dropping `CompactTokens` is O(1) (no per-token drop loop).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompactTokens {
    /// Tokens in source order.
    pub tokens: Vec<CompactToken>,
    /// All open-tag attributes stored contiguously.
    pub attrs: Vec<CompactAttr>,
    /// Arena storing entity-decoded or canonicalized strings.
    pub arena: String,
    /// Overflow table for spans whose offset exceeds 2 GiB (`MAX_COMPACT_OFFSET`)
    /// or whose length exceeds `MAX_COMPACT_LEN`. Empty for all inputs `< 2 GiB`.
    wide_spans: Vec<(usize, usize)>,
}

impl CompactTokens {
    /// Resolves a [`TextSpan`] against `input` and `self.arena`.
    #[inline(always)]
    pub fn resolve<'a>(&'a self, input: &'a str, span: TextSpan) -> &'a str {
        if span.is_wide() {
            let idx = (span.start & !ARENA_BIT) as usize;
            let Some(&(start, len)) = self.wide_spans.get(idx) else {
                return "";
            };
            let end = start.saturating_add(len);
            return if span.is_source() {
                input.get(start..end).unwrap_or("")
            } else {
                self.arena.get(start..end).unwrap_or("")
            };
        }
        span.resolve(input, &self.arena)
    }

    /// Returns `Some(slice)` when `span` borrows directly from `input`.
    #[inline]
    pub fn source_slice<'a>(&self, input: &'a str, span: TextSpan) -> Option<&'a str> {
        if !span.is_source() {
            return None;
        }
        if span.is_empty() {
            return Some("");
        }
        let (start, len) = if span.is_wide() {
            *self.wide_spans.get((span.start & !ARENA_BIT) as usize)?
        } else {
            ((span.start & !ARENA_BIT) as usize, span.len as usize)
        };
        let end = start.saturating_add(len);
        Some(input.get(start..end).unwrap_or(""))
    }

    /// Pushes an owned string into `self.arena` and returns its [`TextSpan`].
    #[inline]
    pub fn push_arena(&mut self, text: &str) -> TextSpan {
        if text.is_empty() {
            return TextSpan::EMPTY;
        }
        let start = self.arena.len();
        self.arena.push_str(text);
        encode_span(start, text.len(), true, &mut self.wide_spans)
    }

    /// Returns a resolved view of the token at `index`.
    #[inline(always)]
    pub fn view<'a>(&'a self, input: &'a str, index: usize) -> Option<CompactTokenView<'a>> {
        let tok = *self.tokens.get(index)?;
        let text = self.resolve(input, tok.text);
        Some(match tok.kind() {
            CompactKind::Open => CompactTokenView::Open(text, tok.attr_range()),
            CompactKind::Close => CompactTokenView::Close(text),
            CompactKind::Text => CompactTokenView::Text(text),
            CompactKind::Comment => CompactTokenView::Comment(text),
        })
    }

    /// Returns the raw attribute slice for `range`.
    #[inline]
    pub fn raw_attrs(&self, range: AttrRange) -> &[CompactAttr] {
        self.attrs.get(range.as_range()).unwrap_or_default()
    }
}

/// The kind of tag that the state machine reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TagType {
    /// `<name`
    Normal,
    /// `<?name`
    Xml,
    /// `<!name`
    Decl,
    /// `<script`
    Script,
}

/// A state inside a tag.
#[derive(Clone, Copy)]
enum TagState {
    Name,
    XmlClose,
    BeforeAttName,
    AttName,
    AfterAttName,
    BeforeAttValue,
    AttValueQuoted(char),
    AttValueUnquoted,
    AfterAttValueQuoted,
    SelfClosing,
}

/// A zero-copy-first text accumulator that appends directly into the lexer's
/// arena whenever non-contiguous slices or decoded entities are pushed.
enum TextBuf {
    Empty,
    Slice(usize, usize),
    /// Contiguous range `[start..arena.len()]` at the tail of `arena`.
    Arena(usize),
}

impl TextBuf {
    #[inline]
    fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    #[inline]
    fn push_range(&mut self, input: &str, arena: &mut String, range: std::ops::Range<usize>) {
        if range.is_empty() {
            return;
        }
        match self {
            Self::Empty => *self = Self::Slice(range.start, range.end),
            Self::Slice(_, end) if *end == range.start => *end = range.end,
            Self::Slice(start, end) => {
                let first = input.get(*start..*end).unwrap_or("");
                let next = input.get(range).unwrap_or("");
                let arena_start = arena.len();
                arena.reserve(first.len() + next.len());
                arena.push_str(first);
                arena.push_str(next);
                *self = Self::Arena(arena_start);
            }
            Self::Arena(_) => {
                if let Some(next) = input.get(range) {
                    arena.push_str(next);
                }
            }
        }
    }

    #[inline]
    fn push_str(&mut self, input: &str, arena: &mut String, text: &str) {
        if text.is_empty() {
            return;
        }
        match self {
            Self::Empty => {
                let arena_start = arena.len();
                arena.push_str(text);
                *self = Self::Arena(arena_start);
            }
            Self::Slice(start, end) => {
                let first = input.get(*start..*end).unwrap_or("");
                let arena_start = arena.len();
                arena.reserve(first.len() + text.len());
                arena.push_str(first);
                arena.push_str(text);
                *self = Self::Arena(arena_start);
            }
            Self::Arena(_) => arena.push_str(text),
        }
    }

    #[inline]
    fn push_char(&mut self, input: &str, arena: &mut String, c: char) {
        match self {
            Self::Empty => {
                let arena_start = arena.len();
                arena.push(c);
                *self = Self::Arena(arena_start);
            }
            Self::Slice(start, end) => {
                let first = input.get(*start..*end).unwrap_or("");
                let arena_start = arena.len();
                arena.reserve(first.len() + c.len_utf8());
                arena.push_str(first);
                arena.push(c);
                *self = Self::Arena(arena_start);
            }
            Self::Arena(_) => arena.push(c),
        }
    }

    #[inline]
    fn push_char_ref(&mut self, input: &str, arena: &mut String, char_ref: CharRef) {
        match char_ref {
            CharRef::Verbatim(start, end) => self.push_range(input, arena, start..end),
            CharRef::Static(text) => self.push_str(input, arena, text),
            CharRef::Char(c) => self.push_char(input, arena, c),
        }
    }

    #[inline]
    fn take_span(&mut self, arena: &str, wide_spans: &mut Vec<(usize, usize)>) -> TextSpan {
        match std::mem::replace(self, Self::Empty) {
            Self::Empty => TextSpan::EMPTY,
            Self::Slice(start, end) => encode_span(start, end - start, false, wide_spans),
            Self::Arena(start) => {
                let len = arena.len() - start;
                if len == 0 {
                    return TextSpan::EMPTY;
                }
                encode_span(start, len, true, wide_spans)
            }
        }
    }
}

/// Decoded result of a character reference, avoiding heap allocations on lookup.
enum CharRef {
    Verbatim(usize, usize),
    Static(&'static str),
    Char(char),
}

/// How a tag ends.
enum TagEnd {
    /// `>`
    Plain,
    /// `/>`
    SelfClose,
    /// The input ended inside the tag.
    Eof,
}

/// ASCII byte classification flags for fast table-driven scanning.
const FLAG_WHITE: u8 = 1 << 0;
/// Byte allowed in fast-path canonical attribute keys (`a..=z`, `0..=9`, `-`, `_`).
const FLAG_ATTR_KEY_FAST: u8 = 1 << 1;
const FLAG_NAME_END: u8 = 1 << 2;
const FLAG_ATT_NAME_END: u8 = 1 << 3;
const FLAG_UNQUOTED_END: u8 = 1 << 4;
const FLAG_XML_Q: u8 = 1 << 5;
const FLAG_ENTITY_CHAR: u8 = 1 << 6;
/// Byte that may require HTML canonicalization (`A..=Z`, `:`, or non-ASCII).
const FLAG_NON_CANONICAL: u8 = 1 << 7;

const SWAR_ONES: u64 = u64::from_ne_bytes([0x01; 8]);
#[cfg(test)]
#[cfg(test)]
const SWAR_LOWS: u64 = u64::from_ne_bytes([0x7f; 8]);
const SWAR_HIGHS: u64 = u64::from_ne_bytes([0x80; 8]);

#[inline(always)]
fn swar_eq(word: u64, byte: u8) -> u64 {
    let x = word ^ (SWAR_ONES * u64::from(byte));
    x.wrapping_sub(SWAR_ONES) & !x & SWAR_HIGHS
}

/// Sets bit 7 of every byte lane in `word` that equals `byte`, with zero
/// cross-lane borrow so `count_ones()` is always exact (even on `<=======`).
#[cfg(test)]
#[cfg(test)]
#[inline(always)]
fn swar_eq_exact(word: u64, byte: u8) -> u64 {
    let x = word ^ (SWAR_ONES * u64::from(byte));
    !((x & SWAR_LOWS).wrapping_add(SWAR_LOWS) | x) & SWAR_HIGHS
}

/// Counts occurrences of `<` and `=` in `bytes` using 8-byte SWAR chunks.
#[cfg(test)]
#[cfg(test)]
#[inline]
fn count_lt_and_eq(bytes: &[u8]) -> (usize, usize) {
    let mut tags = 0usize;
    let mut eqs = 0usize;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let w = u64::from_ne_bytes(*chunk);
        tags += swar_eq_exact(w, b'<').count_ones() as usize;
        eqs += swar_eq_exact(w, b'=').count_ones() as usize;
    }
    for &b in remainder {
        if b == b'<' {
            tags += 1;
        } else if b == b'=' {
            eqs += 1;
        }
    }
    (tags, eqs)
}

/// Returns the first index at or after `from` where `bytes[i] == needle`, or `bytes.len()`.
#[inline]
fn find_byte(bytes: &[u8], from: usize, needle: u8) -> usize {
    let Some(rest) = bytes.get(from..) else {
        return bytes.len();
    };
    let (chunks, remainder) = rest.as_chunks::<8>();
    let mut offset = from;
    for chunk in chunks {
        let mask = swar_eq(u64::from_ne_bytes(*chunk), needle);
        if mask != 0 {
            #[cfg(target_endian = "little")]
            {
                return offset + ((mask.trailing_zeros() as usize) >> 3);
            }
            #[cfg(not(target_endian = "little"))]
            if let Some(index) = chunk.iter().position(|&b| b == needle) {
                return offset + index;
            }
        }
        offset += 8;
    }
    for (i, &b) in remainder.iter().enumerate() {
        if b == needle {
            return offset + i;
        }
    }
    bytes.len()
}

/// Returns the first index at or after `from` where `bytes[i]` is `n1` or `n2`, or `bytes.len()`.
#[inline]
fn find_two_bytes(bytes: &[u8], from: usize, n1: u8, n2: u8) -> usize {
    let Some(rest) = bytes.get(from..) else {
        return bytes.len();
    };
    let (chunks, remainder) = rest.as_chunks::<8>();
    let mut offset = from;
    for chunk in chunks {
        let w = u64::from_ne_bytes(*chunk);
        let mask = swar_eq(w, n1) | swar_eq(w, n2);
        if mask != 0 {
            #[cfg(target_endian = "little")]
            {
                return offset + ((mask.trailing_zeros() as usize) >> 3);
            }
            #[cfg(not(target_endian = "little"))]
            if let Some(index) = chunk.iter().position(|&b| b == n1 || b == n2) {
                return offset + index;
            }
        }
        offset += 8;
    }
    for (i, &b) in remainder.iter().enumerate() {
        if b == n1 || b == n2 {
            return offset + i;
        }
    }
    bytes.len()
}

/// 256-byte ASCII classification table. Non-ASCII bytes (`>= 0x80`) have all
/// stop flags clear so byte loops always stop on UTF-8 character boundaries.
const BYTE_FLAGS: [u8; 256] = {
    let mut table = [0u8; 256];
    // Whitespace: ' ', '\t', '\n', '\x0c', '\r'.
    let white = [b' ', b'\t', b'\n', 0x0c, b'\r'];
    let mut i = 0;
    while i < white.len() {
        table[white[i] as usize] |=
            FLAG_WHITE | FLAG_NAME_END | FLAG_ATT_NAME_END | FLAG_UNQUOTED_END;
        i += 1;
    }
    table[b'&' as usize] |= FLAG_UNQUOTED_END;
    table[b'/' as usize] |= FLAG_NAME_END | FLAG_ATT_NAME_END;
    table[b'>' as usize] |= FLAG_NAME_END | FLAG_ATT_NAME_END | FLAG_UNQUOTED_END;
    table[b'=' as usize] |= FLAG_ATT_NAME_END;
    table[b'?' as usize] |= FLAG_XML_Q;
    let mut b = b'0';
    while b <= b'9' {
        table[b as usize] |= FLAG_ENTITY_CHAR | FLAG_ATTR_KEY_FAST;
        b += 1;
    }
    let mut b = b'A';
    while b <= b'Z' {
        table[b as usize] |= FLAG_ENTITY_CHAR | FLAG_NON_CANONICAL;
        b += 1;
    }
    let mut b = b'a';
    while b <= b'z' {
        table[b as usize] |= FLAG_ENTITY_CHAR | FLAG_ATTR_KEY_FAST;
        b += 1;
    }
    table[b':' as usize] |= FLAG_ENTITY_CHAR | FLAG_NON_CANONICAL;
    table[b'-' as usize] |= FLAG_ENTITY_CHAR | FLAG_ATTR_KEY_FAST;
    table[b'_' as usize] |= FLAG_ENTITY_CHAR | FLAG_ATTR_KEY_FAST;
    let mut b = 0x80usize;
    while b < 256 {
        table[b] |= FLAG_NON_CANONICAL;
        b += 1;
    }
    table
};

struct CompactLexer<'a> {
    input: &'a str,
    /// The byte offset of the current character.
    byte: usize,
    tokens: Vec<CompactToken>,
    attrs: Vec<CompactAttr>,
    arena: String,
    wide_spans: Vec<(usize, usize)>,
    text: TextBuf,
    text_start: usize,
    /// Conservative hint: `true` when every emitted tag and attribute name is
    /// already in Pandoc's canonical form (ASCII lowercase without namespace
    /// prefix, or uppercase `<!...>` declaration).
    all_canonical: bool,
}

/// Splits `input` into a `Copy`, zero-drop [`CompactTokens`] stream along with
/// a conservative `all_canonical` hint.
pub fn tokenize_compact(input: &str) -> (CompactTokens, bool) {
    // Conservative capacity estimates avoid a full pre-pass over `input` and
    // prevent adversarial over-reservation on inputs like `<=======...`.
    let token_cap = (input.len() / 12).clamp(16, 1 << 20);
    let attr_cap = (input.len() / 24).clamp(8, 1 << 19);
    let mut lexer = CompactLexer {
        input,
        byte: 0,
        tokens: Vec::with_capacity(token_cap),
        attrs: Vec::with_capacity(attr_cap),
        arena: String::new(),
        wide_spans: Vec::new(),
        text: TextBuf::Empty,
        text_start: 0,
        all_canonical: true,
    };
    lexer.data();
    (
        CompactTokens {
            tokens: lexer.tokens,
            attrs: lexer.attrs,
            arena: lexer.arena,
            wide_spans: lexer.wide_spans,
        },
        lexer.all_canonical,
    )
}

#[inline]
fn is_white(c: char) -> bool {
    c.is_ascii() && (BYTE_FLAGS[c as usize] & FLAG_WHITE) != 0
}

#[inline]
fn is_unquoted_end_byte(b: u8, xml: bool) -> bool {
    let mask = if xml {
        FLAG_UNQUOTED_END | FLAG_XML_Q
    } else {
        FLAG_UNQUOTED_END
    };
    (BYTE_FLAGS[usize::from(b)] & mask) != 0
}

impl<'a> CompactLexer<'a> {
    #[inline]
    fn eof(&self) -> bool {
        self.byte >= self.input.len()
    }

    #[inline]
    fn head_byte(&self) -> u8 {
        self.input.as_bytes().get(self.byte).copied().unwrap_or(0)
    }

    /// The current character, or NUL at the end of the input as upstream does.
    #[inline]
    fn head(&self) -> char {
        match self.input.as_bytes().get(self.byte) {
            Some(&b) if b < 0x80 => char::from(b),
            Some(_) => self
                .input
                .get(self.byte..)
                .and_then(|rest| rest.chars().next())
                .unwrap_or('\0'),
            None => '\0',
        }
    }

    #[inline]
    fn advance(&mut self) {
        if let Some(&b) = self.input.as_bytes().get(self.byte) {
            if b < 0x80 {
                self.byte += 1;
            } else {
                let c = self
                    .input
                    .get(self.byte..)
                    .and_then(|rest| rest.chars().next())
                    .unwrap_or('\0');
                self.byte += c.len_utf8();
            }
        }
    }

    /// Returns true and moves over ASCII `word` when the input continues with it.
    #[inline]
    fn eat(&mut self, word: &str) -> bool {
        let end = self.byte.saturating_add(word.len());
        if self.input.as_bytes().get(self.byte..end) != Some(word.as_bytes()) {
            return false;
        }
        self.byte = end;
        true
    }

    /// Advances over consecutive ASCII whitespace bytes.
    #[inline]
    fn skip_white(&mut self) {
        let bytes = self.input.as_bytes();
        let mut i = self.byte;
        while i < bytes.len() && (BYTE_FLAGS[usize::from(bytes[i])] & FLAG_WHITE) != 0 {
            i += 1;
        }
        self.byte = i;
    }

    /// Advances until a byte has any flag in `mask` set, or EOF.
    #[inline]
    fn scan_until_mask(&mut self, mask: u8) {
        let bytes = self.input.as_bytes();
        let mut i = self.byte;
        while i < bytes.len() && (BYTE_FLAGS[usize::from(bytes[i])] & mask) == 0 {
            i += 1;
        }
        self.byte = i;
    }

    /// Advances until a byte has any flag in `mask` set, or EOF, returning the
    /// bitwise OR of `BYTE_FLAGS` across all consumed bytes (combined with `init_or`).
    #[inline]
    fn scan_until_mask_or(&mut self, mask: u8, mut or_flags: u8) -> u8 {
        let bytes = self.input.as_bytes();
        let mut i = self.byte;
        while i < bytes.len() {
            let f = BYTE_FLAGS[usize::from(bytes[i])];
            if (f & mask) != 0 {
                break;
            }
            or_flags |= f;
            i += 1;
        }
        self.byte = i;
        or_flags
    }

    /// Advances until `stop` or EOF. `stop` must be ASCII.
    #[inline]
    fn scan_until_byte(&mut self, stop: u8) {
        self.byte = find_byte(self.input.as_bytes(), self.byte, stop);
    }

    /// Advances until `stop1`, `stop2`, or EOF. Both bytes must be ASCII.
    #[inline]
    fn scan_until_two(&mut self, stop1: u8, stop2: u8) {
        self.byte = find_two_bytes(self.input.as_bytes(), self.byte, stop1, stop2);
    }

    #[inline]
    fn push_text_range(&mut self, range: std::ops::Range<usize>, start: usize) {
        if range.is_empty() {
            return;
        }
        if self.text.is_empty() {
            self.text_start = start;
        }
        self.text.push_range(self.input, &mut self.arena, range);
    }

    #[inline]
    fn push_text_char_ref(&mut self, char_ref: CharRef, start: usize) {
        if self.text.is_empty() {
            self.text_start = start;
        }
        self.text
            .push_char_ref(self.input, &mut self.arena, char_ref);
    }

    #[inline]
    fn flush_text(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let start = self.text_start;
        let text = self.text.take_span(&self.arena, &mut self.wide_spans);
        self.tokens.push(CompactToken::new(
            CompactKind::Text,
            text,
            to_byte_span(start, self.byte),
            AttrRange::default(),
        ));
    }

    #[inline]
    fn push_token(&mut self, kind: CompactKind, text: TextSpan, attrs: AttrRange, start: usize) {
        self.flush_text();
        self.tokens.push(CompactToken::new(
            kind,
            text,
            to_byte_span(start, self.byte),
            attrs,
        ));
    }

    /// The data state: text, character references and the start of markup.
    fn data(&mut self) {
        let bytes = self.input.as_bytes();
        let len = bytes.len();
        while self.byte < len {
            let mark = self.byte;
            match bytes[mark] {
                b'&' => {
                    self.byte = mark + 1;
                    let decoded = self.char_ref(None, mark);
                    self.push_text_char_ref(decoded, mark);
                }
                b'<' => {
                    self.byte = mark + 1;
                    self.tag_open(mark);
                }
                _ => self.text_run(mark),
            }
        }
        self.flush_text();
    }

    /// Moves over text up to the next `&` or `<` and appends it.
    #[inline]
    fn text_run(&mut self, mark: usize) {
        let bytes = self.input.as_bytes();
        let end = find_two_bytes(bytes, mark + 1, b'<', b'&');
        self.byte = end;
        if self.text.is_empty() {
            let followed_by_tag = end == bytes.len()
                || (bytes[end] == b'<'
                    && match bytes.get(end + 1).copied() {
                        Some(b) if b.is_ascii_alphabetic() => true,
                        Some(b'/') => bytes.get(end + 2).is_some_and(u8::is_ascii_alphabetic),
                        _ => false,
                    });
            if followed_by_tag {
                let span = encode_span(mark, end - mark, false, &mut self.wide_spans);
                self.tokens.push(CompactToken::new(
                    CompactKind::Text,
                    span,
                    to_byte_span(mark, end),
                    AttrRange::default(),
                ));
                return;
            }
            self.text_start = mark;
            self.text = TextBuf::Slice(mark, end);
            return;
        }
        self.text.push_range(self.input, &mut self.arena, mark..end);
    }

    /// The input after `<`.
    #[inline]
    fn tag_open(&mut self, mark: usize) {
        let bytes = self.input.as_bytes();
        let Some(&b0) = bytes.get(self.byte) else {
            self.push_text_range(mark..self.byte, mark);
            return;
        };
        if b0.is_ascii_lowercase() {
            let name_start = self.byte;
            let mut p = name_start + 1;
            while p < bytes.len() && (bytes[p].is_ascii_lowercase() || bytes[p].is_ascii_digit()) {
                p += 1;
            }
            if p < bytes.len() {
                let bp = bytes[p];
                if bp == b'>' && (b0 != b's' || &bytes[name_start..p] != b"script") {
                    self.byte = p + 1;
                    let span = encode_span(name_start, p - name_start, false, &mut self.wide_spans);
                    self.push_token(CompactKind::Open, span, AttrRange::default(), mark);
                    return;
                }
                if (BYTE_FLAGS[usize::from(bp)] & FLAG_WHITE) != 0
                    && (b0 != b's' || &bytes[name_start..p] != b"script")
                {
                    let name_span =
                        encode_span(name_start, p - name_start, false, &mut self.wide_spans);
                    self.byte = p;
                    self.tag_after_name(mark, name_span, TagType::Normal, false);
                    return;
                }
            }
            let tag_type = if b0 == b's' && self.at_script() {
                TagType::Script
            } else {
                TagType::Normal
            };
            self.byte = name_start + 1;
            self.tag(mark, name_start, tag_type, false);
            return;
        }
        match b0 {
            b'/' => {
                self.byte += 1;
                self.close_tag_open(mark);
            }
            b'!' => {
                let bang_byte = self.byte;
                self.byte += 1;
                self.markup_declaration(mark, bang_byte);
            }
            b'>' => {
                self.byte += 1;
                self.push_text_range(mark..self.byte, mark);
            }
            b'?' => {
                let q_byte = self.byte;
                self.byte += 1;
                let next = self.head();
                if next.is_alphabetic() {
                    self.advance();
                    self.tag(mark, q_byte, TagType::Xml, false);
                } else {
                    self.push_text_range(mark..self.byte, mark);
                }
            }
            _ => {
                let head = self.head();
                if head.is_alphabetic() {
                    let tag_type = if matches!(b0, b's' | b'S') && self.at_script() {
                        TagType::Script
                    } else {
                        TagType::Normal
                    };
                    let name_start = self.byte;
                    self.advance();
                    self.tag(mark, name_start, tag_type, false);
                } else {
                    self.push_text_range(mark..self.byte, mark);
                }
            }
        }
    }

    /// Returns true when the input continues with `script` and the end of a tag name.
    fn at_script(&self) -> bool {
        // Only ASCII letters have the lower case of a letter of `script`.
        let bytes = self.input.as_bytes();
        if !bytes
            .get(self.byte..self.byte + 6)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"script"))
        {
            return false;
        }
        match bytes.get(self.byte + 6) {
            None => true,
            Some(&b) => (BYTE_FLAGS[usize::from(b)] & (FLAG_NAME_END | FLAG_XML_Q)) != 0,
        }
    }

    /// The input after `</`.
    #[inline]
    fn close_tag_open(&mut self, mark: usize) {
        let bytes = self.input.as_bytes();
        if let Some(&b0) = bytes.get(self.byte)
            && b0.is_ascii_lowercase()
        {
            let name_start = self.byte;
            let mut p = name_start + 1;
            while p < bytes.len() && (bytes[p].is_ascii_lowercase() || bytes[p].is_ascii_digit()) {
                p += 1;
            }
            if p < bytes.len() && bytes[p] == b'>' {
                self.byte = p + 1;
                let span = encode_span(name_start, p - name_start, false, &mut self.wide_spans);
                self.push_token(CompactKind::Close, span, AttrRange::default(), mark);
                return;
            }
            self.byte = name_start + 1;
            self.tag(mark, name_start, TagType::Normal, true);
            return;
        }
        let head = self.head();
        if head.is_alphabetic() || head == '?' || head == '!' {
            let name_start = self.byte;
            self.advance();
            self.tag(mark, name_start, TagType::Normal, true);
        } else if head == '>' {
            self.byte += 1;
            self.push_text_range(mark..self.byte, mark);
        } else if self.eof() {
            self.push_text_range(mark..self.byte, mark);
        } else {
            self.bogus_comment(mark);
        }
    }

    /// The input after `<!`.
    fn markup_declaration(&mut self, mark: usize, bang_byte: usize) {
        if self.eat("--") {
            self.comment(mark);
            return;
        }
        let head = self.head();
        if head.is_alphabetic() {
            self.advance();
            self.tag(mark, bang_byte, TagType::Decl, false);
        } else if self.eat("[CDATA[") {
            self.cdata();
        } else {
            self.bogus_comment(mark);
        }
    }

    fn bogus_comment(&mut self, mark: usize) {
        let start = self.byte;
        self.scan_until_byte(b'>');
        let end = self.byte;
        if !self.eof() && self.head_byte() == b'>' {
            self.byte += 1;
        }
        let span = encode_span(start, end - start, false, &mut self.wide_spans);
        self.push_token(CompactKind::Comment, span, AttrRange::default(), mark);
    }

    fn cdata(&mut self) {
        while !self.eof() {
            if self.eat("]]>") {
                return;
            }
            let mark = self.byte;
            if self.head_byte() == b']' {
                self.byte += 1;
            } else {
                self.scan_until_byte(b']');
            }
            self.push_text_range(mark..self.byte, mark);
        }
    }

    /// The comment states of upstream, after `<!--`.
    fn comment(&mut self, mark: usize) {
        // Flush any buffered text before writing comment content into `self.arena`.
        self.flush_text();
        #[derive(Clone, Copy)]
        enum State {
            Start,
            StartDash,
            Comment,
            EndDash,
            End,
            EndBang,
            EndSpace,
        }
        let mut text = TextBuf::Empty;
        let mut state = State::Start;
        loop {
            if self.eof() {
                break;
            }
            if matches!(state, State::Comment) && self.head_byte() != b'-' {
                let start = self.byte;
                self.scan_until_byte(b'-');
                text.push_range(self.input, &mut self.arena, start..self.byte);
                continue;
            }
            let c_start = self.byte;
            let c = self.head();
            self.advance();
            let c_end = self.byte;
            state = match (state, c) {
                (State::Start, '-') => State::StartDash,
                (State::Start | State::StartDash, '>') => break,
                (State::Start, _) => {
                    text.push_range(self.input, &mut self.arena, c_start..c_end);
                    State::Comment
                }
                (State::StartDash | State::EndDash, '-') => State::End,
                (State::StartDash | State::EndDash, _) => {
                    text.push_range(self.input, &mut self.arena, (c_start - 1)..c_end);
                    State::Comment
                }
                (State::Comment, '-') => State::EndDash,
                (State::Comment, _) => {
                    text.push_range(self.input, &mut self.arena, c_start..c_end);
                    State::Comment
                }
                (State::End | State::EndBang | State::EndSpace, '>') => break,
                (State::End, '-') => {
                    text.push_char(self.input, &mut self.arena, '-');
                    State::End
                }
                (State::End, '!') => State::EndBang,
                (State::End, _) => {
                    text.push_range(self.input, &mut self.arena, (c_start - 2)..c_end);
                    if is_white(c) {
                        State::EndSpace
                    } else {
                        State::Comment
                    }
                }
                (State::EndBang, '-') => {
                    text.push_str(self.input, &mut self.arena, "--!");
                    State::EndDash
                }
                (State::EndBang, _) => {
                    text.push_str(self.input, &mut self.arena, "--!");
                    text.push_range(self.input, &mut self.arena, c_start..c_end);
                    State::Comment
                }
                (State::EndSpace, '-') => State::EndDash,
                (State::EndSpace, _) => {
                    text.push_range(self.input, &mut self.arena, c_start..c_end);
                    if is_white(c) {
                        State::EndSpace
                    } else {
                        State::Comment
                    }
                }
            };
        }
        let content = text.take_span(&self.arena, &mut self.wide_spans);
        self.push_token(CompactKind::Comment, content, AttrRange::default(), mark);
    }

    /// Reads the rest of a tag after the first character of its name.
    fn tag(&mut self, mark: usize, name_start: usize, tag_type: TagType, is_close: bool) {
        let bytes = self.input.as_bytes();
        let xml = tag_type == TagType::Xml;
        let name_mask = if xml {
            FLAG_NAME_END | FLAG_XML_Q
        } else {
            FLAG_NAME_END
        };
        let first_or = BYTE_FLAGS[usize::from(bytes[name_start])];
        let name_or = self.scan_until_mask_or(name_mask, first_or);
        let name_len = self.byte - name_start;
        let name_span = encode_span(name_start, name_len, false, &mut self.wide_spans);
        if self.all_canonical {
            match tag_type {
                TagType::Decl => {
                    let name = self.input.get(name_start..self.byte).unwrap_or("");
                    if name.as_bytes()[1..]
                        .iter()
                        .any(|&b| b >= 0x80 || b.is_ascii_lowercase())
                    {
                        self.all_canonical = false;
                    }
                }
                TagType::Xml => {
                    let name = self.input.get(name_start..self.byte).unwrap_or("");
                    if name
                        .bytes()
                        .any(|b| (BYTE_FLAGS[usize::from(b)] & FLAG_NON_CANONICAL) != 0)
                    {
                        self.all_canonical = false;
                    }
                }
                TagType::Normal | TagType::Script => {
                    if (name_or & FLAG_NON_CANONICAL) != 0 {
                        self.all_canonical = false;
                    }
                }
            }
        }
        // Fast path for attribute-less open and close tags ending immediately with `>`.
        if self.byte < bytes.len() && bytes[self.byte] == b'>' {
            self.byte += 1;
            if is_close {
                self.push_token(CompactKind::Close, name_span, AttrRange::default(), mark);
            } else {
                self.push_token(CompactKind::Open, name_span, AttrRange::default(), mark);
                if tag_type == TagType::Script {
                    self.script_body();
                }
            }
            return;
        }
        self.tag_after_name(mark, name_span, tag_type, is_close);
    }

    fn tag_after_name(
        &mut self,
        mark: usize,
        name_span: TextSpan,
        tag_type: TagType,
        is_close: bool,
    ) {
        let bytes = self.input.as_bytes();
        let xml = tag_type == TagType::Xml;
        let normal = tag_type == TagType::Normal;
        // Fast path for normal open tags with standard double-quoted attributes
        // (lowercase ASCII keys, values free of `&` / `"`). Falls back to the
        // full state machine on any unusual syntax.
        let attr_start = self.attrs.len();
        if !is_close
            && normal
            && self.byte < bytes.len()
            && (BYTE_FLAGS[usize::from(bytes[self.byte])] & FLAG_WHITE) != 0
        {
            let saved_byte = self.byte;
            let mut p = saved_byte;
            let mut fast_ok = false;
            loop {
                while p < bytes.len() && (BYTE_FLAGS[usize::from(bytes[p])] & FLAG_WHITE) != 0 {
                    p += 1;
                }
                if p >= bytes.len() {
                    break;
                }
                if bytes[p] == b'>' {
                    p += 1;
                    fast_ok = true;
                    break;
                }
                let key_start = p;
                while p < bytes.len()
                    && (BYTE_FLAGS[usize::from(bytes[p])] & FLAG_ATTR_KEY_FAST) != 0
                {
                    p += 1;
                }
                if p == key_start
                    || p + 1 >= bytes.len()
                    || bytes[p] != b'='
                    || bytes[p + 1] != b'"'
                {
                    break;
                }
                let key_end = p;
                let val_start = p + 2;
                let val_end = find_two_bytes(bytes, val_start, b'"', b'&');
                if val_end >= bytes.len() || bytes[val_end] != b'"' {
                    break;
                }
                let key_span =
                    encode_span(key_start, key_end - key_start, false, &mut self.wide_spans);
                let val_span =
                    encode_span(val_start, val_end - val_start, false, &mut self.wide_spans);
                self.attrs.push(CompactAttr {
                    key: key_span,
                    value: val_span,
                });
                p = val_end + 1;
                if p >= bytes.len() {
                    break;
                }
                if bytes[p] == b'>' {
                    p += 1;
                    fast_ok = true;
                    break;
                }
                if (BYTE_FLAGS[usize::from(bytes[p])] & FLAG_WHITE) == 0 {
                    break;
                }
            }
            if fast_ok {
                self.byte = p;
                let attr_range = AttrRange {
                    start: attr_start as u32,
                    len: (self.attrs.len() - attr_start) as u32,
                };
                self.push_token(CompactKind::Open, name_span, attr_range, mark);
                if tag_type == TagType::Script {
                    self.script_body();
                }
                return;
            }
            self.attrs.truncate(attr_start);
            self.byte = saved_byte;
        }
        // Flush any buffered text before attribute values may write into `self.arena`.
        self.flush_text();
        let att_name_mask = if xml {
            FLAG_ATT_NAME_END | FLAG_XML_Q
        } else {
            FLAG_ATT_NAME_END
        };
        let unquoted_mask = if xml {
            FLAG_UNQUOTED_END | FLAG_XML_Q
        } else {
            FLAG_UNQUOTED_END
        };
        let mut open_name = false;
        let mut cur_val = TextBuf::Empty;
        let mut has_val = false;
        let flush_val = |cur_val: &mut TextBuf,
                         has_val: &mut bool,
                         open_name: &mut bool,
                         attrs: &mut Vec<CompactAttr>,
                         arena: &String,
                         wide_spans: &mut Vec<(usize, usize)>| {
            if *has_val {
                let val_span = cur_val.take_span(arena, wide_spans);
                if !is_close {
                    if *open_name {
                        if let Some(last) = attrs.last_mut() {
                            last.value = val_span;
                        }
                    } else {
                        attrs.push(CompactAttr {
                            key: TextSpan::EMPTY,
                            value: val_span,
                        });
                    }
                }
                *open_name = false;
                *has_val = false;
            }
        };
        let mut state = TagState::Name;
        let end = loop {
            if self.eof() {
                break TagEnd::Eof;
            }
            let b = self.head_byte();
            match state {
                TagState::Name => {
                    self.advance();
                    match b {
                        _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                            state = TagState::BeforeAttName;
                        }
                        b'/' => state = TagState::SelfClosing,
                        b'>' => break TagEnd::Plain,
                        b'?' if xml => state = TagState::XmlClose,
                        _ => state = TagState::BeforeAttName,
                    }
                }
                TagState::XmlClose => {
                    if b == b'>' {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    state = TagState::BeforeAttName;
                }
                TagState::BeforeAttName => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => self.skip_white(),
                    b'/' => {
                        self.byte += 1;
                        state = TagState::SelfClosing;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    b'\'' | b'"' if !normal => state = TagState::BeforeAttValue,
                    _ => {
                        let start = self.byte;
                        let start_or = BYTE_FLAGS[usize::from(b)];
                        self.advance();
                        let att_or = self.scan_until_mask_or(att_name_mask, start_or);
                        if (att_or & FLAG_NON_CANONICAL) != 0 {
                            self.all_canonical = false;
                        }
                        let key_span =
                            encode_span(start, self.byte - start, false, &mut self.wide_spans);
                        // Fast path: `key="plain"` or `key='plain'` with no `&` entity.
                        if self.byte + 1 < bytes.len() && bytes[self.byte] == b'=' {
                            let q = bytes[self.byte + 1];
                            if q == b'"' || q == b'\'' {
                                let val_start = self.byte + 2;
                                let val_end = find_two_bytes(bytes, val_start, q, b'&');
                                if val_end < bytes.len() && bytes[val_end] == q {
                                    if !is_close {
                                        let value = encode_span(
                                            val_start,
                                            val_end - val_start,
                                            false,
                                            &mut self.wide_spans,
                                        );
                                        self.attrs.push(CompactAttr {
                                            key: key_span,
                                            value,
                                        });
                                    }
                                    open_name = false;
                                    self.byte = val_end + 1;
                                    state = TagState::AfterAttValueQuoted;
                                    continue;
                                }
                            }
                        }
                        if !is_close {
                            self.attrs.push(CompactAttr {
                                key: key_span,
                                value: TextSpan::EMPTY,
                            });
                            open_name = true;
                        }
                        state = TagState::AttName;
                    }
                },
                TagState::AttName => {
                    self.advance();
                    match b {
                        _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                            state = TagState::AfterAttName;
                        }
                        b'/' => state = TagState::SelfClosing,
                        b'=' => state = TagState::BeforeAttValue,
                        b'>' => break TagEnd::Plain,
                        b'?' if xml => state = TagState::XmlClose,
                        _ => state = TagState::AfterAttName,
                    }
                }
                TagState::AfterAttName => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => self.skip_white(),
                    b'/' => {
                        self.byte += 1;
                        state = TagState::SelfClosing;
                    }
                    b'=' => {
                        self.byte += 1;
                        state = TagState::BeforeAttValue;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    b'\'' | b'"' if !normal => {
                        if !is_close {
                            if open_name {
                                open_name = false;
                            } else {
                                self.attrs.push(CompactAttr {
                                    key: TextSpan::EMPTY,
                                    value: TextSpan::EMPTY,
                                });
                            }
                        }
                        state = TagState::BeforeAttValue;
                    }
                    _ => {
                        let start = self.byte;
                        let start_or = BYTE_FLAGS[usize::from(b)];
                        self.advance();
                        let att_or = self.scan_until_mask_or(att_name_mask, start_or);
                        if (att_or & FLAG_NON_CANONICAL) != 0 {
                            self.all_canonical = false;
                        }
                        let key_span =
                            encode_span(start, self.byte - start, false, &mut self.wide_spans);
                        if self.byte + 1 < bytes.len() && bytes[self.byte] == b'=' {
                            let q = bytes[self.byte + 1];
                            if q == b'"' || q == b'\'' {
                                let val_start = self.byte + 2;
                                let val_end = find_two_bytes(bytes, val_start, q, b'&');
                                if val_end < bytes.len() && bytes[val_end] == q {
                                    if !is_close {
                                        let value = encode_span(
                                            val_start,
                                            val_end - val_start,
                                            false,
                                            &mut self.wide_spans,
                                        );
                                        self.attrs.push(CompactAttr {
                                            key: key_span,
                                            value,
                                        });
                                    }
                                    open_name = false;
                                    self.byte = val_end + 1;
                                    state = TagState::AfterAttValueQuoted;
                                    continue;
                                }
                            }
                        }
                        if !is_close {
                            self.attrs.push(CompactAttr {
                                key: key_span,
                                value: TextSpan::EMPTY,
                            });
                            open_name = true;
                        }
                        state = TagState::AttName;
                    }
                },
                TagState::BeforeAttValue => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => self.skip_white(),
                    b'"' | b'\'' => {
                        self.byte += 1;
                        cur_val = TextBuf::Empty;
                        has_val = true;
                        state = TagState::AttValueQuoted(char::from(b));
                    }
                    b'&' => {
                        cur_val = TextBuf::Empty;
                        has_val = true;
                        state = TagState::AttValueUnquoted;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    _ => {
                        let start = self.byte;
                        self.advance();
                        cur_val = TextBuf::Slice(start, self.byte);
                        has_val = true;
                        state = TagState::AttValueUnquoted;
                    }
                },
                TagState::AttValueQuoted(quote) if b != quote as u8 && b != b'&' => {
                    let start = self.byte;
                    self.scan_until_two(quote as u8, b'&');
                    cur_val.push_range(self.input, &mut self.arena, start..self.byte);
                }
                TagState::AttValueQuoted(quote) => {
                    let amp_start = self.byte;
                    self.advance();
                    if b == quote as u8 {
                        flush_val(
                            &mut cur_val,
                            &mut has_val,
                            &mut open_name,
                            &mut self.attrs,
                            &self.arena,
                            &mut self.wide_spans,
                        );
                        state = TagState::AfterAttValueQuoted;
                    } else if b == b'&' {
                        let decoded = self.char_ref(Some(quote), amp_start);
                        cur_val.push_char_ref(self.input, &mut self.arena, decoded);
                    } else {
                        cur_val.push_range(self.input, &mut self.arena, amp_start..self.byte);
                    }
                }
                TagState::AttValueUnquoted if !is_unquoted_end_byte(b, xml) => {
                    let start = self.byte;
                    self.scan_until_mask(unquoted_mask);
                    cur_val.push_range(self.input, &mut self.arena, start..self.byte);
                }
                TagState::AttValueUnquoted => {
                    let amp_start = self.byte;
                    self.advance();
                    match b {
                        _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                            flush_val(
                                &mut cur_val,
                                &mut has_val,
                                &mut open_name,
                                &mut self.attrs,
                                &self.arena,
                                &mut self.wide_spans,
                            );
                            state = TagState::BeforeAttName;
                        }
                        b'>' => {
                            flush_val(
                                &mut cur_val,
                                &mut has_val,
                                &mut open_name,
                                &mut self.attrs,
                                &self.arena,
                                &mut self.wide_spans,
                            );
                            break TagEnd::Plain;
                        }
                        b'?' if xml => {
                            flush_val(
                                &mut cur_val,
                                &mut has_val,
                                &mut open_name,
                                &mut self.attrs,
                                &self.arena,
                                &mut self.wide_spans,
                            );
                            state = TagState::XmlClose;
                        }
                        b'&' => {
                            let decoded = self.char_ref(None, amp_start);
                            cur_val.push_char_ref(self.input, &mut self.arena, decoded);
                        }
                        _ => {
                            cur_val.push_range(self.input, &mut self.arena, amp_start..self.byte);
                        }
                    }
                }
                TagState::AfterAttValueQuoted => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                        self.skip_white();
                        state = TagState::BeforeAttName;
                    }
                    b'/' => {
                        self.byte += 1;
                        state = TagState::SelfClosing;
                    }
                    b'>' => {
                        self.byte += 1;
                        break TagEnd::Plain;
                    }
                    b'?' if xml => {
                        self.byte += 1;
                        state = TagState::XmlClose;
                    }
                    _ => state = TagState::BeforeAttName,
                },
                TagState::SelfClosing => {
                    if b == b'>' && !xml {
                        self.byte += 1;
                        break TagEnd::SelfClose;
                    }
                    state = TagState::BeforeAttName;
                }
            }
        };
        flush_val(
            &mut cur_val,
            &mut has_val,
            &mut open_name,
            &mut self.attrs,
            &self.arena,
            &mut self.wide_spans,
        );
        if is_close {
            self.push_token(CompactKind::Close, name_span, AttrRange::default(), mark);
            return;
        }
        let len = self.attrs.len() - attr_start;
        let attributes = AttrRange {
            start: u32::try_from(attr_start).unwrap_or(u32::MAX),
            len: u32::try_from(len).unwrap_or(u32::MAX),
        };
        match end {
            TagEnd::SelfClose => {
                self.push_token(CompactKind::Open, name_span, attributes, mark);
                self.push_token(CompactKind::Close, name_span, AttrRange::default(), mark);
            }
            TagEnd::Plain => {
                self.push_token(CompactKind::Open, name_span, attributes, mark);
                if tag_type == TagType::Script {
                    self.script_body();
                }
            }
            TagEnd::Eof => {
                self.push_token(CompactKind::Open, name_span, attributes, mark);
            }
        }
    }

    /// The content of a `script` element: text up to `</script`.
    fn script_body(&mut self) {
        let bytes = self.input.as_bytes();
        while self.byte < bytes.len() {
            if bytes[self.byte] == b'<' && bytes.get(self.byte + 1) == Some(&b'/') {
                let start = self.byte;
                self.byte += 2;
                let closes = self.at_script();
                self.byte = start;
                if closes {
                    return;
                }
            }
            let mark = self.byte;
            if bytes[mark] == b'<' {
                self.byte = mark + 1;
            } else {
                self.scan_until_byte(b'<');
            }
            self.push_text_range(mark..self.byte, mark);
        }
    }

    /// Reads a character reference after `&` and returns its decoded form.
    ///
    /// `quote` is the quote character of an attribute value, which ends a reference.
    fn char_ref(&mut self, quote: Option<char>, amp_start: usize) -> CharRef {
        if self.eof() {
            return CharRef::Verbatim(amp_start, self.byte);
        }
        let b = self.head_byte();
        if matches!(b, b'\t' | b'\n' | 0x0c | b' ' | b'<' | b'&')
            || quote.is_some_and(|q| q as u8 == b)
        {
            return CharRef::Verbatim(amp_start, self.byte);
        }
        if b == b'#' {
            let restart = self.byte;
            self.byte += 1;
            let hex = matches!(self.head_byte(), b'x' | b'X');
            if hex {
                self.byte += 1;
            }
            let radix = if hex { 16 } else { 10 };
            let mut value: u32 = 0;
            let mut digits = 0usize;
            while !self.eof() {
                let Some(digit) = char::from(self.head_byte()).to_digit(radix) else {
                    break;
                };
                value = value.saturating_mul(radix).saturating_add(digit);
                digits += 1;
                self.byte += 1;
            }
            if digits == 0 {
                self.byte = restart;
                return CharRef::Verbatim(amp_start, self.byte);
            }
            if !self.eof() && self.head_byte() == b';' {
                self.byte += 1;
            }
            // A Haskell `Text` cannot hold a surrogate: it stores U+FFFD.
            let c = match value {
                0xD800..=0xDFFF => char::REPLACEMENT_CHARACTER,
                _ => char::from_u32(value).unwrap_or('?'),
            };
            return CharRef::Char(c);
        }
        let head = self.head();
        if !head.is_alphabetic() {
            return CharRef::Verbatim(amp_start, self.byte);
        }
        let name_start = self.byte;
        let bytes = self.input.as_bytes();
        while self.byte < bytes.len() {
            let cur_b = bytes[self.byte];
            if cur_b < 0x80 {
                if (BYTE_FLAGS[usize::from(cur_b)] & FLAG_ENTITY_CHAR) == 0 {
                    break;
                }
                self.byte += 1;
            } else {
                let c = self.head();
                if !c.is_alphanumeric() {
                    break;
                }
                self.byte += c.len_utf8();
            }
        }
        if !self.eof() && self.head_byte() == b';' {
            self.byte += 1;
        }
        let name = self.input.get(name_start..self.byte).unwrap_or("");
        match name {
            "quot;" => return CharRef::Static("\""),
            "amp;" => return CharRef::Static("&"),
            "lt;" => return CharRef::Static("<"),
            "gt;" => return CharRef::Static(">"),
            "apos;" => return CharRef::Static("'"),
            "nbsp;" => return CharRef::Static("\u{a0}"),
            _ => {}
        }
        match named_entity(name) {
            Some(text) => CharRef::Static(text),
            None => CharRef::Verbatim(amp_start, self.byte),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_text_spans_do_not_wrap_at_2gib_boundary() {
        assert_eq!(std::mem::size_of::<TextSpan>(), 8);
        assert_eq!(std::mem::size_of::<CompactToken>(), 24);

        let mut wide_spans = Vec::new();
        let compact_max = encode_span(MAX_COMPACT_OFFSET, 12, false, &mut wide_spans);
        assert!(!compact_max.is_wide());
        assert!(compact_max.is_source());
        assert_eq!(compact_max.len(), 12);
        assert!(wide_spans.is_empty());

        let two_gib = 1usize << 31;
        let wide_src = encode_span(two_gib, 5, false, &mut wide_spans);
        assert!(wide_src.is_wide());
        assert!(wide_src.is_source());
        assert_eq!(wide_spans[0], (two_gib, 5));

        let wide_arena = encode_span(two_gib + 123, 7, true, &mut wide_spans);
        assert!(wide_arena.is_wide());
        assert!(!wide_arena.is_source());
        assert_eq!(wide_spans[1], (two_gib + 123, 7));

        let wide_len = encode_span(4, WIDE_SPAN_LEN as usize, false, &mut wide_spans);
        assert!(wide_len.is_wide());
        assert!(wide_len.is_source());
        assert_eq!(wide_spans[2], (4, WIDE_SPAN_LEN as usize));

        let input = "01234hello_world";
        let arena = "abcdefARENA_TEXT";
        let tokens = CompactTokens {
            tokens: Vec::new(),
            attrs: Vec::new(),
            arena: arena.to_string(),
            wide_spans: vec![(5, 11), (6, 10)],
        };
        let src_span = TextSpan {
            start: 0,
            len: WIDE_SPAN_LEN,
        };
        let arena_span = TextSpan {
            start: 1 | ARENA_BIT,
            len: WIDE_SPAN_LEN,
        };
        assert_eq!(tokens.resolve(input, src_span), "hello_world");
        assert_eq!(tokens.source_slice(input, src_span), Some("hello_world"));
        assert_eq!(tokens.resolve(input, arena_span), "ARENA_TEXT");
        assert_eq!(tokens.source_slice(input, arena_span), None);
    }

    #[test]
    fn count_lt_and_eq_has_no_swar_borrow_overcount() {
        assert_eq!(count_lt_and_eq(b"<======="), (1, 7));
        assert_eq!(count_lt_and_eq(b"<=======<======="), (2, 14));
        assert_eq!(count_lt_and_eq(b"<<<<<<<<"), (8, 0));
        assert_eq!(count_lt_and_eq(b"========"), (0, 8));
        assert_eq!(count_lt_and_eq(b"a<b=c<d=e<f=g<h="), (4, 4));
        let repeated = "<=======".repeat(128);
        assert_eq!(count_lt_and_eq(repeated.as_bytes()), (128, 128 * 7));
    }
}
