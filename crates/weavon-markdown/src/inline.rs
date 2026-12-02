//! The inline phase: Pandoc's inline grammar for Markdown.

mod delimiters;
mod links;
mod native;
mod spans;
mod text;

#[cfg(test)]
use links::cite_key;
use links::{autolink_len, is_email, split_citations};
pub(crate) use spans::parse_attributes;
#[cfg(test)]
pub(crate) use text::unescape;
pub(crate) use text::{
    AbbreviationEnds, decode_entities, decode_entities_cow, is_comment_block, is_one_comment,
    join_abbreviations, merge, normalize, strip_comments, unescape_cow,
};
use text::{
    drain_merged, entity_at, join_white_space_from, normalize_from, raw_content, trim_inlines,
};

use crate::block::SPACE;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use weavon_ast::{
    Attr, Block, Citation, CitationMode, Format, Inline, MathType, QuoteType, Target, Text,
};
use weavon_core::Extension;
use weavon_latex_reader::{CommandClass, RawKind};

use crate::block::{Parser, escape_uri, escape_uri_cow, html_attr, html_tag_len};

/// The format of a marker inline that the parser removes after merging.
const NOTHING: &str = "\u{0}nothing";

/// The number of characters that the raw TeX of one command can use.
const RAW_TEX_WINDOW: usize = 1024;

/// Comes before an escaped period in a `Str`, so that the word before it
/// is no abbreviation: Pandoc joins only a word that holds its period.
/// The end of the read removes it. A noncharacter, so that input text
/// holds it only by a rare mistake.
pub(crate) const ESCAPED_PERIOD: char = '\u{fdd0}';

/// The format of a raw HTML comment that `{=html}` gave, with
/// `--strip-comments`: it stays (oracle probes), and the end of the read
/// makes it `html` again.
pub(crate) const KEPT_HTML: &str = "\u{0}kept-html";

/// What ends a sequence of inlines.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Stop {
    DoubleQuote,
    SingleQuote,
    Strikeout,
    Mark,
}

/// The kind of text that a window parse reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Window {
    /// The text of a block, trimmed at both ends.
    Text,
    /// The text of a link or an image: trimmed, and it ends at a block tag.
    Label,
    /// The text of a bracketed span or an inline note: it keeps its white
    /// space at the ends, and it ends at a block tag.
    Content,
    /// The contents of a native span: it keeps its white space at the ends,
    /// and it ends at a block tag.
    Element,
}

/// A window `lo..hi` of one text buffer. A sub-parse of a label or of span
/// contents reads the buffer of its parent by absolute position, with no copy.
#[derive(Clone, Copy)]
struct Chars<'s> {
    all: &'s [char],
    lo: usize,
    hi: usize,
}

/// A position or a range in a `Chars` window.
trait At {
    type Out: ?Sized;
    fn at<'s>(self, chars: &Chars<'s>) -> Option<&'s Self::Out>;
}

impl At for usize {
    type Out = char;
    fn at<'s>(self, chars: &Chars<'s>) -> Option<&'s char> {
        if self < chars.lo || self >= chars.hi {
            return None;
        }
        chars.all.get(self)
    }
}

impl At for Range<usize> {
    type Out = [char];
    fn at<'s>(self, chars: &Chars<'s>) -> Option<&'s [char]> {
        if self.start < chars.lo || self.end > chars.hi {
            return None;
        }
        chars.all.get(self)
    }
}

impl<'s> Chars<'s> {
    fn get<I: At>(&self, index: I) -> Option<&'s I::Out> {
        index.at(self)
    }

    /// The end of the window: positions are absolute.
    fn len(&self) -> usize {
        self.hi
    }
}

struct Inl<'p, 's> {
    p: &'p mut Parser,
    s: Chars<'s>,
    i: usize,
    in_link: bool,
    /// The kind of text. Each kind but `Window::Text` ends at the first
    /// block tag that the parse reaches.
    window: Window,
    depth: usize,
    ix: Index,
    /// The number of open superscripts and subscripts.
    scripts: usize,
    /// Bit 1: inside a single quote; bit 2: inside a double quote.
    quotes: u8,
    /// The shared result buffer of emphasis attempts.
    buf: Vec<Inline>,
    /// An empty list with capacity that `inline_into_buffer` reuses, so
    /// that each inline does not make a new list.
    spare: Vec<Inline>,
    /// The number of active `seq_closing` loops. When it is above zero, the
    /// result of an inline that runs to the end of the text is discarded.
    closing: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineDestination {
    Result,
    EmphasisBuffer,
}

/// A construct whose failure the memo keeps.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Construct {
    /// An emphasis opener: the delimiter and the length of its run.
    Emphasis(char, usize),
    /// A quote, script, strikeout or mark opener, by its stop.
    Opener(Stop),
    /// The contents of a delimited sequence from a position, by its stop.
    Contents(Stop),
}

