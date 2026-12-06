//! Main DOCX-to-Pandoc AST conversion pipeline.

mod blocks;
mod document;
mod fields;
mod formatting;
mod parts;
mod runs;
mod tables;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use weavon_archive::opc::resolve_target;
use weavon_archive::xml::{XmlError, XmlLimits};
use weavon_archive::zip::{Archive, ArchiveError, ArchiveLimits};
use weavon_ast::{Attr, Block, Inline, MathType, MetaValue, Pandoc, Table, Target, Text};
use weavon_core::{
    Context, Error, Extension, OfficeFamily, OfficeShadow, ReaderOptions, Result, SourcePackage,
    TrackChanges,
};

use self::blocks::{is_caption_style, is_source_code_style};
use self::document::{
    apply_identifiers_and_bookmarks, drop_unmatched_comment_ends, extract_metadata,
    join_change_spans, nest_comment_ends,
};
use self::fields::is_caption_label;
use self::formatting::{flatten_code_inlines, push_text_tokens, trim_para_edges_in_place};
use self::parts::{
    CommentsPart, NotesPart, PartRels, choose_alternate_content, is_vml_rule, load_comments_part,
    load_notes_part, load_optional_part, load_optional_part_bytes, load_part_rels,
    parse_relationships,
};
use self::runs::{RawInline, RunAtom, make_change_span, parse_change_info};
use crate::ns::DocxNs;
use crate::numbering::Numbering;
use crate::omml::omml_to_tex;
use crate::styles::{FastRunStyle, ParaProps, StyleNames, StyleSheet, heading_info};
use crate::xml::{
    CompactDoc, ElemRef, FastLink, FastPara, FastRun, FastTextKind, KnownTag, StreamError,
    stream_docx_body,
};

const DOC_ERROR: &str = "couldn't parse docx file: DocxError";
const DEFAULT_PAGE_WIDTH: f64 = 9360.0;

