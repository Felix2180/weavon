//! The binary decoder of WebAssembly modules.

use crate::{Poller, WasmError, limit_error};
use weavon_ast::SortCold as _;

pub(crate) type Res<T> = Result<T, WasmError>;

/// The largest number of types.
const MAX_TYPES: usize = 100_000;
/// The largest number of functions, imported functions included.
const MAX_FUNCTIONS: usize = 1_000_000;
/// The largest number of imports, globals, exports, element segments or
/// data segments.
const MAX_ITEMS: usize = 100_000;
/// The largest number of tables.
pub(crate) const MAX_TABLES: usize = 64;
/// The largest number of elements of all element segments together.
pub(crate) const MAX_ELEM_ITEMS: usize = 262_144;
/// The largest number of parameters or results of a function type.
const MAX_ARITY: usize = 1_000;

#[cold]
#[inline(never)]
pub(crate) fn malformed(message: &str) -> WasmError {
    WasmError::Malformed(message.into())
}

#[cold]
#[inline(never)]
pub(crate) fn invalid(message: &str) -> WasmError {
    WasmError::Invalid(message.into())
}

#[cold]
#[inline(never)]
pub(crate) fn unsupported(feature: &str) -> WasmError {
    WasmError::UnsupportedFeature(feature.into())
}

/// A value type. A reference value is 0 for null, or a function index plus 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValType {
    I32,
    I64,
    F32,
    F64,
    FuncRef,
    ExternRef,
}

impl ValType {
    pub(crate) fn from_byte(byte: u8) -> Res<ValType> {
        Ok(match byte {
            0x7F => ValType::I32,
            0x7E => ValType::I64,
            0x7D => ValType::F32,
            0x7C => ValType::F64,
            0x70 => ValType::FuncRef,
            0x6F => ValType::ExternRef,
            0x7B => return Err(unsupported("SIMD (v128 values)")),
            0x63..=0x74 => return Err(unsupported("garbage collection or typed references")),
            _ => return Err(malformed("unknown value type")),
        })
    }

    pub(crate) fn is_ref(self) -> bool {
        matches!(self, ValType::FuncRef | ValType::ExternRef)
    }
}

/// The value type and the natural alignment (log2 of the width in bytes) of
/// a load or store opcode in `0x28..=0x3E`.
pub(crate) fn memory_op(op: u8) -> (ValType, u32) {
    use ValType::{F32, F64, I32, I64};
    match op {
        0x28 | 0x36 => (I32, 2),
        0x34 | 0x35 | 0x3E => (I64, 2),
        0x29 | 0x37 => (I64, 3),
        0x2A | 0x38 => (F32, 2),
        0x2B | 0x39 => (F64, 3),
        0x2C | 0x2D | 0x3A => (I32, 0),
        0x2E | 0x2F | 0x3B => (I32, 1),
        0x30 | 0x31 | 0x3C => (I64, 0),
        _ => (I64, 1),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(crate) struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

pub(crate) struct Import<'a> {
    pub module: &'a str,
    pub name: &'a str,
}

pub(crate) struct Table {
    pub elem: ValType,
    pub min: u32,
    pub max: Option<u32>,
}

pub(crate) struct Memory {
    pub min: u32,
    pub max: Option<u32>,
}

#[derive(Clone, Copy)]
pub(crate) enum ConstExpr {
    Value(u64),
    Global(u32),
    RefFunc(u32),
}

pub(crate) struct Global {
    pub ty: ValType,
    pub mutable: bool,
    pub init: ConstExpr,
}

pub(crate) struct Export<'a> {
    pub name: &'a str,
    pub kind: u8,
    pub index: u32,
}

pub(crate) enum Mode {
    Passive,
    Active { index: u32, offset: ConstExpr },
    Declarative,
}

pub(crate) struct Elem {
    pub mode: Mode,
    pub ty: ValType,
    pub items: Vec<ConstExpr>,
}

pub(crate) struct Data<'a> {
    pub mode: Mode,
    pub bytes: &'a [u8],
}

