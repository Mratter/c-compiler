#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Float {
    Single,
    Double,
    Extended,
}

impl Float {
    pub fn size(self) -> usize {
        match self {
            Self::Single => 4,
            Self::Double => 8,
            Self::Extended => 16,
        }
    }
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Single => "ss",
            Self::Double => "sd",
            Self::Extended => unreachable!(),
        }
    }
}

pub fn literal(word: &str) -> Result<crate::ast::Expr, String> {
    use crate::ast::Expr;
    let (digits, ty, p, bias) = if let Some(s) = word.strip_suffix(['f', 'F']) {
        (s, Float::Single, 24, 127)
    } else if let Some(s) = word.strip_suffix(['l', 'L']) {
        (s, Float::Extended, 64, 16383)
    } else {
        (word, Float::Double, 53, 1023)
    };
    if ty == Float::Extended && crate::target::Target::current() == crate::target::Target::Wasm {
        let (exp, mant) = crate::real_literal::rounded(digits, 113, bias)?;
        return Ok(Expr::Quad(
            ((exp as u64) << 48) | ((mant >> 64) as u64 & 0xffffffffffff),
            mant as u64,
        ));
    }
    let (exp, mant) = crate::real_literal::rounded(digits, p, bias)?;
    let mant = mant as u64;
    if ty == Float::Extended {
        return Ok(Expr::Extended(exp, mant));
    }
    let fraction = mant & ((1u64 << (p - 1)) - 1);
    Ok(Expr::Float((u64::from(exp) << (p - 1)) | fraction, ty))
}
