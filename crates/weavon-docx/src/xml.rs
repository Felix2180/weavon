//! Compact arena-backed XML 1.0 parser and DOM for the DOCX reader.
//!
//! Supports both full-document parsing ([`CompactDoc::parse_bytes`]) for small
//! OOXML parts (`styles.xml`, `numbering.xml`, `footnotes.xml`, `comments.xml`,
//! `.rels`) and single-child streaming ([`stream_docx_body`]) for
//! `word/document.xml`, reusing one tiny arena across all top-level `<w:body>`
//! children to minimize both allocations and peak heap.

use std::borrow::Cow;
use std::collections::HashSet;

use weavon_archive::xml::{
    self, XmlDoc, XmlElement, XmlError, XmlLimits, XmlNode, XmlOptions, XmlPos,
};
use weavon_ast::Text;

use crate::ns::{
    A_NS_STRICT, A_NS_TRANSITIONAL, M_NS_STRICT, M_NS_TRANSITIONAL, MC_NS, PIC_NS_STRICT,
    PIC_NS_TRANSITIONAL, R_NS_STRICT, R_NS_TRANSITIONAL, V_NS, W14_NS, WP_NS_STRICT,
    WP_NS_TRANSITIONAL, WPS_NS,
};

/// Interned symbol identifier (`0` means absent / empty).
pub type SymId = u32;

/// Element identifier within an [`Arena`].
pub type ElemId = u32;

const NONE: u32 = u32::MAX;
const TEXT_TAG: u32 = 1 << 31;
const DECODED_TAG: u32 = 1 << 31;
const MAX_INDEX: usize = (1 << 31) - 1;
const ELEMENT_OVERHEAD_BYTES: usize = 64;
const OWN_DUPLICATE_CHECK_MAX: usize = 32;
const XML_NS_URI: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS_URI: &str = "http://www.w3.org/2000/xmlns/";

// Fixed compile-time symbol IDs pre-interned into every `StringPool`.
const XML_PREFIX_ID: SymId = 1;
const XML_NS_ID: SymId = 2;
pub(crate) const R_TRANS_ID: SymId = 3;
pub(crate) const R_STRICT_ID: SymId = 4;
pub(crate) const M_TRANS_ID: SymId = 5;
pub(crate) const M_STRICT_ID: SymId = 6;
pub(crate) const WP_TRANS_ID: SymId = 7;
pub(crate) const WP_STRICT_ID: SymId = 8;
pub(crate) const A_TRANS_ID: SymId = 9;
pub(crate) const A_STRICT_ID: SymId = 10;
pub(crate) const PIC_TRANS_ID: SymId = 11;
pub(crate) const PIC_STRICT_ID: SymId = 12;
pub(crate) const V_NS_ID: SymId = 13;
pub(crate) const MC_NS_ID: SymId = 14;
pub(crate) const WPS_NS_ID: SymId = 15;
pub(crate) const W14_NS_ID: SymId = 16;

/// Compact slice reference into either `source` or `arena.decoded`.
#[derive(Clone, Copy, Debug)]
struct TextRef {
    start: u32,
    /// Low 31 bits store byte length; bit 31 is `0` for `source`, `1` for `decoded`.
    len_and_src: u32,
}

impl TextRef {
    #[inline(always)]
    fn from_source(start: usize, len: usize) -> Self {
        Self {
            start: start as u32,
            len_and_src: len as u32,
        }
    }

    #[inline(always)]
    fn from_decoded(start: usize, len: usize) -> Self {
        Self {
            start: start as u32,
            len_and_src: (len as u32) | DECODED_TAG,
        }
    }

    #[inline(always)]
    fn resolve<'a>(self, source: &'a str, decoded: &'a str) -> &'a str {
        let start = self.start as usize;
        let len = (self.len_and_src & !DECODED_TAG) as usize;
        if (self.len_and_src & DECODED_TAG) == 0 {
            &source[start..start + len]
        } else {
            &decoded[start..start + len]
        }
    }

    #[inline(always)]
    fn eq_str(self, source: &str, decoded: &str, target: &str) -> bool {
        let len = (self.len_and_src & !DECODED_TAG) as usize;
        if len != target.len() {
            return false;
        }
        self.eq_same_len(source, decoded, target.as_bytes())
    }

    fn eq_same_len(self, source: &str, decoded: &str, target: &[u8]) -> bool {
        let start = self.start as usize;
        let buf = if (self.len_and_src & DECODED_TAG) == 0 {
            source.as_bytes()
        } else {
            decoded.as_bytes()
        };
        bytes_eq_inline(&buf[start..start + target.len()], target)
    }
}

/// Interned string table for prefixes and namespace URIs.
/// Symbol `0` is always `""`; symbols `1..=16` are the fixed XML/OOXML constants.
struct StringPool {
    buf: String,
    spans: Vec<(u32, u32)>,
    buckets: Vec<u32>,
}

impl StringPool {
    fn new() -> Self {
        let mut pool = Self {
            buf: String::with_capacity(1024),
            spans: vec![(0, 0)],
            buckets: vec![0; 64],
        };
        let fixed = [
            ("xml", XML_PREFIX_ID),
            (XML_NS_URI, XML_NS_ID),
            (R_NS_TRANSITIONAL, R_TRANS_ID),
            (R_NS_STRICT, R_STRICT_ID),
            (M_NS_TRANSITIONAL, M_TRANS_ID),
            (M_NS_STRICT, M_STRICT_ID),
            (WP_NS_TRANSITIONAL, WP_TRANS_ID),
            (WP_NS_STRICT, WP_STRICT_ID),
            (A_NS_TRANSITIONAL, A_TRANS_ID),
            (A_NS_STRICT, A_STRICT_ID),
            (PIC_NS_TRANSITIONAL, PIC_TRANS_ID),
            (PIC_NS_STRICT, PIC_STRICT_ID),
            (V_NS, V_NS_ID),
            (MC_NS, MC_NS_ID),
            (WPS_NS, WPS_NS_ID),
            (W14_NS, W14_NS_ID),
        ];
        for (s, expected_id) in fixed {
            let (id, _) = pool.intern(s);
            debug_assert_eq!(id, expected_id);
        }
        pool
    }

    #[inline]
    fn get(&self, id: SymId) -> &str {
        let (start, len) = self.spans[id as usize];
        let s = start as usize;
        let l = len as usize;
        &self.buf[s..s + l]
    }

    fn intern(&mut self, text: &str) -> (SymId, bool) {
        if text.is_empty() {
            return (0, false);
        }
        if self.spans.len() * 10 >= self.buckets.len() * 7 {
            self.grow_buckets();
        }
        let mask = self.buckets.len() - 1;
        let mut slot = (fnv1a(text.as_bytes()) as usize) & mask;
        loop {
            let id = self.buckets[slot];
            if id == 0 {
                let start = self.buf.len() as u32;
                let len = text.len() as u32;
                self.buf.push_str(text);
                let new_id = self.spans.len() as u32;
                self.spans.push((start, len));
                self.buckets[slot] = new_id;
                return (new_id, true);
            }
            if self.get(id) == text {
                return (id, false);
            }
            slot = (slot + 1) & mask;
        }
    }

    fn grow_buckets(&mut self) {
        let new_cap = self.buckets.len() * 2;
        let mask = new_cap - 1;
        let mut new_buckets = vec![0u32; new_cap];
        for id in 1..self.spans.len() {
            let (start, len) = self.spans[id];
            let s = &self.buf[start as usize..(start + len) as usize];
            let mut slot = (fnv1a(s.as_bytes()) as usize) & mask;
            while new_buckets[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            new_buckets[slot] = id as u32;
        }
        self.buckets = new_buckets;
    }
}

#[inline]
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[derive(Clone, Copy, Debug)]
struct AttrEntry {
    ns: SymId,
    local: TextRef,
    val: TextRef,
}

#[derive(Clone, Copy, Debug)]
struct ElemData {
    ns: SymId,
    prefix: SymId,
    local: TextRef,
    attr_start: u32,
    attr_len: u32,
    raw_start: u32,
    raw_end: u32,
    first_child: u32,
    next_sibling: u32,
}

#[derive(Clone, Copy, Debug)]
struct TextData {
    span: TextRef,
    next_sibling: u32,
}

/// Flat node/attribute/text storage shared by [`CompactDoc`] and streaming body parsing.
pub struct Arena {
    decoded: String,
    pool: StringPool,
    elems: Vec<ElemData>,
    attrs: Vec<AttrEntry>,
    texts: Vec<TextData>,
    root_ns_decls: Vec<(SymId, SymId)>,
}

impl Arena {
    fn with_capacity(est_elems: usize, est_attrs: usize, est_texts: usize) -> Self {
        Self {
            decoded: String::new(),
            pool: StringPool::new(),
            elems: Vec::with_capacity(est_elems),
            attrs: Vec::with_capacity(est_attrs),
            texts: Vec::with_capacity(est_texts),
            root_ns_decls: Vec::with_capacity(16),
        }
    }

    #[inline]
    fn clear_nodes(&mut self) {
        self.elems.clear();
        self.attrs.clear();
        self.texts.clear();
        self.decoded.clear();
    }

    #[inline]
    pub fn sym_str(&self, id: SymId) -> &str {
        self.pool.get(id)
    }

    #[inline]
    pub fn root_ns_decls(&self) -> &[(SymId, SymId)] {
        &self.root_ns_decls
    }
}

/// Compact arena-allocated XML document for fast, low-memory DOCX reading.
pub struct CompactDoc {
    source: String,
    arena: Arena,
}

impl CompactDoc {
    /// Parses owned UTF-8 XML bytes into a [`CompactDoc`] within `limits`.
    pub fn parse_bytes(bytes: Vec<u8>, limits: &XmlLimits) -> Result<Self, XmlError> {
        let (source, bom_len) = decode_owned_utf8(bytes)?;
        Self::parse_owned(source, bom_len, limits)
    }

