//! The instance and the interpreter.

use std::time::Instant;

use weavon_core::{CancelToken, Context};

use crate::decode::{ConstExpr, Mode, Module, Res, memory_op};
use crate::validate::{Code, Op};
use crate::wasi::{HostFn, Wasi};
use crate::{WasmError, WasmFilterLimits};

const PAGE: u64 = 65_536;
/// The number of fuel units between two checks of the cancel token and the
/// deadline.
const POLL: u64 = crate::POLL;
/// The largest number of bytes that a segment initialization or a
/// `memory.grow` copies or fills between two checks of the cancel token
/// and the deadline.
const CHUNK: usize = 1 << 20;

#[cold]
#[inline(never)]
pub(crate) fn trap(message: &str) -> WasmError {
    WasmError::Trap(message.into())
}

#[cold]
#[inline(never)]
fn out_of_bounds() -> WasmError {
    trap("out of bounds memory access")
}

/// The bytes `at..at + len` of a linear memory.
pub(crate) fn slice(memory: &[u8], at: u64, len: u64) -> Res<&[u8]> {
    let range = usize::try_from(at)
        .ok()
        .zip(usize::try_from(at.saturating_add(len)).ok());
    match range.and_then(|(start, end)| memory.get(start..end)) {
        Some(bytes) => Ok(bytes),
        None => Err(out_of_bounds()),
    }
}

pub(crate) fn slice_mut(memory: &mut [u8], at: u64, len: u64) -> Res<&mut [u8]> {
    let range = usize::try_from(at)
        .ok()
        .zip(usize::try_from(at.saturating_add(len)).ok());
    match range.and_then(|(start, end)| memory.get_mut(start..end)) {
        Some(bytes) => Ok(bytes),
        None => Err(out_of_bounds()),
    }
}

/// Checks that `at..at + len` is inside a sequence of `size` items.
fn check_range(at: u32, len: u32, size: usize) -> Option<(usize, usize)> {
    let end = u64::from(at) + u64::from(len);
    (end <= size as u64).then_some((at as usize, end as usize))
}

#[derive(Clone, Copy)]
struct Frame {
    code: u32,
    pc: u32,
    base: u32,
    sp0: u32,
}

pub(crate) struct Instance<'m> {
    module: &'m Module<'m>,
    codes: &'m [Code],
    hosts: Vec<HostFn>,
    pub(crate) memory: Vec<u8>,
    max_pages: u64,
    pub(crate) memory_limit_hit: bool,
    globals: Vec<u64>,
    tables: Vec<Vec<u64>>,
    /// The number of elements of all tables together.
    table_elements: u64,
    datas: Vec<&'m [u8]>,
    elems: Vec<Vec<u64>>,
    stack: Vec<u64>,
    pub(crate) fuel: u64,
    next_poll: u64,
    pub(crate) limits: WasmFilterLimits,
    cancel: Option<CancelToken>,
    deadline: Option<Instant>,
    pub(crate) wasi: Wasi<'m>,
}

impl<'m> Instance<'m> {
    /// Links the imports and allocates the memory, the globals and the
    /// tables. Each size is checked against the limits before allocation.
    pub(crate) fn new(
        module: &'m Module<'m>,
        codes: &'m [Code],
        limits: &WasmFilterLimits,
        wasi: Wasi<'m>,
        context: &Context,
    ) -> Res<Self> {
        let mut hosts = Vec::with_capacity(module.imports.len());
        for (index, import) in module.imports.iter().enumerate() {
            let ty = module.func_type(index as u32);
            hosts.push(crate::wasi::link(import.module, import.name, ty)?);
        }
        let (memory, max_pages) = match &module.memory {
            Some(memory) => {
                let Some(bytes) = u64::from(memory.min)
                    .checked_mul(PAGE)
                    .filter(|&bytes| bytes <= limits.max_memory_bytes)
                    .and_then(|bytes| usize::try_from(bytes).ok())
                else {
                    return Err(crate::limit_error(
                        "the initial memory size in bytes",
                        limits.max_memory_bytes,
                    ));
                };
                (vec![0u8; bytes], memory.max.map_or(PAGE, u64::from))
            }
            None => (Vec::new(), 0),
        };
        // One budget covers all tables; the check comes before allocation.
        let table_elements: u64 = module.tables.iter().map(|t| u64::from(t.min)).sum();
        if table_elements > u64::from(limits.max_table_elements) {
            return Err(crate::limit_error(
                "the initial number of elements of all tables",
                u64::from(limits.max_table_elements),
            ));
        }
        let tables = module
            .tables
            .iter()
            .map(|table| vec![0u64; table.min as usize])
            .collect();
        let mut instance = Instance {
            module,
            codes,
            hosts,
            memory,
            max_pages,
            memory_limit_hit: false,
            globals: Vec::with_capacity(module.globals.len()),
            tables,
            table_elements,
            datas: module.datas.iter().map(|data| data.bytes).collect(),
            elems: Vec::with_capacity(module.elems.len()),
            stack: Vec::with_capacity(limits.max_value_stack.min(65_536) as usize),
            fuel: limits.max_fuel,
            next_poll: limits.max_fuel.saturating_sub(POLL),
            limits: *limits,
            cancel: context.cancel_token().cloned(),
            deadline: context.deadline(),
            wasi,
        };
        for global in &module.globals {
            let value = instance.eval(global.init);
            instance.globals.push(value);
        }
        for elem in &module.elems {
            let items = elem.items.iter().map(|&item| instance.eval(item)).collect();
            instance.elems.push(items);
        }
        Ok(instance)
    }

