mod abi;
mod floating;
mod region;
mod ssa;
use crate::ast::{Expr, Type};
use crate::float::Float;
use crate::integer::{Integer, Rank};
use crate::parser::{Stmt, Unit};
use std::fmt::Write;

const ARGUMENTS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];

pub fn emit(unit: &Unit, optimize: bool, disabled: crate::ssa::Disabled) -> Result<String, String> {
    let mut out = Emitter {
        asm: ".intel_syntax noprefix\n.text\n".into(),
        labels: 0,
        pushed: 0,
        unsupported: None,
        optimize,
        disabled,
        spill_slots: Vec::new(),
        ssa_slots: Vec::new(),
        external_alloca: !unit.functions.iter().any(|f| f.name == "alloca"),
        sret: 0,
        frame: 0,
        result: Type::Integer(Integer::INT),
    };
    for (name, obj) in &unit.globals {
        if !obj.defined {
            continue;
        }
        let section = if obj.value.as_ref().is_none_or(|items| {
            items
                .iter()
                .all(|d| d.value.symbol.is_none() && d.value.bits == 0 && d.value.high == 0)
        }) {
            ".bss"
        } else {
            ".data"
        };
        let linkage = if obj.internal {
            ".local"
        } else if unit.weak.contains(name) {
            ".weak"
        } else {
            ".globl"
        };
        writeln!(out.asm,".att_syntax prefix\n{section}\n{linkage} {name}\n.type {name}, @object\n.balign {}\n{name}:",obj.ty.align().max(obj.align)).unwrap();
        let mut cursor = 0;
        for data in obj
            .value
            .iter()
            .flatten()
            .filter(|d| d.value.symbol.is_some() || d.value.bits != 0 || d.value.high != 0)
        {
            if data.offset > cursor {
                writeln!(out.asm, "  .zero {}", data.offset - cursor).unwrap();
            }
            if data.width == 16 {
                writeln!(
                    out.asm,
                    "  .quad 0x{:x}\n  .short {}\n  .zero 6",
                    data.value.bits, data.value.high
                )
                .unwrap();
                cursor = data.offset + 16;
                continue;
            }
            let directive = match data.width {
                1 => ".byte",
                2 => ".short",
                4 => ".long",
                8 => ".quad",
                _ => unreachable!(),
            };
            if let Some(symbol) = &data.value.symbol {
                let label = match symbol {
                    crate::constant::Symbol::Object(n) => n.clone(),
                    crate::constant::Symbol::String(bytes) => {
                        let l = out.label();
                        out.line(".pushsection .rodata\n  .balign 4");
                        out.mark(l);
                        out.bytes(bytes);
                        out.line(".popsection");
                        format!(".L{l}")
                    }
                };
                writeln!(out.asm, "  {directive} {label}{:+}", data.value.bits as i64).unwrap();
            } else {
                writeln!(
                    out.asm,
                    "  {directive} 0x{:x}",
                    data.value.bits & (u64::MAX >> (64 - data.width * 8))
                )
                .unwrap();
            }
            cursor = data.offset + data.width;
        }
        if obj.ty.size().max(obj.extent) > cursor {
            writeln!(out.asm, "  .zero {}", obj.ty.size().max(obj.extent) - cursor).unwrap();
        }
        writeln!(out.asm, ".size {name}, .-{name}").unwrap();
    }
    out.asm.push_str(".text\n.intel_syntax noprefix\n");
    for f in &unit.functions {
        out.spill_slots.clear();
        out.ssa_slots.clear();
        out.result = f.result.clone();
        let linkage = if f.internal {
            ".local"
        } else if unit.weak.contains(&f.name) {
            ".weak"
        } else {
            ".globl"
        };
        writeln!(
            out.asm,
            "{linkage} \"{0}\"\n.type \"{0}\", @function\n\"{0}\":",
            f.name
        )
        .unwrap();
        out.line("push rbp\n  mov rbp, rsp");
        out.sret = if abi::memory_result(&f.result) {
            f.frame_size.next_multiple_of(8) + 8
        } else {
            0
        };
        out.frame = f.frame_size.max(out.sret);
        let frame_id = out.label();
        writeln!(
            out.asm,
            ".att_syntax prefix\n  subq $.Lframe{frame_id}, %rsp\n.intel_syntax noprefix"
        )
        .unwrap();
        if f.variadic {
            for (i, reg) in ARGUMENTS.iter().enumerate() {
                writeln!(out.asm, "  mov QWORD PTR [rbp-{}], {reg}", 176 - i * 8).unwrap();
            }
            let done = out.label();
            out.line("test al, al");
            out.jump("jz", done);
            for i in 0..8 {
                writeln!(
                    out.asm,
                    "  movaps XMMWORD PTR [rbp-{}], xmm{i}",
                    128 - i * 16
                )
                .unwrap();
            }
            out.mark(done);
        }
        if out.sret != 0 {
            writeln!(out.asm, "  mov [rbp-{}], rdi", out.sret).unwrap();
        }
        out.parameters(&f.params);
        if optimize
            && crate::ssa::selected(&f.name)
            && let Some(ir) = crate::ssa::Ssa::build(f)
        {
            out.ssa(&ir);
        } else {
            out.statement(&f.body);
        }
        if out.frame >= i32::MAX as usize - 16 {
            return Err("stack frame too large".into());
        }
        writeln!(
            out.asm,
            ".set .Lframe{frame_id}, {}",
            out.frame.next_multiple_of(16)
        )
        .unwrap();
        out.line("xor eax, eax\n  leave\n  ret");
        writeln!(
            out.asm,
            ".att_syntax prefix\n.size {0}, .-{0}\n.intel_syntax noprefix",
            f.name
        )
        .unwrap();
    }
    for name in &unit.weak {
        if !unit.functions.iter().any(|f| f.name == *name)
            && !unit.globals.get(name).is_some_and(|g| g.defined)
        {
            writeln!(out.asm, ".weak \"{name}\"").unwrap();
        }
    }
    for (name, target) in &unit.aliases {
        let linkage = if unit.weak.contains(name) { ".weak" } else { ".globl" };
        writeln!(out.asm, "{linkage} \"{name}\"\n.set \"{name}\", \"{target}\"").unwrap();
    }
    out.asm
        .push_str(".section .note.GNU-stack,\"\",@progbits\n");
    match out.unsupported {
        Some(e) => Err(e),
        None => Ok(out.asm),
    }
}

