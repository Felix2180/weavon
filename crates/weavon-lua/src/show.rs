//! The text of `tostring` for an object: the form of the Haskell function
//! `show`, which Pandoc gives.
//!
//! The crate `weavon-native` shows an inline and a block. Each other type
//! is shown inside an element that holds it, and the text of the element
//! around it is removed.

use weavon_ast::{
    Attr, Block, Caption, Cell, Citation, Inline, Meta, MetaValue, Pandoc, Row, Table, TableBody,
    TableFoot, TableHead,
};
use weavon_native::{show_block, show_inline};

use crate::object::Node;

/// Returns the part of `text` between a prefix and a suffix.
fn between(text: &str, prefix: &str, suffix: &str) -> String {
    text.strip_prefix(prefix)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or(text)
        .to_string()
}

pub(crate) fn show_text(text: &str, max_depth: usize) -> String {
    between(
        &show_inline(&Inline::Str(text.to_string().into()), max_depth),
        "Str ",
        "",
    )
}

fn show_attr(attr: &Attr, max_depth: usize) -> String {
    let code = Inline::code(attr.clone(), weavon_ast::Text::default());
    between(&show_inline(&code, max_depth), "Code ", " \"\"")
}

/// Shows a list of inlines.
pub(crate) fn show_inlines(inlines: &[Inline], max_depth: usize) -> String {
    let items: Vec<String> = inlines
        .iter()
        .map(|x| show_inline(x, max_depth).into_string())
        .collect();
    format!("[{}]", items.join(","))
}

/// Shows a list of blocks.
pub(crate) fn show_blocks(blocks: &[Block], max_depth: usize) -> String {
    let items: Vec<String> = blocks
        .iter()
        .map(|x| show_block(x, max_depth).into_string())
        .collect();
    format!("[{}]", items.join(","))
}

fn show_table(table: Table, max_depth: usize) -> String {
    (show_block(&Block::Table(Box::new(table)), max_depth)).into_string()
}

const TABLE_START: &str = "Table (\"\",[],[]) (Caption Nothing []) [] (";
const EMPTY_HEAD: &str = "TableHead (\"\",[],[]) []";
const EMPTY_FOOT: &str = "TableFoot (\"\",[],[]) []";

fn show_head(head: &TableHead, max_depth: usize) -> String {
    let table = Table {
        head: head.clone(),
        ..Table::default()
    };
    between(
        &show_table(table, max_depth),
        TABLE_START,
        &format!(") [] ({EMPTY_FOOT})"),
    )
}

fn show_foot(foot: &TableFoot, max_depth: usize) -> String {
    let table = Table {
        foot: foot.clone(),
        ..Table::default()
    };
    between(
        &show_table(table, max_depth),
        &format!("{TABLE_START}{EMPTY_HEAD}) [] ("),
        ")",
    )
}

fn show_body(body: &TableBody, max_depth: usize) -> String {
    let table = Table {
        bodies: vec![body.clone()],
        ..Table::default()
    };
    between(
        &show_table(table, max_depth),
        &format!("{TABLE_START}{EMPTY_HEAD}) ["),
        &format!("] ({EMPTY_FOOT})"),
    )
}

fn show_row(row: &Row, max_depth: usize) -> String {
    let head = TableHead {
        attr: Attr::default(),
        rows: vec![row.clone()],
    };
    between(
        &show_head(&head, max_depth),
        "TableHead (\"\",[],[]) [",
        "]",
    )
}

fn show_cell(cell: &Cell, max_depth: usize) -> String {
    let row = Row {
        attr: Attr::default(),
        cells: vec![cell.clone()],
    };
    between(&show_row(&row, max_depth), "Row (\"\",[],[]) [", "]")
}

fn show_citation(citation: &Citation, max_depth: usize) -> String {
    let cite = Inline::cite(vec![citation.clone()], Vec::new());
    between(&show_inline(&cite, max_depth), "Cite [", "] []")
}

fn show_caption(caption: &Caption, max_depth: usize) -> String {
    let figure = Block::figure(Attr::default(), caption.clone(), Vec::new());
    between(
        &show_block(&figure, max_depth),
        "Figure (\"\",[],[]) (",
        ") []",
    )
}

