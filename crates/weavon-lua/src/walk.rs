//! The application of a Lua filter to a document or to a part of it.
//!
//! Sources: the traversal rules of `doc/lua-filters.md` of Pandoc 3.13, the
//! files `Marshal/Filter.hs` and `Marshal/Shared.hs` of `pandoc-lua-marshal`
//! 0.3.2.1 (MIT), and the oracle matrix `tests/replay/walk.txt`, which
//! also gives the order of the nodes. No file of `pandoc-types` is a source
//! of this file.
//!
//! A typewise walk makes four passes over the tree, each from the leaves to
//! the root: the inline element functions, `Inlines`, the block element
//! functions, `Blocks`. Then `Meta` and `Pandoc` run. A topdown walk makes
//! one pass from the root: the function of a list or an element runs before
//! the walk enters it, and `false` as the second result stops the descent.
//!
//! Walks operate directly on the copy-on-write shared tree (`crate::tree`):
//! unchanged callbacks and unchanged subtrees do zero cloning and zero parent
//! rebuilding, so traversing a deep tree stays linear in node count.

use mlua::{Function, MultiValue, ObjectLike, Value};
use weavon_ast::{Block, Caption, Inline, Meta, MetaValue, Pandoc, Row};

use crate::object::{Node, cache_of, with_node};
use crate::peek::{Cx, LuaText, Peek, PeekError, depth_message, lua_type_name};
use crate::push;
use crate::tree::{
    SBlock, SBlockKind, SCaption, SCaptionData, SCell, SCellData, SCitation, SCitationData,
    SInline, SInlineKind, SMeta, SMetaValue, SPandoc, SPandocData, SRow, SRowData, STable,
    STableBody, STableBodyData, STableFoot, STableHead, STableSectionData, Stats, blocks_stats,
    inlines_stats,
};

/// The registry name of the Lua function that calls a function with a
/// traceback handler (`call_traced` of the prelude).
pub(crate) const CALL_TRACED: &str = "weavon.call_traced";

/// How a filter walks the tree: the field `traverse` of the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Typewise,
    Topdown,
}

/// The four passes of a typewise walk, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    InlineElements,
    InlineLists,
    BlockElements,
    BlockLists,
}

const PASSES: [Pass; 4] = [
    Pass::InlineElements,
    Pass::InlineLists,
    Pass::BlockElements,
    Pass::BlockLists,
];

/// One filter: its traversal order and each field whose value is a Lua
/// function and whose name is a filter function name.
pub(crate) struct Filter {
    order: Order,
    functions: Vec<(&'static str, Function)>,
    has_blocks: bool,
    has_inlines: bool,
}

impl Filter {
    /// Reads a filter. Lua indexes the value, as `lua_getfield` does: a
    /// table or a userdata value with `__index` can be a filter, a string
    /// is an empty filter, and each other value gives the error of Lua.
    pub(crate) fn peek(value: &Value) -> Peek<Filter> {
        let get = |key: &str| -> Peek<Value> {
            match value {
                Value::Table(table) => Ok(crate::push::get_value(table, key)?),
                Value::UserData(userdata) => Ok(userdata.get::<Value>(key)?),
                Value::String(_) => Ok(Value::Nil),
                other => Err(PeekError::throw(format!(
                    "attempt to index a {} value",
                    lua_type_name(other)
                ))),
            }
        };
        let order = match get("traverse")? {
            Value::String(text) if text.as_bytes() == b"topdown" => Order::Topdown,
            _ => Order::Typewise,
        };
        let mut functions = Vec::new();
        let mut has_blocks = false;
        let mut has_inlines = false;
        for (idx, name) in crate::chunks::lookup_order().split(' ').enumerate() {
            if let Value::Function(function) = get(name)? {
                if idx < 14 || name == "Block" {
                    has_blocks = true;
                } else if idx < 34 || name == "Inline" {
                    has_inlines = true;
                }
                functions.push((name, function));
            }
        }
        Ok(Filter {
            order,
            functions,
            has_blocks,
            has_inlines,
        })
    }

    fn function(&self, name: &str) -> Option<&Function> {
        self.functions
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, f)| f)
    }

    fn for_inline(&self, inline: &SInline) -> Option<&Function> {
        self.function(inline.tag())
            .or_else(|| self.function("Inline"))
    }

    fn for_block(&self, block: &SBlock) -> Option<&Function> {
        self.function(block.tag())
            .or_else(|| self.function("Block"))
    }

    fn runs(&self, pass: Pass) -> bool {
        match pass {
            Pass::InlineElements => self.has_inlines,
            Pass::InlineLists => self.function("Inlines").is_some(),
            Pass::BlockElements => self.has_blocks,
            Pass::BlockLists => self.function("Blocks").is_some(),
        }
    }
}

