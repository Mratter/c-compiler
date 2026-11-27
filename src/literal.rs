pub fn bytes(token: &str) -> Result<Vec<u8>, String> {
    let mut input = token.as_bytes()[1..token.len() - 1]
        .iter()
        .copied()
        .peekable();
    let mut out = Vec::new();
    while let Some(byte) = input.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let esc = input.next().ok_or("incomplete escape")?;
        let value = match esc {
            b'\\' | b'\'' | b'"' | b'?' => esc,
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'n' => 10,
            b'r' => 13,
            b't' => 9,
            b'v' => 11,
            b'0'..=b'7' => {
                let mut value = u16::from(esc - b'0');
                for _ in 0..2 {
                    let Some(digit) = input.next_if(|c| matches!(c, b'0'..=b'7')) else {
                        break;
                    };
                    value = value * 8 + u16::from(digit - b'0');
                }
                u8::try_from(value).map_err(|_| "octal escape exceeds one byte")?
            }
            b'x' => {
                let mut value = None;
                while let Some(digit) = input.next_if(u8::is_ascii_hexdigit) {
                    let digit = (digit as char).to_digit(16).unwrap() as u8;
                    value = Some(
                        value
                            .unwrap_or(0u8)
                            .checked_mul(16)
                            .ok_or("hex escape exceeds one byte")?
                            + digit,
                    );
                }
                value.ok_or("empty hex escape")?
            }
            _ => return Err(format!("unsupported escape '\\{}'", esc as char)),
        };
        out.push(value);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consumes_only_the_digits_of_each_escape() {
        assert_eq!(bytes(r#""a\0123\x4F\0""#).unwrap(), b"a\n3O\0");
        assert!(bytes(r#""\x100""#).is_err());
    }
}