/// The memo key: the construct, its start, and the context flags
/// (`Inl::memo_flags`). The text and the extensions are fixed for one `Inl`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MemoKey {
    at: usize,
    construct: Construct,
    flags: u8,
}

/// A character class that `find` searches for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Find {
    Char(char),
    /// A `'` that can close a single quote.
    QuoteCloser,
    /// An unescaped dollar or percent sign.
    MathBoundary,
    /// An unescaped TeX group delimiter.
    MathBrace,
    /// Unescaped space or newline in a script.
    ScriptSpace,
    /// Two `$` characters.
    DoubleDollar,
    /// A blank line inside the text.
    BlankLine,
    /// Two `~` characters.
    DoubleTilde,
    /// Two `=` characters.
    DoubleEquals,
    /// A character with an even number of backslashes before it.
    Unescaped(char),
    /// A white-space character.
    Space,
    /// A run of the emphasis delimiter that can close an emphasis.
    Ender(char, usize),
}

/// The memo of one parse, and the lookup tables that it shares with the
/// sub-parses of windows of its buffer.
#[derive(Default)]
struct Index {
    tables: Rc<RefCell<Tables>>,
    /// The memo of failed attempts, with the largest depth of a failure.
    /// A failure holds at each depth that is not larger. If the depth limit
    /// did not stop a parse inside the attempt, a smaller depth gives the
    /// same parse. If it did, the input is deeper than the limit, and the
    /// result stays limited in this way so that the time stays linear.
    memo: HashMap<MemoKey, usize>,
}

/// Lazily built lookup tables over the whole buffer, so that a failed opener
/// does not scan the rest of the text again. A sub-parse window starts after
/// a `[` or a `>` and ends before the matching `]` or `<`, so a match that
/// the tables give inside the window is a match of the window text too; a
/// match past the end of the window is no match.
#[derive(Default)]
pub(crate) struct Tables {
    /// For each `[`, the index of its `]`, or `u32::MAX`.
    brackets: Vec<u32>,
    brackets_ready: bool,
    /// The start of each maximal backtick run, by run length.
    code_runs: HashMap<usize, Vec<usize>>,
    code_runs_ready: bool,
    /// The last query and its result for each class. The first match at or
    /// after a later start is the same while the start does not pass it.
    finds: HashMap<Find, (usize, Option<usize>)>,
    /// The same for literal patterns.
    patterns: HashMap<Text, (usize, Option<usize>)>,
    /// The next closing dollar after the end of each TeX comment.
    math_comments: HashMap<usize, Option<MathEnd>>,
    /// The closing brace of each TeX group, if present.
    math_braces: HashMap<usize, Option<usize>>,
    /// The positions of each `\end{name}`, by name.
    env_ends: Option<HashMap<Text, Vec<usize>>>,
    /// For each `(`, the index of its `)`, or `u32::MAX`.
    parens: Vec<u32>,
    parens_ready: bool,
    /// Reusable stack for bracket and parenthesis matching.
    pair_stack: Vec<usize>,
    /// For each `<span>` tag, the start of its closing tag.
    spans: Option<HashMap<usize, usize>>,
}

/// Maximum number of distinct backtick run-length buckets retained across
/// paragraph resets. Dropping larger tables keeps subsequent short paragraphs
/// O(1) after a high-cardinality backtick paragraph.
const MAX_RETAINED_CODE_RUN_LENGTHS: usize = 64;

impl Tables {
    /// Empties the tables for a new buffer. All collections keep their capacity,
    /// except `code_runs` which is reset if it grew past the retained-key cap.
    fn reset(&mut self) {
        self.brackets_ready = false;
        self.code_runs_ready = false;
        if self.code_runs.len() > MAX_RETAINED_CODE_RUN_LENGTHS {
            self.code_runs = HashMap::new();
        } else {
            for runs in self.code_runs.values_mut() {
                crate::step(1);
                runs.clear();
            }
        }
        self.finds.clear();
        self.patterns.clear();
        self.math_comments.clear();
        self.math_braces.clear();
        self.env_ends = None;
        self.parens_ready = false;
        self.spans = None;
    }
}

/// A math span that `math_span` found.
struct MathSpan {
    /// The span is `$$…$$`.
    display: bool,
    /// The body, without the dollars.
    body: Range<usize>,
    /// The closing `$` follows a TeX comment line: the body loses its
    /// trailing spaces.
    after_comment: bool,
    /// The position after the closing dollars.
    end: usize,
}

