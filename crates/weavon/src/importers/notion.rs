//! Native `-f notion` reader for Notion ZIP, Markdown, and HTML exports.
//!
//! Handles:
//! - Notion Markdown+CSV and HTML ZIP exports (including nested inner `Export-*.zip`
//!   archives up to `MAX_ZIP_DEPTH`) with strict ZIP-bomb and path-traversal
//!   rejection,
//! - Single Notion-exported `.md` and `.html` files,
//! - Stripping 32-hex Notion UUID suffixes from filenames, directories, internal
//!   links, and media paths (including `%20`-encoded URLs),
//! - Converting `<aside>` / `<figure class="callout">` callouts (with icon-to-kind
//!   mapping), `<details><summary>` toggles, Notion header property blocks/tables,
//!   task list checkboxes, and deduplicated embedded media stored in `context.media`.

use std::collections::HashMap;
use weavon_ast::SortCold as _;

use weavon_ast::callout::{CalloutCollapse, CalloutKind};
use weavon_ast::walk::walk_inlines_mut;
use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Inline, Meta, MetaValue, Pandoc, Row,
    Table, TableBody, TableFoot, TableHead, Text,
};
use weavon_core::shared::stringify;
use weavon_core::{Context, Error, Extension, ReaderOptions, Result, default_extensions};
use weavon_tagsoup::{BorrowedTokenKind, escape_into, render_close, render_open};

use super::{
    SlugPool, ZipBudget, decode_text, ensure_page_anchor, escape_html_attr, init_media_dedup,
    is_external_or_special_url, is_html_void as is_void_tag, is_zip_bytes, make_callout_block,
    merge_page_into, meta_inlines, percent_decode_str, read_html_fragment, resolve_virtual_path,
    slugify, store_dedup_media, unpack_zip_entries, warn_escaping_archive_image, words_to_inlines,
};

/// Maximum recursion depth for nested `<aside>` / `<details>` blocks in Notion Markdown.
const MAX_BLOCK_NESTING: usize = 16;

/// Reads a Notion export (ZIP archive, Markdown file, or HTML file) into a Pandoc AST.
///
/// # Errors
///
/// Returns [`weavon_core::Error::Parse`] if a ZIP archive is corrupt, violates configured
/// archive limits, or contains path-traversal entries.
pub fn read_notion(bytes: &[u8], options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
    if is_zip_bytes(bytes) {
        read_notion_zip(bytes, options, context)
    } else {
        let text = decode_text(bytes);
        read_notion_single(&text, options, context)
    }
}

/// Strips a trailing 32-hex-character Notion UUID suffix from a title or path stem.
///
/// For example, `"Project Spec 4a1b2c3d4e5f60718293a4b5c6d7e8f9"` becomes
/// `"Project Spec"`.
pub fn strip_notion_uuid(stem: &str) -> &str {
    let trimmed = stem.trim();
    if trimmed.len() <= 32 {
        return trimmed;
    }
    let split_at = trimmed.len() - 32;
    if !trimmed.is_char_boundary(split_at) {
        return trimmed;
    }
    let (prefix, suffix) = trimmed.split_at(split_at);
    if !suffix.bytes().all(|b| b.is_ascii_hexdigit()) {
        return trimmed;
    }
    // Notion separates the UUID with a space (or occasionally `-` / `_`).
    if let Some(stripped) = prefix.strip_suffix([' ', '-', '_']) {
        let stripped = stripped.trim_end();
        if !stripped.is_empty() {
            return stripped;
        }
    }
    trimmed
}

/// Cleans a relative Notion path (URL-encoded or raw) by percent-decoding,
/// stripping 32-hex Notion UUID suffixes from every path segment, and slugifying
/// filenames while preserving extensions.
pub fn clean_notion_path(raw: &str) -> String {
    let (path_part, frag) = match raw.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (raw, None),
    };
    let decoded = percent_decode_str(path_part);
    let mut segments = Vec::new();
    let raw_segments: Vec<&str> = decoded.split('/').collect();
    let last_idx = raw_segments.len().saturating_sub(1);
    for (idx, seg) in raw_segments.iter().enumerate() {
        if seg.is_empty() || *seg == "." || *seg == ".." {
            if *seg == ".." {
                segments.push("..".to_owned());
            }
            continue;
        }
        if idx == last_idx
            && let Some((stem, ext)) = seg.rsplit_once('.')
            && !stem.is_empty()
            && !ext.is_empty()
            && ext.len() <= 16
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            let clean_stem = strip_notion_uuid(stem);
            segments.push(format!(
                "{}.{}",
                slugify(clean_stem),
                ext.to_ascii_lowercase()
            ));
        } else {
            let clean_seg = strip_notion_uuid(seg);
            segments.push(slugify(clean_seg));
        }
    }
    let base = segments.join("/");
    match frag {
        Some(f) if !f.is_empty() => format!("{base}#{}", slugify(&percent_decode_str(f))),
        _ => base,
    }
}

