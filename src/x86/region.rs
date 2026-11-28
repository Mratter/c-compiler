use super::*;
use crate::ir::{Location, Op, Region};

impl Emitter {
    pub(super) fn operand(&mut self, location: Location) -> String {
        match location {
            Location::Register(i) => ["r8", "r9", "r10", "r11", "rsi", "rdi"][i].into(),
            Location::Spill(i) => {
                while self.spill_slots.len() <= i {
                    self.frame = self.frame.next_multiple_of(8) + 8;
                    self.spill_slots.push(self.frame);
                }
                format!("QWORD PTR [rbp-{}]", self.spill_slots[i])
            }
        }
    }

    pub(super) fn region(&mut self, region: &Region<'_>) {
        let slots = region.allocation(6);
        for (id, inst) in region.code.iter().enumerate() {
            let Some(dst) = slots[id] else { continue };
            let ty = Type::Integer(inst.ty);
            match inst.op {
                Op::Constant(n) => writeln!(self.asm, "  mov rax, 0x{n:x}").unwrap(),
                Op::Local(offset) => {
                    writeln!(self.asm, "  lea rax, [rbp-{offset}]").unwrap();
                    self.load(&ty);
                }
                Op::Global(name) => {
                    writeln!(self.asm,".att_syntax prefix\n  movq {name}@GOTPCREL(%rip), %rax\n.intel_syntax noprefix").unwrap();
                    self.load(&ty);
                }
                Op::Unary(_, src) | Op::Convert(src) => {
                    let arg = self.operand(slots[src].unwrap());
                    writeln!(self.asm, "  mov rax, {arg}").unwrap();
                    match inst.op {
                        Op::Unary("-", _) => self.line("neg rax"),
                        Op::Unary("~", _) => self.line("not rax"),
                        Op::Unary("!", _) => self.line("test rax, rax\n  sete al\n  movzx eax, al"),
                        _ => (),
                    }
                    self.convert(&ty);
                }
                Op::Binary(op, i, a, b) => {
                    let lhs = self.operand(slots[a].unwrap());
                    let rhs = self.operand(slots[b].unwrap());
                    writeln!(self.asm, "  mov rax, {lhs}\n  mov rcx, {rhs}").unwrap();
                    self.integer_binary(op, i.unsigned);
                    self.convert(&ty);
                }
                _ => unreachable!("expression regions hold pure integer operations"),
            }
            if id != region.result {
                let dst = self.operand(dst);
                writeln!(self.asm, "  mov {dst}, rax").unwrap();
            }
        }
    }
}
