use crate::{
    ast::{Expr, Type},
    integer::Integer,
};
use std::collections::HashMap;

pub type Value = usize;

// The C type of a scalar SSA value. Floating values are held as their bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scalar {
    Int(Integer),
    Float(crate::float::Float),
}
impl Scalar {
    pub fn ty(self) -> Type {
        match self {
            Self::Int(i) => Type::Integer(i),
            Self::Float(f) => Type::Float(f),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Op<'a> {
    Constant(u64),
    Local(usize),
    Global(&'a str),
    Convert(Value),
    Unary(&'a str, Value),
    Binary(&'a str, Integer, Value, Value),
    // Whole-function SSA only. The address of a frame object.
    Frame(usize),
    // The address of a global object or function, by index in the symbol table.
    Symbol(usize),
    Load(Value),
    // A load from a volatile object: it runs even when nothing reads it.
    Volatile(Value),
    // Stores its second operand at the first; the instruction type is the width.
    Store(Value, Value),
    // Code from the direct generator, by index in the opaque table.
    Opaque(usize),
    // A call with integer and pointer arguments, by index in the call table.
    Call(usize),
    // The address of a string literal, by index in the string table.
    String(usize),
    // Copies a record between two addresses, by index in the copy table.
    Copy(usize),
    // Arithmetic or a comparison on floating bits; comparisons give an int.
    FloatBinary(&'a str, crate::float::Float, Value, Value),
    // A conversion that involves a floating type.
    FloatCast(Scalar, Scalar, Value),
    // Reads a promoted local back from its frame slot after opaque code wrote it.
    Reload(usize),
}

impl Op<'_> {
    pub fn inputs(&self) -> impl Iterator<Item = Value> {
        let pair = match *self {
            Op::Convert(a) | Op::Unary(_, a) | Op::Load(a) | Op::Volatile(a) | Op::FloatCast(_, _, a) => {
                [Some(a), None]
            }
            Op::Binary(_, _, a, b) | Op::Store(a, b) | Op::FloatBinary(_, _, a, b) => [Some(a), Some(b)],
            _ => [None, None],
        };
        pair.into_iter().flatten()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Instruction<'a> {
    pub op: Op<'a>,
    pub ty: Integer,
}

// A region has one entry and no side effects. Its instructions are already in
// dominance order, so an index identifies the unique definition of a value.
#[derive(Default)]
pub struct Region<'a> {
    pub code: Vec<Instruction<'a>>,
    pub result: Value,
}

impl<'a> Region<'a> {
    fn lower(&mut self, expr: &'a Expr) -> Option<Value> {
        let ty = expr.ty();
        let Type::Integer(integer) = ty.bare() else {
            return None;
        };
        let op = match expr {
            Expr::Int(n, _) => Op::Constant(*n),
            Expr::Global(name, _) if !ty.qualifiers().volatile => Op::Global(name),
            Expr::Local(var) if !ty.qualifiers().volatile => Op::Local(var.offset),
            Expr::Cast(arg, _) => Op::Convert(self.lower(arg)?),
            Expr::Unary(op, arg) => Op::Unary(op, self.lower(arg)?),
            Expr::Binary(op, l, r) if !matches!(op.as_str(), "&&" | "||") => {
                let Type::Integer(i) = l.ty().decay() else {
                    return None;
                };
                Op::Binary(op, i, self.lower(l)?, self.lower(r)?)
            }
            _ => return None,
        };
        let id = self.code.len();
        self.code.push(Instruction { op, ty: *integer });
        Some(id)
    }

    pub fn from_expr(expr: &'a Expr) -> Option<Self> {
        if !matches!(expr, Expr::Cast(..) | Expr::Unary(..) | Expr::Binary(..)) {
            return None;
        }
        let mut region = Self::default();
        region.result = region.lower(expr)?;
        Some(region)
    }

    pub fn optimize(&self) -> Self {
        let mut out = Self::default();
        let mut names = Vec::with_capacity(self.code.len());
        let mut available = HashMap::new();
        for inst in &self.code {
            let op = match inst.op {
                Op::Unary(op, a) => Op::Unary(op, names[a]),
                Op::Convert(a) => Op::Convert(names[a]),
                Op::Binary(op, i, a, b) => {
                    let (mut a, mut b) = (names[a], names[b]);
                    if a > b && matches!(op, "+" | "*" | "&" | "|" | "^" | "==" | "!=") {
                        std::mem::swap(&mut a, &mut b);
                    }
                    Op::Binary(op, i, a, b)
                }
                ref op => op.clone(),
            };
            let folded = out.fold(&op, inst.ty).map(Op::Constant).unwrap_or(op);
            if let Some(alias) = out.identity(&folded, inst.ty) {
                names.push(alias);
                continue;
            }
            let value = Instruction {
                op: folded,
                ty: inst.ty,
            };
            let id = *available.entry(value.clone()).or_insert_with(|| {
                let id = out.code.len();
                out.code.push(value);
                id
            });
            names.push(id);
        }
        out.result = names[self.result];
        out
    }

    fn literal(&self, v: Value) -> Option<u64> {
        match self.code[v].op {
            Op::Constant(n) => Some(n),
            _ => None,
        }
    }
    fn fold(&self, op: &Op<'_>, ty: Integer) -> Option<u64> {
        let n = match *op {
            Op::Constant(v) => v,
            Op::Convert(v) => self.literal(v)?,
            Op::Unary(op, v) => {
                let n = self.literal(v)?;
                match op {
                    "+" => n,
                    "-" => n.wrapping_neg(),
                    "!" => u64::from(n == 0),
                    "~" => !n,
                    _ => return None,
                }
            }
            Op::Binary(op, i, a, b) => {
                crate::constant::arithmetic(op, self.literal(a)?, self.literal(b)?, i).ok()?
            }
            _ => return None,
        };
        Some(ty.convert(n))
    }
    fn identity(&self, op: &Op<'_>, ty: Integer) -> Option<Value> {
        let v = match *op {
            Op::Convert(v) | Op::Unary("+", v) => v,
            Op::Binary("+" | "-" | "|" | "^" | "<<" | ">>", _, a, b)
                if self.literal(b) == Some(0) =>
            {
                a
            }
            Op::Binary("+" | "|" | "^", _, a, b) if self.literal(a) == Some(0) => b,
            Op::Binary("*" | "/", _, a, b) if self.literal(b) == Some(1) => a,
            Op::Binary("*", _, a, b) if self.literal(a) == Some(1) => b,
            Op::Binary("|" | "&", _, a, b) if a == b => a,
            _ => return None,
        };
        (self.code[v].ty == ty).then_some(v)
    }

    pub fn allocation(&self, registers: usize) -> Vec<Option<Location>> {
        // Starting at the result also eliminates dead definitions left by folding.
        let mut last = vec![None; self.code.len()];
        last[self.result] = Some(self.code.len());
        for (id, inst) in self.code.iter().enumerate().rev() {
            if last[id].is_some() {
                for src in inst.op.inputs() {
                    last[src].get_or_insert(id);
                }
            }
        }
        let mut active: Vec<(usize, Location)> = Vec::new();
        let mut plan = Vec::with_capacity(last.len());
        for (id, end) in last.into_iter().enumerate() {
            let Some(end) = end else {
                plan.push(None);
                continue;
            };
            active.retain(|(last, _)| *last > id);
            let slot = (0..)
                .map(|i| {
                    if i < registers {
                        Location::Register(i)
                    } else {
                        Location::Spill(i - registers)
                    }
                })
                .find(|loc| active.iter().all(|(_, used)| used != loc))
                .unwrap();
            active.push((end, slot));
            plan.push(Some(slot));
        }
        plan
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Location {
    Register(usize),
    Spill(usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folds_in_the_c_type_and_reuses_pure_definitions() {
        let ty = Integer::INT;
        let ops = [
            Op::Local(4),
            Op::Constant(2),
            Op::Constant(3),
            Op::Binary("+", ty, 1, 2),
            Op::Binary("*", ty, 0, 3),
            Op::Binary("*", ty, 3, 0),
            Op::Binary("+", ty, 4, 5),
        ];
        let r = Region {
            code: ops.into_iter().map(|op| Instruction { op, ty }).collect(),
            result: 6,
        }
        .optimize();
        assert!(r.code.iter().any(|i| i.op == Op::Constant(5)));
        assert!(matches!(r.code[r.result].op,Op::Binary("+",_,a,b) if a==b));
        let slots = r.allocation(1);
        assert_eq!(slots.iter().flatten().count(), 4);
        assert!(slots.contains(&Some(Location::Spill(0))));
    }
}
