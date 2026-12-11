//! The validator. It type-checks each function body and compiles it to a
//! list of operations with resolved branch targets.

use crate::decode::{
    ConstExpr, FuncType, Module, Reader, Res, ValType, invalid, malformed, unsupported,
};
use crate::{Poller, limit_error};

mod instruction;

/// The largest number of locals (parameters included) of one function.
const MAX_LOCALS: u64 = 50_000;
/// The largest number of compiled operations and branches of all functions
/// together. Each function also counts as [`FUNCTION_ENTRIES`].
pub(crate) const MAX_COMPILED_OPS: u64 = 2_000_000;
/// The memory of one compiled function as a number of operations.
const FUNCTION_ENTRIES: u64 = 4;
/// The largest number of `br_table` targets of all functions together.
pub(crate) const MAX_BR_TABLE_TARGETS: u64 = 262_144;
/// The largest validation work: one unit for each instruction, local and
/// operand type that the validator pushes or pops.
pub(crate) const MAX_VALIDATION_WORK: u64 = 32_000_000;
/// The largest number of nested blocks of a function.
const MAX_CONTROL_DEPTH: usize = 65_536;
/// The largest operand stack height of a function during validation.
const MAX_OPERAND_HEIGHT: usize = 1 << 20;

/// One operation. Blocks, loops and `nop` compile to nothing.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Unreachable,
    Jump(u32),
    JumpIfZero(u32),
    Br(u32),
    BrIf(u32),
    /// The first branch and the number of branches; the last is the default.
    BrTable(u32, u32),
    Return,
    Call(u32),
    CallIndirect(u32, u32),
    Drop,
    Select,
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    Load(u8, u32),
    Store(u8, u32),
    MemorySize,
    MemoryGrow,
    Const(u64),
    /// A numeric operation without immediates, by its opcode, or
    /// `ref.is_null` (0xD1).
    Num(u8),
    TruncSat(u8),
    MemoryInit(u32),
    DataDrop(u32),
    MemoryCopy,
    MemoryFill,
    TableGet(u32),
    TableSet(u32),
    TableInit(u32, u32),
    ElemDrop(u32),
    TableCopy(u32, u32),
    TableGrow(u32),
    TableSize(u32),
    TableFill(u32),
}

/// A branch: the target, the operand height of the target label above the
/// locals, and the number of values that the branch keeps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Branch {
    pub pc: u32,
    pub height: u32,
    pub keep: u32,
}

/// A compiled function body.
pub(crate) struct Code {
    pub params: u32,
    /// The parameters and the declared locals.
    pub locals: u32,
    pub results: u32,
    /// The largest operand height above the locals.
    pub max_height: u32,
    pub ops: Vec<Op>,
    pub branches: Vec<Branch>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Loop,
    If,
    Else,
}

struct Ctrl<'m> {
    kind: Kind,
    params: &'m [ValType],
    results: &'m [ValType],
    height: usize,
    unreachable: bool,
    start: u32,
    /// The branches that go to the end of this block.
    fixups: Vec<u32>,
    /// The `JumpIfZero` of an `if`, or the `Jump` of an `else`.
    jump: usize,
}

impl<'m> Ctrl<'m> {
    fn labels(&self) -> &'m [ValType] {
        if self.kind == Kind::Loop {
            self.params
        } else {
            self.results
        }
    }
}

/// The type list of one value, for a block type.
fn single(ty: ValType) -> &'static [ValType] {
    match ty {
        ValType::I32 => &[ValType::I32],
        ValType::I64 => &[ValType::I64],
        ValType::F32 => &[ValType::F32],
        ValType::F64 => &[ValType::F64],
        ValType::FuncRef => &[ValType::FuncRef],
        ValType::ExternRef => &[ValType::ExternRef],
    }
}

/// The work of all functions of a module.
#[derive(Default)]
struct Totals {
    work: u64,
    entries: u64,
    br_targets: u64,
}