#[derive(Clone, Copy)]
struct MathEnd {
    dollar: usize,
    after_comment: bool,
}

fn is_alnum(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

fn is_space(c: Option<char>) -> bool {
    matches!(c, Some(' ' | '\t' | '\n') | None)
}

/// Bytes allowed in the fast-path ASCII plain-text inline parser.
/// Excludes non-ASCII, control characters other than `\t` and `\n`, and all
/// inline Markdown delimiter/trigger bytes.
const PLAIN_SAFE: [bool; 256] = {
    let mut t = [false; 256];
    let mut b = 0x20usize;
    while b < 0x7f {
        t[b] = true;
        b += 1;
    }
    t[b'\t' as usize] = true;
    t[b'\n' as usize] = true;
    let special = b"*_`\\[]!^~<$&@\"'={";
    let mut i = 0;
    while i < special.len() {
        t[special[i] as usize] = false;
        i += 1;
    }
    t
};

impl Parser {
    /// Tells whether the text of a bracket label is a bracketed citation, as
    /// the inline parse reads it (oracle: `[see @x]` and `[\*@x]` are
    /// citations, `[*@x*]` and `[a@b.com]` are not). The check changes no
    /// state.
    pub(crate) fn is_citation_label(&mut self, label: &str) -> bool {
        if !label.contains('@') {
            return false;
        }
        let depth = self.depth;
        self.count_only(|p| {
            let empty = Chars {
                all: &[],
                lo: 0,
                hi: 0,
            };
            let mut inl = Inl::new(p, empty, Index::default(), false, depth);
            let single = [label];
            let owned;
            let parts: &[&str] = if label.contains(';') {
                owned = split_citations(label);
                &owned
            } else {
                &single
            };
            let ok = inl.citations(parts).is_some();
            inl.recycle_buffers();
            ok
        })
    }

    /// Fast path for plain ASCII text containing no inline Markdown delimiters,
    /// smart punctuation sequences, hard line breaks, or matching abbreviations.
    /// Produces the exact same `Vec<Inline>` as `parse_inlines_in` with zero
    /// temporary allocations.
    pub(crate) fn try_parse_plain_inlines(&mut self, text: &str) -> Option<Vec<Inline>> {
        if self.abbreviation_ends.has_empty() {
            return None;
        }
        let raw_bytes = text.as_bytes();
        // Trim leading and trailing spaces/tabs; bail if leading/trailing
        // whitespace contains `\n` or `\r` so leading `  \n` line breaks go
        // through the full parser.
        let mut lo = 0usize;
        while lo < raw_bytes.len() && matches!(raw_bytes[lo], b' ' | b'\t') {
            lo += 1;
        }
        let mut hi = raw_bytes.len();
        while hi > lo && matches!(raw_bytes[hi - 1], b' ' | b'\t') {
            hi -= 1;
        }
        if lo == hi {
            crate::step(text.len());
            return Some(Vec::new());
        }
        let trimmed = text.get(lo..hi)?;
        let bytes = trimmed.as_bytes();
        if bytes.first() == Some(&b'\n') || bytes.last() == Some(&b'\n') {
            return None;
        }
        let allow_colon = !self.ext(Extension::Emoji) && !self.ext(Extension::AutolinkBareUris);
        let allow_hash = !self.ext(Extension::XTags);
        let allow_newline = !self.ext(Extension::HardLineBreaks)
            && !self.ext(Extension::IgnoreLineBreaks)
            && !self.ext(Extension::EastAsianLineBreaks);
        let smart = self.ext(Extension::Smart);
        let old_dashes = smart && self.ext(Extension::OldDashes);

        // Pass 1: validate every byte, check for `--`, `...`, `  \n`, and
        // abbreviations, and count the exact number of output Inline elements.
        let mut tokens = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            let word_start = i;
            while i < bytes.len() {
                let b = bytes[i];
                if matches!(b, b' ' | b'\t' | b'\n') {
                    break;
                }
                if !PLAIN_SAFE[usize::from(b)] {
                    return None;
                }
                match b {
                    b':' if !allow_colon => return None,
                    b'#' if !allow_hash => return None,
                    b'-' if smart => {
                        if bytes.get(i + 1) == Some(&b'-')
                            || (old_dashes && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
                        {
                            return None;
                        }
                    }
                    b'.' if smart
                        && bytes.get(i + 1) == Some(&b'.')
                        && bytes.get(i + 2) == Some(&b'.') =>
                    {
                        return None;
                    }
                    _ => {}
                }
                i += 1;
            }
            let word_end = i;
            tokens += 1;
            if i == bytes.len() {
                if tokens == 1 {
                    if !self.can_read() {
                        return None;
                    }
                    crate::step(text.len());
                    return Some(vec![Inline::Str(Text::new(trimmed))]);
                }
                break;
            }
            let mut has_newline = false;
            let mut spaces_before_nl = 0usize;
            while i < bytes.len() {
                match bytes[i] {
                    b' ' | b'\t' => {
                        if !has_newline {
                            spaces_before_nl += 1;
                        }
                        i += 1;
                    }
                    b'\n' => {
                        if !allow_newline || (!has_newline && spaces_before_nl >= 2) {
                            return None;
                        }
                        if has_newline && i >= 2 && matches!(bytes[i - 1], b' ' | b'\t') {
                            return None;
                        }
                        has_newline = true;
                        i += 1;
                    }
                    _ => break,
                }
            }
            tokens += 1;
            if smart && !has_newline {
                let last_byte = bytes[word_end - 1];
                if self.abbreviation_ends.may_end_ascii(last_byte) {
                    let word = &trimmed[word_start..word_end];
                    let tail = word
                        .rsplit(|c: char| !c.is_alphanumeric() && c != '.')
                        .next()
                        .unwrap_or(word);
                    if self.abbreviations.contains(tail) {
                        return None;
                    }
                }
            }
        }

        if !self.can_read() {
            return None;
        }
        crate::step(text.len());

        // Pass 2: build exact-capacity Vec<Inline>.
        let mut out = Vec::with_capacity(tokens);
        let mut i = 0usize;
        while i < bytes.len() {
            let word_start = i;
            while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\n') {
                i += 1;
            }
            out.push(Inline::Str(Text::new(&trimmed[word_start..i])));
            if i == bytes.len() {
                break;
            }
            let mut has_newline = false;
            while i < bytes.len() {
                match bytes[i] {
                    b' ' | b'\t' => i += 1,
                    b'\n' => {
                        has_newline = true;
                        i += 1;
                    }
                    _ => break,
                }
            }
            out.push(if has_newline {
                Inline::SoftBreak
            } else {
                Inline::Space
            });
        }
        Some(out)
    }

    /// Parses raw Markdown text into inlines.
    pub(crate) fn parse_inlines(&mut self, text: &str) -> Vec<Inline> {
        self.parse_inlines_in(text, false, self.depth)
    }

    fn parse_inlines_in(&mut self, text: &str, in_link: bool, depth: usize) -> Vec<Inline> {
        if !in_link
            && depth < self.max_depth
            && let Some(fast) = self.try_parse_plain_inlines(text)
        {
            return fast;
        }
        crate::step(text.len());
        // Reuse a `Vec<char>` from the pool so no `Rc<[char]>` is allocated.
        let mut list = self.char_buffers.pop().unwrap_or_default();
        list.clear();
        list.extend(text.chars());
        let chars = Chars {
            all: &list,
            lo: 0,
            hi: list.len(),
        };
        // The tables of the last parse serve again when no window kept them.
        let tables = match self.spare_tables.take() {
            Some(tables) if Rc::strong_count(&tables) == 1 && Rc::weak_count(&tables) == 0 => {
                tables.borrow_mut().reset();
                tables
            }
            _ => Rc::default(),
        };
        let ix = Index {
            tables: Rc::clone(&tables),
            memo: HashMap::new(),
        };
        let out = self.parse_window(chars, ix, in_link, Window::Text, depth);
        self.spare_tables = Some(tables);
        self.char_buffers.push(list);
        out
    }

    fn parse_window(
        &mut self,
        chars: Chars<'_>,
        ix: Index,
        in_link: bool,
        kind: Window,
        depth: usize,
    ) -> Vec<Inline> {
        let buffer = self.inline_buffers.pop().unwrap_or_default();
        let mut inl = Inl::new(self, chars, ix, in_link, depth);
        inl.window = kind;
        let mut seq = inl.seq_into(buffer);
        inl.recycle_buffers();
        let mut out = match kind {
            Window::Text | Window::Label => normalize_from(&mut seq),
            Window::Content | Window::Element => join_white_space_from(&mut seq),
        };
        seq.clear();
        self.inline_buffers.push(seq);
        if self.ext(Extension::EastAsianLineBreaks) {
            out.retain(|x| !matches!(x, Inline::RawInline(b) if b.0.as_str() == NOTHING));
        }
        if self.ext(Extension::Smart) {
            let abbreviations = std::mem::take(&mut self.abbreviations);
            let out = join_abbreviations(out, &abbreviations, &self.abbreviation_ends);
            self.abbreviations = abbreviations;
            return out;
        }
        out
    }
}

