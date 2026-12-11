//! Reference-counted copy-on-write document tree for `weavon-lua`.
//!
//! Converting between `weavon_ast` and this shared representation once at the
//! boundary of a Lua filter lets every push to Lua, unmodified return from Lua,
//! `:clone()`, depth check, and DAG-expansion check run in `O(1)` time per
//! node instead of deep-cloning subtrees at every level (I-LUA-11).
//!
//! Every heap allocation inside this tree is accounted against
//! [`RuntimeLimits::max_memory`](crate::RuntimeLimits::max_memory) via
//! [`AstMemory`] and released on `Drop` when Lua collects unreachable userdata
//! (I-LUA-07).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::mem::size_of;
use std::rc::Rc;

use mlua::{Lua, WeakLua};
use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell as AstCell, Citation, CitationMode, ColSpec, Format,
    Inline, ListAttributes, MathType, Meta, MetaValue, Pandoc, QuoteType, Row, Table, TableBody,
    TableFoot, TableHead, Target, Text,
};

use crate::peek::{Cx, Peek, PeekError};
use crate::runtime::RuntimeLimits;

/// Cached structural statistics stored on every shared AST node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Stats {
    /// Number of list nesting levels strictly below this node, matching
    /// `walk::check_list`. A leaf (`Str`, `Space`, `HorizontalRule`) has `0`;
    /// an empty container (`Div {}`) has `0`; `Emph { Str "a" }` has `1`.
    pub(crate) child_height: u32,
    /// Logical expanded node count of this subtree (saturating sum).
    pub(crate) expanded_nodes: usize,
    /// Logical expanded string byte count of this subtree (saturating sum).
    pub(crate) expanded_bytes: usize,
}

/// Summary statistics of a slice of child nodes (`Vec<SInline>` or `Vec<SBlock>`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ListStats {
    /// Nesting height of the list itself (`0` when empty, else `1 + max(child_height)`).
    pub(crate) list_height: u32,
    /// Sum of logical expanded node counts of the list elements.
    pub(crate) expanded_nodes: usize,
    /// Sum of logical expanded string byte counts of the list elements.
    pub(crate) expanded_bytes: usize,
}

impl ListStats {
    pub(crate) fn combine(self, other: Self) -> Self {
        Self {
            list_height: self.list_height.max(other.list_height),
            expanded_nodes: self.expanded_nodes.saturating_add(other.expanded_nodes),
            expanded_bytes: self.expanded_bytes.saturating_add(other.expanded_bytes),
        }
    }
}

/// Live Rust AST heap byte tracker attached to one Lua state (I-LUA-07).
#[derive(Clone)]
pub(crate) struct AstMemory {
    used: Rc<Cell<usize>>,
    #[cfg(test)]
    total_allocated: Rc<Cell<usize>>,
    limit: Option<usize>,
}

impl AstMemory {
    pub(crate) fn new(limit: Option<usize>) -> Self {
        Self {
            used: Rc::new(Cell::new(0)),
            #[cfg(test)]
            total_allocated: Rc::new(Cell::new(0)),
            limit,
        }
    }

    pub(crate) fn used_rc(&self) -> Rc<Cell<usize>> {
        Rc::clone(&self.used)
    }

    #[cfg(test)]
    pub(crate) fn total_allocated_bytes(&self) -> usize {
        self.total_allocated.get()
    }
}

/// Drop guard decrementing [`AstMemory::used`] when a shared node is freed.
pub(crate) struct AstAlloc {
    used: Rc<Cell<usize>>,
    bytes: usize,
    limit: Option<usize>,
    lua: WeakLua,
}

impl AstAlloc {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }
}

impl std::fmt::Debug for AstAlloc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AstAlloc")
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl Drop for AstAlloc {
    fn drop(&mut self) {
        self.used.set(self.used.get().saturating_sub(self.bytes));
        if let Some(lua) = self.lua.try_upgrade() {
            sync_lua_heap_limit(&lua, self.limit, self.used.get());
        }
    }
}

/// Gives the Lua heap the part of `max_memory` that host allocations do not
/// use, so that the Lua heap and the host together stay inside `max_memory`.
/// The Lua allocator of `mlua` refuses an allocation above this limit.
fn sync_lua_heap_limit(lua: &Lua, limit: Option<usize>, host_used: usize) {
    if let Some(limit) = limit {
        // A limit of 0 means "no limit" in `mlua`. The smallest limit is 1.
        let _ = lua.set_memory_limit(limit.saturating_sub(host_used).max(1));
    }
}

fn memory_tracker(lua: &Lua) -> AstMemory {
    if let Some(mem) = lua.app_data_ref::<AstMemory>() {
        return AstMemory::clone(&mem);
    }
    let limit = lua
        .app_data_ref::<RuntimeLimits>()
        .and_then(|limits| limits.max_memory);
    let mem = AstMemory::new(limit);
    lua.set_app_data(mem.clone());
    mem
}

/// Checks that `lua.used_memory() + host_used + extra_bytes` fits inside
/// `max_memory`, collecting Lua garbage twice before failing with Lua's
/// standard `"not enough memory"`.
pub(crate) fn check_can_alloc_lua(lua: &Lua, extra_bytes: usize) -> mlua::Result<()> {
    let tracker = memory_tracker(lua);
    if let Some(limit) = tracker.limit {
        let exceeds = |used: usize| {
            lua.used_memory()
                .saturating_add(used)
                .saturating_add(extra_bytes)
                > limit
        };
        if exceeds(tracker.used.get()) {
            let _ = lua.gc_collect();
            let _ = lua.gc_collect();
            if exceeds(tracker.used.get()) {
                return Err(mlua::Error::MemoryError("not enough memory".into()));
            }
        }
    }
    Ok(())
}

/// Checks `check_can_alloc_lua` inside a `Peek` conversion.
pub(crate) fn check_can_alloc_peek(cx: &Cx, extra_bytes: usize) -> Peek<()> {
    check_can_alloc_lua(cx.lua, extra_bytes).map_err(|err| match err {
        mlua::Error::MemoryError(msg) => PeekError::string_error(msg),
        other => other.into(),
    })
}

/// Returns the remaining bytes available under `max_memory` (Lua + host), or
/// `None` when no memory limit is set.
pub(crate) fn remaining_memory(lua: &Lua) -> Option<usize> {
    let tracker = memory_tracker(lua);
    let limit = tracker.limit?;
    Some(limit.saturating_sub(lua.used_memory().saturating_add(tracker.used.get())))
}

