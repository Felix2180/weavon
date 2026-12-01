use std::collections::HashMap;

use weavon_archive::media::image_size_and_mime;
use weavon_archive::opc::{
    Relationship, media_name, parse_relationships, rels_part_for, resolve_target,
};
use weavon_archive::xml::{XmlDoc, XmlElement, XmlLimits, XmlNode};
use weavon_archive::zip::{Archive, ArchiveError};
use weavon_ast::{Attr, Block, Inline, Target, Text};
use weavon_core::{Error, MediaItem, Result, TrackChanges};

use super::blocks::is_caption_style;
use super::document::trim_all_block_edges;
use super::formatting::tokenize_plain_inlines;
use super::runs::RunAtom;
use super::{BodyItem, Converter, map_read_error, parse_xml_optional};
use crate::ns::{DocxNs, is_a, is_mc, is_pic, is_v, is_wp, is_wps};

pub(super) type RelsMap = HashMap<Text, Relationship>;

pub(super) fn load_part_rels(archive: &mut Archive<'_>, part: &str, limits: &XmlLimits) -> RelsMap {
    let rels_path = rels_part_for(part);
    let Ok(Some(bytes)) = archive.read(&rels_path) else {
        return HashMap::new();
    };
    let Some(doc) = parse_xml_optional(&bytes, limits) else {
        return HashMap::new();
    };
    parse_relationships(&doc)
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect()
}

fn find_rel_target(part: &str, rels: &RelsMap, suffix: &str) -> Option<String> {
    rels.values()
        .find(|r| !r.external && r.kind.ends_with(suffix))
        .and_then(|r| resolve_target(part, &r.target))
}

pub(super) fn load_optional_part(
    archive: &mut Archive<'_>,
    parent_part: &str,
    rels: &RelsMap,
    kind_suffix: &str,
    limits: &XmlLimits,
) -> Option<XmlDoc> {
    let path = find_rel_target(parent_part, rels, kind_suffix)?;
    let bytes = archive.read(&path).ok()??;
    parse_xml_optional(&bytes, limits)
}

pub(super) struct NotesPart {
    part_path: String,
    rels: RelsMap,
    ns: DocxNs,
    notes: HashMap<Text, XmlElement>,
}

impl Default for NotesPart {
    fn default() -> Self {
        Self {
            part_path: String::new(),
            rels: HashMap::new(),
            ns: DocxNs {
                w_uri: None,
                r_uri: None,
                m_uri: None,
            },
            notes: HashMap::new(),
        }
    }
}

pub(super) fn load_notes_part(
    archive: &mut Archive<'_>,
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
    let Some(doc) = parse_xml_optional(&bytes, limits) else {
        return NotesPart::default();
    };
    let ns = DocxNs::from_root(&doc.root);
    let rels = load_part_rels(archive, &part_path, limits);
    let mut notes = HashMap::new();
    for el in ns.w_children(&doc.root, elem_local) {
        if let Some(ty) = ns.w_attr(el, "type")
            && matches!(
                ty,
                "separator" | "continuationSeparator" | "continuationNotice"
            )
        {
            continue;
        }
        if let Some(id) = ns.w_attr(el, "id") {
            notes.insert(Text::from(id), el.clone());
        }
    }
    NotesPart {
        part_path,
        rels,
        ns,
        notes,
    }
}

pub(super) struct CommentDef {
    pub(super) author: Text,
    pub(super) date: Text,
    element: XmlElement,
}

pub(super) struct CommentsPart {
    part_path: String,
    rels: RelsMap,
    ns: DocxNs,
    pub(super) comments: HashMap<Text, CommentDef>,
}

impl Default for CommentsPart {
    fn default() -> Self {
        Self {
            part_path: String::new(),
            rels: HashMap::new(),
            ns: DocxNs {
                w_uri: None,
                r_uri: None,
                m_uri: None,
            },
            comments: HashMap::new(),
        }
    }
}

pub(super) fn load_comments_part(
    archive: &mut Archive<'_>,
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
    let Some(doc) = parse_xml_optional(&bytes, limits) else {
        return CommentsPart::default();
    };
    let ns = DocxNs::from_root(&doc.root);
    let rels = load_part_rels(archive, &part_path, limits);
    let mut comments = HashMap::new();
    for el in ns.w_children(&doc.root, "comment") {
        let Some(id) = ns.w_attr(el, "id") else {
            continue;
        };
        let author = ns.w_attr(el, "author").unwrap_or("").to_owned();
        let date = ns.w_attr(el, "date").unwrap_or("").to_owned();
        comments.insert(
            Text::from(id),
            CommentDef {
                author,
                date,
                element: el.clone(),
            },
        );
    }
    CommentsPart {
        part_path,
        rels,
        ns,
        comments,
    }
}

