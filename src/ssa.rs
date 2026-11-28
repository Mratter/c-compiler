// Whole-function SSA for both back ends.
//
// Integer and pointer locals whose address is never taken are promoted to SSA
// values. Every other object stays in the frame and is reached through Frame,
// Load and Store. Expressions this IR does not model (floating point, calls,
// records, bit-fields) become Opaque instructions that the direct code
// generator evaluates; the promoted locals they read are written to their frame
// slots first, and the ones they assign are reloaded afterwards.
mod allocation;
mod analysis;
mod numbering;
use crate::{
    ast::{Expr, Local, Type},
    float::Float,
    flow::{Action, End, Graph},
    integer::{Integer, Rank},
    ir::{Instruction, Op, Scalar, Value},
    parser::{Function, InitialValue, Stmt},
};
pub use allocation::Pools;
pub use analysis::{Analysis, Fact};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default)]
pub enum Disabled {
    #[default]
    None,
    Constants,
    Copies,
    Numbering,
    Dead,
    Registers,
}

#[derive(Debug)]
pub enum Def<'a> {
    Inst(Instruction<'a>),
    Phi(Vec<(usize, Value)>),
}

#[derive(Debug)]
pub enum Exit {
    Go(usize),
    If(Value, usize, usize),
    Switch(Value, Vec<(u64, usize)>, usize),
    Return(Option<Value>),
}