fn has_notion_uuid_in_path(raw: &str) -> bool {
    let path_part = raw.split('#').next().unwrap_or(raw);
    let decoded = percent_decode_str(path_part);
    decoded.split('/').any(|seg| {
        let stem = seg.rsplit_once('.').map_or(seg, |(s, _)| s);
        strip_notion_uuid(stem) != stem.trim()
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NotionDocKind {
    Markdown,
    Html,
    Csv,
}

struct PageTarget {
    slug: String,
    id_map: HashMap<String, String>,
}

fn read_notion_zip(bytes: &[u8], options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
    let mut budget = ZipBudget::from_limits(&context.limits);
    let mut entries = Vec::new();
    unpack_zip_entries(bytes, "", 0, &context.limits, &mut budget, &mut entries)?;

    struct DocEntry {
        path: String,
        kind: NotionDocKind,
        title: String,
        slug: String,
        bytes: Vec<u8>,
    }

    let mut docs: Vec<DocEntry> = Vec::new();
    let mut media_entries: Vec<(String, Vec<u8>)> = Vec::new();

    for (path, data) in entries {
        let lower = path.to_ascii_lowercase();
        let kind = if lower.ends_with(".md") || lower.ends_with(".markdown") {
            Some(NotionDocKind::Markdown)
        } else if lower.ends_with(".html") || lower.ends_with(".htm") {
            Some(NotionDocKind::Html)
        } else if lower.ends_with(".csv") {
            Some(NotionDocKind::Csv)
        } else {
            None
        };
        if let Some(kind) = kind {
            let title = page_title_from_path(&path);
            let slug = slugify(&title);
            docs.push(DocEntry {
                path,
                kind,
                title,
                slug,
                bytes: data,
            });
        } else {
            media_entries.push((path, data));
        }
    }

    // Sort documents deterministically: primary pages (Markdown/HTML) before CSV
    // databases, shallower paths first, then lexicographical.
    docs.sort_cold_by(|a, b| {
        let a_csv = a.kind == NotionDocKind::Csv;
        let b_csv = b.kind == NotionDocKind::Csv;
        let da = a.path.bytes().filter(|&c| c == b'/').count();
        let db = b.path.bytes().filter(|&c| c == b'/').count();
        a_csv
            .cmp(&b_csv)
            .then_with(|| da.cmp(&db))
            .then_with(|| a.path.cmp(&b.path))
    });

    // Deduplicate page slugs and index paths -> page index.
    let mut used_ids = SlugPool::default();
    let mut page_lookup: HashMap<String, usize> = HashMap::new();
    for (idx, doc) in docs.iter_mut().enumerate() {
        let candidate = used_ids.allocate(&doc.slug);
        doc.slug = candidate;
        page_lookup.insert(doc.path.clone(), idx);
        page_lookup.insert(doc.path.to_ascii_lowercase(), idx);
        page_lookup.insert(clean_notion_path(&doc.path), idx);
        if let Some(base_name) = doc.path.rsplit('/').next() {
            page_lookup.entry(base_name.to_owned()).or_insert(idx);
            page_lookup
                .entry(base_name.to_ascii_lowercase())
                .or_insert(idx);
            page_lookup
                .entry(clean_notion_path(base_name))
                .or_insert(idx);
        }
    }

    // Store all media files in context.media with content-hash deduplication.
    media_entries.sort_cold_by(|a, b| a.0.cmp(&b.0));
    let (mut hash_to_key, mut used_media_keys) = init_media_dedup(context);
    let mut media_lookup: HashMap<String, String> = HashMap::new();
    for (raw_path, data) in media_entries {
        let filename = raw_path.rsplit('/').next().unwrap_or(&raw_path);
        let (stem, ext) = match filename.rsplit_once('.') {
            Some((s, e)) => (strip_notion_uuid(s), Some(e)),
            None => (strip_notion_uuid(filename), None),
        };
        let key = store_dedup_media(
            context,
            stem,
            ext,
            data,
            &mut hash_to_key,
            &mut used_media_keys,
        )
        .into_string();
        media_lookup.insert(raw_path.clone(), key.clone());
        media_lookup.insert(raw_path.to_ascii_lowercase(), key.clone());
        media_lookup.insert(clean_notion_path(&raw_path), key.clone());
        media_lookup
            .entry(filename.to_owned())
            .or_insert_with(|| key.clone());
        media_lookup
            .entry(clean_notion_path(filename))
            .or_insert(key);
    }

    // Pass 1: parse every page, anchor it, and deduplicate all IDs across the
    // combined document while building each page's `(original_id -> final_id)` map.
    let mut parsed_parts: Vec<Pandoc> = Vec::with_capacity(docs.len());
    let mut page_targets: Vec<PageTarget> = Vec::with_capacity(docs.len());
    for entry in &docs {
        let text = decode_text(&entry.bytes);
        let mut part = match entry.kind {
            NotionDocKind::Html => parse_notion_html(&text, options, context)?,
            NotionDocKind::Markdown => parse_notion_markdown(&text, options, context)?,
            NotionDocKind::Csv => parse_notion_csv(&text, &entry.title, context)?,
        };
        let orig_first_header = match part.blocks.first() {
            Some(Block::Header(h)) => {
                let old_id = (!h.1.id.is_empty()).then(|| h.1.id.to_string());
                let text_slug = slugify(&stringify(&h.2));
                Some((old_id, text_slug))
            }
            _ => None,
        };
        ensure_page_anchor(&mut part, &entry.title, &entry.slug);
        let has_page_anchor_header = matches!(
            part.blocks.first(),
            Some(Block::Header(h)) if h.1.id.as_str() == entry.slug
        );
        let mut id_map = HashMap::new();
        if let Some((old_id, text_slug)) = orig_first_header {
            if let Some(old) = old_id {
                register_id_aliases(&mut id_map, &old, &entry.slug);
            }
            id_map
                .entry(text_slug)
                .or_insert_with(|| entry.slug.clone());
        }
        dedup_page_ids(
            &mut part,
            has_page_anchor_header,
            &mut used_ids,
            &mut id_map,
        );
        // Register filename-derived slug/title fallbacks only after real in-page
        // headings and IDs have claimed their targets, so e.g. `B.md#b` resolves
        // to `## B` (`#b-1`) rather than the page's `# Title` anchor (`#b`).
        register_id_aliases(&mut id_map, &entry.slug, &entry.slug);
        if !entry.title.is_empty() {
            id_map
                .entry(slugify(&entry.title))
                .or_insert_with(|| entry.slug.clone());
        }
        page_targets.push(PageTarget {
            slug: entry.slug.clone(),
            id_map,
        });
        parsed_parts.push(part);
    }

    // Pass 2: rewrite intra-page and cross-page links against the complete
    // deduplicated ID map, then merge pages in order.
    let mut combined = Pandoc::default();
    for (idx, (entry, mut part)) in docs.iter().zip(parsed_parts).enumerate() {
        let base_dir = match entry.path.rsplit_once('/') {
            Some((dir, _)) => dir,
            None => "",
        };
        rewrite_notion_links(
            &mut part,
            base_dir,
            Some(idx),
            &page_targets,
            &page_lookup,
            &media_lookup,
            true,
            context,
        );

        if idx == 0 && part.meta.get("title").is_none() && !entry.title.is_empty() {
            part.meta.insert("title", meta_inlines(&entry.title));
        }
        merge_page_into(&mut combined, part, idx == 0);
    }

    Ok(combined)
}

fn read_notion_single(
    text: &str,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<Pandoc> {
    let mut doc = if looks_like_notion_html(text) {
        parse_notion_html(text, options, context)?
    } else {
        parse_notion_markdown(text, options, context)?
    };
    let empty_pages = HashMap::new();
    let empty_media = HashMap::new();
    rewrite_notion_links(
        &mut doc,
        "",
        None,
        &[],
        &empty_pages,
        &empty_media,
        false,
        context,
    );
    Ok(doc)
}

fn register_id_aliases(id_map: &mut HashMap<String, String>, original: &str, final_id: &str) {
    if original.is_empty() {
        return;
    }
    id_map
        .entry(original.to_owned())
        .or_insert_with(|| final_id.to_owned());
    let lower = original.to_ascii_lowercase();
    id_map.entry(lower).or_insert_with(|| final_id.to_owned());
    let slug = slugify(original);
    id_map.entry(slug).or_insert_with(|| final_id.to_owned());
}

fn resolve_fragment<'a>(id_map: &'a HashMap<String, String>, raw_frag: &str) -> Option<&'a str> {
    if let Some(mapped) = id_map.get(raw_frag) {
        return Some(mapped.as_str());
    }
    let decoded = percent_decode_str(raw_frag);
    if let Some(mapped) = id_map.get(&decoded) {
        return Some(mapped.as_str());
    }
    let lower = decoded.to_ascii_lowercase();
    if let Some(mapped) = id_map.get(&lower) {
        return Some(mapped.as_str());
    }
    let slug = slugify(&decoded);
    id_map.get(&slug).map(String::as_str)
}

fn dedup_attr_id(
    attr: &mut Attr,
    used_ids: &mut SlugPool,
    id_map: &mut HashMap<String, String>,
) -> Option<String> {
    if attr.id.is_empty() {
        return None;
    }
    let orig = attr.id.to_string();
    let final_id = used_ids.allocate(&orig);
    attr.id = weavon_core::shared::text_from(final_id.as_str());
    register_id_aliases(id_map, &orig, &final_id);
    Some(final_id)
}

fn dedup_page_ids(
    doc: &mut Pandoc,
    skip_first_header_id: bool,
    used_ids: &mut SlugPool,
    id_map: &mut HashMap<String, String>,
) {
    for (idx, block) in doc.blocks.iter_mut().enumerate() {
        if idx == 0
            && skip_first_header_id
            && let Block::Header(h) = block
        {
            dedup_inlines_ids(&mut h.2, used_ids, id_map);
            continue;
        }
        dedup_block_ids(block, used_ids, id_map);
    }
}

fn dedup_blocks_ids(
    blocks: &mut [Block],
    used_ids: &mut SlugPool,
    id_map: &mut HashMap<String, String>,
) {
    for block in blocks {
        dedup_block_ids(block, used_ids, id_map);
    }
}

fn dedup_block_ids(
    block: &mut Block,
    used_ids: &mut SlugPool,
    id_map: &mut HashMap<String, String>,
) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => {
            dedup_inlines_ids(inlines, used_ids, id_map);
        }
        Block::LineBlock(lines) => {
            for line in lines {
                dedup_inlines_ids(line, used_ids, id_map);
            }
        }
        Block::CodeBlock(b) => {
            dedup_attr_id(&mut b.0, used_ids, id_map);
        }
        Block::RawBlock(_) | Block::HorizontalRule => {}
        Block::BlockQuote(blocks) => dedup_blocks_ids(blocks, used_ids, id_map),
        Block::OrderedList(b) => {
            for item in &mut b.1 {
                dedup_blocks_ids(item, used_ids, id_map);
            }
        }
        Block::BulletList(items) => {
            for item in items {
                dedup_blocks_ids(item, used_ids, id_map);
            }
        }
        Block::DefinitionList(entries) => {
            for (term, defs) in entries {
                dedup_inlines_ids(term, used_ids, id_map);
                for def in defs {
                    dedup_blocks_ids(def, used_ids, id_map);
                }
            }
        }
        Block::Header(b) => {
            let text_slug = slugify(&stringify(&b.2));
            let final_id = if b.1.id.is_empty() {
                let allocated = used_ids.allocate(&text_slug);
                b.1.id = weavon_core::shared::text_from(allocated.as_str());
                allocated
            } else {
                dedup_attr_id(&mut b.1, used_ids, id_map).unwrap_or_default()
            };
            if !final_id.is_empty() {
                id_map.entry(text_slug).or_insert(final_id);
            }
            dedup_inlines_ids(&mut b.2, used_ids, id_map);
        }
        Block::Table(table) => {
            dedup_attr_id(&mut table.attr, used_ids, id_map);
            if let Some(short) = &mut table.caption.short {
                dedup_inlines_ids(short, used_ids, id_map);
            }
            dedup_blocks_ids(&mut table.caption.long, used_ids, id_map);
            dedup_attr_id(&mut table.head.attr, used_ids, id_map);
            dedup_rows_ids(&mut table.head.rows, used_ids, id_map);
            for body in &mut table.bodies {
                dedup_attr_id(&mut body.attr, used_ids, id_map);
                dedup_rows_ids(&mut body.head, used_ids, id_map);
                dedup_rows_ids(&mut body.body, used_ids, id_map);
            }
            dedup_attr_id(&mut table.foot.attr, used_ids, id_map);
            dedup_rows_ids(&mut table.foot.rows, used_ids, id_map);
        }
        Block::Figure(b) => {
            dedup_attr_id(&mut b.0, used_ids, id_map);
            if let Some(short) = &mut b.1.short {
                dedup_inlines_ids(short, used_ids, id_map);
            }
            dedup_blocks_ids(&mut b.1.long, used_ids, id_map);
            dedup_blocks_ids(&mut b.2, used_ids, id_map);
        }
        Block::Div(b) => {
            dedup_attr_id(&mut b.0, used_ids, id_map);
            dedup_blocks_ids(&mut b.1, used_ids, id_map);
        }
    }
}

