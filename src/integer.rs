#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rank {
    Bool,
    Char,
    Short,
    Int,
    Long,
    LongLong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Integer {
    pub rank: Rank,
    pub unsigned: bool,
    // Extended integer type of a bit-field wider than int.
    pub precision: Option<u8>,
    // Plain char and signed char have the same range here but are distinct C types.
    pub plain_char: bool,
}

impl Integer {
    pub const INT: Self = Self::new(Rank::Int, false);
    pub const SIZE: Self = Self::new(Rank::Long, true);
    pub const CHAR: Self = Self {
        plain_char: true,
        ..Self::new(Rank::Char, false)
    };

    pub const fn new(rank: Rank, unsigned: bool) -> Self {
        Self {
            rank,
            unsigned,
            plain_char: false,
            precision: None,
        }
    }
    pub fn size(self) -> usize {
        match self.rank {
            Rank::Bool | Rank::Char => 1,
            Rank::Short => 2,
            Rank::Int => 4,
            Rank::Long => crate::target::Target::current().word(),
            Rank::LongLong => 8,
        }
    }
    pub fn promoted(self) -> Self {
        if self.rank < Rank::Int {
            Self::INT
        } else {
            self
        }
    }
    pub fn common(self, other: Self) -> Self {
        let (a, b) = (self.promoted(), other.promoted());
        let rank = |i: Self| (i.width(), i.precision.is_none(), i.rank);
        let (hi, lo) = if rank(a) >= rank(b) { (a, b) } else { (b, a) };
        Self {
            unsigned: hi.unsigned || lo.unsigned && hi.width() == lo.width(),
            ..hi
        }
    }
    pub fn width(self) -> usize {
        self.precision.map_or_else(|| self.size() * 8, usize::from)
    }
    pub fn convert(self, bits: u64) -> u64 {
        if self.rank == Rank::Bool {
            return u64::from(bits != 0);
        }
        let shift = 64 - self.width();
        if self.unsigned {
            (bits << shift) >> shift
        } else {
            (((bits << shift) as i64) >> shift) as u64
        }
    }
}

pub fn specifier(word: &str) -> bool {
    matches!(
        word,
        "_Bool" | "char" | "short" | "int" | "long" | "unsigned" | "signed"
    )
}

pub fn declared(words: &[&str]) -> Result<Integer, String> {
    let count = |s: &str| words.iter().filter(|w| **w == s).count();
    let signed = count("signed") + count("unsigned");
    let longs = count("long");
    let rank = match (
        count("_Bool"),
        count("char"),
        count("short"),
        count("int"),
        longs,
    ) {
        (1, 0, 0, 0, 0) if signed == 0 => Rank::Bool,
        (0, 1, 0, 0, 0) if signed == 0 => return Ok(Integer::CHAR),
        (0, 1, 0, 0, 0) => Rank::Char,
        (0, 0, 1, 0..=1, 0) => Rank::Short,
        (0, 0, 0, 0..=1, 0) if !words.is_empty() => Rank::Int,
        (0, 0, 0, 0..=1, 1) => Rank::Long,
        (0, 0, 0, 0..=1, 2) => Rank::LongLong,
        _ => return Err(format!("invalid integer type '{}'", words.join(" "))),
    };
    if signed > 1 {
        return Err("conflicting signedness specifiers".into());
    }
    Ok(Integer::new(
        rank,
        count("unsigned") == 1 || rank == Rank::Bool,
    ))
}

pub fn parts(word: &str) -> Result<(u64, u32, bool, usize), String> {
    let digits = word.trim_end_matches(['u', 'U', 'l', 'L']);
    let suffix = &word[digits.len()..];
    let lower = suffix.to_ascii_lowercase();
    if suffix.contains("lL")
        || suffix.contains("Ll")
        || !matches!(
            lower.as_str(),
            "" | "u" | "l" | "ll" | "ul" | "ull" | "lu" | "llu"
        )
    {
        return Err(format!("invalid integer suffix in '{word}'"));
    }
    let (digits, radix) = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (hex, 16)
    } else if digits.starts_with('0') {
        (digits, 8)
    } else {
        (digits, 10)
    };
    let bits = u64::from_str_radix(digits, radix)
        .map_err(|_| format!("invalid integer constant '{word}'"))?;
    Ok((bits, radix, lower.contains('u'), lower.matches('l').count()))
}

pub fn constant(word: &str) -> Result<(u64, Integer), String> {
    let (bits, radix, unsigned, longs) = parts(word)?;
    for rank in [Rank::Int, Rank::Long, Rank::LongLong]
        .into_iter()
        .skip(longs)
    {
        for sign in [false, true] {
            if (!sign && unsigned) || (sign && !unsigned && radix == 10) {
                continue;
            }
            let ty = Integer::new(rank, sign);
            let max = u64::MAX >> (64 - 8 * ty.size() + usize::from(!sign));
            if bits <= max {
                return Ok((bits, ty));
            }
        }
    }
    Err(format!("integer constant '{word}' is out of range"))
}