/// The part of a tree that a `walk` method or a filter changes.
pub(crate) enum Subject<'a> {
    Inline(&'a mut SInline),
    Block(&'a mut SBlock),
    Inlines(&'a mut Vec<SInline>),
    Blocks(&'a mut Vec<SBlock>),
    Cell(&'a mut SCell),
    Row(&'a mut SRow),
}

/// A list of a raw `weavon_ast` tree, for validating untrusted input before
/// converting to `crate::tree`.
enum ListRef<'a> {
    Inlines(&'a [Inline]),
    Blocks(&'a [Block]),
}

fn inline_lists(inline: &Inline) -> Vec<ListRef<'_>> {
    match inline {
        Inline::Emph(content)
        | Inline::Underline(content)
        | Inline::Strong(content)
        | Inline::Strikeout(content)
        | Inline::Superscript(content)
        | Inline::Subscript(content)
        | Inline::SmallCaps(content)
        | Inline::Quoted(_, content) => vec![ListRef::Inlines(content)],
        Inline::Link(b) | Inline::Image(b) => {
            let (_, content, _) = &**b;
            vec![ListRef::Inlines(content)]
        }
        Inline::Span(b) => {
            let (_, content) = &**b;
            vec![ListRef::Inlines(content)]
        }
        Inline::Cite(b) => {
            let (citations, content) = &**b;
            let mut lists = Vec::new();
            for citation in citations {
                lists.push(ListRef::Inlines(&citation.prefix));
                lists.push(ListRef::Inlines(&citation.suffix));
            }
            lists.push(ListRef::Inlines(content));
            lists
        }
        Inline::Note(content) => vec![ListRef::Blocks(content)],
        Inline::Str(_)
        | Inline::Code(..)
        | Inline::Space
        | Inline::SoftBreak
        | Inline::LineBreak
        | Inline::Math(..)
        | Inline::RawInline(..) => Vec::new(),
    }
}

fn caption_lists<'a>(caption: &'a Caption, lists: &mut Vec<ListRef<'a>>) {
    if let Some(short) = &caption.short {
        lists.push(ListRef::Inlines(short));
    }
    lists.push(ListRef::Blocks(&caption.long));
}

fn row_lists<'a>(row: &'a Row, lists: &mut Vec<ListRef<'a>>) {
    for cell in &row.cells {
        lists.push(ListRef::Blocks(&cell.content));
    }
}

fn block_lists(block: &Block) -> Vec<ListRef<'_>> {
    match block {
        Block::Plain(content) | Block::Para(content) => vec![ListRef::Inlines(content)],
        Block::Header(b) => {
            let (_, _, content) = &**b;
            vec![ListRef::Inlines(content)]
        }
        Block::LineBlock(lines) => lines.iter().map(|line| ListRef::Inlines(line)).collect(),
        Block::BlockQuote(content) => vec![ListRef::Blocks(content)],
        Block::Div(b) => {
            let (_, content) = &**b;
            vec![ListRef::Blocks(content)]
        }
        Block::BulletList(items) => items.iter().map(|item| ListRef::Blocks(item)).collect(),
        Block::OrderedList(b) => {
            let (_, items) = &**b;
            items.iter().map(|item| ListRef::Blocks(item)).collect()
        }
        Block::DefinitionList(items) => {
            let mut lists = Vec::new();
            for (term, definitions) in items {
                lists.push(ListRef::Inlines(term));
                lists.extend(definitions.iter().map(|item| ListRef::Blocks(item)));
            }
            lists
        }
        Block::Table(table) => {
            let mut lists = Vec::new();
            let table = &**table;
            caption_lists(&table.caption, &mut lists);
            for row in &table.head.rows {
                row_lists(row, &mut lists);
            }
            for body in &table.bodies {
                for row in &body.head {
                    row_lists(row, &mut lists);
                }
                for row in &body.body {
                    row_lists(row, &mut lists);
                }
            }
            for row in &table.foot.rows {
                row_lists(row, &mut lists);
            }
            lists
        }
        Block::Figure(b) => {
            let (_, caption, content) = &**b;
            let mut lists = Vec::new();
            caption_lists(caption, &mut lists);
            lists.push(ListRef::Blocks(content));
            lists
        }
        Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => Vec::new(),
    }
}

fn depth_error(cx: &Cx) -> PeekError {
    PeekError::throw(depth_message(cx.max_depth))
}

/// Checks that each element of `list` is at most at the depth limit when
/// the list is at `level`. The recursion stops at the limit.
fn check_list(cx: &Cx, list: ListRef, level: usize) -> Peek<()> {
    let empty = match &list {
        ListRef::Inlines(items) => items.is_empty(),
        ListRef::Blocks(items) => items.is_empty(),
    };
    if empty {
        return Ok(());
    }
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    let children: Vec<ListRef> = match list {
        ListRef::Inlines(items) => items.iter().flat_map(inline_lists).collect(),
        ListRef::Blocks(items) => items.iter().flat_map(block_lists).collect(),
    };
    children
        .into_iter()
        .try_for_each(|child| check_list(cx, child, level + 1))
}

fn check_meta_value(cx: &Cx, value: &MetaValue, level: usize) -> Peek<()> {
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    match value {
        MetaValue::MetaMap(map) => map
            .values()
            .try_for_each(|item| check_meta_value(cx, item, level + 1)),
        MetaValue::MetaList(items) => items
            .iter()
            .try_for_each(|item| check_meta_value(cx, item, level + 1)),
        MetaValue::MetaInlines(items) => check_list(cx, ListRef::Inlines(items), level),
        MetaValue::MetaBlocks(items) => check_list(cx, ListRef::Blocks(items), level),
        MetaValue::MetaBool(_) | MetaValue::MetaString(_) => Ok(()),
    }
}

fn check_meta(cx: &Cx, meta: &Meta) -> Peek<()> {
    meta.0
        .values()
        .try_for_each(|value| check_meta_value(cx, value, 1))
}

/// Checks that a list of raw `weavon_ast` blocks is not nested deeper than the limit.
pub(crate) fn check_blocks(cx: &Cx, blocks: &[Block]) -> Peek<()> {
    check_list(cx, ListRef::Blocks(blocks), 1)
}

/// Checks that a raw `weavon_ast` document is not nested deeper than the limit.
pub(crate) fn check_document(cx: &Cx, doc: &Pandoc) -> Peek<()> {
    check_meta(cx, &doc.meta)?;
    check_list(cx, ListRef::Blocks(&doc.blocks), 1)
}

/// Checks that a shared document is not nested deeper than the limit in `O(1)`.
pub(crate) fn check_spandoc(cx: &Cx, doc: &SPandoc) -> Peek<()> {
    if doc.stats().child_height as usize > cx.max_depth {
        return Err(depth_error(cx));
    }
    Ok(())
}

/// Checks that a value of the `pandoc` module is not nested deeper than the
/// limit, using cached node height in `O(1)`.
pub(crate) fn check_node(cx: &Cx, node: &Node) -> Peek<()> {
    let height = match node {
        Node::Inline(inline) => 1usize.saturating_add(inline.stats().child_height as usize),
        Node::Block(block) => 1usize.saturating_add(block.stats().child_height as usize),
        _ => node.stats().child_height as usize,
    };
    if height > cx.max_depth {
        return Err(depth_error(cx));
    }
    Ok(())
}

fn check_smeta(cx: &Cx, meta: &SMeta) -> Peek<()> {
    let (depth, nodes, bytes, _) = meta.stats();
    if depth as usize > cx.max_depth {
        return Err(depth_error(cx));
    }
    cx.check_stats(Stats {
        child_height: depth,
        expanded_nodes: nodes,
        expanded_bytes: bytes,
    })
}

fn check_inlines_at(cx: &Cx, items: &[SInline], level: usize) -> Peek<()> {
    let stats = inlines_stats(items);
    if stats.list_height > 0
        && level
            .saturating_sub(1)
            .saturating_add(stats.list_height as usize)
            > cx.max_depth
    {
        return Err(depth_error(cx));
    }
    cx.check_list_stats(stats)
}

fn check_blocks_at(cx: &Cx, items: &[SBlock], level: usize) -> Peek<()> {
    let stats = blocks_stats(items);
    if stats.list_height > 0
        && level
            .saturating_sub(1)
            .saturating_add(stats.list_height as usize)
            > cx.max_depth
    {
        return Err(depth_error(cx));
    }
    cx.check_list_stats(stats)
}

fn check_inline_at(cx: &Cx, inline: &SInline, level: usize) -> Peek<()> {
    let stats = inline.stats();
    if level.saturating_add(stats.child_height as usize) > cx.max_depth {
        return Err(depth_error(cx));
    }
    cx.check_stats(stats)
}

fn check_block_at(cx: &Cx, block: &SBlock, level: usize) -> Peek<()> {
    let stats = block.stats();
    if level.saturating_add(stats.child_height as usize) > cx.max_depth {
        return Err(depth_error(cx));
    }
    cx.check_stats(stats)
}

/// Calls one filter function with one argument. Returns the first result
/// and whether the walk enters the result: a second result `false` stops
/// it.
fn call(cx: &Cx, function: &Function, argument: Value) -> Peek<(Value, bool)> {
    let call_traced: Function = cx.lua.named_registry_value(CALL_TRACED)?;
    let mut results = call_traced
        .call::<MultiValue>((function.clone(), argument))?
        .into_iter();
    match results.next() {
        Some(Value::Boolean(true)) => {
            let first = results.next().unwrap_or(Value::Nil);
            let descend = !matches!(results.next(), Some(Value::Boolean(false)));
            Ok((first, descend))
        }
        _ => Err(PeekError::throw(match results.next() {
            Some(Value::String(message)) => (message.text()).into_string(),
            _ => "the filter failed with an error that is not a string".to_string(),
        })),
    }
}

enum SpliceResult<T> {
    Unchanged,
    Replaced(Vec<T>),
}

fn is_unchanged_userdata(value: &Value, predicate: impl FnOnce(&Node) -> bool) -> bool {
    let Value::UserData(ud) = value else {
        return false;
    };
    if cache_of(ud).is_some_and(|cache| !cache.is_empty()) {
        return false;
    }
    with_node(value, predicate).unwrap_or(false)
}

/// The new elements for one inline: `Unchanged` when the callback returns
/// `nil` or the unmodified inline userdata.
fn splice_inline(
    cx: &Cx,
    function: &Function,
    inline: &SInline,
) -> Peek<(SpliceResult<SInline>, bool)> {
    let (result, descend) = call(cx, function, push::sinline(cx.lua, inline)?)?;
    if result.is_nil()
        || is_unchanged_userdata(
            &result,
            |node| matches!(node, Node::Inline(inner) if inner.ptr_eq(inline)),
        )
    {
        return Ok((SpliceResult::Unchanged, descend));
    }
    Ok((SpliceResult::Replaced(cx.sinlines_fuzzy(&result)?), descend))
}

/// The new elements for one block: `Unchanged` when the callback returns
/// `nil` or the unmodified block userdata.
fn splice_block(
    cx: &Cx,
    function: &Function,
    block: &SBlock,
) -> Peek<(SpliceResult<SBlock>, bool)> {
    let (result, descend) = call(cx, function, push::sblock(cx.lua, block)?)?;
    if result.is_nil()
        || is_unchanged_userdata(
            &result,
            |node| matches!(node, Node::Block(inner) if inner.ptr_eq(block)),
        )
    {
        return Ok((SpliceResult::Unchanged, descend));
    }
    Ok((SpliceResult::Replaced(cx.sblocks_fuzzy(&result)?), descend))
}

/// Applies the `Inlines` callback to a list. Returns `(Some(new), descend)`
/// only when the list actually changed.
fn apply_to_inlines(
    cx: &Cx,
    function: &Function,
    items: &[SInline],
    level: usize,
) -> Peek<(Option<Vec<SInline>>, bool)> {
    let (result, descend) = call(cx, function, push::sinlines(cx.lua, items)?)?;
    if result.is_nil() {
        return Ok((None, descend));
    }
    let new = cx.sinlines_fuzzy(&result)?;
    let unchanged =
        new.len() == items.len() && new.iter().zip(items.iter()).all(|(a, b)| a.ptr_eq(b));
    if unchanged {
        return Ok((None, descend));
    }
    check_inlines_at(cx, &new, level)?;
    Ok((Some(new), descend))
}

/// Applies the `Blocks` callback to a list. Returns `(Some(new), descend)`
/// only when the list actually changed.
fn apply_to_blocks(
    cx: &Cx,
    function: &Function,
    items: &[SBlock],
    level: usize,
) -> Peek<(Option<Vec<SBlock>>, bool)> {
    let (result, descend) = call(cx, function, push::sblocks(cx.lua, items)?)?;
    if result.is_nil() {
        return Ok((None, descend));
    }
    let new = cx.sblocks_fuzzy(&result)?;
    let unchanged =
        new.len() == items.len() && new.iter().zip(items.iter()).all(|(a, b)| a.ptr_eq(b));
    if unchanged {
        return Ok((None, descend));
    }
    check_blocks_at(cx, &new, level)?;
    Ok((Some(new), descend))
}

/// Copy-on-write map over a slice: returns `Ok(None)` without allocation when
/// `f` returns `Ok(None)` for every item.
fn walk_vec<T: Clone>(
    items: &[T],
    mut f: impl FnMut(&T) -> Peek<Option<T>>,
) -> Peek<Option<Vec<T>>> {
    let mut out: Option<Vec<T>> = None;
    for (idx, item) in items.iter().enumerate() {
        if let Some(changed) = f(item)? {
            let vec = out.get_or_insert_with(|| {
                let mut v = Vec::with_capacity(items.len());
                v.extend_from_slice(&items[..idx]);
                v
            });
            vec.push(changed);
        } else if let Some(vec) = out.as_mut() {
            vec.push(item.clone());
        }
    }
    Ok(out)
}

type WalkInlinesFn<'a> = &'a mut dyn FnMut(&[SInline], usize) -> Peek<Option<Vec<SInline>>>;
type WalkBlocksFn<'a> = &'a mut dyn FnMut(&[SBlock], usize) -> Peek<Option<Vec<SBlock>>>;

fn walk_citation(
    cx: &Cx,
    citation: &SCitation,
    level: usize,
    walk_inlines: WalkInlinesFn<'_>,
) -> Peek<Option<SCitation>> {
    let data = citation.data();
    let new_prefix = walk_inlines(&data.prefix, level)?;
    let new_suffix = walk_inlines(&data.suffix, level)?;
    if new_prefix.is_none() && new_suffix.is_none() {
        return Ok(None);
    }
    Ok(Some(SCitation::new(
        cx,
        SCitationData {
            id: data.id.clone(),
            prefix: new_prefix.unwrap_or_else(|| data.prefix.clone()),
            suffix: new_suffix.unwrap_or_else(|| data.suffix.clone()),
            mode: data.mode,
            note_num: data.note_num,
            hash: data.hash,
        },
    )?))
}

fn walk_caption(
    cx: &Cx,
    caption: &SCaption,
    level: usize,
    walk_inlines: WalkInlinesFn<'_>,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SCaption>> {
    let data = caption.data();
    let new_short = match &data.short {
        Some(short) => walk_inlines(short, level)?,
        None => None,
    };
    let new_long = walk_blocks(&data.long, level)?;
    if new_short.is_none() && new_long.is_none() {
        return Ok(None);
    }
    Ok(Some(SCaption::new(
        cx,
        SCaptionData {
            short: match new_short {
                Some(s) => Some(s),
                None => data.short.clone(),
            },
            long: new_long.unwrap_or_else(|| data.long.clone()),
        },
    )?))
}

fn walk_cell(
    cx: &Cx,
    cell: &SCell,
    level: usize,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SCell>> {
    let data = cell.data();
    let Some(new_content) = walk_blocks(&data.content, level)? else {
        return Ok(None);
    };
    Ok(Some(SCell::new(
        cx,
        SCellData {
            attr: data.attr.clone(),
            align: data.align,
            row_span: data.row_span,
            col_span: data.col_span,
            content: new_content,
        },
    )?))
}

fn walk_row(
    cx: &Cx,
    row: &SRow,
    level: usize,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SRow>> {
    let data = row.data();
    let Some(new_cells) = walk_vec(&data.cells, |cell| walk_cell(cx, cell, level, walk_blocks))?
    else {
        return Ok(None);
    };
    Ok(Some(SRow::new(
        cx,
        SRowData {
            attr: data.attr.clone(),
            cells: new_cells,
        },
    )?))
}

fn walk_table_head(
    cx: &Cx,
    head: &STableHead,
    level: usize,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<STableHead>> {
    let data = head.data();
    let Some(new_rows) = walk_vec(&data.rows, |row| walk_row(cx, row, level, walk_blocks))? else {
        return Ok(None);
    };
    Ok(Some(STableHead::new(
        cx,
        STableSectionData {
            attr: data.attr.clone(),
            rows: new_rows,
        },
    )?))
}

fn walk_table_foot(
    cx: &Cx,
    foot: &STableFoot,
    level: usize,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<STableFoot>> {
    let data = foot.data();
    let Some(new_rows) = walk_vec(&data.rows, |row| walk_row(cx, row, level, walk_blocks))? else {
        return Ok(None);
    };
    Ok(Some(STableFoot::new(
        cx,
        STableSectionData {
            attr: data.attr.clone(),
            rows: new_rows,
        },
    )?))
}

fn walk_table_body(
    cx: &Cx,
    body: &STableBody,
    level: usize,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<STableBody>> {
    let data = body.data();
    let new_head = walk_vec(&data.head, |row| walk_row(cx, row, level, walk_blocks))?;
    let new_body = walk_vec(&data.body, |row| walk_row(cx, row, level, walk_blocks))?;
    if new_head.is_none() && new_body.is_none() {
        return Ok(None);
    }
    Ok(Some(STableBody::new(
        cx,
        STableBodyData {
            attr: data.attr.clone(),
            row_head_columns: data.row_head_columns,
            head: new_head.unwrap_or_else(|| data.head.clone()),
            body: new_body.unwrap_or_else(|| data.body.clone()),
        },
    )?))
}

fn walk_inline_children(
    cx: &Cx,
    inline: &SInline,
    child_level: usize,
    walk_inlines: WalkInlinesFn<'_>,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SInline>> {
    let kind = match inline.kind() {
        SInlineKind::Emph(c) => walk_inlines(c, child_level)?.map(SInlineKind::Emph),
        SInlineKind::Underline(c) => walk_inlines(c, child_level)?.map(SInlineKind::Underline),
        SInlineKind::Strong(c) => walk_inlines(c, child_level)?.map(SInlineKind::Strong),
        SInlineKind::Strikeout(c) => walk_inlines(c, child_level)?.map(SInlineKind::Strikeout),
        SInlineKind::Superscript(c) => walk_inlines(c, child_level)?.map(SInlineKind::Superscript),
        SInlineKind::Subscript(c) => walk_inlines(c, child_level)?.map(SInlineKind::Subscript),
        SInlineKind::SmallCaps(c) => walk_inlines(c, child_level)?.map(SInlineKind::SmallCaps),
        SInlineKind::Quoted(q, c) => {
            walk_inlines(c, child_level)?.map(|c| SInlineKind::Quoted(*q, c))
        }
        SInlineKind::Link(a, c, t) => {
            walk_inlines(c, child_level)?.map(|c| SInlineKind::Link(a.clone(), c, t.clone()))
        }
        SInlineKind::Image(a, c, t) => {
            walk_inlines(c, child_level)?.map(|c| SInlineKind::Image(a.clone(), c, t.clone()))
        }
        SInlineKind::Span(a, c) => {
            walk_inlines(c, child_level)?.map(|c| SInlineKind::Span(a.clone(), c))
        }
        SInlineKind::Cite(citations, content) => {
            let new_cits = walk_vec(citations, |cit| {
                walk_citation(cx, cit, child_level, walk_inlines)
            })?;
            let new_content = walk_inlines(content, child_level)?;
            if new_cits.is_none() && new_content.is_none() {
                None
            } else {
                Some(SInlineKind::Cite(
                    new_cits.unwrap_or_else(|| citations.clone()),
                    new_content.unwrap_or_else(|| content.clone()),
                ))
            }
        }
        SInlineKind::Note(blocks) => walk_blocks(blocks, child_level)?.map(SInlineKind::Note),
        SInlineKind::Str(_)
        | SInlineKind::Code(..)
        | SInlineKind::Space
        | SInlineKind::SoftBreak
        | SInlineKind::LineBreak
        | SInlineKind::Math(..)
        | SInlineKind::RawInline(..) => None,
    };
    match kind {
        Some(kind) => Ok(Some(SInline::new(cx, kind)?)),
        None => Ok(None),
    }
}

fn walk_block_children(
    cx: &Cx,
    block: &SBlock,
    child_level: usize,
    walk_inlines: WalkInlinesFn<'_>,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SBlock>> {
    let kind = match block.kind() {
        SBlockKind::Plain(c) => walk_inlines(c, child_level)?.map(SBlockKind::Plain),
        SBlockKind::Para(c) => walk_inlines(c, child_level)?.map(SBlockKind::Para),
        SBlockKind::Header(l, a, c) => {
            walk_inlines(c, child_level)?.map(|c| SBlockKind::Header(*l, a.clone(), c))
        }
        SBlockKind::LineBlock(lines) => {
            walk_vec(lines, |line| walk_inlines(line, child_level))?.map(SBlockKind::LineBlock)
        }
        SBlockKind::BlockQuote(c) => walk_blocks(c, child_level)?.map(SBlockKind::BlockQuote),
        SBlockKind::Div(a, c) => {
            walk_blocks(c, child_level)?.map(|c| SBlockKind::Div(a.clone(), c))
        }
        SBlockKind::BulletList(items) => {
            walk_vec(items, |item| walk_blocks(item, child_level))?.map(SBlockKind::BulletList)
        }
        SBlockKind::OrderedList(la, items) => {
            walk_vec(items, |item| walk_blocks(item, child_level))?
                .map(|items| SBlockKind::OrderedList(*la, items))
        }
        SBlockKind::DefinitionList(items) => walk_vec(items, |(term, defs)| {
            let new_term = walk_inlines(term, child_level)?;
            let new_defs = walk_vec(defs, |def| walk_blocks(def, child_level))?;
            if new_term.is_none() && new_defs.is_none() {
                return Ok(None);
            }
            Ok(Some((
                new_term.unwrap_or_else(|| term.clone()),
                new_defs.unwrap_or_else(|| defs.clone()),
            )))
        })?
        .map(SBlockKind::DefinitionList),
        SBlockKind::Table(table) => {
            let new_caption =
                walk_caption(cx, &table.caption, child_level, walk_inlines, walk_blocks)?;
            let new_head = walk_table_head(cx, &table.head, child_level, walk_blocks)?;
            let new_bodies = walk_vec(&table.bodies, |body| {
                walk_table_body(cx, body, child_level, walk_blocks)
            })?;
            let new_foot = walk_table_foot(cx, &table.foot, child_level, walk_blocks)?;
            if new_caption.is_none()
                && new_head.is_none()
                && new_bodies.is_none()
                && new_foot.is_none()
            {
                None
            } else {
                Some(SBlockKind::Table(Box::new(STable {
                    attr: table.attr.clone(),
                    caption: new_caption.unwrap_or_else(|| table.caption.clone()),
                    col_specs: table.col_specs.clone(),
                    head: new_head.unwrap_or_else(|| table.head.clone()),
                    bodies: new_bodies.unwrap_or_else(|| table.bodies.clone()),
                    foot: new_foot.unwrap_or_else(|| table.foot.clone()),
                })))
            }
        }
        SBlockKind::Figure(attr, caption, content) => {
            let new_caption = walk_caption(cx, caption, child_level, walk_inlines, walk_blocks)?;
            let new_content = walk_blocks(content, child_level)?;
            if new_caption.is_none() && new_content.is_none() {
                None
            } else {
                Some(SBlockKind::Figure(
                    attr.clone(),
                    new_caption.unwrap_or_else(|| caption.clone()),
                    new_content.unwrap_or_else(|| content.clone()),
                ))
            }
        }
        SBlockKind::CodeBlock(..) | SBlockKind::RawBlock(..) | SBlockKind::HorizontalRule => None,
    };
    match kind {
        Some(kind) => Ok(Some(SBlock::new(cx, kind)?)),
        None => Ok(None),
    }
}

/// One pass of a typewise walk over an inline list at `level`: first the
/// children of each element, then the element callback, then `Inlines`.
fn bottom_up_inlines(
    cx: &Cx,
    filter: &Filter,
    pass: Pass,
    items: &[SInline],
    level: usize,
) -> Peek<Option<Vec<SInline>>> {
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    let mut out: Option<Vec<SInline>> = None;
    for (idx, inline) in items.iter().enumerate() {
        let walked = walk_inline_children(
            cx,
            inline,
            level + 1,
            &mut |c, l| bottom_up_inlines(cx, filter, pass, c, l),
            &mut |c, l| bottom_up_blocks(cx, filter, pass, c, l),
        )?;
        let current = walked.as_ref().unwrap_or(inline);
        let callback = match pass {
            Pass::InlineElements => filter.for_inline(current),
            _ => None,
        };
        match callback {
            Some(function) => match splice_inline(cx, function, current)?.0 {
                SpliceResult::Unchanged => {
                    if let Some(changed) = walked {
                        let vec = out.get_or_insert_with(|| {
                            let mut v = Vec::with_capacity(items.len());
                            v.extend_from_slice(&items[..idx]);
                            v
                        });
                        vec.push(changed);
                    } else if let Some(vec) = out.as_mut() {
                        vec.push(inline.clone());
                    }
                }
                SpliceResult::Replaced(new) => {
                    check_inlines_at(cx, &new, level)?;
                    let vec = out.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(items.len());
                        v.extend_from_slice(&items[..idx]);
                        v
                    });
                    vec.extend(new);
                }
            },
            None => {
                if let Some(changed) = walked {
                    let vec = out.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(items.len());
                        v.extend_from_slice(&items[..idx]);
                        v
                    });
                    vec.push(changed);
                } else if let Some(vec) = out.as_mut() {
                    vec.push(inline.clone());
                }
            }
        }
    }
    if pass == Pass::InlineLists
        && let Some(function) = filter.function("Inlines")
    {
        let slice = out.as_deref().unwrap_or(items);
        if let (Some(replaced), _) = apply_to_inlines(cx, function, slice, level)? {
            out = Some(replaced);
        }
    }
    Ok(out)
}

/// One pass of a typewise walk over a block list at `level`: first the
/// children of each element, then the element callback, then `Blocks`.
fn bottom_up_blocks(
    cx: &Cx,
    filter: &Filter,
    pass: Pass,
    items: &[SBlock],
    level: usize,
) -> Peek<Option<Vec<SBlock>>> {
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    let mut out: Option<Vec<SBlock>> = None;
    for (idx, block) in items.iter().enumerate() {
        let walked = walk_block_children(
            cx,
            block,
            level + 1,
            &mut |c, l| bottom_up_inlines(cx, filter, pass, c, l),
            &mut |c, l| bottom_up_blocks(cx, filter, pass, c, l),
        )?;
        let current = walked.as_ref().unwrap_or(block);
        let callback = match pass {
            Pass::BlockElements => filter.for_block(current),
            _ => None,
        };
        match callback {
            Some(function) => match splice_block(cx, function, current)?.0 {
                SpliceResult::Unchanged => {
                    if let Some(changed) = walked {
                        let vec = out.get_or_insert_with(|| {
                            let mut v = Vec::with_capacity(items.len());
                            v.extend_from_slice(&items[..idx]);
                            v
                        });
                        vec.push(changed);
                    } else if let Some(vec) = out.as_mut() {
                        vec.push(block.clone());
                    }
                }
                SpliceResult::Replaced(new) => {
                    check_blocks_at(cx, &new, level)?;
                    let vec = out.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(items.len());
                        v.extend_from_slice(&items[..idx]);
                        v
                    });
                    vec.extend(new);
                }
            },
            None => {
                if let Some(changed) = walked {
                    let vec = out.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(items.len());
                        v.extend_from_slice(&items[..idx]);
                        v
                    });
                    vec.push(changed);
                } else if let Some(vec) = out.as_mut() {
                    vec.push(block.clone());
                }
            }
        }
    }
    if pass == Pass::BlockLists
        && let Some(function) = filter.function("Blocks")
    {
        let slice = out.as_deref().unwrap_or(items);
        if let (Some(replaced), _) = apply_to_blocks(cx, function, slice, level)? {
            out = Some(replaced);
        }
    }
    Ok(out)
}

