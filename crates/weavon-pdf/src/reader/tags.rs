//! Tagged PDF: the structure tree (`/StructTreeRoot`) and its conversion
//! to blocks.
//!
//! The reader walks the structure elements with a depth limit and a set
//! of visited objects, so a cycle stops the walk. `/RoleMap` maps custom
//! structure types to standard types. Each marked-content reference
//! takes the text runs with that page and `/MCID`. Artifact runs never
//! have a reference, so headers, footers and page numbers stay out.
//!
//! Each alternate text and each link target takes its size from the text
//! budget of the document. Many elements can refer to one large string,
//! and each reference counts.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::{BoxError, PdfResult as Result};
use weavon_ast::{
    Attr, Block, Caption, Cell, ColSpec, Inline, ListAttributes, ListNumberDelim, ListNumberStyle,
    Row, Table, TableBody, TableFoot, TableHead, Target,
};

use super::budget::Budget;
use super::content::{PageContent, TextRun};
use super::document::Document;
use super::parser::{Dict, Object};
use super::text::{self, Ignore, Separator, assemble, clean, separator, words};

/// The largest number of structure nodes.
const MAX_NODES: usize = 500_000;

/// One structure element.
#[derive(Debug)]
pub(crate) struct Elem {
    /// The standard structure type, after `/RoleMap`. A type that does not
    /// map to a standard type is `Span`.
    tag: &'static str,
    alt: Option<String>,
    col_span: i64,
    row_span: i64,
    /// Explicit PDF/UA `/O /Layout /WritingMode` direction (`Some(true)` for
    /// `/RlTb`, `Some(false)` for `/LrTb`).
    writing_mode_rtl: Option<bool>,
    kids: Vec<Node>,
}

/// A link annotation target extracted from `/A` or `/Dest`.
#[derive(Debug, Clone)]
pub(crate) enum AnnotTarget {
    /// External URI (`/A << /S /URI /URI (...) >>`).
    Uri(String),
    /// Named internal destination (`/Dest (name)` or `/A << /S /GoTo /D (name) >>`).
    Named(String),
    /// Explicit page/coordinate destination (`[page_ref /XYZ x y null]`, etc.).
    Explicit { page: usize, y: Option<f64> },
}

/// One node of the structure tree.
#[derive(Debug)]
pub(crate) enum Node {
    Elem(Elem),
    /// A marked-content sequence: the page index and the identifier.
    Content {
        page: usize,
        mcid: i64,
    },
    /// An annotation, with the URI or internal destination of a link annotation.
    Annot(Option<AnnotTarget>),
}

struct WalkError(Box<WalkErrorKind>);

enum WalkErrorKind {
    Hard(BoxError),
    Invalid(String),
}

impl WalkError {
    #[cold]
    #[inline(never)]
    fn invalid(message: String) -> Self {
        Self(Box::new(WalkErrorKind::Invalid(message)))
    }
}

impl From<BoxError> for WalkError {
    #[cold]
    #[inline(never)]
    fn from(error: BoxError) -> Self {
        Self(Box::new(WalkErrorKind::Hard(error)))
    }
}

type Walk<T> = std::result::Result<T, WalkError>;

struct Walker<'d, 'a> {
    document: &'d mut Document<'a>,
    page_ids: &'d HashMap<u32, usize>,
    budget: &'d mut Budget,
    role_map: Rc<Dict>,
    visited: HashSet<u32>,
    nodes: usize,
    max_depth: usize,
    dropped_text: usize,
}

/// A structure tree.
pub(crate) struct Tree {
    pub(crate) nodes: Vec<Node>,
    /// Named destinations from Catalog `/Names /Dests` and `/Dests`:
    /// `(name, page_index, optional_top_y)`.
    pub(crate) named_dests: Vec<(String, usize, Option<f64>)>,
    /// The number of alternate texts and link targets that the reader
    /// dropped because the text budget was used up.
    pub(crate) dropped_text: usize,
}

impl Tree {
    /// Collects explicit `/O /Layout /WritingMode` directions inherited by each
    /// marked-content `(page, mcid)` leaf in the structure tree.
    pub(crate) fn mcid_directions(&self) -> HashMap<(usize, i64), bool> {
        let mut out = HashMap::new();
        let mut stack: Vec<(&[Node], Option<bool>)> = vec![(&self.nodes, None)];
        while let Some((nodes, inherited)) = stack.pop() {
            for node in nodes {
                match node {
                    Node::Elem(elem) => {
                        let dir = elem.writing_mode_rtl.or(inherited);
                        if !elem.kids.is_empty() {
                            stack.push((&elem.kids, dir));
                        }
                    }
                    Node::Content { page, mcid } => {
                        if let Some(rtl) = inherited {
                            out.entry((*page, *mcid)).or_insert(rtl);
                        }
                    }
                    Node::Annot(_) => {}
                }
            }
        }
        out
    }
}

/// Reads the structure tree. Returns `None` when the file has no tree,
/// and an inner error when the tree has a cycle or is too large.
pub(crate) fn read_tree(
    document: &mut Document<'_>,
    catalog: &Dict,
    page_ids: &HashMap<u32, usize>,
    budget: &mut Budget,
) -> Result<Option<std::result::Result<Tree, String>>> {
    let root = document.lookup_dict(catalog, "StructTreeRoot")?;
    if root.is_empty() {
        return Ok(None);
    }
    let role_map = document.lookup_dict(&root, "RoleMap")?;
    let max_depth = document.max_depth();
    let mut walker = Walker {
        document,
        page_ids,
        budget,
        role_map,
        visited: HashSet::new(),
        nodes: 0,
        max_depth,
        dropped_text: 0,
    };
    let named_dests = walker.read_named_dests(catalog)?;
    let result = match root.get("K") {
        Some(kids) => walker.kids(kids, None, 0),
        None => Ok(Vec::new()),
    };
    let dropped_text = walker.dropped_text;
    match result {
        Ok(nodes) => Ok(Some(Ok(Tree {
            nodes,
            named_dests,
            dropped_text,
        }))),
        Err(WalkError(err)) => match *err {
            WalkErrorKind::Invalid(message) => Ok(Some(Err(message))),
            WalkErrorKind::Hard(error) => Err(error),
        },
    }
}

impl Walker<'_, '_> {
    /// Returns the text of a string object. The string takes its size from
    /// the text budget before the reader decodes it.
    fn text(&mut self, object: &Object) -> Option<String> {
        let bytes = object.as_bytes()?;
        let source = self.document.source_bytes();
        if !self.budget.take_text(bytes.len(), source) {
            self.dropped_text += 1;
            return None;
        }
        let text = text::text_string(bytes);
        // The UTF-8 text can be longer than the bytes.
        let extra = text.len().saturating_sub(bytes.len());
        if !self.budget.take_text(extra, source) {
            self.dropped_text += 1;
            return None;
        }
        Some(text)
    }

