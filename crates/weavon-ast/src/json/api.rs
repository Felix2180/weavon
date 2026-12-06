//! The `pandoc-api-version` of a JSON document, and the read of documents
//! that older versions of `pandoc-types` wrote.
//!
//! [`from_json`](super::from_json) accepts each version with the same major
//! and minor number as [`API_VERSION`] (1.23), as Pandoc does. A JSON filter
//! that uses an older library can write version 1.22. That version has no
//! `Figure` block, and it has a `Null` block. [`from_json_compat`] reads it.

use std::collections::BTreeMap;

use super::{
    JsonError, JsonValue, from_json_with_limit, parse_value, value_to_json, write_escaped_str,
};
use crate::{
    API_VERSION, Attr, Block, Caption, Cell, Citation, Inline, MetaValue, Pandoc, Row, Table,
    TableBody, Target, Text,
};

/// The legacy `pandoc-api-version` written for Pandoc 2 JSON filters
/// (`--filter-api=1.22`).
pub const LEGACY_API_VERSION_1_22: [i64; 4] = [1, 22, 2, 1];

/// The relation of a `pandoc-api-version` to the version of this crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiCompatibility {
    /// The same major and minor version: 1.23.
    Current,
    /// Version 1.22, which [`from_json_compat`] reads. The list is the
    /// version of the document.
    Legacy(Vec<i64>),
    /// Another version. The list is the version of the document.
    Unsupported(Vec<i64>),
    /// The version is not a non-empty list of integers, for example `null`
    /// or `"1.22"`. The text is the value as compact JSON.
    Malformed(String),
    /// The document has no version, or the text is not a JSON object.
    Missing,
}

/// Returns the relation of the `pandoc-api-version` of a JSON document to
/// [`API_VERSION`].
pub fn api_compatibility(text: &str, max_depth: usize) -> ApiCompatibility {
    let Ok(tape) = parse_value(text, max_depth) else {
        return ApiCompatibility::Missing;
    };
    let Some(value) = tape.root().lookup("pandoc-api-version") else {
        return ApiCompatibility::Missing;
    };
    let version: Option<Vec<i64>> = value
        .is_array()
        .then(|| {
            value
                .items()
                .map(|item| item.as_number_str()?.parse::<i64>().ok())
                .collect()
        })
        .flatten();
    match version {
        None => ApiCompatibility::Malformed(value.to_compact_json()),
        Some(version) if version.is_empty() => ApiCompatibility::Malformed(value.to_compact_json()),
        Some(version) if version.len() >= 2 && version[..2] == API_VERSION[..2] => {
            ApiCompatibility::Current
        }
        Some(version) if version.starts_with(&[1, 22]) => ApiCompatibility::Legacy(version),
        Some(version) => ApiCompatibility::Unsupported(version),
    }
}

/// Returns a version as dotted text, for example `1.23.1.2`.
pub fn show_version(version: &[i64]) -> String {
    let parts: Vec<String> = version.iter().map(i64::to_string).collect();
    parts.join(".")
}

/// Reads a document of version 1.23 or 1.22.
///
/// A document of version 1.22 changes to the form of version 1.23:
///
/// - A `Null` block goes away; version 1.23 has no `Null` block.
/// - A paragraph with only an image whose title starts with `fig:` (an
///   implicit figure of Pandoc 2) becomes a `Figure` block, as Pandoc 3
///   reads the same Markdown. The identifier of the image and its
///   `latex-placement` attribute move to the figure, the description
///   becomes the caption, and the title loses the `fig:` prefix. An `alt`
///   attribute becomes the description of the image.
///
/// The image keeps a copy of the caption, so an image in a note in the
/// caption of an image doubles at each level. The copies can add at most
/// one node for each byte of `text`; more copies give an error.
///
/// A document of another version gives the error of [`from_json`](super::from_json).
pub fn from_json_compat(text: &str, max_depth: usize) -> Result<Pandoc, JsonError> {
    if !matches!(
        api_compatibility(text, max_depth),
        ApiCompatibility::Legacy(_)
    ) {
        return from_json_with_limit(text, max_depth);
    }
    let tape = parse_value(text, max_depth)?;
    let mut out = String::with_capacity(text.len());
    upgrade(tape.root(), true, &mut out);
    let mut doc = from_json_with_limit(&out, max_depth)?;
    let mut budget = Some(text.len());
    crate::walk::walk_blocks_mut(&mut doc, |block| upgrade_figure(block, &mut budget));
    if budget.is_none() {
        return Err(JsonError::syntax(
            "The change of implicit figures to version 1.23 makes too many copies of \
             image captions."
                .to_owned(),
        ));
    }
    Ok(doc)
}

/// Writes a value as compact JSON without `Null` blocks. At the top level,
/// the version becomes [`API_VERSION`].
fn upgrade(value: JsonValue<'_>, top: bool, out: &mut String) {
    if value.is_object() {
        out.push('{');
        for (index, (key, item)) in value.entries().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_escaped_str(out, key);
            out.push(':');
            if top && key == "pandoc-api-version" {
                let parts: Vec<String> = API_VERSION.iter().map(i64::to_string).collect();
                out.push('[');
                out.push_str(&parts.join(","));
                out.push(']');
            } else {
                upgrade(item, false, out);
            }
        }
        out.push('}');
    } else if value.is_array() {
        out.push('[');
        let mut first = true;
        for item in value.items() {
            if is_null_block(item) {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            upgrade(item, false, out);
        }
        out.push(']');
    } else {
        out.push_str(&value.to_compact_json());
    }
}

/// Returns `true` for `{"t":"Null"}`, the empty block of version 1.22.
fn is_null_block(value: JsonValue<'_>) -> bool {
    value.is_object()
        && value.lookup("t").and_then(|tag| tag.as_str()) == Some("Null")
        && value.lookup("c").is_none()
}

