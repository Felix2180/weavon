//! The userdata values of the `pandoc` module.
//!
//! This is a port of the object model of `hslua-objectorientation` 2.5.0 and
//! of the types of `pandoc-lua-marshal` 0.3.2.1 (both MIT). A userdata value
//! holds a Rust value of the document model, the "base". The first read of a
//! property converts that one field to Lua and stores the result in the
//! caching table of the userdata value. A write of a property only stores
//! the Lua value in the caching table. When Rust reads the object back, it
//! copies the base and applies each cached property with the setter of that
//! property; a bad value gives its error at that time.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use crate::peek::{Cx, LuaText, Peek, PeekError, depth_message, mismatch};
use crate::properties::set_property;
use crate::walk::check_node;

use mlua::{AnyUserData, Lua, Table, UserData, UserDataFields, Value};
use weavon_ast::{
    Attr, Block, Caption, Cell, Citation, Inline, ListAttributes, Pandoc, Row, TableBody,
    TableFoot, TableHead, Text,
};

/// The Rust value behind one userdata value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Inline(Inline),
    Block(Block),
    Pandoc(Pandoc),
    Attr(Attr),
    AttributeList(Vec<(Text, Text)>),
    Citation(Citation),
    ListAttributes(ListAttributes),
    Cell(Cell),
    Row(Row),
    TableHead(TableHead),
    TableFoot(TableFoot),
    TableBody(TableBody),
    Caption(Caption),
    Version(Vec<i64>),
}

impl Node {
    /// Returns the type name that `pandoc.utils.type` and the error
    /// messages show.
    pub(crate) fn type_name(&self) -> &'static str {
        match self {
            Node::Inline(_) => "Inline",
            Node::Block(_) => "Block",
            Node::Pandoc(_) => "Pandoc",
            Node::Attr(_) => "Attr",
            Node::AttributeList(_) => "AttributeList",
            Node::Citation(_) => "Citation",
            Node::ListAttributes(_) => "ListAttributes",
            Node::Cell(_) => "Cell",
            Node::Row(_) => "Row",
            Node::TableHead(_) => "TableHead",
            Node::TableFoot(_) => "TableFoot",
            Node::TableBody(_) => "TableBody",
            Node::Caption(_) => "Caption",
            Node::Version(_) => "Version",
        }
    }
}

/// The userdata type of the objects of one type of the `pandoc` module.
/// Each type has its own Rust type, so that it has its own metatable with
/// the type name in `__name`, as in Pandoc: Lua shows that name in its
/// messages, for example `attempt to call a Inline value`.
pub(crate) struct Object<K> {
    pub(crate) node: Node,
    kind: PhantomData<K>,
}

/// One object type: its name and the metamethods that it has besides the
/// common ones.
pub(crate) trait Kind: 'static {
    /// The type name.
    const NAME: &'static str;
    /// The metamethods of this type only.
    const EXTRA: &'static [&'static str];
}

macro_rules! kinds {
    ($($kind:ident: $name:literal [$($extra:literal),*]),* $(,)?) => {
        $(
            pub(crate) struct $kind;
            impl Kind for $kind {
                const NAME: &'static str = $name;
                const EXTRA: &'static [&'static str] = &[$($extra),*];
            }
        )*

        /// Returns the Pandoc type name of an object userdata without borrowing it.
        #[inline(never)]
        fn type_name_any(userdata: &AnyUserData) -> Option<&'static str> {
            let type_id = userdata.type_id()?;
            $(
                if type_id == std::any::TypeId::of::<Object<$kind>>() {
                    return Some($name);
                }
            )*
            None
        }

        /// Calls `f` with the base of the object in `userdata`.
        #[inline(never)]
        fn with_any_dyn(userdata: &AnyUserData, f: &mut dyn FnMut(&Node)) -> bool {
            let Some(type_id) = userdata.type_id() else {
                return false;
            };
            $(
                if type_id == std::any::TypeId::of::<Object<$kind>>() {
                    if let Ok(object) = userdata.borrow::<Object<$kind>>() {
                        f(&object.node);
                        return true;
                    }
                    return false;
                }
            )*
            false
        }

        /// Makes a userdata value for `node`, with the type of its name.
        #[inline(never)]
        pub(crate) fn new_object(lua: &Lua, node: Node) -> mlua::Result<Value> {
            match node.type_name() {
                $($name => create_object::<$kind>(lua, node),)*
                other => Err(mlua::Error::runtime(format!("no object type {other}"))),
            }
        }
    };
}

