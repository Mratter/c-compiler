use super::*;
use std::collections::BTreeSet;
use crate::{
    ir::{Location, Op},
    ssa::{Analysis, Def, Exit, Fact, OpaqueKind, Pools, Ssa},
};

// Registers 0..5 are caller-saved, 5..10 callee-saved. rax, rcx, rdx and r11
// stay free for instruction sequences and edge copies.
const REGISTERS: [&str; 10] = ["r8", "r9", "r10", "rsi", "rdi", "rbx", "r12", "r13", "r14", "r15"];

struct Assignment<'a> {
    analysis: &'a Analysis,
    slots: Vec<Option<Location>>,
}
impl Assignment<'_> {
    fn operand(&self, out: &mut Emitter, v: usize) -> String {
        let v = self.analysis.alias[v];
        match self.analysis.facts[v] {
            Fact::Constant(n) => format!("0x{n:x}"),
            _ => out.ssa_operand(self.slots[v].expect("allocated value")),
        }
    }
    fn edge(&self, out: &mut Emitter, ir: &Ssa<'_>, from: usize, to: usize) {
        let mut moves = Vec::new();
        for &id in &ir.blocks[to].phis {
            let Some(loc) = self.slots[id] else { continue };
            if self.analysis.alias[id] != id || !self.analysis.live.contains(&id) {
                continue;
            }
            let Def::Phi(args) = &ir.defs[id] else {
                unreachable!()
            };
            let src = args.iter().find(|(p, _)| *p == from).unwrap().1;
            let a = self.operand(out, src);
            let b = out.ssa_operand(loc);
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
            writeln!(out.asm, "  pop rax\n  mov {b}, rax").unwrap();
        }
    }
}
impl Emitter {
    fn ssa_operand(&mut self, location: Location) -> String {
        match location {
            Location::Register(i) => REGISTERS[i].into(),
            Location::Spill(i) => {
                while self.ssa_slots.len() <= i {
                    self.frame = self.frame.next_multiple_of(8) + 8;
                    self.ssa_slots.push(self.frame);
                }
                format!("QWORD PTR [rbp-{}]", self.ssa_slots[i])
            }
        }
    }
    fn restore_saved(&mut self, saved: &[(usize, usize)]) {
        for &(r, slot) in saved {
            writeln!(self.asm, "  mov {}, QWORD PTR [rbp-{slot}]", REGISTERS[r]).unwrap();
        }
    }

    pub(super) fn ssa(&mut self, ir: &Ssa<'_>) {
        let analysis = ir.analyze(self.disabled);
        let plan = analysis.allocate(ir, Pools::native(self.disabled));
        let a = Assignment {
            slots: plan.slots,
            analysis: &analysis,
        };
        // Callee-saved registers the allocation uses are kept in frame slots.
        let used: BTreeSet<usize> = a
            .slots
            .iter()
            .flatten()
            .filter_map(|l| match l {
                Location::Register(r) if *r >= 5 => Some(*r),
                _ => None,
            })
            .collect();
        let saved: Vec<(usize, usize)> = used
            .into_iter()
            .map(|r| {
                self.frame = self.frame.next_multiple_of(8) + 8;
                (r, self.frame)
            })
            .collect();
        for &(r, slot) in &saved {
            writeln!(self.asm, "  mov QWORD PTR [rbp-{slot}], {}", REGISTERS[r]).unwrap();
        }
        let labels: Vec<_> = ir.blocks.iter().map(|_| self.label()).collect();
        let order = plan.order;
        for (pos, &b) in order.iter().enumerate() {
            self.mark(labels[b]);
            let block = &ir.blocks[b];
            for &v in &block.code {
                let Def::Inst(i) = &ir.defs[v] else {
                    unreachable!()
                };
                let slot = a.slots[v].filter(|_| analysis.alias[v] == v);
                if slot.is_none() && !ir.effect_of(v) {
                    continue;
                }
                if !analysis.live.contains(&v) || matches!(analysis.facts[v], Fact::Constant(_)) && !ir.effect_of(v) {
                    continue;
                }
                let ty = Type::Integer(i.ty);
                match i.op {
                    Op::Constant(n) => writeln!(self.asm, "  mov rax, 0x{n:x}").unwrap(),
                    Op::Local(off) | Op::Reload(off) => {
                        writeln!(self.asm, "  lea rax, [rbp-{off}]").unwrap();
                        self.load(&ty);
                    }
                    Op::Frame(off) => writeln!(self.asm, "  lea rax, [rbp-{off}]").unwrap(),
                    Op::Symbol(s) => self.address(ir.symbols[s]),
                    Op::Load(p) => {
                        let p = a.operand(self, p);
                        writeln!(self.asm, "  mov rax, {p}").unwrap();
                        self.load(&ty);
                    }
                    Op::Store(p, x) => {
                        let p = a.operand(self, p);
                        let x = a.operand(self, x);
                        writeln!(self.asm, "  mov r11, {p}\n  mov rax, {x}").unwrap();
                        self.store_raw(&ty);
                        continue;
                    }
                    Op::Opaque(index) => {
                        let opaque = &ir.opaques[index];
                        for &(off, x, t) in &opaque.spills {
                            let x = a.operand(self, x);
                            writeln!(self.asm, "  mov rax, {x}\n  lea r11, [rbp-{off}]").unwrap();
                            self.store_raw(&Type::Integer(t));
                        }
                        match opaque.kind {
                            OpaqueKind::Value(e) => {
                                self.expr(e);
                                if crate::ssa::scalar(&e.ty().decay()).is_some() {
                                    self.convert(&ty);
                                }
                            }
                            OpaqueKind::Address(e) => self.address(e),
                            OpaqueKind::Truth(e) => {
                                self.test(e);
                                self.line("setne al\n  movzx eax, al");
                            }
                            OpaqueKind::Init(var, entries) => self.initialize(var, entries),
                        }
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
                        self.convert(&ty);
                    }
                    Op::Binary(op, t, x, y) => {
                        let x = a.operand(self, x);
                        let y = a.operand(self, y);
                        writeln!(self.asm, "  mov rax, {x}\n  mov rcx, {y}").unwrap();
                        self.integer_binary(op, t.unsigned);
                        self.convert(&ty);
                    }
                    Op::Global(_) => unreachable!("only expression regions read globals by name"),
                }
                if let Some(slot) = slot {
                    let dst = self.ssa_operand(slot);
                    writeln!(self.asm, "  mov {dst}, rax").unwrap();
                }
            }
            let exit = block.exit.as_ref().unwrap();
            if let Exit::Return(v) = exit {
                if let Some(v) = v {
                    let value = a.operand(self, *v);
                    writeln!(self.asm, "  mov rax, {value}").unwrap();
                } else {
                    self.line("xor eax, eax");
                }
                self.restore_saved(&saved);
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
                        // Edge copies use rax, so the selector waits in r11.
                        self.line("mov r11, rax");
                        for (value, t) in cases {
                            let skip = self.label();
                            writeln!(self.asm, "  mov rcx, 0x{value:x}\n  cmp r11, rcx").unwrap();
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
