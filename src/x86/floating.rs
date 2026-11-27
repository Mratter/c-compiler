use super::*;

impl Emitter {
    pub(super) fn spill_extended(&mut self) {
        self.frame = self.frame.next_multiple_of(16) + 16;
        writeln!(
            self.asm,
            "  lea rax, [rbp-{}]\n  fstp TBYTE PTR [rax]",
            self.frame
        )
        .unwrap();
    }
    pub(super) fn float_binary(&mut self, op: &str, f: Float) {
        let arithmetic = matches!(op, "+" | "-" | "*" | "/");
        if f == Float::Extended {
            if arithmetic {
                self.line("fld TBYTE PTR [rax]\n  fld TBYTE PTR [rcx]");
                let ins = match op {
                    "+" => "faddp",
                    "-" => "fsubp",
                    "*" => "fmulp",
                    "/" => "fdivp",
                    _ => unreachable!(),
                };
                writeln!(self.asm, "  {ins} st(1), st(0)").unwrap();
                self.spill_extended();
            } else {
                self.line("fld TBYTE PTR [rcx]\n  fld TBYTE PTR [rax]\n  fucomip st(0), st(1)\n  fstp st(0)");
            }
        } else {
            self.line("movq xmm0, rax\n  movq xmm1, rcx");
            let suffix = f.suffix();
            if arithmetic {
                let inst = match op {
                    "+" => "add",
                    "-" => "sub",
                    "*" => "mul",
                    "/" => "div",
                    _ => unreachable!(),
                };
                writeln!(self.asm, "  {inst}{suffix} xmm0, xmm1").unwrap();
                self.line("movq rax, xmm0");
            } else {
                writeln!(self.asm, "  ucomi{suffix} xmm0, xmm1").unwrap();
            }
        }
        if !arithmetic {
            let flag = match op {
                "==" => "e",
                "!=" => "ne",
                "<" => "b",
                "<=" => "be",
                ">" => "a",
                ">=" => "ae",
                _ => unreachable!(),
            };
            writeln!(self.asm, "  set{flag} al").unwrap();
            match op {
                "!=" => self.line("setp dl\n  or al, dl"),
                "==" | "<" | "<=" => self.line("setnp dl\n  and al, dl"),
                _ => (),
            }
            self.line("movzx eax, al");
        }
    }