impl Exit {
    pub fn successors(&self) -> Vec<usize> {
        match self {
            Self::Go(b) => vec![*b],
            Self::If(_, a, b) => vec![*a, *b],
            Self::Switch(_, cases, other) => cases.iter().map(|c| c.1).chain([*other]).collect(),
            Self::Return(_) => vec![],
        }
    }
    pub fn operand(&self) -> Option<Value> {
        match self {
            Self::If(v, ..) | Self::Switch(v, ..) => Some(*v),
            Self::Return(v) => *v,
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum OpaqueKind<'a> {
    // The value of an expression; integer and pointer results are kept.
    Value(&'a Expr),
    // The address of an lvalue the IR does not model.
    Address(&'a Expr),
    // 0 or 1 for the truth of a floating expression.
    Truth(&'a Expr),
    Init(&'a Local, &'a [InitialValue]),
}

#[derive(Debug)]
pub struct Opaque<'a> {
    pub kind: OpaqueKind<'a>,
    // Promoted locals the code reads: frame offset, current value and type.
    pub spills: Vec<(usize, Value, Integer)>,
}

#[derive(Debug)]
pub enum Callee<'a> {
    Direct(&'a str),
    Indirect(Value),
}

#[derive(Debug)]
pub struct Call<'a> {
    pub callee: Callee<'a>,
    pub args: Vec<Value>,
    // For each argument, its floating type if it travels in a vector register.
    pub floats: Vec<Option<Float>>,
    pub result: &'a Type,
}

#[derive(Default)]
pub struct Block {
    pub phis: Vec<Value>,
    pub code: Vec<Value>,
    // The last definition of each promoted variable on the outgoing edge.
    names: BTreeMap<usize, Value>,
    inputs: BTreeMap<usize, Value>,
    pub exit: Option<Exit>,
}

pub struct Ssa<'a> {
    pub types: Vec<Integer>,
    pub defs: Vec<Def<'a>>,
    pub blocks: Vec<Block>,
    pub entry: usize,
    pub opaques: Vec<Opaque<'a>>,
    pub calls: Vec<Call<'a>>,
    pub strings: Vec<&'a Expr>,
    // Record copies: destination address, source address, size in bytes.
    pub copies: Vec<(Value, Value, usize)>,
    // Global objects and functions named by Symbol instructions.
    pub symbols: Vec<&'a Expr>,
    // Frame offsets of promoted locals and parameters.
    pub promoted: BTreeSet<usize>,
    pending: Vec<(usize, usize, Integer, Value)>,
    next_temporary: usize,
}

// Pointers are unsigned words.
pub const WORD: Integer = Integer::new(Rank::Long, true);
const SIGNED_WORD: Integer = Integer::new(Rank::Long, false);

// The SSA type of a value: integers keep their type, pointers are words, and
// float and double hold their bits zero-extended to 64 bits.
pub fn scalar(t: &Type) -> Option<Integer> {
    if t.qualifiers().volatile {
        return None;
    }
    match t.bare() {
        Type::Integer(i) => Some(*i),
        Type::Pointer(_) => Some(WORD),
        Type::Float(Float::Single) => Some(Integer::new(Rank::Int, true)),
        Type::Float(Float::Double) => Some(Integer::new(Rank::LongLong, true)),
        _ => None,
    }
}
fn kind(t: &Type) -> Option<Scalar> {
    scalar(t)?;
    Some(match t.bare() {
        Type::Float(f) => Scalar::Float(*f),
        _ => Scalar::Int(scalar(t)?),
    })
}
fn floating(t: &Type) -> Option<Float> {
    match kind(&t.clone().decay())? {
        Scalar::Float(f) => Some(f),
        Scalar::Int(_) => None,
    }
}
fn one(f: Float) -> u64 {
    match f {
        Float::Single => 1.0f32.to_bits() as u64,
        _ => 1.0f64.to_bits(),
    }
}

// Visits every expression, including those inside statement expressions.
fn walk<'e>(e: &'e Expr, f: &mut impl FnMut(&'e Expr)) {
    f(e);
    match e {
        Expr::Alloca(a)
        | Expr::VaEnd(a)
        | Expr::VaArg(a, _)
        | Expr::VaStart(a, _)
        | Expr::Cast(a, _)
        | Expr::Deref(a, _)
        | Expr::Address(a)
        | Expr::Member(a, _)
        | Expr::BitField(a, _)
        | Expr::Unary(_, a)
        | Expr::StackRestore(a)
        | Expr::Update { target: a, .. } => walk(a, f),
        Expr::VaCopy(a, b)
        | Expr::Assign(a, b)
        | Expr::Comma(a, b)
        | Expr::Binary(_, a, b)
        | Expr::Distance(a, b, _)
        | Expr::Offset {
            base: a, index: b, ..
        } => {
            walk(a, f);
            walk(b, f);
        }
        Expr::Conditional(a, b, c, _) => {
            walk(a, f);
            walk(b, f);
            walk(c, f);
        }
        Expr::Call(callee, args, _, _) => {
            walk(callee, f);
            for (a, _) in args {
                walk(a, f);
            }
        }
        Expr::Compound(_, entries) => entries.iter().for_each(|v| walk(&v.expr, f)),
        Expr::Statements(body, result) => {
            body.iter().for_each(|s| statements(s, f));
            if let Some(r) = result {
                walk(r, f);
            }
        }
        _ => {}
    }
}

fn statements<'e>(s: &'e Stmt, f: &mut impl FnMut(&'e Expr)) {
    match s {
        Stmt::Block(items) => items.iter().for_each(|s| statements(s, f)),
        Stmt::Eval(e) | Stmt::IndirectJump(e) | Stmt::Return(Some(e)) => walk(e, f),
        Stmt::Initialize(_, entries) => entries.iter().for_each(|v| walk(&v.expr, f)),
        Stmt::If(c, a, b) => {
            walk(c, f);
            statements(a, f);
            if let Some(b) = b {
                statements(b, f);
            }
        }
        Stmt::Switch { value, body, .. } => {
            walk(value, f);
            statements(body, f);
        }
        Stmt::Loop {
            init,
            cond,
            step,
            body,
            ..
        } => {
            if let Some(i) = init {
                statements(i, f);
            }
            if let Some(c) = cond {
                walk(c, f);
            }
            if let Some(s) = step {
                walk(s, f);
            }
            statements(body, f);
        }
        Stmt::Label(_, body) => statements(body, f),
        Stmt::Jump(_) | Stmt::Return(None) => {}
    }
}

fn initialized<'s>(s: &'s Stmt, out: &mut Vec<&'s Local>) {
    match s {
        Stmt::Initialize(l, _) => out.push(l),
        Stmt::Block(items) => items.iter().for_each(|s| initialized(s, out)),
        Stmt::If(_, a, b) => {
            initialized(a, out);
            if let Some(b) = b {
                initialized(b, out);
            }
        }
        Stmt::Loop { init, body, .. } => {
            if let Some(i) = init {
                initialized(i, out);
            }
            initialized(body, out);
        }
        Stmt::Switch { body, .. } | Stmt::Label(_, body) => initialized(body, out),
        _ => {}
    }
}

// The local whose storage an lvalue designates, if any.
fn base_local(e: &Expr) -> Option<&Local> {
    match e {
        Expr::Local(l) | Expr::Compound(l, _) => Some(l),
        Expr::Member(b, _) | Expr::BitField(b, _) => base_local(b),
        _ => None,
    }
}

// Functions that return twice see frame slots that later code may have reused.
const RETURNS_TWICE: [&str; 6] = ["setjmp", "_setjmp", "sigsetjmp", "__sigsetjmp", "savectx", "vfork"];

type Arm<'s, 'a> = &'s mut dyn FnMut(&mut Ssa<'a>, &mut usize) -> Option<Value>;

