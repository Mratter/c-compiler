// GNU vector types (`__attribute__((vector_size(N)))`) as a record holding one
// array member. Operators work element by element and are lowered here to
// scalar operations on the members, like complex arithmetic.
use super::*;

impl Parser<'_> {
    pub(super) fn vector_type(&mut self, element: Type, bytes: usize) -> Result<Type, String> {
        let element = element.unqualified();
        if !element.arithmetic() || element.size() == 0 || bytes % element.size() != 0 || !bytes.is_power_of_two() {
            return Err("invalid vector element type or size".into());
        }
        if let Some((_, _, t)) = self.vectors.iter().find(|(e, b, _)| *e == element && *b == bytes) {
            return Ok(t.clone());
        }
        let record = Record::new(false, &mut self.records);
        let lanes = Type::Array(Box::new(element.clone()), Some(bytes / element.size()));
        record.define(vec![("__vector".into(), lanes, None, 0, 0)], bytes.min(16))?;
        let t = Type::Record(record);
        self.vectors.push((element, bytes, t.clone()));
        Ok(t)
    }
    // Element type and lane count when `t` is a vector type.
    pub(super) fn vector_of(&self, t: &Type) -> Option<(Type, usize)> {
        let bare = t.bare();
        self.vectors
            .iter()
            .find(|(_, _, v)| v == bare)
            .map(|(e, b, _)| (e.clone(), b / e.size()))
    }

    fn lanes(e: Expr) -> Expr {
        let Type::Record(r) = e.ty().bare().clone() else {
            unreachable!()
        };
        let field = r.field("__vector").unwrap();
        Expr::Member(Box::new(e), field)
    }
    // Keeps an operand in a temporary so each lane can read it.
    fn stash(&mut self, e: Expr, steps: &mut Vec<Expr>) -> Result<Local, String> {
        let t = self.temporary(e.ty().decay().unqualified())?;
        steps.push(Expr::Local(t.clone()).assign(e)?);
        Ok(t)
    }
    fn lane(&self, t: &Local, i: usize) -> Result<Expr, String> {
        if self.vector_of(&t.ty).is_some() {
            Self::lanes(Expr::Local(t.clone()))
                .binary("+", Expr::Int(i as u64, Integer::INT))?
                .dereference()
        } else {
            Ok(Expr::Local(t.clone()))
        }
    }
    fn build(&mut self, ty: Type, values: Vec<Expr>, steps: Vec<Expr>) -> Result<Expr, String> {
        let (element, _) = self.vector_of(&ty).unwrap();
        let entries = values
            .into_iter()
            .enumerate()
            .map(|(i, v)| InitialValue {
                bits: None,
                offset: i * element.size(),
                ty: element.clone(),
                expr: v.cast(element.clone()),
            })
            .collect();
        let value = Expr::Compound(self.temporary(ty)?, entries);
        Ok(steps
            .into_iter()
            .rev()
            .fold(value, |acc, s| Expr::Comma(Box::new(s), Box::new(acc))))
    }

    pub(super) fn vector_binary(&mut self, op: &str, a: Expr, b: Expr) -> Result<Expr, String> {
        let ty = if self.vector_of(&a.ty()).is_some() { a.ty() } else { b.ty() }.unqualified();
        let (element, n) = self.vector_of(&ty).unwrap();
        if matches!(op, "&&" | "||") {
            return Err("logical operators on vectors unsupported".into());
        }
        let mut steps = Vec::new();
        let scalar = |e: Expr| if self.vector_of(&e.ty()).is_some() { e } else { e.cast(element.clone()) };
        let (a, b) = (scalar(a), scalar(b));
        let (x, y) = (self.stash(a, &mut steps)?, self.stash(b, &mut steps)?);
        let compare = matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=");
        let result = if compare {
            // Comparisons give a vector of signed integers with all bits set for true.
            let rank = match element.size() {
                1 => integer::Rank::Char,
                2 => integer::Rank::Short,
                4 => integer::Rank::Int,
                _ => integer::Rank::LongLong,
            };
            self.vector_type(Type::Integer(Integer::new(rank, false)), element.size() * n)?
        } else {
            ty
        };
        let mut values = Vec::new();
        for i in 0..n {
            let v = self.lane(&x, i)?.binary(op, self.lane(&y, i)?)?;
            values.push(if compare { Expr::Unary("-".into(), Box::new(v)) } else { v });
        }
        self.build(result, values, steps)
    }

    pub(super) fn vector_unary(&mut self, op: &str, a: Expr) -> Result<Expr, String> {
        let ty = a.ty().unqualified();
        let (_, n) = self.vector_of(&ty).unwrap();
        let mut steps = Vec::new();
        let x = self.stash(a, &mut steps)?;
        let mut values = Vec::new();
        for i in 0..n {
            let lane = self.lane(&x, i)?;
            values.push(match op {
                "+" => lane,
                "-" | "~" => Expr::Unary(op.into(), Box::new(lane.promote())),
                _ => return Err(format!("operator '{op}' on a vector")),
            });
        }
        self.build(ty, values, steps)
    }

    // A cast to or from a vector reinterprets bytes of the same size.
    pub(super) fn vector_cast(&mut self, e: Expr, to: &Type) -> Result<Expr, String> {
        if *to == Type::Void {
            return Ok(e.cast(Type::Void));
        }
        if e.ty().size() != to.size() {
            return Err("vector cast between types of different sizes".into());
        }
        if e.ty().bare() == to.bare() {
            return Ok(e);
        }
        let mut steps = Vec::new();
        let t = self.stash(e, &mut steps)?;
        let value = Expr::Address(Box::new(Expr::Local(t)))
            .cast(Type::Pointer(Box::new(to.clone().unqualified())))
            .dereference()?;
        Ok(steps
            .into_iter()
            .rev()
            .fold(value, |acc, s| Expr::Comma(Box::new(s), Box::new(acc))))
    }

    // `v[i]` reads lane i.
    pub(super) fn vector_lanes(&self, e: Expr) -> Expr {
        Self::lanes(e)
    }
}