#[derive(Clone, Copy)]
pub(super) enum NoteKind {
    Footnote,
    Endnote,
}

impl<'a, 'b> Converter<'a, 'b> {
    pub(super) fn in_expanded_note_or_comment(&self) -> bool {
        self.active_notes.iter().any(|ids| !ids.is_empty()) || !self.active_comments.is_empty()
    }

    pub(super) fn charge_expanded_node(&mut self) -> Result<()> {
        self.expanded_nodes_used = self.expanded_nodes_used.saturating_add(1);
        if self.expanded_nodes_used > self.max_expanded_nodes {
            return Err(Error::Parse(format!(
                "DOCX note/comment expansion exceeded limit of {} nodes",
                self.max_expanded_nodes
            )));
        }
        Ok(())
    }
    pub(super) fn run_text(&mut self, element: &XmlElement) -> Result<Text> {
        if self.in_expanded_note_or_comment() {
            for node in &element.children {
                if let XmlNode::Text(text) = node {
                    self.expanded_text_bytes_used = self
                        .expanded_text_bytes_used
                        .saturating_add(text.len() as u64);
                    if self.expanded_text_bytes_used > self.max_expanded_text_bytes {
                        return Err(Error::Parse(format!(
                            "DOCX note/comment expansion exceeded limit of {} text bytes",
                            self.max_expanded_text_bytes
                        )));
                    }
                }
            }
        }
        Ok(element.text())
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
        let Some(note) = part.notes.get(id) else {
            return Ok(Inline::Note(Vec::new()));
        };

        active.insert(Text::from(id));
        let parsed = self.parse_body_children(note, &part.ns, &part.part_path, &part.rels);
        self.active_notes[kind as usize].remove(id);
        let mut blocks = self.build_blocks(parsed?, false, false)?;
        trim_all_block_edges(&mut blocks);
        Ok(Inline::Note(blocks))
    }

    /// Returns the `comment-start` span of a `w:commentRangeStart`, with the
    /// comment text. Only `--track-changes=all` keeps comments, and only a
    /// comment that `word/comments.xml` has gives a span.
    pub(super) fn comment_start(&mut self, el: &XmlElement, ns: &DocxNs) -> Result<Option<Inline>> {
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
        Ok(Some(Inline::Span(
            Attr::new("", vec!["comment-start".into()], pairs),
            content,
        )))
    }

