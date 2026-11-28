// GNU builtins that are not plain library calls. Each one is rewritten into
// ordinary expressions, so both back ends and the optimizer see only C operators.
use super::*;

const U64: Integer = Integer::new(integer::Rank::LongLong, true);
const I64: Integer = Integer::new(integer::Rank::LongLong, false);

fn u64c(n: u64) -> Expr {
    Expr::Int(n, U64)
}
fn get(t: &Local) -> Expr {
    Expr::Local(t.clone())
}
fn seq(items: Vec<Expr>, last: Expr) -> Expr {
    items
        .into_iter()
        .rev()
        .fold(last, |acc, e| Expr::Comma(Box::new(e), Box::new(acc)))
}
fn wasm() -> bool {
    crate::target::Target::current() == crate::target::Target::Wasm
}
fn infinity(f: Float) -> Expr {
    match f {
        Float::Single => Expr::Float(0x7f80_0000, f),
        Float::Double => Expr::Float(0x7ff0_0000_0000_0000, f),
        Float::Extended if wasm() => Expr::Quad(0x7fff_0000_0000_0000, 0),
        Float::Extended => Expr::Extended(0x7fff, 0x8000_0000_0000_0000),
    }
}
fn quiet_nan(f: Float, payload: u64) -> Expr {
    match f {
        Float::Single => Expr::Float(0x7fc0_0000 | (payload & 0x3f_ffff), f),
        Float::Double => Expr::Float(0x7ff8_0000_0000_0000 | (payload & 0x7_ffff_ffff_ffff), f),
        Float::Extended if wasm() => Expr::Quad(0x7fff_8000_0000_0000, payload),
        Float::Extended => Expr::Extended(0x7fff, 0xc000_0000_0000_0000 | payload),
    }
}
fn float_of(name: &str, base: &str) -> Option<Float> {
    match name.strip_prefix(base)? {
        "" => Some(Float::Double),
        "f" => Some(Float::Single),
        "l" => Some(Float::Extended),
        _ => None,
    }
}
// The operand width of a bit builtin from its suffix: none, l or ll.
fn bit_width(name: &str, base: &str) -> Option<Integer> {
    let rank = match name.strip_prefix(base)? {
        "" => integer::Rank::Int,
        "l" => integer::Rank::Long,
        "ll" => integer::Rank::LongLong,
        _ => return None,
    };
    Some(Integer::new(rank, true))
}