fn show_meta_value(value: &MetaValue, max_depth: usize, depth: usize) -> String {
    if depth > max_depth {
        return "...".to_string();
    }
    match value {
        MetaValue::MetaMap(map) => {
            let items: Vec<String> = map
                .iter()
                .map(|(key, item)| {
                    format!(
                        "({},{})",
                        show_text(key, max_depth),
                        show_meta_value(item, max_depth, depth + 1)
                    )
                })
                .collect();
            format!("MetaMap (fromList [{}])", items.join(","))
        }
        MetaValue::MetaList(list) => {
            let items: Vec<String> = list
                .iter()
                .map(|item| show_meta_value(item, max_depth, depth + 1))
                .collect();
            format!("MetaList [{}]", items.join(","))
        }
        MetaValue::MetaBool(true) => "MetaBool True".to_string(),
        MetaValue::MetaBool(false) => "MetaBool False".to_string(),
        MetaValue::MetaString(text) => format!("MetaString {}", show_text(text, max_depth)),
        MetaValue::MetaInlines(inlines) => {
            format!("MetaInlines {}", show_inlines(inlines, max_depth))
        }
        MetaValue::MetaBlocks(blocks) => format!("MetaBlocks {}", show_blocks(blocks, max_depth)),
    }
}

fn show_meta(meta: &Meta, max_depth: usize) -> String {
    let items: Vec<String> = meta
        .0
        .iter()
        .map(|(key, item)| {
            format!(
                "({},{})",
                show_text(key, max_depth),
                show_meta_value(item, max_depth, 1)
            )
        })
        .collect();
    format!("Meta {{unMeta = fromList [{}]}}", items.join(","))
}

fn show_pandoc(doc: &Pandoc, max_depth: usize) -> String {
    format!(
        "Pandoc ({}) {}",
        show_meta(&doc.meta, max_depth),
        show_blocks(&doc.blocks, max_depth)
    )
}

/// Shows a `Version` value as `a.b.c`.
pub(crate) fn show_version(parts: &[i64]) -> String {
    let parts: Vec<String> = parts.iter().map(i64::to_string).collect();
    parts.join(".")
}

/// The stack that the text of one level of an element can need. It is more
/// than three times the largest need that a probe measured, for nested
/// tables, in each kind of build.
const LEVEL_STACK: usize = if cfg!(debug_assertions) {
    32 << 10
} else {
    8 << 10
};

/// Gives the text of `value` with `show`. When the stack of the thread is
/// short for `max_depth` levels, `show` runs on a new thread with a stack
/// that is large enough.
fn on_enough_stack<T: Sync>(
    value: &T,
    max_depth: usize,
    show: fn(&T, usize) -> String,
) -> mlua::Result<String> {
    let need = max_depth.saturating_add(8).saturating_mul(LEVEL_STACK);
    if crate::bridge::stack_left() > need {
        return Ok(show(value, max_depth));
    }
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .stack_size(need)
            .spawn_scoped(scope, || show(value, max_depth))
            .map_err(|_| mlua::Error::runtime("C stack overflow"))?;
        thread
            .join()
            .map_err(|panic| std::panic::resume_unwind(panic))
    })
}

/// Shows the value of an object. `ListAttributes` has no such text in
/// Pandoc, so its result is `None`.
pub(crate) fn show_node(node: &Node, max_depth: usize) -> mlua::Result<Option<String>> {
    let text = match node {
        Node::Inline(inline) => on_enough_stack(&inline.to_ast(), max_depth, |inline, depth| {
            show_inline(inline, depth).into_string()
        })?,
        Node::Block(block) => on_enough_stack(&block.to_ast(), max_depth, |block, depth| {
            show_block(block, depth).into_string()
        })?,
        Node::Pandoc(doc) => on_enough_stack(&doc.to_ast(), max_depth, show_pandoc)?,
        Node::Attr(attr) => show_attr(attr.get(), max_depth),
        Node::AttributeList(pairs) => {
            let attr = Attr::new("", Vec::new(), pairs.get().to_vec());
            between(&show_attr(&attr, max_depth), "(\"\",[],", ")")
        }
        Node::Citation(citation) => on_enough_stack(&citation.to_ast(), max_depth, show_citation)?,
        Node::ListAttributes(_) => return Ok(None),
        Node::Cell(cell) => on_enough_stack(&cell.to_ast(), max_depth, show_cell)?,
        Node::Row(row) => on_enough_stack(&row.to_ast(), max_depth, show_row)?,
        Node::TableHead(head) => on_enough_stack(&head.to_ast(), max_depth, show_head)?,
        Node::TableFoot(foot) => on_enough_stack(&foot.to_ast(), max_depth, show_foot)?,
        Node::TableBody(body) => on_enough_stack(&body.to_ast(), max_depth, show_body)?,
        Node::Caption(caption) => on_enough_stack(&caption.to_ast(), max_depth, show_caption)?,
        Node::Version(parts) => show_version(parts.get()),
    };
    Ok(Some(text))
}