    fn parse_owned(
        source: String,
        start_offset: usize,
        limits: &XmlLimits,
    ) -> Result<Self, XmlError> {
        if source.len() > MAX_INDEX {
            return Err(XmlError::DomBudget);
        }
        let content = &source[start_offset..];
        if let Some((idx, ch)) = first_invalid_xml_char(content) {
            return Err(syntax_at(
                content,
                idx,
                idx + ch.len_utf8(),
                "invalid XML 1.0 character",
            ));
        }

        let est_elems = (content.len() / 32).min(262_144);
        let est_attrs = (content.len() / 48).min(262_144);
        let est_texts = (content.len() / 64).min(131_072);

        let mut arena = Arena::with_capacity(est_elems, est_attrs, est_texts);
        let outcome = {
            let mut state = ParserState::new(start_offset, *limits);
            state.parse_all(&source, &mut arena)?
        };
        match outcome {
            ParseOutcome::Done => Ok(CompactDoc { source, arena }),
            ParseOutcome::HasDoctype => {
                let doc = xml::parse(&source[start_offset..], limits, XmlOptions::default())?;
                Ok(Self::from_xml_doc(&doc))
            }
        }
    }

    fn from_xml_doc(doc: &XmlDoc) -> Self {
        let mut arena = Arena::with_capacity(64, 64, 64);

        for (prefix, uri) in &doc.root.ns_decls {
            let p_id = prefix.as_deref().map_or(0, |p| arena.pool.intern(p).0);
            let u_id = arena.pool.intern(uri).0;
            arena.root_ns_decls.push((p_id, u_id));
        }

        fn push_decoded(decoded: &mut String, s: &str) -> TextRef {
            let start = decoded.len();
            decoded.push_str(s);
            TextRef::from_decoded(start, s.len())
        }

        fn push_elem(el: &XmlElement, arena: &mut Arena) -> u32 {
            let ns = el.name.ns.as_deref().map_or(0, |s| arena.pool.intern(s).0);
            let prefix = el
                .name
                .prefix
                .as_deref()
                .map_or(0, |s| arena.pool.intern(s).0);
            let local = push_decoded(&mut arena.decoded, &el.name.local);
            let attr_start = arena.attrs.len() as u32;
            for (q, v) in &el.attrs {
                let a_ns = q.ns.as_deref().map_or(0, |s| arena.pool.intern(s).0);
                let a_local = push_decoded(&mut arena.decoded, &q.local);
                let a_val = push_decoded(&mut arena.decoded, v);
                arena.attrs.push(AttrEntry {
                    ns: a_ns,
                    local: a_local,
                    val: a_val,
                });
            }
            let attr_len = (arena.attrs.len() as u32) - attr_start;
            let id = arena.elems.len() as u32;
            arena.elems.push(ElemData {
                ns,
                prefix,
                local,
                attr_start,
                attr_len,
                raw_start: 0,
                raw_end: 0,
                first_child: NONE,
                next_sibling: NONE,
            });
            let mut last_child = NONE;
            for child in &el.children {
                let child_node = match child {
                    XmlNode::Element(c) => push_elem(c, arena),
                    XmlNode::Text(t) => {
                        let span = push_decoded(&mut arena.decoded, t);
                        let t_id = arena.texts.len() as u32;
                        arena.texts.push(TextData {
                            span,
                            next_sibling: NONE,
                        });
                        t_id | TEXT_TAG
                    }
                };
                if last_child == NONE {
                    arena.elems[id as usize].first_child = child_node;
                } else if (last_child & TEXT_TAG) == 0 {
                    arena.elems[last_child as usize].next_sibling = child_node;
                } else {
                    arena.texts[(last_child & !TEXT_TAG) as usize].next_sibling = child_node;
                }
                last_child = child_node;
            }
            id
        }

        push_elem(&doc.root, &mut arena);

        Self {
            source: String::new(),
            arena,
        }
    }

    /// Returns the root element of the document.
    #[inline]
    pub fn root(&self) -> ElemRef<'_> {
        ElemRef {
            source: &self.source,
            arena: &self.arena,
            id: 0,
        }
    }

    /// Returns a handle to the element with `id`.
    #[inline]
    pub fn elem(&self, id: ElemId) -> ElemRef<'_> {
        ElemRef {
            source: &self.source,
            arena: &self.arena,
            id,
        }
    }

    /// Returns a reference to the backing [`Arena`].
    #[inline]
    pub fn arena(&self) -> &Arena {
        &self.arena
    }

    /// Returns `true` when any element in the document has local name `local`.
    pub fn has_local(&self, local: &str) -> bool {
        self.arena
            .elems
            .iter()
            .any(|el| el.local.resolve(&self.source, &self.arena.decoded) == local)
    }
}

/// Result of inspecting the root of a streamed DOCX `document.xml`.
pub enum StreamError<E> {
    Xml(XmlError),
    App(E),
}

/// Streams a DOCX `word/document.xml` part, calling `on_root` on `<w:document>`
/// and `on_body_child` once per direct child element of the first `<w:body>`
/// using a single reused compact arena.
///
/// Falls back to full [`CompactDoc::parse_bytes`] when the input contains an
/// internal `<!DOCTYPE` or contains `pgSz` while tables exist (either in the
/// document body or in external note/comment parts, so table column widths
/// always observe `<w:sectPr>` even when it appears after `<w:tbl>` or note
/// references).
pub fn stream_docx_body<S, E, FRoot, FChild>(
    bytes: Vec<u8>,
    limits: &XmlLimits,
    has_external_tables: bool,
    mut on_root: FRoot,
    mut on_body_child: FChild,
) -> Result<bool, StreamError<E>>
where
    FRoot: FnMut(ElemRef<'_>, &Arena, Option<ElemRef<'_>>) -> Result<(SymId, S), E>,
    FChild: FnMut(ElemRef<'_>, &S) -> Result<(), E>,
{
    let (source, start_offset) = decode_owned_utf8(bytes).map_err(StreamError::Xml)?;
    if source.len() > MAX_INDEX {
        return Err(StreamError::Xml(XmlError::DomBudget));
    }
    let content = &source[start_offset..];
    let has_pgsz = match scan_xml_chars(content, true) {
        Ok(found) => found,
        Err((idx, ch)) => {
            return Err(StreamError::Xml(syntax_at(
                content,
                idx,
                idx + ch.len_utf8(),
                "invalid XML 1.0 character",
            )));
        }
    };

    // Fall back to full DOM for DTDs or documents that have `<w:pgSz>` and
    // tables in `document.xml` or external note/comment parts (where
    // `extract_page_width` needs `<w:sectPr>` before converting any table).
    if prolog_has_doctype(content) || (has_pgsz && (has_external_tables || content.contains("tbl")))
    {
        let doc =
            CompactDoc::parse_owned(source, start_offset, limits).map_err(StreamError::Xml)?;
        let root = doc.root();
        let w_uri = doc
            .arena()
            .root_ns_decls()
            .iter()
            .find_map(|&(p, u)| (p != 0 && doc.arena().sym_str(p) == "w").then_some(u))
            .unwrap_or(0);
        let body = root
            .elements()
            .find(|&c| w_uri != 0 && c.ns_id() == w_uri && c.local() == "body");
        let (_, user_state) = on_root(root, doc.arena(), body).map_err(StreamError::App)?;
        let Some(body) = body else {
            return Ok(false);
        };
        for child in body.elements() {
            on_body_child(child, &user_state).map_err(StreamError::App)?;
        }
        return Ok(true);
    }

    let mut arena = Arena::with_capacity(256, 256, 128);
    let mut state = ParserState::new(start_offset, *limits);
    state.stream_body(&source, &mut arena, &mut on_root, &mut on_body_child)
}

/// Lightweight `Copy` handle to an element inside a [`CompactDoc`] or streamed [`Arena`].
#[derive(Clone, Copy)]
pub struct ElemRef<'a> {
    source: &'a str,
    arena: &'a Arena,
    id: ElemId,
}

