//! Helpers below the tree rules: the inline list with the join rules of
//! `pandoc-types`, the conversion of a text token to inlines, attributes and URLs.

use std::collections::HashMap;
use std::rc::Rc;
use weavon_ast::{Attr, Format, Inline, MathType, QuoteType, Text};
use weavon_core::{Extension, Extensions};
use weavon_tagsoup::BorrowedAttr;

/// A list of inlines that joins neighbours as the `Inlines` monoid of
/// `pandoc-types` 1.23.1 does (`Text.Pandoc.Builder`, BSD-3-Clause).
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Inlines(pub(crate) Vec<Inline>);

impl Inlines {
    #[inline]
    pub(crate) fn new() -> Self {
        Inlines(Vec::new())
    }

    /// Moves the items out directly without copying.
    #[inline]
    pub(crate) fn into_exact(self) -> Vec<Inline> {
        self.0
    }

    /// Drains the items into an exact-capacity vector, leaving `self.0` empty
    /// with its capacity intact for reuse in a scratch pool.
    #[inline]
    pub(crate) fn drain_exact(&mut self) -> Vec<Inline> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let mut exact = Vec::with_capacity(self.0.len());
        exact.append(&mut self.0);
        exact
    }

    /// Trims leading and trailing spaces/soft breaks and drains the remaining
    /// items into an exact-capacity vector, leaving `self.0` empty with its
    /// capacity intact for reuse in a scratch pool.
    #[inline]
    pub(crate) fn drain_trimmed_exact(&mut self) -> Vec<Inline> {
        while matches!(self.0.last(), Some(Inline::Space | Inline::SoftBreak)) {
            self.0.pop();
        }
        if self.0.is_empty() {
            return Vec::new();
        }
        let lead = self
            .0
            .iter()
            .take_while(|inline| matches!(inline, Inline::Space | Inline::SoftBreak))
            .count();
        let mut exact = Vec::with_capacity(self.0.len() - lead);
        if lead == 0 {
            exact.append(&mut self.0);
        } else {
            exact.extend(self.0.drain(lead..));
            self.0.clear();
        }
        exact
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Appends one inline and joins it with the last one where the monoid does.
    pub(crate) fn push(&mut self, inline: Inline) {
        let Some(last) = self.0.last_mut() else {
            self.0.push(inline);
            return;
        };
        match (last, inline) {
            (Inline::Space, Inline::Space)
            | (Inline::SoftBreak, Inline::Space | Inline::SoftBreak)
            | (Inline::LineBreak, Inline::Space | Inline::SoftBreak) => {}
            (last @ Inline::Space, Inline::SoftBreak) => *last = Inline::SoftBreak,
            (last @ (Inline::Space | Inline::SoftBreak), Inline::LineBreak) => {
                *last = Inline::LineBreak;
            }
            (Inline::Str(a), Inline::Str(b)) => a.push_str(&b),
            (Inline::Emph(a), Inline::Emph(b))
            | (Inline::Underline(a), Inline::Underline(b))
            | (Inline::Strong(a), Inline::Strong(b))
            | (Inline::Subscript(a), Inline::Subscript(b))
            | (Inline::Superscript(a), Inline::Superscript(b))
            | (Inline::Strikeout(a), Inline::Strikeout(b)) => a.extend(b),
            (_, inline) => self.0.push(inline),
        }
    }

    /// Appends a list, draining `other` in place so its buffer can be reused.
    /// Only the two inlines at the border can join.
    #[inline]
    pub(crate) fn append_from(&mut self, other: &mut Inlines) {
        let mut rest = other.0.drain(..);
        if let Some(first) = rest.next() {
            self.push(first);
            self.0.extend(rest);
        }
    }

    /// Moves the space at each end out of an element and appends directly to
    /// `out`, as Pandoc does for emphasis and links: `<b> x </b>` is a space,
    /// `Strong [x]` and a space. Leaves `self.0` empty with capacity intact.
    #[inline]
    pub(crate) fn push_wrapped_from(
        &mut self,
        out: &mut Inlines,
        wrap: impl FnOnce(Vec<Inline>) -> Inline,
    ) {
        let edge = |inline: Option<&Inline>| match inline {
            Some(Inline::Space) => Some(Inline::Space),
            Some(Inline::SoftBreak) => Some(Inline::SoftBreak),
            _ => None,
        };
        let left = edge(self.0.first());
        let right = edge(self.0.last());
        if let Some(left) = left {
            out.push(left);
        }
        out.push(wrap(self.drain_trimmed_exact()));
        if let Some(right) = right {
            out.push(right);
        }
    }

    /// Moves the space at each end out of an element, as Pandoc does for
    /// emphasis and links: `<b> x </b>` is a space, `Strong [x]` and a space.
    #[cfg(test)]
    pub(crate) fn wrap_extracting_spaces(
        mut self,
        wrap: impl FnOnce(Vec<Inline>) -> Inline,
    ) -> Self {
        let mut out = Inlines::new();
        self.push_wrapped_from(&mut out, wrap);
        out
    }
}

/// The white space characters of HTML text for Pandoc. A form feed and a
/// no-break space are parts of a word.
pub(crate) fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// Returns true when the text has only white space.
#[inline]
pub(crate) fn is_blank(text: &str) -> bool {
    text.bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
}

/// How a text token becomes inlines.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextMode {
    /// Words, spaces and soft breaks.
    Normal,
    /// Inside `pre`: a newline is a line break and a space is a no-break space.
    Pre,
    /// An attribute value: as `Normal`, but without `legacy_character`.
    Attribute,
}

/// Converts a text token to inlines.
pub(crate) fn text_inlines(text: &str, mode: TextMode, extensions: Extensions, out: &mut Inlines) {
    quoted_text_inlines(text, mode, extensions, None, out);
}

/// Converts a text token inside a quotation of the kind `context`. A
/// quotation mark of that kind does not open a quotation there.
pub(crate) fn quoted_text_inlines(
    text: &str,
    mode: TextMode,
    extensions: Extensions,
    context: Option<QuoteType>,
    out: &mut Inlines,
) {
    if mode != TextMode::Pre && plain_words(text, mode, extensions, out) {
        return;
    }
    let chars: Rc<[char]> = text.chars().collect();
    let mut special = Special::new(extensions, Rc::clone(&chars), 0);
    special.context = context;
    special.mode = mode;
    convert(&chars, mode, &mut special, 0, out);
}

/// The bytes that can make a text special for `plain_words`.
const MAYBE_SPECIAL: [bool; 256] = {
    let mut table = [false; 256];
    let bytes = *b"$\\-.'\"";
    let mut i = 0;
    while i < bytes.len() {
        table[bytes[i] as usize] = true;
        i += 1;
    }
    table[0xC2] = true;
    table
};

#[inline(always)]
fn is_space_byte(b: u8) -> bool {
    const MASK: u64 = (1u64 << b' ') | (1u64 << b'\t') | (1u64 << b'\n') | (1u64 << b'\r');
    b <= b' ' && ((1u64 << b) & MASK) != 0
}

/// Byte classes for the single-pass `plain_words` scanner:
/// `0` = ordinary word byte, `1` = horizontal space (`' '` / `'\t'`),
/// `2` = line break (`'\n'` / `'\r'`), `3` = UTF-8 lead `0xC2` (potential legacy CP1252).
const WORD_CLASS: [u8; 256] = {
    let mut table = [0u8; 256];
    table[b' ' as usize] = 1;
    table[b'\t' as usize] = 1;
    table[b'\n' as usize] = 2;
    table[b'\r' as usize] = 2;
    table[0xC2] = 3;
    table
};