    fn visit(&mut self, object: &Object) -> Walk<Object> {
        if let Some(id) = object.ref_id()
            && !self.visited.insert(id)
        {
            return Err(WalkError::invalid("the structure tree has a cycle".into()));
        }
        Ok(self.document.resolve(object)?)
    }

    fn kids(&mut self, kids: &Object, page: Option<usize>, depth: usize) -> Walk<Vec<Node>> {
        let kids = self.visit(kids)?;
        let mut out = Vec::new();
        match &kids {
            Object::Array(items) => {
                for item in items.iter() {
                    if let Some(node) = self.node(item, page, depth)? {
                        out.push(node);
                    }
                }
            }
            other => {
                if let Some(node) = self.node(other, page, depth)? {
                    out.push(node);
                }
            }
        }
        Ok(out)
    }

    fn page_of(&self, dict: &Dict) -> Option<usize> {
        dict.get("Pg")
            .and_then(Object::ref_id)
            .and_then(|id| self.page_ids.get(&id))
            .copied()
    }

    fn node(&mut self, object: &Object, page: Option<usize>, depth: usize) -> Walk<Option<Node>> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(WalkError::invalid(format!(
                "the structure tree has more than {MAX_NODES} nodes"
            )));
        }
        if self.nodes.is_multiple_of(1024) {
            self.document.check_deadline()?;
        }
        if depth > self.max_depth {
            return Err(WalkError::invalid(format!(
                "the structure tree is deeper than {} levels",
                self.max_depth
            )));
        }
        let object = self.visit(object)?;
        let dict = match &object {
            Object::Int(mcid) => return Ok(page.map(|page| Node::Content { page, mcid: *mcid })),
            Object::Dict(dict) => dict,
            Object::Stream(stream) => &stream.dict,
            _ => return Ok(None),
        };
        let page = self.page_of(dict).or(page);
        match dict.get("Type").and_then(Object::as_name) {
            Some("MCR") => {
                let mcid = dict.get("MCID").and_then(Object::as_i64);
                return Ok(match (page, mcid) {
                    (Some(page), Some(mcid)) => Some(Node::Content { page, mcid }),
                    _ => None,
                });
            }
            Some("OBJR") => {
                let annotation = self.document.lookup_dict(dict, "Obj")?;
                let target = self.annot_target(&annotation)?;
                return Ok(Some(Node::Annot(target)));
            }
            _ => {}
        }
        let tag = self.standard(dict.get("S").and_then(Object::as_name).unwrap_or("Span"));
        let alt = match self.document.lookup(dict, "Alt")? {
            alt @ Object::Str(_) => self.text(&alt),
            _ => {
                let actual = self.document.lookup(dict, "ActualText")?;
                self.text(&actual)
            }
        };
        let (col_span, row_span, writing_mode_rtl) = self.spans_and_dir(dict)?;
        let kids = match dict.get("K") {
            Some(kids) => self.kids(kids, page, depth + 1)?,
            None => Vec::new(),
        };
        Ok(Some(Node::Elem(Elem {
            tag,
            alt,
            col_span,
            row_span,
            writing_mode_rtl,
            kids,
        })))
    }

    fn spans_and_dir(&mut self, dict: &Dict) -> Walk<(i64, i64, Option<bool>)> {
        let attributes = self.document.lookup(dict, "A")?;
        let mut dicts = Vec::new();
        match attributes {
            Object::Dict(dict) => dicts.push(dict),
            Object::Array(items) => {
                for item in items.iter().take(16) {
                    if let Object::Dict(dict) = self.document.resolve(item)? {
                        dicts.push(dict);
                    }
                }
            }
            _ => {}
        }
        let get = |key: &str| {
            dicts
                .iter()
                .find_map(|dict| dict.get(key).and_then(Object::as_i64))
                .unwrap_or(1)
                .clamp(1, 1000)
        };
        let writing_mode_rtl =
            dicts.iter().find_map(
                |dict| match dict.get("WritingMode").and_then(Object::as_name) {
                    Some("RlTb") => Some(true),
                    Some("LrTb") => Some(false),
                    _ => None,
                },
            );
        Ok((get("ColSpan"), get("RowSpan"), writing_mode_rtl))
    }

    /// Follows `/RoleMap` to a standard structure type. The result is an
    /// entry of `STANDARD_TAGS`, so no element allocates its type name.
    fn standard(&self, tag: &str) -> &'static str {
        let mut current = tag;
        for _ in 0..16 {
            if let Some(standard) = crate::cold_tables::text(crate::cold_tables::STANDARD_TAGS)
                .split(' ')
                .find(|&name| name == current)
            {
                return standard;
            }
            match self.role_map.get(current).and_then(Object::as_name) {
                Some(next) if next != current => current = next,
                _ => break,
            }
        }
        "Span"
    }

    fn annot_target(&mut self, annotation: &Dict) -> Result<Option<AnnotTarget>> {
        let action = self.document.lookup_dict(annotation, "A")?;
        if !action.is_empty() {
            let subtype = action.get("S").and_then(Object::as_name);
            if subtype == Some("URI") || action.contains_key("URI") {
                let uri = self.document.lookup(&action, "URI")?;
                return Ok(self.text(&uri).map(AnnotTarget::Uri));
            }
            if subtype == Some("GoTo") {
                let dest = self.document.lookup(&action, "D")?;
                return self.parse_dest(&dest);
            }
        }
        if annotation.contains_key("Dest") {
            let dest = self.document.lookup(annotation, "Dest")?;
            return self.parse_dest(&dest);
        }
        Ok(None)
    }

    fn parse_dest(&mut self, obj: &Object) -> Result<Option<AnnotTarget>> {
        let resolved = self.document.resolve(obj)?;
        let resolved = match &resolved {
            Object::Dict(dict) => self.document.lookup(dict, "D")?,
            _ => resolved,
        };
        match &resolved {
            Object::Str(_) => Ok(self.text(&resolved).map(AnnotTarget::Named)),
            Object::Name(name) if !name.is_empty() => {
                Ok(Some(AnnotTarget::Named(name.to_string())))
            }
            Object::Array(items) => Ok(self
                .parse_explicit_dest_array(items)
                .map(|(page, y)| AnnotTarget::Explicit { page, y })),
            _ => Ok(None),
        }
    }

    fn parse_explicit_dest_array(&self, items: &[Object]) -> Option<(usize, Option<f64>)> {
        let page_ref = items.first()?.ref_id()?;
        let page = *self.page_ids.get(&page_ref)?;
        let fit_kind = items.get(1).and_then(Object::as_name);
        let y = match fit_kind {
            Some("XYZ") => items.get(3).and_then(Object::as_f64),
            Some("FitH" | "FitBH") => items.get(2).and_then(Object::as_f64),
            Some("FitR") => items.get(5).and_then(Object::as_f64),
            _ => None,
        };
        Some((page, y))
    }

    fn read_named_dests(&mut self, catalog: &Dict) -> Result<Vec<(String, usize, Option<f64>)>> {
        const MAX_DESTS: usize = 8192;
        let mut out = Vec::new();
        // 1. PDF 1.2+ `/Names` -> `/Dests` name tree.
        let names = self.document.lookup_dict(catalog, "Names")?;
        if !names.is_empty() {
            let dests_root = self.document.lookup_dict(&names, "Dests")?;
            if !dests_root.is_empty() {
                let mut visited = HashSet::new();
                self.walk_dest_name_tree(&dests_root, &mut visited, 0, MAX_DESTS, &mut out)?;
            }
        }
        // 2. PDF 1.1 legacy `/Dests` dictionary on Catalog.
        let legacy = self.document.lookup_dict(catalog, "Dests")?;
        for (name, value) in legacy.iter() {
            if out.len() >= MAX_DESTS {
                break;
            }
            if let Some(AnnotTarget::Explicit { page, y }) = self.parse_dest(value)? {
                out.push((name.clone(), page, y));
            }
        }
        Ok(out)
    }

    fn walk_dest_name_tree(
        &mut self,
        node: &Dict,
        visited: &mut HashSet<u32>,
        depth: usize,
        limit: usize,
        out: &mut Vec<(String, usize, Option<f64>)>,
    ) -> Result<()> {
        if depth > self.max_depth || out.len() >= limit {
            return Ok(());
        }
        if let Object::Array(pairs) = self.document.lookup(node, "Names")? {
            for pair in pairs.as_chunks::<2>().0 {
                if out.len() >= limit {
                    break;
                }
                let Some(key) = self.text(&pair[0]) else {
                    continue;
                };
                if key.is_empty() {
                    continue;
                }
                if let Some(AnnotTarget::Explicit { page, y }) = self.parse_dest(&pair[1])? {
                    out.push((key, page, y));
                }
            }
        }
        if let Object::Array(kids) = self.document.lookup(node, "Kids")? {
            for kid in kids.iter() {
                if out.len() >= limit {
                    break;
                }
                if let Some(id) = kid.ref_id()
                    && !visited.insert(id)
                {
                    continue;
                }
                if let Object::Dict(child) = self.document.resolve(kid)? {
                    self.walk_dest_name_tree(&child, visited, depth + 1, limit, out)?;
                }
            }
        }
        Ok(())
    }
}