impl<'a> ElemRef<'a> {
    #[inline(always)]
    fn data(self) -> &'a ElemData {
        &self.arena.elems.as_slice()[self.id as usize]
    }

    /// Returns the element's numeric ID inside its [`Arena`].
    /// Returns the original element text when the parser has byte offsets.
    pub(crate) fn raw_xml(self) -> Option<&'a str> {
        let data = self.data();
        (data.raw_end > data.raw_start)
            .then(|| &self.source[data.raw_start as usize..data.raw_end as usize])
    }

    #[inline(always)]
    pub fn id(self) -> ElemId {
        self.id
    }

    /// Returns the interned namespace URI ID (`0` when unqualified).
    #[inline(always)]
    pub fn ns_id(self) -> SymId {
        self.data().ns
    }

    /// Returns the local name of this element.
    #[inline(always)]
    pub fn local(self) -> &'a str {
        self.data().local.resolve(self.source, &self.arena.decoded)
    }

    /// Returns `true` when this element's local name equals `target`.
    #[inline(always)]
    pub fn local_is(self, target: &str) -> bool {
        self.data()
            .local
            .eq_str(self.source, &self.arena.decoded, target)
    }

    /// Returns the prefix of this element, if any.
    #[inline]
    pub fn prefix(self) -> Option<&'a str> {
        let p = self.data().prefix;
        (p != 0).then(|| self.arena.pool.get(p))
    }

    /// Returns the value of the first attribute with matching namespace symbol ID and local name.
    #[inline]
    pub fn attr_ns_id(self, ns_id: SymId, local: &str) -> Option<&'a str> {
        if ns_id == 0 {
            return None;
        }
        let d = self.data();
        if d.attr_len == 0 {
            return None;
        }
        let start = d.attr_start as usize;
        let end = start + d.attr_len as usize;
        for a in &self.arena.attrs.as_slice()[start..end] {
            if a.ns == ns_id && a.local.eq_str(self.source, &self.arena.decoded, local) {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
        }
        None
    }

    /// Returns the value of the first attribute matching `(ns_id, local)`,
    /// falling back to the first unqualified attribute with `local`.
    #[inline]
    pub fn attr_ns_or_unqualified(self, ns_id: SymId, local: &str) -> Option<&'a str> {
        let d = self.data();
        if d.attr_len == 0 {
            return None;
        }
        let start = d.attr_start as usize;
        let end = start + d.attr_len as usize;
        let mut fallback: Option<TextRef> = None;
        for a in &self.arena.attrs.as_slice()[start..end] {
            if a.ns == ns_id && ns_id != 0 {
                if a.local.eq_str(self.source, &self.arena.decoded, local) {
                    return Some(a.val.resolve(self.source, &self.arena.decoded));
                }
            } else if a.ns == 0
                && fallback.is_none()
                && a.local.eq_str(self.source, &self.arena.decoded, local)
            {
                fallback = Some(a.val);
            }
        }
        fallback.map(|v| v.resolve(self.source, &self.arena.decoded))
    }

    /// Returns the value of the first attribute with matching local name and no namespace.
    #[inline]
    pub fn attr_unqualified(self, local: &str) -> Option<&'a str> {
        let d = self.data();
        if d.attr_len == 0 {
            return None;
        }
        let start = d.attr_start as usize;
        let end = start + d.attr_len as usize;
        for a in &self.arena.attrs.as_slice()[start..end] {
            if a.ns == 0 && a.local.eq_str(self.source, &self.arena.decoded, local) {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
        }
        None
    }

    /// Returns the value of the first attribute with matching local name (ignoring namespace).
    #[inline]
    pub fn attr_local(self, local: &str) -> Option<&'a str> {
        let d = self.data();
        if d.attr_len == 0 {
            return None;
        }
        let start = d.attr_start as usize;
        let end = start + d.attr_len as usize;
        for a in &self.arena.attrs.as_slice()[start..end] {
            if a.local.eq_str(self.source, &self.arena.decoded, local) {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
        }
        None
    }

    /// Iterates `(local_name, value)` pairs for all attributes on this element.
    #[inline(always)]
    pub fn attrs_local(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let d = self.data();
        let start = d.attr_start as usize;
        let end = start + d.attr_len as usize;
        let source = self.source;
        let decoded = self.arena.decoded.as_str();
        self.arena.attrs[start..end].iter().map(move |a| {
            (
                a.local.resolve(source, decoded),
                a.val.resolve(source, decoded),
            )
        })
    }

    /// Returns `true` if this element has at least one direct child element.
    #[inline]
    pub fn has_element_children(self) -> bool {
        let mut cur = self.data().first_child;
        while cur != NONE {
            if (cur & TEXT_TAG) == 0 {
                return true;
            }
            cur = self.arena.texts[(cur & !TEXT_TAG) as usize].next_sibling;
        }
        false
    }

    /// Iterates direct child elements of this element in document order.
    #[inline(always)]
    pub fn elements(self) -> ElemIter<'a> {
        ElemIter {
            source: self.source,
            arena: self.arena,
            next: self.data().first_child,
        }
    }

    /// Iterates direct text child slices of this element in document order.
    #[inline(always)]
    pub fn text_chunks(self) -> TextChunkIter<'a> {
        TextChunkIter {
            source: self.source,
            arena: self.arena,
            next: self.data().first_child,
        }
    }

    /// Returns direct text content without allocating when there are zero or one
    /// direct text children.
    #[inline]
    pub fn text_cow(self) -> Cow<'a, str> {
        let mut it = self.text_chunks();
        let Some(first) = it.next() else {
            return Cow::Borrowed("");
        };
        let Some(second) = it.next() else {
            return Cow::Borrowed(first);
        };
        let mut out = String::with_capacity(first.len() + second.len());
        out.push_str(first);
        out.push_str(second);
        for chunk in it {
            out.push_str(chunk);
        }
        Cow::Owned(out)
    }
}

/// Iterator over direct child elements of an [`ElemRef`].
pub struct ElemIter<'a> {
    source: &'a str,
    arena: &'a Arena,
    next: u32,
}

impl<'a> Iterator for ElemIter<'a> {
    type Item = ElemRef<'a>;

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        while self.next != NONE {
            let cur = self.next;
            if (cur & TEXT_TAG) == 0 {
                self.next = self.arena.elems.as_slice()[cur as usize].next_sibling;
                return Some(ElemRef {
                    source: self.source,
                    arena: self.arena,
                    id: cur,
                });
            }
            self.next = self.arena.texts.as_slice()[(cur & !TEXT_TAG) as usize].next_sibling;
        }
        None
    }
}

/// Iterator over direct text children of an [`ElemRef`].
pub struct TextChunkIter<'a> {
    source: &'a str,
    arena: &'a Arena,
    next: u32,
}

impl<'a> Iterator for TextChunkIter<'a> {
    type Item = &'a str;

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        while self.next != NONE {
            let cur = self.next;
            if (cur & TEXT_TAG) != 0 {
                let td = &self.arena.texts.as_slice()[(cur & !TEXT_TAG) as usize];
                self.next = td.next_sibling;
                return Some(td.span.resolve(self.source, &self.arena.decoded));
            }
            self.next = self.arena.elems.as_slice()[cur as usize].next_sibling;
        }
        None
    }
}

fn decode_owned_utf8(bytes: Vec<u8>) -> Result<(String, usize), XmlError> {
    let bom_len = if bytes.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    match String::from_utf8(bytes) {
        Ok(s) => Ok((s, bom_len)),
        Err(err) => {
            let valid = err.utf8_error().valid_up_to();
            let raw = err.into_bytes();
            let byte = raw.get(valid).copied().unwrap_or(0);
            Err(XmlError::NotUtf8 {
                byte,
                offset: valid,
            })
        }
    }
}

enum ParseOutcome {
    Done,
    HasDoctype,
}

struct OpenFrame {
    /// Element index in `arena.elems`, or `NONE` when skipping (streaming outside body).
    elem_id: u32,
    raw_start: usize,
    raw_end: usize,
    last_child: u32,
    last_is_text: bool,
    ns_decl_count: u32,
}

struct ParserState {
    content_start: usize,
    pos: usize,
    limits: XmlLimits,
    stack: Vec<OpenFrame>,
    /// Active namespace bindings stack: `(prefix_id (0 = default), uri_id (0 = unbound))`.
    ns_bindings: Vec<(SymId, SymId)>,
    /// Single-entry raw byte-slice prefix cache: `(start, end, prefix_id, uri_id)`.
    prefix_cache: (usize, usize, SymId, SymId),
    /// Reusable per-start-tag attribute staging buffer: `(key_start, key_end, val_ref)`.
    pending_attrs: Vec<(usize, usize, TextRef)>,
    /// Reusable per-start-tag resolved attribute buffer: `(ns_id, local_start, local_end, val_ref)`.
    resolved_attrs: Vec<(SymId, usize, usize, TextRef)>,
    /// Reusable per-start-tag `xmlns` declaration name spans for duplicate checking.
    attr_keys: Vec<(usize, usize)>,
    seen_root: bool,
    dom_nodes: usize,
    dom_bytes: usize,
}

impl ParserState {
    fn new(content_start: usize, limits: XmlLimits) -> Self {
        let mut ns_bindings = Vec::with_capacity(32);
        ns_bindings.push((XML_PREFIX_ID, XML_NS_ID));
        Self {
            content_start,
            pos: content_start,
            limits,
            stack: Vec::with_capacity(32),
            ns_bindings,
            prefix_cache: (0, 0, 0, 0),
            pending_attrs: Vec::with_capacity(16),
            resolved_attrs: Vec::with_capacity(16),
            attr_keys: Vec::with_capacity(16),
            seen_root: false,
            dom_nodes: 0,
            dom_bytes: 0,
        }
    }

    #[inline]
    fn syntax(&self, source: &str, start: usize, end: usize, detail: impl Into<Text>) -> XmlError {
        let content = &source[self.content_start..];
        syntax_at(
            content,
            start.saturating_sub(self.content_start),
            end.saturating_sub(self.content_start),
            detail,
        )
    }

    #[inline]
    fn unknown_entity(&self, source: &str, start: usize, end: usize, name: &str) -> XmlError {
        let content = &source[self.content_start..];
        XmlError::UnknownEntity {
            start: position(content, start.saturating_sub(self.content_start)),
            end: position(content, end.saturating_sub(self.content_start)),
            name: Text::from(name),
        }
    }

    #[inline(always)]
    fn charge_dom(&mut self, nodes: usize, bytes: usize) -> Result<(), XmlError> {
        self.dom_nodes = self.dom_nodes.saturating_add(nodes);
        self.dom_bytes = self.dom_bytes.saturating_add(bytes);
        if self.dom_nodes > self.limits.max_nodes || self.dom_bytes > self.limits.max_dom_bytes {
            return Err(XmlError::DomBudget);
        }
        Ok(())
    }

    #[inline]
    fn intern_charged(&mut self, arena: &mut Arena, s: &str) -> Result<SymId, XmlError> {
        let (id, is_new) = arena.pool.intern(s);
        if is_new {
            self.charge_dom(0, s.len())?;
        }
        Ok(id)
    }

    #[inline]
    fn intern_text_ref(
        &mut self,
        source: &str,
        arena: &mut Arena,
        val_ref: TextRef,
    ) -> Result<SymId, XmlError> {
        let s = val_ref.resolve(source, &arena.decoded);
        let (id, is_new) = arena.pool.intern(s);
        let added = s.len();
        if is_new {
            self.charge_dom(0, added)?;
        }
        Ok(id)
    }