/// A topdown walk over an inline list at `level`: `Inlines`, then for each
/// element its callback and the walk of its children.
fn top_down_inlines(
    cx: &Cx,
    filter: &Filter,
    items: &[SInline],
    level: usize,
) -> Peek<Option<Vec<SInline>>> {
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    let mut replaced_list: Option<Vec<SInline>> = None;
    if let Some(function) = filter.function("Inlines") {
        let (replaced, descend) = apply_to_inlines(cx, function, items, level)?;
        if !descend {
            return Ok(replaced);
        }
        replaced_list = replaced;
    }
    let active = replaced_list.as_deref().unwrap_or(items);
    let mut out: Option<Vec<SInline>> = None;
    for (idx, inline) in active.iter().enumerate() {
        let (spliced, descend) = match filter.for_inline(inline) {
            Some(function) => splice_inline(cx, function, inline)?,
            None => (SpliceResult::Unchanged, true),
        };
        match spliced {
            SpliceResult::Unchanged => {
                let walked = if descend {
                    walk_inline_children(
                        cx,
                        inline,
                        level + 1,
                        &mut |c, l| top_down_inlines(cx, filter, c, l),
                        &mut |c, l| top_down_blocks(cx, filter, c, l),
                    )?
                } else {
                    None
                };
                if let Some(changed) = walked {
                    check_inline_at(cx, &changed, level)?;
                    let vec = out.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(active.len());
                        v.extend_from_slice(&active[..idx]);
                        v
                    });
                    vec.push(changed);
                } else if let Some(vec) = out.as_mut() {
                    vec.push(inline.clone());
                }
            }
            SpliceResult::Replaced(mut new) => {
                if descend {
                    for item in &mut new {
                        if let Some(changed) = walk_inline_children(
                            cx,
                            item,
                            level + 1,
                            &mut |c, l| top_down_inlines(cx, filter, c, l),
                            &mut |c, l| top_down_blocks(cx, filter, c, l),
                        )? {
                            *item = changed;
                        }
                    }
                }
                check_inlines_at(cx, &new, level)?;
                let vec = out.get_or_insert_with(|| {
                    let mut v = Vec::with_capacity(active.len());
                    v.extend_from_slice(&active[..idx]);
                    v
                });
                vec.extend(new);
            }
        }
    }
    Ok(out.or(replaced_list))
}

