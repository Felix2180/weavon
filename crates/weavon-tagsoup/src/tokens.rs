//! The tag tokenizer: a port of `tagsoup` 0.14.8 (`Text.HTML.TagSoup.Specification`
//! and `Text.HTML.TagSoup.Implementation`), the library that Pandoc reads HTML with.
//!
//! The tokenizer is lenient. It never fails: broken markup becomes text, a
//! comment or a tag with odd attributes, exactly as `tagsoup` gives them,
//! because the tree that Pandoc builds depends on the exact token list.
//!
//! The port joins the two upstream steps (the character state machine and the
//! grouping of its output) into one pass, so that memory use is linear in the
//! number of tokens and not in the number of characters.

use std::borrow::Cow;

use weavon_ast::Text;
use weavon_core::shared::{named_entity, show_string};

/// One token of the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    /// An open tag with its attributes in source order.
    Open(Text, Vec<(Text, Text)>),
    /// A close tag.
    Close(Text),
    /// Text. It is never empty.
    Text(Text),
    /// A comment.
    Comment(Text),
}

/// A token with the position of its first character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// The token type and its content.
    pub kind: TokenKind,
    /// The 1-based line.
    pub line: u32,
    /// The 1-based column. A tab moves to the next multiple of 8, plus 1.
    pub column: u32,
    /// Byte range of a markup token in the input.
    pub bytes: std::ops::Range<usize>,
}

/// A borrowed attribute key and value pair.
pub type BorrowedAttr<'a> = (Cow<'a, str>, Cow<'a, str>);

/// A contiguous range of attributes inside [`BorrowedTokens::attrs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AttrRange {
    /// Start index in [`BorrowedTokens::attrs`].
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

/// One borrowed token of the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BorrowedTokenKind<'a> {
    /// An open tag with the range of its attributes in [`BorrowedTokens::attrs`].
    Open(Cow<'a, str>, AttrRange),
    /// A close tag.
    Close(Cow<'a, str>),
    /// Text. It is never empty.
    Text(Cow<'a, str>),
    /// A comment.
    Comment(Cow<'a, str>),
}

/// A borrowed token with its byte span in the source input.
///
/// Line and column positions are computed lazily on demand with
/// [`line_column_at`] or [`BorrowedToken::position`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorrowedToken<'a> {
    /// The token type and its content.
    pub kind: BorrowedTokenKind<'a>,
    /// Start and end byte offsets `(start, end)` of the token in the input.
    /// Offsets saturate at `u32::MAX` for inputs exceeding 4 GiB.
    pub bytes: (u32, u32),
}

impl BorrowedToken<'_> {
    /// Returns the start byte offset of this token in the input.
    #[inline]
    pub fn start_byte(&self) -> usize {
        self.bytes.0 as usize
    }

    /// Returns the end byte offset of this token in the input.
    #[inline]
    pub fn end_byte(&self) -> usize {
        self.bytes.1 as usize
    }

    /// Returns the byte range of this token in the input as `Range<usize>`.
    #[inline]
    pub fn byte_range(&self) -> std::ops::Range<usize> {
        self.bytes.0 as usize..self.bytes.1 as usize
    }

    /// Computes the 1-based `(line, column)` of this token in `input`.
    ///
    /// A tab advances to the next multiple of 8, plus 1.
    #[inline]
    pub fn position(&self, input: &str) -> (u32, u32) {
        line_column_at(input, self.start_byte())
    }
}

/// A byte-checkpoint index for constant-time 1-based `(line, column)` lookups.
///
/// Stores `(line, column)` at every 256-byte boundary so any lookup scans at
/// most 255 bytes, even on a single-line multi-megabyte input.
#[derive(Debug, Clone)]
pub struct LineIndex {
    checkpoints: Vec<(u32, u32)>,
}

impl LineIndex {
    const STRIDE: usize = 256;

    /// Builds a checkpoint index over `input` in one linear pass.
    pub fn new(input: &str) -> Self {
        let bytes = input.as_bytes();
        let count = bytes.len() / Self::STRIDE + 1;
        let mut checkpoints = Vec::with_capacity(count);
        let mut line = 1u32;
        let mut column = 1u32;
        checkpoints.push((line, column));
        let mut offset = 0usize;
        while offset + Self::STRIDE <= bytes.len() {
            advance_line_column(bytes, offset, offset + Self::STRIDE, &mut line, &mut column);
            offset += Self::STRIDE;
            checkpoints.push((line, column));
        }
        Self { checkpoints }
    }

    /// Returns the 1-based `(line, column)` at `byte_offset` in `input` in O(1) time.
    pub fn position(&self, input: &str, byte_offset: usize) -> (u32, u32) {
        let target = byte_offset.min(input.len());
        let chunk = (target / Self::STRIDE).min(self.checkpoints.len().saturating_sub(1));
        let (mut line, mut column) = self.checkpoints.get(chunk).copied().unwrap_or((1, 1));
        advance_line_column(
            input.as_bytes(),
            chunk * Self::STRIDE,
            target,
            &mut line,
            &mut column,
        );
        (line, column)
    }
}

/// Computes the 1-based `(line, column)` at `byte_offset` in `input`.
///
/// A tab moves to the next multiple of 8, plus 1, matching `tagsoup`.
/// `byte_offset` is clamped to `input.len()`.
pub fn line_column_at(input: &str, byte_offset: usize) -> (u32, u32) {
    let mut line = 1u32;
    let mut column = 1u32;
    advance_line_column(
        input.as_bytes(),
        0,
        byte_offset.min(input.len()),
        &mut line,
        &mut column,
    );
    (line, column)
}

#[inline]
fn advance_line_column(bytes: &[u8], start: usize, end: usize, line: &mut u32, column: &mut u32) {
    for &b in bytes.get(start..end).unwrap_or(&[]) {
        match b {
            b'\n' => {
                *line = line.saturating_add(1);
                *column = 1;
            }
            b'\t' => {
                let rest = column.saturating_sub(1) % 8;
                *column = column.saturating_add(8 - rest);
            }
            // A UTF-8 continuation byte is part of the character before it.
            _ if b & 0xC0 == 0x80 => {}
            _ => *column = column.saturating_add(1),
        }
    }
}

#[inline]
fn to_byte_span(start: usize, end: usize) -> (u32, u32) {
    (
        u32::try_from(start).unwrap_or(u32::MAX),
        u32::try_from(end).unwrap_or(u32::MAX),
    )
}

/// The borrowed token stream and flat attribute table returned by [`tokenize_borrowed`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BorrowedTokens<'a> {
    /// Tokens in source order.
    pub tokens: Vec<BorrowedToken<'a>>,
    /// All open-tag attributes stored contiguously in one vector.
    pub attrs: Vec<BorrowedAttr<'a>>,
}