// Blocks.

/// The blocks of a structure tree, each with its first page, and the
/// pages whose text the tree uses.
pub(crate) struct Built {
    pub(crate) blocks: Vec<(Option<usize>, Block)>,
    pub(crate) used_pages: Vec<usize>,
}

enum Wrap {
    Plain,
    Strong,
    Emph,
    Code,
    Link(String),
}

enum Piece<'r> {
    Run(&'r TextRun),
    Wrap(Wrap, Vec<Piece<'r>>),
    Image(String),
    Text(String),
}

struct Builder<'r> {
    runs: Vec<((usize, i64), Vec<&'r TextRun>)>,
    used_pages: Vec<usize>,
    cells_left: usize,
    named_dests: &'r [(String, usize, Option<f64>)],
    heading_ids: Vec<(usize, String)>,
    heading_targets: Vec<(usize, f64, String)>,
    note_ids: Vec<(usize, String)>,
    note_targets: Vec<(usize, f64, String)>,
}

/// Converts a structure tree to blocks.
pub(crate) fn build(tree: &Tree, contents: &[PageContent], max_cells: usize) -> Built {
    let mut flat_runs: Vec<((usize, i64), &TextRun)> = Vec::new();
    for (page, content) in contents.iter().enumerate() {
        for run in &content.runs {
            if let (Some(mcid), false) = (run.mcid, run.is_artifact) {
                flat_runs.push(((page, mcid), run));
            }
        }
    }
    weavon_ast::SortCold::sort_cold_by_key(flat_runs.as_mut_slice(), |&(k, _)| k);
    let mut runs: Vec<((usize, i64), Vec<&TextRun>)> = Vec::new();
    for (k, run) in flat_runs {
        if let Some(last) = runs.last_mut()
            && last.0 == k
        {
            last.1.push(run);
        } else {
            runs.push((k, vec![run]));
        }
    }
    let mut explicit_dests: Vec<(usize, Option<f64>)> = Vec::new();
    let mut named_links: HashSet<String> = HashSet::new();
    collect_internal_targets(&tree.nodes, &mut explicit_dests, &mut named_links);
    let mut heading_ids: Vec<(usize, String)> = Vec::new();
    let mut heading_targets: Vec<(usize, f64, String)> = Vec::new();
    let mut used_slugs: HashSet<String> = tree
        .named_dests
        .iter()
        .map(|(name, _, _)| name.clone())
        .collect();
    let mut claimed_named: HashSet<String> = HashSet::new();
    collect_heading_anchors(
        &tree.nodes,
        &runs,
        &tree.named_dests,
        &explicit_dests,
        &named_links,
        &mut used_slugs,
        &mut claimed_named,
        &mut heading_ids,
        &mut heading_targets,
    );
    let mut note_ids: Vec<(usize, String)> = Vec::new();
    let mut note_targets: Vec<(usize, f64, String)> = Vec::new();
    let mut note_counter = 0usize;
    collect_note_anchors(
        &tree.nodes,
        &runs,
        &tree.named_dests,
        &explicit_dests,
        &named_links,
        &mut used_slugs,
        &mut claimed_named,
        &mut note_counter,
        &mut note_ids,
        &mut note_targets,
    );
    weavon_ast::SortCold::sort_cold_by_key(heading_ids.as_mut_slice(), |&(k, _)| k);
    weavon_ast::SortCold::sort_cold_by_key(note_ids.as_mut_slice(), |&(k, _)| k);
    let mut builder = Builder {
        runs,
        used_pages: Vec::new(),
        cells_left: max_cells,
        named_dests: &tree.named_dests,
        heading_ids,
        heading_targets,
        note_ids,
        note_targets,
    };
    let mut blocks = Vec::new();
    let refs: Vec<&Node> = tree.nodes.iter().collect();
    builder.top(&refs, &mut blocks);
    Built {
        blocks,
        used_pages: builder.used_pages,
    }
}

fn collect_internal_targets(
    nodes: &[Node],
    explicit: &mut Vec<(usize, Option<f64>)>,
    named: &mut HashSet<String>,
) {
    for node in nodes {
        match node {
            Node::Annot(Some(AnnotTarget::Explicit { page, y })) => explicit.push((*page, *y)),
            Node::Annot(Some(AnnotTarget::Named(name))) => {
                named.insert(name.strip_prefix('#').unwrap_or(name).to_owned());
            }
            Node::Elem(elem) => collect_internal_targets(&elem.kids, explicit, named),
            _ => {}
        }
    }
}

fn peek_node_runs<'r>(
    nodes: &[Node],
    runs: &[((usize, i64), Vec<&'r TextRun>)],
    out: &mut Vec<(usize, &'r TextRun)>,
) {
    for node in nodes {
        match node {
            Node::Content { page, mcid } => {
                if let Ok(i) = runs.binary_search_by_key(&(*page, *mcid), |&(k, _)| k) {
                    for run in &runs[i].1 {
                        out.push((*page, *run));
                    }
                }
            }
            Node::Elem(elem) if elem.tag != "Artifact" => peek_node_runs(&elem.kids, runs, out),
            _ => {}
        }
    }
}

fn slugify_heading(text: &str, used: &mut HashSet<String>) -> String {
    let mut base = String::new();
    let mut prev_dash = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                base.push(lc);
            }
            prev_dash = false;
        } else if (c.is_whitespace() || c == '-' || c == '_') && !base.is_empty() && !prev_dash {
            base.push('-');
            prev_dash = true;
        }
    }
    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base = "section".to_owned();
    }
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 1usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "anchor collector threads tree, run index, and destination tables"
)]
fn collect_heading_anchors(
    nodes: &[Node],
    runs: &[((usize, i64), Vec<&TextRun>)],
    named_dests: &[(String, usize, Option<f64>)],
    explicit_dests: &[(usize, Option<f64>)],
    named_links: &HashSet<String>,
    used_slugs: &mut HashSet<String>,
    claimed_named: &mut HashSet<String>,
    heading_ids: &mut Vec<(usize, String)>,
    heading_targets: &mut Vec<(usize, f64, String)>,
) {
    for node in nodes {
        let Node::Elem(elem) = node else { continue };
        if heading_level(elem.tag).is_some() {
            let mut found = Vec::new();
            peek_node_runs(&elem.kids, runs, &mut found);
            if let Some(&(page, first_run)) = found.first() {
                let y = first_run.y;
                let matched_named = named_dests
                    .iter()
                    .filter(|(name, p, ny)| {
                        !claimed_named.contains(name)
                            && *p == page
                            && ny.is_none_or(|ny| (ny - y).abs() <= 30.0)
                    })
                    .min_by(|(_, _, a), (_, _, b)| {
                        let da = a.map_or(15.0, |ny| (ny - y).abs());
                        let db = b.map_or(15.0, |ny| (ny - y).abs());
                        da.total_cmp(&db)
                    })
                    .map(|(name, _, _)| name.clone());
                let is_explicitly_targeted = explicit_dests
                    .iter()
                    .any(|&(p, ty)| p == page && ty.is_none_or(|ty| (ty - y).abs() <= 30.0));
                let assigned = match matched_named {
                    Some(name) if is_explicitly_targeted || named_links.contains(&name) => {
                        claimed_named.insert(name.clone());
                        Some(name)
                    }
                    _ if is_explicitly_targeted => {
                        let heading_text: String = found
                            .iter()
                            .map(|(_, r)| r.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        Some(slugify_heading(&heading_text, used_slugs))
                    }
                    _ => None,
                };
                if let Some(id) = assigned {
                    heading_ids.push((std::ptr::from_ref(elem) as usize, id.clone()));
                    heading_targets.push((page, y, id));
                }
            }
        } else {
            collect_heading_anchors(
                &elem.kids,
                runs,
                named_dests,
                explicit_dests,
                named_links,
                used_slugs,
                claimed_named,
                heading_ids,
                heading_targets,
            );
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "note anchor collector threads tree, run index, destination tables, and counter"
)]
fn collect_note_anchors(
    nodes: &[Node],
    runs: &[((usize, i64), Vec<&TextRun>)],
    named_dests: &[(String, usize, Option<f64>)],
    explicit_dests: &[(usize, Option<f64>)],
    named_links: &HashSet<String>,
    used_slugs: &mut HashSet<String>,
    claimed_named: &mut HashSet<String>,
    note_counter: &mut usize,
    note_ids: &mut Vec<(usize, String)>,
    note_targets: &mut Vec<(usize, f64, String)>,
) {
    for node in nodes {
        let Node::Elem(elem) = node else { continue };
        if matches!(elem.tag, "Note" | "FENote") {
            let mut found = Vec::new();
            peek_node_runs(&elem.kids, runs, &mut found);
            if let Some(&(page, first_run)) = found.first() {
                let y = first_run.y;
                let matched_named = named_dests
                    .iter()
                    .filter(|(name, p, ny)| {
                        !claimed_named.contains(name)
                            && *p == page
                            && ny.is_none_or(|ny| (ny - y).abs() <= 36.0)
                    })
                    .min_by(|(_, _, a), (_, _, b)| {
                        let da = a.map_or(18.0, |ny| (ny - y).abs());
                        let db = b.map_or(18.0, |ny| (ny - y).abs());
                        da.total_cmp(&db)
                    })
                    .map(|(name, _, _)| name.clone());
                let is_explicitly_targeted = explicit_dests
                    .iter()
                    .any(|&(p, ty)| p == page && ty.is_none_or(|ty| (ty - y).abs() <= 36.0));
                let assigned = match matched_named {
                    Some(name) if is_explicitly_targeted || named_links.contains(&name) => {
                        claimed_named.insert(name.clone());
                        Some(name)
                    }
                    _ if is_explicitly_targeted => {
                        *note_counter += 1;
                        let mut candidate = format!("fn{}", *note_counter);
                        while !used_slugs.insert(candidate.clone()) {
                            *note_counter += 1;
                            candidate = format!("fn{}", *note_counter);
                        }
                        Some(candidate)
                    }
                    _ => None,
                };
                if let Some(id) = assigned {
                    note_ids.push((std::ptr::from_ref(elem) as usize, id.clone()));
                    note_targets.push((page, y, id));
                }
            }
        } else {
            collect_note_anchors(
                &elem.kids,
                runs,
                named_dests,
                explicit_dests,
                named_links,
                used_slugs,
                claimed_named,
                note_counter,
                note_ids,
                note_targets,
            );
        }
    }
}

fn is_inline(node: &Node) -> bool {
    match node {
        Node::Content { .. } | Node::Annot(_) => true,
        Node::Elem(elem) => crate::cold_tables::text(crate::cold_tables::INLINE_TAGS)
            .split(' ')
            .any(|name| name == elem.tag),
    }
}

fn first_page(node: &Node) -> Option<usize> {
    match node {
        Node::Content { page, .. } => Some(*page),
        Node::Annot(_) => None,
        Node::Elem(elem) => elem.kids.iter().find_map(first_page),
    }
}

fn heading_level(tag: &str) -> Option<i64> {
    match tag {
        "H" | "Title" => Some(1),
        "H1" => Some(1),
        "H2" => Some(2),
        "H3" => Some(3),
        "H4" => Some(4),
        "H5" => Some(5),
        "H6" => Some(6),
        _ => None,
    }
}

fn elem_kids(elem: &Elem) -> Vec<&Node> {
    elem.kids.iter().collect()
}

/// Returns a span value as a count of at least 1.
fn span(value: i64) -> usize {
    usize::try_from(value).unwrap_or(1).max(1)
}

fn image(alt: &str) -> Inline {
    Inline::image(Attr::default(), words(alt), Target::new("", ""))
}

impl<'r> Builder<'r> {
    /// Takes the runs of a marked-content sequence. Each sequence gives
    /// its runs once, so a tree that names one sequence many times does
    /// no extra work.
    fn runs_of(&mut self, page: usize, mcid: i64) -> Vec<&'r TextRun> {
        match self.runs.binary_search_by_key(&(page, mcid), |&(k, _)| k) {
            Ok(i) => {
                let runs = std::mem::take(&mut self.runs[i].1);
                if !runs.is_empty() && !self.used_pages.contains(&page) {
                    self.used_pages.push(page);
                }
                runs
            }
            Err(_) => Vec::new(),
        }
    }

    /// Adds the blocks of top-level nodes. Containers open, so each block
    /// gets its own first page.
    fn top(&mut self, nodes: &[&Node], out: &mut Vec<(Option<usize>, Block)>) {
        let mut index = 0;
        while index < nodes.len() {
            let node = nodes[index];
            if let Node::Elem(elem) = node
                && crate::cold_tables::text(crate::cold_tables::CONTAINER_TAGS)
                    .split(' ')
                    .any(|name| name == elem.tag)
            {
                self.top(&elem_kids(elem), out);
                index += 1;
                continue;
            }
            let end = if is_inline(node) {
                let mut end = index;
                while end < nodes.len() && is_inline(nodes[end]) {
                    end += 1;
                }
                end
            } else {
                index + 1
            };
            let slice = nodes.get(index..end).unwrap_or_default();
            let page = slice.iter().find_map(|node| first_page(node));
            for block in self.blocks(slice) {
                out.push((page, block));
            }
            index = end;
        }
    }

    /// Returns the blocks of nodes. Each group of inline nodes becomes a
    /// paragraph.
    fn blocks(&mut self, nodes: &[&Node]) -> Vec<Block> {
        let mut out = Vec::new();
        let mut index = 0;
        while index < nodes.len() {
            if is_inline(nodes[index]) {
                let mut end = index;
                while end < nodes.len() && is_inline(nodes[end]) {
                    end += 1;
                }
                let inlines =
                    self.inlines(nodes.get(index..end).unwrap_or_default(), Ignore::default());
                if !inlines.is_empty() {
                    out.push(Block::Para(inlines));
                }
                index = end;
                continue;
            }
            if let Node::Elem(elem) = nodes[index] {
                out.extend(self.elem_blocks(elem));
            }
            index += 1;
        }
        out
    }

    fn elem_blocks(&mut self, elem: &Elem) -> Vec<Block> {
        let kids = elem_kids(elem);
        if let Some(level) = heading_level(elem.tag) {
            let inlines = self.uniform_inlines(&kids);
            return if inlines.is_empty() {
                Vec::new()
            } else {
                let attr = match self
                    .heading_ids
                    .binary_search_by_key(&(std::ptr::from_ref(elem) as usize), |&(k, _)| k)
                {
                    Ok(i) => Attr::new(self.heading_ids[i].1.as_str(), Vec::new(), Vec::new()),
                    Err(_) => Attr::default(),
                };
                vec![Block::header(level, attr, inlines)]
            };
        }
        match elem.tag {
            "Artifact" => Vec::new(),
            "L" => self.list(elem),
            "Table" => self.table(elem),
            "BlockQuote" => {
                let blocks = self.blocks(&kids);
                if blocks.is_empty() {
                    Vec::new()
                } else {
                    vec![Block::BlockQuote(blocks)]
                }
            }
            "Code" => {
                let runs = self.all_runs(&kids);
                if runs.is_empty() {
                    Vec::new()
                } else {
                    vec![Block::code_block(Attr::default(), code_text(&runs).into())]
                }
            }
            "Note" | "FENote" => {
                let blocks = self.blocks(&kids);
                if blocks.is_empty() {
                    Vec::new()
                } else if let Ok(i) = self
                    .note_ids
                    .binary_search_by_key(&(std::ptr::from_ref(elem) as usize), |&(k, _)| k)
                {
                    let id = self.note_ids[i].1.as_str();
                    vec![Block::div(
                        Attr::new(id, vec!["footnote".into()], Vec::new()),
                        blocks,
                    )]
                } else {
                    blocks
                }
            }
            "Div" => match self.figure(elem) {
                Some(block) => vec![block],
                None => self.blocks(&kids),
            },
            _ => self.blocks(&kids),
        }
    }

    /// Returns a figure block for a `Div` with one `Figure` with alt text
    /// and one `Caption`.
    fn figure(&mut self, elem: &Elem) -> Option<Block> {
        let mut figure = None;
        let mut caption = None;
        for kid in &elem.kids {
            match kid {
                Node::Elem(child) if child.tag == "Figure" && figure.is_none() => {
                    let alt = child.alt.clone().filter(|alt| !alt.trim().is_empty())?;
                    figure = Some((child, alt));
                }
                Node::Elem(child) if child.tag == "Caption" && caption.is_none() => {
                    caption = Some(child);
                }
                _ => return None,
            }
        }
        let ((fig_elem, alt), caption) = (figure?, caption?);
        let fig_kids = elem_kids(fig_elem);
        let inner = self.blocks(&fig_kids);
        let long = self.blocks(&elem_kids(caption));
        let body = if inner.is_empty() {
            vec![Block::Plain(vec![image(&alt)])]
        } else {
            inner
        };
        Some(Block::figure(
            Attr::default(),
            Caption { short: None, long },
            body,
        ))
    }

    /// Returns each run of nodes in order.
    fn all_runs(&mut self, nodes: &[&Node]) -> Vec<&'r TextRun> {
        let mut out = Vec::new();
        for node in nodes {
            match node {
                Node::Content { page, mcid } => out.extend(self.runs_of(*page, *mcid)),
                Node::Annot(_) => {}
                Node::Elem(elem) => out.extend(self.all_runs(&elem_kids(elem))),
            }
        }
        out
    }

    fn inlines(&mut self, nodes: &[&Node], ignore: Ignore) -> Vec<Inline> {
        let pieces = self.pieces(nodes);
        let mut previous = None;
        clean(render(&pieces, ignore, &mut previous))
    }

    /// Returns the inlines of nodes without the styles that each run has,
    /// for example the bold of a heading.
    fn uniform_inlines(&mut self, nodes: &[&Node]) -> Vec<Inline> {
        let pieces = self.pieces(nodes);
        let mut runs = Vec::new();
        collect_runs(&pieces, &mut runs);
        let mut previous = None;
        clean(render(&pieces, Ignore::uniform(&runs), &mut previous))
    }

    fn pieces(&mut self, nodes: &[&Node]) -> Vec<Piece<'r>> {
        let mut out = Vec::new();
        for node in nodes {
            match node {
                Node::Content { page, mcid } => {
                    out.extend(self.runs_of(*page, *mcid).into_iter().map(Piece::Run));
                }
                Node::Annot(_) => {}
                Node::Elem(elem) => {
                    let kids = elem_kids(elem);
                    let wrap = match elem.tag {
                        "Artifact" => continue,
                        "Figure" | "Formula" => {
                            let inner = self.pieces(&kids);
                            if inner.is_empty() {
                                match elem.alt.as_deref().map(str::trim) {
                                    Some(alt) if !alt.is_empty() => {
                                        out.push(if elem.tag == "Figure" {
                                            Piece::Image(alt.to_owned())
                                        } else {
                                            Piece::Text(alt.to_owned())
                                        });
                                    }
                                    _ => {}
                                }
                            } else {
                                out.push(Piece::Wrap(Wrap::Plain, inner));
                            }
                            continue;
                        }
                        "Strong" => Wrap::Strong,
                        "Em" => Wrap::Emph,
                        "Code" => Wrap::Code,
                        "Link" => {
                            let uri = elem
                                .kids
                                .iter()
                                .find_map(|kid| match kid {
                                    Node::Annot(Some(target)) => {
                                        Some(self.resolve_annot_target(target))
                                    }
                                    _ => None,
                                })
                                .unwrap_or_default();
                            Wrap::Link(uri)
                        }
                        _ => Wrap::Plain,
                    };
                    let inner = self.pieces(&kids);
                    if !inner.is_empty() {
                        out.push(Piece::Wrap(wrap, inner));
                    }
                }
            }
        }
        out
    }

    fn resolve_annot_target(&self, target: &AnnotTarget) -> String {
        match target {
            AnnotTarget::Uri(uri) => uri.clone(),
            AnnotTarget::Named(name) => {
                if name.starts_with('#') {
                    name.clone()
                } else {
                    format!("#{name}")
                }
            }
            AnnotTarget::Explicit { page, y } => {
                // Compare exact Y-distance across named destinations, footnote
                // anchors, and headings so an exact footnote anchor is preferred
                // over a nearby heading on the same page.
                let mut best: Option<(f64, u8, &str)> = None;
                fn consider<'a>(
                    best: &mut Option<(f64, u8, &'a str)>,
                    dist: f64,
                    priority: u8,
                    id: &'a str,
                ) {
                    let better = match *best {
                        None => true,
                        Some((best_dist, best_prio, _)) => match dist.total_cmp(&best_dist) {
                            std::cmp::Ordering::Less => true,
                            std::cmp::Ordering::Equal => priority < best_prio,
                            std::cmp::Ordering::Greater => false,
                        },
                    };
                    if better {
                        *best = Some((dist, priority, id));
                    }
                }
                for (name, p, ny) in self.named_dests {
                    if *p != *page {
                        continue;
                    }
                    match (y, ny) {
                        (Some(ty), Some(ny)) => {
                            let d = (ty - ny).abs();
                            if d <= 24.0 {
                                consider(&mut best, d, 0, name);
                            }
                        }
                        (None, _) => consider(&mut best, 0.0, 0, name),
                        (Some(_), None) => consider(&mut best, 12.0, 2, name),
                    }
                }
                for (p, ny, id) in &self.note_targets {
                    if *p != *page {
                        continue;
                    }
                    let d = y.map_or(0.0, |ty| (ty - ny).abs());
                    if d <= 36.0 {
                        consider(&mut best, d, 1, id);
                    }
                }
                for (p, hy, id) in &self.heading_targets {
                    if *p != *page {
                        continue;
                    }
                    let d = y.map_or(0.0, |ty| (ty - hy).abs());
                    if d <= 30.0 {
                        consider(&mut best, d, 2, id);
                    }
                }
                if let Some((_, _, id)) = best {
                    return format!("#{id}");
                }
                format!("#page-{}", page + 1)
            }
        }
    }

    fn list(&mut self, elem: &Elem) -> Vec<Block> {
        let mut items: Vec<(Vec<Inline>, String, Vec<Block>)> = Vec::new();
        for kid in &elem.kids {
            match kid {
                Node::Elem(item) if item.tag == "LI" => {
                    let mut label_inlines = Vec::new();
                    let mut label = String::new();
                    let mut body = Vec::new();
                    let mut loose: Vec<&Node> = Vec::new();
                    for part in &item.kids {
                        match part {
                            Node::Elem(lbl) if lbl.tag == "Lbl" => {
                                let inlines = self.uniform_inlines(&elem_kids(lbl));
                                let text = text::plain(&inlines);
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    if !label.is_empty() {
                                        label.push(' ');
                                        label_inlines.push(Inline::Space);
                                    }
                                    label.push_str(trimmed);
                                    label_inlines.extend(inlines);
                                }
                            }
                            Node::Elem(lbody) if lbody.tag == "LBody" => {
                                body.extend(self.blocks(&loose));
                                loose.clear();
                                body.extend(self.blocks(&elem_kids(lbody)));
                            }
                            other => loose.push(other),
                        }
                    }
                    body.extend(self.blocks(&loose));
                    items.push((label_inlines, label, body));
                }
                Node::Elem(nested) if nested.tag == "L" => {
                    let blocks = self.list(nested);
                    match items.last_mut() {
                        Some((_, _, body)) => body.extend(blocks),
                        None => items.push((Vec::new(), String::new(), blocks)),
                    }
                }
                other => {
                    let blocks = self.blocks(&[other]);
                    if !blocks.is_empty() {
                        items.push((Vec::new(), String::new(), blocks));
                    }
                }
            }
        }
        if items.is_empty() {
            return Vec::new();
        }
        let labels: Vec<&str> = items.iter().map(|(_, label, _)| label.as_str()).collect();
        let attributes = ordered_attributes(&labels);
        if attributes.is_none() && items.iter().any(|(_, label, _)| is_definition_term(label)) {
            let def_items: Vec<(Vec<Inline>, Vec<Vec<Block>>)> = items
                .into_iter()
                .map(|(term, _, mut body)| {
                    if let [Block::Para(_)] = body.as_slice()
                        && let Some(Block::Para(inlines)) = body.pop()
                    {
                        body.push(Block::Plain(inlines));
                    }
                    (term, vec![body])
                })
                .collect();
            return vec![Block::DefinitionList(def_items)];
        }
        let mut bodies: Vec<Vec<Block>> = items
            .into_iter()
            .map(|(_, label, mut body)| {
                if label.is_empty() {
                    strip_marker(&mut body);
                }
                body
            })
            .collect();
        tighten(&mut bodies);
        vec![match attributes {
            Some(attributes) => Block::ordered_list(attributes, bodies),
            None => Block::BulletList(bodies),
        }]
    }

    fn table(&mut self, elem: &Elem) -> Vec<Block> {
        #[derive(Clone, Copy, PartialEq)]
        enum Section {
            Auto,
            Head,
            Body,
            Foot,
        }
        let mut rows: Vec<(Section, &Elem)> = Vec::new();
        let mut caption = Vec::new();
        for kid in &elem.kids {
            let Node::Elem(child) = kid else { continue };
            let section = match child.tag {
                "TR" => {
                    rows.push((Section::Auto, child));
                    continue;
                }
                "Caption" => {
                    caption = self.blocks(&elem_kids(child));
                    continue;
                }
                "THead" => Section::Head,
                "TBody" => Section::Body,
                "TFoot" => Section::Foot,
                _ => continue,
            };
            for row in &child.kids {
                if let Node::Elem(row) = row
                    && row.tag == "TR"
                {
                    rows.push((section, row));
                }
            }
        }
        let (mut head, mut body, mut foot) = (Vec::new(), Vec::new(), Vec::new());
        for (section, row) in rows {
            let cells: Vec<(&Elem, bool)> = row
                .kids
                .iter()
                .filter_map(|cell| match cell {
                    Node::Elem(cell) if cell.tag == "TH" || cell.tag == "TD" => {
                        Some((cell, cell.tag == "TH"))
                    }
                    _ => None,
                })
                .collect();
            // A cell with spans fills `col_span × row_span` grid cells, so
            // the spans take from the cell budget too.
            let grid_cells = cells
                .iter()
                .map(|(cell, _)| span(cell.col_span).saturating_mul(span(cell.row_span)))
                .fold(0usize, usize::saturating_add);
            if cells.is_empty() || grid_cells > self.cells_left {
                continue;
            }
            self.cells_left -= grid_cells;
            let all_header = cells.iter().all(|(_, header)| *header);
            let row = Row {
                attr: Attr::default(),
                cells: cells
                    .into_iter()
                    .map(|(cell, header)| self.cell(cell, header))
                    .collect(),
            };
            match section {
                Section::Head => head.push(row),
                Section::Foot => foot.push(row),
                Section::Body => body.push(row),
                Section::Auto if all_header && body.is_empty() => head.push(row),
                Section::Auto => body.push(row),
            }
        }
        let columns = head
            .iter()
            .chain(&body)
            .chain(&foot)
            .map(|row: &Row| {
                row.cells
                    .iter()
                    .map(|cell| cell.col_span.max(1))
                    .sum::<i64>()
            })
            .max()
            .unwrap_or(0);
        if columns == 0 {
            return Vec::new();
        }
        let bodies = if body.is_empty() {
            Vec::new()
        } else {
            vec![TableBody {
                body,
                ..TableBody::default()
            }]
        };
        vec![Block::Table(Box::new(Table {
            attr: Attr::default(),
            caption: Caption {
                short: None,
                long: caption,
            },
            col_specs: vec![ColSpec::default(); columns as usize],
            head: TableHead {
                attr: Attr::default(),
                rows: head,
            },
            bodies,
            foot: TableFoot {
                attr: Attr::default(),
                rows: foot,
            },
        }))]
    }

    fn cell(&mut self, cell: &Elem, header: bool) -> Cell {
        let kids = elem_kids(cell);
        let content = if kids.iter().all(|kid| is_inline(kid)) {
            let inlines = if header {
                self.uniform_inlines(&kids)
            } else {
                self.inlines(&kids, Ignore::default())
            };
            if inlines.is_empty() {
                Vec::new()
            } else {
                vec![Block::Plain(inlines)]
            }
        } else {
            let mut blocks = self.blocks(&kids);
            if let [Block::Para(_)] = blocks.as_slice()
                && let Some(Block::Para(inlines)) = blocks.pop()
            {
                blocks.push(Block::Plain(inlines));
            }
            blocks
        };
        Cell {
            col_span: cell.col_span,
            row_span: cell.row_span,
            content,
            ..Cell::default()
        }
    }
}