    #[inline(always)]
    fn resolve_prefix_slice(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        start: usize,
        end: usize,
    ) -> Result<(SymId, SymId), XmlError> {
        let plen = end - start;
        if plen == 0 {
            return Err(self.syntax(source, tag_start, end, "empty namespace prefix"));
        }
        let bytes = source.as_bytes();
        // Fast path for built-in `xml:` prefix (e.g. `xml:space="preserve"` on every `<w:t>`)
        // without evicting the active element prefix (`w:`) from `prefix_cache`.
        if plen == 3 && bytes[start] == b'x' && bytes[start + 1] == b'm' && bytes[start + 2] == b'l'
        {
            return Ok((XML_PREFIX_ID, XML_NS_ID));
        }
        let (cs, ce, cp, cu) = self.prefix_cache;
        if cp != 0 && (ce - cs) == plen && bytes_eq_inline(&bytes[cs..ce], &bytes[start..end]) {
            return Ok((cp, cu));
        }
        self.resolve_prefix_slow(source, arena, tag_start, start, end)
    }

    #[cold]
    #[inline(never)]
    fn resolve_prefix_slow(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        start: usize,
        end: usize,
    ) -> Result<(SymId, SymId), XmlError> {
        let prefix = &source[start..end];
        let p_id = self.intern_charged(arena, prefix)?;
        let mut uri = 0;
        for &(p, u) in self.ns_bindings.iter().rev() {
            if p == p_id {
                uri = u;
                break;
            }
        }
        if uri == 0 {
            return Err(self.syntax(
                source,
                tag_start,
                end,
                format!("undeclared namespace prefix '{prefix}'"),
            ));
        }
        self.prefix_cache = (start, end, p_id, uri);
        Ok((p_id, uri))
    }

    #[inline]
    fn resolve_default_ns(&self) -> SymId {
        for &(p, u) in self.ns_bindings.iter().rev() {
            if p == 0 {
                return u;
            }
        }
        0
    }

    fn parse_all(&mut self, source: &str, arena: &mut Arena) -> Result<ParseOutcome, XmlError> {
        let bytes = source.as_bytes();
        let len = bytes.len();
        while self.pos < len {
            let b = bytes[self.pos];
            if b == b'<' {
                let tag_start = self.pos;
                self.pos += 1;
                if self.pos >= len {
                    return Err(self.syntax(source, tag_start, len, "unexpected EOF after '<'"));
                }
                match bytes[self.pos] {
                    b'/' => {
                        self.parse_end_tag(source, arena, tag_start)?;
                    }
                    b'?' => self.parse_pi(source, tag_start)?,
                    b'!' => {
                        if let Some(outcome) = self.parse_bang(source, arena, tag_start, true)? {
                            return Ok(outcome);
                        }
                    }
                    _ => {
                        self.parse_start_tag(source, arena, tag_start, true)?;
                    }
                }
            } else {
                self.parse_text(source, arena, true)?;
            }
        }

        if let Some(open) = self.stack.last() {
            let raw = &source[open.raw_start..open.raw_end];
            return Err(self.syntax(source, len, len, format!("unclosed element <{raw}>")));
        }
        if !self.seen_root {
            return Err(self.syntax(source, len, len, "missing root element"));
        }
        Ok(ParseOutcome::Done)
    }

