use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::HashMap;

use weavon_archive::media::image_size_and_mime;
use weavon_archive::opc::{Relationship, media_name, rels_part_for, resolve_target};
use weavon_archive::xml::XmlLimits;
use weavon_archive::zip::ArchiveError;
use weavon_ast::{Attr, Block, Inline, Target, Text};
use weavon_core::{Error, MediaItem, Result, TrackChanges};

use super::blocks::is_caption_style;
use super::document::trim_all_block_edges;
use super::formatting::tokenize_plain_inlines;
use super::runs::RunAtom;
use super::{BodyItem, Converter, PartSource, map_read_error, parse_xml_optional};
use crate::ns::DocxNs;
use crate::xml::{CompactDoc, ElemId, ElemRef};

pub(super) type RelsMap = HashMap<Text, Relationship>;

#[derive(Clone, Copy)]
pub(super) enum PartRels<'a> {
    Loaded(&'a RelsMap),
    Notes(&'a OnceCell<RelsMap>),
}

impl<'a> PartRels<'a> {
    pub(super) fn get(
        self,
        rid: &str,
        part_path: &str,
        archive: &mut PartSource<'_>,
        context: &weavon_core::Context,
    ) -> Option<&'a Relationship> {
        let rels = match self {
            Self::Loaded(rels) => rels,
            Self::Notes(rels) => rels.get_or_init(|| {
                load_part_rels(archive, part_path, &XmlLimits::from_limits(&context.limits))
            }),
        };
        rels.get(rid)
    }
}

fn parse_relationship_el(el: ElemRef<'_>) -> Option<Relationship> {
    if el.local() != "Relationship" {
        return None;
    }
    let mut id = None;
    let mut kind = None;
    let mut target = None;
    let mut external = false;
    for (name, val) in el.attrs_local() {
        match name {
            "Id" if id.is_none() => id = Some(val),
            "Type" if kind.is_none() => kind = Some(val),
            "Target" if target.is_none() => target = Some(val),
            "TargetMode" => external = val.eq_ignore_ascii_case("External"),
            _ => {}
        }
    }
    Some(Relationship {
        id: Text::from(id?),
        kind: Text::from(kind?),
        target: Text::from(target?),
        external,
    })
}

pub(super) fn parse_relationships(doc: &CompactDoc) -> Vec<Relationship> {
    let mut out = Vec::new();
    for el in doc.root().elements() {
        if let Some(rel) = parse_relationship_el(el) {
            out.push(rel);
        }
    }
    out
}

pub(super) fn load_part_rels(
    archive: &mut PartSource<'_>,
    part: &str,
    limits: &XmlLimits,
) -> RelsMap {
    let rels_path = rels_part_for(part);
    let Ok(Some(bytes)) = archive.read(&rels_path) else {
        return HashMap::new();
    };
    let Some(doc) = parse_xml_optional(bytes, limits) else {
        return HashMap::new();
    };
    let root = doc.root();
    let count = root.elements().count();
    let mut map = HashMap::with_capacity(count);
    for el in root.elements() {
        if let Some(rel) = parse_relationship_el(el) {
            map.insert(rel.id.clone(), rel);
        }
    }
    map
}

fn find_rel_target(part: &str, rels: &RelsMap, suffix: &str) -> Option<String> {
    rels.values()
        .find(|r| !r.external && r.kind.ends_with(suffix))
        .and_then(|r| resolve_target(part, &r.target))
}

pub(super) fn load_optional_part(
    archive: &mut PartSource<'_>,
    parent_part: &str,
    rels: &RelsMap,
    kind_suffix: &str,
    limits: &XmlLimits,
) -> Option<CompactDoc> {
    let path = find_rel_target(parent_part, rels, kind_suffix)?;
    let bytes = archive.read(&path).ok()??;
    parse_xml_optional(bytes, limits)
}

#[derive(Default)]
pub(super) struct NotesPart {
    part_path: String,
    rels: OnceCell<RelsMap>,
    ns: DocxNs,
    doc: Option<CompactDoc>,
    notes: HashMap<Text, ElemId>,
}

impl NotesPart {
    pub(super) fn has_tables(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| doc.has_local("tbl"))
    }
}

