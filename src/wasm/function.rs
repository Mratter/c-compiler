use super::*;
mod jumps;
mod quad;
mod ssa;
use crate::{
    ast::{Expr, Local},
    flow::{Action, End, Graph},
    integer::{Integer, Rank},
    parser::{Function, InitialValue},
    record::Bits,
};

struct Body<'a> {
    module: &'a mut Module,
    func: &'a Function,
    code: Vec<u8>,
    locals: Vec<u8>,
    params: usize,
    bp: usize,
    pc: usize,
    frame: usize,
    jump_state: Option<(usize, usize)>,
    jump_sites: usize,
    label_blocks: std::collections::HashMap<usize, usize>,
    // Inside a statement expression, the graph's exit block leaves the nested
    // dispatch loop instead of returning from the function.
    nested: bool,
}

// The program counter value that ends a nested dispatch loop.
const LEAVE: usize = i32::MAX as usize;

pub(super) fn emit(
    f: &Function,
    module: &mut Module,
    optimize: bool,
    disabled: crate::ssa::Disabled,
) -> Result<Vec<u8>, String> {
    let abi = &module.types[module.funcs[module.ids[&module.symbol(&f.name)]].ty];
    let params = abi.params.len();
    let mut b = Body {
        module,
        func: f,
        code: vec![],
        locals: vec![I32, I32],
        params,
        bp: params,
        pc: params + 1,
        frame: f.frame_size,
        jump_state: None,
        jump_sites: 0,
        label_blocks: Default::default(),
        nested: false,
    };
    if optimize
        && crate::ssa::selected(&f.name)
        && let Some(ir) = crate::ssa::Ssa::build(f)
    {
        b.ssa_body(&ir, disabled)?;
    } else {
        let graph = Graph::build(&f.body);
        b.label_blocks = graph.label_blocks();
        b.dispatch(&graph, 0, graph.blocks.len())?;
        let dispatch = std::mem::take(&mut b.code);
        b.i32(graph.resolve(graph.entry)?);
        b.set(b.pc);
        b.code.extend([0x03, 0x40]); // loop dispatch
        if b.jump_state.is_some() {
            b.catching_dispatch(dispatch);
        } else {
            b.code.extend(dispatch);
        }
        b.code.extend([0x0c, 0, 0x0b, 0x00, 0x0b]);
    }
    // The frame prologue is emitted last because the body may grow the frame.
    let body = std::mem::take(&mut b.code);
    b.index(0x23, 0);
    b.index(0x22, b.bp);
    b.i32(b.frame.next_multiple_of(16));
    b.code.push(0x6b);
    b.index(0x24, 0);
    let mut param = usize::from(indirect_result(&f.result));
    for v in &f.params {
        if extended(&v.ty) {
            for j in 0..2 {
                b.local_addr(v.offset);
                b.get(param + j);
                b.mem(0x37, 8 * j);
            }
            param += 2;
            continue;
        }
        b.local_addr(v.offset);
        b.get(param);
        param += 1;
        if matches!(v.ty.bare(), Type::Record(_)) {
            b.i32(v.ty.size());
            b.copy();
        } else {
            b.from_abi(&v.ty)?;
            b.store_scalar(&v.ty)?;
        }
    }
    Ok(b.encoded(body))
}