/// A decoded module. `funcs` holds the type index of each function: the
/// imported functions first, then the functions of the code section.
#[derive(Default)]
pub(crate) struct Module<'a> {
    pub types: Vec<FuncType>,
    pub imports: Vec<Import<'a>>,
    pub funcs: Vec<u32>,
    pub tables: Vec<Table>,
    pub memory: Option<Memory>,
    pub globals: Vec<Global>,
    pub exports: Vec<Export<'a>>,
    pub start: Option<u32>,
    pub elems: Vec<Elem>,
    pub datas: Vec<Data<'a>>,
    pub data_count: Option<u32>,
    pub bodies: Vec<&'a [u8]>,
}

impl<'a> Module<'a> {
    pub(crate) fn func_type(&self, func: u32) -> &FuncType {
        static EMPTY: FuncType = FuncType {
            params: Vec::new(),
            results: Vec::new(),
        };
        self.funcs
            .get(func as usize)
            .and_then(|&ty| self.types.get(ty as usize))
            .unwrap_or(&EMPTY)
    }

    /// The function that the module exports with `name`.
    pub(crate) fn export_func(&self, name: &str) -> Option<u32> {
        self.exports
            .iter()
            .find(|export| export.kind == 0 && export.name == name)
            .map(|export| export.index)
    }
}

pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Reader { bytes, pos: 0 }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    pub(crate) fn peek(&self) -> Res<u8> {
        match self.bytes.get(self.pos) {
            Some(&byte) => Ok(byte),
            None => Err(malformed("unexpected end")),
        }
    }

    pub(crate) fn byte(&mut self) -> Res<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Ok(byte)
    }

    pub(crate) fn bytes(&mut self, len: usize) -> Res<&'a [u8]> {
        let end = self.pos.checked_add(len);
        match end.and_then(|end| self.bytes.get(self.pos..end)) {
            Some(slice) => {
                self.pos += len;
                Ok(slice)
            }
            None => Err(malformed("unexpected end")),
        }
    }

    pub(crate) fn uleb(&mut self, bits: u32) -> Res<u64> {
        let mut result = 0u64;
        let mut shift = 0u32;
        loop {
            let byte = self.byte()?;
            let low = u64::from(byte & 0x7F);
            if shift + 7 > bits && (byte & 0x80 != 0 || low >> (bits - shift) != 0) {
                return Err(malformed("integer too large"));
            }
            result |= low << shift;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
            shift += 7;
        }
    }

    pub(crate) fn sleb(&mut self, bits: u32) -> Res<i64> {
        let mut result = 0i64;
        let mut shift = 0u32;
        loop {
            let byte = self.byte()?;
            let low = i64::from(byte & 0x7F);
            if shift + 7 > bits {
                // The unused bits of the last byte repeat the sign bit.
                let rest = bits - shift;
                let high = low >> (rest - 1);
                if byte & 0x80 != 0 || (high != 0 && high != (1 << (8 - rest)) - 1) {
                    return Err(malformed("integer too large"));
                }
            }
            result |= low << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                if shift < 64 && byte & 0x40 != 0 {
                    result |= -1i64 << shift;
                }
                return Ok(result);
            }
        }
    }

    pub(crate) fn u32(&mut self) -> Res<u32> {
        Ok(self.uleb(32)? as u32)
    }

    /// A vector length. Each item has at least one byte, so a length larger
    /// than the remaining bytes is malformed and is never allocated.
    pub(crate) fn count(&mut self) -> Res<u32> {
        let count = self.u32()?;
        if count as usize > self.remaining() {
            return Err(malformed("length out of bounds"));
        }
        Ok(count)
    }

    /// A vector length that, with the `have` items that already exist, is
    /// at most `max`.
    fn capped(&mut self, have: usize, max: usize, what: &str) -> Res<u32> {
        let count = self.count()?;
        if have.saturating_add(count as usize) > max {
            return Err(limit_error(what, max as u64));
        }
        Ok(count)
    }

    pub(crate) fn name(&mut self) -> Res<&'a str> {
        let len = self.u32()? as usize;
        let bytes = self.bytes(len)?;
        std::str::from_utf8(bytes).map_err(|_| malformed("malformed UTF-8 encoding"))
    }

    fn val_type(&mut self) -> Res<ValType> {
        ValType::from_byte(self.byte()?)
    }

    fn ref_type(&mut self) -> Res<ValType> {
        let ty = self.val_type()?;
        if !ty.is_ref() {
            return Err(malformed("malformed reference type"));
        }
        Ok(ty)
    }

    fn limits(&mut self, max_value: u64) -> Res<(u32, Option<u32>)> {
        let flags = self.byte()?;
        match flags {
            0 | 1 => {}
            2 | 3 => return Err(unsupported("threads (shared memory)")),
            4..=7 => return Err(unsupported("memory64 or table64")),
            _ => return Err(unsupported("custom page sizes or unknown limits")),
        }
        let min = self.u32()?;
        let max = if flags == 1 { Some(self.u32()?) } else { None };
        if u64::from(min) > max_value || max.is_some_and(|max| u64::from(max) > max_value) {
            return Err(invalid("memory size must be at most 65536 pages (4GiB)"));
        }
        if max.is_some_and(|max| max < min) {
            return Err(invalid("size minimum must not be greater than maximum"));
        }
        Ok((min, max))
    }

    /// A constant expression of type `ty`.
    fn const_expr(&mut self, ty: ValType, globals: &[Global], funcs: usize) -> Res<ConstExpr> {
        let (expr, got) = match self.byte()? {
            0x41 => (
                ConstExpr::Value(u64::from(self.sleb(32)? as u32)),
                ValType::I32,
            ),
            0x42 => (ConstExpr::Value(self.sleb(64)? as u64), ValType::I64),
            0x43 => (
                ConstExpr::Value(u64::from(le_u32(self.bytes(4)?))),
                ValType::F32,
            ),
            0x44 => (ConstExpr::Value(le_u64(self.bytes(8)?)), ValType::F64),
            0x23 => {
                let index = self.u32()?;
                match globals.get(index as usize) {
                    Some(global) if !global.mutable => (ConstExpr::Global(index), global.ty),
                    Some(_) => return Err(invalid("constant expression required")),
                    None => return Err(invalid("unknown global")),
                }
            }
            0xD0 => (ConstExpr::Value(0), self.ref_type()?),
            0xD2 => {
                let func = self.u32()?;
                if func as usize >= funcs {
                    return Err(invalid("unknown function"));
                }
                (ConstExpr::RefFunc(func), ValType::FuncRef)
            }
            _ => return Err(invalid("constant expression required")),
        };
        match self.byte()? {
            0x0B => {}
            0x41 | 0x42 | 0x23 | 0x6A..=0x6C | 0x7C..=0x7E => {
                return Err(unsupported("extended constant expressions"));
            }
            _ => return Err(invalid("constant expression required")),
        }
        if got != ty {
            return Err(invalid("type mismatch"));
        }
        Ok(expr)
    }
}

