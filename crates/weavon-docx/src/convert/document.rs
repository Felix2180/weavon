use std::collections::{HashMap, HashSet};

use weavon_ast::{Block, Inline, Meta, MetaValue, Pandoc, Text};
use weavon_core::shared::auto_identifier;
use weavon_core::{Extension, Extensions, ReaderOptions};

use super::formatting::{trim_para_edges, trim_para_edges_in_place};

/// Moves the leading metadata paragraphs (`Title`, `Author` and so on) into
/// the metadata. With `keep_heading_edges` (<!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> mode), their edge
/// spaces stay, as the edge spaces of headings do.
pub(super) fn extract_metadata(blocks: &mut Vec<Block>, keep_heading_edges: bool) -> Meta {
    let mut meta = Meta::default();
    let mut authors: Vec<MetaValue> = Vec::new();
    let mut consumed = 0usize;

    for block in blocks.iter() {
        let Block::Div(b) = block else {
            break;
        };
        let (attr, inner) = &**b;
        if !attr.classes.iter().any(|c| c == "__docx_meta") {
            break;
        }
        let Some((_, key)) = attr.attributes.iter().find(|(k, _)| k == "key") else {
            break;
        };
        let inlines = match inner.first() {
            Some(Block::Para(inls)) if keep_heading_edges => inls.clone(),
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
        let replace = if let Block::Div(b) = block
            && b.0.classes.iter().any(|c| c == "__docx_meta")
            && let Some(Block::Para(inls)) = b.1.first()
        {
            Some(Block::Para(trim_para_edges(inls.clone())))
        } else {
            None
        };
        if let Some(p) = replace {
            *block = p;
        }
    }

    trim_all_block_edges(blocks, keep_heading_edges);
    meta
}

/// Removes the spaces and line breaks at the start and end of each
/// paragraph, also in nested blocks. Headings keep them when
/// `keep_heading_edges` is true (<!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> mode).
pub(super) fn trim_all_block_edges(blocks: &mut [Block], keep_heading_edges: bool) {
    for block in blocks.iter_mut() {
        match block {
            Block::Para(inls) | Block::Plain(inls) => {
                trim_para_edges_in_place(inls);
            }
            Block::Header(b) => {
                if !keep_heading_edges {
                    let (_, _, inls) = &mut **b;
                    trim_para_edges_in_place(inls);
                }
            }
            Block::BlockQuote(bs) => trim_all_block_edges(bs, keep_heading_edges),
            Block::Div(b) => {
                let (_, bs) = &mut **b;
                trim_all_block_edges(bs, keep_heading_edges)
            }
            Block::Figure(b) => {
                let (_, cap, bs) = &mut **b;
                trim_all_block_edges(&mut cap.long, keep_heading_edges);
                trim_all_block_edges(bs, keep_heading_edges);
            }
            Block::BulletList(items) => {
                for item in items {
                    trim_all_block_edges(item, keep_heading_edges);
                }
            }
            Block::OrderedList(b) => {
                let (_, items) = &mut **b;
                for item in items {
                    trim_all_block_edges(item, keep_heading_edges);
                }
            }
            Block::DefinitionList(entries) => {
                for (term, defs) in entries {
                    trim_para_edges_in_place(term);
                    for def in defs {
                        trim_all_block_edges(def, keep_heading_edges);
                    }
                }
            }
            Block::Table(table) => {
                trim_all_block_edges(&mut table.caption.long, keep_heading_edges);
                for row in &mut table.head.rows {
                    for cell in &mut row.cells {
                        trim_all_block_edges(&mut cell.content, keep_heading_edges);
                    }
                }
                for body in &mut table.bodies {
                    for row in &mut body.head {
                        for cell in &mut row.cells {
                            trim_all_block_edges(&mut cell.content, keep_heading_edges);
                        }
                    }
                    for row in &mut body.body {
                        for cell in &mut row.cells {
                            trim_all_block_edges(&mut cell.content, keep_heading_edges);
                        }
                    }
                }
                for row in &mut table.foot.rows {
                    for cell in &mut row.cells {
                        trim_all_block_edges(&mut cell.content, keep_heading_edges);
                    }
                }
            }
            _ => {}
        }
    }
}

struct DocxIdSet {
    used: HashSet<Text>,
    next_suffix: HashMap<Text, usize>,
}

impl DocxIdSet {
    fn with_capacity(cap: usize) -> Self {
        Self {
            used: HashSet::with_capacity(cap),
            next_suffix: HashMap::new(),
        }
    }

    fn unique(&mut self, base: &str) -> Text {
        let base = if base.is_empty() { "section" } else { base };
        let key = Text::new(base);
        if self.used.insert(key.clone()) {
            return key;
        }
        let next = match self.next_suffix.get_mut(base) {
            Some(next) => next,
            None => self.next_suffix.entry(key).or_insert(1),
        };
        let mut candidate = Text::with_capacity(base.len() + 12);
        let mut digits = [0u8; 20];
        loop {
            candidate.clear();
            candidate.push_str(base);
            candidate.push('-');
            let mut n = *next;
            *next += 1;
            let mut pos = digits.len();
            loop {
                pos -= 1;
                digits[pos] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            if let Ok(s) = std::str::from_utf8(&digits[pos..]) {
                candidate.push_str(s);
            }
            if self.used.insert(candidate.clone()) {
                return candidate;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_identifiers_and_bookmarks(
    blocks: &mut [Block],
    options: &ReaderOptions,
    anchor_count: usize,
    has_hash_links: bool,
    has_nested_headings: bool,
    heading_bookmarks: &[(usize, Text)],
    meta_blocks: usize,
    native: bool,
) {
    // Pandoc's DOCX reader always assigns heading identifiers (oracle-verified:
    // even with `docx-auto_identifiers`, headings receive auto-generated IDs).
    let auto_ids = true;
    let has_anchors = anchor_count > 0;
    let est_headings = if !has_nested_headings {
        blocks
            .iter()
            .filter(|b| matches!(b, Block::Header(_)))
            .count()
    } else {
        16
    };
    let mut id_set = DocxIdSet::with_capacity(est_headings);
    let mut retarget: HashMap<Text, Text> = HashMap::new();

    let stripped_anchors = assign_heading_ids(
        blocks,
        options,
        auto_ids,
        has_anchors && !native,
        has_hash_links && !native,
        has_nested_headings,
        heading_bookmarks,
        meta_blocks,
        &mut id_set,
        &mut retarget,
    );

    if native {
        if has_anchors {
            drop_heading_anchors(blocks, &mut retarget);
        }
        return;
    }

    if !has_anchors || stripped_anchors == anchor_count {
        if has_hash_links && !retarget.is_empty() {
            retarget_links(blocks, &retarget);
        }
        return;
    }

    // One walk collapses the anchors and collects the link fragments. A
    // retargeted link refers to the end of its retarget chain.
    let (fragments, remaining_anchors, collapsed_any) =
        collapse_adjacent_anchors(blocks, &mut retarget, has_hash_links);
    let referenced = if retarget.is_empty() || fragments.is_empty() {
        fragments
    } else {
        retarget_links(blocks, &retarget);
        fragments
            .iter()
            .map(|frag| Text::from(retarget_chain_end(&retarget, frag)))
            .collect()
    };
    let pruned_any = if remaining_anchors > 0 {
        prune_unreferenced_anchors(blocks, &referenced)
    } else {
        false
    };
    if collapsed_any || pruned_any {
        // Only <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> mode prunes anchors, and Pandoc keeps heading edges.
        trim_all_block_edges(blocks, true);
    }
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
            if let Inline::Span(b) = inline
                && b.0.classes.as_slice() == ["comment-start"]
                && let Some(id) = b.0.get("comment-id")
            {
                self.0.insert(Text::new(id));
            }
        }
    }
    struct Ends(HashSet<Text>);
    impl weavon_ast::walk::VisitorMut for Ends {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            inlines.retain(|inline| {
                !is_comment_end(inline)
                    || matches!(inline, Inline::Span(b)
                        if b.0.get("comment-id").is_some_and(|id| self.0.contains(id)))
            });
        }
    }
    let mut starts = Starts(HashSet::new());
    weavon_ast::walk::query(doc, &mut starts);
    weavon_ast::walk::walk_mut(doc, &mut Ends(starts.0));
}

/// Joins the parts of one tracked change, as <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> does. Word puts a
/// change inside a hyperlink, and splits a change into elements with the
/// same author and date. Thus `[{++link++}](url)` becomes `{++[link](url)++}`,
/// and two adjacent `insertion` or `deletion` spans with the same attributes
/// become one span.
pub(super) fn join_change_spans(blocks: &mut Vec<Block>) {
    struct Joiner;
    impl weavon_ast::walk::VisitorMut for Joiner {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            if !inlines
                .iter()
                .any(|inline| matches!(inline, Inline::Span(_) | Inline::Link(_)))
            {
                return;
            }
            let mut out: Vec<Inline> = Vec::with_capacity(inlines.len());
            for inline in std::mem::take(inlines) {
                let inline = lift_change_from_link(inline);
                if let (Some(Inline::Span(last)), Inline::Span(next)) = (out.last_mut(), &inline)
                    && is_change(&last.0)
                    && last.0 == next.0
                {
                    let Inline::Span(next) = inline else {
                        continue;
                    };
                    let (_, children) = *next;
                    last.1.extend(children);
                    continue;
                }
                out.push(inline);
            }
            *inlines = out;
        }
    }
    weavon_ast::walk::walk_mut(blocks, &mut Joiner);
}

/// Returns `true` for the attributes of an `insertion` or `deletion` span.
fn is_change(attr: &weavon_ast::Attr) -> bool {
    attr.id.is_empty()
        && matches!(attr.classes.as_slice(), [class] if class == "insertion" || class == "deletion")
}

/// Moves a change span out of a link when the span is the whole link
/// content: `Link [Span change xs]` becomes `Span change [Link xs]`.
fn lift_change_from_link(inline: Inline) -> Inline {
    let Inline::Link(mut link) = inline else {
        return inline;
    };
    let lift = matches!(link.1.as_slice(), [Inline::Span(span)] if is_change(&span.0));
    if !lift {
        return Inline::Link(link);
    }
    let Some(Inline::Span(span)) = link.1.pop() else {
        return Inline::Link(link);
    };
    let (attr, children) = *span;
    link.1 = children;
    Inline::span(attr, vec![Inline::Link(link)])
}

fn is_comment_end(inline: &Inline) -> bool {
    matches!(inline, Inline::Span(b)
        if b.1.is_empty() && b.0.classes.as_slice() == ["comment-end"])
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
        if let (Inline::Span(b), Some(child)) = (&mut span, inner.take()) {
            b.1.push(child);
        }
        inner = Some(span);
    }
    out.extend(inner);
}

fn is_anchor_span(inl: &Inline) -> Option<&str> {
    if let Inline::Span(b) = inl
        && b.1.is_empty()
        && b.0.classes.as_slice() == ["anchor"]
        && !b.0.id.is_empty()
    {
        Some(&b.0.id)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn assign_heading_ids(
    blocks: &mut [Block],
    options: &ReaderOptions,
    auto_ids: bool,
    has_anchors: bool,
    record_retarget: bool,
    has_nested_headings: bool,
    heading_bookmarks: &[(usize, Text)],
    meta_blocks: usize,
    id_set: &mut DocxIdSet,
    retarget: &mut HashMap<Text, Text>,
) -> usize {
    let mut scratch = Text::default();
    let mut stripped = 0usize;
    let mut hb_cursor = 0usize;
    let register_deferred = |idx: usize,
                             block: &Block,
                             hb_cursor: &mut usize,
                             retarget: &mut HashMap<Text, Text>| {
        let raw_idx = idx + meta_blocks;
        while *hb_cursor < heading_bookmarks.len() && heading_bookmarks[*hb_cursor].0 < raw_idx {
            *hb_cursor += 1;
        }
        while *hb_cursor < heading_bookmarks.len() && heading_bookmarks[*hb_cursor].0 == raw_idx {
            if record_retarget
                && let Block::Header(b) = block
                && !b.1.id.is_empty()
                && heading_bookmarks[*hb_cursor].1 != b.1.id
            {
                retarget.insert(heading_bookmarks[*hb_cursor].1.clone(), b.1.id.clone());
            }
            *hb_cursor += 1;
        }
    };
    if !has_nested_headings {
        if !has_anchors && auto_ids {
            for (idx, block) in blocks.iter_mut().enumerate() {
                if let Block::Header(b) = block {
                    let (_, attr, inlines) = &mut **b;
                    if attr.id.is_empty() {
                        if try_fast_ascii_identifier(inlines, options.extensions, &mut scratch) {
                            attr.id = id_set.unique(&scratch);
                        } else {
                            let base = auto_identifier(inlines, options.extensions);
                            attr.id = id_set.unique(&base);
                        }
                    }
                    if !heading_bookmarks.is_empty() {
                        register_deferred(idx, block, &mut hb_cursor, retarget);
                    }
                }
            }
            return 0;
        }
        for (idx, block) in blocks.iter_mut().enumerate() {
            if matches!(block, Block::Header(_)) {
                assign_heading_ids_block(
                    block,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    false,
                    id_set,
                    retarget,
                    &mut scratch,
                    &mut stripped,
                );
                if !heading_bookmarks.is_empty() {
                    register_deferred(idx, block, &mut hb_cursor, retarget);
                }
            }
        }
        return stripped;
    }
    for (idx, block) in blocks.iter_mut().enumerate() {
        assign_heading_ids_block(
            block,
            options,
            auto_ids,
            has_anchors,
            record_retarget,
            true,
            id_set,
            retarget,
            &mut scratch,
            &mut stripped,
        );
        if !heading_bookmarks.is_empty() {
            register_deferred(idx, block, &mut hb_cursor, retarget);
        }
    }
    stripped
}

#[allow(clippy::too_many_arguments)]
fn assign_heading_ids_block(
    block: &mut Block,
    options: &ReaderOptions,
    auto_ids: bool,
    has_anchors: bool,
    record_retarget: bool,
    walk_inlines: bool,
    id_set: &mut DocxIdSet,
    retarget: &mut HashMap<Text, Text>,
    scratch: &mut Text,
    stripped: &mut usize,
) {
    match block {
        Block::Header(b) => {
            let (_, attr, inlines) = &mut **b;
            if walk_inlines {
                assign_heading_ids_inlines(
                    inlines,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            // Pandoc keeps the spaces that were next to the anchors.
            let mut found_anchors = Vec::new();
            if has_anchors {
                strip_anchors_recursive(inlines, &mut found_anchors);
                *stripped += found_anchors.len();
            }

            if auto_ids && attr.id.is_empty() {
                if try_fast_ascii_identifier(inlines, options.extensions, scratch) {
                    attr.id = id_set.unique(scratch);
                } else {
                    let base = auto_identifier(inlines, options.extensions);
                    attr.id = id_set.unique(&base);
                }
            } else if attr.id.is_empty()
                && let Some(first) = found_anchors
                    .iter()
                    .find(|a| !a.eq_ignore_ascii_case("_GoBack"))
            {
                attr.id = first.clone();
            }

            if record_retarget && !attr.id.is_empty() {
                for bm in found_anchors {
                    if bm != attr.id && !bm.eq_ignore_ascii_case("_GoBack") {
                        retarget.insert(bm, attr.id.clone());
                    }
                }
            }
        }
        Block::Para(inls) | Block::Plain(inls) => {
            if walk_inlines {
                assign_heading_ids_inlines(
                    inls,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
        }
        Block::LineBlock(lines) => {
            if walk_inlines {
                for line in lines {
                    assign_heading_ids_inlines(
                        line,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                }
            }
        }
        Block::BlockQuote(bs) => {
            for b in bs {
                assign_heading_ids_block(
                    b,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    walk_inlines,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
        }
        Block::Div(bx) => {
            let (_, bs) = &mut **bx;
            for b in bs {
                assign_heading_ids_block(
                    b,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    walk_inlines,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
        }
        Block::Figure(bx) => {
            let (_, cap, bs) = &mut **bx;
            if walk_inlines && let Some(short) = &mut cap.short {
                assign_heading_ids_inlines(
                    short,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            for b in &mut cap.long {
                assign_heading_ids_block(
                    b,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    walk_inlines,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            for b in bs {
                assign_heading_ids_block(
                    b,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    walk_inlines,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
        }
        Block::BulletList(items) => {
            for item in items {
                for b in item {
                    assign_heading_ids_block(
                        b,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        walk_inlines,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                }
            }
        }
        Block::OrderedList(bx) => {
            let (_, items) = &mut **bx;
            for item in items {
                for b in item {
                    assign_heading_ids_block(
                        b,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        walk_inlines,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                }
            }
        }
        Block::DefinitionList(entries) => {
            for (term, defs) in entries {
                if walk_inlines {
                    assign_heading_ids_inlines(
                        term,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                }
                for def in defs {
                    for b in def {
                        assign_heading_ids_block(
                            b,
                            options,
                            auto_ids,
                            has_anchors,
                            record_retarget,
                            walk_inlines,
                            id_set,
                            retarget,
                            scratch,
                            stripped,
                        );
                    }
                }
            }
        }
        Block::Table(table) => {
            if walk_inlines && let Some(short) = &mut table.caption.short {
                assign_heading_ids_inlines(
                    short,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            for b in &mut table.caption.long {
                assign_heading_ids_block(
                    b,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    walk_inlines,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            for row in &mut table.head.rows {
                for cell in &mut row.cells {
                    for b in &mut cell.content {
                        assign_heading_ids_block(
                            b,
                            options,
                            auto_ids,
                            has_anchors,
                            record_retarget,
                            walk_inlines,
                            id_set,
                            retarget,
                            scratch,
                            stripped,
                        );
                    }
                }
            }
            for body in &mut table.bodies {
                for row in body.head.iter_mut().chain(body.body.iter_mut()) {
                    for cell in &mut row.cells {
                        for b in &mut cell.content {
                            assign_heading_ids_block(
                                b,
                                options,
                                auto_ids,
                                has_anchors,
                                record_retarget,
                                walk_inlines,
                                id_set,
                                retarget,
                                scratch,
                                stripped,
                            );
                        }
                    }
                }
            }
            for row in &mut table.foot.rows {
                for cell in &mut row.cells {
                    for b in &mut cell.content {
                        assign_heading_ids_block(
                            b,
                            options,
                            auto_ids,
                            has_anchors,
                            record_retarget,
                            walk_inlines,
                            id_set,
                            retarget,
                            scratch,
                            stripped,
                        );
                    }
                }
            }
        }
        Block::CodeBlock(..) | Block::RawBlock(..) | Block::HorizontalRule => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn assign_heading_ids_inlines(
    inlines: &mut [Inline],
    options: &ReaderOptions,
    auto_ids: bool,
    has_anchors: bool,
    record_retarget: bool,
    id_set: &mut DocxIdSet,
    retarget: &mut HashMap<Text, Text>,
    scratch: &mut Text,
    stripped: &mut usize,
) {
    for inl in inlines {
        match inl {
            Inline::Note(bs) => {
                for b in bs {
                    assign_heading_ids_block(
                        b,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        true,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                }
            }
            Inline::Emph(v)
            | Inline::Strong(v)
            | Inline::Underline(v)
            | Inline::Strikeout(v)
            | Inline::Superscript(v)
            | Inline::Subscript(v)
            | Inline::SmallCaps(v)
            | Inline::Quoted(_, v) => {
                assign_heading_ids_inlines(
                    v,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            Inline::Link(b) | Inline::Image(b) => {
                let (_, v, _) = &mut **b;
                assign_heading_ids_inlines(
                    v,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            Inline::Span(b) => {
                let (_, v) = &mut **b;
                assign_heading_ids_inlines(
                    v,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            Inline::Cite(b) => {
                let (cites, v) = &mut **b;
                for c in cites {
                    assign_heading_ids_inlines(
                        &mut c.prefix,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                    assign_heading_ids_inlines(
                        &mut c.suffix,
                        options,
                        auto_ids,
                        has_anchors,
                        record_retarget,
                        id_set,
                        retarget,
                        scratch,
                        stripped,
                    );
                }
                assign_heading_ids_inlines(
                    v,
                    options,
                    auto_ids,
                    has_anchors,
                    record_retarget,
                    id_set,
                    retarget,
                    scratch,
                    stripped,
                );
            }
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Code(..)
            | Inline::Math(..)
            | Inline::RawInline(..) => {}
        }
    }
}

/// Fast-path Pandoc `auto_identifier` for pure-ASCII plain headings, writing
/// directly into a single stack buffer without intermediate allocations.
/// Returns `false` if any non-ASCII character, `GfmAutoIdentifiers`, or
/// complex inline requires the full Unicode implementation.
fn try_fast_ascii_identifier(inlines: &[Inline], extensions: Extensions, out: &mut Text) -> bool {
    if extensions.contains(Extension::GfmAutoIdentifiers) {
        return false;
    }
    out.clear();
    let mut buf = [0u8; 128];
    let mut len = 0usize;
    let mut in_word = false;
    let mut need_dash = false;

    fn flush(buf: &[u8], len: &mut usize, out: &mut Text) {
        if *len > 0 {
            if let Ok(chunk) = std::str::from_utf8(&buf[..*len]) {
                out.push_str(chunk);
            }
            *len = 0;
        }
    }

    fn feed_ascii(
        s: &str,
        buf: &mut [u8; 128],
        len: &mut usize,
        out: &mut Text,
        in_word: &mut bool,
        need_dash: &mut bool,
    ) -> bool {
        for &b in s.as_bytes() {
            if b >= 0x80 {
                return false;
            }
            if b <= b' ' && matches!(b, b' ' | b'\t'..=b'\r') {
                if *in_word {
                    *need_dash = true;
                    *in_word = false;
                }
            } else {
                let lb = b.to_ascii_lowercase();
                if matches!(lb, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.') {
                    if *need_dash {
                        if *len == buf.len() {
                            flush(buf, len, out);
                        }
                        buf[*len] = b'-';
                        *len += 1;
                        *need_dash = false;
                    }
                    if *len == buf.len() {
                        flush(buf, len, out);
                    }
                    buf[*len] = lb;
                    *len += 1;
                    *in_word = true;
                }
            }
        }
        true
    }

    fn walk(
        inlines: &[Inline],
        buf: &mut [u8; 128],
        len: &mut usize,
        out: &mut Text,
        in_word: &mut bool,
        need_dash: &mut bool,
    ) -> bool {
        for inl in inlines {
            match inl {
                Inline::Str(s) => {
                    if !feed_ascii(s, buf, len, out, in_word, need_dash) {
                        return false;
                    }
                }
                Inline::Code(b) => {
                    let (_, s) = &**b;
                    if !feed_ascii(s, buf, len, out, in_word, need_dash) {
                        return false;
                    }
                }
                Inline::Space | Inline::SoftBreak | Inline::LineBreak => {
                    if *in_word {
                        *need_dash = true;
                        *in_word = false;
                    }
                }
                Inline::Emph(v)
                | Inline::Strong(v)
                | Inline::Underline(v)
                | Inline::Strikeout(v)
                | Inline::SmallCaps(v)
                | Inline::Superscript(v)
                | Inline::Subscript(v) => {
                    if !walk(v, buf, len, out, in_word, need_dash) {
                        return false;
                    }
                }
                Inline::Link(b) => {
                    let (_, v, _) = &**b;
                    if !walk(v, buf, len, out, in_word, need_dash) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    if !walk(
        inlines,
        &mut buf,
        &mut len,
        out,
        &mut in_word,
        &mut need_dash,
    ) {
        return false;
    }
    if out.is_empty() {
        let slice = &buf[..len];
        if let Some(start) = slice.iter().position(u8::is_ascii_lowercase)
            && let Ok(chunk) = std::str::from_utf8(&slice[start..])
        {
            out.push_str(chunk);
        }
        return true;
    }
    flush(&buf, &mut len, out);
    match out.as_bytes().iter().position(|b| b.is_ascii_lowercase()) {
        Some(0) => {}
        Some(start) => {
            out.drain(..start);
        }
        None => out.clear(),
    }
    true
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
            | Inline::Quoted(_, v) => {
                strip_anchors_recursive(v, out);
                true
            }
            Inline::Link(b) => {
                let (_, v, _) = &mut **b;
                strip_anchors_recursive(v, out);
                true
            }
            Inline::Span(b) => {
                let (_, v) = &mut **b;
                strip_anchors_recursive(v, out);
                true
            }
            _ => true,
        }
    });
}

/// Native mode: removes the bookmark anchors of each heading, as Pandoc
/// does, so that a heading does not start with `[]{#_742ac… .anchor}`. A
/// hyperlink to a removed bookmark goes to the heading identifier. An anchor
/// that a `REF` or `PAGEREF` field (a `word-field` span) uses stays, because
/// the field instruction names the bookmark.
fn drop_heading_anchors(blocks: &mut [Block], retarget: &mut HashMap<Text, Text>) {
    struct Links<'a>(&'a mut HashSet<Text>);
    impl weavon_ast::walk::Visitor for Links<'_> {
        fn inline(&mut self, inline: &Inline) {
            if let Inline::Link(b) = inline
                && let Some(frag) = b.2.url.strip_prefix('#')
            {
                self.0.insert(Text::new(frag));
            }
        }
    }
    struct Fields(HashSet<Text>);
    impl weavon_ast::walk::Visitor for Fields {
        fn inline(&mut self, inline: &Inline) {
            if let Inline::Span(b) = inline
                && b.0.has_class("word-field")
            {
                weavon_ast::walk::query(&b.1, &mut Links(&mut self.0));
            }
        }
    }
    struct Headings<'a> {
        fields: &'a HashSet<Text>,
        retarget: &'a mut HashMap<Text, Text>,
    }
    impl weavon_ast::walk::VisitorMut for Headings<'_> {
        fn block(&mut self, block: &mut Block) {
            let Block::Header(b) = block else { return };
            let (_, attr, inlines) = &mut **b;
            let mut found = Vec::new();
            strip_unused_anchors(inlines, self.fields, &mut found);
            for name in found {
                if !attr.id.is_empty() && name != attr.id && !name.eq_ignore_ascii_case("_GoBack") {
                    self.retarget.insert(name, attr.id.clone());
                }
            }
        }
    }
    let mut fields = Fields(HashSet::new());
    for block in blocks.iter() {
        weavon_ast::walk::query(block, &mut fields);
    }
    let mut headings = Headings {
        fields: &fields.0,
        retarget,
    };
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut headings);
    }
    if !retarget.is_empty() {
        retarget_links(blocks, retarget);
    }
}

/// Removes each anchor span of `inlines` (also inside formatting) whose
/// name is not in `keep`, and adds its name to `out`.
fn strip_unused_anchors(inlines: &mut Vec<Inline>, keep: &HashSet<Text>, out: &mut Vec<Text>) {
    inlines.retain_mut(|inl| {
        if let Some(id) = is_anchor_span(inl) {
            if keep.contains(id) {
                return true;
            }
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
            | Inline::Quoted(_, v) => strip_unused_anchors(v, keep, out),
            Inline::Link(b) => strip_unused_anchors(&mut b.1, keep, out),
            Inline::Span(b) => strip_unused_anchors(&mut b.1, keep, out),
            _ => {}
        }
        true
    });
}

/// Removes `_GoBack` anchors and each anchor right after another anchor,
/// and returns `(fragments, remaining_anchors, removed_any)`.
fn collapse_adjacent_anchors(
    blocks: &mut [Block],
    retarget: &mut HashMap<Text, Text>,
    record_retarget: bool,
) -> (HashSet<Text>, usize, bool) {
    struct Collapser<'a> {
        retarget: &'a mut HashMap<Text, Text>,
        fragments: HashSet<Text>,
        record_retarget: bool,
        remaining_anchors: usize,
        removed_any: bool,
    }
    impl weavon_ast::walk::VisitorMut for Collapser<'_> {
        fn inline(&mut self, inline: &mut Inline) {
            if let Inline::Link(b) = inline
                && let Some(frag) = b.2.url.strip_prefix('#')
                && !self.fragments.contains(frag)
            {
                self.fragments.insert(Text::new(frag));
            }
        }

        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            let mut prev_anchor: Option<Text> = None;
            inlines.retain(|inl| {
                if let Some(id) = is_anchor_span(inl) {
                    if id.eq_ignore_ascii_case("_GoBack") {
                        self.removed_any = true;
                        return false;
                    }
                    if let Some(keep) = &prev_anchor {
                        if self.record_retarget && id != keep.as_str() {
                            self.retarget.insert(Text::from(id), keep.clone());
                        }
                        self.removed_any = true;
                        return false;
                    }
                    prev_anchor = Some(Text::from(id));
                    self.remaining_anchors += 1;
                    true
                } else {
                    prev_anchor = None;
                    true
                }
            });
        }
    }
    let mut visitor = Collapser {
        retarget,
        fragments: HashSet::new(),
        record_retarget,
        remaining_anchors: 0,
        removed_any: false,
    };
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut visitor);
    }
    (
        visitor.fragments,
        visitor.remaining_anchors,
        visitor.removed_any,
    )
}

/// Follows the retarget chain of `frag`, at most 17 steps.
fn retarget_chain_end<'a>(retarget: &'a HashMap<Text, Text>, frag: &'a str) -> &'a str {
    let mut cur = frag;
    let mut steps = 0usize;
    while let Some(next) = retarget.get(cur) {
        cur = next.as_str();
        steps += 1;
        if steps > 16 {
            break;
        }
    }
    cur
}

fn retarget_links(blocks: &mut [Block], retarget: &HashMap<Text, Text>) {
    struct Retargeter<'a>(&'a HashMap<Text, Text>);
    impl weavon_ast::walk::VisitorMut for Retargeter<'_> {
        fn inline(&mut self, inline: &mut Inline) {
            if let Inline::Link(b) = inline
                && let Some(frag) = b.2.url.strip_prefix('#')
            {
                let cur = retarget_chain_end(self.0, frag);
                if cur != frag {
                    let mut url = Text::default();
                    url.push('#');
                    url.push_str(cur);
                    b.2.url = url;
                }
            }
        }
    }
    let mut visitor = Retargeter(retarget);
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut visitor);
    }
}

fn prune_unreferenced_anchors(blocks: &mut [Block], referenced: &HashSet<Text>) -> bool {
    struct Pruner<'a> {
        referenced: &'a HashSet<Text>,
        pruned_any: bool,
    }
    impl weavon_ast::walk::VisitorMut for Pruner<'_> {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            inlines.retain(|inl| {
                if let Some(id) = is_anchor_span(inl) {
                    let keep = self.referenced.contains(id);
                    if !keep {
                        self.pruned_any = true;
                    }
                    keep
                } else {
                    true
                }
            });
        }
    }
    let mut pruner = Pruner {
        referenced,
        pruned_any: false,
    };
    for block in blocks.iter_mut() {
        weavon_ast::walk::walk_mut(block, &mut pruner);
    }
    pruner.pruned_any
}