fn create_object<K: Kind>(lua: &Lua, node: Node) -> mlua::Result<Value> {
    lua.create_userdata(Object::<K> {
        node,
        kind: PhantomData,
    })
    .map(Value::UserData)
}

kinds! {
    InlineKind: "Inline" [],
    BlockKind: "Block" [],
    PandocKind: "Pandoc" ["__concat"],
    AttrKind: "Attr" [],
    AttributeListKind: "AttributeList" ["__len"],
    CitationKind: "Citation" [],
    ListAttributesKind: "ListAttributes" [],
    CellKind: "Cell" [],
    RowKind: "Row" [],
    TableHeadKind: "TableHead" [],
    TableFootKind: "TableFoot" [],
    TableBodyKind: "TableBody" [],
    CaptionKind: "Caption" [],
    VersionKind: "Version" ["__len", "__lt", "__le"],
}

/// The name of the registry value that holds the metamethods of [`Object`].
/// The prelude sets it before the first object exists.
pub(crate) const METAMETHODS: &str = "weavon.metamethods";

/// The metamethods that the prelude defines for each object type.
///
/// They are Lua functions, not Rust functions: `mlua` raises an error of a
/// Rust function as a userdata value, and a script must get a string.
const COMMON_METAMETHODS: [&str; 5] = ["__index", "__newindex", "__eq", "__tostring", "__pairs"];
const TYPED_METAMETHODS: [&str; 4] = ["__index", "__newindex", "__tostring", "__pairs"];

#[inline(never)]
fn meta_field_value(
    lua: &Lua,
    table_key: Option<&str>,
    type_name: &str,
    method: Option<&str>,
) -> mlua::Result<Value> {
    match method {
        Some(name) => {
            let metamethods: Table = match table_key {
                Some(key) => lua.named_registry_value(key)?,
                None => lua.named_registry_value(&format!("weavon.typed.{type_name}"))?,
            };
            metamethods.get::<Value>(name)
        }
        None => lua.create_string(type_name).map(Value::String),
    }
}

fn register_meta_fields<T: UserData, F: UserDataFields<T>>(
    fields: &mut F,
    table_key: Option<&'static str>,
    type_name: &'static str,
    common: &'static [&'static str],
    extra: &'static [&'static str],
) {
    let mut add = |field_name: &'static str, method: Option<&'static str>| {
        fields.add_meta_field_with(field_name, move |lua| {
            meta_field_value(lua, table_key, type_name, method)
        });
    };
    for &name in common {
        add(name, Some(name));
    }
    for &name in extra {
        add(name, Some(name));
    }
    add("__name", None);
}

impl<K: Kind> UserData for Object<K> {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        register_meta_fields(
            fields,
            Some(METAMETHODS),
            K::NAME,
            &COMMON_METAMETHODS,
            K::EXTRA,
        );
    }
}

/// Adds the Lua metamethods registered for a typed userdata.
pub(crate) fn typed_fields<T: UserData, F: UserDataFields<T>>(
    fields: &mut F,
    type_name: &'static str,
    extra: &'static [&'static str],
) {
    register_meta_fields(fields, None, type_name, &TYPED_METAMETHODS, extra);
}

