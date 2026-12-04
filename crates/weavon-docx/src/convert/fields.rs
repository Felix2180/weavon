use std::sync::Arc;

use weavon_ast::json::{JsonValue, JsonWriter, parse_value};
use weavon_ast::{Attr, Citation, CitationMode, Inline, Text};
use weavon_core::{Error, Result};

use super::Converter;
use super::formatting::{normalize_inline_list, tokenize_text_preserving_edges};
use super::runs::{RawInline, strip_hyperlink_underline};

fn has_any_field(items: &[RawInline]) -> bool {
    items.iter().any(|item| match item {
        RawInline::FldBegin
        | RawInline::FldSeparate
        | RawInline::FldEnd
        | RawInline::FldInstr(_) => true,
        RawInline::Tracked { items, .. } | RawInline::Link { items, .. } => has_any_field(items),
        _ => false,
    })
}

impl<'a, 'b> Converter<'a, 'b> {
    pub(super) fn resolve_fields(
        &mut self,
        items: Vec<RawInline>,
    ) -> Result<(Vec<RawInline>, SeqInfo)> {
        let mut seq = SeqInfo::default();
        let resolved = self.resolve_fields_inner(items, &mut seq, 0)?;
        Ok((resolved, seq))
    }

    fn resolve_fields_inner(
        &mut self,
        items: Vec<RawInline>,
        seq: &mut SeqInfo,
        field_depth: usize,
    ) -> Result<Vec<RawInline>> {
        let max_depth = self.context.limits.max_nesting_depth;
        if field_depth > max_depth {
            return Err(Error::Parse(
                format!("DOCX field nesting exceeded limit of {max_depth} levels").into(),
            ));
        }
        // Without any fields anywhere in `items` (including inside links and
        // tracked spans), each item stays as it is.
        if !has_any_field(&items) {
            return Ok(items);
        }
        let mut out: Vec<RawInline> = Vec::with_capacity(items.len());
        let mut stack: Vec<ActiveFieldSlot> = Vec::new();

        for item in items {
            match item {
                RawInline::FldBegin => {
                    if stack.len() >= max_depth {
                        return Err(Error::Parse(
                            format!("DOCX field nesting exceeded limit of {max_depth} levels")
                                .into(),
                        ));
                    }
                    stack.push(ActiveFieldSlot {
                        instr: String::new(),
                        in_result: false,
                        result: Vec::new(),
                    });
                }
                RawInline::FldSeparate => {
                    if let Some(top) = stack.last_mut() {
                        top.in_result = true;
                    }
                }
                RawInline::FldInstr(text) => {
                    if let Some(top) = stack.last_mut()
                        && !top.in_result
                    {
                        top.instr.push_str(&text);
                    }
                }
                RawInline::FldEnd => {
                    if let Some(field) = stack.pop() {
                        let produced = self.finish_field(field.instr, field.result, seq);
                        if let Some(parent) = stack.last_mut() {
                            if parent.in_result {
                                parent.result.extend(produced);
                            }
                        } else {
                            out.extend(produced);
                        }
                    } else {
                        // Closing a field that started in an earlier paragraph (e.g. ZOTERO_BIBL).
                        seq.is_bibl_end = true;
                    }
                }
                RawInline::Tracked { class, info, items } => {
                    let inner = self.resolve_fields_inner(items, seq, field_depth + 1)?;
                    let wrapped = RawInline::Tracked {
                        class,
                        info,
                        items: inner,
                    };
                    push_field_item(&mut stack, &mut out, wrapped);
                }
                RawInline::Link {
                    target,
                    title,
                    items,
                } => {
                    let inner = self.resolve_fields_inner(items, seq, field_depth + 1)?;
                    let wrapped = RawInline::Link {
                        target,
                        title,
                        items: inner,
                    };
                    push_field_item(&mut stack, &mut out, wrapped);
                }
                other => {
                    push_field_item(&mut stack, &mut out, other);
                }
            }
        }
        for field in stack {
            let upper = field.instr.trim().to_ascii_uppercase();
            if self.citations_enabled()
                && (upper.starts_with("ADDIN ZOTERO_BIBL")
                    || upper.starts_with("ADDIN MENDELEY BIBLIOGRAPHY")
                    || upper.contains("CSL_BIBLIOGRAPHY"))
            {
                seq.is_bibl_start = true;
            } else {
                out.extend(field.result);
            }
        }
        Ok(out)
    }