    fn stream_body<S, E, FRoot, FChild>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        on_root: &mut FRoot,
        on_body_child: &mut FChild,
    ) -> Result<bool, StreamError<E>>
    where
        FRoot: FnMut(ElemRef<'_>, &Arena, Option<ElemRef<'_>>) -> Result<(SymId, S), E>,
        FChild: FnMut(ElemRef<'_>, &S) -> Result<(), E>,
    {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut w_uri: SymId = 0;
        let mut user_state: Option<S> = None;
        let mut found_body = false;
        let mut in_body = false;

        while self.pos < len {
            let b = bytes[self.pos];
            if b == b'<' {
                let tag_start = self.pos;
                self.pos += 1;
                if self.pos >= len {
                    return Err(StreamError::Xml(self.syntax(
                        source,
                        tag_start,
                        len,
                        "unexpected EOF after '<'",
                    )));
                }
                match bytes[self.pos] {
                    b'/' => {
                        let closed_depth = self.stack.len();
                        let closed_elem = self
                            .parse_end_tag(source, arena, tag_start)
                            .map_err(StreamError::Xml)?;
                        if in_body && closed_depth == 3 {
                            // A direct child of `<w:body>` just closed: emit it and reset arena!
                            if closed_elem != NONE
                                && let Some(st) = user_state.as_ref()
                            {
                                let el = ElemRef {
                                    source,
                                    arena,
                                    id: closed_elem,
                                };
                                on_body_child(el, st).map_err(StreamError::App)?;
                                arena.clear_nodes();
                            }
                        } else if in_body && closed_depth == 2 {
                            in_body = false;
                        }
                    }
                    b'?' => self.parse_pi(source, tag_start).map_err(StreamError::Xml)?,
                    b'!' => {
                        let materialize = in_body && self.stack.len() >= 3;
                        if self
                            .parse_bang(source, arena, tag_start, materialize)
                            .map_err(StreamError::Xml)?
                            .is_some()
                        {
                            return Err(StreamError::Xml(self.syntax(
                                source,
                                tag_start,
                                self.pos,
                                "unexpected DOCTYPE",
                            )));
                        }
                    }
                    _ => {
                        let depth_before = self.stack.len();
                        if depth_before == 0 {
                            // Root element `<w:document>`: materialize temporarily to validate.
                            let (elem_id, empty) = self
                                .parse_start_tag(source, arena, tag_start, true)
                                .map_err(StreamError::Xml)?;
                            let root_ref = ElemRef {
                                source,
                                arena,
                                id: elem_id,
                            };
                            let (w, st) =
                                on_root(root_ref, arena, None).map_err(StreamError::App)?;
                            w_uri = w;
                            user_state = Some(st);
                            arena.clear_nodes();
                            if !empty && let Some(top) = self.stack.last_mut() {
                                top.elem_id = NONE;
                                top.last_child = NONE;
                            }
                        } else if depth_before == 1 {
                            // Direct child of `<w:document>`: check if this is the first `<w:body>`.
                            let (elem_id, empty) = self
                                .parse_start_tag(source, arena, tag_start, !found_body)
                                .map_err(StreamError::Xml)?;
                            if !found_body && elem_id != NONE {
                                let el = ElemRef {
                                    source,
                                    arena,
                                    id: elem_id,
                                };
                                if w_uri != 0 && el.ns_id() == w_uri && el.local() == "body" {
                                    found_body = true;
                                    if !empty {
                                        in_body = true;
                                    }
                                }
                                arena.clear_nodes();
                                if !empty && let Some(top) = self.stack.last_mut() {
                                    top.elem_id = NONE;
                                    top.last_child = NONE;
                                }
                            }
                        } else if in_body {
                            // Inside `<w:body>` (depth >= 2): materialize this child subtree.
                            let (elem_id, empty) = self
                                .parse_start_tag(source, arena, tag_start, true)
                                .map_err(StreamError::Xml)?;
                            if empty
                                && depth_before == 2
                                && elem_id != NONE
                                && let Some(st) = user_state.as_ref()
                            {
                                let el = ElemRef {
                                    source,
                                    arena,
                                    id: elem_id,
                                };
                                on_body_child(el, st).map_err(StreamError::App)?;
                                arena.clear_nodes();
                            }
                        } else {
                            // Outside `<w:body>`: validate XML well-formedness & limits without storing nodes.
                            self.parse_start_tag(source, arena, tag_start, false)
                                .map_err(StreamError::Xml)?;
                        }
                    }
                }
            } else {
                let materialize = in_body && self.stack.len() >= 3;
                self.parse_text(source, arena, materialize)
                    .map_err(StreamError::Xml)?;
            }
        }

        if let Some(open) = self.stack.last() {
            let raw = &source[open.raw_start..open.raw_end];
            return Err(StreamError::Xml(self.syntax(
                source,
                len,
                len,
                format!("unclosed element <{raw}>"),
            )));
        }
        if !self.seen_root {
            return Err(StreamError::Xml(self.syntax(
                source,
                len,
                len,
                "missing root element",
            )));
        }
        Ok(found_body)
    }

    fn parse_pi(&mut self, source: &str, tag_start: usize) -> Result<(), XmlError> {
        self.pos += 1; // skip '?'
        let rest = &source[self.pos..];
        let Some(rel) = rest.find("?>") else {
            return Err(self.syntax(
                source,
                tag_start,
                source.len(),
                "unclosed processing instruction",
            ));
        };
        self.pos += rel + 2;
        Ok(())
    }

    fn parse_bang(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        materialize: bool,
    ) -> Result<Option<ParseOutcome>, XmlError> {
        let rest = &source.as_bytes()[self.pos..];
        if rest.starts_with(b"!--") {
            self.pos += 3;
            let body_start = self.pos;
            let body_rest = &source[body_start..];
            let Some(rel_end) = body_rest.find("-->") else {
                return Err(self.syntax(source, tag_start, source.len(), "unclosed comment"));
            };
            let body = &body_rest[..rel_end];
            if body.contains("--") || body.ends_with('-') {
                return Err(self.syntax(
                    source,
                    tag_start,
                    body_start + rel_end + 3,
                    "invalid '--' in comment",
                ));
            }
            self.pos = body_start + rel_end + 3;
            return Ok(None);
        }
        if rest.starts_with(b"![CDATA[") {
            self.pos += 8;
            let data_start = self.pos;
            let data_rest = &source[data_start..];
            let Some(rel_end) = data_rest.find("]]>") else {
                return Err(self.syntax(source, tag_start, source.len(), "unclosed CDATA section"));
            };
            let data_len = rel_end;
            self.pos = data_start + rel_end + 3;
            if self.stack.is_empty() {
                if !is_xml_whitespace(&source[data_start..data_start + data_len]) {
                    return Err(self.syntax(
                        source,
                        tag_start,
                        self.pos,
                        "character data outside root element",
                    ));
                }
                return Ok(None);
            }
            if data_len > 0 {
                self.push_text_node(
                    arena,
                    TextRef::from_source(data_start, data_len),
                    data_len,
                    materialize,
                )?;
            }
            return Ok(None);
        }
        if rest.starts_with(b"!DOCTYPE") {
            return Ok(Some(ParseOutcome::HasDoctype));
        }
        Err(self.syntax(
            source,
            tag_start,
            (tag_start + 2).min(source.len()),
            "invalid markup declaration",
        ))
    }

    fn parse_start_tag(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        materialize: bool,
    ) -> Result<(u32, bool), XmlError> {
        let bytes = source.as_bytes();
        let len = bytes.len();
        if self.stack.is_empty() && self.seen_root {
            return Err(self.syntax(source, tag_start, self.pos, "multiple root elements"));
        }
        if self.stack.len() >= self.limits.max_depth {
            return Err(XmlError::Depth(self.limits.max_depth));
        }

        let mut pos = self.pos;
        let name_start = pos;
        let mut name_colon: Option<usize> = None;
        while pos < len {
            let b = bytes[pos];
            if b <= b'>' {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
                    break;
                }
                if b == b':' && name_colon.is_none() {
                    name_colon = Some(pos);
                } else if b == b'<' {
                    self.pos = pos;
                    return Err(self.syntax(
                        source,
                        tag_start,
                        pos + 1,
                        "unexpected '<' in start tag",
                    ));
                }
            }
            pos += 1;
        }
        let name_end = pos;
        if name_end == name_start {
            self.pos = pos;
            return Err(self.syntax(source, tag_start, pos, "empty element name"));
        }

        let mut ns_decl_count = 0u32;
        let mut has_pending_attrs = false;
        let empty;

        if pos < len && bytes[pos] == b'>' {
            pos += 1;
            self.pos = pos;
            empty = false;
        } else if pos + 1 < len && bytes[pos] == b'/' && bytes[pos + 1] == b'>' {
            pos += 2;
            self.pos = pos;
            empty = true;
        } else {
            while pos < len && is_xml_ws_byte(bytes[pos]) {
                pos += 1;
            }
            if pos < len && bytes[pos] == b'>' {
                pos += 1;
                self.pos = pos;
                empty = false;
            } else if pos + 1 < len && bytes[pos] == b'/' && bytes[pos + 1] == b'>' {
                pos += 2;
                self.pos = pos;
                empty = true;
            } else {
                let is_root = !self.seen_root;
                self.pending_attrs.clear();
                self.attr_keys.clear();
                let mut large_attr_set: Option<HashSet<&str>> = None;

                loop {
                    while pos < len && is_xml_ws_byte(bytes[pos]) {
                        pos += 1;
                    }
                    if pos >= len {
                        self.pos = pos;
                        return Err(self.syntax(source, tag_start, len, "unclosed start tag"));
                    }
                    let b = bytes[pos];
                    if b == b'>' {
                        pos += 1;
                        self.pos = pos;
                        empty = false;
                        break;
                    }
                    if b == b'/' {
                        pos += 1;
                        if pos < len && bytes[pos] == b'>' {
                            pos += 1;
                            self.pos = pos;
                            empty = true;
                            break;
                        }
                        self.pos = pos;
                        return Err(self.syntax(source, tag_start, pos, "expected '>' after '/'"));
                    }

                    // Parse attribute name.
                    let key_start = pos;
                    while pos < len {
                        let kb = bytes[pos];
                        if kb <= b'>'
                            && matches!(
                                kb,
                                b' ' | b'\t' | b'\r' | b'\n' | b'=' | b'/' | b'>' | b'<'
                            )
                        {
                            break;
                        }
                        pos += 1;
                    }
                    let key_end = pos;
                    if key_end == key_start {
                        self.pos = pos;
                        return Err(self.syntax(source, tag_start, pos, "expected attribute name"));
                    }
                    let key_bytes = &bytes[key_start..key_end];
                    let is_xmlns = key_bytes.len() >= 5
                        && key_bytes[0] == b'x'
                        && &key_bytes[..5] == b"xmlns"
                        && (key_bytes.len() == 5 || key_bytes[5] == b':');

                    // Duplicate `xmlns` / `xmlns:*` declaration check. Non-xmlns attribute
                    // uniqueness is checked below after namespace resolution by `(ns_id, local_name)`.
                    if is_xmlns {
                        let key = &source[key_start..key_end];
                        if let Some(set) = &mut large_attr_set {
                            if !set.insert(key) {
                                self.pos = pos;
                                return Err(self.syntax(
                                    source,
                                    tag_start,
                                    key_end,
                                    format!("duplicated attribute {key}"),
                                ));
                            }
                        } else if self.attr_keys.len() < OWN_DUPLICATE_CHECK_MAX {
                            for &(ps, pe) in &self.attr_keys {
                                if bytes_eq_inline(&bytes[ps..pe], key_bytes) {
                                    self.pos = pos;
                                    return Err(self.syntax(
                                        source,
                                        tag_start,
                                        key_end,
                                        format!("duplicated attribute {key}"),
                                    ));
                                }
                            }
                            self.attr_keys.push((key_start, key_end));
                        } else {
                            let mut set = HashSet::with_capacity(self.attr_keys.len() * 2);
                            for &(ps, pe) in &self.attr_keys {
                                set.insert(&source[ps..pe]);
                            }
                            if !set.insert(key) {
                                self.pos = pos;
                                return Err(self.syntax(
                                    source,
                                    tag_start,
                                    key_end,
                                    format!("duplicated attribute {key}"),
                                ));
                            }
                            large_attr_set = Some(set);
                        }
                    }

                    // Skip whitespace, expect '=', skip whitespace, expect quote.
                    while pos < len && is_xml_ws_byte(bytes[pos]) {
                        pos += 1;
                    }
                    if pos >= len || bytes[pos] != b'=' {
                        self.pos = pos;
                        return Err(self.syntax(
                            source,
                            tag_start,
                            pos,
                            "expected '=' after attribute name",
                        ));
                    }
                    pos += 1;
                    while pos < len && is_xml_ws_byte(bytes[pos]) {
                        pos += 1;
                    }
                    if pos >= len {
                        self.pos = pos;
                        return Err(self.syntax(
                            source,
                            tag_start,
                            len,
                            "expected attribute value quote",
                        ));
                    }
                    let quote = bytes[pos];
                    if quote != b'"' && quote != b'\'' {
                        self.pos = pos;
                        return Err(self.syntax(
                            source,
                            tag_start,
                            pos,
                            "expected '\"' or '\\'' for attribute value",
                        ));
                    }
                    pos += 1;
                    let val_start = pos;
                    let mut has_amp = false;
                    while pos < len {
                        let vb = bytes[pos];
                        if vb <= b'<' {
                            if vb == quote {
                                break;
                            }
                            if vb == b'&' {
                                has_amp = true;
                            } else if vb == b'<' {
                                self.pos = pos;
                                return Err(self.syntax(
                                    source,
                                    tag_start,
                                    pos + 1,
                                    "unescaped '<' in attribute value",
                                ));
                            }
                        }
                        pos += 1;
                    }
                    if pos >= len {
                        self.pos = pos;
                        return Err(self.syntax(
                            source,
                            tag_start,
                            len,
                            "unclosed attribute value",
                        ));
                    }
                    let val_end = pos;
                    pos += 1; // skip closing quote

                    let (val_ref, val_len) = if !has_amp {
                        let vlen = val_end - val_start;
                        if vlen > self.limits.max_attr_bytes {
                            self.pos = pos;
                            return Err(XmlError::EntityBudget);
                        }
                        (TextRef::from_source(val_start, vlen), vlen)
                    } else {
                        self.pos = pos;
                        let dec_start = arena.decoded.len();
                        let raw = &source[val_start..val_end];
                        self.decode_entities_into(
                            source,
                            arena,
                            raw,
                            val_start,
                            false,
                            Some(self.limits.max_attr_bytes),
                        )?;
                        let dec_len = arena.decoded.len() - dec_start;
                        if arena.decoded.len() > MAX_INDEX {
                            return Err(XmlError::DomBudget);
                        }
                        if !materialize && !is_xmlns {
                            arena.decoded.truncate(dec_start);
                        }
                        (TextRef::from_decoded(dec_start, dec_len), dec_len)
                    };

                    if is_xmlns {
                        self.pos = pos;
                        if key_bytes.len() == 5 {
                            let uri = val_ref.resolve(source, &arena.decoded);
                            if uri == XML_NS_URI || uri == XMLNS_NS_URI {
                                return Err(self.syntax(
                                    source,
                                    tag_start,
                                    key_end,
                                    "reserved namespace URI cannot be bound to default namespace",
                                ));
                            }
                            let uri_id = self.intern_text_ref(source, arena, val_ref)?;
                            self.charge_dom(1, 0)?;
                            self.ns_bindings.push((0, uri_id));
                            ns_decl_count += 1;
                            if is_root {
                                arena.root_ns_decls.push((0, uri_id));
                            }
                        } else {
                            let prefix = &source[key_start + 6..key_end];
                            if prefix.is_empty() {
                                return Err(self.syntax(
                                    source,
                                    tag_start,
                                    key_end,
                                    "empty namespace prefix",
                                ));
                            }
                            let uri = val_ref.resolve(source, &arena.decoded);
                            if prefix == "xmlns" {
                                return Err(self.syntax(
                                    source,
                                    tag_start,
                                    key_end,
                                    "prefix 'xmlns' cannot be declared",
                                ));
                            }
                            if prefix == "xml" {
                                if uri != XML_NS_URI {
                                    return Err(self.syntax(
                                    source,
                                    tag_start,
                                    key_end,
                                    "prefix 'xml' can only be bound to http://www.w3.org/XML/1998/namespace",
                                ));
                                }
                            } else if uri == XML_NS_URI || uri == XMLNS_NS_URI {
                                return Err(self.syntax(
                                source,
                                tag_start,
                                key_end,
                                format!(
                                    "reserved namespace URI cannot be bound to prefix '{prefix}'"
                                ),
                            ));
                            }
                            let p_id = self.intern_charged(arena, prefix)?;
                            let uri_id = self.intern_text_ref(source, arena, val_ref)?;
                            self.charge_dom(1, 0)?;
                            self.ns_bindings.push((p_id, uri_id));
                            ns_decl_count += 1;
                            if is_root {
                                arena.root_ns_decls.push((p_id, uri_id));
                            }
                        }
                    } else {
                        self.charge_dom(1, key_bytes.len().saturating_add(val_len))?;
                        self.pending_attrs.push((key_start, key_end, val_ref));
                        has_pending_attrs = true;
                    }
                }
            }
        }

        if ns_decl_count > 0 {
            self.prefix_cache = (0, 0, 0, 0);
        }

        let (prefix_id, ns_id, local_ref, local_len) = match name_colon {
            Some(colon) => {
                let l_start = colon + 1;
                if l_start >= name_end {
                    return Err(self.syntax(
                        source,
                        tag_start,
                        name_end,
                        "empty element local name",
                    ));
                }
                let (p_id, n_id) =
                    self.resolve_prefix_slice(source, arena, tag_start, name_start, colon)?;
                let l_len = name_end - l_start;
                (p_id, n_id, TextRef::from_source(l_start, l_len), l_len)
            }
            None => {
                let n_id = self.resolve_default_ns();
                let l_len = name_end - name_start;
                (0, n_id, TextRef::from_source(name_start, l_len), l_len)
            }
        };
        self.charge_dom(1, ELEMENT_OVERHEAD_BYTES + local_len)?;

        // Resolve all attribute namespaces and verify `(ns_id, local_name)` uniqueness
        // in both stored and streamed/skipped subtrees.
        let attr_start = arena.attrs.len() as u32;
        let attr_len = if !has_pending_attrs {
            0
        } else if self.pending_attrs.len() == 1 {
            let (ks, ke, val_ref) = self.pending_attrs[0];
            let (a_ns, l_start, l_end) =
                self.resolve_attr_name(source, arena, tag_start, ks, ke)?;
            if materialize {
                arena.attrs.push(AttrEntry {
                    ns: a_ns,
                    local: TextRef::from_source(l_start, l_end - l_start),
                    val: val_ref,
                });
                1
            } else {
                0
            }
        } else {
            self.resolve_multi_attrs(source, arena, tag_start, materialize)?
        };

        let elem_id = if materialize {
            if arena.elems.len() >= MAX_INDEX {
                return Err(XmlError::DomBudget);
            }
            let id = arena.elems.len() as u32;
            arena.elems.push(ElemData {
                ns: ns_id,
                prefix: prefix_id,
                local: local_ref,
                attr_start,
                attr_len,
                raw_start: tag_start as u32,
                raw_end: self.pos as u32,
                first_child: NONE,
                next_sibling: NONE,
            });

            if let Some(parent) = self.stack.last_mut()
                && parent.elem_id != NONE
            {
                let last = parent.last_child;
                if last == NONE {
                    arena.elems[parent.elem_id as usize].first_child = id;
                } else if (last & TEXT_TAG) == 0 {
                    arena.elems[last as usize].next_sibling = id;
                } else {
                    arena.texts[(last & !TEXT_TAG) as usize].next_sibling = id;
                }
                parent.last_child = id;
                parent.last_is_text = false;
            }
            id
        } else {
            NONE
        };

        self.seen_root = true;
        if empty {
            if ns_decl_count > 0 {
                let new_len = self.ns_bindings.len() - ns_decl_count as usize;
                self.ns_bindings.truncate(new_len);
                self.prefix_cache = (0, 0, 0, 0);
            }
        } else {
            self.stack.push(OpenFrame {
                elem_id,
                raw_start: name_start,
                raw_end: name_end,
                last_child: NONE,
                last_is_text: false,
                ns_decl_count,
            });
        }
        Ok((elem_id, empty))
    }

    #[inline(always)]
    fn resolve_attr_name(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        ks: usize,
        ke: usize,
    ) -> Result<(SymId, usize, usize), XmlError> {
        let bytes = source.as_bytes();
        let mut p = ks;
        while p < ke {
            if bytes[p] == b':' {
                let l_start = p + 1;
                if l_start >= ke {
                    return Err(self.syntax(source, tag_start, ke, "empty attribute local name"));
                }
                let (_, n_id) = self.resolve_prefix_slice(source, arena, tag_start, ks, p)?;
                return Ok((n_id, l_start, ke));
            }
            p += 1;
        }
        Ok((0, ks, ke))
    }

    fn resolve_multi_attrs(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        materialize: bool,
    ) -> Result<u32, XmlError> {
        let bytes = source.as_bytes();
        self.resolved_attrs.clear();
        let mut large_resolved_set: Option<HashSet<(SymId, &[u8])>> = None;
        for i in 0..self.pending_attrs.len() {
            let (ks, ke, val_ref) = self.pending_attrs[i];
            let (a_ns, l_start, l_end) =
                self.resolve_attr_name(source, arena, tag_start, ks, ke)?;
            let local_bytes = &bytes[l_start..l_end];
            if let Some(set) = &mut large_resolved_set {
                if !set.insert((a_ns, local_bytes)) {
                    return Err(self.syntax(
                        source,
                        tag_start,
                        ke,
                        format!("duplicated attribute {}", &source[ks..ke]),
                    ));
                }
            } else if self.resolved_attrs.len() < OWN_DUPLICATE_CHECK_MAX {
                for &(p_ns, ps, pe, _) in &self.resolved_attrs {
                    if p_ns == a_ns && bytes_eq_inline(&bytes[ps..pe], local_bytes) {
                        return Err(self.syntax(
                            source,
                            tag_start,
                            ke,
                            format!("duplicated attribute {}", &source[ks..ke]),
                        ));
                    }
                }
            } else {
                let mut set = HashSet::with_capacity(self.resolved_attrs.len() * 2);
                for &(p_ns, ps, pe, _) in &self.resolved_attrs {
                    set.insert((p_ns, &bytes[ps..pe]));
                }
                if !set.insert((a_ns, local_bytes)) {
                    return Err(self.syntax(
                        source,
                        tag_start,
                        ke,
                        format!("duplicated attribute {}", &source[ks..ke]),
                    ));
                }
                large_resolved_set = Some(set);
            }
            self.resolved_attrs.push((a_ns, l_start, l_end, val_ref));
        }
        if materialize {
            let attr_len = self.resolved_attrs.len() as u32;
            for &(a_ns, l_start, l_end, val_ref) in &self.resolved_attrs {
                arena.attrs.push(AttrEntry {
                    ns: a_ns,
                    local: TextRef::from_source(l_start, l_end - l_start),
                    val: val_ref,
                });
            }
            Ok(attr_len)
        } else {
            Ok(0)
        }
    }

    fn parse_end_tag(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
    ) -> Result<u32, XmlError> {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut pos = self.pos + 1; // skip '/'

        // Fast path: closing tag name immediately matches top open frame followed by `>`.
        if let Some(open) = self.stack.last() {
            let raw_len = open.raw_end - open.raw_start;
            let close_pos = pos + raw_len;
            if close_pos < len
                && bytes[close_pos] == b'>'
                && bytes_eq_inline(&bytes[open.raw_start..open.raw_end], &bytes[pos..close_pos])
            {
                let end_pos = close_pos + 1;
                self.pos = end_pos;
                let elem_id = open.elem_id;
                if elem_id != NONE {
                    arena.elems[elem_id as usize].raw_end = end_pos as u32;
                }
                let ns_decl_count = open.ns_decl_count;
                self.stack.pop();
                if ns_decl_count > 0 {
                    let new_len = self.ns_bindings.len() - ns_decl_count as usize;
                    self.ns_bindings.truncate(new_len);
                    self.prefix_cache = (0, 0, 0, 0);
                }
                return Ok(elem_id);
            }
        }

        let name_start = pos;
        while pos < len && !matches!(bytes[pos], b' ' | b'\t' | b'\r' | b'\n' | b'>') {
            pos += 1;
        }
        let name_end = pos;
        while pos < len && is_xml_ws_byte(bytes[pos]) {
            pos += 1;
        }
        if pos >= len || bytes[pos] != b'>' {
            self.pos = pos;
            return Err(self.syntax(source, tag_start, pos, "unclosed end tag"));
        }
        pos += 1;
        self.pos = pos;

        if let Some(open) = self.stack.last()
            && bytes_eq_inline(
                &bytes[open.raw_start..open.raw_end],
                &bytes[name_start..name_end],
            )
        {
            let elem_id = open.elem_id;
            if elem_id != NONE {
                arena.elems[elem_id as usize].raw_end = pos as u32;
            }
            let ns_decl_count = open.ns_decl_count;
            self.stack.pop();
            if ns_decl_count > 0 {
                let new_len = self.ns_bindings.len() - ns_decl_count as usize;
                self.ns_bindings.truncate(new_len);
                self.prefix_cache = (0, 0, 0, 0);
            }
            return Ok(elem_id);
        }
        let raw_end = &source[name_start..name_end];
        Err(self.syntax(
            source,
            tag_start,
            self.pos,
            format!("Unexpected close tag {raw_end}"),
        ))
    }

    fn parse_text(
        &mut self,
        source: &str,
        arena: &mut Arena,
        materialize: bool,
    ) -> Result<(), XmlError> {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let start = self.pos;
        let mut pos = start;
        let mut needs_decode = false;
        let (chunks, _) = bytes[pos..].as_chunks::<8>();
        for &chunk in chunks {
            let w = u64::from_ne_bytes(chunk);
            let m = swar_eq_mask(w, 0x3C3C_3C3C_3C3C_3C3C)
                | swar_eq_mask(w, 0x2626_2626_2626_2626)
                | swar_eq_mask(w, 0x0D0D_0D0D_0D0D_0D0D);
            if m != 0 {
                if cfg!(target_endian = "little") {
                    pos += (m.trailing_zeros() >> 3) as usize;
                }
                break;
            }
            pos += 8;
        }
        while pos < len {
            let b = bytes[pos];
            if b <= b'<' {
                if b == b'<' {
                    break;
                }
                if b == b'&' || b == b'\r' {
                    needs_decode = true;
                }
            }
            pos += 1;
        }
        self.pos = pos;
        let end = pos;
        if end == start {
            return Ok(());
        }
        if self.stack.is_empty() {
            if !is_xml_whitespace(&source[start..end]) {
                return Err(self.syntax(source, start, end, "character data outside root element"));
            }
            return Ok(());
        }

        let (span, text_len) = if !needs_decode {
            (TextRef::from_source(start, end - start), end - start)
        } else {
            let raw = &source[start..end];
            let dec_start = arena.decoded.len();
            self.decode_entities_into(source, arena, raw, start, true, None)?;
            let dec_len = arena.decoded.len() - dec_start;
            if arena.decoded.len() > MAX_INDEX {
                return Err(XmlError::DomBudget);
            }
            if !materialize {
                arena.decoded.truncate(dec_start);
            }
            (TextRef::from_decoded(dec_start, dec_len), dec_len)
        };
        if text_len > 0 {
            self.push_text_node(arena, span, text_len, materialize)?;
        }
        Ok(())
    }

    #[inline(always)]
    fn push_text_node(
        &mut self,
        arena: &mut Arena,
        span: TextRef,
        text_len: usize,
        materialize: bool,
    ) -> Result<(), XmlError> {
        let adding_node = self
            .stack
            .last()
            .map_or(1, |frame| usize::from(!frame.last_is_text));
        self.charge_dom(adding_node, text_len)?;
        if !materialize {
            if let Some(parent) = self.stack.last_mut() {
                parent.last_is_text = true;
            }
            return Ok(());
        }
        if arena.texts.len() >= MAX_INDEX {
            return Err(XmlError::DomBudget);
        }
        let t_id = arena.texts.len() as u32;
        arena.texts.push(TextData {
            span,
            next_sibling: NONE,
        });
        let node = t_id | TEXT_TAG;
        if let Some(parent) = self.stack.last_mut()
            && parent.elem_id != NONE
        {
            let last = parent.last_child;
            if last == NONE {
                arena.elems[parent.elem_id as usize].first_child = node;
            } else if (last & TEXT_TAG) == 0 {
                arena.elems[last as usize].next_sibling = node;
            } else {
                arena.texts[(last & !TEXT_TAG) as usize].next_sibling = node;
            }
            parent.last_child = node;
            parent.last_is_text = true;
        }
        Ok(())
    }

    fn decode_entities_into(
        &self,
        source: &str,
        arena: &mut Arena,
        raw: &str,
        base_offset: usize,
        normalize_cr: bool,
        max_out_bytes: Option<usize>,
    ) -> Result<(), XmlError> {
        let out_start = arena.decoded.len();
        let bytes = raw.as_bytes();
        let mut i = 0;
        let mut copy_start = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\r' && normalize_cr {
                if i > copy_start {
                    arena.decoded.push_str(&raw[copy_start..i]);
                }
                arena.decoded.push('\n');
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
                copy_start = i;
            } else if b == b'&' {
                if i > copy_start {
                    arena.decoded.push_str(&raw[copy_start..i]);
                }
                let amp_pos = i;
                let after = &raw[i + 1..];
                let Some(semi) = after.find(';') else {
                    return Err(self.syntax(
                        source,
                        base_offset + amp_pos,
                        base_offset + bytes.len(),
                        "unterminated entity reference",
                    ));
                };
                let name = &after[..semi];
                let ref_end = i + 1 + semi + 1;
                match name {
                    "amp" => arena.decoded.push('&'),
                    "lt" => arena.decoded.push('<'),
                    "gt" => arena.decoded.push('>'),
                    "quot" => arena.decoded.push('"'),
                    "apos" => arena.decoded.push('\''),
                    _ if name.starts_with('#') => {
                        let ch = parse_char_ref(&name[1..]).ok_or_else(|| {
                            self.syntax(
                                source,
                                base_offset + amp_pos,
                                base_offset + ref_end,
                                "invalid XML character reference",
                            )
                        })?;
                        arena.decoded.push(ch);
                    }
                    _ => {
                        return Err(self.unknown_entity(
                            source,
                            base_offset + amp_pos,
                            base_offset + ref_end,
                            name,
                        ));
                    }
                }
                if let Some(limit) = max_out_bytes
                    && arena.decoded.len() - out_start > limit
                {
                    return Err(XmlError::EntityBudget);
                }
                i = ref_end;
                copy_start = i;
            } else {
                i += 1;
            }
        }
        if copy_start < bytes.len() {
            arena.decoded.push_str(&raw[copy_start..]);
        }
        if let Some(limit) = max_out_bytes
            && arena.decoded.len() - out_start > limit
        {
            return Err(XmlError::EntityBudget);
        }
        Ok(())
    }
}