pub(crate) fn le_u32(bytes: &[u8]) -> u32 {
    let mut word = [0u8; 4];
    word.copy_from_slice(bytes.get(..4).unwrap_or(&[0; 4]));
    u32::from_le_bytes(word)
}

pub(crate) fn le_u64(bytes: &[u8]) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(bytes.get(..8).unwrap_or(&[0; 8]));
    u64::from_le_bytes(word)
}

/// Decodes a module and checks its structure. The validator checks the
/// function bodies. `poller` checks the cancel token and the deadline.
pub(crate) fn parse<'a>(bytes: &'a [u8], poller: &mut Poller) -> Res<Module<'a>> {
    let mut reader = Reader::new(bytes);
    if reader.bytes(4).ok() != Some(b"\0asm".as_slice()) {
        return Err(malformed("magic header not detected"));
    }
    match reader
        .bytes(4)
        .map_err(|_| malformed("unknown binary version"))?
    {
        [1, 0, 0, 0] => {}
        [_, _, 1, 0] => return Err(unsupported("WebAssembly components (WASI preview 2)")),
        _ => return Err(malformed("unknown binary version")),
    }
    let mut module = Module::default();
    let mut last = 0u8;
    while !reader.is_empty() {
        let id = reader.byte()?;
        let size = reader.u32()? as usize;
        let mut section = Reader::new(reader.bytes(size)?);
        if id != 0 {
            let order = match id {
                1..=9 => id * 2,
                12 => 19,
                10 => 20,
                11 => 22,
                13 => return Err(unsupported("exception handling (tag section)")),
                _ => return Err(malformed("malformed section id")),
            };
            if order <= last {
                return Err(malformed("unexpected section order"));
            }
            last = order;
        }
        poller.tick(1)?;
        section_body(&mut module, id, &mut section, poller)?;
        if !section.is_empty() {
            return Err(malformed("section size mismatch"));
        }
    }
    if module.funcs.len() - module.imports.len() != module.bodies.len() {
        return Err(malformed(
            "function and code section have inconsistent lengths",
        ));
    }
    if module
        .data_count
        .is_some_and(|count| count as usize != module.datas.len())
    {
        return Err(malformed(
            "data count and data section have inconsistent lengths",
        ));
    }
    let mut names: Vec<&str> = module.exports.iter().map(|export| export.name).collect();
    names.sort_cold();
    if names.windows(2).any(|pair| pair.first() == pair.get(1)) {
        return Err(invalid("duplicate export name"));
    }
    Ok(module)
}

