use std::cell::Cell;

use weavon_ast::{Attr, Block, Caption, Cell as TableCell, Citation, Inline, MetaValue, Row, Text};
use weavon_core::Limits;

use super::{Cx, Peek, PeekError};
use crate::object::Node;
use crate::runtime::{Mode, RuntimeLimits};

/// The error when document tree conversion reaches the node limit.
pub const AST_NODE_LIMIT_MESSAGE: &str = "the Lua AST reached the node limit";
/// The error when document tree conversion reaches the string byte limit.
pub const AST_BYTE_LIMIT_MESSAGE: &str = "the Lua AST reached the string byte limit";

/// Cumulative node cap across a whole Lua script in full mode.
const FULL_CUMULATIVE_NODES: usize = 25_000_000;
/// Single-conversion node cap in full mode (bounds single-call DAG expansion).
const FULL_CALL_NODES: usize = 1_500_000;
/// Cumulative string-byte cap across a whole Lua script in full mode.
const FULL_CUMULATIVE_BYTES: usize = 256 << 20;
/// Single-conversion string-byte cap in full mode.
const FULL_CALL_BYTES: usize = 64 << 20;

/// Counts conversion work for one script, enforcing both a per-conversion cap
/// (to stop single-return DAG/string bombs) and a cumulative cap across the
/// entire script (large enough for multi-hook book-size filter passes). Each
/// copy counts in full, even when multiple Lua references point to the same
/// value.
pub(crate) struct Budget {
    total_nodes: Cell<usize>,
    total_bytes: Cell<usize>,
    call_nodes: Cell<usize>,
    call_bytes: Cell<usize>,
    max_call_nodes: usize,
    max_call_bytes: usize,
    depth: Cell<usize>,
    error: Cell<Option<&'static str>>,
}

impl Budget {
    pub(crate) fn new(mode: Mode, runtime: RuntimeLimits, limits: &Limits) -> Self {
        let (total_nodes, total_bytes, max_call_nodes, max_call_bytes) = if mode == Mode::Full {
            (
                FULL_CUMULATIVE_NODES,
                FULL_CUMULATIVE_BYTES,
                FULL_CALL_NODES,
                FULL_CALL_BYTES,
            )
        } else {
            let memory = runtime.max_memory.unwrap_or(usize::MAX);
            let call_bytes = FULL_CALL_BYTES
                .min(usize::try_from(limits.max_output_size).unwrap_or(usize::MAX))
                .min(memory);
            // Each expanded node takes more space in Rust than in Lua.
            let call_nodes = 250_000.min(memory / 128);
            (
                call_nodes.saturating_mul(10),
                call_bytes.saturating_mul(10),
                call_nodes,
                call_bytes,
            )
        };
        Self {
            total_nodes: Cell::new(total_nodes),
            total_bytes: Cell::new(total_bytes),
            call_nodes: Cell::new(max_call_nodes),
            call_bytes: Cell::new(max_call_bytes),
            max_call_nodes,
            max_call_bytes,
            depth: Cell::new(0),
            error: Cell::new(None),
        }
    }

    fn enter(&self) {
        let depth = self.depth.get();
        if depth == 0 {
            self.call_nodes.set(self.max_call_nodes);
            self.call_bytes.set(self.max_call_bytes);
        }
        self.depth.set(depth.saturating_add(1));
    }

    fn leave(&self) {
        self.depth.set(self.depth.get().saturating_sub(1));
    }

    fn check(&self) -> Peek<()> {
        match self.error.get() {
            Some(message) => Err(PeekError::throw(message.into())),
            None => Ok(()),
        }
    }

    fn charge(&self, nodes: usize, bytes: usize) -> Peek<()> {
        self.check()?;
        let total = (
            self.total_nodes.get().checked_sub(nodes),
            self.total_bytes.get().checked_sub(bytes),
        );
        let call = if self.depth.get() > 0 {
            (
                self.call_nodes.get().checked_sub(nodes),
                self.call_bytes.get().checked_sub(bytes),
            )
        } else {
            (Some(self.call_nodes.get()), Some(self.call_bytes.get()))
        };
        match (total, call) {
            ((Some(tn), Some(tb)), (Some(cn), Some(cb))) => {
                self.total_nodes.set(tn);
                self.total_bytes.set(tb);
                self.call_nodes.set(cn);
                self.call_bytes.set(cb);
                Ok(())
            }
            ((None, _), _) | (_, (None, _)) => {
                self.error.set(Some(AST_NODE_LIMIT_MESSAGE));
                self.check()
            }
            ((Some(_), None), _) | (_, (Some(_), None)) => {
                self.error.set(Some(AST_BYTE_LIMIT_MESSAGE));
                self.check()
            }
        }
    }

