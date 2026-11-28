use super::*;
use crate::{
    ir::{Location, Op},
    ssa::{Analysis, Def, Disabled, Exit, Fact, OpaqueKind, Pools, Ssa},
};

// SSA values live in i64 locals; the linear-scan allocation reuses them.
struct Locals<'a> {
    analysis: &'a Analysis,
    slots: Vec<Option<usize>>,
}
impl Locals<'_> {
    fn get(&self, body: &mut Body<'_>, v: usize) {
        let v = self.analysis.alias[v];
        if let Fact::Constant(n) = self.analysis.facts[v] {
            body.i64(n)
        } else {
            body.get(self.slots[v].expect("allocated value"))
        }
    }
    fn jump(&self, body: &mut Body<'_>, ir: &Ssa<'_>, from: usize, to: usize) {
        let mut copies = vec![];
        for &v in &ir.blocks[to].phis {
            if self.analysis.alias[v] != v || !self.analysis.live.contains(&v) {
                continue;
            }
            if let Some(dst) = self.slots[v] {
                let Def::Phi(xs) = &ir.defs[v] else {
                    unreachable!()
                };
                let x = xs.iter().find(|(p, _)| *p == from).unwrap().1;
                if self.slots[self.analysis.alias[x]] != Some(dst)
                    || matches!(self.analysis.facts[self.analysis.alias[x]], Fact::Constant(_))
                {
                    self.get(body, x);
                    copies.push(dst);
                }
            }
        }
        // All inputs are on the operand stack before any phi local changes.
        for dst in copies.into_iter().rev() {
            body.set(dst);
        }
        body.i32(to);
        body.set(body.pc);
    }
}

