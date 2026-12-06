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
pub(crate) const MAX_INDEX: usize = (1 << 31) - 1;
const ATTR_LEN_MASK: u32 = 0x00FF_FFFF;
const KNOWN_TAG_SHIFT: u32 = 24;
const KNOWN_TAG_MASK: u32 = 0x7F;
const XML_SPACE_PRESERVE_BIT: u32 = 1 << 31;
const ELEMENT_OVERHEAD_BYTES: usize = 64;
const OWN_DUPLICATE_CHECK_MAX: usize = 32;
const XML_NS_URI: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS_URI: &str = "http://www.w3.org/2000/xmlns/";

/// Compact classification of the hottest OOXML local element names, packed into
/// 7 bits of [`ElemData::attr_meta`] for O(1) integer dispatch without slice compares.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KnownTag {
    Other = 0,
    P,
    R,
    T,
    B,
    I,
    U,
    Br,
    Cr,
    Tr,
    Tc,
    Jc,
    PPr,
    RPr,
    Tbl,
    Tab,
    Ins,
    Del,
    Sdt,
    Ind,
    Sym,
    Ilvl,
    PBdr,
    Pict,
    TcPr,
    TrPr,
    PgSz,
    Body,
    NumPr,
    NumId,
    TblPr,
    Style,
    PgMar,
    PStyle,
    RStyle,
    RFonts,
    SectPr,
    MoveTo,
    Object,
    Strike,
    FldChar,
    DelText,
    Drawing,
    TblGrid,
    FramePr,
    DStrike,
    MoveFrom,
    SmartTag,
    Footnote,
    Endnote,
    Hyperlink,
    InstrText,
    FldSimple,
    CustomXml,
    SmallCaps,
    Caps,
    VertAlign,
    Highlight,
    SdtContent,
    SdtPr,
    BookmarkStart,
    CommentRangeStart,
    CommentRangeEnd,
    FootnoteReference,
    EndnoteReference,
    SoftHyphen,
    NoBreakHyphen,
    DelInstrText,
    OMath,
    OMathPara,
    AlternateContent,
    Choice,
    Fallback,
}

impl KnownTag {
    #[inline(always)]
    fn from_bits(bits: u8) -> Self {
        match bits {
            1 => Self::P,
            2 => Self::R,
            3 => Self::T,
            4 => Self::B,
            5 => Self::I,
            6 => Self::U,
            7 => Self::Br,
            8 => Self::Cr,
            9 => Self::Tr,
            10 => Self::Tc,
            11 => Self::Jc,
            12 => Self::PPr,
            13 => Self::RPr,
            14 => Self::Tbl,
            15 => Self::Tab,
            16 => Self::Ins,
            17 => Self::Del,
            18 => Self::Sdt,
            19 => Self::Ind,
            20 => Self::Sym,
            21 => Self::Ilvl,
            22 => Self::PBdr,
            23 => Self::Pict,
            24 => Self::TcPr,
            25 => Self::TrPr,
            26 => Self::PgSz,
            27 => Self::Body,
            28 => Self::NumPr,
            29 => Self::NumId,
            30 => Self::TblPr,
            31 => Self::Style,
            32 => Self::PgMar,
            33 => Self::PStyle,
            34 => Self::RStyle,
            35 => Self::RFonts,
            36 => Self::SectPr,
            37 => Self::MoveTo,
            38 => Self::Object,
            39 => Self::Strike,
            40 => Self::FldChar,
            41 => Self::DelText,
            42 => Self::Drawing,
            43 => Self::TblGrid,
            44 => Self::FramePr,
            45 => Self::DStrike,
            46 => Self::MoveFrom,
            47 => Self::SmartTag,
            48 => Self::Footnote,
            49 => Self::Endnote,
            50 => Self::Hyperlink,
            51 => Self::InstrText,
            52 => Self::FldSimple,
            53 => Self::CustomXml,
            54 => Self::SmallCaps,
            55 => Self::Caps,
            56 => Self::VertAlign,
            57 => Self::Highlight,
            58 => Self::SdtContent,
            59 => Self::SdtPr,
            60 => Self::BookmarkStart,
            61 => Self::CommentRangeStart,
            62 => Self::CommentRangeEnd,
            63 => Self::FootnoteReference,
            64 => Self::EndnoteReference,
            65 => Self::SoftHyphen,
            66 => Self::NoBreakHyphen,
            67 => Self::DelInstrText,
            68 => Self::OMath,
            69 => Self::OMathPara,
            70 => Self::AlternateContent,
            71 => Self::Choice,
            72 => Self::Fallback,
            _ => Self::Other,
        }
    }
}

/// Fast length-bucketed lookup for hot OOXML local element names using inline
/// integer/byte compares so `opt-level = "z"` never emits out-of-line `bcmp` calls.
#[inline(always)]
fn classify_local_tag(bytes: &[u8]) -> KnownTag {
    match bytes.len() {
        1 => match bytes[0] {
            b'r' => KnownTag::R,
            b't' => KnownTag::T,
            b'p' => KnownTag::P,
            b'b' => KnownTag::B,
            b'i' => KnownTag::I,
            b'u' => KnownTag::U,
            _ => KnownTag::Other,
        },
        2 => match u16::from_ne_bytes([bytes[0], bytes[1]]) {
            x if x == u16::from_ne_bytes(*b"br") => KnownTag::Br,
            x if x == u16::from_ne_bytes(*b"cr") => KnownTag::Cr,
            x if x == u16::from_ne_bytes(*b"tr") => KnownTag::Tr,
            x if x == u16::from_ne_bytes(*b"tc") => KnownTag::Tc,
            x if x == u16::from_ne_bytes(*b"jc") => KnownTag::Jc,
            _ => KnownTag::Other,
        },
        3 => match (bytes[0], bytes[1], bytes[2]) {
            (b'r', b'P', b'r') => KnownTag::RPr,
            (b'p', b'P', b'r') => KnownTag::PPr,
            (b't', b'b', b'l') => KnownTag::Tbl,
            (b't', b'a', b'b') => KnownTag::Tab,
            (b'i', b'n', b's') => KnownTag::Ins,
            (b'd', b'e', b'l') => KnownTag::Del,
            (b's', b'd', b't') => KnownTag::Sdt,
            (b'i', b'n', b'd') => KnownTag::Ind,
            (b's', b'y', b'm') => KnownTag::Sym,
            _ => KnownTag::Other,
        },
        4 => match u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) {
            x if x == u32::from_ne_bytes(*b"ilvl") => KnownTag::Ilvl,
            x if x == u32::from_ne_bytes(*b"pBdr") => KnownTag::PBdr,
            x if x == u32::from_ne_bytes(*b"pict") => KnownTag::Pict,
            x if x == u32::from_ne_bytes(*b"tcPr") => KnownTag::TcPr,
            x if x == u32::from_ne_bytes(*b"trPr") => KnownTag::TrPr,
            x if x == u32::from_ne_bytes(*b"pgSz") => KnownTag::PgSz,
            x if x == u32::from_ne_bytes(*b"body") => KnownTag::Body,
            x if x == u32::from_ne_bytes(*b"caps") => KnownTag::Caps,
            _ => KnownTag::Other,
        },
        5 => {
            let head = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            let tail = bytes[4];
            if head == u32::from_ne_bytes(*b"numP") && tail == b'r' {
                KnownTag::NumPr
            } else if head == u32::from_ne_bytes(*b"numI") && tail == b'd' {
                KnownTag::NumId
            } else if head == u32::from_ne_bytes(*b"oMat") && tail == b'h' {
                KnownTag::OMath
            } else if head == u32::from_ne_bytes(*b"tblP") && tail == b'r' {
                KnownTag::TblPr
            } else if head == u32::from_ne_bytes(*b"styl") && tail == b'e' {
                KnownTag::Style
            } else if head == u32::from_ne_bytes(*b"pgMa") && tail == b'r' {
                KnownTag::PgMar
            } else if head == u32::from_ne_bytes(*b"sdtP") && tail == b'r' {
                KnownTag::SdtPr
            } else {
                KnownTag::Other
            }
        }
        6 => {
            let head = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            let tail = u16::from_ne_bytes([bytes[4], bytes[5]]);
            if tail == u16::from_ne_bytes(*b"le") {
                if head == u32::from_ne_bytes(*b"rSty") {
                    KnownTag::RStyle
                } else if head == u32::from_ne_bytes(*b"pSty") {
                    KnownTag::PStyle
                } else {
                    KnownTag::Other
                }
            } else if head == u32::from_ne_bytes(*b"rFon") && tail == u16::from_ne_bytes(*b"ts") {
                KnownTag::RFonts
            } else if head == u32::from_ne_bytes(*b"sect") && tail == u16::from_ne_bytes(*b"Pr") {
                KnownTag::SectPr
            } else if head == u32::from_ne_bytes(*b"move") && tail == u16::from_ne_bytes(*b"To") {
                KnownTag::MoveTo
            } else if head == u32::from_ne_bytes(*b"obje") && tail == u16::from_ne_bytes(*b"ct") {
                KnownTag::Object
            } else if head == u32::from_ne_bytes(*b"stri") && tail == u16::from_ne_bytes(*b"ke") {
                KnownTag::Strike
            } else if head == u32::from_ne_bytes(*b"Choi") && tail == u16::from_ne_bytes(*b"ce") {
                KnownTag::Choice
            } else {
                KnownTag::Other
            }
        }
        _ => classify_local_tag_long(bytes),
    }
}

