//! Source positions of AST nodes, kept outside the tree.
//!
//! The AST types have no position fields, so their size, their `PartialEq`
//! and their Pandoc JSON form stay the same. A reader that records positions
//! puts them in a [`SourceMap`]: a side table from the [`NodePath`] of a node
//! to the [`SourceSpan`] of its source text.
//!
//! # Offsets
//!
//! A [`SourceSpan`] holds byte offsets into the text that the reader parsed.
//! For one input file, that text is the file text. For several input files,
//! it is the joined text of `Sources::concat` in `weavon-core`.
//!
//! # Node paths
//!
//! A [`NodePath`] is a list of child indices from the document root. The
//! children of each node are:
//!
//! | Node                                   | Children                          |
//! |----------------------------------------|-----------------------------------|
//! | the document                           | the top-level blocks              |
//! | `Plain`, `Para`, `Header`              | the inlines                       |
//! | `LineBlock`                            | one [`NodeRef::Line`] per line    |
//! | `BlockQuote`, `Div`                    | the blocks                        |
//! | `BulletList`, `OrderedList`            | one [`NodeRef::Item`] per item    |
//! | `DefinitionList`                       | one [`NodeRef::DefItem`] per item |
//! | [`NodeRef::DefItem`]                   | the [`NodeRef::Term`], then one [`NodeRef::Item`] per definition |
//! | `Table`                                | the [`NodeRef::Caption`], then one [`NodeRef::Cell`] per cell (head, bodies, foot) |
//! | `Figure`                               | the [`NodeRef::Caption`], then the blocks |
//! | inline containers, `Link`, `Image`     | the inlines                       |
//! | `Note`                                 | the blocks                        |
//! | `Item`, `Cell`, `Caption`              | the blocks                        |
//! | `Term`, `Line`                         | the inlines                       |
//!
//! For example, in `- one\n- *two*`, the path `[0, 1, 0, 0]` is the
//! emphasis: block 0 (the list), item 1, block 0 (the plain text), inline 0.
//!
//! # Recording
//!
//! A reader does not know the final path of a node while it parses, because
//! later steps can drop, merge or wrap nodes. A [`SpanRecorder`] collects
//! `(kind, span)` records in parse order. [`SpanRecorder::finish`] nests the
//! records by span containment and matches them to the finished tree by node
//! kind, so a reader only says "I made a node of this kind from this text".

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

use crate::{Block, Caption, Cell, Inline, Pandoc};

/// A range of bytes in the reader input. `end` is exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct SourceSpan {
    /// The offset of the first byte.
    pub start: u32,
    /// The offset after the last byte.
    pub end: u32,
}

impl SourceSpan {
    /// Makes a span. An `end` before `start` becomes `start`.
    pub fn new(start: u32, end: u32) -> Self {
        SourceSpan {
            start,
            end: end.max(start),
        }
    }

    /// Makes a span from `usize` offsets. `None` means an offset after
    /// `u32::MAX`.
    pub fn from_range(range: Range<usize>) -> Option<Self> {
        Some(SourceSpan::new(
            u32::try_from(range.start).ok()?,
            u32::try_from(range.end).ok()?,
        ))
    }

    /// Returns the number of bytes.
    pub fn len(self) -> u32 {
        self.end - self.start
    }

    /// Returns `true` for a span with no bytes.
    pub fn is_empty(self) -> bool {
        self.end == self.start
    }

    /// Returns the span as a `usize` range.
    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// Returns `true` when `offset` is in the span. The end offset counts,
    /// so that a cursor after the last character is in the span.
    pub fn contains(self, offset: u32) -> bool {
        self.start <= offset && offset <= self.end
    }

    /// Returns `true` when `other` is in this span.
    pub fn contains_span(self, other: SourceSpan) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    /// Returns the smallest span that holds both spans.
    pub fn cover(self, other: SourceSpan) -> SourceSpan {
        SourceSpan::new(self.start.min(other.start), self.end.max(other.end))
    }

    /// Returns the text of the span. `None` means a span outside the text
    /// or an offset inside a character.
    pub fn slice(self, text: &str) -> Option<&str> {
        text.get(self.range())
    }

    /// Returns `true` when both offsets are inside the text and on the
    /// boundary of a UTF-8 character.
    pub fn is_valid_in(self, text: &str) -> bool {
        self.slice(text).is_some()
    }

    /// Adds `delta` to both offsets.
    pub fn shift(self, delta: u32) -> SourceSpan {
        SourceSpan::new(
            self.start.saturating_add(delta),
            self.end.saturating_add(delta),
        )
    }
}

impl fmt::Display for SourceSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// A position in a text. Both numbers start at 1. The column counts Unicode
/// scalar values (characters), not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LineCol {
    /// The line number.
    pub line: u32,
    /// The column number.
    pub col: u32,
}