fn dedup_rows_ids(rows: &mut [Row], used_ids: &mut SlugPool, id_map: &mut HashMap<String, String>) {
    for row in rows {
        dedup_attr_id(&mut row.attr, used_ids, id_map);
        for cell in &mut row.cells {
            dedup_attr_id(&mut cell.attr, used_ids, id_map);
            dedup_blocks_ids(&mut cell.content, used_ids, id_map);
        }
    }
}

fn dedup_inlines_ids(
    inlines: &mut [Inline],
    used_ids: &mut SlugPool,
    id_map: &mut HashMap<String, String>,
) {
    for inline in inlines {
        match inline {
            Inline::Emph(inner)
            | Inline::Underline(inner)
            | Inline::Strong(inner)
            | Inline::Strikeout(inner)
            | Inline::Superscript(inner)
            | Inline::Subscript(inner)
            | Inline::SmallCaps(inner) => dedup_inlines_ids(inner, used_ids, id_map),
            Inline::Quoted(_, inner) => dedup_inlines_ids(inner, used_ids, id_map),
            Inline::Cite(b) => {
                for cite in &mut b.0 {
                    dedup_inlines_ids(&mut cite.prefix, used_ids, id_map);
                    dedup_inlines_ids(&mut cite.suffix, used_ids, id_map);
                }
                dedup_inlines_ids(&mut b.1, used_ids, id_map);
            }
            Inline::Code(b) => {
                dedup_attr_id(&mut b.0, used_ids, id_map);
            }
            Inline::Link(b) | Inline::Image(b) => {
                dedup_attr_id(&mut b.0, used_ids, id_map);
                dedup_inlines_ids(&mut b.1, used_ids, id_map);
            }
            Inline::Span(b) => {
                dedup_attr_id(&mut b.0, used_ids, id_map);
                dedup_inlines_ids(&mut b.1, used_ids, id_map);
            }
            Inline::Note(blocks) => dedup_blocks_ids(blocks, used_ids, id_map),
            Inline::Str(_)
            | Inline::Space
            | Inline::SoftBreak
            | Inline::LineBreak
            | Inline::Math(..)
            | Inline::RawInline(..) => {}
        }
    }
}

fn looks_like_notion_html(text: &str) -> bool {
    let trimmed = text.trim_start();
    let head: String = trimmed.chars().take(512).collect();
    let lower = head.to_ascii_lowercase();
    lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<article")
        || lower.contains("class=\"page-body\"")
        || lower.contains("class=\"page-title\"")
        || lower.contains("class=\"properties\"")
        || (lower.starts_with('<')
            && !lower.starts_with("<aside")
            && !lower.starts_with("<details")
            && (lower.contains("<body") || lower.contains("<head") || lower.contains("<div")))
}

fn page_title_from_path(path: &str) -> String {
    let filename = path.rsplit('/').next().unwrap_or(path);
    let stem = filename.rsplit_once('.').map_or(filename, |(s, _)| s);
    strip_notion_uuid(stem).to_owned()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the link rewrite passes the page data and the lookup tables as separate arguments"
)]
fn rewrite_notion_links(
    doc: &mut Pandoc,
    base_dir: &str,
    current_page_idx: Option<usize>,
    page_targets: &[PageTarget],
    page_lookup: &HashMap<String, usize>,
    media_lookup: &HashMap<String, String>,
    in_zip: bool,
    context: &mut Context,
) {
    walk_inlines_mut(doc, |inline| match inline {
        Inline::Image(b) => {
            let (_, _, target) = &mut **b;
            target.url = Text::from(rewrite_target(
                &target.url,
                base_dir,
                current_page_idx,
                page_targets,
                page_lookup,
                media_lookup,
                true,
                in_zip,
                context,
            ));
        }
        Inline::Link(b) => {
            let (_, _, target) = &mut **b;
            target.url = Text::from(rewrite_target(
                &target.url,
                base_dir,
                current_page_idx,
                page_targets,
                page_lookup,
                media_lookup,
                false,
                in_zip,
                context,
            ));
        }
        _ => {}
    });
}

