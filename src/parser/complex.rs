// C99 complex types as a record of two floating members. The parser lowers
// every complex operation to real arithmetic on the two parts, so neither back
// end has a complex type. The record has the same System V classification as
// the complex type it stands for, so calls to libm pass it correctly.
use super::*;

fn zero(f: Float) -> Expr {
    if f == Float::Extended && crate::target::Target::current() == crate::target::Target::Wasm {
        Expr::Quad(0, 0)
    } else if f == Float::Extended {
        Expr::Extended(0, 0)
    } else {
        Expr::Float(0, f)
    }
}
fn is_zero(e: &Expr) -> bool {
    matches!(e, Expr::Float(0, _) | Expr::Extended(0, 0) | Expr::Quad(0, 0))
}

impl Parser<'_> {
    pub(super) fn complex_type(&mut self, f: Float) -> Result<Type, String> {
        if let Some((_, t)) = self.complex.iter().find(|(g, _)| *g == f) {
            return Ok(t.clone());
        }
        let record = Record::new(false, &mut self.records);
        record.define(
            vec![
                ("__real".into(), Type::Float(f), None, 0, 0),
                ("__imag".into(), Type::Float(f), None, 0, 0),
            ],
            0,
        )?;
        let t = Type::Record(record);
        self.complex.push((f, t.clone()));
        Ok(t)
    }
    // The element type when `t` is a complex type.
    pub(super) fn complex_of(&self, t: &Type) -> Option<Float> {
        let bare = t.bare();
        self.complex.iter().find(|(_, c)| c == bare).map(|(f, _)| *f)
    }

    // A complex value from its two parts.
    pub(super) fn make_complex(&mut self, f: Float, re: Expr, im: Expr) -> Result<Expr, String> {
        let ty = self.complex_type(f)?;
        let entries = vec![
            InitialValue {
                bits: None,
                offset: 0,
                ty: Type::Float(f),
                expr: re.cast(Type::Float(f)),
            },
            InitialValue {
                bits: None,
                offset: Type::Float(f).size(),
                ty: Type::Float(f),
                expr: im.cast(Type::Float(f)),
            },
        ];
        if self.scopes.len() == 1 {
            let name = format!(".Lliteral{}", self.label());
            let data = self.static_data(&name, entries)?;
            self.globals.insert(
                name.clone(),
                Object {
                    align: 0,
                    extent: 0,
                    ty: ty.clone(),
                    internal: true,
                    defined: true,
                    value: Some(data),
                },
            );
            return Ok(Expr::StaticLiteral(name, ty));
        }
        Ok(Expr::Compound(self.temporary(ty)?, entries))
    }

    // The real and imaginary parts of `e` as floating type `f`. Each part is
    // an expression that may be evaluated once.
    fn parts(&mut self, e: Expr, f: Float) -> Result<(Expr, Expr), String> {
        let Some(g) = self.complex_of(&e.ty()) else {
            return Ok((e.cast(Type::Float(f)), zero(f)));
        };
        let field = |s: &Self, name: &str| {
            let Type::Record(r) = s.complex.iter().find(|(h, _)| *h == g).unwrap().1.clone() else {
                unreachable!()
            };
            r.field(name).unwrap()
        };
        let (re_field, im_field) = (field(self, "__real"), field(self, "__imag"));
        // A complex constant at file scope: rebuild its parts from the data.
        if let Expr::StaticLiteral(name, _) = &e
            && let Some(data) = self.globals.get(name).and_then(|o| o.value.as_ref())
            && data.iter().all(|d| d.value.symbol.is_none())
        {
            let size = Type::Float(g).size();
            let part = |offset: usize| {
                let Some(d) = data.iter().find(|d| d.offset == offset) else {
                    return zero(g);
                };
                match g {
                    Float::Extended if crate::target::Target::current() == crate::target::Target::Wasm => {
                        Expr::Quad(d.value.high, d.value.bits)
                    }
                    Float::Extended => Expr::Extended(d.value.high as u16, d.value.bits),
                    _ => Expr::Float(d.value.bits, g),
                }
            };
            return Ok((part(0).cast(Type::Float(f)), part(size).cast(Type::Float(f))));
        }
        if let Expr::Compound(_, entries) = e {
            let mut entries = entries.into_iter();
            let re = entries.next().unwrap().expr;
            let im = entries.next().unwrap().expr;
            return Ok((re.cast(Type::Float(f)), im.cast(Type::Float(f))));
        }
        let simple = |e: &Expr| matches!(e, Expr::Local(_) | Expr::Global(..) | Expr::StaticLiteral(..));
        let base = if simple(&e) {
            e
        } else {
            // Evaluate the operand once; the real part runs the assignment.
            let ty = e.ty().unqualified();
            let t = self.temporary(ty)?;
            let saved = Expr::Local(t.clone()).assign(e)?;
            let re = Expr::Comma(
                Box::new(saved),
                Box::new(Expr::Member(Box::new(Expr::Local(t.clone())), re_field)),
            );
            let im = Expr::Member(Box::new(Expr::Local(t)), im_field);
            return Ok((re.cast(Type::Float(f)), im.cast(Type::Float(f))));
        };
        let duplicate = match &base {
            Expr::Local(l) => Expr::Local(l.clone()),
            Expr::Global(n, t) => Expr::Global(n.clone(), t.clone()),
            Expr::StaticLiteral(n, t) => Expr::StaticLiteral(n.clone(), t.clone()),
            _ => unreachable!(),
        };
        Ok((
            Expr::Member(Box::new(base), re_field).cast(Type::Float(f)),
            Expr::Member(Box::new(duplicate), im_field).cast(Type::Float(f)),
        ))
    }
    // Keeps a part in a temporary so it can appear twice.
    fn held(&mut self, e: Expr, steps: &mut Vec<Expr>) -> Result<Local, String> {
        let t = self.temporary(e.ty().decay())?;
        steps.push(Expr::Local(t.clone()).assign(e)?);
        Ok(t)
    }

    fn common_complex(&self, a: &Expr, b: &Expr) -> Float {
        let float = |e: &Expr| {
            self.complex_of(&e.ty()).or(match e.ty().decay() {
                Type::Float(f) => Some(f),
                _ => None,
            })
        };
        float(a).max(float(b)).unwrap_or(Float::Double)
    }

    // A binary operator with at least one complex operand.
    pub(super) fn complex_binary(&mut self, op: &str, a: Expr, b: Expr) -> Result<Expr, String> {
        let f = self.common_complex(&a, &b);
        let (ar, ai) = self.parts(a, f)?;
        let (br, bi) = self.parts(b, f)?;
        let add = |x: Expr, y: Expr, op: &str| -> Result<Expr, String> {
            if is_zero(&y) {
                Ok(x)
            } else if is_zero(&x) && op == "+" {
                Ok(y)
            } else if is_zero(&x) {
                Ok(Expr::Unary("-".into(), Box::new(y)))
            } else {
                x.binary(op, y)
            }
        };
        match op {
            "+" | "-" => {
                let re = add(ar, br, op)?;
                let im = add(ai, bi, op)?;
                self.make_complex(f, re, im)
            }
            "==" | "!=" => {
                let both = ar.binary("==", br)?.binary("&&", ai.binary("==", bi)?)?;
                Ok(if op == "==" {
                    both
                } else {
                    Expr::Unary("!".into(), Box::new(both))
                })
            }
            "*" | "/" => {
                let mut steps = Vec::new();
                let (a, b) = (self.held(ar, &mut steps)?, self.held(ai, &mut steps)?);
                let (c, d) = (self.held(br, &mut steps)?, self.held(bi, &mut steps)?);
                let v = |t: &Local| Expr::Local(t.clone());
                let (re, im) = if op == "*" {
                    (
                        v(&a).binary("*", v(&c))?.binary("-", v(&b).binary("*", v(&d))?)?,
                        v(&a).binary("*", v(&d))?.binary("+", v(&b).binary("*", v(&c))?)?,
                    )
                } else {
                    let n = self.held(v(&c).binary("*", v(&c))?.binary("+", v(&d).binary("*", v(&d))?)?, &mut steps)?;
                    (
                        v(&a).binary("*", v(&c))?.binary("+", v(&b).binary("*", v(&d))?)?.binary("/", v(&n))?,
                        v(&b).binary("*", v(&c))?.binary("-", v(&a).binary("*", v(&d))?)?.binary("/", v(&n))?,
                    )
                };
                let value = self.make_complex(f, re, im)?;
                Ok(steps
                    .into_iter()
                    .rev()
                    .fold(value, |acc, s| Expr::Comma(Box::new(s), Box::new(acc))))
            }
            _ => Err(format!("operator '{op}' on complex operands")),
        }
    }

    pub(super) fn complex_unary(&mut self, op: &str, e: Expr) -> Result<Expr, String> {
        let f = self.complex_of(&e.ty()).unwrap();
        let (re, im) = self.parts(e, f)?;
        let negate = |x: Expr| Expr::Unary("-".into(), Box::new(x));
        match op {
            "+" => self.make_complex(f, re, im),
            "-" => self.make_complex(f, negate(re), negate(im)),
            "~" => self.make_complex(f, re, negate(im)),
            "!" => Ok(Expr::Unary(
                "!".into(),
                Box::new(re.binary("!=", zero(f))?.binary("||", im.binary("!=", zero(f))?)?),
            )),
            _ => Err(format!("operator '{op}' on a complex operand")),
        }
    }

    // `e` converted to type `to`, either of which may be complex.
    pub(super) fn complex_convert(&mut self, e: Expr, to: &Type) -> Result<Expr, String> {
        match (self.complex_of(&e.ty()), self.complex_of(to)) {
            (_, Some(g)) if Some(g) == self.complex_of(&e.ty()) => Ok(e),
            (_, Some(g)) => {
                let (re, im) = self.parts(e, g)?;
                self.make_complex(g, re, im)
            }
            (Some(f), None) if *to == Type::Void => Ok(e.cast(Type::Void)).map(|e| {
                let _ = f;
                e
            }),
            (Some(f), None) => {
                let (re, _) = self.parts(e, f)?;
                Ok(re.cast(to.clone()))
            }
            (None, None) => Ok(e.cast(to.clone())),
        }
    }

    // __real__ and __imag__.
    pub(super) fn complex_part(&mut self, imaginary: bool, e: Expr) -> Result<Expr, String> {
        let Some(f) = self.complex_of(&e.ty()) else {
            return Ok(if imaginary {
                let f = match e.ty().decay() {
                    Type::Float(f) => f,
                    _ => Float::Double,
                };
                Expr::Comma(Box::new(e.cast(Type::Void)), Box::new(zero(f)))
            } else {
                e
            });
        };
        let Type::Record(r) = self.complex_type(f)? else {
            unreachable!()
        };
        let field = r.field(if imaginary { "__imag" } else { "__real" }).unwrap();
        if e.is_lvalue() {
            let mut field = field;
            field.ty = field.ty.qualified(e.ty().qualifiers());
            return Ok(Expr::Member(Box::new(e), field));
        }
        let (re, im) = self.parts(e, f)?;
        Ok(if imaginary { im } else { re })
    }

    // The truth value of a complex scalar in a condition.
    pub(super) fn complex_truth(&mut self, e: Expr) -> Result<Expr, String> {
        let f = self.complex_of(&e.ty()).unwrap();
        let (re, im) = self.parts(e, f)?;
        re.binary("!=", zero(f))?.binary("||", im.binary("!=", zero(f))?)
    }
}
