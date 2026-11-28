mod binary;
mod function;
mod layout;
use crate::{
    ast::{Signature, Type},
    constant::Symbol,
    float::Float,
    parser::Unit,
};
use binary::{blob, section, signed, unsigned};
use std::collections::{BTreeMap, BTreeSet};

const I32: u8 = 0x7f;
const I64: u8 = 0x7e;
const F32: u8 = 0x7d;
const F64: u8 = 0x7c;

fn extended(t: &Type) -> bool {
    matches!(t.bare(), Type::Float(Float::Extended))
}
fn indirect_result(t: &Type) -> bool {
    extended(t) || matches!(t.bare(), Type::Record(_))
}
fn value_type(ty: &Type) -> Result<u8, String> {
    Ok(match ty.bare() {
        Type::Integer(i) if i.size() == 8 => I64,
        Type::Integer(_) | Type::Pointer(_) | Type::Record(_) => I32,
        Type::Float(Float::Single) => F32,
        Type::Float(Float::Double) => F64,
        _ => return Err("unsupported WebAssembly ABI type".into()),
    })
}
#[derive(Clone, Eq, PartialEq)]
struct Abi {
    params: Vec<u8>,
    result: Option<u8>,
}
impl Abi {
    fn new(
        result: &Type,
        params: impl Iterator<Item = Type>,
        variadic: bool,
    ) -> Result<Self, String> {
        let aggregate = indirect_result(result);
        let mut args = Vec::new();
        if aggregate {
            args.push(I32);
        }
        for p in params {
            if extended(&p) {
                args.extend([I64, I64]);
            } else {
                args.push(value_type(&p)?);
            }
        }
        if variadic {
            args.push(I32);
        }
        Ok(Self {
            params: args,
            result: if aggregate || *result == Type::Void {
                None
            } else {
                Some(value_type(result)?)
            },
        })
    }
    fn signature(s: &Signature) -> Result<Self, String> {
        Self::new(&s.result, s.params.iter().cloned(), s.variadic)
    }
}
struct Func {
    name: String,
    ty: usize,
    export: bool,
}
struct Module {
    scope: usize,
    internal: Vec<BTreeSet<String>>,
    funcs: Vec<Func>,
    ids: BTreeMap<String, usize>,
    types: Vec<Abi>,
    defined: usize,
    globals: BTreeMap<String, usize>,
    strings: BTreeMap<Vec<u8>, usize>,
    segments: Vec<(usize, Vec<u8>)>,
    end: usize,
    jump_tag: Option<usize>,
}
impl Module {
    fn symbol(&self, name: &str) -> String {
        if self.internal[self.scope].contains(name) {
            format!("@{}:{name}", self.scope)
        } else {
            name.into()
        }
    }
    fn type_id(&mut self, ty: Abi) -> usize {
        if let Some(i) = self.types.iter().position(|t| *t == ty) {
            i
        } else {
            let id = self.types.len();
            self.types.push(ty);
            id
        }
    }
    fn function(&mut self, name: &str, abi: Abi, export: bool) -> Result<usize, String> {
        let ty = self.type_id(abi);
        if let Some(&id) = self.ids.get(name) {
            if self.funcs[id].ty != ty {
                return Err(format!("inconsistent WebAssembly signature for '{name}'"));
            }
            return Ok(id);
        }
        let id = self.funcs.len();
        self.funcs.push(Func {
            name: name.into(),
            ty,
            export,
        });
        self.ids.insert(name.into(), id);
        Ok(id)
    }
    fn allocate(&mut self, size: usize, align: usize) -> Result<usize, String> {
        let addr = self.end.next_multiple_of(align.max(1));
        self.end = addr
            .checked_add(size)
            .filter(|&s| s < 0x70000000)
            .ok_or("wasm32 static data too large")?;
        Ok(addr)
    }
    fn string(&mut self, bytes: &[u8]) -> Result<usize, String> {
        if let Some(&n) = self.strings.get(bytes) {
            return Ok(n);
        }
        let addr = self.allocate(bytes.len(), 4)?;
        self.strings.insert(bytes.to_vec(), addr);
        self.segments.push((addr, bytes.to_vec()));
        Ok(addr)
    }
    fn write(&self, bodies: Vec<Vec<u8>>) -> Vec<u8> {
        let mut file = b"\0asm\x01\0\0\0".to_vec();
        let mut s = Vec::new();
        unsigned(self.types.len(), &mut s);
        for t in &self.types {
            s.push(0x60);
            blob(&t.params, &mut s);
            s.push(u8::from(t.result.is_some()));
            s.extend(t.result);
        }
        section(1, s, &mut file);
        let imports = self.funcs.len() - self.defined;
        let actual = |id: usize| {
            if id < self.defined {
                id + imports
            } else {
                id - self.defined
            }
        };
        let mut s = Vec::new();
        unsigned(imports, &mut s);
        for f in &self.funcs[self.defined..] {
            blob(b"env", &mut s);
            blob(f.name.as_bytes(), &mut s);
            s.push(0);
            unsigned(f.ty, &mut s);
        }
        section(2, s, &mut file);
        let mut s = Vec::new();
        unsigned(self.defined, &mut s);
        for f in &self.funcs[..self.defined] {
            unsigned(f.ty, &mut s);
        }
        section(3, s, &mut file);
        let mut s = vec![1, 0x70, 0];
        unsigned(layout::LIBC_TABLE_BASE + 4096, &mut s);
        section(4, s, &mut file);
        let heap = self.end.next_multiple_of(16) + 1024 * 1024;
        let mut s = vec![1, 0];
        unsigned(layout::LIBC_BASE / 65536 + 64, &mut s);
        section(5, s, &mut file);
        if let Some(ty) = self.jump_tag {
            let mut tag = vec![1, 0];
            unsigned(ty, &mut tag);
            section(13, tag, &mut file);
        }
        let mut s = vec![2];
        for mutable in [1, 0] {
            s.extend([I32, mutable, 0x41]);
            signed(heap as i64, &mut s);
            s.push(0x0b);
        }
        section(6, s, &mut file);
        let mut s = Vec::new();
        unsigned(3 + self.funcs.iter().filter(|f| f.export).count(), &mut s);
        for (i, f) in self.funcs.iter().enumerate().filter(|(_, f)| f.export) {
            blob(f.name.as_bytes(), &mut s);
            s.push(0);
            unsigned(actual(i), &mut s);
        }
        blob(b"__indirect_function_table", &mut s);
        s.extend([1, 0]);
        blob(b"memory", &mut s);
        s.extend([2, 0]);
        blob(b"__heap_base", &mut s);
        s.extend([3, 1]);
        section(7, s, &mut file);
        let mut s = vec![1, 0, 0x41, 1, 0x0b];
        unsigned(self.funcs.len(), &mut s);
        for i in 0..self.funcs.len() {
            unsigned(actual(i), &mut s);
        }
        section(9, s, &mut file);
        let mut s = Vec::new();
        unsigned(bodies.len(), &mut s);
        for b in bodies {
            blob(&b, &mut s);
        }
        section(10, s, &mut file);
        let mut s = Vec::new();
        unsigned(self.segments.len(), &mut s);
        for (addr, bytes) in &self.segments {
            s.extend([0, 0x41]);
            signed(*addr as i64, &mut s);
            s.push(0x0b);
            blob(bytes, &mut s);
        }
        section(11, s, &mut file);
        file
    }
}

