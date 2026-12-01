use std::collections::{HashMap, HashSet};

use weavon_ast::{Block, Inline, Meta, MetaValue, Pandoc, Text};
use weavon_core::ReaderOptions;
use weavon_core::shared::{IdentifierSet, auto_identifier};

use super::formatting::trim_para_edges;

pub(super) fn extract_metadata(blocks: &mut Vec<Block>) -> Meta {
    let mut meta = Meta::default();
    let mut authors: Vec<MetaValue> = Vec::new();
    let mut consumed = 0usize;

    for block in blocks.iter() {
        let Block::Div(attr, inner) = block else {
            break;
        };
        if !attr.classes.iter().any(|c| c == "__docx_meta") {
            break;
        }
        let Some((_, key)) = attr.attributes.iter().find(|(k, _)| k == "key") else {
            break;
        };
        let inlines = match inner.first() {
            Some(Block::Para(inls)) => trim_para_edges(inls.clone()),
            _ => Vec::new(),
        };
        match key.as_str() {
            "author" => authors.push(MetaValue::MetaInlines(inlines)),
            other => {
                meta.insert(other, MetaValue::MetaInlines(inlines));
            }
        }
        consumed += 1;
    }

    if !authors.is_empty() {
        if authors.len() == 1 {
            if let Some(a) = authors.pop() {
                meta.insert("author", a);
            }
        } else {
            meta.insert("author", MetaValue::MetaList(authors));
        }
    }

    blocks.drain(..consumed);

    for block in blocks.iter_mut() {
        let replace = if let Block::Div(attr, inner) = block
            && attr.classes.iter().any(|c| c == "__docx_meta")
            && let Some(Block::Para(inls)) = inner.first()
        {
            Some(Block::Para(trim_para_edges(inls.clone())))
        } else {
            None
        };
        if let Some(p) = replace {
            *block = p;
        }
    }

    trim_all_block_edges(blocks);
    meta
}