/// A position for the Language Server Protocol: both numbers start at 0,
/// and the column counts UTF-16 code units or UTF-8 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LspPosition {
    /// The line number, from 0.
    pub line: u32,
    /// The column, from 0.
    pub character: u32,
}

/// The unit of an [`LspPosition`] column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnUnit {
    /// UTF-8 bytes.
    Utf8,
    /// UTF-16 code units (the LSP default).
    Utf16,
}

/// The start offset of each line of a text, for fast position lookups.
///
/// A line ends after `\n`. A `\r` before the `\n` stays in the line, and
/// [`LineIndex::line_range`] does not include it. A lookup finds the line
/// with a binary search in `O(log lines)` time, then counts the characters
/// of that line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// The byte offset of the start of each line. The first entry is 0.
    starts: Vec<u32>,
    /// The length of the text in bytes.
    len: u32,
}

impl Default for LineIndex {
    fn default() -> Self {
        Self::new("")
    }
}

impl LineIndex {
    /// Indexes a text. A text longer than `u32::MAX` bytes is indexed up to
    /// that offset.
    pub fn new(text: &str) -> Self {
        let max_len = text.len().min(u32::MAX as usize);
        let len = max_len as u32;
        let bytes = &text.as_bytes()[..max_len];
        let mut starts = vec![0u32];

        const MASK7F: u64 = 0x7F7F_7F7F_7F7F_7F7F;
        const HI: u64 = 0x8080_8080_8080_8080;
        const NL: u64 = 0x0A0A_0A0A_0A0A_0A0A;

        #[inline(always)]
        fn nl_mask(bytes: &[u8], i: usize) -> u64 {
            let word = u64::from_ne_bytes([
                bytes[i],
                bytes[i + 1],
                bytes[i + 2],
                bytes[i + 3],
                bytes[i + 4],
                bytes[i + 5],
                bytes[i + 6],
                bytes[i + 7],
            ]);
            let x = word ^ NL;
            !(((x & MASK7F) + MASK7F) | x) & HI
        }

        #[inline]
        fn push_mask(starts: &mut Vec<u32>, mut mask: u64, base: usize, max_len: usize) {
            if starts.len() == 1 && max_len >= 512 {
                starts.reserve((max_len - base) / 40);
            }
            while mask != 0 {
                #[cfg(target_endian = "little")]
                let lane = (mask.trailing_zeros() as usize) >> 3;
                #[cfg(target_endian = "big")]
                let lane = (mask.leading_zeros() as usize) >> 3;
                if let Ok(next) = u32::try_from(base + lane + 1) {
                    starts.push(next);
                }
                #[cfg(target_endian = "little")]
                {
                    mask &= mask - 1;
                }
                #[cfg(target_endian = "big")]
                {
                    mask ^= 1u64 << (63 - (mask.leading_zeros() as usize));
                }
            }
        }

        let mut i = 0usize;
        while i + 16 <= max_len {
            let m0 = nl_mask(bytes, i);
            let m1 = nl_mask(bytes, i + 8);
            if (m0 | m1) != 0 {
                if m0 != 0 {
                    push_mask(&mut starts, m0, i, max_len);
                }
                if m1 != 0 {
                    push_mask(&mut starts, m1, i + 8, max_len);
                }
            }
            i += 16;
        }
        while i + 8 <= max_len {
            let m = nl_mask(bytes, i);
            if m != 0 {
                push_mask(&mut starts, m, i, max_len);
            }
            i += 8;
        }
        while i < max_len {
            if bytes[i] == b'\n'
                && let Ok(next) = u32::try_from(i + 1)
            {
                starts.push(next);
            }
            i += 1;
        }
        LineIndex { starts, len }
    }

    /// Returns the number of lines. An empty text has one line.
    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// Returns the length of the indexed text in bytes.
    pub fn text_len(&self) -> u32 {
        self.len
    }

    /// Returns the line, from 0, that holds a byte offset.
    fn line_of(&self, offset: u32) -> usize {
        self.starts
            .partition_point(|start| *start <= offset)
            .saturating_sub(1)
    }

    /// Returns the byte range of a line (from 0) without its line break.
    pub fn line_range(&self, text: &str, line: usize) -> Option<Range<usize>> {
        let start = *self.starts.get(line)? as usize;
        let end = match self.starts.get(line + 1) {
            Some(next) => *next as usize - 1,
            None => text.len(),
        };
        let end = if end > start && text.as_bytes().get(end - 1) == Some(&b'\r') {
            end - 1
        } else {
            end
        };
        (start <= end && end <= text.len()).then_some(start..end)
    }