#[inline]
fn classify_local_tag_long(bytes: &[u8]) -> KnownTag {
    match bytes.len() {
        7 => match bytes {
            b"fldChar" => KnownTag::FldChar,
            b"delText" => KnownTag::DelText,
            b"drawing" => KnownTag::Drawing,
            b"tblGrid" => KnownTag::TblGrid,
            b"framePr" => KnownTag::FramePr,
            b"dstrike" => KnownTag::DStrike,
            b"endnote" => KnownTag::Endnote,
            _ => KnownTag::Other,
        },
        8 => match bytes {
            b"moveFrom" => KnownTag::MoveFrom,
            b"smartTag" => KnownTag::SmartTag,
            b"footnote" => KnownTag::Footnote,
            b"Fallback" => KnownTag::Fallback,
            _ => KnownTag::Other,
        },
        9 => match bytes {
            b"hyperlink" => KnownTag::Hyperlink,
            b"instrText" => KnownTag::InstrText,
            b"fldSimple" => KnownTag::FldSimple,
            b"oMathPara" => KnownTag::OMathPara,
            b"customXml" => KnownTag::CustomXml,
            b"smallCaps" => KnownTag::SmallCaps,
            b"vertAlign" => KnownTag::VertAlign,
            b"highlight" => KnownTag::Highlight,
            _ => KnownTag::Other,
        },
        10 => match bytes {
            b"sdtContent" => KnownTag::SdtContent,
            b"softHyphen" => KnownTag::SoftHyphen,
            _ => KnownTag::Other,
        },
        12 => match bytes {
            b"delInstrText" => KnownTag::DelInstrText,
            _ => KnownTag::Other,
        },
        13 => match bytes {
            b"bookmarkStart" => KnownTag::BookmarkStart,
            b"noBreakHyphen" => KnownTag::NoBreakHyphen,
            _ => KnownTag::Other,
        },
        15 => match bytes {
            b"commentRangeEnd" => KnownTag::CommentRangeEnd,
            _ => KnownTag::Other,
        },
        16 => match bytes {
            b"endnoteReference" => KnownTag::EndnoteReference,
            b"AlternateContent" => KnownTag::AlternateContent,
            _ => KnownTag::Other,
        },
        17 => match bytes {
            b"commentRangeStart" => KnownTag::CommentRangeStart,
            b"footnoteReference" => KnownTag::FootnoteReference,
            _ => KnownTag::Other,
        },
        _ => KnownTag::Other,
    }
}

#[inline(always)]
fn pack_attr_meta(attr_len: u32, tag: KnownTag, xml_space_preserve: bool) -> u32 {
    (attr_len & ATTR_LEN_MASK)
        | (u32::from(tag as u8) << KNOWN_TAG_SHIFT)
        | if xml_space_preserve {
            XML_SPACE_PRESERVE_BIT
        } else {
            0
        }
}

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
        let text = if self.len_and_src & DECODED_TAG == 0 {
            source
        } else {
            decoded
        };
        text.get(start..start + len).unwrap_or_default()
    }

    #[inline(always)]
    fn eq_str(self, source: &str, decoded: &str, target: &str) -> bool {
        let len = (self.len_and_src & !DECODED_TAG) as usize;
        if len != target.len() {
            return false;
        }
        self.eq_same_len(source, decoded, target.as_bytes())
    }

    #[inline(always)]
    fn eq_same_len_checked(self, source: &str, decoded: &str, target: &[u8]) -> bool {
        let len = (self.len_and_src & !DECODED_TAG) as usize;
        len == target.len() && self.eq_same_len(source, decoded, target)
    }

    #[inline(always)]
    fn eq_same_len(self, source: &str, decoded: &str, target: &[u8]) -> bool {
        let start = self.start as usize;
        let buf = if (self.len_and_src & DECODED_TAG) == 0 {
            source.as_bytes()
        } else {
            decoded.as_bytes()
        };
        buf.get(start..start + target.len())
            .is_some_and(|value| bytes_eq_inline(value, target))
    }
}