pub(super) fn load_notes_part(
    archive: &mut PartSource<'_>,
    parent_part: &str,
    parent_rels: &RelsMap,
    kind_suffix: &str,
    elem_local: &str,
    limits: &XmlLimits,
) -> NotesPart {
    let Some(part_path) = find_rel_target(parent_part, parent_rels, kind_suffix) else {
        return NotesPart::default();
    };
    let Ok(Some(bytes)) = archive.read(&part_path) else {
        return NotesPart::default();
    };
    let Some(doc) = parse_xml_optional(bytes, limits) else {
        return NotesPart::default();
    };
    let ns = DocxNs::from_doc(&doc);
    let mut notes = HashMap::new();
    for el in ns.w_children(doc.root(), elem_local) {
        if let Some(ty) = ns.w_attr(el, "type")
            && matches!(
                ty,
                "separator" | "continuationSeparator" | "continuationNotice"
            )
        {
            continue;
        }
        if let Some(id) = ns.w_attr(el, "id") {
            notes.insert(Text::from(id), el.id());
        }
    }
    if notes.is_empty() {
        return NotesPart::default();
    }
    NotesPart {
        part_path,
        rels: OnceCell::new(),
        ns,
        doc: Some(doc),
        notes,
    }
}

pub(super) struct CommentDef {
    pub(super) author: Text,
    pub(super) date: Text,
    element: ElemId,
}

#[derive(Default)]
pub(super) struct CommentsPart {
    part_path: String,
    rels: RelsMap,
    ns: DocxNs,
    doc: Option<CompactDoc>,
    pub(super) comments: HashMap<Text, CommentDef>,
}

impl CommentsPart {
    pub(super) fn has_tables(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| doc.has_local("tbl"))
    }
}

pub(super) fn load_comments_part(
    archive: &mut PartSource<'_>,
    parent_part: &str,
    parent_rels: &RelsMap,
    limits: &XmlLimits,
) -> CommentsPart {
    let Some(part_path) = find_rel_target(parent_part, parent_rels, "/comments") else {
        return CommentsPart::default();
    };
    let Ok(Some(bytes)) = archive.read(&part_path) else {
        return CommentsPart::default();
    };
    let Some(doc) = parse_xml_optional(bytes, limits) else {
        return CommentsPart::default();
    };
    let ns = DocxNs::from_doc(&doc);
    let mut comments = HashMap::new();
    for el in ns.w_children(doc.root(), "comment") {
        let Some(id) = ns.w_attr(el, "id") else {
            continue;
        };
        let author = Text::new(ns.w_attr(el, "author").unwrap_or(""));
        let date = Text::new(ns.w_attr(el, "date").unwrap_or(""));
        comments.insert(
            Text::from(id),
            CommentDef {
                author,
                date,
                element: el.id(),
            },
        );
    }
    if comments.is_empty() {
        return CommentsPart::default();
    }
    let rels = load_part_rels(archive, &part_path, limits);
    CommentsPart {
        part_path,
        rels,
        ns,
        doc: Some(doc),
        comments,
    }
}

#[derive(Clone, Copy)]
pub(super) enum NoteKind {
    Footnote,
    Endnote,
}

impl<'a, 'b> Converter<'a, 'b> {
    #[inline(always)]
    pub(super) fn in_expanded_note_or_comment(&self) -> bool {
        !self.active_notes[0].is_empty()
            || !self.active_notes[1].is_empty()
            || !self.active_comments.is_empty()
    }

    pub(super) fn charge_expanded_node(&mut self) -> Result<()> {
        self.expanded_nodes_used = self.expanded_nodes_used.saturating_add(1);
        if self.expanded_nodes_used > self.max_expanded_nodes {
            return Err(Error::Parse(
                format!(
                    "DOCX note/comment expansion exceeded limit of {} nodes",
                    self.max_expanded_nodes
                )
                .into(),
            ));
        }
        Ok(())
    }