    /// Returns the start offset of the character at or before `offset`.
    fn floor(text: &str, offset: usize) -> usize {
        let mut offset = offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }

    /// Returns the line and the column of a byte offset, both from 1. The
    /// offset after the last byte is valid. An offset inside a character
    /// counts as the start of that character. `None` means an offset after
    /// the end of the text.
    pub fn line_col(&self, text: &str, offset: u32) -> Option<LineCol> {
        if offset > self.len || offset as usize > text.len() {
            return None;
        }
        let line = self.line_of(offset);
        let start = *self.starts.get(line)? as usize;
        let end = Self::floor(text, offset as usize).max(start);
        let chars = text.get(start..end)?.chars().count();
        Some(LineCol {
            line: u32::try_from(line + 1).ok()?,
            col: u32::try_from(chars + 1).ok()?,
        })
    }

    /// Returns the LSP position of a byte offset. An offset after the end
    /// becomes the end of the text.
    pub fn lsp_position(&self, text: &str, offset: usize, unit: ColumnUnit) -> LspPosition {
        let offset = Self::floor(text, offset);
        let line = self.line_of(u32::try_from(offset).unwrap_or(u32::MAX));
        let start = self.starts.get(line).map_or(0, |start| *start as usize);
        let prefix = text.get(start.min(offset)..offset).unwrap_or("");
        let character = match unit {
            ColumnUnit::Utf8 => prefix.len(),
            ColumnUnit::Utf16 => prefix.encode_utf16().count(),
        };
        LspPosition {
            line: u32::try_from(line).unwrap_or(u32::MAX),
            character: u32::try_from(character).unwrap_or(u32::MAX),
        }
    }

    /// Returns the byte offset of an LSP position. A column after the end
    /// of the line becomes the end of the line, and a line after the last
    /// line becomes the end of the text. A column inside a character
    /// becomes the start of the next character.
    pub fn lsp_offset(&self, text: &str, position: LspPosition, unit: ColumnUnit) -> usize {
        let Some(range) = self.line_range(text, position.line as usize) else {
            return text.len();
        };
        let row = &text[range.clone()];
        let wanted = position.character as usize;
        let mut units = 0;
        for (index, c) in row.char_indices() {
            if units >= wanted {
                return range.start + index;
            }
            units += match unit {
                ColumnUnit::Utf8 => c.len_utf8(),
                ColumnUnit::Utf16 => c.len_utf16(),
            };
        }
        range.end
    }
}

/// The path of a node from the document root: one child index for each
/// level. The module documentation lists the children of each node.
///
/// The order of paths is document order: a node comes before its children,
/// and the children come in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct NodePath(Vec<u32>);

impl NodePath {
    /// Returns the path of the document root, with no index.
    pub fn root() -> Self {
        NodePath(Vec::new())
    }

    /// Makes a path from its indices.
    pub fn from_indices(indices: impl IntoIterator<Item = u32>) -> Self {
        NodePath(indices.into_iter().collect())
    }

    /// Returns the indices.
    pub fn indices(&self) -> &[u32] {
        &self.0
    }

    /// Returns the number of indices: 1 for a top-level block.
    pub fn depth(&self) -> usize {
        self.0.len()
    }

    /// Returns the path of a child.
    pub fn child(&self, index: u32) -> NodePath {
        let mut indices = Vec::with_capacity(self.0.len() + 1);
        indices.extend_from_slice(&self.0);
        indices.push(index);
        NodePath(indices)
    }

    /// Returns the path of the parent. The root has no parent.
    pub fn parent(&self) -> Option<NodePath> {
        let (_, rest) = self.0.split_last()?;
        Some(NodePath(rest.to_vec()))
    }

    /// Returns `true` when this path is `other` or an ancestor of `other`.
    pub fn is_prefix_of(&self, other: &NodePath) -> bool {
        other.0.starts_with(&self.0)
    }
}

impl fmt::Display for NodePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("/")?;
        for (index, step) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str("/")?;
            }
            write!(f, "{step}")?;
        }
        Ok(())
    }
}

/// The kind of a node: the variant of a block or an inline, or a part of a
/// block that is not a block itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(
    missing_docs,
    reason = "each variant has the name of the matching Pandoc block or inline"
)]
pub enum NodeKind {
    Plain,
    Para,
    LineBlock,
    CodeBlock,
    RawBlock,
    BlockQuote,
    OrderedList,
    BulletList,
    DefinitionList,
    Header,
    HorizontalRule,
    Table,
    Figure,
    Div,
    Str,
    Emph,
    Underline,
    Strong,
    Strikeout,
    Superscript,
    Subscript,
    SmallCaps,
    Quoted,
    Cite,
    Code,
    Space,
    SoftBreak,
    LineBreak,
    Math,
    RawInline,
    Link,
    Image,
    Note,
    Span,
    /// One item of a bullet or ordered list, or one definition.
    Item,
    /// One item of a definition list: the term and the definitions.
    DefItem,
    /// The term of a definition list item.
    Term,
    /// A table cell.
    Cell,
    /// The caption of a table or a figure.
    Caption,
    /// One line of a line block.
    Line,
}

