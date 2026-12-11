//! The validation of each instruction of a function body.

use super::{Ctrl, Kind, MAX_BR_TABLE_TARGETS, Op, Validator};
use crate::decode::ValType::{F32, F64, FuncRef, I32, I64};
use crate::decode::{
    Module, Reader, Res, ValType, invalid, le_u32, le_u64, malformed, memory_op, unsupported,
};
use crate::limit_error;

impl<'m, 'a> Validator<'m, 'a, '_> {
    #[inline]
    pub(super) fn instruction(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let op = r.byte()?;
        match op {
            0x00 => self.unreachable(),
            0x01 => {}
            0x02 | 0x03 => self.block(r, op)?,
            0x04 => self.if_block(r)?,
            0x05 => self.else_block()?,
            0x0B => self.end()?,
            0x0C => self.br(r)?,
            0x0D => self.br_if(r)?,
            0x0E => self.br_table(r)?,
            0x0F => self.return_()?,
            0x10 => self.call(r)?,
            0x11 => self.call_indirect(r)?,
            0x1A => self.drop_operand()?,
            0x1B | 0x1C => self.select(r, op)?,
            0x20..=0x22 => self.local_access(r, op)?,
            0x23 => self.global_get(r)?,
            0x24 => self.global_set(r)?,
            0x25 | 0x26 => self.table_access(r, op)?,
            0x28..=0x3E => self.memory_access(r, op)?,
            0x3F | 0x40 => self.memory_size_grow(r, op)?,
            0x41 => self.i32_const(r)?,
            0x42 => self.i64_const(r)?,
            0x43 => self.f32_const(r)?,
            0x44 => self.f64_const(r)?,
            0x45..=0xC4 => self.numeric_op(op)?,
            0xD0 => self.ref_null(r)?,
            0xD1 => self.ref_is_null(op)?,
            0xD2 => self.ref_func(r)?,
            0xFC => self.misc(r)?,
            0xFD => return Err(unsupported("SIMD (0xFD instructions)")),
            0xFE => return Err(unsupported("threads (atomic instructions)")),
            0xFB => return Err(unsupported("garbage collection instructions")),
            0x06..=0x0A | 0x18 | 0x19 | 0x1F => return Err(unsupported("exception handling")),
            0x12..=0x15 | 0xD3..=0xD6 => {
                return Err(unsupported("tail calls or typed function references"));
            }
            _ => return Err(malformed("illegal opcode")),
        }
        Ok(())
    }

    fn unreachable(&mut self) {
        self.emit(Op::Unreachable);
        self.set_unreachable();
    }

    fn block(&mut self, r: &mut Reader<'_>, op: u8) -> Res<()> {
        let (params, results) = self.block_type(r)?;
        self.pop_all(params)?;
        let kind = if op == 0x02 { Kind::Block } else { Kind::Loop };
        self.push_ctrl(kind, params, results)?;
        Ok(())
    }

    fn if_block(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let (params, results) = self.block_type(r)?;
        self.pop_expect(I32)?;
        self.pop_all(params)?;
        self.push_ctrl(Kind::If, params, results)?;
        self.emit(Op::JumpIfZero(0));
        Ok(())
    }

    fn else_block(&mut self) -> Res<()> {
        let ctrl = self.pop_ctrl()?;
        if ctrl.kind != Kind::If {
            return Err(malformed("else without if"));
        }
        let jump = self.ops.len();
        self.emit(Op::Jump(0));
        let pc = self.pc();
        self.patch(ctrl.jump, pc);
        let params = ctrl.params;
        self.ctrls.push(Ctrl {
            kind: Kind::Else,
            unreachable: false,
            jump,
            ..ctrl
        });
        self.push_all(params);
        Ok(())
    }

    fn end(&mut self) -> Res<()> {
        let ctrl = self.pop_ctrl()?;
        if ctrl.kind == Kind::If && ctrl.params != ctrl.results {
            return Err(invalid("type mismatch: if without else"));
        }
        let pc = self.pc();
        if matches!(ctrl.kind, Kind::If | Kind::Else) {
            self.patch(ctrl.jump, pc);
        }
        for &index in &ctrl.fixups {
            if let Some(branch) = self.branches.get_mut(index as usize) {
                branch.pc = pc;
            }
        }
        if self.ctrls.is_empty() {
            self.emit(Op::Return);
        } else {
            self.push_all(ctrl.results);
        }
        Ok(())
    }

    fn br(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let depth = r.u32()?;
        let labels = self.label_types(depth)?;
        self.pop_all(labels)?;
        let index = self.branch(depth)?;
        self.emit(Op::Br(index));
        self.set_unreachable();
        Ok(())
    }

    fn br_if(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let depth = r.u32()?;
        self.pop_expect(I32)?;
        let labels = self.label_types(depth)?;
        self.pop_all(labels)?;
        self.push_all(labels);
        let index = self.branch(depth)?;
        self.emit(Op::BrIf(index));
        Ok(())
    }

    fn return_(&mut self) -> Res<()> {
        let results = self.ctrls.first().map_or(&[][..], |c| c.results);
        self.pop_all(results)?;
        self.emit(Op::Return);
        self.set_unreachable();
        Ok(())
    }

    fn call(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let func = r.u32()?;
        if func as usize >= self.module.funcs.len() {
            return Err(invalid("unknown function"));
        }
        let module: &'m Module<'a> = self.module;
        let ty = module.func_type(func);
        self.pop_all(&ty.params)?;
        self.push_all(&ty.results);
        self.emit(Op::Call(func));
        Ok(())
    }

    fn call_indirect(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let ty_index = r.u32()?;
        let table = r.u32()?;
        if self.table(table)? != FuncRef {
            return Err(invalid("type mismatch: call_indirect table"));
        }
        let module: &'m Module<'a> = self.module;
        let Some(ty) = module.types.get(ty_index as usize) else {
            return Err(invalid("unknown type"));
        };
        self.pop_expect(I32)?;
        self.pop_all(&ty.params)?;
        self.push_all(&ty.results);
        self.emit(Op::CallIndirect(ty_index, table));
        Ok(())
    }

    fn drop_operand(&mut self) -> Res<()> {
        self.pop()?;
        self.emit(Op::Drop);
        Ok(())
    }

    fn select(&mut self, r: &mut Reader<'_>, op: u8) -> Res<()> {
        let typed = if op == 0x1C {
            if r.u32()? != 1 {
                return Err(invalid("invalid result arity"));
            }
            Some(ValType::from_byte(r.byte()?)?)
        } else {
            None
        };
        self.pop_expect(I32)?;
        let b = self.pop()?;
        let a = self.pop()?;
        let ty = match (typed, a, b) {
            (Some(t), _, _) if a.is_some_and(|a| a != t) || b.is_some_and(|b| b != t) => {
                return Err(invalid("type mismatch"));
            }
            (Some(t), _, _) => Some(t),
            (None, Some(a), Some(b)) if a != b => return Err(invalid("type mismatch")),
            (None, a, b) => a.or(b),
        };
        if typed.is_none() && ty.is_some_and(ValType::is_ref) {
            return Err(invalid("type mismatch"));
        }
        self.push(ty);
        self.emit(Op::Select);
        Ok(())
    }

    fn local_access(&mut self, r: &mut Reader<'_>, op: u8) -> Res<()> {
        let index = r.u32()?;
        let ty = self.local(index)?;
        if op != 0x20 {
            self.pop_expect(ty)?;
        }
        if op != 0x21 {
            self.push(Some(ty));
        }
        self.emit(match op {
            0x20 => Op::LocalGet(index),
            0x21 => Op::LocalSet(index),
            _ => Op::LocalTee(index),
        });
        Ok(())
    }

    fn global_get(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let index = r.u32()?;
        let (ty, _) = self.global(index)?;
        self.push(Some(ty));
        self.emit(Op::GlobalGet(index));
        Ok(())
    }

    fn global_set(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let index = r.u32()?;
        let (ty, mutable) = self.global(index)?;
        if !mutable {
            return Err(invalid("global is immutable"));
        }
        self.pop_expect(ty)?;
        self.emit(Op::GlobalSet(index));
        Ok(())
    }

    fn table_access(&mut self, r: &mut Reader<'_>, op: u8) -> Res<()> {
        let table = r.u32()?;
        let ty = self.table(table)?;
        if op == 0x25 {
            self.pop_expect(I32)?;
            self.push(Some(ty));
            self.emit(Op::TableGet(table));
        } else {
            self.pop_expect(ty)?;
            self.pop_expect(I32)?;
            self.emit(Op::TableSet(table));
        }
        Ok(())
    }

    fn memory_access(&mut self, r: &mut Reader<'_>, op: u8) -> Res<()> {
        self.memory()?;
        let align = r.u32()?;
        if align & 0x40 != 0 {
            return Err(unsupported("multiple memories"));
        }
        let offset = r.u32()?;
        let (ty, natural) = memory_op(op);
        if align > natural {
            return Err(invalid("alignment must not be larger than natural"));
        }
        if op <= 0x35 {
            self.pop_expect(I32)?;
            self.push(Some(ty));
            self.emit(Op::Load(op, offset));
        } else {
            self.pop_expect(ty)?;
            self.pop_expect(I32)?;
            self.emit(Op::Store(op, offset));
        }
        Ok(())
    }

    fn memory_size_grow(&mut self, r: &mut Reader<'_>, op: u8) -> Res<()> {
        self.memory()?;
        Self::zero_byte(r)?;
        if op == 0x40 {
            self.pop_expect(I32)?;
        }
        self.push(Some(I32));
        self.emit(if op == 0x3F {
            Op::MemorySize
        } else {
            Op::MemoryGrow
        });
        Ok(())
    }

    fn i32_const(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let value = r.sleb(32)? as u32;
        self.push(Some(I32));
        self.emit(Op::Const(u64::from(value)));
        Ok(())
    }

    fn i64_const(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let value = r.sleb(64)? as u64;
        self.push(Some(I64));
        self.emit(Op::Const(value));
        Ok(())
    }

    fn f32_const(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let bits = le_u32(r.bytes(4)?);
        self.push(Some(F32));
        self.emit(Op::Const(u64::from(bits)));
        Ok(())
    }

    fn f64_const(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let bits = le_u64(r.bytes(8)?);
        self.push(Some(F64));
        self.emit(Op::Const(bits));
        Ok(())
    }

    fn numeric_op(&mut self, op: u8) -> Res<()> {
        let Some((params, result)) = numeric(op) else {
            return Err(malformed("illegal opcode"));
        };
        self.pop_all(params)?;
        self.push(Some(result));
        self.emit(Op::Num(op));
        Ok(())
    }

    fn ref_null(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let ty = ValType::from_byte(r.byte()?)?;
        if !ty.is_ref() {
            return Err(malformed("malformed reference type"));
        }
        self.push(Some(ty));
        self.emit(Op::Const(0));
        Ok(())
    }

    fn ref_is_null(&mut self, op: u8) -> Res<()> {
        self.pop_ref()?;
        self.push(Some(I32));
        self.emit(Op::Num(op));
        Ok(())
    }

    fn ref_func(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let func = r.u32()?;
        if func as usize >= self.module.funcs.len() {
            return Err(invalid("unknown function"));
        }
        if !self.declared.get(func as usize).copied().unwrap_or(false) {
            return Err(invalid("undeclared function reference"));
        }
        self.push(Some(FuncRef));
        self.emit(Op::Const(u64::from(func) + 1));
        Ok(())
    }

    /// `br_table`. Each target pops its label types and pushes back the
    /// popped operands, so in unreachable code an unknown operand stays
    /// unknown for the next target. The default target is checked last.
    fn br_table(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let count = r.count()?;
        let targets = u64::from(count) + 1;
        if self.totals.br_targets + targets > MAX_BR_TABLE_TARGETS {
            return Err(limit_error(
                "the number of br_table targets",
                MAX_BR_TABLE_TARGETS,
            ));
        }
        self.totals.br_targets += targets;
        let start = self.branches.len() as u32;
        let mut depths = Vec::with_capacity(count as usize + 1);
        for _ in 0..=count {
            depths.push(r.u32()?);
        }
        self.pop_expect(ValType::I32)?;
        let arity = self.label_types(depths.last().copied().unwrap_or(0))?.len();
        let mut scratch = std::mem::take(&mut self.scratch);
        for &depth in &depths {
            let labels = self.label_types(depth)?;
            if labels.len() != arity {
                return Err(invalid("type mismatch: br_table arity"));
            }
            scratch.clear();
            for &ty in labels.iter().rev() {
                scratch.push(self.pop_expect(ty)?);
            }
            for &ty in scratch.iter().rev() {
                self.push(ty);
            }
            self.branch(depth)?;
            self.flush(1)?;
        }
        self.scratch = scratch;
        self.emit(Op::BrTable(start, count + 1));
        self.set_unreachable();
        Ok(())
    }

    fn misc(&mut self, r: &mut Reader<'_>) -> Res<()> {
        let sub = r.u32()?;
        match sub {
            0..=7 => {
                let param = [F32, F32, F64, F64, F32, F32, F64, F64][sub as usize];
                self.pop_expect(param)?;
                self.push(Some(if sub < 4 { I32 } else { I64 }));
                self.emit(Op::TruncSat(sub as u8));
            }
            8 => {
                let data = r.u32()?;
                Self::zero_byte(r)?;
                self.memory()?;
                self.data(data)?;
                self.pop_i32s(3)?;
                self.emit(Op::MemoryInit(data));
            }
            9 => {
                let data = r.u32()?;
                self.data(data)?;
                self.emit(Op::DataDrop(data));
            }
            10 | 11 => {
                Self::zero_byte(r)?;
                if sub == 10 {
                    Self::zero_byte(r)?;
                }
                self.memory()?;
                self.pop_i32s(3)?;
                self.emit(if sub == 10 {
                    Op::MemoryCopy
                } else {
                    Op::MemoryFill
                });
            }
            12 => {
                let elem = r.u32()?;
                let table = r.u32()?;
                if self.elem(elem)? != self.table(table)? {
                    return Err(invalid("type mismatch"));
                }
                self.pop_i32s(3)?;
                self.emit(Op::TableInit(elem, table));
            }
            13 => {
                let elem = r.u32()?;
                self.elem(elem)?;
                self.emit(Op::ElemDrop(elem));
            }
            14 => {
                let dst = r.u32()?;
                let src = r.u32()?;
                if self.table(dst)? != self.table(src)? {
                    return Err(invalid("type mismatch"));
                }
                self.pop_i32s(3)?;
                self.emit(Op::TableCopy(dst, src));
            }
            15..=17 => {
                let table = r.u32()?;
                let ty = self.table(table)?;
                match sub {
                    15 => {
                        self.pop_expect(I32)?;
                        self.pop_expect(ty)?;
                        self.push(Some(I32));
                        self.emit(Op::TableGrow(table));
                    }
                    16 => {
                        self.push(Some(I32));
                        self.emit(Op::TableSize(table));
                    }
                    _ => {
                        self.pop_expect(I32)?;
                        self.pop_expect(ty)?;
                        self.pop_expect(I32)?;
                        self.emit(Op::TableFill(table));
                    }
                }
            }
            _ => return Err(unsupported("an unknown 0xFC instruction")),
        }
        Ok(())
    }
}