#[allow(
    clippy::too_many_arguments,
    reason = "the link rewrite passes the page data and the lookup tables as separate arguments"
)]
fn rewrite_target(
    raw_url: &str,
    base_dir: &str,
    current_page_idx: Option<usize>,
    page_targets: &[PageTarget],
    page_lookup: &HashMap<String, usize>,
    media_lookup: &HashMap<String, String>,
    is_image: bool,
    in_zip: bool,
    context: &mut Context,
) -> String {
    // Intra-page `#fragment` links inside a multi-page Notion ZIP must be rewritten
    // to this page's deduplicated target ID when the original ID was renamed.
    if !is_image
        && in_zip
        && let Some(frag) = raw_url.trim().strip_prefix('#')
    {
        if !frag.is_empty()
            && let Some(target) = current_page_idx.and_then(|idx| page_targets.get(idx))
            && let Some(mapped) = resolve_fragment(&target.id_map, frag)
        {
            return format!("#{mapped}");
        }
        return raw_url.to_owned();
    }

    if is_external_or_special_url(raw_url) {
        return raw_url.to_owned();
    }
    let (path_part, frag) = match raw_url.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (raw_url, None),
    };

    // Standalone (non-ZIP) `.md`/`.html`: keep all local relative links intact so
    // links to sibling files on disk (including Notion UUID filenames) keep working.
    if !in_zip {
        return raw_url.to_owned();
    }

    let decoded = percent_decode_str(path_part);
    let resolved = resolve_virtual_path(base_dir, &decoded);

    // Neutralize escaping relative image paths inside ZIP archives so downstream
    // binary writers cannot resolve `../` paths against the host filesystem.
    if is_image && resolved.is_none() {
        warn_escaping_archive_image(context, raw_url);
        return String::new();
    }

    if let Some(res) = &resolved {
        let lookup_media = |candidate: &str| -> Option<String> {
            media_lookup
                .get(candidate)
                .or_else(|| media_lookup.get(&candidate.to_ascii_lowercase()))
                .or_else(|| media_lookup.get(&clean_notion_path(candidate)))
                .cloned()
        };
        // Check bundled media first.
        if let Some(found) = lookup_media(res).or_else(|| lookup_media(&decoded)) {
            return found;
        }

        let lookup_page = |candidate: &str| -> Option<usize> {
            page_lookup
                .get(candidate)
                .or_else(|| page_lookup.get(&candidate.to_ascii_lowercase()))
                .or_else(|| page_lookup.get(&clean_notion_path(candidate)))
                .copied()
        };
        // Check bundled pages (for links), resolving `#fragment` against the target
        // page's deduplicated ID map and falling back to the target page's top anchor.
        if !is_image
            && let Some(target_idx) = lookup_page(res).or_else(|| lookup_page(&decoded))
            && let Some(target) = page_targets.get(target_idx)
        {
            return match frag {
                Some(f) if !f.is_empty() => {
                    if let Some(mapped) = resolve_fragment(&target.id_map, f) {
                        format!("#{mapped}")
                    } else {
                        format!("#{}", target.slug)
                    }
                }
                _ => format!("#{}", target.slug),
            };
        }

        if has_notion_uuid_in_path(raw_url) {
            return clean_notion_path(raw_url);
        }
    }

    match frag {
        Some(f) if !f.is_empty() => format!("{path_part}#{f}"),
        _ => raw_url.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Notion CSV database parser
// ---------------------------------------------------------------------------

fn parse_notion_csv(text: &str, title: &str, context: &Context) -> Result<Pandoc> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let max_cells = context.limits.max_table_cells;
    let rows = parse_csv_rows(text, max_cells)?;

    let mut meta = Meta::default();
    let mut blocks = Vec::new();
    if !title.is_empty() {
        meta.insert("title", meta_inlines(title));
        blocks.push(Block::header(
            1,
            Attr::new(slugify(title), Vec::new(), Vec::new()),
            words_to_inlines(title),
        ));
    }

    let num_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if rows.is_empty() || num_cols == 0 {
        return Ok(Pandoc { meta, blocks });
    }
    if rows
        .len()
        .checked_mul(num_cols)
        .is_none_or(|total| total > max_cells)
    {
        return Err(Error::Parse(
            format!("Notion CSV table exceeds maximum cell limit ({max_cells})").into(),
        ));
    }

    let make_row = |fields: Vec<String>| -> Row {
        let mut cells = Vec::with_capacity(num_cols);
        for i in 0..num_cols {
            let value = fields.get(i).map_or("", String::as_str);
            let content = csv_cell_blocks(value);
            cells.push(Cell {
                attr: Attr::default(),
                align: Alignment::AlignDefault,
                row_span: 1,
                col_span: 1,
                content,
            });
        }
        Row {
            attr: Attr::default(),
            cells,
        }
    };

    let mut iter = rows.into_iter();
    let head_rows = iter.next().map(|r| vec![make_row(r)]).unwrap_or_default();
    let body_rows: Vec<Row> = iter.map(make_row).collect();

    let col_specs = vec![
        ColSpec {
            align: Alignment::AlignDefault,
            width: ColWidth::ColWidthDefault,
        };
        num_cols
    ];

    blocks.push(Block::Table(Box::new(Table {
        attr: Attr::new(
            "",
            vec![weavon_core::shared::text_from("notion-database")],
            Vec::new(),
        ),
        caption: Caption::default(),
        col_specs,
        head: TableHead {
            attr: Attr::default(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: Vec::new(),
            body: body_rows,
        }],
        foot: TableFoot::default(),
    })));

    Ok(Pandoc { meta, blocks })
}

fn parse_csv_rows(input: &str, max_cells: usize) -> Result<Vec<Vec<String>>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut total_cells = 0usize;

    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if !field_started && field.is_empty() => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                total_cells = total_cells.saturating_add(1);
                if total_cells > max_cells {
                    return Err(Error::Parse(
                        format!("Notion CSV table exceeds maximum cell limit ({max_cells})").into(),
                    ));
                }
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\n' => {
                if field_started || !field.is_empty() || !row.is_empty() {
                    total_cells = total_cells.saturating_add(1);
                    if total_cells > max_cells {
                        return Err(Error::Parse(
                            format!("Notion CSV table exceeds maximum cell limit ({max_cells})")
                                .into(),
                        ));
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                field_started = false;
            }
            other => {
                field.push(other);
                field_started = true;
            }
        }
    }
    if field_started || !field.is_empty() || !row.is_empty() {
        total_cells = total_cells.saturating_add(1);
        if total_cells > max_cells {
            return Err(Error::Parse(
                format!("Notion CSV table exceeds maximum cell limit ({max_cells})").into(),
            ));
        }
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

fn csv_cell_blocks(value: &str) -> Vec<Block> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    let mut inlines = Vec::new();
    for (idx, line) in value.split('\n').enumerate() {
        let line_inlines = words_to_inlines(line);
        if idx > 0 && !inlines.is_empty() && !line_inlines.is_empty() {
            inlines.push(Inline::LineBreak);
        }
        inlines.extend(line_inlines);
    }
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

// ---------------------------------------------------------------------------
// Notion Markdown parser
// ---------------------------------------------------------------------------

fn notion_markdown_options(options: &ReaderOptions) -> ReaderOptions {
    let mut opts = options.clone();
    opts.extensions = default_extensions("markdown");
    for ext in [
        Extension::TaskLists,
        Extension::PipeTables,
        Extension::Strikeout,
        Extension::FencedCodeBlocks,
        Extension::BacktickCodeBlocks,
        Extension::FencedCodeAttributes,
        Extension::AutoIdentifiers,
        Extension::FencedDivs,
        Extension::TexMathDollars,
        Extension::Footnotes,
    ] {
        opts.extensions.enable(ext);
    }
    opts.native_features = true;
    opts
}

fn parse_notion_markdown(
    text: &str,
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<Pandoc> {
    let md_opts = notion_markdown_options(options);
    let mut meta = Meta::default();

    // Extract optional Notion header property lines immediately after a leading `# Title`.
    let (title_line, properties, body_text) = split_notion_md_properties(text);
    if let Some(title) = &title_line {
        meta.insert("title", meta_inlines(title));
    }

    let mut blocks = Vec::new();
    if let Some(title) = title_line {
        let heading_doc = weavon_markdown::read_markdown(
            &format!("# {title}\n"),
            "notion.md",
            &md_opts,
            context,
        )?;
        blocks.extend(heading_doc.blocks);
    }
    if !properties.is_empty() {
        apply_properties_to_meta(&properties, &mut meta);
        blocks.push(build_properties_table(&properties));
    }

    let parsed_body = parse_notion_md_chunks(&body_text, 0, &md_opts, context)?;
    blocks.extend(parsed_body);

    Ok(Pandoc { meta, blocks })
}

/// Splits a leading `# Title` and contiguous `Key: Value` Notion property lines
/// from the Markdown body.
fn split_notion_md_properties(text: &str) -> (Option<String>, Vec<(String, String)>, String) {
    let lines: Vec<&str> = text.lines().collect();
    let mut idx = 0usize;
    while lines.get(idx).is_some_and(|l| l.trim().is_empty()) {
        idx += 1;
    }
    let Some(first) = lines.get(idx) else {
        return (None, Vec::new(), String::new());
    };
    let Some(title_raw) = first.strip_prefix("# ") else {
        return (None, Vec::new(), text.to_owned());
    };
    let title = title_raw.trim().to_owned();
    let after_title = idx + 1;
    let mut scan = after_title;
    // Allow at most one blank line between `# Title` and property block.
    if lines.get(scan).is_some_and(|l| l.trim().is_empty()) {
        scan += 1;
    }
    let mut props: Vec<(String, String)> = Vec::new();
    let mut prop_end = scan;
    while let Some(&line) = lines.get(prop_end) {
        if line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = parse_property_line(line) {
            props.push((k, v));
            prop_end += 1;
        } else {
            props.clear();
            break;
        }
    }
    let is_property_block = props.len() >= 2
        || (props.len() == 1
            && props
                .first()
                .is_some_and(|(k, _)| is_known_notion_property(k)));
    if is_property_block {
        let rest = lines.get(prop_end..).unwrap_or_default().join("\n");
        (Some(title), props, rest)
    } else {
        let rest = lines.get(after_title..).unwrap_or_default().join("\n");
        (Some(title), Vec::new(), rest)
    }
}

fn parse_property_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.starts_with(['#', '-', '*', '>', '<', '`', '|']) {
        return None;
    }
    let (key, value) = trimmed.split_once(": ")?;
    let key = key.trim();
    let value = value.trim();
    if key.is_empty() || key.len() > 40 || value.is_empty() {
        return None;
    }
    if !key
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '/'))
    {
        return None;
    }
    Some((key.to_owned(), value.to_owned()))
}