#[inline(always)]
fn bytes_eq_inline(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[inline(always)]
fn is_xml_ws_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

/// Checks whether an XML prolog before the root element contains `<!DOCTYPE`.
fn prolog_has_doctype(content: &str) -> bool {
    let bytes = content.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    while pos < len {
        while pos < len && is_xml_ws_byte(bytes[pos]) {
            pos += 1;
        }
        if pos + 1 >= len || bytes[pos] != b'<' {
            return false;
        }
        match bytes[pos + 1] {
            b'?' => {
                let Some(rel) = content[pos + 2..].find("?>") else {
                    return false;
                };
                pos += 4 + rel;
            }
            b'!' => {
                let rest = &bytes[pos + 1..];
                if rest.starts_with(b"!--") {
                    let Some(rel) = content[pos + 4..].find("-->") else {
                        return false;
                    };
                    pos += 7 + rel;
                } else {
                    return rest.starts_with(b"!DOCTYPE");
                }
            }
            _ => return false,
        }
    }
    false
}

#[inline]
fn is_xml_whitespace(text: &str) -> bool {
    text.bytes().all(is_xml_ws_byte)
}

fn parse_char_ref(body: &str) -> Option<char> {
    let parsed = if let Some(hex) = body.strip_prefix('x') {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16).ok()?
    } else {
        if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        body.parse::<u32>().ok()?
    };
    let ch = char::from_u32(parsed)?;
    is_valid_xml_char(ch).then_some(ch)
}