/// Returns the Pandoc type name of an object without borrowing its contents.
pub(crate) fn node_type_name(value: &Value) -> Option<&'static str> {
    match value {
        Value::UserData(userdata) => type_name_any(userdata),
        _ => None,
    }
}

/// Calls `f` with the base of an object. Returns `None` when `value` is not
/// an object of this crate.
pub(crate) fn with_node<R>(value: &Value, f: impl FnOnce(&Node) -> R) -> Option<R> {
    let Value::UserData(userdata) = value else {
        return None;
    };
    let mut f = Some(f);
    let mut out = None;
    with_any_dyn(userdata, &mut |node| {
        if let Some(f) = f.take() {
            out = Some(f(node));
        }
    });
    out
}

/// Reads the key-value pairs of an `AttributeList` object.
#[inline(never)]
pub(crate) fn attribute_list_pairs(value: &Value) -> Option<Vec<(Text, Text)>> {
    let Value::UserData(userdata) = value else {
        return None;
    };
    let object = userdata.borrow::<Object<AttributeListKind>>().ok()?;
    match &object.node {
        Node::AttributeList(pairs) => Some(pairs.clone()),
        _ => None,
    }
}

/// Replaces the key-value pairs of an `AttributeList` object.
#[inline(never)]
pub(crate) fn set_attribute_list(value: &Value, pairs: Vec<(Text, Text)>) -> bool {
    let Value::UserData(userdata) = value else {
        return false;
    };
    let Ok(mut object) = userdata.borrow_mut::<Object<AttributeListKind>>() else {
        return false;
    };
    object.node = Node::AttributeList(pairs);
    true
}

/// Returns the caching table of an object when it exists.
pub(crate) fn cache_of(userdata: &AnyUserData) -> Option<Table> {
    match userdata.user_value::<Value>() {
        Ok(Value::Table(table)) => Some(table),
        _ => None,
    }
}

/// Returns the caching table of an object. Makes the table when the object
/// has none.
pub(crate) fn ensure_cache(lua: &Lua, userdata: &AnyUserData) -> mlua::Result<Table> {
    if let Some(table) = cache_of(userdata) {
        return Ok(table);
    }
    let table = lua.create_table()?;
    userdata.set_user_value(table.clone())?;
    Ok(table)
}

/// The members of one object type: which names are properties, which are
/// aliases and which are methods.
pub(crate) struct TypeSpec {
    /// The type name.
    pub(crate) name: &'static str,
    /// The properties that a script can read and write.
    pub(crate) properties: &'static [&'static str],
    /// The properties that a script can only read.
    pub(crate) readonly: &'static [&'static str],
    /// Each alias and the property path that it stands for.
    pub(crate) aliases: &'static [(&'static str, &'static [&'static str])],
    /// The method names.
    pub(crate) methods: &'static [&'static str],
}

const ATTR_ALIASES: [(&str, &[&str]); 3] = [
    ("identifier", &["attr", "identifier"]),
    ("classes", &["attr", "classes"]),
    ("attributes", &["attr", "attributes"]),
];