impl<'a> BorrowedTokens<'a> {
    /// Returns the attribute slice for an open tag's [`AttrRange`].
    #[inline]
    pub fn attrs(&self, range: AttrRange) -> &[BorrowedAttr<'a>] {
        self.attrs.get(range.as_range()).unwrap_or_default()
    }

    /// Returns a mutable attribute slice for an open tag's [`AttrRange`].
    #[inline]
    pub fn attrs_mut(&mut self, range: AttrRange) -> &mut [BorrowedAttr<'a>] {
        self.attrs.get_mut(range.as_range()).unwrap_or_default()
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

/// A zero-copy-first text accumulator.
enum TextBuf {
    Empty,
    Slice(usize, usize),
    Owned(String),
}

impl TextBuf {
    #[inline]
    fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    #[inline]
    fn push_range(&mut self, input: &str, range: std::ops::Range<usize>) {
        if range.is_empty() {
            return;
        }
        match self {
            Self::Empty => *self = Self::Slice(range.start, range.end),
            Self::Slice(_, end) if *end == range.start => *end = range.end,
            Self::Slice(start, end) => {
                let first = input.get(*start..*end).unwrap_or("");
                let next = input.get(range).unwrap_or("");
                let mut owned = String::with_capacity(first.len() + next.len());
                owned.push_str(first);
                owned.push_str(next);
                *self = Self::Owned(owned);
            }
            Self::Owned(owned) => {
                if let Some(next) = input.get(range) {
                    owned.push_str(next);
                }
            }
        }
    }

    fn push_str(&mut self, input: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        match self {
            Self::Empty => *self = Self::Owned(text.to_owned()),
            Self::Slice(start, end) => {
                let first = input.get(*start..*end).unwrap_or("");
                let mut owned = String::with_capacity(first.len() + text.len());
                owned.push_str(first);
                owned.push_str(text);
                *self = Self::Owned(owned);
            }
            Self::Owned(owned) => owned.push_str(text),
        }
    }

    fn push_char(&mut self, input: &str, c: char) {
        match self {
            Self::Empty => *self = Self::Owned(String::from(c)),
            Self::Slice(start, end) => {
                let first = input.get(*start..*end).unwrap_or("");
                let mut owned = String::with_capacity(first.len() + c.len_utf8());
                owned.push_str(first);
                owned.push(c);
                *self = Self::Owned(owned);
            }
            Self::Owned(owned) => owned.push(c),
        }
    }

    #[inline]
    fn push_char_ref(&mut self, input: &str, char_ref: CharRef) {
        match char_ref {
            CharRef::Verbatim(start, end) => self.push_range(input, start..end),
            CharRef::Static(text) => self.push_str(input, text),
            CharRef::Char(c) => self.push_char(input, c),
        }
    }

    #[inline]
    fn take<'a>(&mut self, input: &'a str) -> Cow<'a, str> {
        match std::mem::replace(self, Self::Empty) {
            Self::Empty => Cow::Borrowed(""),
            Self::Slice(start, end) => Cow::Borrowed(input.get(start..end).unwrap_or("")),
            Self::Owned(owned) => Cow::Owned(owned),
        }
    }
}