#[inline]
fn is_valid_xml_char(ch: char) -> bool {
    let cp = u32::from(ch);
    cp == 0x9
        || cp == 0xA
        || cp == 0xD
        || (0x20..=0xD7FF).contains(&cp)
        || (0xE000..=0xFFFD).contains(&cp)
        || (0x10000..=0x10FFFF).contains(&cp)
}

#[inline(always)]
fn swar_eq_mask(w: u64, splat: u64) -> u64 {
    let x = w ^ splat;
    x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080
}

/// Fast single-pass scan for XML 1.0 illegal characters in a valid UTF-8 string.
fn first_invalid_xml_char(text: &str) -> Option<(usize, char)> {
    scan_xml_chars(text, false).err()
}

/// Single-pass SWAR scan for XML 1.0 illegal characters, optionally also detecting
/// the `"pgSz"` substring in the same pass.
fn scan_xml_chars(text: &str, check_pgsz: bool) -> Result<bool, (usize, char)> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let (chunks, tail) = bytes.as_chunks::<8>();
    let mut has_pgsz = false;
    for (ci, &chunk) in chunks.iter().enumerate() {
        let w = u64::from_ne_bytes(chunk);
        // All 8 bytes are in `0x20..=0x7F` iff bit 7 is 0 both before and
        // after subtracting `0x20` per lane (no borrows cross lanes).
        if ((w | w.wrapping_sub(0x2020_2020_2020_2020)) & 0x8080_8080_8080_8080) != 0 {
            let base = ci * 8;
            for (j, &b) in chunk.iter().enumerate() {
                if b < 0x20 {
                    if !matches!(b, 0x09 | 0x0A | 0x0D) {
                        return Err((base + j, char::from(b)));
                    }
                } else if b == 0xEF
                    && let Some(found) = check_nonchar_ef(bytes, base + j)
                {
                    return Err(found);
                }
            }
        }
        if check_pgsz && !has_pgsz && swar_eq_mask(w, 0x7A7A_7A7A_7A7A_7A7A) != 0 {
            let base = ci * 8;
            for (j, &b) in chunk.iter().enumerate() {
                let idx = base + j;
                if b == b'z' && idx >= 3 && bytes[idx - 3..idx] == *b"pgS" {
                    has_pgsz = true;
                    break;
                }
            }
        }
    }
    let tail_start = len - tail.len();
    if let Some(found) = check_xml_char_slice(bytes, tail_start, len) {
        return Err(found);
    }
    if check_pgsz && !has_pgsz {
        for idx in tail_start..len {
            if bytes[idx] == b'z' && idx >= 3 && bytes[idx - 3..idx] == *b"pgS" {
                has_pgsz = true;
                break;
            }
        }
    }
    Ok(has_pgsz)
}

