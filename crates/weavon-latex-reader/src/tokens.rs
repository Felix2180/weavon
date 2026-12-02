//! The token level: TeX category codes of a plain LaTeX document.
//!
//! The tokenizer keeps byte spans into the input (or a side arena for
//! synthetic and included tokens), so that `Tok` is `Copy` with no per-token
//! heap allocation while preserving exact source text for `raw_tex` and math.

use std::collections::HashMap;

use weavon_ast::Text;

use crate::parse::{EnvironmentKind, environment_class};

/// The longest environment name that the tokenizer looks for after `\begin`.
const MAX_NAME_LENGTH: usize = 64;
/// The longest verbatim URL argument; a longer one is read as tokens.
const MAX_URL_LENGTH: usize = 8192;

/// High bit of `TextSpan::start`: 0 means slice of `Parser::input`, 1 means
/// slice of `TextPool::arena`.
const ARENA_BIT: u32 = 1 << 31;

/// Maximum byte length representable by either backing store of `TextSpan`
/// (`< 2 GiB`, keeping the high bit reserved for `ARENA_BIT`).
pub(crate) const MAX_SPAN_BYTES: usize = (ARENA_BIT - 1) as usize;

/// Error returned when a source buffer, arena, or token index would exceed the
/// configured byte limit or the `TextSpan` representable range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpanLimit;

/// Byte range of a token's source text in either the parser's input or its
/// side arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TextSpan {
    start: u32,
    len: u32,
}