/// Decoded result of a character reference, avoiding heap allocations on lookup.
enum CharRef {
    Verbatim(usize, usize),
    Static(&'static str),
    Char(char),
}

/// A piece of the attribute list of one tag, in the order of the state machine.
enum BorrowedPiece<'a> {
    Name(&'a str),
    Value(TextBuf),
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
const FLAG_TEXT_STOP: u8 = 1 << 1;
const FLAG_NAME_END: u8 = 1 << 2;
const FLAG_ATT_NAME_END: u8 = 1 << 3;
const FLAG_UNQUOTED_END: u8 = 1 << 4;
const FLAG_XML_Q: u8 = 1 << 5;
const FLAG_ENTITY_CHAR: u8 = 1 << 6;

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
    table[b'&' as usize] |= FLAG_TEXT_STOP | FLAG_UNQUOTED_END;
    table[b'<' as usize] |= FLAG_TEXT_STOP;
    table[b'/' as usize] |= FLAG_NAME_END | FLAG_ATT_NAME_END;
    table[b'>' as usize] |= FLAG_NAME_END | FLAG_ATT_NAME_END | FLAG_UNQUOTED_END;
    table[b'=' as usize] |= FLAG_ATT_NAME_END;
    table[b'?' as usize] |= FLAG_XML_Q;
    let mut b = b'0';
    while b <= b'9' {
        table[b as usize] |= FLAG_ENTITY_CHAR;
        b += 1;
    }
    let mut b = b'A';
    while b <= b'Z' {
        table[b as usize] |= FLAG_ENTITY_CHAR;
        b += 1;
    }
    let mut b = b'a';
    while b <= b'z' {
        table[b as usize] |= FLAG_ENTITY_CHAR;
        b += 1;
    }
    table[b':' as usize] |= FLAG_ENTITY_CHAR;
    table[b'-' as usize] |= FLAG_ENTITY_CHAR;
    table[b'_' as usize] |= FLAG_ENTITY_CHAR;
    table
};

struct BorrowedLexer<'a> {
    input: &'a str,
    /// The byte offset of the current character.
    byte: usize,
    tokens: Vec<BorrowedToken<'a>>,
    attrs: Vec<BorrowedAttr<'a>>,
    text: TextBuf,
    text_start: usize,
    /// The attribute pieces of the current tag. The vector stays for the next tag.
    pieces: Vec<BorrowedPiece<'a>>,
}

/// Splits `input` into zero-copy borrowed tokens with a flat attribute table.
///
/// Tag names, attribute names, plain text runs, plain comments, and attribute
/// values without decoded entities borrow directly from `input` as
/// [`Cow::Borrowed`].
pub fn tokenize_borrowed(input: &str) -> BorrowedTokens<'_> {
    // Each `<` starts at most a text token before it and a tag; a tag with
    // `/>` gives two tokens. Counting `=` approximates attribute count.
    let mut tags = 0usize;
    let mut eqs = 0usize;
    for &b in input.as_bytes() {
        if b == b'<' {
            tags += 1;
        } else if b == b'=' {
            eqs += 1;
        }
    }
    let mut lexer = BorrowedLexer {
        input,
        byte: 0,
        tokens: Vec::with_capacity(2 * tags + 1),
        attrs: Vec::with_capacity(eqs),
        text: TextBuf::Empty,
        text_start: 0,
        pieces: Vec::new(),
    };
    lexer.data();
    BorrowedTokens {
        tokens: lexer.tokens,
        attrs: lexer.attrs,
    }
}

/// Splits `input` into tokens.
pub fn tokenize(input: &str) -> Vec<Token> {
    let borrowed = tokenize_borrowed(input);
    let mut attrs = borrowed.attrs.into_iter();
    let mut out = Vec::with_capacity(borrowed.tokens.len());
    let cow_to_text = |c: Cow<'_, str>| match c {
        Cow::Borrowed(s) => Text::new(s),
        Cow::Owned(s) => Text::new(&s),
    };
    let bytes = input.as_bytes();
    let mut cursor = 0usize;
    let mut line = 1u32;
    let mut column = 1u32;
    for token in borrowed.tokens {
        let range = token.byte_range();
        let start = range.start.min(bytes.len());
        if start > cursor {
            advance_line_column(bytes, cursor, start, &mut line, &mut column);
            cursor = start;
        } else if start < cursor {
            (line, column) = line_column_at(input, start);
            cursor = start;
        }
        let kind = match token.kind {
            BorrowedTokenKind::Open(name, attr_range) => {
                let mut tag_attrs = Vec::with_capacity(attr_range.len());
                for _ in 0..attr_range.len() {
                    if let Some((key, value)) = attrs.next() {
                        tag_attrs.push((cow_to_text(key), cow_to_text(value)));
                    }
                }
                TokenKind::Open(cow_to_text(name), tag_attrs)
            }
            BorrowedTokenKind::Close(name) => TokenKind::Close(cow_to_text(name)),
            BorrowedTokenKind::Text(text) => TokenKind::Text(cow_to_text(text)),
            BorrowedTokenKind::Comment(text) => TokenKind::Comment(cow_to_text(text)),
        };
        out.push(Token {
            kind,
            line,
            column,
            bytes: range,
        });
    }
    out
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

impl<'a> BorrowedLexer<'a> {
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

    /// Advances until `stop` or EOF. `stop` must be ASCII.
    #[inline]
    fn scan_until_byte(&mut self, stop: u8) {
        let bytes = self.input.as_bytes();
        let mut i = self.byte;
        while i < bytes.len() && bytes[i] != stop {
            i += 1;
        }
        self.byte = i;
    }

