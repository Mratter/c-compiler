use super::*;
use crate::{
    ir::{Location, Op},
    ssa::{Analysis, Def, Exit, Fact, Ssa},
};

struct Assignment<'a> {
    analysis: &'a Analysis,
    slots: Vec<Option<Location>>,
}
impl Assignment<'_> {
    fn operand(&self, out: &mut Emitter, v: usize) -> String {
        let v = self.analysis.alias[v];
        match self.analysis.facts[v] {
            Fact::Constant(n) => format!("0x{n:x}"),
            _ => out.operand(self.slots[v].unwrap()),
        }
    }
    fn edge(&self, out: &mut Emitter, ir: &Ssa<'_>, from: usize, to: usize) {
        let mut moves = Vec::new();
        for &id in &ir.blocks[to].phis {
            let Some(loc) = self.slots[id] else { continue };
            let Def::Phi(args) = &ir.defs[id] else {
                unreachable!()
            };
            let src = args.iter().find(|(p, _)| *p == from).unwrap().1;
            let a = self.operand(out, src);
            let b = out.operand(loc);
            if a != b {
                moves.push((a, b));
            }
        }
        // A backedge can swap two values. Capture the parallel inputs before
        // overwriting any destination that another copy still needs.
        while let Some(i) = moves
            .iter()
            .position(|(_, b)| moves.iter().all(|(a, _)| a != b))
        {
            let (a, b) = moves.remove(i);
            writeln!(out.asm, "  mov rax, {a}\n  mov {b}, rax").unwrap();
        }
        for (a, _) in &moves {
            writeln!(out.asm, "  mov rax, {a}\n  push rax").unwrap();
        }
        for (_, b) in moves.iter().rev() {
            writeln!(out.asm, "  pop {b}").unwrap();
        }
    }
}
impl Emitter {
    pub(super) fn ssa(&mut self, ir: &Ssa<'_>) {
        let analysis = ir.analyze(self.disabled);
        let a = Assignment {
            slots: analysis.allocation(
                ir,
                if matches!(self.disabled, crate::ssa::Disabled::Registers) {
                    0
                } else {
                    6
                },
            ),
            analysis: &analysis,
        };
        let labels: Vec<_> = ir.blocks.iter().map(|_| self.label()).collect();
        let order: Vec<_> = (0..ir.blocks.len())
            .rev()
            .filter(|&b| analysis.reachable[b])
            .collect();
        for (pos, &b) in order.iter().enumerate() {
            self.mark(labels[b]);
            let block = &ir.blocks[b];
            for &v in &block.code {
                let Some(slot) = a.slots[v] else { continue };
                let Def::Inst(i) = &ir.defs[v] else {
                    unreachable!()
                };
                let dst = self.operand(slot);
                match i.op {
                    Op::Local(off) => {
                        writeln!(self.asm, "  lea rax, [rbp-{off}]").unwrap();
                        self.load(&Type::Integer(i.ty));
                    }
                    Op::Convert(x) | Op::Unary(_, x) => {
                        let op = a.operand(self, x);
                        writeln!(self.asm, "  mov rax, {op}").unwrap();
                        match i.op {
                            Op::Unary("-", _) => self.line("neg rax"),
                            Op::Unary("~", _) => self.line("not rax"),
                            Op::Unary("!", _) => {
                                self.line("test rax, rax\n  sete al\n  movzx eax, al")
                            }
                            _ => (),
                        }
                        self.convert(&Type::Integer(i.ty));
                    }
                    Op::Binary(op, ty, x, y) => {
                        let x = a.operand(self, x);
                        let y = a.operand(self, y);
                        writeln!(self.asm, "  mov rax, {x}\n  mov rcx, {y}").unwrap();
                        self.integer_binary(op, ty.unsigned);
                        self.convert(&Type::Integer(i.ty));
                    }
                    _ => unreachable!(),
                }
                writeln!(self.asm, "  mov {dst}, rax").unwrap();
            }
            let exit = block.exit.as_ref().unwrap();
            if let Exit::Return(v) = exit {
                if let Some(v) = v {
                    let value = a.operand(self, *v);
                    writeln!(self.asm, "  mov rax, {value}").unwrap();
                } else {
                    self.line("xor eax, eax");
                }
                self.line("leave\n  ret");
                continue;
            }
            let successors = &analysis.edges[b];
            let last = if successors.len() == 1 {
                *successors.first().unwrap()
            } else {
                let selector = a.operand(self, exit.operand().unwrap());
                writeln!(self.asm, "  mov rax, {selector}").unwrap();
                match exit {
                    Exit::If(_, yes, no) => {
                        let skip = self.label();
                        self.line("test rax, rax");
                        self.jump("jz", skip);
                        a.edge(self, ir, b, *yes);
                        self.jump("jmp", labels[*yes]);
                        self.mark(skip);
                        *no
                    }
                    Exit::Switch(_, cases, d) => {
                        for (value, t) in cases {
                            let skip = self.label();
                            writeln!(self.asm, "  mov rcx, 0x{value:x}\n  cmp rax, rcx").unwrap();
                            self.jump("jne", skip);
                            a.edge(self, ir, b, *t);
                            self.jump("jmp", labels[*t]);
                            self.mark(skip);
                        }
                        *d
                    }
                    _ => unreachable!(),
                }
            };
            a.edge(self, ir, b, last);
            if order.get(pos + 1) != Some(&last) {
                self.jump("jmp", labels[last]);
            }
        }
    }
}
