use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fact {
    Unknown,
    Constant(u64),
    Varying,
}
impl Fact {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, x) | (x, Self::Unknown) => x,
            (a, b) if a == b => a,
            _ => Self::Varying,
        }
    }
}
fn evaluate(inst: &Instruction<'_>, facts: &[Fact]) -> Fact {
    use Fact::*;
    let n = match inst.op {
        Op::Constant(n) => n,
        Op::Local(_)
        | Op::Global(_)
        | Op::Frame(_)
        | Op::Symbol(_)
        | Op::Load(_)
        | Op::Volatile(_)
        | Op::Store(..)
        | Op::Opaque(_)
        | Op::Call(_)
        | Op::String(_)
        | Op::Copy(_)
        | Op::FloatBinary(..)
        | Op::FloatCast(..)
        | Op::Reload(_) => return Varying,
        Op::Convert(v) => match facts[v] {
            Constant(n) => n,
            f => return f,
        },
        Op::Unary(op, v) => match facts[v] {
            Constant(n) => match op {
                "+" => n,
                "-" => n.wrapping_neg(),
                "!" => u64::from(n == 0),
                "~" => !n,
                _ => return Varying,
            },
            f => return f,
        },
        Op::Binary(op, i, a, b) => match (facts[a], facts[b]) {
            (Constant(x), Constant(y)) => match crate::constant::arithmetic(op, x, y, i) {
                Ok(n) => n,
                Err(_) => return Varying,
            },
            (Varying, _) | (_, Varying) => return Varying,
            _ => return Unknown,
        },
    };
    Constant(inst.ty.convert(n))
}

pub struct Analysis {
    pub facts: Vec<Fact>,
    pub edges: Vec<BTreeSet<usize>>,
    #[allow(dead_code)]
    pub reachable: Vec<bool>,
    pub alias: Vec<Value>,
    pub live: BTreeSet<Value>,
}