impl Body<'_> {
    fn encoded(self, body: Vec<u8>) -> Vec<u8> {
        let mut result = Vec::new();
        unsigned(self.locals.len(), &mut result);
        for ty in self.locals {
            result.extend([1, ty]);
        }
        result.extend(self.code);
        result.extend(body);
        result
    }
    fn index(&mut self, op: u8, i: usize) {
        self.code.push(op);
        unsigned(i, &mut self.code);
    }
    fn i32(&mut self, n: usize) {
        self.code.push(0x41);
        signed(n as i32 as i64, &mut self.code);
    }
    fn i64(&mut self, n: u64) {
        self.code.push(0x42);
        signed(n as i64, &mut self.code);
    }
    fn local(&mut self, ty: u8) -> usize {
        let i = self.params + self.locals.len();
        self.locals.push(ty);
        i
    }
    fn save(&mut self, ty: u8) -> usize {
        let i = self.local(ty);
        self.set(i);
        i
    }
    fn get(&mut self, i: usize) {
        self.index(0x20, i);
    }
    fn set(&mut self, i: usize) {
        self.index(0x21, i);
    }
    fn local_addr(&mut self, offset: usize) {
        self.get(self.bp);
        self.i32(offset);
        self.code.push(0x6b);
    }
    fn copy(&mut self) {
        self.code.extend([0xfc, 10, 0, 0]);
    }
    fn reserve(&mut self, size: usize, align: usize) -> Result<usize, String> {
        self.frame = self
            .frame
            .checked_add(size)
            .ok_or("frame overflow")?
            .next_multiple_of(align.max(1));
        Ok(self.frame)
    }
    fn dispatch(&mut self, g: &Graph<'_>, lo: usize, hi: usize) -> Result<(), String> {
        if hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            self.get(self.pc);
            self.i32(mid);
            self.code.extend([0x49, 0x04, 0x40]);
            self.dispatch(g, lo, mid)?;
            self.code.push(0x05);
            self.dispatch(g, mid, hi)?;
            self.code.push(0x0b);
            return Ok(());
        }
        if self.nested && lo == 0 {
            self.i32(LEAVE);
            self.set(self.pc);
            return Ok(());
        }
        let block = &g.blocks[lo];
        for a in &block.actions {
            match a {
                Action::Eval(e) => {
                    self.expr(e)?;
                    self.code.push(0x1a);
                }
                Action::Init(v, entries) => self.initialize(v, entries)?,
            }
        }
        match &block.end {
            End::Return(e) => {
                if indirect_result(&self.func.result) {
                    if let Some(e) = e {
                        self.get(0);
                        self.expr(e)?;
                        self.code.push(0xa7);
                        self.i32(self.func.result.size());
                        self.copy();
                    }
                } else if self.func.result != Type::Void {
                    if let Some(e) = e {
                        self.expr(e)?;
                    } else {
                        self.i64(0);
                    }
                    self.to_abi(&self.func.result)?;
                } else if let Some(e) = e {
                    self.expr(e)?;
                    self.code.push(0x1a);
                }
                self.get(self.bp);
                self.index(0x24, 0);
                self.code.push(0x0f);
            }
            End::Goto(t) => {
                self.i32(g.resolve(*t)?);
                self.set(self.pc);
            }
            End::If(e, a, b) => {
                self.i32(g.resolve(*a)?);
                self.i32(g.resolve(*b)?);
                self.truth(e)?;
                self.code.push(0x1b);
                self.set(self.pc);
            }
            End::Indirect(e) => {
                // Label values are dispatch block numbers.
                self.expr(e)?;
                self.code.push(0xa7);
                self.set(self.pc);
            }
            End::Switch(e, cases, otherwise) => {
                self.expr(e)?;
                let v = self.save(I64);
                self.i32(g.resolve(*otherwise)?);
                self.set(self.pc);
                for &(n, t) in cases {
                    self.i32(g.resolve(t)?);
                    self.get(self.pc);
                    self.get(v);
                    self.i64(n);
                    self.code.extend([0x51, 0x1b]);
                    self.set(self.pc);
                }
            }
        }
        Ok(())
    }
    // A statement expression gets its own control-flow graph and dispatch loop
    // over a fresh program counter. Its result is evaluated after the loop.
    fn statement_expression(&mut self, body: &[crate::parser::Stmt], result: Option<&Expr>) -> Result<(), String> {
        let graph = Graph::build_slice(body);
        let saved = (self.pc, self.nested, std::mem::take(&mut self.label_blocks));
        self.pc = self.local(I32);
        self.nested = true;
        self.label_blocks = graph.label_blocks();
        self.i32(graph.resolve(graph.entry)?);
        self.set(self.pc);
        self.code.extend([0x03, 0x40]);
        let outcome = self.dispatch(&graph, 0, graph.blocks.len());
        self.get(self.pc);
        self.i32(LEAVE);
        self.code.extend([0x47, 0x0d, 0x00, 0x0b]);
        (self.pc, self.nested, self.label_blocks) = saved;
        outcome?;
        match result {
            Some(e) => self.expr(e),
            None => {
                self.i64(0);
                Ok(())
            }
        }
    }

    fn to_abi(&mut self, t: &Type) -> Result<(), String> {
        match value_type(t)? {
            I32 => self.code.push(0xa7),
            F32 => self.code.extend([0xa7, 0xbe]),
            F64 => self.code.push(0xbf),
            _ => (),
        }
        Ok(())
    }
    fn from_abi(&mut self, t: &Type) -> Result<(), String> {
        match value_type(t)? {
            I32 => {
                self.code.push(0xad);
                if let Type::Integer(i) = t.bare() {
                    self.normalize(*i);
                }
            }
            F32 => self.code.extend([0xbc, 0xad]),
            F64 => self.code.push(0xbd),
            _ => (),
        }
        Ok(())
    }
    fn narrow(&mut self, width: usize, unsigned: bool) {
        if width < 64 {
            self.i64((64 - width) as u64);
            self.code.push(0x86);
            self.i64((64 - width) as u64);
            self.code.push(if unsigned { 0x88 } else { 0x87 });
        }
    }
    fn normalize(&mut self, i: Integer) {
        if i.rank == Rank::Bool {
            self.code.extend([0x50, 0x45, 0xad]);
        } else {
            self.narrow(i.width(), i.unsigned);
        }
    }
    fn mem(&mut self, op: u8, offset: usize) {
        self.code.extend([op, 0]);
        unsigned(offset, &mut self.code);
    }
    fn load(&mut self, t: &Type) -> Result<(), String> {
        if extended(t) {
            self.code.push(0xad);
            return Ok(());
        }
        let unsigned = match t.bare() {
            Type::Record(_) | Type::Array(..) | Type::Function(_) => {
                self.code.push(0xad);
                return Ok(());
            }
            Type::Integer(i) => i.unsigned,
            Type::Float(_) | Type::Pointer(_) => true,
            _ => return Err("invalid wasm load".into()),
        };
        let op = match (t.size(), unsigned) {
            (1, false) => 0x30,
            (1, true) => 0x31,
            (2, false) => 0x32,
            (2, true) => 0x33,
            (4, false) => 0x34,
            (4, true) => 0x35,
            (8, _) => 0x29,
            _ => return Err("unsupported wasm load width".into()),
        };
        self.mem(op, 0);
        Ok(())
    }
    fn store_scalar(&mut self, t: &Type) -> Result<(), String> {
        let op = match t.size() {
            1 => 0x3c,
            2 => 0x3d,
            4 => 0x3e,
            8 => 0x37,
            _ => return Err("unsupported wasm store width".into()),
        };
        self.mem(op, 0);
        Ok(())
    }
    fn address(&mut self, e: &Expr) -> Result<(), String> {
        match e {
            Expr::Local(v) => self.local_addr(v.offset),
            Expr::Global(name, _) | Expr::StaticLiteral(name, _) => {
                if let Some(&addr) = self.module.globals.get(&self.module.symbol(name)) {
                    self.i32(addr);
                } else {
                    let id = self.module.function(
                        &format!("&{name}"),
                        Abi {
                            params: vec![],
                            result: Some(I32),
                        },
                        false,
                    )?;
                    self.i32(id + 1);
                    self.index(0x11, self.module.funcs[id].ty);
                    self.code.push(0);
                }
            }
            Expr::Function(name, sig) => {
                let slot = if let Some(&slot) = self.module.ids.get(&self.module.symbol(name)) {
                    slot
                } else {
                    self.module
                        .function(&self.module.symbol(name), Abi::signature(sig)?, false)?
                };
                self.i32(slot + 1);
            }
            Expr::StringLiteral(bytes, _) => {
                let addr = self.module.string(bytes)?;
                self.i32(addr);
            }
            Expr::Deref(p, _) => {
                self.expr(p)?;
                self.code.push(0xa7);
            }
            Expr::Member(base, f) => {
                self.expr(base)?;
                self.code.push(0xa7);
                self.i32(f.offset);
                self.code.push(0x6a);
            }
            Expr::BitField(base, _) => self.address(base)?,
            Expr::Compound(v, entries) => {
                self.initialize(v, entries)?;
                self.local_addr(v.offset);
            }
            _ => return Err("unsupported wasm lvalue".into()),
        }
        Ok(())
    }
    fn read_bits(&mut self, addr: usize, b: Bits, ty: &Type) {
        self.i64(0);
        for p in b.fragments() {
            self.get(addr);
            self.mem(0x31, p.byte);
            self.i64(p.low as u64);
            self.code.push(0x88);
            self.i64(p.mask);
            self.code.push(0x83);
            self.i64(p.source as u64);
            self.code.extend([0x86, 0x84]);
        }
        self.narrow(b.width, matches!(ty.bare(),Type::Integer(i) if i.unsigned));
    }
    // Consume i32 address and i64 value, leaving the stored C value.
    fn write(&mut self, t: &Type, bits: Option<Bits>) -> Result<(), String> {
        let v = self.save(I64);
        let addr = self.save(I32);
        if let Some(b) = bits {
            for p in b.fragments() {
                self.get(addr);
                self.get(addr);
                self.mem(0x31, p.byte);
                self.i64(255 ^ (p.mask << p.low));
                self.code.push(0x83);
                self.get(v);
                self.i64(p.source as u64);
                self.code.push(0x88);
                self.i64(p.mask);
                self.code.push(0x83);
                self.i64(p.low as u64);
                self.code.extend([0x86, 0x84]);
                self.mem(0x3c, p.byte);
            }
            self.get(v);
            self.narrow(b.width, matches!(t.bare(),Type::Integer(i) if i.unsigned));
        } else if indirect_result(t) {
            self.get(addr);
            self.get(v);
            self.code.push(0xa7);
            self.i32(t.size());
            self.copy();
            self.get(addr);
            self.code.push(0xad);
        } else {
            self.get(addr);
            self.get(v);
            self.store_scalar(t)?;
            self.get(v);
        }
        Ok(())
    }
    fn initialize(&mut self, v: &Local, entries: &[InitialValue]) -> Result<(), String> {
        if matches!(v.ty.bare(), Type::Array(..) | Type::Record(_)) {
            self.local_addr(v.offset);
            self.i32(0);
            self.i32(v.ty.size());
            self.code.extend([0xfc, 11, 0]);
        }
        for entry in entries {
            self.local_addr(v.offset - entry.offset);
            self.expr(&entry.expr)?;
            self.write(&entry.ty, entry.bits)?;
            self.code.push(0x1a);
        }
        Ok(())
    }
    fn truth(&mut self, e: &Expr) -> Result<(), String> {
        self.expr(e)?;
        if extended(&e.ty()) {
            self.quad_truth();
            return Ok(());
        }
        match e.ty().bare() {
            Type::Float(Float::Single) => self.code.extend([0xa7, 0xbe, 0x43, 0, 0, 0, 0, 0x5c]),
            Type::Float(Float::Double) => {
                self.code.extend([0xbf, 0x44]);
                self.code.extend([0; 8]);
                self.code.push(0x62);
            }
            _ => self.code.extend([0x50, 0x45]),
        }
        Ok(())
    }
    fn cast(&mut self, src: &Type, to: &Type) -> Result<(), String> {
        if extended(src) || extended(to) {
            return self.quad_cast(src, to);
        }
        if matches!(to.bare(),Type::Integer(i) if i.rank==Rank::Bool)
            && matches!(src.bare(), Type::Float(_))
        {
            // Clear the sign bit so both signed zeros convert to false.
            self.i64(if src.size() == 4 {
                0x7fffffff
            } else {
                0x7fffffffffffffff
            });
            self.code.extend([0x83, 0x50, 0x45, 0xad]);
            return Ok(());
        }
        match (src.bare(), to.bare()) {
            (Type::Float(a), Type::Float(b)) if a != b => {
                self.to_abi(src)?;
                self.code
                    .push(if *b == Float::Single { 0xb6 } else { 0xbb });
                self.from_abi(to)?;
            }
            (Type::Integer(i), Type::Float(f)) => {
                self.code.push(match (f, i.unsigned) {
                    (Float::Single, false) => 0xb4,
                    (Float::Single, true) => 0xb5,
                    (Float::Double, false) => 0xb9,
                    (Float::Double, true) => 0xba,
                    _ => return Err("extended wasm float conversion".into()),
                });
                self.from_abi(to)?;
            }
            (Type::Float(f), Type::Integer(i)) => {
                self.to_abi(src)?;
                self.code.push(match (f, i.unsigned) {
                    (Float::Single, false) => 0xae,
                    (Float::Single, true) => 0xaf,
                    (Float::Double, false) => 0xb0,
                    (Float::Double, true) => 0xb1,
                    _ => return Err("extended wasm float conversion".into()),
                });
                self.normalize(*i);
            }
            (_, Type::Integer(i)) => self.normalize(*i),
            (_, Type::Pointer(_)) => self.code.extend([0xa7, 0xad]),
            _ => (),
        }
        Ok(())
    }
    fn binary(&mut self, op: &str, l: &Expr, r: &Expr, to: &Type) -> Result<(), String> {
        if matches!(op, "&&" | "||") {
            self.truth(l)?;
            self.code.extend([0x04, I64]);
            if op == "&&" {
                self.truth(r)?;
                self.code.push(0xad);
            } else {
                self.i64(1);
            }
            self.code.push(0x05);
            if op == "||" {
                self.truth(r)?;
                self.code.push(0xad);
            } else {
                self.i64(0);
            }
            self.code.push(0x0b);
            return Ok(());
        }
        let ty = l.ty().decay();
        self.expr(l)?;
        if extended(&ty) {
            self.expr(r)?;
            self.quad_binary(op)?;
            return Ok(());
        }
        if let Type::Float(f) = ty.bare() {
            self.to_abi(&ty)?;
            self.expr(r)?;
            self.to_abi(&ty)?;
            let (code, cmp) = match op {
                "+" => (0x92, false),
                "-" => (0x93, false),
                "*" => (0x94, false),
                "/" => (0x95, false),
                "==" => (0x5b, true),
                "!=" => (0x5c, true),
                "<" => (0x5d, true),
                ">" => (0x5e, true),
                "<=" => (0x5f, true),
                ">=" => (0x60, true),
                _ => return Err("invalid float operator".into()),
            };
            self.code.push(
                code + if *f == Float::Double {
                    if cmp { 6 } else { 14 }
                } else {
                    0
                },
            );
            if cmp {
                self.code.push(0xad);
            } else {
                self.from_abi(&ty)?;
            }
        } else {
            self.expr(r)?;
            let u = matches!(ty, Type::Pointer(_))
                || matches!(ty,Type::Integer(i) if i.unsigned)
                || matches!(r.ty().decay(), Type::Pointer(_));
            self.integer_op(op, u, to)?;
        }
        Ok(())
    }
    fn integer_op(&mut self, op: &str, u: bool, to: &Type) -> Result<(), String> {
        let opcode = match op {
            "+" => 0x7c,
            "-" => 0x7d,
            "*" => 0x7e,
            "/" => 0x7f + u as u8,
            "%" => 0x81 + u as u8,
            "&" => 0x83,
            "|" => 0x84,
            "^" => 0x85,
            "<<" => 0x86,
            ">>" => 0x87 + u as u8,
            "==" => 0x51,
            "!=" => 0x52,
            "<" => 0x53 + u as u8,
            ">" => 0x55 + u as u8,
            "<=" => 0x57 + u as u8,
            ">=" => 0x59 + u as u8,
            _ => return Err("invalid integer operator".into()),
        };
        self.code.push(opcode);
        if opcode < 0x60 {
            self.code.push(0xad);
        } else if let Type::Integer(i) = to.bare() {
            self.normalize(*i);
        }
        Ok(())
    }
    fn call(
        &mut self,
        callee: &Expr,
        args: &[(Expr, Type)],
        result: &Type,
        dest: Option<&Local>,
    ) -> Result<(), String> {
        let Type::Pointer(p) = callee.ty().decay() else {
            return Err("invalid callee".into());
        };
        let Type::Function(sig) = *p else {
            return Err("invalid function pointer".into());
        };
        if let Expr::Function(name, _) = callee {
            if !self.module.ids.contains_key(&self.module.symbol(name)) {
                match (name.as_str(), args) {
                    ("setjmp", [(buf, _)]) => return self.save_jump(buf),
                    ("longjmp", [(buf, _), (value, _)]) => return self.restore_jump(buf, value),
                    _ => (),
                }
            }
        }
        let named = if sig.prototype {
            sig.params.len()
        } else {
            args.len()
        };
        let abi = Abi::new(
            result,
            args.iter().take(named).map(|(_, t)| t.clone()),
            sig.variadic,
        )?;
        let ty = self.module.type_id(abi.clone());
        if let Some(dest) = dest {
            self.local_addr(dest.offset);
        }
        for (arg, t) in args.iter().take(named) {
            if extended(t) {
                self.expr(arg)?;
                let v = self.save(I64);
                self.limbs(v);
            } else if matches!(t.bare(), Type::Record(_)) {
                let slot = self.reserve(t.size(), t.align())?;
                self.local_addr(slot);
                self.expr(arg)?;
                self.code.push(0xa7);
                self.i32(t.size());
                self.copy();
                self.local_addr(slot);
            } else {
                self.expr(arg)?;
                self.to_abi(t)?;
            }
        }
        if sig.variadic {
            let mut size = 0usize;
            let mut positions = Vec::new();
            let extra = &args[named..];
            for (_, t) in extra {
                size = size.next_multiple_of(t.align());
                positions.push(size);
                size += t.size();
            }
            let align = extra
                .iter()
                .map(|(_, t)| t.align())
                .max()
                .unwrap_or(1)
                .max(8);
            let offset = self.reserve(size.next_multiple_of(align), align)?;
            for ((e, t), pos) in extra.iter().zip(positions) {
                self.local_addr(offset - pos);
                self.expr(e)?;
                self.write(t, None)?;
                self.code.push(0x1a);
            }
            self.local_addr(offset);
        }
        if let Expr::Function(name, _) = callee {
            let id = self
                .module
                .function(&self.module.symbol(name), abi, false)?;
            self.i32(id + 1);
        } else {
            self.expr(callee)?;
            self.code.push(0xa7);
        }
        self.index(0x11, ty);
        self.code.push(0);
        if let Some(dest) = dest {
            self.local_addr(dest.offset);
            self.code.push(0xad);
        } else if result == &Type::Void {
            self.i64(0);
        } else {
            self.from_abi(result)?;
        }
        Ok(())
    }
    fn expr(&mut self, e: &Expr) -> Result<(), String> {
        match e {
            Expr::Int(v, _) | Expr::Float(v, _) => self.i64(*v),
            Expr::LabelAddress(id) => {
                let block = *self.label_blocks.get(id).ok_or("label value outside dispatch")?;
                self.i64(block as u64)
            }
            Expr::Quad(hi, lo) => self.quad_literal(*hi, *lo)?,
            Expr::Extended(..) => return Err("long double arithmetic on wasm32".into()),
            Expr::Global(..)
            | Expr::StaticLiteral(..)
            | Expr::StringLiteral(..)
            | Expr::Local(_)
            | Expr::Member(..)
            | Expr::Function(..)
            | Expr::Deref(..)
            | Expr::Compound(..) => {
                self.address(e)?;
                self.load(&e.ty())?;
            }
            Expr::BitField(base, b) => {
                self.address(base)?;
                let addr = self.save(I32);
                self.read_bits(addr, *b, &base.ty());
            }
            Expr::Address(x) => {
                self.address(x)?;
                self.code.push(0xad);
            }
            Expr::Cast(x, t) => {
                self.expr(x)?;
                self.cast(&x.ty().decay(), t)?;
            }
            Expr::Comma(a, b) => {
                self.expr(a)?;
                self.code.push(0x1a);
                self.expr(b)?;
            }
            Expr::Assign(target, v) => {
                self.address(target)?;
                self.expr(v)?;
                self.write(&target.ty(), target.bits())?;
            }
            Expr::Update {
                target,
                increment,
                post,
            } => {
                let ty = target.ty();
                self.address(target)?;
                let a = self.save(I32);
                if let Some(b) = target.bits() {
                    self.read_bits(a, b, &ty);
                } else {
                    self.get(a);
                    self.load(&ty)?;
                }
                let v = self.save(I64);
                if *post && extended(&ty) {
                    let snapshot = self.reserve(16, 16)?;
                    self.local_addr(snapshot);
                    self.get(a);
                    self.i32(16);
                    self.copy();
                    self.local_addr(snapshot);
                    self.code.push(0xad);
                    self.set(v);
                }
                self.get(a);
                self.get(v);
                if extended(&ty) {
                    self.quad_literal(0x3fff000000000000, 0)?;
                    self.quad_binary(if *increment { "+" } else { "-" })?;
                } else if let Type::Float(f) = ty.bare() {
                    self.to_abi(&ty)?;
                    if *f == Float::Single {
                        self.code.push(0x43);
                        self.code.extend(1f32.to_le_bytes());
                        self.code.push(if *increment { 0x92 } else { 0x93 });
                    } else {
                        self.code.push(0x44);
                        self.code.extend(1f64.to_le_bytes());
                        self.code.push(if *increment { 0xa0 } else { 0xa1 });
                    }
                    self.from_abi(&ty)?;
                } else {
                    self.i64(if let Type::Pointer(t) = ty.bare() {
                        t.size() as u64
                    } else {
                        1
                    });
                    self.code.push(if *increment { 0x7c } else { 0x7d });
                    self.cast(&ty, &ty)?;
                }
                self.write(&ty, target.bits())?;
                if *post {
                    self.code.push(0x1a);
                    self.get(v);
                }
            }
            Expr::Binary(op, a, b) => self.binary(op, a, b, &e.ty())?,
            Expr::Unary(op, x) if op == "!" => {
                self.truth(x)?;
                self.code.extend([0x45, 0xad]);
            }
            Expr::Unary(op, x) => {
                self.expr(x)?;
                match (op.as_str(), x.ty().bare()) {
                    ("-", Type::Float(Float::Extended)) => self.quad_neg()?,
                    ("-", Type::Float(f)) => {
                        self.i64(if *f == Float::Single {
                            1 << 31
                        } else {
                            1 << 63
                        });
                        self.code.push(0x85);
                    }
                    ("-", _) => {
                        self.i64(u64::MAX);
                        self.code.push(0x7e);
                    }
                    ("~", _) => {
                        self.i64(u64::MAX);
                        self.code.push(0x85);
                    }
                    ("+", _) => (),
                    _ => return Err("invalid unary".into()),
                }
                if let Type::Integer(i) = e.ty().bare() {
                    self.normalize(*i);
                }
            }
            Expr::Conditional(cond, a, b, _) => {
                self.truth(cond)?;
                self.code.extend([0x04, I64]);
                self.expr(a)?;
                self.code.push(0x05);
                self.expr(b)?;
                self.code.push(0x0b);
            }
            Expr::Offset {
                base,
                index,
                subtract,
            } => {
                let Type::Pointer(t) = base.ty().decay() else {
                    unreachable!()
                };
                self.expr(base)?;
                self.expr(index)?;
                self.i64(t.size() as u64);
                self.code.push(0x7e);
                self.code
                    .extend([if *subtract { 0x7d } else { 0x7c }, 0xa7, 0xad]);
            }
            Expr::Distance(a, b, size) => {
                self.expr(a)?;
                self.expr(b)?;
                self.code.push(0x7d);
                self.i64(*size as u64);
                self.code.push(0x7f);
            }
            Expr::Call(f, args, t, dest) => self.call(f, args, t, dest.as_ref())?,
            Expr::StackSave => {
                self.index(0x23, 0);
                self.code.push(0xad);
            }
            Expr::StackRestore(saved) => {
                self.expr(saved)?;
                self.code.push(0xa7);
                self.index(0x24, 0);
                self.i64(0);
            }
            Expr::Alloca(size) => {
                self.index(0x23, 0);
                self.expr(size)?;
                self.code.push(0xa7);
                self.i32(15);
                self.code.push(0x6a);
                self.i32((-16i32) as usize);
                self.code.extend([0x71, 0x6b]);
                self.index(0x24, 0);
                self.index(0x23, 0);
                self.code.push(0xad);
            }
            Expr::VaStart(ap, _) => {
                self.address(ap)?;
                self.get(self.params - 1);
                self.mem(0x36, 0);
                self.i64(0);
            }
            Expr::VaCopy(ap, src) => {
                self.address(ap)?;
                self.expr(src)?;
                self.code.push(0xa7);
                self.mem(0x36, 0);
                self.i64(0);
            }
            Expr::VaEnd(ap) => {
                self.expr(ap)?;
                self.code.push(0x1a);
                self.i64(0);
            }
            Expr::VaArg(ap, t) => {
                self.address(ap)?;
                let addr = self.save(I32);
                self.get(addr);
                self.mem(0x28, 0);
                self.i32(t.align() - 1);
                self.code.push(0x6a);
                self.i32(0usize.wrapping_sub(t.align()));
                self.code.push(0x71);
                let v = self.save(I32);
                self.get(addr);
                self.get(v);
                self.i32(t.size());
                self.code.push(0x6a);
                self.mem(0x36, 0);
                self.get(v);
                self.load(t)?;
            }
            Expr::Statements(body, result) => self.statement_expression(body, result.as_deref())?,

        }
        Ok(())
    }
}