impl<'a> Ssa<'a> {
    pub fn build(f: &'a Function) -> Option<Self> {
        if f.variadic || f.label_values || !(f.result == Type::Void || scalar(&f.result).is_some()) {
            return None;
        }
        // Constructs that move the stack pointer, resume twice or leave the
        // function from inside an expression keep the direct code generator.
        let mut unsupported = false;
        let mut taken = BTreeSet::new();
        statements(&f.body, &mut |e| match e {
            Expr::Alloca(_)
            | Expr::StackSave
            | Expr::StackRestore(_)
            | Expr::Statements(..)
            | Expr::LabelAddress(_)
            | Expr::VaStart(..) => unsupported = true,
            Expr::Function(name, _) if RETURNS_TWICE.contains(&name.as_str()) => unsupported = true,
            Expr::Address(lv) => {
                if let Some(l) = base_local(lv) {
                    taken.insert(l.offset);
                }
            }
            Expr::Compound(l, _) => {
                taken.insert(l.offset);
            }
            _ => {}
        });
        if unsupported {
            return None;
        }
        let mut promoted = BTreeSet::new();
        let mut candidate = |l: &Local| {
            if scalar(&l.ty).is_some() && !taken.contains(&l.offset) {
                promoted.insert(l.offset);
            }
        };
        for p in &f.params {
            candidate(p);
        }
        statements(&f.body, &mut |e| {
            if let Expr::Local(l) = e {
                candidate(l)
            }
        });
        let mut inits = Vec::new();
        initialized(&f.body, &mut inits);
        for l in inits {
            candidate(l);
        }
        let g = Graph::build(&f.body);
        let entry = g.blocks.len();
        let mut ir = Self {
            entry,
            blocks: (0..=entry).map(|_| Block::default()).collect(),
            defs: vec![],
            types: vec![],
            opaques: vec![],
            calls: vec![],
            strings: vec![],
            copies: vec![],
            symbols: vec![],
            promoted,
            pending: vec![],
            next_temporary: usize::MAX,
        };
        for p in &f.params {
            if ir.promoted.contains(&p.offset) {
                let v = ir.inst(entry, Op::Local(p.offset), scalar(&p.ty)?);
                ir.blocks[entry].names.insert(p.offset, v);
            }
        }
        ir.blocks[entry].exit = Some(Exit::Go(g.resolve(g.entry).ok()?));
        for (start, block) in g.blocks.iter().enumerate() {
            let mut b = start;
            for a in &block.actions {
                match a {
                    Action::Eval(e) => ir.effect(&mut b, e)?,
                    Action::Init(var, values) => {
                        if ir.promoted.contains(&var.offset) {
                            let [init] = *values else { return None };
                            if init.bits.is_some() || init.offset != 0 {
                                return None;
                            }
                            let v = ir.expr(&mut b, &init.expr)?;
                            ir.write(b, var.offset, scalar(&var.ty)?, v);
                        } else if let [init] = *values
                            && init.bits.is_none()
                            && init.offset == 0
                            && let Some(ty) = scalar(&var.ty)
                        {
                            let a = ir.inst(b, Op::Frame(var.offset), WORD);
                            let v = ir.expr(&mut b, &init.expr)?;
                            let v = ir.inst(b, Op::Convert(v), ty);
                            ir.inst(b, Op::Store(a, v), ty);
                        } else {
                            ir.opaque(&mut b, OpaqueKind::Init(var, values), Integer::INT);
                        }
                    }
                }
            }
            let exit = match &block.end {
                End::Return(Some(e)) => Exit::Return(Some(ir.expr(&mut b, e)?)),
                End::Return(None) => Exit::Return(None),
                End::Goto(t) => Exit::Go(g.resolve(*t).ok()?),
                End::If(e, x, y) => {
                    let c = ir.condition(&mut b, e)?;
                    Exit::If(c, g.resolve(*x).ok()?, g.resolve(*y).ok()?)
                }
                End::Switch(e, cases, d) => Exit::Switch(
                    ir.expr(&mut b, e)?,
                    cases
                        .iter()
                        .map(|(v, t)| Some((*v, g.resolve(*t).ok()?)))
                        .collect::<Option<_>>()?,
                    g.resolve(*d).ok()?,
                ),
                End::Indirect(_) => return None,
            };
            ir.blocks[b].exit = Some(exit);
        }
        let mut preds = vec![BTreeSet::new(); ir.blocks.len()];
        for (b, block) in ir.blocks.iter().enumerate() {
            for succ in block.exit.as_ref()?.successors() {
                preds[succ].insert(b);
            }
        }
        // Each incoming use gets a name before visiting predecessors. A loop
        // backedge can therefore point to an already-created, incomplete phi.
        while let Some((b, offset, ty, id)) = ir.pending.pop() {
            let mut incoming = vec![];
            for &pred in &preds[b] {
                incoming.push((pred, ir.read(pred, offset, ty)));
            }
            ir.defs[id] = Def::Phi(incoming);
        }
        Some(ir)
    }

