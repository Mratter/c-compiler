pub fn tokenize(source: &str) -> Result<Vec<&str>, String> {
    let mut tokens = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let bytes = rest.as_bytes();
        if bytes[0] == b'\n' {
            tokens.push(&rest[..1]);
            rest = &rest[1..];
            continue;
        }
        if bytes[0].is_ascii_whitespace() {
            rest = &rest[1..];
            continue;
        }
        if rest.starts_with("//") {
            rest = rest.find('\n').map_or("", |end| &rest[end..]);
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            let end = comment.find("*/").ok_or("unterminated block comment")?;
            rest = &comment[end + 2..];
            continue;
        }
        // Keep a preprocessing number or identifier intact so 1U can't become 1.
        let len = if bytes[0].is_ascii_digit()
            || (bytes[0] == b'.' && bytes.get(1).is_some_and(u8::is_ascii_digit))
        {
            let mut i = 1;
            while let Some(&b) = bytes.get(i) {
                if b.is_ascii_alphanumeric()
                    || matches!(b, b'_' | b'.')
                    || (matches!(b, b'+' | b'-')
                        && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P'))
                {
                    i += 1;
                } else {
                    break;
                }
            }
            i
        } else if let Some(start) = crate::literal::quote_offset(rest) {
            let mut end = start + 1;
            while end < bytes.len() && bytes[end] != bytes[start] && bytes[end] != b'\n' {
                if bytes[end] == b'\\' {
                    end += 1;
                }
                end += 1;
            }
            if bytes.get(end) != Some(&bytes[start]) {
                // A lone quote can occur in the text of a skipped #error.
                // Literal evaluation diagnoses it if it reaches a C expression.
                start + 1
            } else {
                end + 1
            }
        } else if bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' {
            bytes
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                .count()
        } else if let Some(op) = [
            "<<=", ">>=", "...", "==", "!=", "<=", ">=", "<<", ">>", "&&", "||", "++", "--", "+=",
            "-=", "*=", "/=", "%=", "&=", "|=", "^=", "->", "##",
        ]
        .iter()
        .find(|op| rest.starts_with(**op))
        {
            op.len()
        } else {
            rest.chars().next().unwrap().len_utf8()
        };
        tokens.push(&rest[..len]);
        rest = &rest[len..];
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_separate_tokens_and_operators_use_longest_match() {
        assert_eq!(
            tokenize("a/**/b<<=2//x\n != 0").unwrap(),
            ["a", "b", "<<=", "2", "\n", "!=", "0"]
        );
        assert!(tokenize("/*").is_err());
    }
}
