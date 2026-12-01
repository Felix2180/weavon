use weavon_ast::{Attr, Block, Caption, Inline, ListAttributes, Text};
use weavon_core::shared::stringify;
use weavon_core::{Error, Result, TrackChanges};

use super::formatting::{is_space, normalize_inline_list, push_normalized_inline, trim_para_edges};
use super::{BodyItem, Converter, ListCounters, ParaMarkChange, ParsedPara, reset_deeper_lists};
use crate::numbering::ListKind;
use crate::styles::heading_info;

impl<'a, 'b> Converter<'a, 'b> {
    pub(super) fn build_blocks(
        &self,
        items: Vec<BodyItem>,
        allow_meta: bool,
        allow_lists: bool,
    ) -> Result<Vec<Block>> {
        let merged = self.merge_tracked_and_dropcap_paragraphs(items);
        let mut blocks = Vec::new();
        let mut list_counters = ListCounters::new();
        let mut in_bibl = false;
        let mut idx = 0usize;

        while idx < merged.len() {
            if in_bibl {
                if let BodyItem::Para(p) = &merged[idx]
                    && p.is_bibl_end
                {
                    in_bibl = false;
                }
                idx += 1;
                continue;
            }
            let current = &merged[idx];
            if let BodyItem::Para(p) = current
                && p.is_bibl_start
            {
                in_bibl = !p.is_bibl_end;
                idx += 1;
                continue;
            }
            let next = merged.get(idx + 1);
            let table = match (current, next) {
                (BodyItem::Para(p), Some(BodyItem::Table(table, level)))
                | (BodyItem::Table(table, level), Some(BodyItem::Para(p)))
                    if is_caption_style(&p.style_names) =>
                {
                    Some((table, level, Some(p)))
                }
                (BodyItem::Table(table, level), _) => Some((table, level, None)),
                _ => None,
            };
            if let Some((table, level, caption)) = table {
                if let Some(level) = level {
                    reset_deeper_lists(&mut list_counters, *level);
                }
                let mut table = table.clone();
                if let Some(p) = caption {
                    table.caption.long = caption_blocks(p);
                }
                blocks.push(Block::Table(table));
                idx += 1;
                if let Some(p) = caption {
                    blocks.extend(p.extra_blocks.clone());
                    idx += 1;
                }
                continue;
            }

            if let BodyItem::Para(p) = current {
                let extra = p.extra_blocks.clone();

                if !p.caption_blocks.is_empty()
                    && let Some(fig) = try_make_figure(&p.inlines, &p.caption_blocks)
                {
                    blocks.push(fig);
                    blocks.extend(extra);
                    idx += 1;
                    continue;
                }
                if is_image_only_inlines(&p.inlines)
                    && let Some(BodyItem::Para(next_p)) = merged.get(idx + 1)
                    && is_caption_style(&next_p.style_names)
                    && !next_p.inlines.is_empty()
                    && let Some(fig) =
                        try_make_figure(&p.inlines, &[Block::Para(next_p.inlines.clone())])
                {
                    blocks.extend(extra);
                    blocks.push(fig);
                    blocks.extend(next_p.extra_blocks.clone());
                    idx += 2;
                    continue;
                }

                if is_source_code_style(&p.style_names) {
                    if self.keep_styles() {
                        let code = stringify(&p.inlines);
                        let name = primary_style_name(&p.style_names).unwrap_or("Source Code");
                        blocks.push(Block::Div(
                            Attr::new("", vec![], vec![("custom-style".into(), name.into())]),
                            vec![Block::CodeBlock(Attr::default(), code)],
                        ));
                        if p.rule {
                            blocks.push(Block::HorizontalRule);
                        }
                        blocks.extend(extra);
                        idx += 1;
                    } else {
                        let mut lines = vec![stringify(&p.inlines)];
                        let mut end = idx + 1;
                        let mut rule = p.rule;
                        while !rule && let Some(BodyItem::Para(next_p)) = merged.get(end) {
                            if is_source_code_style(&next_p.style_names) {
                                lines.push(stringify(&next_p.inlines));
                                rule = next_p.rule;
                                end += 1;
                            } else {
                                break;
                            }
                        }
                        let joined = lines.join("\n");
                        if !joined.is_empty() || self.empty_paragraphs() {
                            blocks.push(Block::CodeBlock(Attr::default(), joined));
                        }
                        if rule {
                            blocks.push(Block::HorizontalRule);
                        }
                        blocks.extend(extra);
                        idx = end;
                    }
                    continue;
                }

                let effective_inlines = trim_para_edges(p.inlines.clone());
                if effective_inlines.is_empty() {
                    blocks.extend(extra);
                    if p.rule {
                        blocks.push(Block::HorizontalRule);
                    } else if self.empty_paragraphs() {
                        blocks.push(Block::Para(Vec::new()));
                    }
                    idx += 1;
                    continue;
                }

                if allow_meta && let Some(meta_key) = meta_style_key(&p.style_names) {
                    blocks.push(Block::Div(
                        Attr::new(
                            "",
                            vec!["__docx_meta".into()],
                            vec![("key".into(), meta_key.into())],
                        ),
                        vec![Block::Para(p.inlines.clone())],
                    ));
                    blocks.extend(extra);
                    idx += 1;
                    continue;
                }

                if let Some((level, custom_class)) =
                    heading_info(&p.style_names, p.props.outline_lvl)
                {
                    let classes = custom_class.into_iter().collect();
                    blocks.push(Block::Header(
                        level,
                        Attr::new("", classes, vec![]),
                        p.inlines.clone(),
                    ));
                    blocks.extend(extra);
                    idx += 1;
                    continue;
                }

                if is_def_term_style(&p.style_names) {
                    let (dl, next_idx) = self.consume_definition_list(&merged, idx);
                    blocks.push(dl);
                    idx = next_idx;
                    continue;
                }

                if allow_lists && let Some((num_id, ilvl, kind)) = self.para_list_info(p) {
                    let (list_block, next_idx) = self.consume_list(
                        &merged,
                        idx,
                        &num_id,
                        ilvl,
                        kind,
                        &mut list_counters,
                        0,
                    )?;
                    blocks.push(list_block);
                    idx = next_idx;
                    continue;
                }

                if is_blockquote_para(p) {
                    let mut quote_paras = vec![Block::Para(p.inlines.clone())];
                    let style_name = primary_style_name(&p.style_names).map(str::to_owned);
                    let explicit = p.props.has_explicit_style;
                    let mut end = idx + 1;
                    let mut rule = p.rule;
                    if !self.keep_styles() {
                        while !rule && let Some(BodyItem::Para(next_p)) = merged.get(end) {
                            if is_blockquote_para(next_p) && !next_p.inlines.is_empty() {
                                quote_paras.push(Block::Para(next_p.inlines.clone()));
                                rule = next_p.rule;
                                end += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    let bq = Block::BlockQuote(quote_paras);
                    if self.keep_styles()
                        && explicit
                        && let Some(sn) = style_name
                        && !is_compact_style_name(&sn)
                    {
                        blocks.push(Block::Div(
                            Attr::new("", vec![], vec![("custom-style".into(), sn)]),
                            vec![bq],
                        ));
                    } else {
                        blocks.push(bq);
                    }
                    if rule {
                        blocks.push(Block::HorizontalRule);
                    }
                    blocks.extend(extra);
                    idx = end;
                    continue;
                }

                blocks.extend(extra);
                let is_compact = is_compact_style(&p.style_names);
                let para = if is_compact {
                    Block::Plain(p.inlines.clone())
                } else {
                    Block::Para(p.inlines.clone())
                };
                if self.keep_styles()
                    && p.props.has_explicit_style
                    && !is_compact
                    && let Some(sn) = primary_style_name(&p.style_names)
                {
                    blocks.push(Block::Div(
                        Attr::new("", vec![], vec![("custom-style".into(), sn.into())]),
                        vec![para],
                    ));
                } else {
                    blocks.push(para);
                }
                if p.rule {
                    blocks.push(Block::HorizontalRule);
                }
                idx += 1;
            }
        }
        Ok(blocks)
    }

    /// Merges adjacent paragraphs for tracked paragraph-mark changes (with a Space)
    /// and drop-cap frames (without a Space), in O(n).
    fn merge_tracked_and_dropcap_paragraphs(&self, items: Vec<BodyItem>) -> Vec<BodyItem> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum MergeMode {
            None,
            WithSpace,
            Direct,
        }
        let mut out: Vec<BodyItem> = Vec::with_capacity(items.len());
        let mut mode = MergeMode::None;

        for item in items {
            match item {
                BodyItem::Para(mut p) => {
                    let next_mode = if p.props.drop_cap {
                        MergeMode::Direct
                    } else {
                        match (&self.options.track_changes, &p.mark_change) {
                            (TrackChanges::RejectChanges, ParaMarkChange::Inserted(_))
                            | (TrackChanges::AcceptChanges, ParaMarkChange::Deleted(_)) => {
                                MergeMode::WithSpace
                            }
                            _ => MergeMode::None,
                        }
                    };
                    let mut drop_cap_rule = false;
                    if mode != MergeMode::None
                        && let Some(BodyItem::Para(prev)) = out.last_mut()
                    {
                        if mode == MergeMode::WithSpace
                            && !prev.inlines.is_empty()
                            && !p.inlines.is_empty()
                            && !prev.inlines.last().is_some_and(is_space)
                            && !p.inlines.first().is_some_and(is_space)
                        {
                            prev.inlines.push(Inline::Space);
                        }
                        if mode == MergeMode::Direct {
                            // Keep target paragraph's properties (dropcap inherits body para props).
                            // The rule of the target follows the merged block; the rule of the
                            // drop cap comes before it.
                            prev.props = p.props;
                            prev.style_names = p.style_names;
                            drop_cap_rule = std::mem::replace(&mut prev.rule, p.rule);
                        }
                        for inl in p.inlines {
                            push_normalized_inline(&mut prev.inlines, inl);
                        }
                        prev.extra_blocks.extend(p.extra_blocks);
                        prev.caption_blocks.extend(p.caption_blocks);
                        mode = next_mode;
                        if drop_cap_rule {
                            out.insert(
                                out.len().saturating_sub(1),
                                BodyItem::Para(ParsedPara::rule_only()),
                            );
                        }
                    } else {
                        p.inlines = normalize_inline_list(p.inlines);
                        out.push(BodyItem::Para(p));
                        mode = next_mode;
                    }
                }
                other => {
                    mode = MergeMode::None;
                    out.push(other);
                }
            }
        }
        out
    }

    pub(super) fn para_list_info(&self, p: &ParsedPara) -> Option<(Text, i64, ListKind)> {
        if heading_info(&p.style_names, p.props.outline_lvl).is_some() {
            return None;
        }
        let num_pr = p.props.num_pr.as_ref()?;
        let kind = self.numbering.resolve(&num_pr.num_id, num_pr.ilvl)?;
        Some((num_pr.num_id.clone(), num_pr.ilvl, kind))
    }

    fn consume_definition_list(&self, items: &[BodyItem], start_idx: usize) -> (Block, usize) {
        let mut entries: Vec<(Vec<Inline>, Vec<Vec<Block>>)> = Vec::new();
        let mut idx = start_idx;
        while idx < items.len() {
            let BodyItem::Para(p) = &items[idx] else {
                break;
            };
            if !is_def_term_style(&p.style_names) {
                break;
            }
            let term = p.inlines.clone();
            idx += 1;
            let mut def_blocks: Vec<Block> = Vec::new();
            while let Some(BodyItem::Para(dp)) = items.get(idx) {
                if is_def_body_style(&dp.style_names) {
                    let b = if is_compact_style(&dp.style_names) {
                        Block::Plain(dp.inlines.clone())
                    } else {
                        Block::Para(dp.inlines.clone())
                    };
                    def_blocks.push(b);
                    idx += 1;
                } else {
                    break;
                }
            }
            let defs = if def_blocks.is_empty() {
                Vec::new()
            } else {
                vec![def_blocks]
            };
            entries.push((term, defs));
        }
        (Block::DefinitionList(entries), idx)
    }

    #[allow(clippy::too_many_arguments)]
    fn consume_list(
        &self,
        items: &[BodyItem],
        start_idx: usize,
        root_num_id: &str,
        root_ilvl: i64,
        root_kind: ListKind,
        counters: &mut ListCounters,
        list_depth: usize,
    ) -> Result<(Block, usize)> {
        let max_depth = self.context.limits.max_nesting_depth;
        if list_depth >= max_depth {
            return Err(Error::Parse(format!(
                "DOCX list nesting exceeded limit of {max_depth} levels"
            )));
        }
        let mut list_items: Vec<Vec<Block>> = Vec::new();
        let mut idx = start_idx;
        let abstract_id = self
            .numbering
            .abstract_id(root_num_id)
            .unwrap_or(root_num_id);

        let effective_start = match &root_kind {
            ListKind::Ordered { start, .. } => {
                if self.numbering.has_start_override(root_num_id, root_ilvl) {
                    *start
                } else if let Some(&prev) = counters
                    .get(&root_ilvl)
                    .and_then(|ids| ids.get(abstract_id))
                {
                    prev + 1
                } else {
                    *start
                }
            }
            ListKind::Bullet { .. } => 1,
        };

        let mut item_count = 0i64;
        // The left indent of the paragraph of the open item: its direct
        // indent, else the indent of its list level, else the indent of its
        // style. `None` (no indent) does not match an explicit zero.
        let mut item_indent = None;
        while idx < items.len() {
            let BodyItem::Para(p) = &items[idx] else {
                break;
            };
            if let Some((num_id, ilvl, kind)) = self.para_list_info(p) {
                if ilvl < root_ilvl {
                    break;
                }
                if ilvl == root_ilvl {
                    let compatible = match (&root_kind, &kind) {
                        (ListKind::Bullet { checkbox: c1 }, ListKind::Bullet { checkbox: c2 }) => {
                            num_id == root_num_id || (c1.is_some() && c2.is_some())
                        }
                        (
                            ListKind::Ordered {
                                style: s1,
                                delim: d1,
                                ..
                            },
                            ListKind::Ordered {
                                style: s2,
                                delim: d2,
                                ..
                            },
                        ) => {
                            s1 == s2
                                && d1 == d2
                                && self.numbering.abstract_id(&num_id) == Some(abstract_id)
                        }
                        _ => false,
                    };
                    if !compatible && idx > start_idx {
                        break;
                    }
                    reset_deeper_lists(counters, root_ilvl);
                    let mut inlines = p.inlines.clone();
                    if let ListKind::Bullet {
                        checkbox: Some(box_sym),
                    } = kind
                    {
                        let mut prefixed = vec![Inline::Str(box_sym.into()), Inline::Space];
                        prefixed.extend(inlines);
                        inlines = prefixed;
                    }
                    let block = if is_compact_style(&p.style_names) {
                        Block::Plain(inlines)
                    } else {
                        Block::Para(inlines)
                    };
                    let mut entry = vec![block];
                    if p.rule {
                        entry.push(Block::HorizontalRule);
                    }
                    entry.extend(p.extra_blocks.clone());
                    list_items.push(entry);
                    item_indent = p
                        .props
                        .direct_indent_left
                        .or_else(|| self.numbering.indent(&num_id, ilvl))
                        .or(p.props.indent_left);
                    item_count += 1;
                    idx += 1;
                } else {
                    let (nested, next_idx) = self.consume_list(
                        items,
                        idx,
                        &num_id,
                        ilvl,
                        kind,
                        counters,
                        list_depth + 1,
                    )?;
                    if let Some(last) = list_items.last_mut() {
                        last.push(nested);
                    } else {
                        list_items.push(vec![nested]);
                    }
                    idx = next_idx;
                }
            } else if !self.empty_paragraphs()
                && !p.rule
                && p.extra_blocks.is_empty()
                && !p.is_bibl_start
                && !is_source_code_style(&p.style_names)
                && p.inlines
                    .iter()
                    .all(|inline| is_space(inline) || matches!(inline, Inline::LineBreak))
            {
                idx += 1;
            } else if !p.inlines.is_empty()
                && heading_info(&p.style_names, p.props.outline_lvl).is_none()
                && (p
                    .props
                    .num_pr
                    .as_ref()
                    .is_some_and(|np| np.num_id == "0" || np.ilvl >= root_ilvl)
                    || (p.props.indent_left.is_some() && p.props.indent_left == item_indent))
                && let Some(last) = list_items.last_mut()
            {
                // Continuation paragraph inside a list item (deleted bullet,
                // dummy bullet, or follow-up whose direct or style indent is
                // the indent of the open item: an outer level takes the
                // indent of its own item).
                let cont = if is_compact_style(&p.style_names) {
                    Block::Plain(p.inlines.clone())
                } else {
                    Block::Para(p.inlines.clone())
                };
                last.push(cont);
                if p.rule {
                    last.push(Block::HorizontalRule);
                }
                last.extend(p.extra_blocks.clone());
                idx += 1;
            } else {
                break;
            }
        }

        let block = match root_kind {
            ListKind::Bullet { .. } => Block::BulletList(list_items),
            ListKind::Ordered { style, delim, .. } => {
                if item_count > 0 {
                    counters
                        .entry(root_ilvl)
                        .or_default()
                        .insert(Text::from(abstract_id), effective_start + item_count - 1);
                }
                Block::OrderedList(
                    ListAttributes {
                        start: effective_start,
                        style,
                        delim,
                    },
                    list_items,
                )
            }
        };
        Ok((block, idx))
    }
}

fn is_image_only_inlines(inlines: &[Inline]) -> bool {
    let trimmed = trim_para_edges(inlines.to_vec());
    trimmed.len() == 1 && matches!(trimmed[0], Inline::Image(..))
}

fn try_make_figure(inlines: &[Inline], caption_blocks: &[Block]) -> Option<Block> {
    let trimmed = trim_para_edges(inlines.to_vec());
    let has_image = trimmed.iter().any(|i| matches!(i, Inline::Image(..)));
    if !has_image {
        return None;
    }
    Some(Block::Figure(
        Attr::default(),
        Caption {
            short: None,
            long: caption_blocks.to_vec(),
        },
        vec![Block::Plain(trimmed)],
    ))
}

fn primary_style_name(names: &[Text]) -> Option<&str> {
    names.first().map(String::as_str)
}

fn is_compact_style_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("Compact")
}

fn is_compact_style(names: &[Text]) -> bool {
    names.first().is_some_and(|n| is_compact_style_name(n))
}

pub(super) fn is_source_code_style(names: &[Text]) -> bool {
    names
        .iter()
        .any(|n| n.eq_ignore_ascii_case("Source Code") || n.eq_ignore_ascii_case("SourceCode"))
}

fn caption_blocks(p: &ParsedPara) -> Vec<Block> {
    let text = (!p.inlines.is_empty()).then(|| Block::Para(p.inlines.clone()));
    let rule = p.rule.then_some(Block::HorizontalRule);
    text.into_iter().chain(rule).collect()
}

pub(super) fn is_caption_style(names: &[Text]) -> bool {
    names.iter().any(|n| {
        let l = n.to_ascii_lowercase();
        l == "caption" || l == "table caption" || l == "image caption"
    })
}

fn is_def_term_style(names: &[Text]) -> bool {
    names
        .first()
        .is_some_and(|n| n.eq_ignore_ascii_case("Definition Term"))
}

fn is_def_body_style(names: &[Text]) -> bool {
    names
        .first()
        .is_some_and(|n| n.eq_ignore_ascii_case("Definition"))
}

fn is_blockquote_para(p: &ParsedPara) -> bool {
    if p.style_names.iter().any(|n| {
        matches!(
            n.to_ascii_lowercase().as_str(),
            "block text" | "quote" | "intense quote" | "quotation" | "blockquote" | "cita"
        )
    }) {
        return true;
    }
    // Direct paragraph left indent relative to the style's own indent (oracle-verified):
    // Only triggers when `w:pPr/w:ind/@w:left` is directly present on the paragraph,
    // `direct_left - direct_hanging > 0`, and `direct_left - direct_hanging > style_indent_left`.
    // Both indents come from the document, so the difference uses `i128`.
    if p.props.num_pr.is_none()
        && let Some(direct_left) = p.props.direct_indent_left
    {
        let eff = i128::from(direct_left) - i128::from(p.props.direct_indent_hanging.unwrap_or(0));
        if eff > 0 && eff > i128::from(p.props.style_indent_left) {
            return true;
        }
    }
    false
}

fn meta_style_key(names: &[Text]) -> Option<&'static str> {
    for n in names {
        match n.to_ascii_lowercase().as_str() {
            "title" => return Some("title"),
            "subtitle" => return Some("subtitle"),
            "author" => return Some("author"),
            "date" => return Some("date"),
            "abstract" => return Some("abstract"),
            _ => {}
        }
    }
    None
}