    /// Advances until `stop1`, `stop2`, or EOF. Both bytes must be ASCII.
    #[inline]
    fn scan_until_two(&mut self, stop1: u8, stop2: u8) {
        let bytes = self.input.as_bytes();
        let mut i = self.byte;
        while i < bytes.len() {
            let b = bytes[i];
            if b == stop1 || b == stop2 {
                break;
            }
            i += 1;
        }
        self.byte = i;
    }

    #[inline]
    fn push_text_range(&mut self, range: std::ops::Range<usize>, start: usize) {
        if range.is_empty() {
            return;
        }
        if self.text.is_empty() {
            self.text_start = start;
        }
        self.text.push_range(self.input, range);
    }

    #[inline]
    fn push_text_char_ref(&mut self, char_ref: CharRef, start: usize) {
        if self.text.is_empty() {
            self.text_start = start;
        }
        self.text.push_char_ref(self.input, char_ref);
    }

    #[inline]
    fn flush_text(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let start = self.text_start;
        let text = self.text.take(self.input);
        self.tokens.push(BorrowedToken {
            kind: BorrowedTokenKind::Text(text),
            bytes: to_byte_span(start, self.byte),
        });
    }

    #[inline]
    fn push_token(&mut self, kind: BorrowedTokenKind<'a>, start: usize) {
        self.flush_text();
        self.tokens.push(BorrowedToken {
            kind,
            bytes: to_byte_span(start, self.byte),
        });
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
        self.scan_until_mask(FLAG_TEXT_STOP);
        self.push_text_range(mark..self.byte, mark);
    }

    /// The input after `<`.
    fn tag_open(&mut self, mark: usize) {
        let head = self.head();
        match head {
            '!' => {
                let bang_byte = self.byte;
                self.byte += 1;
                self.markup_declaration(mark, bang_byte);
            }
            '/' => {
                self.byte += 1;
                self.close_tag_open(mark);
            }
            _ if head.is_alphabetic() => {
                let tag_type = if self.at_script() {
                    TagType::Script
                } else {
                    TagType::Normal
                };
                let name_start = self.byte;
                self.advance();
                self.tag(mark, name_start, tag_type, false);
            }
            '>' => {
                self.byte += 1;
                self.push_text_range(mark..self.byte, mark);
            }
            '?' => {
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
            _ => self.push_text_range(mark..self.byte, mark),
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
    fn close_tag_open(&mut self, mark: usize) {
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
        let text = self.input.get(start..end).unwrap_or("");
        self.push_token(BorrowedTokenKind::Comment(Cow::Borrowed(text)), mark);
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
                text.push_range(self.input, start..self.byte);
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
                    text.push_range(self.input, c_start..c_end);
                    State::Comment
                }
                (State::StartDash | State::EndDash, '-') => State::End,
                (State::StartDash | State::EndDash, _) => {
                    text.push_range(self.input, (c_start - 1)..c_end);
                    State::Comment
                }
                (State::Comment, '-') => State::EndDash,
                (State::Comment, _) => {
                    text.push_range(self.input, c_start..c_end);
                    State::Comment
                }
                (State::End | State::EndBang | State::EndSpace, '>') => break,
                (State::End, '-') => {
                    text.push_char(self.input, '-');
                    State::End
                }
                (State::End, '!') => State::EndBang,
                (State::End, _) => {
                    text.push_range(self.input, (c_start - 2)..c_end);
                    if is_white(c) {
                        State::EndSpace
                    } else {
                        State::Comment
                    }
                }
                (State::EndBang, '-') => {
                    text.push_str(self.input, "--!");
                    State::EndDash
                }
                (State::EndBang, _) => {
                    text.push_str(self.input, "--!");
                    text.push_range(self.input, c_start..c_end);
                    State::Comment
                }
                (State::EndSpace, '-') => State::EndDash,
                (State::EndSpace, _) => {
                    text.push_range(self.input, c_start..c_end);
                    if is_white(c) {
                        State::EndSpace
                    } else {
                        State::Comment
                    }
                }
            };
        }
        let content = text.take(self.input);
        self.push_token(BorrowedTokenKind::Comment(content), mark);
    }

