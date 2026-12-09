use super::*;

/// Checks that every `BDC`/`BMC`/`EMC` sequence (including inline `/Span`
/// sequences), `q`/`Q` graphics state, and `BT`/`ET` text object in a content
/// stream is balanced, and that no painting or text operator occurs outside
/// marked content. Returns the number of top-level `/MCID` sequences.
pub(super) fn check_marked_content(stream: &str) -> usize {
    verify_content_stream(stream, false).len()
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum PdfVal {
    Name(String),
    Word(String),
    LitStr(String),
    HexStr(String),
    Arr(Vec<PdfVal>),
    Dict(Vec<(String, PdfVal)>),
}

impl PdfVal {
    pub(super) fn dict_get(&self, key: &str) -> Option<&PdfVal> {
        let PdfVal::Dict(entries) = self else {
            return None;
        };
        entries.iter().find_map(|(k, v)| (k == key).then_some(v))
    }

    pub(super) fn as_name(&self) -> Option<&str> {
        match self {
            PdfVal::Name(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_usize(&self) -> Option<usize> {
        match self {
            PdfVal::Word(s) => s.parse().ok(),
            _ => None,
        }
    }

    pub(super) fn as_u32(&self) -> Option<u32> {
        match self {
            PdfVal::Word(s) => s.parse().ok(),
            _ => None,
        }
    }

    pub(super) fn as_f64(&self) -> Option<f64> {
        match self {
            PdfVal::Word(s) => s.parse().ok(),
            _ => None,
        }
    }
}

struct PdfLexer<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PdfLexer<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn is_delim(b: u8) -> bool {
        matches!(
            b,
            b' ' | b'\t'
                | b'\r'
                | b'\n'
                | 0x0C
                | 0x00
                | b'('
                | b')'
                | b'<'
                | b'>'
                | b'['
                | b']'
                | b'{'
                | b'}'
                | b'/'
                | b'%'
        )
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' | 0x0C | 0x00 => self.pos += 1,
                b'%' => {
                    while self.pos < self.bytes.len()
                        && !matches!(self.bytes[self.pos], b'\n' | b'\r')
                    {
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn next_val(&mut self) -> Option<PdfVal> {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return None;
        }
        match self.bytes[self.pos] {
            b'<' if self.bytes.get(self.pos + 1) == Some(&b'<') => {
                self.pos += 2;
                let mut entries = Vec::new();
                loop {
                    self.skip_ws();
                    if self.pos + 1 < self.bytes.len()
                        && self.bytes[self.pos] == b'>'
                        && self.bytes[self.pos + 1] == b'>'
                    {
                        self.pos += 2;
                        break;
                    }
                    let Some(PdfVal::Name(key)) = self.next_val() else {
                        panic!("expected dict key near byte {}", self.pos);
                    };
                    let val = self.next_val().expect("expected dict value");
                    // Indirect reference `obj gen R` as a dict value: keep as
                    // `Arr([Word(obj), Word(gen), Word("R")])` when followed by `0 R`.
                    let val = self.maybe_indirect_ref(val);
                    entries.push((key, val));
                }
                Some(PdfVal::Dict(entries))
            }
            b'[' => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    if self.pos >= self.bytes.len() {
                        panic!("unclosed array");
                    }
                    if self.bytes[self.pos] == b']' {
                        self.pos += 1;
                        break;
                    }
                    let val = self.next_val().expect("array item");
                    items.push(val);
                }
                Some(PdfVal::Arr(items))
            }
            b'(' => {
                self.pos += 1;
                let start = self.pos;
                let mut depth = 1usize;
                while self.pos < self.bytes.len() && depth > 0 {
                    match self.bytes[self.pos] {
                        b'\\' => self.pos = (self.pos + 2).min(self.bytes.len()),
                        b'(' => {
                            depth += 1;
                            self.pos += 1;
                        }
                        b')' => {
                            depth -= 1;
                            self.pos += 1;
                        }
                        _ => self.pos += 1,
                    }
                }
                assert_eq!(depth, 0, "unclosed literal string");
                let inner = String::from_utf8_lossy(&self.bytes[start..self.pos - 1]).into_owned();
                Some(PdfVal::LitStr(inner))
            }
            b'<' => {
                self.pos += 1;
                let start = self.pos;
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'>' {
                    self.pos += 1;
                }
                assert!(self.pos < self.bytes.len(), "unclosed hex string");
                let hex = String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned();
                self.pos += 1;
                Some(PdfVal::HexStr(hex))
            }
            b'/' => {
                self.pos += 1;
                let start = self.pos;
                while self.pos < self.bytes.len() && !Self::is_delim(self.bytes[self.pos]) {
                    self.pos += 1;
                }
                let name = String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned();
                Some(PdfVal::Name(name))
            }
            _ => {
                let start = self.pos;
                while self.pos < self.bytes.len() && !Self::is_delim(self.bytes[self.pos]) {
                    self.pos += 1;
                }
                let word = String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned();
                Some(PdfVal::Word(word))
            }
        }
    }

    fn maybe_indirect_ref(&mut self, first: PdfVal) -> PdfVal {
        let PdfVal::Word(ref num) = first else {
            return first;
        };
        if num.parse::<u32>().is_err() {
            return first;
        }
        let saved = self.pos;
        if let Some(PdfVal::Word(generation)) = self.next_val()
            && generation.parse::<u32>().is_ok()
            && let Some(PdfVal::Word(r)) = self.next_val()
            && r == "R"
        {
            return PdfVal::Arr(vec![first, PdfVal::Word(generation), PdfVal::Word(r)]);
        }
        self.pos = saved;
        first
    }
}

pub(super) fn parse_pdf_values(input: &str) -> Vec<PdfVal> {
    let mut lexer = PdfLexer::new(input);
    let mut out = Vec::new();
    while let Some(val) = lexer.next_val() {
        out.push(val);
    }
    out
}

pub(super) fn pdf_ref_id(val: &PdfVal) -> Option<u32> {
    let PdfVal::Arr(items) = val else {
        return None;
    };
    if let [PdfVal::Word(obj), PdfVal::Word(generation), PdfVal::Word(r)] = items.as_slice()
        && generation == "0"
        && r == "R"
    {
        return obj.parse().ok();
    }
    None
}

fn verify_content_stream(stream: &str, raw_hex_check: bool) -> Vec<(String, usize)> {
    #[derive(Debug)]
    enum McEntry {
        Mcid,
        Artifact,
        InlineSpan,
    }
    let vals = parse_pdf_values(stream);
    let mut args: Vec<PdfVal> = Vec::new();
    let mut mc_stack: Vec<McEntry> = Vec::new();
    let mut gs_depth = 0usize;
    let mut in_text = false;
    let mut mcids: Vec<(String, usize)> = Vec::new();
    for val in vals {
        let is_op = match &val {
            PdfVal::Word(w) => {
                w.parse::<f64>().is_err() && !matches!(w.as_str(), "true" | "false" | "null")
            }
            _ => false,
        };
        if !is_op {
            args.push(val);
            continue;
        }
        let PdfVal::Word(op) = val else {
            unreachable!()
        };
        match op.as_str() {
            "BMC" => {
                let Some(PdfVal::Name(tag)) = args.pop() else {
                    panic!("BMC without tag name: {args:?}");
                };
                assert!(mc_stack.is_empty(), "nested BMC /{tag} inside {mc_stack:?}");
                assert_eq!(tag, "Artifact", "unexpected BMC tag /{tag}");
                mc_stack.push(McEntry::Artifact);
            }
            "BDC" => {
                let props = args.pop().expect("BDC properties");
                let Some(PdfVal::Name(tag)) = args.pop() else {
                    panic!("BDC without tag name");
                };
                if let Some(mcid_val) = props.dict_get("MCID") {
                    let mcid = mcid_val.as_usize().expect("integer MCID");
                    assert!(
                        mc_stack.is_empty(),
                        "nested MCID BDC /{tag} {mcid} inside {mc_stack:?}"
                    );
                    mcids.push((tag, mcid));
                    mc_stack.push(McEntry::Mcid);
                } else if tag == "Artifact" {
                    assert!(
                        mc_stack.is_empty(),
                        "nested Artifact BDC inside {mc_stack:?}"
                    );
                    mc_stack.push(McEntry::Artifact);
                } else {
                    assert!(
                        matches!(mc_stack.first(), Some(McEntry::Mcid)),
                        "inline /{tag} BDC outside tagged MCID sequence: {mc_stack:?}"
                    );
                    mc_stack.push(McEntry::InlineSpan);
                }
            }
            "EMC" => {
                assert!(mc_stack.pop().is_some(), "EMC without matching BDC/BMC");
            }
            "q" => gs_depth += 1,
            "Q" => {
                assert!(gs_depth > 0, "Q without matching q");
                gs_depth -= 1;
            }
            "BT" => {
                assert!(!in_text, "nested BT");
                in_text = true;
            }
            "ET" => {
                assert!(in_text, "ET without matching BT");
                in_text = false;
            }
            "Tj" | "TJ" | "'" | "\"" | "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*"
            | "Do" | "sh" => {
                assert!(
                    !mc_stack.is_empty(),
                    "operator `{op}` outside marked content"
                );
                if raw_hex_check && matches!(op.as_str(), "Tj" | "TJ") {
                    let check_hex = |hex: &str| {
                        let clean: String =
                            hex.chars().filter(|c| !c.is_ascii_whitespace()).collect();
                        assert!(
                            !clean.is_empty() && clean.len().is_multiple_of(4),
                            "malformed glyph hex string <{hex}>"
                        );
                        for chunk in clean.as_bytes().chunks(4) {
                            assert_ne!(chunk, b"0000", "content stream emitted .notdef glyph");
                        }
                    };
                    for arg in &args {
                        match arg {
                            PdfVal::HexStr(hex) => check_hex(hex),
                            PdfVal::Arr(items) => {
                                for item in items {
                                    if let PdfVal::HexStr(hex) = item {
                                        check_hex(hex);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
        args.clear();
    }
    assert!(mc_stack.is_empty(), "unclosed BDC/BMC: {mc_stack:?}");
    assert_eq!(gs_depth, 0, "unbalanced q/Q: depth={gs_depth}");
    assert!(!in_text, "unclosed BT");
    mcids
}

/// Parses all numbered PDF objects from the inflated (raw, non-glyph-decoded)
/// PDF text, returning `obj_id -> (dict_or_value_str, optional_stream_str)`.
pub(super) fn parse_pdf_objects(raw: &str) -> BTreeMap<u32, (String, Option<String>)> {
    let mut map = BTreeMap::new();
    let mut rest = raw;
    while let Some(end_idx) = rest.find("\nendobj\n") {
        let chunk = &rest[..end_idx];
        if let Some(hdr_pos) = chunk.rfind(" 0 obj\n") {
            let line_start = chunk[..hdr_pos].rfind('\n').map_or(0, |i| i + 1);
            if let Ok(id) = chunk[line_start..hdr_pos].trim().parse::<u32>() {
                let body = &chunk[hdr_pos + 7..];
                if let Some(stream_pos) = body.find("\nstream\n") {
                    let dict = body[..stream_pos].to_owned();
                    let data = body[stream_pos + 8..]
                        .strip_suffix("\nendstream")
                        .unwrap_or(&body[stream_pos + 8..])
                        .to_owned();
                    map.insert(id, (dict, Some(data)));
                } else {
                    map.insert(id, (body.to_owned(), None));
                }
            }
        }
        rest = &rest[end_idx + 8..];
    }
    map
}

pub(super) fn parse_indirect_ref_list(items: &[PdfVal]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < items.len() {
        if let (Some(obj), Some(0), PdfVal::Word(r)) =
            (items[i].as_u32(), items[i + 1].as_u32(), &items[i + 2])
            && r == "R"
        {
            out.push(obj);
            i += 3;
            continue;
        }
        panic!(
            "unexpected indirect ref sequence in array: {:?}",
            &items[i..]
        );
    }
    assert_eq!(
        i,
        items.len(),
        "trailing items in ref array: {:?}",
        &items[i..]
    );
    out
}

#[derive(Debug)]
enum ParsedKid {
    Elem(u32),
    DirectMcid(usize),
    Mcr { page_obj: u32, mcid: usize },
    Objr { page_obj: u32, annot_obj: u32 },
}

#[derive(Debug)]
struct ParsedStructElem {
    tag: String,
    parent: u32,
    pg: Option<u32>,
    kids: Vec<ParsedKid>,
}

fn parse_struct_elem(
    id: u32,
    objects: &BTreeMap<u32, (String, Option<String>)>,
) -> ParsedStructElem {
    let (body, _) = objects
        .get(&id)
        .unwrap_or_else(|| panic!("missing StructElem {id}"));
    let vals = parse_pdf_values(body);
    let dict = vals.first().expect("StructElem dict");
    assert_eq!(
        dict.dict_get("Type").and_then(PdfVal::as_name),
        Some("StructElem")
    );
    let tag = dict
        .dict_get("S")
        .and_then(PdfVal::as_name)
        .expect("StructElem /S")
        .to_owned();
    let parent = dict
        .dict_get("P")
        .and_then(pdf_ref_id)
        .expect("StructElem /P");
    let pg = dict.dict_get("Pg").and_then(pdf_ref_id);
    let mut kids = Vec::new();
    if let Some(PdfVal::Arr(k_items)) = dict.dict_get("K") {
        let mut i = 0;
        while i < k_items.len() {
            if i + 2 < k_items.len()
                && let (Some(obj), Some(0), PdfVal::Word(r)) = (
                    k_items[i].as_u32(),
                    k_items[i + 1].as_u32(),
                    &k_items[i + 2],
                )
                && r == "R"
            {
                kids.push(ParsedKid::Elem(obj));
                i += 3;
            } else if let Some(mcid) = k_items[i].as_usize() {
                kids.push(ParsedKid::DirectMcid(mcid));
                i += 1;
            } else if let PdfVal::Dict(_) = &k_items[i] {
                let kind = k_items[i].dict_get("Type").and_then(PdfVal::as_name);
                match kind {
                    Some("MCR") => {
                        let page_obj = k_items[i]
                            .dict_get("Pg")
                            .and_then(pdf_ref_id)
                            .expect("MCR /Pg");
                        let mcid = k_items[i]
                            .dict_get("MCID")
                            .and_then(PdfVal::as_usize)
                            .expect("MCR /MCID");
                        kids.push(ParsedKid::Mcr { page_obj, mcid });
                    }
                    Some("OBJR") => {
                        let page_obj = k_items[i]
                            .dict_get("Pg")
                            .and_then(pdf_ref_id)
                            .expect("OBJR /Pg");
                        let annot_obj = k_items[i]
                            .dict_get("Obj")
                            .and_then(pdf_ref_id)
                            .expect("OBJR /Obj");
                        kids.push(ParsedKid::Objr {
                            page_obj,
                            annot_obj,
                        });
                    }
                    other => panic!("unexpected StructElem kid dict /Type {other:?}"),
                }
                i += 1;
            } else {
                panic!("unexpected StructElem /K item: {:?}", k_items[i]);
            }
        }
    }
    ParsedStructElem {
        tag,
        parent,
        pg,
        kids,
    }
}

/// Verifies every page content stream's `BDC`/`BMC`/`EMC` (including inline
/// `/Span` spans), `q`/`Q`, `BT`/`ET`, absence of `.notdef`, and full
/// bi-directional `/StructTreeRoot`, `/ParentTree`, `/K`, `/Pg`, `/MCR`,
/// `/OBJR`, and `/StructParent` ownership across all pages and annotations.
pub(super) fn check_parent_tree_matches_streams(pdf: &[u8]) {
    use std::collections::BTreeSet;
    let raw = String::from_utf8_lossy(&inflate_streams(pdf)).into_owned();
    let objects = parse_pdf_objects(&raw);

    let catalog = parse_pdf_values(&objects.get(&1).expect("Catalog 1 0 obj").0);
    let catalog_dict = catalog.first().expect("Catalog dict");
    assert_eq!(
        catalog_dict
            .dict_get("MarkInfo")
            .and_then(|d| d.dict_get("Marked")),
        Some(&PdfVal::Word("true".into())),
        "Catalog /MarkInfo /Marked true"
    );
    let pages_id = catalog_dict
        .dict_get("Pages")
        .and_then(pdf_ref_id)
        .expect("Catalog /Pages");
    let root_id = catalog_dict
        .dict_get("StructTreeRoot")
        .and_then(pdf_ref_id)
        .expect("Catalog /StructTreeRoot");

    let pages_vals = parse_pdf_values(&objects.get(&pages_id).expect("Pages obj").0);
    let PdfVal::Arr(kids_arr) = pages_vals[0].dict_get("Kids").expect("Pages /Kids") else {
        panic!("Pages /Kids not array");
    };
    let page_objs = parse_indirect_ref_list(kids_arr);
    let page_obj_to_idx: BTreeMap<u32, usize> = page_objs
        .iter()
        .enumerate()
        .map(|(idx, &obj)| (obj, idx))
        .collect();

    let root_vals = parse_pdf_values(&objects.get(&root_id).expect("StructTreeRoot obj").0);
    let root_dict = &root_vals[0];
    let doc_elem_id = root_dict
        .dict_get("K")
        .and_then(pdf_ref_id)
        .expect("StructTreeRoot /K");
    let pt_id = root_dict
        .dict_get("ParentTree")
        .and_then(pdf_ref_id)
        .expect("StructTreeRoot /ParentTree");
    let next_key = root_dict
        .dict_get("ParentTreeNextKey")
        .and_then(PdfVal::as_usize)
        .expect("StructTreeRoot /ParentTreeNextKey");

    let pt_vals = parse_pdf_values(&objects.get(&pt_id).expect("ParentTree obj").0);
    let PdfVal::Arr(nums) = pt_vals[0].dict_get("Nums").expect("ParentTree /Nums") else {
        panic!("ParentTree /Nums not array");
    };
    let mut pt_pages: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    let mut pt_annots: BTreeMap<usize, u32> = BTreeMap::new();
    let mut i = 0;
    while i < nums.len() {
        let key = nums[i].as_usize().expect("ParentTree /Nums key");
        i += 1;
        match nums.get(i).expect("ParentTree /Nums value") {
            PdfVal::Arr(arr) => {
                pt_pages.insert(key, parse_indirect_ref_list(arr));
                i += 1;
            }
            PdfVal::Word(_) => {
                let obj = nums[i].as_u32().expect("annot owner obj");
                assert_eq!(nums.get(i + 1).and_then(PdfVal::as_u32), Some(0));
                assert_eq!(nums.get(i + 2), Some(&PdfVal::Word("R".into())));
                pt_annots.insert(key, obj);
                i += 3;
            }
            other => panic!("unexpected ParentTree value: {other:?}"),
        }
    }

    // Check every page content stream and every page annotation.
    let mut emitted_mcids: BTreeSet<(u32, usize)> = BTreeSet::new();
    let mut page_annots_map: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut annot_parent_key: BTreeMap<u32, usize> = BTreeMap::new();
    for (page_idx, &page_obj) in page_objs.iter().enumerate() {
        let pvals = parse_pdf_values(&objects.get(&page_obj).expect("Page obj").0);
        let pdict = &pvals[0];
        assert_eq!(
            pdict.dict_get("StructParents").and_then(PdfVal::as_usize),
            Some(page_idx),
            "page {page_idx} /StructParents"
        );
        let content_id = pdict
            .dict_get("Contents")
            .and_then(pdf_ref_id)
            .expect("Page /Contents");
        let stream = objects
            .get(&content_id)
            .and_then(|(_, s)| s.as_deref())
            .expect("Page content stream");
        let stream_mcids = verify_content_stream(stream, true);
        let pt_entry = pt_pages
            .get(&page_idx)
            .unwrap_or_else(|| panic!("missing ParentTree entry for page {page_idx}"));
        assert_eq!(
            pt_entry.len(),
            stream_mcids.len(),
            "page {page_idx} ParentTree length ({}) != stream MCIDs ({})",
            pt_entry.len(),
            stream_mcids.len()
        );
        for (expected_mcid, (tag, mcid)) in stream_mcids.iter().enumerate() {
            assert_eq!(
                *mcid, expected_mcid,
                "page {page_idx} non-sequential MCID {mcid} (expected {expected_mcid})"
            );
            emitted_mcids.insert((page_obj, *mcid));
            let owner_id = pt_entry[*mcid];
            let owner = parse_struct_elem(owner_id, &objects);
            assert_eq!(
                owner.tag, *tag,
                "page {page_idx} MCID {mcid}: stream tag /{tag} != StructElem {owner_id} /S /{}",
                owner.tag
            );
            let owns_mcid = owner.kids.iter().any(|kid| match *kid {
                ParsedKid::DirectMcid(m) => m == *mcid && owner.pg == Some(page_obj),
                ParsedKid::Mcr {
                    page_obj: p,
                    mcid: m,
                } => p == page_obj && m == *mcid,
                _ => false,
            });
            assert!(
                owns_mcid,
                "StructElem {owner_id} (/{}) in ParentTree[{page_idx}][{mcid}] does not own (page_obj={page_obj}, mcid={mcid}) via /Pg+/K or /MCR: {:?}",
                owner.tag, owner
            );
        }

        if let Some(PdfVal::Arr(annots_arr)) = pdict.dict_get("Annots") {
            let annot_ids = parse_indirect_ref_list(annots_arr);
            for annot_obj in annot_ids {
                page_annots_map
                    .entry(page_obj)
                    .or_default()
                    .insert(annot_obj);
                let avals = parse_pdf_values(&objects.get(&annot_obj).expect("Annot obj").0);
                let adict = &avals[0];
                let sp = adict
                    .dict_get("StructParent")
                    .and_then(PdfVal::as_usize)
                    .unwrap_or_else(|| {
                        panic!("untagged annotation {annot_obj} on page {page_idx}: {adict:?}")
                    });
                assert!(
                    sp < next_key,
                    "StructParent {sp} >= ParentTreeNextKey {next_key}"
                );
                annot_parent_key.insert(annot_obj, sp);
                let owner_id = *pt_annots
                    .get(&sp)
                    .unwrap_or_else(|| panic!("missing ParentTree entry for StructParent {sp}"));
                let owner = parse_struct_elem(owner_id, &objects);
                assert_eq!(
                    owner.tag, "Link",
                    "annotation {annot_obj} owner {owner_id} is /{}, expected /Link",
                    owner.tag
                );
                let owns_objr = owner.kids.iter().any(|kid| {
                    matches!(
                        *kid,
                        ParsedKid::Objr {
                            page_obj: p,
                            annot_obj: a
                        } if p == page_obj && a == annot_obj
                    )
                });
                assert!(
                    owns_objr,
                    "Link StructElem {owner_id} missing /OBJR for page {page_obj} annot {annot_obj}: {owner:?}"
                );
            }
        }
    }

    // Walk StructTreeRoot recursively and verify reverse ownership + acyclicity.
    let mut visited = BTreeSet::new();
    let mut tree_mcids: BTreeSet<(u32, usize)> = BTreeSet::new();
    let mut stack = vec![(doc_elem_id, root_id)];
    while let Some((elem_id, expected_parent)) = stack.pop() {
        assert!(visited.insert(elem_id), "cycle in StructTree at {elem_id}");
        let elem = parse_struct_elem(elem_id, &objects);
        assert_eq!(
            elem.parent, expected_parent,
            "StructElem {elem_id} /P {} != expected {expected_parent}",
            elem.parent
        );
        for kid in &elem.kids {
            match *kid {
                ParsedKid::Elem(child) => stack.push((child, elem_id)),
                ParsedKid::DirectMcid(mcid) => {
                    let page_obj = elem.pg.unwrap_or_else(|| {
                        panic!("StructElem {elem_id} has direct MCID {mcid} without /Pg")
                    });
                    let page_idx = *page_obj_to_idx.get(&page_obj).expect("valid /Pg page");
                    assert_eq!(pt_pages[&page_idx][mcid], elem_id);
                    assert!(
                        emitted_mcids.contains(&(page_obj, mcid)),
                        "StructElem {elem_id} references unemitted MCID ({page_obj}, {mcid})"
                    );
                    assert!(
                        tree_mcids.insert((page_obj, mcid)),
                        "duplicate MCID ownership ({page_obj}, {mcid})"
                    );
                }
                ParsedKid::Mcr { page_obj, mcid } => {
                    let page_idx = *page_obj_to_idx.get(&page_obj).expect("valid /MCR /Pg");
                    assert_eq!(pt_pages[&page_idx][mcid], elem_id);
                    assert!(
                        emitted_mcids.contains(&(page_obj, mcid)),
                        "StructElem {elem_id} /MCR references unemitted MCID ({page_obj}, {mcid})"
                    );
                    assert!(
                        tree_mcids.insert((page_obj, mcid)),
                        "duplicate MCID ownership ({page_obj}, {mcid})"
                    );
                }
                ParsedKid::Objr {
                    page_obj,
                    annot_obj,
                } => {
                    assert!(
                        page_annots_map
                            .get(&page_obj)
                            .is_some_and(|set| set.contains(&annot_obj)),
                        "StructElem {elem_id} /OBJR references missing annot {annot_obj} on page {page_obj}"
                    );
                    let sp = annot_parent_key[&annot_obj];
                    assert_eq!(pt_annots[&sp], elem_id);
                }
            }
        }
    }
    assert_eq!(
        tree_mcids, emitted_mcids,
        "StructTree MCIDs do not match emitted content stream MCIDs"
    );
}

/// Checks PDF/A-2u + PDF/UA-1 compliance markers on an embedded PDF.
pub(super) fn check_pdfa2u_pdfua1(pdf: &[u8]) {
    let body = text(pdf);
    assert!(body.contains("/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1"));
    assert!(body.contains("<pdfaid:part>2</pdfaid:part>"));
    assert!(body.contains("<pdfaid:conformance>U</pdfaid:conformance>"));
    assert!(body.contains("<pdfuaid:part>1</pdfuaid:part>"));
    assert!(body.contains("/MarkInfo << /Marked true >>"));
    assert!(body.contains("/ToUnicode "));
    assert!(non_finite_tokens(&body).is_empty());
    check_parent_tree_matches_streams(pdf);
}
