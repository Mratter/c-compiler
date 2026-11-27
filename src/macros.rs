use std::collections::{HashMap, VecDeque};

#[derive(PartialEq)]
pub struct Definition {
    pub params: Option<Vec<String>>,
    pub body: Vec<String>,
    pub id: usize,
}

pub fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn define(
    names: &mut HashMap<String, Definition>,
    name: &str,
    mut body: &[&str],
    id: usize,
) -> Result<(), String> {
    let mut params = None;
    if body.first() == Some(&"(")
        && name.as_ptr() as usize + name.len() == body[0].as_ptr() as usize
    {
        body = &body[1..];
        let mut args = Vec::new();
        if body.first() != Some(&")") {
            loop {
                let (&arg, rest) = body.split_first().ok_or("missing macro parameter")?;
                if !identifier(arg) || args.iter().any(|p| p == arg) {
                    return Err("unsupported or duplicate macro parameter".into());
                }
                args.push(arg.to_owned());
                body = rest;
                if body.first() != Some(&",") {
                    break;
                }
                body = &body[1..];
            }
        }
        body = body
            .strip_prefix(&[")"])
            .ok_or("missing end of macro parameter list")?;
        params = Some(args);
    }
    if body.iter().any(|t| matches!(*t, "#" | "##")) {
        return Err("macro # and ## operators are unsupported".into());
    }
    let body = body.iter().map(|t| (*t).to_owned()).collect();
    if let Some(old) = names.get(name) {
        if old.params != params || old.body != body {
            return Err(format!("conflicting definition of '{name}'"));
        }
    } else {
        names.insert(name.into(), Definition { params, body, id });
    }
    Ok(())
}

#[derive(Clone)]
struct Token {
    text: String,
    // A token produced while a macro is disabled must keep that fact on rescanning.
    hidden: Vec<usize>,
}

pub fn expand(
    tokens: &[&str],
    names: &HashMap<String, Definition>,
    budget: &mut usize,
) -> Result<Vec<String>, String> {
    let queue = tokens
        .iter()
        .map(|s| Token {
            text: (*s).into(),
            hidden: Vec::new(),
        })
        .collect();
    Ok(rescan(queue, names, budget, 0)?
        .into_iter()
        .map(|t| t.text)
        .collect())
}

fn arguments(queue: &mut VecDeque<Token>) -> Result<(Vec<VecDeque<Token>>, Token), String> {
    let mut args = Vec::new();
    let mut arg = VecDeque::new();
    let mut depth = 0;
    while let Some(t) = queue.pop_front() {
        match t.text.as_str() {
            "(" => depth += 1,
            ")" if depth == 0 => {
                args.push(arg);
                return Ok((args, t));
            }
            ")" => depth -= 1,
            "," if depth == 0 => {
                args.push(std::mem::take(&mut arg));
                continue;
            }
            _ => (),
        }
        arg.push_back(t);
    }
    Err("unterminated macro invocation".into())
}

fn rescan(
    mut queue: VecDeque<Token>,
    names: &HashMap<String, Definition>,
    budget: &mut usize,
    depth: usize,
) -> Result<Vec<Token>, String> {
    if depth >= 128 {
        return Err("macro argument nesting limit exceeded".into());
    }
    let mut out = Vec::new();
    while let Some(token) = queue.pop_front() {
        *budget = budget
            .checked_sub(1)
            .ok_or("macro expansion limit exceeded")?;
        let Some(def) = names.get(&token.text) else {
            out.push(token);
            continue;
        };
        if token.hidden.contains(&def.id)
            || (def.params.is_some() && queue.front().is_none_or(|t| t.text != "("))
        {
            out.push(token);
            continue;
        }
        let mut hide = token.hidden;
        let mut expanded = HashMap::new();
        if let Some(params) = &def.params {
            queue.pop_front();
            let (mut args, end) = arguments(&mut queue)?;
            hide.retain(|id| end.hidden.contains(id));
            if params.is_empty() && args.len() == 1 && args[0].is_empty() {
                args.clear();
            }
            if args.len() != params.len() {
                return Err(format!("wrong argument count for macro '{}'", token.text));
            }
            for (name, arg) in params.iter().zip(args) {
                if def.body.contains(name) {
                    expanded.insert(name, rescan(arg, names, budget, depth + 1)?);
                }
            }
        }
        hide.push(def.id);
        for word in def.body.iter().rev() {
            if let Some(arg) = expanded.get(word) {
                if queue.len().saturating_add(arg.len()) > *budget {
                    return Err("macro expansion limit exceeded".into());
                }
                for t in arg.iter().rev() {
                    let mut t = t.clone();
                    for id in &hide {
                        if !t.hidden.contains(id) {
                            t.hidden.push(*id);
                        }
                    }
                    queue.push_front(t);
                }
            } else {
                if queue.len() >= *budget {
                    return Err("macro expansion limit exceeded".into());
                }
                queue.push_front(Token {
                    text: word.clone(),
                    hidden: hide.clone(),
                });
            }
        }
    }
    Ok(out)
}
