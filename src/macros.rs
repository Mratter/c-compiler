use std::collections::{HashMap, VecDeque};

#[derive(Clone, PartialEq)]
struct Token {
    text: String,
    line: u32,
    space: bool,
    // A token produced while a macro is disabled keeps that fact during rescanning.
    hidden: Vec<usize>,
}

impl Token {
    fn new(text: &str, space: bool) -> Self {
        Self {
            text: text.to_owned(),
            line: 0,
            space,
            hidden: Vec::new(),
        }
    }
}

fn adjacent(a: &str, b: &str) -> bool {
    a.as_ptr() as usize + a.len() == b.as_ptr() as usize
}

fn spelled(words: &[&str]) -> Vec<Token> {
    words
        .iter()
        .enumerate()
        .map(|(i, w)| Token::new(w, i > 0 && !adjacent(words[i - 1], w)))
        .collect()
}

#[derive(Clone)]
pub struct Definition {
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<Token>,
    id: usize,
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
    mut words: &[&str],
    id: usize,
) -> Result<(), String> {
    let mut params = None;
    let mut variadic = false;
    if words.first() == Some(&"(") && adjacent(name, words[0]) {
        words = &words[1..];
        let mut args = Vec::new();
        if words.first() != Some(&")") {
            loop {
                let (&arg, rest) = words.split_first().ok_or("missing macro parameter")?;
                words = rest;
                if arg == "..." {
                    args.push("__VA_ARGS__".into());
                    variadic = true;
                    break;
                }
                if !identifier(arg) || arg == "__VA_ARGS__" || args.iter().any(|p| p == arg) {
                    return Err("invalid or duplicate macro parameter".into());
                }
                args.push(arg.into());
                if let Some(rest) = words.strip_prefix(&["..."]) {
                    words = rest;
                    variadic = true;
                    break;
                }
                if words.first() != Some(&",") {
                    break;
                }
                words = &words[1..];
            }
        }
        words = words
            .strip_prefix(&[")"])
            .ok_or("missing end of macro parameter list")?;
        params = Some(args);
    }
    if words.first() == Some(&"##") || words.last() == Some(&"##") {
        return Err("token paste needs two operands".into());
    }
    if let Some(args) = &params {
        for (i, word) in words.iter().enumerate() {
            if *word == "#"
                && !words
                    .get(i + 1)
                    .is_some_and(|w| args.iter().any(|p| p == w))
            {
                return Err("stringification requires a macro parameter".into());
            }
        }
    }
    let body = spelled(words);
    if let Some(old) = names.get(name) {
        if old.params != params || old.variadic != variadic || old.body != body {
            return Err(format!("conflicting definition of '{name}'"));
        }
    } else {
        names.insert(
            name.into(),
            Definition {
                params,
                variadic,
                body,
                id,
            },
        );
    }
    Ok(())
}

pub fn expand(
    tokens: &[&str],
    names: &HashMap<String, Definition>,
    budget: &mut usize,
) -> Result<Vec<String>, String> {
    Ok(rescan(spelled(tokens).into(), names, budget, 0)?
        .into_iter()
        .map(|t| t.text)
        .collect())
}

pub fn expand_lines(
    tokens: &[&str],
    lines: &[u32],
    names: &HashMap<String, Definition>,
    budget: &mut usize,
) -> Result<Vec<String>, String> {
    let mut tokens = spelled(tokens);
    for (token, line) in tokens.iter_mut().zip(lines) {
        token.line = *line;
    }
    Ok(rescan(tokens.into(), names, budget, 0)?
        .into_iter()
        .map(|t| t.text)
        .collect())
}

fn arguments(
    queue: &mut VecDeque<Token>,
    var_index: Option<usize>,
) -> Result<(Vec<Vec<Token>>, Token), String> {
    let mut args = Vec::new();
    let mut arg = Vec::new();
    let mut depth = 0;
    while let Some(t) = queue.pop_front() {
        match t.text.as_str() {
            "(" => depth += 1,
            ")" if depth == 0 => {
                args.push(arg);
                return Ok((args, t));
            }
            ")" => depth -= 1,
            "," if depth == 0 && Some(args.len()) != var_index => {
                args.push(std::mem::take(&mut arg));
                continue;
            }
            _ => (),
        }
        arg.push(t);
    }
    Err("unterminated macro invocation".into())
}

