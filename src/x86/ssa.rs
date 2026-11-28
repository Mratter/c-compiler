// x86-64 code for whole-function SSA.
//
// Values live in the registers of the linear-scan allocation or in frame
// slots. Instructions write their register directly where an x86 form
// allows it and fall back to rax otherwise; rax, rcx, rdx and r11 are never
// allocated, so they are free inside any instruction sequence.
use super::*;
use crate::{
    integer::{Integer, Rank},
    ir::{Location, Op},
    ssa::{Analysis, Def, Exit, Fact, OpaqueKind, Pools, Ssa},
};
use std::collections::BTreeSet;

// Registers 0..5 are caller-saved, 5..10 callee-saved.
const REG64: [&str; 10] = ["r8", "r9", "r10", "rsi", "rdi", "rbx", "r12", "r13", "r14", "r15"];
const REG32: [&str; 10] = ["r8d", "r9d", "r10d", "esi", "edi", "ebx", "r12d", "r13d", "r14d", "r15d"];
const REG16: [&str; 10] = ["r8w", "r9w", "r10w", "si", "di", "bx", "r12w", "r13w", "r14w", "r15w"];
const REG8: [&str; 10] = ["r8b", "r9b", "r10b", "sil", "dil", "bl", "r12b", "r13b", "r14b", "r15b"];

#[derive(Clone, PartialEq)]
enum Operand {
    Reg(usize),
    Mem(String),
    Imm(u64),
}
use Operand::*;

fn imm32(n: u64) -> bool {
    i32::try_from(n as i64).is_ok()
}
fn text(o: &Operand) -> String {
    match o {
        Reg(r) => REG64[*r].into(),
        Mem(m) => m.clone(),
        // Immediates that fit an instruction's sign-extended 32 bits are
        // written signed; only mov takes the full 64-bit form.
        Imm(n) if imm32(*n) => format!("{}", *n as i64),
        Imm(n) => format!("0x{n:x}"),
    }
}
fn sized(o: &Operand, size: usize) -> String {
    match o {
        Reg(r) => match size {
            1 => REG8[*r],
            2 => REG16[*r],
            4 => REG32[*r],
            _ => REG64[*r],
        }
        .into(),
        Mem(m) => {
            let word = match size {
                1 => "BYTE",
                2 => "WORD",
                4 => "DWORD",
                _ => "QWORD",
            };
            m.replacen("QWORD", word, 1)
        }
        Imm(n) => format!("0x{n:x}"),
    }
}
// The condition code that is true when `op` holds.
fn condition(op: &str, unsigned: bool) -> &'static str {
    match (op, unsigned) {
        ("==", _) => "e",
        ("!=", _) => "ne",
        ("<", true) => "b",
        ("<=", true) => "be",
        (">", true) => "a",
        (">=", true) => "ae",
        ("<", false) => "l",
        ("<=", false) => "le",
        (">", false) => "g",
        (">=", false) => "ge",
        _ => unreachable!(),
    }
}
fn inverse(cc: &str) -> &'static str {
    match cc {
        "e" => "ne",
        "ne" => "e",
        "b" => "ae",
        "be" => "a",
        "a" => "be",
        "ae" => "b",
        "l" => "ge",
        "le" => "g",
        "g" => "le",
        "ge" => "l",
        "nz" => "z",
        "z" => "nz",
        _ => unreachable!(),
    }
}
fn comparison(op: &str) -> bool {
    matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=")
}