/// The members of each object type, as `pandoc-lua-marshal` defines them.
/// `AttributeList` and `Version` have no properties: the prelude gives them
/// their own index functions.
pub(crate) const TYPE_SPECS: [TypeSpec; 12] = [
    TypeSpec {
        name: "Inline",
        properties: &[
            "attr",
            "caption",
            "citations",
            "content",
            "format",
            "mathtype",
            "quotetype",
            "src",
            "target",
            "title",
            "text",
        ],
        readonly: &["tag"],
        aliases: &[
            ("t", &["tag"]),
            ("c", &["content"]),
            ("identifier", &["attr", "identifier"]),
            ("classes", &["attr", "classes"]),
            ("attributes", &["attr", "attributes"]),
        ],
        methods: &["clone", "walk"],
    },
    TypeSpec {
        name: "Block",
        properties: &[
            "attr",
            "bodies",
            "caption",
            "colspecs",
            "content",
            "foot",
            "format",
            "head",
            "level",
            "listAttributes",
            "text",
        ],
        readonly: &["tag"],
        aliases: &[
            ("t", &["tag"]),
            ("c", &["content"]),
            ("identifier", &["attr", "identifier"]),
            ("classes", &["attr", "classes"]),
            ("attributes", &["attr", "attributes"]),
            ("start", &["listAttributes", "start"]),
            ("style", &["listAttributes", "style"]),
            ("delimiter", &["listAttributes", "delimiter"]),
        ],
        methods: &["clone", "show", "walk"],
    },
    TypeSpec {
        name: "Pandoc",
        properties: &["blocks", "meta"],
        readonly: &[],
        aliases: &[],
        methods: &["clone", "normalize", "walk"],
    },
    TypeSpec {
        name: "Attr",
        properties: &["identifier", "classes", "attributes"],
        readonly: &["tag"],
        aliases: &[("t", &["tag"])],
        methods: &["clone"],
    },
    TypeSpec {
        name: "Citation",
        properties: &["id", "mode", "prefix", "suffix", "note_num", "hash"],
        readonly: &[],
        aliases: &[],
        methods: &["clone"],
    },
    TypeSpec {
        name: "ListAttributes",
        properties: &["start", "style", "delimiter"],
        readonly: &[],
        aliases: &[],
        methods: &["clone"],
    },
    TypeSpec {
        name: "Cell",
        properties: &["attr", "alignment", "row_span", "col_span", "contents"],
        readonly: &[],
        aliases: &[
            ("content", &["contents"]),
            ("identifier", &["attr", "identifier"]),
            ("classes", &["attr", "classes"]),
            ("attributes", &["attr", "attributes"]),
        ],
        methods: &["walk"],
    },
    TypeSpec {
        name: "Row",
        properties: &["attr", "cells"],
        readonly: &[],
        aliases: &ATTR_ALIASES,
        methods: &["clone", "walk"],
    },
    TypeSpec {
        name: "TableHead",
        properties: &["attr", "rows"],
        readonly: &[],
        aliases: &ATTR_ALIASES,
        methods: &["clone"],
    },
    TypeSpec {
        name: "TableFoot",
        properties: &["attr", "rows"],
        readonly: &[],
        aliases: &ATTR_ALIASES,
        methods: &["clone"],
    },
    TypeSpec {
        name: "TableBody",
        properties: &["attr", "row_head_columns", "head", "body"],
        readonly: &[],
        aliases: &ATTR_ALIASES,
        methods: &["clone"],
    },
    TypeSpec {
        name: "Caption",
        properties: &["short", "long"],
        readonly: &[],
        aliases: &[],
        methods: &["clone"],
    },
];

/// Returns the constructor name of an inline, which is its `tag`.
pub(crate) fn inline_tag(inline: &Inline) -> &'static str {
    match inline {
        Inline::Str(_) => "Str",
        Inline::Emph(_) => "Emph",
        Inline::Underline(_) => "Underline",
        Inline::Strong(_) => "Strong",
        Inline::Strikeout(_) => "Strikeout",
        Inline::Superscript(_) => "Superscript",
        Inline::Subscript(_) => "Subscript",
        Inline::SmallCaps(_) => "SmallCaps",
        Inline::Quoted(..) => "Quoted",
        Inline::Cite(..) => "Cite",
        Inline::Code(..) => "Code",
        Inline::Space => "Space",
        Inline::SoftBreak => "SoftBreak",
        Inline::LineBreak => "LineBreak",
        Inline::Math(..) => "Math",
        Inline::RawInline(..) => "RawInline",
        Inline::Link(..) => "Link",
        Inline::Image(..) => "Image",
        Inline::Note(_) => "Note",
        Inline::Span(..) => "Span",
    }
}