struct Emitter {
    unsupported: Option<String>,
    optimize: bool,
    disabled: crate::ssa::Disabled,
    spill_slots: Vec<usize>,
    // Frame slots of spilled SSA values, apart from expression-region spills,
    // because opaque code inside a function may run region code.
    ssa_slots: Vec<usize>,
    external_alloca: bool,
    sret: usize,
    frame: usize,
    asm: String,
    labels: usize,
    pushed: usize,
    result: Type,
}

impl Emitter {
    fn line(&mut self, s: &str) {
        writeln!(self.asm, "  {s}").unwrap();
    }
    fn label(&mut self) -> usize {
        self.labels += 1;
        self.labels
    }
    fn mark(&mut self, n: usize) {
        writeln!(self.asm, ".L{n}:").unwrap();
    }
    fn jump(&mut self, op: &str, n: usize) {
        writeln!(self.asm, "  {op} .L{n}").unwrap();
    }
    fn push(&mut self) {
        self.line("push rax");
        self.pushed += 1;
    }
    fn pop(&mut self, reg: &str) {
        writeln!(self.asm, "  pop {reg}").unwrap();
        self.pushed -= 1;
    }

    fn statement(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Jump(id) => writeln!(self.asm, "  jmp .Lstmt{id}").unwrap(),
            Stmt::IndirectJump(target) => {
                self.expr(target);
                self.line("jmp rax");
            }
            Stmt::Label(id, body) => {
                writeln!(self.asm, ".Lstmt{id}:").unwrap();
                self.statement(body);
            }
            Stmt::Switch {
                value,
                cases,
                default,
                end,
                body,
            } => {
                self.expr(value);
                for (n, id) in cases {
                    writeln!(
                        self.asm,
                        "  mov rcx, 0x{n:x}\n  cmp rax, rcx\n  je .Lstmt{id}"
                    )
                    .unwrap();
                }
                writeln!(self.asm, "  jmp .Lstmt{}", default.unwrap_or(*end)).unwrap();
                self.statement(body);
                writeln!(self.asm, ".Lstmt{end}:").unwrap();
            }
            Stmt::Block(items) => {
                for item in items {
                    self.statement(item);
                }
            }
            Stmt::Eval(expr) => self.expr(expr),
            Stmt::Initialize(var, entries) => self.initialize(var, entries),
            Stmt::Return(expr) => {
                if let Some(value) = expr {
                    self.expr(value);
                }
                self.convert(&self.result.clone());
                if matches!(self.result.bare(), Type::Record(_)) {
                    self.return_record();
                }
                if matches!(self.result.bare(), Type::Float(Float::Extended)) {
                    self.line("fld TBYTE PTR [rax]");
                } else if matches!(self.result.bare(), Type::Float(_)) {
                    self.line("movq xmm0, rax");
                }
                self.line("leave\n  ret");
            }
            Stmt::If(cond, yes, no) => {
                let other = self.label();
                self.test(cond);
                self.jump("jz", other);
                self.statement(yes);
                if let Some(no) = no {
                    let end = self.label();
                    self.jump("jmp", end);
                    self.mark(other);
                    self.statement(no);
                    self.mark(end);
                } else {
                    self.mark(other);
                }
            }
            Stmt::Loop {
                end,
                next,
                init,
                cond,
                step,
                body,
                post,
            } => {
                let top = self.label();
                let test = self.label();
                if let Some(init) = init {
                    self.statement(init);
                }
                if !post {
                    self.jump("jmp", test);
                }
                self.mark(top);
                self.statement(body);
                writeln!(self.asm, ".Lstmt{next}:").unwrap();
                if let Some(step) = step {
                    self.expr(step);
                }
                self.mark(test);
                if let Some(cond) = cond {
                    self.test(cond);
                    self.jump("jnz", top);
                } else {
                    self.jump("jmp", top);
                }
                writeln!(self.asm, ".Lstmt{end}:").unwrap();
            }
        }
    }

    fn test(&mut self, expr: &Expr) {
        self.expr(expr);
        if let Type::Float(f) = expr.ty().bare() {
            self.float_truth(*f);
        } else {
            self.line("test rax, rax");
        }
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(16) {
            let values = chunk
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(",");
            writeln!(self.asm, "  .byte {values}").unwrap();
        }
    }

    fn initialize(&mut self, var: &crate::ast::Local, entries: &[crate::parser::InitialValue]) {
        if matches!(var.ty.bare(), Type::Array(..) | Type::Record(_)) {
            writeln!(
                self.asm,
                "  lea rdi, [rbp-{}]\n  xor eax, eax\n  mov ecx, {}\n  rep stosb",
                var.offset,
                var.ty.size()
            )
            .unwrap();
        }
        for entry in entries {
            self.expr(&entry.expr);
            writeln!(self.asm, "  lea r11, [rbp-{}]", var.offset - entry.offset).unwrap();
            self.store_field(&entry.ty, entry.bits);
        }
    }

    fn address(&mut self, expr: &Expr) {
        match expr {
            Expr::Local(var) => writeln!(self.asm, "  lea rax, [rbp-{}]", var.offset).unwrap(),
            Expr::Compound(var, entries) => {
                self.initialize(var, entries);
                writeln!(self.asm, "  lea rax, [rbp-{}]", var.offset).unwrap();
            }
            Expr::Global(name, _) | Expr::StaticLiteral(name, _) | Expr::Function(name, _) => {
                writeln!(
                    self.asm,
                    ".att_syntax prefix\n  movq {name}@GOTPCREL(%rip), %rax\n.intel_syntax noprefix"
                )
                .unwrap();
            }
            Expr::StringLiteral(bytes, _) => {
                let label = self.label();
                self.line(".pushsection .rodata\n  .balign 4");
                self.mark(label);
                self.bytes(bytes);
                self.line(".popsection");
                writeln!(self.asm, "  lea rax, [rip+.L{label}]").unwrap();
            }
            Expr::BitField(base, _) => self.address(base),
            Expr::Member(base, field) => {
                self.expr(base);
                writeln!(self.asm, "  add rax, {}", field.offset).unwrap();
            }
            Expr::Deref(addr, _) => self.expr(addr),
            _ => unreachable!("parser checked lvalue"),
        }
    }

    fn load(&mut self, ty: &Type) {
        let instruction = match ty {
            Type::Enumeration(_, t) => {
                if let Some(inner) = t.get() {
                    self.load(inner);
                } else {
                    self.unsupported = Some("load of incomplete enumeration".into());
                }
                return;
            }
            Type::Qualified(t, _) => {
                self.load(t);
                return;
            }
            Type::Function(_) | Type::Array(..) | Type::Record(_) => return,
            Type::Float(Float::Single) => "mov eax, DWORD PTR [rax]",
            Type::Float(Float::Double) => "mov rax, QWORD PTR [rax]",
            Type::Float(Float::Extended) => {
                self.line("fld TBYTE PTR [rax]");
                self.spill_extended();
                return;
            }
            Type::Void => unreachable!("void object"),
            Type::Integer(i) => match (i.size(), i.unsigned) {
                (1, true) => "movzx eax, BYTE PTR [rax]",
                (1, false) => "movsx rax, BYTE PTR [rax]",
                (2, true) => "movzx eax, WORD PTR [rax]",
                (2, false) => "movsx rax, WORD PTR [rax]",
                (4, true) => "mov eax, DWORD PTR [rax]",
                (4, false) => "movsxd rax, DWORD PTR [rax]",
                (8, _) => "mov rax, QWORD PTR [rax]",
                _ => unreachable!(),
            },
            Type::Pointer(_) => "mov rax, QWORD PTR [rax]",
        };
        self.line(instruction);
    }

    // Every scalar expression leaves its sign- or zero-extended value in rax.
    fn convert(&mut self, ty: &Type) {
        let Type::Integer(i) = ty.bare() else {
            return;
        };
        if let Some(width) = i.precision {
            self.extend_field(ty, usize::from(width));
            return;
        }
        let instruction = match (i.rank, i.unsigned) {
            (Rank::Bool, _) => "test rax, rax\n  setne al\n  movzx eax, al",
            (Rank::Char, true) => "movzx eax, al",
            (Rank::Char, false) => "movsx rax, al",
            (Rank::Short, true) => "movzx eax, ax",
            (Rank::Short, false) => "movsx rax, ax",
            (Rank::Int, true) => "mov eax, eax",
            (Rank::Int, false) => "movsxd rax, eax",
            _ => return,
        };
        self.line(instruction);
    }

    fn store(&mut self, ty: &Type) {
        if matches!(ty.bare(), Type::Float(Float::Extended)) {
            self.line("fld TBYTE PTR [rax]\n  fstp TBYTE PTR [r11]");
            return;
        }
        if matches!(ty.bare(), Type::Record(_)) {
            self.line("mov rsi, rax\n  mov rdi, r11");
            writeln!(self.asm, "  mov ecx, {}", ty.size()).unwrap();
            self.line("rep movsb\n  mov rax, r11");
            return;
        }
        self.convert(ty);
        self.store_raw(ty);
    }
    fn store_raw(&mut self, ty: &Type) {
        self.line(match ty.size() {
            1 => "mov BYTE PTR [r11], al",
            2 => "mov WORD PTR [r11], ax",
            4 => "mov DWORD PTR [r11], eax",
            8 => "mov QWORD PTR [r11], rax",
            _ => unreachable!("invalid scalar store"),
        });
    }

    fn extend_field(&mut self, ty: &Type, width: usize) {
        if width == 64 {
            return;
        }
        let Type::Integer(i) = ty.bare() else {
            unreachable!()
        };
        let right = if i.unsigned { "shr" } else { "sar" };
        let shift = 64 - width;
        writeln!(self.asm, "  shl rax, {shift}\n  {right} rax, {shift}").unwrap();
    }

    // r11 points to the first byte containing the field. A packed field can
    // straddle an eightbyte or end immediately before an inaccessible page.
    fn read_field(&mut self, ty: &Type, b: crate::record::Bits) {
        self.line("xor eax, eax");
        for p in b.fragments() {
            writeln!(self.asm, "  movzx r10d, BYTE PTR [r11+{}]", p.byte).unwrap();
            if p.low != 0 {
                writeln!(self.asm, "  shr r10d, {}", p.low).unwrap();
            }
            if p.mask != 255 {
                writeln!(self.asm, "  and r10d, {}", p.mask).unwrap();
            }
            if p.source != 0 {
                writeln!(self.asm, "  shl r10, {}", p.source).unwrap();
            }
            self.line("or rax, r10");
        }
        self.extend_field(ty, b.width);
    }

    fn store_field(&mut self, ty: &Type, bits: Option<crate::record::Bits>) {
        let Some(b) = bits else {
            self.store(ty);
            return;
        };
        self.convert(ty);
        for p in b.fragments() {
            self.line("mov r10, rax");
            if p.source != 0 {
                writeln!(self.asm, "  shr r10, {}", p.source).unwrap();
            }
            if p.mask != 255 {
                let keep = 255 ^ (p.mask << p.low);
                writeln!(self.asm,"  and r10d, {}\n  shl r10d, {}\n  movzx r9d, BYTE PTR [r11+{}]\n  and r9d, {keep}\n  or r10d, r9d",p.mask,p.low,p.byte).unwrap();
            }
            writeln!(self.asm, "  mov BYTE PTR [r11+{}], r10b", p.byte).unwrap();
        }
        self.extend_field(ty, b.width);
    }
    fn integer_binary(&mut self, op: &str, unsigned: bool) {
        match op {
            "+" => self.line("add rax, rcx"),
            "-" => self.line("sub rax, rcx"),
            "*" => self.line("imul rax, rcx"),
            "/" | "%" => {
                self.line(if unsigned {
                    "xor edx, edx\n  div rcx"
                } else {
                    "cqo\n  idiv rcx"
                });
                if op == "%" {
                    self.line("mov rax, rdx");
                }
            }
            "&" => self.line("and rax, rcx"),
            "|" => self.line("or rax, rcx"),
            "^" => self.line("xor rax, rcx"),
            "<<" => self.line("shl rax, cl"),
            ">>" if unsigned => self.line("shr rax, cl"),
            ">>" => self.line("sar rax, cl"),
            cmp => {
                self.line("cmp rax, rcx");
                let flag = match cmp {
                    "<" if unsigned => "b",
                    "<=" if unsigned => "be",
                    ">" if unsigned => "a",
                    ">=" if unsigned => "ae",
                    "==" => "e",
                    "!=" => "ne",
                    "<" => "l",
                    "<=" => "le",
                    ">" => "g",
                    ">=" => "ge",
                    _ => unreachable!(),
                };
                writeln!(self.asm, "  set{flag} al\n  movzx eax, al").unwrap();
            }
        }
    }

    fn alloca(&mut self, size: &Expr) {
        self.expr(size);
        self.line("add rax, 15\n  and rax, -16\n  mov rsi, rsp\n  sub rsp, rax");
        // Move live expression operands and outgoing arguments below the allocation.
        // Rounding the allocation preserves the call-site alignment.
        if self.pushed != 0 {
            writeln!(
                self.asm,
                "  mov rdi, rsp\n  mov ecx, {}\n  rep movsq",
                self.pushed
            )
            .unwrap();
        }
        writeln!(self.asm, "  lea rax, [rsp+{}]", self.pushed * 8).unwrap();
    }

    fn expr(&mut self, expr: &Expr) {
        if self.optimize
            && let Some(region) = crate::ir::Region::from_expr(expr)
        {
            self.region(&region.optimize());
            return;
        }
        match expr {
            Expr::LabelAddress(id) => writeln!(self.asm, "  lea rax, [rip+.Lstmt{id}]").unwrap(),
            Expr::StackSave => self.line("mov rax, rsp"),
            Expr::StackRestore(saved) => {
                self.expr(saved);
                self.line("mov rsp, rax");
            }
            Expr::Alloca(size) => self.alloca(size),
            Expr::Statements(body, result) => {
                for stmt in body {
                    self.statement(stmt);
                }
                if let Some(value) = result {
                    self.expr(value);
                }
            }
            Expr::VaStart(ap, named) => {
                self.expr(ap);
                let locations = abi::Arguments::named(&self.result, named.iter().cloned());
                writeln!(
                    self.asm,
                    "  mov DWORD PTR [rax], {}\n  mov DWORD PTR [rax+4], {}",
                    locations.gp * 8,
                    48 + locations.sse * 16
                )
                .unwrap();
                writeln!(
                    self.asm,
                    "  lea rcx, [rbp+{}]\n  mov [rax+8], rcx",
                    16 + locations.stack * 8
                )
                .unwrap();
                self.line("lea rcx, [rbp-176]\n  mov [rax+16], rcx");
            }
            Expr::VaEnd(ap) => self.expr(ap),
            Expr::VaCopy(dest, src) => {
                self.expr(dest);
                self.push();
                self.expr(src);
                self.pop("rdi");
                self.line("mov rsi, rax\n  mov ecx, 24\n  rep movsb");
            }
            Expr::VaArg(ap, ty) => {
                self.expr(ap);
                if matches!(ty.bare(), Type::Record(_)) {
                    self.va_record(ty);
                    return;
                }
                if matches!(ty.bare(), Type::Float(Float::Extended)) {
                    self.line("mov rcx, [rax+8]\n  add rcx, 15\n  and rcx, -16\n  lea rdx, [rcx+16]\n  mov [rax+8], rdx\n  mov rax, rcx");
                    self.load(ty);
                    return;
                }
                let overflow = self.label();
                let ready = self.label();
                let (offset, limit, stride) = if matches!(ty.bare(), Type::Float(_)) {
                    (4, 176, 16)
                } else {
                    (0, 48, 8)
                };
                writeln!(
                    self.asm,
                    "  mov r11, rax\n  mov ecx, [r11+{offset}]\n  cmp ecx, {limit}"
                )
                .unwrap();
                self.jump("jae", overflow);
                writeln!(
                    self.asm,
                    "  mov rax, [r11+16]\n  add rax, rcx\n  add DWORD PTR [r11+{offset}], {stride}"
                )
                .unwrap();
                self.jump("jmp", ready);
                self.mark(overflow);
                self.line("mov rax, [r11+8]\n  add QWORD PTR [r11+8], 8");
                self.mark(ready);
                self.load(ty);
            }
            Expr::Quad(..) => unreachable!("binary128 literal in x86 unit"),
            Expr::Extended(exp, mant) => {
                let l = self.label();
                self.line(".pushsection .rodata\n  .balign 16");
                self.mark(l);
                writeln!(self.asm,"  .quad 0x{mant:x}\n  .short {exp}\n  .zero 6\n  .popsection\n  lea rax, [rip+.L{l}]").unwrap();
            }
            Expr::Int(n, _) | Expr::Float(n, _) => {
                writeln!(self.asm, "  mov rax, 0x{n:x}").unwrap()
            }
            Expr::BitField(base, b) => {
                self.address(base);
                self.line("mov r11, rax");
                self.read_field(&base.ty(), *b);
            }
            Expr::Cast(arg, ty) => {
                self.expr(arg);
                self.scalar_cast(&arg.ty().decay(), ty);
            }
            Expr::Local(_)
            | Expr::Compound(..)
            | Expr::StaticLiteral(..)
            | Expr::Member(..)
            | Expr::Deref(..)
            | Expr::Global(..)
            | Expr::StringLiteral(..) => {
                self.address(expr);
                self.load(&expr.ty());
            }
            Expr::Function(..) => self.address(expr),
            Expr::Address(target) => self.address(target),
            Expr::Comma(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Distance(a, b, stride) => {
                self.expr(a);
                self.push();
                self.expr(b);
                self.line("mov rcx, rax");
                self.pop("rax");
                writeln!(
                    self.asm,
                    "  sub rax, rcx\n  mov rcx, {stride}\n  cqo\n  idiv rcx"
                )
                .unwrap();
            }
            Expr::Conditional(cond, yes, no, _) => {
                let other = self.label();
                let end = self.label();
                self.test(cond);
                self.jump("jz", other);
                self.expr(yes);
                self.jump("jmp", end);
                self.mark(other);
                self.expr(no);
                self.mark(end);
            }
            Expr::Assign(target, rhs) => {
                self.address(target);
                self.push();
                self.expr(rhs);
                self.pop("r11");
                self.store_field(&target.ty(), target.bits());
            }
            Expr::Update {
                target,
                increment,
                post,
            } => {
                let ty = target.ty();
                self.address(target);
                self.line("mov r11, rax");
                if let Some(b) = target.bits() {
                    self.read_field(&ty, b);
                } else {
                    self.load(&ty);
                }
                if *post {
                    self.line("mov rdx, rax");
                }
                let op = if *increment { "add" } else { "sub" };
                if matches!(ty.bare(), Type::Float(Float::Extended)) {
                    self.line("fld TBYTE PTR [rax]\n  fld1");
                    self.line(if *increment {
                        "faddp st(1), st(0)"
                    } else {
                        "fsubp st(1), st(0)"
                    });
                    self.spill_extended();
                } else if let Type::Float(f) = ty.bare() {
                    let one = if *f == Float::Single {
                        1.0f32.to_bits() as u64
                    } else {
                        1.0f64.to_bits()
                    };
                    writeln!(self.asm, "  mov rcx, 0x{one:x}").unwrap();
                    self.float_binary(if *increment { "+" } else { "-" }, *f);
                } else if let Type::Pointer(elem) = ty.bare() {
                    writeln!(self.asm, "  {op} rax, {}", elem.size()).unwrap();
                } else {
                    writeln!(self.asm, "  {op} rax, 1").unwrap();
                }
                self.store_field(&ty, target.bits());
                if *post {
                    self.line("mov rax, rdx");
                }
            }
            Expr::Offset {
                base,
                index,
                subtract,
            } => {
                self.expr(base);
                self.push();
                self.expr(index);
                self.line("mov rcx, rax");
                let Type::Pointer(element) = base.ty().decay() else {
                    unreachable!()
                };
                writeln!(self.asm, "  imul rcx, {}", element.size()).unwrap();
                self.pop("rax");
                self.line(if *subtract {
                    "sub rax, rcx"
                } else {
                    "add rax, rcx"
                });
            }
            Expr::Unary(op, arg) => {
                if op == "!" {
                    self.test(arg);
                    self.line("sete al\n  movzx eax, al");
                    return;
                }
                self.expr(arg);
                match op.as_str() {
                    "-" if matches!(arg.ty().bare(), Type::Float(Float::Extended)) => {
                        self.line("fld TBYTE PTR [rax]\n  fchs");
                        self.spill_extended();
                    }
                    "-" if matches!(arg.ty().bare(), Type::Float(Float::Single)) => {
                        self.line("btc eax, 31")
                    }
                    "-" if matches!(arg.ty().bare(), Type::Float(Float::Double)) => {
                        self.line("btc rax, 63")
                    }
                    "-" => self.line("neg rax"),
                    "~" => self.line("not rax"),
                    "+" => (),
                    _ => unreachable!(),
                }
                self.convert(&expr.ty());
            }
            Expr::Binary(op, lhs, rhs) if matches!(op.as_str(), "&&" | "||") => {
                let end = self.label();
                self.test(lhs);
                self.jump(if op == "&&" { "jz" } else { "jnz" }, end);
                self.test(rhs);
                self.mark(end);
                self.line("setne al\n  movzx eax, al");
            }
            Expr::Binary(op, lhs, rhs) => {
                self.expr(lhs);
                self.push();
                self.expr(rhs);
                self.line("mov rcx, rax");
                self.pop("rax");
                if let Type::Float(f) = lhs.ty().bare() {
                    self.float_binary(op, *f);
                    return;
                }
                let unsigned = matches!(lhs.ty().decay(),Type::Integer(i) if i.unsigned)
                    || matches!(lhs.ty().decay(), Type::Pointer(_))
                    || matches!(rhs.ty().decay(), Type::Pointer(_));
                self.integer_binary(op, unsigned);
                self.convert(&expr.ty());
            }
            Expr::Call(callee, args, result, dest) => {
                self.call(callee, args, result, dest.as_ref())
            }
        }
    }
}
