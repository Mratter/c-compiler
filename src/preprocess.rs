use std::collections::HashMap;

type Macros<'a> = HashMap<&'a str, &'a [&'a str]>;

fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn expand<'a>(
    token: &'a str,
    macros: &Macros<'a>,
    active: &mut Vec<&'a str>,
    out: &mut Vec<&'a str>,
    budget: &mut usize,
) -> Result<(), String> {
    *budget = budget
        .checked_sub(1)
        .ok_or("macro expansion limit exceeded")?;
    if let Some(replacement) = macros.get(token) {
        if !active.contains(&token) {
            if active.len() >= 128 {
                return Err("macro nesting limit exceeded".into());
            }
            active.push(token);
            for next in *replacement {
                expand(next, macros, active, out, budget)?;
            }
            active.pop();
            return Ok(());
        }
    }
    out.push(token);
    Ok(())
}

pub fn process<'a>(tokens: &'a [&'a str]) -> Result<Vec<&'a str>, String> {
    let mut macros = Macros::new();
    let mut output = Vec::new();
    let mut enabled = true;
    let mut conditions = Vec::new();
    let mut budget = 2_000_000;
    for line in tokens.split(|t| *t == "\n") {
        let Some(directive) = line.strip_prefix(&["#"]) else {
            if enabled {
                for token in line {
                    expand(token, &macros, &mut Vec::new(), &mut output, &mut budget)?;
                }
            }
            continue;
        };
        match directive {
            [kind @ ("ifdef" | "ifndef"), name] if identifier(name) => {
                conditions.push((enabled, false));
                enabled &= macros.contains_key(name) == (*kind == "ifdef");
            }
            ["else"] => {
                let (parent, seen_else) = conditions.last_mut().ok_or("unmatched #else")?;
                if *seen_else {
                    return Err("duplicate #else".into());
                }
                *seen_else = true;
                enabled = *parent && !enabled;
            }
            ["endif"] => {
                enabled = conditions.pop().ok_or("unmatched #endif")?.0;
            }
            ["if" | "elif" | "ifdef" | "ifndef" | "else" | "endif", ..] => {
                return Err(format!(
                    "unsupported conditional directive #{}",
                    directive[0]
                ));
            }
            _ if !enabled => (),
            ["define", name, replacement @ ..] if identifier(name) => {
                if replacement.first() == Some(&"(")
                    && name.as_ptr() as usize + name.len() == replacement[0].as_ptr() as usize
                {
                    return Err("function-like macros are unsupported".into());
                }
                if replacement.iter().any(|t| matches!(*t, "#" | "##")) {
                    return Err("macro # and ## operators are unsupported".into());
                }
                if macros
                    .insert(name, replacement)
                    .is_some_and(|old| old != replacement)
                {
                    return Err(format!("conflicting definition of '{name}'"));
                }
            }
            ["undef", name] if identifier(name) => {
                macros.remove(name);
            }
            [] => (),
            [kind, ..] => return Err(format!("unsupported preprocessing directive #{kind}")),
        }
    }
    if !conditions.is_empty() {
        return Err("missing #endif".into());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    #[test]
    fn expands_at_use_and_leaves_recursive_reference_unexpanded() {
        let ts = tokenize("#define N K\n#define K (3)\nN\n#undef K\n#define K N\nN").unwrap();
        assert_eq!(process(&ts).unwrap(), ["(", "3", ")", "N"]);
    }

    #[test]
    fn ignores_inactive_text_and_detects_unbalanced_conditionals() {
        let ts =
            tokenize("#ifdef NEVER\n#bogus\n#ifndef ALSO\nno\n#endif\n#else\nyes\n#endif").unwrap();
        assert_eq!(process(&ts).unwrap(), ["yes"]);
        assert!(process(&tokenize("#ifndef N").unwrap()).is_err());
        assert!(process(&tokenize("#define F(x) x").unwrap()).is_err());
    }
}