#[cold]
#[inline(never)]
fn check_nonchar_ef(bytes: &[u8], i: usize) -> Option<(usize, char)> {
    if i + 2 < bytes.len() && bytes[i + 1] == 0xBF && matches!(bytes[i + 2], 0xBE | 0xBF) {
        let ch = if bytes[i + 2] == 0xBE {
            '\u{FFFE}'
        } else {
            '\u{FFFF}'
        };
        return Some((i, ch));
    }
    None
}

#[cold]
#[inline(never)]
fn check_xml_char_slice(bytes: &[u8], mut i: usize, end: usize) -> Option<(usize, char)> {
    while i < end {
        let b = bytes[i];
        if b < 0x20 {
            if !matches!(b, 0x09 | 0x0A | 0x0D) {
                return Some((i, char::from(b)));
            }
        } else if b == 0xEF
            && let Some(found) = check_nonchar_ef(bytes, i)
        {
            return Some(found);
        }
        i += 1;
    }
    None
}

fn position(input: &str, byte_offset: usize) -> XmlPos {
    let prefix = &input[..input.floor_char_boundary(byte_offset.min(input.len()))];
    let mut pos = XmlPos {
        line: 1,
        column: 1,
        offset: 0,
    };
    for ch in prefix.chars() {
        pos.offset += 1;
        if ch == '\n' {
            pos.line += 1;
            pos.column = 1;
        } else {
            pos.column += 1;
        }
    }
    pos
}

fn syntax_at(input: &str, start: usize, end: usize, detail: impl Into<Text>) -> XmlError {
    XmlError::Syntax {
        start: position(input, start),
        end: position(input, end),
        detail: detail.into(),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    fn stream_xml(xml: &str) -> Result<bool, StreamError<()>> {
        stream_docx_body(
            xml.as_bytes().to_vec(),
            &XmlLimits::default(),
            false,
            |root, _arena, _| Ok((root.ns_id(), ())),
            |_child, _| Ok(()),
        )
    }

    #[test]
    fn rejects_undeclared_namespace_prefixes_on_elements_and_attributes() {
        let limits = XmlLimits::default();

        // Undeclared element prefix (stored).
        assert!(matches!(
            CompactDoc::parse_bytes(b"<u:root/>".to_vec(), &limits),
            Err(XmlError::Syntax { .. })
        ));

        // Undeclared attribute prefix (stored).
        assert!(matches!(
            CompactDoc::parse_bytes(b"<root u:attr=\"1\"/>".to_vec(), &limits),
            Err(XmlError::Syntax { .. })
        ));

        // Built-in `xml:` prefix is allowed without declaration.
        let doc = CompactDoc::parse_bytes(b"<root xml:space=\"preserve\"/>".to_vec(), &limits)
            .expect("built-in xml prefix");
        assert_eq!(doc.root().attr_ns_id(XML_NS_ID, "space"), Some("preserve"));

        // Undeclared prefixes inside skipped subtrees (outside `<w:body>`) are also rejected.
        let skipped_elem = format!(
            r#"<w:document xmlns:w="{W_NS}"><w:background><u:bad/></w:background><w:body/></w:document>"#
        );
        assert!(matches!(
            stream_xml(&skipped_elem),
            Err(StreamError::Xml(XmlError::Syntax { .. }))
        ));

        let skipped_attr = format!(
            r#"<w:document xmlns:w="{W_NS}"><w:background><w:child u:bad="1"/></w:background><w:body/></w:document>"#
        );
        assert!(matches!(
            stream_xml(&skipped_attr),
            Err(StreamError::Xml(XmlError::Syntax { .. }))
        ));
    }

    #[test]
    fn rejects_duplicate_resolved_attributes_in_stored_and_skipped_subtrees() {
        let limits = XmlLimits::default();

        // Two distinct prefixes bound to the same URI carrying the same local attribute name.
        let dup_stored =
            br#"<root xmlns:a="urn:same" xmlns:b="urn:same" a:k="1" b:k="2"/>"#.to_vec();
        assert!(matches!(
            CompactDoc::parse_bytes(dup_stored, &limits),
            Err(XmlError::Syntax { .. })
        ));

        // Same, with xmlns declarations appearing after the colliding attributes.
        let dup_late_ns =
            br#"<root a:k="1" b:k="2" xmlns:a="urn:same" xmlns:b="urn:same"/>"#.to_vec();
        assert!(matches!(
            CompactDoc::parse_bytes(dup_late_ns, &limits),
            Err(XmlError::Syntax { .. })
        ));

        // Same, inside a skipped non-body subtree of `stream_docx_body`.
        let dup_skipped = format!(
            r#"<w:document xmlns:w="{W_NS}"><w:background><w:child xmlns:a="urn:same" xmlns:b="urn:same" a:k="1" b:k="2"/></w:background><w:body/></w:document>"#
        );
        assert!(matches!(
            stream_xml(&dup_skipped),
            Err(StreamError::Xml(XmlError::Syntax { .. }))
        ));

        // Same local name in distinct namespaces (or unprefixed vs prefixed) is valid.
        let distinct =
            br#"<root xmlns="urn:same" xmlns:a="urn:same" xmlns:b="urn:other" k="0" a:k="1" b:k="2"/>"#
                .to_vec();
        assert!(CompactDoc::parse_bytes(distinct, &limits).is_ok());
    }

    #[test]
    fn doctype_fallback_enforces_namespace_and_duplicate_attribute_rules() {
        let limits = XmlLimits::default();

        // Undeclared element prefix after `<!DOCTYPE root>` must be rejected.
        assert!(matches!(
            CompactDoc::parse_bytes(b"<!DOCTYPE root><u:root/>".to_vec(), &limits),
            Err(XmlError::Syntax { .. })
        ));

        // Undeclared attribute prefix after `<!DOCTYPE root>` must be rejected.
        assert!(matches!(
            CompactDoc::parse_bytes(b"<!DOCTYPE root><root u:attr=\"1\"/>".to_vec(), &limits),
            Err(XmlError::Syntax { .. })
        ));

        // Duplicate expanded `(same-URI, same-local)` attributes after `<!DOCTYPE root>` must be rejected.
        assert!(matches!(
            CompactDoc::parse_bytes(
                br#"<!DOCTYPE root><root xmlns:a="urn:same" xmlns:b="urn:same" a:k="1" b:k="2"/>"#
                    .to_vec(),
                &limits,
            ),
            Err(XmlError::Syntax { .. })
        ));
        assert!(matches!(
            CompactDoc::parse_bytes(
                br#"<!DOCTYPE root><root a:k="1" b:k="2" xmlns:a="urn:same" xmlns:b="urn:same"/>"#
                    .to_vec(),
                &limits,
            ),
            Err(XmlError::Syntax { .. })
        ));

        // Built-in `xml:` prefix and distinct namespaces after `<!DOCTYPE root>` remain accepted.
        let valid = br#"<!DOCTYPE root><root xml:space="preserve" xmlns="urn:same" xmlns:a="urn:same" xmlns:b="urn:other" k="0" a:k="1" b:k="2"/>"#.to_vec();
        let doc = CompactDoc::parse_bytes(valid, &limits).expect("valid DOCTYPE document");
        assert_eq!(doc.root().attr_ns_id(XML_NS_ID, "space"), Some("preserve"));
    }

    #[test]
    fn enforces_reserved_xml_and_xmlns_namespace_binding_rules() {
        let limits = XmlLimits::default();
        let invalid_cases = [
            r#"<root xmlns:xml="urn:evil"/>"#,
            r#"<root xmlns:xml=""/>"#,
            r#"<root xmlns:xml="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns="http://www.w3.org/XML/1998/namespace"/>"#,
            r#"<root xmlns="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:a="http://www.w3.org/XML/1998/namespace"/>"#,
            r#"<root xmlns:a="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:xmlns="http://www.w3.org/2000/xmlns/"/>"#,
            r#"<root xmlns:xmlns="urn:evil"/>"#,
            r#"<root xmlns:xmlns=""/>"#,
        ];

        for sample in invalid_cases {
            assert!(
                matches!(
                    CompactDoc::parse_bytes(sample.as_bytes().to_vec(), &limits),
                    Err(XmlError::Syntax { .. })
                ),
                "expected syntax error in CompactDoc for {sample}"
            );
            let with_doctype = format!("<!DOCTYPE root>{sample}");
            assert!(
                matches!(
                    CompactDoc::parse_bytes(with_doctype.into_bytes(), &limits),
                    Err(XmlError::Syntax { .. })
                ),
                "expected syntax error in DOCTYPE fallback for {sample}"
            );
            let skipped = format!(
                r#"<w:document xmlns:w="{W_NS}"><w:background>{sample}</w:background><w:body/></w:document>"#
            );
            assert!(
                matches!(
                    stream_xml(&skipped),
                    Err(StreamError::Xml(XmlError::Syntax { .. }))
                ),
                "expected syntax error in streamed skipped subtree for {sample}"
            );
        }

        // Explicitly declaring `xmlns:xml` to its W3C-defined URI is valid.
        let valid =
            br#"<root xmlns:xml="http://www.w3.org/XML/1998/namespace" xml:space="preserve"/>"#
                .to_vec();
        let doc = CompactDoc::parse_bytes(valid, &limits).expect("valid xmlns:xml binding");
        assert_eq!(doc.root().attr_ns_id(XML_NS_ID, "space"), Some("preserve"));
    }
}
