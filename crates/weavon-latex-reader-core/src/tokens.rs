//! The token level: TeX category codes of a plain LaTeX document.
//!
//! The tokenizer keeps byte spans into the input (or a side arena for
//! synthetic and included tokens), so that `Tok` is `Copy` with no per-token
//! heap allocation while preserving exact source text for `raw_tex` and math.

use std::collections::HashMap;

use weavon_ast::Text;

/// The longest environment name that the tokenizer looks for after `\begin`.
const MAX_NAME_LENGTH: usize = 64;
/// The longest verbatim URL argument; a longer one is read as tokens.
const MAX_URL_LENGTH: usize = 8192;

/// High bit of `TextSpan::start`: 0 means slice of `Parser::input`, 1 means
/// slice of `TextPool::arena`.
const ARENA_BIT: u32 = 1 << 31;

/// Maximum byte length representable by either backing store of `TextSpan`
/// (`< 2 GiB`, keeping the high bit reserved for `ARENA_BIT`).
pub const MAX_SPAN_BYTES: usize = (ARENA_BIT - 1) as usize;

/// Error returned when a source buffer, arena, or token index would exceed the
/// configured byte limit or the `TextSpan` representable range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanLimit;

/// Byte range of a token's source text in either the parser's input or its
/// side arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextSpan {
    start: u32,
    len: u32,
}

impl TextSpan {
    #[inline]
    pub fn try_source(start: usize, len: usize) -> Result<Self, SpanLimit> {
        let end = start.checked_add(len).ok_or(SpanLimit)?;
        if end > MAX_SPAN_BYTES {
            return Err(SpanLimit);
        }
        Ok(Self {
            start: start as u32,
            len: len as u32,
        })
    }

    #[inline]
    pub fn try_arena(start: usize, len: usize) -> Result<Self, SpanLimit> {
        let end = start.checked_add(len).ok_or(SpanLimit)?;
        if end > MAX_SPAN_BYTES {
            return Err(SpanLimit);
        }
        Ok(Self {
            start: (start as u32) | ARENA_BIT,
            len: len as u32,
        })
    }

    #[inline]
    pub fn is_source(self) -> bool {
        (self.start & ARENA_BIT) == 0
    }

    #[inline]
    pub fn byte_start(self) -> usize {
        (self.start & !ARENA_BIT) as usize
    }

    #[inline]
    pub fn raw_start(self) -> u32 {
        self.start
    }

    #[inline]
    pub fn len(self) -> usize {
        self.len as usize
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn slice(self, byte_offset: usize, byte_len: usize) -> Self {
        debug_assert!(byte_offset + byte_len <= self.len as usize);
        Self {
            start: self.start + byte_offset as u32,
            len: byte_len as u32,
        }
    }

    #[inline]
    pub fn try_offset_arena(self, delta: u32) -> Result<Self, SpanLimit> {
        if self.is_source() {
            Ok(self)
        } else {
            let start = self
                .byte_start()
                .checked_add(delta as usize)
                .ok_or(SpanLimit)?;
            Self::try_arena(start, self.len())
        }
    }
}

/// Side storage for synthetic / macro-persisted token text and rare inline
/// listing payloads (`\lstinline`, `\mintinline`).
#[derive(Debug)]
pub struct TextPool {
    arena: String,
    inline_codes: Vec<(Option<Text>, TextSpan)>,
    max_arena_bytes: usize,
}

impl Default for TextPool {
    fn default() -> Self {
        Self::with_max_bytes(MAX_SPAN_BYTES)
    }
}

impl TextPool {
    pub fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            arena: String::new(),
            inline_codes: Vec::new(),
            max_arena_bytes: max_bytes.min(MAX_SPAN_BYTES),
        }
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub fn arena_len(&self) -> usize {
        self.arena.len()
    }

    #[inline]
    pub fn check_additional(&self, added: usize) -> Result<(), SpanLimit> {
        let new_len = self.arena.len().checked_add(added).ok_or(SpanLimit)?;
        if new_len > self.max_arena_bytes || new_len > MAX_SPAN_BYTES {
            return Err(SpanLimit);
        }
        Ok(())
    }

    #[inline]
    pub fn resolve<'a>(&'a self, input: &'a str, span: TextSpan) -> &'a str {
        let start = (span.start & !ARENA_BIT) as usize;
        let end = start + span.len as usize;
        if (span.start & ARENA_BIT) == 0 {
            &input[start..end]
        } else {
            &self.arena[start..end]
        }
    }

    pub fn push_str(&mut self, text: &str) -> Result<TextSpan, SpanLimit> {
        self.check_additional(text.len())?;
        let start = self.arena.len();
        let span = TextSpan::try_arena(start, text.len())?;
        self.arena.push_str(text);
        Ok(span)
    }

    pub fn intern_span(&mut self, input: &str, span: TextSpan) -> Result<TextSpan, SpanLimit> {
        if span.is_source() {
            let start = span.start as usize;
            let text = &input[start..start + span.len as usize];
            self.push_str(text)
        } else {
            Ok(span)
        }
    }

    pub fn intern_tok(&mut self, input: &str, tok: &mut Tok) -> Result<(), SpanLimit> {
        tok.span = self.intern_span(input, tok.span)?;
        if let Kind::InlineCode(idx) = tok.kind()
            && let Some(body) = self.inline_codes.get(idx as usize).map(|(_, body)| *body)
            && body.is_source()
        {
            let interned = self.intern_span(input, body)?;
            self.inline_codes[idx as usize].1 = interned;
        }
        Ok(())
    }

    pub fn push_inline_code(
        &mut self,
        language: Option<Text>,
        body: TextSpan,
    ) -> Result<u32, SpanLimit> {
        let idx = u32::try_from(self.inline_codes.len()).map_err(|_| SpanLimit)?;
        self.inline_codes.push((language, body));
        Ok(idx)
    }