    fn eval(&self, expr: ConstExpr) -> u64 {
        match expr {
            ConstExpr::Value(value) => value,
            ConstExpr::Global(index) => self.globals.get(index as usize).copied().unwrap_or(0),
            ConstExpr::RefFunc(func) => u64::from(func) + 1,
        }
    }

    /// Copies the active segments into the tables and the memory, and runs
    /// the start function.
    pub(crate) fn initialize(&mut self) -> Res<()> {
        let module = self.module;
        for (index, elem) in module.elems.iter().enumerate() {
            if let Mode::Active {
                index: table,
                offset,
            } = elem.mode
            {
                let offset = self.eval(offset) as u32;
                let len = elem.items.len() as u32;
                self.table_init(index as u32, table, offset, 0, len)?;
            }
            if !matches!(elem.mode, Mode::Passive)
                && let Some(items) = self.elems.get_mut(index)
            {
                items.clear();
            }
        }
        for (index, data) in module.datas.iter().enumerate() {
            if let Mode::Active { offset, .. } = data.mode {
                let offset = self.eval(offset) as u32;
                self.memory_init(index as u32, offset, 0, data.bytes.len() as u32)?;
                if let Some(bytes) = self.datas.get_mut(index) {
                    *bytes = &[];
                }
            }
        }
        if let Some(start) = module.start {
            self.invoke(start, &[])?;
        }
        Ok(())
    }

    /// Calls a function with arguments and returns its results.
    pub(crate) fn invoke(&mut self, func: u32, args: &[u64]) -> Res<Vec<u64>> {
        self.stack.clear();
        self.stack.extend_from_slice(args);
        self.run(func)?;
        let results = self.module.func_type(func).results.len();
        let start = self.stack.len().saturating_sub(results);
        Ok(self.stack.split_off(start))
    }

    pub(crate) fn pop(&mut self) -> u64 {
        self.stack.pop().unwrap_or(0)
    }

    pub(crate) fn pop32(&mut self) -> u32 {
        self.pop() as u32
    }

    pub(crate) fn push(&mut self, value: u64) {
        self.stack.push(value);
    }

    fn push_bool(&mut self, value: bool) {
        self.stack.push(u64::from(value));
    }

    fn out_of_fuel<T>(&self) -> Res<T> {
        Err(crate::limit_error(
            "the fuel use (instructions)",
            self.limits.max_fuel,
        ))
    }