fn stringify(arg: &[Token]) -> String {
    let mut out = String::from("\"");
    for (i, t) in arg.iter().enumerate() {
        if i > 0 && t.space {
            out.push(' ');
        }
        let quoted = crate::literal::quote_offset(&t.text).is_some();
        for ch in t.text.chars() {
            if quoted && matches!(ch, '"' | '\\') {
                out.push('\\');
            }
            out.push(ch);
        }
    }
    out.push('"');
    out
}

fn paste(mut left: Token, right: Token) -> Result<Token, String> {
    if right.text.is_empty() {
        return Ok(left);
    }
    if left.text.is_empty() {
        return Ok(Token {
            space: left.space,
            ..right
        });
    }
    left.text.push_str(&right.text);
    if crate::lexer::tokenize(&left.text)?.as_slice() != [left.text.as_str()] {
        return Err(format!(
            "paste does not form a supported token: '{}'",
            left.text
        ));
    }
    left.hidden.retain(|id| right.hidden.contains(id));
    Ok(left)
}

impl Definition {
    fn substitute(
        &self,
        args: &HashMap<&str, Vec<Token>>,
        names: &HashMap<String, Definition>,
        budget: &mut usize,
        depth: usize,
    ) -> Result<Vec<Token>, String> {
        let mut expanded: HashMap<&str, Vec<Token>> = HashMap::new();
        let mut out = Vec::new();
        let mut words = self.body.iter().peekable();
        let mut join = false;
        while let Some(word) = words.next() {
            if word.text == "##" {
                if join {
                    return Err("consecutive token paste operators".into());
                }
                join = true;
                continue;
            }
            let mut part = if word.text == "#" && self.params.is_some() {
                let name = &words.next().unwrap().text;
                vec![Token::new(&stringify(&args[name.as_str()]), word.space)]
            } else if let Some(raw) = args.get(word.text.as_str()) {
                if join || words.peek().is_some_and(|w| w.text == "##") {
                    if raw.is_empty() {
                        vec![Token::new("", word.space)]
                    } else {
                        raw.clone()
                    }
                } else {
                    let cached = expanded.entry(&word.text);
                    match cached {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
                        std::collections::hash_map::Entry::Vacant(entry) => entry
                            .insert(rescan(raw.clone().into(), names, budget, depth + 1)?)
                            .clone(),
                    }
                }
            } else {
                vec![word.clone()]
            };
            if let Some(first) = part.first_mut() {
                first.space = word.space;
            }
            if join {
                let left = out.pop().ok_or("missing left paste operand")?;
                let mut iter = part.into_iter();
                let right = iter.next().ok_or("missing right paste operand")?;
                out.push(paste(left, right)?);
                out.extend(iter);
                join = false;
            } else {
                out.append(&mut part);
            }
            if out.len() > *budget {
                return Err("macro expansion limit exceeded".into());
            }
        }
        out.retain(|t| !t.text.is_empty());
        Ok(out)
    }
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
        if token.text == "__LINE__" && token.line != 0 {
            out.push(Token::new(&token.line.to_string(), token.space));
            continue;
        }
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
        let mut raw = HashMap::new();
        if let Some(params) = &def.params {
            queue.pop_front();
            let variadic = def.variadic.then(|| params.len() - 1);
            let (mut args, end) = arguments(&mut queue, variadic)?;
            hide.retain(|id| end.hidden.contains(id));
            if params.is_empty() && args.len() == 1 && args[0].is_empty() {
                args.clear();
            }
            if args.len() != params.len() {
                return Err(format!("wrong argument count for macro '{}'", token.text));
            }
            raw.extend(params.iter().map(String::as_str).zip(args));
        }
        hide.push(def.id);
        let mut replacement = def.substitute(&raw, names, budget, depth)?;
        if queue.len().saturating_add(replacement.len()) > *budget {
            return Err("macro expansion limit exceeded".into());
        }
        if let Some(first) = replacement.first_mut() {
            first.space = token.space;
        }
        for mut t in replacement.into_iter().rev() {
            if t.line == 0 {
                t.line = token.line;
            }
            for id in &hide {
                if !t.hidden.contains(id) {
                    t.hidden.push(*id);
                }
            }
            if t.hidden.len() > 128 {
                return Err("macro nesting limit exceeded".into());
            }
            queue.push_front(t);
        }
    }
    Ok(out)
}