/// Makes an implicit figure of Pandoc 2 a `Figure` block. A copy of the
/// caption uses its node count from `budget`; `None` means that the budget
/// is used up, and then no block changes.
fn upgrade_figure(block: &mut Block, budget: &mut Option<usize>) {
    let Block::Para(inlines) = block else {
        return;
    };
    let [Inline::Image(image)] = inlines.as_mut_slice() else {
        return;
    };
    let Some(remaining) = *budget else {
        return;
    };
    let Some(title) = image.2.title.strip_prefix("fig:") else {
        return;
    };
    let title = crate::Text::new(title);
    // The first `alt` value is the description of the image and the first
    // `latex-placement` value moves to the figure. Each copy of the two
    // keys leaves the image, as in the Markdown reader of Pandoc 3.13.
    let first = |attr: &Attr, key: &str| {
        attr.attributes
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    let alt = first(&image.0, "alt");
    if alt.is_none() {
        // The image gets a copy of the caption.
        match remaining.checked_sub(node_count(&image.1)) {
            Some(left) => *budget = Some(left),
            None => {
                *budget = None;
                return;
            }
        }
    }
    let (mut attr, caption, mut target) = std::mem::take(&mut **image);
    target.title = title;
    let id = std::mem::take(&mut attr.id);
    let description = alt.map_or_else(|| caption.clone(), |alt| words(&alt));
    let placement = first(&attr, "latex-placement").map(|v| ("latex-placement".into(), v));
    attr.attributes
        .retain(|(k, _)| k != "alt" && k != "latex-placement");
    let caption = Caption {
        short: None,
        long: if caption.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(caption)]
        },
    };
    *block = Block::Figure(Box::new((
        Attr::new(id, Vec::new(), placement.into_iter().collect()),
        caption,
        vec![Block::Plain(vec![Inline::image(attr, description, target)])],
    )));
}

/// Returns the number of blocks and inlines in `inlines`.
fn node_count(inlines: &Vec<Inline>) -> usize {
    struct Count(usize);
    impl crate::walk::Visitor for Count {
        fn inline(&mut self, _inline: &Inline) {
            self.0 += 1;
        }
        fn block(&mut self, _block: &Block) {
            self.0 += 1;
        }
    }
    let mut count = Count(0);
    crate::walk::query(inlines, &mut count);
    count.0
}

/// Splits `text` into words, with one space for each run of white space.
fn words(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (k, word) in text.split([' ', '\t', '\n', '\r']).enumerate() {
        if k > 0 && out.last() != Some(&Inline::Space) {
            out.push(Inline::Space);
        }
        if !word.is_empty() {
            out.push(Inline::Str(word.into()));
        }
    }
    out
}

/// Serializes `doc` as Pandoc JSON with `pandoc-api-version` 1.22.2.1
/// ([`LEGACY_API_VERSION_1_22`]), downgrading every `Block::Figure` across
/// the entire document tree so `"t":"Figure"` never appears at any depth.
///
/// - A simple single-image `Figure` (body of one `Plain` or `Para` containing
///   a single `Image`, no short caption, empty or single `Plain`/`Para` long
///   caption, and figure attributes holding no classes and at most `id` and
///   `latex-placement`) becomes an implicit figure `Para([Image(...)])` whose
///   target title is prefixed with `fig:`. This is the inverse of the 1.22
///   upgrade in [`from_json_compat`].
/// - Any other `Figure` becomes a `Div` preserving the figure attributes
///   (adding class `figure` when absent), containing the downgraded body
///   blocks followed by any downgraded caption blocks.
///
/// Uses an explicit heap stack with no call-stack recursion so deeply nested
/// trees cannot overflow the stack.
pub fn to_json_v1_22(doc: &Pandoc) -> String {
    if !contains_figure(doc) {
        let meta = value_to_json(&doc.meta);
        let blocks = value_to_json(&doc.blocks);
        let mut out = String::with_capacity(56 + meta.len() + blocks.len());
        out.push_str(r#"{"pandoc-api-version":[1,22,2,1],"meta":"#);
        out.push_str(&meta);
        out.push_str(r#","blocks":"#);
        out.push_str(&blocks);
        out.push('}');
        return out;
    }
    encode_v1_22(doc)
}

/// Returns `true` when any `Block::Figure` appears anywhere in `doc`.
fn contains_figure(doc: &Pandoc) -> bool {
    enum Scan<'a> {
        Meta(&'a MetaValue),
        Blocks(&'a [Block]),
        Inlines(&'a [Inline]),
    }

    let mut stack: Vec<Scan<'_>> = Vec::with_capacity(16);
    for value in doc.meta.0.values() {
        stack.push(Scan::Meta(value));
    }
    stack.push(Scan::Blocks(&doc.blocks));

    while let Some(item) = stack.pop() {
        match item {
            Scan::Meta(mv) => match mv {
                MetaValue::MetaMap(map) => stack.extend(map.values().map(Scan::Meta)),
                MetaValue::MetaList(list) => stack.extend(list.iter().map(Scan::Meta)),
                MetaValue::MetaInlines(inlines) => stack.push(Scan::Inlines(inlines)),
                MetaValue::MetaBlocks(blocks) => stack.push(Scan::Blocks(blocks)),
                MetaValue::MetaBool(_) | MetaValue::MetaString(_) => {}
            },
            Scan::Blocks(blocks) => {
                for block in blocks {
                    match block {
                        Block::Figure(_) => return true,
                        Block::Plain(inlines) | Block::Para(inlines) => {
                            stack.push(Scan::Inlines(inlines));
                        }
                        Block::LineBlock(lines) => {
                            stack.extend(lines.iter().map(|line| Scan::Inlines(line)));
                        }
                        Block::Header(b) => stack.push(Scan::Inlines(&b.2)),
                        Block::BlockQuote(inner) => stack.push(Scan::Blocks(inner)),
                        Block::OrderedList(b) => {
                            stack.extend(b.1.iter().map(|it| Scan::Blocks(it)));
                        }
                        Block::BulletList(items) => {
                            stack.extend(items.iter().map(|it| Scan::Blocks(it)));
                        }
                        Block::DefinitionList(items) => {
                            for (term, defs) in items {
                                stack.push(Scan::Inlines(term));
                                stack.extend(defs.iter().map(|d| Scan::Blocks(d)));
                            }
                        }
                        Block::Table(table) => {
                            if let Some(short) = &table.caption.short {
                                stack.push(Scan::Inlines(short));
                            }
                            stack.push(Scan::Blocks(&table.caption.long));
                            for row in &table.head.rows {
                                for cell in &row.cells {
                                    stack.push(Scan::Blocks(&cell.content));
                                }
                            }
                            for body in &table.bodies {
                                for row in &body.head {
                                    for cell in &row.cells {
                                        stack.push(Scan::Blocks(&cell.content));
                                    }
                                }
                                for row in &body.body {
                                    for cell in &row.cells {
                                        stack.push(Scan::Blocks(&cell.content));
                                    }
                                }
                            }
                            for row in &table.foot.rows {
                                for cell in &row.cells {
                                    stack.push(Scan::Blocks(&cell.content));
                                }
                            }
                        }
                        Block::Div(b) => stack.push(Scan::Blocks(&b.1)),
                        Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
                    }
                }
            }
            Scan::Inlines(inlines) => {
                for inline in inlines {
                    match inline {
                        Inline::Note(blocks) => stack.push(Scan::Blocks(blocks)),
                        Inline::Emph(xs)
                        | Inline::Underline(xs)
                        | Inline::Strong(xs)
                        | Inline::Strikeout(xs)
                        | Inline::Superscript(xs)
                        | Inline::Subscript(xs)
                        | Inline::SmallCaps(xs)
                        | Inline::Quoted(_, xs) => stack.push(Scan::Inlines(xs)),
                        Inline::Cite(b) => {
                            for citation in &b.0 {
                                stack.push(Scan::Inlines(&citation.prefix));
                                stack.push(Scan::Inlines(&citation.suffix));
                            }
                            stack.push(Scan::Inlines(&b.1));
                        }
                        Inline::Link(b) | Inline::Image(b) => stack.push(Scan::Inlines(&b.1)),
                        Inline::Span(b) => stack.push(Scan::Inlines(&b.1)),
                        Inline::Str(_)
                        | Inline::Code(_)
                        | Inline::Space
                        | Inline::SoftBreak
                        | Inline::LineBreak
                        | Inline::Math(..)
                        | Inline::RawInline(_) => {}
                    }
                }
            }
        }
    }
    false
}

/// Components of a simple single-image `Block::Figure` eligible for lossless
/// Pandoc 2 implicit figure downgrade.
struct SimpleFigure<'a> {
    attr: &'a Attr,
    description: &'a [Inline],
    target: &'a Target,
    caption: &'a [Inline],
}

/// Checks whether a `Block::Figure` qualifies for the lossless simple
/// single-image implicit figure downgrade.
fn simple_figure<'a>(
    fig_attr: &'a Attr,
    caption: &'a Caption,
    body: &'a [Block],
) -> Option<SimpleFigure<'a>> {
    if !fig_attr.classes.is_empty()
        || !fig_attr
            .attributes
            .iter()
            .all(|(k, _)| k == "latex-placement")
    {
        return None;
    }
    if caption.short.is_some() {
        return None;
    }
    let cap_inlines: &'a [Inline] = match caption.long.as_slice() {
        [] => &[],
        [Block::Plain(inlines) | Block::Para(inlines)] => inlines.as_slice(),
        _ => return None,
    };
    let [Block::Plain(inlines) | Block::Para(inlines)] = body else {
        return None;
    };
    let [Inline::Image(image)] = inlines.as_slice() else {
        return None;
    };
    Some(SimpleFigure {
        attr: &image.0,
        description: &image.1,
        target: &image.2,
        caption: cap_inlines,
    })
}