pub(super) fn trim_all_block_edges(blocks: &mut [Block]) {
    for block in blocks.iter_mut() {
        match block {
            Block::Para(inls) | Block::Plain(inls) | Block::Header(_, _, inls) => {
                *inls = trim_para_edges(std::mem::take(inls));
            }
            Block::BlockQuote(bs) | Block::Div(_, bs) => trim_all_block_edges(bs),
            Block::Figure(_, cap, bs) => {
                trim_all_block_edges(&mut cap.long);
                trim_all_block_edges(bs);
            }
            Block::BulletList(items) | Block::OrderedList(_, items) => {
                for item in items {
                    trim_all_block_edges(item);
                }
            }
            Block::DefinitionList(entries) => {
                for (term, defs) in entries {
                    *term = trim_para_edges(std::mem::take(term));
                    for def in defs {
                        trim_all_block_edges(def);
                    }
                }
            }
            Block::Table(table) => {
                trim_all_block_edges(&mut table.caption.long);
                for row in &mut table.head.rows {
                    for cell in &mut row.cells {
                        trim_all_block_edges(&mut cell.content);
                    }
                }
                for body in &mut table.bodies {
                    for row in &mut body.head {
                        for cell in &mut row.cells {
                            trim_all_block_edges(&mut cell.content);
                        }
                    }
                    for row in &mut body.body {
                        for cell in &mut row.cells {
                            trim_all_block_edges(&mut cell.content);
                        }
                    }
                }
                for row in &mut table.foot.rows {
                    for cell in &mut row.cells {
                        trim_all_block_edges(&mut cell.content);
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn apply_identifiers_and_bookmarks(blocks: &mut [Block], options: &ReaderOptions) {
    // Pandoc's DOCX reader always assigns heading identifiers (oracle-verified:
    // even with `docx-auto_identifiers`, headings receive auto-generated IDs).
    let auto_ids = true;
    let mut id_set = IdentifierSet::new();
    let mut retarget: HashMap<Text, Text> = HashMap::new();

    assign_heading_ids(blocks, options, auto_ids, &mut id_set, &mut retarget);

    collapse_adjacent_anchors(blocks, &mut retarget);

    if !retarget.is_empty() {
        retarget_links(blocks, &retarget);
    }

    let referenced = collect_internal_link_targets(blocks);
    prune_unreferenced_anchors(blocks, &referenced);
}

/// Puts each comment end in the empty span before it when that span is a
/// comment end or a bookmark anchor, as Pandoc does: `[[]{end 2}]{end 1}`.
/// After a comment end, a bookmark anchor also joins the chain. A chain has
/// at most `max_depth` spans. The pass includes the metadata.
pub(super) fn nest_comment_ends(doc: &mut Pandoc, max_depth: usize) {
    struct Nester(usize);
    impl weavon_ast::walk::VisitorMut for Nester {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            if !inlines.iter().any(is_comment_end) {
                return;
            }
            let mut out = Vec::with_capacity(inlines.len());
            // The chain starts with a comment end or with the one anchor
            // before a comment end.
            let mut chain = Vec::new();
            let mut chain_has_end = false;
            for inline in std::mem::take(inlines) {
                let is_end = is_comment_end(&inline);
                let is_anchor = is_anchor_span(&inline).is_some();
                let joins = !chain.is_empty()
                    && chain.len() < self.0
                    && (is_end || (is_anchor && chain_has_end));
                if !joins {
                    close_chain(&mut chain, chain_has_end, &mut out);
                    if !is_end && !is_anchor {
                        out.push(inline);
                        continue;
                    }
                    chain_has_end = false;
                }
                chain_has_end |= is_end;
                chain.push(inline);
            }
            close_chain(&mut chain, chain_has_end, &mut out);
            *inlines = out;
        }
    }
    weavon_ast::walk::walk_mut(doc, &mut Nester(max_depth.max(1)));
}

/// Removes each `comment-end` span with no `comment-start` span of the same
/// `comment-id` in the document. A start that Weavon cannot read, for example
/// in a part that it does not read, leaves such an end. Native mode only.
pub(super) fn drop_unmatched_comment_ends(doc: &mut Pandoc) {
    struct Starts(HashSet<Text>);
    impl weavon_ast::walk::Visitor for Starts {
        fn inline(&mut self, inline: &Inline) {
            if let Inline::Span(attr, _) = inline
                && attr.classes.as_slice() == ["comment-start"]
                && let Some(id) = attr.get("comment-id")
            {
                self.0.insert(id.into());
            }
        }
    }
    struct Ends(HashSet<Text>);
    impl weavon_ast::walk::VisitorMut for Ends {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            inlines.retain(|inline| {
                !is_comment_end(inline)
                    || matches!(inline, Inline::Span(attr, _)
                        if attr.get("comment-id").is_some_and(|id| self.0.contains(id)))
            });
        }
    }
    let mut starts = Starts(HashSet::new());
    weavon_ast::walk::query(doc, &mut starts);
    weavon_ast::walk::walk_mut(doc, &mut Ends(starts.0));
}

fn is_comment_end(inline: &Inline) -> bool {
    matches!(inline, Inline::Span(attr, inner)
        if inner.is_empty() && attr.classes.as_slice() == ["comment-end"])
}

/// Nests the spans of `chain`, each in the one before it, and moves the
/// result to `out`. A chain without a comment end (one anchor) stays as it is.
fn close_chain(chain: &mut Vec<Inline>, has_end: bool, out: &mut Vec<Inline>) {
    if !has_end {
        out.append(chain);
        return;
    }
    let mut inner = None;
    while let Some(mut span) = chain.pop() {
        if let (Inline::Span(_, children), Some(child)) = (&mut span, inner.take()) {
            children.push(child);
        }
        inner = Some(span);
    }
    out.extend(inner);
}

fn is_anchor_span(inl: &Inline) -> Option<&str> {
    if let Inline::Span(attr, inner) = inl
        && inner.is_empty()
        && attr.classes.as_slice() == ["anchor"]
        && !attr.id.is_empty()
    {
        Some(&attr.id)
    } else {
        None
    }
}

fn assign_heading_ids(
    blocks: &mut [Block],
    options: &ReaderOptions,
    auto_ids: bool,
    id_set: &mut IdentifierSet,
    retarget: &mut HashMap<Text, Text>,
) {
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_blocks_mut(block, |b| {
            if let Block::Header(_, attr, inlines) = b {
                let mut found_anchors = Vec::new();
                strip_anchors_recursive(inlines, &mut found_anchors);
                *inlines = trim_para_edges(std::mem::take(inlines));

                if auto_ids && attr.id.is_empty() {
                    let base = auto_identifier(inlines, options.extensions);
                    attr.id = id_set.unique(&base);
                } else if attr.id.is_empty()
                    && let Some(first) = found_anchors
                        .iter()
                        .find(|a| !a.eq_ignore_ascii_case("_GoBack"))
                {
                    attr.id = first.clone();
                }

                if !attr.id.is_empty() {
                    for bm in found_anchors {
                        if bm != attr.id && !bm.eq_ignore_ascii_case("_GoBack") {
                            retarget.insert(bm, attr.id.clone());
                        }
                    }
                }
            }
        });
    }
}

fn strip_anchors_recursive(inlines: &mut Vec<Inline>, out: &mut Vec<Text>) {
    inlines.retain_mut(|inl| {
        if let Some(id) = is_anchor_span(inl) {
            out.push(Text::from(id));
            return false;
        }
        match inl {
            Inline::Emph(v)
            | Inline::Strong(v)
            | Inline::Underline(v)
            | Inline::Strikeout(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::SmallCaps(v)
            | Inline::Quoted(_, v)
            | Inline::Link(_, v, _)
            | Inline::Span(_, v) => {
                strip_anchors_recursive(v, out);
                true
            }
            _ => true,
        }
    });
}

fn collapse_adjacent_anchors(blocks: &mut [Block], retarget: &mut HashMap<Text, Text>) {
    struct Collapser<'a>(&'a mut HashMap<Text, Text>);
    impl weavon_ast::walk::VisitorMut for Collapser<'_> {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            let mut prev_anchor: Option<Text> = None;
            inlines.retain(|inl| {
                if let Some(id) = is_anchor_span(inl) {
                    if id.eq_ignore_ascii_case("_GoBack") {
                        return false;
                    }
                    if let Some(keep) = &prev_anchor {
                        if id != keep.as_str() {
                            self.0.insert(Text::from(id), keep.clone());
                        }
                        return false;
                    }
                    prev_anchor = Some(Text::from(id));
                    true
                } else {
                    prev_anchor = None;
                    true
                }
            });
        }
    }
    let mut visitor = Collapser(retarget);
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut visitor);
    }
}