    // Operands, including the promoted locals that opaque code reads.
    pub fn inputs(&self, op: &Op<'_>) -> Vec<Value> {
        match op {
            Op::Opaque(i) => self.opaques[*i].spills.iter().map(|s| s.1).collect(),
            Op::Copy(i) => vec![self.copies[*i].0, self.copies[*i].1],
            Op::Call(i) => {
                let call = &self.calls[*i];
                let mut inputs = call.args.clone();
                if let Callee::Indirect(v) = call.callee {
                    inputs.push(v);
                }
                inputs
            }
            op => op.inputs().collect(),
        }
    }
    // Instructions that must run even when their result is unused.
    pub fn effect_of(&self, v: Value) -> bool {
        matches!(
            &self.defs[v],
            Def::Inst(Instruction {
                op: Op::Store(..) | Op::Opaque(_) | Op::Call(_) | Op::Copy(_) | Op::Volatile(_),
                ..
            })
        )
    }

    fn new_block(&mut self) -> usize {
        self.blocks.push(Block::default());
        self.blocks.len() - 1
    }
    fn inst(&mut self, b: usize, op: Op<'a>, ty: Integer) -> Value {
        let id = self.defs.len();
        self.types.push(ty);
        self.defs.push(Def::Inst(Instruction { op, ty }));
        self.blocks[b].code.push(id);
        id
    }
    fn constant(&mut self, b: usize, n: u64, ty: Integer) -> Value {
        self.inst(b, Op::Constant(n), ty)
    }
    fn read(&mut self, b: usize, offset: usize, ty: Integer) -> Value {
        if let Some(v) = self.blocks[b]
            .names
            .get(&offset)
            .or(self.blocks[b].inputs.get(&offset))
        {
            return *v;
        }
        if b == self.entry {
            return self.constant(b, 0, ty);
        }
        let v = self.defs.len();
        self.types.push(ty);
        self.defs.push(Def::Phi(vec![]));
        self.blocks[b].inputs.insert(offset, v);
        self.blocks[b].phis.push(v);
        self.pending.push((b, offset, ty, v));
        v
    }
    fn write(&mut self, b: usize, offset: usize, ty: Integer, v: Value) -> Value {
        let v = self.inst(b, Op::Convert(v), ty);
        self.blocks[b].names.insert(offset, v);
        v
    }
    fn symbol(&mut self, b: usize, e: &'a Expr) -> Value {
        let name = |e: &Expr| match e {
            Expr::Global(n, _) | Expr::Function(n, _) => n.clone(),
            _ => unreachable!(),
        };
        let index = match self.symbols.iter().position(|s| name(s) == name(e)) {
            Some(i) => i,
            None => {
                self.symbols.push(e);
                self.symbols.len() - 1
            }
        };
        self.inst(b, Op::Symbol(index), WORD)
    }

    fn opaque(&mut self, b: &mut usize, kind: OpaqueKind<'a>, ty: Integer) -> Value {
        let mut reads = BTreeMap::new();
        let mut writes = BTreeMap::new();
        let promoted = &self.promoted;
        let mut visit = |e: &Expr| match e {
            Expr::Local(l) if promoted.contains(&l.offset) => {
                reads.insert(l.offset, scalar(&l.ty).unwrap());
            }
            // va_arg advances a va_list held in a pointer, as on wasm32.
            Expr::Assign(t, _)
            | Expr::Update { target: t, .. }
            | Expr::VaArg(t, _)
            | Expr::VaStart(t, _)
            | Expr::VaCopy(t, _)
            | Expr::VaEnd(t) => {
                if let Expr::Local(l) = &**t
                    && promoted.contains(&l.offset)
                {
                    writes.insert(l.offset, scalar(&l.ty).unwrap());
                }
            }
            _ => {}
        };
        match &kind {
            OpaqueKind::Value(e) | OpaqueKind::Address(e) | OpaqueKind::Truth(e) => walk(e, &mut visit),
            OpaqueKind::Init(_, entries) => entries.iter().for_each(|v| walk(&v.expr, &mut visit)),
        }
        let spills = reads
            .into_iter()
            .map(|(offset, t)| (offset, self.read(*b, offset, t), t))
            .collect();
        let index = self.opaques.len();
        self.opaques.push(Opaque { kind, spills });
        let v = self.inst(*b, Op::Opaque(index), ty);
        for (offset, t) in writes {
            let reloaded = self.inst(*b, Op::Reload(offset), t);
            self.blocks[*b].names.insert(offset, reloaded);
        }
        v
    }