/// Accounts `bytes` of new Rust AST/host heap allocation against `max_memory`.
/// Triggers Lua GC twice before failing with Lua's standard `"not enough memory"`.
pub(crate) fn alloc_lua(lua: &Lua, bytes: usize) -> mlua::Result<Option<AstAlloc>> {
    check_can_alloc_lua(lua, bytes)?;
    let tracker = memory_tracker(lua);
    tracker.used.set(tracker.used.get().saturating_add(bytes));
    sync_lua_heap_limit(lua, tracker.limit, tracker.used.get());
    #[cfg(test)]
    tracker
        .total_allocated
        .set(tracker.total_allocated.get().saturating_add(bytes));
    Ok(Some(AstAlloc {
        used: tracker.used,
        bytes,
        limit: tracker.limit,
        lua: lua.weak(),
    }))
}

/// The bytes of host data that stays until the state ends, for example the
/// warnings in the log of the conversion.
struct Kept(AstAlloc);

/// Counts `bytes` of host data that stays until the state ends against
/// `max_memory`.
pub(crate) fn keep_lua(lua: &Lua, bytes: usize) -> mlua::Result<()> {
    let Some(mut alloc) = alloc_lua(lua, bytes)? else {
        return Ok(());
    };
    let added = lua.app_data_mut::<Kept>().map(|mut kept| {
        kept.0.bytes = kept
            .0
            .bytes
            .saturating_add(std::mem::take(&mut alloc.bytes));
    });
    if added.is_none() {
        lua.set_app_data(Kept(alloc));
    }
    Ok(())
}

/// Accounts `bytes` of new Rust AST/host allocation inside a `Peek` conversion.
pub(crate) fn alloc_peek(cx: &Cx, bytes: usize) -> Peek<Option<AstAlloc>> {
    alloc_lua(cx.lua, bytes).map_err(|err| match err {
        mlua::Error::MemoryError(msg) => PeekError::string_error(msg),
        other => other.into(),
    })
}

/// Per-`Rc` allocation overhead: 16-byte `RcBox` counts plus allocator bucket
/// rounding and magazine fragmentation on small heap blocks.
const RC_OVERHEAD: usize = 96;

/// Heap bytes occupied by a `Text` (`CompactString`: inline up to 24 bytes,
/// heap-allocated buffer plus header and allocator overhead above 24 bytes).
fn text_heap_bytes(text: &Text) -> usize {
    if text.len() > 24 {
        text.len().saturating_add(80)
    } else {
        0
    }
}

fn attr_counts(attr: &Attr) -> (usize, usize) {
    let mut nodes = 1usize + attr.classes.len() + attr.attributes.len().saturating_mul(2);
    let mut bytes = attr.id.len();
    for class in &attr.classes {
        bytes = bytes.saturating_add(class.len());
    }
    for (k, v) in &attr.attributes {
        bytes = bytes.saturating_add(k.len()).saturating_add(v.len());
    }
    if nodes == 0 {
        nodes = 1;
    }
    (nodes, bytes)
}

fn attr_heap_bytes(attr: &Attr) -> usize {
    let mut text_bytes = text_heap_bytes(&attr.id);
    for class in &attr.classes {
        text_bytes = text_bytes.saturating_add(text_heap_bytes(class));
    }
    for (k, v) in &attr.attributes {
        text_bytes = text_bytes
            .saturating_add(text_heap_bytes(k))
            .saturating_add(text_heap_bytes(v));
    }
    size_of::<Attr>()
        .saturating_add(text_bytes)
        .saturating_add(attr.classes.capacity().saturating_mul(size_of::<Text>()))
        .saturating_add(
            attr.attributes
                .capacity()
                .saturating_mul(size_of::<(Text, Text)>()),
        )
}

pub(crate) fn inlines_stats(items: &[SInline]) -> ListStats {
    if items.is_empty() {
        return ListStats::default();
    }
    let mut max_child = 0u32;
    let mut nodes = 0usize;
    let mut bytes = 0usize;
    for item in items {
        let s = item.stats();
        max_child = max_child.max(s.child_height);
        nodes = nodes.saturating_add(s.expanded_nodes);
        bytes = bytes.saturating_add(s.expanded_bytes);
    }
    ListStats {
        list_height: max_child.saturating_add(1),
        expanded_nodes: nodes,
        expanded_bytes: bytes,
    }
}

pub(crate) fn blocks_stats(items: &[SBlock]) -> ListStats {
    if items.is_empty() {
        return ListStats::default();
    }
    let mut max_child = 0u32;
    let mut nodes = 0usize;
    let mut bytes = 0usize;
    for item in items {
        let s = item.stats();
        max_child = max_child.max(s.child_height);
        nodes = nodes.saturating_add(s.expanded_nodes);
        bytes = bytes.saturating_add(s.expanded_bytes);
    }
    ListStats {
        list_height: max_child.saturating_add(1),
        expanded_nodes: nodes,
        expanded_bytes: bytes,
    }
}

/// Reference-counted wrapper for leaf/small tracked values (`Attr`, `AttributeList`, `Version`).
#[derive(Debug)]
struct TrackedInner<T> {
    value: T,
    _alloc: Option<AstAlloc>,
}

#[derive(Debug, Clone)]
pub(crate) struct SAttr(Rc<TrackedInner<Attr>>);

impl PartialEq for SAttr {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.value == other.0.value
    }
}