    /// Returns the empty `comment-end` span of a `w:commentRangeEnd`, with
    /// the rules of [`Converter::comment_start`].
    pub(super) fn comment_end(&self, el: &XmlElement, ns: &DocxNs) -> Option<Inline> {
        let id = ns.w_attr(el, "id")?;
        (self.options.track_changes == TrackChanges::AllChanges
            && self.comments.comments.contains_key(id))
        .then(|| {
            Inline::Span(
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

        self.active_comments.insert(Text::from(id));
        let res = self.parse_body_children(
            &comment.element,
            &comments.ns,
            &comments.part_path,
            &comments.rels,
        );
        self.active_comments.remove(id);
        let items = res?;

        let mut blocks = self.build_blocks(items, false, true)?;
        trim_all_block_edges(&mut blocks);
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
        drawing: &XmlElement,
        ns: &DocxNs,
        part_path: &str,
        rels: &RelsMap,
        atoms: &mut Vec<RunAtom>,
        extra_blocks: &mut Vec<Block>,
        caption_blocks: &mut Vec<Block>,
    ) -> Result<()> {
        for container in drawing.elements() {
            if !is_wp(container, "inline") && !is_wp(container, "anchor") {
                continue;
            }
            let (width, height) = container
                .elements()
                .find(|c| is_wp(c, "extent"))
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

            let doc_pr = container.elements().find(|c| is_wp(c, "docPr"));
            let descr = doc_pr.and_then(|d| d.attr_local("descr")).unwrap_or("");
            let title = doc_pr.and_then(|d| d.attr_local("title")).unwrap_or("");
            let link_rid = doc_pr
                .and_then(|d| d.elements().find(|c| is_a(c, "hlinkClick")))
                .and_then(|h| ns.r_attr(h, "id"));

            let blip_rid = find_blip_rid(container, ns);
            if let Some(rid) = blip_rid
                && let Some(img) =
                    self.load_image(rid, part_path, rels, width, height, descr, title)?
            {
                let wrapped = if let Some(lrid) = link_rid
                    && let Some(rel) = rels.get(lrid)
                {
                    Inline::Link(
                        Attr::default(),
                        vec![img],
                        Target::new(rel.target.clone(), ""),
                    )
                } else {
                    img
                };
                atoms.push(RunAtom::Inline(wrapped));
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
        pict: &XmlElement,
        ns: &DocxNs,
        part_path: &str,
        rels: &RelsMap,
        atoms: &mut Vec<RunAtom>,
        extra_blocks: &mut Vec<Block>,
        caption_blocks: &mut Vec<Block>,
    ) -> Result<()> {
        let mut stack = vec![pict];
        while let Some(el) = stack.pop() {
            if is_v(el, "imagedata") {
                if let Some(rid) = ns.r_attr(el, "id") {
                    let title = el.attr_local("title").unwrap_or("");
                    if let Some(img) =
                        self.load_image(rid, part_path, rels, None, None, "", title)?
                    {
                        atoms.push(RunAtom::Inline(img));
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
            for child in el.elements().collect::<Vec<_>>().into_iter().rev() {
                stack.push(child);
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn load_image(
        &mut self,
        rid: &str,
        part_path: &str,
        rels: &RelsMap,
        width: Option<String>,
        height: Option<String>,
        descr: &str,
        title: &str,
    ) -> Result<Option<Inline>> {
        let Some(rel) = rels.get(rid) else {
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
            return Ok(Some(Inline::Image(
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
                Inline::Image(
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
        Ok(Some(Inline::Image(
            Attr::new("", vec![], kvs),
            alt,
            Target::new(key, title),
        )))
    }
}

/// Returns `true` for the paragraph that Pandoc writes for a horizontal rule:
/// no paragraph properties, and one run that holds one `w:pict` with one
/// `v:rect`.
pub(super) fn is_vml_rule(el: &XmlElement, ns: &DocxNs) -> bool {
    only_element(el)
        .filter(|run| ns.is_w(run, "r"))
        .and_then(only_element)
        .filter(|pict| ns.is_w(pict, "pict"))
        .and_then(only_element)
        .is_some_and(|rect| is_v(rect, "rect"))
}

fn only_element(el: &XmlElement) -> Option<&XmlElement> {
    let mut elements = el.elements();
    elements.next().filter(|_| elements.next().is_none())
}

pub(super) fn choose_alternate_content(el: &XmlElement) -> Option<&XmlElement> {
    el.elements()
        .find(|c| is_mc(c, "Choice"))
        .or_else(|| el.elements().find(|c| is_mc(c, "Fallback")))
}

fn find_blip_rid<'a>(el: &'a XmlElement, ns: &DocxNs) -> Option<&'a str> {
    let mut stack = vec![el];
    while let Some(cur) = stack.pop() {
        if is_a(cur, "blip")
            && let Some(rid) = ns.r_attr(cur, "embed").or_else(|| ns.r_attr(cur, "link"))
        {
            return Some(rid);
        }
        for c in cur.elements().collect::<Vec<_>>().into_iter().rev() {
            if !is_wps(c, "txbx") {
                stack.push(c);
            }
        }
    }
    None
}

fn find_txbx_content<'a>(el: &'a XmlElement, ns: &DocxNs) -> Option<&'a XmlElement> {
    let mut stack = vec![el];
    while let Some(cur) = stack.pop() {
        if ns.is_w(cur, "txbxContent") {
            return Some(cur);
        }
        if is_pic(cur, "pic") {
            continue;
        }
        for c in cur.elements().collect::<Vec<_>>().into_iter().rev() {
            stack.push(c);
        }
    }
    None
}

fn emu_to_inches(emu: f64) -> String {
    let inches = emu / 914_400.0;
    format!("{}in", format_haskell_double(inches))
}

fn format_haskell_double(v: f64) -> String {
    let s = format!("{v}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        format!("{s}.0")
    } else {
        s
    }
}