impl TextSpan {
    #[inline]
    pub(crate) fn try_source(start: usize, len: usize) -> Result<Self, SpanLimit> {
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
    pub(crate) fn try_arena(start: usize, len: usize) -> Result<Self, SpanLimit> {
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
    pub(crate) fn is_source(self) -> bool {
        (self.start & ARENA_BIT) == 0
    }

    #[inline]
    pub(crate) fn byte_start(self) -> usize {
        (self.start & !ARENA_BIT) as usize
    }

    #[inline]
    pub(crate) fn len(self) -> usize {
        self.len as usize
    }

    #[inline]
    pub(crate) fn slice(self, byte_offset: usize, byte_len: usize) -> Self {
        debug_assert!(byte_offset + byte_len <= self.len as usize);
        Self {
            start: self.start + byte_offset as u32,
            len: byte_len as u32,
        }
    }

    #[inline]
    pub(crate) fn try_offset_arena(self, delta: u32) -> Result<Self, SpanLimit> {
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
pub(crate) struct TextPool {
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
    pub(crate) fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            arena: String::new(),
            inline_codes: Vec::new(),
            max_arena_bytes: max_bytes.min(MAX_SPAN_BYTES),
        }
    }

    #[cfg(test)]
    pub(crate) fn arena_len(&self) -> usize {
        self.arena.len()
    }

    #[inline]
    pub(crate) fn check_additional(&self, added: usize) -> Result<(), SpanLimit> {
        let new_len = self.arena.len().checked_add(added).ok_or(SpanLimit)?;
        if new_len > self.max_arena_bytes || new_len > MAX_SPAN_BYTES {
            return Err(SpanLimit);
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn resolve<'a>(&'a self, input: &'a str, span: TextSpan) -> &'a str {
        let start = (span.start & !ARENA_BIT) as usize;
        let end = start + span.len as usize;
        if (span.start & ARENA_BIT) == 0 {
            &input[start..end]
        } else {
            &self.arena[start..end]
        }
    }

    pub(crate) fn push_str(&mut self, text: &str) -> Result<TextSpan, SpanLimit> {
        self.check_additional(text.len())?;
        let start = self.arena.len();
        let span = TextSpan::try_arena(start, text.len())?;
        self.arena.push_str(text);
        Ok(span)
    }

    pub(crate) fn intern_span(
        &mut self,
        input: &str,
        span: TextSpan,
    ) -> Result<TextSpan, SpanLimit> {
        if span.is_source() {
            let start = span.start as usize;
            let text = &input[start..start + span.len as usize];
            self.push_str(text)
        } else {
            Ok(span)
        }
    }

    pub(crate) fn intern_tok(&mut self, input: &str, tok: &mut Tok) -> Result<(), SpanLimit> {
        tok.span = self.intern_span(input, tok.span)?;
        if let Kind::InlineCode(idx) = tok.kind
            && let Some(body) = self.inline_codes.get(idx as usize).map(|(_, body)| *body)
            && body.is_source()
        {
            let interned = self.intern_span(input, body)?;
            self.inline_codes[idx as usize].1 = interned;
        }
        Ok(())
    }

    pub(crate) fn push_inline_code(
        &mut self,
        language: Option<Text>,
        body: TextSpan,
    ) -> Result<u32, SpanLimit> {
        let idx = u32::try_from(self.inline_codes.len()).map_err(|_| SpanLimit)?;
        self.inline_codes.push((language, body));
        Ok(idx)
    }

    pub(crate) fn inline_code<'a>(
        &'a self,
        input: &'a str,
        idx: u32,
    ) -> (Option<&'a str>, &'a str) {
        let (language, span) = &self.inline_codes[idx as usize];
        (language.as_deref(), self.resolve(input, *span))
    }

    /// Commits a subset of source-backed `tokens` (e.g. an included file after
    /// truncating at `\endinput` or slicing a subfile) into `self`, copying
    /// only the active byte range of `source` referenced by `tokens`.
    pub(crate) fn commit_source_tokens(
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
            if let Kind::InlineCode(idx) = tok.kind {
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
            if let Kind::InlineCode(idx) = &mut tok.kind {
                let (lang, body) = &temp_pool.inline_codes[*idx as usize];
                let rel_body = body.byte_start() - min_start;
                let body_span = TextSpan::try_arena(arena_base + rel_body, body.len())?;
                *idx = self.push_inline_code(lang.clone(), body_span)?;
            }
        }
        Ok(())
    }

    /// Merges `other` into `self` and returns `(arena_delta, inline_code_delta)`
    /// to remap tokens originating from `other`.
    pub(crate) fn merge_from(&mut self, other: TextPool) -> Result<(u32, u32), SpanLimit> {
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

    pub(crate) fn remap_tok(
        tok: &mut Tok,
        arena_delta: u32,
        code_delta: u32,
    ) -> Result<(), SpanLimit> {
        if arena_delta != 0 {
            tok.span = tok.span.try_offset_arena(arena_delta)?;
        }
        if code_delta != 0
            && let Kind::InlineCode(idx) = &mut tok.kind
        {
            *idx = idx.checked_add(code_delta).ok_or(SpanLimit)?;
        }
        Ok(())
    }
}

/// One token kind. Compact and `Copy` with no heap allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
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

/// A token with its source span, its position and its macro expansion depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tok {
    pub(crate) kind: Kind,
    pub(crate) span: TextSpan,
    pub(crate) line: u32,
    pub(crate) column: u32,
    /// The number of macro expansions that made this token. Source tokens have 0.
    pub(crate) depth: u16,
    /// A control sequence copied by `\let` before it had a macro definition.
    pub(crate) frozen: bool,
}

impl Tok {
    #[inline]
    pub(crate) fn text<'a>(&self, input: &'a str, pool: &'a TextPool) -> &'a str {
        pool.resolve(input, self.span)
    }

    #[inline]
    pub(crate) fn word<'a>(&self, input: &'a str, pool: &'a TextPool) -> Option<&'a str> {
        if self.kind == Kind::Word {
            let text = pool.resolve(input, self.span);
            Some(text.strip_prefix('\\').unwrap_or(text))
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn is_word(&self, name: &str, input: &str, pool: &TextPool) -> bool {
        if self.kind != Kind::Word || self.span.len() != name.len() + 1 {
            return false;
        }
        let text = pool.resolve(input, self.span);
        text.as_bytes().first() == Some(&b'\\') && &text[1..] == name
    }

    #[inline]
    pub(crate) fn verb_body<'a>(&self, input: &'a str, pool: &'a TextPool) -> &'a str {
        let text = pool.resolve(input, self.span);
        if let Kind::Verb {
            trim_start,
            trim_end,
        } = self.kind
        {
            &text[trim_start as usize..text.len() - trim_end as usize]
        } else {
            text
        }
    }
}

/// Result of tokenizing the primary document input.
pub(crate) struct Tokenized {
    pub(crate) tokens: Vec<Tok>,
    pub(crate) has_part: bool,
    pub(crate) has_chapter: bool,
}

/// Splits the primary input into tokens with source spans pointing into `input`.
pub(crate) fn tokenize(
    input: &str,
    pool: &mut TextPool,
    literate_haskell: bool,
) -> Result<Tokenized, SpanLimit> {
    let base_start = TextSpan::try_source(0, input.len())?.start;
    let capacity = (input.len() * 2) / 5 + 32;
    let mut tokenizer = Tokenizer {
        input,
        bytes: input.as_bytes(),
        pos: 0,
        line: 1,
        column: 1,
        at_letter: false,
        expl_syntax: false,
        literate_haskell,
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
    Ok(Tokenized {
        tokens: tokenizer.out,
        has_part: tokenizer.has_part,
        has_chapter: tokenizer.has_chapter,
    })
}

/// Tokenizes auxiliary text (included files, `\DeclareMathOperator`, etc.) into
/// `pool.arena`, returning tokens whose spans are arena-backed.
pub(crate) fn tokenize_into_arena(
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
        line: 1,
        column: 1,
        at_letter: false,
        expl_syntax: false,
        literate_haskell,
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
pub(crate) fn tokenize_for_include(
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
        line: 1,
        column: 1,
        at_letter: false,
        expl_syntax: false,
        literate_haskell,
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

struct Tokenizer<'a, 'p> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
    line: u32,
    column: u32,
    at_letter: bool,
    expl_syntax: bool,
    literate_haskell: bool,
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
        let (line, column) = (self.line, self.column);
        self.pos = end;
        self.column += byte_len as u32;
        self.out.push(Tok {
            kind,
            span: self.make_span(start, end),
            line,
            column,
            depth: 0,
            frozen: false,
        });
    }

    /// Emits a token spanning `self.pos..end`, advancing `line`/`column`
    /// accurately for any UTF-8 and newlines inside the span.
    fn take_to(&mut self, kind: Kind, end: usize) {
        let start = self.pos;
        let (line, column) = (self.line, self.column);
        let slice = &self.input[start..end];
        if slice.is_ascii() {
            let mut col = self.column;
            let mut ln = self.line;
            for &b in slice.as_bytes() {
                if b == b'\n' {
                    ln += 1;
                    col = 1;
                } else {
                    col += 1;
                }
            }
            self.line = ln;
            self.column = col;
        } else {
            let mut col = self.column;
            let mut ln = self.line;
            for c in slice.chars() {
                if c == '\n' {
                    ln += 1;
                    col = 1;
                } else {
                    col += 1;
                }
            }
            self.line = ln;
            self.column = col;
        }
        self.pos = end;
        self.out.push(Tok {
            kind,
            span: self.make_span(start, end),
            line,
            column,
            depth: 0,
            frozen: false,
        });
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
        let mut pos = self.pos;
        let mut line = self.line;
        let mut column = self.column;
        while pos < len {
            let b = bytes[pos];
            if b < 0x80 {
                match b {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => {
                        let start = pos;
                        pos += 1;
                        while pos < len && bytes[pos].is_ascii_alphanumeric() {
                            pos += 1;
                        }
                        if pos < len && bytes[pos] >= 0x80 {
                            self.pos = start;
                            self.line = line;
                            self.column = column;
                            self.letters_unicode(pos);
                            pos = self.pos;
                            line = self.line;
                            column = self.column;
                        } else {
                            let n = (pos - start) as u32;
                            self.out.push(Tok {
                                kind: Kind::Letters,
                                span: TextSpan {
                                    start: base_start + start as u32,
                                    len: n,
                                },
                                line,
                                column,
                                depth: 0,
                                frozen: false,
                            });
                            column += n;
                        }
                    }
                    b' ' | b'\t' => {
                        let start = pos;
                        pos += 1;
                        while pos < len && matches!(bytes[pos], b' ' | b'\t') {
                            pos += 1;
                        }
                        let n = (pos - start) as u32;
                        self.out.push(Tok {
                            kind: Kind::Space,
                            span: TextSpan {
                                start: base_start + start as u32,
                                len: n,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        column += n;
                    }
                    b'\\' => {
                        self.pos = pos;
                        self.line = line;
                        self.column = column;
                        self.control_sequence();
                        pos = self.pos;
                        line = self.line;
                        column = self.column;
                    }
                    b'\n' => {
                        self.pos = pos;
                        self.line = line;
                        self.column = column;
                        self.newline();
                        pos = self.pos;
                        line = self.line;
                        column = self.column;
                    }
                    b'{' => {
                        self.open_groups += 1;
                        self.out.push(Tok {
                            kind: Kind::Open,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'}' => {
                        self.open_groups = self.open_groups.saturating_sub(1);
                        self.out.push(Tok {
                            kind: Kind::Close,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'$' => {
                        self.out.push(Tok {
                            kind: Kind::Dollar,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'&' => {
                        self.out.push(Tok {
                            kind: Kind::Tab,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'^' => {
                        self.out.push(Tok {
                            kind: Kind::Sup,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'_' => {
                        self.out.push(Tok {
                            kind: Kind::Sub,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'~' => {
                        self.out.push(Tok {
                            kind: Kind::Tilde,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                    b'#' => {
                        let (kind, n) = match bytes.get(pos + 1).copied() {
                            Some(d @ b'0'..=b'9') => (Kind::Param(d - b'0'), 2u32),
                            _ => (Kind::Param(0), 1u32),
                        };
                        self.out.push(Tok {
                            kind,
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: n,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += n as usize;
                        column += n;
                    }
                    b'%' => {
                        let start = pos;
                        let mut end = pos + 1;
                        while end < len && bytes[end] != b'\n' {
                            end += 1;
                        }
                        if self.input[start..end].is_ascii() {
                            let n = (end - start) as u32;
                            self.out.push(Tok {
                                kind: Kind::Comment,
                                span: TextSpan {
                                    start: base_start + start as u32,
                                    len: n,
                                },
                                line,
                                column,
                                depth: 0,
                                frozen: false,
                            });
                            pos = end;
                            column += n;
                        } else {
                            self.pos = start;
                            self.line = line;
                            self.column = column;
                            self.take_to(Kind::Comment, end);
                            pos = self.pos;
                            line = self.line;
                            column = self.column;
                        }
                    }
                    _ => {
                        self.out.push(Tok {
                            kind: Kind::Other(b as char),
                            span: TextSpan {
                                start: base_start + pos as u32,
                                len: 1,
                            },
                            line,
                            column,
                            depth: 0,
                            frozen: false,
                        });
                        pos += 1;
                        column += 1;
                    }
                }
            } else {
                let Some(ch) = self.input[pos..].chars().next() else {
                    break;
                };
                if ch.is_alphanumeric() {
                    self.pos = pos;
                    self.line = line;
                    self.column = column;
                    self.letters_unicode(pos + ch.len_utf8());
                    pos = self.pos;
                    line = self.line;
                    column = self.column;
                } else {
                    let start = pos;
                    let n = ch.len_utf8();
                    self.out.push(Tok {
                        kind: Kind::Other(ch),
                        span: TextSpan {
                            start: base_start + start as u32,
                            len: n as u32,
                        },
                        line,
                        column,
                        depth: 0,
                        frozen: false,
                    });
                    pos += n;
                    column += 1;
                }
            }
        }
        self.pos = pos;
        self.line = line;
        self.column = column;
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

    /// A newline, or a paragraph break when blank lines follow it.
    fn newline(&mut self) {
        let bytes = self.bytes;
        let len = bytes.len();
        let start = self.pos;
        let mut end = start + 1;
        let mut breaks = 0u32;
        loop {
            let after_spaces = self.skip_spaces_from(end);
            if bytes.get(after_spaces) == Some(&b'\n') {
                end = after_spaces + 1;
                breaks += 1;
            } else {
                break;
            }
        }
        let at_end = self.skip_spaces_from(end) >= len;
        let prev = match self.out.last() {
            Some(tok) if tok.kind == Kind::Space => {
                self.out.len().checked_sub(2).map(|i| &self.out[i])
            }
            other => other,
        };
        let after_escaped_newline = prev.is_some_and(|tok| tok.kind == Kind::Symbol('\n'));
        let kind = if breaks == 0 && !at_end && !after_escaped_newline {
            Kind::Newline
        } else {
            Kind::Par
        };
        let (line, column) = (self.line, self.column);
        self.pos = end;
        self.line += 1 + breaks;
        self.column = 1;
        self.out.push(Tok {
            kind,
            span: self.make_span(start, end),
            line,
            column,
            depth: 0,
            frozen: false,
        });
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
                let after = self.skip_spaces_from(start + 2);
                if bytes.get(after) != Some(&b'\n') {
                    let (line, column) = (self.line, self.column);
                    self.pos = start + 2;
                    self.line = line;
                    self.column = column + 2;
                    self.out.push(Tok {
                        kind: Kind::Symbol('\n'),
                        span: self.make_span(start, start + 2),
                        line,
                        column,
                        depth: 0,
                        frozen: false,
                    });
                    return;
                }
                let (line, column) = (self.line, self.column);
                self.pos = start + 2;
                self.line = line + 1;
                self.column = 1;
                self.out.push(Tok {
                    kind: Kind::Symbol('\n'),
                    span: self.make_span(start, start + 2),
                    line,
                    column,
                    depth: 0,
                    frozen: false,
                });
                return;
            }
            if next_b < 0x80 {
                self.push_ascii(Kind::Symbol(next_b as char), 2);
            } else if let Some(ch) = self.input[start + 1..].chars().next() {
                let tok_end = start + 1 + ch.len_utf8();
                let (line, column) = (self.line, self.column);
                self.pos = tok_end;
                self.column += 2;
                self.out.push(Tok {
                    kind: Kind::Symbol(ch),
                    span: self.make_span(start, tok_end),
                    line,
                    column,
                    depth: 0,
                    frozen: false,
                });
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
        self.push_ascii(Kind::Word, end - start);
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

    fn inline_listing(&mut self, name: &str) {
        let bytes = self.bytes;
        let mut cur = self.pos + usize::from(bytes.get(self.pos) == Some(&b'*'));
        cur = self.skip_spaces_from(cur);
        let mut language = None;
        if bytes.get(cur) == Some(&b'[') {
            let opt_start = cur + 1;
            let mut opt_end = None;
            for (chars_seen, (offset, ch)) in self.input[opt_start..].char_indices().enumerate() {
                if ch == ']' {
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
                    .map(|(_, value)| listings_language(value.trim()));
            }
            cur = self.skip_spaces_from(opt_end + 1);
        }
        if name == "mintinline" {
            let Some((body_start, body_end)) = self.group_bounds(cur) else {
                return;
            };
            language = Some(weavon_ast::Text::new(&self.input[body_start..body_end]));
            cur = self.skip_spaces_from(body_end + 1);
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
        if !matches!(
            environment_class(name, self.literate_haskell).kind,
            EnvironmentKind::Verbatim | EnvironmentKind::FileContents
        ) {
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

pub(crate) fn listings_language(value: &str) -> Text {
    match value {
        "C" => "objectivec".into(),
        _ => value.chars().flat_map(char::to_lowercase).collect(),
    }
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
            .map(|tok| (tok.kind, tok.text(input, &pool)))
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
            .map(|tok| tok.kind)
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
        assert!(matches!(tokens[1].kind, Kind::Verb { .. }));
        assert_eq!(tokens[1].verb_body(input, &pool), "a %b");

        let input = "\\begin{verbatim}x}%\n\\end{verbatim}";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        assert_eq!(tokens[4].kind, Kind::Verbatim);
        assert_eq!(tokens[4].text(input, &pool), "x}%\n");
        assert!(tokens[5].is_word("end", input, &pool));
    }

    #[test]
    fn positions_count_lines_and_columns() {
        let input = "a\n \\b";
        let mut pool = TextPool::default();
        let tokens = tokenize(input, &mut pool, false).expect("tokenize").tokens;
        let last = &tokens[tokens.len() - 1];
        assert_eq!((last.line, last.column), (2, 2));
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
}