impl<'p, 's> Inl<'p, 's> {
    fn new(p: &'p mut Parser, s: Chars<'s>, ix: Index, in_link: bool, depth: usize) -> Self {
        let buf = p.emphasis_buffers.pop().unwrap_or_default();
        let spare = p.inline_buffers.pop().unwrap_or_default();
        Inl {
            p,
            i: s.lo,
            s,
            in_link,
            window: Window::Text,
            depth,
            ix,
            scripts: 0,
            quotes: 0,
            buf,
            spare,
            closing: 0,
        }
    }

    pub(super) fn recycle_buffers(mut self) {
        self.buf.clear();
        self.p.emphasis_buffers.push(self.buf);
        self.spare.clear();
        self.p.inline_buffers.push(self.spare);
    }

    fn memo_key(&self, at: usize, construct: Construct) -> MemoKey {
        MemoKey {
            at,
            construct,
            flags: self.memo_flags(),
        }
    }

    /// Returns true when an earlier attempt of `construct` at `at` failed in
    /// the current context, at the current depth or deeper.
    fn failed_before(&self, at: usize, construct: Construct) -> bool {
        self.ix
            .memo
            .get(&self.memo_key(at, construct))
            .is_some_and(|depth| self.depth <= *depth)
    }

    fn remember_failure(&mut self, at: usize, construct: Construct) {
        let depth = self.depth;
        let entry = self
            .ix
            .memo
            .entry(self.memo_key(at, construct))
            .or_default();
        *entry = (*entry).max(depth);
    }
}

