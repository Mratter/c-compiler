mod allocation;
mod analysis;
mod numbering;
use crate::{
    ast::{Expr, Local, Type},
    flow::{Action, End, Graph},
    integer::Integer,
    ir::{Instruction, Op, Value},
    parser::Function,
};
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

#[derive(Default)]
pub struct Block {
    pub phis: Vec<Value>,
    pub code: Vec<Value>,
    // The last definition of each automatic object on the outgoing edge.
    names: BTreeMap<usize, Value>,
    inputs: BTreeMap<usize, Value>,
    pub exit: Option<Exit>,
}

pub struct Ssa<'a> {
    pub types: Vec<Integer>,
    pub defs: Vec<Def<'a>>,
    pub blocks: Vec<Block>,
    pub entry: usize,
    pending: Vec<(usize, usize, Integer, Value)>,
}

fn integer(t: &Type) -> Option<Integer> {
    if t.qualifiers().volatile {
        return None;
    }
    match t.bare() {
        Type::Integer(i) => Some(*i),
        _ => None,
    }
}

impl<'a> Ssa<'a> {
    pub fn build(f: &'a Function) -> Option<Self> {
        if f.variadic || !(f.result == Type::Void || integer(&f.result).is_some()) {
            return None;
        }
        let g = Graph::build(&f.body);
        let entry = g.blocks.len();
        let mut ir = Self {
            entry,
            blocks: (0..=entry).map(|_| Block::default()).collect(),
            defs: vec![],
            types: vec![],
            pending: vec![],
        };
        for p in &f.params {
            let v = ir.inst(entry, Op::Local(p.offset), integer(&p.ty)?);
            ir.blocks[entry].names.insert(p.offset, v);
        }
        ir.blocks[entry].exit = Some(Exit::Go(g.resolve(g.entry).ok()?));
        for (b, block) in g.blocks.iter().enumerate() {
            for a in &block.actions {
                match a {
                    Action::Eval(e) => {
                        ir.expr(b, e)?;
                    }
                    Action::Init(var, values) => {
                        let [init] = *values else { return None };
                        if init.bits.is_some() || init.offset != 0 {
                            return None;
                        }
                        let v = ir.expr(b, &init.expr)?;
                        ir.write(b, var, v)?;
                    }
                }
            }
            let exit = match &block.end {
                End::Return(Some(e)) => Exit::Return(Some(ir.expr(b, e)?)),
                End::Return(None) => Exit::Return(None),
                End::Goto(t) => Exit::Go(g.resolve(*t).ok()?),
                End::If(e, a, c) => {
                    Exit::If(ir.expr(b, e)?, g.resolve(*a).ok()?, g.resolve(*c).ok()?)
                }
                End::Indirect(_) => return None,
                End::Switch(e, cases, d) => Exit::Switch(
                    ir.expr(b, e)?,
                    cases
                        .iter()
                        .map(|(v, t)| Some((*v, g.resolve(*t).ok()?)))
                        .collect::<Option<_>>()?,
                    g.resolve(*d).ok()?,
                ),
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

    fn inst(&mut self, b: usize, op: Op<'a>, ty: Integer) -> Value {
        let id = self.defs.len();
        self.types.push(ty);
        self.defs.push(Def::Inst(Instruction { op, ty }));
        self.blocks[b].code.push(id);
        id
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
            return self.inst(b, Op::Constant(0), ty);
        }
        let v = self.defs.len();
        self.types.push(ty);
        self.defs.push(Def::Phi(vec![]));
        self.blocks[b].inputs.insert(offset, v);
        self.blocks[b].phis.push(v);
        self.pending.push((b, offset, ty, v));
        v
    }
    fn write(&mut self, b: usize, local: &Local, v: Value) -> Option<Value> {
        let v = self.inst(b, Op::Convert(v), integer(&local.ty)?);
        self.blocks[b].names.insert(local.offset, v);
        Some(v)
    }
    fn expr(&mut self, b: usize, e: &'a Expr) -> Option<Value> {
        let ty = integer(&e.ty())?;
        let op = match e {
            Expr::Local(l) => return Some(self.read(b, l.offset, ty)),
            Expr::Int(n, _) => Op::Constant(*n),
            Expr::Cast(x, _) => Op::Convert(self.expr(b, x)?),
            Expr::Unary(op, x) => Op::Unary(op, self.expr(b, x)?),
            Expr::Binary(op, l, r) if !matches!(op.as_str(), "&&" | "||") => {
                Op::Binary(op, integer(&l.ty())?, self.expr(b, l)?, self.expr(b, r)?)
            }
            Expr::Assign(l, r) => {
                let Expr::Local(var) = l.as_ref() else {
                    return None;
                };
                let v = self.expr(b, r)?;
                return self.write(b, var, v);
            }
            Expr::Update {
                target,
                increment,
                post,
            } => {
                let Expr::Local(var) = target.as_ref() else {
                    return None;
                };
                let old = self.read(b, var.offset, ty);
                let one = self.inst(b, Op::Constant(1), Integer::INT);
                let sum = self.inst(
                    b,
                    Op::Binary(if *increment { "+" } else { "-" }, ty, old, one),
                    ty,
                );
                let new = self.write(b, var, sum)?;
                return Some(if *post { old } else { new });
            }
            Expr::Comma(l, r) => {
                self.expr(b, l)?;
                return self.expr(b, r);
            }
            _ => return None,
        };
        Some(self.inst(b, op, ty))
    }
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
        let locations = a.allocation(
            &ir,
            if matches!(disabled, Disabled::Registers) {
                0
            } else {
                6
            },
        );
        writeln!(out, "{} (entry b{})", f.name, ir.entry).unwrap();
        for (b, block) in ir.blocks.iter().enumerate().rev() {
            writeln!(
                out,
                "  b{b} {}",
                if a.reachable[b] { "" } else { "unreachable" }
            )
            .unwrap();
            for &v in block.phis.iter().chain(&block.code) {
                let note = if a.alias[v] != v {
                    format!("= v{}", a.alias[v])
                } else if !a.live.contains(&v) {
                    "dead".into()
                } else if let Fact::Constant(n) = a.facts[v] {
                    format!("constant {n}")
                } else {
                    format!("{:?}", locations[v].unwrap())
                };
                writeln!(out, "    v{v} {:?}    {note}", ir.defs[v]).unwrap();
            }
            writeln!(
                out,
                "    {:?} -> {:?}",
                block.exit.as_ref().unwrap(),
                a.edges[b]
            )
            .unwrap();
        }
    }
    out
}
