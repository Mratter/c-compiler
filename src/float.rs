#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

pub fn literal(word: &str) -> Result<(u64, Float), String> {
    let error = || format!("unsupported floating constant '{word}'");
    if let Some(s) = word.strip_suffix(['f', 'F']) {
        Ok((
            s.parse::<f32>().map_err(|_| error())?.to_bits() as u64,
            Float::Single,
        ))
    } else {
        Ok((
            word.parse::<f64>().map_err(|_| error())?.to_bits(),
            Float::Double,
        ))
    }
}