impl<'s> Inl<'_, 's> {
    fn peek(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }

    fn cur(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn prev(&self) -> Option<char> {
        self.i.checked_sub(1).and_then(|k| self.s.get(k)).copied()
    }

    fn ext(&self, e: Extension) -> bool {
        self.p.ext(e)
    }

    fn starts_with(&self, pat: &str) -> bool {
        pat.chars()
            .enumerate()
            .all(|(k, c)| self.s.get(self.i + k) == Some(&c))
    }

    fn text(&self, from: usize, to: usize) -> Text {
        crate::step(to.saturating_sub(from));
        let chars = self.s.get(from..to).unwrap_or(&[]);
        let mut text = Text::with_capacity(chars.iter().map(|c| c.len_utf8()).sum());
        text.extend(chars);
        text
    }

    fn text_into(&self, from: usize, to: usize, out: &mut Text) {
        crate::step(to.saturating_sub(from));
        out.clear();
        if let Some(chars) = self.s.get(from..to) {
            out.extend(chars);
        }
    }

    fn matches_at(&self, kind: Find, k: usize) -> bool {
        crate::step(1);
        let at = |j: usize| self.s.get(j).copied();
        match kind {
            Find::Char(c) => at(k) == Some(c),
            Find::QuoteCloser => at(k) == Some('\'') && !is_alnum(at(k + 1)),
            Find::MathBoundary => matches!(at(k), Some('$' | '%' | '{')) && !self.escaped(k),
            Find::MathBrace => matches!(at(k), Some('{' | '}' | '%')) && !self.escaped(k),
            Find::ScriptSpace => matches!(at(k), Some(' ' | '\n' | '\t')) && !self.escaped(k),
            Find::DoubleDollar => at(k) == Some('$') && at(k + 1) == Some('$') && !self.escaped(k),
            Find::Unescaped(c) => at(k) == Some(c) && !self.escaped(k),
            Find::Space => at(k).is_some_and(char::is_whitespace),
            Find::BlankLine => at(k) == Some('\n') && at(k + 1) == Some('\n'),
            Find::DoubleTilde => at(k) == Some('~') && at(k + 1) == Some('~'),
            Find::DoubleEquals => at(k) == Some('=') && at(k + 1) == Some('='),
            Find::Ender(c, n) => self.ender_at(k, c, n),
        }
    }

    /// Runs `f` on the whole buffer, so that a table holds for each window.
    fn widened<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let (lo, hi) = (self.s.lo, self.s.hi);
        self.s.lo = 0;
        self.s.hi = self.s.all.len();
        let out = f(self);
        self.s.lo = lo;
        self.s.hi = hi;
        out
    }

    /// Returns `k` when it is a match inside the window.
    fn inside(&self, k: u32) -> Option<usize> {
        let k = usize::try_from(k).ok()?;
        (k < self.s.hi && k != u32::MAX as usize).then_some(k)
    }

    /// Returns the first index at or after `from` where `kind` matches.
    fn find(&mut self, kind: Find, from: usize) -> Option<usize> {
        let hi = self.s.hi;
        self.widened(|inl| inl.find_in_buffer(kind, from))
            .filter(|k| *k < hi)
    }

    fn find_in_buffer(&mut self, kind: Find, from: usize) -> Option<usize> {
        let tables = Rc::clone(&self.ix.tables);
        if let Some(&(start, result)) = tables.borrow().finds.get(&kind)
            && from >= start
            && result.is_none_or(|r| r >= from)
        {
            return result;
        }
        // No match from `start` on: only the text before `start` is new.
        let known_empty = match tables.borrow().finds.get(&kind) {
            Some(&(start, None)) if from < start => start,
            _ => self.s.len(),
        };
        let result = (from..known_empty).find(|k| self.matches_at(kind, *k));
        tables.borrow_mut().finds.insert(kind, (from, result));
        result
    }

    /// Returns the first index at or after `from` where the literal `pat` starts.
    fn find_pattern(&mut self, pat: &str, from: usize) -> Option<usize> {
        let end = self.s.hi.checked_sub(pat.chars().count())?;
        self.widened(|inl| inl.find_pattern_in_buffer(pat, from))
            .filter(|k| *k <= end)
    }

    fn find_pattern_in_buffer(&mut self, pat: &str, from: usize) -> Option<usize> {
        let tables = Rc::clone(&self.ix.tables);
        if let Some(&(start, result)) = tables.borrow().patterns.get(pat)
            && from >= start
            && result.is_none_or(|r| r >= from)
        {
            return result;
        }
        let chars: Vec<char> = pat.chars().collect();
        let result = (from..self.s.len()).find(|k| {
            crate::step(1);
            chars
                .iter()
                .enumerate()
                .all(|(j, c)| self.s.get(k + j) == Some(c))
        });
        tables
            .borrow_mut()
            .patterns
            .insert(Text::new(pat), (from, result));
        result
    }

    fn ender_at(&self, at: usize, c: char, n: usize) -> bool {
        for k in 0..n {
            if self.s.get(at + k) != Some(&c) {
                return false;
            }
        }
        c == '*'
            || !self.ext(Extension::IntrawordUnderscores)
            || !is_alnum(self.s.get(at + n).copied())
    }

    fn at_stop(&self, stop: Stop) -> bool {
        match stop {
            Stop::DoubleQuote => self.cur() == Some('"'),
            Stop::SingleQuote => self.cur() == Some('\'') && !is_alnum(self.peek(1)),
            Stop::Strikeout => self.starts_with("~~"),
            Stop::Mark => self.starts_with("=="),
        }
    }

    fn seq(&mut self) -> Vec<Inline> {
        self.seq_into(Vec::new())
    }

    /// As [`Inl::seq`], into the empty list `out`.
    fn seq_into(&mut self, mut out: Vec<Inline>) -> Vec<Inline> {
        while self.i < self.s.len() && self.p.can_read() {
            let start = self.i;
            self.inline(InlineDestination::Result, &mut out);
            if self.i == start {
                self.i += 1;
            }
        }
        out
    }

    /// Returns the context flags that change the result of a sequence: inside
    /// a link, inside a superscript or a subscript, inside a single quote,
    /// inside a double quote. Each context has its own bit.
    fn memo_flags(&self) -> u8 {
        u8::from(self.in_link)
            | (u8::from(self.scripts > 0) << 1)
            | (u8::from(self.quotes & 1 != 0) << 2)
            | (u8::from(self.quotes & 2 != 0) << 3)
    }

    /// Parses inlines up to `stop` and returns them when the stop is found.
    ///
    /// A sequence that starts at a position with the same stop and flags
    /// always ends the same way. When one such sequence finds no stop, each
    /// position where it read an inline is remembered: a sequence that
    /// starts there reads the same inlines. A later sequence that reaches or
    /// starts at one of them fails at once. Thus each position is read at
    /// most one time for each stop.
    fn seq_closing(&mut self, stop: Stop) -> Option<Vec<Inline>> {
        let begin = self.i;
        let mut visited = Vec::new();
        // A failed sequence is not in the result, so its note numbers do not count.
        let note_number = self.p.note_number;
        // The contents go into the shared buffer, so that a nested emphasis
        // that fails does not copy its contents into this sequence.
        let mark = self.buf.len();
        self.closing += 1;
        let found = loop {
            if !self.p.can_read() || self.failed_before(self.i, Construct::Contents(stop)) {
                break false;
            }
            if self.at_stop(stop) {
                break true;
            }
            if self.i >= self.s.len() {
                break false;
            }
            visited.push(self.i);
            if self.at_limit() {
                match self.literal_stop(stop) {
                    Some(end) => self.literal_to(end),
                    None => break false,
                }
                continue;
            }
            self.inline_into_buffer();
        };
        self.closing -= 1;
        if found {
            return Some(self.buf.drain(mark..).collect());
        }
        self.buf.truncate(mark);
        self.p.note_number = note_number;
        self.remember_failure(begin, Construct::Contents(stop));
        for at in visited {
            self.remember_failure(at, Construct::Contents(stop));
        }
        None
    }

    /// Returns true at the depth limit. There `inline` gives each character
    /// as literal text, so a loop only looks for its own closer. The loops
    /// find the closer with `find`, so that the passes of many failed
    /// attempts over the rest of the text do not read each character again.
    fn at_limit(&self) -> bool {
        self.depth >= self.p.max_depth
    }

    /// Appends the text up to `end` to the buffer as one literal `Str`.
    fn literal_to(&mut self, end: usize) {
        if end > self.i {
            let text = self.text(self.i, end);
            self.buf.push(Inline::Str(text));
            self.i = end;
        }
    }

    /// Returns the position of `stop` when the text from here is literal.
    /// The caller checked that the current position is no stop.
    fn literal_stop(&mut self, stop: Stop) -> Option<usize> {
        let from = self.i + 1;
        match stop {
            Stop::DoubleQuote => self.find(Find::Char('"'), from),
            Stop::SingleQuote => self.find(Find::QuoteCloser, from),
            Stop::Strikeout => self.find(Find::DoubleTilde, from),
            Stop::Mark => self.find(Find::DoubleEquals, from),
        }
    }

    /// Moves a literal emphasis loop to the next ender of `n` characters, or
    /// to the end of the text. The caller checked that the current position
    /// is no ender. An active sequence fails at the end of the text and
    /// discards the result, so no text is made for it.
    fn literal_to_ender(&mut self, c: char, n: usize) {
        match self.find(Find::Ender(c, n), self.i + 1) {
            Some(end) => self.literal_to(end),
            None if self.closing > 0 => self.i = self.s.len(),
            None => self.literal_to(self.s.len()),
        }
    }

    /// Parses one inline and appends it to `out`.
    fn inline(&mut self, destination: InlineDestination, out: &mut Vec<Inline>) {
        if !self.p.can_read() {
            self.i = self.s.len();
            return;
        }
        let Some(c) = self.cur() else {
            return;
        };
        crate::step(1);
        if self.at_limit() {
            self.i += 1;
            let mut t = Text::default();
            t.push(c);
            out.push(Inline::Str(t));
            return;
        }
        self.depth += 1;
        if matches!(c, '*' | '_') {
            self.enclosure(c, destination, out);
        } else {
            self.inline_inner(c, out);
        }
        self.depth -= 1;
    }

    /// Parses one inline inside an emphasis and appends it to the emphasis buffer.
    fn inline_into_buffer(&mut self) {
        let start = self.i;
        // A nested call takes an empty list and gives back its own one.
        let mut out = std::mem::take(&mut self.spare);
        self.inline(InlineDestination::EmphasisBuffer, &mut out);
        self.buf.append(&mut out);
        self.spare = out;
        if self.i == start {
            self.i += 1;
        }
    }

    fn inline_inner(&mut self, c: char, out: &mut Vec<Inline>) {
        let handled = match c {
            ' ' | '\t' => return self.whitespace(out),
            '\n' => return self.newline(out),
            '\\' => return self.escape(out),
            '`' => return self.code(out),
            '[' => self.bracket(false, out),
            '!' if self.peek(1) == Some('[') => {
                if self.ext(Extension::XEmbeds) && self.embed(out) {
                    return;
                }
                let ok = self.bracket(true, out);
                if !ok {
                    self.count_label_notes(self.i + 1);
                }
                ok
            }
            '^' => self.caret(out),
            '~' => self.tilde(out),
            '<' => self.angle(out),
            '$' if self.ext(Extension::TexMathDollars) => self.dollar_math(out),
            '&' => self.entity(out),
            '@' if self.ext(Extension::Citations) || self.ext(Extension::ExampleLists) => {
                self.at_sign(out)
            }
            '"' if self.ext(Extension::Smart) && is_alnum(self.prev()) => {
                self.i += 1;
                return out.push(Inline::Str("\u{201d}".into()));
            }
            '"' if self.ext(Extension::Smart) => {
                if !self.double_quoted(out) {
                    self.i += 1;
                    out.push(Inline::Str("\u{201d}".into()));
                }
                return;
            }
            '\'' if self.ext(Extension::Smart) => return self.single_quote(out),
            '-' if self.peek(1) == Some('@')
                && self.ext(Extension::Citations)
                && !is_alnum(self.prev()) =>
            {
                self.suppress_cite(out)
            }
            '-' if self.ext(Extension::Smart) => self.dash(out),
            '.' if self.ext(Extension::Smart) && self.starts_with("...") => {
                self.i += 3;
                out.push(Inline::Str("\u{2026}".into()));
                true
            }
            '=' if self.ext(Extension::Mark) && self.starts_with("==") => self.mark(out),
            ':' if self.ext(Extension::Emoji) => self.emoji(out),
            '#' if self.ext(Extension::XTags) => self.tag(out),
            '{' if self.ext(Extension::XCriticmarkup) => self.critic(out),
            _ => false,
        };
        if handled {
            return;
        }
        if self.bare_uri(out) {
            return;
        }
        self.str_run(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn with_inl<R>(text: &str, run: impl FnOnce(&mut Inl<'_, '_>) -> R) -> R {
        let mut options = weavon_core::ReaderOptions::default();
        options.extensions = weavon_core::default_extensions("markdown");
        let mut parser = Parser::new(&options, "", 128);
        let all: Vec<char> = text.chars().collect();
        let hi = all.len();
        let chars = Chars {
            all: &all,
            lo: 0,
            hi,
        };
        let mut inl = Inl::new(&mut parser, chars, Index::default(), false, 0);
        let res = run(&mut inl);
        inl.recycle_buffers();
        res
    }

    #[test]
    fn each_context_has_its_own_memo_flags() {
        let flags = with_inl("", |inl| {
            let mut all = Vec::new();
            for in_link in [false, true] {
                for scripts in [0, 1] {
                    for quotes in 0..4u8 {
                        inl.in_link = in_link;
                        inl.scripts = scripts;
                        inl.quotes = quotes;
                        all.push(inl.memo_flags());
                    }
                }
            }
            all
        });
        let distinct: HashSet<u8> = flags.iter().copied().collect();
        assert_eq!(distinct.len(), 16, "{flags:?}");
        assert!(flags.contains(&0));
    }

    #[test]
    fn a_failed_sequence_does_not_fail_in_another_context() {
        // Outside a superscript, the unmatched `*` runs to the end, so the
        // double quote has no closer. Inside a superscript the `*` stays
        // literal and the quote closes. The first failure must not decide
        // the second attempt at the same position.
        let (outside, inside) = with_inl("\"*b\" x", |inl| {
            inl.i = 1;
            let outside = inl.seq_closing(Stop::DoubleQuote).is_some();
            inl.i = 1;
            inl.scripts = 1;
            let inside = inl.seq_closing(Stop::DoubleQuote).is_some();
            (outside, inside)
        });
        assert!(!outside);
        assert!(inside);
    }

    #[test]
    fn attributes_parse() {
        let (attr, used) =
            parse_attributes("{#a .b c=d e=\"f g\"} x", |b| b.is_ascii_punctuation())
                .unwrap_or_default();
        assert_eq!(used, 19);
        assert_eq!(attr.id, "a");
        assert_eq!(attr.classes, vec!["b"]);
        assert_eq!(
            attr.attributes,
            vec![("c".into(), "d".into()), ("e".into(), "f g".into())]
        );
        assert!(parse_attributes("{a b}", |b| b.is_ascii_punctuation()).is_none());
        assert!(parse_attributes("{#}", |b| b.is_ascii_punctuation()).is_none());
    }

    #[test]
    fn entities_and_escapes() {
        assert_eq!(decode_entities("a&amp;b&#65;&#x42;&bogus;"), "a&bAB&bogus;");
        assert_eq!(unescape("a\\*b\\c"), "a*b\\c");
    }

    #[test]
    fn autolinks_and_keys() {
        assert_eq!(autolink_len("<http://x>"), Some(10));
        assert_eq!(autolink_len("<a@b.c>"), Some(7));
        assert_eq!(autolink_len("<a b>"), None);
        assert_eq!(cite_key("@doe:2001."), Some(("doe:2001".into(), 9)));
        assert_eq!(cite_key("@{a.b}"), Some(("a.b".into(), 6)));
        assert_eq!(cite_key("@{a b}"), None);
        assert_eq!(cite_key("@*"), Some(("*".into(), 2)));
        assert_eq!(cite_key("@*x"), Some(("*x".into(), 3)));
        assert_eq!(cite_key("@**"), Some(("*".into(), 2)));
        assert_eq!(cite_key("@*:"), Some(("*".into(), 2)));
        assert_eq!(cite_key("@x*"), Some(("x".into(), 2)));
    }
}