impl NodeKind {
    /// Returns the kind of a block.
    pub fn of_block(block: &Block) -> NodeKind {
        match block {
            Block::Plain(_) => NodeKind::Plain,
            Block::Para(_) => NodeKind::Para,
            Block::LineBlock(_) => NodeKind::LineBlock,
            Block::CodeBlock(_) => NodeKind::CodeBlock,
            Block::RawBlock(_) => NodeKind::RawBlock,
            Block::BlockQuote(_) => NodeKind::BlockQuote,
            Block::OrderedList(_) => NodeKind::OrderedList,
            Block::BulletList(_) => NodeKind::BulletList,
            Block::DefinitionList(_) => NodeKind::DefinitionList,
            Block::Header(_) => NodeKind::Header,
            Block::HorizontalRule => NodeKind::HorizontalRule,
            Block::Table(_) => NodeKind::Table,
            Block::Figure(_) => NodeKind::Figure,
            Block::Div(_) => NodeKind::Div,
        }
    }

    /// Returns the kind of an inline.
    pub fn of_inline(inline: &Inline) -> NodeKind {
        match inline {
            Inline::Str(_) => NodeKind::Str,
            Inline::Emph(_) => NodeKind::Emph,
            Inline::Underline(_) => NodeKind::Underline,
            Inline::Strong(_) => NodeKind::Strong,
            Inline::Strikeout(_) => NodeKind::Strikeout,
            Inline::Superscript(_) => NodeKind::Superscript,
            Inline::Subscript(_) => NodeKind::Subscript,
            Inline::SmallCaps(_) => NodeKind::SmallCaps,
            Inline::Quoted(..) => NodeKind::Quoted,
            Inline::Cite(_) => NodeKind::Cite,
            Inline::Code(_) => NodeKind::Code,
            Inline::Space => NodeKind::Space,
            Inline::SoftBreak => NodeKind::SoftBreak,
            Inline::LineBreak => NodeKind::LineBreak,
            Inline::Math(..) => NodeKind::Math,
            Inline::RawInline(_) => NodeKind::RawInline,
            Inline::Link(_) => NodeKind::Link,
            Inline::Image(_) => NodeKind::Image,
            Inline::Note(_) => NodeKind::Note,
            Inline::Span(_) => NodeKind::Span,
        }
    }

    /// Returns `true` for a part of a block that is not a block or an
    /// inline: an item, a term, a cell, a caption or a line.
    pub fn is_part(self) -> bool {
        matches!(
            self,
            NodeKind::Item
                | NodeKind::DefItem
                | NodeKind::Term
                | NodeKind::Cell
                | NodeKind::Caption
                | NodeKind::Line
        )
    }

    /// Returns `true` for an inline kind.
    pub fn is_inline(self) -> bool {
        (NodeKind::Str..=NodeKind::Span).contains(&self)
    }

    /// Returns `true` when a record of kind `self` can describe a node of
    /// kind `node`. Later steps of a reader change some kinds: a tight list
    /// makes a `Para` a `Plain`, and an implicit figure makes a `Para` with
    /// one image a `Figure`.
    pub fn matches(self, node: NodeKind) -> bool {
        use NodeKind::{Figure, Para, Plain};
        self == node || matches!((self, node), (Para | Plain, Para | Plain | Figure))
    }
}

