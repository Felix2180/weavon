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

use weavon_ast::{
    Attr, Block, Caption, Cell, ColSpec, Inline, ListAttributes, ListNumberDelim, ListNumberStyle,
    Row, Table, TableBody, TableFoot, TableHead, Target,
};
use weavon_core::{Error, Result};

use super::budget::Budget;
use super::content::{PageContent, TextRun};
use super::document::Document;
use super::parser::{Dict, Object};
use super::text::{self, Ignore, Separator, assemble, clean, separator, words};

/// The largest number of structure nodes.
const MAX_NODES: usize = 500_000;

/// The standard structure types of PDF 1.7 and PDF 2.0.
const STANDARD: &[&str] = &[
    "Annot",
    "Art",
    "Artifact",
    "Aside",
    "BibEntry",
    "BlockQuote",
    "Caption",
    "Code",
    "Div",
    "Document",
    "DocumentFragment",
    "Em",
    "FENote",
    "Figure",
    "Form",
    "Formula",
    "H",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "Index",
    "L",
    "LBody",
    "LI",
    "Lbl",
    "Link",
    "NonStruct",
    "Note",
    "P",
    "Part",
    "Private",
    "Quote",
    "RB",
    "RP",
    "RT",
    "Reference",
    "Ruby",
    "Sect",
    "Span",
    "Strong",
    "Sub",
    "TBody",
    "TD",
    "TFoot",
    "TH",
    "THead",
    "TOC",
    "TOCI",
    "TR",
    "Table",
    "Title",
    "WP",
    "WT",
    "Warichu",
];

/// Structure types whose content is inline content.
const INLINE: &[&str] = &[
    "Annot",
    "Em",
    "Figure",
    "Formula",
    "Link",
    "Quote",
    "RB",
    "RP",
    "RT",
    "Reference",
    "Ruby",
    "Span",
    "Strong",
    "Sub",
    "WP",
    "WT",
    "Warichu",
];

/// Structure types that only group other elements.
const CONTAINERS: &[&str] = &[
    "Art",
    "Aside",
    "Document",
    "DocumentFragment",
    "Index",
    "NonStruct",
    "Part",
    "Private",
    "Sect",
    "TOC",
];

/// One structure element.
#[derive(Debug)]
pub(crate) struct Elem {
    /// The standard structure type, after `/RoleMap`. A type that does not
    /// map to a standard type is `Span`.
    tag: &'static str,
    alt: Option<String>,
    col_span: i64,
    row_span: i64,
    kids: Vec<Node>,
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
    /// An annotation, with the URI of a link annotation.
    Annot(Option<String>),
}

enum WalkError {
    Hard(Error),
    Invalid(String),
}

