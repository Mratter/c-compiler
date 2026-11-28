use crate::ast::{Expr, Type};
use crate::integer::Integer;

// The parser has already inserted integer promotions and the common operand type.
pub fn integer(expr: &Expr) -> Result<u64, String> {
    let value = match expr {
        Expr::Int(n, _) => *n,
        Expr::Conditional(cond, yes, no, _) => integer(if integer(cond)? != 0 { yes } else { no })?,
        Expr::Cast(arg, ty) if matches!(ty.bare(), Type::Integer(_)) => integer(arg)?,
        Expr::Unary(op, arg) => {
            let n = integer(arg)?;
            match op.as_str() {
                "+" => n,
                "-" => n.wrapping_neg(),
                "~" => !n,
                "!" => u64::from(n == 0),
                _ => unreachable!(),
            }
        }
        Expr::Binary(op, lhs, rhs) => {
            let a = integer(lhs)?;
            if op == "&&" && a == 0 {
                return Ok(0);
            }
            if op == "||" && a != 0 {
                return Ok(1);
            }
            let b = integer(rhs)?;
            let Type::Integer(operand) = lhs.ty() else {
                return Err("expected integer constant expression".into());
            };
            arithmetic(op, a, b, operand)?
        }
        _ => return Err("expected integer constant expression".into()),
    };
    let Type::Integer(result) = expr.ty().decay() else {
        return Err("expected integer result".into());
    };
    Ok(result.convert(value))
}

pub fn arithmetic(op: &str, a: u64, b: u64, ty: Integer) -> Result<u64, String> {
    let (sa, sb) = (a as i64, b as i64);
    let order = if ty.unsigned { a.cmp(&b) } else { sa.cmp(&sb) };
    Ok(match op {
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        "/" | "%" if b == 0 => return Err("division by zero in initializer".into()),
        "/" if ty.unsigned => a / b,
        "%" if ty.unsigned => a % b,
        "/" => sa.checked_div(sb).ok_or("constant division overflow")? as u64,
        "%" => sa.checked_rem(sb).ok_or("constant division overflow")? as u64,
        "<<" | ">>" if b >= ty.width() as u64 => {
            return Err("invalid constant shift count".into());
        }
        "<<" => a << b,
        ">>" if ty.unsigned => a >> b,
        ">>" => (sa >> b) as u64,
        "&" => a & b,
        "|" => a | b,
        "^" => a ^ b,
        "==" => u64::from(a == b),
        "!=" => u64::from(a != b),
        "<" => u64::from(order.is_lt()),
        "<=" => u64::from(order.is_le()),
        ">" => u64::from(order.is_gt()),
        ">=" => u64::from(order.is_ge()),
        "&&" | "||" => u64::from(b != 0),
        _ => unreachable!(),
    })
}
#[derive(Clone)]
pub enum Symbol {
    Object(String),
    String(Vec<u8>),
}
#[derive(Clone)]
pub struct StaticValue {
    pub high: u64,
    pub bits: u64,
    pub symbol: Option<Symbol>,
}

pub fn initializer(expr: &Expr) -> Result<StaticValue, String> {
    if matches!(expr.ty().bare(), Type::Float(crate::float::Float::Extended)) {
        let (high, bits) = if crate::target::Target::current() == crate::target::Target::Wasm {
            quad(expr)?
        } else {
            let (exp, mant) = extended(expr)?;
            (exp as u64, mant)
        };
        return Ok(StaticValue {
            high,
            bits,
            symbol: None,
        });
    }
    let mut symbol = None;
    let bits = match expr {
        Expr::Cast(arg, Type::Pointer(_)) => return initializer(arg),
        Expr::Cast(arg, Type::Integer(i))
            if i.size() == 8 && matches!(arg.ty().decay(), Type::Pointer(_)) =>
        {
            return initializer(arg);
        }
        Expr::StringLiteral(bytes, _) => {
            symbol = Some(Symbol::String(bytes.clone()));
            0
        }
        Expr::LabelAddress(id) => {
            symbol = Some(Symbol::Object(format!(".Lstmt{id}")));
            0
        }
        Expr::Function(name, _)
        | Expr::StaticLiteral(name, Type::Array(..))
        | Expr::Global(name, Type::Array(..)) => {
            symbol = Some(Symbol::Object(name.clone()));
            0
        }
        Expr::Address(lvalue) => return address(lvalue),
        Expr::Deref(..) | Expr::Member(..) if matches!(expr.ty().bare(), Type::Array(..)) => {
            return address(expr);
        }
        Expr::Offset {
            base,
            index,
            subtract,
        } => {
            let mut address = initializer(base)?;
            let Type::Pointer(elem) = base.ty().decay() else {
                unreachable!()
            };
            let offset = integer(index)?.wrapping_mul(elem.size() as u64);
            address.bits = if *subtract {
                address.bits.wrapping_sub(offset)
            } else {
                address.bits.wrapping_add(offset)
            };
            return Ok(address);
        }
        _ if matches!(expr.ty().bare(), Type::Float(_)) => float_bits(expr)?,
        _ => integer(expr)?,
    };
    Ok(StaticValue {
        high: 0,
        bits,
        symbol,
    })
}