    // An expression evaluated only for its side effects.
    fn effect(&mut self, b: &mut usize, e: &'a Expr) -> Option<()> {
        match e {
            Expr::Cast(x, Type::Void) => self.effect(b, x),
            Expr::Comma(l, r) => {
                self.effect(b, l)?;
                self.effect(b, r)
            }
            _ if scalar(&e.ty().decay()).is_some() || e.ty() == Type::Void => self.expr(b, e).map(|_| ()),
            // Record assignment between memory objects copies their bytes.
            Expr::Assign(target, value)
                if matches!(target.ty().bare(), Type::Record(_))
                    && !target.ty().qualifiers().volatile
                    && !value.ty().qualifiers().volatile
                    && self.plain(target)
                    && self.plain(value)
                    && target.ty().size() <= 256 =>
            {
                let d = self.address(b, target)?;
                let s = self.address(b, value)?;
                self.copies.push((d, s, target.ty().size()));
                self.inst(*b, Op::Copy(self.copies.len() - 1), Integer::INT);
                Some(())
            }
            _ => {
                self.opaque(b, OpaqueKind::Value(e), Integer::INT);
                Some(())
            }
        }
    }

    // A branch condition: any nonzero scalar is true.
    fn condition(&mut self, b: &mut usize, e: &'a Expr) -> Option<Value> {
        if let Some(f) = floating(&e.ty()) {
            let v = self.expr(b, e)?;
            let zero = self.constant(*b, 0, self.types[v]);
            return Some(self.inst(*b, Op::FloatBinary("!=", f, v, zero), Integer::INT));
        }
        if matches!(e.ty().bare(), Type::Float(_)) {
            return Some(self.opaque(b, OpaqueKind::Truth(e), Integer::INT));
        }
        self.expr(b, e)
    }
    fn truth(&mut self, b: &mut usize, e: &'a Expr) -> Option<Value> {
        let v = self.condition(b, e)?;
        let ty = self.types[v];
        let zero = self.constant(*b, 0, ty);
        Some(self.inst(*b, Op::Binary("!=", ty, v, zero), Integer::INT))
    }

