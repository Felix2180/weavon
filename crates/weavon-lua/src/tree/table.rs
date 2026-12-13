//! Shared captions, cells, rows and table sections of the document tree.

use super::*;

/// Shared caption.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SCaptionData {
    pub(crate) short: Option<Vec<SInline>>,
    pub(crate) long: Vec<SBlock>,
}

#[derive(Debug)]
struct SCaptionInner {
    data: SCaptionData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

#[derive(Debug, Clone)]
pub(crate) struct SCaption(Rc<SCaptionInner>);

impl PartialEq for SCaption {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

fn caption_stats_and_heap(data: &SCaptionData) -> (Stats, usize) {
    let short = data.short.as_deref().map(inlines_stats).unwrap_or_default();
    let long = blocks_stats(&data.long);
    let stats = Stats {
        child_height: short.list_height.max(long.list_height),
        expanded_nodes: short.expanded_nodes.saturating_add(long.expanded_nodes),
        expanded_bytes: short.expanded_bytes.saturating_add(long.expanded_bytes),
    };
    let short_cap = data
        .short
        .as_ref()
        .map_or(0, |v| v.capacity().saturating_mul(size_of::<SInline>()));
    let heap = size_of::<SCaptionInner>()
        .saturating_add(short_cap)
        .saturating_add(data.long.capacity().saturating_mul(size_of::<SBlock>()));
    (stats, heap)
}

impl SCaption {
    pub(crate) fn new_lua(lua: &Lua, data: SCaptionData) -> mlua::Result<Self> {
        let (stats, heap) = caption_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SCaptionInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: SCaptionData) -> Peek<Self> {
        let (stats, heap) = caption_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SCaptionInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &SCaptionData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, cap: &Caption) -> mlua::Result<Self> {
        let short = match &cap.short {
            Some(s) => Some(inlines_from_ast(lua, s)?),
            None => None,
        };
        Self::new_lua(
            lua,
            SCaptionData {
                short,
                long: blocks_from_ast(lua, &cap.long)?,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> Caption {
        Caption {
            short: self.0.data.short.as_deref().map(inlines_to_ast),
            long: blocks_to_ast(&self.0.data.long),
        }
    }
}

/// Shared table cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SCellData {
    pub(crate) attr: Attr,
    pub(crate) align: Alignment,
    pub(crate) row_span: i64,
    pub(crate) col_span: i64,
    pub(crate) content: Vec<SBlock>,
}

#[derive(Debug)]
struct SCellInner {
    data: SCellData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

#[derive(Debug, Clone)]
pub(crate) struct SCell(Rc<SCellInner>);

impl PartialEq for SCell {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

fn cell_stats_and_heap(data: &SCellData) -> (Stats, usize) {
    let (an, ab) = attr_counts(&data.attr);
    let ls = blocks_stats(&data.content);
    let stats = Stats {
        child_height: ls.list_height,
        expanded_nodes: 1usize.saturating_add(an).saturating_add(ls.expanded_nodes),
        expanded_bytes: ab.saturating_add(ls.expanded_bytes),
    };
    let heap = size_of::<SCellInner>()
        .saturating_add(attr_heap_bytes(&data.attr))
        .saturating_add(data.content.capacity().saturating_mul(size_of::<SBlock>()));
    (stats, heap)
}

impl SCell {
    pub(crate) fn new_lua(lua: &Lua, data: SCellData) -> mlua::Result<Self> {
        let (stats, heap) = cell_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SCellInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: SCellData) -> Peek<Self> {
        let (stats, heap) = cell_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SCellInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &SCellData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, cell: &AstCell) -> mlua::Result<Self> {
        Self::new_lua(
            lua,
            SCellData {
                attr: cell.attr.clone(),
                align: cell.align,
                row_span: cell.row_span,
                col_span: cell.col_span,
                content: blocks_from_ast(lua, &cell.content)?,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> AstCell {
        AstCell {
            attr: self.0.data.attr.clone(),
            align: self.0.data.align,
            row_span: self.0.data.row_span,
            col_span: self.0.data.col_span,
            content: blocks_to_ast(&self.0.data.content),
        }
    }
}

/// Shared table row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SRowData {
    pub(crate) attr: Attr,
    pub(crate) cells: Vec<SCell>,
}

#[derive(Debug)]
struct SRowInner {
    data: SRowData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

#[derive(Debug, Clone)]
pub(crate) struct SRow(Rc<SRowInner>);

impl PartialEq for SRow {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

fn row_stats_and_heap(data: &SRowData) -> (Stats, usize) {
    let (an, ab) = attr_counts(&data.attr);
    let mut height = 0u32;
    let mut nodes = 1usize.saturating_add(an);
    let mut bytes = ab;
    for cell in &data.cells {
        let s = cell.stats();
        height = height.max(s.child_height);
        nodes = nodes.saturating_add(s.expanded_nodes);
        bytes = bytes.saturating_add(s.expanded_bytes);
    }
    let stats = Stats {
        child_height: height,
        expanded_nodes: nodes,
        expanded_bytes: bytes,
    };
    let heap = size_of::<SRowInner>()
        .saturating_add(attr_heap_bytes(&data.attr))
        .saturating_add(data.cells.capacity().saturating_mul(size_of::<SCell>()));
    (stats, heap)
}

impl SRow {
    pub(crate) fn new_lua(lua: &Lua, data: SRowData) -> mlua::Result<Self> {
        let (stats, heap) = row_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SRowInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: SRowData) -> Peek<Self> {
        let (stats, heap) = row_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SRowInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &SRowData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, row: &Row) -> mlua::Result<Self> {
        let mut cells = Vec::with_capacity(row.cells.len());
        for cell in &row.cells {
            cells.push(SCell::from_ast(lua, cell)?);
        }
        Self::new_lua(
            lua,
            SRowData {
                attr: row.attr.clone(),
                cells,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> Row {
        Row {
            attr: self.0.data.attr.clone(),
            cells: self.0.data.cells.iter().map(SCell::to_ast).collect(),
        }
    }
}

fn rows_from_ast(lua: &Lua, rows: &[Row]) -> mlua::Result<Vec<SRow>> {
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(SRow::from_ast(lua, row)?);
    }
    Ok(out)
}

fn rows_to_ast(rows: &[SRow]) -> Vec<Row> {
    rows.iter().map(SRow::to_ast).collect()
}

fn rows_stats(rows: &[SRow]) -> Stats {
    let mut height = 0u32;
    let mut nodes = 0usize;
    let mut bytes = 0usize;
    for row in rows {
        let s = row.stats();
        height = height.max(s.child_height);
        nodes = nodes.saturating_add(s.expanded_nodes);
        bytes = bytes.saturating_add(s.expanded_bytes);
    }
    Stats {
        child_height: height,
        expanded_nodes: nodes,
        expanded_bytes: bytes,
    }
}

/// Shared `TableHead` / `TableFoot`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct STableSectionData {
    pub(crate) attr: Attr,
    pub(crate) rows: Vec<SRow>,
}

#[derive(Debug)]
struct STableSectionInner {
    data: STableSectionData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

fn section_stats_and_heap(data: &STableSectionData) -> (Stats, usize) {
    let (an, ab) = attr_counts(&data.attr);
    let rs = rows_stats(&data.rows);
    let stats = Stats {
        child_height: rs.child_height,
        expanded_nodes: an.saturating_add(rs.expanded_nodes),
        expanded_bytes: ab.saturating_add(rs.expanded_bytes),
    };
    let heap = size_of::<STableSectionInner>()
        .saturating_add(attr_heap_bytes(&data.attr))
        .saturating_add(data.rows.capacity().saturating_mul(size_of::<SRow>()));
    (stats, heap)
}

#[derive(Debug, Clone)]
pub(crate) struct STableHead(Rc<STableSectionInner>);

impl PartialEq for STableHead {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

impl STableHead {
    pub(crate) fn new_lua(lua: &Lua, data: STableSectionData) -> mlua::Result<Self> {
        let (stats, heap) = section_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(STableSectionInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: STableSectionData) -> Peek<Self> {
        let (stats, heap) = section_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(STableSectionInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &STableSectionData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, head: &TableHead) -> mlua::Result<Self> {
        Self::new_lua(
            lua,
            STableSectionData {
                attr: head.attr.clone(),
                rows: rows_from_ast(lua, &head.rows)?,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> TableHead {
        TableHead {
            attr: self.0.data.attr.clone(),
            rows: rows_to_ast(&self.0.data.rows),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct STableFoot(Rc<STableSectionInner>);

impl PartialEq for STableFoot {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

impl STableFoot {
    pub(crate) fn new_lua(lua: &Lua, data: STableSectionData) -> mlua::Result<Self> {
        let (stats, heap) = section_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(STableSectionInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: STableSectionData) -> Peek<Self> {
        let (stats, heap) = section_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(STableSectionInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &STableSectionData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, foot: &TableFoot) -> mlua::Result<Self> {
        Self::new_lua(
            lua,
            STableSectionData {
                attr: foot.attr.clone(),
                rows: rows_from_ast(lua, &foot.rows)?,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> TableFoot {
        TableFoot {
            attr: self.0.data.attr.clone(),
            rows: rows_to_ast(&self.0.data.rows),
        }
    }
}

/// Shared `TableBody`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct STableBodyData {
    pub(crate) attr: Attr,
    pub(crate) row_head_columns: i64,
    pub(crate) head: Vec<SRow>,
    pub(crate) body: Vec<SRow>,
}

#[derive(Debug)]
struct STableBodyInner {
    data: STableBodyData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

#[derive(Debug, Clone)]
pub(crate) struct STableBody(Rc<STableBodyInner>);

impl PartialEq for STableBody {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

fn body_stats_and_heap(data: &STableBodyData) -> (Stats, usize) {
    let (an, ab) = attr_counts(&data.attr);
    let hs = rows_stats(&data.head);
    let bs = rows_stats(&data.body);
    let stats = Stats {
        child_height: hs.child_height.max(bs.child_height),
        expanded_nodes: an
            .saturating_add(hs.expanded_nodes)
            .saturating_add(bs.expanded_nodes),
        expanded_bytes: ab
            .saturating_add(hs.expanded_bytes)
            .saturating_add(bs.expanded_bytes),
    };
    let heap = size_of::<STableBodyInner>()
        .saturating_add(attr_heap_bytes(&data.attr))
        .saturating_add(data.head.capacity().saturating_mul(size_of::<SRow>()))
        .saturating_add(data.body.capacity().saturating_mul(size_of::<SRow>()));
    (stats, heap)
}

impl STableBody {
    pub(crate) fn new_lua(lua: &Lua, data: STableBodyData) -> mlua::Result<Self> {
        let (stats, heap) = body_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(STableBodyInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: STableBodyData) -> Peek<Self> {
        let (stats, heap) = body_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(STableBodyInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &STableBodyData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, body: &TableBody) -> mlua::Result<Self> {
        Self::new_lua(
            lua,
            STableBodyData {
                attr: body.attr.clone(),
                row_head_columns: body.row_head_columns,
                head: rows_from_ast(lua, &body.head)?,
                body: rows_from_ast(lua, &body.body)?,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> TableBody {
        TableBody {
            attr: self.0.data.attr.clone(),
            row_head_columns: self.0.data.row_head_columns,
            head: rows_to_ast(&self.0.data.head),
            body: rows_to_ast(&self.0.data.body),
        }
    }
}