/// A reference to a node of a document, with the parts of blocks that are
/// not blocks themselves.
#[derive(Debug, Clone, Copy)]
pub enum NodeRef<'a> {
    /// A block.
    Block(&'a Block),
    /// An inline.
    Inline(&'a Inline),
    /// One item of a bullet or ordered list, or one definition of a
    /// definition list item.
    Item(&'a [Block]),
    /// One item of a definition list.
    DefItem(&'a (Vec<Inline>, Vec<Vec<Block>>)),
    /// The term of a definition list item.
    Term(&'a [Inline]),
    /// A table cell.
    Cell(&'a Cell),
    /// The caption of a table or a figure.
    Caption(&'a Caption),
    /// One line of a line block.
    Line(&'a [Inline]),
}

impl<'a> NodeRef<'a> {
    /// Returns the kind of the node.
    pub fn kind(self) -> NodeKind {
        match self {
            NodeRef::Block(block) => NodeKind::of_block(block),
            NodeRef::Inline(inline) => NodeKind::of_inline(inline),
            NodeRef::Item(_) => NodeKind::Item,
            NodeRef::DefItem(_) => NodeKind::DefItem,
            NodeRef::Term(_) => NodeKind::Term,
            NodeRef::Cell(_) => NodeKind::Cell,
            NodeRef::Caption(_) => NodeKind::Caption,
            NodeRef::Line(_) => NodeKind::Line,
        }
    }

    /// Returns the children of the node in path order.
    pub fn children(self) -> Vec<NodeRef<'a>> {
        fn blocks(list: &[Block]) -> Vec<NodeRef<'_>> {
            list.iter().map(NodeRef::Block).collect()
        }
        fn inlines(list: &[Inline]) -> Vec<NodeRef<'_>> {
            list.iter().map(NodeRef::Inline).collect()
        }
        match self {
            NodeRef::Block(block) => match block {
                Block::Plain(xs) | Block::Para(xs) => inlines(xs),
                Block::Header(b) => inlines(&b.2),
                Block::LineBlock(lines) => lines.iter().map(|l| NodeRef::Line(l)).collect(),
                Block::CodeBlock(_) | Block::RawBlock(_) | Block::HorizontalRule => Vec::new(),
                Block::BlockQuote(xs) => blocks(xs),
                Block::Div(b) => blocks(&b.1),
                Block::BulletList(items) => items.iter().map(|i| NodeRef::Item(i)).collect(),
                Block::OrderedList(b) => b.1.iter().map(|i| NodeRef::Item(i)).collect(),
                Block::DefinitionList(items) => items.iter().map(NodeRef::DefItem).collect(),
                Block::Table(table) => {
                    let mut out = vec![NodeRef::Caption(&table.caption)];
                    let rows = table
                        .head
                        .rows
                        .iter()
                        .chain(
                            table
                                .bodies
                                .iter()
                                .flat_map(|body| body.head.iter().chain(body.body.iter())),
                        )
                        .chain(table.foot.rows.iter());
                    out.extend(rows.flat_map(|row| row.cells.iter().map(NodeRef::Cell)));
                    out
                }
                Block::Figure(b) => {
                    let mut out = vec![NodeRef::Caption(&b.1)];
                    out.extend(b.2.iter().map(NodeRef::Block));
                    out
                }
            },
            NodeRef::Inline(inline) => match inline {
                Inline::Emph(xs)
                | Inline::Underline(xs)
                | Inline::Strong(xs)
                | Inline::Strikeout(xs)
                | Inline::Superscript(xs)
                | Inline::Subscript(xs)
                | Inline::SmallCaps(xs)
                | Inline::Quoted(_, xs) => inlines(xs),
                Inline::Cite(b) => inlines(&b.1),
                Inline::Link(b) | Inline::Image(b) => inlines(&b.1),
                Inline::Span(b) => inlines(&b.1),
                Inline::Note(xs) => blocks(xs),
                Inline::Str(_)
                | Inline::Code(_)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Math(..)
                | Inline::RawInline(_) => Vec::new(),
            },
            NodeRef::Item(xs) => blocks(xs),
            NodeRef::DefItem((term, defs)) => {
                let mut out = vec![NodeRef::Term(term)];
                out.extend(defs.iter().map(|d| NodeRef::Item(d)));
                out
            }
            NodeRef::Term(xs) | NodeRef::Line(xs) => inlines(xs),
            NodeRef::Cell(cell) => blocks(&cell.content),
            NodeRef::Caption(caption) => blocks(&caption.long),
        }
    }

    /// Returns the block, or `None` for another node.
    pub fn as_block(self) -> Option<&'a Block> {
        match self {
            NodeRef::Block(block) => Some(block),
            _ => None,
        }
    }

    /// Returns the inline, or `None` for another node.
    pub fn as_inline(self) -> Option<&'a Inline> {
        match self {
            NodeRef::Inline(inline) => Some(inline),
            _ => None,
        }
    }
}

/// Returns the node at a path in a list of top-level blocks. The root path
/// has no node.
pub fn resolve<'a>(blocks: &'a [Block], path: &NodePath) -> Option<NodeRef<'a>> {
    let (first, rest) = path.indices().split_first()?;
    let mut node = NodeRef::Block(blocks.get(*first as usize)?);
    for index in rest {
        node = *node.children().get(*index as usize)?;
    }
    Some(node)
}

/// Calls `visit` for each node of the blocks in document order, with its
/// path. `visit` returns `false` to skip the children of a node.
pub fn for_each_node<'a>(
    blocks: &'a [Block],
    visit: &mut dyn FnMut(&NodePath, NodeRef<'a>) -> bool,
) {
    let mut path = NodePath::root();
    let roots: Vec<NodeRef<'a>> = blocks.iter().map(NodeRef::Block).collect();
    visit_all(&roots, &mut path, visit);
}