/// Returns `true` when a space belongs between two runs across a group/wrapper
/// boundary (where `assemble()` trims outer whitespace).
fn boundary_needs_space(before: &TextRun, after: &TextRun) -> bool {
    before.text.ends_with(char::is_whitespace)
        || after.text.starts_with(char::is_whitespace)
        || separator(before, after) == Separator::Space
}

/// Returns `true` when an `L` -> `LI` -> `Lbl` label is a definition term
/// rather than a bullet or checkbox list marker.
fn is_definition_term(label: &str) -> bool {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return false;
    }
    if matches!(
        trimmed,
        "-" | "--"
            | "*"
            | "+"
            | "•"
            | "–"
            | "—"
            | "◦"
            | "▪"
            | "▸"
            | "‣"
            | "⁃"
            | "○"
            | "●"
            | "■"
            | "□"
            | "☐"
            | "☑"
            | "☒"
            | "[ ]"
            | "[x]"
            | "[X]"
    ) {
        return false;
    }
    let mut chars = trimmed.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && super::layout::is_bullet(c)
    {
        return false;
    }
    true
}

/// Renders pieces as inlines. `previous` is the last run before the
/// pieces, for the space at the start.
fn render<'r>(
    pieces: &[Piece<'r>],
    ignore: Ignore,
    previous: &mut Option<&'r TextRun>,
) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut group: Vec<&'r TextRun> = Vec::new();
    let flush = |group: &mut Vec<&'r TextRun>,
                 out: &mut Vec<Inline>,
                 previous: &mut Option<&'r TextRun>| {
        if let Some(last) = group.last() {
            *previous = Some(*last);
            out.extend(assemble(group, ignore));
            group.clear();
        }
    };
    for piece in pieces {
        match piece {
            Piece::Run(run) => {
                if group.is_empty()
                    && let Some(before) = *previous
                    && boundary_needs_space(before, run)
                {
                    out.push(Inline::Space);
                }
                group.push(run);
            }
            Piece::Wrap(wrap, inner) => {
                flush(&mut group, &mut out, previous);
                if let (Some(before), Some(first)) = (*previous, first_run(inner))
                    && boundary_needs_space(before, first)
                {
                    out.push(Inline::Space);
                }
                let mut inner_ignore = ignore;
                match wrap {
                    Wrap::Strong => inner_ignore.bold = true,
                    Wrap::Emph => inner_ignore.italic = true,
                    Wrap::Code => inner_ignore.monospace = true,
                    Wrap::Plain | Wrap::Link(_) => {}
                }
                let mut inner_previous = None;
                let content = clean(render(inner, inner_ignore, &mut inner_previous));
                if let Some(last) = inner_previous {
                    *previous = Some(last);
                }
                if content.is_empty() {
                    continue;
                }
                match wrap {
                    Wrap::Plain => out.extend(content),
                    Wrap::Strong => out.push(Inline::Strong(content)),
                    Wrap::Emph => out.push(Inline::Emph(content)),
                    Wrap::Code => {
                        out.push(Inline::code(Attr::default(), text::plain(&content).into()));
                    }
                    Wrap::Link(uri) => {
                        out.push(Inline::link(
                            Attr::default(),
                            content,
                            Target::new(uri.as_str(), ""),
                        ));
                    }
                }
            }
            Piece::Image(alt) => {
                flush(&mut group, &mut out, previous);
                out.push(Inline::Space);
                out.push(image(alt));
                out.push(Inline::Space);
            }
            Piece::Text(value) => {
                flush(&mut group, &mut out, previous);
                out.push(Inline::Space);
                out.extend(words(value));
                out.push(Inline::Space);
            }
        }
    }
    flush(&mut group, &mut out, previous);
    out
}

