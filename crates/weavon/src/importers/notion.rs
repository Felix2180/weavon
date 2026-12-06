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

use std::collections::{HashMap, HashSet};
use weavon_ast::SortCold as _;

use weavon_ast::callout::{CalloutCollapse, CalloutKind};
use weavon_ast::walk::walk_inlines_mut;
use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Inline, Meta, MetaValue, Pandoc, Row,
    Table, TableBody, TableFoot, TableHead, Text,
};
use weavon_core::shared::stringify;
use weavon_core::{Context, Extension, ReaderOptions, Result, default_extensions};
use weavon_tagsoup::{BorrowedTokenKind, escape_into, render_close, render_open};

use super::{
    ZipBudget, decode_text, ensure_page_anchor, escape_html_attr, init_media_dedup,
    is_external_or_special_url, is_html_void as is_void_tag, is_zip_bytes, make_callout_block,
    merge_page_into, meta_inlines, percent_decode_str, read_html_fragment, resolve_virtual_path,
    slugify, store_dedup_media, unique_slug, unpack_zip_entries, warn_escaping_archive_image,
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

fn read_notion_zip(bytes: &[u8], options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
    let mut budget = ZipBudget::from_limits(&context.limits);
    let mut entries = Vec::new();
    unpack_zip_entries(bytes, "", 0, &context.limits, &mut budget, &mut entries)?;

    struct DocEntry {
        path: String,
        is_html: bool,
        title: String,
        slug: String,
        bytes: Vec<u8>,
    }

    let mut docs: Vec<DocEntry> = Vec::new();
    let mut media_entries: Vec<(String, Vec<u8>)> = Vec::new();

    for (path, data) in entries {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".md") || lower.ends_with(".markdown") {
            let title = page_title_from_path(&path);
            let slug = slugify(&title);
            docs.push(DocEntry {
                path,
                is_html: false,
                title,
                slug,
                bytes: data,
            });
        } else if lower.ends_with(".html") || lower.ends_with(".htm") {
            let title = page_title_from_path(&path);
            let slug = slugify(&title);
            docs.push(DocEntry {
                path,
                is_html: true,
                title,
                slug,
                bytes: data,
            });
        } else if lower.ends_with(".csv") {
            // Notion database CSV exports accompany page folders; ignore unless needed.
        } else {
            media_entries.push((path, data));
        }
    }

    // Sort documents deterministically: shallower paths first, then lexicographical.
    docs.sort_cold_by(|a, b| {
        let da = a.path.bytes().filter(|&c| c == b'/').count();
        let db = b.path.bytes().filter(|&c| c == b'/').count();
        da.cmp(&db).then_with(|| a.path.cmp(&b.path))
    });

    // Deduplicate page slugs and index paths -> #slug.
    let mut used_slugs: HashSet<String> = HashSet::new();
    let mut page_lookup: HashMap<String, String> = HashMap::new();
    for doc in &mut docs {
        let candidate = unique_slug(&doc.slug, &mut used_slugs);
        doc.slug = candidate.clone();
        let anchor = format!("#{candidate}");
        page_lookup.insert(doc.path.clone(), anchor.clone());
        page_lookup.insert(doc.path.to_ascii_lowercase(), anchor.clone());
        page_lookup.insert(clean_notion_path(&doc.path), anchor.clone());
        if let Some(base_name) = doc.path.rsplit('/').next() {
            page_lookup
                .entry(base_name.to_owned())
                .or_insert_with(|| anchor.clone());
            page_lookup
                .entry(clean_notion_path(base_name))
                .or_insert(anchor);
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

    let mut combined = Pandoc::default();
    for (idx, entry) in docs.iter().enumerate() {
        let text = decode_text(&entry.bytes);
        let mut part = if entry.is_html {
            parse_notion_html(&text, options, context)?
        } else {
            parse_notion_markdown(&text, options, context)?
        };
        let base_dir = match entry.path.rsplit_once('/') {
            Some((dir, _)) => dir,
            None => "",
        };
        rewrite_notion_links(
            &mut part,
            base_dir,
            &page_lookup,
            &media_lookup,
            true,
            context,
        );
        ensure_page_anchor(&mut part, &entry.title, &entry.slug);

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
    rewrite_notion_links(&mut doc, "", &empty_pages, &empty_media, false, context);
    Ok(doc)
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

fn rewrite_notion_links(
    doc: &mut Pandoc,
    base_dir: &str,
    page_lookup: &HashMap<String, String>,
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

fn rewrite_target(
    raw_url: &str,
    base_dir: &str,
    page_lookup: &HashMap<String, String>,
    media_lookup: &HashMap<String, String>,
    is_image: bool,
    in_zip: bool,
    context: &mut Context,
) -> String {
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
        let lookup = |map: &HashMap<String, String>, candidate: &str| -> Option<String> {
            map.get(candidate)
                .or_else(|| map.get(&candidate.to_ascii_lowercase()))
                .or_else(|| map.get(&clean_notion_path(candidate)))
                .cloned()
        };
        // Check bundled media first.
        if let Some(found) = lookup(media_lookup, res).or_else(|| lookup(media_lookup, &decoded)) {
            return found;
        }

        // Check bundled pages (for links), preserving `#fragment` when present.
        if !is_image
            && let Some(anchor) = lookup(page_lookup, res).or_else(|| lookup(page_lookup, &decoded))
        {
            return match frag {
                Some(f) if !f.is_empty() => {
                    format!("#{}", slugify(&percent_decode_str(f)))
                }
                _ => anchor,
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
    const PREFIXES: &[(&str, CalloutKind)] = &[
        ("💡", CalloutKind::Tip),
        ("⚠️", CalloutKind::Warning),
        ("⚠", CalloutKind::Warning),
        ("🚨", CalloutKind::Warning),
        ("ℹ️", CalloutKind::Info),
        ("ℹ", CalloutKind::Info),
        ("❗", CalloutKind::Important),
        ("‼️", CalloutKind::Important),
        ("🔥", CalloutKind::Danger),
        ("❌", CalloutKind::Danger),
        ("🛑", CalloutKind::Danger),
        ("✅", CalloutKind::Success),
        ("☑️", CalloutKind::Success),
        ("❓", CalloutKind::Question),
        ("📝", CalloutKind::Note),
        ("📌", CalloutKind::Note),
        ("💬", CalloutKind::Note),
    ];
    for (emoji, kind) in PREFIXES {
        if let Some(after) = text.strip_prefix(emoji) {
            return Some((kind.clone(), after));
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
