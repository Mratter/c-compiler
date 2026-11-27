use std::collections::{HashMap, HashSet};

#[derive(Debug)]
pub enum Expr {
    Int(i32),
    Local(usize),
    Assign(usize, Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Debug)]
pub enum Stmt {
    Block(Vec<Stmt>),
    Eval(Expr),
    Return(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    Loop {
        init: Option<Expr>,
        cond: Option<Expr>,
        step: Option<Expr>,
        body: Box<Stmt>,
        post: bool,
    },
}

pub struct Function {
    pub name: String,
    pub params: usize,
    pub slots: usize,
    pub body: Stmt,
}

struct Parser<'a> {
    tokens: &'a [&'a str],
    scopes: Vec<HashMap<String, usize>>,
    signatures: HashMap<String, usize>,
    defined: HashSet<String>,
    slots: usize,
}

pub fn parse(tokens: &[&str]) -> Result<Vec<Function>, String> {
    let mut p = Parser {
        tokens,
        scopes: Vec::new(),
        signatures: HashMap::new(),
        defined: HashSet::new(),
        slots: 0,
    };
    let mut functions = Vec::new();
    while !p.tokens.is_empty() {
        if let Some(function) = p.function()? {
            functions.push(function);
        }
    }
    Ok(functions)
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.tokens.first().copied().unwrap_or("<end>")
    }

    fn take(&mut self, token: &str) -> bool {
        if self.peek() != token || self.tokens.is_empty() {
            return false;
        }
        self.tokens = &self.tokens[1..];
        true
    }

    fn expect(&mut self, token: &str) -> Result<(), String> {
        if self.take(token) {
            Ok(())
        } else {
            Err(format!("expected '{token}', found '{}'", self.peek()))
        }
    }

    fn identifier(&mut self) -> Result<String, String> {
        let token = self.peek();
        const KEYWORDS: &str = "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while";
        let valid = token.as_bytes()[0].is_ascii_alphabetic() || token.starts_with('_');
        if !valid
            || KEYWORDS.split_whitespace().any(|k| k == token)
            || token.starts_with('_') && token.as_bytes().get(1).is_some_and(u8::is_ascii_uppercase)
        {
            return Err(format!("expected an identifier, found '{token}'"));
        }
        self.take(token);
        Ok(token.into())
    }

    fn declare(&mut self, name: String) -> Result<usize, String> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(&name) {
            return Err(format!("duplicate local '{name}'"));
        }
        let slot = self.slots;
        self.slots += 1;
        scope.insert(name, slot);
        Ok(slot)
    }

    fn function(&mut self) -> Result<Option<Function>, String> {
        self.expect("int")?;
        let name = self.identifier()?;
        self.expect("(")?;
        self.scopes = vec![HashMap::new()];
        self.slots = 0;
        let mut params = 0;
        let old_style = self.peek() == ")";
        if !old_style && !self.take("void") {
            loop {
                self.expect("int")?;
                if self.peek() != "," && self.peek() != ")" {
                    let param = self.identifier()?;
                    self.declare(param)?;
                }
                params += 1;
                if !self.take(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        if params > 6 {
            return Err("stack-passed parameters are unsupported".into());
        }
        if self
            .signatures
            .insert(name.clone(), params)
            .is_some_and(|n| n != params)
        {
            return Err(format!("conflicting declarations of '{name}'"));
        }
        if self.take(";") {
            if old_style {
                return Err("non-prototype function declaration is unsupported".into());
            }
            return Ok(None);
        }
        if self.slots != params {
            return Err("missing parameter name".into());
        }
        if !self.defined.insert(name.clone()) {
            return Err(format!("duplicate function '{name}'"));
        }
        self.expect("{")?;
        let body = self.block()?;
        Ok(Some(Function {
            name,
            params,
            slots: self.slots,
            body,
        }))
    }

    fn block(&mut self) -> Result<Stmt, String> {
        let mut items = Vec::new();
        while !self.take("}") {
            if self.take("int") {
                loop {
                    let name = self.identifier()?;
                    let slot = self.declare(name)?;
                    if self.take("=") {
                        items.push(Stmt::Eval(Expr::Assign(
                            slot,
                            Box::new(self.expression(1)?),
                        )));
                    }
                    if !self.take(",") {
                        break;
                    }
                }
                self.expect(";")?;
            } else {
                items.push(self.statement()?);
            }
        }
        Ok(Stmt::Block(items))
    }

    fn optional_expr(&mut self, end: &str) -> Result<Option<Expr>, String> {
        if self.take(end) {
            return Ok(None);
        }
        let expr = self.expression(1)?;
        self.expect(end)?;
        Ok(Some(expr))
    }

    fn condition(&mut self) -> Result<Expr, String> {
        self.expect("(")?;
        let cond = self.expression(1)?;
        self.expect(")")?;
        Ok(cond)
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        if self.take("{") {
            self.scopes.push(HashMap::new());
            let body = self.block()?;
            self.scopes.pop();
            return Ok(body);
        }
        if self.take("return") {
            let expr = self.expression(1)?;
            self.expect(";")?;
            return Ok(Stmt::Return(expr));
        }
        if self.take("if") {
            let cond = self.condition()?;
            let yes = Box::new(self.statement()?);
            let no = if self.take("else") {
                Some(Box::new(self.statement()?))
            } else {
                None
            };
            return Ok(Stmt::If(cond, yes, no));
        }
        if self.take("while") {
            let cond = Some(self.condition()?);
            return Ok(Stmt::Loop {
                init: None,
                cond,
                step: None,
                body: Box::new(self.statement()?),
                post: false,
            });
        }
        if self.take("do") {
            let body = Box::new(self.statement()?);
            self.expect("while")?;
            let cond = Some(self.condition()?);
            self.expect(";")?;
            return Ok(Stmt::Loop {
                init: None,
                cond,
                step: None,
                body,
                post: true,
            });
        }
        if self.take("for") {
            self.expect("(")?;
            let init = self.optional_expr(";")?;
            let cond = self.optional_expr(";")?;
            let step = self.optional_expr(")")?;
            return Ok(Stmt::Loop {
                init,
                cond,
                step,
                body: Box::new(self.statement()?),
                post: false,
            });
        }
        if self.take(";") {
            return Ok(Stmt::Block(Vec::new()));
        }
        let value = self.expression(1)?;
        self.expect(";")?;
        Ok(Stmt::Eval(value))
    }

    fn expression(&mut self, min: u8) -> Result<Expr, String> {
        let mut lhs = self.prefix()?;
        loop {
            let op = self.peek();
            let prec = match op {
                "=" => 1,
                "||" => 2,
                "&&" => 3,
                "|" => 4,
                "^" => 5,
                "&" => 6,
                "==" | "!=" => 7,
                "<" | "<=" | ">" | ">=" => 8,
                "<<" | ">>" => 9,
                "+" | "-" => 10,
                "*" | "/" | "%" => 11,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.take(op);
            let rhs = Box::new(self.expression(if op == "=" { prec } else { prec + 1 })?);
            lhs = if op == "=" {
                let Expr::Local(slot) = lhs else {
                    return Err("assignment needs a local lvalue".into());
                };
                Expr::Assign(slot, rhs)
            } else {
                Expr::Binary(op.into(), Box::new(lhs), rhs)
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr, String> {
        let token = self.peek();
        if matches!(token, "+" | "-" | "!" | "~") {
            self.take(token);
            return Ok(Expr::Unary(token.into(), Box::new(self.prefix()?)));
        }
        if self.take("(") {
            let expr = self.expression(1)?;
            self.expect(")")?;
            return Ok(expr);
        }
        if token.as_bytes()[0].is_ascii_digit() {
            self.take(token);
            let (digits, radix) = if let Some(hex) = token
                .strip_prefix("0x")
                .or_else(|| token.strip_prefix("0X"))
            {
                (hex, 16)
            } else if token.starts_with('0') {
                (token, 8)
            } else {
                (token, 10)
            };
            return i32::from_str_radix(digits, radix)
                .map(Expr::Int)
                .map_err(|_| format!("unsupported integer constant '{token}'"));
        }
        let name = self.identifier()?;
        let local = self.scopes.iter().rev().find_map(|s| s.get(&name)).copied();
        if self.take("(") {
            if local.is_some() {
                return Err(format!("called local integer '{name}'"));
            }
            let mut args = Vec::new();
            if self.peek() != ")" {
                loop {
                    args.push(self.expression(1)?);
                    if !self.take(",") {
                        break;
                    }
                }
            }
            self.expect(")")?;
            let count = self
                .signatures
                .get(&name)
                .ok_or_else(|| format!("undeclared function '{name}'"))?;
            if args.len() != *count {
                return Err(format!("wrong argument count for '{name}'"));
            }
            return Ok(Expr::Call(name, args));
        }
        local
            .map(Expr::Local)
            .ok_or_else(|| format!("undeclared local '{name}'"))
    }
}
