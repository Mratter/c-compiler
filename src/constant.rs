use crate::ast::{Expr, Type};
use crate::integer::Integer;

// The parser has already inserted integer promotions and the common operand type.
pub fn integer(expr: &Expr) -> Result<u64, String> {
    let value = match expr {
        Expr::Int(n, _) => *n,
        Expr::Cast(arg, Type::Integer(_)) => integer(arg)?,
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

fn arithmetic(op: &str, a: u64, b: u64, ty: Integer) -> Result<u64, String> {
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
        "<<" | ">>" if b >= ty.size() as u64 * 8 => {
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