    pub(super) fn scalar_cast(&mut self, from: &Type, to: &Type) {
        match (from.bare(), to.bare()) {
            (Type::Float(Float::Extended), Type::Float(Float::Extended)) => (),
            (Type::Float(Float::Extended), Type::Float(f)) => {
                self.line("fld TBYTE PTR [rax]");
                self.line(if *f == Float::Single {
                    "fstp DWORD PTR [rsp-8]\n  mov eax, [rsp-8]"
                } else {
                    "fstp QWORD PTR [rsp-8]\n  mov rax, [rsp-8]"
                });
            }
            (Type::Float(f), Type::Float(Float::Extended)) => {
                self.line("mov [rsp-8], rax");
                self.line(if *f == Float::Single {
                    "fld DWORD PTR [rsp-8]"
                } else {
                    "fld QWORD PTR [rsp-8]"
                });
                self.spill_extended();
            }
            (Type::Integer(i), Type::Float(Float::Extended)) => {
                self.line("mov [rsp-8], rax\n  fild QWORD PTR [rsp-8]");
                if i.unsigned && i.size() == 8 {
                    let done = self.label();
                    self.line("test rax, rax");
                    self.jump("jns", done);
                    self.line(
                        "mov rax, 0x43f0000000000000\n  mov [rsp-8], rax\n  fadd QWORD PTR [rsp-8]",
                    );
                    self.mark(done);
                }
                self.spill_extended();
            }
            (Type::Float(Float::Extended), Type::Integer(i)) => {
                if i.rank == Rank::Bool {
                    self.float_truth(Float::Extended);
                    self.line("setne al\n  movzx eax, al");
                    return;
                }
                self.line("fld TBYTE PTR [rax]");
                // Set the x87 rounding direction to truncation and restore the caller's mode.
                self.line("fnstcw [rsp-12]\n  movzx ecx, WORD PTR [rsp-12]\n  or ecx, 0xc00\n  mov [rsp-10], cx\n  fldcw [rsp-10]");
                if i.unsigned && i.size() == 8 {
                    self.line("mov rax, 0x43e0000000000000\n  mov [rsp-8], rax\n  fld QWORD PTR [rsp-8]\n  fucomip st(0), st(1)");
                    let low = self.label();
                    let done = self.label();
                    self.jump("ja", low);
                    self.line("fsub QWORD PTR [rsp-8]\n  fistp QWORD PTR [rsp-8]\n  btc QWORD PTR [rsp-8], 63");
                    self.jump("jmp", done);
                    self.mark(low);
                    self.line("fistp QWORD PTR [rsp-8]");
                    self.mark(done);
                } else {
                    self.line("fistp QWORD PTR [rsp-8]");
                }
                self.line("fldcw [rsp-12]\n  mov rax, [rsp-8]");
                self.convert(to);
            }
            (Type::Float(a), Type::Float(b)) if a != b => {
                writeln!(
                    self.asm,
                    "  movq xmm0, rax\n  cvt{}2{} xmm0, xmm0\n  movq rax, xmm0",
                    a.suffix(),
                    b.suffix()
                )
                .unwrap();
            }
            (Type::Integer(i), Type::Float(f)) => {
                let suffix = f.suffix();
                let wide_unsigned = i.unsigned && i.size() == 8;
                if wide_unsigned {
                    let low = self.label();
                    let done = self.label();
                    self.line("test rax, rax");
                    self.jump("jns", low);
                    // Halve with a sticky low bit, convert, then restore the exponent.
                    self.line("mov rcx, rax\n  and ecx, 1\n  shr rax, 1\n  or rax, rcx");
                    writeln!(
                        self.asm,
                        "  cvtsi2{suffix} xmm0, rax\n  add{suffix} xmm0, xmm0"
                    )
                    .unwrap();
                    self.jump("jmp", done);
                    self.mark(low);
                    writeln!(self.asm, "  cvtsi2{suffix} xmm0, rax").unwrap();
                    self.mark(done);
                } else {
                    writeln!(self.asm, "  cvtsi2{suffix} xmm0, rax").unwrap();
                }
                self.line("movq rax, xmm0");
            }
            (Type::Float(f), Type::Integer(i)) => {
                if i.rank == Rank::Bool {
                    self.float_truth(*f);
                    self.line("setne al\n  movzx eax, al");
                    return;
                }
                let suffix = f.suffix();
                self.line("movq xmm0, rax");
                if i.unsigned && i.size() == 8 {
                    let low = self.label();
                    let done = self.label();
                    let threshold = if *f == Float::Single {
                        (2f32.powi(63)).to_bits() as u64
                    } else {
                        (2f64.powi(63)).to_bits()
                    };
                    writeln!(
                        self.asm,
                        "  mov rax, 0x{threshold:x}\n  movq xmm1, rax\n  ucomi{suffix} xmm0, xmm1"
                    )
                    .unwrap();
                    self.jump("jb", low);
                    writeln!(
                        self.asm,
                        "  sub{suffix} xmm0, xmm1\n  cvtt{suffix}2si rax, xmm0\n  bts rax, 63"
                    )
                    .unwrap();
                    self.jump("jmp", done);
                    self.mark(low);
                    writeln!(self.asm, "  cvtt{suffix}2si rax, xmm0").unwrap();
                    self.mark(done);
                } else {
                    writeln!(self.asm, "  cvtt{suffix}2si rax, xmm0").unwrap();
                }
                self.convert(to);
            }
            _ => self.convert(to),
        }
    }

    pub(super) fn float_truth(&mut self, f: Float) {
        if f == Float::Extended {
            self.line("fldz\n  fld TBYTE PTR [rax]\n  fucomip st(0), st(1)\n  fstp st(0)\n  setne al\n  setp cl\n  or al, cl");
            return;
        }
        // Shifting out the sign bit makes both representations of zero false.
        self.line(if f == Float::Single {
            "shl eax, 1"
        } else {
            "shl rax, 1"
        });
    }
}