struct Assignment<'a> {
    analysis: &'a Analysis,
    slots: Vec<Option<Location>>,
}
impl Assignment<'_> {
    fn operand(&self, out: &mut Emitter, v: usize) -> Operand {
        let v = self.analysis.alias[v];
        match self.analysis.facts[v] {
            Fact::Constant(n) => Imm(n),
            _ => out.location(self.slots[v].expect("allocated value")),
        }
    }
    // Copies into the phis of `to`, as one parallel assignment.
    fn moves(&self, out: &mut Emitter, ir: &Ssa<'_>, from: usize, to: usize) -> Vec<(Operand, Operand)> {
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
            let b = out.location(loc);
            if a != b {
                moves.push((a, b));
            }
        }
        moves
    }
    fn edge(&self, out: &mut Emitter, mut moves: Vec<(Operand, Operand)>) {
        // A move may go first once no other move still reads its destination.
        while let Some(i) = moves
            .iter()
            .position(|(_, b)| moves.iter().all(|(a, _)| a != b))
        {
            let (a, b) = moves.remove(i);
            out.copy(&b, &a);
        }
        // What remains are cycles: stage every source on the stack.
        for (a, _) in &moves {
            match a {
                Reg(_) => writeln!(out.asm, "  push {}", text(a)).unwrap(),
                _ => writeln!(out.asm, "  mov rax, {}\n  push rax", text(a)).unwrap(),
            }
        }
        for (_, b) in moves.iter().rev() {
            match b {
                Reg(_) => writeln!(out.asm, "  pop {}", text(b)).unwrap(),
                _ => writeln!(out.asm, "  pop rax\n  mov {}, rax", text(b)).unwrap(),
            }
        }
    }
}