    // Evaluates one of two arms into a fresh variable and joins the paths.
    fn join<'s>(&mut self, b: &mut usize, test: Value, ty: Integer, yes: Arm<'s, 'a>, no: Arm<'s, 'a>) -> Option<Value> {
        self.next_temporary -= 1;
        let var = self.next_temporary;
        let (t, f, j) = (self.new_block(), self.new_block(), self.new_block());
        self.blocks[*b].exit = Some(Exit::If(test, t, f));
        for (start, arm) in [(t, yes), (f, no)] {
            let mut cur = start;
            let v = arm(self, &mut cur)?;
            self.write(cur, var, ty, v);
            self.blocks[cur].exit = Some(Exit::Go(j));
        }
        *b = j;
        Some(self.read(j, var, ty))
    }

    fn address(&mut self, b: &mut usize, e: &'a Expr) -> Option<Value> {
        Some(match e {
            Expr::Local(l) if !self.promoted.contains(&l.offset) => self.inst(*b, Op::Frame(l.offset), WORD),
            Expr::Global(..) | Expr::Function(..) => self.symbol(*b, e),
            Expr::StringLiteral(..) => {
                self.strings.push(e);
                self.inst(*b, Op::String(self.strings.len() - 1), WORD)
            }
            Expr::Deref(p, _) => self.expr(b, p)?,
            Expr::Member(base, field) if field.offset == 0 => self.address(b, base)?,
            Expr::Member(base, field) => {
                let base = self.address(b, base)?;
                let offset = self.constant(*b, field.offset as u64, WORD);
                self.inst(*b, Op::Binary("+", WORD, base, offset), WORD)
            }
            _ => self.opaque(b, OpaqueKind::Address(e), WORD),
        })
    }

    // Memory the IR loads and stores directly, without volatile or bit-fields.
    fn plain(&self, e: &Expr) -> bool {
        match e {
            Expr::Local(l) => !self.promoted.contains(&l.offset),
            Expr::Global(..) | Expr::Deref(..) => true,
            Expr::Member(base, _) => self.plain(base),
            _ => false,
        }
    }
    fn plain_scalar(&self, e: &Expr) -> bool {
        scalar(&e.ty()).is_some() && self.plain(e)
    }
    // A volatile scalar object reached the same way as plain memory.
    fn plain_volatile(&self, e: &Expr) -> bool {
        e.ty().qualifiers().volatile && scalar(&e.ty().unqualified()).is_some() && self.plain(e)
    }

    // Calls the x86-64 code generator makes itself: integer and pointer
    // arguments in registers, an integer, pointer or void result.
    fn call(&mut self, b: &mut usize, e: &'a Expr) -> Option<Option<Value>> {
        let Expr::Call(callee, args, result, None) = e else {
            return Some(None);
        };
        let floats: Vec<Option<Float>> = args.iter().map(|(_, t)| floating(t)).collect();
        let sse = floats.iter().flatten().count();
        let native = crate::target::Target::current() == crate::target::Target::X86
            && args.len() - sse <= 6
            && sse <= 8
            && args.iter().all(|(_, t)| scalar(t).is_some())
            && (*result == Type::Void || scalar(result).is_some())
            && !matches!(&**callee, Expr::Function(n, _) if n == "alloca");
        if !native {
            return Some(None);
        }
        let callee = match &**callee {
            Expr::Function(name, _) => Callee::Direct(name),
            other => Callee::Indirect(self.expr(b, other)?),
        };
        let mut values = Vec::new();
        for (arg, _) in args {
            values.push(self.expr(b, arg)?);
        }
        let index = self.calls.len();
        self.calls.push(Call {
            callee,
            args: values,
            floats,
            result,
        });
        Some(Some(self.inst(*b, Op::Call(index), scalar(result).unwrap_or(Integer::INT))))
    }

    fn expr(&mut self, b: &mut usize, e: &'a Expr) -> Option<Value> {
        if let Some(v) = self.call(b, e)? {
            return Some(v);
        }
        let et = e.ty();
        if matches!(et.bare(), Type::Array(..) | Type::Function(_))
            && (self.plain(e) || matches!(e, Expr::Function(..) | Expr::StringLiteral(..)))
        {
            return self.address(b, e);
        }
        if et == Type::Void {
            let zero = |s: &mut Self, b: &mut usize| Some(s.constant(*b, 0, Integer::INT));
            return match e {
                Expr::Cast(x, _) => {
                    self.effect(b, x)?;
                    zero(self, b)
                }
                Expr::Comma(l, r) => {
                    self.effect(b, l)?;
                    self.expr(b, r)
                }
                Expr::Conditional(c, x, y, _) => {
                    let test = self.condition(b, c)?;
                    self.join(
                        b,
                        test,
                        Integer::INT,
                        &mut |s, b| {
                            s.effect(b, x)?;
                            zero(s, b)
                        },
                        &mut |s, b| {
                            s.effect(b, y)?;
                            zero(s, b)
                        },
                    )
                }
                _ => Some(self.opaque(b, OpaqueKind::Value(e), Integer::INT)),
            };
        }
        let Some(ty) = scalar(&et.clone().decay()) else {
            return Some(self.opaque(b, OpaqueKind::Value(e), Integer::INT));
        };
        let operand = |x: &Expr| scalar(&x.ty().decay()).is_some();
        let op = match e {
            Expr::Int(n, _) => Op::Constant(*n),
            Expr::Local(l) if self.promoted.contains(&l.offset) => return Some(self.read(*b, l.offset, ty)),
            Expr::Local(_) | Expr::Global(..) | Expr::Deref(..) | Expr::Member(..) if self.plain_scalar(e) => {
                Op::Load(self.address(b, e)?)
            }
            Expr::Local(_) | Expr::Global(..) | Expr::Deref(..) | Expr::Member(..) if self.plain_volatile(e) => {
                Op::Volatile(self.address(b, e)?)
            }
            Expr::Address(lv) => return self.address(b, lv),
            Expr::Cast(x, to) if operand(x) => {
                let (from, to) = (kind(&x.ty().decay())?, kind(to)?);
                let v = self.expr(b, x)?;
                match (from, to) {
                    (Scalar::Int(_), Scalar::Int(_)) => Op::Convert(v),
                    (a, c) if a == c => Op::Convert(v),
                    _ => Op::FloatCast(from, to, v),
                }
            }
            Expr::Unary(op, x) if let Some(f) = floating(&x.ty()) => {
                let v = self.expr(b, x)?;
                match op.as_str() {
                    "+" => Op::Convert(v),
                    "-" => {
                        let sign = self.constant(*b, if f == Float::Single { 1 << 31 } else { 1 << 63 }, ty);
                        Op::Binary("^", ty, v, sign)
                    }
                    "!" => {
                        let zero = self.constant(*b, 0, self.types[v]);
                        Op::FloatBinary("==", f, v, zero)
                    }
                    _ => return None,
                }
            }
            Expr::Unary(op, x) if operand(x) => Op::Unary(op, self.expr(b, x)?),
            Expr::Binary(op, l, r) if matches!(op.as_str(), "&&" | "||") => {
                let left = self.truth(b, l)?;
                let and = op == "&&";
                let fixed = self.constant(*b, u64::from(!and), Integer::INT);
                let mut rest = |s: &mut Self, b: &mut usize| s.truth(b, r);
                let mut keep = |_: &mut Self, _: &mut usize| Some(fixed);
                return if and {
                    self.join(b, left, Integer::INT, &mut rest, &mut keep)
                } else {
                    self.join(b, left, Integer::INT, &mut keep, &mut rest)
                };
            }
            Expr::Binary(op, l, r) if let Some(f) = floating(&l.ty()) => {
                let x = self.expr(b, l)?;
                Op::FloatBinary(op, f, x, self.expr(b, r)?)
            }
            Expr::Binary(op, l, r) if operand(l) && operand(r) => {
                let lt = scalar(&l.ty().decay())?;
                let x = self.expr(b, l)?;
                Op::Binary(op, lt, x, self.expr(b, r)?)
            }
            Expr::Offset {
                base,
                index,
                subtract,
            } if operand(index) => {
                let Type::Pointer(elem) = base.ty().decay() else {
                    return None;
                };
                let p = self.expr(b, base)?;
                let i = self.expr(b, index)?;
                let i = self.inst(*b, Op::Convert(i), SIGNED_WORD);
                let size = self.constant(*b, elem.size() as u64, WORD);
                let scaled = self.inst(*b, Op::Binary("*", WORD, i, size), WORD);
                Op::Binary(if *subtract { "-" } else { "+" }, WORD, p, scaled)
            }
            Expr::Distance(x, y, size) => {
                let x = self.expr(b, x)?;
                let y = self.expr(b, y)?;
                let d = self.inst(*b, Op::Binary("-", WORD, x, y), SIGNED_WORD);
                let size = self.constant(*b, *size as u64, SIGNED_WORD);
                Op::Binary("/", SIGNED_WORD, d, size)
            }
            Expr::Comma(l, r) => {
                self.effect(b, l)?;
                return self.expr(b, r);
            }
            Expr::Conditional(c, x, y, _) => {
                let test = self.condition(b, c)?;
                return self.join(b, test, ty, &mut |s, b| s.expr(b, x), &mut |s, b| s.expr(b, y));
            }
            Expr::Assign(target, value) if operand(value) => {
                if let Expr::Local(l) = &**target
                    && self.promoted.contains(&l.offset)
                {
                    let v = self.expr(b, value)?;
                    return Some(self.write(*b, l.offset, ty, v));
                }
                if !self.plain_scalar(target) && !self.plain_volatile(target) {
                    return Some(self.opaque(b, OpaqueKind::Value(e), ty));
                }
                let a = self.address(b, target)?;
                let v = self.expr(b, value)?;
                let v = self.inst(*b, Op::Convert(v), ty);
                self.inst(*b, Op::Store(a, v), ty);
                return Some(v);
            }
            Expr::Update {
                target,
                increment,
                post,
            } => {
                let float = floating(&target.ty());
                let step = match target.ty().decay() {
                    Type::Pointer(elem) => elem.size() as u64,
                    _ => float.map_or(1, one),
                };
                let local = match &**target {
                    Expr::Local(l) if self.promoted.contains(&l.offset) => Some(l.offset),
                    _ => None,
                };
                if local.is_none() && !self.plain_scalar(target) {
                    return Some(self.opaque(b, OpaqueKind::Value(e), ty));
                }
                let (old, address) = match local {
                    Some(offset) => (self.read(*b, offset, ty), None),
                    None => {
                        let a = self.address(b, target)?;
                        (self.inst(*b, Op::Load(a), ty), Some(a))
                    }
                };
                let one = self.constant(*b, step, ty);
                let sign = if *increment { "+" } else { "-" };
                let sum = match float {
                    Some(f) => self.inst(*b, Op::FloatBinary(sign, f, old, one), ty),
                    None => self.inst(*b, Op::Binary(sign, ty, old, one), ty),
                };
                let new = match (address, local) {
                    (Some(a), _) => {
                        let v = self.inst(*b, Op::Convert(sum), ty);
                        self.inst(*b, Op::Store(a, v), ty);
                        v
                    }
                    (None, Some(offset)) => self.write(*b, offset, ty, sum),
                    _ => unreachable!(),
                };
                return Some(if *post { old } else { new });
            }
            _ => return Some(self.opaque(b, OpaqueKind::Value(e), ty)),
        };
        Some(self.inst(*b, op, ty))
    }
}

