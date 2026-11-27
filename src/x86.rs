use crate::ast::{Expr, Type};
use crate::integer::{Integer, Rank};
use crate::parser::{Stmt, Unit};
use std::fmt::Write;

const ARGUMENTS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];

pub fn emit(unit: &Unit) -> String {
    let mut out = Emitter {
        asm: ".intel_syntax noprefix\n.text\n".into(),
        labels: 0,
        pushed: 0,
        result: Type::Integer(Integer::INT),
    };
    for (name, obj) in &unit.globals {
        if !obj.defined {
            continue;
        }
        let section = if obj
            .value
            .as_ref()
            .is_none_or(|items| items.iter().all(|d| d.bits == 0))
        {
            ".bss"
        } else {
            ".data"
        };
        let linkage = if obj.internal { ".local" } else { ".globl" };
        writeln!(out.asm,".att_syntax prefix\n{section}\n{linkage} {name}\n.type {name}, @object\n.balign {}\n{name}:",obj.ty.align()).unwrap();
        let mut cursor = 0;
        for data in obj.value.iter().flatten().filter(|d| d.bits != 0) {
            if data.offset > cursor {
                writeln!(out.asm, "  .zero {}", data.offset - cursor).unwrap();
            }
            let directive = match data.width {
                1 => ".byte",
                2 => ".short",
                4 => ".long",
                8 => ".quad",
                _ => unreachable!(),
            };
            writeln!(
                out.asm,
                "  {directive} 0x{:x}",
                data.bits & (u64::MAX >> (64 - data.width * 8))
            )
            .unwrap();
            cursor = data.offset + data.width;
        }
        if obj.ty.size() > cursor {
            writeln!(out.asm, "  .zero {}", obj.ty.size() - cursor).unwrap();
        }
        writeln!(out.asm, ".size {name}, .-{name}").unwrap();
    }
    out.asm.push_str(".text\n.intel_syntax noprefix\n");
    for f in &unit.functions {
        out.result = f.result.clone();
        let linkage = if f.internal { ".local" } else { ".globl" };
        writeln!(
            out.asm,
            "{linkage} \"{0}\"\n.type \"{0}\", @function\n\"{0}\":",
            f.name
        )
        .unwrap();
        out.line("push rbp\n  mov rbp, rsp");
        let frame = f.frame_size.next_multiple_of(16);
        if frame != 0 {
            writeln!(out.asm, "  sub rsp, {frame}").unwrap();
        }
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
        for (i, local) in f.params.iter().enumerate() {
            if let Some(reg) = ARGUMENTS.get(i) {
                writeln!(out.asm, "  mov rax, {reg}").unwrap();
            } else {
                writeln!(
                    out.asm,
                    "  mov rax, QWORD PTR [rbp+{}]",
                    16 + 8 * (i - ARGUMENTS.len())
                )
                .unwrap();
            }
            if matches!(local.ty,Type::Integer(i) if i.rank==Rank::Bool) {
                out.line("movzx eax, al");
            }
            writeln!(out.asm, "  lea r11, [rbp-{}]", local.offset).unwrap();
            out.store(&local.ty);
        }
        out.statement(&f.body);
        out.line("xor eax, eax\n  leave\n  ret");
        writeln!(
            out.asm,
            ".att_syntax prefix\n.size {0}, .-{0}\n.intel_syntax noprefix",
            f.name
        )
        .unwrap();
    }
    out.asm
        .push_str(".section .note.GNU-stack,\"\",@progbits\n");
    out.asm
}

