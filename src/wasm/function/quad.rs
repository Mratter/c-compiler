use super::*;

impl Body<'_> {
    pub(super) fn limbs(&mut self, ptr: usize) {
        for off in [0, 8] {
            self.get(ptr);
            self.code.push(0xa7);
            self.mem(0x29, off);
        }
    }
    fn helper(&mut self, name: &str, params: &[u8], result: Option<u8>) -> Result<(), String> {
        let id = self.module.function(
            name,
            Abi {
                params: params.to_vec(),
                result,
            },
            false,
        )?;
        self.i32(id + 1);
        self.index(0x11, self.module.funcs[id].ty);
        self.code.push(0);
        Ok(())
    }
    pub(super) fn quad_literal(&mut self, hi: u64, lo: u64) -> Result<(), String> {
        let addr = self.module.allocate(16, 16)?;
        let mut bytes = lo.to_le_bytes().to_vec();
        bytes.extend(hi.to_le_bytes());
        self.module.segments.push((addr, bytes));
        self.i64(addr as u64);
        Ok(())
    }
    pub(super) fn quad_truth(&mut self) {
        let p = self.save(I64);
        self.limbs(p);
        self.i64(0x7fffffffffffffff);
        self.code.extend([0x83, 0x84, 0x50, 0x45]);
    }
    pub(super) fn quad_neg(&mut self) -> Result<(), String> {
        let p = self.save(I64);
        let dest = self.reserve(16, 16)?;
        self.local_addr(dest);
        self.get(p);
        self.code.push(0xa7);
        self.i32(16);
        self.copy();
        self.local_addr(dest);
        self.local_addr(dest);
        self.mem(0x29, 8);
        self.i64(1 << 63);
        self.code.push(0x85);
        self.mem(0x37, 8);
        self.local_addr(dest);
        self.code.push(0xad);
        Ok(())
    }
    pub(super) fn quad_binary(&mut self, op: &str) -> Result<(), String> {
        let b = self.save(I64);
        let a = self.save(I64);
        let name = match op {
            "+" => "__addtf3",
            "-" => "__subtf3",
            "*" => "__multf3",
            "/" => "__divtf3",
            "==" | "!=" => "__eqtf2",
            "<" | "<=" => "__letf2",
            ">" | ">=" => "__getf2",
            _ => return Err("invalid binary128 operation".into()),
        };
        if matches!(op, "+" | "-" | "*" | "/") {
            let dest = self.reserve(16, 16)?;
            self.local_addr(dest);
            self.limbs(a);
            self.limbs(b);
            self.helper(name, &[I32, I64, I64, I64, I64], None)?;
            self.local_addr(dest);
            self.code.push(0xad);
        } else {
            self.limbs(a);
            self.limbs(b);
            self.helper(name, &[I64, I64, I64, I64], Some(I32))?;
            self.i32(0);
            self.code.extend([
                match op {
                    "==" => 0x46,
                    "!=" => 0x47,
                    "<" => 0x48,
                    ">" => 0x4a,
                    "<=" => 0x4c,
                    _ => 0x4e,
                },
                0xad,
            ]);
        }
        Ok(())
    }
    pub(super) fn quad_cast(&mut self, src: &Type, to: &Type) -> Result<(), String> {
        if extended(src) && extended(to) || *to == Type::Void {
            return Ok(());
        }
        if extended(to) {
            let v = self.save(I64);
            let dest = self.reserve(16, 16)?;
            self.local_addr(dest);
            self.get(v);
            let (name, ty) = match src.bare() {
                Type::Integer(i) => (
                    if i.unsigned {
                        "__floatunditf"
                    } else {
                        "__floatditf"
                    },
                    I64,
                ),
                Type::Float(f) => {
                    self.to_abi(src)?;
                    if *f == Float::Single {
                        ("__extendsftf2", F32)
                    } else {
                        ("__extenddftf2", F64)
                    }
                }
                _ => return Err("invalid conversion to binary128".into()),
            };
            self.helper(name, &[I32, ty], None)?;
            self.local_addr(dest);
            self.code.push(0xad);
        } else {
            if matches!(to.bare(),Type::Integer(i) if i.rank==Rank::Bool) {
                self.quad_truth();
                self.code.push(0xad);
                return Ok(());
            }
            let p = self.save(I64);
            self.limbs(p);
            match to.bare() {
                Type::Integer(i) => {
                    self.helper(
                        if i.unsigned {
                            "__fixunstfdi"
                        } else {
                            "__fixtfdi"
                        },
                        &[I64, I64],
                        Some(I64),
                    )?;
                    self.normalize(*i);
                }
                Type::Float(f) => {
                    let (name, ty) = if *f == Float::Single {
                        ("__trunctfsf2", F32)
                    } else {
                        ("__trunctfdf2", F64)
                    };
                    self.helper(name, &[I64, I64], Some(ty))?;
                    self.from_abi(to)?;
                }
                _ => return Err("invalid conversion from binary128".into()),
            }
        }
        Ok(())
    }
}