    pub fn inline_code<'a>(&'a self, input: &'a str, idx: u32) -> (Option<&'a str>, &'a str) {
        let (language, span) = &self.inline_codes[idx as usize];
        (language.as_deref(), self.resolve(input, *span))
    }

    /// Commits a subset of source-backed `tokens` (e.g. an included file after
    /// truncating at `\endinput` or slicing a subfile) into `self`, copying
    /// only the active byte range of `source` referenced by `tokens`.
    pub fn commit_source_tokens(
        &mut self,
        source: &str,
        temp_pool: &TextPool,
        tokens: &mut [Tok],
    ) -> Result<(), SpanLimit> {
        if tokens.is_empty() {
            return Ok(());
        }
        let mut min_start = usize::MAX;
        let mut max_end = 0usize;
        let mut inline_count = 0usize;
        for tok in tokens.iter() {
            debug_assert!(tok.span.is_source());
            let s = tok.span.byte_start();
            let e = s + tok.span.len();
            min_start = min_start.min(s);
            max_end = max_end.max(e);
            if let Kind::InlineCode(idx) = tok.kind() {
                inline_count += 1;
                let (_, body) = &temp_pool.inline_codes[idx as usize];
                debug_assert!(body.is_source());
                let bs = body.byte_start();
                let be = bs + body.len();
                min_start = min_start.min(bs);
                max_end = max_end.max(be);
            }
        }
        let kept = &source[min_start..max_end];
        self.check_additional(kept.len())?;
        let new_codes = self
            .inline_codes
            .len()
            .checked_add(inline_count)
            .ok_or(SpanLimit)?;
        if u32::try_from(new_codes).is_err() {
            return Err(SpanLimit);
        }
        let arena_base = self.arena.len();
        TextSpan::try_arena(arena_base, kept.len())?;
        self.arena.push_str(kept);
        for tok in tokens.iter_mut() {
            let rel_start = tok.span.byte_start() - min_start;
            tok.span = TextSpan::try_arena(arena_base + rel_start, tok.span.len())?;
            if let Kind::InlineCode(idx) = tok.kind() {
                let (lang, body) = &temp_pool.inline_codes[idx as usize];
                let rel_body = body.byte_start() - min_start;
                let body_span = TextSpan::try_arena(arena_base + rel_body, body.len())?;
                let new_idx = self.push_inline_code(lang.clone(), body_span)?;
                tok.set_kind(Kind::InlineCode(new_idx));
            }
        }
        Ok(())
    }

    /// Merges `other` into `self` and returns `(arena_delta, inline_code_delta)`
    /// to remap tokens originating from `other`.
    pub fn merge_from(&mut self, other: TextPool) -> Result<(u32, u32), SpanLimit> {
        self.check_additional(other.arena.len())?;
        let total_codes = self
            .inline_codes
            .len()
            .checked_add(other.inline_codes.len())
            .ok_or(SpanLimit)?;
        if u32::try_from(total_codes).is_err() {
            return Err(SpanLimit);
        }
        if self.arena.is_empty() && self.inline_codes.is_empty() {
            let max_arena_bytes = self.max_arena_bytes;
            *self = other;
            self.max_arena_bytes = max_arena_bytes;
            return Ok((0, 0));
        }
        let arena_delta = u32::try_from(self.arena.len()).map_err(|_| SpanLimit)?;
        let code_delta = u32::try_from(self.inline_codes.len()).map_err(|_| SpanLimit)?;
        let mut remapped = Vec::with_capacity(other.inline_codes.len());
        for (lang, span) in other.inline_codes {
            remapped.push((lang, span.try_offset_arena(arena_delta)?));
        }
        self.arena.push_str(&other.arena);
        self.inline_codes.extend(remapped);
        Ok((arena_delta, code_delta))
    }

    pub fn remap_tok(tok: &mut Tok, arena_delta: u32, code_delta: u32) -> Result<(), SpanLimit> {
        if arena_delta != 0 {
            tok.span = tok.span.try_offset_arena(arena_delta)?;
        }
        if code_delta != 0
            && let Kind::InlineCode(idx) = tok.kind()
        {
            let new_idx = idx.checked_add(code_delta).ok_or(SpanLimit)?;
            tok.set_kind(Kind::InlineCode(new_idx));
        }
        Ok(())
    }
}

/// One token kind. Compact and `Copy` with no heap allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A control word, without the backslash: `\emph` has text `\emph`.
    Word,
    /// A control symbol, without the backslash: `\%` is `Symbol('%')`.
    Symbol(char),
    /// A run of letters and digits.
    Letters,
    /// One character with no special meaning.
    Other(char),
    /// Spaces and tabs.
    Space,
    /// One end of line.
    Newline,
    /// An end of line and one or more blank lines: a paragraph break.
    Par,
    /// A comment, from `%` to the end of the line.
    Comment,
    /// `{`
    Open,
    /// `}`
    Close,
    /// `$`
    Dollar,
    /// `&`
    Tab,
    /// `#` with a parameter number, or 0 for a `#` without a digit.
    Param(u8),
    /// `^`
    Sup,
    /// `_`
    Sub,
    /// `~`
    Tilde,
    /// The body of `\verb` (with `trim_start`/`trim_end` delimiter bytes trimmed)
    /// or a verbatim argument (`\url`/`\href`, with `0, 0`).
    Verb { trim_start: u8, trim_end: u8 },
    /// An inline listing (`\lstinline`/`\mintinline`), index into `TextPool::inline_codes`.
    InlineCode(u32),
    /// The body of a verbatim environment, up to its `\end`.
    Verbatim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum KindTag {
    Word = 0,
    Symbol = 1,
    Letters = 2,
    Other = 3,
    Space = 4,
    Newline = 5,
    Par = 6,
    Comment = 7,
    Open = 8,
    Close = 9,
    Dollar = 10,
    Tab = 11,
    Param = 12,
    Sup = 13,
    Sub = 14,
    Tilde = 15,
    Verb = 16,
    InlineCode = 17,
    Verbatim = 18,
    /// Two or more ASCII `Letters` tokens separated by single `' '` spaces.
    /// `payload` holds the word count (`>= 2`), representing `2 * payload - 1`
    /// logical tokens (`Letters, Space, Letters, ...`).
    TextRun = 19,
}

impl Kind {
    #[inline]
    fn encode(self) -> (KindTag, u32) {
        match self {
            Kind::Word => (KindTag::Word, 0),
            Kind::Symbol(c) => (KindTag::Symbol, c as u32),
            Kind::Letters => (KindTag::Letters, 0),
            Kind::Other(c) => (KindTag::Other, c as u32),
            Kind::Space => (KindTag::Space, 0),
            Kind::Newline => (KindTag::Newline, 0),
            Kind::Par => (KindTag::Par, 0),
            Kind::Comment => (KindTag::Comment, 0),
            Kind::Open => (KindTag::Open, 0),
            Kind::Close => (KindTag::Close, 0),
            Kind::Dollar => (KindTag::Dollar, 0),
            Kind::Tab => (KindTag::Tab, 0),
            Kind::Param(n) => (KindTag::Param, u32::from(n)),
            Kind::Sup => (KindTag::Sup, 0),
            Kind::Sub => (KindTag::Sub, 0),
            Kind::Tilde => (KindTag::Tilde, 0),
            Kind::Verb {
                trim_start,
                trim_end,
            } => (
                KindTag::Verb,
                u32::from(trim_start) | (u32::from(trim_end) << 8),
            ),
            Kind::InlineCode(idx) => (KindTag::InlineCode, idx),
            Kind::Verbatim => (KindTag::Verbatim, 0),
        }
    }
}

/// A token with its source span and its macro expansion depth.
///
/// Line and column numbers are computed on demand from the byte offset in
/// `span` rather than stored per token, keeping `Tok` to 16 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tok {
    pub span: TextSpan,
    payload: u32,
    /// The number of macro expansions that made this token. Source tokens have 0.
    pub depth: u16,
    tag: KindTag,
    /// A control sequence copied by `\let` before it had a macro definition.
    pub frozen: bool,
}

const _: () = assert!(std::mem::size_of::<Tok>() <= 16);