fn collect_runs<'r>(pieces: &[Piece<'r>], out: &mut Vec<&'r TextRun>) {
    for piece in pieces {
        match piece {
            Piece::Run(run) => out.push(run),
            Piece::Wrap(_, inner) => collect_runs(inner, out),
            Piece::Image(_) | Piece::Text(_) => {}
        }
    }
}

fn first_run<'r>(pieces: &[Piece<'r>]) -> Option<&'r TextRun> {
    pieces.iter().find_map(|piece| match piece {
        Piece::Run(run) => Some(*run),
        Piece::Wrap(_, inner) => first_run(inner),
        Piece::Image(_) | Piece::Text(_) => None,
    })
}

/// Joins the runs of a code block into lines. A larger baseline gap
/// between two lines gives empty lines.
fn code_text(runs: &[&TextRun]) -> String {
    let mut lines: Vec<(f64, f64, String)> = Vec::new();
    let mut previous: Option<&TextRun> = None;
    for run in runs {
        match (previous, lines.last_mut()) {
            (Some(before), Some((_, _, line))) if text::same_line(before, run) => {
                if separator(before, run) == Separator::Space {
                    line.push(' ');
                }
                line.push_str(&run.text);
            }
            _ => lines.push((run.y, run.font_size, run.text.clone())),
        }
        previous = Some(run);
    }
    let first_size = lines.first().map_or(0.1, |l| l.1.max(0.1));
    let step = lines
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] => Some(a.0 - b.0),
            _ => None,
        })
        .filter(|delta| *delta > 0.5 * first_size)
        .fold(f64::INFINITY, f64::min);
    let mut out = String::new();
    let mut prev_y: Option<f64> = None;
    for &(y, _, ref line) in &lines {
        if let Some(py) = prev_y {
            out.push('\n');
            let delta = py - y;
            if step.is_finite() && delta > step * 1.5 {
                let blank = ((delta / step).round() as usize).saturating_sub(1).min(10);
                for _ in 0..blank {
                    out.push('\n');
                }
            }
        }
        prev_y = Some(y);
        out.push_str(line.trim_end());
    }
    out
}