/// Reads a DOCX binary archive into a [`Pandoc`] document.
pub fn read_docx(bytes: &[u8], options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
    if bytes.len() as u64 > context.limits.max_input_size {
        return Err(Error::Parse(
            format!(
                "DOCX input size {} exceeds limit of {} bytes",
                bytes.len(),
                context.limits.max_input_size
            )
            .into(),
        ));
    }

    let mut zip = Archive::open(bytes, ArchiveLimits::from_limits(&context.limits))
        .map_err(map_open_error)?;
    let source = if context.preserve_office_shadow() {
        context.office_shadow = None;
        let mut entries = BTreeMap::new();
        let names: Vec<_> = zip.entry_names().into_iter().map(str::to_owned).collect();
        for name in names {
            context.check_deadline()?;
            if let Some(bytes) = zip.read(&name).map_err(map_read_error)? {
                entries.insert(name, bytes);
            }
        }
        Some(Arc::new(SourcePackage { entries }))
    } else {
        None
    };
    let mut archive = match &source {
        Some(source) => PartSource::Snapshot(source),
        None => PartSource::Zip(Box::new(zip)),
    };
    let xml_limits = XmlLimits::from_limits(&context.limits);

    let root_rels_bytes = archive
        .read("_rels/.rels")
        .map_err(map_read_error)?
        .ok_or_else(|| Error::Some(DOC_ERROR.into()))?;
    let root_rels_doc = parse_xml_strict(root_rels_bytes, &xml_limits)?;
    let root_rels = parse_relationships(&root_rels_doc);
    let main_target = root_rels
        .iter()
        .find(|r| !r.external && r.kind.ends_with("/officeDocument"))
        .map(|r| r.target.as_str())
        .ok_or_else(|| Error::Some(DOC_ERROR.into()))?;
    let main_part = resolve_target("", main_target).ok_or_else(|| Error::Some(DOC_ERROR.into()))?;
    drop(root_rels_doc);

    let doc_rels = load_part_rels(&mut archive, &main_part, &xml_limits);
    let styles = load_optional_part(&mut archive, &main_part, &doc_rels, "/styles", &xml_limits)
        .map(|doc| StyleSheet::parse_with_limits(&doc, xml_limits.max_nodes))
        .unwrap_or_default();
    let numbering = load_optional_part_bytes(&mut archive, &main_part, &doc_rels, "/numbering")
        .and_then(|bytes| Numbering::parse_bytes(bytes, &xml_limits))
        .unwrap_or_default();

    let footnotes = load_notes_part(
        &mut archive,
        &main_part,
        &doc_rels,
        "/footnotes",
        "footnote",
        &xml_limits,
    );
    let endnotes = load_notes_part(
        &mut archive,
        &main_part,
        &doc_rels,
        "/endnotes",
        "endnote",
        &xml_limits,
    );
    let comments = load_comments_part(&mut archive, &main_part, &doc_rels, &xml_limits);

    let main_bytes = archive
        .read(&main_part)
        .map_err(map_read_error)?
        .ok_or_else(|| Error::Some(DOC_ERROR.into()))?;

    let max_expanded_nodes = context.limits.max_table_cells.saturating_mul(2).max(50_000);
    let max_expanded_text_bytes = context.limits.max_archive_size;
    let native = context.compat_mode().is_native();
    let native_features = native || options.native_features;
    // Accept and reject modes must regenerate revision-bearing documents.
    // Replaying the package could also restore revisions outside the body.
    let shadow = source
        .as_ref()
        .filter(|source| {
            options.track_changes == TrackChanges::AllChanges || !has_revisions(source, &main_part)
        })
        .map(|source| OfficeShadow::new(OfficeFamily::Docx, Arc::clone(source)));
    let replay = shadow.is_some();
    let mut raw_xml = replay.then(Vec::new);
    let mut conv = Converter {
        archive: &mut archive,
        shadow,
        context,
        options,
        styles: &styles,
        numbering: &numbering,
        footnotes: &footnotes,
        endnotes: &endnotes,
        comments: &comments,
        active_notes: Default::default(),
        active_comments: HashSet::new(),
        expanded_nodes_used: 0,
        max_expanded_nodes,
        expanded_text_bytes_used: 0,
        max_expanded_text_bytes,
        media_cache: HashMap::new(),
        raw_scratch: Vec::new(),
        run_atoms: Vec::new(),
        run_text_buf: String::with_capacity(512),
        inline_scratch: Vec::with_capacity(64),
        table_cells_used: 0,
        depth: 0,
        page_width: DEFAULT_PAGE_WIDTH,
        references: BTreeMap::new(),
        loose_comments: native_features.then(Vec::new),
        has_anchors: false,
        has_notes: false,
        has_tracked_changes: false,
        has_comments: false,
        has_mergeable_para: false,
        has_needs_normalize: false,
        has_meta_divs: false,
        has_headings: false,
        has_nested_headings: false,
        has_bibl: false,
        needs_post_trim: false,
        in_code_para: false,
    };

    let has_external_tables =
        footnotes.has_tables() || endnotes.has_tables() || comments.has_tables();
    let mut raw_items: Vec<BodyItem> = Vec::with_capacity(if replay {
        (main_bytes.len() / 512).min(16_384)
    } else {
        64
    });
    let mut streamed_blocks: Vec<Block> = if replay {
        Vec::new()
    } else {
        Vec::with_capacity((main_bytes.len() / 512).min(16_384))
    };
    let mut list_counters = ListCounters::new();
    let found_body = stream_docx_body(
        main_bytes,
        &xml_limits,
        has_external_tables,
        |root, arena| {
            let main_ns = DocxNs::from_arena(arena);
            if main_ns.w_uri == 0 || !main_ns.is_w(root, "document") || root.prefix() != Some("w") {
                return Err(Error::Some(DOC_ERROR.into()));
            }
            Ok((
                main_ns.w_uri,
                (
                    main_ns,
                    DEFAULT_PAGE_WIDTH,
                    &mut conv,
                    &mut raw_items,
                    &mut streamed_blocks,
                    &mut list_counters,
                    &mut raw_xml,
                ),
            ))
        },
        |sect, (main_ns, page_width, _, _, _, _, _)| {
            *page_width = extract_page_width_from_sect(sect, main_ns);
        },
        |fp,
         runs,
         links,
         source,
         decoded,
         (_main_ns, _page_width, conv, raw_items, streamed_blocks, list_counters, raw_xml)| {
            let handled = conv.try_fast_paragraph(
                fp,
                runs,
                links,
                source,
                decoded,
                &doc_rels,
                raw_items,
                if raw_xml.is_none() {
                    Some((streamed_blocks, list_counters))
                } else {
                    None
                },
            )?;
            if handled && let Some(raw) = raw_xml.as_mut() {
                raw.push(Some(Arc::<str>::from(&source[fp.raw_start..fp.raw_end])));
            }
            Ok(handled)
        },
        |child, (main_ns, page_width, conv, raw_items, _, _, raw_xml)| {
            conv.page_width = *page_width;
            conv.depth = 1;
            let start = raw_items.len();
            let res = conv.parse_body_element(
                child,
                main_ns,
                &main_part,
                PartRels::Loaded(&doc_rels),
                raw_items,
            );
            conv.depth = 0;
            if let Some(raw) = raw_xml.as_mut() {
                if raw_items.len() == start + 1
                    && (main_ns.is_w(child, "p") || main_ns.is_w(child, "tbl"))
                {
                    raw.push(child.raw_xml().map(Arc::<str>::from));
                } else {
                    raw.resize(raw_items.len(), None);
                }
            }
            res
        },
    )
    .map_err(|err| match err {
        StreamError::Xml(xml_err) => map_xml_error(xml_err),
        StreamError::App(app_err) => app_err,
    })?;
    if !found_body {
        return Err(Error::Some(DOC_ERROR.into()));
    }
    drop(doc_rels);
    let mut provenance = replay.then(Vec::new);
    let mut blocks = if replay {
        conv.build_blocks_with_origins(raw_items, true, true, provenance.as_mut())?
    } else {
        if !raw_items.is_empty() {
            conv.build_blocks_into(
                &mut raw_items,
                true,
                true,
                None,
                &mut list_counters,
                &mut streamed_blocks,
            )?;
        }
        streamed_blocks
    };
    let mut loose_added = false;
    if let Some(loose) = conv.loose_comments.take().filter(|loose| !loose.is_empty()) {
        blocks.push(Block::Para(loose));
        loose_added = true;
    }
    let has_anchors = conv.has_anchors;
    let has_notes = conv.has_notes;
    let has_tracked_changes = conv.has_tracked_changes;
    let has_comments = conv.has_comments;
    let has_meta_divs = conv.has_meta_divs;
    let has_headings = conv.has_headings;
    let has_nested_headings = conv.has_nested_headings;
    let needs_post_trim =
        conv.needs_post_trim || has_meta_divs || has_tracked_changes || loose_added;
    let references: Vec<MetaValue> = conv.references.into_values().collect();
    let shadow = conv.shadow.take();

    let pre_metadata_len = blocks.len();
    let mut meta = if has_meta_divs {
        extract_metadata(&mut blocks, !native)
    } else {
        if needs_post_trim {
            document::trim_all_block_edges(&mut blocks, !native);
        }
        weavon_ast::Meta::default()
    };
    let meta_blocks = pre_metadata_len - blocks.len();
    if !references.is_empty() {
        meta.insert("references", MetaValue::MetaList(references));
    }
    // Pandoc 3.13 joins the parts of a change before it removes the
    // bookmarks that no link uses.
    if has_tracked_changes {
        join_change_spans(&mut blocks);
    }
    if has_headings || has_notes || has_anchors {
        apply_identifiers_and_bookmarks(
            &mut blocks,
            options,
            has_anchors,
            has_notes,
            has_nested_headings,
            native,
        );
    }
    let mut doc = Pandoc { meta, blocks };
    if options.track_changes == TrackChanges::AllChanges && has_comments {
        if native_features {
            drop_unmatched_comment_ends(&mut doc);
        }
        nest_comment_ends(&mut doc, context.limits.max_nesting_depth);
    }

    if let (Some(mut shadow), Some(raw), Some(origins)) = (shadow, raw_xml, provenance) {
        for (block, origin) in doc.blocks.iter().zip(origins.into_iter().skip(meta_blocks)) {
            let Some(original) = origin.and_then(|range| raw.get(range)) else {
                continue;
            };
            if let [Some(xml)] = original {
                shadow.record_block(block, Arc::clone(xml));
            } else if original.iter().all(Option::is_some) {
                let xml: String = original.iter().filter_map(Option::as_deref).collect();
                shadow.record_block(block, xml);
            }
        }
        shadow
            .blocks
            .entry(crate::shadow::document_hash(&doc))
            .or_default();
        for &(key, separator) in crate::writer::CORE_PROPERTY_SEPARATORS {
            if let Some(value) = doc.meta.0.get(key) {
                let text = crate::writer::metadata::core_value(value, separator);
                shadow
                    .blocks
                    .entry(crate::shadow::meta_property_hash(key, &text))
                    .or_default();
            }
        }
        shadow.archive = Some(Arc::from(bytes));
        context.office_shadow = Some(shadow);
    }
    Ok(doc)
}

