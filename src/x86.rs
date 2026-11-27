use crate::parser::{Expr, Function, Stmt};
use std::fmt::Write;

const ARGUMENTS: [&str; 6] = ["edi", "esi", "edx", "ecx", "r8d", "r9d"];

pub fn emit(functions: &[Function]) -> String {
    let mut out = Emitter {
        asm: ".intel_syntax noprefix\n.text\n".into(),
        labels: 0,
        pushed: 0,
    };
    for f in functions {
        writeln!(
            out.asm,
            ".globl \"{0}\"\n.type \"{0}\", @function\n\"{0}\":",
            f.name
        )
        .unwrap();
        out.line("push rbp\n  mov rbp, rsp");
        let frame = (f.slots * 4).next_multiple_of(16);
        if frame != 0 {
            writeln!(out.asm, "  sub rsp, {frame}").unwrap();
        }
        for (slot, reg) in ARGUMENTS.iter().enumerate().take(f.params) {
            writeln!(out.asm, "  mov DWORD PTR [rbp-{}], {reg}", offset(slot)).unwrap();
        }
        out.statement(&f.body);
        out.line("xor eax, eax\n  leave\n  ret");
        writeln!(out.asm, ".size \"{0}\", .-\"{0}\"", f.name).unwrap();
    }
    out.asm
        .push_str(".section .note.GNU-stack,\"\",@progbits\n");
    out.asm
}

fn offset(slot: usize) -> usize {
    (slot + 1) * 4
}

struct Emitter {
    asm: String,
    labels: usize,
    pushed: usize,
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
                self.expr(expr);
                self.line("leave\n  ret");
            }
            Stmt::If(cond, yes, no) => {
                let other = self.label();
                self.expr(cond);
                self.line("test eax, eax");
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
                    self.expr(cond);
                    self.line("test eax, eax");
                    self.jump("jnz", top);
                } else {
                    self.jump("jmp", top);
                }
            }
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int(n) => writeln!(self.asm, "  mov eax, {n}").unwrap(),
            Expr::Local(slot) => {
                writeln!(self.asm, "  mov eax, DWORD PTR [rbp-{}]", offset(*slot)).unwrap()
            }
            Expr::Assign(slot, rhs) => {
                self.expr(rhs);
                writeln!(self.asm, "  mov DWORD PTR [rbp-{}], eax", offset(*slot)).unwrap();
            }
            Expr::Unary(op, arg) => {
                self.expr(arg);
                match op.as_str() {
                    "-" => self.line("neg eax"),
                    "~" => self.line("not eax"),
                    "!" => self.line("test eax, eax\n  sete al\n  movzx eax, al"),
                    "+" => (),
                    _ => unreachable!(),
                }
            }
            Expr::Binary(op, lhs, rhs) if matches!(op.as_str(), "&&" | "||") => {
                let end = self.label();
                self.expr(lhs);
                self.line("test eax, eax");
                self.jump(if op == "&&" { "jz" } else { "jnz" }, end);
                self.expr(rhs);
                self.mark(end);
                self.line("test eax, eax\n  setne al\n  movzx eax, al");
            }
            Expr::Binary(op, lhs, rhs) => {
                self.expr(lhs);
                self.push();
                self.expr(rhs);
                self.line("mov ecx, eax");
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
                        let flag = match cmp {
                            "==" => "e",
                            "!=" => "ne",
                            "<" => "l",
                            "<=" => "le",
                            ">" => "g",
                            ">=" => "ge",
                            _ => unreachable!(),
                        };
                        writeln!(self.asm, "  cmp eax, ecx\n  set{flag} al\n  movzx eax, al")
                            .unwrap();
                    }
                }
            }
            Expr::Call(name, args) => {
                for arg in args {
                    self.expr(arg);
                    self.push();
                }
                for reg in ["rdi", "rsi", "rdx", "rcx", "r8", "r9"]
                    .iter()
                    .take(args.len())
                    .rev()
                {
                    self.pop(reg);
                }
                let pad = self.pushed % 2 != 0;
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
            }
        }
    }
}