impl Emitter {
    fn location(&mut self, location: Location) -> Operand {
        match location {
            Location::Register(i) => Reg(i),
            Location::Spill(i) => {
                while self.ssa_slots.len() <= i {
                    self.frame = self.frame.next_multiple_of(8) + 8;
                    self.ssa_slots.push(self.frame);
                }
                Mem(format!("QWORD PTR [rbp-{}]", self.ssa_slots[i]))
            }
        }
    }
    fn copy(&mut self, dst: &Operand, src: &Operand) {
        match (dst, src) {
            (Reg(_), _) => writeln!(self.asm, "  mov {}, {}", text(dst), text(src)).unwrap(),
            (Mem(_), Reg(_)) => writeln!(self.asm, "  mov {}, {}", text(dst), text(src)).unwrap(),
            (Mem(_), Imm(n)) if imm32(*n) => writeln!(self.asm, "  mov {}, {}", text(dst), text(src)).unwrap(),
            _ => writeln!(self.asm, "  mov rax, {}\n  mov {}, rax", text(src), text(dst)).unwrap(),
        }
    }
    // Leaves the 64-bit extension of the low bits of `reg` that type `ty` keeps.
    fn normalize(&mut self, target: &Operand, ty: Integer) {
        let Reg(r) = *target else {
            // rax: the shared conversion of the direct generator.
            self.convert(&Type::Integer(ty));
            return;
        };
        if ty.precision.is_some() || ty.rank == Rank::Bool {
            writeln!(self.asm, "  mov rax, {}", REG64[r]).unwrap();
            self.convert(&Type::Integer(ty));
            writeln!(self.asm, "  mov {}, rax", REG64[r]).unwrap();
            return;
        }
        let line = match (ty.size(), ty.unsigned) {
            (1, true) => format!("movzx {}, {}", REG32[r], REG8[r]),
            (1, false) => format!("movsx {}, {}", REG64[r], REG8[r]),
            (2, true) => format!("movzx {}, {}", REG32[r], REG16[r]),
            (2, false) => format!("movsx {}, {}", REG64[r], REG16[r]),
            (4, true) => format!("mov {0}, {0}", REG32[r]),
            (4, false) => format!("movsxd {}, {}", REG64[r], REG32[r]),
            _ => return,
        };
        self.line(&line);
    }
    // An address operand for memory at the value `p`.
    fn pointer(&mut self, p: &Operand) -> String {
        match p {
            Reg(r) => format!("[{}]", REG64[*r]),
            _ => {
                writeln!(self.asm, "  mov r11, {}", text(p)).unwrap();
                "[r11]".into()
            }
        }
    }
    fn load_into(&mut self, target: &Operand, address: &str, ty: Integer) {
        let t = match target {
            Reg(r) => *r,
            _ => {
                // rax keeps the direct generator's load sequences.
                writeln!(self.asm, "  lea rax, {address}").unwrap();
                self.load(&Type::Integer(ty));
                return;
            }
        };
        let line = match (ty.size(), ty.unsigned || ty.rank == Rank::Bool) {
            (1, true) => format!("movzx {}, BYTE PTR {address}", REG32[t]),
            (1, false) => format!("movsx {}, BYTE PTR {address}", REG64[t]),
            (2, true) => format!("movzx {}, WORD PTR {address}", REG32[t]),
            (2, false) => format!("movsx {}, WORD PTR {address}", REG64[t]),
            (4, true) => format!("mov {}, DWORD PTR {address}", REG32[t]),
            (4, false) => format!("movsxd {}, DWORD PTR {address}", REG64[t]),
            _ => format!("mov {}, QWORD PTR {address}", REG64[t]),
        };
        self.line(&line);
    }
    fn store_value(&mut self, address: &str, x: &Operand, size: usize) {
        let width = match size {
            1 => "BYTE",
            2 => "WORD",
            4 => "DWORD",
            _ => "QWORD",
        };
        match x {
            Reg(_) => writeln!(self.asm, "  mov {width} PTR {address}, {}", sized(x, size)).unwrap(),
            Imm(n) if imm32(*n) || size < 8 => {
                let n = if size < 8 { n & (u64::MAX >> (64 - 8 * size)) } else { *n };
                writeln!(self.asm, "  mov {width} PTR {address}, 0x{n:x}").unwrap()
            }
            _ => {
                writeln!(self.asm, "  mov rax, {}", text(x)).unwrap();
                let rax = match size {
                    1 => "al",
                    2 => "ax",
                    4 => "eax",
                    _ => "rax",
                };
                writeln!(self.asm, "  mov {width} PTR {address}, {rax}").unwrap();
            }
        }
    }
    fn binary(&mut self, target: &Operand, op: &str, t: Integer, mut x: Operand, mut y: Operand) {
        let two_address = match op {
            "+" => Some("add"),
            "-" => Some("sub"),
            "&" => Some("and"),
            "|" => Some("or"),
            "^" => Some("xor"),
            "*" => Some("imul"),
            _ => None,
        };
        let name = text(target);
        if let Some(mnemonic) = two_address {
            if *target == y && *target != x {
                if op == "-" {
                    // x - target: compute in rax instead.
                    writeln!(self.asm, "  mov rax, {}\n  sub rax, {}\n  mov {name}, rax", text(&x), text(&y)).unwrap();
                    return;
                }
                std::mem::swap(&mut x, &mut y);
            }
            if x != *target {
                self.copy(target, &x);
            }
            let source = match &y {
                Imm(n) if !imm32(*n) => {
                    writeln!(self.asm, "  mov rcx, 0x{n:x}").unwrap();
                    "rcx".to_string()
                }
                Mem(_) if matches!(target, Mem(_)) => {
                    writeln!(self.asm, "  mov rcx, {}", text(&y)).unwrap();
                    "rcx".to_string()
                }
                other => text(other),
            };
            if matches!(target, Mem(_)) && mnemonic == "imul" {
                writeln!(self.asm, "  mov rax, {name}\n  imul rax, {source}\n  mov {name}, rax").unwrap();
            } else if mnemonic == "imul" && matches!(y, Imm(n) if imm32(n)) {
                writeln!(self.asm, "  imul {name}, {name}, {source}").unwrap();
            } else {
                writeln!(self.asm, "  {mnemonic} {name}, {source}").unwrap();
            }
            return;
        }
        if matches!(op, "<<" | ">>") {
            let mnemonic = match (op, t.unsigned) {
                ("<<", _) => "shl",
                (_, true) => "shr",
                _ => "sar",
            };
            if *target == y {
                writeln!(self.asm, "  mov rcx, {}", text(&y)).unwrap();
                y = Mem("rcx".into());
            }
            if x != *target {
                self.copy(target, &x);
            }
            match y {
                Imm(n) => writeln!(self.asm, "  {mnemonic} {name}, {}", n & 63).unwrap(),
                _ => {
                    if text(&y) != "rcx" {
                        writeln!(self.asm, "  mov rcx, {}", text(&y)).unwrap();
                    }
                    writeln!(self.asm, "  {mnemonic} {name}, cl").unwrap();
                }
            }
            return;
        }
        if comparison(op) {
            let (a, b) = self.compare_operands(&x, &y);
            writeln!(self.asm, "  cmp {a}, {b}\n  set{} al", condition(op, t.unsigned)).unwrap();
            match target {
                Reg(r) => writeln!(self.asm, "  movzx {}, al", REG32[*r]).unwrap(),
                _ => writeln!(self.asm, "  movzx eax, al\n  mov {name}, rax").unwrap(),
            }
            return;
        }
        // Division keeps the direct generator's rax and rdx sequence.
        writeln!(self.asm, "  mov rax, {}\n  mov rcx, {}", text(&x), text(&y)).unwrap();
        self.integer_binary(op, t.unsigned);
        writeln!(self.asm, "  mov {name}, rax").unwrap();
    }
    // Operands for cmp: the first in a register or memory, the second a
    // register or 32-bit immediate, never two memory operands.
    fn compare_operands(&mut self, x: &Operand, y: &Operand) -> (String, String) {
        let first = match x {
            Reg(_) => text(x),
            Mem(_) if !matches!(y, Mem(_)) && !matches!(y, Imm(n) if !imm32(*n)) => text(x),
            _ => {
                writeln!(self.asm, "  mov rax, {}", text(x)).unwrap();
                "rax".into()
            }
        };
        let second = match y {
            Imm(n) if !imm32(*n) => {
                writeln!(self.asm, "  mov rcx, {}", text(y)).unwrap();
                "rcx".into()
            }
            Mem(_) if first != "rax" && !first.starts_with('r') => {
                writeln!(self.asm, "  mov rcx, {}", text(y)).unwrap();
                "rcx".into()
            }
            _ => text(y),
        };
        (first, second)
    }
    // The memory operand for the address value `p`, using a folded form if any.
    fn address_of(
        &mut self,
        a: &Assignment<'_>,
        folded: &std::collections::HashMap<usize, (Option<usize>, i64)>,
        p: usize,
    ) -> String {
        let root = a.analysis.alias[p];
        match folded.get(&root) {
            Some(&(None, offset)) => format!("[rbp{offset:+}]"),
            Some(&(Some(base), offset)) => {
                let base = a.operand(self, base);
                let register = match base {
                    Reg(r) => REG64[r].to_string(),
                    other => {
                        writeln!(self.asm, "  mov r11, {}", text(&other)).unwrap();
                        "r11".into()
                    }
                };
                format!("[{register}{offset:+}]")
            }
            None => {
                let p = a.operand(self, p);
                self.pointer(&p)
            }
        }
    }
    fn restore_saved(&mut self, saved: &[(usize, usize)]) {
        for &(r, slot) in saved {
            writeln!(self.asm, "  mov {}, QWORD PTR [rbp-{slot}]", REG64[r]).unwrap();
        }
    }