fn retarget_links(blocks: &mut [Block], retarget: &HashMap<Text, Text>) {
    struct Retargeter<'a>(&'a HashMap<Text, Text>);
    impl weavon_ast::walk::VisitorMut for Retargeter<'_> {
        fn inline(&mut self, inline: &mut Inline) {
            if let Inline::Link(_, _, target) = inline
                && let Some(frag) = target.url.strip_prefix('#')
            {
                let mut cur = frag;
                let mut steps = 0usize;
                while let Some(next) = self.0.get(cur) {
                    cur = next.as_str();
                    steps += 1;
                    if steps > 16 {
                        break;
                    }
                }
                if cur != frag {
                    target.url = format!("#{cur}");
                }
            }
        }
    }
    let mut visitor = Retargeter(retarget);
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut visitor);
    }
}

fn collect_internal_link_targets(blocks: &mut [Block]) -> HashSet<Text> {
    struct Collector(HashSet<Text>);
    impl weavon_ast::walk::VisitorMut for Collector {
        fn inline(&mut self, inline: &mut Inline) {
            if let Inline::Link(_, _, target) = inline
                && let Some(frag) = target.url.strip_prefix('#')
            {
                self.0.insert(Text::from(frag));
            }
        }
    }
    let mut collector = Collector(HashSet::new());
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut collector);
    }
    collector.0
}

fn prune_unreferenced_anchors(blocks: &mut [Block], referenced: &HashSet<Text>) {
    struct Pruner<'a>(&'a HashSet<Text>);
    impl weavon_ast::walk::VisitorMut for Pruner<'_> {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            inlines.retain(|inl| {
                if let Some(id) = is_anchor_span(inl) {
                    self.0.contains(id)
                } else {
                    true
                }
            });
        }
    }
    let mut pruner = Pruner(referenced);
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut pruner);
    }
    trim_all_block_edges(blocks);
}