/// The parameter and result types of a numeric opcode in `0x45..=0xC4`.
fn numeric(op: u8) -> Option<(&'static [ValType], ValType)> {
    Some(match op {
        0x45 | 0x67..=0x69 | 0xC0 | 0xC1 => (&[I32], I32),
        0x46..=0x4F | 0x6A..=0x78 => (&[I32, I32], I32),
        0x50 | 0xA7 => (&[I64], I32),
        0x51..=0x5A => (&[I64, I64], I32),
        0x5B..=0x60 => (&[F32, F32], I32),
        0x61..=0x66 => (&[F64, F64], I32),
        0x79..=0x7B | 0xC2..=0xC4 => (&[I64], I64),
        0x7C..=0x8A => (&[I64, I64], I64),
        0x8B..=0x91 => (&[F32], F32),
        0x92..=0x98 => (&[F32, F32], F32),
        0x99..=0x9F => (&[F64], F64),
        0xA0..=0xA6 => (&[F64, F64], F64),
        0xA8 | 0xA9 | 0xBC => (&[F32], I32),
        0xAA | 0xAB => (&[F64], I32),
        0xAC | 0xAD => (&[I32], I64),
        0xAE | 0xAF => (&[F32], I64),
        0xB0 | 0xB1 | 0xBD => (&[F64], I64),
        0xB2 | 0xB3 | 0xBE => (&[I32], F32),
        0xB4 | 0xB5 => (&[I64], F32),
        0xB6 => (&[F64], F32),
        0xB7 | 0xB8 => (&[I32], F64),
        0xB9 | 0xBA | 0xBF => (&[I64], F64),
        0xBB => (&[F32], F64),
        _ => return None,
    })
}