    pub(super) fn ssa(&mut self, ir: &Ssa<'_>) {
        let analysis = ir.analyze(self.disabled);
        let plan = analysis.allocate(ir, Pools::native(self.disabled));
        let a = Assignment {
            slots: plan.slots,
            analysis: &analysis,
        };
        // How many reads each value has, to fuse a comparison into its branch.
        let mut reads = vec![0usize; ir.defs.len()];
        for block in &ir.blocks {
            for &v in block.phis.iter().chain(&block.code) {
                if !analysis.live.contains(&v) {
                    continue;
                }
                match &ir.defs[v] {
                    Def::Inst(i) => ir.inputs(&i.op).into_iter().for_each(|x| reads[analysis.alias[x]] += 1),
                    Def::Phi(xs) => xs.iter().for_each(|(_, x)| reads[analysis.alias[*x]] += 1),
                }
            }
            if let Some(x) = block.exit.as_ref().and_then(Exit::operand) {
                reads[analysis.alias[x]] += 1;
            }
        }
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
            writeln!(self.asm, "  mov QWORD PTR [rbp-{slot}], {}", REG64[r]).unwrap();
        }
        let labels: Vec<_> = ir.blocks.iter().map(|_| self.label()).collect();
        let order = plan.order;
        for (pos, &b) in order.iter().enumerate() {
            self.mark(labels[b]);
            let block = &ir.blocks[b];
            let exit = block.exit.as_ref().unwrap();
            let successors = &analysis.edges[b];
            // A comparison read only by this block's branch, and computed last.
            let emitted: Vec<usize> = block
                .code
                .iter()
                .copied()
                .filter(|&v| {
                    analysis.live.contains(&v)
                        && analysis.alias[v] == v
                        && (ir.effect_of(v) || a.slots[v].is_some() && !matches!(analysis.facts[v], Fact::Constant(_)))
                })
                .collect();
            // Addresses read once, by a load or store right after them, become
            // x86 addressing modes instead of separate instructions.
            let mut folded: std::collections::HashMap<usize, (Option<usize>, i64)> = Default::default();
            let constant = |v: usize| match analysis.facts[analysis.alias[v]] {
                Fact::Constant(n) if imm32(n) => Some(n as i64),
                _ => None,
            };
            let frame = |v: usize| match &ir.defs[analysis.alias[v]] {
                Def::Inst(crate::ir::Instruction { op: Op::Frame(off), .. }) => Some(*off as i64),
                _ => None,
            };
            for (k, &v) in emitted.iter().enumerate() {
                let Def::Inst(i) = &ir.defs[v] else { continue };
                let (Op::Load(p) | Op::Volatile(p) | Op::Store(p, _)) = i.op else { continue };
                let p = analysis.alias[p];
                if reads[p] != 1 {
                    continue;
                }
                if let Some(off) = frame(p) {
                    folded.insert(p, (None, -off));
                    continue;
                }
                let Def::Inst(crate::ir::Instruction { op: Op::Binary("+", _, base, c), .. }) = &ir.defs[p] else {
                    continue;
                };
                let Some(c) = constant(*c) else { continue };
                let base = analysis.alias[*base];
                if let Some(off) = frame(base).filter(|_| reads[base] == 1) {
                    folded.insert(p, (None, c - off));
                    folded.insert(base, (None, 0));
                } else if k > 0 && emitted[k - 1] == p {
                    folded.insert(p, (Some(base), c));
                }
            }
            let fused = match exit {
                Exit::If(c, ..) if successors.len() > 1 => {
                    let c = analysis.alias[*c];
                    match &ir.defs[c] {
                        Def::Inst(i) if emitted.last() == Some(&c) && reads[c] == 1 => match i.op {
                            Op::Binary(op, t, x, y) if comparison(op) => Some((op, t, x, y)),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            };
            for &v in &emitted {
                if fused.is_some() && Some(&v) == emitted.last() {
                    break;
                }
                if folded.contains_key(&v) {
                    continue;
                }
                let Def::Inst(i) = &ir.defs[v] else {
                    unreachable!()
                };
                let target = match a.slots[v] {
                    Some(l) => self.location(l),
                    None => Mem("rax".into()),
                };
                let into_rax = !matches!(target, Reg(_));
                let ty = Type::Integer(i.ty);
                match i.op {
                    Op::Constant(n) => {
                        self.copy(&target, &Imm(n));
                        continue;
                    }
                    Op::Local(off) | Op::Reload(off) => {
                        let address = format!("[rbp-{off}]");
                        self.load_into(&target, &address, i.ty);
                        if !into_rax {
                            continue;
                        }
                    }
                    Op::Frame(off) => {
                        let name = if into_rax { "rax".into() } else { text(&target) };
                        writeln!(self.asm, "  lea {name}, [rbp-{off}]").unwrap();
                        if !into_rax {
                            continue;
                        }
                    }
                    Op::Symbol(s) => self.address(ir.symbols[s]),
                    Op::String(s) => self.address(ir.strings[s]),
                    Op::Copy(index) => {
                        let (d, s, size) = ir.copies[index];
                        let d = a.operand(self, d);
                        let s = a.operand(self, s);
                        writeln!(self.asm, "  mov r11, {}\n  mov rcx, {}", text(&d), text(&s)).unwrap();
                        let mut k = 0;
                        for (width, word, reg) in
                            [(8, "QWORD", "rax"), (4, "DWORD", "eax"), (2, "WORD", "ax"), (1, "BYTE", "al")]
                        {
                            while size - k >= width {
                                writeln!(self.asm, "  mov {reg}, {word} PTR [rcx+{k}]\n  mov {word} PTR [r11+{k}], {reg}")
                                    .unwrap();
                                k += width;
                            }
                        }
                        continue;
                    }
                    Op::Load(p) | Op::Volatile(p) => {
                        let address = self.address_of(&a, &folded, p);
                        self.load_into(&target, &address, i.ty);
                        if !into_rax {
                            continue;
                        }
                    }
                    Op::Store(p, x) => {
                        let x = a.operand(self, x);
                        let x = match &x {
                            Mem(_) => {
                                writeln!(self.asm, "  mov rax, {}", text(&x)).unwrap();
                                Mem("rax".into())
                            }
                            _ => x,
                        };
                        let address = self.address_of(&a, &folded, p);
                        if x == Mem("rax".into()) {
                            self.line(&format!(
                                "mov {} PTR {address}, {}",
                                ["BYTE", "WORD", "", "DWORD", "", "", "", "QWORD"][i.ty.size() - 1],
                                ["al", "ax", "", "eax", "", "", "", "rax"][i.ty.size() - 1]
                            ));
                        } else {
                            self.store_value(&address, &x, i.ty.size());
                        }
                        continue;
                    }
                    Op::Opaque(index) => {
                        let opaque = &ir.opaques[index];
                        for &(off, x, t) in &opaque.spills {
                            let x = a.operand(self, x);
                            self.store_value(&format!("[rbp-{off}]"), &x, t.size());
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
                    Op::Convert(x) => {
                        let x = a.operand(self, x);
                        if into_rax {
                            writeln!(self.asm, "  mov rax, {}", text(&x)).unwrap();
                            self.convert(&ty);
                        } else {
                            if x != target {
                                self.copy(&target, &x);
                            }
                            self.normalize(&target, i.ty);
                            continue;
                        }
                    }
                    Op::Unary(op, x) => {
                        let x = a.operand(self, x);
                        writeln!(self.asm, "  mov rax, {}", text(&x)).unwrap();
                        match op {
                            "-" => self.line("neg rax"),
                            "~" => self.line("not rax"),
                            "!" => self.line("test rax, rax\n  sete al\n  movzx eax, al"),
                            _ => (),
                        }
                        self.convert(&ty);
                    }
                    Op::Binary(op, t, x, y) => {
                        let x = a.operand(self, x);
                        let y = a.operand(self, y);
                        if into_rax {
                            let scratch = Mem("rax".into());
                            self.binary(&scratch, op, t, x, y);
                            self.convert(&ty);
                        } else {
                            self.binary(&target, op, t, x, y);
                            self.normalize(&target, i.ty);
                            continue;
                        }
                    }
                    Op::Global(_) => unreachable!("only expression regions read globals by name"),
                    Op::FloatBinary(op, f, x, y) => {
                        let x = a.operand(self, x);
                        let y = a.operand(self, y);
                        writeln!(self.asm, "  mov rax, {}\n  mov rcx, {}", text(&x), text(&y)).unwrap();
                        self.float_binary(op, f);
                        self.convert(&ty);
                    }
                    Op::FloatCast(from, to, x) => {
                        let x = a.operand(self, x);
                        writeln!(self.asm, "  mov rax, {}", text(&x)).unwrap();
                        self.scalar_cast(&from.ty(), &to.ty());
                        self.convert(&ty);
                    }
                    Op::Call(index) => {
                        let call = &ir.calls[index];
                        if let crate::ssa::Callee::Indirect(f) = call.callee {
                            let f = a.operand(self, f);
                            writeln!(self.asm, "  mov r11, {}", text(&f)).unwrap();
                        }
                        // Vector registers first: filling them reads general
                        // registers that the integer moves below may overwrite.
                        let mut sse = 0;
                        let mut integers = vec![];
                        for (&x, float) in call.args.iter().zip(&call.floats) {
                            let x = a.operand(self, x);
                            if float.is_some() {
                                match x {
                                    Imm(_) => writeln!(self.asm, "  mov rax, {}\n  movq xmm{sse}, rax", text(&x)).unwrap(),
                                    _ => writeln!(self.asm, "  movq xmm{sse}, {}", text(&x)).unwrap(),
                                }
                                sse += 1;
                            } else {
                                integers.push(x);
                            }
                        }
                        let mut moves: Vec<(String, &str)> = integers
                            .iter()
                            .zip(ARGUMENTS)
                            .map(|(x, r)| (text(x), r))
                            .filter(|(s, r)| s != r)
                            .collect();
                        while let Some(k) = moves.iter().position(|(_, d)| moves.iter().all(|(s, _)| s != d)) {
                            let (s, d) = moves.remove(k);
                            writeln!(self.asm, "  mov {d}, {s}").unwrap();
                        }
                        for (s, _) in &moves {
                            writeln!(self.asm, "  push {s}").unwrap();
                        }
                        for (_, d) in moves.iter().rev() {
                            writeln!(self.asm, "  pop {d}").unwrap();
                        }
                        // al counts the vector registers for a variadic callee.
                        writeln!(self.asm, "  mov eax, {sse}").unwrap();
                        match call.callee {
                            crate::ssa::Callee::Direct(name) => {
                                writeln!(self.asm, ".att_syntax prefix\n  call {name}\n.intel_syntax noprefix").unwrap()
                            }
                            crate::ssa::Callee::Indirect(_) => self.line("call r11"),
                        }
                        match call.result.bare() {
                            Type::Integer(i) if i.rank == Rank::Bool => self.line("movzx eax, al"),
                            Type::Float(crate::float::Float::Single) => self.line("movd eax, xmm0"),
                            Type::Float(_) => self.line("movq rax, xmm0"),
                            _ => {}
                        }
                        self.convert(call.result);
                    }
                }
                if let Some(slot) = a.slots[v] {
                    let dst = self.location(slot);
                    self.copy(&dst, &Mem("rax".into()));
                }
            }
            if let Exit::Return(v) = exit {
                if let Some(v) = v {
                    let value = a.operand(self, *v);
                    writeln!(self.asm, "  mov rax, {}", text(&value)).unwrap();
                    if matches!(self.result.bare(), Type::Float(_)) {
                        self.line("movq xmm0, rax");
                    }
                } else {
                    self.line("xor eax, eax");
                }
                self.restore_saved(&saved);
                self.line("leave\n  ret");
                continue;
            }
            let next = order.get(pos + 1).copied();
            let jump_to = |out: &mut Self, target: usize, moves: Vec<(Operand, Operand)>| {
                a.edge(out, moves);
                if next != Some(target) {
                    out.jump("jmp", labels[target]);
                }
            };
            if successors.len() == 1 {
                let last = *successors.first().unwrap();
                let moves = a.moves(self, ir, b, last);
                jump_to(self, last, moves);
                continue;
            }
            match exit {
                Exit::If(c, yes, no) => {
                    let cc = match fused {
                        Some((op, t, x, y)) => {
                            let x = a.operand(self, x);
                            let y = a.operand(self, y);
                            let (p, q) = self.compare_operands(&x, &y);
                            writeln!(self.asm, "  cmp {p}, {q}").unwrap();
                            condition(op, t.unsigned)
                        }
                        None => {
                            match a.operand(self, *c) {
                                Reg(r) => writeln!(self.asm, "  test {0}, {0}", REG64[r]).unwrap(),
                                other => writeln!(self.asm, "  cmp {}, 0", text(&other)).unwrap(),
                            }
                            "nz"
                        }
                    };
                    let (yes_moves, no_moves) = (a.moves(self, ir, b, *yes), a.moves(self, ir, b, *no));
                    if yes_moves.is_empty() {
                        writeln!(self.asm, "  j{cc} .L{}", labels[*yes]).unwrap();
                        jump_to(self, *no, no_moves);
                    } else if no_moves.is_empty() {
                        writeln!(self.asm, "  j{} .L{}", inverse(cc), labels[*no]).unwrap();
                        jump_to(self, *yes, yes_moves);
                    } else {
                        let skip = self.label();
                        writeln!(self.asm, "  j{} .L{skip}", inverse(cc)).unwrap();
                        a.edge(self, yes_moves);
                        self.jump("jmp", labels[*yes]);
                        self.mark(skip);
                        jump_to(self, *no, no_moves);
                    }
                }
                Exit::Switch(v, cases, d) => {
                    // Edge copies may use rax, so the selector waits in r11.
                    let selector = a.operand(self, *v);
                    writeln!(self.asm, "  mov r11, {}", text(&selector)).unwrap();
                    for (value, t) in cases {
                        let skip = self.label();
                        writeln!(self.asm, "  mov rcx, 0x{value:x}\n  cmp r11, rcx").unwrap();
                        self.jump("jne", skip);
                        let moves = a.moves(self, ir, b, *t);
                        a.edge(self, moves);
                        self.jump("jmp", labels[*t]);
                        self.mark(skip);
                    }
                    let moves = a.moves(self, ir, b, *d);
                    jump_to(self, *d, moves);
                }
                _ => unreachable!(),
            }
        }
    }
}