    fn poll(&mut self) -> Res<()> {
        self.next_poll = self.fuel.saturating_sub(POLL);
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            return Err(WasmError::Interrupted(weavon_core::Error::Cancelled));
        }
        Context::check_deadline_at(self.deadline).map_err(WasmError::Interrupted)
    }

    /// Uses `units` of fuel.
    pub(crate) fn charge(&mut self, units: u64) -> Res<()> {
        if self.fuel < units {
            self.fuel = 0;
            return self.out_of_fuel();
        }
        self.fuel -= units;
        if self.fuel < self.next_poll {
            self.poll()?;
        }
        Ok(())
    }

    fn code(&self, index: u32) -> Res<&'m Code> {
        let codes: &'m [Code] = self.codes;
        match codes.get(index as usize) {
            Some(code) => Ok(code),
            None => Err(trap("unknown function")),
        }
    }

    /// Makes the frame of a defined function whose arguments are on the
    /// stack. The check of the value stack limit covers the deepest operand
    /// stack of the function, so later pushes need no check.
    fn frame(&mut self, index: u32) -> Res<Frame> {
        let code = self.code(index)?;
        let Some(base) = self.stack.len().checked_sub(code.params as usize) else {
            return Err(trap("operand stack underflow"));
        };
        let sp0 = base + code.locals as usize;
        if sp0 + code.max_height as usize > self.limits.max_value_stack as usize {
            return Err(crate::limit_error(
                "the value stack size",
                u64::from(self.limits.max_value_stack),
            ));
        }
        self.stack.resize(sp0, 0);
        Ok(Frame {
            code: index,
            pc: 0,
            base: base as u32,
            sp0: sp0 as u32,
        })
    }

    /// Keeps the top `keep` values and moves them down to `dst`.
    fn unwind(&mut self, dst: usize, keep: usize) -> Res<()> {
        let len = self.stack.len();
        let Some(src) = len.checked_sub(keep) else {
            return Err(trap("operand stack underflow"));
        };
        if dst > src {
            return Err(trap("operand stack underflow"));
        }
        if dst < src {
            self.stack.copy_within(src..len, dst);
            self.stack.truncate(dst + keep);
        }
        Ok(())
    }

    fn branch(&mut self, code: &Code, index: u32, frame: &mut Frame) -> Res<()> {
        let Some(branch) = code.branches.get(index as usize).copied() else {
            return Err(trap("unknown branch"));
        };
        self.unwind(
            frame.sp0 as usize + branch.height as usize,
            branch.keep as usize,
        )?;
        frame.pc = branch.pc;
        Ok(())
    }

    /// Starts a call of `func`. Returns the code of a defined function; a
    /// host function runs at once.
    fn enter(
        &mut self,
        func: u32,
        frames: &mut Vec<Frame>,
        frame: &mut Frame,
    ) -> Res<Option<&'m Code>> {
        let imports = self.hosts.len() as u32;
        if func < imports {
            self.host(func)?;
            return Ok(None);
        }
        if frames.len() + 1 >= self.limits.max_call_depth as usize {
            return Err(crate::limit_error(
                "the call depth",
                u64::from(self.limits.max_call_depth),
            ));
        }
        frames.push(*frame);
        *frame = self.frame(func - imports)?;
        self.code(frame.code).map(Some)
    }

    fn host(&mut self, index: u32) -> Res<()> {
        match self.hosts.get(index as usize).copied() {
            Some(host) => self.call_host(host),
            None => Err(trap("unknown function")),
        }
    }

    fn indirect(&mut self, ty: u32, table: u32) -> Res<u32> {
        let index = self.pop32();
        let Some(&value) = self
            .tables
            .get(table as usize)
            .and_then(|table| table.get(index as usize))
        else {
            return Err(trap("undefined element"));
        };
        if value == 0 {
            return Err(trap("uninitialized element"));
        }
        let func = (value - 1) as u32;
        let expected = self.module.types.get(ty as usize);
        if expected != Some(self.module.func_type(func)) {
            return Err(trap("indirect call type mismatch"));
        }
        Ok(func)
    }

    fn run(&mut self, entry: u32) -> Res<()> {
        let imports = self.hosts.len() as u32;
        if entry < imports {
            return self.host(entry);
        }
        let mut frames: Vec<Frame> = Vec::new();
        let mut frame = self.frame(entry - imports)?;
        let mut code = self.code(frame.code)?;
        loop {
            let Some(&op) = code.ops.get(frame.pc as usize) else {
                return Err(trap("invalid program counter"));
            };
            frame.pc += 1;
            if self.fuel == 0 {
                return self.out_of_fuel();
            }
            self.fuel -= 1;
            if self.fuel < self.next_poll {
                self.poll()?;
            }
            match op {
                Op::Unreachable => return Err(trap("unreachable")),
                Op::Jump(pc) => frame.pc = pc,
                Op::JumpIfZero(pc) => {
                    if self.pop32() == 0 {
                        frame.pc = pc;
                    }
                }
                Op::Br(index) => self.branch(code, index, &mut frame)?,
                Op::BrIf(index) => {
                    if self.pop32() != 0 {
                        self.branch(code, index, &mut frame)?;
                    }
                }
                Op::BrTable(start, count) => {
                    let selected = self.pop32().min(count.saturating_sub(1));
                    self.branch(code, start + selected, &mut frame)?;
                }
                Op::Return => {
                    self.unwind(frame.base as usize, code.results as usize)?;
                    match frames.pop() {
                        Some(caller) => {
                            frame = caller;
                            code = self.code(frame.code)?;
                        }
                        None => return Ok(()),
                    }
                }
                Op::Call(func) => {
                    if let Some(callee) = self.enter(func, &mut frames, &mut frame)? {
                        code = callee;
                    }
                }
                Op::CallIndirect(ty, table) => {
                    let func = self.indirect(ty, table)?;
                    if let Some(callee) = self.enter(func, &mut frames, &mut frame)? {
                        code = callee;
                    }
                }
                Op::Drop => {
                    self.pop();
                }
                Op::Select => {
                    let condition = self.pop32();
                    let b = self.pop();
                    let a = self.pop();
                    self.push(if condition != 0 { a } else { b });
                }
                Op::LocalGet(index) => {
                    let value = self.stack.get(frame.base as usize + index as usize);
                    let value = value.copied().unwrap_or(0);
                    self.push(value);
                }
                Op::LocalSet(index) | Op::LocalTee(index) => {
                    let value = self.pop();
                    if let Some(slot) = self.stack.get_mut(frame.base as usize + index as usize) {
                        *slot = value;
                    }
                    if matches!(op, Op::LocalTee(_)) {
                        self.push(value);
                    }
                }
                Op::GlobalGet(index) => {
                    let value = self.globals.get(index as usize).copied().unwrap_or(0);
                    self.push(value);
                }
                Op::GlobalSet(index) => {
                    let value = self.pop();
                    if let Some(slot) = self.globals.get_mut(index as usize) {
                        *slot = value;
                    }
                }
                Op::Load(op, offset) => self.load(op, offset)?,
                Op::Store(op, offset) => self.store(op, offset)?,
                Op::MemorySize => {
                    let pages = self.memory.len() as u64 / PAGE;
                    self.push(pages);
                }
                Op::MemoryGrow => {
                    let delta = self.pop32();
                    let result = self.memory_grow(delta)?;
                    self.push(u64::from(result));
                }
                Op::Const(value) => self.push(value),
                Op::Num(op) => self.numeric(op)?,
                Op::TruncSat(sub) => self.trunc_sat(sub),
                _ => self.bulk(op)?,
            }
        }
    }

    /// Grows the memory by `delta` pages. Gives the old size in pages, or
    /// -1 when the new size is above the module maximum or the limit. The
    /// check comes before the allocation. The zero fill uses one fuel unit
    /// for each 64 bytes, in chunks of [`CHUNK`] bytes.
    fn memory_grow(&mut self, delta: u32) -> Res<u32> {
        let old = self.memory.len() as u64 / PAGE;
        let new = old + u64::from(delta);
        if self.module.memory.is_none() || new > self.max_pages {
            return Ok(u32::MAX);
        }
        let Some(bytes) = new
            .checked_mul(PAGE)
            .filter(|&bytes| bytes <= self.limits.max_memory_bytes)
            .and_then(|bytes| usize::try_from(bytes).ok())
        else {
            self.memory_limit_hit = true;
            return Ok(u32::MAX);
        };
        let added = bytes - self.memory.len();
        self.charge(added as u64 >> 6)?;
        if self.memory.try_reserve_exact(added).is_err() {
            self.memory_limit_hit = true;
            return Ok(u32::MAX);
        }
        while self.memory.len() < bytes {
            let step = CHUNK.min(bytes - self.memory.len());
            self.memory.resize(self.memory.len() + step, 0);
            if self.memory.len() < bytes {
                self.poll()?;
            }
        }
        Ok(old as u32)
    }

    fn load(&mut self, op: u8, offset: u32) -> Res<()> {
        let width = 1u64 << memory_op(op).1;
        let at = u64::from(self.pop32()) + u64::from(offset);
        let mut raw = [0u8; 8];
        for (to, from) in raw.iter_mut().zip(slice(&self.memory, at, width)?) {
            *to = *from;
        }
        let v = u64::from_le_bytes(raw);
        self.push(match op {
            0x2C => u64::from(v as i8 as i32 as u32),
            0x2E => u64::from(v as i16 as i32 as u32),
            0x30 => v as i8 as i64 as u64,
            0x32 => v as i16 as i64 as u64,
            0x34 => v as i32 as i64 as u64,
            _ => v,
        });
        Ok(())
    }

    fn store(&mut self, op: u8, offset: u32) -> Res<()> {
        let width = 1u64 << memory_op(op).1;
        let value = self.pop();
        let at = u64::from(self.pop32()) + u64::from(offset);
        let target = slice_mut(&mut self.memory, at, width)?;
        for (to, from) in target.iter_mut().zip(value.to_le_bytes()) {
            *to = from;
        }
        Ok(())
    }

    /// Copies `len` bytes of a data segment into the memory. The copy uses
    /// one fuel unit for each 64 bytes, in chunks of [`CHUNK`] bytes.
    fn memory_init(&mut self, data: u32, dst: u32, src: u32, len: u32) -> Res<()> {
        let bytes: &'m [u8] = self.datas.get(data as usize).copied().unwrap_or_default();
        let (Some((s, _)), Some((d, _))) = (
            check_range(src, len, bytes.len()),
            check_range(dst, len, self.memory.len()),
        ) else {
            return Err(out_of_bounds());
        };
        self.charge(u64::from(len) >> 6)?;
        let len = len as usize;
        let mut done = 0;
        while done < len {
            let step = CHUNK.min(len - done);
            let (from, to) = (s + done..s + done + step, d + done..d + done + step);
            if let (Some(to), Some(from)) = (self.memory.get_mut(to), bytes.get(from)) {
                to.copy_from_slice(from);
            }
            done += step;
            if done < len {
                self.poll()?;
            }
        }
        Ok(())
    }

    /// Copies `len` elements of an element segment into a table. The copy
    /// uses one fuel unit for each 16 elements.
    fn table_init(&mut self, elem: u32, table: u32, dst: u32, src: u32, len: u32) -> Res<()> {
        self.charge(u64::from(len) >> 4)?;
        let items = self.elems.get(elem as usize).map_or(&[][..], Vec::as_slice);
        let Some(target) = self.tables.get_mut(table as usize) else {
            return Err(trap("unknown table"));
        };
        match (
            check_range(src, len, items.len()),
            check_range(dst, len, target.len()),
        ) {
            (Some((s, se)), Some((d, de))) => {
                if let (Some(to), Some(from)) = (target.get_mut(d..de), items.get(s..se)) {
                    to.copy_from_slice(from);
                }
                Ok(())
            }
            _ => Err(trap("out of bounds table access")),
        }
    }

    fn bulk(&mut self, op: Op) -> Res<()> {
        match op {
            Op::MemoryInit(data) => {
                let [dst, src, len] = self.pop3();
                self.memory_init(data, dst, src, len)?;
            }
            Op::DataDrop(data) => {
                if let Some(bytes) = self.datas.get_mut(data as usize) {
                    *bytes = &[];
                }
            }
            Op::MemoryCopy => {
                let [dst, src, len] = self.pop3();
                self.charge(u64::from(len) >> 6)?;
                let size = self.memory.len();
                match (check_range(src, len, size), check_range(dst, len, size)) {
                    (Some((s, se)), Some((d, _))) => self.memory.copy_within(s..se, d),
                    _ => return Err(out_of_bounds()),
                }
            }
            Op::MemoryFill => {
                let [dst, value, len] = self.pop3();
                self.charge(u64::from(len) >> 6)?;
                match check_range(dst, len, self.memory.len()) {
                    Some((d, de)) => {
                        if let Some(bytes) = self.memory.get_mut(d..de) {
                            bytes.fill(value as u8);
                        }
                    }
                    None => return Err(out_of_bounds()),
                }
            }
            Op::TableGet(table) => {
                let index = self.pop32();
                let value = self.table_mut(table)?.get(index as usize).copied();
                match value {
                    Some(value) => self.push(value),
                    None => return Err(trap("out of bounds table access")),
                }
            }
            Op::TableSet(table) => {
                let value = self.pop();
                let index = self.pop32();
                match self.table_mut(table)?.get_mut(index as usize) {
                    Some(slot) => *slot = value,
                    None => return Err(trap("out of bounds table access")),
                }
            }
            Op::TableInit(elem, table) => {
                let [dst, src, len] = self.pop3();
                self.table_init(elem, table, dst, src, len)?;
            }
            Op::ElemDrop(elem) => {
                if let Some(items) = self.elems.get_mut(elem as usize) {
                    items.clear();
                }
            }
            Op::TableCopy(dst_table, src_table) => {
                let [dst, src, len] = self.pop3();
                self.charge(u64::from(len) >> 4)?;
                let items = self.table_mut(src_table)?;
                let Some((s, se)) = check_range(src, len, items.len()) else {
                    return Err(trap("out of bounds table access"));
                };
                let copied: Vec<u64> = items.get(s..se).unwrap_or_default().to_vec();
                let target = self.table_mut(dst_table)?;
                match check_range(dst, len, target.len()) {
                    Some((d, de)) => {
                        if let Some(to) = target.get_mut(d..de) {
                            to.copy_from_slice(&copied);
                        }
                    }
                    None => return Err(trap("out of bounds table access")),
                }
            }
            Op::TableGrow(table) => {
                let delta = self.pop32();
                let value = self.pop();
                let declared = self
                    .module
                    .tables
                    .get(table as usize)
                    .and_then(|table| table.max)
                    .unwrap_or(u32::MAX);
                self.charge(u64::from(delta) >> 4)?;
                // The limit covers all tables together.
                let total = self.table_elements + u64::from(delta);
                let within = total <= u64::from(self.limits.max_table_elements);
                let items = self.table_mut(table)?;
                let old = items.len() as u64;
                let new = old + u64::from(delta);
                let result = if !within || new > u64::from(declared) {
                    u32::MAX
                } else {
                    items.resize(new as usize, value);
                    self.table_elements = total;
                    old as u32
                };
                self.push(u64::from(result));
            }
            Op::TableSize(table) => {
                let size = self.table_mut(table)?.len() as u64;
                self.push(size);
            }
            Op::TableFill(table) => {
                let len = self.pop32();
                let value = self.pop();
                let dst = self.pop32();
                self.charge(u64::from(len) >> 4)?;
                let items = self.table_mut(table)?;
                match check_range(dst, len, items.len()) {
                    Some((d, de)) => {
                        if let Some(slots) = items.get_mut(d..de) {
                            slots.fill(value);
                        }
                    }
                    None => return Err(trap("out of bounds table access")),
                }
            }
            _ => return Err(trap("unknown operation")),
        }
        Ok(())
    }

    fn table_mut(&mut self, table: u32) -> Res<&mut Vec<u64>> {
        match self.tables.get_mut(table as usize) {
            Some(items) => Ok(items),
            None => Err(trap("unknown table")),
        }
    }

    /// Pops three `i32` operands and gives them in push order.
    fn pop3(&mut self) -> [u32; 3] {
        let c = self.pop32();
        let b = self.pop32();
        let a = self.pop32();
        [a, b, c]
    }

    fn numeric(&mut self, op: u8) -> Res<()> {
        match op {
            0x45 => {
                let a = self.pop32();
                self.push_bool(a == 0);
            }
            0x46..=0x4F => {
                let b = self.pop32();
                let a = self.pop32();
                self.push_bool(compare_int(op - 0x46, u64::from(a), u64::from(b), 32));
            }
            0x50 => {
                let a = self.pop();
                self.push_bool(a == 0);
            }
            0x51..=0x5A => {
                let b = self.pop();
                let a = self.pop();
                self.push_bool(compare_int(op - 0x51, a, b, 64));
            }
            0x5B..=0x66 => {
                let b = self.pop();
                let a = self.pop();
                let (a, b) = if op <= 0x60 {
                    (f64::from(f32_of(a)), f64::from(f32_of(b)))
                } else {
                    (f64::from_bits(a), f64::from_bits(b))
                };
                let kind = if op <= 0x60 { op - 0x5B } else { op - 0x61 };
                self.push_bool(match kind {
                    0 => a == b,
                    1 => a != b,
                    2 => a < b,
                    3 => a > b,
                    4 => a <= b,
                    _ => a >= b,
                });
            }
            0x67..=0x69 => {
                let a = self.pop32();
                self.push(u64::from(match op {
                    0x67 => a.leading_zeros(),
                    0x68 => a.trailing_zeros(),
                    _ => a.count_ones(),
                }));
            }
            0x6A..=0x78 => {
                let b = self.pop32();
                let a = self.pop32();
                let value = int_binary(op - 0x6A, u64::from(a), u64::from(b), 32)?;
                self.push(value);
            }
            0x79..=0x7B => {
                let a = self.pop();
                self.push(u64::from(match op {
                    0x79 => a.leading_zeros(),
                    0x7A => a.trailing_zeros(),
                    _ => a.count_ones(),
                }));
            }
            0x7C..=0x8A => {
                let b = self.pop();
                let a = self.pop();
                let value = int_binary(op - 0x7C, a, b, 64)?;
                self.push(value);
            }
            0x8B..=0xA6 => {
                let single = op <= 0x98;
                let kind = if single { op - 0x8B } else { op - 0x99 };
                let sign = if single { 1u64 << 31 } else { 1u64 << 63 };
                let as_f64 = |bits: u64| {
                    if single {
                        f64::from(f32_of(bits))
                    } else {
                        f64::from_bits(bits)
                    }
                };
                let value = if kind < 7 {
                    let a = self.pop();
                    match kind {
                        0 => a & !sign,
                        1 => a ^ sign,
                        _ => float_unary(kind, as_f64(a)),
                    }
                } else {
                    let b = self.pop();
                    let a = self.pop();
                    match kind {
                        13 => (a & !sign) | (b & sign),
                        _ => float_binary(kind, as_f64(a), as_f64(b)),
                    }
                };
                // An `f64` result of an `f32` operation rounds back to `f32`.
                let value = if single && !matches!(kind, 0 | 1 | 13) {
                    u64::from((f64::from_bits(value) as f32).to_bits())
                } else {
                    value
                };
                self.push(value);
            }
            0xA7 => {
                let a = self.pop();
                self.push(a & 0xFFFF_FFFF);
            }
            0xA8..=0xB1 => {
                let a = self.pop();
                let index = op - 0xA8;
                // The order: i32 from f32 (s, u), i32 from f64, i64 from i32
                // (extend s, u), i64 from f32, i64 from f64.
                let value = match index {
                    4 => a as u32 as i32 as i64 as u64,
                    5 => a & 0xFFFF_FFFF,
                    _ => {
                        let from_f32 = matches!(index, 0 | 1 | 6 | 7);
                        let x = if from_f32 {
                            f64::from(f32_of(a))
                        } else {
                            f64::from_bits(a)
                        };
                        trunc(x, index.is_multiple_of(2), index >= 6)?
                    }
                };
                self.push(value);
            }
            0xB2..=0xBB => {
                let a = self.pop();
                let value = match op {
                    0xB2 => u64::from((a as u32 as i32 as f32).to_bits()),
                    0xB3 => u64::from((a as u32 as f32).to_bits()),
                    0xB4 => u64::from((a as i64 as f32).to_bits()),
                    0xB5 => u64::from((a as f32).to_bits()),
                    0xB6 => u64::from((f64::from_bits(a) as f32).to_bits()),
                    0xB7 => f64::from(a as u32 as i32).to_bits(),
                    0xB8 => f64::from(a as u32).to_bits(),
                    0xB9 => (a as i64 as f64).to_bits(),
                    0xBA => (a as f64).to_bits(),
                    _ => f64::from(f32_of(a)).to_bits(),
                };
                self.push(value);
            }
            // The reinterpret operations keep the bits.
            0xBC..=0xBF => {}
            0xC0 => {
                let a = self.pop();
                self.push(u64::from(a as i8 as i32 as u32));
            }
            0xC1 => {
                let a = self.pop();
                self.push(u64::from(a as i16 as i32 as u32));
            }
            0xC2 => {
                let a = self.pop();
                self.push(a as i8 as i64 as u64);
            }
            0xC3 => {
                let a = self.pop();
                self.push(a as i16 as i64 as u64);
            }
            0xC4 => {
                let a = self.pop();
                self.push(a as i32 as i64 as u64);
            }
            0xD1 => {
                let a = self.pop();
                self.push_bool(a == 0);
            }
            _ => return Err(trap("unknown operation")),
        }
        Ok(())
    }

    fn trunc_sat(&mut self, sub: u8) {
        let a = self.pop();
        let x = if matches!(sub, 0 | 1 | 4 | 5) {
            f64::from(f32_of(a))
        } else {
            f64::from_bits(a)
        };
        // `as` saturates and gives 0 for NaN.
        self.push(match sub {
            0 | 2 => u64::from(x as i32 as u32),
            1 | 3 => u64::from(x as u32),
            4 | 6 => x as i64 as u64,
            _ => x as u64,
        });
    }
}