/// A topdown walk over a block list at `level`: `Blocks`, then for each
/// element its callback and the walk of its children.
fn top_down_blocks(
    cx: &Cx,
    filter: &Filter,
    items: &[SBlock],
    level: usize,
) -> Peek<Option<Vec<SBlock>>> {
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    let mut replaced_list: Option<Vec<SBlock>> = None;
    if let Some(function) = filter.function("Blocks") {
        let (replaced, descend) = apply_to_blocks(cx, function, items, level)?;
        if !descend {
            return Ok(replaced);
        }
        replaced_list = replaced;
    }
    let active = replaced_list.as_deref().unwrap_or(items);
    let mut out: Option<Vec<SBlock>> = None;
    for (idx, block) in active.iter().enumerate() {
        let (spliced, descend) = match filter.for_block(block) {
            Some(function) => splice_block(cx, function, block)?,
            None => (SpliceResult::Unchanged, true),
        };
        match spliced {
            SpliceResult::Unchanged => {
                let walked = if descend {
                    walk_block_children(
                        cx,
                        block,
                        level + 1,
                        &mut |c, l| top_down_inlines(cx, filter, c, l),
                        &mut |c, l| top_down_blocks(cx, filter, c, l),
                    )?
                } else {
                    None
                };
                if let Some(changed) = walked {
                    check_block_at(cx, &changed, level)?;
                    let vec = out.get_or_insert_with(|| {
                        let mut v = Vec::with_capacity(active.len());
                        v.extend_from_slice(&active[..idx]);
                        v
                    });
                    vec.push(changed);
                } else if let Some(vec) = out.as_mut() {
                    vec.push(block.clone());
                }
            }
            SpliceResult::Replaced(mut new) => {
                if descend {
                    for item in &mut new {
                        if let Some(changed) = walk_block_children(
                            cx,
                            item,
                            level + 1,
                            &mut |c, l| top_down_inlines(cx, filter, c, l),
                            &mut |c, l| top_down_blocks(cx, filter, c, l),
                        )? {
                            *item = changed;
                        }
                    }
                }
                check_blocks_at(cx, &new, level)?;
                let vec = out.get_or_insert_with(|| {
                    let mut v = Vec::with_capacity(active.len());
                    v.extend_from_slice(&active[..idx]);
                    v
                });
                vec.extend(new);
            }
        }
    }
    Ok(out.or(replaced_list))
}