fn address(expr: &Expr) -> Result<StaticValue, String> {
    match expr {
        Expr::Global(n, _) | Expr::StaticLiteral(n, _) | Expr::Function(n, _) => Ok(StaticValue {
            high: 0,
            bits: 0,
            symbol: Some(Symbol::Object(n.clone())),
        }),
        Expr::StringLiteral(..) => initializer(expr),
        Expr::Deref(p, _) => initializer(p),
        Expr::Member(base, f) => {
            let mut a = address(base)?;
            a.bits = a.bits.wrapping_add(f.offset as u64);
            Ok(a)
        }
        _ => Err("expected static address".into()),
    }
}

fn quad(expr: &Expr) -> Result<(u64, u64), String> {
    match expr {
        Expr::Quad(hi, lo) => Ok((*hi, *lo)),
        Expr::Unary(op, a) if op == "+" || op == "-" => {
            let (hi, lo) = quad(a)?;
            Ok((if op == "-" { hi ^ (1 << 63) } else { hi }, lo))
        }
        Expr::Cast(a, _) if matches!(a.ty().bare(), Type::Float(crate::float::Float::Extended)) => {
            quad(a)
        }
        _ => {
            let (e, m) = extended(expr)?;
            let frac = ((m & 0x7fffffffffffffff) as u128) << 49;
            Ok((((e as u64) << 48) | (frac >> 64) as u64, frac as u64))
        }
    }
}

fn extended(expr: &Expr) -> Result<(u16, u64), String> {
    use crate::float::Float;
    match expr {
        Expr::Extended(e, m) => Ok((*e, *m)),
        Expr::Unary(op, a) if op == "+" || op == "-" => {
            let (e, m) = extended(a)?;
            Ok((if op == "-" { e ^ 0x8000 } else { e }, m))
        }
        Expr::Cast(a, _) => match a.ty().bare() {
            Type::Integer(i) => {
                let n = integer(a)?;
                let negative = !i.unsigned && (n as i64) < 0;
                let mag = if negative { n.wrapping_neg() } else { n };
                if mag == 0 {
                    return Ok((0, 0));
                }
                let shift = mag.leading_zeros();
                Ok((
                    (16383 + 63 - shift as u16) | if negative { 0x8000 } else { 0 },
                    mag << shift,
                ))
            }
            Type::Float(Float::Extended) => extended(a),
            Type::Float(f) => {
                let bits = float_bits(a)?;
                let (frac, bias) = if *f == Float::Single {
                    (23, 127)
                } else {
                    (52, 1023)
                };
                let sign = if bits & (1u64 << (frac + if frac == 23 { 8 } else { 11 })) != 0 {
                    0x8000
                } else {
                    0
                };
                let exp = ((bits >> frac) & (bias * 2 + 1) as u64) as i32;
                let mut mant = bits & ((1u64 << frac) - 1);
                if exp == bias * 2 + 1 {
                    return Ok((sign | 0x7fff, (1u64 << 63) | (mant << (63 - frac))));
                }
                if exp == 0 && mant == 0 {
                    return Ok((sign, 0));
                }
                if exp != 0 {
                    mant |= 1u64 << frac;
                }
                let shift = mant.leading_zeros();
                Ok((
                    sign | (exp.max(1) - bias - frac + 63 - shift as i32 + 16383) as u16,
                    mant << shift,
                ))
            }
            _ => Err("expected arithmetic constant".into()),
        },
        _ => Err("unsupported long double constant expression".into()),
    }
}

fn float_bits(expr: &Expr) -> Result<u64, String> {
    use crate::float::Float;
    let num = |arg: &Expr| -> Result<f64, String> {
        if let Type::Float(f) = arg.ty().bare() {
            if *f == Float::Extended {
                return Err("unsupported long double constant conversion".into());
            }
            let bits = float_bits(arg)?;
            Ok(if *f == Float::Single {
                f32::from_bits(bits as u32) as f64
            } else {
                f64::from_bits(bits)
            })
        } else {
            Err("expected floating constant".into())
        }
    };
    let Type::Float(f) = expr.ty().unqualified() else {
        return Err("expected floating type".into());
    };
    let value = match expr {
        Expr::Float(bits, _) => return Ok(*bits),
        Expr::Unary(op, arg) if op == "+" => num(arg)?,
        Expr::Unary(op, arg) if op == "-" => -num(arg)?,
        Expr::Cast(arg, _) => {
            if let Type::Integer(i) = arg.ty().bare() {
                let n = integer(arg)?;
                if f == Float::Single {
                    return Ok(if i.unsigned {
                        (n as f32).to_bits()
                    } else {
                        (n as i64 as f32).to_bits()
                    } as u64);
                }
                if i.unsigned {
                    n as f64
                } else {
                    n as i64 as f64
                }
            } else {
                num(arg)?
            }
        }
        Expr::Binary(op, l, r) => {
            let (a, b) = (num(l)?, num(r)?);
            if f == Float::Single {
                let (a, b) = (a as f32, b as f32);
                let n = match op.as_str() {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    _ => return Err("invalid floating initializer".into()),
                };
                return Ok(n.to_bits() as u64);
            }
            match op.as_str() {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" => a / b,
                _ => return Err("invalid floating initializer".into()),
            }
        }
        _ => return Err("expected floating constant expression".into()),
    };
    Ok(if f == Float::Single {
        (value as f32).to_bits() as u64
    } else {
        value.to_bits()
    })
}