    fn finish_field(
        &mut self,
        instr: String,
        mut result: Vec<RawInline>,
        seq: &mut SeqInfo,
    ) -> Vec<RawInline> {
        let trimmed = instr.trim();
        let upper = trimmed.to_ascii_uppercase();

        if self.shadow.is_some()
            && matches!(
                upper.split_whitespace().next(),
                Some("SEQ" | "REF" | "PAGEREF")
            )
        {
            seq.has_any |= upper.starts_with("SEQ ");
            let mut display = if let Some(anchor) = parse_ref_instr(trimmed)
                && !upper.starts_with("SEQ ")
            {
                vec![RawInline::Link {
                    target: format!("#{anchor}").into(),
                    title: Text::default(),
                    items: result,
                }]
            } else {
                result
            };
            let inlines = self.render_raw_inlines(&mut display);
            return vec![self.preserve_field(trimmed, inlines, false)];
        }

        if upper.starts_with("SEQ ") {
            seq.has_any = true;
            return result;
        }

        if upper.starts_with("XE ") {
            let args = split_field_args(trimmed[3..].trim());
            if let Some(entry) = args.first() {
                return vec![RawInline::Inline(Inline::span(
                    Attr::new(
                        "",
                        vec!["indexref".into()],
                        vec![("entry".into(), entry.clone())],
                    ),
                    Vec::new(),
                ))];
            }
            return Vec::new();
        }

        if upper.starts_with("HYPERLINK ") {
            if let Some((target, title)) = parse_hyperlink_instr(trimmed) {
                let stripped = strip_hyperlink_underline(result);
                return vec![RawInline::Link {
                    target,
                    title,
                    items: stripped,
                }];
            }
            return result;
        }

        if (upper.starts_with("PAGEREF ") || upper.starts_with("REF "))
            && let Some(anchor) = parse_ref_instr(trimmed)
        {
            let mut target = Text::default();
            target.push('#');
            target.push_str(&anchor);
            return vec![RawInline::Link {
                target,
                title: Text::default(),
                items: result,
            }];
        }

        let zotero = upper.starts_with("ADDIN ZOTERO_ITEM CSL_CITATION");
        if (self.citations_enabled() || (self.shadow.is_some() && zotero))
            && upper.starts_with("ADDIN ")
        {
            if upper.starts_with("ADDIN ZOTERO_BIBL")
                || upper.starts_with("ADDIN MENDELEY BIBLIOGRAPHY")
                || upper.contains("CSL_BIBLIOGRAPHY")
            {
                return Vec::new();
            }
            if let Some(cite) = self.parse_csl_citation(trimmed, &mut result) {
                return vec![if zotero && self.shadow.is_some() {
                    self.preserve_field(trimmed, vec![cite], true)
                } else {
                    RawInline::Inline(cite)
                }];
            }
        }

        result
    }

    fn preserve_field(
        &mut self,
        instruction: &str,
        content: Vec<Inline>,
        zotero: bool,
    ) -> RawInline {
        let Some(shadow) = &mut self.shadow else {
            return RawInline::Inline(Inline::span(Attr::default(), content));
        };
        let fields = if zotero {
            &mut shadow.zotero_fields
        } else {
            &mut shadow.live_fields
        };
        let key = format!(
            "{}-{}",
            if zotero { "zotero" } else { "field" },
            fields.len() + 1
        );
        fields.insert(key.as_str().into(), Arc::from(instruction));
        RawInline::Inline(Inline::span(
            crate::shadow::field_attr(&key, instruction),
            content,
        ))
    }

    fn parse_csl_citation(&mut self, instr: &str, result: &mut Vec<RawInline>) -> Option<Inline> {
        let json_start = instr.find('{')?;
        let tape = parse_value(&instr[json_start..], self.context.limits.max_nesting_depth).ok()?;
        let val = tape.root();
        let items = val.lookup("citationItems")?.as_array()?;
        let mut citations = Vec::new();
        let i64_to_text = |n: i64| {
            use std::fmt::Write;
            let mut out = Text::default();
            let _ = write!(out, "{n}");
            out
        };
        let id_from = |v: JsonValue<'_>| {
            v.as_str()
                .map(Text::new)
                .or_else(|| v.as_i64().map(i64_to_text))
        };
        for item in items {
            let id = item
                .lookup("id")
                .and_then(id_from)
                .or_else(|| {
                    item.lookup("itemData")
                        .and_then(|d| d.lookup("id"))
                        .and_then(id_from)
                })
                .unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            if let Some(item_data) = item.lookup("itemData") {
                let mut writer = JsonWriter::new();
                writer.array(|w| {
                    w.item(|w| {
                        if item_data.is_object() {
                            w.object(|w| {
                                // Pandoc keys each reference by the citationItem's `id`.
                                w.field_str("id", &id);
                                for (key, value) in item_data.entries() {
                                    if key != "id" {
                                        w.field(key, |w| {
                                            w.value(value);
                                        });
                                    }
                                }
                            });
                        } else {
                            w.value(item_data);
                        }
                    });
                });
                let arr_json = writer.into_string();
                if let Ok(refs) = weavon_citeproc::csljson::read_references(
                    &arr_json,
                    self.context.limits.max_nesting_depth,
                ) {
                    for r in refs {
                        let ref_id = Text::new(&r.id);
                        self.references
                            .insert(ref_id, weavon_citeproc::csljson::reference_to_meta(&r));
                    }
                }
            }
            let prefix = item
                .lookup("prefix")
                .and_then(|v| v.as_str())
                .map(|s| normalize_inline_list(tokenize_text_preserving_edges(s)))
                .unwrap_or_default();
            let mut suffix_inlines = Vec::new();
            if let Some(locator) = item.lookup("locator").and_then(|v| v.as_str())
                && !locator.is_empty()
            {
                suffix_inlines.push(Inline::Str(",".into()));
                suffix_inlines.push(Inline::Space);
                if let Some(label) = item.lookup("label").and_then(|v| v.as_str())
                    && !label.is_empty()
                {
                    suffix_inlines.extend(tokenize_text_preserving_edges(label));
                    suffix_inlines.push(Inline::Space);
                }
                suffix_inlines.extend(tokenize_text_preserving_edges(locator));
                suffix_inlines.push(Inline::Space);
            }
            if let Some(suf) = item.lookup("suffix").and_then(|v| v.as_str())
                && !suf.is_empty()
            {
                suffix_inlines.extend(tokenize_text_preserving_edges(suf));
            }
            let suffix = normalize_inline_list(suffix_inlines);
            let mode = if item
                .lookup("suppress-author")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                CitationMode::SuppressAuthor
            } else {
                CitationMode::NormalCitation
            };
            citations.push(Citation {
                id,
                prefix,
                suffix,
                mode,
                note_num: 0,
                hash: 0,
            });
        }
        if citations.is_empty() {
            return None;
        }
        let display_inlines = self.render_raw_inlines(result);
        Some(Inline::cite(citations, display_inlines))
    }
}

