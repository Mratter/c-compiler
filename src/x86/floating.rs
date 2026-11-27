use super::*;

impl Emitter {
    pub(super) fn float_binary(&mut self, op: &str, f: Float) {
        self.line("movq xmm0, rax\n  movq xmm1, rcx");
        let suffix = f.suffix();
        if let Some(inst) = match op {
            "+" => Some("add"),
            "-" => Some("sub"),
            "*" => Some("mul"),
            "/" => Some("div"),
            _ => None,
        } {
            writeln!(self.asm, "  {inst}{suffix} xmm0, xmm1").unwrap();
            self.line("movq rax, xmm0");
        } else {
            writeln!(self.asm, "  ucomi{suffix} xmm0, xmm1").unwrap();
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
        // Shifting out the sign bit makes both representations of zero false.
        self.line(if f == Float::Single {
            "shl eax, 1"
        } else {
            "shl rax, 1"
        });
    }
}