fn visit_all<'a>(
    nodes: &[NodeRef<'a>],
    path: &mut NodePath,
    visit: &mut dyn FnMut(&NodePath, NodeRef<'a>) -> bool,
) {
    for (index, node) in nodes.iter().enumerate() {
        path.0.push(u32::try_from(index).unwrap_or(u32::MAX));
        if visit(path, *node) {
            visit_all(&node.children(), path, visit);
        }
        path.0.pop();
    }
}

/// One entry of a [`SourceMap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpanEntry {
    /// The kind of the node, to check the entry against a changed tree.
    pub kind: NodeKind,
    /// The source text of the node.
    pub span: SourceSpan,
}

/// The source span of each node that a reader recorded, by node path.
///
/// An empty map allocates nothing. The map is a side table: it does not
/// change the document or its JSON form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceMap {
    entries: BTreeMap<NodePath, SpanEntry>,
}

impl SourceMap {
    /// Makes an empty map.
    pub fn new() -> Self {
        SourceMap::default()
    }

    /// Returns `true` when the map has no entry.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Records the span of a node and replaces an earlier span of the node.
    pub fn insert(&mut self, path: NodePath, kind: NodeKind, span: SourceSpan) {
        self.entries.insert(path, SpanEntry { kind, span });
    }

    /// Returns the span of a node.
    pub fn get(&self, path: &NodePath) -> Option<SourceSpan> {
        self.entries.get(path).map(|entry| entry.span)
    }

    /// Returns the entry of a node.
    pub fn entry(&self, path: &NodePath) -> Option<SpanEntry> {
        self.entries.get(path).copied()
    }

    /// Removes each entry.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Returns each path with its entry, in document order.
    pub fn iter(&self) -> impl Iterator<Item = (&NodePath, SpanEntry)> + '_ {
        self.entries.iter().map(|(path, entry)| (path, *entry))
    }

    /// Returns the span of a node, or else the span of its nearest ancestor
    /// with a span.
    pub fn get_or_ancestor(&self, path: &NodePath) -> Option<SourceSpan> {
        let mut current = Some(path.clone());
        while let Some(path) = current {
            if let Some(span) = self.get(&path) {
                return Some(span);
            }
            current = path.parent();
        }
        None
    }

    /// Returns the deepest node whose span holds `offset`. Among nodes of
    /// the same depth, the smallest span wins.
    pub fn node_at(&self, offset: u32) -> Option<(&NodePath, SpanEntry)> {
        self.iter()
            .filter(|(_, entry)| entry.span.contains(offset))
            .max_by(|(a, x), (b, y)| {
                a.depth()
                    .cmp(&b.depth())
                    .then_with(|| y.span.len().cmp(&x.span.len()))
            })
    }

    /// Removes the entries whose path has no node in `blocks`, or a node of
    /// another kind. Call it after a step that changes the tree, for example
    /// a filter or a transclusion. Returns the number of removed entries.
    pub fn retain_valid(&mut self, blocks: &[Block]) -> usize {
        let before = self.entries.len();
        self.entries.retain(|path, entry| {
            resolve(blocks, path).is_some_and(|node| entry.kind.matches(node.kind()))
        });
        before - self.entries.len()
    }

    /// Returns the entries whose span is outside `text` or splits a UTF-8
    /// character. A correct reader gives an empty list.
    pub fn invalid_spans(&self, text: &str) -> Vec<(NodePath, SourceSpan)> {
        self.iter()
            .filter(|(_, entry)| !entry.span.is_valid_in(text))
            .map(|(path, entry)| (path.clone(), entry.span))
            .collect()
    }
}

/// One record of a [`SpanRecorder`].
#[derive(Debug, Clone)]
struct Record {
    kind: NodeKind,
    span: SourceSpan,
    children: Vec<Record>,
}

/// The number of nodes that the alignment looks ahead for a record. A
/// larger number skips more nodes that a later step added, at more risk of a
/// wrong match.
const LOOK_AHEAD: usize = 32;

/// Collects the spans of nodes while a reader parses, and makes a
/// [`SourceMap`] for the finished tree.
///
/// A reader calls [`SpanRecorder::record`] after it makes a node, so a
/// container comes after its children (post-order). The recorder nests the
/// records by span containment: a record holds the records before it whose
/// spans are inside its span. A reader that tries a parse and then goes back
/// calls [`SpanRecorder::mark`] before the try and
/// [`SpanRecorder::truncate`] when the try fails.
///
/// A reader can record only some nodes, for example blocks, links and code.
/// The alignment skips the nodes without a record.
#[derive(Debug, Clone, Default)]
pub struct SpanRecorder {
    roots: Vec<Record>,
    /// The number of records, with nested records.
    count: usize,
    /// The number of roots that later records do not nest into (see
    /// [`SpanRecorder::seal`]).
    floor: usize,
}

