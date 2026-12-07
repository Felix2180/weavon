//! The inline parser: code spans, links, emphasis and the inline extensions.
//!
//! The parser makes a list of nodes with a delimiter stack and a bracket
//! stack, as the CommonMark reference implementations do. A node is text,
//! a finished inline, or a run of delimiters.

mod links;
mod scanning;

pub(crate) use links::is_word_char;

use std::cell::Cell;

use weavon_ast::{Attr, Block, Inline, QuoteType, Text};

use std::collections::HashMap;

use crate::builder::Inlines;
use crate::scan::HtmlMemo;
use crate::sourcepos::{InlinePos, InlineSource};
use crate::{Config, FastHashMap};
use links::Runs;

/// A link reference definition.
#[derive(Debug, Clone)]
pub(crate) struct LinkDef {
    pub(crate) url: Text,
    pub(crate) title: Text,
    pub(crate) attr: Attr,
}

/// What the inline parser needs from the document.
pub(crate) struct Env<'a> {
    pub(crate) config: &'a Config,
    pub(crate) refs: &'a HashMap<Text, LinkDef>,
    /// Implicit heading references added after first-pass heading ID assignment.
    pub(crate) implicit_refs: &'a HashMap<Text, LinkDef>,
    /// The footnotes: label to converted blocks.
    pub(crate) notes: &'a HashMap<String, Vec<Block>>,
    /// The label of the footnote body that is parsed. In a body, a reference
    /// to this label stays text, and a reference to another note becomes an empty `Str`.
    pub(crate) current_note: Option<&'a str>,
    /// The levels of nesting that the inlines can still use.
    pub(crate) depth_budget: usize,
    /// For `rebase_relative_paths`: the folder of the file that holds the text.
    pub(crate) dir: Option<&'a str>,
    /// The free buffers of the inline parses of the document.
    pub(crate) buffers: &'a Buffers,
    /// Collects the kind and the range of each inline element, for the
    /// source spans of `Context::track_source_spans`.
    pub(crate) spans: Option<&'a crate::spans::InlineSink>,
}

/// Free buffers, shared by the inline parses of one document, so that the
/// parse of each paragraph does not grow a new node vector.
#[derive(Default)]
pub(crate) struct Buffers {
    /// The empty node vector of the last parse.
    nodes: Cell<Vec<Node>>,
    /// The empty bracket stack of the last parse.
    brackets: Cell<Vec<Bracket>>,
    /// Reusable word-span buffer for the single-pass plain-text fast path.
    plain_spans: Cell<Vec<(u32, u32)>>,
}

impl Buffers {
    /// Returns an empty node vector.
    fn take_nodes(&self) -> Vec<Node> {
        let mut nodes = self.nodes.take();
        nodes.clear();
        nodes
    }

    /// Keeps the memory of a node vector for the next parse.
    fn keep_nodes(&self, mut nodes: Vec<Node>) {
        nodes.clear();
        let kept = self.nodes.take();
        self.nodes.set(if kept.capacity() >= nodes.capacity() {
            kept
        } else {
            nodes
        });
    }

    fn take_brackets(&self) -> Vec<Bracket> {
        let mut brackets = self.brackets.take();
        brackets.clear();
        brackets
    }

    fn keep_brackets(&self, mut brackets: Vec<Bracket>) {
        brackets.clear();
        let kept = self.brackets.take();
        self.brackets
            .set(if kept.capacity() >= brackets.capacity() {
                kept
            } else {
                brackets
            });
    }

    fn take_plain_spans(&self) -> Vec<(u32, u32)> {
        let mut spans = self.plain_spans.take();
        spans.clear();
        spans
    }

