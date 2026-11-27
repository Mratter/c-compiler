use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ast::{Expr, Local, Type};
use crate::integer::{self, Integer};
use crate::record::{Definitions, Record};

#[derive(Debug)]
pub enum Stmt {
    Block(Vec<Stmt>),
    Eval(Expr),
    Initialize(Local, Vec<InitialValue>),
    Return(Option<Expr>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    Loop {
        init: Option<Expr>,
        cond: Option<Expr>,
        step: Option<Expr>,
        body: Box<Stmt>,
        post: bool,
    },
}

#[derive(Debug)]
pub struct InitialValue {
    pub offset: usize,
    pub ty: Type,
    pub expr: Expr,
}
pub struct Data {
    pub offset: usize,
    pub width: usize,
    pub bits: u64,
}
pub struct Object {
    pub ty: Type,
    pub internal: bool,
    pub defined: bool,
    pub value: Option<Vec<Data>>,
}
pub struct Unit {
    _records: Definitions,
    pub globals: BTreeMap<String, Object>,
    pub functions: Vec<Function>,
}
pub struct Function {
    pub internal: bool,
    pub name: String,
    pub params: Vec<Local>,
    pub frame_size: usize,
    pub result: Type,
    pub body: Stmt,
}

#[derive(Clone)]
enum Binding {
    Local(Local),
    Alias(Type),
}

struct Parser<'a> {
    tags: Vec<HashMap<String, Record>>,
    records: Definitions,
    tokens: &'a [&'a str],
    scopes: Vec<HashMap<String, Binding>>,
    signatures: HashMap<String, (Type, Vec<Type>)>,
    defined: HashSet<String>,
    globals: BTreeMap<String, Object>,
    internal: HashSet<String>,
    frame_size: usize,
    result: Type,
}

