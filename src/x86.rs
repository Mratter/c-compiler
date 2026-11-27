use crate::ast::{Expr, Type};
use crate::parser::{Stmt, Unit};
use std::fmt::Write;

const ARGUMENTS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];

pub fn emit(unit: &Unit) -> String {
    let mut out = Emitter {
        asm: ".intel_syntax noprefix\n.text\n".into(),
        labels: 0,
        pushed: 0,
        result: Type::Int,
    };
    for (name, obj) in &unit.globals {
        if !obj.defined {
            continue;
        }
        let section = if obj.value.unwrap_or(0) == 0 {
            ".bss"
        } else {
            ".data"
        };
        let linkage = if obj.internal { ".local" } else { ".globl" };
        writeln!(out.asm,".att_syntax prefix\n{section}\n{linkage} {name}\n.type {name}, @object\n.balign {}\n{name}:",obj.ty.align()).unwrap();
        match (&obj.ty, obj.value) {
            (Type::Int, Some(v)) => writeln!(out.asm, "  .long {v}").unwrap(),
            (Type::Char, Some(v)) => writeln!(out.asm, "  .byte {}", v as i8).unwrap(),
            _ => writeln!(out.asm, "  .zero {}", obj.ty.size()).unwrap(),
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
        for (local, reg) in f.params.iter().zip(ARGUMENTS) {
            writeln!(
                out.asm,
                "  mov rax, {reg}\n  lea r11, [rbp-{}]",
                local.offset
            )
            .unwrap();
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
            Stmt::Return(expr) => {
                if let Some(value) = expr {
                    self.expr(value);
                }
                if self.result == Type::Char {
                    self.line("movsx eax, al");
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
        self.line(if matches!(expr.ty().decay(), Type::Pointer(_)) {
            "test rax, rax"
        } else {
            "test eax, eax"
        });
    }

    fn address(&mut self, expr: &Expr) {
        match expr {
            Expr::Local(var) => writeln!(self.asm, "  lea rax, [rbp-{}]", var.offset).unwrap(),
            Expr::Global(name, _) => {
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
            Expr::Deref(addr, _) => self.expr(addr),
            _ => unreachable!("parser checked lvalue"),
        }
    }

    fn load(&mut self, ty: &Type) {
        match ty {
            Type::Int => self.line("mov eax, DWORD PTR [rax]"),
            Type::Char => self.line("movsx eax, BYTE PTR [rax]"),
            Type::Pointer(_) => self.line("mov rax, QWORD PTR [rax]"),
            Type::Void => unreachable!("void object"),
            Type::Array(..) => (),
        }
    }

    fn store(&mut self, ty: &Type) {
        self.line(match ty {
            Type::Int => "mov DWORD PTR [r11], eax",
            Type::Char => "mov BYTE PTR [r11], al\n  movsx eax, al",
            Type::Pointer(_) => "mov QWORD PTR [r11], rax",
            Type::Void | Type::Array(..) => unreachable!("invalid assignment"),
        });
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int(n) => writeln!(self.asm, "  mov eax, {n}").unwrap(),
            Expr::Local(_) | Expr::Deref(..) | Expr::Global(..) | Expr::StringLiteral(..) => {
                self.address(expr);
                self.load(&expr.ty());
            }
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
                    writeln!(self.asm, "  {op} eax, 1").unwrap();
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
                self.line("movsxd rcx, eax");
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
                    "-" => self.line("neg eax"),
                    "~" => self.line("not eax"),
                    "+" => (),
                    _ => unreachable!(),
                }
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
                match op.as_str() {
                    "+" => self.line("add eax, ecx"),
                    "-" => self.line("sub eax, ecx"),
                    "*" => self.line("imul eax, ecx"),
                    "/" => self.line("cdq\n  idiv ecx"),
                    "%" => self.line("cdq\n  idiv ecx\n  mov eax, edx"),
                    "&" => self.line("and eax, ecx"),
                    "|" => self.line("or eax, ecx"),
                    "^" => self.line("xor eax, ecx"),
                    "<<" => self.line("sal eax, cl"),
                    ">>" => self.line("sar eax, cl"),
                    cmp => {
                        let pointer = matches!(lhs.ty().decay(), Type::Pointer(_))
                            || matches!(rhs.ty().decay(), Type::Pointer(_));
                        self.line(if pointer {
                            "cmp rax, rcx"
                        } else {
                            "cmp eax, ecx"
                        });
                        let flag = match cmp {
                            "<" if pointer => "b",
                            "<=" if pointer => "be",
                            ">" if pointer => "a",
                            ">=" if pointer => "ae",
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
            Expr::Call(name, args, result) => {
                for (arg, ty) in args {
                    self.expr(arg);
                    if *ty == Type::Char {
                        self.line("movsx eax, al");
                    }
                    self.push();
                }
                for reg in ARGUMENTS.iter().take(args.len()).rev() {
                    self.pop(reg);
                }
                let pad = !self.pushed.is_multiple_of(2);
                if pad {
                    self.line("sub rsp, 8");
                }
                // AT&T operand syntax disambiguates function names that resemble registers.
                writeln!(
                    self.asm,
                    ".att_syntax prefix\n  call {name}\n.intel_syntax noprefix"
                )
                .unwrap();
                if pad {
                    self.line("add rsp, 8");
                }
                if *result == Type::Char {
                    self.line("movsx eax, al");
                }
            }
        }
    }
}