    fn keep_plain_spans(&self, mut spans: Vec<(u32, u32)>) {
        spans.clear();
        let kept = self.plain_spans.take();
        self.plain_spans
            .set(if kept.capacity() >= spans.capacity() {
                kept
            } else {
                spans
            });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctor {
    Emph,
    Strong,
    Strikeout,
    Subscript,
    Superscript,
    SingleQuoted,
    DoubleQuoted,
}

#[derive(Debug, Clone, Copy)]
struct DelimSpec {
    intraword: bool,
    ignore_punct: bool,
    single: Option<Ctor>,
    double: Option<Ctor>,
    unmatched: char,
}

fn delim_spec(config: &Config, ch: u8) -> Option<DelimSpec> {
    match ch {
        b'*' => Some(DelimSpec {
            intraword: true,
            ignore_punct: false,
            single: Some(Ctor::Emph),
            double: Some(Ctor::Strong),
            unmatched: '*',
        }),
        b'_' => Some(DelimSpec {
            intraword: false,
            ignore_punct: false,
            single: Some(Ctor::Emph),
            double: Some(Ctor::Strong),
            unmatched: '_',
        }),
        b'~' if config.strikeout || config.subscript => Some(DelimSpec {
            intraword: true,
            ignore_punct: true,
            single: config.subscript.then_some(Ctor::Subscript),
            double: config.strikeout.then_some(Ctor::Strikeout),
            unmatched: '~',
        }),
        b'^' if config.superscript => Some(DelimSpec {
            intraword: true,
            ignore_punct: true,
            single: Some(Ctor::Superscript),
            double: None,
            unmatched: '^',
        }),
        b'\'' if config.smart => Some(DelimSpec {
            intraword: false,
            ignore_punct: false,
            single: Some(Ctor::SingleQuoted),
            double: None,
            unmatched: '\u{2019}',
        }),
        b'"' if config.smart => Some(DelimSpec {
            intraword: false,
            ignore_punct: false,
            single: Some(Ctor::DoubleQuoted),
            double: None,
            unmatched: '\u{201C}',
        }),
        _ => None,
    }
}

#[derive(Debug)]
enum Kind {
    /// Borrowed byte slice `start..end` into `Parser::text`. Zero allocation, zero drop glue.
    Slice(usize, usize),
    /// Owned text (computed or non-adjacent runs).
    OwnedText(Text),
    /// An opening bracket. It never joins with the text after it.
    Bracket(&'static str),
    /// Text of one token, which attributes take as a whole. It never joins with other text.
    Token(Text),
    Inline(Inline, usize),
    /// Several inlines, from a delimiter pair without a constructor.
    Many(Vec<Inline>, usize),
    /// Attributes for the node before this one.
    Attrs(Box<crate::attrs::Pairs>),
    Delim(Run),
    Removed,
}

#[derive(Debug)]
struct Node {
    kind: Kind,
    prev: Option<usize>,
    next: Option<usize>,
    /// The place of the node in the source order. An element has the place of its opener,
    /// as `chunkPos` in `Commonmark/Inlines.hs`.
    pos: usize,
    source: std::ops::Range<usize>,
}

/// A run of one delimiter character (`Delim` in `Commonmark/Inlines.hs`).
#[derive(Debug, Clone, Copy)]
struct Run {
    ch: u8,
    /// The characters that no element has used yet.
    count: usize,
    /// The length of the run in the source (`delimLength`).
    orig: usize,
    can_open: bool,
    can_close: bool,
    spec: DelimSpec,
}

#[derive(Debug, Clone)]
struct Bracket {
    node: usize,
    image: bool,
    bracket_after: bool,
    /// Byte position after the opening bracket.
    start: usize,
}

struct Parser<'a, 'e> {
    positions: Option<InlinePos<'a>>,
    token_start: usize,
    s: &'a [u8],
    text: &'a str,
    pos: usize,
    env: &'e Env<'e>,
    nodes: Vec<Node>,
    head: Option<usize>,
    tail: Option<usize>,
    brackets: Vec<Bracket>,
    memo: HtmlMemo,
    /// The run tables for bare autolinks, made at the first use.
    runs: Option<Runs>,
    /// The last search for `]`: where it started and what it found.
    close_memo: Option<(usize, Option<usize>)>,
    /// The brackets below this index are no link openers any more, because a link was made.
    link_floor: usize,
    /// For a position after a domain part: the end of the domain and the number of parts after it.
    domain_chain: Option<FastHashMap<usize, (usize, usize)>>,
    /// The nesting limit stopped an element. Later brackets and delimiters stay text.
    exhausted: bool,
    /// The position after the last bracket pair or link suffix that `processBs` in
    /// `Commonmark/Inlines.hs` handles as a pair. A single quote there cannot open
    /// (`fixSingleQuote`). Link attributes are a separate chunk upstream, so they end no suffix.
    bracket_end: Option<usize>,
    /// The absolute bottom of `processBs`: the position of the first bracket opener, and
    /// after a pair that makes nothing and has no chunk between this position and its
    /// opener, the position after its closer. Openers before it never pair.
    bracket_bottom: Option<usize>,
    /// The backtick runs as (length, start), sorted, made at the first use.
    backtick_runs: Option<Vec<(usize, usize)>>,
    /// Whether any `Kind::Delim` node was appended.
    has_delims: bool,
    /// When `config.autolink` is on, whether `s` contains `@` (for email autolinks).
    has_at: bool,
    /// When `config.autolink` is on, whether `s` contains `.` (required by `valid_domain`).
    has_dot: bool,
}

#[inline]
fn trim_ascii_ws(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && matches!(bytes[start], b' ' | b'\t' | b'\n' | b'\r') {
        start += 1;
    }
    while end > start && matches!(bytes[end - 1], b' ' | b'\t' | b'\n' | b'\r') {
        end -= 1;
    }
    &text[start..end]
}

/// Parses inline content. Leading and trailing white space is removed first.
pub(crate) fn parse_inlines(
    text: &str,
    env: &Env<'_>,
    source: Option<InlineSource<'_>>,
) -> Vec<Inline> {
    let trimmed = trim_ascii_ws(text);
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut start_pos = 0usize;
    if source.is_none() && !env.config.hard_line_breaks && trimmed.len() <= (u32::MAX >> 1) as usize
    {
        match try_parse_plain_inlines(
            trimmed,
            &env.config.plain_fast,
            env.config.autolink,
            env.buffers,
        ) {
            Ok(fast) => return fast,
            Err(plain_prefix) => {
                if env.spans.is_none() && !env.config.autolink {
                    start_pos = plain_prefix;
                }
            }
        }
    }
    let positions = source.map(|source| {
        let leading = text.len() - text.trim_start_matches([' ', '\t', '\n', '\r']).len();
        InlinePos::new(text, source, leading)
    });
    let (has_at, has_dot) = if env.config.autolink {
        let mut at = false;
        let mut dot = false;
        for &b in trimmed.as_bytes() {
            if b == b'@' {
                at = true;
            } else if b == b'.' {
                dot = true;
            }
        }
        (at, dot)
    } else {
        (false, false)
    };
    let mut parser = Parser {
        positions,
        token_start: 0,
        s: trimmed.as_bytes(),
        text: trimmed,
        pos: start_pos,
        env,
        nodes: env.buffers.take_nodes(),
        head: None,
        tail: None,
        brackets: env.buffers.take_brackets(),
        memo: HtmlMemo::default(),
        runs: None,
        close_memo: None,
        link_floor: 0,
        domain_chain: None,
        exhausted: false,
        bracket_end: None,
        bracket_bottom: None,
        backtick_runs: None,
        has_delims: false,
        has_at,
        has_dot,
    };
    if start_pos > 0 {
        parser.append(Kind::Slice(0, start_pos));
    }
    parser.run();
    if parser.has_delims {
        parser.process_emphasis(None);
    }
    let head = parser.head;
    let (out, _) = parser.emit_seq(head, None, false);
    env.buffers.keep_nodes(parser.nodes);
    env.buffers.keep_brackets(parser.brackets);
    out
}

/// Single-pass plain-text inline fast path: validates that `trimmed` contains
/// no inline markup and collects word spans in one pass, then emits exact-sized
/// `Vec<Inline>`. On bail, returns `Err(plain_prefix)` where `0..plain_prefix`
/// is guaranteed to contain only plain words and single-space/soft-break separators.
fn try_parse_plain_inlines(
    trimmed: &str,
    tbl: &[u8; 256],
    autolink: bool,
    buffers: &Buffers,
) -> Result<Vec<Inline>, usize> {
    let bytes = trimmed.as_bytes();
    let len = bytes.len();
    let mut spans: Option<Vec<(u32, u32)>> = None;
    let mut i = 0usize;
    let mut plain_prefix = 0usize;
    while i < len {
        let word_start = i;
        loop {
            while i < len && tbl[usize::from(bytes[i])] == 0 {
                i += 1;
            }
            if i >= len {
                break;
            }
            let cls = tbl[usize::from(bytes[i])];
            match cls {
                1 | 2 | 5 => break,
                3 => {
                    if (autolink && i + 1 < len && bytes[i + 1] > b' ')
                        || (i + 2 < len && bytes[i + 1] == b'.' && bytes[i + 2] == b'.')
                    {
                        if let Some(s) = spans {
                            buffers.keep_plain_spans(s);
                        }
                        return Err(plain_prefix);
                    }
                    i += 1;
                }
                4 => {
                    if i + 1 < len && bytes[i + 1] == b'-' {
                        if let Some(s) = spans {
                            buffers.keep_plain_spans(s);
                        }
                        return Err(plain_prefix);
                    }
                    i += 1;
                }
                _ => {
                    if let Some(s) = spans {
                        buffers.keep_plain_spans(s);
                    }
                    return Err(plain_prefix);
                }
            }
        }
        let word_end = i;
        if i >= len {
            let Some(mut s) = spans else {
                return Ok(vec![Inline::Str(Text::new(trimmed))]);
            };
            s.push((word_start as u32, (word_end as u32) << 1));
            let word_count = s.len();
            let mut out = Vec::with_capacity(word_count * 2 - 1);
            for (idx, &(ws, we_nl)) in s.iter().enumerate() {
                let start = ws as usize;
                let end = (we_nl >> 1) as usize;
                out.push(Inline::Str(Text::new(&trimmed[start..end])));
                if idx + 1 < word_count {
                    out.push(if (we_nl & 1) != 0 {
                        Inline::SoftBreak
                    } else {
                        Inline::Space
                    });
                }
            }
            buffers.keep_plain_spans(s);
            return Ok(out);
        }
        // Whitespace run after word. Fast-path single space or single newline.
        let b = bytes[i];
        let has_nl = if b == b' ' && i + 1 < len && bytes[i + 1] > b' ' {
            i += 1;
            false
        } else if b == b'\n' && i + 1 < len && bytes[i + 1] > b' ' {
            i += 1;
            true
        } else {
            let mut nl = false;
            let mut spaces = 0usize;
            while i < len {
                match bytes[i] {
                    b' ' => {
                        spaces += 1;
                        i += 1;
                    }
                    b'\t' => {
                        spaces = 0;
                        i += 1;
                    }
                    b'\n' => {
                        if spaces >= 2 {
                            if let Some(s) = spans {
                                buffers.keep_plain_spans(s);
                            }
                            return Err(plain_prefix);
                        }
                        nl = true;
                        spaces = 0;
                        i += 1;
                    }
                    b'\r' => {
                        if let Some(s) = spans {
                            buffers.keep_plain_spans(s);
                        }
                        return Err(plain_prefix);
                    }
                    _ => break,
                }
            }
            nl
        };
        if !has_nl {
            plain_prefix = i;
        }
        let s = spans.get_or_insert_with(|| buffers.take_plain_spans());
        s.push((
            word_start as u32,
            ((word_end as u32) << 1) | u32::from(has_nl),
        ));
    }
    if let Some(s) = spans {
        buffers.keep_plain_spans(s);
    }
    Ok(Vec::new())
}

use weavon_commonmark_cold::cold_helpers::add_inline_attrs;

impl<'a, 'e> Parser<'a, 'e> {
    fn config(&self) -> &Config {
        self.env.config
    }

    fn peek(&self) -> u8 {
        self.byte(self.pos)
    }

    fn byte(&self, pos: usize) -> u8 {
        self.s.get(pos).copied().unwrap_or(0)
    }

    fn slice(&self, from: usize, to: usize) -> &'a str {
        self.text.get(from..to).unwrap_or("")
    }

    fn char_before(&self, pos: usize) -> Option<char> {
        self.text.get(..pos).and_then(|t| t.chars().next_back())
    }

    fn char_at(&self, pos: usize) -> Option<char> {
        self.text.get(pos..).and_then(|t| t.chars().next())
    }

    fn append(&mut self, kind: Kind) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            kind,
            prev: self.tail,
            next: None,
            pos: index,
            source: self.token_start..self.pos,
        });
        if let Some(tail) = self.tail
            && let Some(node) = self.nodes.get_mut(tail)
        {
            node.next = Some(index);
        }
        if self.head.is_none() {
            self.head = Some(index);
        }
        self.tail = Some(index);
        index
    }

    fn append_slice(&mut self, start: usize, end: usize) {
        if self.positions.is_none()
            && let Some(tail) = self.tail
            && let Some(node) = self.nodes.get_mut(tail)
        {
            match &mut node.kind {
                Kind::Slice(_, prev_end) if *prev_end == start => {
                    *prev_end = end;
                    return;
                }
                Kind::Slice(prev_start, prev_end) => {
                    let mut owned = Text::with_capacity((*prev_end - *prev_start) + (end - start));
                    owned.push_str(self.text.get(*prev_start..*prev_end).unwrap_or(""));
                    owned.push_str(self.text.get(start..end).unwrap_or(""));
                    node.kind = Kind::OwnedText(owned);
                    return;
                }
                Kind::OwnedText(existing) => {
                    existing.push_str(self.text.get(start..end).unwrap_or(""));
                    return;
                }
                _ => {}
            }
        }
        self.append(Kind::Slice(start, end));
    }

    fn append_text(&mut self, text: &str) {
        if self.positions.is_none()
            && let Some(tail) = self.tail
            && let Some(node) = self.nodes.get_mut(tail)
        {
            match &mut node.kind {
                Kind::Slice(prev_start, prev_end) => {
                    let mut owned = Text::with_capacity((*prev_end - *prev_start) + text.len());
                    owned.push_str(self.text.get(*prev_start..*prev_end).unwrap_or(""));
                    owned.push_str(text);
                    node.kind = Kind::OwnedText(owned);
                    return;
                }
                Kind::OwnedText(existing) => {
                    existing.push_str(text);
                    return;
                }
                _ => {}
            }
        }
        self.append(Kind::OwnedText(Text::new(text)));
    }

    /// Appends computed text, as `append_text` does.
    fn append_owned_text(&mut self, text: String) {
        self.append_text(&text);
    }

    fn append_inline(&mut self, inline: Inline) {
        self.append(Kind::Inline(inline, 1));
    }

    fn unlink(&mut self, index: usize) {
        let (prev, next) = match self.nodes.get(index) {
            Some(node) => (node.prev, node.next),
            None => return,
        };
        match prev {
            Some(p) => {
                if let Some(node) = self.nodes.get_mut(p) {
                    node.next = next;
                }
            }
            None => self.head = next,
        }
        match next {
            Some(n) => {
                if let Some(node) = self.nodes.get_mut(n) {
                    node.prev = prev;
                }
            }
            None => self.tail = prev,
        }
        if let Some(node) = self.nodes.get_mut(index) {
            node.kind = Kind::Removed;
            node.prev = None;
            node.next = None;
        }
    }

    fn insert_after(&mut self, after: usize, kind: Kind) -> usize {
        let index = self.nodes.len();
        let (next, pos) = self
            .nodes
            .get(after)
            .map_or((None, index), |n| (n.next, n.pos));
        self.nodes.push(Node {
            kind,
            prev: Some(after),
            next,
            pos,
            source: 0..0,
        });
        if let Some(node) = self.nodes.get_mut(after) {
            node.next = Some(index);
        }
        match next {
            Some(n) => {
                if let Some(node) = self.nodes.get_mut(n) {
                    node.prev = Some(index);
                }
            }
            None => self.tail = Some(index),
        }
        index
    }

    /// Takes the nodes strictly after `from` and before `until` out of the list.
    fn take_between(&mut self, from: usize, until: Option<usize>) -> (Vec<Inline>, usize) {
        let first = self.nodes.get(from).and_then(|n| n.next);
        self.emit_seq(first, until, true)
    }

    /// Emits the nodes from `first` up to `until`, and applies attribute nodes
    /// to the node before them. Returns the inlines and their nesting depth.
    fn emit_seq(
        &mut self,
        first: Option<usize>,
        until: Option<usize>,
        unlink: bool,
    ) -> (Vec<Inline>, usize) {
        let mut out = Inlines(Vec::with_capacity(self.count_up_to(first, until)));
        let check_attrs = self.env.config.attributes;
        let mut depth = 0;
        let mut cursor = first;
        while let Some(index) = cursor {
            crate::steps::add(1);
            if Some(index) == until {
                break;
            }
            cursor = self.nodes.get(index).and_then(|n| n.next);
            depth = depth.max(self.node_depth(index));
            if check_attrs
                && cursor != until
                && let Some(Node {
                    kind: Kind::Attrs(pairs),
                    ..
                }) = cursor.and_then(|c| self.nodes.get(c))
            {
                let pairs = (**pairs).clone();
                let bang = matches!(
                    self.nodes.get(index).map(|n| &n.kind),
                    Some(Kind::Bracket("!["))
                );
                if bang && self.positions.is_some() {
                    let node = &mut self.nodes[index];
                    node.kind = Kind::Removed;
                    let start = node.source.start;
                    let positions = self.positions.as_ref();
                    for (offset, symbol) in [(start, "!"), (start + 1, "[")] {
                        let pairs_pos = vec![(
                            "data-pos".into(),
                            positions.map_or_else(String::new, |p| p.render(offset..offset + 1)),
                        )];
                        let inline = add_inline_attrs(&pairs_pos, Inline::Str(symbol.into()));
                        out.push(if offset == start {
                            inline
                        } else {
                            add_inline_attrs(&pairs, inline)
                        });
                    }
                } else if bang {
                    if let Some(node) = self.nodes.get_mut(index) {
                        node.kind = Kind::Removed;
                    }
                    out.text("!");
                    out.push(add_inline_attrs(&pairs, Inline::Str("[".into())));
                } else {
                    let mut one = Inlines::new();
                    self.emit(index, &mut one);
                    for inline in one.into_vec() {
                        out.push(add_inline_attrs(&pairs, inline));
                    }
                }
            } else {
                self.emit(index, &mut out);
            }
            if unlink {
                self.unlink(index);
            }
        }
        (out.into_vec(), depth)
    }

    /// Returns an O(nodes) capacity estimate for the inlines that `emit_seq`
    /// makes from `first` up to `until` without rescanning every text byte.
    fn count_up_to(&self, first: Option<usize>, until: Option<usize>) -> usize {
        let mut count = 0;
        let mut cursor = first;
        while let Some(index) = cursor {
            if Some(index) == until {
                break;
            }
            let Some(node) = self.nodes.get(index) else {
                break;
            };
            count += match &node.kind {
                Kind::Slice(s, e) => (e - s) / 3 + 2,
                Kind::OwnedText(text) | Kind::Token(text) => text.len() / 3 + 2,
                // An image opener that stays text can be two inlines.
                Kind::Bracket(_) => 2,
                Kind::Many(inlines, _) => inlines.len(),
                Kind::Inline(..) | Kind::Delim(_) => 1,
                Kind::Attrs(_) | Kind::Removed => 0,
            };
            cursor = node.next;
        }
        count
    }

    /// Splits the last token of a text node into its own node, so that attributes apply to it only.
    fn split_last_token(&mut self) {
        if self.positions.is_some() {
            return;
        }
        let Some(tail) = self.tail else { return };
        let split_kind = match self.nodes.get_mut(tail).map(|n| &mut n.kind) {
            Some(Kind::Slice(s, e)) => {
                let text = self.text.get(*s..*e).unwrap_or("");
                let Some(last) = text.chars().next_back() else {
                    return;
                };
                let split = if last == ' ' {
                    text.trim_end_matches(' ').len()
                } else if is_word_char(last) {
                    text.trim_end_matches(is_word_char).len()
                } else {
                    text.len() - last.len_utf8()
                };
                if split == 0 {
                    return;
                }
                let mid = *s + split;
                let end = *e;
                *e = mid;
                Kind::Slice(mid, end)
            }
            Some(Kind::OwnedText(owned)) => {
                let Some(last) = owned.chars().next_back() else {
                    return;
                };
                let split = if last == ' ' {
                    owned.trim_end_matches(' ').len()
                } else if is_word_char(last) {
                    owned.trim_end_matches(is_word_char).len()
                } else {
                    owned.len() - last.len_utf8()
                };
                if split == 0 {
                    return;
                }
                let suffix = Text::new(owned.get(split..).unwrap_or(""));
                owned.truncate(split);
                Kind::OwnedText(suffix)
            }
            _ => return,
        };
        self.append(split_kind);
    }

    fn emit(&mut self, index: usize, out: &mut Inlines) {
        let Some(node) = self.nodes.get_mut(index) else {
            return;
        };
        let mut kind = std::mem::replace(&mut node.kind, Kind::Removed);
        if let (Some(sink), Kind::Inline(inline, _)) = (self.env.spans, &kind)
            && !matches!(inline, Inline::Str(_) | Inline::Space | Inline::SoftBreak)
        {
            sink.borrow_mut().push((
                weavon_core::NodeKind::of_inline(inline),
                node.source.clone(),
            ));
        }
        let all_text = self.text;
        if let Some(positions) = &self.positions {
            let mut range = node.source.clone();
            if matches!(kind, Kind::Inline(Inline::LineBreak | Inline::SoftBreak, _))
                && self.text.as_bytes().get(range.end.saturating_sub(1)) == Some(&b'\n')
            {
                range.end -= 1;
            }
            let position = ("data-pos".to_owned(), positions.render(range));
            match &mut kind {
                Kind::Bracket("![") => {
                    let start = node.source.start;
                    for (offset, symbol) in [(start, "!"), (start + 1, "[")] {
                        let pairs = vec![("data-pos".into(), positions.render(offset..offset + 1))];
                        out.push(add_inline_attrs(&pairs, Inline::Str(symbol.into())));
                    }
                }
                Kind::Inline(Inline::Link(b) | Inline::Image(b), _) => {
                    b.0.attributes
                        .push(("data-pos".into(), weavon_ast::Text::new(&position.1)));
                    Self::emit_kind(all_text, kind, out);
                }
                _ => {
                    let mut inlines = Inlines::new();
                    Self::emit_kind(all_text, kind, &mut inlines);
                    let pairs = vec![position];
                    for inline in inlines.0 {
                        out.push(add_inline_attrs(&pairs, inline));
                    }
                }
            }
        } else {
            Self::emit_kind(all_text, kind, out);
        }
    }

    fn emit_kind(all_text: &str, kind: Kind, out: &mut Inlines) {
        match kind {
            Kind::Slice(s, e) => out.text(all_text.get(s..e).unwrap_or("")),
            Kind::OwnedText(text) => out.text(&text),
            Kind::Bracket(text) => out.text(text),
            Kind::Token(text) => out.text(&text),
            Kind::Inline(inline, _) => out.push(inline),
            Kind::Many(inlines, _) => out.extend(inlines),
            Kind::Attrs(_) => {}
            // The delimiter characters are not white space, so the run is one word.
            Kind::Delim(run) if run.count > 0 => {
                out.push(Inline::Str(
                    std::iter::repeat_n(run.spec.unmatched, run.count).collect(),
                ));
            }
            Kind::Delim(_) => {}
            Kind::Removed => {}
        }
    }

    fn run_at(&self, index: usize) -> Option<Run> {
        match self.nodes.get(index) {
            Some(Node {
                kind: Kind::Delim(run),
                ..
            }) => Some(*run),
            _ => None,
        }
    }

    fn use_delims(&mut self, index: usize, used: usize) {
        if let Some(Node {
            kind: Kind::Delim(run),
            ..
        }) = self.nodes.get_mut(index)
        {
            run.count -= used;
        }
    }

    fn next_node(&self, index: usize) -> Option<usize> {
        self.nodes.get(index).and_then(|n| n.next)
    }

    /// Matches the delimiter runs of the nodes after `after` (of all nodes for `None`).
    ///
    /// This is a port of `processEmphasis` and `processEm` of `Commonmark/Inlines.hs`
    /// (`commonmark` 0.3.1). The search for an opener goes left over each node, not only
    /// over the runs, because the place of an element can stop the search.
    fn process_emphasis(&mut self, after: Option<usize>) {
        let mut right = match after {
            Some(a) => self.next_node(a),
            None => self.head,
        };
        while let Some(r) = right {
            crate::steps::add(1);
            if self.run_at(r).is_some_and(|run| run.can_open) {
                break;
            }
            right = self.next_node(r);
        }
        // For each kind of closer, the place of the last closer that found no opener
        // (`stackBottoms`). 6 delimiter chars x 2 `can_open` x 3 `count % 3` = 36 fixed slots.
        let mut bottoms = [usize::MAX; 36];
        while let Some(r) = right {
            crate::steps::add(1);
            let Some(close) = self.run_at(r).filter(|run| run.can_close) else {
                right = self.next_node(r);
                continue;
            };
            let slot = delim_bottom_slot(close.ch, close.can_open, close.count % 3);
            let bottom = bottoms[slot];
            let mut found = None;
            let mut left = self.nodes.get(r).and_then(|n| n.prev);
            while let Some(l) = left {
                crate::steps::add(1);
                if Some(l) == after {
                    break;
                }
                let Some(node) = self.nodes.get(l) else { break };
                if let Kind::Delim(open) = &node.kind
                    && delims_match(open, &close)
                {
                    found = Some((l, *open));
                    break;
                }
                if bottom != usize::MAX && node.pos <= bottom {
                    break;
                }
                left = node.prev;
            }
            let matched = found.filter(|&(l, _)| {
                let mut depth = 0;
                if !self.exhausted {
                    let mut cursor = self.next_node(l);
                    while let Some(index) = cursor {
                        crate::steps::add(1);
                        if index == r {
                            break;
                        }
                        depth = depth.max(self.node_depth(index));
                        cursor = self.next_node(index);
                    }
                }
                self.exhausted = self.exhausted || depth + 1 >= self.env.depth_budget;
                !self.exhausted
            });
            let Some((l, open)) = matched else {
                if let Some(node) = self.nodes.get(r) {
                    bottoms[slot] = node.pos;
                }
                right = self.next_node(r);
                continue;
            };
            let (ctor, used) = match (close.spec.single, close.spec.double) {
                (_, Some(double)) if open.count.min(close.count) >= 2 => (Some(double), 2),
                (Some(single), _) => (Some(single), 1),
                _ => (None, 1),
            };
            self.use_delims(l, used);
            self.use_delims(r, used);
            let (children, depth) = self.take_between(l, Some(r));
            let kind = match make(ctor, children) {
                Ok(inline) => Kind::Inline(inline, depth + 1),
                Err(children) => {
                    let mut out = Inlines::new();
                    let mark = (close.ch as char).to_string();
                    out.text(&mark);
                    out.extend(children);
                    out.text(&mark);
                    Kind::Many(out.into_vec(), depth)
                }
            };
            let start = self.nodes[l].source.start;
            let end = self.nodes[r].source.start;
            let index = self.insert_after(l, kind);
            if self.positions.is_some() || self.env.spans.is_some() {
                let start = start + open.count - used;
                self.nodes[index].source = start..end + used;
                self.nodes[l].source.end = start;
                self.nodes[r].source.end = end + close.count - used;
            }
            if open.count == used {
                self.unlink(l);
            }
            if close.count == used {
                right = self.next_node(r);
                self.unlink(r);
            }
        }
    }
}