    #[inline(always)]
    pub(super) fn run_text<'d>(&mut self, element: ElemRef<'d>) -> Result<Cow<'d, str>> {
        if self.in_expanded_note_or_comment() {
            self.charge_expanded_text(element)?;
        }
        Ok(element.text_cow())
    }

    #[cold]
    #[inline(never)]
    fn charge_expanded_text(&mut self, element: ElemRef<'_>) -> Result<()> {
        for text in element.text_chunks() {
            self.expanded_text_bytes_used = self
                .expanded_text_bytes_used
                .saturating_add(text.len() as u64);
            if self.expanded_text_bytes_used > self.max_expanded_text_bytes {
                return Err(Error::Parse(
                    format!(
                        "DOCX note/comment expansion exceeded limit of {} text bytes",
                        self.max_expanded_text_bytes
                    )
                    .into(),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn expand_note(&mut self, kind: NoteKind, id: &str) -> Result<Inline> {
        self.charge_expanded_node()?;
        let part = match kind {
            NoteKind::Footnote => self.footnotes,
            NoteKind::Endnote => self.endnotes,
        };
        let active = &mut self.active_notes[kind as usize];
        if active.contains(id) {
            return Ok(Inline::Note(Vec::new()));
        }
        let Some(&note_id) = part.notes.get(id) else {
            return Ok(Inline::Note(Vec::new()));
        };
        let Some(doc) = part.doc.as_ref() else {
            return Ok(Inline::Note(Vec::new()));
        };

        active.insert(Text::from(id));
        let parsed = self.parse_body_children(
            doc.elem(note_id),
            &part.ns,
            &part.part_path,
            PartRels::Notes(&part.rels),
        );
        self.active_notes[kind as usize].remove(id);
        let mut blocks = self.build_blocks(parsed?, false, false)?;
        trim_all_block_edges(&mut blocks, self.keep_heading_edges());
        if !blocks.is_empty() {
            self.has_notes = true;
        }
        Ok(Inline::Note(blocks))
    }

    /// Returns the `comment-start` span of a `w:commentRangeStart`, with the
    /// comment text. Only `--track-changes=all` keeps comments, and only a
    /// comment that `word/comments.xml` has gives a span.
    pub(super) fn comment_start(&mut self, el: ElemRef<'_>, ns: &DocxNs) -> Result<Option<Inline>> {
        let Some(id) = ns.w_attr(el, "id") else {
            return Ok(None);
        };
        let Some(comment) = self.comments.comments.get(id) else {
            return Ok(None);
        };
        if self.options.track_changes != TrackChanges::AllChanges {
            return Ok(None);
        }
        let author = comment.author.clone();
        let date = comment.date.clone();
        let content = self.expand_comment(id)?;
        let mut pairs = vec![("comment-id".into(), Text::from(id))];
        if !author.is_empty() {
            pairs.push(("author".into(), author));
        }
        if !date.is_empty() {
            pairs.push(("date".into(), date));
        }
        Ok(Some(Inline::span(
            Attr::new("", vec!["comment-start".into()], pairs),
            content,
        )))
    }

    /// Returns the empty `comment-end` span of a `w:commentRangeEnd`, with
    /// the rules of [`Converter::comment_start`].
    pub(super) fn comment_end(&self, el: ElemRef<'_>, ns: &DocxNs) -> Option<Inline> {
        let id = ns.w_attr(el, "id")?;
        (self.options.track_changes == TrackChanges::AllChanges
            && self.comments.comments.contains_key(id))
        .then(|| {
            Inline::span(
                Attr::new(
                    "",
                    vec!["comment-end".into()],
                    vec![("comment-id".into(), Text::from(id))],
                ),
                Vec::new(),
            )
        })
    }

    pub(super) fn expand_comment(&mut self, id: &str) -> Result<Vec<Inline>> {
        self.charge_expanded_node()?;
        if self.active_comments.contains(id) {
            return Ok(Vec::new());
        }
        let comments = self.comments;
        let Some(comment) = comments.comments.get(id) else {
            return Ok(Vec::new());
        };
        let Some(doc) = comments.doc.as_ref() else {
            return Ok(Vec::new());
        };

        self.active_comments.insert(Text::from(id));
        let res = self.parse_body_children(
            doc.elem(comment.element),
            &comments.ns,
            &comments.part_path,
            PartRels::Loaded(&comments.rels),
        );
        self.active_comments.remove(id);
        let items = res?;

        let mut blocks = self.build_blocks(items, false, true)?;
        trim_all_block_edges(&mut blocks, self.keep_heading_edges());
        let mut out = Vec::new();
        for (idx, block) in blocks.into_iter().enumerate() {
            if idx > 0 && !out.is_empty() {
                out.push(Inline::LineBreak);
            }
            match block {
                Block::Para(inlines) | Block::Plain(inlines) => out.extend(inlines),
                _ => {}
            }
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn parse_drawing(
        &mut self,
        drawing: ElemRef<'_>,
        ns: &DocxNs,
        part_path: &str,
        rels: PartRels<'_>,
        atoms: &mut Vec<RunAtom>,
        extra_blocks: &mut Vec<Block>,
        caption_blocks: &mut Vec<Block>,
    ) -> Result<()> {
        for container in drawing.elements() {
            if !ns.is_wp(container, "inline") && !ns.is_wp(container, "anchor") {
                continue;
            }
            let (width, height) = container
                .elements()
                .find(|&c| ns.is_wp(c, "extent"))
                .map(|ext| {
                    let cx = ext
                        .attr_local("cx")
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|&v| v > 0.0)
                        .map(emu_to_inches);
                    let cy = ext
                        .attr_local("cy")
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|&v| v > 0.0)
                        .map(emu_to_inches);
                    (cx, cy)
                })
                .unwrap_or((None, None));

            let doc_pr = container.elements().find(|&c| ns.is_wp(c, "docPr"));
            let descr = doc_pr.and_then(|d| d.attr_local("descr")).unwrap_or("");
            let title = doc_pr.and_then(|d| d.attr_local("title")).unwrap_or("");
            let link_rid = doc_pr
                .and_then(|d| d.elements().find(|&c| ns.is_a(c, "hlinkClick")))
                .and_then(|h| ns.r_attr(h, "id"));

            let blip_rid = find_blip_rid(container, ns);
            if let Some(rid) = blip_rid
                && let Some(img) =
                    self.load_image(rid, part_path, rels, width, height, descr, title)?
            {
                let wrapped = if let Some(lrid) = link_rid
                    && let Some(rel) = rels.get(lrid, part_path, self.archive, self.context)
                {
                    Inline::link(
                        Attr::default(),
                        vec![img],
                        Target::new(rel.target.clone(), ""),
                    )
                } else {
                    img
                };
                atoms.push(RunAtom::Inline(Box::new(wrapped)));
                continue;
            }

            if let Some(txbx) = find_txbx_content(container, ns) {
                let items = self.parse_body_children(txbx, ns, part_path, rels)?;
                let is_cap = items.iter().any(|it| {
                    matches!(it, BodyItem::Para(p) if is_caption_style(&p.style_names) || p.has_seq_any)
                });
                let blocks = self.build_blocks(items, false, true)?;
                if is_cap {
                    caption_blocks.extend(blocks);
                } else {
                    extra_blocks.extend(blocks);
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn parse_vml_pict(
        &mut self,
        pict: ElemRef<'_>,
        ns: &DocxNs,
        part_path: &str,
        rels: PartRels<'_>,
        atoms: &mut Vec<RunAtom>,
        extra_blocks: &mut Vec<Block>,
        caption_blocks: &mut Vec<Block>,
    ) -> Result<()> {
        let mut stack = vec![pict];
        while let Some(el) = stack.pop() {
            if ns.is_v(el, "imagedata") {
                if let Some(rid) = ns.r_attr(el, "id") {
                    let title = el.attr_local("title").unwrap_or("");
                    if let Some(img) =
                        self.load_image(rid, part_path, rels, None, None, "", title)?
                    {
                        atoms.push(RunAtom::Inline(Box::new(img)));
                    }
                }
                continue;
            }
            if ns.is_w(el, "txbxContent") {
                let items = self.parse_body_children(el, ns, part_path, rels)?;
                let is_cap = items.iter().any(|it| {
                    matches!(it, BodyItem::Para(p) if is_caption_style(&p.style_names) || p.has_seq_any)
                });
                let blocks = self.build_blocks(items, false, true)?;
                if is_cap {
                    caption_blocks.extend(blocks);
                } else {
                    extra_blocks.extend(blocks);
                }
                continue;
            }
            let start = stack.len();
            stack.extend(el.elements());
            stack[start..].reverse();
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn load_image(
        &mut self,
        rid: &str,
        part_path: &str,
        rels: PartRels<'_>,
        width: Option<Text>,
        height: Option<Text>,
        descr: &str,
        title: &str,
    ) -> Result<Option<Inline>> {
        let Some(rel) = rels.get(rid, part_path, self.archive, self.context) else {
            return Ok(None);
        };
        let mut kvs = Vec::new();
        if let Some(w) = width {
            kvs.push(("width".into(), w));
        }
        if let Some(h) = height {
            kvs.push(("height".into(), h));
        }
        let alt = tokenize_plain_inlines(descr);

        if rel.external {
            return Ok(Some(Inline::image(
                Attr::new("", vec![], kvs),
                alt,
                Target::new(rel.target.clone(), title),
            )));
        }

        let Some(resolved) = resolve_target(part_path, &rel.target) else {
            return Ok(None);
        };
        if let Some(cached) = self.media_cache.get(&resolved) {
            return Ok(cached.as_ref().map(|key| {
                Inline::image(
                    Attr::new("", vec![], kvs),
                    alt,
                    Target::new(key.clone(), title),
                )
            }));
        }
        let bytes = match self.archive.read(&resolved) {
            Ok(Some(bytes)) => bytes,
            Ok(None) | Err(ArchiveError::Corrupt { .. }) => {
                self.media_cache.insert(resolved, None);
                return Ok(None);
            }
            Err(err) => {
                self.media_cache.insert(resolved, None);
                return Err(map_read_error(err));
            }
        };
        let (_, mime) = image_size_and_mime(&bytes, Some(&resolved));
        let key = media_name(&resolved, "word/", &bytes);
        let mime_type = Text::from(mime.unwrap_or("application/octet-stream"));
        self.context.media.insert(
            key.clone(),
            MediaItem {
                mime_type,
                contents: bytes,
            },
        );
        self.media_cache.insert(resolved, Some(key.clone()));
        Ok(Some(Inline::image(
            Attr::new("", vec![], kvs),
            alt,
            Target::new(key, title),
        )))
    }
}

/// Returns `true` for the paragraph that Pandoc writes for a horizontal rule:
/// no paragraph properties, and one run that holds one `w:pict` with one
/// `v:rect`.
pub(super) fn is_vml_rule(el: ElemRef<'_>, ns: &DocxNs) -> bool {
    only_element(el)
        .filter(|&run| ns.is_w(run, "r"))
        .and_then(only_element)
        .filter(|&pict| ns.is_w(pict, "pict"))
        .and_then(only_element)
        .is_some_and(|rect| ns.is_v(rect, "rect"))
}

fn only_element(el: ElemRef<'_>) -> Option<ElemRef<'_>> {
    let mut elements = el.elements();
    elements.next().filter(|_| elements.next().is_none())
}

pub(super) fn choose_alternate_content<'a>(el: ElemRef<'a>, ns: &DocxNs) -> Option<ElemRef<'a>> {
    el.elements()
        .find(|&c| ns.is_mc(c, "Choice"))
        .or_else(|| el.elements().find(|&c| ns.is_mc(c, "Fallback")))
}

fn find_blip_rid<'a>(el: ElemRef<'a>, ns: &DocxNs) -> Option<&'a str> {
    let mut stack = vec![el];
    while let Some(cur) = stack.pop() {
        if ns.is_a(cur, "blip")
            && let Some(rid) = ns.r_attr(cur, "embed").or_else(|| ns.r_attr(cur, "link"))
        {
            return Some(rid);
        }
        let start = stack.len();
        stack.extend(cur.elements().filter(|&c| !ns.is_wps(c, "txbx")));
        stack[start..].reverse();
    }
    None
}

fn find_txbx_content<'a>(el: ElemRef<'a>, ns: &DocxNs) -> Option<ElemRef<'a>> {
    let mut stack = vec![el];
    while let Some(cur) = stack.pop() {
        if ns.is_w(cur, "txbxContent") {
            return Some(cur);
        }
        if ns.is_pic(cur, "pic") {
            continue;
        }
        let start = stack.len();
        stack.extend(cur.elements());
        stack[start..].reverse();
    }
    None
}

fn emu_to_inches(emu: f64) -> Text {
    use std::fmt::Write;
    let inches = emu / 914_400.0;
    let mut out = Text::default();
    let _ = write!(out, "{inches}");
    if !out.contains('.') && !out.contains('e') && !out.contains('E') {
        out.push_str(".0");
    }
    out.push_str("in");
    out
}