/// The functions that `ref.func` can name in a function body: the
/// functions in element segments, exports and global initializers.
fn declared_functions(module: &Module<'_>) -> Vec<bool> {
    let mut declared = vec![false; module.funcs.len()];
    let mut declare = |expr: &ConstExpr| {
        if let ConstExpr::RefFunc(func) = expr
            && let Some(slot) = declared.get_mut(*func as usize)
        {
            *slot = true;
        }
    };
    module
        .globals
        .iter()
        .for_each(|global| declare(&global.init));
    module
        .elems
        .iter()
        .flat_map(|elem| elem.items.iter())
        .for_each(&mut declare);
    for export in module.exports.iter().filter(|export| export.kind == 0) {
        declare(&ConstExpr::RefFunc(export.index));
    }
    declared
}

/// Validates and compiles each function body of the module. `poller`
/// checks the cancel token and the deadline.
pub(crate) fn compile(module: &Module<'_>, poller: &mut Poller) -> Res<Vec<Code>> {
    if let Some(start) = module.start
        && *module.func_type(start) != FuncType::default()
    {
        return Err(invalid("start function must have type [] -> []"));
    }
    let declared = declared_functions(module);
    let mut totals = Totals::default();
    let imports = module.imports.len();
    let mut codes = Vec::with_capacity(module.bodies.len());
    for (index, body) in module.bodies.iter().enumerate() {
        let ty = module.func_type((imports + index) as u32);
        let validator = Validator::new(module, ty, &declared, &mut totals, poller);
        codes.push(validator.body(body)?);
    }
    Ok(codes)
}

struct Validator<'m, 'a, 'b> {
    module: &'m Module<'a>,
    declared: &'b [bool],
    totals: &'b mut Totals,
    poller: &'b mut Poller,
    /// The work since the last [`Validator::flush`].
    pending: u64,
    locals: Vec<ValType>,
    vals: Vec<Option<ValType>>,
    ctrls: Vec<Ctrl<'m>>,
    ops: Vec<Op>,
    branches: Vec<Branch>,
    max: usize,
    /// The operand types that a `br_table` target pops and pushes back.
    scratch: Vec<Option<ValType>>,
}

impl<'m, 'a, 'b> Validator<'m, 'a, 'b> {
    fn new(
        module: &'m Module<'a>,
        ty: &'m FuncType,
        declared: &'b [bool],
        totals: &'b mut Totals,
        poller: &'b mut Poller,
    ) -> Self {
        Validator {
            module,
            declared,
            totals,
            poller,
            pending: 0,
            locals: ty.params.clone(),
            vals: Vec::new(),
            ctrls: vec![Ctrl {
                kind: Kind::Block,
                params: &[],
                results: &ty.results,
                height: 0,
                unreachable: false,
                start: 0,
                fixups: Vec::new(),
                jump: 0,
            }],
            ops: Vec::new(),
            branches: Vec::new(),
            max: 0,
            scratch: Vec::new(),
        }
    }

    /// Adds the pending work and `units` to the totals, checks the caps,
    /// and checks the cancel token and the deadline.
    fn flush(&mut self, units: u64) -> Res<()> {
        let work = std::mem::take(&mut self.pending).saturating_add(units);
        self.totals.work = self.totals.work.saturating_add(work);
        if self.totals.work > MAX_VALIDATION_WORK {
            return Err(limit_error("the validation work", MAX_VALIDATION_WORK));
        }
        let entries = self.totals.entries
            + FUNCTION_ENTRIES
            + self.ops.len() as u64
            + self.branches.len() as u64;
        if entries > MAX_COMPILED_OPS {
            return Err(limit_error(
                "the number of compiled operations",
                MAX_COMPILED_OPS,
            ));
        }
        if self.vals.len() > MAX_OPERAND_HEIGHT {
            return Err(limit_error(
                "the operand stack height of a function",
                MAX_OPERAND_HEIGHT as u64,
            ));
        }
        self.poller.tick(work)
    }

    fn push(&mut self, ty: Option<ValType>) {
        self.pending += 1;
        self.vals.push(ty);
        self.max = self.max.max(self.vals.len());
    }

