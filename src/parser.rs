use std::collections::{HashMap, HashSet};

use crate::ast::{Expr, Local, Type};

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
    pub params: Vec<Local>,
    pub frame_size: usize,
    pub result: Type,
    pub body: Stmt,
}

struct Parser<'a> {
    tokens: &'a [&'a str],
    scopes: Vec<HashMap<String, Local>>,
    signatures: HashMap<String, (Type, Vec<Type>)>,
    defined: HashSet<String>,
    frame_size: usize,
    result: Type,
}

pub fn parse(tokens: &[&str]) -> Result<Vec<Function>, String> {
    let mut p = Parser {
        tokens,
        scopes: Vec::new(),
        signatures: HashMap::new(),
        defined: HashSet::new(),
        frame_size: 0,
        result: Type::Int,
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

    fn base_type(&mut self) -> Result<Type, String> {
        if self.take("char") {
            Ok(Type::Char)
        } else {
            self.expect("int")?;
            Ok(Type::Int)
        }
    }

    fn pointers(&mut self, mut ty: Type) -> Type {
        while self.take("*") {
            ty = Type::Pointer(Box::new(ty));
        }
        ty
    }

    fn declare(&mut self, name: String, ty: Type) -> Result<Local, String> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(&name) {
            return Err(format!("duplicate local '{name}'"));
        }
        self.frame_size = self
            .frame_size
            .next_multiple_of(ty.align())
            .checked_add(ty.size())
            .filter(|size| *size < i32::MAX as usize - 16)
            .ok_or("stack frame too large")?;
        let local = Local {
            offset: self.frame_size,
            ty,
        };
        scope.insert(name, local.clone());
        Ok(local)
    }

    fn function(&mut self) -> Result<Option<Function>, String> {
        let base = self.base_type()?;
        let result = self.pointers(base);
        let name = self.identifier()?;
        self.expect("(")?;
        self.scopes = vec![HashMap::new()];
        self.frame_size = 0;
        self.result = result.clone();
        let mut types = Vec::new();
        let mut params = Vec::new();
        let old_style = self.peek() == ")";
        if !old_style && !self.take("void") {
            loop {
                let base = self.base_type()?;
                let ty = self.pointers(base);
                if self.peek() != "," && self.peek() != ")" {
                    let param = self.identifier()?;
                    params.push(self.declare(param, ty.clone())?);
                }
                types.push(ty);
                if !self.take(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        if types.len() > 6 {
            return Err("stack-passed parameters are unsupported".into());
        }
        let count = types.len();
        let signature = (result.clone(), types);
        if self
            .signatures
            .get(&name)
            .is_some_and(|old| *old != signature)
        {
            return Err(format!("conflicting declarations of '{name}'"));
        }
        self.signatures.insert(name.clone(), signature);
        if self.take(";") {
            if old_style {
                return Err("non-prototype function declaration is unsupported".into());
            }
            return Ok(None);
        }
        if params.len() != count {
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
            result,
            frame_size: self.frame_size,
            body,
        }))
    }

    fn block(&mut self) -> Result<Stmt, String> {
        let mut items = Vec::new();
        while !self.take("}") {
            if matches!(self.peek(), "int" | "char") {
                let base = self.base_type()?;
                loop {
                    let mut ty = self.pointers(base.clone());
                    let name = self.identifier()?;
                    if self.take("[") {
                        let text = self.peek();
                        let n = integer(text)?;
                        self.take(text);
                        self.expect("]")?;
                        if n <= 0 || ty.size() * n as usize >= i32::MAX as usize {
                            return Err("unsupported array bound".into());
                        }
                        ty = Type::Array(Box::new(ty), n as usize);
                    }
                    let var = self.declare(name, ty)?;
                    if self.take("=") {
                        items.push(Stmt::Eval(Expr::Local(var).assign(self.expression(1)?)?));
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
            if !self.result.accepts(&expr) {
                return Err("incompatible return type".into());
            }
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
            let rhs = self.expression(if op == "=" { prec } else { prec + 1 })?;
            lhs = if op == "=" {
                lhs.assign(rhs)?
            } else {
                lhs.binary(op, rhs)?
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr, String> {
        let token = self.peek();
        if matches!(token, "+" | "-" | "!" | "~" | "&" | "*" | "++" | "--") {
            self.take(token);
            let arg = self.prefix()?;
            return match token {
                "*" => arg.dereference(),
                "&" if arg.is_lvalue() => Ok(Expr::Address(Box::new(arg))),
                "&" => Err("address-of needs an lvalue".into()),
                "++" | "--" => arg.update(token, false),
                "!" => Ok(Expr::Unary(token.into(), Box::new(arg))),
                _ if matches!(arg.ty().decay(), Type::Int | Type::Char) => {
                    Ok(Expr::Unary(token.into(), Box::new(arg)))
                }
                _ => Err(format!("invalid operand for '{token}'")),
            };
        }
        let mut value = self.primary()?;
        loop {
            if self.take("[") {
                let index = self.expression(1)?;
                self.expect("]")?;
                value = value.binary("+", index)?.dereference()?;
            } else if matches!(self.peek(), "++" | "--") {
                let op = self.peek();
                self.take(op);
                value = value.update(op, true)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let token = self.peek();
        if self.take("(") {
            let expr = self.expression(1)?;
            self.expect(")")?;
            return Ok(expr);
        }
        if token.as_bytes()[0].is_ascii_digit() {
            self.take(token);
            return integer(token).map(Expr::Int);
        }
        let name = self.identifier()?;
        let local = self.scopes.iter().rev().find_map(|s| s.get(&name)).cloned();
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
            let (result, types) = self
                .signatures
                .get(&name)
                .ok_or_else(|| format!("undeclared function '{name}'"))?;
            if args.len() != types.len()
                || !types.iter().zip(&args).all(|(ty, arg)| ty.accepts(arg))
            {
                return Err(format!("incompatible arguments for '{name}'"));
            }
            let args = args.into_iter().zip(types.iter().cloned()).collect();
            return Ok(Expr::Call(name, args, result.clone()));
        }
        local
            .map(Expr::Local)
            .ok_or_else(|| format!("undeclared local '{name}'"))
    }
}

fn integer(token: &str) -> Result<i32, String> {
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
    i32::from_str_radix(digits, radix)
        .map_err(|_| format!("unsupported integer constant '{token}'"))
}