fn section_body<'a>(
    module: &mut Module<'a>,
    id: u8,
    s: &mut Reader<'a>,
    poller: &mut Poller,
) -> Res<()> {
    match id {
        0 => {
            s.name()?;
            s.pos = s.bytes.len();
        }
        1 => {
            for _ in 0..s.capped(module.types.len(), MAX_TYPES, "the number of types")? {
                poller.tick(1)?;
                match s.byte()? {
                    0x60 => {}
                    0x4E..=0x50 | 0x5D..=0x5F => {
                        return Err(unsupported("garbage collection types"));
                    }
                    _ => return Err(malformed("integer representation too long")),
                }
                let mut ty = FuncType::default();
                for _ in 0..s.capped(0, MAX_ARITY, "the number of parameters of a type")? {
                    ty.params.push(s.val_type()?);
                }
                for _ in 0..s.capped(0, MAX_ARITY, "the number of results of a type")? {
                    ty.results.push(s.val_type()?);
                }
                module.types.push(ty);
            }
        }
        2 => {
            for _ in 0..s.capped(0, MAX_ITEMS, "the number of imports")? {
                poller.tick(1)?;
                if module.funcs.len() >= MAX_FUNCTIONS {
                    return Err(limit_error("the number of functions", MAX_FUNCTIONS as u64));
                }
                let import = Import {
                    module: s.name()?,
                    name: s.name()?,
                };
                match s.byte()? {
                    0 => {
                        let ty = s.u32()?;
                        if ty as usize >= module.types.len() {
                            return Err(invalid("unknown type"));
                        }
                        module.funcs.push(ty);
                        module.imports.push(import);
                    }
                    1 => return Err(unsupported("imported tables")),
                    2 => return Err(unsupported("imported memory")),
                    3 => return Err(unsupported("imported globals")),
                    4 => return Err(unsupported("exception handling (imported tags)")),
                    _ => return Err(malformed("malformed import kind")),
                }
            }
        }
        3 => {
            for _ in 0..s.capped(module.funcs.len(), MAX_FUNCTIONS, "the number of functions")? {
                poller.tick(1)?;
                let ty = s.u32()?;
                if ty as usize >= module.types.len() {
                    return Err(invalid("unknown type"));
                }
                module.funcs.push(ty);
            }
        }
        4 => {
            for _ in 0..s.capped(0, MAX_TABLES, "the number of tables")? {
                let elem = s.ref_type()?;
                let (min, max) = s.limits(u64::from(u32::MAX))?;
                module.tables.push(Table { elem, min, max });
            }
        }
        5 => {
            for _ in 0..s.count()? {
                if module.memory.is_some() {
                    return Err(unsupported("multiple memories"));
                }
                let (min, max) = s.limits(65_536)?;
                module.memory = Some(Memory { min, max });
            }
        }
        6 => {
            for _ in 0..s.capped(0, MAX_ITEMS, "the number of globals")? {
                poller.tick(1)?;
                let ty = s.val_type()?;
                let mutable = match s.byte()? {
                    0 => false,
                    1 => true,
                    _ => return Err(malformed("malformed mutability")),
                };
                let init = s.const_expr(ty, &module.globals, module.funcs.len())?;
                module.globals.push(Global { ty, mutable, init });
            }
        }
        7 => {
            for _ in 0..s.capped(0, MAX_ITEMS, "the number of exports")? {
                poller.tick(1)?;
                let name = s.name()?;
                let kind = s.byte()?;
                let index = s.u32()? as usize;
                let known = match kind {
                    0 => index < module.funcs.len(),
                    1 => index < module.tables.len(),
                    2 => index == 0 && module.memory.is_some(),
                    3 => index < module.globals.len(),
                    4 => return Err(unsupported("exception handling (exported tags)")),
                    _ => return Err(malformed("malformed export kind")),
                };
                if !known {
                    return Err(invalid("unknown export index"));
                }
                module.exports.push(Export {
                    name,
                    kind,
                    index: index as u32,
                });
            }
        }
        8 => {
            let func = s.u32()?;
            if func as usize >= module.funcs.len() {
                return Err(invalid("unknown function"));
            }
            module.start = Some(func);
        }
        9 => {
            let mut items = 0;
            for _ in 0..s.capped(0, MAX_ITEMS, "the number of element segments")? {
                poller.tick(1)?;
                let elem = elem_segment(module, s, items)?;
                items += elem.items.len();
                poller.tick(elem.items.len() as u64)?;
                module.elems.push(elem);
            }
        }
        12 => module.data_count = Some(s.u32()?),
        10 => {
            let expected = module.funcs.len().saturating_sub(module.imports.len());
            let count = s.count()?;
            if usize::try_from(count).ok() != Some(expected) {
                return Err(malformed(
                    "function and code section have inconsistent lengths",
                ));
            }
            for _ in 0..count {
                poller.tick(1)?;
                let size = s.u32()? as usize;
                module.bodies.push(s.bytes(size)?);
            }
        }
        11 => {
            for _ in 0..s.capped(0, MAX_ITEMS, "the number of data segments")? {
                poller.tick(1)?;
                let flags = s.u32()?;
                if flags == 2 && s.u32()? != 0 {
                    return Err(unsupported("multiple memories"));
                }
                let mode = match flags {
                    1 => Mode::Passive,
                    0 | 2 => {
                        if module.memory.is_none() {
                            return Err(invalid("unknown memory 0"));
                        }
                        let offset = s.const_expr(ValType::I32, &module.globals, 0)?;
                        Mode::Active { index: 0, offset }
                    }
                    _ => return Err(malformed("malformed data segment flags")),
                };
                let len = s.u32()? as usize;
                let bytes = s.bytes(len)?;
                module.datas.push(Data { mode, bytes });
            }
        }
        _ => return Err(malformed("malformed section id")),
    }
    Ok(())
}