/// Removes the separator after a caption label, as in `Figure 1: Text`,
/// in native mode. The reader drops the label, and the DOCX writer writes
/// the label and the separator again. Empty bookmark spans before the
/// separator stay.
fn strip_caption_separator(inlines: &mut Vec<Inline>) {
    let start = inlines
        .iter()
        .position(|inline| !matches!(inline, Inline::Span(b) if b.1.is_empty()))
        .unwrap_or(inlines.len());
    let Some(Inline::Str(text)) = inlines.get_mut(start) else {
        return;
    };
    let Some(rest) = text.strip_prefix(':') else {
        return;
    };
    if rest.is_empty() {
        inlines.remove(start);
        if matches!(inlines.get(start), Some(Inline::Space)) {
            inlines.remove(start);
        }
    } else {
        *text = rest.into();
    }
}

enum PartSource<'a> {
    Zip(Box<Archive<'a>>),
    Snapshot(&'a SourcePackage),
}

impl PartSource<'_> {
    fn read(&mut self, path: &str) -> std::result::Result<Option<Vec<u8>>, ArchiveError> {
        match self {
            Self::Zip(zip) => zip.read(path),
            Self::Snapshot(source) => Ok(source.entries.get(path).cloned()),
        }
    }
}

/// Returns `true` when `bytes` begins with UTF-8/UTF-16 XML markup.
fn looks_like_xml(bytes: &[u8]) -> bool {
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if trimmed.starts_with(&[0xFF, 0xFE]) || trimmed.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    trimmed
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'<')
}

