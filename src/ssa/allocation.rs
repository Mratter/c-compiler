// Linear-scan register allocation over live intervals.
//
// Blocks are laid out in reverse postorder and every phi, instruction and exit
// gets a position. A value's interval is the hull of its definition, its uses
// and every block boundary where it is live, so the result does not depend on
// the layout being structured. Values live across opaque code, which may use
// any caller-saved register, go to callee-saved registers or the stack.
use super::*;
use crate::ir::Location;

pub struct Pools {
    // Registers 0..caller survive nothing; caller..caller+callee survive calls.
    pub caller: usize,
    pub callee: usize,
}
impl Pools {
    pub fn native(disabled: Disabled) -> Self {
        if matches!(disabled, Disabled::Registers) {
            Self { caller: 0, callee: 0 }
        } else {
            Self { caller: 5, callee: 5 }
        }
    }
    // WebAssembly locals are unlimited and nothing clobbers them.
    pub fn unbounded() -> Self {
        Self {
            caller: usize::MAX / 2,
            callee: 0,
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub struct Allocation {
    pub order: Vec<usize>,
    pub slots: Vec<Option<Location>>,
    pub spills: usize,
    // The allocated values and their live interval hulls, kept so the
    // assignment can be checked.
    assigned: Vec<Value>,
    lo: Vec<usize>,
    hi: Vec<usize>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Allocation {
    // Pairs of values whose intervals overlap but share a location.
    pub fn conflicts(&self) -> Vec<(Value, Value)> {
        let mut out = vec![];
        for (i, &x) in self.assigned.iter().enumerate() {
            for &y in &self.assigned[i + 1..] {
                if self.slots[x] == self.slots[y] && self.lo[x] <= self.hi[y] && self.lo[y] <= self.hi[x] {
                    out.push((x, y));
                }
            }
        }
        out
    }
}

impl Analysis {
    pub fn allocate(&self, ir: &Ssa<'_>, pools: Pools) -> Allocation {
        let n = ir.blocks.len();
        let alias = |v: Value| self.alias[v];
        // Reverse postorder of the reachable blocks.
        let mut order = vec![];
        let mut seen = vec![false; n];
        let mut work = vec![(ir.entry, false)];
        while let Some((b, done)) = work.pop() {
            if done {
                order.push(b);
            } else if !seen[b] {
                seen[b] = true;
                work.push((b, true));
                for &s in self.edges[b].iter().rev() {
                    work.push((s, false));
                }
            }
        }
        order.reverse();
        let mut preds = vec![vec![]; n];
        for &b in &order {
            for &s in &self.edges[b] {
                preds[s].push(b);
            }
        }
        // Values that something reads, after copy propagation.
        let needs = |v: Value| self.live.contains(&v) && !matches!(self.facts[v], Fact::Constant(_));
        let mut used = vec![false; ir.defs.len()];
        let exit_operand = |b: usize| {
            let exit = ir.blocks[b].exit.as_ref().unwrap();
            if self.edges[b].len() > 1 || matches!(exit, Exit::Return(_)) {
                exit.operand().map(alias)
            } else {
                None
            }
        };
        let phi_arg = |phi: Value, pred: usize| match &ir.defs[phi] {
            Def::Phi(args) => alias(args.iter().find(|(p, _)| *p == pred).unwrap().1),
            _ => unreachable!(),
        };
        for &b in &order {
            for &v in &ir.blocks[b].code {
                if let Def::Inst(i) = &ir.defs[v]
                    && self.live.contains(&v)
                {
                    for x in ir.inputs(&i.op) {
                        used[alias(x)] = true;
                    }
                }
            }
            if let Some(x) = exit_operand(b) {
                used[x] = true;
            }
            for &s in &self.edges[b] {
                for &phi in &ir.blocks[s].phis {
                    if needs(phi) {
                        used[phi_arg(phi, b)] = true;
                    }
                }
            }
        }
        let wanted = |v: Value| needs(v) && used[v] && alias(v) == v;
        // Positions: block start (phis), one per instruction, block end (exit).
        let mut start = vec![0; n];
        let mut end = vec![0; n];
        let mut at = vec![0; ir.defs.len()];
        let mut clobbers = vec![];
        let mut pos = 0;
        for &b in &order {
            start[b] = pos;
            for &v in &ir.blocks[b].phis {
                at[v] = pos;
            }
            pos += 1;
            for &v in &ir.blocks[b].code {
                at[v] = pos;
                if matches!(&ir.defs[v], Def::Inst(Instruction { op: Op::Opaque(_) | Op::Call(_), .. })) {
                    clobbers.push(pos);
                }
                pos += 1;
            }
            end[b] = pos;
            pos += 1;
        }
        // Block liveness by backward dataflow.
        let mut live_in = vec![BTreeSet::new(); n];
        let mut live_out = vec![BTreeSet::new(); n];
        loop {
            let mut changed = false;
            for &b in order.iter().rev() {
                let mut out = BTreeSet::new();
                for &s in &self.edges[b] {
                    for &x in &live_in[s] {
                        if !ir.blocks[s].phis.contains(&x) {
                            out.insert(x);
                        }
                    }
                    for &phi in &ir.blocks[s].phis {
                        if wanted(phi) {
                            let x = phi_arg(phi, b);
                            if wanted(x) {
                                out.insert(x);
                            }
                        }
                    }
                }
                let mut live = out.clone();
                if let Some(x) = exit_operand(b)
                    && wanted(x)
                {
                    live.insert(x);
                }
                for &v in ir.blocks[b].code.iter().rev() {
                    live.remove(&v);
                    if let Def::Inst(i) = &ir.defs[v]
                        && self.live.contains(&v)
                    {
                        for x in ir.inputs(&i.op) {
                            if wanted(alias(x)) {
                                live.insert(alias(x));
                            }
                        }
                    }
                }
                for &v in &ir.blocks[b].phis {
                    live.insert(v);
                }
                changed |= live != live_in[b] || out != live_out[b];
                live_in[b] = live;
                live_out[b] = out;
            }
            if !changed {
                break;
            }
        }
        // Interval hulls.
        let mut lo = vec![usize::MAX; ir.defs.len()];
        let mut hi = vec![0; ir.defs.len()];
        let touch = |v: Value, p: usize, lo: &mut Vec<usize>, hi: &mut Vec<usize>| {
            lo[v] = lo[v].min(p);
            hi[v] = hi[v].max(p);
        };
        for &b in &order {
            for &v in ir.blocks[b].phis.iter().chain(&ir.blocks[b].code) {
                if wanted(v) {
                    touch(v, at[v], &mut lo, &mut hi);
                }
            }
            for &v in &ir.blocks[b].phis {
                if wanted(v) {
                    // The copies into a phi happen at the end of each predecessor.
                    for &p in &preds[b] {
                        touch(v, end[p], &mut lo, &mut hi);
                    }
                }
            }
            for &v in &ir.blocks[b].code {
                if let Def::Inst(i) = &ir.defs[v]
                    && self.live.contains(&v)
                {
                    for x in ir.inputs(&i.op) {
                        if wanted(alias(x)) {
                            touch(alias(x), at[v], &mut lo, &mut hi);
                        }
                    }
                }
            }
            if let Some(x) = exit_operand(b)
                && wanted(x)
            {
                touch(x, end[b], &mut lo, &mut hi);
            }
            for &v in &live_in[b] {
                touch(v, start[b], &mut lo, &mut hi);
            }
            for &v in &live_out[b] {
                touch(v, end[b], &mut lo, &mut hi);
            }
        }
        let mut values: Vec<Value> = (0..ir.defs.len()).filter(|&v| wanted(v) && lo[v] != usize::MAX).collect();
        values.sort_by_key(|&v| (lo[v], v));
        let crosses = |v: Value| clobbers.iter().any(|&c| lo[v] < c && c < hi[v]);
        let total = pools.caller.saturating_add(pools.callee);
        let mut free: BTreeSet<usize> = if total < usize::MAX / 4 {
            (0..total).collect()
        } else {
            BTreeSet::new()
        };
        let mut next_unbounded = 0;
        let mut active: Vec<Value> = vec![];
        let mut slots: Vec<Option<Location>> = vec![None; ir.defs.len()];
        // Spilled values get stack slots afterwards: an evicted value occupies
        // its slot over its whole interval, not only from the eviction on.
        const SPILLED: Location = Location::Spill(usize::MAX);
        for &v in &values {
            // Release intervals that ended before this one starts.
            active.retain(|&a| {
                if hi[a] < lo[v] {
                    if let Some(Location::Register(r)) = slots[a] {
                        free.insert(r);
                    }
                    false
                } else {
                    true
                }
            });
            if total >= usize::MAX / 4 {
                let r = free.pop_first().unwrap_or_else(|| {
                    next_unbounded += 1;
                    next_unbounded - 1
                });
                slots[v] = Some(Location::Register(r));
                active.push(v);
                continue;
            }
            let survives = crosses(v);
            let allowed = |r: usize| r >= pools.caller || !survives;
            let pick = free.iter().copied().find(|&r| allowed(r) && r < pools.caller)
                .or_else(|| free.iter().copied().find(|&r| allowed(r)));
            if let Some(r) = pick {
                free.remove(&r);
                slots[v] = Some(Location::Register(r));
                active.push(v);
                continue;
            }
            // Evict the active interval that ends last if this one ends sooner
            // and could use its register.
            let victim = active
                .iter()
                .copied()
                .filter(|&a| matches!(slots[a], Some(Location::Register(r)) if allowed(r)))
                .max_by_key(|&a| hi[a]);
            match victim {
                Some(a) if hi[a] > hi[v] => {
                    slots[v] = slots[a];
                    slots[a] = Some(SPILLED);
                }
                _ => slots[v] = Some(SPILLED),
            }
            active.push(v);
        }
        let mut spills = 0;
        let mut free_spills: BTreeSet<usize> = BTreeSet::new();
        let mut held: Vec<(usize, usize)> = vec![];
        let assigned = values.clone();
        let spilled: Vec<Value> = values.iter().copied().filter(|&v| slots[v] == Some(SPILLED)).collect();
        for v in spilled {
            held.retain(|&(end, s)| {
                if end < lo[v] {
                    free_spills.insert(s);
                    false
                } else {
                    true
                }
            });
            let s = free_spills.pop_first().unwrap_or_else(|| {
                spills += 1;
                spills - 1
            });
            slots[v] = Some(Location::Spill(s));
            held.push((hi[v], s));
        }
        // Copy-propagated values share their root's location.
        for v in 0..ir.defs.len() {
            if alias(v) != v && slots[v].is_none() {
                slots[v] = slots[alias(v)];
            }
        }
        Allocation {
            order,
            slots,
            spills,
            assigned,
            lo,
            hi,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn functions(source: &str) -> crate::parser::Unit {
        let tokens = crate::preprocess::process(source, std::path::Path::new("t.c"), &[], &[]).unwrap();
        let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
        crate::parser::parse(&tokens, Default::default()).unwrap()
    }

    // Many values live across calls force evictions and spills; no two
    // overlapping intervals may share a register or a stack slot.
    #[test]
    fn overlapping_intervals_never_share_a_location() {
        let mut body = String::from("int g(int); int f(int n) { int s = 0;");
        for i in 0..24 {
            body += &format!("int a{i} = g(n + {i});");
        }
        body += "for (int i = 0; i < n; i++) { s += g(i)";
        for i in 0..24 {
            body += &format!(" + a{i} * {}", i + 1);
        }
        body += "; if (s & 1) s ^= a3; }";
        for i in 0..24 {
            body += &format!("s += a{i};");
        }
        body += "return s; }";
        let unit = functions(&body);
        let f = unit.functions.iter().find(|f| f.name == "f").unwrap();
        let ir = Ssa::build(f).expect("SSA form");
        let a = ir.analyze(Disabled::None);
        let plan = a.allocate(&ir, Pools::native(Disabled::None));
        assert!(plan.spills > 0, "the test needs register pressure");
        assert_eq!(plan.conflicts(), vec![]);
    }
}
