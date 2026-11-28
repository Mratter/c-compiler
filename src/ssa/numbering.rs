use super::*;
use std::collections::HashMap;

impl Ssa<'_> {
    pub(super) fn number_values(
        &self,
        edges: &[BTreeSet<usize>],
        facts: &[Fact],
        alias: &mut [Value],
    ) {
        // Reverse postorder numbers support the iterative immediate-dominator
        // algorithm. Walking up idom always decreases the number.
        let mut order = vec![];
        let mut visited = BTreeSet::new();
        let mut work = vec![(self.entry, false)];
        while let Some((b, done)) = work.pop() {
            if done {
                order.push(b);
                continue;
            }
            if visited.insert(b) {
                work.push((b, true));
                work.extend(edges[b].iter().map(|&s| (s, false)));
            }
        }
        order.reverse();
        let n = self.blocks.len();
        let mut pos = vec![0; n];
        let mut pred = vec![vec![]; n];
        for (i, &b) in order.iter().enumerate() {
            pos[b] = i;
            for &s in &edges[b] {
                pred[s].push(b);
            }
        }
        let mut idom = vec![None; n];
        idom[self.entry] = Some(self.entry);
        loop {
            let mut changed = false;
            for &b in order.iter().skip(1) {
                let mut seen = pred[b].iter().copied().filter(|&p| idom[p].is_some());
                let Some(mut parent) = seen.next() else {
                    continue;
                };
                for mut p in seen {
                    while p != parent {
                        if pos[p] > pos[parent] {
                            p = idom[p].unwrap()
                        } else {
                            parent = idom[parent].unwrap()
                        }
                    }
                }
                if idom[b] != Some(parent) {
                    idom[b] = Some(parent);
                    changed = true
                }
            }
            if !changed {
                break;
            }
        }
        let mut children = vec![vec![]; n];
        for &b in order.iter().skip(1) {
            children[idom[b].unwrap()].push(b);
        }
        let mut available = HashMap::new();
        let mut keys = vec![vec![]; n];
        let mut walk = vec![(self.entry, false)];
        while let Some((b, done)) = walk.pop() {
            if done {
                for k in keys[b].drain(..) {
                    available.remove(&k);
                }
                continue;
            }
            walk.push((b, true));
            walk.extend(children[b].iter().map(|&s| (s, false)));
            for &v in &self.blocks[b].code {
                if alias[v] != v || matches!(facts[v], Fact::Constant(_)) {
                    continue;
                }
                let Def::Inst(i) = &self.defs[v] else {
                    unreachable!()
                };
                let root = |mut x: usize| {
                    while alias[x] != x {
                        x = alias[x]
                    }
                    x
                };
                let op = match i.op {
                    Op::Frame(_) | Op::Symbol(_) => i.op.clone(),
                    Op::FloatBinary(op, f, x, y) => Op::FloatBinary(op, f, root(x), root(y)),
                    Op::FloatCast(a, b, x) => Op::FloatCast(a, b, root(x)),
                    Op::Convert(x) => Op::Convert(root(x)),
                    Op::Unary(op, x) => Op::Unary(op, root(x)),
                    Op::Binary(op, ty, x, y) => {
                        let (mut x, mut y) = (root(x), root(y));
                        if x > y && matches!(op, "+" | "*" | "&" | "|" | "^" | "==" | "!=") {
                            std::mem::swap(&mut x, &mut y);
                        }
                        Op::Binary(op, ty, x, y)
                    }
                    _ => continue,
                };
                let key = Instruction { op, ty: i.ty };
                if let Some(&previous) = available.get(&key)
                    && super::fuel("CCOMPILER_FUEL_CSE")
                {
                    if std::env::var("CCOMPILER_SSA_TRACE").is_ok() {
                        eprintln!("cse v{v} -> v{previous} {:?}", key.op);
                    }
                    alias[v] = previous;
                } else {
                    available.insert(key.clone(), v);
                    keys[b].push(key);
                }
            }
        }
        for v in 0..alias.len() {
            while alias[v] != alias[alias[v]] {
                alias[v] = alias[alias[v]];
            }
        }
    }
}