// For bisecting miscompiles: CCOMPILER_SSA=lo-hi limits SSA to the functions
// whose position in the order of requests falls in the range; other functions
// use the direct code generator.
pub fn selected(name: &str) -> bool {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let Ok(range) = std::env::var("CCOMPILER_SSA") else {
        return true;
    };
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let (lo, hi) = range.split_once('-').unwrap_or((&range, &range));
    let inside = lo.parse().is_ok_and(|lo: usize| n >= lo) && hi.parse().is_ok_and(|hi: usize| n <= hi);
    if inside && std::env::var("CCOMPILER_SSA_TRACE").is_ok() {
        eprintln!("ssa {n} {name}");
    }
    inside
}

// Debugging aid: an environment variable limits how many times a transformation
// may fire, so a miscompile can be bisected to a single rewrite.
pub fn fuel(name: &str) -> bool {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local!(static USED: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new()));
    let Ok(limit) = std::env::var(name) else {
        return true;
    };
    let limit: usize = limit.parse().unwrap_or(usize::MAX);
    USED.with_borrow_mut(|used| {
        let n = used.entry(name.into()).or_insert(0);
        *n += 1;
        if *n == limit && std::env::var("CCOMPILER_SSA_TRACE").is_ok() {
            eprintln!("{name} last rewrite {n}");
        }
        *n <= limit
    })
}