impl From<Error> for WalkError {
    fn from(error: Error) -> Self {
        WalkError::Hard(error)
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
    /// The number of alternate texts and link targets that the reader
    /// dropped because the text budget was used up.
    pub(crate) dropped_text: usize,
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
    let result = match root.get("K") {
        Some(kids) => walker.kids(kids, None, 0),
        None => Ok(Vec::new()),
    };
    let dropped_text = walker.dropped_text;
    match result {
        Ok(nodes) => Ok(Some(Ok(Tree {
            nodes,
            dropped_text,
        }))),
        Err(WalkError::Invalid(message)) => Ok(Some(Err(message))),
        Err(WalkError::Hard(error)) => Err(error),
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
            return Err(WalkError::Invalid("the structure tree has a cycle".into()));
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
            return Err(WalkError::Invalid(format!(
                "the structure tree has more than {MAX_NODES} nodes"
            )));
        }
        if self.nodes.is_multiple_of(1024) {
            self.document.check_deadline()?;
        }
        if depth > self.max_depth {
            return Err(WalkError::Invalid(format!(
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
                let action = self.document.lookup_dict(&annotation, "A")?;
                let uri = self.document.lookup(&action, "URI")?;
                return Ok(Some(Node::Annot(self.text(&uri))));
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
        let (col_span, row_span) = self.spans(dict)?;
        let kids = match dict.get("K") {
            Some(kids) => self.kids(kids, page, depth + 1)?,
            None => Vec::new(),
        };
        Ok(Some(Node::Elem(Elem {
            tag,
            alt,
            col_span,
            row_span,
            kids,
        })))
    }

    fn spans(&mut self, dict: &Dict) -> Walk<(i64, i64)> {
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
        Ok((get("ColSpan"), get("RowSpan")))
    }

    /// Follows `/RoleMap` to a standard structure type. The result is an
    /// entry of [`STANDARD`], so no element allocates its type name.
    fn standard(&self, tag: &str) -> &'static str {
        let mut current = tag;
        for _ in 0..16 {
            if let Some(standard) = STANDARD.iter().find(|&&name| name == current) {
                return standard;
            }
            match self.role_map.get(current).and_then(Object::as_name) {
                Some(next) if next != current => current = next,
                _ => break,
            }
        }
        "Span"
    }
}

// Blocks.

/// The blocks of a structure tree, each with its first page, and the
/// pages whose text the tree uses.
pub(crate) struct Built {
    pub(crate) blocks: Vec<(Option<usize>, Block)>,
    pub(crate) used_pages: HashSet<usize>,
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
    runs: HashMap<(usize, i64), Vec<&'r TextRun>>,
    used_pages: HashSet<usize>,
    cells_left: usize,
}

/// Converts a structure tree to blocks.
pub(crate) fn build(nodes: &[Node], contents: &[PageContent], max_cells: usize) -> Built {
    let mut runs: HashMap<(usize, i64), Vec<&TextRun>> = HashMap::new();
    for (page, content) in contents.iter().enumerate() {
        for run in &content.runs {
            if let (Some(mcid), false) = (run.mcid, run.is_artifact) {
                runs.entry((page, mcid)).or_default().push(run);
            }
        }
    }
    let mut builder = Builder {
        runs,
        used_pages: HashSet::new(),
        cells_left: max_cells,
    };
    let mut blocks = Vec::new();
    let refs: Vec<&Node> = nodes.iter().collect();
    builder.top(&refs, &mut blocks);
    Built {
        blocks,
        used_pages: builder.used_pages,
    }
}

fn is_inline(node: &Node) -> bool {
    match node {
        Node::Content { .. } | Node::Annot(_) => true,
        Node::Elem(elem) => INLINE.contains(&elem.tag),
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
        match self.runs.remove(&(page, mcid)) {
            Some(runs) if !runs.is_empty() => {
                self.used_pages.insert(page);
                runs
            }
            _ => Vec::new(),
        }
    }

    /// Adds the blocks of top-level nodes. Containers open, so each block
    /// gets its own first page.
    fn top(&mut self, nodes: &[&Node], out: &mut Vec<(Option<usize>, Block)>) {
        let mut index = 0;
        while index < nodes.len() {
            let node = nodes[index];
            if let Node::Elem(elem) = node
                && CONTAINERS.contains(&elem.tag)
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
            let page = nodes[index..end].iter().find_map(|node| first_page(node));
            for block in self.blocks(&nodes[index..end]) {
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
                let inlines = self.inlines(&nodes[index..end], Ignore::default());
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
                vec![Block::header(level, Attr::default(), inlines)]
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
                    figure = Some(child.alt.clone().filter(|alt| !alt.trim().is_empty())?);
                }
                Node::Elem(child) if child.tag == "Caption" && caption.is_none() => {
                    caption = Some(child);
                }
                _ => return None,
            }
        }
        let (alt, caption) = (figure?, caption?);
        let long = self.blocks(&elem_kids(caption));
        Some(Block::figure(
            Attr::default(),
            Caption { short: None, long },
            vec![Block::Plain(vec![image(&alt)])],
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
                                    Node::Annot(Some(uri)) => Some(uri.clone()),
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

    fn list(&mut self, elem: &Elem) -> Vec<Block> {
        let mut items: Vec<(String, Vec<Block>)> = Vec::new();
        for kid in &elem.kids {
            match kid {
                Node::Elem(item) if item.tag == "LI" => {
                    let mut label = String::new();
                    let mut body = Vec::new();
                    let mut loose: Vec<&Node> = Vec::new();
                    for part in &item.kids {
                        match part {
                            Node::Elem(lbl) if lbl.tag == "Lbl" => {
                                let inlines = self.inlines(&elem_kids(lbl), Ignore::default());
                                label.push_str(text::plain(&inlines).trim());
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
                    items.push((label, body));
                }
                Node::Elem(nested) if nested.tag == "L" => {
                    let blocks = self.list(nested);
                    match items.last_mut() {
                        Some((_, body)) => body.extend(blocks),
                        None => items.push((String::new(), blocks)),
                    }
                }
                other => {
                    let blocks = self.blocks(&[other]);
                    if !blocks.is_empty() {
                        items.push((String::new(), blocks));
                    }
                }
            }
        }
        if items.is_empty() {
            return Vec::new();
        }
        let labels: Vec<&str> = items.iter().map(|(label, _)| label.as_str()).collect();
        let attributes = ordered_attributes(&labels);
        let mut bodies: Vec<Vec<Block>> = items
            .into_iter()
            .map(|(label, mut body)| {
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
                    && separator(before, run) == Separator::Space
                {
                    out.push(Inline::Space);
                }
                group.push(run);
            }
            Piece::Wrap(wrap, inner) => {
                flush(&mut group, &mut out, previous);
                if let (Some(before), Some(first)) = (*previous, first_run(inner))
                    && separator(before, first) == Separator::Space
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
    let step = lines
        .windows(2)
        .map(|pair| pair[0].0 - pair[1].0)
        .filter(|delta| *delta > 0.5 * lines[0].1.max(0.1))
        .fold(f64::INFINITY, f64::min);
    let mut out = String::new();
    for (index, (y, _, line)) in lines.iter().enumerate() {
        if index > 0 {
            out.push('\n');
            let delta = lines[index - 1].0 - y;
            if step.is_finite() && delta > step * 1.5 {
                let blank = ((delta / step).round() as usize).saturating_sub(1).min(10);
                for _ in 0..blank {
                    out.push('\n');
                }
            }
        }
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
        inlines.remove(0);
        if matches!(inlines.first(), Some(Inline::Space)) {
            inlines.remove(0);
        }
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
            i64::from(first_core.as_bytes()[0] - b'a') + 1,
        )
    } else if cores
        .iter()
        .all(|core| core.len() == 1 && core.bytes().all(|b| b.is_ascii_uppercase()))
    {
        (
            ListNumberStyle::UpperAlpha,
            i64::from(first_core.as_bytes()[0] - b'A') + 1,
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
