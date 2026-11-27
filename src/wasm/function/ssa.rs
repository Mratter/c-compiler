use super::*;
use crate::{
    ir::{Location, Op},
    ssa::{Analysis, Def, Disabled, Exit, Fact, Ssa},
};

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
            body.get(self.slots[v].unwrap())
        }
    }
    fn jump(&self, body: &mut Body<'_>, ir: &Ssa<'_>, from: usize, to: usize) {
        let mut copies = vec![];
        for &v in &ir.blocks[to].phis {
            if let Some(dst) = self.slots[v] {
                let Def::Phi(xs) = &ir.defs[v] else {
                    unreachable!()
                };
                let x = xs.iter().find(|(p, _)| *p == from).unwrap().1;
                if self.slots[self.analysis.alias[x]] != Some(dst) {
                    self.get(body, x);
                    copies.push(dst);
                }
            }
        }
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
        let slots = analysis.allocation(ir, usize::MAX);
        let first = self.params + self.locals.len();
        let slots: Vec<_> = slots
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
        let order: Vec<_> = (0..ir.blocks.len())
            .filter(|&b| analysis.reachable[b])
            .collect();
        self.i32(ir.entry);
        self.set(self.pc);
        self.code.extend([0x03, 0x40]);
        self.ssa_dispatch(ir, &a, &order)?;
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
            let mid = order.len() / 2;
            self.get(self.pc);
            self.i32(order[mid]);
            self.code.extend([0x49, 0x04, 0x40]);
            self.ssa_dispatch(ir, a, &order[..mid])?;
            self.code.push(0x05);
            self.ssa_dispatch(ir, a, &order[mid..])?;
            self.code.push(0x0b);
            return Ok(());
        }
        let b = order[0];
        let block = &ir.blocks[b];
        for &v in &block.code {
            let Some(dst) = a.slots[v] else { continue };
            let Def::Inst(i) = &ir.defs[v] else {
                unreachable!()
            };
            match i.op {
                Op::Local(off) => {
                    let p = self
                        .func
                        .params
                        .iter()
                        .position(|p| p.offset == off)
                        .unwrap();
                    self.get(p);
                    self.from_abi(&Type::Integer(i.ty))?;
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
                    self.integer_op(op, t.unsigned, &Type::Integer(i.ty))?;
                }
                _ => unreachable!(),
            }
            self.set(dst);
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