pub fn describe(functions: &[Function], disabled: Disabled) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for f in functions {
        let Some(ir) = Ssa::build(f) else {
            writeln!(out, "{}: uses direct lowering", f.name).unwrap();
            continue;
        };
        let a = ir.analyze(disabled);
        let plan = a.allocate(&ir, Pools::native(disabled));
        writeln!(out, "{} (entry b{})", f.name, ir.entry).unwrap();
        for &b in &plan.order {
            writeln!(out, "  b{b}").unwrap();
            let block = &ir.blocks[b];
            for &v in block.phis.iter().chain(&block.code) {
                let note = if a.alias[v] != v {
                    format!("= v{}", a.alias[v])
                } else if !a.live.contains(&v) {
                    "dead".into()
                } else if let Fact::Constant(n) = a.facts[v] {
                    format!("constant {n}")
                } else {
                    plan.slots[v].map_or("effect".into(), |l| format!("{l:?}"))
                };
                writeln!(out, "    v{v} {:?}    {note}", ir.defs[v]).unwrap();
            }
            writeln!(out, "    {:?} -> {:?}", block.exit.as_ref().unwrap(), a.edges[b]).unwrap();
        }
        for (i, o) in ir.opaques.iter().enumerate() {
            let what = match &o.kind {
                OpaqueKind::Value(e) => format!("value {} {:?}", variant(e), e.ty()),
                OpaqueKind::Address(e) => format!("address {}", variant(e)),
                OpaqueKind::Truth(e) => format!("truth {}", variant(e)),
                OpaqueKind::Init(l, _) => format!("init {:?}", l.ty),
            };
            writeln!(out, "  opaque {i}: {what}, {} spills", o.spills.len()).unwrap();
        }
    }
    out
}

// The constructor name of an expression, for describing opaque code.
fn variant(e: &Expr) -> String {
    let debug = format!("{e:?}");
    debug.split(['(', ' ', '{']).next().unwrap_or_default().to_string()
}