/// Walks the lists of a shared metadata value, returning `Some` only when changed.
fn walk_meta_value(
    cx: &Cx,
    value: &SMetaValue,
    level: usize,
    walk_inlines: WalkInlinesFn<'_>,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SMetaValue>> {
    if level > cx.max_depth {
        return Err(depth_error(cx));
    }
    match value {
        SMetaValue::MetaMap(map) => {
            let mut out: Option<std::collections::BTreeMap<weavon_ast::Text, SMetaValue>> = None;
            for (k, v) in map {
                if let Some(changed) = walk_meta_value(cx, v, level + 1, walk_inlines, walk_blocks)?
                {
                    let new_map = out.get_or_insert_with(|| map.clone());
                    new_map.insert(k.clone(), changed);
                }
            }
            Ok(out.map(SMetaValue::MetaMap))
        }
        SMetaValue::MetaList(items) => Ok(walk_vec(items, |item| {
            walk_meta_value(cx, item, level + 1, walk_inlines, walk_blocks)
        })?
        .map(SMetaValue::MetaList)),
        SMetaValue::MetaInlines(items) => {
            Ok(walk_inlines(items, level)?.map(SMetaValue::MetaInlines))
        }
        SMetaValue::MetaBlocks(items) => Ok(walk_blocks(items, level)?.map(SMetaValue::MetaBlocks)),
        SMetaValue::MetaBool(_) | SMetaValue::MetaString(_) => Ok(None),
    }
}

