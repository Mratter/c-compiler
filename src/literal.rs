use crate::integer::{Integer, Rank};

pub fn quote_offset(s: &str) -> Option<usize> {
    let prefix = if s.starts_with("u8\"") {
        2
    } else if s.starts_with(['L', 'u', 'U']) {
        1
    } else {
        0
    };
    matches!(s.as_bytes().get(prefix), Some(b'\'' | b'"')).then_some(prefix)
}

pub fn is_string(s: &str) -> bool {
    quote_offset(s).is_some_and(|i| s.as_bytes()[i] == b'"')
}

fn encoding(s: &str) -> Integer {
    match s.as_bytes()[0] {
        b'L' => Integer::INT,
        b'u' if !s.starts_with("u8") => Integer::new(Rank::Short, true),
        b'U' => Integer::new(Rank::Int, true),
        _ => Integer::CHAR,
    }
}

fn units(token: &str, element: Integer, out: &mut Vec<u32>) -> Result<(), String> {
    let offset = quote_offset(token).ok_or("expected a quoted literal")?;
    if token.len() < offset + 2 || token.as_bytes().last() != token.as_bytes().get(offset) {
        return Err("unterminated quoted literal".into());
    }
    let mut input = token[offset + 1..token.len() - 1].chars().peekable();
    while let Some(mut c) = input.next() {
        if c == '\\' {
            let esc = input.next().ok_or("incomplete escape")?;
            if esc.is_digit(8) || esc == 'x' {
                let (radix, mut value, limit) = if esc == 'x' {
                    let first = input
                        .next()
                        .and_then(|d| d.to_digit(16))
                        .ok_or("empty hex escape")?;
                    (16, first, usize::MAX)
                } else {
                    (8, esc.to_digit(8).unwrap(), 2)
                };
                for _ in 0..limit {
                    let Some(d) = input.next_if(|c| c.is_digit(radix)) else {
                        break;
                    };
                    value = value
                        .checked_mul(radix)
                        .and_then(|v| v.checked_add(d.to_digit(radix).unwrap()))
                        .ok_or("escape out of range")?;
                }
                if u64::from(value) >= 1u64 << (8 * element.size()) {
                    return Err("escape out of range".into());
                }
                out.push(value);
                continue;
            }
            c = match esc {
                'u' | 'U' => {
                    let mut n = 0;
                    for _ in 0..if esc == 'u' { 4 } else { 8 } {
                        n = n * 16
                            + input
                                .next()
                                .and_then(|d| d.to_digit(16))
                                .ok_or("invalid universal character name")?;
                    }
                    char::from_u32(n).ok_or("invalid Unicode scalar")?
                }
                '\\' | '\'' | '"' | '?' => esc,
                'a' => '\x07',
                'b' => '\x08',
                'f' => '\x0c',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'v' => '\x0b',
                _ => return Err(format!("unsupported escape '\\{esc}'")),
            };
        }
        match element.size() {
            1 => out.extend(c.encode_utf8(&mut [0; 4]).bytes().map(u32::from)),
            2 => out.extend(c.encode_utf16(&mut [0; 2]).iter().copied().map(u32::from)),
            _ => out.push(c as u32),
        }
    }
    Ok(())
}

pub fn string(tokens: &[&str]) -> Result<(Vec<u8>, Integer), String> {
    let mut prefix = "";
    for token in tokens {
        let p = &token[..quote_offset(token).ok_or("invalid string")?];
        if !p.is_empty() {
            if !prefix.is_empty() && prefix != p {
                return Err("incompatible string literal prefixes".into());
            }
            prefix = p;
        }
    }
    let element = if prefix.is_empty() {
        Integer::CHAR
    } else {
        encoding(prefix)
    };
    let mut values = Vec::new();
    for token in tokens {
        units(token, element, &mut values)?;
    }
    values.push(0);
    let mut bytes = Vec::with_capacity(values.len() * element.size());
    for v in values {
        bytes.extend_from_slice(&v.to_le_bytes()[..element.size()]);
    }
    Ok((bytes, element))
}

pub fn character(token: &str) -> Result<(u64, Integer), String> {
    let element = encoding(token);
    let mut v = Vec::new();
    units(token, element, &mut v)?;
    if v.is_empty() || v.len() > 4 || (element != Integer::CHAR && v.len() != 1) {
        return Err("unsupported character constant".into());
    }
    if element == Integer::CHAR && v.len() > 1 {
        return Ok((
            Integer::INT.convert(v.iter().fold(0u64, |n, &c| (n << 8) | u64::from(c))),
            Integer::INT,
        ));
    }
    Ok((
        element.convert(v[0].into()),
        if element == Integer::CHAR {
            Integer::INT
        } else {
            element
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodes_literals_after_concatenation() {
        assert_eq!(string(&[r#""a\0123\x4F\0""#]).unwrap().0, b"a\n3O\0\0");
        assert!(string(&[r#""\x100""#]).is_err());
        assert_eq!(
            string(&["u\"𐐷\"", "\"a\""]).unwrap().0,
            [1, 216, 55, 220, 97, 0, 0, 0]
        );
        assert_eq!(character("L'漢'").unwrap().0, 0x6f22);
    }
}