impl Tok {
    #[inline(always)]
    pub const fn from_raw(tag: KindTag, payload: u32, span: TextSpan) -> Self {
        Self {
            span,
            payload,
            depth: 0,
            tag,
            frozen: false,
        }
    }

    #[inline(always)]
    pub fn tag(&self) -> KindTag {
        self.tag
    }

    /// The count of `bump` steps that read this token. A run of words is
    /// its words and the spaces between them.
    #[inline]
    pub fn bump_count(&self) -> usize {
        if self.tag == KindTag::TextRun {
            self.raw_payload() as usize * 2 - 1
        } else {
            1
        }
    }

    #[inline(always)]
    pub fn raw_payload(&self) -> u32 {
        self.payload
    }

    #[inline]
    pub fn new(kind: Kind, span: TextSpan) -> Self {
        let (tag, payload) = kind.encode();
        Self {
            span,
            payload,
            depth: 0,
            tag,
            frozen: false,
        }
    }

    #[inline]
    pub fn with_meta(kind: Kind, span: TextSpan, depth: u16, frozen: bool) -> Self {
        let (tag, payload) = kind.encode();
        Self {
            span,
            payload,
            depth,
            tag,
            frozen,
        }
    }

    #[inline]
    pub fn kind(&self) -> Kind {
        match self.tag {
            KindTag::Word => Kind::Word,
            KindTag::Symbol => Kind::Symbol(char::from_u32(self.payload).unwrap_or('\0')),
            KindTag::Letters => Kind::Letters,
            KindTag::Other => Kind::Other(char::from_u32(self.payload).unwrap_or('\0')),
            KindTag::Space => Kind::Space,
            KindTag::Newline => Kind::Newline,
            KindTag::Par => Kind::Par,
            KindTag::Comment => Kind::Comment,
            KindTag::Open => Kind::Open,
            KindTag::Close => Kind::Close,
            KindTag::Dollar => Kind::Dollar,
            KindTag::Tab => Kind::Tab,
            KindTag::Param => Kind::Param(self.payload as u8),
            KindTag::Sup => Kind::Sup,
            KindTag::Sub => Kind::Sub,
            KindTag::Tilde => Kind::Tilde,
            KindTag::Verb => Kind::Verb {
                trim_start: self.payload as u8,
                trim_end: (self.payload >> 8) as u8,
            },
            KindTag::InlineCode => Kind::InlineCode(self.payload),
            KindTag::Verbatim => Kind::Verbatim,
            KindTag::TextRun => Kind::Letters,
        }
    }

    #[inline]
    pub fn set_kind(&mut self, kind: Kind) {
        let (tag, payload) = kind.encode();
        self.tag = tag;
        self.payload = payload;
    }

    #[inline]
    pub fn text<'a>(&self, input: &'a str, pool: &'a TextPool) -> &'a str {
        pool.resolve(input, self.span)
    }

    #[inline]
    pub fn word<'a>(&self, input: &'a str, pool: &'a TextPool) -> Option<&'a str> {
        if self.tag == KindTag::Word {
            let text = pool.resolve(input, self.span);
            Some(text.strip_prefix('\\').unwrap_or(text))
        } else {
            None
        }
    }

    #[inline]
    pub fn is_word(&self, name: &str, input: &str, pool: &TextPool) -> bool {
        if self.tag != KindTag::Word || self.span.len() != name.len() + 1 {
            return false;
        }
        let text = pool.resolve(input, self.span);
        text.as_bytes().first() == Some(&b'\\') && &text[1..] == name
    }

    #[inline]
    pub fn verb_body<'a>(&self, input: &'a str, pool: &'a TextPool) -> &'a str {
        let text = pool.resolve(input, self.span);
        if let Kind::Verb {
            trim_start,
            trim_end,
        } = self.kind()
        {
            &text[trim_start as usize..text.len() - trim_end as usize]
        } else {
            text
        }
    }
}

/// Computes the 1-based `(line, column)` of a byte offset in `input`.
#[cfg(test)]
pub fn line_column_at(input: &str, byte_offset: usize) -> (u32, u32) {
    let clamped = byte_offset.min(input.len());
    let prefix = input.get(..clamped).unwrap_or(input);
    let mut line = 1u32;
    let mut last_nl = 0usize;
    for (idx, b) in prefix.bytes().enumerate() {
        if b == b'\n' {
            line = line.saturating_add(1);
            last_nl = idx + 1;
        }
    }
    let col = prefix[last_nl..].chars().count() + 1;
    (line, u32::try_from(col).unwrap_or(u32::MAX))
}

/// Result of tokenizing the primary document input.
pub struct Tokenized {
    pub tokens: Vec<Tok>,
    pub logical_tokens: usize,
    pub has_text_runs: bool,
    pub has_part: bool,
    pub has_chapter: bool,
    pub input_is_ascii: bool,
}

/// Splits the primary input into tokens with source spans pointing into `input`.
pub fn tokenize(
    input: &str,
    pool: &mut TextPool,
    literate_haskell: bool,
) -> Result<Tokenized, SpanLimit> {
    let base_start = TextSpan::try_source(0, input.len())?.start;
    let input_is_ascii = input.is_ascii();
    let capacity = input.len() / 4 + 32;
    let mut tokenizer = Tokenizer {
        input,
        bytes: input.as_bytes(),
        pos: 0,
        at_letter: false,
        expl_syntax: false,
        literate_haskell,
        input_is_ascii,
        coalesce_text_runs: !literate_haskell,
        extra_logical_tokens: 0,
        has_text_runs: false,
        out: Vec::with_capacity(capacity),
        line_end: 0,
        line_last: HashMap::new(),
        pool,
        base_start,
        has_part: false,
        has_chapter: false,
        stop_at_endinput: false,
        open_groups: 0,
        error: None,
    };
    tokenizer.run()?;
    let logical_tokens = tokenizer.out.len() + tokenizer.extra_logical_tokens;
    Ok(Tokenized {
        tokens: tokenizer.out,
        logical_tokens,
        has_text_runs: tokenizer.has_text_runs,
        has_part: tokenizer.has_part,
        has_chapter: tokenizer.has_chapter,
        input_is_ascii,
    })
}

/// Tokenizes auxiliary text (included files, `\DeclareMathOperator`, etc.) into
/// `pool.arena`, returning tokens whose spans are arena-backed.
pub fn tokenize_into_arena(
    text: &str,
    pool: &mut TextPool,
    literate_haskell: bool,
) -> Result<Vec<Tok>, SpanLimit> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    pool.check_additional(text.len())?;
    let base = pool.arena.len();
    let base_start = TextSpan::try_arena(base, text.len())?.start;
    let capacity = text.len() / 3 + 8;
    let mut tokenizer = Tokenizer {
        input: text,
        bytes: text.as_bytes(),
        pos: 0,
        at_letter: false,
        expl_syntax: false,
        literate_haskell,
        input_is_ascii: text.is_ascii(),
        coalesce_text_runs: false,
        extra_logical_tokens: 0,
        has_text_runs: false,
        out: Vec::with_capacity(capacity),
        line_end: 0,
        line_last: HashMap::new(),
        pool,
        base_start,
        has_part: false,
        has_chapter: false,
        stop_at_endinput: false,
        open_groups: 0,
        error: None,
    };
    tokenizer.run()?;
    let tokens = tokenizer.out;
    pool.arena.push_str(text);
    Ok(tokens)
}