pub fn parse(tokens: &[&str]) -> Result<Unit, String> {
    let mut p = Parser {
        tokens,
        tags: vec![HashMap::new()],
        records: Vec::new(),
        scopes: vec![HashMap::new()],
        signatures: HashMap::new(),
        defined: HashSet::new(),
        globals: BTreeMap::new(),
        internal: HashSet::new(),
        frame_size: 0,
        result: Type::Integer(Integer::INT),
    };
    let mut functions = Vec::new();
    while !p.tokens.is_empty() {
        if let Some(function) = p.external_declaration()? {
            functions.push(function);
        }
        p.scopes.truncate(1);
        p.tags.truncate(1);
    }
    Ok(Unit {
        globals: p.globals,
        _records: p.records,
        functions,
    })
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
        const KEYWORDS: &str = "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while _Alignas _Alignof _Atomic _Bool _Complex _Generic _Imaginary _Noreturn _Static_assert _Thread_local";
        let valid = token.as_bytes()[0].is_ascii_alphabetic() || token.starts_with('_');
        if !valid || KEYWORDS.split_whitespace().any(|k| k == token) {
            return Err(format!("expected an identifier, found '{token}'"));
        }
        self.take(token);
        Ok(token.into())
    }

    fn binding(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn starts_type(&self) -> bool {
        matches!(self.peek(), "void" | "struct" | "union")
            || integer::specifier(self.peek())
            || matches!(self.binding(self.peek()), Some(Binding::Alias(_)))
    }

    fn base_type(&mut self) -> Result<Type, String> {
        if let Some(Binding::Alias(ty)) = self.binding(self.peek()) {
            let ty = ty.clone();
            self.take(self.peek());
            return Ok(ty);
        }
        if matches!(self.peek(), "struct" | "union") {
            return self.record_type();
        }
        if self.take("void") {
            Ok(Type::Void)
        } else {
            let mut words = Vec::new();
            while integer::specifier(self.peek()) {
                words.push(self.peek());
                self.take(self.peek());
            }
            if words.is_empty() {
                return Err(format!("expected type, found '{}'", self.peek()));
            }
            Ok(Type::Integer(integer::declared(&words)?))
        }
    }

    fn record_type(&mut self) -> Result<Type, String> {
        let union = self.peek() == "union";
        self.take(self.peek());
        let tag = if self.peek() == "{" {
            None
        } else {
            Some(self.identifier()?)
        };
        let body = self.take("{");
        let record = if let Some(name) = tag {
            let previous = if body || self.peek() == ";" {
                self.tags.last().unwrap().get(&name)
            } else {
                self.tags.iter().rev().find_map(|tags| tags.get(&name))
            };
            if let Some(prev) = previous {
                if prev.union != union {
                    return Err(format!("conflicting tag '{name}'"));
                }
                prev.clone()
            } else {
                let new = Record::new(union, &mut self.records);
                self.tags.last_mut().unwrap().insert(name, new.clone());
                new
            }
        } else {
            Record::new(union, &mut self.records)
        };
        if body {
            let mut fields = Vec::new();
            while !self.take("}") {
                let base = self.base_type()?;
                loop {
                    let ty = self.pointers(base.clone());
                    let name = self.identifier()?;
                    let ty = self.object_type(ty)?;
                    fields.push((name, ty));
                    if !self.take(",") {
                        break;
                    }
                }
                self.expect(";")?;
            }
            record.define(fields)?;
        }
        Ok(Type::Record(record))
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
        scope.insert(name, Binding::Local(local.clone()));
        Ok(local)
    }

    fn object_type(&mut self, ty: Type) -> Result<Type, String> {
        if ty.size() == 0 {
            return Err("object has incomplete type".into());
        }
        self.array_suffix(ty)
    }

    fn array_suffix(&mut self, mut ty: Type) -> Result<Type, String> {
        if self.take("[") {
            if ty == Type::Void {
                return Err("array element has void type".into());
            }
            if self.take("]") {
                return Ok(Type::Array(Box::new(self.array_suffix(ty)?), 0));
            }
            let n = crate::constant::integer(&self.expression(1)?)?;
            self.expect("]")?;
            ty = self.array_suffix(ty)?;
            if n == 0
                || n >= i32::MAX as u64
                || ty
                    .size()
                    .checked_mul(n as usize)
                    .is_none_or(|size| size >= i32::MAX as usize)
            {
                return Err("unsupported array bound".into());
            }
            ty = Type::Array(Box::new(ty), n as usize);
        }
        Ok(ty)
    }

    fn typedef(&mut self) -> Result<(), String> {
        let base = self.base_type()?;
        loop {
            let ty = self.pointers(base.clone());
            let name = self.identifier()?;
            let ty = self.array_suffix(ty)?;
            if self.scopes.len() == 1
                && (self.globals.contains_key(&name) || self.signatures.contains_key(&name))
            {
                return Err(format!(
                    "'{name}' already declared as an object or function"
                ));
            }
            let scope = self.scopes.last_mut().unwrap();
            if scope
                .get(&name)
                .is_some_and(|binding| !matches!(binding,Binding::Alias(prev) if *prev==ty))
            {
                return Err(format!("conflicting typedef '{name}'"));
            }
            scope.insert(name, Binding::Alias(ty));
            if !self.take(",") {
                break;
            }
        }
        self.expect(";")
    }

    fn external_declaration(&mut self) -> Result<Option<Function>, String> {
        if self.take("typedef") {
            self.typedef()?;
            return Ok(None);
        }
        let external = self.take("extern");
        let internal = self.take("static");
        if external && internal {
            return Err("conflicting storage classes".into());
        }
        let base = self.base_type()?;
        if matches!(base, Type::Record(_)) && self.take(";") {
            return Ok(None);
        }
        let result = self.pointers(base.clone());
        let name = self.identifier()?;
        if !self.take("(") {
            let mut name = name;
            let mut ty = result;
            loop {
                let mut object_type = self.object_type(ty)?;
                if self.scopes[0].contains_key(&name) {
                    return Err(format!("'{name}' already declared as typedef"));
                }
                if self.signatures.contains_key(&name) {
                    return Err(format!("'{name}' already declared as function"));
                }
                let value = if self.take("=") {
                    let entries = self.initializer(&mut object_type)?;
                    let mut data = Vec::new();
                    for entry in entries {
                        let n = crate::constant::integer(&entry.expr)?;
                        data.push(Data {
                            offset: entry.offset,
                            width: entry.ty.size(),
                            bits: match entry.ty {
                                Type::Integer(i) => i.convert(n),
                                _ => n,
                            },
                        });
                    }
                    Some(data)
                } else {
                    None
                };
                if object_type.size() == 0 {
                    return Err("incomplete file-scope array".into());
                }
                let obj = self.globals.entry(name.clone()).or_insert(Object {
                    ty: object_type.clone(),
                    internal,
                    defined: false,
                    value: None,
                });
                if obj.ty != object_type
                    || (internal && !obj.internal)
                    || (!external && !internal && obj.internal)
                {
                    return Err(format!("conflicting declarations of '{name}'"));
                }
                if value.is_some() && obj.value.is_some() {
                    return Err(format!("duplicate definition of '{name}'"));
                }
                obj.defined |= !external || value.is_some();
                if value.is_some() {
                    obj.value = value;
                }
                if !self.take(",") {
                    break;
                }
                ty = self.pointers(base.clone());
                name = self.identifier()?;
            }
            self.expect(";")?;
            return Ok(None);
        }
        if matches!(result, Type::Record(_)) {
            return Err("record returns by value unsupported".into());
        }
        if matches!(result, Type::Array(..)) {
            return Err("function cannot return an array".into());
        }
        if self.scopes[0].contains_key(&name) {
            return Err(format!("'{name}' already declared as typedef"));
        }
        if self.globals.contains_key(&name) {
            return Err(format!("'{name}' already declared as object"));
        }
        if internal {
            if self.signatures.contains_key(&name) && !self.internal.contains(&name) {
                return Err(format!("conflicting linkage of '{name}'"));
            }
            self.internal.insert(name.clone());
        }
        self.scopes.push(HashMap::new());
        self.tags.push(HashMap::new());
        self.frame_size = 0;
        self.result = result.clone();
        let mut types = Vec::new();
        let mut params = Vec::new();
        let old_style = self.peek() == ")";
        if !old_style {
            loop {
                let base = self.base_type()?;
                let mut ty = self.pointers(base);
                if ty == Type::Void {
                    if types.is_empty() && self.peek() == ")" {
                        break;
                    }
                    return Err("parameter has void type".into());
                }
                let param = if matches!(self.peek(), "," | ")" | "[") {
                    None
                } else {
                    Some(self.identifier()?)
                };
                if self.tokens.starts_with(&["[", "]"]) {
                    self.tokens = &self.tokens[2..];
                    ty = Type::Pointer(Box::new(ty));
                } else {
                    ty = self.array_suffix(ty)?.decay();
                }
                if matches!(ty, Type::Record(_)) {
                    return Err("record parameters by value unsupported".into());
                }
                if let Some(name) = param {
                    params.push(self.declare(name, ty.clone())?);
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
            internal: self.internal.contains(&name),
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
            if self.take("typedef") {
                self.typedef()?;
            } else if self.starts_type() {
                let base = self.base_type()?;
                if matches!(base, Type::Record(_)) && self.take(";") {
                    continue;
                }
                loop {
                    let ty = self.pointers(base.clone());
                    let name = self.identifier()?;
                    let mut ty = self.object_type(ty)?;
                    if ty.size() == 0 {
                        self.expect("=")?;
                        let entries = self.initializer(&mut ty)?;
                        let var = self.declare(name, ty)?;
                        items.push(Stmt::Initialize(var, entries));
                    } else {
                        let var = self.declare(name, ty.clone())?;
                        if self.take("=") {
                            let entries = self.initializer(&mut ty)?;
                            items.push(Stmt::Initialize(var, entries));
                        }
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

    fn initializer(&mut self, ty: &mut Type) -> Result<Vec<InitialValue>, String> {
        let mut entries = Vec::new();
        self.init_at(ty, 0, &mut entries)?;
        Ok(entries)
    }

    fn init_at(
        &mut self,
        ty: &mut Type,
        offset: usize,
        entries: &mut Vec<InitialValue>,
    ) -> Result<(), String> {
        let braces = self.take("{");
        if let Type::Array(elem, count) = ty {
            if self.peek().starts_with('"')
                && matches!(**elem,Type::Integer(i) if i.rank==integer::Rank::Char)
            {
                let Expr::StringLiteral(mut bytes) = self.primary()? else {
                    unreachable!()
                };
                if *count == 0 {
                    *count = bytes.len();
                }
                if bytes.len() == *count + 1 {
                    bytes.pop();
                }
                if bytes.len() > *count {
                    return Err("string initializer too long".into());
                }
                for (i, b) in bytes.into_iter().enumerate() {
                    entries.push(InitialValue {
                        offset: offset + i,
                        ty: (**elem).clone(),
                        expr: Expr::Int(b as u64, Integer::INT),
                    });
                }
            } else {
                if !braces {
                    return Err("array initializer requires braces or a string".into());
                }
                let mut i = 0usize;
                loop {
                    if *count != 0 && i >= *count {
                        return Err("too many array initializers".into());
                    }
                    let stride = elem.size();
                    if stride == 0
                        || (i + 1)
                            .checked_mul(stride)
                            .is_none_or(|size| size >= i32::MAX as usize)
                    {
                        return Err("invalid initialized array size".into());
                    }
                    self.init_at(&mut elem.clone(), offset + i * stride, entries)?;
                    i += 1;
                    if self.peek() != "," || self.tokens.get(1) == Some(&"}") {
                        break;
                    }
                    self.take(",");
                }
                if *count == 0 {
                    *count = i;
                }
            }
        } else if let Type::Record(record) = ty
            && braces
        {
            let fields = record
                .with_layout(|l| l.fields.clone())
                .ok_or("incomplete record initializer")?;
            let mut members = fields
                .into_iter()
                .take(if record.union { 1 } else { usize::MAX });
            loop {
                let mut f = members.next().ok_or("too many record initializers")?;
                self.init_at(&mut f.ty, offset + f.offset, entries)?;
                if self.peek() != "," || self.tokens.get(1) == Some(&"}") {
                    break;
                }
                self.take(",");
            }
        } else {
            let expr = self.expression(1)?;
            if !ty.accepts(&expr) {
                return Err("incompatible initializer".into());
            }
            entries.push(InitialValue {
                offset,
                ty: ty.clone(),
                expr,
            });
        }
        if braces {
            self.take(",");
            self.expect("}")?;
        }
        Ok(())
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
        if !cond.ty().decay().scalar() {
            return Err("condition has void type".into());
        }
        Ok(cond)
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        if self.take("{") {
            self.scopes.push(HashMap::new());
            self.tags.push(HashMap::new());
            let body = self.block()?;
            self.scopes.pop();
            self.tags.pop();
            return Ok(body);
        }
        if self.take("return") {
            if self.take(";") {
                if self.result != Type::Void {
                    return Err("missing return value".into());
                }
                return Ok(Stmt::Return(None));
            }
            let expr = self.expression(1)?;
            self.expect(";")?;
            if !self.result.accepts(&expr) {
                return Err("incompatible return type".into());
            }
            return Ok(Stmt::Return(Some(expr)));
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
            if cond.as_ref().is_some_and(|e| !e.ty().decay().scalar()) {
                return Err("condition has void type".into());
            }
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
            let prec = if op == "=" {
                1
            } else if let Some(level) = binary_precedence(op) {
                level
            } else {
                break;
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
        let sizeof = self.take("sizeof");
        let saved = self.tokens;
        if self.take("(") && self.starts_type() {
            let base = self.base_type()?;
            let ty = self.pointers(base);
            let ty = self.array_suffix(ty)?;
            self.expect(")")?;
            if sizeof {
                return Self::size_of(ty);
            }
            if matches!(ty, Type::Array(..)) {
                return Err("cast to array type".into());
            }
            let arg = self.prefix()?;
            if ty != Type::Void && !(ty.scalar() && arg.ty().decay().scalar()) {
                return Err("cast from void".into());
            }
            return Ok(Expr::Cast(Box::new(arg), ty));
        }
        self.tokens = saved;
        if sizeof {
            return Self::size_of(self.prefix()?.ty());
        }
        if matches!(token, "+" | "-" | "!" | "~" | "&" | "*" | "++" | "--") {
            self.take(token);
            let arg = self.prefix()?;
            return match token {
                "*" => arg.dereference(),
                "&" if arg.is_lvalue() => Ok(Expr::Address(Box::new(arg))),
                "&" => Err("address-of needs an lvalue".into()),
                "++" | "--" => arg.update(token, false),
                "!" if arg.ty().decay().scalar() => Ok(Expr::Unary(token.into(), Box::new(arg))),
                _ if matches!(arg.ty().decay(), Type::Integer(_)) => {
                    Ok(Expr::Unary(token.into(), Box::new(arg.promote())))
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
            } else if matches!(self.peek(), "." | "->") {
                if self.take("->") {
                    value = value.dereference()?;
                } else {
                    self.take(".");
                }
                let name = self.identifier()?;
                let Type::Record(record) = value.ty() else {
                    return Err("member access requires a record".into());
                };
                let field = record
                    .with_layout(|layout| layout.fields.iter().find(|f| f.name == name).cloned())
                    .flatten()
                    .ok_or_else(|| format!("unknown member '{name}'"))?;
                value = Expr::Member(Box::new(value), field);
            } else if matches!(self.peek(), "++" | "--") {
                let op = self.peek();
                self.take(op);
                value = value.update(op, true)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn size_of(ty: Type) -> Result<Expr, String> {
        if ty.size() == 0 {
            return Err("sizeof needs a complete object type".into());
        }
        Ok(Expr::Int(ty.size() as u64, Integer::SIZE))
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let token = self.peek();
        if self.take("(") {
            let expr = self.expression(1)?;
            self.expect(")")?;
            return Ok(expr);
        }
        if token.starts_with('"') {
            let mut bytes = Vec::new();
            while self.peek().starts_with('"') {
                let part = self.peek();
                bytes.extend(crate::literal::bytes(part)?);
                self.take(part);
            }
            bytes.push(0);
            return Ok(Expr::StringLiteral(bytes));
        }
        if token.starts_with('\'') {
            self.take(token);
            let bytes = crate::literal::bytes(token)?;
            if bytes.len() != 1 {
                return Err("unsupported character constant".into());
            }
            return Ok(Expr::Int(bytes[0] as i8 as i64 as u64, Integer::INT));
        }
        if token.as_bytes()[0].is_ascii_digit() {
            self.take(token);
            return integer::constant(token).map(|(n, i)| Expr::Int(n, i));
        }
        let name = self.identifier()?;
        let local = match self.binding(&name) {
            Some(Binding::Local(var)) => Some(var.clone()),
            Some(Binding::Alias(_)) => {
                return Err(format!("type name '{name}' used as an expression"));
            }
            None => None,
        };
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
            .or_else(|| {
                self.globals
                    .get(&name)
                    .map(|obj| Expr::Global(name.clone(), obj.ty.clone()))
            })
            .ok_or_else(|| format!("undeclared object '{name}'"))
    }
}

pub fn binary_precedence(op: &str) -> Option<u8> {
    Some(match op {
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
        _ => return None,
    })
}