/// Interned string table for prefixes and namespace URIs.
/// Symbol `0` is always `""`; symbols `1..=16` are the fixed XML/OOXML constants.
#[derive(Clone)]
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
        self.spans
            .get(id as usize)
            .and_then(|&(start, len)| {
                let start = start as usize;
                self.buf.get(start..start + len as usize)
            })
            .unwrap_or_default()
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
    /// Low 24 bits: attribute count; bits 24..31: [`KnownTag`]; bit 31: `xml:space="preserve"` flag.
    attr_meta: u32,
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

    pub(crate) fn parse_owned(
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
            let known_tag = classify_local_tag(el.name.local.as_bytes());
            let id = arena.elems.len() as u32;
            arena.elems.push(ElemData {
                ns,
                prefix,
                local,
                attr_start,
                attr_meta: pack_attr_meta(attr_len, known_tag, false),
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

/// Streams a DOCX `word/document.xml` part, calling `on_root` on `<w:document>`,
/// `on_sect_pr` on the first direct `<w:sectPr>` child of `<w:body>` (lazily
/// before the first table or external-table body), and `on_body_child` once per
/// direct child element of the first `<w:body>` using a single reused compact arena.
///
/// Falls back to full [`CompactDoc::parse_bytes`] only when the input contains
/// an internal `<!DOCTYPE`.
pub fn stream_docx_body<S, E, FRoot, FSec, FChild>(
    bytes: Vec<u8>,
    limits: &XmlLimits,
    has_external_tables: bool,
    mut on_root: FRoot,
    mut on_sect_pr: FSec,
    mut on_body_child: FChild,
) -> Result<bool, StreamError<E>>
where
    FRoot: FnMut(ElemRef<'_>, &Arena) -> Result<(SymId, S), E>,
    FSec: FnMut(ElemRef<'_>, &mut S),
    FChild: FnMut(ElemRef<'_>, &mut S) -> Result<(), E>,
{
    let (source, start_offset) = decode_owned_utf8(bytes).map_err(StreamError::Xml)?;
    if source.len() > MAX_INDEX {
        return Err(StreamError::Xml(XmlError::DomBudget));
    }
    let content = &source[start_offset..];
    if let Some((idx, ch)) = first_invalid_xml_char(content) {
        return Err(StreamError::Xml(syntax_at(
            content,
            idx,
            idx + ch.len_utf8(),
            "invalid XML 1.0 character",
        )));
    }

    if prolog_has_doctype(content) {
        let doc =
            CompactDoc::parse_owned(source, start_offset, limits).map_err(StreamError::Xml)?;
        let root = doc.root();
        let (w_uri, mut user_state) = on_root(root, doc.arena()).map_err(StreamError::App)?;
        let body = root
            .elements()
            .find(|&c| w_uri != 0 && c.ns_id() == w_uri && c.local() == "body");
        let Some(body) = body else {
            return Ok(false);
        };
        if let Some(sect) = body
            .elements()
            .find(|&c| c.ns_id() == w_uri && c.known_tag() == KnownTag::SectPr)
        {
            on_sect_pr(sect, &mut user_state);
        }
        for child in body.elements() {
            on_body_child(child, &mut user_state).map_err(StreamError::App)?;
        }
        return Ok(true);
    }

    let mut arena = Arena::with_capacity(256, 256, 128);
    let mut state = ParserState::new(start_offset, *limits);
    state.stream_body(
        &source,
        &mut arena,
        has_external_tables,
        &mut on_root,
        &mut on_sect_pr,
        &mut on_body_child,
    )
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

    /// Returns the classified [`KnownTag`] of this element's local name.
    #[inline(always)]
    pub(crate) fn known_tag(self) -> KnownTag {
        KnownTag::from_bits(((self.data().attr_meta >> KNOWN_TAG_SHIFT) & KNOWN_TAG_MASK) as u8)
    }

    /// Returns `true` when this element carried compact `xml:space="preserve"`.
    #[inline(always)]
    fn has_xml_space_preserve(self) -> bool {
        (self.data().attr_meta & XML_SPACE_PRESERVE_BIT) != 0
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
        if ns_id == XML_NS_ID && self.has_xml_space_preserve() && local == "space" {
            return Some("preserve");
        }
        for a in self.attribute_data() {
            if a.ns == ns_id && a.local.eq_str(self.source, &self.arena.decoded, local) {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
        }
        None
    }

    /// Returns the value of the first attribute with matching local name and no namespace.
    #[inline]
    pub fn attr_unqualified(self, local: &str) -> Option<&'a str> {
        for a in self.attribute_data() {
            if a.ns == 0 && a.local.eq_str(self.source, &self.arena.decoded, local) {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
        }
        None
    }

    /// Returns the value of the first attribute with matching local name (ignoring namespace).
    #[inline]
    pub fn attr_local(self, local: &str) -> Option<&'a str> {
        if self.has_xml_space_preserve() && local == "space" {
            return Some("preserve");
        }
        for a in self.attribute_data() {
            if a.local.eq_str(self.source, &self.arena.decoded, local) {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
        }
        None
    }

    /// Fast WordprocessingML attribute lookup (`w:local` or unqualified fallback)
    /// with a zero-overhead single-attribute fast path.
    #[inline]
    pub(crate) fn attr_w(self, w_uri: SymId, local: &str) -> Option<&'a str> {
        let attrs = self.attribute_data();
        if attrs.len() == 1 {
            let a = &attrs[0];
            if ((a.ns == w_uri && w_uri != 0) || a.ns == 0)
                && a.local.eq_str(self.source, &self.arena.decoded, local)
            {
                return Some(a.val.resolve(self.source, &self.arena.decoded));
            }
            return None;
        }
        let mut fallback: Option<TextRef> = None;
        for a in attrs {
            if a.ns == w_uri && w_uri != 0 {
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

    /// Specialized hot lookup for `w:val` (or unqualified `val`), used tens of
    /// thousands of times on `<w:pStyle>`, `<w:rStyle>`, `<w:numId>`, `<w:ilvl>`, etc.
    #[inline(always)]
    pub(crate) fn attr_w_val(self, w_uri: SymId) -> Option<&'a str> {
        let attrs = self.attribute_data();
        if attrs.len() == 1 {
            let a = &attrs[0];
            if ((a.ns == w_uri && w_uri != 0) || a.ns == 0)
                && (a.local.len_and_src & !DECODED_TAG) == 3
            {
                let start = a.local.start as usize;
                let buf = if (a.local.len_and_src & DECODED_TAG) == 0 {
                    self.source.as_bytes()
                } else {
                    self.arena.decoded.as_bytes()
                };
                if start + 3 <= buf.len()
                    && buf[start] == b'v'
                    && buf[start + 1] == b'a'
                    && buf[start + 2] == b'l'
                {
                    return Some(a.val.resolve(self.source, &self.arena.decoded));
                }
            }
            return None;
        }
        self.attr_w(w_uri, "val")
    }

    #[inline(always)]
    fn attribute_data(self) -> &'a [AttrEntry] {
        let d = self.data();
        let start = d.attr_start as usize;
        let len = (d.attr_meta & ATTR_LEN_MASK) as usize;
        self.arena.attrs.get(start..start + len).unwrap_or_default()
    }

    /// Iterates `(local_name, value)` pairs for all attributes on this element.
    #[inline(always)]
    pub fn attrs_local(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let source = self.source;
        let decoded = self.arena.decoded.as_str();
        let xml_space = self
            .has_xml_space_preserve()
            .then_some(("space", "preserve"));
        xml_space
            .into_iter()
            .chain(self.attribute_data().iter().map(move |a| {
                (
                    a.local.resolve(source, decoded),
                    a.val.resolve(source, decoded),
                )
            }))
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
    #[inline(always)]
    pub fn text_cow(self) -> Cow<'a, str> {
        let first = self.data().first_child;
        if first == NONE {
            return Cow::Borrowed("");
        }
        if (first & TEXT_TAG) != 0 {
            let td = &self.arena.texts.as_slice()[(first & !TEXT_TAG) as usize];
            if td.next_sibling == NONE {
                return Cow::Borrowed(td.span.resolve(self.source, &self.arena.decoded));
            }
        }
        self.text_cow_slow()
    }

    #[cold]
    #[inline(never)]
    fn text_cow_slow(self) -> Cow<'a, str> {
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

pub(crate) fn decode_owned_utf8(bytes: Vec<u8>) -> Result<(String, usize), XmlError> {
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
    /// Dedicated fast cache for the ubiquitous `"w"` prefix: `(prefix_id, uri_id)`.
    w_binding: (SymId, SymId),
    /// Single-entry raw byte-slice prefix cache for other prefixes: `(start, end, prefix_id, uri_id)`.
    prefix_cache: (usize, usize, SymId, SymId),
    /// Reusable per-start-tag attribute staging buffer: `(key_start, key_end, key_colon, val_ref)`.
    pending_attrs: Vec<(usize, usize, usize, TextRef)>,
    /// Reusable per-start-tag resolved attribute buffer: `(ns_id, local_start, local_end, val_ref)`.
    resolved_attrs: Vec<(SymId, usize, usize, TextRef)>,
    /// Reusable per-start-tag `xmlns` declaration name spans for duplicate checking.
    attr_keys: Vec<(usize, usize)>,
    seen_root: bool,
    saw_tbl: bool,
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
            w_binding: (0, 0),
            prefix_cache: (0, 0, 0, 0),
            pending_attrs: Vec::with_capacity(16),
            resolved_attrs: Vec::with_capacity(16),
            attr_keys: Vec::with_capacity(16),
            seen_root: false,
            saw_tbl: false,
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
        let bytes = source.as_bytes();
        let Some(prefix) = bytes.get(start..end).filter(|p| !p.is_empty()) else {
            return Err(self.syntax(source, tag_start, end, "empty namespace prefix"));
        };
        // Fast path for `"w"` prefix without evicting `r:`/`m:` from `prefix_cache`.
        if prefix.len() == 1 && prefix[0] == b'w' && self.w_binding.0 != 0 {
            return Ok(self.w_binding);
        }
        // Fast path for built-in `xml:` prefix (e.g. `xml:space="preserve"` on every `<w:t>`)
        // without evicting the active element prefix from `prefix_cache`.
        if prefix == b"xml" {
            return Ok((XML_PREFIX_ID, XML_NS_ID));
        }
        let (cs, ce, cp, cu) = self.prefix_cache;
        if cp != 0
            && (ce - cs) == prefix.len()
            && bytes
                .get(cs..ce)
                .is_some_and(|cached| bytes_eq_inline(cached, prefix))
        {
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
        let prefix = source
            .get(start..end)
            .ok_or_else(|| self.syntax(source, tag_start, end, "invalid namespace prefix"))?;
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
        if prefix == "w" {
            self.w_binding = (p_id, uri);
        } else {
            self.prefix_cache = (start, end, p_id, uri);
        }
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

    fn stream_body<S, E, FRoot, FSec, FChild>(
        &mut self,
        source: &str,
        arena: &mut Arena,
        has_external_tables: bool,
        on_root: &mut FRoot,
        on_sect_pr: &mut FSec,
        on_body_child: &mut FChild,
    ) -> Result<bool, StreamError<E>>
    where
        FRoot: FnMut(ElemRef<'_>, &Arena) -> Result<(SymId, S), E>,
        FSec: FnMut(ElemRef<'_>, &mut S),
        FChild: FnMut(ElemRef<'_>, &mut S) -> Result<(), E>,
    {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut w_uri: SymId = 0;
        let mut user_state: Option<S> = None;
        let mut found_body = false;
        let mut in_body = false;
        let mut sect_pr_resolved = false;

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
                                && let Some(st) = user_state.as_mut()
                            {
                                let el = ElemRef {
                                    source,
                                    arena,
                                    id: closed_elem,
                                };
                                if !sect_pr_resolved {
                                    if el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr {
                                        on_sect_pr(el, st);
                                        sect_pr_resolved = true;
                                    } else if self.saw_tbl {
                                        self.resolve_first_direct_sect_pr(
                                            source, arena, w_uri, on_sect_pr, st,
                                        );
                                        sect_pr_resolved = true;
                                    }
                                }
                                on_body_child(el, st).map_err(StreamError::App)?;
                                arena.clear_nodes();
                                self.saw_tbl = false;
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
                            let (w, st) = on_root(root_ref, arena).map_err(StreamError::App)?;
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
                                if in_body
                                    && has_external_tables
                                    && !sect_pr_resolved
                                    && let Some(st) = user_state.as_mut()
                                {
                                    self.resolve_first_direct_sect_pr(
                                        source, arena, w_uri, on_sect_pr, st,
                                    );
                                    sect_pr_resolved = true;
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
                                && let Some(st) = user_state.as_mut()
                            {
                                let el = ElemRef {
                                    source,
                                    arena,
                                    id: elem_id,
                                };
                                if !sect_pr_resolved {
                                    if el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr {
                                        on_sect_pr(el, st);
                                        sect_pr_resolved = true;
                                    } else if self.saw_tbl {
                                        self.resolve_first_direct_sect_pr(
                                            source, arena, w_uri, on_sect_pr, st,
                                        );
                                        sect_pr_resolved = true;
                                    }
                                }
                                on_body_child(el, st).map_err(StreamError::App)?;
                                arena.clear_nodes();
                                self.saw_tbl = false;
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

    /// Cold lookahead inside `<w:body>` to locate and materialize only the first
    /// direct `<w:sectPr>` child when a table (or external note/comment table)
    /// needs page width before `<w:sectPr>` is reached by streaming.
    #[cold]
    #[inline(never)]
    fn resolve_first_direct_sect_pr<S, FSec>(
        &self,
        source: &str,
        arena: &Arena,
        w_uri: SymId,
        on_sect_pr: &mut FSec,
        st: &mut S,
    ) where
        FSec: FnMut(ElemRef<'_>, &mut S),
    {
        if w_uri == 0 || self.stack.len() < 2 {
            return;
        }
        let mut scratch = Arena {
            decoded: String::new(),
            pool: arena.pool.clone(),
            elems: Vec::with_capacity(16),
            attrs: Vec::with_capacity(16),
            texts: Vec::new(),
            root_ns_decls: Vec::new(),
        };
        let mut look = ParserState::new(self.content_start, self.limits);
        look.pos = self.pos;
        look.ns_bindings = self.ns_bindings.clone();
        look.w_binding = self.w_binding;
        look.seen_root = true;
        for frame in &self.stack[..2] {
            look.stack.push(OpenFrame {
                elem_id: NONE,
                raw_start: frame.raw_start,
                raw_end: frame.raw_end,
                last_child: NONE,
                last_is_text: false,
                ns_decl_count: 0,
            });
        }
        let bytes = source.as_bytes();
        let len = bytes.len();
        while look.pos < len {
            if bytes[look.pos] == b'<' {
                let tag_start = look.pos;
                look.pos += 1;
                if look.pos >= len {
                    return;
                }
                match bytes[look.pos] {
                    b'/' => {
                        let closed_depth = look.stack.len();
                        let Ok(closed_elem) = look.parse_end_tag(source, &mut scratch, tag_start)
                        else {
                            return;
                        };
                        if closed_depth == 2 {
                            return;
                        }
                        if closed_depth == 3 && closed_elem != NONE {
                            let el = ElemRef {
                                source,
                                arena: &scratch,
                                id: closed_elem,
                            };
                            if el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr {
                                on_sect_pr(el, st);
                                return;
                            }
                            scratch.clear_nodes();
                        }
                    }
                    b'?' => {
                        if look.parse_pi(source, tag_start).is_err() {
                            return;
                        }
                    }
                    b'!' => {
                        let mat = look.stack.len() >= 3 && look.stack[2].elem_id != NONE;
                        if look
                            .parse_bang(source, &mut scratch, tag_start, mat)
                            .ok()
                            .flatten()
                            .is_some()
                        {
                            return;
                        }
                    }
                    _ => {
                        let depth_before = look.stack.len();
                        let materialize = if depth_before == 2 {
                            tag_name_ends_with_sect_pr(bytes, look.pos)
                        } else {
                            depth_before > 2 && look.stack[2].elem_id != NONE
                        };
                        let Ok((elem_id, empty)) =
                            look.parse_start_tag(source, &mut scratch, tag_start, materialize)
                        else {
                            return;
                        };
                        if depth_before == 2 && materialize && elem_id != NONE {
                            let el = ElemRef {
                                source,
                                arena: &scratch,
                                id: elem_id,
                            };
                            let is_match =
                                el.ns_id() == w_uri && el.known_tag() == KnownTag::SectPr;
                            if empty {
                                if is_match {
                                    on_sect_pr(el, st);
                                    return;
                                }
                                scratch.clear_nodes();
                            } else if !is_match {
                                scratch.clear_nodes();
                                if let Some(top) = look.stack.last_mut() {
                                    top.elem_id = NONE;
                                    top.last_child = NONE;
                                }
                            }
                        }
                    }
                }
            } else {
                let mat = look.stack.len() >= 3 && look.stack[2].elem_id != NONE;
                if look.parse_text(source, &mut scratch, mat).is_err() {
                    return;
                }
            }
        }
    }

    fn parse_pi(&mut self, source: &str, tag_start: usize) -> Result<(), XmlError> {
        self.pos += 1; // skip '?'
        let Some(rel) = source.get(self.pos..).and_then(|rest| rest.find("?>")) else {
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
        let rest = source.get(self.pos..).unwrap_or_default();
        if let Some(body_rest) = rest.strip_prefix("!--") {
            self.pos += 3;
            let body_start = self.pos;
            let Some((body, _)) = body_rest.split_once("-->") else {
                return Err(self.syntax(source, tag_start, source.len(), "unclosed comment"));
            };
            let rel_end = body.len();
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
        if let Some(data_rest) = rest.strip_prefix("![CDATA[") {
            self.pos += 8;
            let data_start = self.pos;
            let Some((data, _)) = data_rest.split_once("]]>") else {
                return Err(self.syntax(source, tag_start, source.len(), "unclosed CDATA section"));
            };
            let data_len = data.len();
            self.pos = data_start + data_len + 3;
            if self.stack.is_empty() {
                if !is_xml_whitespace(data) {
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
        if rest.starts_with("!DOCTYPE") {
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
        if pos + 2 < len && bytes[pos] == b'w' && bytes[pos + 1] == b':' {
            name_colon = Some(pos + 1);
            pos += 2;
            while pos < len {
                let b = bytes[pos];
                if b <= b'>' {
                    if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>') {
                        break;
                    }
                    if b == b'<' {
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
        } else {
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
        }
        let name_end = pos;
        if name_end == name_start {
            self.pos = pos;
            return Err(self.syntax(source, tag_start, pos, "empty element name"));
        }

        let mut ns_decl_count = 0u32;
        let mut has_pending_attrs = false;
        let mut xml_space_preserve = false;
        // Fast path for a single `w:val="..."` attribute: `(local_start, val_start, val_len)`.
        let mut inline_w_val: Option<(usize, usize, usize)> = None;
        let empty;

        if pos < len && bytes[pos] == b'>' {
            pos += 1;
            self.pos = pos;
            empty = false;
        } else if pos + 1 < len && bytes[pos] == b'/' && bytes[pos + 1] == b'>' {
            pos += 2;
            self.pos = pos;
            empty = true;
        } else if self.limits.max_attr_bytes >= 8
            && let Some((after_pos, is_empty)) = match_xml_space_preserve(bytes, pos)
        {
            self.charge_dom(1, 9 + 8)?;
            self.pos = after_pos;
            xml_space_preserve = true;
            empty = is_empty;
        } else if self.w_binding.1 != 0
            && let Some((after_pos, is_empty, local_start, val_start, val_len)) =
                match_single_w_val(bytes, pos, self.limits.max_attr_bytes)
        {
            self.charge_dom(1, 5 + val_len)?;
            self.pos = after_pos;
            inline_w_val = Some((local_start, val_start, val_len));
            empty = is_empty;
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
                let (is_empty, decls, pending) =
                    self.parse_general_attrs(source, arena, tag_start, pos, materialize)?;
                empty = is_empty;
                ns_decl_count = decls;
                has_pending_attrs = pending;
            }
        }

        if ns_decl_count > 0 {
            self.w_binding = (0, 0);
            self.prefix_cache = (0, 0, 0, 0);
        }

        let (prefix_id, ns_id, local_start, local_len) = match name_colon {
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
                let (p_id, n_id) = if colon == name_start + 1
                    && bytes[name_start] == b'w'
                    && self.w_binding.0 != 0
                {
                    self.w_binding
                } else {
                    self.resolve_prefix_slice(source, arena, tag_start, name_start, colon)?
                };
                (p_id, n_id, l_start, name_end - l_start)
            }
            None => {
                let n_id = self.resolve_default_ns();
                (0, n_id, name_start, name_end - name_start)
            }
        };
        let local_ref = TextRef::from_source(local_start, local_len);
        self.charge_dom(1, ELEMENT_OVERHEAD_BYTES + local_len)?;

        // Resolve all attribute namespaces and verify `(ns_id, local_name)` uniqueness
        // in both stored and streamed/skipped subtrees.
        let attr_start = arena.attrs.len() as u32;
        let attr_len = if let Some((l_start, val_start, val_len)) = inline_w_val {
            if materialize {
                arena.attrs.push(AttrEntry {
                    ns: self.w_binding.1,
                    local: TextRef::from_source(l_start, 3),
                    val: TextRef::from_source(val_start, val_len),
                });
                1
            } else {
                0
            }
        } else if !has_pending_attrs {
            0
        } else if self.pending_attrs.len() == 1 {
            let (ks, ke, kc, val_ref) = self.pending_attrs[0];
            let (a_ns, l_start, l_end) =
                self.resolve_attr_name_colon(source, arena, tag_start, ks, ke, kc)?;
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
        } else if self.pending_attrs.len() <= 4 && materialize {
            self.resolve_small_attrs(source, arena, tag_start, attr_start as usize)?
        } else {
            self.resolve_multi_attrs(source, arena, tag_start, materialize)?
        };

        let (elem_id, known_tag) = if materialize {
            if arena.elems.len() >= MAX_INDEX || attr_len > ATTR_LEN_MASK {
                return Err(XmlError::DomBudget);
            }
            let known_tag = classify_local_tag(&bytes[local_start..local_start + local_len]);
            if known_tag == KnownTag::Tbl {
                self.saw_tbl = true;
            }
            let id = arena.elems.len() as u32;
            arena.elems.push(ElemData {
                ns: ns_id,
                prefix: prefix_id,
                local: local_ref,
                attr_start,
                attr_meta: pack_attr_meta(attr_len, known_tag, xml_space_preserve),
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
            (id, known_tag)
        } else {
            (NONE, KnownTag::Other)
        };

        self.seen_root = true;
        if empty {
            if ns_decl_count > 0 {
                let new_len = self.ns_bindings.len() - ns_decl_count as usize;
                self.ns_bindings.truncate(new_len);
                self.w_binding = (0, 0);
                self.prefix_cache = (0, 0, 0, 0);
            }
        } else if materialize
            && ns_decl_count == 0
            && known_tag == KnownTag::R
            && name_colon == Some(name_start + 1)
            && bytes[name_start] == b'w'
            && self.stack.len() + 1 < self.limits.max_depth
            && self.limits.max_attr_bytes >= 8
            && let Some((t_tag_start, text_start, text_len, t_close_end, r_close_end)) =
                scan_fused_wr_wt_plain(bytes, self.pos)
        {
            // Fused `<w:r><w:t xml:space="preserve">PLAIN_TEXT</w:t></w:r>` fast path:
            // skips OpenFrame push/pop for `<w:r>`, `<w:t>` start tag parsing,
            // `</w:r>` end tag parsing, and two outer `stream_body` iterations.
            let add_nodes = 2 + usize::from(text_len > 0);
            let add_bytes = (9 + 8) + (ELEMENT_OVERHEAD_BYTES + 1) + text_len;
            self.charge_dom(add_nodes, add_bytes)?;
            if arena.elems.len() >= MAX_INDEX || arena.texts.len() >= MAX_INDEX {
                return Err(XmlError::DomBudget);
            }
            let first_child = if text_len > 0 {
                let t_id = arena.texts.len() as u32;
                arena.texts.push(TextData {
                    span: TextRef::from_source(text_start, text_len),
                    next_sibling: NONE,
                });
                t_id | TEXT_TAG
            } else {
                NONE
            };
            let t_elem_id = arena.elems.len() as u32;
            arena.elems.push(ElemData {
                ns: ns_id,
                prefix: prefix_id,
                local: TextRef::from_source(t_tag_start + 3, 1),
                attr_start: arena.attrs.len() as u32,
                attr_meta: pack_attr_meta(0, KnownTag::T, true),
                raw_start: t_tag_start as u32,
                raw_end: t_close_end as u32,
                first_child,
                next_sibling: NONE,
            });
            arena.elems[elem_id as usize].first_child = t_elem_id;
            arena.elems[elem_id as usize].raw_end = r_close_end as u32;
            self.pos = r_close_end;
            return Ok((elem_id, true));
        } else if materialize
            && ns_decl_count == 0
            && (known_tag == KnownTag::PPr || known_tag == KnownTag::RPr)
            && name_colon == Some(name_start + 1)
            && bytes[name_start] == b'w'
            && self.stack.len() + 1 < self.limits.max_depth
            && let Some((child_start, val_start, val_len, child_end, prop_close_end)) =
                scan_fused_style_prop(
                    bytes,
                    self.pos,
                    known_tag == KnownTag::PPr,
                    self.limits.max_attr_bytes,
                )
        {
            // Fused `<w:pPr><w:pStyle w:val="..."/></w:pPr>` and
            // `<w:rPr><w:rStyle w:val="..."/></w:rPr>` fast path.
            self.charge_dom(2, 5 + val_len + ELEMENT_OVERHEAD_BYTES + 6)?;
            if arena.elems.len() >= MAX_INDEX {
                return Err(XmlError::DomBudget);
            }
            let c_attr_start = arena.attrs.len() as u32;
            arena.attrs.push(AttrEntry {
                ns: ns_id,
                local: TextRef::from_source(child_start + 12, 3),
                val: TextRef::from_source(val_start, val_len),
            });
            let child_tag = if known_tag == KnownTag::PPr {
                KnownTag::PStyle
            } else {
                KnownTag::RStyle
            };
            let child_elem_id = arena.elems.len() as u32;
            arena.elems.push(ElemData {
                ns: ns_id,
                prefix: prefix_id,
                local: TextRef::from_source(child_start + 3, 6),
                attr_start: c_attr_start,
                attr_meta: pack_attr_meta(1, child_tag, false),
                raw_start: child_start as u32,
                raw_end: child_end as u32,
                first_child: NONE,
                next_sibling: NONE,
            });
            arena.elems[elem_id as usize].first_child = child_elem_id;
            arena.elems[elem_id as usize].raw_end = prop_close_end as u32;
            self.pos = prop_close_end;
            return Ok((elem_id, true));
        } else if materialize
            && ns_decl_count == 0
            && known_tag == KnownTag::T
            && name_colon == Some(name_start + 1)
            && bytes[name_start] == b'w'
            && let Some((text_start, text_len, close_end)) = scan_fused_wt_plain(bytes, self.pos)
        {
            // Fused `<w:t ...>PLAIN_TEXT</w:t>` fast path: avoids pushing/popping
            // an `OpenFrame` and skips two iterations of the outer parser loop.
            if text_len > 0 {
                self.charge_dom(1, text_len)?;
                if arena.texts.len() >= MAX_INDEX {
                    return Err(XmlError::DomBudget);
                }
                let t_id = arena.texts.len() as u32;
                arena.texts.push(TextData {
                    span: TextRef::from_source(text_start, text_len),
                    next_sibling: NONE,
                });
                arena.elems[elem_id as usize].first_child = t_id | TEXT_TAG;
            }
            arena.elems[elem_id as usize].raw_end = close_end as u32;
            self.pos = close_end;
            return Ok((elem_id, true));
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

    fn parse_general_attrs(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        mut pos: usize,
        materialize: bool,
    ) -> Result<(bool, u32, bool), XmlError> {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let is_root = !self.seen_root;
        let mut ns_decl_count = 0u32;
        let mut has_pending_attrs = false;
        self.pending_attrs.clear();
        self.attr_keys.clear();
        let mut large_attr_set: Option<HashSet<&str>> = None;

        let empty;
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

            // Parse attribute name, remembering the first `:` offset to avoid re-scanning.
            let key_start = pos;
            let mut key_colon = usize::MAX;
            while pos < len {
                let kb = bytes[pos];
                if kb <= b'>' {
                    if matches!(kb, b' ' | b'\t' | b'\r' | b'\n' | b'=' | b'/' | b'>' | b'<') {
                        break;
                    }
                    if kb == b':' && key_colon == usize::MAX {
                        key_colon = pos;
                    }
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
                return Err(self.syntax(source, tag_start, len, "expected attribute value quote"));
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
            // SWAR advance across long attribute values (URLs, tooltips, namespaces).
            if len - pos >= 8 {
                let q_splat = u64::from_ne_bytes([quote; 8]);
                let (chunks, _) = bytes[pos..].as_chunks::<8>();
                for &chunk in chunks {
                    let w = u64::from_ne_bytes(chunk);
                    let m = swar_eq_mask(w, q_splat)
                        | swar_eq_mask(w, 0x2626_2626_2626_2626)
                        | swar_eq_mask(w, 0x3C3C_3C3C_3C3C_3C3C);
                    if m != 0 {
                        if cfg!(target_endian = "little") {
                            pos += (m.trailing_zeros() >> 3) as usize;
                        }
                        break;
                    }
                    pos += 8;
                }
            }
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
                return Err(self.syntax(source, tag_start, len, "unclosed attribute value"));
            }
            let val_end = pos;
            pos += 1;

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
                            format!("reserved namespace URI cannot be bound to prefix '{prefix}'"),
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
                self.pending_attrs
                    .push((key_start, key_end, key_colon, val_ref));
                has_pending_attrs = true;
            }
        }
        Ok((empty, ns_decl_count, has_pending_attrs))
    }

    #[inline(always)]
    fn resolve_attr_name_colon(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        ks: usize,
        ke: usize,
        kc: usize,
    ) -> Result<(SymId, usize, usize), XmlError> {
        if kc == usize::MAX {
            return Ok((0, ks, ke));
        }
        let l_start = kc + 1;
        if l_start >= ke {
            return Err(self.syntax(source, tag_start, ke, "empty attribute local name"));
        }
        let (_, n_id) = self.resolve_prefix_slice(source, arena, tag_start, ks, kc)?;
        Ok((n_id, l_start, ke))
    }

    /// Fast direct resolution for elements with 2..=4 attributes: pushes straight
    /// into `arena.attrs` with a tiny linear duplicate check and zero `HashSet`.
    #[inline]
    fn resolve_small_attrs(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        attr_start: usize,
    ) -> Result<u32, XmlError> {
        let bytes = source.as_bytes();
        let count = self.pending_attrs.len();
        for i in 0..count {
            let (ks, ke, kc, val_ref) = self.pending_attrs[i];
            let (a_ns, l_start, l_end) =
                self.resolve_attr_name_colon(source, arena, tag_start, ks, ke, kc)?;
            let local_bytes = &bytes[l_start..l_end];
            for prev in &arena.attrs[attr_start..] {
                if prev.ns == a_ns
                    && prev
                        .local
                        .eq_same_len_checked(source, &arena.decoded, local_bytes)
                {
                    return Err(self.syntax(
                        source,
                        tag_start,
                        ke,
                        format!("duplicated attribute {}", &source[ks..ke]),
                    ));
                }
            }
            arena.attrs.push(AttrEntry {
                ns: a_ns,
                local: TextRef::from_source(l_start, l_end - l_start),
                val: val_ref,
            });
        }
        Ok(count as u32)
    }

    #[cold]
    #[inline(never)]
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
            let (ks, ke, kc, val_ref) = self.pending_attrs[i];
            let (a_ns, l_start, l_end) =
                self.resolve_attr_name_colon(source, arena, tag_start, ks, ke, kc)?;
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
        let pos = self.pos + 1; // skip '/'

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
                    self.w_binding = (0, 0);
                    self.prefix_cache = (0, 0, 0, 0);
                }
                return Ok(elem_id);
            }
        }
        self.parse_end_tag_slow(source, arena, tag_start, pos)
    }

    #[cold]
    #[inline(never)]
    fn parse_end_tag_slow(
        &mut self,
        source: &str,
        arena: &mut Arena,
        tag_start: usize,
        mut pos: usize,
    ) -> Result<u32, XmlError> {
        let bytes = source.as_bytes();
        let len = bytes.len();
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
                self.w_binding = (0, 0);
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
        if len - pos >= 8 && bytes[pos] != b'<' && bytes[pos + 1] != b'<' {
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
pub(crate) fn prolog_has_doctype(content: &str) -> bool {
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

pub(crate) fn parse_char_ref(body: &str) -> Option<char> {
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
fn load_u64_slice(slice: &[u8]) -> u64 {
    let arr: [u8; 8] = slice.try_into().unwrap_or([0; 8]);
    u64::from_ne_bytes(arr)
}

#[inline(always)]
fn match_xml_space_preserve(bytes: &[u8], pos: usize) -> Option<(usize, bool)> {
    const PREFIX_LEN: usize = 21; // b" xml:space=\"preserve\""
    let rest = bytes.get(pos..pos + PREFIX_LEN + 1)?;
    if load_u64_slice(&rest[..8]) == u64::from_ne_bytes(*b" xml:spa")
        && load_u64_slice(&rest[8..16]) == u64::from_ne_bytes(*b"ce=\"pres")
        && load_u64_slice(&rest[13..21]) == u64::from_ne_bytes(*b"reserve\"")
    {
        let after = pos + PREFIX_LEN;
        let next = rest[PREFIX_LEN];
        if next == b'>' {
            return Some((after + 1, false));
        }
        if next == b'/' && after + 1 < bytes.len() && bytes[after + 1] == b'>' {
            return Some((after + 2, true));
        }
        if next == b' '
            && after + 2 < bytes.len()
            && bytes[after + 1] == b'/'
            && bytes[after + 2] == b'>'
        {
            return Some((after + 3, true));
        }
    }
    None
}

#[inline(always)]
fn match_single_w_val(
    bytes: &[u8],
    pos: usize,
    max_attr_bytes: usize,
) -> Option<(usize, bool, usize, usize, usize)> {
    const PREFIX_LEN: usize = 8; // b" w:val=\""
    let len = bytes.len();
    let head = bytes.get(pos..pos + PREFIX_LEN)?;
    if load_u64_slice(head) != u64::from_ne_bytes(*b" w:val=\"") {
        return None;
    }
    let val_start = pos + PREFIX_LEN;
    let mut p = val_start;
    while p < len {
        let b = bytes[p];
        if b <= b'<' {
            if b == b'"' {
                let val_len = p - val_start;
                if val_len > max_attr_bytes {
                    return None;
                }
                let after = p + 1;
                if after < len {
                    let next = bytes[after];
                    if next == b'>' {
                        return Some((after + 1, false, pos + 3, val_start, val_len));
                    }
                    if next == b'/' && after + 1 < len && bytes[after + 1] == b'>' {
                        return Some((after + 2, true, pos + 3, val_start, val_len));
                    }
                    if next == b' '
                        && after + 2 < len
                        && bytes[after + 1] == b'/'
                        && bytes[after + 2] == b'>'
                    {
                        return Some((after + 3, true, pos + 3, val_start, val_len));
                    }
                }
                return None;
            }
            if b == b'&' || b == b'<' {
                return None;
            }
        }
        p += 1;
    }
    None
}

#[inline(always)]
fn swar_eq_mask(w: u64, splat: u64) -> u64 {
    let x = w ^ splat;
    x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080
}

#[inline(always)]
fn scan_fused_wt_plain(bytes: &[u8], start: usize) -> Option<(usize, usize, usize)> {
    let len = bytes.len();
    let mut pos = start;
    // Fast skip for 1-byte texts (like `" "` and `"."`) without SWAR setup.
    if let Some(short) = bytes.get(pos..pos + 7)
        && short[0] != b'<'
        && short[0] != b'&'
        && short[0] != b'\r'
        && short[1] == b'<'
        && short[2] == b'/'
        && short[3] == b'w'
        && short[4] == b':'
        && short[5] == b't'
        && short[6] == b'>'
    {
        return Some((start, 1, pos + 7));
    }
    if len.saturating_sub(pos) >= 8 && bytes[pos] != b'<' {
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
    }
    while pos < len {
        let b = bytes[pos];
        if b <= b'<' {
            if b == b'<' {
                if let Some(close) = bytes.get(pos..pos + 6)
                    && close[1] == b'/'
                    && close[2] == b'w'
                    && close[3] == b':'
                    && close[4] == b't'
                    && close[5] == b'>'
                {
                    return Some((start, pos - start, pos + 6));
                }
                return None;
            }
            if b == b'&' || b == b'\r' {
                return None;
            }
        }
        pos += 1;
    }
    None
}

#[inline(always)]
fn scan_fused_wr_wt_plain(bytes: &[u8], pos: usize) -> Option<(usize, usize, usize, usize, usize)> {
    const WT_OPEN_LEN: usize = 26; // b"<w:t xml:space=\"preserve\">"
    let head = bytes.get(pos..pos + WT_OPEN_LEN)?;
    if load_u64_slice(&head[..8]) != u64::from_ne_bytes(*b"<w:t xml")
        || load_u64_slice(&head[8..16]) != u64::from_ne_bytes(*b":space=\"")
        || load_u64_slice(&head[16..24]) != u64::from_ne_bytes(*b"preserve")
        || head[24] != b'"'
        || head[25] != b'>'
    {
        return None;
    }
    let (text_start, text_len, t_close_end) = scan_fused_wt_plain(bytes, pos + WT_OPEN_LEN)?;
    let r_close = bytes.get(t_close_end..t_close_end + 6)?;
    if r_close[0] == b'<'
        && r_close[1] == b'/'
        && r_close[2] == b'w'
        && r_close[3] == b':'
        && r_close[4] == b'r'
        && r_close[5] == b'>'
    {
        Some((pos, text_start, text_len, t_close_end, t_close_end + 6))
    } else {
        None
    }
}

#[inline(always)]
fn scan_fused_style_prop(
    bytes: &[u8],
    pos: usize,
    is_ppr: bool,
    max_attr_bytes: usize,
) -> Option<(usize, usize, usize, usize, usize)> {
    // Matches `<w:pStyle w:val="..." />` + `</w:pPr>` or `<w:rStyle w:val="..." />` + `</w:rPr>`.
    const OPEN_LEN: usize = 17;
    let head = bytes.get(pos..pos + OPEN_LEN)?;
    let expected_kind = if is_ppr { b'p' } else { b'r' };
    if head[0] != b'<'
        || head[1] != b'w'
        || head[2] != b':'
        || head[3] != expected_kind
        || load_u64_slice(&head[4..12]) != u64::from_ne_bytes(*b"Style w:")
        || head[12] != b'v'
        || head[13] != b'a'
        || head[14] != b'l'
        || head[15] != b'='
        || head[16] != b'"'
    {
        return None;
    }
    let val_start = pos + OPEN_LEN;
    let len = bytes.len();
    let mut p = val_start;
    while p < len {
        let b = bytes[p];
        if b <= b'<' {
            if b == b'"' {
                let val_len = p - val_start;
                if val_len > max_attr_bytes {
                    return None;
                }
                let after = p + 1;
                let child_end =
                    if after + 1 < len && bytes[after] == b'/' && bytes[after + 1] == b'>' {
                        after + 2
                    } else if after + 2 < len
                        && bytes[after] == b' '
                        && bytes[after + 1] == b'/'
                        && bytes[after + 2] == b'>'
                    {
                        after + 3
                    } else {
                        return None;
                    };
                let close = bytes.get(child_end..child_end + 8)?;
                let expected_close = if is_ppr {
                    u64::from_ne_bytes(*b"</w:pPr>")
                } else {
                    u64::from_ne_bytes(*b"</w:rPr>")
                };
                if load_u64_slice(close) == expected_close {
                    return Some((pos, val_start, val_len, child_end, child_end + 8));
                }
                return None;
            }
            if b == b'&' || b == b'<' {
                return None;
            }
        }
        p += 1;
    }
    None
}

#[cold]
#[inline(never)]
fn tag_name_ends_with_sect_pr(bytes: &[u8], start: usize) -> bool {
    let mut pos = start;
    let len = bytes.len();
    while pos < len
        && !matches!(
            bytes[pos],
            b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'<'
        )
    {
        pos += 1;
    }
    bytes[start..pos].ends_with(b"sectPr")
}

/// Fast single-pass 32-byte SWAR scan for XML 1.0 illegal characters in a valid UTF-8 string.
pub(crate) fn first_invalid_xml_char(text: &str) -> Option<(usize, char)> {
    const LO: u64 = 0x2020_2020_2020_2020;
    const HI: u64 = 0x8080_8080_8080_8080;

    let bytes = text.as_bytes();
    let len = bytes.len();
    let (words, tail) = bytes.as_chunks::<8>();
    let (quads, rem_words) = words.as_chunks::<4>();

    for (qi, &[c0, c1, c2, c3]) in quads.iter().enumerate() {
        let w0 = u64::from_ne_bytes(c0);
        let w1 = u64::from_ne_bytes(c1);
        let w2 = u64::from_ne_bytes(c2);
        let w3 = u64::from_ne_bytes(c3);
        let bad = ((w0 | w0.wrapping_sub(LO))
            | (w1 | w1.wrapping_sub(LO))
            | (w2 | w2.wrapping_sub(LO))
            | (w3 | w3.wrapping_sub(LO)))
            & HI;
        if bad != 0
            && let Err(found) = check_xml_quad(bytes, qi * 32, [c0, c1, c2, c3], [w0, w1, w2, w3])
        {
            return Some(found);
        }
    }

    let rem_start = quads.len() * 32;
    for (wi, &chunk) in rem_words.iter().enumerate() {
        let w = u64::from_ne_bytes(chunk);
        if ((w | w.wrapping_sub(LO)) & HI) != 0
            && let Err(found) = check_xml_word(bytes, rem_start + wi * 8, chunk)
        {
            return Some(found);
        }
    }

    let tail_start = len - tail.len();
    check_xml_char_slice(bytes, tail_start, len)
}

#[inline(never)]
fn check_xml_quad(
    bytes: &[u8],
    base: usize,
    chunks: [[u8; 8]; 4],
    words: [u64; 4],
) -> Result<(), (usize, char)> {
    const LO: u64 = 0x2020_2020_2020_2020;
    const HI: u64 = 0x8080_8080_8080_8080;
    for k in 0..4 {
        let w = words[k];
        if ((w | w.wrapping_sub(LO)) & HI) != 0 {
            check_xml_word(bytes, base + k * 8, chunks[k])?;
        }
    }
    Ok(())
}

#[inline(always)]
fn check_xml_word(bytes: &[u8], base: usize, chunk: [u8; 8]) -> Result<(), (usize, char)> {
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
    Ok(())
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
            |root, _arena| Ok((root.ns_id(), ())),
            |_sect, _| {},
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

    #[test]
    fn enforces_max_attr_bytes_on_xml_space_preserve_fast_paths() {
        let mut limits = XmlLimits {
            max_attr_bytes: 7,
            ..XmlLimits::default()
        };

        assert!(matches!(
            CompactDoc::parse_bytes(br#"<t xml:space="preserve"/>"#.to_vec(), &limits),
            Err(XmlError::EntityBudget)
        ));

        let fused = format!(
            r#"<w:document xmlns:w="{W_NS}"><w:body><w:p><w:r><w:t xml:space="preserve">hi</w:t></w:r></w:p></w:body></w:document>"#
        );
        assert!(matches!(
            CompactDoc::parse_bytes(fused.as_bytes().to_vec(), &limits),
            Err(XmlError::EntityBudget)
        ));

        limits.max_attr_bytes = 8;
        let doc = CompactDoc::parse_bytes(br#"<t xml:space="preserve"/>"#.to_vec(), &limits)
            .expect("exact 8-byte xml:space=preserve fits");
        assert_eq!(doc.root().attr_ns_id(XML_NS_ID, "space"), Some("preserve"));
    }
}
