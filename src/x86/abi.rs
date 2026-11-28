use super::{ARGUMENTS, Emitter};
use crate::ast::{Expr, Local, Type};
use crate::float::Float;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Empty,
    X87,
    X87Upper,
    Memory,
    Sse,
    Integer,
}

fn merge(a: Class, b: Class) -> Class {
    use Class::*;
    match (a, b) {
        (a, b) if a == b => a,
        (Empty, c) | (c, Empty) => c,
        (Memory, _) | (_, Memory) => Memory,
        (Integer, _) | (_, Integer) => Integer,
        _ => Memory,
    }
}

fn classify(ty: &Type, start: usize, parts: &mut [Class]) -> bool {
    if !start.is_multiple_of(ty.align()) {
        return false;
    }
    match ty.bare() {
        Type::Record(r) => {
            return r
                .with_layout(|l| {
                    for f in &l.fields {
                        if let Some(b) = f.bits {
                            for p in b.fragments() {
                                let slot = &mut parts[(start + f.offset + p.byte) / 8];
                                *slot = merge(*slot, Class::Integer);
                            }
                        } else if !classify(&f.ty, start + f.offset, parts) {
                            return false;
                        }
                    }
                    true
                })
                .unwrap_or(false);
        }
        Type::Array(elem, n) => {
            for i in 0..n.unwrap_or(0) {
                if !classify(elem, start + i * elem.size(), parts) {
                    return false;
                }
            }
        }
        Type::Float(Float::Single | Float::Double) => {
            let slot = &mut parts[start / 8];
            *slot = merge(*slot, Class::Sse);
        }
        Type::Float(Float::Extended) => {
            let i = start / 8;
            parts[i] = merge(parts[i], Class::X87);
            parts[i + 1] = merge(parts[i + 1], Class::X87Upper);
        }
        _ => parts[start / 8] = merge(parts[start / 8], Class::Integer),
    }
    true
}

fn classes(ty: &Type) -> Vec<Class> {
    if ty.size() > 16 || matches!(ty.bare(), Type::Float(Float::Extended)) {
        return Vec::new();
    }
    let mut parts = vec![Class::Empty; ty.size().div_ceil(8)];
    if classify(ty, 0, &mut parts)
        && !parts.contains(&Class::Memory)
        && (parts.get(1) != Some(&Class::X87Upper) || parts[0] == Class::X87)
    {
        parts
    } else {
        Vec::new()
    }
}

