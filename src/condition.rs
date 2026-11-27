use crate::{
    literal,
    macros::{self, Definition},
};
use std::collections::HashMap;

// Preprocessing arithmetic uses intmax_t and uintmax_t on the target.
#[derive(Clone, Copy)]
struct Value {
    bits: u64,
    unsigned: bool,
}

impl Value {
    fn boolean(b: bool) -> Self {
        Self {
            bits: u64::from(b),
            unsigned: false,
        }
    }
    fn truth(self) -> bool {
        self.bits != 0
    }
    fn integer(word: &str) -> Result<Self, String> {
        if macros::identifier(word) {
            return Ok(Self::boolean(false));
        }
        if word.starts_with('\'') {
            let bytes = literal::bytes(word)?;
            if bytes.len() != 1 {
                return Err("unsupported character constant in #if".into());
            }
            return Ok(Self {
                bits: bytes[0] as i8 as i64 as u64,
                unsigned: false,
            });
        }
        let digits = word.trim_end_matches(['u', 'U', 'l', 'L']);
        let suffix = &word[digits.len()..];
        if suffix.contains("lL")
            || suffix.contains("Ll")
            || !matches!(
                suffix.to_ascii_lowercase().as_str(),
                "" | "u" | "l" | "ll" | "ul" | "ull" | "lu" | "llu"
            )
        {
            return Err(format!("invalid integer suffix in '{word}'"));
        }
        let (digits, base) = if let Some(s) = digits
            .strip_prefix("0x")
            .or_else(|| digits.strip_prefix("0X"))
        {
            (s, 16)
        } else if digits.starts_with('0') {
            (digits, 8)
        } else {
            (digits, 10)
        };
        let bits = u64::from_str_radix(digits, base)
            .map_err(|_| format!("invalid integer in #if: '{word}'"))?;
        let unsigned =
            suffix.to_ascii_lowercase().contains('u') || (base != 10 && bits > i64::MAX as u64);
        if !unsigned && bits > i64::MAX as u64 {
            return Err("signed preprocessing constant out of range".into());
        }
        Ok(Self { bits, unsigned })
    }

    fn binary(self, op: &str, rhs: Self, eval: bool) -> Result<Self, String> {
        let (a, b) = (self.bits, rhs.bits);
        let unsigned = self.unsigned || rhs.unsigned;
        let (sa, sb) = (a as i64, b as i64);
        let cmp = if unsigned { a.cmp(&b) } else { sa.cmp(&sb) };
        let overflow = || "signed overflow in #if".to_owned();
        let bits = match op {
            "&&" => return Ok(Self::boolean(self.truth() && rhs.truth())),
            "||" => return Ok(Self::boolean(self.truth() || rhs.truth())),
            "==" => return Ok(Self::boolean(a == b)),
            "!=" => return Ok(Self::boolean(a != b)),
            "<" => return Ok(Self::boolean(cmp.is_lt())),
            "<=" => return Ok(Self::boolean(!cmp.is_gt())),
            ">" => return Ok(Self::boolean(cmp.is_gt())),
            ">=" => return Ok(Self::boolean(!cmp.is_lt())),
            "<<" | ">>" => {
                let bits = if !eval {
                    0
                } else if b >= 64 {
                    return Err("invalid shift count in #if".into());
                } else if op == "<<" {
                    a << b
                } else if self.unsigned {
                    a >> b
                } else {
                    (sa >> b) as u64
                };
                return Ok(Self {
                    bits,
                    unsigned: self.unsigned,
                });
            }
            _ if !eval => 0,
            "&" => a & b,
            "|" => a | b,
            "^" => a ^ b,
            "+" if unsigned => a.wrapping_add(b),
            "-" if unsigned => a.wrapping_sub(b),
            "*" if unsigned => a.wrapping_mul(b),
            "+" => sa.checked_add(sb).ok_or_else(overflow)? as u64,
            "-" => sa.checked_sub(sb).ok_or_else(overflow)? as u64,
            "*" => sa.checked_mul(sb).ok_or_else(overflow)? as u64,
            "/" | "%" if b == 0 => return Err("division by zero in #if".into()),
            "/" if unsigned => a / b,
            "%" if unsigned => a % b,
            "/" => sa.checked_div(sb).ok_or_else(overflow)? as u64,
            "%" => sa.checked_rem(sb).ok_or_else(overflow)? as u64,
            _ => unreachable!(),
        };
        Ok(Self { bits, unsigned })
    }
}

pub fn evaluate(
    words: &[&str],
    names: &HashMap<String, Definition>,
    budget: &mut usize,
) -> Result<bool, String> {
    let mut replaced = Vec::new();
    let mut input = words.iter().copied().peekable();
    while let Some(word) = input.next() {
        if word != "defined" {
            replaced.push(word);
            continue;
        }
        let paren = input.next_if_eq(&"(").is_some();
        let name = input
            .next()
            .filter(|n| macros::identifier(n))
            .ok_or("defined requires a macro name")?;
        if paren && input.next() != Some(")") {
            return Err("missing ')' after defined".into());
        }
        replaced.push(if names.contains_key(name) { "1" } else { "0" });
    }
    let tokens = macros::expand(&replaced, names, budget)?;
    let mut parser = Parser { words: &tokens };
    let result = parser.expr(1, true)?;
    if !parser.words.is_empty() {
        return Err(format!("unexpected '{}' in #if", parser.words[0]));
    }
    Ok(result.truth())
}

struct Parser<'a> {
    words: &'a [String],
}
impl<'a> Parser<'a> {
    fn next(&mut self) -> Result<&'a str, String> {
        let (word, rest) = self
            .words
            .split_first()
            .ok_or("unexpected end of #if expression")?;
        self.words = rest;
        Ok(word)
    }
    fn expr(&mut self, min: u8, eval: bool) -> Result<Value, String> {
        let token = self.next()?;
        let mut lhs = match token {
            "(" => {
                let value = self.expr(1, eval)?;
                if self.next()? != ")" {
                    return Err("missing ')' in #if".into());
                }
                value
            }
            "+" | "-" | "!" | "~" => {
                let arg = self.expr(12, eval)?;
                match token {
                    "!" => Value::boolean(!arg.truth()),
                    "~" => Value {
                        bits: !arg.bits,
                        ..arg
                    },
                    "-" => Value::boolean(false).binary("-", arg, eval)?,
                    _ => arg,
                }
            }
            _ => Value::integer(token)?,
        };
        while let Some(op) = self.words.first().map(String::as_str) {
            if op == "?" && min <= 1 {
                self.next()?;
                let yes = self.expr(1, eval && lhs.truth())?;
                if self.next()? != ":" {
                    return Err("missing ':' in #if".into());
                }
                let no = self.expr(1, eval && !lhs.truth())?;
                lhs = Value {
                    bits: if lhs.truth() { yes.bits } else { no.bits },
                    unsigned: yes.unsigned || no.unsigned,
                };
                continue;
            }
            let Some(prec) = crate::parser::binary_precedence(op) else {
                break;
            };
            if prec < min {
                break;
            }
            self.next()?;
            let enabled = eval && !(op == "&&" && !lhs.truth() || op == "||" && lhs.truth());
            let rhs = self.expr(prec + 1, enabled)?;
            lhs = lhs.binary(op, rhs, eval)?;
        }
        Ok(lhs)
    }
}