    fn push_all(&mut self, types: &[ValType]) {
        for &ty in types {
            self.push(Some(ty));
        }
    }

    fn pop(&mut self) -> Res<Option<ValType>> {
        self.pending += 1;
        let Some(ctrl) = self.ctrls.last() else {
            return Err(malformed("unexpected end"));
        };
        if self.vals.len() == ctrl.height {
            if ctrl.unreachable {
                return Ok(None);
            }
            return Err(invalid("type mismatch: operand stack underflow"));
        }
        Ok(self.vals.pop().flatten())
    }

    /// Pops an operand of type `expected`. Gives the actual type, or `None`
    /// for an unknown operand of unreachable code.
    fn pop_expect(&mut self, expected: ValType) -> Res<Option<ValType>> {
        match self.pop()? {
            Some(actual) if actual != expected => Err(invalid("type mismatch")),
            actual => Ok(actual),
        }
    }

    fn pop_all(&mut self, types: &[ValType]) -> Res<()> {
        types
            .iter()
            .rev()
            .try_for_each(|&ty| self.pop_expect(ty).map(drop))
    }

    fn pop_i32s(&mut self, count: usize) -> Res<()> {
        (0..count).try_for_each(|_| self.pop_expect(ValType::I32).map(drop))
    }

    fn pop_ref(&mut self) -> Res<()> {
        match self.pop()? {
            Some(ty) if !ty.is_ref() => Err(invalid("type mismatch")),
            _ => Ok(()),
        }
    }

    fn set_unreachable(&mut self) {
        if let Some(ctrl) = self.ctrls.last_mut() {
            self.vals.truncate(ctrl.height);
            ctrl.unreachable = true;
        }
    }

    fn emit(&mut self, op: Op) {
        self.ops.push(op);
    }

    fn pc(&self) -> u32 {
        self.ops.len() as u32
    }

    /// The index in `ctrls` of the label at `depth`.
    fn label_index(&self, depth: u32) -> Res<usize> {
        usize::try_from(depth)
            .ok()
            .and_then(|depth| self.ctrls.len().checked_sub(depth)?.checked_sub(1))
            .ok_or_else(|| invalid("unknown label"))
    }