#[inline]
fn delim_bottom_slot(ch: u8, can_open: bool, rem: usize) -> usize {
    let ch_idx = match ch {
        b'*' => 0,
        b'_' => 1,
        b'~' => 2,
        b'^' => 3,
        b'\'' => 4,
        _ => 5,
    };
    ch_idx * 6 + usize::from(can_open) * 3 + rem
}

/// The rule of `delimsMatch` in `Commonmark/Inlines.hs`. It uses the lengths of the runs
/// in the source, not the lengths that are left.
fn delims_match(open: &Run, close: &Run) -> bool {
    let both = (open.can_open && open.can_close) || (close.can_open && close.can_close);
    open.can_open
        && close.can_close
        && open.ch == close.ch
        && (open.spec.single.is_some() || open.count.min(close.count) >= 2)
        && (!both || close.orig.is_multiple_of(3) || !(open.orig + close.orig).is_multiple_of(3))
}

/// Makes the inline for a delimiter pair, or gives the children back when the pair has no constructor.
fn make(ctor: Option<Ctor>, children: Vec<Inline>) -> Result<Inline, Vec<Inline>> {
    Ok(match ctor {
        Some(Ctor::Emph) => Inline::Emph(children),
        Some(Ctor::Strong) => Inline::Strong(children),
        Some(Ctor::Strikeout) => Inline::Strikeout(children),
        Some(Ctor::Subscript) => Inline::Subscript(children),
        Some(Ctor::Superscript) => Inline::Superscript(children),
        Some(Ctor::SingleQuoted) => Inline::Quoted(QuoteType::SingleQuote, children),
        Some(Ctor::DoubleQuoted) => Inline::Quoted(QuoteType::DoubleQuote, children),
        None => return Err(children),
    })
}
