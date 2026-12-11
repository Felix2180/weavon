use super::*;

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
    pub(super) attr_start: u32,
    /// Low 30 bits = attribute count; top 2 bits = [`CompactKind`].
    attr_len_and_kind: u32,
}

const KIND_SHIFT: u32 = 30;

const ATTR_LEN_MASK: u32 = (1 << KIND_SHIFT) - 1;

impl CompactToken {
    #[inline]
    pub(super) fn new(
        kind: CompactKind,
        text: TextSpan,
        bytes: (u32, u32),
        attrs: AttrRange,
    ) -> Self {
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
    pub(super) wide_spans: Vec<(usize, usize)>,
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