impl SAttr {
    pub(crate) fn new_lua(lua: &Lua, attr: Attr) -> mlua::Result<Self> {
        let bytes = RC_OVERHEAD
            .saturating_add(size_of::<TrackedInner<Attr>>())
            .saturating_add(attr_heap_bytes(&attr));
        let alloc = alloc_lua(lua, bytes)?;
        Ok(Self(Rc::new(TrackedInner {
            value: attr,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, attr: Attr) -> Peek<Self> {
        let (nodes, bytes) = attr_counts(&attr);
        cx.check_stats(Stats {
            child_height: 0,
            expanded_nodes: nodes,
            expanded_bytes: bytes,
        })?;
        let heap = RC_OVERHEAD
            .saturating_add(size_of::<TrackedInner<Attr>>())
            .saturating_add(attr_heap_bytes(&attr));
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(TrackedInner {
            value: attr,
            _alloc: alloc,
        })))
    }

    pub(crate) fn get(&self) -> &Attr {
        &self.0.value
    }

    pub(crate) fn stats(&self) -> Stats {
        let (expanded_nodes, expanded_bytes) = attr_counts(&self.0.value);
        Stats {
            child_height: 0,
            expanded_nodes,
            expanded_bytes,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SAttributeList(Rc<TrackedInner<Vec<(Text, Text)>>>);

impl PartialEq for SAttributeList {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.value == other.0.value
    }
}

impl SAttributeList {
    pub(crate) fn new_lua(lua: &Lua, pairs: Vec<(Text, Text)>) -> mlua::Result<Self> {
        let text_bytes: usize = pairs
            .iter()
            .map(|(k, v)| k.len().saturating_add(v.len()))
            .sum();
        let heap = size_of::<TrackedInner<Vec<(Text, Text)>>>()
            .saturating_add(text_bytes)
            .saturating_add(pairs.capacity().saturating_mul(size_of::<(Text, Text)>()));
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(TrackedInner {
            value: pairs,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, pairs: Vec<(Text, Text)>) -> Peek<Self> {
        let text_bytes: usize = pairs
            .iter()
            .map(|(k, v)| k.len().saturating_add(v.len()))
            .sum();
        cx.check_stats(Stats {
            child_height: 0,
            expanded_nodes: pairs.len().saturating_mul(2),
            expanded_bytes: text_bytes,
        })?;
        let heap = size_of::<TrackedInner<Vec<(Text, Text)>>>()
            .saturating_add(text_bytes)
            .saturating_add(pairs.capacity().saturating_mul(size_of::<(Text, Text)>()));
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(TrackedInner {
            value: pairs,
            _alloc: alloc,
        })))
    }

    pub(crate) fn get(&self) -> &[(Text, Text)] {
        &self.0.value
    }

    pub(crate) fn stats(&self) -> Stats {
        let text_bytes: usize = self
            .0
            .value
            .iter()
            .map(|(k, v)| k.len().saturating_add(v.len()))
            .sum();
        Stats {
            child_height: 0,
            expanded_nodes: self.0.value.len().saturating_mul(2),
            expanded_bytes: text_bytes,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SVersion(Rc<TrackedInner<Vec<i64>>>);

impl PartialEq for SVersion {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.value == other.0.value
    }
}

impl SVersion {
    pub(crate) fn new_lua(lua: &Lua, parts: Vec<i64>) -> mlua::Result<Self> {
        let heap = size_of::<TrackedInner<Vec<i64>>>()
            .saturating_add(parts.capacity().saturating_mul(size_of::<i64>()));
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(TrackedInner {
            value: parts,
            _alloc: alloc,
        })))
    }

    pub(crate) fn get(&self) -> &[i64] {
        &self.0.value
    }

    pub(crate) fn stats(&self) -> Stats {
        Stats {
            child_height: 0,
            expanded_nodes: self.0.value.len(),
            expanded_bytes: 0,
        }
    }
}

/// Shared inline element payload.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SInlineKind {
    Str(Text),
    Emph(Vec<SInline>),
    Underline(Vec<SInline>),
    Strong(Vec<SInline>),
    Strikeout(Vec<SInline>),
    Superscript(Vec<SInline>),
    Subscript(Vec<SInline>),
    SmallCaps(Vec<SInline>),
    Quoted(QuoteType, Vec<SInline>),
    Cite(Vec<SCitation>, Vec<SInline>),
    Code(Attr, Text),
    Space,
    SoftBreak,
    LineBreak,
    Math(MathType, Text),
    RawInline(Format, Text),
    Link(Attr, Vec<SInline>, Target),
    Image(Attr, Vec<SInline>, Target),
    Note(Vec<SBlock>),
    Span(Attr, Vec<SInline>),
}

#[derive(Debug)]
struct SInlineInner {
    kind: SInlineKind,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

/// Reference-counted copy-on-write `Inline`.
#[derive(Debug, Clone)]
pub(crate) struct SInline(Rc<SInlineInner>);

impl PartialEq for SInline {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.kind == other.0.kind
    }
}

fn inline_stats_and_heap(kind: &SInlineKind) -> (Stats, usize) {
    let base_heap = RC_OVERHEAD.saturating_add(size_of::<SInlineInner>());
    match kind {
        SInlineKind::Str(text) | SInlineKind::Math(_, text) => (
            Stats {
                child_height: 0,
                expanded_nodes: 2,
                expanded_bytes: text.len(),
            },
            base_heap.saturating_add(text_heap_bytes(text)),
        ),
        SInlineKind::Code(attr, text) => {
            let (an, ab) = attr_counts(attr);
            (
                Stats {
                    child_height: 0,
                    expanded_nodes: 2usize.saturating_add(an),
                    expanded_bytes: ab.saturating_add(text.len()),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(text_heap_bytes(text)),
            )
        }
        SInlineKind::RawInline(fmt, text) => (
            Stats {
                child_height: 0,
                expanded_nodes: 3,
                expanded_bytes: fmt.0.len().saturating_add(text.len()),
            },
            base_heap
                .saturating_add(text_heap_bytes(&fmt.0))
                .saturating_add(text_heap_bytes(text)),
        ),
        SInlineKind::Space | SInlineKind::SoftBreak | SInlineKind::LineBreak => (
            Stats {
                child_height: 0,
                expanded_nodes: 1,
                expanded_bytes: 0,
            },
            base_heap,
        ),
        SInlineKind::Emph(items)
        | SInlineKind::Underline(items)
        | SInlineKind::Strong(items)
        | SInlineKind::Strikeout(items)
        | SInlineKind::Superscript(items)
        | SInlineKind::Subscript(items)
        | SInlineKind::SmallCaps(items)
        | SInlineKind::Quoted(_, items) => {
            let ls = inlines_stats(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(ls.expanded_nodes),
                    expanded_bytes: ls.expanded_bytes,
                },
                base_heap.saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
            )
        }
        SInlineKind::Link(attr, items, target) | SInlineKind::Image(attr, items, target) => {
            let (an, ab) = attr_counts(attr);
            let ls = inlines_stats(items);
            let tb = target.url.len().saturating_add(target.title.len());
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 3usize.saturating_add(an).saturating_add(ls.expanded_nodes),
                    expanded_bytes: ab.saturating_add(tb).saturating_add(ls.expanded_bytes),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(tb)
                    .saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
            )
        }
        SInlineKind::Span(attr, items) => {
            let (an, ab) = attr_counts(attr);
            let ls = inlines_stats(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(an).saturating_add(ls.expanded_nodes),
                    expanded_bytes: ab.saturating_add(ls.expanded_bytes),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
            )
        }
        SInlineKind::Cite(citations, items) => {
            let mut height = 0u32;
            let mut nodes = 1usize;
            let mut bytes = 0usize;
            for cit in citations {
                let s = cit.stats();
                height = height.max(s.child_height);
                nodes = nodes.saturating_add(s.expanded_nodes);
                bytes = bytes.saturating_add(s.expanded_bytes);
            }
            let ls = inlines_stats(items);
            (
                Stats {
                    child_height: height.max(ls.list_height),
                    expanded_nodes: nodes.saturating_add(ls.expanded_nodes),
                    expanded_bytes: bytes.saturating_add(ls.expanded_bytes),
                },
                base_heap
                    .saturating_add(citations.capacity().saturating_mul(size_of::<SCitation>()))
                    .saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
            )
        }
        SInlineKind::Note(blocks) => {
            let ls = blocks_stats(blocks);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(ls.expanded_nodes),
                    expanded_bytes: ls.expanded_bytes,
                },
                base_heap.saturating_add(blocks.capacity().saturating_mul(size_of::<SBlock>())),
            )
        }
    }
}