/// Removes a bullet character at the start of the first paragraph.
fn strip_marker(body: &mut [Block]) {
    let Some(Block::Para(inlines) | Block::Plain(inlines)) = body.first_mut() else {
        return;
    };
    let Some(Inline::Str(first)) = inlines.first_mut() else {
        return;
    };
    let Some(c) = first.chars().next() else {
        return;
    };
    if !super::layout::is_bullet(c) {
        return;
    }
    first.drain(..c.len_utf8());
    if first.is_empty() {
        let drop = if matches!(inlines.get(1), Some(Inline::Space)) {
            2
        } else {
            1
        };
        let mut i = 0;
        inlines.retain(|_| {
            let keep = i >= drop;
            i += 1;
            keep
        });
    }
}

/// Makes a list tight when each item has at most one paragraph: the
/// paragraphs become plain blocks.
pub(crate) fn tighten(bodies: &mut [Vec<Block>]) {
    let tight = bodies.iter().all(|body| {
        body.iter()
            .filter(|block| matches!(block, Block::Para(_)))
            .count()
            <= 1
            && !matches!(body.get(1), Some(Block::Para(_)))
    });
    if !tight {
        return;
    }
    for body in bodies {
        if let Some(block) = body.first_mut()
            && let Block::Para(inlines) = block
        {
            *block = Block::Plain(std::mem::take(inlines));
        }
    }
}