    fn texts<'a>(&self, texts: impl IntoIterator<Item = &'a Text>) -> Peek<()> {
        texts
            .into_iter()
            .try_for_each(|text| self.charge(1, text.len()))
    }

    fn attributes(&self, pairs: &[(Text, Text)]) -> Peek<()> {
        self.texts(pairs.iter().flat_map(|(key, value)| [key, value]))
    }

    fn attr(&self, attr: &Attr) -> Peek<()> {
        self.texts(std::iter::once(&attr.id).chain(&attr.classes))?;
        self.attributes(&attr.attributes)
    }

    fn caption(&self, caption: &Caption) -> Peek<()> {
        if let Some(short) = &caption.short {
            self.inlines(short)?;
        }
        self.blocks(&caption.long)
    }

    fn citation(&self, citation: &Citation) -> Peek<()> {
        self.texts([&citation.id])?;
        self.inlines(&citation.prefix)?;
        self.inlines(&citation.suffix)
    }

    fn inlines(&self, inlines: &[Inline]) -> Peek<()> {
        self.charge(inlines.len(), 0)?;
        for inline in inlines {
            match inline {
                Inline::Str(text) | Inline::Math(_, text) => self.texts([text])?,
                Inline::Code(b) => {
                    self.attr(&b.0)?;
                    self.texts([&b.1])?;
                }
                Inline::RawInline(b) => self.texts([&b.0.0, &b.1])?,
                Inline::Link(b) | Inline::Image(b) => {
                    self.attr(&b.0)?;
                    self.inlines(&b.1)?;
                    self.texts([&b.2.url, &b.2.title])?;
                }
                Inline::Span(b) => {
                    self.attr(&b.0)?;
                    self.inlines(&b.1)?;
                }
                Inline::Cite(b) => {
                    for citation in &b.0 {
                        self.citation(citation)?;
                    }
                    self.inlines(&b.1)?;
                }
                Inline::Note(blocks) => self.blocks(blocks)?,
                Inline::Emph(items)
                | Inline::Underline(items)
                | Inline::Strong(items)
                | Inline::Strikeout(items)
                | Inline::Superscript(items)
                | Inline::Subscript(items)
                | Inline::SmallCaps(items)
                | Inline::Quoted(_, items) => self.inlines(items)?,
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => {}
            }
        }
        Ok(())
    }

    fn block_lists(&self, lists: &[Vec<Block>]) -> Peek<()> {
        self.charge(lists.len(), 0)?;
        lists.iter().try_for_each(|blocks| self.blocks(blocks))
    }

    fn blocks(&self, blocks: &[Block]) -> Peek<()> {
        self.charge(blocks.len(), 0)?;
        for block in blocks {
            match block {
                Block::Plain(items) | Block::Para(items) => self.inlines(items)?,
                Block::LineBlock(lines) => {
                    self.charge(lines.len(), 0)?;
                    for line in lines {
                        self.inlines(line)?;
                    }
                }
                Block::CodeBlock(b) => {
                    self.attr(&b.0)?;
                    self.texts([&b.1])?;
                }
                Block::RawBlock(b) => self.texts([&b.0.0, &b.1])?,
                Block::BlockQuote(blocks) => self.blocks(blocks)?,
                Block::OrderedList(b) => self.block_lists(&b.1)?,
                Block::BulletList(items) => self.block_lists(items)?,
                Block::DefinitionList(items) => {
                    self.charge(items.len(), 0)?;
                    for (term, definitions) in items {
                        self.inlines(term)?;
                        self.block_lists(definitions)?;
                    }
                }
                Block::Header(b) => {
                    self.attr(&b.1)?;
                    self.inlines(&b.2)?;
                }
                Block::HorizontalRule => {}
                Block::Table(table) => {
                    self.attr(&table.attr)?;
                    self.caption(&table.caption)?;
                    self.charge(table.col_specs.len(), 0)?;
                    self.attr(&table.head.attr)?;
                    self.rows(&table.head.rows)?;
                    for body in &table.bodies {
                        self.attr(&body.attr)?;
                        self.rows(&body.head)?;
                        self.rows(&body.body)?;
                    }
                    self.attr(&table.foot.attr)?;
                    self.rows(&table.foot.rows)?;
                }
                Block::Figure(b) => {
                    self.attr(&b.0)?;
                    self.caption(&b.1)?;
                    self.blocks(&b.2)?;
                }
                Block::Div(b) => {
                    self.attr(&b.0)?;
                    self.blocks(&b.1)?;
                }
            }
        }
        Ok(())
    }

    fn rows(&self, rows: &[Row]) -> Peek<()> {
        self.charge(rows.len(), 0)?;
        for row in rows {
            self.attr(&row.attr)?;
            self.cells(&row.cells)?;
        }
        Ok(())
    }

    fn cells(&self, cells: &[TableCell]) -> Peek<()> {
        self.charge(cells.len(), 0)?;
        for cell in cells {
            self.attr(&cell.attr)?;
            self.blocks(&cell.content)?;
        }
        Ok(())
    }

    fn meta(&self, value: &MetaValue) -> Peek<()> {
        self.charge(1, 0)?;
        match value {
            MetaValue::MetaMap(map) => self.meta_map(map),
            MetaValue::MetaList(list) => list.iter().try_for_each(|value| self.meta(value)),
            MetaValue::MetaBool(_) => Ok(()),
            MetaValue::MetaString(text) => self.texts([text]),
            MetaValue::MetaInlines(items) => self.inlines(items),
            MetaValue::MetaBlocks(blocks) => self.blocks(blocks),
        }
    }

    fn meta_map(&self, map: &std::collections::BTreeMap<Text, MetaValue>) -> Peek<()> {
        for (key, value) in map {
            self.texts([key])?;
            self.meta(value)?;
        }
        Ok(())
    }

    fn node(&self, node: &Node) -> Peek<()> {
        match node {
            Node::Inline(inline) => self.inlines(std::slice::from_ref(inline)),
            Node::Block(block) => self.blocks(std::slice::from_ref(block)),
            Node::Pandoc(doc) => {
                self.meta_map(&doc.meta.0)?;
                self.blocks(&doc.blocks)
            }
            Node::Attr(attr) => self.attr(attr),
            Node::AttributeList(pairs) => self.attributes(pairs),
            Node::Citation(citation) => self.citation(citation),
            Node::Cell(cell) => self.cells(std::slice::from_ref(cell)),
            Node::Row(row) => self.rows(std::slice::from_ref(row)),
            Node::TableHead(head) => {
                self.attr(&head.attr)?;
                self.rows(&head.rows)
            }
            Node::TableFoot(foot) => {
                self.attr(&foot.attr)?;
                self.rows(&foot.rows)
            }
            Node::TableBody(body) => {
                self.attr(&body.attr)?;
                self.rows(&body.head)?;
                self.rows(&body.body)
            }
            Node::Caption(caption) => self.caption(caption),
            Node::ListAttributes(_) => self.charge(1, 0),
            Node::Version(parts) => self.charge(parts.len(), 0),
        }
    }
}

pub(crate) struct ConversionScope<'a>(&'a mlua::Lua);

impl Drop for ConversionScope<'_> {
    fn drop(&mut self) {
        if let Some(budget) = self.0.app_data_ref::<Budget>() {
            budget.leave();
        }
    }
}

impl Cx<'_> {
    pub(crate) fn begin_conversion(&self) -> ConversionScope<'_> {
        if let Some(budget) = self.lua.app_data_ref::<Budget>() {
            budget.enter();
        }
        ConversionScope(self.lua)
    }

    pub(super) fn charge(&self, nodes: usize, bytes: usize) -> Peek<()> {
        self.lua
            .app_data_ref::<Budget>()
            .map_or(Ok(()), |budget| budget.charge(nodes, bytes))
    }

    pub(crate) fn check_budget(&self) -> Peek<()> {
        self.charge(0, 0)
    }

    pub(crate) fn clone_node(&self, node: &Node) -> Peek<Node> {
        if let Some(budget) = self.lua.app_data_ref::<Budget>() {
            budget.node(node)?;
        }
        Ok(node.clone())
    }
}