impl SInline {
    pub(crate) fn new_lua(lua: &Lua, kind: SInlineKind) -> mlua::Result<Self> {
        let (stats, heap) = inline_stats_and_heap(&kind);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SInlineInner {
            kind,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, kind: SInlineKind) -> Peek<Self> {
        let (stats, heap) = inline_stats_and_heap(&kind);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SInlineInner {
            kind,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn kind(&self) -> &SInlineKind {
        &self.0.kind
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn tag(&self) -> &'static str {
        match &self.0.kind {
            SInlineKind::Str(_) => "Str",
            SInlineKind::Emph(_) => "Emph",
            SInlineKind::Underline(_) => "Underline",
            SInlineKind::Strong(_) => "Strong",
            SInlineKind::Strikeout(_) => "Strikeout",
            SInlineKind::Superscript(_) => "Superscript",
            SInlineKind::Subscript(_) => "Subscript",
            SInlineKind::SmallCaps(_) => "SmallCaps",
            SInlineKind::Quoted(..) => "Quoted",
            SInlineKind::Cite(..) => "Cite",
            SInlineKind::Code(..) => "Code",
            SInlineKind::Space => "Space",
            SInlineKind::SoftBreak => "SoftBreak",
            SInlineKind::LineBreak => "LineBreak",
            SInlineKind::Math(..) => "Math",
            SInlineKind::RawInline(..) => "RawInline",
            SInlineKind::Link(..) => "Link",
            SInlineKind::Image(..) => "Image",
            SInlineKind::Note(_) => "Note",
            SInlineKind::Span(..) => "Span",
        }
    }

    pub(crate) fn from_ast(lua: &Lua, inline: &Inline) -> mlua::Result<Self> {
        let kind = match inline {
            Inline::Str(t) => SInlineKind::Str(t.clone()),
            Inline::Emph(c) => SInlineKind::Emph(inlines_from_ast(lua, c)?),
            Inline::Underline(c) => SInlineKind::Underline(inlines_from_ast(lua, c)?),
            Inline::Strong(c) => SInlineKind::Strong(inlines_from_ast(lua, c)?),
            Inline::Strikeout(c) => SInlineKind::Strikeout(inlines_from_ast(lua, c)?),
            Inline::Superscript(c) => SInlineKind::Superscript(inlines_from_ast(lua, c)?),
            Inline::Subscript(c) => SInlineKind::Subscript(inlines_from_ast(lua, c)?),
            Inline::SmallCaps(c) => SInlineKind::SmallCaps(inlines_from_ast(lua, c)?),
            Inline::Quoted(q, c) => SInlineKind::Quoted(*q, inlines_from_ast(lua, c)?),
            Inline::Cite(b) => {
                let mut cits = Vec::with_capacity(b.0.len());
                for c in &b.0 {
                    cits.push(SCitation::from_ast(lua, c)?);
                }
                SInlineKind::Cite(cits, inlines_from_ast(lua, &b.1)?)
            }
            Inline::Code(b) => SInlineKind::Code(b.0.clone(), b.1.clone()),
            Inline::Space => SInlineKind::Space,
            Inline::SoftBreak => SInlineKind::SoftBreak,
            Inline::LineBreak => SInlineKind::LineBreak,
            Inline::Math(m, t) => SInlineKind::Math(*m, t.clone()),
            Inline::RawInline(b) => SInlineKind::RawInline(b.0.clone(), b.1.clone()),
            Inline::Link(b) => {
                SInlineKind::Link(b.0.clone(), inlines_from_ast(lua, &b.1)?, b.2.clone())
            }
            Inline::Image(b) => {
                SInlineKind::Image(b.0.clone(), inlines_from_ast(lua, &b.1)?, b.2.clone())
            }
            Inline::Note(b) => SInlineKind::Note(blocks_from_ast(lua, b)?),
            Inline::Span(b) => SInlineKind::Span(b.0.clone(), inlines_from_ast(lua, &b.1)?),
        };
        Self::new_lua(lua, kind)
    }

    pub(crate) fn to_ast(&self) -> Inline {
        match &self.0.kind {
            SInlineKind::Str(t) => Inline::Str(t.clone()),
            SInlineKind::Emph(c) => Inline::Emph(inlines_to_ast(c)),
            SInlineKind::Underline(c) => Inline::Underline(inlines_to_ast(c)),
            SInlineKind::Strong(c) => Inline::Strong(inlines_to_ast(c)),
            SInlineKind::Strikeout(c) => Inline::Strikeout(inlines_to_ast(c)),
            SInlineKind::Superscript(c) => Inline::Superscript(inlines_to_ast(c)),
            SInlineKind::Subscript(c) => Inline::Subscript(inlines_to_ast(c)),
            SInlineKind::SmallCaps(c) => Inline::SmallCaps(inlines_to_ast(c)),
            SInlineKind::Quoted(q, c) => Inline::Quoted(*q, inlines_to_ast(c)),
            SInlineKind::Cite(cits, c) => Inline::cite(
                cits.iter().map(SCitation::to_ast).collect(),
                inlines_to_ast(c),
            ),
            SInlineKind::Code(a, t) => Inline::code(a.clone(), t.clone()),
            SInlineKind::Space => Inline::Space,
            SInlineKind::SoftBreak => Inline::SoftBreak,
            SInlineKind::LineBreak => Inline::LineBreak,
            SInlineKind::Math(m, t) => Inline::Math(*m, t.clone()),
            SInlineKind::RawInline(f, t) => Inline::raw_inline(f.clone(), t.clone()),
            SInlineKind::Link(a, c, t) => Inline::link(a.clone(), inlines_to_ast(c), t.clone()),
            SInlineKind::Image(a, c, t) => Inline::image(a.clone(), inlines_to_ast(c), t.clone()),
            SInlineKind::Note(b) => Inline::Note(blocks_to_ast(b)),
            SInlineKind::Span(a, c) => Inline::span(a.clone(), inlines_to_ast(c)),
        }
    }
}

pub(crate) fn inlines_from_ast(lua: &Lua, items: &[Inline]) -> mlua::Result<Vec<SInline>> {
    crate::bridge::ensure_stack(0)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(SInline::from_ast(lua, item)?);
    }
    Ok(out)
}

pub(crate) fn inlines_to_ast(items: &[SInline]) -> Vec<Inline> {
    items.iter().map(SInline::to_ast).collect()
}

/// Shared citation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SCitationData {
    pub(crate) id: Text,
    pub(crate) prefix: Vec<SInline>,
    pub(crate) suffix: Vec<SInline>,
    pub(crate) mode: CitationMode,
    pub(crate) note_num: i64,
    pub(crate) hash: i64,
}

#[derive(Debug)]
struct SCitationInner {
    data: SCitationData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

#[derive(Debug, Clone)]
pub(crate) struct SCitation(Rc<SCitationInner>);

impl PartialEq for SCitation {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

fn citation_stats_and_heap(data: &SCitationData) -> (Stats, usize) {
    let pre = inlines_stats(&data.prefix);
    let suf = inlines_stats(&data.suffix);
    let stats = Stats {
        child_height: pre.list_height.max(suf.list_height),
        expanded_nodes: 1usize
            .saturating_add(pre.expanded_nodes)
            .saturating_add(suf.expanded_nodes),
        expanded_bytes: data
            .id
            .len()
            .saturating_add(pre.expanded_bytes)
            .saturating_add(suf.expanded_bytes),
    };
    let heap = size_of::<SCitationInner>()
        .saturating_add(data.id.len())
        .saturating_add(data.prefix.capacity().saturating_mul(size_of::<SInline>()))
        .saturating_add(data.suffix.capacity().saturating_mul(size_of::<SInline>()));
    (stats, heap)
}

impl SCitation {
    pub(crate) fn new_lua(lua: &Lua, data: SCitationData) -> mlua::Result<Self> {
        let (stats, heap) = citation_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SCitationInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: SCitationData) -> Peek<Self> {
        let (stats, heap) = citation_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SCitationInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &SCitationData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn from_ast(lua: &Lua, cit: &Citation) -> mlua::Result<Self> {
        Self::new_lua(
            lua,
            SCitationData {
                id: cit.id.clone(),
                prefix: inlines_from_ast(lua, &cit.prefix)?,
                suffix: inlines_from_ast(lua, &cit.suffix)?,
                mode: cit.mode,
                note_num: cit.note_num,
                hash: cit.hash,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> Citation {
        Citation {
            id: self.0.data.id.clone(),
            prefix: inlines_to_ast(&self.0.data.prefix),
            suffix: inlines_to_ast(&self.0.data.suffix),
            mode: self.0.data.mode,
            note_num: self.0.data.note_num,
            hash: self.0.data.hash,
        }
    }
}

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

/// Shared `Table` payload inside `SBlockKind::Table`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct STable {
    pub(crate) attr: Attr,
    pub(crate) caption: SCaption,
    pub(crate) col_specs: Vec<ColSpec>,
    pub(crate) head: STableHead,
    pub(crate) bodies: Vec<STableBody>,
    pub(crate) foot: STableFoot,
}

/// Shared block element payload.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SBlockKind {
    Plain(Vec<SInline>),
    Para(Vec<SInline>),
    LineBlock(Vec<Vec<SInline>>),
    CodeBlock(Attr, Text),
    RawBlock(Format, Text),
    BlockQuote(Vec<SBlock>),
    OrderedList(ListAttributes, Vec<Vec<SBlock>>),
    BulletList(Vec<Vec<SBlock>>),
    DefinitionList(Vec<(Vec<SInline>, Vec<Vec<SBlock>>)>),
    Header(i64, Attr, Vec<SInline>),
    HorizontalRule,
    Table(Box<STable>),
    Figure(Attr, SCaption, Vec<SBlock>),
    Div(Attr, Vec<SBlock>),
}

#[derive(Debug)]
struct SBlockInner {
    kind: SBlockKind,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

/// Reference-counted copy-on-write `Block`.
#[derive(Debug, Clone)]
pub(crate) struct SBlock(Rc<SBlockInner>);

impl PartialEq for SBlock {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.kind == other.0.kind
    }
}

fn block_lists_stats_and_heap(lists: &[Vec<SBlock>]) -> (ListStats, usize) {
    let mut combined = ListStats::default();
    let mut heap = lists.len().saturating_mul(size_of::<Vec<SBlock>>());
    for list in lists {
        combined = combined.combine(blocks_stats(list));
        heap = heap.saturating_add(list.capacity().saturating_mul(size_of::<SBlock>()));
    }
    combined.expanded_nodes = combined.expanded_nodes.saturating_add(lists.len());
    (combined, heap)
}

fn block_stats_and_heap(kind: &SBlockKind) -> (Stats, usize) {
    let base_heap = RC_OVERHEAD.saturating_add(size_of::<SBlockInner>());
    match kind {
        SBlockKind::Plain(items) | SBlockKind::Para(items) => {
            let ls = inlines_stats(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(ls.expanded_nodes),
                    expanded_bytes: ls.expanded_bytes,
                },
                base_heap.saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
            )
        }
        SBlockKind::LineBlock(lines) => {
            let mut combined = ListStats::default();
            let mut heap = base_heap
                .saturating_add(lines.capacity().saturating_mul(size_of::<Vec<SInline>>()));
            for line in lines {
                combined = combined.combine(inlines_stats(line));
                heap = heap.saturating_add(line.capacity().saturating_mul(size_of::<SInline>()));
            }
            (
                Stats {
                    child_height: combined.list_height,
                    expanded_nodes: 1usize
                        .saturating_add(lines.len())
                        .saturating_add(combined.expanded_nodes),
                    expanded_bytes: combined.expanded_bytes,
                },
                heap,
            )
        }
        SBlockKind::CodeBlock(attr, text) => {
            let (an, ab) = attr_counts(attr);
            (
                Stats {
                    child_height: 0,
                    expanded_nodes: 2usize.saturating_add(an),
                    expanded_bytes: ab.saturating_add(text.len()),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(text_heap_bytes(text)),
            )
        }
        SBlockKind::RawBlock(fmt, text) => (
            Stats {
                child_height: 0,
                expanded_nodes: 3,
                expanded_bytes: fmt.0.len().saturating_add(text.len()),
            },
            base_heap
                .saturating_add(text_heap_bytes(&fmt.0))
                .saturating_add(text_heap_bytes(text)),
        ),
        SBlockKind::BlockQuote(items) => {
            let ls = blocks_stats(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(ls.expanded_nodes),
                    expanded_bytes: ls.expanded_bytes,
                },
                base_heap.saturating_add(items.capacity().saturating_mul(size_of::<SBlock>())),
            )
        }
        SBlockKind::OrderedList(_, items) | SBlockKind::BulletList(items) => {
            let (ls, heap) = block_lists_stats_and_heap(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(ls.expanded_nodes),
                    expanded_bytes: ls.expanded_bytes,
                },
                base_heap.saturating_add(heap),
            )
        }
        SBlockKind::DefinitionList(items) => {
            let mut combined = ListStats::default();
            let mut heap = base_heap.saturating_add(items.capacity().saturating_mul(size_of::<(
                Vec<SInline>,
                Vec<Vec<SBlock>>,
            )>(
            )));
            for (term, defs) in items {
                combined = combined.combine(inlines_stats(term));
                heap = heap.saturating_add(term.capacity().saturating_mul(size_of::<SInline>()));
                let (ds, dheap) = block_lists_stats_and_heap(defs);
                combined = combined.combine(ds);
                heap = heap.saturating_add(dheap);
            }
            (
                Stats {
                    child_height: combined.list_height,
                    expanded_nodes: 1usize
                        .saturating_add(items.len())
                        .saturating_add(combined.expanded_nodes),
                    expanded_bytes: combined.expanded_bytes,
                },
                heap,
            )
        }
        SBlockKind::Header(_, attr, items) => {
            let (an, ab) = attr_counts(attr);
            let ls = inlines_stats(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(an).saturating_add(ls.expanded_nodes),
                    expanded_bytes: ab.saturating_add(ls.expanded_bytes),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
            )
        }
        SBlockKind::HorizontalRule => (
            Stats {
                child_height: 0,
                expanded_nodes: 1,
                expanded_bytes: 0,
            },
            base_heap,
        ),
        SBlockKind::Table(table) => {
            let (an, ab) = attr_counts(&table.attr);
            let cap = table.caption.stats();
            let head = table.head.stats();
            let foot = table.foot.stats();
            let mut height = cap
                .child_height
                .max(head.child_height)
                .max(foot.child_height);
            let mut nodes = 1usize
                .saturating_add(an)
                .saturating_add(table.col_specs.len())
                .saturating_add(cap.expanded_nodes)
                .saturating_add(head.expanded_nodes)
                .saturating_add(foot.expanded_nodes);
            let mut bytes = ab
                .saturating_add(cap.expanded_bytes)
                .saturating_add(head.expanded_bytes)
                .saturating_add(foot.expanded_bytes);
            for body in &table.bodies {
                let s = body.stats();
                height = height.max(s.child_height);
                nodes = nodes.saturating_add(s.expanded_nodes);
                bytes = bytes.saturating_add(s.expanded_bytes);
            }
            let heap = base_heap
                .saturating_add(size_of::<STable>())
                .saturating_add(attr_heap_bytes(&table.attr))
                .saturating_add(
                    table
                        .col_specs
                        .capacity()
                        .saturating_mul(size_of::<ColSpec>()),
                )
                .saturating_add(
                    table
                        .bodies
                        .capacity()
                        .saturating_mul(size_of::<STableBody>()),
                );
            (
                Stats {
                    child_height: height,
                    expanded_nodes: nodes,
                    expanded_bytes: bytes,
                },
                heap,
            )
        }
        SBlockKind::Figure(attr, cap, items) => {
            let (an, ab) = attr_counts(attr);
            let cs = cap.stats();
            let ls = blocks_stats(items);
            (
                Stats {
                    child_height: cs.child_height.max(ls.list_height),
                    expanded_nodes: 1usize
                        .saturating_add(an)
                        .saturating_add(cs.expanded_nodes)
                        .saturating_add(ls.expanded_nodes),
                    expanded_bytes: ab
                        .saturating_add(cs.expanded_bytes)
                        .saturating_add(ls.expanded_bytes),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(items.capacity().saturating_mul(size_of::<SBlock>())),
            )
        }
        SBlockKind::Div(attr, items) => {
            let (an, ab) = attr_counts(attr);
            let ls = blocks_stats(items);
            (
                Stats {
                    child_height: ls.list_height,
                    expanded_nodes: 1usize.saturating_add(an).saturating_add(ls.expanded_nodes),
                    expanded_bytes: ab.saturating_add(ls.expanded_bytes),
                },
                base_heap
                    .saturating_add(attr_heap_bytes(attr))
                    .saturating_add(items.capacity().saturating_mul(size_of::<SBlock>())),
            )
        }
    }
}

impl SBlock {
    pub(crate) fn new_lua(lua: &Lua, kind: SBlockKind) -> mlua::Result<Self> {
        let (stats, heap) = block_stats_and_heap(&kind);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SBlockInner {
            kind,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, kind: SBlockKind) -> Peek<Self> {
        let (stats, heap) = block_stats_and_heap(&kind);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SBlockInner {
            kind,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn kind(&self) -> &SBlockKind {
        &self.0.kind
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn tag(&self) -> &'static str {
        match &self.0.kind {
            SBlockKind::Plain(_) => "Plain",
            SBlockKind::Para(_) => "Para",
            SBlockKind::LineBlock(_) => "LineBlock",
            SBlockKind::CodeBlock(..) => "CodeBlock",
            SBlockKind::RawBlock(..) => "RawBlock",
            SBlockKind::BlockQuote(_) => "BlockQuote",
            SBlockKind::OrderedList(..) => "OrderedList",
            SBlockKind::BulletList(_) => "BulletList",
            SBlockKind::DefinitionList(_) => "DefinitionList",
            SBlockKind::Header(..) => "Header",
            SBlockKind::HorizontalRule => "HorizontalRule",
            SBlockKind::Table(_) => "Table",
            SBlockKind::Figure(..) => "Figure",
            SBlockKind::Div(..) => "Div",
        }
    }

    pub(crate) fn from_ast(lua: &Lua, block: &Block) -> mlua::Result<Self> {
        let kind = match block {
            Block::Plain(c) => SBlockKind::Plain(inlines_from_ast(lua, c)?),
            Block::Para(c) => SBlockKind::Para(inlines_from_ast(lua, c)?),
            Block::LineBlock(lines) => {
                let mut out = Vec::with_capacity(lines.len());
                for line in lines {
                    out.push(inlines_from_ast(lua, line)?);
                }
                SBlockKind::LineBlock(out)
            }
            Block::CodeBlock(b) => SBlockKind::CodeBlock(b.0.clone(), b.1.clone()),
            Block::RawBlock(b) => SBlockKind::RawBlock(b.0.clone(), b.1.clone()),
            Block::BlockQuote(c) => SBlockKind::BlockQuote(blocks_from_ast(lua, c)?),
            Block::OrderedList(b) => {
                let mut items = Vec::with_capacity(b.1.len());
                for item in &b.1 {
                    items.push(blocks_from_ast(lua, item)?);
                }
                SBlockKind::OrderedList(b.0, items)
            }
            Block::BulletList(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(blocks_from_ast(lua, item)?);
                }
                SBlockKind::BulletList(out)
            }
            Block::DefinitionList(items) => {
                let mut out = Vec::with_capacity(items.len());
                for (term, defs) in items {
                    let sterm = inlines_from_ast(lua, term)?;
                    let mut sdefs = Vec::with_capacity(defs.len());
                    for def in defs {
                        sdefs.push(blocks_from_ast(lua, def)?);
                    }
                    out.push((sterm, sdefs));
                }
                SBlockKind::DefinitionList(out)
            }
            Block::Header(b) => SBlockKind::Header(b.0, b.1.clone(), inlines_from_ast(lua, &b.2)?),
            Block::HorizontalRule => SBlockKind::HorizontalRule,
            Block::Table(t) => {
                let mut bodies = Vec::with_capacity(t.bodies.len());
                for body in &t.bodies {
                    bodies.push(STableBody::from_ast(lua, body)?);
                }
                SBlockKind::Table(Box::new(STable {
                    attr: t.attr.clone(),
                    caption: SCaption::from_ast(lua, &t.caption)?,
                    col_specs: t.col_specs.clone(),
                    head: STableHead::from_ast(lua, &t.head)?,
                    bodies,
                    foot: STableFoot::from_ast(lua, &t.foot)?,
                }))
            }
            Block::Figure(b) => SBlockKind::Figure(
                b.0.clone(),
                SCaption::from_ast(lua, &b.1)?,
                blocks_from_ast(lua, &b.2)?,
            ),
            Block::Div(b) => SBlockKind::Div(b.0.clone(), blocks_from_ast(lua, &b.1)?),
        };
        Self::new_lua(lua, kind)
    }

    pub(crate) fn to_ast(&self) -> Block {
        match &self.0.kind {
            SBlockKind::Plain(c) => Block::Plain(inlines_to_ast(c)),
            SBlockKind::Para(c) => Block::Para(inlines_to_ast(c)),
            SBlockKind::LineBlock(lines) => {
                Block::LineBlock(lines.iter().map(|l| inlines_to_ast(l)).collect())
            }
            SBlockKind::CodeBlock(a, t) => Block::code_block(a.clone(), t.clone()),
            SBlockKind::RawBlock(f, t) => Block::raw_block(f.clone(), t.clone()),
            SBlockKind::BlockQuote(c) => Block::BlockQuote(blocks_to_ast(c)),
            SBlockKind::OrderedList(la, items) => {
                Block::ordered_list(*la, items.iter().map(|i| blocks_to_ast(i)).collect())
            }
            SBlockKind::BulletList(items) => {
                Block::BulletList(items.iter().map(|i| blocks_to_ast(i)).collect())
            }
            SBlockKind::DefinitionList(items) => Block::DefinitionList(
                items
                    .iter()
                    .map(|(t, defs)| {
                        (
                            inlines_to_ast(t),
                            defs.iter().map(|d| blocks_to_ast(d)).collect(),
                        )
                    })
                    .collect(),
            ),
            SBlockKind::Header(l, a, c) => Block::header(*l, a.clone(), inlines_to_ast(c)),
            SBlockKind::HorizontalRule => Block::HorizontalRule,
            SBlockKind::Table(t) => Block::Table(Box::new(Table {
                attr: t.attr.clone(),
                caption: t.caption.to_ast(),
                col_specs: t.col_specs.clone(),
                head: t.head.to_ast(),
                bodies: t.bodies.iter().map(STableBody::to_ast).collect(),
                foot: t.foot.to_ast(),
            })),
            SBlockKind::Figure(a, cap, c) => {
                Block::figure(a.clone(), cap.to_ast(), blocks_to_ast(c))
            }
            SBlockKind::Div(a, c) => Block::div(a.clone(), blocks_to_ast(c)),
        }
    }
}

pub(crate) fn blocks_from_ast(lua: &Lua, items: &[Block]) -> mlua::Result<Vec<SBlock>> {
    crate::bridge::ensure_stack(0)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(SBlock::from_ast(lua, item)?);
    }
    Ok(out)
}

pub(crate) fn blocks_to_ast(items: &[SBlock]) -> Vec<Block> {
    items.iter().map(SBlock::to_ast).collect()
}

/// Shared metadata value.
#[allow(
    clippy::enum_variant_names,
    reason = "the variants keep the names of the `MetaValue` constructors of the Pandoc AST"
)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SMetaValue {
    MetaMap(BTreeMap<Text, SMetaValue>),
    MetaList(Vec<SMetaValue>),
    MetaBool(bool),
    MetaString(Text),
    MetaInlines(Vec<SInline>),
    MetaBlocks(Vec<SBlock>),
}

impl SMetaValue {
    pub(crate) fn from_ast(lua: &Lua, value: &MetaValue) -> mlua::Result<Self> {
        crate::bridge::ensure_stack(0)?;
        Ok(match value {
            MetaValue::MetaMap(map) => {
                let mut out = BTreeMap::new();
                for (k, v) in map {
                    out.insert(k.clone(), Self::from_ast(lua, v)?);
                }
                SMetaValue::MetaMap(out)
            }
            MetaValue::MetaList(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(Self::from_ast(lua, item)?);
                }
                SMetaValue::MetaList(out)
            }
            MetaValue::MetaBool(b) => SMetaValue::MetaBool(*b),
            MetaValue::MetaString(s) => SMetaValue::MetaString(s.clone()),
            MetaValue::MetaInlines(items) => SMetaValue::MetaInlines(inlines_from_ast(lua, items)?),
            MetaValue::MetaBlocks(items) => SMetaValue::MetaBlocks(blocks_from_ast(lua, items)?),
        })
    }

