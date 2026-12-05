use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

use weavon_archive::opc::{parse_relationships, rels_part_for, resolve_target};
use weavon_archive::xml::{XmlDoc, XmlElement, XmlNode, decode_utf8, escape_xml_attr};
use weavon_archive::zip::ArchiveWriter;
use weavon_core::{Context, Error, OfficeShadow, Result, SourcePackage};

use super::{
    DOC, NUMBERING, Reference, Renderer, STYLES, TYPE_OVERRIDES, TYPES, W, content_type, is_kind,
    parse_part, relationships, size_error, to_usize, wrapped, zip_error,
};
use crate::ns::DocxNs;
use crate::writer::LinkPart;
use crate::xml::CompactDoc;

pub(super) struct Binding {
    main: String,
    types: Option<XmlDoc>,
    document: XmlDoc,
    pub(super) part_names: HashSet<String>,
    pub(super) first_id: u64,
    pub(super) colliding_ids: Vec<(IdKind, u64)>,
    pub(super) bookmarks: HashSet<String>,
    pub(super) comments: HashMap<u64, String>,
    pub(super) next_link_ids: [u64; 2],
}

pub(super) fn load(package: &SourcePackage, context: &Context) -> Result<Reference> {
    let part = |path: &str| -> Result<Option<XmlDoc>> {
        package
            .get(path)
            .map(|bytes| parse_part(bytes, path, context))
            .transpose()
    };
    let main = part("_rels/.rels")?
        .and_then(|root| {
            parse_relationships(&root)
                .into_iter()
                .find(|rel| is_kind(rel, "officeDocument") && !rel.external)
        })
        .and_then(|rel| resolve_target("", &rel.target))
        .unwrap_or_else(|| DOC.into());
    let rels = part(&rels_part_for(&main))?.map_or_else(Vec::new, |doc| parse_relationships(&doc));
    let path = |kind, fallback: &str| {
        rels.iter()
            .find(|rel| is_kind(rel, kind) && !rel.external)
            .and_then(|rel| resolve_target(&main, &rel.target))
            .unwrap_or_else(|| fallback.to_owned())
    };
    let document =
        part(&main)?.ok_or_else(|| Error::Parse("The DOCX document part is missing.".into()))?;
    let styles = part(&path("styles", STYLES))?;
    let numbering = part(&path("numbering", NUMBERING))?;
    let comments = part(&path("comments", "word/comments.xml"))?
        .map(|doc| {
            doc.root
                .children_ns(W, "comment")
                .filter_map(|comment| {
                    let id = comment.attr(W, "id")?.parse().ok()?;
                    Some((id, comment.all_text().into_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let next_link_id = |kind, fallback| -> Result<u64> {
        let rels_path = rels_part_for(&path(kind, fallback));
        Ok(part(&rels_path)?
            .map(|doc| {
                parse_relationships(&doc)
                    .iter()
                    .filter_map(|rel| rel.id.strip_prefix("rId")?.parse::<u64>().ok())
                    .max()
                    .map_or(1, |id| id.saturating_add(1))
            })
            .unwrap_or(1))
    };
    let next_link_ids = [
        next_link_id("footnotes", "word/footnotes.xml")?,
        next_link_id("comments", "word/comments.xml")?,
    ];
    let mut bookmarks = HashSet::new();
    let mut elements = vec![&document.root];
    let word = document.root.name.ns.as_deref().unwrap_or(W);
    while let Some(element) = elements.pop() {
        if element.name.local == "bookmarkStart"
            && element.name.ns.as_deref() == Some(word)
            && let Some(name) = element.attr(word, "name")
        {
            bookmarks.insert(name.to_owned());
        }
        elements.extend(element.elements());
    }
    let limits = weavon_archive::xml::XmlLimits::from_limits(&context.limits);
    let compact = package
        .get(&main)
        .and_then(|bytes| CompactDoc::parse_bytes(bytes.to_vec(), &limits).ok());
    let section = compact.as_ref().and_then(|doc| {
        let ns = DocxNs::from_arena(doc.arena());
        let body = ns.w_child(doc.root(), "body")?;
        body.elements()
            .filter(|&child| ns.is_w(child, "sectPr"))
            .last()?
            .raw_xml()
    });
    let mut kinds = BTreeMap::new();
    let mut colliding_ids = Vec::new();
    if let Some(xml) = package
        .get(&main)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    {
        for (kind, id, _) in word_ids(xml) {
            if let Some(kind) = kind {
                kinds.entry(id).or_insert_with(HashSet::new).insert(kind);
            }
        }
    }
    for (id, kinds) in kinds {
        let keep = [IdKind::Comment, IdKind::Bookmark, IdKind::Revision]
            .into_iter()
            .filter(|kind| kinds.contains(kind));
        colliding_ids.extend(keep.skip(1).map(|kind| (kind, id)));
    }
    let first_id = package
        .entries
        .iter()
        .filter(|(path, _)| path.ends_with(".xml"))
        .filter_map(|(_, bytes)| std::str::from_utf8(bytes).ok())
        .flat_map(word_ids)
        .map(|(_, id, _)| id)
        .max()
        .unwrap_or_default()
        + 1;
    let mut reference = Reference {
        section: String::new(),
        width: 7920,
        page_points: None,
        styles,
        numbering,
        relations: rels,
        settings: None,
        parts: BTreeMap::new(),
        order: Vec::new(),
        types: BTreeMap::new(),
        used: 0,
        source: None,
    };
    // The renderer uses the page width for figures and generated table columns.
    reference.read_section(&document, context)?;
    if let Some(section) = section {
        reference.section = section.to_owned();
    }
    reference.source = Some(Binding {
        main,
        types: part(TYPES)?,
        document,
        part_names: package.entries.keys().cloned().collect(),
        first_id,
        colliding_ids,
        bookmarks,
        comments,
        next_link_ids,
    });
    Ok(reference)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::writer) enum IdKind {
    Comment,
    Bookmark,
    Revision,
}

pub(in crate::writer) fn word_ids(
    xml: &str,
) -> impl Iterator<Item = (Option<IdKind>, u64, Range<usize>)> {
    let mut remaining = xml;
    std::iter::from_fn(move || {
        while let Some(start) = remaining.find('<') {
            let tag = &remaining[start + 1..];
            if let Some((_, close)) = [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>")]
                .into_iter()
                .find(|(prefix, _)| tag.starts_with(prefix))
            {
                let end = tag.find(close)?;
                remaining = &tag[end + close.len()..];
                continue;
            }
            let end = opening_end(tag)?;
            let offset = xml.len() - tag.len();
            let attributes = &tag[..end];
            remaining = &tag[end + 1..];
            let Some(name_end) = attributes.find(char::is_whitespace) else {
                continue;
            };
            let name = &attributes[..name_end];
            let kind = match name {
                "w:comment"
                | "w:commentRangeStart"
                | "w:commentRangeEnd"
                | "w:commentReference" => Some(IdKind::Comment),
                "w:bookmarkStart" | "w:bookmarkEnd" => Some(IdKind::Bookmark),
                "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" => Some(IdKind::Revision),
                _ => None,
            };
            let mut attrs = &attributes[name_end..];
            while !attrs.trim().is_empty() {
                attrs = attrs.trim_start();
                let Some((key, value)) = attrs.split_once('=') else {
                    break;
                };
                let value = value.trim_start();
                let Some(quote @ ('"' | '\'')) = value.chars().next() else {
                    break;
                };
                let value = &value[1..];
                let Some(value_end) = value.find(quote) else {
                    break;
                };
                attrs = &value[value_end + 1..];
                if key.trim_end() == "w:id"
                    && let Ok(id) = value[..value_end].parse::<u32>()
                {
                    let start = offset + attributes.len() - value.len();
                    return Some((kind, u64::from(id), start..start + value_end));
                }
            }
        }
        None
    })
}

fn opening_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in tag.char_indices() {
        if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() {
            match ch {
                '\'' | '"' => quote = Some(ch),
                '>' => return Some(index),
                _ => {}
            }
        }
    }
    None
}

fn qualified_name(element: &XmlElement) -> String {
    element.name.prefix.as_ref().map_or_else(
        || element.name.local.to_string(),
        |prefix| format!("{prefix}:{}", element.name.local),
    )
}

fn append_children(original: &[u8], root: &XmlElement, children: &str) -> Result<Vec<u8>> {
    if children.is_empty() {
        return Ok(original.to_vec());
    }
    let xml = decode_utf8(original).map_err(|error| Error::Parse(error.format_pandoc()))?;
    let name = qualified_name(root);
    if let Some(end) = xml.rfind(&format!("</{name}")) {
        return Ok(format!("{}{children}{}", &xml[..end], &xml[end..]).into_bytes());
    }
    let start = xml.find(&format!("<{name}")).ok_or_else(size_error)?;
    let end = start + opening_end(&xml[start..]).ok_or_else(size_error)?;
    let empty = xml[..end].strip_suffix('/').ok_or_else(size_error)?;
    Ok(format!("{empty}>{children}</{name}>{}", &xml[end + 1..]).into_bytes())
}

fn merge_namespaces(target: &mut String, tag: &str, source: &XmlElement) {
    let Some(start) = target.find(tag) else {
        return;
    };
    let Some(end) = opening_end(&target[start..]).map(|end| start + end) else {
        return;
    };
    let mut extra = String::new();
    for (prefix, uri) in &source.ns_decls {
        let name = prefix
            .as_ref()
            .map_or_else(|| "xmlns".into(), |prefix| format!("xmlns:{prefix}"));
        if !target[start..end].contains(&format!("{name}=")) {
            let _ = write!(extra, " {name}=\"");
            escape_xml_attr(uri, &mut extra);
            extra.push('"');
        }
    }
    for (name, value) in &source.attrs {
        let name = name.prefix.as_ref().map_or_else(
            || name.local.to_string(),
            |prefix| format!("{prefix}:{}", name.local),
        );
        if !target[start..end].contains(&format!("{name}=")) {
            let _ = write!(extra, " {name}=\"");
            escape_xml_attr(value, &mut extra);
            extra.push('"');
        }
    }
    target.insert_str(end, &extra);
}

pub(super) fn finish(
    mut renderer: Renderer<'_>,
    mut reference: Reference,
    binding: Binding,
    mut document: String,
    stamp: i64,
) -> Result<Vec<u8>> {
    let package = renderer
        .replay
        .as_ref()
        .map(|replay| Arc::clone(&replay.shadow.package))
        .ok_or_else(size_error)?;
    merge_namespaces(&mut document, "<w:document", &binding.document.root);
    if let Some(body) = binding.document.root.child(W, "body") {
        merge_namespaces(&mut document, "<w:body", body);
    }
    let mut updates = BTreeMap::from([(binding.main.clone(), document.into_bytes())]);
    let mut types = renderer.budget.xml();
    let new_styles = reference
        .styles
        .is_none()
        .then(|| reserve_part(&mut renderer, &binding.main, &mut types, "styles", STYLES))
        .transpose()?;
    let new_numbering = renderer
        .numbering
        .has_lists()
        .then(|| {
            reserve_part(
                &mut renderer,
                &binding.main,
                &mut types,
                "numbering",
                NUMBERING,
            )
        })
        .transpose()?;
    let comments_path = (!renderer.comments.is_empty())
        .then(|| {
            reserve_part(
                &mut renderer,
                &binding.main,
                &mut types,
                "comments",
                "word/comments.xml",
            )
        })
        .transpose()?;
    let footnotes_path = (!renderer.notes.is_empty())
        .then(|| {
            reserve_part(
                &mut renderer,
                &binding.main,
                &mut types,
                "footnotes",
                "word/footnotes.xml",
            )
        })
        .transpose()?;

    // Keep these parts byte for byte unless rendering added content to them.
    let styles = reference.part_path(&binding.main, STYLES, "styles");
    if reference.styles.is_some() {
        let additions = renderer.styles.additions(&renderer.budget)?;
        if let (Some(original), Some(root)) = (package.get(&styles), reference.styles.take())
            && !additions.is_empty()
        {
            updates.insert(styles, append_children(original, &root.root, &additions)?);
        }
    } else if let Some(path) = new_styles {
        updates.insert(
            path,
            renderer.styles.finish(None, &renderer.budget)?.into_bytes(),
        );
    }
    if let Some(path) = new_numbering {
        updates.insert(
            path,
            renderer
                .numbering
                .finish(reference.numbering.take(), &renderer.budget)?
                .into_bytes(),
        );
    }

    for (kind, part, path, prefix, content) in [
        (
            "comments",
            LinkPart::Comments,
            comments_path,
            "",
            renderer.comments,
        ),
        (
            "footnotes",
            LinkPart::Footnotes,
            footnotes_path,
            crate::writer::notes::SEPARATORS,
            renderer.notes,
        ),
    ] {
        let Some(path) = path else { continue };
        let bytes = if let Some(original) = package.get(&path) {
            let mut root = parse_part(original, &path, renderer.context)?;
            let mut updated = String::new();
            let original =
                if matches!(part, LinkPart::Comments) && !renderer.updated_comment_ids.is_empty() {
                    root.root.children.retain(|node| {
                        !matches!(node, XmlNode::Element(comment)
                        if comment.name.ns.as_deref() == Some(W) && comment.name.local == "comment"
                            && comment.attr(W, "id").and_then(|id| id.parse().ok())
                                .is_some_and(|id| renderer.updated_comment_ids.contains(&id)))
                    });
                    root.root.write_to(&mut updated);
                    updated.as_bytes()
                } else {
                    original
                };
            append_children(original, &root.root, &content.into_string()?)?
        } else {
            wrapped(&renderer.budget, kind, prefix, content)?.into_bytes()
        };
        if let Some(parts) = &renderer.part_links
            && let Some(links) = parts.get(part as usize)
            && !links.relations.is_empty()
        {
            let rels_path = rels_part_for(&path);
            let xml = relationships(&renderer.budget, links.relations.iter(), |_| true)?;
            let bytes = if let Some(original) = package.get(&rels_path) {
                let root = parse_part(original, &rels_path, renderer.context)?;
                append_children(
                    original,
                    &root.root,
                    relationship_children(&xml).unwrap_or_default(),
                )?
            } else {
                xml.into_bytes()
            };
            updates.insert(rels_path, bytes);
        }
        updates.insert(path, bytes);
    }
    for image in renderer.media.into_values() {
        let path = format!("word/{}", image.target);
        if !package.entries.contains_key(&path) {
            content_type(&mut types, &path, &image.mime);
        }
        updates.insert(path, image.bytes);
    }

    let rels_path = rels_part_for(&binding.main);
    let additions = &mut renderer.relations[reference.relations.len()..];
    if binding.main != DOC {
        for rel in additions
            .iter_mut()
            .filter(|rel| is_kind(rel, "image") && !rel.external)
        {
            rel.target = format!("/word/{}", rel.target).into();
        }
    }
    if !additions.is_empty() {
        let xml = relationships(&renderer.budget, additions.iter(), |_| true)?;
        let bytes = if let (Some(original), Some(children)) =
            (package.get(&rels_path), relationship_children(&xml))
        {
            let root = parse_part(original, &rels_path, renderer.context)?;
            append_children(original, &root.root, children)?
        } else {
            xml.into_bytes()
        };
        updates.insert(rels_path, bytes);
    }

    let types = types.into_string()?;
    if !types.is_empty() {
        let (original, root) = match (package.get(TYPES), binding.types) {
            (Some(original), Some(types)) => (original, types),
            _ => {
                return Err(Error::Parse(
                    "The DOCX content types part is missing.".into(),
                ));
            }
        };
        updates.insert(TYPES.into(), append_children(original, &root.root, &types)?);
    }
    write_package(&package, &updates, renderer.context, stamp)
}

fn reserve_part(
    renderer: &mut Renderer<'_>,
    main: &str,
    types: &mut crate::writer::xml::Xml,
    kind: &str,
    fallback: &str,
) -> Result<String> {
    if let Some(path) = renderer
        .relations
        .iter()
        .find(|rel| is_kind(rel, kind) && !rel.external)
        .and_then(|rel| resolve_target(main, &rel.target))
    {
        return Ok(path);
    }
    let id = renderer.id();
    renderer.relation(id, kind, &format!("/{fallback}"), false)?;
    if let Some((_, mime)) = TYPE_OVERRIDES.iter().find(|(part, _)| *part == fallback) {
        content_type(types, fallback, mime);
    }
    Ok(fallback.to_owned())
}

fn relationship_children(xml: &str) -> Option<&str> {
    let body = xml.split_once("<Relationships")?.1.split_once('>')?.1;
    body.strip_suffix("</Relationships>")
}

pub(in crate::writer) fn write_source(
    shadow: &OfficeShadow,
    context: &Context,
    stamp: i64,
) -> Result<Vec<u8>> {
    if let Some(bytes) = &shadow.archive {
        context.check_deadline()?;
        if shadow.package.entries.len() > context.limits.max_archive_entries {
            return Err(Error::Parse("DOCX archive entry limit exceeded.".into()));
        }
        let limit = to_usize(context.limits.max_archive_size);
        if bytes.len() > limit
            || shadow.package.entries.values().map(Vec::len).sum::<usize>() > limit
        {
            return Err(size_error());
        }
        return Ok(bytes.to_vec());
    }
    write_package(&shadow.package, &BTreeMap::new(), context, stamp)
}

fn write_package(
    package: &SourcePackage,
    changed: &BTreeMap<String, Vec<u8>>,
    context: &Context,
    stamp: i64,
) -> Result<Vec<u8>> {
    let limit = context.limits.max_archive_size;
    let mut writer = ArchiveWriter::with_input_limit(limit);
    for (index, (name, bytes)) in changed
        .iter()
        .chain(
            package
                .entries
                .iter()
                .filter(|(name, _)| !changed.contains_key(*name)),
        )
        .enumerate()
    {
        if index >= context.limits.max_archive_entries {
            return Err(Error::Parse("DOCX archive entry limit exceeded.".into()));
        }
        context.check_deadline()?;
        writer
            .write_deflated_with_time(name, bytes, Some(stamp))
            .map_err(zip_error)?;
    }
    let bytes = writer.finish().map_err(zip_error)?;
    if bytes.len() > to_usize(limit) {
        return Err(size_error());
    }
    Ok(bytes)
}