fn f32_of(bits: u64) -> f32 {
    f32::from_bits(bits as u32)
}

/// The integer comparisons in opcode order: eq, ne, lt_s, lt_u, gt_s, gt_u,
/// le_s, le_u, ge_s, ge_u.
fn compare_int(kind: u8, a: u64, b: u64, bits: u32) -> bool {
    let shift = 64 - bits;
    let (sa, sb) = (
        ((a << shift) as i64) >> shift,
        ((b << shift) as i64) >> shift,
    );
    match kind {
        0 => a == b,
        1 => a != b,
        2 => sa < sb,
        3 => a < b,
        4 => sa > sb,
        5 => a > b,
        6 => sa <= sb,
        7 => a <= b,
        8 => sa >= sb,
        _ => a >= b,
    }
}

/// The integer binary operations in opcode order: add, sub, mul, div_s,
/// div_u, rem_s, rem_u, and, or, xor, shl, shr_s, shr_u, rotl, rotr. The
/// operands of a 32-bit operation have zero upper bits.
fn int_binary(kind: u8, a: u64, b: u64, bits: u32) -> Res<u64> {
    let mask = if bits == 32 { 0xFFFF_FFFF } else { u64::MAX };
    let shift = 64 - bits;
    let sa = ((a << shift) as i64) >> shift;
    let sb = ((b << shift) as i64) >> shift;
    let amount = (b as u32) & (bits - 1);
    if matches!(kind, 3..=6) && b == 0 {
        return Err(trap("integer divide by zero"));
    }
    let value = match kind {
        0 => a.wrapping_add(b),
        1 => a.wrapping_sub(b),
        2 => a.wrapping_mul(b),
        3 => {
            if sb == -1 && sa == i64::MIN >> shift {
                return Err(trap("integer overflow"));
            }
            (sa / sb) as u64
        }
        4 => a / b,
        5 => sa.wrapping_rem(sb) as u64,
        6 => a % b,
        7 => a & b,
        8 => a | b,
        9 => a ^ b,
        10 => a << amount,
        11 => (sa >> amount) as u64,
        12 => a >> amount,
        13 | 14 => {
            let amount = if kind == 13 {
                amount
            } else {
                (bits - amount) % bits
            };
            if bits == 32 {
                u64::from((a as u32).rotate_left(amount))
            } else {
                a.rotate_left(amount)
            }
        }
        _ => return Err(trap("unknown operation")),
    };
    Ok(value & mask)
}