/// Decodes an element segment. `have` is the number of elements of the
/// earlier segments.
fn elem_segment(module: &Module<'_>, s: &mut Reader<'_>, have: usize) -> Res<Elem> {
    let flags = s.u32()?;
    if flags > 7 {
        return Err(malformed("malformed elements segment kind"));
    }
    let funcs = module.funcs.len();
    let mode = match flags & 3 {
        1 => Mode::Passive,
        3 => Mode::Declarative,
        _ => {
            let index = if flags & 2 != 0 { s.u32()? } else { 0 };
            let offset = s.const_expr(ValType::I32, &module.globals, funcs)?;
            Mode::Active { index, offset }
        }
    };
    let ty = if flags & 3 == 0 {
        ValType::FuncRef
    } else if flags & 4 == 0 {
        if s.byte()? != 0 {
            return Err(malformed("malformed element kind"));
        }
        ValType::FuncRef
    } else {
        s.ref_type()?
    };
    if let Mode::Active { index, .. } = &mode {
        match module.tables.get(*index as usize) {
            Some(table) if table.elem == ty => {}
            Some(_) => return Err(invalid("type mismatch")),
            None => return Err(invalid("unknown table")),
        }
    }
    let count = s.capped(
        have,
        MAX_ELEM_ITEMS,
        "the number of elements of all element segments",
    )?;
    let mut items = Vec::with_capacity(count as usize);
    for _ in 0..count {
        items.push(if flags & 4 == 0 {
            let func = s.u32()?;
            if func as usize >= funcs {
                return Err(invalid("unknown function"));
            }
            ConstExpr::RefFunc(func)
        } else {
            s.const_expr(ty, &module.globals, funcs)?
        });
    }
    Ok(Elem { mode, ty, items })
}