/// Returns ordered list attributes when each label is a number, a letter
/// or a roman number with a delimiter.
pub(crate) fn ordered_attributes(labels: &[&str]) -> Option<ListAttributes> {
    let first = labels.first()?;
    let delim = if first.starts_with('(') && first.ends_with(')') {
        ListNumberDelim::TwoParens
    } else if first.ends_with(')') {
        ListNumberDelim::OneParen
    } else if first.ends_with('.') {
        ListNumberDelim::Period
    } else {
        return None;
    };
    let core = |label: &str| -> Option<String> {
        let label = label.trim();
        let label = label.strip_prefix('(').unwrap_or(label);
        let label = label
            .strip_suffix(')')
            .or_else(|| label.strip_suffix('.'))?;
        (!label.is_empty()).then(|| label.to_owned())
    };
    let cores: Vec<String> = labels
        .iter()
        .map(|label| core(label))
        .collect::<Option<_>>()?;
    let first_core = cores.first()?;
    let (style, start) = if cores
        .iter()
        .all(|core| core.bytes().all(|b| b.is_ascii_digit()))
    {
        (ListNumberStyle::Decimal, first_core.parse().ok()?)
    } else if (first_core == "i" || first_core == "I")
        && cores.iter().all(|core| roman(core).is_some())
    {
        let style = if first_core == "i" {
            ListNumberStyle::LowerRoman
        } else {
            ListNumberStyle::UpperRoman
        };
        (style, 1)
    } else if cores
        .iter()
        .all(|core| core.len() == 1 && core.bytes().all(|b| b.is_ascii_lowercase()))
    {
        (
            ListNumberStyle::LowerAlpha,
            i64::from(first_core.as_bytes().first().copied().unwrap_or(b'a') - b'a') + 1,
        )
    } else if cores
        .iter()
        .all(|core| core.len() == 1 && core.bytes().all(|b| b.is_ascii_uppercase()))
    {
        (
            ListNumberStyle::UpperAlpha,
            i64::from(first_core.as_bytes().first().copied().unwrap_or(b'A') - b'A') + 1,
        )
    } else {
        return None;
    };
    Some(ListAttributes {
        start,
        style,
        delim,
    })
}

fn roman(text: &str) -> Option<i64> {
    let mut total = 0i64;
    let mut previous = 0i64;
    for c in text.chars().rev() {
        let value = match c.to_ascii_lowercase() {
            'i' => 1,
            'v' => 5,
            'x' => 10,
            'l' => 50,
            'c' => 100,
            _ => return None,
        };
        if value < previous {
            total -= value;
        } else {
            total += value;
            previous = value;
        }
    }
    (total > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_labels_give_list_attributes() {
        let attributes = ordered_attributes(&["1.", "2.", "3."]).unwrap();
        assert_eq!(attributes.start, 1);
        assert_eq!(attributes.style, ListNumberStyle::Decimal);
        assert_eq!(attributes.delim, ListNumberDelim::Period);
        let alpha = ordered_attributes(&["b)", "c)"]).unwrap();
        assert_eq!(alpha.style, ListNumberStyle::LowerAlpha);
        assert_eq!(alpha.start, 2);
        assert_eq!(
            ordered_attributes(&["i.", "ii.", "iii."]).unwrap().style,
            ListNumberStyle::LowerRoman
        );
        assert!(ordered_attributes(&["\u{2022}", "\u{2022}"]).is_none());
    }
}