    pub(crate) fn to_ast(&self) -> MetaValue {
        match self {
            SMetaValue::MetaMap(map) => {
                MetaValue::MetaMap(map.iter().map(|(k, v)| (k.clone(), v.to_ast())).collect())
            }
            SMetaValue::MetaList(items) => {
                MetaValue::MetaList(items.iter().map(Self::to_ast).collect())
            }
            SMetaValue::MetaBool(b) => MetaValue::MetaBool(*b),
            SMetaValue::MetaString(s) => MetaValue::MetaString(s.clone()),
            SMetaValue::MetaInlines(items) => MetaValue::MetaInlines(inlines_to_ast(items)),
            SMetaValue::MetaBlocks(items) => MetaValue::MetaBlocks(blocks_to_ast(items)),
        }
    }

    pub(crate) fn stats(&self) -> (u32, usize, usize, usize) {
        match self {
            SMetaValue::MetaMap(map) => {
                let mut depth = 1u32;
                let mut nodes = 1usize;
                let mut bytes = 0usize;
                let mut heap = size_of::<Self>();
                for (k, v) in map {
                    let (d, n, b, h) = v.stats();
                    depth = depth.max(d.saturating_add(1));
                    nodes = nodes.saturating_add(1).saturating_add(n);
                    bytes = bytes.saturating_add(k.len()).saturating_add(b);
                    heap = heap
                        .saturating_add(size_of::<(Text, SMetaValue)>())
                        .saturating_add(k.len())
                        .saturating_add(h);
                }
                (depth, nodes, bytes, heap)
            }
            SMetaValue::MetaList(items) => {
                let mut depth = 1u32;
                let mut nodes = 1usize;
                let mut bytes = 0usize;
                let mut heap = size_of::<Self>()
                    .saturating_add(items.capacity().saturating_mul(size_of::<SMetaValue>()));
                for item in items {
                    let (d, n, b, h) = item.stats();
                    depth = depth.max(d.saturating_add(1));
                    nodes = nodes.saturating_add(n);
                    bytes = bytes.saturating_add(b);
                    heap = heap.saturating_add(h);
                }
                (depth, nodes, bytes, heap)
            }
            SMetaValue::MetaBool(_) => (1, 1, 0, size_of::<Self>()),
            SMetaValue::MetaString(s) => (1, 2, s.len(), size_of::<Self>().saturating_add(s.len())),
            SMetaValue::MetaInlines(items) => {
                let ls = inlines_stats(items);
                (
                    ls.list_height.max(1),
                    1usize.saturating_add(ls.expanded_nodes),
                    ls.expanded_bytes,
                    size_of::<Self>()
                        .saturating_add(items.capacity().saturating_mul(size_of::<SInline>())),
                )
            }
            SMetaValue::MetaBlocks(items) => {
                let ls = blocks_stats(items);
                (
                    ls.list_height.max(1),
                    1usize.saturating_add(ls.expanded_nodes),
                    ls.expanded_bytes,
                    size_of::<Self>()
                        .saturating_add(items.capacity().saturating_mul(size_of::<SBlock>())),
                )
            }
        }
    }
}

/// Shared metadata map.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SMeta(pub(crate) BTreeMap<Text, SMetaValue>);

impl SMeta {
    pub(crate) fn from_ast(lua: &Lua, meta: &Meta) -> mlua::Result<Self> {
        let mut out = BTreeMap::new();
        for (k, v) in &meta.0 {
            out.insert(k.clone(), SMetaValue::from_ast(lua, v)?);
        }
        Ok(Self(out))
    }