    /// Reads the rest of a tag after the first character of its name.
    fn tag(&mut self, mark: usize, name_start: usize, tag_type: TagType, is_close: bool) {
        let mut pieces = std::mem::take(&mut self.pieces);
        let xml = tag_type == TagType::Xml;
        let normal = tag_type == TagType::Normal;
        let name_mask = if xml {
            FLAG_NAME_END | FLAG_XML_Q
        } else {
            FLAG_NAME_END
        };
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
        self.scan_until_mask(name_mask);
        let name = self.input.get(name_start..self.byte).unwrap_or("");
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
                        self.advance();
                        self.scan_until_mask(att_name_mask);
                        let att_name = self.input.get(start..self.byte).unwrap_or("");
                        pieces.push(BorrowedPiece::Name(att_name));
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
                        pieces.push(BorrowedPiece::Value(TextBuf::Empty));
                        state = TagState::BeforeAttValue;
                    }
                    _ => {
                        let start = self.byte;
                        self.advance();
                        self.scan_until_mask(att_name_mask);
                        let att_name = self.input.get(start..self.byte).unwrap_or("");
                        pieces.push(BorrowedPiece::Name(att_name));
                        state = TagState::AttName;
                    }
                },
                TagState::BeforeAttValue => match b {
                    _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => self.skip_white(),
                    b'"' | b'\'' => {
                        self.byte += 1;
                        pieces.push(BorrowedPiece::Value(TextBuf::Empty));
                        state = TagState::AttValueQuoted(char::from(b));
                    }
                    b'&' => {
                        pieces.push(BorrowedPiece::Value(TextBuf::Empty));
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
                        pieces.push(BorrowedPiece::Value(TextBuf::Slice(start, self.byte)));
                        state = TagState::AttValueUnquoted;
                    }
                },
                TagState::AttValueQuoted(quote) if b != quote as u8 && b != b'&' => {
                    let start = self.byte;
                    self.scan_until_two(quote as u8, b'&');
                    if let Some(BorrowedPiece::Value(value)) = pieces.last_mut() {
                        value.push_range(self.input, start..self.byte);
                    }
                }
                TagState::AttValueQuoted(quote) => {
                    let amp_start = self.byte;
                    self.advance();
                    if b == quote as u8 {
                        state = TagState::AfterAttValueQuoted;
                    } else if b == b'&' {
                        let decoded = self.char_ref(Some(quote), amp_start);
                        if let Some(BorrowedPiece::Value(value)) = pieces.last_mut() {
                            value.push_char_ref(self.input, decoded);
                        }
                    } else if let Some(BorrowedPiece::Value(value)) = pieces.last_mut() {
                        value.push_range(self.input, amp_start..self.byte);
                    }
                }
                TagState::AttValueUnquoted if !is_unquoted_end_byte(b, xml) => {
                    let start = self.byte;
                    self.scan_until_mask(unquoted_mask);
                    if let Some(BorrowedPiece::Value(value)) = pieces.last_mut() {
                        value.push_range(self.input, start..self.byte);
                    }
                }
                TagState::AttValueUnquoted => {
                    let amp_start = self.byte;
                    self.advance();
                    match b {
                        _ if (BYTE_FLAGS[usize::from(b)] & FLAG_WHITE) != 0 => {
                            state = TagState::BeforeAttName;
                        }
                        b'>' => break TagEnd::Plain,
                        b'?' if xml => state = TagState::XmlClose,
                        b'&' => {
                            let decoded = self.char_ref(None, amp_start);
                            if let Some(BorrowedPiece::Value(value)) = pieces.last_mut() {
                                value.push_char_ref(self.input, decoded);
                            }
                        }
                        _ => {
                            if let Some(BorrowedPiece::Value(value)) = pieces.last_mut() {
                                value.push_range(self.input, amp_start..self.byte);
                            }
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
        if is_close {
            pieces.clear();
            self.pieces = pieces;
            self.push_token(BorrowedTokenKind::Close(Cow::Borrowed(name)), mark);
            return;
        }
        let attributes = group_borrowed_attributes(self.input, &mut pieces, &mut self.attrs);
        self.pieces = pieces;
        match end {
            TagEnd::SelfClose => {
                self.push_token(
                    BorrowedTokenKind::Open(Cow::Borrowed(name), attributes),
                    mark,
                );
                self.push_token(BorrowedTokenKind::Close(Cow::Borrowed(name)), mark);
            }
            TagEnd::Plain => {
                self.push_token(
                    BorrowedTokenKind::Open(Cow::Borrowed(name), attributes),
                    mark,
                );
                if tag_type == TagType::Script {
                    self.script_body();
                }
            }
            TagEnd::Eof => self.push_token(
                BorrowedTokenKind::Open(Cow::Borrowed(name), attributes),
                mark,
            ),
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
        match named_entity(name) {
            Some(text) => CharRef::Static(text),
            None => CharRef::Verbatim(amp_start, self.byte),
        }
    }
}

/// Appends the grouped attributes of one tag into the flat `attrs` vector,
/// as the upstream function `atts` does, and leaves `pieces` empty.
fn group_borrowed_attributes<'a>(
    input: &'a str,
    pieces: &mut Vec<BorrowedPiece<'a>>,
    attrs: &mut Vec<BorrowedAttr<'a>>,
) -> AttrRange {
    let start = attrs.len();
    let mut open_name = false;
    for piece in pieces.drain(..) {
        match piece {
            BorrowedPiece::Name(name) => {
                attrs.push((Cow::Borrowed(name), Cow::Borrowed("")));
                open_name = true;
            }
            BorrowedPiece::Value(mut value) => {
                let value = value.take(input);
                match attrs.last_mut() {
                    Some(last) if open_name => last.1 = value,
                    _ => attrs.push((Cow::Borrowed(""), value)),
                }
                open_name = false;
            }
        }
    }
    let len = attrs.len() - start;
    AttrRange {
        start: u32::try_from(start).unwrap_or(u32::MAX),
        len: u32::try_from(len).unwrap_or(u32::MAX),
    }
}

/// Appends an open tag and its attributes to the output.
pub fn render_open(name: &str, attributes: &[(Text, Text)], out: &mut String) {
    render_open_with_end(
        name,
        attributes.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        "",
        out,
    );
}

/// Appends an open tag and its borrowed attributes to the output.
pub fn render_open_borrowed(name: &str, attributes: &[BorrowedAttr<'_>], out: &mut String) {
    render_open_with_end(
        name,
        attributes.iter().map(|(k, v)| (k.as_ref(), v.as_ref())),
        "",
        out,
    );
}

fn render_open_with_end<'a>(
    name: &str,
    attributes: impl IntoIterator<Item = (&'a str, &'a str)>,
    end: &str,
    out: &mut String,
) {
    out.push('<');
    out.push_str(name);
    for (key, value) in attributes {
        match (key.is_empty(), value.is_empty()) {
            (true, true) => out.push_str(" \"\""),
            (false, true) => {
                out.push(' ');
                out.push_str(key);
            }
            (true, false) => {
                out.push_str(" \"");
                escape_into(value, out);
                out.push('"');
            }
            (false, false) => {
                out.push(' ');
                out.push_str(key);
                out.push_str("=\"");
                escape_into(value, out);
                out.push('"');
            }
        }
    }
    if name.starts_with('?') {
        out.push_str(" ?");
    }
    out.push_str(end);
    out.push('>');
}

/// Selects the HTML tags that use special rendering rules.
pub struct RenderOptions {
    /// Tests a lowercase name for short empty tag syntax.
    pub minimize: fn(&str) -> bool,
    /// Tests a lowercase name for unescaped text content.
    pub raw: fn(&str) -> bool,
}

/// Appends the rendered HTML tokens to the output.
pub fn render(tokens: &[TokenKind], options: &RenderOptions, out: &mut String) {
    let mut tokens = tokens.iter().peekable();
    let mut raw_name = None;
    while let Some(token) = tokens.next() {
        match token {
            TokenKind::Open(name, attributes) => {
                let lowercase = name.to_ascii_lowercase();
                if matches!(tokens.peek(), Some(TokenKind::Close(close)) if close == name)
                    && (options.minimize)(&lowercase)
                {
                    render_open_with_end(
                        name,
                        attributes.iter().map(|(k, v)| (k.as_str(), v.as_str())),
                        " /",
                        out,
                    );
                    tokens.next();
                } else {
                    render_open(name, attributes, out);
                    if raw_name.is_none() && (options.raw)(&lowercase) {
                        raw_name = Some(name);
                    }
                }
            }
            TokenKind::Close(name) => {
                if raw_name == Some(name) {
                    raw_name = None;
                }
                render_close(name, out);
            }
            TokenKind::Text(text) if raw_name.is_some() => out.push_str(text),
            TokenKind::Text(text) => escape_into(text, out),
            TokenKind::Comment(text) => render_comment(text, out),
        }
    }
}

/// Renders a close tag.
pub fn render_close(name: &str, out: &mut String) {
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

/// Renders a comment. A `-->` inside the text becomes `-- >`.
pub fn render_comment(text: &str, out: &mut String) {
    out.push_str("<!--");
    out.push_str(&text.replace("-->", "-- >"));
    out.push_str("-->");
}

/// Escapes text as the `escapeXML` function of upstream does.
pub fn escape_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
}

/// Shows a token as the Haskell function `show` does for a `tagsoup` tag.
/// Pandoc gives this text as its error message when it cannot read a token.
pub fn show_token(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Open(name, attributes) => show_open(
            name,
            attributes.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        ),
        TokenKind::Close(name) => format!("TagClose {}", show_string(name)),
        TokenKind::Text(text) => format!("TagText {}", show_string(text)),
        TokenKind::Comment(text) => format!("TagComment {}", show_string(text)),
    }
}