    fn label(&self, depth: u32) -> Res<&Ctrl<'m>> {
        let index = self.label_index(depth)?;
        self.ctrls
            .get(index)
            .ok_or_else(|| invalid("unknown label"))
    }

    /// The operand types of a branch to the label at `depth`.
    fn label_types(&self, depth: u32) -> Res<&'m [ValType]> {
        self.label(depth).map(Ctrl::labels)
    }

    /// Adds a branch to the label at `depth` and returns its index.
    fn branch(&mut self, depth: u32) -> Res<u32> {
        let at = self.label_index(depth)?;
        let index = u32::try_from(self.branches.len())
            .map_err(|_| limit_error("the number of branches", u64::from(u32::MAX)))?;
        let Some(ctrl) = self.ctrls.get_mut(at) else {
            return Err(invalid("unknown label"));
        };
        self.branches.push(Branch {
            pc: ctrl.start,
            height: ctrl.height as u32,
            keep: ctrl.labels().len() as u32,
        });
        if ctrl.kind != Kind::Loop {
            ctrl.fixups.push(index);
        }
        Ok(index)
    }

    fn block_type(&self, r: &mut Reader<'_>) -> Res<(&'m [ValType], &'m [ValType])> {
        let byte = r.peek()?;
        if byte & 0xC0 == 0x40 {
            r.byte()?;
            if byte == 0x40 {
                return Ok((&[], &[]));
            }
            return Ok((&[], single(ValType::from_byte(byte)?)));
        }
        let index = r.sleb(33)?;
        let module: &'m Module<'a> = self.module;
        match usize::try_from(index)
            .ok()
            .and_then(|index| module.types.get(index))
        {
            Some(ty) => Ok((&ty.params, &ty.results)),
            None => Err(invalid("unknown type")),
        }
    }

    fn push_ctrl(&mut self, kind: Kind, params: &'m [ValType], results: &'m [ValType]) -> Res<()> {
        if self.ctrls.len() >= MAX_CONTROL_DEPTH {
            return Err(limit_error(
                "the block nesting depth of a function",
                MAX_CONTROL_DEPTH as u64,
            ));
        }
        self.ctrls.push(Ctrl {
            kind,
            height: self.vals.len(),
            unreachable: false,
            start: self.pc(),
            fixups: Vec::new(),
            jump: self.ops.len(),
            params,
            results,
        });
        self.push_all(params);
        Ok(())
    }

    /// Checks the results at the end of the innermost block and removes it.
    fn pop_ctrl(&mut self) -> Res<Ctrl<'m>> {
        let results = match self.ctrls.last() {
            Some(ctrl) => ctrl.results,
            None => return Err(malformed("unexpected end")),
        };
        self.pop_all(results)?;
        let Some(ctrl) = self.ctrls.pop() else {
            return Err(malformed("unexpected end"));
        };
        if self.vals.len() != ctrl.height {
            return Err(invalid(
                "type mismatch: values remain at the end of a block",
            ));
        }
        Ok(ctrl)
    }

    fn patch(&mut self, at: usize, target: u32) {
        if let Some(Op::Jump(pc) | Op::JumpIfZero(pc)) = self.ops.get_mut(at) {
            *pc = target;
        }
    }

    fn global(&self, index: u32) -> Res<(ValType, bool)> {
        match self.module.globals.get(index as usize) {
            Some(global) => Ok((global.ty, global.mutable)),
            None => Err(invalid("unknown global")),
        }
    }

    fn table(&self, index: u32) -> Res<ValType> {
        match self.module.tables.get(index as usize) {
            Some(table) => Ok(table.elem),
            None => Err(invalid("unknown table")),
        }
    }

    fn local(&self, index: u32) -> Res<ValType> {
        match self.locals.get(index as usize) {
            Some(&ty) => Ok(ty),
            None => Err(invalid("unknown local")),
        }
    }

    fn memory(&self) -> Res<()> {
        if self.module.memory.is_none() {
            return Err(invalid("unknown memory 0"));
        }
        Ok(())
    }

    fn data(&self, index: u32) -> Res<()> {
        match self.module.data_count {
            Some(count) if index < count => Ok(()),
            Some(_) => Err(invalid("unknown data segment")),
            None => Err(malformed("data count section required")),
        }
    }

    /// The element type of the element segment `index`.
    fn elem(&self, index: u32) -> Res<ValType> {
        match self.module.elems.get(index as usize) {
            Some(elem) => Ok(elem.ty),
            None => Err(invalid("unknown elem segment")),
        }
    }

    fn zero_byte(r: &mut Reader<'_>) -> Res<()> {
        if r.byte()? != 0 {
            return Err(unsupported("multiple memories"));
        }
        Ok(())
    }

    fn body(mut self, body: &[u8]) -> Res<Code> {
        let mut r = Reader::new(body);
        let ty = self.locals.len();
        let mut total = ty as u64;
        for _ in 0..r.count()? {
            let count = u64::from(r.u32()?);
            let local = ValType::from_byte(r.byte()?)?;
            total += count;
            if total > MAX_LOCALS {
                return Err(limit_error(
                    "the number of locals of a function",
                    MAX_LOCALS,
                ));
            }
            self.flush(count)?;
            self.locals
                .extend(std::iter::repeat_n(local, count as usize));
        }
        let results = self.ctrls.first().map_or(0, |ctrl| ctrl.results.len());
        while !self.ctrls.is_empty() {
            self.flush(1)?;
            self.instruction(&mut r)?;
        }
        self.flush(0)?;
        if !r.is_empty() {
            return Err(malformed("section size mismatch"));
        }
        self.totals.entries +=
            FUNCTION_ENTRIES + self.ops.len() as u64 + self.branches.len() as u64;
        Ok(Code {
            params: ty as u32,
            locals: self.locals.len() as u32,
            results: results as u32,
            max_height: self.max as u32,
            ops: self.ops,
            branches: self.branches,
        })
    }
}
