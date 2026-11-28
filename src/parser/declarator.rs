use super::*;

enum Derived {
    Pointer(Qualifiers),
    Array(Option<usize>, Qualifiers, bool),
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
    fn derived(
        &mut self,
        abstract_ok: bool,
        previous: Option<&[Declaration]>,
    ) -> Result<(Option<String>, Vec<Derived>), String> {
        self.attributes()?;
        let mut pointers = Vec::new();
        while self.take("*") {
            let mut q = Qualifiers::default();
            loop {
                if q.add(self.peek()) {
                    self.take(self.peek());
                } else if matches!(self.peek(), "__attribute__" | "__attribute") {
                    self.attributes()?;
                } else {
                    break;
                }
            }
            pointers.push(q);
        }
        let grouped = if self.peek() == "(" && abstract_ok {
            let saved = self.tokens;
            self.expect("(")?;
            self.attributes()?;
            let grouped = self.peek() != ")" && !self.starts_type();
            self.tokens = saved;
            grouped
        } else {
            self.peek() == "("
        };
        let (name, mut ops) = if grouped {
            self.expect("(")?;
            let d = self.derived(abstract_ok, previous)?;
            self.expect(")")?;
            d
        } else if abstract_ok && matches!(self.peek(), "," | ")" | "[" | "(" | ":") {
            (None, Vec::new())
        } else {
            (Some(self.identifier()?), Vec::new())
        };
        loop {
            if self.take("[") {
                let outer_param = previous.is_some() && ops.is_empty();
                let mut q = Qualifiers::default();
                let mut minimum = false;
                if outer_param {
                    loop {
                        if self.take("static") {
                            minimum = true;
                        } else if q.add(self.peek()) {
                            self.take(self.peek());
                        } else {
                            break;
                        }
                    }
                }
                let bound = if self.take("]") {
                    if minimum {
                        return Err("static parameter array needs a bound".into());
                    }
                    None
                } else if outer_param && self.peek() == "*" && self.tokens.get(1) == Some(&"]") {
                    self.expect("*")?;
                    self.expect("]")?;
                    None
                } else if outer_param
                    && self.tokens.get(1) == Some(&"]")
                    && previous.unwrap().iter().any(|p| {
                        p.name.as_deref() == Some(self.peek())
                            && matches!(p.ty.bare(), Type::Integer(_))
                    })
                {
                    self.take(self.peek());
                    self.expect("]")?;
                    None
                } else {
                    let bound = self.expression(1)?;
                    let n = match crate::constant::integer(&bound) {
                        Ok(n) => n,
                        // The outermost bound of a block-scope array may be a
                        // run-time value: a variable length array.
                        Err(_) if previous.is_none()
                            && ops.is_empty()
                            && name.is_some()
                            && self.scopes.len() > 1
                            && self.vla_bound.is_none()
                            && matches!(bound.ty().decay(), Type::Integer(_)) =>
                        {
                            self.vla_bound = Some(bound);
                            self.expect("]")?;
                            ops.push(Derived::Array(None, q, false));
                            continue;
                        }
                        Err(_) if outer_param => {
                            self.expect("]")?;
                            ops.push(Derived::Array(None, q, true));
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    self.expect("]")?;
                    if n >= i32::MAX as u64 {
                        return Err("unsupported array bound".into());
                    }
                    Some(n as usize)
                };
                ops.push(Derived::Array(bound, q, outer_param));
            } else if self.take("(") {
                let identifiers = self.peek() != ")"
                    && self.peek() != "register"
                    && !self.starts_type()
                    && crate::macros::identifier(self.peek());
                let prototype = self.peek() != ")" && !identifiers;
                let mut params = Vec::new();
                let mut variadic = false;
                if identifiers {
                    loop {
                        let name = self.identifier()?;
                        if params
                            .iter()
                            .any(|p: &Declaration| p.name.as_ref() == Some(&name))
                        {
                            return Err(format!("duplicate parameter '{name}'"));
                        }
                        params.push(Declaration {
                            name: Some(name),
                            ty: Type::Integer(Integer::INT),
                            params: vec![],
                        });
                        if !self.take(",") {
                            break;
                        }
                    }
                } else if prototype {
                    loop {
                        if !params.is_empty() && self.take("...") {
                            variadic = true;
                            break;
                        }
                        self.take("register");
                        let base = self.base_type()?;
                        let mut p = self.declarator_with_params(base, true, Some(&params))?;
                        if p.ty == Type::Void {
                            if !params.is_empty() || p.name.is_some() || self.peek() != ")" {
                                return Err("invalid void parameter".into());
                            }
                            break;
                        }
                        if matches!(p.ty, Type::Array(..) | Type::Function(_)) {
                            p.ty = p.ty.decay();
                        }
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
        ops.extend(pointers.into_iter().rev().map(Derived::Pointer));
        self.attributes()?;
        Ok((name, ops))
    }

    pub(super) fn declarator(
        &mut self,
        ty: Type,
        abstract_ok: bool,
    ) -> Result<Declaration, String> {
        self.declarator_with_params(ty, abstract_ok, None)
    }

    fn declarator_with_params(
        &mut self,
        mut ty: Type,
        abstract_ok: bool,
        previous: Option<&[Declaration]>,
    ) -> Result<Declaration, String> {
        let (name, ops) = self.derived(abstract_ok, previous)?;
        let mut names = Vec::new();
        for op in ops.into_iter().rev() {
            ty = match op {
                Derived::Pointer(q) => Type::Pointer(Box::new(ty)).qualified(q),
                Derived::Array(n, q, adjusted) => {
                    if !ty.complete()
                        || ty
                            .size()
                            .checked_mul(n.unwrap_or(0))
                            .is_none_or(|s| s >= i32::MAX as usize)
                    {
                        return Err("invalid array element type or size".into());
                    }
                    if adjusted {
                        Type::Pointer(Box::new(ty)).qualified(q)
                    } else {
                        Type::Array(Box::new(ty), n)
                    }
                }
                Derived::Function {
                    params,
                    prototype,
                    variadic,
                } => {
                    if matches!(ty, Type::Function(_) | Type::Array(..)) {
                        return Err("invalid function return type".into());
                    }
                    let types = params.iter().map(|p| p.ty.clone().unqualified()).collect();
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
