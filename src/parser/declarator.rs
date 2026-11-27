use super::*;

enum Derived {
    Pointer,
    Array(usize),
    Function {
        params: Vec<Declaration>,
        prototype: bool,
        variadic: bool,
    },
}

pub(super) struct Declaration {
    pub name: Option<String>,
    pub ty: Type,
    pub params: Vec<Declaration>,
}

impl Parser<'_> {
    // Collect operators from the identifier outward, then apply them to the base in reverse.
    fn derived(&mut self, abstract_ok: bool) -> Result<(Option<String>, Vec<Derived>), String> {
        let mut pointers = 0;
        while self.take("*") {
            pointers += 1;
        }
        let grouped = self.peek() == "("
            && !(abstract_ok
                && self
                    .tokens
                    .get(1)
                    .is_some_and(|w| *w == ")" || self.is_type_word(w)));
        let (name, mut ops) = if grouped {
            self.expect("(")?;
            let d = self.derived(abstract_ok)?;
            self.expect(")")?;
            d
        } else if abstract_ok && matches!(self.peek(), "," | ")" | "[" | "(") {
            (None, Vec::new())
        } else {
            (Some(self.identifier()?), Vec::new())
        };
        loop {
            if self.take("[") {
                let bound = if self.take("]") {
                    0
                } else {
                    let n = crate::constant::integer(&self.expression(1)?)?;
                    self.expect("]")?;
                    if n == 0 || n >= i32::MAX as u64 {
                        return Err("unsupported array bound".into());
                    }
                    n as usize
                };
                ops.push(Derived::Array(bound));
            } else if self.take("(") {
                let prototype = self.peek() != ")";
                let mut params = Vec::new();
                let mut variadic = false;
                if prototype {
                    loop {
                        if !params.is_empty() && self.take("...") {
                            variadic = true;
                            break;
                        }
                        self.take("register");
                        let base = self.base_type()?;
                        let mut p = self.declarator(base, true)?;
                        if p.ty == Type::Void {
                            if !params.is_empty() || p.name.is_some() || self.peek() != ")" {
                                return Err("invalid void parameter".into());
                            }
                            break;
                        }
                        p.ty = p.ty.decay();
                        params.push(p);
                        if !self.take(",") {
                            break;
                        }
                    }
                }
                self.expect(")")?;
                ops.push(Derived::Function {
                    params,
                    prototype,
                    variadic,
                });
            } else {
                break;
            }
        }
        ops.extend((0..pointers).map(|_| Derived::Pointer));
        Ok((name, ops))
    }

    pub(super) fn declarator(
        &mut self,
        mut ty: Type,
        abstract_ok: bool,
    ) -> Result<Declaration, String> {
        let (name, ops) = self.derived(abstract_ok)?;
        let mut names = Vec::new();
        for op in ops.into_iter().rev() {
            ty = match op {
                Derived::Pointer => Type::Pointer(Box::new(ty)),
                Derived::Array(n) => {
                    if ty.size() == 0
                        || ty
                            .size()
                            .checked_mul(n)
                            .is_none_or(|s| s >= i32::MAX as usize)
                    {
                        return Err("invalid array element type or size".into());
                    }
                    Type::Array(Box::new(ty), n)
                }
                Derived::Function {
                    params,
                    prototype,
                    variadic,
                } => {
                    if matches!(ty, Type::Function(_) | Type::Array(..)) {
                        return Err("invalid function return type".into());
                    }
                    let types = params.iter().map(|p| p.ty.clone()).collect();
                    names = params;
                    Type::Function(Signature {
                        result: Box::new(ty),
                        params: types,
                        prototype,
                        variadic,
                    })
                }
            };
        }
        Ok(Declaration {
            name,
            ty,
            params: names,
        })
    }
}