/// Single-pass direct splitter for standalone `<tag>text</tag>` elements when
/// `mode != TextMode::Pre` and no special text extensions (`Smart`, TeX math,
/// `RawTex`) are enabled.
///
/// Returns `Some((leading_edge, trimmed_inlines, trailing_edge))` allocated
/// directly into an exact-sized `Vec<Inline>` (zero scratch-pool bounce and
/// zero `drain_trimmed_exact` element copy), or `None` when the full
/// `quoted_text_inlines` path is required.
pub(crate) fn plain_words_trimmed_edges(
    text: &str,
    mode: TextMode,
    extensions: Extensions,
) -> Option<(Option<Inline>, Vec<Inline>, Option<Inline>)> {
    if mode == TextMode::Pre
        || extensions.contains(Extension::Smart)
        || extensions.contains(Extension::TexMathDollars)
        || extensions.contains(Extension::TexMathSingleBackslash)
        || extensions.contains(Extension::TexMathDoubleBackslash)
        || extensions.contains(Extension::RawTex)
    {
        return None;
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return Some((None, Vec::new(), None));
    }
    let mut lo = 0usize;
    let mut left_nl = false;
    while lo < len && is_space_byte(bytes[lo]) {
        left_nl |= matches!(bytes[lo], b'\n' | b'\r');
        lo += 1;
    }
    let left_edge = (lo > 0).then_some(if left_nl {
        Inline::SoftBreak
    } else {
        Inline::Space
    });
    if lo == len {
        return Some((left_edge.clone(), Vec::new(), left_edge));
    }
    let mut hi = len;
    let mut right_nl = false;
    while hi > lo && is_space_byte(bytes[hi - 1]) {
        right_nl |= matches!(bytes[hi - 1], b'\n' | b'\r');
        hi -= 1;
    }
    let right_edge = (hi < len).then_some(if right_nl {
        Inline::SoftBreak
    } else {
        Inline::Space
    });
    let trimmed = &text[lo..hi];
    let tb = trimmed.as_bytes();
    let tlen = tb.len();
    let legacy = mode != TextMode::Attribute;
    // Scan first word directly without pre-scanning for whitespace count.
    let mut i = 0usize;
    let mut first_legacy = false;
    loop {
        while i < tlen && (tb[i] as i8) > 0x20 {
            i += 1;
        }
        if i >= tlen {
            break;
        }
        let b = tb[i];
        if is_space_byte(b) {
            break;
        }
        if legacy && b == 0xC2 && tb.get(i + 1).is_some_and(|n| (0x80..=0x9F).contains(n)) {
            first_legacy = true;
        }
        i += 1;
    }
    let first_word = if first_legacy {
        let mut mapped = Text::with_capacity(i);
        for ch in trimmed[..i].chars() {
            mapped.push(legacy_character(ch));
        }
        Inline::Str(mapped)
    } else {
        Inline::Str(Text::new(&trimmed[..i]))
    };
    if i == tlen {
        return Some((left_edge, vec![first_word], right_edge));
    }
    let mut out = Vec::with_capacity((tlen / 2).max(4));
    out.push(first_word);
    // Emit separator after first word, then loop over remaining words.
    loop {
        let sep = tb[i];
        if (sep == b' ' || sep == b'\n') && i + 1 < tlen && (tb[i + 1] as i8) > 0x20 {
            out.push(if sep == b'\n' {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
            i += 1;
        } else {
            let mut has_nl = matches!(sep, b'\n' | b'\r');
            i += 1;
            while i < tlen && is_space_byte(tb[i]) {
                has_nl |= matches!(tb[i], b'\n' | b'\r');
                i += 1;
            }
            out.push(if has_nl {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
            if i >= tlen {
                break;
            }
        }
        let start = i;
        let mut has_legacy = false;
        loop {
            while i < tlen && (tb[i] as i8) > 0x20 {
                i += 1;
            }
            if i >= tlen {
                break;
            }
            let b = tb[i];
            if is_space_byte(b) {
                break;
            }
            if legacy && b == 0xC2 && tb.get(i + 1).is_some_and(|n| (0x80..=0x9F).contains(n)) {
                has_legacy = true;
            }
            i += 1;
        }
        if has_legacy {
            let mut mapped = Text::with_capacity(i - start);
            for ch in trimmed[start..i].chars() {
                mapped.push(legacy_character(ch));
            }
            out.push(Inline::Str(mapped));
        } else {
            out.push(Inline::Str(Text::new(&trimmed[start..i])));
        }
        if i >= tlen {
            break;
        }
    }
    Some((left_edge, out, right_edge))
}

/// Converts a text with no special character and no character that
/// `legacy_character` changes, as `convert` does, without a character list.
/// Returns false and appends nothing for another text.
fn plain_words(text: &str, mode: TextMode, extensions: Extensions, out: &mut Inlines) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return true;
    }
    let dollars = extensions.contains(Extension::TexMathDollars);
    let backslash = extensions.contains(Extension::TexMathSingleBackslash)
        || extensions.contains(Extension::TexMathDoubleBackslash)
        || extensions.contains(Extension::RawTex);
    let smart = extensions.contains(Extension::Smart);
    let legacy = mode != TextMode::Attribute;
    if !dollars && !backslash && !smart {
        // Single-pass plain-word splitter: only falls back if a legacy CP1252
        // control codepoint (U+0080..=U+009F, encoded as 0xC2 0x80..=0x9F) appears
        // on the very first word; otherwise handles CP1252 inline.
        let len = bytes.len();
        let mut i = 0;
        if !out.0.is_empty() {
            let cls = WORD_CLASS[bytes[0] as usize];
            let first = if cls == 1 || cls == 2 {
                let mut has_nl = cls == 2;
                i = 1;
                while i < len {
                    let c = WORD_CLASS[bytes[i] as usize];
                    if c != 1 && c != 2 {
                        break;
                    }
                    has_nl |= c == 2;
                    i += 1;
                }
                if has_nl {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                }
            } else {
                loop {
                    while i < len && (bytes[i] as i8) > 0x20 {
                        i += 1;
                    }
                    if i >= len {
                        break;
                    }
                    let cls = WORD_CLASS[bytes[i] as usize];
                    if cls == 0 {
                        i += 1;
                        continue;
                    }
                    if cls == 3 {
                        if legacy && bytes.get(i + 1).is_some_and(|n| (0x80..=0x9F).contains(n)) {
                            return false;
                        }
                        i += 1;
                        continue;
                    }
                    break;
                }
                Inline::Str(weavon_ast::Text::new(&text[..i]))
            };
            out.push(first);
        }
        while i < len {
            let b = bytes[i];
            if (b as i8) > 0x20 {
                let start = i;
                i += 1;
                while i < len && (bytes[i] as i8) > 0x20 {
                    i += 1;
                }
                if i == len {
                    out.0
                        .push(Inline::Str(weavon_ast::Text::new(&text[start..i])));
                    break;
                }
                let sep = bytes[i];
                if sep == b' ' || sep == b'\n' {
                    out.0
                        .push(Inline::Str(weavon_ast::Text::new(&text[start..i])));
                    if i + 1 < len && (bytes[i + 1] as i8) > 0x20 {
                        out.0.push(if sep == b'\n' {
                            Inline::SoftBreak
                        } else {
                            Inline::Space
                        });
                        i += 1;
                    }
                    continue;
                }
                let mut has_legacy = false;
                loop {
                    let cls = WORD_CLASS[bytes[i] as usize];
                    if cls == 1 || cls == 2 {
                        break;
                    }
                    if cls == 3
                        && legacy
                        && bytes.get(i + 1).is_some_and(|n| (0x80..=0x9F).contains(n))
                    {
                        has_legacy = true;
                    }
                    i += 1;
                    while i < len && (bytes[i] as i8) > 0x20 {
                        i += 1;
                    }
                    if i >= len {
                        break;
                    }
                }
                if has_legacy {
                    let mut mapped = Text::with_capacity(i - start);
                    for ch in text[start..i].chars() {
                        mapped.push(legacy_character(ch));
                    }
                    out.0.push(Inline::Str(mapped));
                } else {
                    out.0
                        .push(Inline::Str(weavon_ast::Text::new(&text[start..i])));
                }
                continue;
            }
            let cls = WORD_CLASS[b as usize];
            if cls == 1 || cls == 2 {
                let mut has_nl = cls == 2;
                i += 1;
                if i < len && (bytes[i] as i8) <= 0x20 {
                    let next_cls = WORD_CLASS[bytes[i] as usize];
                    if next_cls == 1 || next_cls == 2 {
                        has_nl |= next_cls == 2;
                        i += 1;
                        while i < len {
                            let c = WORD_CLASS[bytes[i] as usize];
                            if c != 1 && c != 2 {
                                break;
                            }
                            has_nl |= c == 2;
                            i += 1;
                        }
                    }
                }
                out.0.push(if has_nl {
                    Inline::SoftBreak
                } else {
                    Inline::Space
                });
            } else {
                let start = i;
                let mut has_legacy = false;
                loop {
                    let c = WORD_CLASS[bytes[i] as usize];
                    if c == 1 || c == 2 {
                        break;
                    }
                    if c == 3
                        && legacy
                        && bytes.get(i + 1).is_some_and(|n| (0x80..=0x9F).contains(n))
                    {
                        has_legacy = true;
                    }
                    i += 1;
                    while i < len && (bytes[i] as i8) > 0x20 {
                        i += 1;
                    }
                    if i >= len {
                        break;
                    }
                }
                if has_legacy {
                    let mut mapped = Text::with_capacity(i - start);
                    for ch in text[start..i].chars() {
                        mapped.push(legacy_character(ch));
                    }
                    out.0.push(Inline::Str(mapped));
                } else {
                    out.0
                        .push(Inline::Str(weavon_ast::Text::new(&text[start..i])));
                }
            }
        }
        return true;
    }
    // A table finds the few bytes that can be special; exact lookahead decides.
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if MAYBE_SPECIAL[usize::from(b)] {
            let is_special = match b {
                b'$' => dollars,
                b'\\' => backslash,
                b'-' => smart && bytes.get(i + 1) == Some(&b'-'),
                b'.' => smart && bytes.get(i + 1) == Some(&b'.') && bytes.get(i + 2) == Some(&b'.'),
                b'\'' | b'"' => smart,
                0xC2 => {
                    legacy
                        && bytes
                            .get(i + 1)
                            .is_some_and(|next| (0x80..=0x9F).contains(next))
                }
                _ => false,
            };
            if is_special {
                return false;
            }
        }
        i += 1;
    }
    // The white space characters are ASCII, so each run ends at a character boundary.
    // Only the first piece can join the previous inline in `out`; all following
    // pieces alternate between words and whitespace runs and never merge.
    let len = bytes.len();
    let mut i = 0;
    if !out.0.is_empty() {
        let b = bytes[0];
        let first = if is_space_byte(b) {
            let mut has_nl = matches!(b, b'\n' | b'\r');
            i = 1;
            while i < len {
                let c = bytes[i];
                if !is_space_byte(c) {
                    break;
                }
                has_nl |= matches!(c, b'\n' | b'\r');
                i += 1;
            }
            if has_nl {
                Inline::SoftBreak
            } else {
                Inline::Space
            }
        } else {
            i = 1;
            while i < len && !is_space_byte(bytes[i]) {
                i += 1;
            }
            Inline::Str(weavon_ast::Text::new(&text[..i]))
        };
        out.push(first);
    }
    while i < len {
        let b = bytes[i];
        if is_space_byte(b) {
            let mut has_nl = matches!(b, b'\n' | b'\r');
            i += 1;
            while i < len {
                let c = bytes[i];
                if !is_space_byte(c) {
                    break;
                }
                has_nl |= matches!(c, b'\n' | b'\r');
                i += 1;
            }
            out.0.push(if has_nl {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        } else {
            let start = i;
            i += 1;
            while i < len && !is_space_byte(bytes[i]) {
                i += 1;
            }
            out.0
                .push(Inline::Str(weavon_ast::Text::new(&text[start..i])));
        }
    }
    true
}

/// The largest number of quotations inside quotations that the `smart`
/// extension reads in one text. A deeper quotation mark is a plain mark.
const MAX_QUOTE_DEPTH: usize = 16;

/// The characters U+0080 to U+009F of text are the characters of Windows
/// code page 1252 with the same byte, as for Pandoc. A byte that the code page
/// does not define gives `?`.
fn legacy_character(c: char) -> char {
    #[rustfmt::skip]
    const CP1252: [char; 32] = [
        '\u{20ac}', '?', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '?', '\u{17d}', '?',
        '?', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '?', '\u{17e}', '\u{178}',
    ];
    match u32::from(c).checked_sub(0x80) {
        Some(offset) => CP1252.get(offset as usize).copied().unwrap_or(c),
        None => c,
    }
}

fn convert(chars: &[char], mode: TextMode, special: &mut Special, depth: usize, out: &mut Inlines) {
    let legacy = |c: char| {
        if mode == TextMode::Attribute {
            c
        } else {
            legacy_character(c)
        }
    };
    let mut index = 0;
    let mut word = Text::default();
    let flush = |word: &mut Text, out: &mut Inlines| {
        if !word.is_empty() {
            out.push(Inline::Str(std::mem::take(word)));
        }
    };
    while let Some(&c) = chars.get(index) {
        if mode == TextMode::Pre && !special.starts(c) {
            index += 1;
            match c {
                '\n' => {
                    flush(&mut word, out);
                    out.push(Inline::LineBreak);
                }
                ' ' => word.push('\u{a0}'),
                _ => word.push(legacy(c)),
            }
            continue;
        }
        if is_space(c) {
            flush(&mut word, out);
            let mut newline = false;
            while let Some(&next) = chars.get(index).filter(|next| is_space(**next)) {
                newline |= next == '\n' || next == '\r';
                index += 1;
            }
            out.push(if newline {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
            continue;
        }
        if special.starts(c)
            && let Some((inline, next)) = special.parse(chars, index, depth)
        {
            flush(&mut word, out);
            out.push(inline);
            index = next;
            continue;
        }
        word.push(legacy(c));
        index += 1;
    }
    flush(&mut word, out);
}

/// The extensions that give a character of a text token a special meaning,
/// and the searches that failed in this text. A search for a closing
/// delimiter that reaches the end of the text fails for each later start
/// too, so it is not made a second time.
struct Special {
    extensions: Extensions,
    dollars: bool,
    single_backslash: bool,
    double_backslash: bool,
    raw_tex: bool,
    smart: bool,
    /// For each math delimiter kind: a content start before this index
    /// fails, because an earlier search failed at this index.
    math_failed_until: [usize; MATH_KINDS],
    /// The `\text` groups that failed in this text.
    group_failures: usize,
    /// For each `{` of the text, the index of its `}`. Made on first use.
    brace_ends: Option<Vec<Option<usize>>>,
    /// For each index of the text, the number of characters before it that
    /// end a `\text` group (see `group_breaks`). Made on first use.
    group_breaks: Option<Vec<usize>>,
    /// The end of each math search, by delimiter kind, index and whether an
    /// escape led to the index. A later search that reaches the same state
    /// has the same end, so each state is scanned once.
    math_ends: HashMap<(usize, usize, bool), MathEnd>,
    /// The `[` groups without an end that a `\ref` search found.
    bracket_failures: usize,
    scans: ArgumentScans,
    /// Test builds only: forget `scans` before each `\ref`, as the scan
    /// without a memory does.
    #[cfg(test)]
    plain: bool,
    no_environment_end: Vec<&'static str>,
    /// For each index of the text, the index of the first `}` at or after
    /// it. Made on first use.
    next_closes: Option<Vec<Option<usize>>>,
    /// The close of each quotation of the whole text token. Made on first use.
    quote_closes: Option<Rc<QuoteCloses>>,
    /// The innermost quotation around this text.
    context: Option<QuoteType>,
    /// The character after the end of this text, in the text around it.
    next: Option<char>,
    /// The mode of the text, also for the text inside a quotation.
    mode: TextMode,
    /// The whole text token, and the index of this text in it. A quotation
    /// search reads the whole token, because a nested quotation can end
    /// after the end of the quotation around it.
    full: Rc<[char]>,
    offset: usize,
}

/// The results of the `\ref` argument scans of one text, for each index that
/// a scan passed. A scan from an index has one result, so a later command
/// whose scan reaches the index stops there.
#[derive(Default)]
struct ArgumentScans {
    /// For an index inside a `[` group: the index after its `]`, or `None`.
    bracket_ends: HashMap<usize, Option<usize>>,
    /// For a `[`: the end of the run of bracket groups from it, and whether
    /// the run stops at a group without an end.
    bracket_runs: HashMap<usize, (usize, bool)>,
    /// For the index after the bracket groups: the end of the number and the
    /// brace groups, or `None` when a brace group has no end.
    tails: HashMap<usize, Option<usize>>,
}

/// The math delimiter kinds: `$`, `$$`, then `(` and `[` with one and with two
/// backslashes.
const MATH_KINDS: usize = 6;

/// The `\text` groups that can fail in one text before the math search of a
/// kind stops: a failed group cannot be skipped by a later search.
const MAX_GROUP_FAILURES: usize = 16;

/// The result of a search for the end of math content.
#[derive(Clone, Copy)]
enum MathEnd {
    /// The content ends at the first index; the closer ends at the second.
    Found(usize, usize),
    /// No content here, and no content that starts before the index.
    FailedUntil(usize),
    /// No content here.
    Rejected,
}

impl Special {
    fn new(extensions: Extensions, full: Rc<[char]>, offset: usize) -> Self {
        Special {
            extensions,
            dollars: extensions.contains(Extension::TexMathDollars),
            single_backslash: extensions.contains(Extension::TexMathSingleBackslash),
            double_backslash: extensions.contains(Extension::TexMathDoubleBackslash),
            raw_tex: extensions.contains(Extension::RawTex),
            smart: extensions.contains(Extension::Smart),
            math_failed_until: [0; MATH_KINDS],
            group_failures: 0,
            brace_ends: None,
            group_breaks: None,
            math_ends: HashMap::new(),
            bracket_failures: 0,
            scans: ArgumentScans::default(),
            #[cfg(test)]
            plain: false,
            no_environment_end: Vec::new(),
            next_closes: None,
            quote_closes: None,
            context: None,
            next: None,
            mode: TextMode::Normal,
            full,
            offset,
        }
    }

    fn starts(&self, c: char) -> bool {
        match c {
            '$' => self.dollars,
            '\\' => self.single_backslash || self.double_backslash || self.raw_tex,
            '-' | '.' | '\'' | '"' => self.smart,
            _ => false,
        }
    }

    /// Parses a special construct at `index`. Returns the inline and the index after it.
    fn parse(&mut self, chars: &[char], index: usize, depth: usize) -> Option<(Inline, usize)> {
        match chars.get(index)? {
            '$' => self.dollar_math(chars, index),
            '\\' => {
                let mut found = None;
                if self.double_backslash {
                    found = self.backslash_math(chars, index, 2);
                }
                if found.is_none() && self.single_backslash {
                    found = self.backslash_math(chars, index, 1);
                }
                if found.is_none() && self.raw_tex {
                    found = self.raw_tex(chars, index);
                }
                found
            }
            _ => self.smart_punctuation(chars, index, depth),
        }
    }

    /// `$x$` and `$$x$$`.
    fn dollar_math(&mut self, chars: &[char], index: usize) -> Option<(Inline, usize)> {
        if chars.get(index + 1) == Some(&'$') {
            let (body, next) = self.math_content(chars, index + 2, &['$', '$'], 1)?;
            return Some((Inline::Math(MathType::DisplayMath, trim_math(&body)), next));
        }
        let first = *chars.get(index + 1)?;
        if is_haskell_space(first) || first == '$' {
            return None;
        }
        let (body, next) = self.math_content(chars, index + 1, &['$'], 0)?;
        Some((Inline::Math(MathType::InlineMath, body), next))
    }

    /// `\(x\)` and `\[x\]`, with `slashes` backslashes before each bracket.
    fn backslash_math(
        &mut self,
        chars: &[char],
        index: usize,
        slashes: usize,
    ) -> Option<(Inline, usize)> {
        if !(0..slashes).all(|offset| chars.get(index + offset) == Some(&'\\')) {
            return None;
        }
        let (close, kind, slot) = match chars.get(index + slashes)? {
            '(' => (')', MathType::InlineMath, 2),
            '[' => (']', MathType::DisplayMath, 3),
            _ => return None,
        };
        let mut closer = vec!['\\'; slashes];
        closer.push(close);
        let slot = slot + 2 * (slashes - 1);
        let (body, next) = self.math_content(chars, index + slashes + 1, &closer, slot)?;
        Some((Inline::Math(kind, trim_math(&body)), next))
    }

    /// Returns the math content from `start` to `closer`, and the index after
    /// the closer. `kind` is the delimiter kind. The content has at least one
    /// character, no blank line and no carriage return. A backslash escapes
    /// the next character. `\text` with letters takes a balanced brace group,
    /// in which a closer is text.
    fn math_content(
        &mut self,
        chars: &[char],
        start: usize,
        closer: &[char],
        kind: usize,
    ) -> Option<(Text, usize)> {
        if self
            .math_failed_until
            .get(kind)
            .is_none_or(|until| start < *until)
        {
            return None;
        }
        match self.find_math_end(chars, start, closer, kind) {
            MathEnd::Found(end, next) => Some((collect(chars, start, end), next)),
            MathEnd::Rejected => None,
            MathEnd::FailedUntil(until) => {
                let in_group = until < chars.len() && chars.get(until) == Some(&'\\');
                if in_group {
                    self.group_failures += 1;
                }
                let until = if self.group_failures > MAX_GROUP_FAILURES {
                    usize::MAX
                } else {
                    until
                };
                if let Some(slot) = self.math_failed_until.get_mut(kind) {
                    *slot = until;
                }
                None
            }
        }
    }

    /// A command whose name starts with `ref` or `eqref`, with its arguments,
    /// and a math environment
    /// `\begin{name}...\end{name}`, as raw TeX.
    fn raw_tex(&mut self, chars: &[char], index: usize) -> Option<(Inline, usize)> {
        let mut at = index + 1;
        while chars.get(at).is_some_and(|c| c.is_alphabetic()) {
            at += 1;
        }
        let name = collect(chars, index + 1, at);
        let end = if name == "begin" {
            self.environment(chars, at)?
        } else if name == "refname" {
            // A macro of the reference without arguments.
            if chars.get(at) == Some(&'*') {
                at += 1;
            }
            skip_spaces(chars, at)
        } else if name.starts_with("ref") || name.starts_with("eqref") {
            self.reference_arguments(chars, at)?
        } else {
            return None;
        };
        let raw = Inline::raw_inline(Format::new("tex"), collect(chars, index, end));
        Some((raw, end))
    }

    /// Returns the end of the arguments of `\ref` after the name at `at`: an
    /// optional `*`, spaces, groups in brackets with the spaces after each, an
    /// optional number, then adjacent groups in braces. A brace group without
    /// an end fails. After a tab, no group follows.
    fn reference_arguments(&mut self, chars: &[char], mut at: usize) -> Option<usize> {
        if chars.get(at) == Some(&'*') {
            at += 1;
        }
        let name_end = at;
        at = skip_spaces(chars, at);
        if chars
            .get(name_end..at)
            .is_some_and(|run| run.contains(&'\t'))
        {
            return Some(at);
        }
        #[cfg(test)]
        if self.plain {
            self.scans = ArgumentScans::default();
        }
        if chars.get(at) == Some(&'[') && self.bracket_failures < MAX_GROUP_FAILURES {
            let (end, failed) = self.bracket_run(chars, at);
            self.bracket_failures += usize::from(failed);
            at = end;
        }
        self.argument_tail(chars, at)
    }

    /// Returns the end of the bracket groups from the `[` at `start`, each
    /// with the spaces after it, and whether a group without an end stops
    /// the run.
    fn bracket_run(&mut self, chars: &[char], start: usize) -> (usize, bool) {
        let mut at = start;
        let mut visited = Vec::new();
        let run = loop {
            if let Some(run) = self.scans.bracket_runs.get(&at) {
                break *run;
            }
            if chars.get(at) != Some(&'[') {
                break (at, false);
            }
            count_tex_step();
            visited.push(at);
            match self.bracket_end(chars, at) {
                Some(end) => at = skip_spaces(chars, end),
                None => break (at, true),
            }
        };
        for at in visited {
            self.scans.bracket_runs.insert(at, run);
        }
        run
    }

    /// Returns the end of the optional number and the adjacent brace groups
    /// at `start`, or `None` when a brace group has no end.
    fn argument_tail(&mut self, chars: &[char], start: usize) -> Option<usize> {
        let mut at = number_end(chars, start).unwrap_or(start);
        let mut visited = vec![start];
        let end = loop {
            if let Some(end) = self.scans.tails.get(&at) {
                break *end;
            }
            count_tex_step();
            if chars.get(at) != Some(&'{') {
                break Some(at);
            }
            visited.push(at);
            match self.brace_end(chars, at) {
                Some(next) => at = next,
                None => break None,
            }
        };
        for at in visited {
            self.scans.tails.insert(at, end);
        }
        end
    }

    /// Returns the index after the `}` that closes the `{` at `at`.
    fn brace_end(&mut self, chars: &[char], at: usize) -> Option<usize> {
        let ends = self.brace_ends.get_or_insert_with(|| brace_ends(chars));
        ends.get(at).copied().flatten().map(|end| end + 1)
    }

    /// Searches the end of math content of the delimiter kind `kind`. The
    /// kind `$` adds its rules: the closer has no unescaped space before it
    /// and no ASCII digit after it.
    fn find_math_end(
        &mut self,
        chars: &[char],
        start: usize,
        closer: &[char],
        kind: usize,
    ) -> MathEnd {
        let inline_dollar = kind == 0;
        let mut at = start;
        let mut escaped = false;
        let mut visited = Vec::new();
        let end = loop {
            // The start has its own rule (a closer there is no content), so
            // only a later state has an end that other searches share.
            if at != start {
                if let Some(end) = self.math_ends.get(&(kind, at, escaped)) {
                    break *end;
                }
                visited.push((at, escaped));
            }
            #[cfg(test)]
            MATH_STEPS.with(|steps| steps.set(steps.get() + 1));
            let Some(&c) = chars.get(at) else {
                break MathEnd::FailedUntil(at);
            };
            if chars.get(at..at + closer.len()) == Some(closer) {
                if at == start {
                    break MathEnd::Rejected;
                }
                if inline_dollar {
                    let space_before = chars.get(at - 1).is_some_and(|c| is_space(*c));
                    let digit_after = chars
                        .get(at + closer.len())
                        .is_some_and(char::is_ascii_digit);
                    if (space_before && !escaped) || digit_after {
                        break MathEnd::Rejected;
                    }
                }
                break MathEnd::Found(at, at + closer.len());
            }
            escaped = false;
            match c {
                '\r' => break MathEnd::FailedUntil(at),
                '\n' => {
                    if starts_blank_line(chars, at) {
                        break MathEnd::FailedUntil(at);
                    }
                    at += 1;
                }
                '\\' if chars.get(at + 1..at + 5) == Some(&['t', 'e', 'x', 't']) => {
                    match self.text_group_end(chars, at + 5) {
                        Some(end) => at = end,
                        None => break MathEnd::FailedUntil(at),
                    }
                }
                '\\' => {
                    if chars.get(at + 1).is_none_or(|c| *c == '\r') {
                        break MathEnd::FailedUntil(at);
                    }
                    at += 2;
                    escaped = true;
                }
                _ => at += 1,
            }
        };
        for (at, escaped) in visited {
            self.math_ends.insert((kind, at, escaped), end);
        }
        end
    }

    /// Returns the index after the letters, the white space and the adjacent
    /// balanced brace groups that follow `\text`. `None` when a group has no
    /// end, a blank line or a carriage return.
    fn text_group_end(&mut self, chars: &[char], from: usize) -> Option<usize> {
        let mut at = from;
        while chars.get(at).is_some_and(char::is_ascii_alphabetic) {
            at += 1;
        }
        let letters_end = at;
        while chars.get(at).is_some_and(|c| is_space(*c)) {
            at += 1;
        }
        if chars.get(at) != Some(&'{') {
            return Some(letters_end);
        }
        let breaks = self.group_breaks.get_or_insert_with(|| group_breaks(chars));
        let ends = self.brace_ends.get_or_insert_with(|| brace_ends(chars));
        loop {
            #[cfg(test)]
            MATH_STEPS.with(|steps| steps.set(steps.get() + 1));
            let end = ends.get(at).copied().flatten()?;
            if breaks.get(end) != breaks.get(at) {
                return None;
            }
            if chars.get(end + 1) != Some(&'{') {
                return Some(end + 1);
            }
            at = end + 1;
        }
    }

    /// Returns the index after the `]` that closes the `[` at `at`. A brace
    /// group and an escaped character inside are skipped.
    fn bracket_end(&mut self, chars: &[char], open: usize) -> Option<usize> {
        let mut at = open + 1;
        let mut visited = Vec::new();
        let end = loop {
            if let Some(end) = self.scans.bracket_ends.get(&at) {
                break *end;
            }
            count_tex_step();
            visited.push(at);
            match chars.get(at) {
                None => break None,
                Some(']') => break Some(at + 1),
                Some('{') => match self.brace_end(chars, at) {
                    Some(next) => at = next,
                    None => break None,
                },
                Some('\\') => at += 2,
                Some(_) => at += 1,
            }
        };
        for at in visited {
            self.scans.bracket_ends.insert(at, end);
        }
        end
    }

    /// Returns the end of a math environment after `\begin` at `at`: spaces,
    /// `{name}` with a name of `MATH_ENVIRONMENTS`, and the content up to the
    /// first `\end{name}`, in which a backslash escapes the next character.
    fn environment(&mut self, chars: &[char], mut at: usize) -> Option<usize> {
        while matches!(chars.get(at), Some(' ' | '\t')) {
            at += 1;
        }
        if chars.get(at) != Some(&'{') {
            return None;
        }
        count_tex_step();
        let name_end = self
            .next_closes
            .get_or_insert_with(|| next_closes(chars))
            .get(at)
            .copied()
            .flatten()?;
        let name = collect(chars, at + 1, name_end);
        let name = *MATH_ENVIRONMENTS.iter().find(|known| **known == name)?;
        if self.no_environment_end.contains(&name) {
            return None;
        }
        let closer: Vec<char> = name.chars().collect();
        let mut at = name_end + 1;
        while let Some(&c) = chars.get(at) {
            if c != '\\' {
                at += 1;
                continue;
            }
            if chars.get(at + 1..at + 4) == Some(&['e', 'n', 'd']) {
                let mut brace = at + 4;
                while chars.get(brace).is_some_and(|c| is_space(*c)) {
                    brace += 1;
                }
                let name_start = brace + 1;
                let name_end = name_start + closer.len();
                if chars.get(brace) == Some(&'{')
                    && chars.get(name_start..name_end) == Some(closer.as_slice())
                    && chars.get(name_end) == Some(&'}')
                {
                    return Some(name_end + 1);
                }
            }
            at += 2;
        }
        self.no_environment_end.push(name);
        None
    }

    /// Dashes, ellipses and quotation marks of the `smart` extension.
    fn smart_punctuation(
        &mut self,
        chars: &[char],
        index: usize,
        depth: usize,
    ) -> Option<(Inline, usize)> {
        let at = |offset: usize| chars.get(index + offset).copied();
        let text = |text: &str, length: usize| {
            Some((Inline::Str(weavon_ast::Text::new(text)), index + length))
        };
        match at(0)? {
            '-' if at(1) == Some('-') && at(2) == Some('-') => text("\u{2014}", 3),
            '-' if at(1) == Some('-') => text("\u{2013}", 2),
            '.' if at(1) == Some('.') && at(2) == Some('.') => text("\u{2026}", 3),
            quote @ ('\'' | '"') => self.smart_quote(chars, index, quote, depth),
            _ => None,
        }
    }

    /// A quotation inside one text token, or a single typographic quote
    /// mark. A mark opens a quotation after the start, white space or other
    /// punctuation that `smart` reads, before a character that is not white
    /// space, and outside a quotation of its kind. The first double mark
    /// after it closes; the first single mark that no letter or digit follows
    /// closes, but not directly after the open mark.
    /// An open mark without a close is a left double mark or an apostrophe.
    fn smart_quote(
        &mut self,
        chars: &[char],
        index: usize,
        quote: char,
        depth: usize,
    ) -> Option<(Inline, usize)> {
        let before = index.checked_sub(1).and_then(|at| chars.get(at)).copied();
        let after = chars.get(index + 1).copied().or(self.next);
        let kind = if quote == '"' {
            QuoteType::DoubleQuote
        } else {
            QuoteType::SingleQuote
        };
        let after_punctuation = before.is_none_or(|c| {
            is_space(c)
                || matches!(
                    c,
                    '-' | '.' | '\'' | '"' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
                )
        });
        let opens =
            after_punctuation && after.is_some_and(|c| !is_space(c)) && self.context != Some(kind);
        if opens && depth < MAX_QUOTE_DEPTH {
            let table = match &self.quote_closes {
                Some(table) => Rc::clone(table),
                None => {
                    let table = Rc::new(QuoteCloses::new(&self.full, &self.construct_ends()));
                    self.quote_closes = Some(Rc::clone(&table));
                    table
                }
            };
            if let Some(end) = table
                .close(self.offset + index, quote)
                .map(|close| close - self.offset)
                .filter(|end| *end < chars.len())
            {
                let mut inner = Inlines::new();
                let body = chars.get(index + 1..end).unwrap_or_default();
                let mut special = Special::new(
                    self.extensions,
                    Rc::clone(&self.full),
                    self.offset + index + 1,
                );
                special.quote_closes = Some(table);
                special.context = Some(kind);
                special.next = Some(quote);
                special.mode = self.mode;
                convert(body, self.mode, &mut special, depth + 1, &mut inner);
                return Some((Inline::Quoted(kind, inner.into_exact()), end + 1));
            }
        }
        let mark = match (quote, opens) {
            ('"', true) => "\u{201c}",
            ('"', false) => "\u{201d}",
            _ => "\u{2019}",
        };
        Some((Inline::Str(weavon_ast::Text::new(mark)), index + 1))
    }
}

impl Special {
    /// For each index of the whole text token at which math or raw TeX
    /// starts, the index after it. The constructs are read from the start in
    /// order, as the conversion reads them, so an index inside a construct
    /// has no entry. A quotation mark inside a construct does not close a
    /// quotation.
    fn construct_ends(&self) -> Vec<Option<usize>> {
        let full = Rc::clone(&self.full);
        let mut special = Special::new(self.extensions, Rc::clone(&full), 0);
        special.smart = false;
        let mut ends = vec![None; full.len()];
        let mut at = 0;
        while let Some(&c) = full.get(at) {
            let end = special
                .starts(c)
                .then(|| special.parse(&full, at, 0))
                .flatten()
                .map(|(_, end)| end);
            if let Some(slot) = ends.get_mut(at) {
                *slot = end;
            }
            at = end.unwrap_or(at + 1);
        }
        ends
    }
}

/// Whether the mark at `at` can open a quotation of its kind inside a
/// quotation of the other kind: after the start, white space or punctuation
/// that `smart` reads, and before a character that is not white space.
fn opens_inside(chars: &[char], at: usize) -> bool {
    let before = at
        .checked_sub(1)
        .and_then(|before| chars.get(before))
        .copied();
    let after_punctuation = before.is_none_or(|c| {
        is_space(c)
            || matches!(
                c,
                '-' | '.' | '\'' | '"' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
            )
    });
    after_punctuation && chars.get(at + 1).is_some_and(|c| !is_space(*c))
}

/// For each mark of a text that opens a quotation, the index of its close
/// mark. A quotation of the other kind inside it is skipped, so that its
/// marks do not close the outer quotation; such a nested quotation can end
/// after the end of the quotation around it, and then that one has no close.
/// Math and raw TeX are skipped too.
pub(crate) struct QuoteCloses {
    /// `walk[kind][at]`: the close mark of kind `kind` (0 double, 1 single)
    /// that a search from `at` finds.
    walk: [Vec<Option<usize>>; 2],
    chars_len: usize,
    single_closes: Vec<bool>,
}

impl QuoteCloses {
    fn new(chars: &[char], construct_ends: &[Option<usize>]) -> Self {
        let length = chars.len();
        let closes = |at: usize, quote: char| {
            chars.get(at) == Some(&quote)
                && (quote == '"' || !chars.get(at + 1).is_some_and(|c| c.is_alphanumeric()))
        };
        let single_closes: Vec<bool> = (0..=length).map(|at| closes(at, '\'')).collect();
        let mut walk = [vec![None; length + 1], vec![None; length + 1]];
        for at in (0..length).rev() {
            for (kind, quote, other) in [(0, '"', 1), (1, '\'', 0)] {
                let found = if closes(at, quote) {
                    Some(at)
                } else if let Some(end) = construct_ends.get(at).copied().flatten() {
                    walk[kind].get(end).copied().flatten()
                } else {
                    let other_mark = if other == 0 { '"' } else { '\'' };
                    let nested = (chars.get(at) == Some(&other_mark) && opens_inside(chars, at))
                        .then(|| Self::close_in(&walk, &single_closes, at, other))
                        .flatten();
                    let next = nested.map_or(at + 1, |close| close + 1);
                    walk[kind].get(next).copied().flatten()
                };
                walk[kind][at] = found;
            }
        }
        QuoteCloses {
            walk,
            chars_len: length,
            single_closes,
        }
    }

    fn close_in(
        walk: &[Vec<Option<usize>>; 2],
        single_closes: &[bool],
        at: usize,
        kind: usize,
    ) -> Option<usize> {
        // A single quotation is not empty.
        if kind == 1 && single_closes.get(at + 1).copied().unwrap_or(false) {
            return None;
        }
        walk[kind].get(at + 1).copied().flatten()
    }

    /// The index of the close mark of the quotation that the mark `quote` at
    /// `at` opens.
    fn close(&self, at: usize, quote: char) -> Option<usize> {
        let kind = usize::from(quote == '\'');
        (at < self.chars_len)
            .then(|| Self::close_in(&self.walk, &self.single_closes, at, kind))
            .flatten()
    }
}

/// The environments that `raw_tex` reads. Found with the oracle.
const MATH_ENVIRONMENTS: &[&str] = &[
    "align",
    "align*",
    "alignat",
    "alignat*",
    "darray",
    "darray*",
    "dgroup",
    "dgroup*",
    "displaymath",
    "dmath",
    "dmath*",
    "eqnarray",
    "eqnarray*",
    "equation",
    "equation*",
    "flalign",
    "flalign*",
    "gather",
    "gather*",
    "math",
    "multline",
    "multline*",
    "subequations",
];

/// Returns the index after the spaces and tabs at `at`.
fn skip_spaces(chars: &[char], mut at: usize) -> usize {
    while matches!(chars.get(at), Some(' ' | '\t')) {
        at += 1;
    }
    at
}

/// Returns the end of a number argument of a TeX command at `at`: an
/// optional `-`, then ASCII digits with an optional `.` and digits, or a `.`
/// and digits. The digits are a whole word: a letter or a digit that is not
/// ASCII after them fails the number. A `.` that no word follows ends the
/// number before it.
fn number_end(chars: &[char], start: usize) -> Option<usize> {
    let word_end = |from: usize| {
        let mut at = from;
        while chars.get(at).is_some_and(|c| c.is_alphanumeric()) {
            at += 1;
        }
        at
    };
    let digits = |from: usize| {
        let end = word_end(from);
        let all_digits = chars
            .get(from..end)
            .is_some_and(|word| word.iter().all(char::is_ascii_digit));
        (end > from && all_digits).then_some(end)
    };
    let mut at = start;
    if chars.get(at) == Some(&'-') {
        at += 1;
    }
    if chars.get(at) == Some(&'.') {
        return digits(at + 1);
    }
    let end = digits(at)?;
    if chars.get(end) != Some(&'.') || word_end(end + 1) == end + 1 {
        return Some(end);
    }
    digits(end + 1)
}

/// For each index of the text, the index of the first `}` at or after it.
fn next_closes(chars: &[char]) -> Vec<Option<usize>> {
    let mut closes = vec![None; chars.len()];
    let mut next = None;
    for (at, c) in chars.iter().enumerate().rev() {
        if *c == '}' {
            next = Some(at);
        }
        count_tex_step();
        if let Some(slot) = closes.get_mut(at) {
            *slot = next;
        }
    }
    closes
}

/// Returns, for each `{` of the text, the index of the `}` that closes it.
/// A backslash escapes the next character.
fn brace_ends(chars: &[char]) -> Vec<Option<usize>> {
    let mut ends = vec![None; chars.len()];
    let mut open: Vec<usize> = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        match c {
            '\\' => at += 1,
            '{' => open.push(at),
            '}' => {
                if let Some(start) = open.pop()
                    && let Some(slot) = ends.get_mut(start)
                {
                    *slot = Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    ends
}

/// Whether the newline at `at` starts a blank line: only spaces and tabs
/// follow it before the next line break.
fn starts_blank_line(chars: &[char], at: usize) -> bool {
    let mut next = at + 1;
    while chars.get(next).is_some_and(|c| matches!(c, ' ' | '\t')) {
        next += 1;
    }
    matches!(chars.get(next), Some('\n' | '\r'))
}

/// For each index of the text, the number of characters before it that end
/// a `\text` group: a carriage return, a backslash before a carriage return
/// or at the end, and a newline that starts a blank line. A backslash escapes
/// the next character, as in `brace_ends`.
fn group_breaks(chars: &[char]) -> Vec<usize> {
    let mut breaks = Vec::with_capacity(chars.len() + 1);
    let mut count = 0;
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        breaks.push(count);
        let breaks_group = match c {
            '\r' => true,
            '\n' => starts_blank_line(chars, at),
            '\\' => chars.get(at + 1).is_none_or(|c| *c == '\r'),
            _ => false,
        };
        count += usize::from(breaks_group);
        if c == '\\' && at + 1 < chars.len() {
            at += 1;
            breaks.push(count);
        }
        at += 1;
    }
    breaks.push(count);
    breaks
}

#[cfg(test)]
thread_local! {
    /// The steps of the math searches on this thread.
    pub(crate) static MATH_STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The steps of the raw TeX argument scans on this thread.
    pub(crate) static TEX_STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn count_tex_step() {
    #[cfg(test)]
    TEX_STEPS.with(|steps| steps.set(steps.get() + 1));
}

/// Removes the white space at both ends of math content. A space that a
/// backslash escapes stays.
fn trim_math(body: &str) -> Text {
    let body = body.trim_start();
    let mut end = body.len();
    while let Some(c) = body[..end].chars().next_back() {
        let before = body[..end - c.len_utf8()].chars().next_back();
        if !c.is_whitespace() || before == Some('\\') {
            break;
        }
        end -= c.len_utf8();
    }
    Text::new(&body[..end])
}

fn collect(chars: &[char], from: usize, to: usize) -> Text {
    chars
        .get(from..to)
        .unwrap_or_default()
        .iter()
        .copied()
        .collect()
}

/// The attribute names of HTML that keep a `data-` prefix: Pandoc removes the
/// prefix from each other name. The list is sorted. Found with the oracle.
#[rustfmt::skip]
const HTML_ATTRIBUTES: &[&str] = &[
    "abbr", "accept", "accept-charset", "accesskey", "action", "align", "alink", "allow",
    "allowfullscreen", "alt", "archive", "as", "async", "autocapitalize", "autocomplete",
    "autofocus", "autoplay", "axis", "background", "bgcolor", "border", "cellpadding",
    "cellspacing", "char", "charoff", "charset", "checked", "cite", "class", "classid", "clear",
    "code", "codebase", "codetype", "color", "cols", "colspan", "compact", "content",
    "contenteditable", "controls", "coords", "crossorigin", "data", "datetime", "declare",
    "decoding", "default", "defer", "dir", "dirname", "disabled", "download", "draggable",
    "enctype", "enterkeyhint", "face", "for", "form", "formaction", "formenctype", "formmethod",
    "formnovalidate", "formtarget", "frame", "frameborder", "headers", "height", "hidden", "high",
    "href", "hreflang", "hspace", "http-equiv", "id", "inputmode", "integrity", "is", "ismap",
    "itemid", "itemprop", "itemref", "itemscope", "itemtype", "kind", "label", "lang", "language",
    "link", "list", "loading", "longdesc", "loop", "low", "manifest", "marginheight",
    "marginwidth", "max", "maxlength", "media", "method", "min", "minlength", "multiple", "muted",
    "name", "nohref", "nomodule", "nonce", "noresize", "noshade", "novalidate", "nowrap", "object",
    "onabort", "onblur", "onchange", "onclick", "ondblclick", "onerror", "onfocus", "onkeydown",
    "onkeypress", "onkeyup", "onload", "onmousedown", "onmousemove", "onmouseout", "onmouseover",
    "onmouseup", "onreset", "onselect", "onsubmit", "onunload", "open", "optimum", "pattern",
    "ping", "placeholder", "playsinline", "poster", "preload", "profile", "prompt", "readonly",
    "referrerpolicy", "rel", "required", "rev", "reversed", "role", "rows", "rowspan", "rules",
    "sandbox", "scheme", "scope", "scrolling", "selected", "shape", "size", "sizes", "slot",
    "span", "spellcheck", "src", "srcdoc", "srclang", "srcset", "standby", "start", "step",
    "style", "summary", "tabindex", "target", "text", "title", "translate", "type",
    "typemustmatch", "usemap", "valign", "value", "valuetype", "version", "vlink", "vspace",
    "width", "wrap",
];

/// Cleaned attribute `(name, value)` pairs borrowed from the token stream.
///
/// Up to four attributes live inline on the stack with zero heap allocations.
pub(crate) enum CleanAttrs<'a> {
    Inline {
        items: [(&'a str, &'a str); 4],
        len: usize,
    },
    Heap(Vec<(&'a str, &'a str)>),
}

impl<'a> CleanAttrs<'a> {
    #[inline]
    pub(crate) fn new() -> Self {
        Self::Inline {
            items: [("", ""); 4],
            len: 0,
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[(&'a str, &'a str)] {
        match self {
            Self::Inline { items, len } => items.get(..*len).unwrap_or_default(),
            Self::Heap(vec) => vec.as_slice(),
        }
    }

    #[inline]
    fn push(&mut self, item: (&'a str, &'a str)) {
        match self {
            Self::Inline { items, len } => {
                if let Some(slot) = items.get_mut(*len) {
                    *slot = item;
                    *len += 1;
                } else {
                    let mut vec = Vec::with_capacity(8);
                    vec.extend_from_slice(&items[..*len]);
                    vec.push(item);
                    *self = Self::Heap(vec);
                }
            }
            Self::Heap(vec) => vec.push(item),
        }
    }
}

impl<'a> std::ops::Deref for CleanAttrs<'a> {
    type Target = [(&'a str, &'a str)];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

#[inline]
fn clean_attr_key(key: &str) -> &str {
    match key.strip_prefix("data-") {
        Some(rest) if HTML_ATTRIBUTES.binary_search(&rest).is_err() => rest,
        _ if key == "xml:lang" => "lang",
        _ => key,
    }
}

/// Maps the attribute names as Pandoc does and keeps the first of each name.
#[inline]
#[cfg(test)]
pub(crate) fn clean_attributes<'a>(raw: &'a [BorrowedAttr<'a>]) -> CleanAttrs<'a> {
    match raw {
        [] => CleanAttrs::new(),
        [(k, v)] => CleanAttrs::Inline {
            items: [
                (clean_attr_key(k.as_ref()), v.as_ref()),
                ("", ""),
                ("", ""),
                ("", ""),
            ],
            len: 1,
        },
        _ => clean_attributes_iter(raw.iter().map(|(k, v)| (k.as_ref(), v.as_ref()))),
    }
}

/// Maps compact attribute names as Pandoc does and keeps the first of each name.
#[inline]
pub(crate) fn clean_compact_attributes<'a>(
    input: &'a str,
    tokens: &'a weavon_tagsoup::CompactTokens,
    raw: &[weavon_tagsoup::CompactAttr],
) -> CleanAttrs<'a> {
    match raw {
        [] => CleanAttrs::new(),
        [a] => CleanAttrs::Inline {
            items: [
                (
                    clean_attr_key(tokens.resolve(input, a.key)),
                    tokens.resolve(input, a.value),
                ),
                ("", ""),
                ("", ""),
                ("", ""),
            ],
            len: 1,
        },
        _ => clean_attributes_iter(
            raw.iter()
                .map(|a| (tokens.resolve(input, a.key), tokens.resolve(input, a.value))),
        ),
    }
}

/// Maps attribute names from an iterator as Pandoc does and keeps the first of each name.
pub(crate) fn clean_attributes_iter<'a>(
    raw: impl Iterator<Item = (&'a str, &'a str)>,
) -> CleanAttrs<'a> {
    let mut out = CleanAttrs::new();
    let mut seen: Option<std::collections::HashSet<&'a str>> = None;
    for (key, value) in raw {
        let name = clean_attr_key(key);
        let is_new = match &mut seen {
            Some(set) => set.insert(name),
            None => {
                let slice = out.as_slice();
                if slice.iter().any(|(existing, _)| *existing == name) {
                    false
                } else {
                    if slice.len() >= 8 {
                        let mut set = std::collections::HashSet::with_capacity(16);
                        for &(existing, _) in slice {
                            set.insert(existing);
                        }
                        set.insert(name);
                        seen = Some(set);
                    }
                    true
                }
            }
        };
        if is_new {
            out.push((name, value));
        }
    }
    out
}

/// Key/value access for raw or cleaned attribute slices.
pub(crate) trait AttrPair {
    fn key(&self) -> &str;
    fn value(&self) -> &str;
}

impl AttrPair for BorrowedAttr<'_> {
    #[inline]
    fn key(&self) -> &str {
        self.0.as_ref()
    }

    #[inline]
    fn value(&self) -> &str {
        self.1.as_ref()
    }
}

impl AttrPair for (&str, &str) {
    #[inline]
    fn key(&self) -> &str {
        self.0
    }

    #[inline]
    fn value(&self) -> &str {
        self.1
    }
}

/// Returns the value of an attribute.
pub(crate) fn attribute<'a, P: AttrPair>(attributes: &'a [P], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|pair| pair.key() == name)
        .map(AttrPair::value)
}

/// Makes the attributes of a tree element from cleaned attributes.
pub(crate) fn to_attr(attributes: &[(&str, &str)]) -> Attr {
    to_attr_excluding(attributes, &[])
}

/// Makes the attributes of a tree element from cleaned attributes, skipping any
/// key listed in `exclude` without allocating or cloning it.
pub(crate) fn to_attr_excluding(attributes: &[(&str, &str)], exclude: &[&str]) -> Attr {
    if attributes.is_empty() {
        return Attr::default();
    }
    let mut id = Text::default();
    let mut classes: Vec<Text> = Vec::new();
    let mut epub_types: Option<&str> = None;
    let mut rest = Vec::new();
    for &(key, value) in attributes {
        match key {
            "id" => id = Text::new(value),
            "class" => {
                if !value.is_empty() {
                    if !value.bytes().any(|b| b <= b' ' || b >= 0x80) {
                        classes.push(Text::new(value));
                    } else {
                        classes.extend(value.split_whitespace().map(Text::new));
                    }
                }
            }
            "epub:type" => {
                epub_types = Some(value);
                if !exclude.contains(&key) {
                    rest.push((Text::new(key), Text::new(value)));
                }
            }
            _ => {
                if !exclude.contains(&key) {
                    rest.push((Text::new(key), Text::new(value)));
                }
            }
        }
    }
    if let Some(types) = epub_types {
        classes.extend(types.split_whitespace().map(Text::new));
    }
    Attr::new(id, classes, rest)
}

/// Escapes the characters that Pandoc escapes in a URL.
pub(crate) fn escape_uri(url: &str) -> Text {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let needs_escape = |b: u8| {
        b <= 0x20
            || b >= 0x80
            || matches!(
                b,
                b'<' | b'>' | b'|' | b'"' | b'{' | b'}' | b'[' | b']' | b'^' | b'`'
            )
    };
    if !url.bytes().any(needs_escape) {
        return Text::new(url);
    }
    let mut out = Text::with_capacity(url.len());
    for c in url.chars() {
        if is_haskell_space(c)
            || matches!(c, '<' | '>' | '|' | '"' | '{' | '}' | '[' | ']' | '^' | '`')
        {
            let mut buffer = [0u8; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0x0F)]));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// White space as `isSpace` of Haskell: the Latin-1 spaces, and the space
/// separators above U+0377.
pub(crate) fn is_haskell_space(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}')
        || matches!(c, '\u{202f}' | '\u{205f}' | '\u{3000}')
}

/// Reads a whole attribute value as an integer, as Pandoc does for `start`,
/// `rowspan` and `colspan`. The oracle accepts white space around the value,
/// parentheses, a minus sign before the digits (also after white space),
/// decimal digits and the prefixes `0x` and `0o`. A value outside 64 bits
/// wraps. Each other value, also one with a plus sign, gives `None`.
pub(crate) fn read_integer(text: &str) -> Option<i64> {
    let mut chars = text.chars().peekable();
    let skip_space = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        while chars.next_if(|c| is_haskell_space(*c)).is_some() {}
    };
    let mut open = 0usize;
    skip_space(&mut chars);
    while chars.next_if_eq(&'(').is_some() {
        open += 1;
        skip_space(&mut chars);
    }
    let negative = chars.next_if_eq(&'-').is_some();
    if negative {
        skip_space(&mut chars);
    }
    let mut radix = 10;
    let mut value: i64 = 0;
    let mut digits = 0usize;
    if chars.next_if_eq(&'0').is_some() {
        digits = 1;
        if let Some(prefix) = chars.next_if(|c| matches!(c, 'x' | 'X' | 'o' | 'O')) {
            radix = if matches!(prefix, 'x' | 'X') { 16 } else { 8 };
            digits = 0;
        }
    }
    while let Some(digit) = chars.peek().and_then(|c| c.to_digit(radix)) {
        chars.next();
        digits += 1;
        value = value
            .wrapping_mul(i64::from(radix))
            .wrapping_add(i64::from(digit));
    }
    if digits == 0 {
        return None;
    }
    skip_space(&mut chars);
    while open > 0 && chars.next_if_eq(&')').is_some() {
        open -= 1;
        skip_space(&mut chars);
    }
    (open == 0 && chars.next().is_none()).then(|| {
        if negative {
            value.wrapping_neg()
        } else {
            value
        }
    })
}

/// Reads a whole value as a decimal number, as the oracle reads a width in
/// percent: white space around it, an optional minus sign, digits, an
/// optional fraction with digits on both sides of the point, and an optional
/// exponent.
pub(crate) fn read_decimal(text: &str) -> Option<f64> {
    let text = text.trim_matches(is_haskell_space);
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let mantissa_end = unsigned.find(['e', 'E']).unwrap_or(unsigned.len());
    let (mantissa, exponent) = unsigned.split_at(mantissa_end);
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(mantissa),
    };
    let exponent_ok = exponent.is_empty() || {
        let rest = &exponent[1..];
        digits(rest.strip_prefix(['+', '-']).unwrap_or(rest))
    };
    if !(mantissa_ok && exponent_ok) {
        return None;
    }
    text.parse::<f64>().ok()
}

/// Returns the value of one property of a `style` attribute.
pub(crate) fn style_property(style: &str, property: &str) -> Option<Text> {
    style.split(';').find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        (name.trim().eq_ignore_ascii_case(property)).then(|| Text::new(value.trim()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inlines(text: &str, extensions: &[Extension]) -> Vec<Inline> {
        let mut out = Inlines::new();
        text_inlines(
            text,
            TextMode::Normal,
            Extensions::from_list(extensions),
            &mut out,
        );
        out.into_exact()
    }

    fn word(text: &str) -> Inline {
        Inline::Str(weavon_ast::Text::new(text))
    }

    // Pandoc 3.13 with `html+raw_tex`: the raw TeX part of `\ref` with a
    // number argument, and of `\refname`, which takes no argument.
    #[test]
    fn a_reference_takes_a_number_that_is_a_whole_word() {
        let raw = |text: &str| Inline::raw_inline(Format::new("tex"), weavon_ast::Text::new(text));
        for (input, tex, rest) in [
            ("\\ref1", "\\ref1", ""),
            ("\\ref12x", "\\ref", "12x"),
            ("\\ref1.5", "\\ref1.5", ""),
            ("\\ref1.x", "\\ref", "1.x"),
            ("\\ref1.,", "\\ref1", ".,"),
            ("\\ref-.5", "\\ref-.5", ""),
            ("\\ref--1", "\\ref", "--1"),
            ("\\ref1.2.3", "\\ref1.2", ".3"),
            ("\\ref1\u{e9}", "\\ref", "1\u{e9}"),
            ("\\ref\u{661}", "\\ref", "\u{661}"),
            ("\\ref1{a}", "\\ref1{a}", ""),
            ("\\ref[a]1", "\\ref[a]1", ""),
            ("\\ref[a]x", "\\ref[a]", "x"),
            ("\\refname{x}", "\\refname", "{x}"),
            ("\\refname*{x}", "\\refname*", "{x}"),
            ("\\refnamex{y}", "\\refnamex{y}", ""),
        ] {
            let mut expected = vec![raw(tex)];
            if !rest.is_empty() {
                expected.push(word(rest));
            }
            assert_eq!(inlines(input, &[Extension::RawTex]), expected, "{input}");
        }
        assert_eq!(
            inlines("\\ref[a] x", &[Extension::RawTex]),
            vec![raw("\\ref[a] "), word("x")]
        );
    }

    #[test]
    fn splits_text_at_spaces_and_newlines() {
        assert_eq!(
            inlines("tab\there  nl\n\n  two \u{c} \u{a0}", &[]),
            vec![
                word("tab"),
                Inline::Space,
                word("here"),
                Inline::Space,
                word("nl"),
                Inline::SoftBreak,
                word("two"),
                Inline::Space,
                word("\u{c}"),
                Inline::Space,
                word("\u{a0}"),
            ]
        );
    }

    #[test]
    fn joins_neighbours_as_the_builder_does() {
        let mut list = Inlines::new();
        for inline in [
            word("a"),
            word("b"),
            Inline::Space,
            Inline::LineBreak,
            Inline::Space,
            Inline::Strikeout(vec![word("s")]),
            Inline::Strikeout(vec![word("k")]),
            Inline::SoftBreak,
            Inline::Space,
        ] {
            list.push(inline);
        }
        assert_eq!(
            list.0,
            vec![
                word("ab"),
                Inline::LineBreak,
                Inline::Strikeout(vec![word("s"), word("k")]),
                Inline::SoftBreak,
            ]
        );
    }

    #[test]
    fn extracts_spaces_from_an_element() {
        let content = Inlines(vec![Inline::Space, word("x"), Inline::SoftBreak]);
        assert_eq!(
            content.wrap_extracting_spaces(Inline::Strong).0,
            vec![
                Inline::Space,
                Inline::Strong(vec![word("x")]),
                Inline::SoftBreak
            ]
        );
        let only_space = Inlines(vec![Inline::Space]);
        assert_eq!(
            only_space.wrap_extracting_spaces(Inline::Emph).0,
            vec![Inline::Space, Inline::Emph(vec![]), Inline::Space]
        );
    }

    // Pandoc 3.13: an apostrophe inside a nested quotation does not close the
    // quotation around it. In the second input the nested single quotation
    // ends at the last mark, after the double quotation, so the double marks
    // are plain marks.
    #[test]
    fn a_nested_quotation_is_read_before_the_outer_close() {
        let smart = |text: &str| inlines(text, &[Extension::Smart]);
        let single = |inner| Inline::Quoted(QuoteType::SingleQuote, inner);
        assert_eq!(
            smart(r#"'He said "dogs' names".'"#),
            vec![single(vec![
                word("He"),
                Inline::Space,
                word("said"),
                Inline::Space,
                Inline::Quoted(
                    QuoteType::DoubleQuote,
                    vec![word("dogs\u{2019}"), Inline::Space, word("names")]
                ),
                word("."),
            ])]
        );
        assert_eq!(
            smart(r#"'x "'a" y'"#),
            vec![single(vec![
                word("x"),
                Inline::Space,
                word("\u{201c}\u{2019}a\u{201d}"),
                Inline::Space,
                word("y"),
            ])]
        );
    }

    fn rejected_groups(count: usize) -> String {
        format!("{}{}$2", r"$\text{".repeat(count), "}".repeat(count))
    }

    fn math_steps(text: &str) -> u64 {
        MATH_STEPS.with(|steps| steps.set(0));
        inlines(text, &[Extension::TexMathDollars]);
        MATH_STEPS.with(std::cell::Cell::get)
    }

    // Each dollar starts a search that the digit after the last dollar
    // rejects. Pandoc 3.13 gives one `Str` for each count.
    #[test]
    fn a_rejected_math_search_is_not_scanned_again() {
        let text = rejected_groups(3);
        assert_eq!(
            inlines(&text, &[Extension::TexMathDollars]),
            vec![word(&text)]
        );
        let (small, large) = (
            math_steps(&rejected_groups(500)),
            math_steps(&rejected_groups(2000)),
        );
        assert!(
            large <= small * 6,
            "{small} steps for 500 groups, {large} for 2000"
        );
        let escapes = |count: usize| format!("${}$2", r"\$".repeat(count));
        let (small, large) = (math_steps(&escapes(500)), math_steps(&escapes(2000)));
        assert!(
            large <= small * 6,
            "{small} steps for 500 escapes, {large} for 2000"
        );
    }

    fn special_inlines(text: &str, extensions: &[Extension], plain: bool) -> Vec<Inline> {
        let chars: Rc<[char]> = text.chars().collect();
        let mut special = Special::new(Extensions::from_list(extensions), Rc::clone(&chars), 0);
        special.plain = plain;
        let mut out = Inlines::new();
        convert(&chars, TextMode::Normal, &mut special, 0, &mut out);
        out.into_exact()
    }

    fn tex_steps(text: &str, plain: bool) -> u64 {
        TEX_STEPS.with(|steps| steps.set(0));
        special_inlines(text, &[Extension::RawTex], plain);
        TEX_STEPS.with(std::cell::Cell::get)
    }

    // Each `\ref` reads the bracket groups up to the last `{`, which has no
    // end, so each command fails. Pandoc 3.13 gives one `Str`.
    #[test]
    fn a_failed_reference_does_not_scan_its_brackets_again() {
        let nested = |count: usize| format!("{}x]{{", r"\ref[".repeat(count));
        let run = |count: usize| {
            format!(
                r"\ref[{}[a]{}{{",
                r"\ref[".repeat(count),
                " [a]".repeat(count)
            )
        };
        let digits = |count: usize| format!("{}x]{}{{", r"\ref[".repeat(count), "1".repeat(count));
        assert_eq!(
            inlines(&nested(2), &[Extension::RawTex]),
            vec![word(r"\ref[\ref[x]{")]
        );
        for family in [nested, run, digits] {
            let (small, large) = (
                tex_steps(&family(500), false),
                tex_steps(&family(2000), false),
            );
            assert!(
                large <= small * 5,
                "{small} steps for 500 commands, {large} for 2000"
            );
            let (small, large) = (tex_steps(&family(100), true), tex_steps(&family(400), true));
            assert!(large > small * 10, "the plain scan is not linear");
        }
    }

    // `\begin{` without a `}`: each environment name scan fails. Pandoc
    // 3.13 gives one `Str`.
    #[test]
    fn a_failed_environment_name_does_not_scan_the_rest_again() {
        let open = |count: usize| r"\begin{".repeat(count);
        assert_eq!(
            inlines(&open(2), &[Extension::RawTex]),
            vec![word(r"\begin{\begin{")]
        );
        let (small, large) = (tex_steps(&open(500), false), tex_steps(&open(2000), false));
        assert!(
            large <= small * 5,
            "{small} steps for 500 names, {large} for 2000"
        );
    }

    // The scans with a memory give the result of the scans without one.
    #[test]
    fn the_argument_memory_keeps_the_result() {
        let pieces = [
            r"\ref", r"\eqref", "[", "]", "{", "}", " ", "\t", "x", "1", ".", "*", r"\", "-",
        ];
        let mut seed: u64 = 7;
        for _ in 0..4000 {
            let mut text = String::new();
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            for _ in 0..(seed >> 59) * 2 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            assert_eq!(
                special_inlines(&text, &[Extension::RawTex], false),
                special_inlines(&text, &[Extension::RawTex], true),
                "{text:?}"
            );
        }
    }

    #[test]
    fn reads_math_with_the_extensions() {
        let math = |kind, text: &str| Inline::Math(kind, weavon_ast::Text::new(text));
        assert_eq!(
            inlines("$x^2$ $$y$$ $ no $ $5", &[Extension::TexMathDollars]),
            vec![
                math(MathType::InlineMath, "x^2"),
                Inline::Space,
                math(MathType::DisplayMath, "y"),
                Inline::Space,
                word("$"),
                Inline::Space,
                word("no"),
                Inline::Space,
                word("$"),
                Inline::Space,
                word("$5"),
            ]
        );
        assert_eq!(
            inlines("\\( z \\) \\[y\\]", &[Extension::TexMathSingleBackslash]),
            vec![
                math(MathType::InlineMath, "z"),
                Inline::Space,
                math(MathType::DisplayMath, "y")
            ]
        );
        assert_eq!(
            inlines("\\\\(x\\\\)", &[Extension::TexMathDoubleBackslash]),
            vec![math(MathType::InlineMath, "x")]
        );
    }

    #[test]
    fn cleans_attributes() {
        let raw: Vec<BorrowedAttr<'_>> = [
            ("data-foo", "1"),
            ("data-id", "2"),
            ("xml:lang", "en"),
            ("lang", "de"),
            ("id", "a"),
            ("id", "b"),
            ("class", " x  y "),
        ]
        .iter()
        .map(|&(key, value)| {
            (
                std::borrow::Cow::Borrowed(key),
                std::borrow::Cow::Borrowed(value),
            )
        })
        .collect();
        let clean = clean_attributes(&raw);
        let attr = to_attr(&clean);
        assert_eq!(attr.id, "a");
        assert_eq!(attr.classes, vec!["x", "y"]);
        assert_eq!(
            attr.attributes,
            vec![
                (Text::new("foo"), Text::new("1")),
                (Text::new("data-id"), Text::new("2")),
                (Text::new("lang"), Text::new("en")),
            ]
        );
    }

    // Pandoc 3.13, `<ol start="VALUE">`: the start number, or 1 for `None`.
    #[test]
    fn reads_integers_as_the_oracle() {
        let cases: &[(&str, Option<i64>)] = &[
            ("0x2", Some(2)),
            ("0X3", Some(3)),
            ("0o7", Some(7)),
            ("0xA", Some(10)),
            ("00012", Some(12)),
            ("- 2", Some(-2)),
            ("((2))", Some(2)),
            (" ( 2 ) ", Some(2)),
            ("(- 2)", Some(-2)),
            ("\u{a0}2", Some(2)),
            ("\u{2003}2", Some(2)),
            ("\n2", Some(2)),
            ("-0x2", Some(-2)),
            ("0xffffffffffffffff", Some(-1)),
            ("99999999999999999999", Some(7_766_279_631_452_241_919)),
            ("9223372036854775808", Some(i64::MIN)),
            ("-9223372036854775809", Some(i64::MAX)),
            ("+2", None),
            ("0b11", None),
            ("0x", None),
            ("1_0", None),
            ("2.0", None),
            ("2e0", None),
            ("\u{662}", None),
            ("--2", None),
            ("-(2)", None),
            ("(2", None),
            ("3 4", None),
            ("0x1G", None),
            ("-", None),
            ("", None),
        ];
        for (text, expected) in cases {
            assert_eq!(read_integer(text), *expected, "{text:?}");
        }
    }

    #[test]
    fn escapes_urls_and_reads_styles() {
        assert_eq!(escape_uri(" sp ace "), "%20sp%20ace%20");
        assert_eq!(
            style_property("color:red; Width: 25% ;", "width").as_deref(),
            Some("25%")
        );
        assert_eq!(style_property("color:red", "width"), None);
    }
}