fn walk_smeta(
    cx: &Cx,
    meta: &SMeta,
    walk_inlines: WalkInlinesFn<'_>,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<Option<SMeta>> {
    if meta.0.is_empty() {
        return Ok(None);
    }
    let mut out: Option<std::collections::BTreeMap<weavon_ast::Text, SMetaValue>> = None;
    for (k, v) in &meta.0 {
        if let Some(changed) = walk_meta_value(cx, v, 1, walk_inlines, walk_blocks)? {
            let new_map = out.get_or_insert_with(|| meta.0.clone());
            new_map.insert(k.clone(), changed);
        }
    }
    Ok(out.map(SMeta))
}

fn walk_subject_once(
    cx: &Cx,
    subject: &mut Subject,
    walk_inlines: WalkInlinesFn<'_>,
    walk_blocks: WalkBlocksFn<'_>,
) -> Peek<()> {
    match subject {
        Subject::Inline(inline) => {
            if let Some(changed) = walk_inline_children(cx, inline, 2, walk_inlines, walk_blocks)? {
                **inline = changed;
            }
        }
        Subject::Block(block) => {
            if let Some(changed) = walk_block_children(cx, block, 2, walk_inlines, walk_blocks)? {
                **block = changed;
            }
        }
        Subject::Inlines(items) => {
            if let Some(changed) = walk_inlines(items, 1)? {
                **items = changed;
            }
        }
        Subject::Blocks(items) => {
            if let Some(changed) = walk_blocks(items, 1)? {
                **items = changed;
            }
        }
        Subject::Cell(cell) => {
            if let Some(changed) = walk_cell(cx, cell, 1, walk_blocks)? {
                **cell = changed;
            }
        }
        Subject::Row(row) => {
            if let Some(changed) = walk_row(cx, row, 1, walk_blocks)? {
                **row = changed;
            }
        }
    }
    Ok(())
}