impl Ssa<'_> {
    pub fn analyze(&self, disabled: Disabled) -> Analysis {
        let n = self.blocks.len();
        let mut facts = vec![Fact::Unknown; self.defs.len()];
        let mut edges = vec![BTreeSet::new(); n];
        let mut reachable = vec![false; n];
        reachable[self.entry] = true;
        let mut uses = vec![BTreeSet::new(); self.defs.len()];
        for (b, block) in self.blocks.iter().enumerate() {
            for &v in block.phis.iter().chain(&block.code) {
                match &self.defs[v] {
                    Def::Phi(args) => {
                        for (_, x) in args {
                            uses[*x].insert(b);
                        }
                    }
                    Def::Inst(i) => {
                        for x in self.inputs(&i.op) {
                            uses[x].insert(b);
                        }
                    }
                }
            }
            if let Some(v) = block.exit.as_ref().unwrap().operand() {
                uses[v].insert(b);
            }
        }
        let mut queue = VecDeque::from([self.entry]);
        let mut queued = vec![false; n];
        queued[self.entry] = true;
        while let Some(b) = queue.pop_front() {
            queued[b] = false;
            let block = &self.blocks[b];
            let mut schedule = BTreeSet::new();
            for &v in block.phis.iter().chain(&block.code) {
                let f = match &self.defs[v] {
                    Def::Phi(args) => args
                        .iter()
                        .filter(|(p, _)| edges[*p].contains(&b))
                        .fold(Fact::Unknown, |f, (_, x)| f.join(facts[*x])),
                    Def::Inst(i) => evaluate(i, &facts),
                };
                let f = if matches!(disabled, Disabled::Constants)
                    && !matches!(
                        &self.defs[v],
                        Def::Inst(Instruction {
                            op: Op::Constant(_),
                            ..
                        })
                    ) {
                    Fact::Varying
                } else {
                    f
                };
                let f = f.join(facts[v]);
                if f != facts[v] {
                    facts[v] = f;
                    schedule.extend(uses[v].iter().copied());
                }
            }
            let exit = block.exit.as_ref().unwrap();
            let next = match exit {
                Exit::If(v, a, c) => match facts[*v] {
                    Fact::Constant(n) => vec![if n == 0 { *c } else { *a }],
                    Fact::Unknown => vec![],
                    _ => exit.successors(),
                },
                Exit::Switch(v, cases, d) => match facts[*v] {
                    Fact::Constant(n) => vec![cases.iter().find(|c| c.0 == n).map_or(*d, |c| c.1)],
                    Fact::Unknown => vec![],
                    _ => exit.successors(),
                },
                _ => exit.successors(),
            };
            for succ in next {
                if edges[b].insert(succ) {
                    reachable[succ] = true;
                    schedule.insert(succ);
                }
            }
            for t in schedule {
                if reachable[t] && !queued[t] {
                    queued[t] = true;
                    queue.push_back(t);
                }
            }
        }
        // Remove copies and trivial phis. Their input may become a copy only
        // after a predecessor is simplified, including through loop backedges.
        let mut alias: Vec<_> = (0..self.defs.len()).collect();
        while !matches!(disabled, Disabled::Copies) {
            let mut changed = false;
            for (b, block) in self
                .blocks
                .iter()
                .enumerate()
                .filter(|(b, _)| reachable[*b])
            {
                for &v in block.phis.iter().chain(&block.code) {
                    if alias[v] != v || matches!(facts[v], Fact::Constant(_)) {
                        continue;
                    }
                    let to = match &self.defs[v] {
                        Def::Phi(args) => {
                            let mut vs = args
                                .iter()
                                .filter(|(p, _)| edges[*p].contains(&b))
                                .map(|(_, v)| alias[*v])
                                .filter(|x| *x != v);
                            vs.next().filter(|first| vs.all(|x| x == *first))
                        }
                        Def::Inst(i) => match i.op {
                            Op::Convert(x) | Op::Unary("+", x) if self.types[x] == i.ty => {
                                Some(alias[x])
                            }
                            Op::Binary(op, _, x, y)
                                if self.types[x] == i.ty
                                    && matches!(
                                        (op, facts[y]),
                                        ("+" | "-" | "|" | "^" | "<<" | ">>", Fact::Constant(0))
                                            | ("*" | "/", Fact::Constant(1))
                                    ) =>
                            {
                                Some(alias[x])
                            }
                            _ => None,
                        },
                    };
                    if let Some(to) = to
                        && to != v
                        && super::fuel("CCOMPILER_FUEL_COPIES")
                    {
                        alias[v] = to;
                        changed = true;
                    }
                }
            }
            for v in 0..alias.len() {
                while alias[v] != alias[alias[v]] {
                    alias[v] = alias[alias[v]];
                }
            }
            if !changed {
                break;
            }
        }
        if !matches!(disabled, Disabled::Numbering) {
            self.number_values(&edges, &facts, &mut alias);
        }
        let mut live = BTreeSet::new();
        let mut pending = vec![];
        for (b, block) in self
            .blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| reachable[*b])
        {
            if matches!(disabled, Disabled::Dead) {
                pending.extend(block.code.iter().chain(&block.phis).map(|v| alias[*v]));
            }
            pending.extend(block.code.iter().filter(|v| self.effect_of(**v)).copied());
            let exit = block.exit.as_ref().unwrap();
            if (edges[b].len() > 1 || matches!(exit, Exit::Return(_)))
                && let Some(x) = exit.operand()
            {
                pending.push(alias[x]);
            }
        }
        let mut home = vec![0; self.defs.len()];
        for (b, block) in self.blocks.iter().enumerate() {
            for &v in &block.phis {
                home[v] = b;
            }
        }
        while let Some(v) = pending.pop() {
            if !live.insert(v) || matches!(facts[v], Fact::Constant(_)) {
                continue;
            }
            match &self.defs[v] {
                Def::Inst(i) => pending.extend(self.inputs(&i.op).into_iter().map(|v| alias[v])),
                Def::Phi(xs) => pending.extend(
                    xs.iter()
                        .filter(|(p, _)| edges[*p].contains(&home[v]))
                        .map(|(_, v)| alias[*v]),
                ),
            }
        }
        Analysis {
            facts,
            edges,
            reachable,
            alias,
            live,
        }
    }
}