/// Tokenizes an included file with source-relative spans pointing into `text`,
/// stopping immediately at the first top-level `\endinput` so ignored tails are
/// neither tokenized nor retained in the parser's `TextPool`.
pub fn tokenize_for_include(
    text: &str,
    pool: &mut TextPool,
    literate_haskell: bool,
) -> Result<Vec<Tok>, SpanLimit> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let base_start = TextSpan::try_source(0, text.len())?.start;
    let capacity = (text.len() / 3).min(4096) + 8;
    let mut tokenizer = Tokenizer {
        input: text,
        bytes: text.as_bytes(),
        pos: 0,
        at_letter: false,
        expl_syntax: false,
        literate_haskell,
        input_is_ascii: text.is_ascii(),
        coalesce_text_runs: false,
        extra_logical_tokens: 0,
        has_text_runs: false,
        out: Vec::with_capacity(capacity),
        line_end: 0,
        line_last: HashMap::new(),
        pool,
        base_start,
        has_part: false,
        has_chapter: false,
        stop_at_endinput: true,
        open_groups: 0,
        error: None,
    };
    tokenizer.run()?;
    Ok(tokenizer.out)
}

const CLS_OTHER: u8 = 0;
const CLS_ALNUM: u8 = 1;
const CLS_SPACE: u8 = 2;
const CLS_BACKSLASH: u8 = 3;
const CLS_NEWLINE: u8 = 4;
const CLS_OPEN: u8 = 5;
const CLS_CLOSE: u8 = 6;
const CLS_DOLLAR: u8 = 7;
const CLS_TAB: u8 = 8;
const CLS_SUP: u8 = 9;
const CLS_SUB: u8 = 10;
const CLS_TILDE: u8 = 11;
const CLS_HASH: u8 = 12;
const CLS_PERCENT: u8 = 13;
const CLS_NON_ASCII: u8 = 14;

const BYTE_CLASS: [u8; 256] = {
    let mut t = [CLS_OTHER; 256];
    let mut b = b'a';
    while b <= b'z' {
        t[b as usize] = CLS_ALNUM;
        b += 1;
    }
    let mut b = b'A';
    while b <= b'Z' {
        t[b as usize] = CLS_ALNUM;
        b += 1;
    }
    let mut b = b'0';
    while b <= b'9' {
        t[b as usize] = CLS_ALNUM;
        b += 1;
    }
    t[b' ' as usize] = CLS_SPACE;
    t[b'\t' as usize] = CLS_SPACE;
    t[b'\\' as usize] = CLS_BACKSLASH;
    t[b'\n' as usize] = CLS_NEWLINE;
    t[b'{' as usize] = CLS_OPEN;
    t[b'}' as usize] = CLS_CLOSE;
    t[b'$' as usize] = CLS_DOLLAR;
    t[b'&' as usize] = CLS_TAB;
    t[b'^' as usize] = CLS_SUP;
    t[b'_' as usize] = CLS_SUB;
    t[b'~' as usize] = CLS_TILDE;
    t[b'#' as usize] = CLS_HASH;
    t[b'%' as usize] = CLS_PERCENT;
    let mut b = 0x80usize;
    while b < 256 {
        t[b] = CLS_NON_ASCII;
        b += 1;
    }
    t
};

const IS_ASCII_ALPHA: [bool; 256] = {
    let mut t = [false; 256];
    let mut b = b'a';
    while b <= b'z' {
        t[b as usize] = true;
        b += 1;
    }
    let mut b = b'A';
    while b <= b'Z' {
        t[b as usize] = true;
        b += 1;
    }
    t
};

/// Returns `true` if a control word beginning with `(b0, b1)` may require special
/// tokenizer handling (`begingroup`, `begin`, `chapter`, `endgroup`, `ExplSyntax*`,
/// `href`, `lstinline`, `makeat*`, `mintinline`, `nolinkurl`, `par`, `part`, `url`, `verb`).
#[inline(always)]
fn is_tokenizer_special_word(b0: u8, b1: u8) -> bool {
    matches!(
        (b0, b1),
        (b'b', b'e')
            | (b'c', b'h')
            | (b'e', b'n')
            | (b'E', b'x')
            | (b'h', b'r')
            | (b'l', b's')
            | (b'm', b'a' | b'i')
            | (b'n', b'o')
            | (b'p', b'a')
            | (b'u', b'r')
            | (b'v', b'e')
    )
}

struct Tokenizer<'a, 'p> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
    at_letter: bool,
    expl_syntax: bool,
    literate_haskell: bool,
    input_is_ascii: bool,
    coalesce_text_runs: bool,
    extra_logical_tokens: usize,
    has_text_runs: bool,
    out: Vec<Tok>,
    /// The end byte offset of the line that `line_last` describes.
    line_end: usize,
    /// For the rest of the line before `line_end`: the last byte offset of
    /// each character, so that a `\verb` without its end delimiter is
    /// found in constant time.
    line_last: HashMap<char, usize>,
    pool: &'p mut TextPool,
    /// `0` for source spans, or `base | ARENA_BIT` for arena spans (branchless).
    base_start: u32,
    has_part: bool,
    has_chapter: bool,
    /// When true, stops tokenizing at the first top-level `\endinput`.
    stop_at_endinput: bool,
    /// Tracks `{` / `\begingroup` nesting for `stop_at_endinput`.
    open_groups: usize,
    /// Deferred limit error recorded during tokenization.
    error: Option<SpanLimit>,
}