/// Applies a filter to the inlines and the blocks of a subject, but not to
/// the subject itself.
pub(crate) fn walk_blocks_and_inlines(cx: &Cx, filter: &Filter, mut subject: Subject) -> Peek<()> {
    match filter.order {
        Order::Topdown => walk_subject_once(
            cx,
            &mut subject,
            &mut |c, l| top_down_inlines(cx, filter, c, l),
            &mut |c, l| top_down_blocks(cx, filter, c, l),
        ),
        Order::Typewise => {
            for pass in PASSES.into_iter().filter(|pass| filter.runs(*pass)) {
                walk_subject_once(
                    cx,
                    &mut subject,
                    &mut |c, l| bottom_up_inlines(cx, filter, pass, c, l),
                    &mut |c, l| bottom_up_blocks(cx, filter, pass, c, l),
                )?;
            }
            Ok(())
        }
    }
}

/// Applies the function `Meta` of a filter.
fn apply_meta(cx: &Cx, filter: &Filter, doc: &mut SPandoc) -> Peek<()> {
    if let Some(function) = filter.function("Meta") {
        let (result, _) = call(cx, function, push::smeta(cx.lua, &doc.data().meta)?)?;
        if !result.is_nil() {
            let meta = cx.smeta(&result)?;
            check_smeta(cx, &meta)?;
            *doc = SPandoc::new(
                cx,
                SPandocData {
                    meta,
                    blocks: doc.data().blocks.clone(),
                },
            )?;
        }
    }
    Ok(())
}