/// A position in a [`SpanRecorder`] for [`SpanRecorder::truncate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecorderMark {
    roots: usize,
}

impl SpanRecorder {
    /// Makes an empty recorder.
    pub fn new() -> Self {
        SpanRecorder::default()
    }

    /// Returns the number of records.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Returns `true` when the recorder has no record.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns a mark for [`SpanRecorder::truncate`].
    pub fn mark(&self) -> RecorderMark {
        RecorderMark {
            roots: self.roots.len(),
        }
    }

    /// Removes the records after a mark.
    pub fn truncate(&mut self, mark: RecorderMark) {
        while self.roots.len() > mark.roots {
            if let Some(record) = self.roots.pop() {
                self.count -= count(&record);
            }
        }
        self.floor = self.floor.min(self.roots.len());
    }

    /// Records a node that the reader made from the text of `span`. The
    /// records before it with a span inside `span` become its children.
    pub fn record(&mut self, kind: NodeKind, span: SourceSpan) {
        self.count += 1;
        let mut first = self.roots.len();
        while first > self.floor && span.contains_span(self.roots[first - 1].span) {
            first -= 1;
        }
        let children = self.roots.split_off(first);
        let record = Record {
            kind,
            span,
            children,
        };
        // A reader that records a container before its children: a span
        // strictly inside the last record goes into that record.
        if record.children.is_empty()
            && self.roots.len() > self.floor
            && let Some(last) = self.roots.last_mut()
            && last.span.contains_span(span)
            && last.span != span
        {
            nest(last, record);
            return;
        }
        self.roots.push(record);
    }

    /// Records a node at its place in the records so far: in the deepest
    /// record that holds its span, after the records that start before it.
    /// The records after it that its span holds become its children. A
    /// reader calls it for a node that it makes after the containers of the
    /// node, for example an inline of a paragraph that it parses at the end.
    ///
    /// The search assumes that the records of each level are in document
    /// order, so it takes `O(depth × log n)` time.
    pub fn record_nested(&mut self, kind: NodeKind, span: SourceSpan) {
        self.count += 1;
        insert_sorted(
            &mut self.roots,
            Record {
                kind,
                span,
                children: Vec::new(),
            },
        );
    }

    /// Records a block with its kind.
    pub fn record_block(&mut self, block: &Block, span: SourceSpan) {
        self.record(NodeKind::of_block(block), span);
    }

    /// Records an inline with its kind.
    pub fn record_inline(&mut self, inline: &Inline, span: SourceSpan) {
        self.record(NodeKind::of_inline(inline), span);
    }

    /// Stops the nesting of later records into the records before this
    /// call. A reader calls it between two independent parts of a document,
    /// for example between the body and the footnotes.
    pub fn seal(&mut self) {
        self.floor = self.roots.len();
    }

    /// Matches the records to the nodes of a finished tree and returns the
    /// spans by node path.
    pub fn finish(self, blocks: &[Block]) -> SourceMap {
        let mut map = SourceMap::new();
        let nodes: Vec<NodeRef<'_>> = blocks.iter().map(NodeRef::Block).collect();
        let mut path = NodePath::root();
        align(&self.roots, &nodes, &mut path, &mut map);
        map
    }

    /// Matches the records to a finished document.
    pub fn finish_document(self, doc: &Pandoc) -> SourceMap {
        self.finish(&doc.blocks)
    }
}

fn count(record: &Record) -> usize {
    1 + record.children.iter().map(count).sum::<usize>()
}

/// Puts a record into a list in document order, or into the record of the
/// list that holds its span.
fn insert_sorted(list: &mut Vec<Record>, mut record: Record) {
    let at = list.partition_point(|r| r.span.start <= record.span.start);
    // The record before the place, or a record with the same start, can
    // hold the new record.
    for candidate in [at.checked_sub(1), Some(at)].into_iter().flatten() {
        if let Some(container) = list.get_mut(candidate)
            && container.span.contains_span(record.span)
        {
            insert_sorted(&mut container.children, record);
            return;
        }
    }
    // The records after the place that the new span holds become children.
    let mut end = at;
    while end < list.len() && record.span.contains_span(list[end].span) {
        end += 1;
    }
    let first = if at > 0 && record.span.contains_span(list[at - 1].span) {
        at - 1
    } else {
        at
    };
    record.children = list.drain(first..end).collect();
    list.insert(first, record);
}