#[derive(Clone, Copy)]
enum Reg {
    Gp(&'static str),
    Sse(usize),
}

struct Piece {
    reg: Reg,
    offset: usize,
    width: usize,
}
enum Arg {
    Regs(Vec<Piece>),
    Stack(usize),
}

#[derive(Default)]
pub(super) struct Arguments {
    pub gp: usize,
    pub sse: usize,
    pub stack: usize,
}

impl Arguments {
    fn place(&mut self, ty: &Type, gprs: &[&'static str]) -> Arg {
        let parts = classes(ty);
        let gp = parts.iter().filter(|c| **c == Class::Integer).count();
        let sse = parts.iter().filter(|c| **c == Class::Sse).count();
        if parts.is_empty()
            || parts.contains(&Class::X87)
            || self.gp + gp > gprs.len()
            || self.sse + sse > 8
        {
            self.stack = self.stack.next_multiple_of(ty.align().div_ceil(8));
            let word = self.stack;
            self.stack += ty.size().div_ceil(8);
            return Arg::Stack(word);
        }
        let mut pieces = Vec::new();
        for (i, c) in parts.into_iter().enumerate() {
            let reg = match c {
                Class::Integer => {
                    let reg = Reg::Gp(gprs[self.gp]);
                    self.gp += 1;
                    reg
                }
                Class::Sse => {
                    let reg = Reg::Sse(self.sse);
                    self.sse += 1;
                    reg
                }
                Class::Empty => continue,
                _ => unreachable!(),
            };
            pieces.push(Piece {
                reg,
                offset: i * 8,
                width: 8.min(ty.size() - i * 8),
            });
        }
        Arg::Regs(pieces)
    }
    pub(super) fn named(result: &Type, named: impl Iterator<Item = Type>) -> Self {
        let mut abi = Self {
            gp: usize::from(memory_result(result)),
            ..Self::default()
        };
        for ty in named {
            abi.place(&ty, &ARGUMENTS);
        }
        abi
    }
}

pub(super) fn memory_result(ty: &Type) -> bool {
    matches!(ty.bare(), Type::Record(_)) && classes(ty).is_empty() && !complex_x87(ty)
}

// complex long double has class COMPLEX_X87: it returns in st0 (real part)
// and st1 (imaginary part), although a record of its size would use memory.
// The parser's complex records are the only ones with these member names.
pub(super) fn complex_x87(ty: &Type) -> bool {
    let Type::Record(r) = ty.bare() else { return false };
    r.with_layout(|l| {
        l.fields.len() == 2
            && l.fields[0].name == "__real"
            && l.fields[1].name == "__imag"
            && l.fields.iter().all(|f| matches!(f.ty.bare(), Type::Float(Float::Extended)))
    })
    .unwrap_or(false)
}

impl Emitter {
    // Read exactly the bytes owned by a piece. Odd-sized structs can end at a page boundary.
    fn read_piece(&mut self, p: &Piece) {
        if p.width == 8 {
            writeln!(self.asm, "  mov r10, [r11+{}]", p.offset).unwrap();
        } else {
            self.line("xor r10d, r10d");
            for i in (0..p.width).rev() {
                writeln!(self.asm, "  shl r10, 8\n  mov r10b, [r11+{}]", p.offset + i).unwrap();
            }
        }
    }
    fn write_piece(&mut self, p: &Piece) {
        match p.reg {
            Reg::Gp(r) => writeln!(self.asm, "  mov r10, {r}").unwrap(),
            Reg::Sse(i) => writeln!(self.asm, "  movq r10, xmm{i}").unwrap(),
        }
        if p.width == 8 {
            writeln!(self.asm, "  mov [r11+{}], r10", p.offset).unwrap();
        } else {
            for i in 0..p.width {
                writeln!(self.asm, "  mov [r11+{}], r10b\n  shr r10, 8", p.offset + i).unwrap();
            }
        }
    }
    pub(super) fn parameters(&mut self, params: &[Local]) {
        let mut abi = Arguments {
            gp: usize::from(self.sret != 0),
            ..Arguments::default()
        };
        for local in params {
            writeln!(self.asm, "  lea r11, [rbp-{}]", local.offset).unwrap();
            match abi.place(&local.ty, &ARGUMENTS) {
                Arg::Regs(parts) => {
                    for p in parts {
                        self.write_piece(&p);
                    }
                }
                Arg::Stack(word) => {
                    // Frame slots and overflow slots may have different amounts of padding.
                    // Copy the object without disturbing later incoming argument registers.
                    self.line("push rdi\n  push rsi\n  push rcx");
                    writeln!(
                        self.asm,
                        "  lea rsi, [rbp+{}]\n  mov rdi, r11\n  mov ecx, {}\n  rep movsb",
                        16 + 8 * word,
                        local.ty.size()
                    )
                    .unwrap();
                    self.line("pop rcx\n  pop rsi\n  pop rdi");
                }
            }
        }
    }
    pub(super) fn va_record(&mut self, ty: &Type) {
        let stack = self.label();
        let done = self.label();
        self.line("mov r11, rax");
        let parts = classes(ty);
        if !parts.is_empty() && !parts.contains(&Class::X87) {
            for (class, offset, limit, stride) in
                [(Class::Integer, 0, 48, 8), (Class::Sse, 4, 176, 16)]
            {
                let count = parts.iter().filter(|c| **c == class).count();
                if count != 0 {
                    writeln!(
                        self.asm,
                        "  cmp DWORD PTR [r11+{offset}], {}",
                        limit - count * stride
                    )
                    .unwrap();
                    self.jump("ja", stack);
                }
            }
            self.frame =
                (self.frame + ty.size().next_multiple_of(8)).next_multiple_of(ty.align().max(8));
            for (i, class) in parts.iter().enumerate() {
                let (offset, stride) = match class {
                    Class::Integer => (0, 8),
                    Class::Sse => (4, 16),
                    _ => continue,
                };
                writeln!(self.asm,"  mov ecx, [r11+{offset}]\n  add rcx, [r11+16]\n  mov rdx, [rcx]\n  mov [rbp-{}], rdx\n  add DWORD PTR [r11+{offset}], {stride}",self.frame-i*8).unwrap();
            }
            writeln!(self.asm, "  lea rax, [rbp-{}]", self.frame).unwrap();
            self.jump("jmp", done);
        }
        self.mark(stack);
        self.line("mov rax, [r11+8]");
        if ty.align() > 8 {
            self.line("add rax, 15\n  and rax, -16");
        }
        writeln!(
            self.asm,
            "  lea rcx, [rax+{}]\n  mov [r11+8], rcx",
            ty.size().next_multiple_of(8)
        )
        .unwrap();
        self.mark(done);
    }
    pub(super) fn return_record(&mut self) {
        self.line("mov r11, rax");
        if self.sret != 0 {
            writeln!(
                self.asm,
                "  mov rdi, [rbp-{}]\n  mov rax, rdi\n  mov rsi, r11\n  mov ecx, {}\n  rep movsb",
                self.sret,
                self.result.size()
            )
            .unwrap();
        } else if classes(&self.result) == [Class::X87, Class::X87Upper] {
            self.line("fld TBYTE PTR [r11]");
        } else if complex_x87(&self.result) {
            self.line("fld TBYTE PTR [r11+16]\n  fld TBYTE PTR [r11]");
        } else if let Arg::Regs(parts) = Arguments::default().place(&self.result, &["rax", "rdx"]) {
            for p in parts {
                self.read_piece(&p);
                match p.reg {
                    Reg::Gp(r) => writeln!(self.asm, "  mov {r}, r10").unwrap(),
                    Reg::Sse(i) => writeln!(self.asm, "  movq xmm{i}, r10").unwrap(),
                }
            }
        }
    }
    pub(super) fn call(
        &mut self,
        callee: &Expr,
        args: &[(Expr, Type)],
        result: &Type,
        dest: Option<&Local>,
    ) {
        let start = self.pushed;
        let direct = if let Expr::Function(name, _) = callee {
            Some(name)
        } else {
            None
        };
        if self.external_alloca
            && direct.is_some_and(|name| name == "alloca")
            && let [(size, Type::Integer(i))] = args
            && *i == crate::integer::Integer::SIZE
            && matches!(result,Type::Pointer(t) if **t == Type::Void)
        {
            self.alloca(size);
            return;
        }
        if direct.is_none() {
            self.expr(callee);
            self.push();
        }
        let memory = memory_result(result);
        let mut abi = Arguments {
            gp: usize::from(memory),
            ..Arguments::default()
        };
        let locations: Vec<_> = args.iter().map(|(_, t)| abi.place(t, &ARGUMENTS)).collect();
        let stack = abi.stack + (self.pushed + abi.stack) % 2;
        if stack != 0 {
            writeln!(self.asm, "  sub rsp, {}", stack * 8).unwrap();
            self.pushed += stack;
        }
        for ((expr, ty), loc) in args.iter().zip(&locations) {
            if let Arg::Stack(word) = loc {
                self.expr(expr);
                if matches!(ty.bare(), Type::Record(_) | Type::Float(Float::Extended)) {
                    writeln!(
                        self.asm,
                        "  mov rsi, rax\n  lea rdi, [rsp+{}]\n  mov ecx, {}\n  rep movsb",
                        8 * word,
                        ty.size()
                    )
                    .unwrap();
                } else {
                    writeln!(self.asm, "  mov [rsp+{}], rax", 8 * word).unwrap();
                }
            }
        }
        for ((expr, ty), loc) in args.iter().zip(&locations).rev() {
            if let Arg::Regs(parts) = loc {
                self.expr(expr);
                if matches!(ty.bare(), Type::Record(_)) {
                    self.line("mov r11, rax");
                    for p in parts.iter().rev() {
                        self.read_piece(p);
                        self.line("mov rax, r10");
                        self.push();
                    }
                } else {
                    self.push();
                }
            }
        }
        for loc in locations {
            if let Arg::Regs(parts) = loc {
                for p in parts {
                    match p.reg {
                        Reg::Gp(r) => self.pop(r),
                        Reg::Sse(i) => {
                            self.pop("rax");
                            writeln!(self.asm, "  movq xmm{i}, rax").unwrap();
                        }
                    }
                }
            }
        }
        if memory {
            writeln!(self.asm, "  lea rdi, [rbp-{}]", dest.unwrap().offset).unwrap();
        }
        writeln!(self.asm, "  mov eax, {}", abi.sse).unwrap();
        if let Some(name) = direct {
            writeln!(
                self.asm,
                ".att_syntax prefix\n  call {name}\n.intel_syntax noprefix"
            )
            .unwrap();
        } else {
            writeln!(self.asm, "  call QWORD PTR [rsp+{}]", stack * 8).unwrap();
        }
        if self.pushed != start {
            writeln!(self.asm, "  add rsp, {}", (self.pushed - start) * 8).unwrap();
            self.pushed = start;
        }
        if let Some(local) = dest {
            writeln!(self.asm, "  lea r11, [rbp-{}]", local.offset).unwrap();
            if classes(result) == [Class::X87, Class::X87Upper] {
                self.line("fstp TBYTE PTR [r11]");
            } else if complex_x87(result) {
                self.line("fstp TBYTE PTR [r11]\n  fstp TBYTE PTR [r11+16]");
            } else if !memory
                && let Arg::Regs(parts) = Arguments::default().place(result, &["rax", "rdx"])
            {
                for p in parts {
                    self.write_piece(&p);
                }
            }
            self.line("mov rax, r11");
        } else {
            if matches!(result.bare(), Type::Float(Float::Extended)) {
                self.spill_extended();
            } else if matches!(result.bare(), Type::Float(_)) {
                self.line("movq rax, xmm0");
            }
            if matches!(result.bare(),Type::Integer(i) if i.rank==crate::integer::Rank::Bool) {
                self.line("movzx eax, al");
            }
            self.convert(result);
        }
    }
}