#[derive(Default)]
pub(super) struct SeqInfo {
    pub(super) has_any: bool,
    pub(super) is_bibl_start: bool,
    pub(super) is_bibl_end: bool,
}

struct ActiveFieldSlot {
    instr: String,
    in_result: bool,
    result: Vec<RawInline>,
}

fn push_field_item(stack: &mut [ActiveFieldSlot], out: &mut Vec<RawInline>, item: RawInline) {
    if let Some(top) = stack.last_mut() {
        if top.in_result {
            top.result.push(item);
        }
    } else {
        out.push(item);
    }
}

/// Returns `true` for the field of a caption label: `SEQ Table` or
/// `SEQ Figure`. Pandoc keeps the label of another sequence, for example
/// `SEQ Figur`.
pub(super) fn is_caption_label(instr: &str) -> bool {
    let mut words = instr.split_whitespace();
    words
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("SEQ"))
        && matches!(words.next(), Some("Table" | "Figure"))
}

fn parse_hyperlink_instr(instr: &str) -> Option<(Text, Text)> {
    let rest = instr.trim()[9..].trim();
    let tokens = split_field_args(rest);
    let mut url: Option<Text> = None;
    let mut anchor: Option<Text> = None;
    let mut tooltip: Option<Text> = None;
    let mut i = 0usize;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "\\l" => {
                if let Some(a) = tokens.get(i + 1) {
                    anchor = Some(a.clone());
                    i += 2;
                    continue;
                }
            }
            "\\o" => {
                if let Some(t) = tokens.get(i + 1) {
                    tooltip = Some(t.clone());
                    i += 2;
                    continue;
                }
            }
            s if s.starts_with('\\') => {
                i += 1;
                continue;
            }
            other => {
                if url.is_none() {
                    url = Some(Text::new(other));
                }
            }
        }
        i += 1;
    }
    let target = match (url, anchor) {
        (Some(mut u), Some(a)) => {
            u.push('#');
            u.push_str(&a);
            u
        }
        (Some(u), None) => u,
        (None, Some(a)) => {
            let mut out = Text::default();
            out.push('#');
            out.push_str(&a);
            out
        }
        (None, None) => return None,
    };
    Some((target, tooltip.unwrap_or_default()))
}

fn parse_ref_instr(instr: &str) -> Option<Text> {
    let rest = instr.split_once(char::is_whitespace)?.1.trim();
    let tokens = split_field_args(rest);
    // Only emit a Link when the `\h` (create hyperlink) switch is present.
    if !tokens.iter().any(|t| t == "\\h") {
        return None;
    }
    tokens
        .into_iter()
        .find(|t| !t.is_empty() && !t.starts_with('\\'))
}

fn split_field_args(s: &str) -> Vec<Text> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut arg = Text::default();
            while let Some(c) = chars.next() {
                if c == '"' {
                    break;
                }
                if c == '\\'
                    && let Some(&next) = chars.peek()
                    && (next == '"' || next == '\\')
                {
                    arg.push(next);
                    chars.next();
                    continue;
                }
                arg.push(c);
            }
            out.push(arg);
        } else {
            let mut arg = Text::default();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                arg.push(c);
                chars.next();
            }
            out.push(arg);
        }
    }
    out
}