    pub(crate) fn to_ast(&self) -> Meta {
        Meta(
            self.0
                .iter()
                .map(|(k, v)| (k.clone(), v.to_ast()))
                .collect(),
        )
    }

    pub(crate) fn stats(&self) -> (u32, usize, usize, usize) {
        let mut depth = 0u32;
        let mut nodes = 0usize;
        let mut bytes = 0usize;
        let mut heap = 0usize;
        for (k, v) in &self.0 {
            let (d, n, b, h) = v.stats();
            depth = depth.max(d);
            nodes = nodes.saturating_add(1).saturating_add(n);
            bytes = bytes.saturating_add(k.len()).saturating_add(b);
            heap = heap
                .saturating_add(size_of::<(Text, SMetaValue)>())
                .saturating_add(k.len())
                .saturating_add(h);
        }
        (depth, nodes, bytes, heap)
    }
}

/// Shared `Pandoc` document payload.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SPandocData {
    pub(crate) meta: SMeta,
    pub(crate) blocks: Vec<SBlock>,
}

#[derive(Debug)]
struct SPandocInner {
    data: SPandocData,
    stats: Stats,
    _alloc: Option<AstAlloc>,
}

/// Reference-counted copy-on-write `Pandoc`.
#[derive(Debug, Clone)]
pub(crate) struct SPandoc(Rc<SPandocInner>);

impl PartialEq for SPandoc {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.data == other.0.data
    }
}

fn pandoc_stats_and_heap(data: &SPandocData) -> (Stats, usize) {
    let (md, mn, mb, mh) = data.meta.stats();
    let bs = blocks_stats(&data.blocks);
    let stats = Stats {
        child_height: md.max(bs.list_height),
        expanded_nodes: mn.saturating_add(bs.expanded_nodes),
        expanded_bytes: mb.saturating_add(bs.expanded_bytes),
    };
    let heap = size_of::<SPandocInner>()
        .saturating_add(mh)
        .saturating_add(data.blocks.capacity().saturating_mul(size_of::<SBlock>()));
    (stats, heap)
}

impl SPandoc {
    pub(crate) fn new_lua(lua: &Lua, data: SPandocData) -> mlua::Result<Self> {
        let (stats, heap) = pandoc_stats_and_heap(&data);
        let alloc = alloc_lua(lua, heap)?;
        Ok(Self(Rc::new(SPandocInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn new(cx: &Cx, data: SPandocData) -> Peek<Self> {
        let (stats, heap) = pandoc_stats_and_heap(&data);
        cx.check_stats(stats)?;
        let alloc = alloc_peek(cx, heap)?;
        Ok(Self(Rc::new(SPandocInner {
            data,
            stats,
            _alloc: alloc,
        })))
    }

    pub(crate) fn data(&self) -> &SPandocData {
        &self.0.data
    }

    pub(crate) fn stats(&self) -> Stats {
        self.0.stats
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn from_ast(lua: &Lua, doc: &Pandoc) -> mlua::Result<Self> {
        Self::new_lua(
            lua,
            SPandocData {
                meta: SMeta::from_ast(lua, &doc.meta)?,
                blocks: blocks_from_ast(lua, &doc.blocks)?,
            },
        )
    }

    pub(crate) fn to_ast(&self) -> Pandoc {
        Pandoc {
            meta: self.0.data.meta.to_ast(),
            blocks: blocks_to_ast(&self.0.data.blocks),
        }
    }
}