struct Emitter {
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
            Stmt::Block(items) => {
                for item in items {
                    self.statement(item);
                }
            }
            Stmt::Eval(expr) => self.expr(expr),
            Stmt::Initialize(var, entries) => {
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
                    self.store(&entry.ty);
                }
            }
            Stmt::Return(expr) => {
                if let Some(value) = expr {
                    self.expr(value);
                }
                self.convert(&self.result.clone());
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
                init,
                cond,
                step,
                body,
                post,
            } => {
                let top = self.label();
                let test = self.label();
                if let Some(init) = init {
                    self.expr(init);
                }
                if !post {
                    self.jump("jmp", test);
                }
                self.mark(top);
                self.statement(body);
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
            }
        }
    }

    fn test(&mut self, expr: &Expr) {
        self.expr(expr);
        self.line("test rax, rax");
    }

    fn address(&mut self, expr: &Expr) {
        match expr {
            Expr::Local(var) => writeln!(self.asm, "  lea rax, [rbp-{}]", var.offset).unwrap(),
            Expr::Global(name, _) | Expr::Function(name, _) => {
                writeln!(
                    self.asm,
                    ".att_syntax prefix\n  movq {name}@GOTPCREL(%rip), %rax\n.intel_syntax noprefix"
                )
                .unwrap();
            }
            Expr::StringLiteral(bytes) => {
                let label = self.label();
                self.line(".pushsection .rodata");
                self.mark(label);
                for chunk in bytes.chunks(16) {
                    let values = chunk
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    writeln!(self.asm, "  .byte {values}").unwrap();
                }
                self.line(".popsection");
                writeln!(self.asm, "  lea rax, [rip+.L{label}]").unwrap();
            }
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
            Type::Qualified(t, _) => {
                self.load(t);
                return;
            }
            Type::Function(_) | Type::Array(..) | Type::Record(_) => return,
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
        if matches!(ty.bare(), Type::Record(_)) {
            self.line("mov rsi, rax\n  mov rdi, r11");
            writeln!(self.asm, "  mov ecx, {}", ty.size()).unwrap();
            self.line("rep movsb\n  mov rax, r11");
            return;
        }
        self.convert(ty);
        self.line(match ty.size() {
            1 => "mov BYTE PTR [r11], al",
            2 => "mov WORD PTR [r11], ax",
            4 => "mov DWORD PTR [r11], eax",
            8 => "mov QWORD PTR [r11], rax",
            _ => unreachable!("invalid scalar store"),
        });
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::VaStart(ap, named) => {
                self.expr(ap);
                writeln!(
                    self.asm,
                    "  mov DWORD PTR [rax], {}\n  mov DWORD PTR [rax+4], 48",
                    8 * (*named).min(6)
                )
                .unwrap();
                writeln!(
                    self.asm,
                    "  lea rcx, [rbp+{}]\n  mov [rax+8], rcx",
                    16 + 8 * named.saturating_sub(6)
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
                let overflow = self.label();
                let ready = self.label();
                self.line("mov r11, rax\n  mov ecx, [r11]\n  cmp ecx, 48");
                self.jump("jae", overflow);
                self.line("mov rax, [r11+16]\n  add rax, rcx\n  add DWORD PTR [r11], 8");
                self.jump("jmp", ready);
                self.mark(overflow);
                self.line("mov rax, [r11+8]\n  add QWORD PTR [r11+8], 8");
                self.mark(ready);
                self.load(ty);
            }
            Expr::Int(n, _) => writeln!(self.asm, "  mov rax, 0x{n:x}").unwrap(),
            Expr::Cast(arg, ty) => {
                self.expr(arg);
                self.convert(ty);
            }
            Expr::Local(_)
            | Expr::Member(..)
            | Expr::Deref(..)
            | Expr::Global(..)
            | Expr::StringLiteral(..) => {
                self.address(expr);
                self.load(&expr.ty());
            }
            Expr::Function(..) => self.address(expr),
            Expr::Address(target) => self.address(target),
            Expr::Assign(target, rhs) => {
                self.address(target);
                self.push();
                self.expr(rhs);
                self.pop("r11");
                self.store(&target.ty());
            }
            Expr::Update {
                target,
                increment,
                post,
            } => {
                let ty = target.ty();
                self.address(target);
                self.line("mov r11, rax");
                self.load(&ty);
                if *post {
                    self.line("mov rdx, rax");
                }
                let op = if *increment { "add" } else { "sub" };
                if let Type::Pointer(elem) = &ty {
                    writeln!(self.asm, "  {op} rax, {}", elem.size()).unwrap();
                } else {
                    writeln!(self.asm, "  {op} rax, 1").unwrap();
                }
                self.store(&ty);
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
                let unsigned = matches!(lhs.ty().decay(),Type::Integer(i) if i.unsigned)
                    || matches!(lhs.ty().decay(), Type::Pointer(_))
                    || matches!(rhs.ty().decay(), Type::Pointer(_));
                match op.as_str() {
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
                self.convert(&expr.ty());
            }
            Expr::Call(callee, args, result) => {
                let start = self.pushed;
                let direct = if let Expr::Function(name, _) = callee.as_ref() {
                    Some(name)
                } else {
                    None
                };
                if direct.is_none() {
                    self.expr(callee);
                    self.push();
                }
                let stack = args.len().saturating_sub(ARGUMENTS.len());
                let pad = (self.pushed + stack) % 2;
                if pad != 0 {
                    self.line("sub rsp, 8");
                    self.pushed += 1;
                }
                for (arg, ty) in args.iter().rev() {
                    self.expr(arg);
                    self.convert(ty);
                    self.push();
                }
                for reg in ARGUMENTS.iter().take(args.len()) {
                    self.pop(reg);
                }
                // SysV variadic calls carry the number of vector arguments in al.
                self.line("xor eax, eax");
                if let Some(name) = direct {
                    writeln!(
                        self.asm,
                        ".att_syntax prefix\n  call {name}\n.intel_syntax noprefix"
                    )
                    .unwrap();
                } else {
                    writeln!(self.asm, "  call QWORD PTR [rsp+{}]", (stack + pad) * 8).unwrap();
                }
                if self.pushed != start {
                    writeln!(self.asm, "  add rsp, {}", (self.pushed - start) * 8).unwrap();
                    self.pushed = start;
                }
                if matches!(result,Type::Integer(i) if i.rank==Rank::Bool) {
                    self.line("movzx eax, al");
                }
                self.convert(result);
            }
        }
    }
}
