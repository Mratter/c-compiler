use super::*;
use crate::ir::Location;

impl Analysis {
    fn needs_location(&self, v: Value) -> bool {
        self.live.contains(&v) && !matches!(self.facts[v], Fact::Constant(_))
    }
    pub fn allocation(&self, ir: &Ssa<'_>, registers: usize) -> Vec<Option<Location>> {
        let n = ir.blocks.len();
        let mut incoming = vec![BTreeSet::new(); n];
        let mut outgoing = incoming.clone();
        let mut kills = incoming.clone();
        let mut reads = incoming.clone();
        let mut edge_reads = incoming.clone();
        for (b, block) in ir
            .blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| self.reachable[*b])
        {
            for &v in &block.phis {
                if !self.needs_location(v) {
                    continue;
                }
                kills[b].insert(v);
                let Def::Phi(args) = &ir.defs[v] else {
                    unreachable!()
                };
                for &(p, x) in args {
                    let x = self.alias[x];
                    if self.edges[p].contains(&b) && self.needs_location(x) {
                        edge_reads[p].insert(x);
                    }
                }
            }
            for &v in &block.code {
                if !self.needs_location(v) {
                    continue;
                }
                let Def::Inst(i) = &ir.defs[v] else {
                    unreachable!()
                };
                for x in i.op.inputs().map(|x| self.alias[x]) {
                    if self.needs_location(x) && !kills[b].contains(&x) {
                        reads[b].insert(x);
                    }
                }
                kills[b].insert(v);
            }
            let exit = block.exit.as_ref().unwrap();
            if (self.edges[b].len() > 1 || matches!(exit, Exit::Return(_)))
                && let Some(x) = exit.operand()
            {
                let x = self.alias[x];
                if self.needs_location(x) && !kills[b].contains(&x) {
                    reads[b].insert(x);
                }
            }
        }
        loop {
            let mut changed = false;
            for b in (0..n).filter(|b| self.reachable[*b]) {
                let mut out = edge_reads[b].clone();
                for succ in &self.edges[b] {
                    out.extend(&incoming[*succ]);
                }
                let mut live = reads[b].clone();
                live.extend(out.difference(&kills[b]));
                changed |= live != incoming[b];
                incoming[b] = live;
                outgoing[b] = out;
            }
            if !changed {
                break;
            }
        }
        let mut neighbors = vec![BTreeSet::new(); ir.defs.len()];
        for (b, block) in ir
            .blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| self.reachable[*b])
        {
            let mut live = std::mem::take(&mut outgoing[b]);
            let exit = block.exit.as_ref().unwrap();
            if (self.edges[b].len() > 1 || matches!(exit, Exit::Return(_)))
                && let Some(v) = exit.operand()
            {
                let v = self.alias[v];
                if self.needs_location(v) {
                    live.insert(v);
                }
            }
            for &v in block.code.iter().rev().chain(block.phis.iter().rev()) {
                if !self.needs_location(v) {
                    continue;
                }
                live.remove(&v);
                for &x in &live {
                    neighbors[v].insert(x);
                    neighbors[x].insert(v);
                }
                if let Def::Inst(i) = &ir.defs[v] {
                    live.extend(
                        i.op.inputs()
                            .map(|v| self.alias[v])
                            .filter(|&v| self.needs_location(v)),
                    );
                }
            }
        }
        let mut order: Vec<_> = self
            .live
            .iter()
            .copied()
            .filter(|&v| self.needs_location(v))
            .collect();
        order.sort_by_key(|&v| std::cmp::Reverse(neighbors[v].len()));
        let mut colors = vec![None; ir.defs.len()];
        for v in order {
            let occupied: BTreeSet<_> = neighbors[v].iter().filter_map(|&x| colors[x]).collect();
            colors[v] = (0..).find(|c| !occupied.contains(c));
        }
        colors
            .into_iter()
            .map(|c| {
                c.map(|i| {
                    if i < registers {
                        Location::Register(i)
                    } else {
                        Location::Spill(i - registers)
                    }
                })
            })
            .collect()
    }
}