/// The float unary operations after abs and neg: ceil, floor, trunc,
/// nearest, sqrt. The result is `f64` bits.
fn float_unary(kind: u8, x: f64) -> u64 {
    match kind {
        2 => x.ceil(),
        3 => x.floor(),
        4 => x.trunc(),
        5 => x.round_ties_even(),
        _ => x.sqrt(),
    }
    .to_bits()
}

/// The float binary operations: add, sub, mul, div, min, max. The result is
/// `f64` bits. Both operations are exact for `f32` operands rounded back.
fn float_binary(kind: u8, a: f64, b: f64) -> u64 {
    match kind {
        7 => a + b,
        8 => a - b,
        9 => a * b,
        10 => a / b,
        _ if a.is_nan() || b.is_nan() => f64::NAN,
        11 if a == b => {
            if a.is_sign_negative() {
                a
            } else {
                b
            }
        }
        11 => a.min(b),
        _ if a == b => {
            if a.is_sign_positive() {
                a
            } else {
                b
            }
        }
        _ => a.max(b),
    }
    .to_bits()
}

/// The trapping float-to-integer conversion.
fn trunc(x: f64, signed: bool, wide: bool) -> Res<u64> {
    if x.is_nan() {
        return Err(trap("invalid conversion to integer"));
    }
    let t = x.trunc();
    let in_range = match (signed, wide) {
        (true, false) => (-2_147_483_648.0..=2_147_483_647.0).contains(&t),
        (false, false) => (0.0..=4_294_967_295.0).contains(&t),
        (true, true) => (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&t),
        (false, true) => (0.0..18_446_744_073_709_551_616.0).contains(&t),
    };
    if !in_range {
        return Err(trap("integer overflow"));
    }
    Ok(match (signed, wide) {
        (true, false) => u64::from(t as i32 as u32),
        (false, false) => u64::from(t as u32),
        (true, true) => t as i64 as u64,
        (false, true) => t as u64,
    })
}