impl Body<'_> {
    pub(super) fn ssa_body(&mut self, ir: &Ssa<'_>, disabled: Disabled) -> Result<(), String> {
        let analysis = ir.analyze(disabled);
        let plan = analysis.allocate(ir, Pools::unbounded());
        let first = self.params + self.locals.len();
        let slots: Vec<_> = plan
            .slots
            .into_iter()
            .map(|v| {
                v.map(|loc| {
                    let Location::Register(i) = loc else {
                        unreachable!()
                    };
                    first + i
                })
            })
            .collect();
        if let Some(last) = slots.iter().flatten().max() {
            self.locals.resize(*last - self.params + 1, I64);
        }
        let a = Locals {
            analysis: &analysis,
            slots,
        };
        self.i32(ir.entry);
        self.set(self.pc);
        self.code.extend([0x03, 0x40]);
        self.ssa_dispatch(ir, &a, &plan.order)?;
        self.code.extend([0x0c, 0, 0x0b, 0x00, 0x0b]);
        Ok(())
    }
    fn ssa_dispatch(
        &mut self,
        ir: &Ssa<'_>,
        a: &Locals<'_>,
        order: &[usize],
    ) -> Result<(), String> {
        if order.len() > 1 {
            let mut sorted = order.to_vec();
            sorted.sort();
            let mid = sorted.len() / 2;
            self.get(self.pc);
            self.i32(sorted[mid]);
            self.code.extend([0x49, 0x04, 0x40]);
            self.ssa_dispatch(ir, a, &sorted[..mid])?;
            self.code.push(0x05);
            self.ssa_dispatch(ir, a, &sorted[mid..])?;
            self.code.push(0x0b);
            return Ok(());
        }
        let b = order[0];
        let block = &ir.blocks[b];
        for &v in &block.code {
            let Def::Inst(i) = &ir.defs[v] else {
                unreachable!()
            };
            let dst = a.slots[v].filter(|_| a.analysis.alias[v] == v);
            if dst.is_none() && !ir.effect_of(v) {
                continue;
            }
            if !a.analysis.live.contains(&v) {
                continue;
            }
            let ty = Type::Integer(i.ty);
            match i.op {
                Op::Constant(n) => self.i64(n),
                Op::Local(off) => {
                    // Long double parameters arrive as two i64 values.
                    let p = usize::from(indirect_result(&self.func.result))
                        + self
                            .func
                            .params
                            .iter()
                            .take_while(|p| p.offset != off)
                            .map(|p| if extended(&p.ty) { 2 } else { 1 })
                            .sum::<usize>();
                    self.get(p);
                    let declared = self.func.params.iter().find(|p| p.offset == off).unwrap().ty.clone();
                    self.from_abi(&declared)?;
                }
                Op::Reload(off) => {
                    self.local_addr(off);
                    self.load(&ty)?;
                }
                Op::Frame(off) => {
                    self.local_addr(off);
                    self.code.push(0xad);
                }
                Op::Symbol(s) => {
                    self.address(ir.symbols[s])?;
                    self.code.push(0xad);
                }
                Op::Load(p) | Op::Volatile(p) => {
                    a.get(self, p);
                    self.code.push(0xa7);
                    self.load(&ty)?;
                }
                Op::Store(p, x) => {
                    a.get(self, p);
                    self.code.push(0xa7);
                    a.get(self, x);
                    self.store_scalar(&ty)?;
                    continue;
                }
                Op::Opaque(index) => {
                    let opaque = &ir.opaques[index];
                    for &(off, x, t) in &opaque.spills {
                        self.local_addr(off);
                        a.get(self, x);
                        self.store_scalar(&Type::Integer(t))?;
                    }
                    match opaque.kind {
                        OpaqueKind::Value(e) => {
                            // Floating expressions leave their bits as i64, like integers.
                            self.expr(e)?;
                            if crate::ssa::scalar(&e.ty().decay()).is_some() {
                                self.normalize(i.ty);
                            } else {
                                // Floating and record values are not SSA values.
                                self.code.push(0x1a);
                                self.i64(0);
                            }
                        }
                        OpaqueKind::Address(e) => {
                            self.address(e)?;
                            self.code.push(0xad);
                        }
                        OpaqueKind::Truth(e) => {
                            self.truth(e)?;
                            self.code.push(0xad);
                        }
                        OpaqueKind::Init(var, entries) => {
                            self.initialize(var, entries)?;
                            self.i64(0);
                        }
                    }
                }
                Op::Convert(x) => {
                    a.get(self, x);
                    self.normalize(i.ty);
                }
                Op::Unary(op, x) => {
                    a.get(self, x);
                    match op {
                        "-" => {
                            self.i64(u64::MAX);
                            self.code.push(0x7e)
                        }
                        "~" => {
                            self.i64(u64::MAX);
                            self.code.push(0x85)
                        }
                        "!" => self.code.extend([0x50, 0xad]),
                        _ => (),
                    }
                    self.normalize(i.ty);
                }
                Op::Binary(op, t, x, y) => {
                    a.get(self, x);
                    a.get(self, y);
                    self.integer_op(op, t.unsigned, &ty)?;
                }
                Op::Global(_) => unreachable!("only expression regions read globals by name"),
                Op::Call(_) => unreachable!("wasm32 calls stay opaque"),
                Op::FloatBinary(op, f, x, y) => {
                    let fty = Type::Float(f);
                    a.get(self, x);
                    self.to_abi(&fty)?;
                    a.get(self, y);
                    self.to_abi(&fty)?;
                    let (code, cmp) = match op {
                        "+" => (0x92, false),
                        "-" => (0x93, false),
                        "*" => (0x94, false),
                        "/" => (0x95, false),
                        "==" => (0x5b, true),
                        "!=" => (0x5c, true),
                        "<" => (0x5d, true),
                        ">" => (0x5e, true),
                        "<=" => (0x5f, true),
                        ">=" => (0x60, true),
                        _ => return Err("invalid float operator".into()),
                    };
                    let double = if cmp { 6 } else { 14 };
                    self.code.push(code + if f == crate::float::Float::Double { double } else { 0 });
                    if cmp {
                        self.code.push(0xad);
                    } else {
                        self.from_abi(&fty)?;
                    }
                }
                Op::FloatCast(from, to, x) => {
                    a.get(self, x);
                    self.cast(&from.ty(), &to.ty())?;
                }
                Op::String(s) => {
                    self.address(ir.strings[s])?;
                    self.code.push(0xad);
                }
                Op::Copy(index) => {
                    let (d, s, size) = ir.copies[index];
                    a.get(self, d);
                    self.code.push(0xa7);
                    a.get(self, s);
                    self.code.push(0xa7);
                    self.i32(size);
                    self.copy();
                    continue;
                }
            }
            match dst {
                Some(dst) => self.set(dst),
                None => self.code.push(0x1a),
            }
        }
        let exit = block.exit.as_ref().unwrap();
        let edges = &a.analysis.edges[b];
        if let Exit::Return(v) = exit {
            if self.func.result != Type::Void {
                if let Some(x) = v {
                    a.get(self, *x)
                } else {
                    self.i64(0)
                }
                self.to_abi(&self.func.result)?;
            }
            self.get(self.bp);
            self.index(0x24, 0);
            self.code.push(0x0f);
        } else if edges.len() == 1 {
            a.jump(self, ir, b, *edges.first().unwrap());
        } else {
            match exit {
                Exit::If(v, yes, no) => {
                    a.get(self, *v);
                    self.code.extend([0x50, 0x04, 0x40]);
                    a.jump(self, ir, b, *no);
                    self.code.push(0x05);
                    a.jump(self, ir, b, *yes);
                    self.code.push(0x0b);
                }
                Exit::Switch(v, cases, d) => {
                    self.code.extend([0x02, 0x40]);
                    for &(value, target) in cases {
                        a.get(self, *v);
                        self.i64(value);
                        self.code.extend([0x51, 0x04, 0x40]);
                        a.jump(self, ir, b, target);
                        self.code.extend([0x0c, 1, 0x0b]);
                    }
                    a.jump(self, ir, b, *d);
                    self.code.push(0x0b);
                }
                _ => unreachable!(),
            }
        }
        Ok(())
    }
}