pub fn emit(
    units: &[Unit],
    optimize: bool,
    disabled: crate::ssa::Disabled,
) -> Result<Vec<u8>, String> {
    let mut m = Module {
        scope: 0,
        internal: units
            .iter()
            .map(|u| {
                u.functions
                    .iter()
                    .filter(|f| f.internal)
                    .map(|f| f.name.clone())
                    .chain(
                        u.globals
                            .iter()
                            .filter(|(_, o)| o.internal)
                            .map(|(n, _)| n.clone()),
                    )
                    .collect()
            })
            .collect(),
        funcs: Vec::new(),
        ids: BTreeMap::new(),
        types: Vec::new(),
        defined: units.iter().map(|u| u.functions.len()).sum(),
        globals: BTreeMap::new(),
        strings: BTreeMap::new(),
        segments: Vec::new(),
        end: 1024,
        jump_tag: None,
    };
    for (scope, unit) in units.iter().enumerate() {
        m.scope = scope;
        for f in &unit.functions {
            let name = m.symbol(&f.name);
            if m.ids.contains_key(&name) {
                return Err(format!("multiple definitions of '{name}'"));
            }
            m.function(
                &name,
                Abi::new(&f.result, f.params.iter().map(|p| p.ty.clone()), f.variadic)?,
                !f.internal,
            )?;
        }
        for (name, obj) in &unit.globals {
            if obj.defined {
                let name = m.symbol(name);
                if m.globals.contains_key(&name) {
                    return Err(format!("multiple definitions of '{name}'"));
                }
                let addr = m.allocate(obj.ty.size().max(obj.extent), obj.ty.align().max(obj.align))?;
                m.globals.insert(name, addr);
            }
        }
    }
    let mut bodies = Vec::new();
    for (scope, unit) in units.iter().enumerate() {
        m.scope = scope;
        // Label values in static data are dispatch block numbers.
        let label_values: BTreeMap<String, usize> = unit
            .functions
            .iter()
            .flat_map(|f| crate::flow::Graph::build(&f.body).label_blocks())
            .map(|(label, block)| (format!(".Lstmt{label}"), block))
            .collect();
        for (name, obj) in &unit.globals {
            for entry in obj.value.iter().flatten() {
                let add = match &entry.value.symbol {
                    Some(Symbol::String(b)) => m.string(b)?,
                    Some(Symbol::Object(n)) => {
                        let symbol = m.symbol(n);
                        if let Some(&addr) = m.globals.get(&symbol) {
                            addr
                        } else if let Some(&block) = label_values.get(n) {
                            block
                        } else if let Some(id) = m.ids.get(&symbol) {
                            id + 1
                        } else if let Some(sig) = unit.signatures.get(n) {
                            m.function(&symbol, Abi::signature(sig)?, false)? + 1
                        } else {
                            return Err(format!("unresolved data relocation '{n}'"));
                        }
                    }
                    None => 0,
                };
                if entry.width == 16 {
                    let mut bytes = entry.value.bits.to_le_bytes().to_vec();
                    bytes.extend(entry.value.high.to_le_bytes());
                    m.segments
                        .push((m.globals[&m.symbol(name)] + entry.offset, bytes));
                    continue;
                }
                if entry.width > 8 {
                    return Err("extended floating static data on wasm32".into());
                }
                let bits = entry.value.bits.wrapping_add(add as u64);
                if bits != 0 {
                    m.segments.push((
                        m.globals[&m.symbol(name)] + entry.offset,
                        bits.to_le_bytes()[..entry.width].to_vec(),
                    ));
                }
            }
        }
        for f in &unit.functions {
            bodies.push(
                function::emit(f, &mut m, optimize, disabled)
                    .map_err(|e| format!("{}: {e}", f.name))?,
            );
        }
    }
    if m.funcs.len() >= layout::LIBC_TABLE_BASE
        || m.end.next_multiple_of(16) + 1024 * 1024 > layout::LIBC_BASE
    {
        return Err("guest exceeds reserved memory or function table space".into());
    }
    Ok(m.write(bodies))
}