fn is_known_notion_property(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "created"
            | "created time"
            | "updated"
            | "last edited"
            | "last edited time"
            | "author"
            | "owner"
            | "assignee"
            | "status"
            | "tags"
            | "tag"
            | "category"
            | "date"
            | "priority"
            | "url"
    )
}

fn apply_properties_to_meta(properties: &[(String, String)], meta: &mut Meta) {
    for (k, v) in properties {
        match k.to_ascii_lowercase().as_str() {
            "author" | "owner" | "created by" => {
                if meta.get("author").is_none() {
                    meta.insert("author", MetaValue::MetaList(vec![meta_inlines(v)]));
                }
            }
            "date" | "created" | "created time" | "last edited" | "updated" => {
                if meta.get("date").is_none() {
                    meta.insert("date", meta_inlines(v));
                }
            }
            "tags" | "tag" => {
                let items: Vec<MetaValue> = v
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(meta_inlines)
                    .collect();
                if !items.is_empty() && meta.get("tags").is_none() {
                    meta.insert("tags", MetaValue::MetaList(items));
                }
            }
            _ => {}
        }
    }
}

fn build_properties_table(properties: &[(String, String)]) -> Block {
    let text_cell = |s: &str| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(vec![Inline::Str(
            weavon_core::shared::text_from(s),
        )])],
    };
    let head = TableHead {
        attr: Attr::default(),
        rows: vec![Row {
            attr: Attr::default(),
            cells: vec![text_cell("Property"), text_cell("Value")],
        }],
    };
    let body_rows: Vec<Row> = properties
        .iter()
        .map(|(k, v)| Row {
            attr: Attr::default(),
            cells: vec![text_cell(k), text_cell(v)],
        })
        .collect();
    Block::Table(Box::new(Table {
        attr: Attr::new(
            "",
            vec![weavon_core::shared::text_from("notion-properties")],
            Vec::new(),
        ),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            },
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            },
        ],
        head,
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: Vec::new(),
            body: body_rows,
        }],
        foot: TableFoot::default(),
    }))
}

fn parse_notion_md_chunks(
    text: &str,
    depth: usize,
    md_opts: &ReaderOptions,
    context: &mut Context,
) -> Result<Vec<Block>> {
    if depth >= MAX_BLOCK_NESTING {
        let doc = weavon_markdown::read_markdown(text, "notion.md", md_opts, context)?;
        return Ok(doc.blocks);
    }

    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut plain_buf = String::new();
    let mut in_fence: Option<(char, usize)> = None;
    let mut i = 0usize;

    let flush_plain = |buf: &mut String, out: &mut Vec<Block>, ctx: &mut Context| -> Result<()> {
        if buf.trim().is_empty() {
            buf.clear();
            return Ok(());
        }
        let doc = weavon_markdown::read_markdown(buf, "notion.md", md_opts, ctx)?;
        out.extend(doc.blocks);
        buf.clear();
        Ok(())
    };

    while let Some(&line) = lines.get(i) {
        let trimmed = line.trim();

        // Track fenced code blocks so `<aside>` / `<details>` inside code stay literal.
        if let Some((fence_ch, fence_len)) = in_fence {
            if is_closing_fence(trimmed, fence_ch, fence_len) {
                in_fence = None;
            }
            plain_buf.push_str(line);
            plain_buf.push('\n');
            i += 1;
            continue;
        }
        if let Some(fence) = opening_fence(trimmed) {
            in_fence = Some(fence);
            plain_buf.push_str(line);
            plain_buf.push('\n');
            i += 1;
            continue;
        }

        // Notion `<aside>...</aside>` callout block.
        if starts_with_tag_ci(trimmed, "<aside") {
            flush_plain(&mut plain_buf, &mut blocks, context)?;
            let (inner, next_i) = collect_tag_block(&lines, i, "aside");
            let (kind, cleaned_inner) = extract_callout_icon_and_body(&inner);
            let body = parse_notion_md_chunks(&cleaned_inner, depth + 1, md_opts, context)?;
            blocks.push(make_callout_block(
                kind,
                None,
                CalloutCollapse::None,
                Vec::new(),
                body,
            ));
            i = next_i;
            continue;
        }

        // Notion `<details><summary>...</summary>...</details>` toggle block.
        if starts_with_tag_ci(trimmed, "<details") {
            flush_plain(&mut plain_buf, &mut blocks, context)?;
            let (inner, next_i) = collect_tag_block(&lines, i, "details");
            let (summary, body_md) = extract_details_summary(&inner);
            let body = parse_notion_md_chunks(&body_md, depth + 1, md_opts, context)?;
            blocks.push(make_callout_block(
                CalloutKind::Note,
                summary.map(weavon_core::shared::text_owned),
                CalloutCollapse::Closed,
                vec![weavon_core::shared::text_from("toggle")],
                body,
            ));
            i = next_i;
            continue;
        }

        plain_buf.push_str(line);
        plain_buf.push('\n');
        i += 1;
    }

    flush_plain(&mut plain_buf, &mut blocks, context)?;
    Ok(blocks)
}

fn opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    (count >= 3).then_some((first, count))
}

fn is_closing_fence(trimmed: &str, ch: char, min_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    count >= min_len
        && trimmed
            .get(count * ch.len_utf8()..)
            .is_some_and(|s| s.trim().is_empty())
}

fn starts_with_tag_ci(trimmed: &str, prefix: &str) -> bool {
    trimmed
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        && trimmed
            .as_bytes()
            .get(prefix.len())
            .is_none_or(|&b| b == b'>' || b.is_ascii_whitespace())
}