/// Shows a borrowed token as the Haskell function `show` does for a `tagsoup` tag.
pub fn show_borrowed_token(kind: &BorrowedTokenKind<'_>, attrs: &[BorrowedAttr<'_>]) -> String {
    match kind {
        BorrowedTokenKind::Open(name, range) => show_open(
            name,
            attrs
                .get(range.as_range())
                .unwrap_or_default()
                .iter()
                .map(|(k, v)| (k.as_ref(), v.as_ref())),
        ),
        BorrowedTokenKind::Close(name) => format!("TagClose {}", show_string(name)),
        BorrowedTokenKind::Text(text) => format!("TagText {}", show_string(text)),
        BorrowedTokenKind::Comment(text) => format!("TagComment {}", show_string(text)),
    }
}

fn show_open<'a>(name: &str, attributes: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut out = String::new();
    out.push_str("TagOpen ");
    out.push_str(&show_string(name));
    out.push_str(" [");
    for (index, (key, value)) in attributes.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('(');
        out.push_str(&show_string(key));
        out.push(',');
        out.push_str(&show_string(value));
        out.push(')');
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Pandoc 3.13 prints this text for `<dfn><button rowspan="2" data-k="v"></button></dfn>`.
    #[test]
    fn shows_a_token_as_haskell_does() {
        let token = open("button", &[("rowspan", "2"), ("data-k", "v")]);
        assert_eq!(
            show_token(&token),
            r#"TagOpen "button" [("rowspan","2"),("data-k","v")]"#
        );
        assert_eq!(show_token(&close("div")), r#"TagClose "div""#);
        assert_eq!(
            show_token(&text("a\"b\n\u{e9}1")),
            r#"TagText "a\"b\n\233\&1""#
        );
    }

    fn kinds(input: &str) -> Vec<TokenKind> {
        tokenize(input)
            .into_iter()
            .map(|token| token.kind)
            .collect()
    }

    fn open(name: &str, attributes: &[(&str, &str)]) -> TokenKind {
        TokenKind::Open(
            weavon_ast::Text::new(name),
            attributes
                .iter()
                .map(|(key, value)| (Text::new(key), Text::new(value)))
                .collect(),
        )
    }

    fn text(value: &str) -> TokenKind {
        TokenKind::Text(weavon_ast::Text::new(value))
    }

    fn close(name: &str) -> TokenKind {
        TokenKind::Close(weavon_ast::Text::new(name))
    }

    #[test]
    fn malformed_numeric_references_preserve_token_byte_ranges() {
        for prefix in ["&#;", "&#x "] {
            let input = format!("{prefix}<math><mi>é</mi></math>");
            let tokens = tokenize(&input);
            let markup: Vec<_> = tokens
                .iter()
                .filter(|token| !matches!(token.kind, TokenKind::Text(_)))
                .map(|token| input.get(token.bytes.clone()))
                .collect();
            assert_eq!(
                markup,
                [Some("<math>"), Some("<mi>"), Some("</mi>"), Some("</math>")]
            );
            assert_eq!(tokens[0].kind, text(prefix));
        }
    }

    #[test]
    fn reads_tags_text_and_positions() {
        let tokens = tokenize("<p>a\n\t<b x=1>c</b>");
        let positions: Vec<(u32, u32)> = tokens.iter().map(|t| (t.line, t.column)).collect();
        assert_eq!(positions, vec![(1, 1), (1, 4), (2, 9), (2, 16), (2, 17)]);
        assert_eq!(
            kinds("<p>a\n\t<b x=1>c</b>"),
            vec![
                open("p", &[]),
                text("a\n\t"),
                open("b", &[("x", "1")]),
                text("c"),
                close("b"),
            ]
        );
    }

    // The expected values come from Pandoc 3.13 with `-f html+raw_html`.
    #[test]
    fn reads_attribute_forms() {
        assert_eq!(
            kinds("<foo a=\"1\" b='2' c=3 d e=\"\" \"q\" x=y/>"),
            vec![open(
                "foo",
                &[
                    ("a", "1"),
                    ("b", "2"),
                    ("c", "3"),
                    ("d", ""),
                    ("e", ""),
                    ("\"q\"", ""),
                    ("x", "y/")
                ]
            )]
        );
        assert_eq!(kinds("<b =x>"), vec![open("b", &[("=x", "")])]);
        assert_eq!(kinds("<b x= >"), vec![open("b", &[("x", "")])]);
        assert_eq!(
            kinds("<b x=a\"b y=c'd>"),
            vec![open("b", &[("x", "a\"b"), ("y", "c'd")])]
        );
        assert_eq!(kinds("<bar/>"), vec![open("bar", &[]), close("bar")]);
        assert_eq!(
            kinds("</b c>x</b/>"),
            vec![close("b"), text("x"), close("b")]
        );
        assert_eq!(kinds("<a</p>"), vec![open("a<", &[("p", "")])]);
        assert_eq!(kinds("<a href=\"x"), vec![open("a", &[("href", "x")])]);
    }

    #[test]
    fn reads_declarations_and_processing_instructions() {
        assert_eq!(
            kinds("<!DOCTYPE html PUBLIC \"a b\">"),
            vec![open(
                "!DOCTYPE",
                &[("html", ""), ("PUBLIC", ""), ("", "a b")]
            )]
        );
        assert_eq!(
            kinds("<?xml version=\"1.0\"?>x"),
            vec![open("?xml", &[("version", "1.0")]), text("x")]
        );
        assert_eq!(kinds("a<![CDATA[c<b>]]>d"), vec![text("ac<b>d")]);
        assert_eq!(kinds("<?> <? k ?>"), vec![text("<?> <? k ?>")]);
    }

    #[test]
    fn reads_broken_markup_as_text() {
        assert_eq!(
            kinds("a < b <> c </> d <1"),
            vec![text("a < b <> c </> d <1")]
        );
        assert_eq!(kinds("x</"), vec![text("x</")]);
        assert_eq!(
            kinds("</ f><!><!x>"),
            vec![
                TokenKind::Comment(" f".into()),
                TokenKind::Comment(weavon_ast::Text::default()),
                open("!x", &[]),
            ]
        );
    }

    #[test]
    fn reads_comments() {
        let comment = |text: &str| TokenKind::Comment(weavon_ast::Text::new(text));
        assert_eq!(kinds("<!----->"), vec![comment("-")]);
        assert_eq!(kinds("<!--->"), vec![comment("")]);
        assert_eq!(kinds("<!-->"), vec![comment("")]);
        assert_eq!(kinds("<!-- x -- y -->"), vec![comment(" x -- y ")]);
        assert_eq!(kinds("<!-- x --!>"), vec![comment(" x ")]);
        assert_eq!(kinds("<!--x-- >"), vec![comment("x-- ")]);
        assert_eq!(kinds("<!-- open</p>"), vec![comment(" open</p>")]);
    }

    #[test]
    fn reads_character_references() {
        assert_eq!(
            kinds("&amp; &copy &nosuch; &#65; &#x41 x"),
            vec![text("& \u{a9} &nosuch; A A x")]
        );
        assert_eq!(kinds("&#0;&#x110000;&#xD800;"), vec![text("\0?\u{fffd}")]);
        assert_eq!(
            kinds("&#x; &# &#xZ; &#x41g"),
            vec![text("&#x; &# &#xZ; Ag")]
        );
        assert_eq!(
            kinds("&ampx; &amp= &copy1 &lt&gt & &; &&amp;"),
            vec![text("&ampx; &= &copy1 <> & &; &&")]
        );
        assert_eq!(
            kinds("<a href=\"a?b=1&copy=2&reg;&c=3\" t='&quot;&#65;'>"),
            vec![open(
                "a",
                &[("href", "a?b=1\u{a9}=2\u{ae}&c=3"), ("t", "\"A")]
            )]
        );
    }

    #[test]
    fn reads_a_script_body_as_one_text() {
        assert_eq!(
            kinds("<script type=\"x\">if (a<b) { \"</p>\" }</SCRIPT>z"),
            vec![
                open("script", &[("type", "x")]),
                text("if (a<b) { \"</p>\" }"),
                close("SCRIPT"),
                text("z"),
            ]
        );
        assert_eq!(
            kinds("<script/>a<b>"),
            vec![
                open("script", &[]),
                close("script"),
                text("a"),
                open("b", &[])
            ]
        );
    }

    #[test]
    fn renders_tags() {
        let mut out = String::new();
        render_open(
            "b",
            &[
                ("x".into(), "a\"b".into()),
                ("y".into(), "c'd".into()),
                ("e".into(), weavon_ast::Text::default()),
            ],
            &mut out,
        );
        render_close("b", &mut out);
        render_comment("x-->y", &mut out);
        assert_eq!(out, "<b x=\"a&quot;b\" y=\"c&#39;d\" e></b><!--x-- >y-->");
    }

    #[test]
    fn borrowed_tokenizer_borrows_plain_html_without_owned_strings() {
        let html = "<p class=\"lead\">Hello <a href=\"https://example.com?a=1&b=2\" title=\"T\">world</a><!-- note --></p>";
        let borrowed = tokenize_borrowed(html);
        for token in &borrowed.tokens {
            match &token.kind {
                BorrowedTokenKind::Open(name, range) => {
                    assert!(matches!(name, Cow::Borrowed(_)), "tag {name:?} was owned");
                    for (k, v) in borrowed.attrs(*range) {
                        assert!(matches!(k, Cow::Borrowed(_)), "key {k:?} was owned");
                        assert!(matches!(v, Cow::Borrowed(_)), "val {v:?} was owned");
                    }
                }
                BorrowedTokenKind::Close(name) => {
                    assert!(matches!(name, Cow::Borrowed(_)), "close {name:?} was owned");
                }
                BorrowedTokenKind::Text(text) => {
                    assert!(matches!(text, Cow::Borrowed(_)), "text {text:?} was owned");
                }
                BorrowedTokenKind::Comment(text) => {
                    assert!(
                        matches!(text, Cow::Borrowed(_)),
                        "comment {text:?} was owned"
                    );
                }
            }
        }
        let mut rendered = String::new();
        if let BorrowedTokenKind::Open(name, range) = &borrowed.tokens[0].kind {
            render_open_borrowed(name, borrowed.attrs(*range), &mut rendered);
        }
        assert_eq!(rendered, "<p class=\"lead\">");
        assert_eq!(
            show_borrowed_token(&borrowed.tokens[0].kind, &borrowed.attrs),
            r#"TagOpen "p" [("class","lead")]"#
        );
    }

    #[test]
    fn line_index_matches_direct_positions_across_checkpoints() {
        let mut input = String::new();
        for (checkpoint, character) in [(256, 'é'), (512, '界'), (768, '🦀'), (1024, '🦀')] {
            input.push_str("\nleft\tright");
            input.push_str(&"x".repeat(checkpoint - 1 - input.len()));
            input.push(character);
        }
        input.push_str("\n\tend");

        let index = LineIndex::new(&input);
        for offset in 0..=input.len() + 1 {
            assert_eq!(
                index.position(&input, offset),
                line_column_at(&input, offset),
                "Byte offset {offset}"
            );
        }
    }

    #[test]
    fn borrowed_token_is_compact_and_computes_lazy_positions() {
        assert!(
            std::mem::size_of::<BorrowedToken<'_>>() <= 48,
            "BorrowedToken grew to {} bytes",
            std::mem::size_of::<BorrowedToken<'_>>()
        );
        let input = "<p>é\n\t<b x=1>c</b>";
        let borrowed = tokenize_borrowed(input);
        let owned = tokenize(input);
        assert_eq!(borrowed.tokens.len(), owned.len());
        for (b, o) in borrowed.tokens.iter().zip(&owned) {
            assert_eq!(b.position(input), (o.line, o.column));
            assert_eq!(b.byte_range(), o.bytes);
            assert_eq!(b.start_byte(), o.bytes.start);
            assert_eq!(b.end_byte(), o.bytes.end);
        }
        assert_eq!(line_column_at("a\tb\nc", 0), (1, 1));
        assert_eq!(line_column_at("a\tb\nc", 2), (1, 9));
        assert_eq!(line_column_at("a\tb\nc", 4), (2, 1));
        assert_eq!(line_column_at("a\tb\nc", 999), (2, 2));
    }
}