impl Parser<'_> {
    fn call_arguments(&mut self) -> Result<Vec<Expr>, String> {
        self.expect("(")?;
        let mut args = Vec::new();
        if !self.take(")") {
            loop {
                args.push(self.expression(1)?);
                if self.take(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        Ok(args)
    }
    fn hold(&mut self, e: Expr, ty: Type) -> Result<(Expr, Local), String> {
        let t = self.temporary(ty.clone())?;
        Ok((get(&t).assign(e.cast(ty))?, t))
    }
    fn arity(args: &[Expr], n: usize, name: &str) -> Result<(), String> {
        if args.len() == n {
            Ok(())
        } else {
            Err(format!("wrong number of arguments to '{name}'"))
        }
    }
    fn abort_call() -> Expr {
        let sig = Signature {
            result: Box::new(Type::Void),
            params: vec![],
            prototype: true,
            variadic: false,
        };
        Expr::Call(
            Box::new(Expr::Function("abort".into(), sig)),
            vec![],
            Type::Void,
            None,
        )
    }

    // Population count of a 64-bit temporary, which the steps overwrite.
    fn popcount(t: &Local) -> Result<Expr, String> {
        let step1 = get(t).assign(get(t).binary(
            "-",
            get(t).binary(">>", u64c(1))?.binary("&", u64c(0x5555_5555_5555_5555))?,
        )?)?;
        let m = 0x3333_3333_3333_3333;
        let step2 = get(t).assign(
            get(t)
                .binary("&", u64c(m))?
                .binary("+", get(t).binary(">>", u64c(2))?.binary("&", u64c(m))?)?,
        )?;
        let step3 = get(t).assign(
            get(t)
                .binary("+", get(t).binary(">>", u64c(4))?)?
                .binary("&", u64c(0x0f0f_0f0f_0f0f_0f0f))?,
        )?;
        let total = get(t)
            .binary("*", u64c(0x0101_0101_0101_0101))?
            .binary(">>", u64c(56))?
            .cast(Type::Integer(Integer::INT));
        Ok(seq(vec![step1, step2, step3], total))
    }
    // Leading zeros of the low `width` bits of a 64-bit temporary.
    fn leading_zeros(t: &Local, width: usize) -> Result<Expr, String> {
        let mut steps = Vec::new();
        for s in [1, 2, 4, 8, 16, 32] {
            steps.push(get(t).assign(get(t).binary("|", get(t).binary(">>", u64c(s))?)?)?);
        }
        let count = Expr::Int(width as u64, Integer::INT).binary("-", Self::popcount(t)?)?;
        Ok(seq(steps, count))
    }

    fn bit_builtin(&mut self, name: &str, args: Vec<Expr>) -> Result<Option<Expr>, String> {
        for (base, signed) in [
            ("popcount", false),
            ("parity", false),
            ("clz", false),
            ("ctz", false),
            ("ffs", true),
            ("clrsb", true),
        ] {
            let Some(mut ty) = bit_width(name, base) else {
                continue;
            };
            Self::arity(&args, 1, name)?;
            ty.unsigned = !signed;
            let width = ty.size() * 8;
            let unsigned = Type::Integer(Integer { unsigned: true, ..ty });
            let arg = args.into_iter().next().unwrap().cast(Type::Integer(ty));
            let value = if base == "clrsb" {
                arg.cast(Type::Integer(I64))
            } else {
                arg.cast(unsigned)
            };
            let (save, t) = self.hold(value, Type::Integer(U64))?;
            let body = match base {
                "popcount" => Self::popcount(&t)?,
                "parity" => Self::popcount(&t)?.binary("&", Expr::Int(1, Integer::INT))?,
                "clz" => Self::leading_zeros(&t, width)?,
                "ctz" => seq(
                    vec![get(&t).assign(
                        get(&t)
                            .binary("&", u64c(0).binary("-", get(&t))?)?
                            .binary("-", u64c(1))?,
                    )?],
                    Self::popcount(&t)?,
                ),
                "ffs" => {
                    let below = get(&t).assign(get(&t).binary("^", get(&t).binary("-", u64c(1))?)?)?;
                    get(&t).binary("==", u64c(0))?.conditional(
                        Expr::Int(0, Integer::INT),
                        seq(vec![below], Self::popcount(&t)?),
                    )?
                }
                _ => {
                    // Sign bits beyond the first: clz of x ^ (x >> 63) over 64 bits.
                    let sign = get(&t)
                        .cast(Type::Integer(I64))
                        .binary(">>", Expr::Int(63, Integer::INT))?
                        .cast(Type::Integer(U64));
                    let fold = get(&t).assign(get(&t).binary("^", sign)?)?;
                    seq(
                        vec![fold],
                        Self::leading_zeros(&t, 64)?
                            .binary("-", Expr::Int(65 - width as u64, Integer::INT))?,
                    )
                }
            };
            return Ok(Some(seq(vec![save], body)));
        }
        let bytes = match name {
            "bswap16" => 2,
            "bswap32" => 4,
            "bswap64" => 8,
            _ => return Ok(None),
        };
        Self::arity(&args, 1, name)?;
        let rank = match bytes {
            2 => integer::Rank::Short,
            4 => integer::Rank::Int,
            _ => integer::Rank::LongLong,
        };
        let ty = Type::Integer(Integer::new(rank, true));
        let arg = args.into_iter().next().unwrap().cast(ty.clone());
        let (save, t) = self.hold(arg, Type::Integer(U64))?;
        let mut out = u64c(0);
        for i in 0..bytes {
            let byte = get(&t)
                .binary(">>", u64c(8 * i))?
                .binary("&", u64c(0xff))?
                .binary("<<", u64c(8 * (bytes - 1 - i)))?;
            out = out.binary("|", byte)?;
        }
        Ok(Some(seq(vec![save], out.cast(ty))))
    }

    // The exact value of an integer operand as a 128-bit pair of 64-bit limbs.
    fn limbs(&mut self, e: Expr, steps: &mut Vec<Expr>) -> Result<(Local, Local), String> {
        let Type::Integer(i) = e.ty().decay() else {
            return Err("overflow builtin needs integer operands".into());
        };
        let wide = Type::Integer(if i.unsigned { U64 } else { I64 });
        let (save, lo) = self.hold(e.cast(wide).cast(Type::Integer(U64)), Type::Integer(U64))?;
        steps.push(save);
        let high = if i.unsigned {
            u64c(0)
        } else {
            get(&lo)
                .cast(Type::Integer(I64))
                .binary(">>", Expr::Int(63, Integer::INT))?
                .cast(Type::Integer(U64))
        };
        let (save, hi) = self.hold(high, Type::Integer(U64))?;
        steps.push(save);
        Ok((lo, hi))
    }

    fn overflow_builtin(&mut self, name: &str, args: Vec<Expr>) -> Result<Option<Expr>, String> {
        let Some(rest) = name.strip_suffix("_overflow").or(name.strip_suffix("_overflow_p")) else {
            return Ok(None);
        };
        let predicate = name.ends_with("_p");
        let (fixed, op) = match rest {
            "add" | "sub" | "mul" => (None, rest),
            _ => {
                let (sign, rest) = rest.split_at(1);
                let (op, suffix) = rest.split_at(3.min(rest.len()));
                let Some(mut ty) = bit_width(suffix, "") else {
                    return Ok(None);
                };
                if !matches!(op, "add" | "sub" | "mul") || !matches!(sign, "s" | "u") {
                    return Ok(None);
                }
                ty.unsigned = sign == "u";
                (Some(Type::Integer(ty)), op)
            }
        };
        Self::arity(&args, 3, name)?;
        let mut args = args.into_iter();
        let (mut a, mut b, target) = (args.next().unwrap(), args.next().unwrap(), args.next().unwrap());
        if let Some(t) = &fixed {
            a = a.cast(t.clone());
            b = b.cast(t.clone());
        }
        a = a.promote();
        b = b.promote();
        let mut steps = Vec::new();
        let (alo, ahi) = self.limbs(a, &mut steps)?;
        let (blo, bhi) = self.limbs(b, &mut steps)?;
        let result_ty = if predicate {
            target.ty().decay()
        } else {
            let Type::Pointer(t) = target.ty().decay() else {
                return Err("overflow builtin needs a pointer result".into());
            };
            *t
        };
        let Type::Integer(r) = result_ty.bare().clone() else {
            return Err("overflow builtin needs an integer result".into());
        };
        let store = if predicate {
            steps.push(target.cast(Type::Void));
            None
        } else {
            let ty = target.ty().decay();
            let (save, p) = self.hold(target, ty)?;
            steps.push(save);
            Some(p)
        };
        let lo = self.temporary(Type::Integer(U64))?;
        let hi = self.temporary(Type::Integer(U64))?;
        let one = || u64c(1);
        match op {
            "add" | "sub" => {
                let o = if op == "add" { "+" } else { "-" };
                steps.push(get(&lo).assign(get(&alo).binary(o, get(&blo))?)?);
                let carry = if op == "add" {
                    get(&lo).binary("<", get(&alo))?
                } else {
                    get(&alo).binary("<", get(&blo))?
                };
                steps.push(get(&hi).assign(
                    get(&ahi).binary(o, get(&bhi))?.binary(o, carry.cast(Type::Integer(U64)))?,
                )?);
            }
            _ => {
                // Multiply magnitudes from 32-bit halves, then restore the sign.
                let negative = self.temporary(Type::Integer(U64))?;
                steps.push(get(&negative).assign(get(&ahi).binary("^", get(&bhi))?)?);
                for (lo, hi) in [(&alo, &ahi), (&blo, &bhi)] {
                    let magnitude = get(hi)
                        .binary("!=", u64c(0))?
                        .conditional(u64c(0).binary("-", get(lo))?, get(lo))?;
                    steps.push(get(lo).assign(magnitude)?);
                }
                let half = |v: &Local, high: bool| -> Result<Expr, String> {
                    if high {
                        get(v).binary(">>", u64c(32))
                    } else {
                        get(v).binary("&", u64c(0xffff_ffff))
                    }
                };
                let mut part = |x: bool, y: bool, s: &mut Self| -> Result<Local, String> {
                    let (save, t) = s.hold(half(&alo, x)?.binary("*", half(&blo, y)?)?, Type::Integer(U64))?;
                    steps.push(save);
                    Ok(t)
                };
                let p0 = part(false, false, self)?;
                let p1 = part(false, true, self)?;
                let p2 = part(true, false, self)?;
                let p3 = part(true, true, self)?;
                let mid = self.temporary(Type::Integer(U64))?;
                steps.push(get(&mid).assign(
                    half(&p0, true)?.binary("+", half(&p1, false)?)?.binary("+", half(&p2, false)?)?,
                )?);
                steps.push(get(&lo).assign(
                    half(&p0, false)?.binary("|", get(&mid).binary("<<", u64c(32))?)?,
                )?);
                steps.push(get(&hi).assign(
                    get(&p3)
                        .binary("+", half(&p1, true)?)?
                        .binary("+", half(&p2, true)?)?
                        .binary("+", half(&mid, true)?)?,
                )?);
                let flip_lo = u64c(0).binary("-", get(&lo))?;
                let flip_hi = Expr::Unary("~".into(), Box::new(get(&hi)))
                    .binary("+", get(&lo).binary("==", u64c(0))?.cast(Type::Integer(U64)))?;
                let neg = || get(&negative).binary("!=", u64c(0));
                steps.push(get(&hi).assign(neg()?.conditional(flip_hi, get(&hi))?)?);
                steps.push(get(&lo).assign(neg()?.conditional(flip_lo, get(&lo))?)?);
                let _ = one;
            }
        }
        // The exact value fits when truncating to the result type and extending back
        // reproduces both limbs.
        let (save, narrow) = self.hold(get(&lo), Type::Integer(r))?;
        steps.push(save);
        let back_lo = get(&narrow)
            .cast(Type::Integer(if r.unsigned { U64 } else { I64 }))
            .cast(Type::Integer(U64));
        let back_hi = if r.unsigned {
            u64c(0)
        } else {
            get(&narrow)
                .cast(Type::Integer(I64))
                .binary(">>", Expr::Int(63, Integer::INT))?
                .cast(Type::Integer(U64))
        };
        let fits = back_lo
            .binary("==", get(&lo))?
            .binary("&&", back_hi.binary("==", get(&hi))?)?;
        if let Some(p) = store {
            steps.push(get(&p).dereference()?.assign(get(&narrow))?);
        }
        let flag = Expr::Unary("!".into(), Box::new(fits))
            .cast(Type::Integer(Integer::new(integer::Rank::Bool, true)));
        Ok(Some(seq(steps, flag)))
    }

    fn float_builtin(&mut self, name: &str) -> Result<Option<Expr>, String> {
        for base in ["inf", "huge_val"] {
            if let Some(f) = float_of(name, base) {
                self.call_arguments()?;
                return Ok(Some(infinity(f)));
            }
        }
        if let Some(f) = float_of(name, "nan").or(float_of(name, "nans")) {
            let args = self.call_arguments()?;
            Self::arity(&args, 1, name)?;
            let Expr::StringLiteral(bytes, _) = &args[0] else {
                return Err("nan needs a string literal".into());
            };
            let text = String::from_utf8_lossy(&bytes[..bytes.len() - 1]).into_owned();
            let payload = if text.is_empty() {
                0
            } else if let Some(h) = text.strip_prefix("0x").or(text.strip_prefix("0X")) {
                u64::from_str_radix(h, 16).map_err(|_| "invalid nan payload")?
            } else {
                text.parse().map_err(|_| "invalid nan payload")?
            };
            return Ok(Some(quiet_nan(f, payload)));
        }
        let classify = matches!(
            name,
            "isnan" | "isinf" | "isfinite" | "finite" | "isnormal" | "signbit" | "signbitf"
                | "signbitl" | "isinf_sign"
        );
        let compare = matches!(
            name,
            "isunordered" | "isgreater" | "isgreaterequal" | "isless" | "islessequal" | "islessgreater"
        );
        if !classify && !compare {
            return Ok(None);
        }
        let args = self.call_arguments()?;
        Self::arity(&args, if compare { 2 } else { 1 }, name)?;
        let mut steps = Vec::new();
        let mut held = Vec::new();
        for a in args {
            let ty = a.ty().decay();
            if !ty.arithmetic() {
                return Err(format!("'{name}' needs a floating operand"));
            }
            let ty = if matches!(ty, Type::Integer(_)) {
                Type::Float(Float::Double)
            } else {
                ty
            };
            let (save, t) = self.hold(a, ty)?;
            steps.push(save);
            held.push(t);
        }
        let x = || get(&held[0]);
        let nan = |v: Expr, w: Expr| v.binary("!=", w);
        let result = if compare {
            let y = || get(&held[1]);
            match name {
                "isunordered" => nan(x(), x())?.binary("||", nan(y(), y())?)?,
                "isgreater" => x().binary(">", y())?,
                "isgreaterequal" => x().binary(">=", y())?,
                "isless" => x().binary("<", y())?,
                "islessequal" => x().binary("<=", y())?,
                _ => x().binary("<", y())?.binary("||", x().binary(">", y())?)?,
            }
        } else {
            let Type::Float(f) = held[0].ty.bare().clone() else {
                unreachable!()
            };
            let inf = || infinity(f);
            let is_inf = || -> Result<Expr, String> {
                x().binary("==", inf())?.binary("||", x().binary("==", Expr::Unary("-".into(), Box::new(inf())))?)
            };
            match name {
                "isnan" => nan(x(), x())?,
                "isinf" => is_inf()?,
                "isinf_sign" => is_inf()?.conditional(
                    x().binary(">", Expr::Int(0, Integer::INT))?
                        .conditional(Expr::Int(1, Integer::INT), Expr::Int(u64::MAX, Integer::INT))?,
                    Expr::Int(0, Integer::INT),
                )?,
                "isfinite" | "finite" => {
                    Expr::Unary("!".into(), Box::new(nan(x(), x())?.binary("||", is_inf()?)?))
                }
                "isnormal" => {
                    let smallest = match f {
                        Float::Single => Expr::Float(0x0080_0000, f),
                        _ => Expr::Float(0x0010_0000_0000_0000, Float::Double),
                    };
                    let magnitude = x()
                        .binary("<", Expr::Int(0, Integer::INT))?
                        .conditional(Expr::Unary("-".into(), Box::new(x())), x())?;
                    let normal = if f == Float::Extended {
                        // Compare against the smallest normal long double exactly.
                        let tiny = if wasm() {
                            Expr::Quad(0x0001_0000_0000_0000, 0)
                        } else {
                            Expr::Extended(1, 0x8000_0000_0000_0000)
                        };
                        magnitude.binary(">=", tiny)?
                    } else {
                        magnitude.binary(">=", smallest)?
                    };
                    normal.binary("&&", Expr::Unary("!".into(), Box::new(is_inf()?)))?
                }
                _ => {
                    // The sign is the top bit of the last significant byte.
                    let byte = if f == Float::Extended && !wasm() { 9 } else { f.size() - 1 };
                    let uchar = Type::Integer(Integer::new(integer::Rank::Char, true));
                    Expr::Address(Box::new(x()))
                        .cast(Type::Pointer(Box::new(uchar)))
                        .binary("+", Expr::Int(byte as u64, Integer::INT))?
                        .dereference()?
                        .promote()
                        .binary(">>", Expr::Int(7, Integer::INT))?
                }
            }
        };
        Ok(Some(seq(steps, result.cast(Type::Integer(Integer::INT)))))
    }

    // C type compatibility, ignoring top-level qualifiers.
    fn compatible(a: &Type, b: &Type) -> bool {
        let (a, b) = (a.clone().unqualified(), b.clone().unqualified());
        match (&a, &b) {
            (Type::Enumeration(i, _), Type::Enumeration(j, _)) => i == j,
            (Type::Enumeration(..), other) | (other, Type::Enumeration(..)) => {
                let underlying = if matches!(a, Type::Enumeration(..)) { a.bare() } else { b.bare() };
                underlying == other
            }
            (Type::Array(x, n), Type::Array(y, m)) => {
                Self::compatible(x, y) && (n == m || n.is_none() || m.is_none())
            }
            _ => a == b,
        }
    }

    fn classify(ty: &Type) -> u64 {
        match ty {
            Type::Void => 0,
            Type::Enumeration(..) => 3,
            Type::Qualified(t, _) => Self::classify(t),
            Type::Integer(i) if i.rank == integer::Rank::Bool => 4,
            Type::Integer(_) => 1,
            Type::Pointer(_) => 5,
            Type::Float(_) => 8,
            Type::Function(_) => 10,
            Type::Record(r) if r.union => 13,
            Type::Record(_) => 12,
            Type::Array(..) => 14,
        }
    }

    // Returns the rewritten expression when `name` is a builtin handled here.
    pub(super) fn builtin(&mut self, name: &str) -> Result<Option<Expr>, String> {
        let Some(short) = name.strip_prefix("__builtin_") else {
            return Ok(None);
        };
        let part = |name: &str, base: &str| ["", "f", "l"].iter().any(|s| name == format!("{base}{s}"));
        if part(short, "creal") || part(short, "cimag") || part(short, "conj") {
            let args = self.call_arguments()?;
            Self::arity(&args, 1, name)?;
            let arg = args.into_iter().next().unwrap();
            let f = self.complex_of(&arg.ty()).unwrap_or(Float::Double);
            let ty = self.complex_type(f)?;
            let arg = self.complex_convert(arg, &ty)?;
            return Ok(Some(if short.starts_with("conj") {
                self.complex_unary("~", arg)?
            } else {
                self.complex_part(short.starts_with("cimag"), arg)?
            }));
        }
        match short {
            "unreachable" | "trap" => {
                self.call_arguments()?;
                return Ok(Some(Self::abort_call()));
            }
            "prefetch" | "assume" => {
                let args = self.call_arguments()?;
                let void = args.into_iter().map(|a| a.cast(Type::Void)).collect::<Vec<_>>();
                return Ok(Some(seq(void, Expr::Cast(Box::new(Expr::Int(0, Integer::INT)), Type::Void))));
            }
            "constant_p" => {
                let args = self.call_arguments()?;
                Self::arity(&args, 1, name)?;
                let constant = crate::constant::integer(&args[0]).is_ok()
                    || matches!(
                        args[0],
                        Expr::Float(..) | Expr::Extended(..) | Expr::Quad(..) | Expr::StringLiteral(..)
                    );
                return Ok(Some(Expr::Int(u64::from(constant), Integer::INT)));
            }
            "classify_type" => {
                self.expect("(")?;
                let ty = if self.starts_type() {
                    let base = self.base_type()?;
                    self.declarator(base, true)?.ty
                } else {
                    self.expression(1)?.ty().decay()
                };
                self.expect(")")?;
                return Ok(Some(Expr::Int(Self::classify(&ty), Integer::INT)));
            }
            "types_compatible_p" => {
                self.expect("(")?;
                let mut types = Vec::new();
                for i in 0..2 {
                    let base = self.base_type()?;
                    types.push(self.declarator(base, true)?.ty.unqualified());
                    self.expect(if i == 0 { "," } else { ")" })?;
                }
                let same = Self::compatible(&types[0], &types[1]);
                return Ok(Some(Expr::Int(u64::from(same), Integer::INT)));
            }
            "choose_expr" => {
                self.expect("(")?;
                let c = crate::constant::integer(&self.expression(1)?)?;
                self.expect(",")?;
                let a = self.expression(1)?;
                self.expect(",")?;
                let b = self.expression(1)?;
                self.expect(")")?;
                return Ok(Some(if c != 0 { a } else { b }));
            }
            "assume_aligned" => {
                let args = self.call_arguments()?;
                let mut args = args.into_iter();
                let p = args.next().ok_or("assume_aligned needs a pointer")?;
                return Ok(Some(seq(args.map(|a| a.cast(Type::Void)).collect(), p)));
            }
            "object_size" | "dynamic_object_size" => {
                let args = self.call_arguments()?;
                Self::arity(&args, 2, name)?;
                let kind = crate::constant::integer(&args[1])?;
                let unknown = if kind & 2 == 0 { u64::MAX } else { 0 };
                let mut args = args.into_iter();
                let p = args.next().unwrap().cast(Type::Void);
                return Ok(Some(Expr::Comma(
                    Box::new(p),
                    Box::new(Expr::Int(unknown, Integer::SIZE)),
                )));
            }
            "expect_with_probability" => {
                let args = self.call_arguments()?;
                Self::arity(&args, 3, name)?;
                return Ok(Some(args.into_iter().next().unwrap()));
            }
            _ => {}
        }
        if let Some(e) = self.float_builtin(short)? {
            return Ok(Some(e));
        }
        let is_bits = ["popcount", "parity", "clz", "ctz", "ffs", "clrsb", "bswap"]
            .iter()
            .any(|b| short.starts_with(b));
        let is_overflow = short.ends_with("_overflow") || short.ends_with("_overflow_p");
        if !is_bits && !is_overflow {
            return Ok(None);
        }
        let saved = self.tokens;
        let args = self.call_arguments()?;
        let rewritten = if is_bits {
            self.bit_builtin(short, args)?
        } else {
            self.overflow_builtin(short, args)?
        };
        if rewritten.is_none() {
            self.tokens = saved;
        }
        Ok(rewritten)
    }
}