impl<'a> Tokenizer<'a, '_> {
    #[inline]
    fn make_span(&self, start: usize, end: usize) -> TextSpan {
        TextSpan {
            start: self.base_start + start as u32,
            len: (end - start) as u32,
        }
    }

    #[inline]
    fn push_ascii(&mut self, kind: Kind, byte_len: usize) {
        let start = self.pos;
        let end = start + byte_len;
        self.pos = end;
        self.out.push(Tok::new(kind, self.make_span(start, end)));
    }

    /// Emits a token spanning `self.pos..end`.
    #[inline]
    fn take_to(&mut self, kind: Kind, end: usize) {
        let start = self.pos;
        self.pos = end;
        self.out.push(Tok::new(kind, self.make_span(start, end)));
    }

    #[inline]
    fn skip_spaces_from(&self, mut i: usize) -> usize {
        let bytes = self.bytes;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        i
    }

    fn run(&mut self) -> Result<(), SpanLimit> {
        let bytes = self.bytes;
        let len = bytes.len();
        let base_start = self.base_start;
        let is_ascii = self.input_is_ascii;
        let coalesce_runs = self.coalesce_text_runs;
        let track_groups = self.stop_at_endinput;
        let mut fast_bs = !self.at_letter && !self.expl_syntax && !track_groups;
        let mut out = std::mem::take(&mut self.out);
        let mut pos = self.pos;
        let mut prev_escaped_nl = false;
        while pos < len {
            let b = bytes[pos];
            match BYTE_CLASS[usize::from(b)] {
                CLS_ALNUM => {
                    prev_escaped_nl = false;
                    let start = pos;
                    pos += 1;
                    while pos < len && BYTE_CLASS[usize::from(bytes[pos])] == CLS_ALNUM {
                        pos += 1;
                    }
                    if !is_ascii && pos < len && bytes[pos] >= 0x80 {
                        self.out = out;
                        self.pos = start;
                        self.letters_unicode(pos);
                        pos = self.pos;
                        out = std::mem::take(&mut self.out);
                    } else if coalesce_runs
                        && pos + 1 < len
                        && bytes[pos] == b' '
                        && BYTE_CLASS[usize::from(bytes[pos + 1])] == CLS_ALNUM
                    {
                        let mut run_end = pos;
                        let mut words = 1u32;
                        let mut scan = pos;
                        while scan + 1 < len
                            && bytes[scan] == b' '
                            && BYTE_CLASS[usize::from(bytes[scan + 1])] == CLS_ALNUM
                        {
                            let mut w_end = scan + 2;
                            while w_end < len && BYTE_CLASS[usize::from(bytes[w_end])] == CLS_ALNUM
                            {
                                w_end += 1;
                            }
                            if !is_ascii && w_end < len && bytes[w_end] >= 0x80 {
                                break;
                            }
                            run_end = w_end;
                            words += 1;
                            scan = w_end;
                        }
                        if words >= 2 {
                            out.push(Tok::from_raw(
                                KindTag::TextRun,
                                words,
                                TextSpan {
                                    start: base_start + start as u32,
                                    len: (run_end - start) as u32,
                                },
                            ));
                            self.extra_logical_tokens += (words as usize) * 2 - 2;
                            self.has_text_runs = true;
                            pos = run_end;
                        } else {
                            out.push(Tok::from_raw(
                                KindTag::Letters,
                                0,
                                TextSpan {
                                    start: base_start + start as u32,
                                    len: (pos - start) as u32,
                                },
                            ));
                        }
                    } else {
                        out.push(Tok::from_raw(
                            KindTag::Letters,
                            0,
                            TextSpan {
                                start: base_start + start as u32,
                                len: (pos - start) as u32,
                            },
                        ));
                        if pos < len && bytes[pos] == b' ' {
                            let sp_start = pos;
                            pos += 1;
                            if pos < len && BYTE_CLASS[usize::from(bytes[pos])] == CLS_SPACE {
                                pos += 1;
                                while pos < len && BYTE_CLASS[usize::from(bytes[pos])] == CLS_SPACE
                                {
                                    pos += 1;
                                }
                            }
                            out.push(Tok::from_raw(
                                KindTag::Space,
                                0,
                                TextSpan {
                                    start: base_start + sp_start as u32,
                                    len: (pos - sp_start) as u32,
                                },
                            ));
                        }
                    }
                }
                CLS_SPACE => {
                    let start = pos;
                    pos += 1;
                    if pos < len && BYTE_CLASS[usize::from(bytes[pos])] == CLS_SPACE {
                        pos += 1;
                        while pos < len && BYTE_CLASS[usize::from(bytes[pos])] == CLS_SPACE {
                            pos += 1;
                        }
                    }
                    out.push(Tok::from_raw(
                        KindTag::Space,
                        0,
                        TextSpan {
                            start: base_start + start as u32,
                            len: (pos - start) as u32,
                        },
                    ));
                }
                CLS_BACKSLASH => {
                    // Fast inline path for common ASCII control words and symbols when
                    // no special catcode or `\endinput` stop mode is active.
                    if fast_bs {
                        let start = pos;
                        let mut end = start + 1;
                        while end < len && IS_ASCII_ALPHA[usize::from(bytes[end])] {
                            end += 1;
                        }
                        if end == len || bytes[end] < 0x80 {
                            let word_len = end - (start + 1);
                            if word_len == 0 {
                                if end < len {
                                    let next_b = bytes[end];
                                    if next_b != b'\n' {
                                        prev_escaped_nl = false;
                                        out.push(Tok::from_raw(
                                            KindTag::Symbol,
                                            u32::from(next_b),
                                            TextSpan {
                                                start: base_start + start as u32,
                                                len: 2,
                                            },
                                        ));
                                        pos = start + 2;
                                        continue;
                                    }
                                }
                            } else if word_len < 3
                                || !is_tokenizer_special_word(bytes[start + 1], bytes[start + 2])
                            {
                                prev_escaped_nl = false;
                                out.push(Tok::from_raw(
                                    KindTag::Word,
                                    0,
                                    TextSpan {
                                        start: base_start + start as u32,
                                        len: (end - start) as u32,
                                    },
                                ));
                                pos = end;
                                continue;
                            }
                        }
                    }
                    self.out = out;
                    self.pos = pos;
                    self.control_sequence();
                    pos = self.pos;
                    out = std::mem::take(&mut self.out);
                    fast_bs = !self.at_letter && !self.expl_syntax && !track_groups;
                    prev_escaped_nl = out
                        .last()
                        .is_some_and(|t| t.tag == KindTag::Symbol && t.payload == u32::from(b'\n'));
                }
                CLS_NEWLINE => {
                    let start = pos;
                    let mut end = start + 1;
                    if !prev_escaped_nl && end < len && !matches!(bytes[end], b' ' | b'\t' | b'\n')
                    {
                        out.push(Tok::from_raw(
                            KindTag::Newline,
                            0,
                            TextSpan {
                                start: base_start + start as u32,
                                len: 1,
                            },
                        ));
                        pos = end;
                        continue;
                    }
                    let mut breaks = 0u32;
                    let mut after_spaces;
                    loop {
                        after_spaces = end;
                        while after_spaces < len && matches!(bytes[after_spaces], b' ' | b'\t') {
                            after_spaces += 1;
                        }
                        if after_spaces < len && bytes[after_spaces] == b'\n' {
                            end = after_spaces + 1;
                            breaks += 1;
                        } else {
                            break;
                        }
                    }
                    let at_end = !track_groups && after_spaces >= len;
                    let tag = if breaks == 0 && !at_end && !prev_escaped_nl {
                        KindTag::Newline
                    } else {
                        KindTag::Par
                    };
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        tag,
                        0,
                        TextSpan {
                            start: base_start + start as u32,
                            len: (end - start) as u32,
                        },
                    ));
                    pos = end;
                }
                CLS_OPEN => {
                    prev_escaped_nl = false;
                    if track_groups {
                        self.open_groups += 1;
                    }
                    out.push(Tok::from_raw(
                        KindTag::Open,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_CLOSE => {
                    prev_escaped_nl = false;
                    if track_groups {
                        self.open_groups = self.open_groups.saturating_sub(1);
                    }
                    out.push(Tok::from_raw(
                        KindTag::Close,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_OTHER => {
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        KindTag::Other,
                        u32::from(b),
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_DOLLAR => {
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        KindTag::Dollar,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_TAB => {
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        KindTag::Tab,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_SUP => {
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        KindTag::Sup,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_SUB => {
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        KindTag::Sub,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_TILDE => {
                    prev_escaped_nl = false;
                    out.push(Tok::from_raw(
                        KindTag::Tilde,
                        0,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: 1,
                        },
                    ));
                    pos += 1;
                }
                CLS_HASH => {
                    prev_escaped_nl = false;
                    let (param, n) = match bytes.get(pos + 1).copied() {
                        Some(d @ b'0'..=b'9') => (u32::from(d - b'0'), 2u32),
                        _ => (0u32, 1u32),
                    };
                    out.push(Tok::from_raw(
                        KindTag::Param,
                        param,
                        TextSpan {
                            start: base_start + pos as u32,
                            len: n,
                        },
                    ));
                    pos += n as usize;
                }
                CLS_PERCENT => {
                    prev_escaped_nl = false;
                    let start = pos;
                    let mut end = pos + 1;
                    while end < len && bytes[end] != b'\n' {
                        end += 1;
                    }
                    out.push(Tok::from_raw(
                        KindTag::Comment,
                        0,
                        TextSpan {
                            start: base_start + start as u32,
                            len: (end - start) as u32,
                        },
                    ));
                    pos = end;
                }
                _ => {
                    prev_escaped_nl = false;
                    let Some(ch) = self.input[pos..].chars().next() else {
                        break;
                    };
                    if ch.is_alphanumeric() {
                        self.out = out;
                        self.pos = pos;
                        self.letters_unicode(pos + ch.len_utf8());
                        pos = self.pos;
                        out = std::mem::take(&mut self.out);
                    } else {
                        let start = pos;
                        let n = ch.len_utf8();
                        out.push(Tok::from_raw(
                            KindTag::Other,
                            ch as u32,
                            TextSpan {
                                start: base_start + start as u32,
                                len: n as u32,
                            },
                        ));
                        pos += n;
                    }
                }
            }
        }
        self.out = out;
        self.pos = pos;
        if let Some(err) = self.error {
            return Err(err);
        }
        Ok(())
    }

    /// Continues scanning a `Kind::Letters` run that contains non-ASCII chars.
    fn letters_unicode(&mut self, mut end: usize) {
        for ch in self.input[end..].chars() {
            if ch.is_alphanumeric() {
                end += ch.len_utf8();
            } else {
                break;
            }
        }
        self.take_to(Kind::Letters, end);
    }

    fn control_sequence(&mut self) {
        let bytes = self.bytes;
        let len = bytes.len();
        let start = self.pos;
        let mut end = start + 1;
        while end < len {
            let b = bytes[end];
            if b.is_ascii_alphabetic()
                || (self.at_letter && b == b'@')
                || (self.expl_syntax && matches!(b, b':' | b'_'))
            {
                end += 1;
            } else if b >= 0x80 {
                if let Some(ch) = self.input[end..].chars().next()
                    && ch.is_alphabetic()
                {
                    end += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if end == start + 1 {
            if start + 1 >= len {
                self.push_ascii(Kind::Other('\\'), 1);
                return;
            }
            let next_b = bytes[start + 1];
            if next_b == b'\n' {
                self.push_ascii(Kind::Symbol('\n'), 2);
                return;
            }
            if next_b < 0x80 {
                self.push_ascii(Kind::Symbol(next_b as char), 2);
            } else if let Some(ch) = self.input[start + 1..].chars().next() {
                let tok_end = start + 1 + ch.len_utf8();
                self.pos = tok_end;
                self.out
                    .push(Tok::new(Kind::Symbol(ch), self.make_span(start, tok_end)));
            }
            return;
        }
        let name = &self.input[start + 1..end];
        if matches!(name, "begingroup" | "endgroup") {
            let after_spaces = self.skip_spaces_from(end);
            let kind = if name == "begingroup" {
                self.open_groups += 1;
                Kind::Open
            } else {
                self.open_groups = self.open_groups.saturating_sub(1);
                Kind::Close
            };
            self.push_ascii(kind, after_spaces - start);
            return;
        }
        if name == "par" {
            self.push_ascii(Kind::Par, end - start);
            return;
        }
        if self.stop_at_endinput && self.open_groups == 0 && name == "endinput" {
            self.pos = len;
            return;
        }
        self.take_to(Kind::Word, end);
        match name {
            "part" => self.has_part = true,
            "chapter" => self.has_chapter = true,
            "makeatletter" => self.at_letter = true,
            "makeatother" => self.at_letter = false,
            "ExplSyntaxOn" => self.expl_syntax = true,
            "ExplSyntaxOff" => self.expl_syntax = false,
            "verb" => self.verb(),
            "lstinline" | "mintinline" => self.inline_listing(name),
            "begin" => self.verbatim_environment(),
            "url" | "href" | "nolinkurl" => self.verbatim_argument(),
            _ => {}
        }
    }

    /// `\verb` takes the text up to the next delimiter on the same line.
    fn verb(&mut self) {
        let bytes = self.bytes;
        let star = usize::from(bytes.get(self.pos) == Some(&b'*'));
        let delim_pos = self.pos + star;
        let Some(delimiter) = self.input[delim_pos..].chars().next() else {
            return;
        };
        if delimiter.is_alphabetic() || delimiter == ' ' || delimiter == '\n' {
            return;
        }
        let delim_len = delimiter.len_utf8();
        let body_start = delim_pos + delim_len;
        if body_start >= self.line_end {
            let mut line_end = body_start;
            while line_end < bytes.len() && bytes[line_end] != b'\n' {
                line_end += 1;
            }
            self.line_end = line_end;
            self.line_last.clear();
            for (offset, ch) in self.input[body_start..line_end].char_indices() {
                self.line_last.insert(ch, body_start + offset);
            }
        }
        if !crate::parse::plain_scans()
            && self
                .line_last
                .get(&delimiter)
                .is_none_or(|&last| last < body_start)
        {
            return;
        }
        let mut close_pos = None;
        for (offset, ch) in self.input[body_start..].char_indices() {
            if ch == delimiter {
                close_pos = Some(body_start + offset);
                break;
            }
            if ch == '\n' {
                break;
            }
        }
        let Some(close_pos) = close_pos else {
            return;
        };
        let end = close_pos + delim_len;
        self.take_to(
            Kind::Verb {
                trim_start: (star + delim_len) as u8,
                trim_end: delim_len as u8,
            },
            end,
        );
    }

    fn skip_spaces_and_single_newline_from(&self, mut pos: usize) -> usize {
        pos = self.skip_spaces_from(pos);
        if self.bytes.get(pos) == Some(&b'\n') {
            let after_nl = self.skip_spaces_from(pos + 1);
            if self.bytes.get(after_nl) != Some(&b'\n') {
                return after_nl;
            }
        }
        pos
    }

    fn inline_listing(&mut self, name: &str) {
        let bytes = self.bytes;
        let mut cur = self.pos + usize::from(bytes.get(self.pos) == Some(&b'*'));
        cur = self.skip_spaces_from(cur);
        let opt_cur = if name == "mintinline" {
            self.skip_spaces_and_single_newline_from(cur)
        } else {
            cur
        };
        let mut language = None;
        if bytes.get(opt_cur) == Some(&b'[') {
            let opt_start = opt_cur + 1;
            let mut opt_end = None;
            let mut brace_depth = 0usize;
            for (chars_seen, (offset, ch)) in self.input[opt_start..].char_indices().enumerate() {
                if ch == '{' {
                    brace_depth += 1;
                } else if ch == '}' {
                    brace_depth = brace_depth.saturating_sub(1);
                } else if ch == ']' && brace_depth == 0 {
                    opt_end = Some(opt_start + offset);
                    break;
                }
                if ch == '\n' || chars_seen >= MAX_URL_LENGTH {
                    break;
                }
            }
            let Some(opt_end) = opt_end else {
                return;
            };
            if name == "lstinline" {
                let text = &self.input[opt_start..opt_end];
                language = text
                    .split(',')
                    .filter_map(|pair| pair.split_once('='))
                    .find(|(key, _)| key.trim() == "language")
                    .map(|(_, value)| {
                        let trimmed = value.trim();
                        let unbraced = trimmed
                            .strip_prefix('{')
                            .and_then(|rest| rest.strip_suffix('}'))
                            .unwrap_or(trimmed);
                        listings_language(unbraced)
                    });
            }
            cur = self.skip_spaces_and_single_newline_from(opt_end + 1);
        } else if name == "mintinline" && opt_cur != cur {
            // A newline before `{lang}` without `[...]` is a parse error in Pandoc.
            return;
        }
        if name == "mintinline" {
            let Some((body_start, body_end)) = self.group_bounds(cur) else {
                return;
            };
            language = Some(weavon_ast::Text::new(&self.input[body_start..body_end]));
            cur = body_end + 1;
        }
        let Some(delimiter) = self.input[cur..].chars().next() else {
            return;
        };
        let (body_start, body_end, total_end) = if delimiter == '{' {
            let Some((bs, be)) = self.group_bounds(cur) else {
                return;
            };
            (bs, be, be + 1)
        } else {
            if delimiter.is_alphanumeric() || delimiter.is_whitespace() {
                return;
            }
            let delim_len = delimiter.len_utf8();
            let bs = cur + delim_len;
            let mut be = None;
            for (chars_seen, (offset, ch)) in self.input[bs..].char_indices().enumerate() {
                if ch == delimiter {
                    be = Some(bs + offset);
                    break;
                }
                if ch == '\n' || chars_seen >= MAX_URL_LENGTH {
                    break;
                }
            }
            let Some(be) = be else {
                return;
            };
            (bs, be, be + delim_len)
        };
        let body_span = self.make_span(body_start, body_end);
        let Ok(idx) = self.pool.push_inline_code(language, body_span) else {
            self.error = Some(SpanLimit);
            self.pos = self.bytes.len();
            return;
        };
        self.take_to(Kind::InlineCode(idx), total_end);
    }

    fn group_bounds(&self, open_pos: usize) -> Option<(usize, usize)> {
        let bytes = self.bytes;
        if bytes.get(open_pos) != Some(&b'{') {
            return None;
        }
        let start = open_pos + 1;
        let mut depth = 0usize;
        let mut i = start;
        let max_end = (start + MAX_URL_LENGTH).min(bytes.len());
        while i < max_end {
            let b = bytes[i];
            if b < 0x80 {
                match b {
                    b'{' => depth += 1,
                    b'}' if depth > 0 => depth -= 1,
                    b'}' => return Some((start, i)),
                    b'\n' => return None,
                    _ => {}
                }
                i += 1;
            } else {
                for (chars_seen, (offset, ch)) in (i - start..).zip(self.input[i..].char_indices())
                {
                    match ch {
                        '{' => depth += 1,
                        '}' if depth > 0 => depth -= 1,
                        '}' => return Some((start, i + offset)),
                        '\n' => return None,
                        _ => {}
                    }
                    if chars_seen >= MAX_URL_LENGTH {
                        return None;
                    }
                }
                return None;
            }
        }
        if i < bytes.len() && bytes[i] == b'}' && depth == 0 {
            return Some((start, i));
        }
        None
    }

    /// The argument of `\url` and the first argument of `\href` are
    /// verbatim: `%` and `#` are characters there.
    fn verbatim_argument(&mut self) {
        let bytes = self.bytes;
        let star = usize::from(bytes.get(self.pos) == Some(&b'*'));
        let mut space_end = self.pos + star;
        while bytes.get(space_end) == Some(&b' ') {
            space_end += 1;
        }
        let spaces = space_end - (self.pos + star);
        let open_pos = space_end;
        let Some((body_start, body_end)) = self.group_bounds(open_pos) else {
            return;
        };
        if star != 0 {
            self.push_ascii(Kind::Other('*'), star);
        }
        if spaces > 0 {
            self.push_ascii(Kind::Space, spaces);
        }
        self.push_ascii(Kind::Open, 1);
        debug_assert_eq!(self.pos, body_start);
        if self.input[body_start..body_end].is_ascii() {
            self.push_ascii(
                Kind::Verb {
                    trim_start: 0,
                    trim_end: 0,
                },
                body_end - body_start,
            );
        } else {
            self.take_to(
                Kind::Verb {
                    trim_start: 0,
                    trim_end: 0,
                },
                body_end,
            );
        }
        self.push_ascii(Kind::Close, 1);
    }

    /// After `\begin{NAME}` of a verbatim environment, the text up to
    /// `\end{NAME}` is one token.
    fn verbatim_environment(&mut self) {
        let bytes = self.bytes;
        let space_end = self.skip_spaces_from(self.pos);
        if bytes.get(space_end) != Some(&b'{') {
            return;
        }
        let name_start = space_end + 1;
        let mut name_end = None;
        for (chars_seen, (offset, ch)) in self.input[name_start..].char_indices().enumerate() {
            if ch == '}' {
                name_end = Some(name_start + offset);
                break;
            }
            if ch == '\n' || chars_seen >= MAX_NAME_LENGTH {
                break;
            }
        }
        let Some(name_end) = name_end else {
            return;
        };
        let name = &self.input[name_start..name_end];
        let is_verbatim_env = matches!(
            name,
            "Verbatim"
                | "comment"
                | "lstlisting"
                | "minted"
                | "verbatim"
                | "filecontents"
                | "filecontents*"
        ) || (self.literate_haskell && name == "code");
        if !is_verbatim_env {
            return;
        }
        if space_end > self.pos {
            self.push_ascii(Kind::Space, space_end - self.pos);
        }
        self.push_ascii(Kind::Open, 1);
        self.take_to(Kind::Letters, name_end);
        self.push_ascii(Kind::Close, 1);
        let end_marker = format!("\\end{{{name}}}");
        let rest = &self.input[self.pos..];
        let body_len = rest.find(&end_marker).unwrap_or(rest.len());
        let body_end = self.pos + body_len;
        self.take_to(Kind::Verbatim, body_end);
    }
}

pub fn listings_language(value: &str) -> Text {
    let mapped = match value {
        "ABAP" => "abap",
        "ACSL" => "acsl",
        "Ada" => "ada",
        "Algol" => "algol",
        "Ant" => "ant",
        "Assembler" => "gnuassembler",
        "Awk" => "awk",
        "Basic" => "purebasic",
        "C" => "objectivec",
        "C++" => "c++",
        "Caml" => "ocaml",
        "Clean" => "clean",
        "Cobol" => "cobol",
        "Delphi" => "delphi",
        "Eiffel" => "eiffel",
        "Elan" => "elan",
        "Euphoria" => "euphoria",
        "Fortran" => "fortran",
        "GAP" => "gap",
        "GCL" => "gcl",
        "Gnuplot" => "gnuplot",
        "Go" => "go",
        "Haskell" => "haskell",
        "HTML" => "html",
        "IDL" => "idl",
        "Java" => "java",
        "JVMIS" => "jvmis",
        "Lingo" => "lingo",
        "Lisp" => "commonlisp",
        "LLVM" => "llvm",
        "Logo" => "logo",
        "Lua" => "lua",
        "make" => "makefile",
        "Mathematica" => "mathematica",
        "Matlab" => "matlab",
        "Mercury" => "mercury",
        "MetaPost" => "metapost",
        "Miranda" => "miranda",
        "Mizar" => "mizar",
        "ML" => "ml",
        "Modula-2" => "modula2",
        "MuPAD" => "mupad",
        "NASTRAN" => "nastran",
        "Oberon-2" => "oberon2",
        "OCL" => "ocl",
        "Octave" => "octave",
        "OORexx" => "oorexx",
        "Oz" => "oz",
        "Pascal" => "pascal",
        "Perl" => "perl",
        "PHP" => "php",
        "PL/I" => "pli",
        "Plasm" => "plasm",
        "PostScript" => "postscript",
        "POV" => "pov",
        "Prolog" => "prolog",
        "Promela" => "promela",
        "PSTricks" => "pstricks",
        "Python" => "python",
        "R" => "r",
        "Reduce" => "reduce",
        "Rexx" => "rexx",
        "RSL" => "rsl",
        "Ruby" => "ruby",
        "S" => "s",
        "SAS" => "sas",
        "Scala" => "scala",
        "Scilab" => "scilab",
        "SHELXL" => "shelxl",
        "Simula" => "simula",
        "SPARQL" => "sparql",
        "SQL" => "sql",
        "Swift" => "swift",
        "TeX" => "latex",
        "VBScript" => "vbscript",
        "Verilog" => "verilog",
        "VHDL" => "vhdl",
        "VRML" => "vrml",
        "XML" => "xml",
        "XSLT" => "xslt",
        _ => value,
    };
    mapped.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_words_symbols_and_groups() {
        let input = "\\emph{a1}\\% x";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        let summary: Vec<(Kind, &str)> = tokens
            .iter()
            .map(|tok| (tok.kind(), tok.text(input, &pool)))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Kind::Word, "\\emph"),
                (Kind::Open, "{"),
                (Kind::Letters, "a1"),
                (Kind::Close, "}"),
                (Kind::Symbol('%'), "\\%"),
                (Kind::Space, " "),
                (Kind::Letters, "x"),
            ]
        );
    }

    #[test]
    fn blank_lines_make_one_paragraph_break() {
        let input = "a\n \n\nb\nc";
        let mut pool = TextPool::default();
        let kinds: Vec<Kind> = tokenize(input, &mut pool, false)
            .expect("tokenize")
            .tokens
            .into_iter()
            .map(|tok| tok.kind())
            .collect();
        assert_eq!(
            kinds,
            vec![
                Kind::Letters,
                Kind::Par,
                Kind::Letters,
                Kind::Newline,
                Kind::Letters,
            ]
        );
    }

    #[test]
    fn verbatim_forms_keep_their_text() {
        let input = "\\verb|a %b|";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        assert!(matches!(tokens[1].kind(), Kind::Verb { .. }));
        assert_eq!(tokens[1].verb_body(input, &pool), "a %b");

        let input = "\\begin{verbatim}x}%\n\\end{verbatim}";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        assert_eq!(tokens[4].kind(), Kind::Verbatim);
        assert_eq!(tokens[4].text(input, &pool), "x}%\n");
        assert!(tokens[5].is_word("end", input, &pool));
    }

    #[test]
    fn positions_count_lines_and_columns() {
        let input = "a\n \\b";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        let last = &tokens[tokens.len() - 1];
        assert_eq!(line_column_at(input, last.span.byte_start()), (2, 2));
    }

    #[test]
    fn tok_size_is_at_most_16_bytes() {
        assert!(std::mem::size_of::<Tok>() <= 16);
    }

    #[test]
    fn text_span_and_pool_reject_bounds_overflow_without_panicking() {
        assert!(TextSpan::try_source(MAX_SPAN_BYTES, 0).is_ok());
        assert_eq!(TextSpan::try_source(MAX_SPAN_BYTES, 1), Err(SpanLimit));
        assert!(TextSpan::try_arena(MAX_SPAN_BYTES, 0).is_ok());
        assert_eq!(TextSpan::try_arena(MAX_SPAN_BYTES, 1), Err(SpanLimit));

        let near_end = TextSpan::try_arena(MAX_SPAN_BYTES - 4, 4).expect("fits");
        assert_eq!(near_end.try_offset_arena(1), Err(SpanLimit));
        assert_eq!(near_end.try_offset_arena(u32::MAX), Err(SpanLimit));

        let mut pool = TextPool::with_max_bytes(8);
        assert!(pool.push_str("12345").is_ok());
        assert_eq!(pool.push_str("6789"), Err(SpanLimit));
        assert_eq!(pool.arena_len(), 5);
        assert_eq!(
            tokenize_into_arena("abcd", &mut pool, false),
            Err(SpanLimit)
        );
        assert_eq!(pool.arena_len(), 5);

        let mut other = TextPool::with_max_bytes(8);
        other.push_str("6789").expect("fits other");
        assert_eq!(pool.merge_from(other), Err(SpanLimit));
        assert_eq!(pool.arena_len(), 5);
    }

    #[test]
    fn unicode_control_words_and_non_letter_symbols() {
        let input = r"\café\α\foo1\'e\_\%\§";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        let summary: Vec<(Kind, &str)> = tokens
            .iter()
            .map(|tok| (tok.kind(), tok.text(input, &pool)))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Kind::Word, r"\café"),
                (Kind::Word, r"\α"),
                (Kind::Word, r"\foo"),
                (Kind::Letters, "1"),
                (Kind::Symbol('\''), r"\'"),
                (Kind::Letters, "e"),
                (Kind::Symbol('_'), r"\_"),
                (Kind::Symbol('%'), r"\%"),
                (Kind::Symbol('§'), r"\§"),
            ]
        );
    }
}