// Scan local tag names so an alternate XML prefix or non-`.xml` part path
// cannot hide a revision. If an XML part uses UTF-16, do not replay it in
// accept or reject mode.
fn has_revisions(source: &SourcePackage, main_part: &str) -> bool {
    source.entries.iter().any(|(path, bytes)| {
        let is_xml_part = path == main_part
            || path.ends_with(".xml")
            || (!path.starts_with("word/media/")
                && !path.starts_with("word/embeddings/")
                && looks_like_xml(bytes));
        is_xml_part
            && (bytes.contains(&0)
                || bytes.split(|&byte| byte == b'<').skip(1).any(|tag| {
                    let name = tag
                        .split(|byte| byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>'))
                        .next()
                        .unwrap_or_default();
                    matches!(
                        name.rsplit(|&byte| byte == b':').next().unwrap_or_default(),
                        b"ins"
                            | b"del"
                            | b"moveFrom"
                            | b"moveTo"
                            | b"rPrChange"
                            | b"pPrChange"
                            | b"sectPrChange"
                            | b"tblPrChange"
                            | b"tblGridChange"
                            | b"tblPrExChange"
                            | b"trPrChange"
                            | b"tcPrChange"
                            | b"cellIns"
                            | b"cellDel"
                            | b"cellMerge"
                            | b"numberingChange"
                    )
                }))
    })
}

fn extract_page_width_from_sect(sect: ElemRef<'_>, ns: &DocxNs) -> f64 {
    let Some(pg_sz) = ns.w_child_tag(sect, KnownTag::PgSz) else {
        return DEFAULT_PAGE_WIDTH;
    };
    let Some(pg_mar) = ns.w_child_tag(sect, KnownTag::PgMar) else {
        return DEFAULT_PAGE_WIDTH;
    };
    let w = ns.w_attr(pg_sz, "w").and_then(|s| s.parse::<f64>().ok());
    let left = ns
        .w_attr(pg_mar, "left")
        .and_then(|s| s.parse::<f64>().ok());
    let right = ns
        .w_attr(pg_mar, "right")
        .and_then(|s| s.parse::<f64>().ok());
    let gutter = ns
        .w_attr(pg_mar, "gutter")
        .and_then(|s| s.parse::<f64>().ok());
    match (w, left, right, gutter) {
        (Some(w), Some(l), Some(r), Some(g)) if w > l + r + g => w - l - r - g,
        _ => DEFAULT_PAGE_WIDTH,
    }
}

fn map_open_error(err: ArchiveError) -> Error {
    match err {
        ArchiveError::NotEnoughBytes => {
            Error::Some("couldn't unpack docx container: not enough bytes".into())
        }
        ArchiveError::NoCentralDirectory => Error::Some(
            "couldn't unpack docx container: Did not find end of central directory signature"
                .into(),
        ),
        ArchiveError::InputTooLarge { .. }
        | ArchiveError::TooManyEntries { .. }
        | ArchiveError::DuplicateNames
        | ArchiveError::EntryTooLarge { .. }
        | ArchiveError::TotalTooLarge { .. }
        | ArchiveError::CompressionRatioExceeded { .. } => Error::Parse(err.to_string().into()),
        ArchiveError::Corrupt { .. } | ArchiveError::Write { .. } => {
            Error::Some(format!("couldn't unpack docx container: {err}").into())
        }
    }
}

fn map_read_error(err: ArchiveError) -> Error {
    match err {
        ArchiveError::EntryTooLarge { .. }
        | ArchiveError::TotalTooLarge { .. }
        | ArchiveError::CompressionRatioExceeded { .. } => Error::Parse(err.to_string().into()),
        _ => Error::Some(DOC_ERROR.into()),
    }
}

fn map_xml_error(err: XmlError) -> Error {
    match err {
        XmlError::NotUtf8 { byte, .. } => Error::Fatal(
            format!(
                "Cannot decode byte '\\x{byte:02x}': Data.Text.Internal.Encoding: Invalid UTF-8 stream"
            )
            .into(),
        ),
        XmlError::Depth(limit) => {
            Error::Parse(format!("DOCX XML nesting exceeded limit of {limit} levels").into())
        }
        XmlError::EntityBudget => Error::Parse("DOCX XML entity expansion exceeded limit".into()),
        XmlError::DomBudget => Error::Parse("DOCX XML DOM allocation exceeded limit".into()),
        _ => Error::Some(DOC_ERROR.into()),
    }
}

fn parse_xml_strict(bytes: Vec<u8>, limits: &XmlLimits) -> Result<CompactDoc> {
    CompactDoc::parse_bytes(bytes, limits).map_err(map_xml_error)
}

fn parse_xml_optional(bytes: Vec<u8>, limits: &XmlLimits) -> Option<CompactDoc> {
    CompactDoc::parse_bytes(bytes, limits).ok()
}

#[derive(Debug, Clone)]
struct ChangeInfo {
    author: Text,
    date: Text,
}

#[derive(Debug, Clone)]
enum ParaMarkChange {
    None,
    Inserted(Box<ChangeInfo>),
    Deleted(Box<ChangeInfo>),
}

#[derive(Debug, Clone, Default)]
struct ParaExtra {
    extra_blocks: Vec<Block>,
    caption_blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
struct ParsedPara {
    props: ParaProps,
    style_names: StyleNames,
    inlines: Vec<Inline>,
    mark_change: ParaMarkChange,
    extra: Option<Box<ParaExtra>>,
    has_seq_any: bool,
    is_bibl_start: bool,
    is_bibl_end: bool,
    /// A `HorizontalRule` follows the block of the paragraph: the paragraph
    /// has a direct bottom border, or it is a VML rule. An empty paragraph
    /// with a rule gives only the rule. Headings and metadata paragraphs
    /// do not get the rule.
    rule: bool,
    /// `true` when lifting edge spaces modified the inline list and could have
    /// exposed newly adjacent mergeable inlines (e.g. after dropping an empty wrapper).
    needs_normalize: bool,
}

impl ParsedPara {
    fn rule_only() -> Self {
        Self {
            props: ParaProps::default(),
            style_names: StyleNames::new(),
            inlines: Vec::new(),
            mark_change: ParaMarkChange::None,
            extra: None,
            has_seq_any: false,
            is_bibl_start: false,
            is_bibl_end: false,
            rule: true,
            needs_normalize: false,
        }
    }

    #[inline]
    fn has_extra_blocks(&self) -> bool {
        self.extra
            .as_ref()
            .is_some_and(|e| !e.extra_blocks.is_empty())
    }

    #[inline]
    fn take_extra_blocks(&mut self) -> Vec<Block> {
        self.extra
            .as_mut()
            .map_or_else(Vec::new, |e| std::mem::take(&mut e.extra_blocks))
    }

    #[inline]
    fn caption_blocks(&self) -> &[Block] {
        self.extra
            .as_ref()
            .map_or(&[], |e| e.caption_blocks.as_slice())
    }

    fn extend_extra(&mut self, other: Option<Box<ParaExtra>>) {
        let Some(other) = other else {
            return;
        };
        if other.extra_blocks.is_empty() && other.caption_blocks.is_empty() {
            return;
        }
        match &mut self.extra {
            Some(dst) => {
                dst.extra_blocks.extend(other.extra_blocks);
                dst.caption_blocks.extend(other.caption_blocks);
            }
            None => self.extra = Some(other),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
enum BodyItem {
    Para(ParsedPara),
    Table(Box<Table>, Option<i64>),
}

type ListCounters = BTreeMap<i64, HashMap<Text, i64>>;

#[inline]
fn reset_deeper_lists(counters: &mut ListCounters, level: i64) {
    if counters
        .keys()
        .next_back()
        .is_some_and(|&max_lvl| max_lvl > level)
        && let Some(deeper_level) = level.checked_add(1)
    {
        counters.split_off(&deeper_level);
    }
}

struct Converter<'a, 'b> {
    archive: &'a mut PartSource<'b>,
    shadow: Option<OfficeShadow>,
    context: &'a mut Context,
    options: &'a ReaderOptions,
    styles: &'a StyleSheet,
    numbering: &'a Numbering,
    footnotes: &'a NotesPart,
    endnotes: &'a NotesPart,
    comments: &'a CommentsPart,
    active_notes: [HashSet<Text>; 2],
    active_comments: HashSet<Text>,
    expanded_nodes_used: usize,
    max_expanded_nodes: usize,
    expanded_text_bytes_used: u64,
    max_expanded_text_bytes: u64,
    media_cache: HashMap<String, Option<Text>>,
    raw_scratch: Vec<RawInline>,
    // Runs hold indices into these buffers. A nested paragraph uses only their tails.
    run_atoms: Vec<RunAtom>,
    run_text_buf: String,
    inline_scratch: Vec<Inline>,
    table_cells_used: usize,
    depth: usize,
    page_width: f64,
    references: BTreeMap<Text, MetaValue>,
    /// Native mode only: the comment marks that are direct children of the
    /// body, a table cell or a content control, as Google Docs writes them.
    /// The next paragraph gets them at its start. Compat mode drops these
    /// marks, as Pandoc does, so the value is `None`.
    loose_comments: Option<Vec<Inline>>,
    /// `true` if any non-`_GoBack` bookmark anchor span was emitted.
    has_anchors: bool,
    /// `true` if any non-empty footnote or endnote was expanded.
    has_notes: bool,
    /// `true` if any tracked-change span (`insertion`/`deletion`/`paragraph-*`) was emitted.
    has_tracked_changes: bool,
    /// `true` if any `comment-start` or `comment-end` span was emitted.
    has_comments: bool,
    /// `true` if any paragraph has a drop-cap or mergeable paragraph-mark change.
    has_mergeable_para: bool,
    /// `true` if any paragraph set `needs_normalize`.
    has_needs_normalize: bool,
    /// `true` if any `__docx_meta` wrapper div was emitted.
    has_meta_divs: bool,
    /// `true` if any `Block::Header` was emitted.
    has_headings: bool,
    /// `true` if any `Block::Header` was emitted inside a nested container.
    has_nested_headings: bool,
    /// `true` if any paragraph started a bibliography field.
    has_bibl: bool,
    /// `true` if a table, figure, or definition list requires a post-pass edge trim.
    needs_post_trim: bool,
    /// `true` while parsing inline runs of a `SourceCode` paragraph whose
    /// output is flattened to plain text (so run styles can be skipped for ASCII runs).
    in_code_para: bool,
}

impl<'a, 'b> Converter<'a, 'b> {
    fn keep_styles(&self) -> bool {
        self.shadow.is_some() || self.options.extensions.contains(Extension::Styles)
    }

    fn empty_paragraphs(&self) -> bool {
        self.shadow.is_some() || self.options.extensions.contains(Extension::EmptyParagraphs)
    }

    /// Returns true when the reader keeps the spaces and line breaks at the
    /// start and end of a heading and of a leading metadata paragraph
    /// (`Title`, `Author` and so on), and keeps such a paragraph when it has
    /// nothing else. Pandoc 3.13 does this; it trims only body paragraphs.
    /// Native mode trims all of them.
    fn keep_heading_edges(&self) -> bool {
        !self.context.compat_mode().is_native()
    }

    fn citations_enabled(&self) -> bool {
        self.options.extensions.contains(Extension::Citations)
    }

    fn parse_body_children(
        &mut self,
        parent: ElemRef<'_>,
        ns: &DocxNs,
        part_path: &str,
        rels: PartRels<'_>,
    ) -> Result<Vec<BodyItem>> {
        if self.depth > self.context.limits.max_nesting_depth {
            return Err(Error::Parse(
                format!(
                    "DOCX nesting exceeded limit of {} levels",
                    self.context.limits.max_nesting_depth
                )
                .into(),
            ));
        }
        if self.in_expanded_note_or_comment() {
            self.charge_expanded_node()?;
        }
        self.depth += 1;
        // Most child elements give one item.
        let mut items = Vec::with_capacity(parent.elements().count());
        for child in parent.elements() {
            self.parse_body_element(child, ns, part_path, rels, &mut items)?;
        }
        self.depth -= 1;
        Ok(items)
    }

    fn parse_body_element(
        &mut self,
        el: ElemRef<'_>,
        ns: &DocxNs,
        part_path: &str,
        rels: PartRels<'_>,
        out: &mut Vec<BodyItem>,
    ) -> Result<()> {
        if self.in_expanded_note_or_comment() {
            self.charge_expanded_node()?;
        }
        if ns.in_w(el) {
            match el.known_tag() {
                KnownTag::P => {
                    let mut p = self.parse_paragraph(el, ns, part_path, rels)?;
                    if let Some(loose) = self
                        .loose_comments
                        .as_mut()
                        .filter(|loose| !loose.is_empty())
                    {
                        p.inlines.splice(0..0, loose.drain(..));
                    }
                    out.push(BodyItem::Para(p));
                }
                KnownTag::CommentRangeStart if self.loose_comments.is_some() => {
                    if let Some(span) = self.comment_start(el, ns)?
                        && let Some(loose) = self.loose_comments.as_mut()
                    {
                        self.has_comments = true;
                        loose.push(span);
                    }
                }
                KnownTag::CommentRangeEnd if self.loose_comments.is_some() => {
                    if let Some(span) = self.comment_end(el, ns) {
                        self.has_comments = true;
                        match out.last_mut() {
                            Some(BodyItem::Para(p)) => p.inlines.push(span),
                            _ => self.loose_comments.get_or_insert_default().push(span),
                        }
                    }
                }
                KnownTag::Tbl => {
                    let (table, list_level) = self.parse_table(el, ns, part_path, rels)?;
                    out.push(BodyItem::Table(table, list_level));
                }
                KnownTag::Sdt => {
                    if let Some(content) = ns.w_child_tag(el, KnownTag::SdtContent) {
                        let inner = self.parse_body_children(content, ns, part_path, rels)?;
                        out.extend(inner);
                    }
                }
                KnownTag::SmartTag | KnownTag::CustomXml => {
                    let inner = self.parse_body_children(el, ns, part_path, rels)?;
                    out.extend(inner);
                }
                KnownTag::Ins | KnownTag::MoveTo
                    if self.options.track_changes != TrackChanges::RejectChanges =>
                {
                    let inner = self.parse_body_children(el, ns, part_path, rels)?;
                    out.extend(inner);
                }
                KnownTag::Del | KnownTag::MoveFrom
                    if self.options.track_changes != TrackChanges::AcceptChanges =>
                {
                    let inner = self.parse_body_children(el, ns, part_path, rels)?;
                    out.extend(inner);
                }
                _ => {}
            }
        } else if ns.is_mc(el, "AlternateContent")
            && let Some(chosen) = choose_alternate_content(el, ns)
        {
            let inner = self.parse_body_children(chosen, ns, part_path, rels)?;
            out.extend(inner);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn try_fast_paragraph(
        &mut self,
        fp: &FastPara,
        runs: &[FastRun],
        links: &[FastLink],
        source: &str,
        decoded: &str,
        doc_rels: &parts::RelsIndex,
        out: &mut Vec<BodyItem>,
        direct: Option<(&mut Vec<Block>, &mut ListCounters)>,
    ) -> Result<bool> {
        self.context.check_deadline()?;
        if self.context.limits.max_nesting_depth < 1 {
            return Ok(false);
        }
        let style_id = (fp.style_len > 0).then(|| {
            let start = fp.style_start as usize;
            &source[start..start + fp.style_len as usize]
        });

        enum ParaRoute {
            DirectPara,
            DirectHeader(i64, Option<Text>),
            Buffered(Box<(ParaProps, StyleNames)>),
        }

        let can_direct = direct.is_some()
            && self.shadow.is_none()
            && !self.has_mergeable_para
            && !self.has_bibl
            && !self.keep_styles()
            && !fp.has_num_pr
            && self.loose_comments.as_ref().is_none_or(Vec::is_empty);

        let Some((is_code_para, route)) = self.styles.with_para_style(style_id, |cached| {
            if let Some((p, names, style_left)) = cached {
                if p.drop_cap || is_caption_style(names) {
                    return None;
                }
                let is_code = is_source_code_style(names);
                if can_direct
                    && !is_code
                    && p.num_pr.is_none()
                    && p.indent_left.is_none()
                    && !names.is_blockquote()
                    && !names.is_def_term()
                    && !names.is_def_body()
                    && !names.is_compact()
                    && names.meta_key().is_none()
                    && style_id
                        .or(p.style_id.as_deref())
                        .is_none_or(|sid| self.numbering.by_style_id(sid).is_none())
                {
                    let route = if let Some((level, custom_class)) = heading_info(names) {
                        ParaRoute::DirectHeader(level, custom_class)
                    } else {
                        ParaRoute::DirectPara
                    };
                    Some((false, route))
                } else {
                    let mut props = p.clone();
                    props.has_explicit_style = style_id.is_some();
                    props.style_indent_left = style_left;
                    Some((
                        is_code,
                        ParaRoute::Buffered(Box::new((props, names.clone()))),
                    ))
                }
            } else if style_id.is_none() {
                let route = if can_direct {
                    ParaRoute::DirectPara
                } else {
                    ParaRoute::Buffered(Box::new((ParaProps::default(), StyleNames::new())))
                };
                Some((false, route))
            } else {
                let sid = style_id.unwrap_or_default();
                let names = StyleNames::from_vec(vec![Text::from(sid)]);
                if is_caption_style(&names) {
                    return None;
                }
                let is_code = is_source_code_style(&names);
                let props = ParaProps {
                    has_explicit_style: true,
                    ..ParaProps::default()
                };
                Some((is_code, ParaRoute::Buffered(Box::new((props, names)))))
            }
        }) else {
            return Ok(false);
        };

        let mut has_non_ws = false;
        let mut inlines = if is_code_para {
            let mut code = Text::with_capacity(runs.len().saturating_mul(16));
            for &run in runs {
                match run {
                    FastRun::Space => code.push(' '),
                    FastRun::LineBreak => code.push('\n'),
                    FastRun::Hyperlink(_) => return Ok(false),
                    FastRun::Text {
                        text_start,
                        text_len_and_flags,
                        ..
                    }
                    | FastRun::Styled {
                        text_start,
                        text_len_and_flags,
                        ..
                    } => {
                        let (text, is_ascii) =
                            FastRun::resolve_text(text_start, text_len_and_flags, source, decoded);
                        if !is_ascii && has_pua_char(text) {
                            return Ok(false);
                        }
                        code.push_str(text);
                    }
                }
            }
            if code.is_empty() {
                Vec::new()
            } else {
                has_non_ws = true;
                vec![Inline::Str(code)]
            }
        } else {
            let keep_styles = self.keep_styles();
            let mut prev_is_fmt = false;
            self.inline_scratch.clear();
            for &run in runs {
                match run {
                    FastRun::Space => {
                        if !matches!(
                            self.inline_scratch.last(),
                            Some(Inline::Space | Inline::SoftBreak)
                        ) {
                            self.inline_scratch.push(Inline::Space);
                        }
                        prev_is_fmt = false;
                    }
                    FastRun::Text {
                        kind,
                        text_start,
                        text_len_and_flags,
                    } => {
                        let (text, is_ascii) =
                            FastRun::resolve_text(text_start, text_len_and_flags, source, decoded);
                        if !is_ascii && has_pua_char(text) {
                            return Ok(false);
                        }
                        if text.is_empty() {
                            continue;
                        }
                        if kind == FastTextKind::Plain {
                            has_non_ws |= push_text_tokens(text, &mut self.inline_scratch, 0);
                            prev_is_fmt = false;
                        } else {
                            if prev_is_fmt || has_edge_ws(text) {
                                return Ok(false);
                            }
                            let mut inner = Vec::with_capacity(3);
                            push_text_tokens(text, &mut inner, 0);
                            self.inline_scratch.push(if kind == FastTextKind::Bold {
                                Inline::Strong(inner)
                            } else {
                                Inline::Emph(inner)
                            });
                            has_non_ws = true;
                            prev_is_fmt = true;
                        }
                    }
                    FastRun::Styled {
                        style_start,
                        style_len,
                        text_start,
                        text_len_and_flags,
                    } => {
                        let (text, is_ascii) =
                            FastRun::resolve_text(text_start, text_len_and_flags, source, decoded);
                        if !is_ascii && has_pua_char(text) {
                            return Ok(false);
                        }
                        if text.is_empty() {
                            continue;
                        }
                        let sid = &source[style_start as usize..(style_start + style_len) as usize];
                        match self.styles.classify_run_style_fast(sid, keep_styles, false) {
                            FastRunStyle::PlainCode => {
                                if matches!(self.inline_scratch.last(), Some(Inline::Code(_))) {
                                    return Ok(false);
                                }
                                self.inline_scratch
                                    .push(Inline::code(Attr::default(), text.into()));
                                has_non_ws = true;
                                prev_is_fmt = false;
                            }
                            FastRunStyle::Plain => {
                                has_non_ws |= push_text_tokens(text, &mut self.inline_scratch, 0);
                                prev_is_fmt = false;
                            }
                            FastRunStyle::Other => return Ok(false),
                        }
                    }
                    FastRun::Hyperlink(link_idx) => {
                        let link = links[link_idx as usize];
                        let (text, is_ascii) = FastRun::resolve_text(
                            link.text_start,
                            link.text_len_and_flags,
                            source,
                            decoded,
                        );
                        if text.is_empty() || (!is_ascii && has_pua_char(text)) || has_edge_ws(text)
                        {
                            return Ok(false);
                        }
                        let rid_start = link.rid_start as usize;
                        let rid = &source[rid_start..rid_start + link.rid_len as usize];
                        let Some(rel) = doc_rels.get(rid) else {
                            return Ok(false);
                        };
                        if rel.target.is_empty() {
                            return Ok(false);
                        }
                        if link.style_len > 0 {
                            let sid_start = link.style_start as usize;
                            let sid = &source[sid_start..sid_start + link.style_len as usize];
                            if self.styles.classify_run_style_fast(sid, keep_styles, true)
                                != FastRunStyle::Plain
                            {
                                return Ok(false);
                            }
                        }
                        let mut inner = Vec::with_capacity(3);
                        push_text_tokens(text, &mut inner, 0);
                        let tip_start = link.tip_start as usize;
                        let tip = &source[tip_start..tip_start + link.tip_len as usize];
                        self.inline_scratch.push(Inline::link(
                            Attr::default(),
                            inner,
                            Target::new(rel.target, tip),
                        ));
                        has_non_ws = true;
                        prev_is_fmt = false;
                    }
                    FastRun::LineBreak => {
                        self.inline_scratch.push(Inline::LineBreak);
                        prev_is_fmt = false;
                    }
                }
            }
            if self.inline_scratch.is_empty() {
                Vec::new()
            } else {
                let mut exact = Vec::with_capacity(self.inline_scratch.len());
                exact.append(&mut self.inline_scratch);
                exact
            }
        };

        let (mut props, style_names) = match (route, has_non_ws, direct) {
            (ParaRoute::DirectHeader(level, custom_class), true, Some((blocks, list_counters))) => {
                if !out.is_empty() {
                    self.build_blocks_into(out, true, true, None, list_counters, blocks)?;
                }
                self.has_headings = true;
                if !self.keep_heading_edges() {
                    trim_para_edges_in_place(&mut inlines);
                }
                blocks.push(Block::header(
                    level,
                    Attr::new("", custom_class.into_iter().collect(), Vec::new()),
                    inlines,
                ));
                return Ok(true);
            }
            (ParaRoute::DirectPara, true, Some((blocks, list_counters))) => {
                if !out.is_empty() {
                    self.build_blocks_into(out, true, true, None, list_counters, blocks)?;
                }
                trim_para_edges_in_place(&mut inlines);
                blocks.push(Block::Para(inlines));
                return Ok(true);
            }
            (ParaRoute::DirectPara | ParaRoute::DirectHeader(..), _, _) => {
                self.styles.resolve_para_by_id(style_id)
            }
            (ParaRoute::Buffered(pair), _, _) => *pair,
        };
        if fp.has_num_pr {
            let num_start = fp.num_id_start as usize;
            let num_id = &source[num_start..num_start + fp.num_id_len as usize];
            props.num_pr = Some(crate::styles::NumPr {
                num_id: Text::from(num_id),
                ilvl: fp.ilvl,
            });
        } else if props.num_pr.is_none()
            && let Some(sid) = style_id.or(props.style_id.as_deref())
            && let Some((nid, ilvl)) = self.numbering.by_style_id(sid)
        {
            props.num_pr = Some(crate::styles::NumPr {
                num_id: Text::from(nid),
                ilvl,
            });
        }

        if let Some(loose) = self
            .loose_comments
            .as_mut()
            .filter(|loose| !loose.is_empty())
        {
            inlines.splice(0..0, loose.drain(..));
        }

        out.push(BodyItem::Para(ParsedPara {
            props,
            style_names,
            inlines,
            mark_change: ParaMarkChange::None,
            extra: None,
            has_seq_any: false,
            is_bibl_start: false,
            is_bibl_end: false,
            rule: false,
            needs_normalize: false,
        }));
        Ok(true)
    }

    fn parse_paragraph(
        &mut self,
        el: ElemRef<'_>,
        ns: &DocxNs,
        part_path: &str,
        rels: PartRels<'_>,
    ) -> Result<ParsedPara> {
        self.context.check_deadline()?;
        let p_pr_el = ns.w_child_tag(el, KnownTag::PPr);
        let (mut props, style_names, p_pr_extras) = self.styles.resolve_para_el(p_pr_el, ns);

        if props.num_pr.is_none()
            && let Some(sid) = p_pr_extras.style_id.or(props.style_id.as_deref())
            && let Some((nid, ilvl)) = self.numbering.by_style_id(sid)
        {
            props.num_pr = Some(crate::styles::NumPr {
                num_id: Text::from(nid),
                ilvl,
            });
        }

        let mark_change = p_pr_extras
            .r_pr
            .map(|rpr| {
                if let Some(ins) = ns.w_child_tag(rpr, KnownTag::Ins) {
                    ParaMarkChange::Inserted(Box::new(parse_change_info(ins, ns)))
                } else if let Some(del) = ns.w_child_tag(rpr, KnownTag::Del) {
                    ParaMarkChange::Deleted(Box::new(parse_change_info(del, ns)))
                } else {
                    ParaMarkChange::None
                }
            })
            .unwrap_or(ParaMarkChange::None);

        if props.drop_cap
            || matches!(
                (&self.options.track_changes, &mark_change),
                (TrackChanges::RejectChanges, ParaMarkChange::Inserted(_))
                    | (TrackChanges::AcceptChanges, ParaMarkChange::Deleted(_))
            )
        {
            self.has_mergeable_para = true;
        }

        let is_code_para = is_source_code_style(&style_names);

        // In a caption, Pandoc drops the content up to the end of the first
        // simple label field (for example "Table 1"). The bookmarks stay.
        let label_end = if is_caption_style(&style_names) {
            el.elements().position(|child| {
                ns.is_w_tag(child, KnownTag::FldSimple)
                    && ns.w_attr(child, "instr").is_some_and(is_caption_label)
            })
        } else {
            None
        };

        let atom_start = self.run_atoms.len();
        let text_start = self.run_text_buf.len();
        let mut raw_inlines = std::mem::take(&mut self.raw_scratch);
        let mut extra_blocks = Vec::new();
        let mut caption_blocks = Vec::new();

        let prev_in_code_para = self.in_code_para;
        self.in_code_para = is_code_para;
        let parse_res: Result<()> = (|| {
            for (index, child) in el.elements().enumerate() {
                if ns.is_w_tag(child, KnownTag::PPr)
                    || label_end.is_some_and(|end| {
                        index <= end && !ns.is_w_tag(child, KnownTag::BookmarkStart)
                    })
                {
                    continue;
                }
                if child.known_tag() == KnownTag::OMathPara && ns.in_m(child) {
                    for sub in child.elements() {
                        if sub.known_tag() == KnownTag::OMath && ns.in_m(sub) {
                            let tex = omml_to_tex(sub, ns, self.context.limits.max_nesting_depth);
                            raw_inlines
                                .push(RawInline::Inline(Inline::Math(MathType::DisplayMath, tex)));
                        }
                    }
                    continue;
                }
                self.parse_inline_element(
                    child,
                    ns,
                    part_path,
                    rels,
                    false,
                    false,
                    &mut raw_inlines,
                    &mut extra_blocks,
                    &mut caption_blocks,
                )?;
            }
            Ok(())
        })();
        self.in_code_para = prev_in_code_para;
        parse_res?;

        let (mut resolved, seq_info) = self.resolve_fields(raw_inlines)?;
        if seq_info.is_bibl_start {
            self.has_bibl = true;
        }
        let (mut inlines, needs_normalize) = if is_code_para {
            (
                flatten_code_inlines(&resolved, &self.run_atoms, &self.run_text_buf),
                false,
            )
        } else {
            self.render_raw_inlines_tracked(&mut resolved)
        };
        if needs_normalize {
            self.has_needs_normalize = true;
        }
        resolved.clear();
        self.raw_scratch = resolved;
        self.run_atoms.truncate(atom_start);
        self.run_text_buf.truncate(text_start);
        if label_end.is_some() && self.context.compat_mode().is_native() {
            strip_caption_separator(&mut inlines);
        }

        if self.options.track_changes == TrackChanges::AllChanges {
            match &mark_change {
                ParaMarkChange::Inserted(info) => {
                    self.has_tracked_changes = true;
                    inlines.push(make_change_span("paragraph-insertion", info, Vec::new()));
                }
                ParaMarkChange::Deleted(info) => {
                    self.has_tracked_changes = true;
                    inlines.push(make_change_span("paragraph-deletion", info, Vec::new()));
                }
                ParaMarkChange::None => {}
            }
        }

        let extra = if extra_blocks.is_empty() && caption_blocks.is_empty() {
            None
        } else {
            Some(Box::new(ParaExtra {
                extra_blocks,
                caption_blocks,
            }))
        };
        Ok(ParsedPara {
            props,
            style_names,
            inlines,
            mark_change,
            extra,
            has_seq_any: seq_info.has_any,
            is_bibl_start: seq_info.is_bibl_start,
            is_bibl_end: seq_info.is_bibl_end,
            rule: p_pr_extras.bottom_border || (p_pr_el.is_none() && is_vml_rule(el, ns)),
            needs_normalize,
        })
    }
}

#[inline(always)]
fn has_pua_char(text: &str) -> bool {
    text.chars()
        .any(|c| (0xF000..=0xF0FF).contains(&u32::from(c)))
}

#[inline(always)]
fn has_edge_ws(text: &str) -> bool {
    let bytes = text.as_bytes();
    matches!(bytes.first(), Some(b' ' | b'\t' | b'\n' | b'\r'))
        || matches!(bytes.last(), Some(b' ' | b'\t' | b'\n' | b'\r'))
}