/// Applies the function `Pandoc` of a filter.
fn apply_pandoc(cx: &Cx, filter: &Filter, doc: &mut SPandoc) -> Peek<()> {
    if let Some(function) = filter.function("Pandoc") {
        let (result, _) = call(cx, function, push::spandoc(cx.lua, doc)?)?;
        if !result.is_nil()
            && !is_unchanged_userdata(
                &result,
                |node| matches!(node, Node::Pandoc(inner) if inner.ptr_eq(doc)),
            )
        {
            let new = cx.spandoc(&result)?;
            check_spandoc(cx, &new)?;
            *doc = new;
        }
    }
    Ok(())
}

/// Applies a filter to a whole shared document: the walk of the metadata and
/// the blocks, and the functions `Meta` and `Pandoc`.
pub(crate) fn apply_fully(cx: &Cx, filter: &Filter, doc: &mut SPandoc) -> Peek<()> {
    match filter.order {
        Order::Topdown => {
            apply_pandoc(cx, filter, doc)?;
            apply_meta(cx, filter, doc)?;
            let new_meta = walk_smeta(
                cx,
                &doc.data().meta,
                &mut |c, l| top_down_inlines(cx, filter, c, l),
                &mut |c, l| top_down_blocks(cx, filter, c, l),
            )?;
            let new_blocks = top_down_blocks(cx, filter, &doc.data().blocks, 1)?;
            if new_meta.is_some() || new_blocks.is_some() {
                *doc = SPandoc::new(
                    cx,
                    SPandocData {
                        meta: new_meta.unwrap_or_else(|| doc.data().meta.clone()),
                        blocks: new_blocks.unwrap_or_else(|| doc.data().blocks.clone()),
                    },
                )?;
            }
        }
        Order::Typewise => {
            for pass in PASSES.into_iter().filter(|pass| filter.runs(*pass)) {
                let new_meta = walk_smeta(
                    cx,
                    &doc.data().meta,
                    &mut |c, l| bottom_up_inlines(cx, filter, pass, c, l),
                    &mut |c, l| bottom_up_blocks(cx, filter, pass, c, l),
                )?;
                let new_blocks = bottom_up_blocks(cx, filter, pass, &doc.data().blocks, 1)?;
                if new_meta.is_some() || new_blocks.is_some() {
                    *doc = SPandoc::new(
                        cx,
                        SPandocData {
                            meta: new_meta.unwrap_or_else(|| doc.data().meta.clone()),
                            blocks: new_blocks.unwrap_or_else(|| doc.data().blocks.clone()),
                        },
                    )?;
                }
            }
            apply_meta(cx, filter, doc)?;
            apply_pandoc(cx, filter, doc)?;
        }
    }
    Ok(())
}