/// Returns the constructor name of a block, which is its `tag`.
pub(crate) fn block_tag(block: &Block) -> &'static str {
    match block {
        Block::Plain(_) => "Plain",
        Block::Para(_) => "Para",
        Block::LineBlock(_) => "LineBlock",
        Block::CodeBlock(..) => "CodeBlock",
        Block::RawBlock(..) => "RawBlock",
        Block::BlockQuote(_) => "BlockQuote",
        Block::OrderedList(..) => "OrderedList",
        Block::BulletList(_) => "BulletList",
        Block::DefinitionList(_) => "DefinitionList",
        Block::Header(..) => "Header",
        Block::HorizontalRule => "HorizontalRule",
        Block::Table(_) => "Table",
        Block::Figure(..) => "Figure",
        Block::Div(..) => "Div",
    }
}

impl Cx<'_> {
    pub(crate) fn object(&self, type_name: &str, value: &Value) -> Peek<Node> {
        let base = || {
            with_node(value, |node| self.clone_node(node))
                .unwrap_or_else(|| Err(mismatch(type_name, value)))
        };
        if node_type_name(value) != Some(type_name) {
            return Err(mismatch(type_name, value));
        }
        let Value::UserData(userdata) = value else {
            return base();
        };
        let Some(cache) = cache_of(userdata).filter(|cache| !cache.is_empty()) else {
            return base();
        };
        let address = userdata.to_pointer() as usize;
        let Some(active) = self.lua.app_data_ref::<ActiveObjects>() else {
            return Err(PeekError::Thrown(
                "internal error: no list of active objects".into(),
            ));
        };
        let (done, outermost) = {
            let converted = active.converted.borrow();
            let done = converted
                .as_ref()
                .and_then(|map| map.get(&address))
                .map(|node| self.clone_node(node))
                .transpose()?;
            (done, converted.is_none())
        };
        drop(active);
        if let Some(done) = done {
            return Ok(done);
        }
        let node = base()?;
        if outermost {
            let Some(order) = self.inner_objects(&cache)? else {
                // A converter of Lua code can give a new value at each
                // call, so each occurrence converts again, in order.
                return self.apply_cache(node, address, &cache);
            };
            let _conversion = ConversionCache::install(self.lua);
            for value in &order {
                if let Some(type_name) = node_type_name(value) {
                    // The error, if any, comes again from the outer conversion.
                    let _ = self.object(type_name, value);
                    self.check_budget()?;
                }
            }
            return self.apply_cache(node, address, &cache);
        }
        let node = self.apply_cache(node, address, &cache)?;
        if let Some(active) = self.lua.app_data_ref::<ActiveObjects>()
            && let Some(map) = active.converted.borrow_mut().as_mut()
        {
            map.insert(address, node.clone());
        }
        Ok(node)
    }

    fn apply_cache(&self, mut node: Node, address: usize, cache: &Table) -> Peek<Node> {
        let _active = ActiveObject::enter(self, address)?;
        for pair in cache.pairs::<Value, Value>() {
            let (key, cached) = pair?;
            let Value::String(key) = key else { continue };
            node = set_property(self, node, &key.text(), &cached)?;
        }
        check_node(self, &node)?;
        Ok(node)
    }

    /// The objects with changed properties inside the cached values of an
    /// object, the innermost first. The outer conversion converts them first
    /// and keeps each result, so that the conversion of each outer object
    /// finds its inner objects done and does not recurse for each level. A
    /// search on the heap finds them. The shortcut is correct only when the
    /// conversion runs no Lua code: `None` when a table has a converter
    /// (`__toinline` or `__toblock`).
    fn inner_objects(&self, cache: &Table) -> Peek<Option<Vec<Value>>> {
        let mut seen = HashSet::new();
        let mut order = Vec::new();
        // A value, its depth in changed objects, and whether its inner
        // values are done (the second visit of an object).
        let mut work: Vec<(Value, usize, bool)> = vec![(Value::Table(cache.clone()), 0, false)];
        while let Some((value, depth, done)) = work.pop() {
            match &value {
                Value::UserData(userdata) if done => order.push(Value::UserData(userdata.clone())),
                Value::UserData(userdata) => {
                    let Some(inner) = cache_of(userdata).filter(|cache| !cache.is_empty()) else {
                        continue;
                    };
                    if !seen.insert(userdata.to_pointer() as usize) {
                        continue;
                    }
                    if depth >= self.max_depth {
                        return Err(PeekError::Thrown(depth_message(self.max_depth)));
                    }
                    work.push((value.clone(), depth, true));
                    work.push((Value::Table(inner), depth + 1, false));
                }
                Value::Table(table) => {
                    if !seen.insert(table.to_pointer() as usize) {
                        continue;
                    }
                    if let Some(metatable) = table.metatable()
                        && CONVERTERS.iter().any(|name| {
                            !matches!(metatable.raw_get::<Value>(*name), Ok(Value::Nil))
                        })
                    {
                        return Ok(None);
                    }
                    for pair in table.pairs::<Value, Value>() {
                        let (_, item) = pair?;
                        if matches!(item, Value::Table(_) | Value::UserData(_)) {
                            work.push((item, depth, false));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(Some(order))
    }
}

/// The largest number of objects with changed properties that one
/// conversion reads inside each other. The conversion of each such object
/// uses much stack in a debug build: this bound keeps the conversion in a
/// thread stack of 2 MB. The conversion reads the inner objects first
/// (`Cx::inner_objects`), so a tree that a script builds level by
/// level stays far below the bound.
pub(crate) const MAX_ACTIVE_OBJECTS: usize = 24;

/// The metamethods that convert a table to an object with Lua code.
const CONVERTERS: [&str; 2] = ["__toinline", "__toblock"];

/// The addresses of the objects with changed properties that the
/// conversions read now, outermost first. It finds an object that contains
/// itself. `converted` holds the result of each inner object while the
/// outermost conversion runs.
#[derive(Default)]
pub(crate) struct ActiveObjects {
    addresses: RefCell<Vec<usize>>,
    converted: RefCell<Option<HashMap<usize, Node>>>,
}

struct ActiveObject<'a> {
    lua: &'a Lua,
}

impl<'a> ActiveObject<'a> {
    fn enter(cx: &Cx<'a>, address: usize) -> Peek<Self> {
        let Some(active) = cx.lua.app_data_ref::<ActiveObjects>() else {
            return Err(PeekError::Thrown(
                "internal error: no list of active objects".into(),
            ));
        };
        let mut addresses = active.addresses.borrow_mut();
        if addresses.contains(&address) {
            // The text of Pandoc, whose conversion of such a value ends
            // when its stack is full.
            return Err(PeekError::Thrown(
                "stack overflow (retrieving a list)".into(),
            ));
        }
        if addresses.len() >= MAX_ACTIVE_OBJECTS {
            return Err(PeekError::Thrown(format!(
                "more than {MAX_ACTIVE_OBJECTS} objects with changed properties are nested \
                 in each other"
            )));
        }
        addresses.push(address);
        Ok(ActiveObject { lua: cx.lua })
    }
}

impl Drop for ActiveObject<'_> {
    fn drop(&mut self) {
        if let Some(active) = self.lua.app_data_ref::<ActiveObjects>() {
            active.addresses.borrow_mut().pop();
        }
    }
}

struct ConversionCache<'a>(&'a Lua);

impl<'a> ConversionCache<'a> {
    fn install(lua: &'a Lua) -> Self {
        if let Some(active) = lua.app_data_ref::<ActiveObjects>() {
            *active.converted.borrow_mut() = Some(HashMap::new());
        }
        Self(lua)
    }
}

impl Drop for ConversionCache<'_> {
    fn drop(&mut self) {
        if let Some(active) = self.0.app_data_ref::<ActiveObjects>() {
            active.converted.borrow_mut().take();
        }
    }
}