/// Puts a record into the deepest last descendant of `parent` that holds
/// its span.
fn nest(parent: &mut Record, record: Record) {
    match parent.children.last_mut() {
        Some(last) if last.span.contains_span(record.span) && last.span != record.span => {
            nest(last, record);
        }
        _ => parent.children.push(record),
    }
}

/// A node of the tree with its path below the node that the alignment
/// visits.
struct Target<'a> {
    steps: Vec<u32>,
    node: NodeRef<'a>,
}

/// Replaces each part node (an item, a cell and so on) by its children, as
/// long as the records have no record of that part kind.
fn flatten_targets<'a>(nodes: &[NodeRef<'a>], keep: &dyn Fn(NodeKind) -> bool) -> Vec<Target<'a>> {
    let mut out = Vec::with_capacity(nodes.len());
    for (index, node) in nodes.iter().enumerate() {
        let step = u32::try_from(index).unwrap_or(u32::MAX);
        let kind = node.kind();
        if kind.is_part() && !keep(kind) {
            for inner in flatten_targets(&node.children(), keep) {
                let mut steps = Vec::with_capacity(inner.steps.len() + 1);
                steps.push(step);
                steps.extend(inner.steps);
                out.push(Target {
                    steps,
                    node: inner.node,
                });
            }
        } else {
            out.push(Target {
                steps: vec![step],
                node: *node,
            });
        }
    }
    out
}

/// Replaces each part record whose kind is not in the tree by its children.
fn flatten_records<'r>(records: &'r [Record], keep: &dyn Fn(NodeKind) -> bool) -> Vec<&'r Record> {
    let mut out = Vec::with_capacity(records.len());
    for record in records {
        if record.kind.is_part() && !keep(record.kind) {
            out.extend(flatten_records(&record.children, keep));
        } else {
            out.push(record);
        }
    }
    out
}

/// The part kinds of one level of a tree: the parts of the level and the
/// parts in its parts. Each node of the level and of its parts is visited
/// once, so the check of a kind takes constant time, not a new scan.
#[derive(Default)]
struct PartKinds(Vec<NodeKind>);

impl PartKinds {
    fn of_nodes(nodes: &[NodeRef<'_>]) -> Self {
        fn walk(nodes: &[NodeRef<'_>], out: &mut PartKinds) {
            for node in nodes {
                let kind = node.kind();
                if kind.is_part() {
                    out.add(kind);
                    walk(&node.children(), out);
                }
            }
        }
        let mut out = PartKinds::default();
        walk(nodes, &mut out);
        out
    }

    fn of_records(records: &[Record]) -> Self {
        fn walk(records: &[Record], out: &mut PartKinds) {
            for record in records {
                if record.kind.is_part() {
                    out.add(record.kind);
                    walk(&record.children, out);
                }
            }
        }
        let mut out = PartKinds::default();
        walk(records, &mut out);
        out
    }

    fn add(&mut self, kind: NodeKind) {
        if !self.0.contains(&kind) {
            self.0.push(kind);
        }
    }

    fn has(&self, kind: NodeKind) -> bool {
        self.0.contains(&kind)
    }
}

fn align(records: &[Record], nodes: &[NodeRef<'_>], path: &mut NodePath, map: &mut SourceMap) {
    if records.is_empty() || nodes.is_empty() {
        return;
    }
    // A part level stays when both sides have it; else both sides use the
    // children of the parts.
    let (record_parts, node_parts) = (PartKinds::of_records(records), PartKinds::of_nodes(nodes));
    let targets = flatten_targets(nodes, &|kind| record_parts.has(kind));
    let records = flatten_records(records, &|kind| node_parts.has(kind));
    let mut cursor = 0;
    for record in records {
        // Inline records are sparse (a reader can record only links and
        // code), so they look at each later inline of the parent.
        let window = if record.kind.is_inline() {
            usize::MAX
        } else {
            LOOK_AHEAD
        };
        let Some((index, target)) = targets
            .iter()
            .enumerate()
            .skip(cursor)
            .take(window)
            .find(|(_, target)| record.kind.matches(target.node.kind()))
        else {
            continue;
        };
        cursor = index + 1;
        let depth = path.0.len();
        path.0.extend_from_slice(&target.steps);
        map.insert(path.clone(), target.node.kind(), record.span);
        align(&record.children, &target.node.children(), path, map);
        path.0.truncate(depth);
    }
}

#[cfg(test)]
mod default_tests {
    use super::{LineCol, LineIndex};

    #[test]
    fn line_index_default_matches_empty_text() {
        let def = LineIndex::default();
        assert_eq!(def, LineIndex::new(""));
        assert_eq!(def.line_count(), 1);
        assert_eq!(def.line_col("", 0), Some(LineCol { line: 1, col: 1 }));
    }
}

#[cfg(test)]
mod tests;