/// Collects lines from an opening `<tag...>` through its balanced closing `</tag>`.
fn collect_tag_block(lines: &[&str], start: usize, tag: &str) -> (String, usize) {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let first = lines.get(start).map_or("", |l| l.trim());
    let after_open = first.split_once('>').map_or("", |(_, rest)| rest);

    // Single-line `<aside>...</aside>`.
    if let Some(close_pos) = find_ascii_ci(after_open, &close_tag) {
        return (
            after_open.get(..close_pos).unwrap_or("").trim().to_owned(),
            start + 1,
        );
    }

    let mut inner = String::new();
    if !after_open.trim().is_empty() {
        inner.push_str(after_open);
        inner.push('\n');
    }

    let mut depth = 1usize;
    let mut i = start + 1;
    while let Some(&line) = lines.get(i) {
        let trimmed = line.trim();
        if starts_with_tag_ci(trimmed, &open_prefix) {
            depth += 1;
            inner.push_str(line);
            inner.push('\n');
        } else if let Some(close_pos) = find_ascii_ci(line, &close_tag) {
            depth -= 1;
            if depth == 0 {
                let before = line.get(..close_pos).unwrap_or("");
                if !before.trim().is_empty() {
                    inner.push_str(before);
                    inner.push('\n');
                }
                return (inner, i + 1);
            }
            inner.push_str(line);
            inner.push('\n');
        } else {
            inner.push_str(line);
            inner.push('\n');
        }
        i += 1;
    }
    (inner, i)
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

fn extract_details_summary(inner: &str) -> (Option<String>, String) {
    if let Some(open) = find_ascii_ci(inner, "<summary")
        && let Some(gt_rel) = inner.get(open..).and_then(|s| s.find('>'))
    {
        let content_start = open + gt_rel + 1;
        if let Some(after_open) = inner.get(content_start..)
            && let Some(close_rel) = find_ascii_ci(after_open, "</summary>")
        {
            let summary = after_open.get(..close_rel).unwrap_or("").trim().to_owned();
            let after_close = close_rel + "</summary>".len();
            let mut rest = String::new();
            rest.push_str(inner.get(..open).unwrap_or("").trim());
            if !rest.is_empty() {
                rest.push('\n');
            }
            rest.push_str(after_open.get(after_close..).unwrap_or("").trim_start());
            return ((!summary.is_empty()).then_some(summary), rest);
        }
    }
    (None, inner.to_owned())
}

fn extract_callout_icon_and_body(inner: &str) -> (CalloutKind, String) {
    let mut rest = inner.trim_start();
    // Strip leading Notion icon `<img ...>` tag if present.
    if starts_with_tag_ci(rest, "<img")
        && let Some((_, tail)) = rest.split_once('>')
    {
        rest = tail.trim_start();
    }
    if let Some((kind, after)) = match_callout_emoji(rest) {
        return (kind, after.trim_start().to_owned());
    }
    (CalloutKind::Note, rest.to_owned())
}

fn match_callout_emoji(text: &str) -> Option<(CalloutKind, &str)> {
    const TABLE: &str =
        "💡:t ⚠️:w ⚠:w 🚨:w ℹ️:i ℹ:i ❗:m ‼️:m 🔥:d ❌:d 🛑:d ✅:s ☑️:s ❓:q 📝:n 📌:n 💬:n";
    for entry in TABLE.split(' ') {
        if let Some((emoji, code)) = entry.split_once(':')
            && let Some(after) = text.strip_prefix(emoji)
        {
            let kind = match code {
                "t" => CalloutKind::Tip,
                "w" => CalloutKind::Warning,
                "i" => CalloutKind::Info,
                "m" => CalloutKind::Important,
                "d" => CalloutKind::Danger,
                "s" => CalloutKind::Success,
                "q" => CalloutKind::Question,
                _ => CalloutKind::Note,
            };
            return Some((kind, after));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Notion HTML export parser
// ---------------------------------------------------------------------------

fn parse_notion_html(html: &str, options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
    let rewritten = rewrite_notion_html(html);
    let mut doc = read_html_fragment(&rewritten.html, options, context)?;
    if let Some(title) = rewritten.title
        && doc.meta.get("title").is_none()
    {
        doc.meta.insert("title", meta_inlines(&title));
    }
    // Promote any remaining `<aside>` / callout blocks and clean property metadata.
    extract_notion_html_table_meta(&doc.blocks, &mut doc.meta);
    cleanup_notion_html_blocks(&mut doc.blocks, false);
    Ok(doc)
}

fn cleanup_notion_html_blocks(blocks: &mut Vec<Block>, inside_callout: bool) {
    let mut cleaned = Vec::with_capacity(blocks.len());
    for mut block in std::mem::take(blocks) {
        match &mut block {
            Block::Div(b) => {
                let is_callout = inside_callout || b.0.has_class("callout");
                cleanup_notion_html_blocks(&mut b.1, is_callout);
                let is_plain = b.0 == Attr::default();
                if is_plain && (b.1.is_empty() || inside_callout) {
                    cleaned.extend(std::mem::take(&mut b.1));
                    continue;
                }
            }
            Block::BlockQuote(inner) => cleanup_notion_html_blocks(inner, inside_callout),
            Block::BulletList(items) => {
                for item in items {
                    cleanup_notion_html_blocks(item, inside_callout);
                }
            }
            Block::OrderedList(b) => {
                for item in &mut b.1 {
                    cleanup_notion_html_blocks(item, inside_callout);
                }
            }
            Block::DefinitionList(defs) => {
                for (_, def_blocks) in defs {
                    for item in def_blocks {
                        cleanup_notion_html_blocks(item, inside_callout);
                    }
                }
            }
            Block::Figure(b) => cleanup_notion_html_blocks(&mut b.2, inside_callout),
            Block::Table(table) => {
                for row in &mut table.head.rows {
                    for cell in &mut row.cells {
                        cleanup_notion_html_blocks(&mut cell.content, inside_callout);
                    }
                }
                for body in &mut table.bodies {
                    for row in body.head.iter_mut().chain(body.body.iter_mut()) {
                        for cell in &mut row.cells {
                            cleanup_notion_html_blocks(&mut cell.content, inside_callout);
                        }
                    }
                }
                for row in &mut table.foot.rows {
                    for cell in &mut row.cells {
                        cleanup_notion_html_blocks(&mut cell.content, inside_callout);
                    }
                }
            }
            _ => {}
        }
        cleaned.push(block);
    }
    *blocks = cleaned;
}

struct RewrittenNotionHtml {
    html: String,
    title: Option<String>,
}

fn rewrite_notion_html(input: &str) -> RewrittenNotionHtml {
    let tokens = weavon_tagsoup::tokenize_borrowed(input);
    let mut out = String::with_capacity(input.len());
    let mut title: Option<String> = None;

    enum Frame {
        Normal(String),
        CloseWith { source: String, close: &'static str },
        Unwrap(String),
        Skip(String),
    }

    let mut stack: Vec<Frame> = Vec::new();
    let mut skip_depth = 0usize;
    let mut i = 0usize;

    while let Some(token) = tokens.tokens.get(i) {
        match &token.kind {
            BorrowedTokenKind::Text(t) => {
                if skip_depth == 0 {
                    escape_into(t, &mut out);
                }
            }
            BorrowedTokenKind::Comment(_) => {}
            BorrowedTokenKind::Open(name, attr_range) => {
                let lower = name.to_ascii_lowercase();
                let attrs = tokens.attrs.get(attr_range.as_range()).unwrap_or(&[]);
                let class_attr = attrs
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("class"))
                    .map(|(_, v)| v.as_ref())
                    .unwrap_or("");

                if skip_depth > 0 {
                    if !is_html_void(&lower) && stack.len() < 512 {
                        stack.push(Frame::Skip(lower));
                        skip_depth += 1;
                    }
                    i += 1;
                    continue;
                }

                // Skip Notion chrome: style, script, page-header-icon, page-cover-image.
                if matches!(lower.as_str(), "style" | "script")
                    || has_class(class_attr, "page-header-icon")
                    || has_class(class_attr, "page-cover-image")
                    || has_class(class_attr, "icon")
                {
                    if !is_html_void(&lower) && stack.len() < 512 {
                        stack.push(Frame::Skip(lower));
                        skip_depth = 1;
                    }
                    i += 1;
                    continue;
                }

                // Capture `<h1 class="page-title">` text as document title.
                if lower == "h1" && has_class(class_attr, "page-title") && title.is_none() {
                    let captured = peek_element_text(&tokens, i, "h1");
                    if !captured.is_empty() {
                        title = Some(captured);
                    }
                }

                // Notion checkbox div: `<div class="checkbox checkbox-on"></div>`.
                if lower == "div" && has_class(class_attr, "checkbox") {
                    if has_class(class_attr, "checkbox-on") {
                        out.push_str("☒ ");
                    } else {
                        out.push_str("☐ ");
                    }
                    if stack.len() < 512 {
                        stack.push(Frame::Skip(lower));
                        skip_depth = 1;
                    }
                    i += 1;
                    continue;
                }

                // Notion callout: `<figure class="callout">` or `<aside>`.
                if (lower == "figure" && has_class(class_attr, "callout")) || lower == "aside" {
                    let kind = peek_callout_kind(&tokens, i, &lower);
                    let kind_str = kind.as_str();
                    out.push_str(&format!(
                        r#"<div class="callout callout-{kind_str}" kind="{kind_str}">"#
                    ));
                    if stack.len() < 512 {
                        stack.push(Frame::CloseWith {
                            source: lower,
                            close: "div",
                        });
                    }
                    i += 1;
                    continue;
                }

                // Notion `<details><summary>Title</summary>...</details>`.
                if lower == "details" {
                    let summary = peek_details_summary(&tokens, i);
                    let title_attr = summary
                        .as_deref()
                        .map(|s| format!(r#" title="{}""#, escape_html_attr(s)))
                        .unwrap_or_default();
                    out.push_str(&format!(
                        r#"<div class="callout callout-note toggle" kind="note"{title_attr} collapse="closed">"#
                    ));
                    if stack.len() < 512 {
                        stack.push(Frame::CloseWith {
                            source: lower,
                            close: "div",
                        });
                    }
                    i += 1;
                    continue;
                }

                // Skip `<summary>...</summary>` inside rewritten `<details>`.
                if lower == "summary" {
                    if stack.len() < 512 {
                        stack.push(Frame::Skip(lower));
                        skip_depth = 1;
                    }
                    i += 1;
                    continue;
                }

                // Unwrap structural Notion wrappers (`<article class="page">`, `<div class="page-body">`,
                // `<header>`, and `.to-do-children-checked`/`.to-do-children-unchecked` wrappers).
                if (lower == "article" && has_class(class_attr, "page"))
                    || (lower == "div" && has_class(class_attr, "page-body"))
                    || ((lower == "span" || lower == "div")
                        && (has_class(class_attr, "to-do-children-checked")
                            || has_class(class_attr, "to-do-children-unchecked")))
                    || lower == "header"
                {
                    if stack.len() < 512 {
                        stack.push(Frame::Unwrap(lower));
                    }
                    i += 1;
                    continue;
                }

                // Pass through element with cleaned attributes.
                let cleaned: Vec<(Text, Text)> = attrs
                    .iter()
                    .filter(|(k, _)| !k.eq_ignore_ascii_case("style"))
                    .map(|(k, v)| {
                        (
                            weavon_core::shared::text_from(k.as_ref()),
                            weavon_core::shared::text_from(v.as_ref()),
                        )
                    })
                    .collect();
                render_open(name, &cleaned, &mut out);
                if !is_html_void(&lower) && stack.len() < 512 {
                    stack.push(Frame::Normal(lower));
                }
            }
            BorrowedTokenKind::Close(name) => {
                let lower = name.to_ascii_lowercase();
                if let Some(pos) = stack.iter().rposition(|f| match f {
                    Frame::Normal(t)
                    | Frame::CloseWith { source: t, .. }
                    | Frame::Unwrap(t)
                    | Frame::Skip(t) => t == &lower,
                }) {
                    while stack.len() > pos {
                        if let Some(frame) = stack.pop() {
                            match frame {
                                Frame::Skip(_) => {
                                    skip_depth = skip_depth.saturating_sub(1);
                                }
                                Frame::Unwrap(_) => {}
                                Frame::CloseWith { close, .. } if skip_depth == 0 => {
                                    render_close(close, &mut out);
                                }
                                Frame::Normal(tag) if skip_depth == 0 => {
                                    render_close(&tag, &mut out);
                                }
                                _ => {}
                            }
                        }
                    }
                } else if skip_depth == 0 && !is_html_void(&lower) {
                    render_close(name, &mut out);
                }
            }
        }
        i += 1;
    }

    RewrittenNotionHtml { html: out, title }
}

fn has_class(class_attr: &str, needle: &str) -> bool {
    class_attr
        .split_whitespace()
        .any(|c| c.eq_ignore_ascii_case(needle))
}

fn is_html_void(lower: &str) -> bool {
    lower.starts_with(['!', '?']) || is_void_tag(lower)
}

fn peek_element_text(
    tokens: &weavon_tagsoup::BorrowedTokens<'_>,
    start: usize,
    tag_lower: &str,
) -> String {
    let mut out = String::new();
    let mut depth = 1usize;
    let mut i = start + 1;
    while depth > 0
        && let Some(tok) = tokens.tokens.get(i)
    {
        match &tok.kind {
            BorrowedTokenKind::Open(n, _) if n.eq_ignore_ascii_case(tag_lower) => depth += 1,
            BorrowedTokenKind::Close(n) if n.eq_ignore_ascii_case(tag_lower) => depth -= 1,
            BorrowedTokenKind::Text(t) => out.push_str(t),
            _ => {}
        }
        i += 1;
    }
    out.trim().to_owned()
}

fn peek_callout_kind(
    tokens: &weavon_tagsoup::BorrowedTokens<'_>,
    start: usize,
    tag_lower: &str,
) -> CalloutKind {
    let text = peek_element_text(tokens, start, tag_lower);
    let trimmed = text.trim_start();
    match_callout_emoji(trimmed).map_or(CalloutKind::Note, |(k, _)| k)
}

fn peek_details_summary(
    tokens: &weavon_tagsoup::BorrowedTokens<'_>,
    start: usize,
) -> Option<String> {
    let mut depth = 1usize;
    let mut i = start + 1;
    while depth > 0
        && let Some(tok) = tokens.tokens.get(i)
    {
        match &tok.kind {
            BorrowedTokenKind::Open(n, _) if n.eq_ignore_ascii_case("details") => depth += 1,
            BorrowedTokenKind::Close(n) if n.eq_ignore_ascii_case("details") => depth -= 1,
            BorrowedTokenKind::Open(n, _) if depth == 1 && n.eq_ignore_ascii_case("summary") => {
                let text = peek_element_text(tokens, i, "summary");
                return (!text.is_empty()).then_some(text);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn extract_notion_html_table_meta(blocks: &[Block], meta: &mut Meta) {
    for block in blocks {
        if let Block::Table(table) = block
            && table.attr.has_class("properties")
        {
            let mut props = Vec::new();
            for row in table
                .head
                .rows
                .iter()
                .chain(table.bodies.iter().flat_map(|b| b.body.iter()))
            {
                if let [c0, c1, ..] = row.cells.as_slice() {
                    let k = cell_text(c0);
                    let v = cell_text(c1);
                    if !k.is_empty() && !v.is_empty() {
                        props.push((k, v));
                    }
                }
            }
            apply_properties_to_meta(&props, meta);
        }
    }
}

fn cell_text(cell: &Cell) -> String {
    let mut out = String::new();
    for block in &cell.content {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&stringify(inlines));
            }
            _ => {}
        }
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use weavon_archive::zip::ArchiveWriter;
    use weavon_ast::walk::query_blocks;
    use weavon_core::CompatMode;

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ArchiveWriter::new();
        for (name, data) in entries {
            let _ = writer.write_deflated(name, data);
        }
        writer.finish().unwrap_or_default()
    }

    fn collect_all_ids(doc: &Pandoc) -> Vec<String> {
        fn push(id: &Text, out: &mut Vec<String>) {
            if !id.is_empty() {
                out.push(id.to_string());
            }
        }
        fn visit_inlines(inlines: &[Inline], out: &mut Vec<String>) {
            for inline in inlines {
                match inline {
                    Inline::Emph(xs)
                    | Inline::Underline(xs)
                    | Inline::Strong(xs)
                    | Inline::Strikeout(xs)
                    | Inline::Superscript(xs)
                    | Inline::Subscript(xs)
                    | Inline::SmallCaps(xs) => visit_inlines(xs, out),
                    Inline::Quoted(_, xs) => visit_inlines(xs, out),
                    Inline::Cite(b) => visit_inlines(&b.1, out),
                    Inline::Code(b) => push(&b.0.id, out),
                    Inline::Link(b) | Inline::Image(b) => {
                        push(&b.0.id, out);
                        visit_inlines(&b.1, out);
                    }
                    Inline::Span(b) => {
                        push(&b.0.id, out);
                        visit_inlines(&b.1, out);
                    }
                    Inline::Note(bs) => visit_blocks(bs, out),
                    _ => {}
                }
            }
        }
        fn visit_blocks(blocks: &[Block], out: &mut Vec<String>) {
            for block in blocks {
                match block {
                    Block::Plain(xs) | Block::Para(xs) => visit_inlines(xs, out),
                    Block::LineBlock(lines) => {
                        for line in lines {
                            visit_inlines(line, out);
                        }
                    }
                    Block::CodeBlock(b) => push(&b.0.id, out),
                    Block::BlockQuote(bs) => visit_blocks(bs, out),
                    Block::OrderedList(b) => {
                        for item in &b.1 {
                            visit_blocks(item, out);
                        }
                    }
                    Block::BulletList(items) => {
                        for item in items {
                            visit_blocks(item, out);
                        }
                    }
                    Block::DefinitionList(defs) => {
                        for (t, ds) in defs {
                            visit_inlines(t, out);
                            for d in ds {
                                visit_blocks(d, out);
                            }
                        }
                    }
                    Block::Header(b) => {
                        push(&b.1.id, out);
                        visit_inlines(&b.2, out);
                    }
                    Block::Table(t) => {
                        push(&t.attr.id, out);
                        push(&t.head.attr.id, out);
                        for row in &t.head.rows {
                            push(&row.attr.id, out);
                            for cell in &row.cells {
                                push(&cell.attr.id, out);
                                visit_blocks(&cell.content, out);
                            }
                        }
                        for body in &t.bodies {
                            push(&body.attr.id, out);
                            for row in body.head.iter().chain(&body.body) {
                                push(&row.attr.id, out);
                                for cell in &row.cells {
                                    push(&cell.attr.id, out);
                                    visit_blocks(&cell.content, out);
                                }
                            }
                        }
                        push(&t.foot.attr.id, out);
                    }
                    Block::Figure(b) => {
                        push(&b.0.id, out);
                        visit_blocks(&b.2, out);
                    }
                    Block::Div(b) => {
                        push(&b.0.id, out);
                        visit_blocks(&b.1, out);
                    }
                    Block::RawBlock(_) | Block::HorizontalRule => {}
                }
            }
        }
        let mut ids = Vec::new();
        visit_blocks(&doc.blocks, &mut ids);
        ids
    }

    fn collect_labeled_links(doc: &Pandoc) -> Vec<(String, String)> {
        let mut links = Vec::new();
        let mut clone = doc.clone();
        walk_inlines_mut(&mut clone, |inline| {
            if let Inline::Link(b) = inline {
                links.push((stringify(&b.1).into_string(), b.2.url.to_string()));
            }
        });
        links
    }

    #[test]
    fn notion_zip_html_deduplicates_heading_and_inline_ids_and_rewrites_fragments() {
        let uuid_a = "11111111111111111111111111111111";
        let uuid_b = "22222222222222222222222222222222";
        let html_a = format!(
            r##"<html><body><article class="page"><header><h1 class="page-title">Page A</h1></header>
            <div class="page-body">
              <h2 id="setup">Setup</h2>
              <p><span id="note">Note A</span></p>
              <p><a href="b%20{uuid_b}.html#setup">Jump to B</a></p>
              <p><a href="b%20{uuid_b}.html#missing">Fallback to B</a></p>
              <p><a href="#setup">Local A setup</a></p>
            </div></article></body></html>"##
        );
        let html_b = format!(
            r##"<html><body><article class="page"><header><h1 class="page-title">Page B</h1></header>
            <div class="page-body">
              <h2 id="setup">Setup</h2>
              <p><span id="note">Note B</span></p>
              <p><a href="#setup">Local B setup</a></p>
              <p><a href="a%20{uuid_a}.html#setup">Back to A</a></p>
            </div></article></body></html>"##
        );
        let zip = make_zip(&[
            (&format!("a {uuid_a}.html"), html_a.as_bytes()),
            (&format!("b {uuid_b}.html"), html_b.as_bytes()),
        ]);

        let mut ctx = Context::pure().with_compat(CompatMode::Native);
        let doc = read_notion(&zip, &ReaderOptions::default(), &mut ctx)
            .ok()
            .unwrap_or_default();

        // Zero duplicate IDs across the entire combined AST.
        let ids = collect_all_ids(&doc);
        let unique: std::collections::HashSet<&String> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len(), "duplicate IDs found: {ids:?}");

        // Collect all H2 setup headings in order.
        let mut setup_ids = Vec::new();
        query_blocks(&doc, |block| {
            if let Block::Header(h) = block
                && h.0 == 2
                && stringify(&h.2).as_str() == "Setup"
            {
                setup_ids.push(h.1.id.to_string());
            }
        });
        assert_eq!(
            setup_ids.len(),
            2,
            "expected two Setup headings: {setup_ids:?}"
        );
        assert_ne!(setup_ids[0], setup_ids[1]);

        let links = collect_labeled_links(&doc);
        let find_link = |label: &str| {
            links
                .iter()
                .find(|(l, _)| l == label)
                .map(|(_, u)| u.as_str())
        };
        assert_eq!(
            find_link("Jump to B"),
            Some(format!("#{}", setup_ids[1]).as_str())
        );
        assert_eq!(
            find_link("Local A setup"),
            Some(format!("#{}", setup_ids[0]).as_str())
        );
        assert_eq!(
            find_link("Local B setup"),
            Some(format!("#{}", setup_ids[1]).as_str())
        );
        assert_eq!(
            find_link("Back to A"),
            Some(format!("#{}", setup_ids[0]).as_str())
        );
        assert_eq!(find_link("Fallback to B"), Some("#b"));
    }

    #[test]
    fn notion_zip_csv_database_parses_into_titled_table_and_resolves_links() {
        let md = concat!(
            "# Roadmap\n\n",
            "Track work in [Tasks DB](Tasks%20abcdef0123456789abcdef0123456789.csv).\n",
        );
        let csv = "\u{feff}Name,Owner,Notes\r\n\"Ship, fast\",Alice,\"Line 1\nLine \"\"2\"\"\"\r\nPolish,Bob\r\n";
        let zip = make_zip(&[
            ("Roadmap 0123456789abcdef0123456789abcdef.md", md.as_bytes()),
            ("Tasks abcdef0123456789abcdef0123456789.csv", csv.as_bytes()),
        ]);

        let mut ctx = Context::pure().with_compat(CompatMode::Native);
        let doc = read_notion(&zip, &ReaderOptions::default(), &mut ctx)
            .ok()
            .unwrap_or_default();

        // Primary markdown page retains root title.
        assert_eq!(
            doc.meta
                .get("title")
                .map(|v| weavon_core::shared::stringify_meta(v).into_string())
                .as_deref(),
            Some("Roadmap")
        );

        // Link to CSV resolves to `#tasks`.
        let links = collect_labeled_links(&doc);
        assert!(
            links.iter().any(|(l, u)| l == "Tasks DB" && u == "#tasks"),
            "{links:?}"
        );

        // Titled heading + Table with parsed CSV cells exist.
        assert!(doc.blocks.iter().any(
            |b| matches!(b, Block::Header(h) if h.1.id.as_str() == "tasks" && stringify(&h.2).as_str() == "Tasks")
        ));
        let table = doc.blocks.iter().find_map(|b| match b {
            Block::Table(t) if t.attr.has_class("notion-database") => Some(t),
            _ => None,
        });
        assert!(table.is_some(), "expected notion-database table");
        if let Some(table) = table {
            assert_eq!(table.col_specs.len(), 3);
            assert_eq!(table.head.rows.len(), 1);
            assert_eq!(table.bodies[0].body.len(), 2);
            assert_eq!(cell_text(&table.head.rows[0].cells[0]), "Name");
            assert_eq!(cell_text(&table.bodies[0].body[0].cells[0]), "Ship, fast");
            assert!(
                cell_text(&table.bodies[0].body[0].cells[2]).contains("Line \"2\""),
                "{}",
                cell_text(&table.bodies[0].body[0].cells[2])
            );
            // Ragged row padded to 3 cells.
            assert_eq!(table.bodies[0].body[1].cells.len(), 3);
            assert_eq!(cell_text(&table.bodies[0].body[1].cells[2]), "");
        }
    }

    #[test]
    fn notion_zip_csv_enforces_table_cell_limit() {
        let csv = "A,B,C\n1,2,3\n4,5,6\n";
        let zip = make_zip(&[("Big 0123456789abcdef0123456789abcdef.csv", csv.as_bytes())]);
        let mut ctx = Context::pure().with_compat(CompatMode::Native);
        ctx.limits.max_table_cells = 4;
        let err = read_notion(&zip, &ReaderOptions::default(), &mut ctx);
        assert!(err.is_err(), "expected CSV cell limit error");
    }

    #[test]
    fn notion_zip_fragment_matching_page_slug_resolves_to_actual_heading() {
        let page_a = "# Index\n\n[Jump](B.md#b) and [Top](B.md).\n";
        let page_b = "# Title\n\n## B\n\nDetails.\n";
        let zip = make_zip(&[("A.md", page_a.as_bytes()), ("B.md", page_b.as_bytes())]);

        let mut ctx = Context::pure().with_compat(CompatMode::Native);
        let doc = read_notion(&zip, &ReaderOptions::default(), &mut ctx)
            .ok()
            .unwrap_or_default();

        let links = collect_labeled_links(&doc);
        let find_link = |label: &str| {
            links
                .iter()
                .find(|(l, _)| l == label)
                .map(|(_, u)| u.as_str())
        };
        // `# Title` claims page slug `#b`; `## B` is deduplicated to `#b-1`.
        assert_eq!(find_link("Top"), Some("#b"), "{links:?}");
        assert_eq!(find_link("Jump"), Some("#b-1"), "{links:?}");
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::Header(h) if h.0 == 2 && h.1.id.as_str() == "b-1" && stringify(&h.2).as_str() == "B"
        )));
    }

    #[test]
    fn notion_slug_pool_deduplicates_thousands_of_duplicate_headings_linearly() {
        let mut pool = SlugPool::default();
        let mut seen = std::collections::HashSet::with_capacity(8_000);
        for _ in 0..8_000 {
            assert!(seen.insert(pool.allocate("same")));
        }
        assert!(seen.contains("same"));
        assert!(seen.contains("same-7999"));
    }
}