/// Extracts plain text from an inline list for the legacy `alt` attribute,
/// using an explicit heap stack so deeply nested inlines stay safe.
fn stringify_inlines(inlines: &[Inline]) -> String {
    let mut out = String::new();
    let mut stack: Vec<&Inline> = inlines.iter().rev().collect();
    while let Some(inline) = stack.pop() {
        match inline {
            Inline::Str(text) | Inline::Math(_, text) => out.push_str(text),
            Inline::Code(b) => out.push_str(&b.1),
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(xs)
            | Inline::Underline(xs)
            | Inline::Strong(xs)
            | Inline::Strikeout(xs)
            | Inline::Superscript(xs)
            | Inline::Subscript(xs)
            | Inline::SmallCaps(xs)
            | Inline::Quoted(_, xs) => stack.extend(xs.iter().rev()),
            Inline::Cite(b) => stack.extend(b.1.iter().rev()),
            Inline::Link(b) | Inline::Image(b) => stack.extend(b.1.iter().rev()),
            Inline::Span(b) => stack.extend(b.1.iter().rev()),
            Inline::RawInline(_) | Inline::Note(_) => {}
        }
    }
    out
}

/// Iteratively encodes `doc` as Pandoc JSON 1.22.2.1 while downgrading every
/// `Block::Figure` across all nested block, inline, table, and metadata sites.
fn encode_v1_22(doc: &Pandoc) -> String {
    enum Task<'a> {
        Lit(&'static str),
        Owned(String),
        MetaMap(&'a BTreeMap<Text, MetaValue>),
        MetaMapRest(std::collections::btree_map::Iter<'a, Text, MetaValue>, bool),
        MetaValue(&'a MetaValue),
        MetaValues(&'a [MetaValue]),
        MetaValuesRest(&'a [MetaValue], bool),
        Blocks(&'a [Block]),
        BlocksRest(&'a [Block], bool),
        Block(&'a Block),
        BlockLists(&'a [Vec<Block>]),
        BlockListsRest(&'a [Vec<Block>], bool),
        Inlines(&'a [Inline]),
        InlinesRest(&'a [Inline], bool),
        Inline(&'a Inline),
        InlineLists(&'a [Vec<Inline>]),
        InlineListsRest(&'a [Vec<Inline>], bool),
        Definitions(&'a [(Vec<Inline>, Vec<Vec<Block>>)]),
        DefinitionsRest(&'a [(Vec<Inline>, Vec<Vec<Block>>)], bool),
        Citations(&'a [Citation]),
        CitationsRest(&'a [Citation], bool),
        Citation(&'a Citation),
        Table(&'a Table),
        Caption(&'a Caption),
        Rows(&'a [Row]),
        RowsRest(&'a [Row], bool),
        Row(&'a Row),
        Cells(&'a [Cell]),
        CellsRest(&'a [Cell], bool),
        Cell(&'a Cell),
        TableBodies(&'a [TableBody]),
        TableBodiesRest(&'a [TableBody], bool),
        TableBody(&'a TableBody),
    }

    let mut out = String::with_capacity(256);
    out.push_str(r#"{"pandoc-api-version":[1,22,2,1],"meta":"#);
    let mut stack: Vec<Task<'_>> = vec![
        Task::Lit("}"),
        Task::Blocks(&doc.blocks),
        Task::Lit(r#","blocks":"#),
        Task::MetaMap(&doc.meta.0),
    ];

    while let Some(task) = stack.pop() {
        match task {
            Task::Lit(s) => out.push_str(s),
            Task::Owned(s) => out.push_str(&s),
            Task::MetaMap(map) => {
                out.push('{');
                stack.push(Task::Lit("}"));
                stack.push(Task::MetaMapRest(map.iter(), false));
            }
            Task::MetaMapRest(mut iter, comma) => {
                if let Some((key, value)) = iter.next() {
                    if comma {
                        out.push(',');
                    }
                    write_escaped_str(&mut out, key);
                    out.push(':');
                    stack.push(Task::MetaMapRest(iter, true));
                    stack.push(Task::MetaValue(value));
                }
            }
            Task::MetaValue(mv) => match mv {
                MetaValue::MetaMap(map) => {
                    out.push_str(r#"{"t":"MetaMap","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::MetaMap(map));
                }
                MetaValue::MetaList(list) => {
                    out.push_str(r#"{"t":"MetaList","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::MetaValues(list));
                }
                MetaValue::MetaInlines(inlines) => {
                    out.push_str(r#"{"t":"MetaInlines","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(inlines));
                }
                MetaValue::MetaBlocks(blocks) => {
                    out.push_str(r#"{"t":"MetaBlocks","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Blocks(blocks));
                }
                MetaValue::MetaBool(_) | MetaValue::MetaString(_) => {
                    out.push_str(&value_to_json(mv));
                }
            },
            Task::MetaValues(items) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::MetaValuesRest(items, false));
            }
            Task::MetaValuesRest(items, comma) => {
                if let Some((first, rest)) = items.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::MetaValuesRest(rest, true));
                    stack.push(Task::MetaValue(first));
                }
            }
            Task::Blocks(blocks) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::BlocksRest(blocks, false));
            }
            Task::BlocksRest(blocks, comma) => {
                if let Some((first, rest)) = blocks.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::BlocksRest(rest, true));
                    stack.push(Task::Block(first));
                }
            }
            Task::Block(block) => match block {
                Block::Plain(inlines) => {
                    out.push_str(r#"{"t":"Plain","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(inlines));
                }
                Block::Para(inlines) => {
                    out.push_str(r#"{"t":"Para","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(inlines));
                }
                Block::LineBlock(lines) => {
                    out.push_str(r#"{"t":"LineBlock","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::InlineLists(lines));
                }
                Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {
                    out.push_str(&value_to_json(block));
                }
                Block::BlockQuote(blocks) => {
                    out.push_str(r#"{"t":"BlockQuote","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Blocks(blocks));
                }
                Block::OrderedList(b) => {
                    out.push_str(r#"{"t":"OrderedList","c":["#);
                    out.push_str(&value_to_json(&b.0));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::BlockLists(&b.1));
                }
                Block::BulletList(items) => {
                    out.push_str(r#"{"t":"BulletList","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::BlockLists(items));
                }
                Block::DefinitionList(items) => {
                    out.push_str(r#"{"t":"DefinitionList","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Definitions(items));
                }
                Block::Header(b) => {
                    out.push_str(r#"{"t":"Header","c":["#);
                    out.push_str(&value_to_json(&b.0));
                    out.push(',');
                    out.push_str(&value_to_json(&b.1));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Inlines(&b.2));
                }
                Block::Table(table) => {
                    out.push_str(r#"{"t":"Table","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Table(table));
                }
                Block::Div(b) => {
                    out.push_str(r#"{"t":"Div","c":["#);
                    out.push_str(&value_to_json(&b.0));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Blocks(&b.1));
                }
                Block::Figure(b) => {
                    let (fig_attr, caption, body) = b.as_ref();
                    if let Some(simple) = simple_figure(fig_attr, caption, body) {
                        let mut img_attr = simple.attr.clone();
                        if img_attr.id.is_empty() && !fig_attr.id.is_empty() {
                            img_attr.id = fig_attr.id.clone();
                        }
                        if img_attr.get("latex-placement").is_none()
                            && let Some(placement) = fig_attr.get("latex-placement")
                        {
                            img_attr
                                .attributes
                                .push(("latex-placement".into(), placement.into()));
                        }
                        if !simple.description.is_empty()
                            && simple.description != simple.caption
                            && img_attr.get("alt").is_none()
                        {
                            img_attr
                                .attributes
                                .push(("alt".into(), stringify_inlines(simple.description).into()));
                        }
                        let mut target = simple.target.clone();
                        if !target.title.starts_with("fig:") {
                            let mut prefixed = String::with_capacity(4 + target.title.len());
                            prefixed.push_str("fig:");
                            prefixed.push_str(&target.title);
                            target.title = prefixed.into();
                        }
                        out.push_str(r#"{"t":"Para","c":[{"t":"Image","c":["#);
                        out.push_str(&value_to_json(&img_attr));
                        out.push(',');
                        stack.push(Task::Lit("]}]}"));
                        stack.push(Task::Owned(value_to_json(&target)));
                        stack.push(Task::Lit(","));
                        stack.push(Task::Inlines(simple.caption));
                    } else {
                        let mut div_attr = fig_attr.clone();
                        if !div_attr.has_class("figure") {
                            div_attr.classes.push("figure".into());
                        }
                        out.push_str(r#"{"t":"Div","c":["#);
                        out.push_str(&value_to_json(&div_attr));
                        out.push_str(",[");
                        let has_body = !body.is_empty();
                        let has_short = caption.short.is_some();
                        let has_long = !caption.long.is_empty();
                        stack.push(Task::Lit("]]}"));
                        if has_long {
                            stack.push(Task::BlocksRest(&caption.long, false));
                            if has_body || has_short {
                                stack.push(Task::Lit(","));
                            }
                        }
                        if let Some(short) = caption.short.as_deref() {
                            stack.push(Task::Lit("}"));
                            stack.push(Task::Inlines(short));
                            stack.push(Task::Lit(r#"{"t":"Plain","c":"#));
                            if has_body {
                                stack.push(Task::Lit(","));
                            }
                        }
                        if has_body {
                            stack.push(Task::BlocksRest(body, false));
                        }
                    }
                }
            },
            Task::BlockLists(lists) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::BlockListsRest(lists, false));
            }
            Task::BlockListsRest(lists, comma) => {
                if let Some((first, rest)) = lists.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::BlockListsRest(rest, true));
                    stack.push(Task::Blocks(first));
                }
            }
            Task::Inlines(inlines) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::InlinesRest(inlines, false));
            }
            Task::InlinesRest(inlines, comma) => {
                if let Some((first, rest)) = inlines.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::InlinesRest(rest, true));
                    stack.push(Task::Inline(first));
                }
            }
            Task::Inline(inline) => match inline {
                Inline::Str(_)
                | Inline::Code(_)
                | Inline::Space
                | Inline::SoftBreak
                | Inline::LineBreak
                | Inline::Math(..)
                | Inline::RawInline(_) => out.push_str(&value_to_json(inline)),
                Inline::Emph(xs) => {
                    out.push_str(r#"{"t":"Emph","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Underline(xs) => {
                    out.push_str(r#"{"t":"Underline","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Strong(xs) => {
                    out.push_str(r#"{"t":"Strong","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Strikeout(xs) => {
                    out.push_str(r#"{"t":"Strikeout","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Superscript(xs) => {
                    out.push_str(r#"{"t":"Superscript","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Subscript(xs) => {
                    out.push_str(r#"{"t":"Subscript","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::SmallCaps(xs) => {
                    out.push_str(r#"{"t":"SmallCaps","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Quoted(qt, xs) => {
                    out.push_str(r#"{"t":"Quoted","c":["#);
                    out.push_str(&value_to_json(qt));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Inlines(xs));
                }
                Inline::Cite(b) => {
                    out.push_str(r#"{"t":"Cite","c":["#);
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Inlines(&b.1));
                    stack.push(Task::Lit(","));
                    stack.push(Task::Citations(&b.0));
                }
                Inline::Link(b) => {
                    out.push_str(r#"{"t":"Link","c":["#);
                    out.push_str(&value_to_json(&b.0));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Owned(value_to_json(&b.2)));
                    stack.push(Task::Lit(","));
                    stack.push(Task::Inlines(&b.1));
                }
                Inline::Image(b) => {
                    out.push_str(r#"{"t":"Image","c":["#);
                    out.push_str(&value_to_json(&b.0));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Owned(value_to_json(&b.2)));
                    stack.push(Task::Lit(","));
                    stack.push(Task::Inlines(&b.1));
                }
                Inline::Note(blocks) => {
                    out.push_str(r#"{"t":"Note","c":"#);
                    stack.push(Task::Lit("}"));
                    stack.push(Task::Blocks(blocks));
                }
                Inline::Span(b) => {
                    out.push_str(r#"{"t":"Span","c":["#);
                    out.push_str(&value_to_json(&b.0));
                    out.push(',');
                    stack.push(Task::Lit("]}"));
                    stack.push(Task::Inlines(&b.1));
                }
            },
            Task::InlineLists(lists) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::InlineListsRest(lists, false));
            }
            Task::InlineListsRest(lists, comma) => {
                if let Some((first, rest)) = lists.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::InlineListsRest(rest, true));
                    stack.push(Task::Inlines(first));
                }
            }
            Task::Definitions(items) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::DefinitionsRest(items, false));
            }
            Task::DefinitionsRest(items, comma) => {
                if let Some(((term, defs), rest)) = items.split_first() {
                    if comma {
                        out.push(',');
                    }
                    out.push('[');
                    stack.push(Task::DefinitionsRest(rest, true));
                    stack.push(Task::Lit("]"));
                    stack.push(Task::BlockLists(defs));
                    stack.push(Task::Lit(","));
                    stack.push(Task::Inlines(term));
                }
            }
            Task::Citations(items) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::CitationsRest(items, false));
            }
            Task::CitationsRest(items, comma) => {
                if let Some((first, rest)) = items.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::CitationsRest(rest, true));
                    stack.push(Task::Citation(first));
                }
            }
            Task::Citation(citation) => {
                out.push_str(r#"{"citationId":"#);
                write_escaped_str(&mut out, &citation.id);
                out.push_str(r#","citationPrefix":"#);
                stack.push(Task::Lit("}"));
                stack.push(Task::Owned(value_to_json(&citation.hash)));
                stack.push(Task::Lit(r#","citationHash":"#));
                stack.push(Task::Owned(value_to_json(&citation.note_num)));
                stack.push(Task::Lit(r#","citationNoteNum":"#));
                stack.push(Task::Owned(value_to_json(&citation.mode)));
                stack.push(Task::Lit(r#","citationMode":"#));
                stack.push(Task::Inlines(&citation.suffix));
                stack.push(Task::Lit(r#","citationSuffix":"#));
                stack.push(Task::Inlines(&citation.prefix));
            }
            Task::Table(table) => {
                out.push('[');
                out.push_str(&value_to_json(&table.attr));
                out.push(',');
                stack.push(Task::Lit("]"));
                stack.push(Task::Lit("]"));
                stack.push(Task::Rows(&table.foot.rows));
                stack.push(Task::Lit(","));
                stack.push(Task::Owned(value_to_json(&table.foot.attr)));
                stack.push(Task::Lit(",["));
                stack.push(Task::TableBodies(&table.bodies));
                stack.push(Task::Lit(","));
                stack.push(Task::Lit("]"));
                stack.push(Task::Rows(&table.head.rows));
                stack.push(Task::Lit(","));
                stack.push(Task::Owned(value_to_json(&table.head.attr)));
                stack.push(Task::Lit(",["));
                stack.push(Task::Owned(value_to_json(&table.col_specs)));
                stack.push(Task::Lit(","));
                stack.push(Task::Caption(&table.caption));
            }
            Task::Caption(caption) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::Blocks(&caption.long));
                stack.push(Task::Lit(","));
                if let Some(short) = &caption.short {
                    stack.push(Task::Inlines(short));
                } else {
                    stack.push(Task::Lit("null"));
                }
            }
            Task::Rows(rows) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::RowsRest(rows, false));
            }
            Task::RowsRest(rows, comma) => {
                if let Some((first, rest)) = rows.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::RowsRest(rest, true));
                    stack.push(Task::Row(first));
                }
            }
            Task::Row(row) => {
                out.push('[');
                out.push_str(&value_to_json(&row.attr));
                out.push(',');
                stack.push(Task::Lit("]"));
                stack.push(Task::Cells(&row.cells));
            }
            Task::Cells(cells) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::CellsRest(cells, false));
            }
            Task::CellsRest(cells, comma) => {
                if let Some((first, rest)) = cells.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::CellsRest(rest, true));
                    stack.push(Task::Cell(first));
                }
            }
            Task::Cell(cell) => {
                out.push('[');
                out.push_str(&value_to_json(&cell.attr));
                out.push(',');
                out.push_str(&value_to_json(&cell.align));
                out.push(',');
                out.push_str(&value_to_json(&cell.row_span));
                out.push(',');
                out.push_str(&value_to_json(&cell.col_span));
                out.push(',');
                stack.push(Task::Lit("]"));
                stack.push(Task::Blocks(&cell.content));
            }
            Task::TableBodies(bodies) => {
                out.push('[');
                stack.push(Task::Lit("]"));
                stack.push(Task::TableBodiesRest(bodies, false));
            }
            Task::TableBodiesRest(bodies, comma) => {
                if let Some((first, rest)) = bodies.split_first() {
                    if comma {
                        out.push(',');
                    }
                    stack.push(Task::TableBodiesRest(rest, true));
                    stack.push(Task::TableBody(first));
                }
            }
            Task::TableBody(body) => {
                out.push('[');
                out.push_str(&value_to_json(&body.attr));
                out.push(',');
                out.push_str(&value_to_json(&body.row_head_columns));
                out.push(',');
                stack.push(Task::Lit("]"));
                stack.push(Task::Rows(&body.body));
                stack.push(Task::Lit(","));
                stack.push(Task::Rows(&body.head));
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#""meta":{},"blocks":[{"t":"Null"},{"t":"Para","c":[{"t":"Image","c":[["i",["c"],[]],[{"t":"Str","c":"cap"}],["a.png","fig:tt"]]}]},{"t":"Para","c":[{"t":"Str","c":"x"}]}]"#;

    fn check(version: &str) -> ApiCompatibility {
        let text = format!(r#"{{"pandoc-api-version":{version},"meta":{{}},"blocks":[]}}"#);
        api_compatibility(&text, 64)
    }

    #[test]
    fn versions_have_a_compatibility() {
        use ApiCompatibility::*;
        assert_eq!(check("[1,23,1,2]"), Current);
        assert_eq!(check("[1,23]"), Current);
        assert_eq!(check("[1,22,2]"), Legacy(vec![1, 22, 2]));
        assert_eq!(check("[1,20]"), Unsupported(vec![1, 20]));
        assert_eq!(check("[2,0]"), Unsupported(vec![2, 0]));
        assert_eq!(check("[1]"), Unsupported(vec![1]));
        assert_eq!(api_compatibility("{}", 64), Missing);
        assert_eq!(api_compatibility("[", 64), Missing);
        assert_eq!(show_version(&API_VERSION), "1.23.1.2");
    }

    #[test]
    fn a_malformed_version_keeps_its_json_text() {
        use ApiCompatibility::Malformed;
        assert_eq!(check("null"), Malformed("null".to_owned()));
        assert_eq!(check(r#""1.22""#), Malformed(r#""1.22""#.to_owned()));
        assert_eq!(check("[]"), Malformed("[]".to_owned()));
        assert_eq!(check(r#"[1,"x"]"#), Malformed(r#"[1,"x"]"#.to_owned()));
    }

    #[test]
    fn a_legacy_document_loses_null_blocks_and_gets_figures() {
        let text = format!(r#"{{"pandoc-api-version":[1,22],{BODY}}}"#);
        assert!(super::super::from_json(&text).is_err());
        let doc = from_json_compat(&text, 64).unwrap_or_default();
        let expected = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Figure","c":[["i",[],[]],[null,[{"t":"Plain","c":[{"t":"Str","c":"cap"}]}]],[{"t":"Plain","c":[{"t":"Image","c":[["",["c"],[]],[{"t":"Str","c":"cap"}],["a.png","tt"]]}]}]]},{"t":"Para","c":[{"t":"Str","c":"x"}]}]}"#;
        assert_eq!(super::super::to_json(&doc), expected);
    }

    #[test]
    fn a_current_document_stays_as_it_is() {
        // A `Null` block is an error in version 1.23, as in Pandoc.
        let text = format!(r#"{{"pandoc-api-version":[1,23],{BODY}}}"#);
        assert_eq!(
            from_json_compat(&text, 64).map_err(|e| e.to_string()),
            super::super::from_json(&text).map_err(|e| e.to_string())
        );
        let text = r#"{"pandoc-api-version":[1,23,1],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Image","c":[["",[],[]],[],["a.png","fig:"]]}]}]}"#;
        let doc = from_json_compat(text, 64).unwrap_or_default();
        assert!(matches!(doc.blocks.as_slice(), [Block::Para(_)]));
    }

    #[test]
    fn an_unsupported_version_gives_the_pandoc_error() {
        let text = r#"{"pandoc-api-version":[1,20],"meta":{},"blocks":[]}"#;
        let error = from_json_compat(text, 64)
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert_eq!(
            error,
            Err("Error in $: Incompatible API versions: encoded with [1,20] but attempted to decode with [1,23,1,2].".to_owned())
        );
    }

    #[test]
    fn a_legacy_figure_moves_alt_and_latex_placement_as_pandoc_does() {
        let text = r#"{"pandoc-api-version":[1,22],"meta":{},"blocks":[{"t":"Para","c":[{"t":"Image","c":[["i",[],[["alt","the  alt"],["latex-placement","ht"],["k","v"],["alt","2"]]],[{"t":"Str","c":"cap"}],["a.png","fig:"]]}]}]}"#;
        let doc = from_json_compat(text, 64).unwrap_or_default();
        let expected = r#"{"pandoc-api-version":[1,23,1,2],"meta":{},"blocks":[{"t":"Figure","c":[["i",[],[["latex-placement","ht"]]],[null,[{"t":"Plain","c":[{"t":"Str","c":"cap"}]}]],[{"t":"Plain","c":[{"t":"Image","c":[["",[],[["k","v"]]],[{"t":"Str","c":"the"},{"t":"Space"},{"t":"Str","c":"alt"}],["a.png",""]]}]}]]}]}"#;
        assert_eq!(super::super::to_json(&doc), expected);
    }

    /// An image in a note in the caption of an image, `levels` deep.
    fn nested_figures(levels: usize) -> String {
        let mut inlines = r#"{"t":"Str","c":"x"}"#.to_owned();
        for _ in 0..levels {
            let image = format!(
                r#"{{"t":"Image","c":[["",[],[]],[{{"t":"Str","c":"a"}},{inlines}],["a.png","fig:"]]}}"#
            );
            inlines = format!(r#"{{"t":"Note","c":[{{"t":"Para","c":[{image}]}}]}}"#);
        }
        format!(
            r#"{{"pandoc-api-version":[1,22],"meta":{{}},"blocks":[{{"t":"Para","c":[{{"t":"Str","c":"y"}},{inlines}]}}]}}"#
        )
    }

    #[test]
    fn nested_legacy_figures_have_a_copy_budget() {
        // A few levels fit in the budget: each level doubles the tree.
        let text = nested_figures(4);
        let doc = from_json_compat(&text, 256).unwrap_or_default();
        let mut figures = 0;
        crate::walk::query_blocks(&doc, |block| {
            figures += usize::from(matches!(block, Block::Figure(_)))
        });
        assert_eq!(figures, (1 << 4) - 1);
        // 40 levels would give 2^40 nodes. The budget stops the copies early.
        let text = nested_figures(40);
        let error = from_json_compat(&text, 512)
            .map(|_| ())
            .map_err(|e| e.to_string());
        assert_eq!(
            error,
            Err("The change of implicit figures to version 1.23 makes too many copies of image captions.".to_owned())
        );
    }

    #[test]
    fn to_json_v1_22_writes_legacy_version_header_and_round_trips_simple_figure() {
        let doc = Pandoc {
            meta: Default::default(),
            blocks: vec![Block::figure(
                Attr::new("fig1", vec![], vec![]),
                Caption {
                    short: None,
                    long: vec![Block::Plain(vec![Inline::Str("Cap".into())])],
                },
                vec![Block::Plain(vec![Inline::image(
                    Attr::new(
                        "",
                        vec!["wide".into()],
                        vec![("width".into(), "50%".into())],
                    ),
                    vec![Inline::Str("Cap".into())],
                    Target::new("a.png", "tt"),
                )])],
            )],
        };
        let json_1_22 = to_json_v1_22(&doc);
        assert!(json_1_22.starts_with(r#"{"pandoc-api-version":[1,22,2,1],"#));
        assert!(!json_1_22.contains(r#""t":"Figure""#), "{json_1_22}");
        assert!(json_1_22.contains(r#""fig:tt""#), "{json_1_22}");
        assert_eq!(
            api_compatibility(&json_1_22, 64),
            ApiCompatibility::Legacy(LEGACY_API_VERSION_1_22.to_vec())
        );
        let round_tripped = from_json_compat(&json_1_22, 64).unwrap_or_default();
        assert_eq!(round_tripped, doc);
    }

    #[test]
    fn to_json_v1_22_round_trips_alt_and_latex_placement() {
        let doc = Pandoc {
            meta: Default::default(),
            blocks: vec![Block::figure(
                Attr::new(
                    "fig-alt",
                    vec![],
                    vec![("latex-placement".into(), "ht".into())],
                ),
                Caption {
                    short: None,
                    long: vec![Block::Plain(vec![Inline::Str("Caption".into())])],
                },
                vec![Block::Plain(vec![Inline::image(
                    Attr::new("", vec![], vec![("k".into(), "v".into())]),
                    vec![
                        Inline::Str("the".into()),
                        Inline::Space,
                        Inline::Str("alt".into()),
                    ],
                    Target::new("a.png", ""),
                )])],
            )],
        };
        let json_1_22 = to_json_v1_22(&doc);
        assert!(!json_1_22.contains(r#""t":"Figure""#), "{json_1_22}");
        assert!(
            json_1_22.contains(r#"["latex-placement","ht"]"#),
            "{json_1_22}"
        );
        assert!(json_1_22.contains(r#"["alt","the alt"]"#), "{json_1_22}");
        assert!(json_1_22.contains(r#""fig:""#), "{json_1_22}");
        let round_tripped = from_json_compat(&json_1_22, 64).unwrap_or_default();
        assert_eq!(round_tripped, doc);
    }

    #[test]
    fn to_json_v1_22_downgrades_complex_and_nested_figures_everywhere() {
        use crate::{Cell, ListAttributes, Row, Table, TableBody, TableFoot, TableHead};

        let simple = Block::figure(
            Attr::new("inner", vec![], vec![]),
            Caption {
                short: None,
                long: vec![Block::Plain(vec![Inline::Str("Inner".into())])],
            },
            vec![Block::Para(vec![Inline::image(
                Attr::default(),
                vec![Inline::Str("Inner".into())],
                Target::new("inner.png", ""),
            )])],
        );
        let complex = Block::figure(
            Attr::new(
                "complex",
                vec!["custom".into()],
                vec![("role".into(), "img".into())],
            ),
            Caption {
                short: Some(vec![Inline::Str("Short".into())]),
                long: vec![
                    Block::Para(vec![Inline::Str("Long".into())]),
                    simple.clone(),
                ],
            },
            vec![
                Block::Para(vec![Inline::Str("First".into())]),
                simple.clone(),
            ],
        );
        let note_with_fig = Block::Para(vec![Inline::Note(vec![simple.clone()])]);
        let table = Block::Table(Box::new(Table {
            attr: Attr::default(),
            caption: Caption {
                short: Some(vec![Inline::Note(vec![simple.clone()])]),
                long: vec![simple.clone()],
            },
            col_specs: vec![],
            head: TableHead {
                attr: Attr::default(),
                rows: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![simple.clone()],
                        ..Default::default()
                    }],
                }],
            },
            bodies: vec![TableBody {
                head: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![simple.clone()],
                        ..Default::default()
                    }],
                }],
                body: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![complex.clone()],
                        ..Default::default()
                    }],
                }],
                ..Default::default()
            }],
            foot: TableFoot {
                attr: Attr::default(),
                rows: vec![Row {
                    attr: Attr::default(),
                    cells: vec![Cell {
                        content: vec![simple.clone()],
                        ..Default::default()
                    }],
                }],
            },
        }));
        let mut meta = BTreeMap::new();
        meta.insert("m".into(), MetaValue::MetaBlocks(vec![simple.clone()]));
        let doc = Pandoc {
            meta: crate::Meta(meta),
            blocks: vec![
                complex,
                Block::BlockQuote(vec![simple.clone()]),
                Block::BulletList(vec![vec![simple.clone()]]),
                Block::ordered_list(ListAttributes::default(), vec![vec![simple.clone()]]),
                Block::DefinitionList(vec![(
                    vec![Inline::Note(vec![simple.clone()])],
                    vec![vec![simple.clone()]],
                )]),
                Block::div(Attr::default(), vec![simple]),
                note_with_fig,
                table,
            ],
        };

        let json_1_22 = to_json_v1_22(&doc);
        assert!(json_1_22.starts_with(r#"{"pandoc-api-version":[1,22,2,1],"#));
        assert!(
            !json_1_22.contains(r#""t":"Figure""#),
            "1.22 JSON must never contain a Figure tag: {json_1_22}"
        );
        // Complex figure became a Div with class "figure" preserved alongside "custom".
        assert!(json_1_22.contains(r#"["complex",["custom","figure"],[["role","img"]]]"#));
        // The downgraded 1.22 JSON parses cleanly back through `from_json_compat`.
        let parsed = from_json_compat(&json_1_22, 128);
        assert!(parsed.is_ok(), "failed to parse 1.22 JSON: {parsed:?}");
    }

    #[test]
    fn to_json_v1_22_handles_deeply_nested_figures_without_stack_overflow() {
        let mut block = Block::figure(
            Attr::new("leaf", vec![], vec![]),
            Caption::default(),
            vec![Block::Plain(vec![Inline::image(
                Attr::default(),
                vec![],
                Target::new("leaf.png", ""),
            )])],
        );
        for _ in 0..300 {
            block = Block::figure(Attr::default(), Caption::default(), vec![block]);
        }
        let doc = Pandoc {
            meta: Default::default(),
            blocks: vec![block],
        };
        let json_1_22 = to_json_v1_22(&doc);
        assert!(!json_1_22.contains(r#""t":"Figure""#));
        assert!(json_1_22.starts_with(r#"{"pandoc-api-version":[1,22,2,1],"#));
    }

    #[test]
    fn to_json_v1_22_matches_to_json_on_non_figure_nodes() {
        let doc = super::super::from_json(
            r#"{"pandoc-api-version":[1,23,1,2],"meta":{"a":{"t":"MetaBool","c":true},"b":{"t":"MetaList","c":[{"t":"MetaString","c":"s"}]}},"blocks":[{"t":"Para","c":[{"t":"Cite","c":[[{"citationId":"k","citationPrefix":[{"t":"Str","c":"p"}],"citationSuffix":[{"t":"Str","c":"s"}],"citationMode":{"t":"NormalCitation"},"citationNoteNum":1,"citationHash":2}],[{"t":"Str","c":"[@k]"}]]},{"t":"Space"},{"t":"Link","c":[["",[],[]],[{"t":"Emph","c":[{"t":"Str","c":"a"}]}],["https://x.test","t"]]}]},{"t":"Table","c":[["",[],[]],[[{"t":"Str","c":"s"}],[]],[[{"t":"AlignLeft"},{"t":"ColWidth","c":0.25}]],[["th",[],[]],[[["",[],[]],[[["",[],[]],{"t":"AlignDefault"},1,2,[{"t":"Plain","c":[]}]]]]]],[[["tb",[],[]],1,[],[[["",[],[]],[]]]]],[["tf",[],[]],[]]]}]}"#,
        )
        .unwrap_or_default();
        let expected = super::super::to_json(&doc).replacen("[1,23,1,2]", "[1,22,2,1]", 1);
        assert_eq!(to_json_v1_22(&doc), expected);
        assert_eq!(encode_v1_22(&doc), expected);
    }

    #[test]
    fn from_json_compat_strips_null_blocks_in_nested_containers() {
        let text = r#"{"pandoc-api-version":[1,22,2,1],"meta":{},"blocks":[{"t":"Null"},{"t":"BlockQuote","c":[{"t":"Null"},{"t":"Para","c":[{"t":"Str","c":"ok"}]}]},{"t":"Div","c":[["d",[],[]],[{"t":"Null"}]]}]}"#;
        let doc = from_json_compat(text, 64).unwrap_or_default();
        assert_eq!(
            doc.blocks,
            vec![
                Block::BlockQuote(vec![Block::Para(vec![Inline::Str("ok".into())])]),
                Block::div(Attr::new("d", vec![], vec![]), vec![]),
            ]
        );
    }
}
