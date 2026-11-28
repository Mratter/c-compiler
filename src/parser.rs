use crate::float::Float;
use std::collections::{BTreeMap, HashMap, HashSet};

mod builtins;
mod complex;
mod declarator;
mod vector;
mod initializer;
use crate::ast::{Expr, Local, Qualifiers, Signature, Type};
use crate::integer::{self, Integer};
use crate::record::{Bits, Definitions, Record};

#[derive(Debug)]
pub enum Stmt {
    Block(Vec<Stmt>),
    Eval(Expr),
    Initialize(Local, Vec<InitialValue>),
    Return(Option<Expr>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    Jump(usize),
    // GNU computed goto through a label value.
    IndirectJump(Expr),
    Label(usize, Box<Stmt>),
    Switch {
        value: Expr,
        cases: Vec<(u64, usize)>,
        default: Option<usize>,
        end: usize,
        body: Box<Stmt>,
    },
    Loop {
        end: usize,
        next: usize,
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        step: Option<Expr>,
        body: Box<Stmt>,
        post: bool,
    },
}

impl Stmt {
    pub fn has_label(&self) -> bool {
        match self {
            Stmt::Label(..) => true,
            Stmt::Block(items) => items.iter().any(Stmt::has_label),
            Stmt::If(_, a, b) => a.has_label() || b.as_ref().is_some_and(|b| b.has_label()),
            Stmt::Switch { body, .. } | Stmt::Loop { body, .. } => body.has_label(),
            _ => false,
        }
    }
}

#[derive(Debug)]
pub struct InitialValue {
    pub bits: Option<Bits>,
    pub offset: usize,
    pub ty: Type,
    pub expr: Expr,
}
#[derive(Clone)]
pub struct Data {
    pub offset: usize,
    pub width: usize,
    pub value: crate::constant::StaticValue,
}
pub struct Object {
    pub align: usize,
    // Storage beyond the type's size, for initialized flexible array members.
    pub extent: usize,
    pub ty: Type,
    pub internal: bool,
    pub defined: bool,
    pub value: Option<Vec<Data>>,
}
pub struct Unit {
    pub weak: HashSet<String>,
    // Symbols defined as another symbol of the same unit.
    pub aliases: Vec<(String, String)>,
    pub signatures: HashMap<String, Signature>,
    _records: Definitions,
    pub globals: BTreeMap<String, Object>,
    pub functions: Vec<Function>,
}
pub struct Function {
    pub variadic: bool,
    // Some label's address is taken, possibly from static data.
    pub label_values: bool,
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
    // A variable length array: the pointer to its storage and its element type.
    Vla(Local, Type),
    Function(Signature),
    Alias(Type),
    Enumerator(i32),
    Object(String, Type),
}

struct SwitchLabels {
    ty: Integer,
    cases: Vec<(u64, usize)>,
    default: Option<usize>,
}

#[derive(Default, Clone, Copy)]
pub struct Dialect {
    // GNU C without prototypes: implicit int and implicit function declarations.
    pub permissive: bool,
    // GNU89 inline semantics: extern inline definitions only serve inlining.
    pub gnu89_inline: bool,
}

#[derive(Default, Clone)]
struct Attrs {
    packed: bool,
    aligned: usize,
    mode: Option<usize>,
    weak: bool,
    alias: Option<String>,
    gnu_inline: bool,
    vector_size: Option<usize>,
}

struct Parser<'a> {
    attrs: Attrs,
    // The record standing for each complex type, created on first use.
    complex: Vec<(Float, Type)>,
    // The record standing for each vector type: element, size in bytes, record.
    vectors: Vec<(Type, usize, Type)>,
    label_values: bool,
    vla_bound: Option<Expr>,
    // Stack pointer saves of this function's variable length arrays, in source order.
    vla_saves: Vec<Local>,
    vla_sizes: HashMap<usize, Local>,
    weak: HashSet<String>,
    aliases: Vec<(String, String)>,
    saw_inline: bool,
    gnu89_inline: bool,
    inline_only: HashSet<String>,
    external_declared: HashSet<String>,
    permissive: bool,
    token_count: usize,
    packing: BTreeMap<usize, usize>,
    next_label: usize,
    loops: Vec<usize>,
    breaks: Vec<usize>,
    switches: Vec<SwitchLabels>,
    labels: HashMap<String, (usize, bool)>,
    va_type: Type,
    variadic_params: Option<Vec<Type>>,
    tags: Vec<HashMap<String, Type>>,
    records: Definitions,
    tokens: &'a [&'a str],
    scopes: Vec<HashMap<String, Binding>>,
    signatures: HashMap<String, Signature>,
    defined: HashSet<String>,
    globals: BTreeMap<String, Object>,
    internal: HashSet<String>,
    frame_size: usize,
    function_name: String,
    result: Type,
}

pub fn parse(tokens: &[&str], dialect: Dialect) -> Result<Unit, String> {
    let permissive = dialect.permissive;
    let mut packing = BTreeMap::new();
    let words: Vec<_> = tokens
        .iter()
        .copied()
        .filter(|word| !word.starts_with("\n#pragma pack("))
        .collect();
    let mut index = 0;
    for word in tokens {
        if let Some(n) = word
            .strip_prefix("\n#pragma pack(")
            .and_then(|s| s.strip_suffix(")\n"))
        {
            packing.insert(index, n.parse().map_err(|_| "invalid packing directive")?);
        } else {
            index += 1;
        }
    }
    let tokens = words.as_slice();
    let mut records = Definitions::new();
    let va_tag = Record::new(false, &mut records);
    let uint = Type::Integer(Integer::new(integer::Rank::Int, true));
    let ptr = Type::Pointer(Box::new(Type::Void));
    va_tag.define(
        vec![
            ("gp_offset".into(), uint.clone(), None, 0, 0),
            ("fp_offset".into(), uint, None, 0, 0),
            ("overflow_arg_area".into(), ptr.clone(), None, 0, 0),
            ("reg_save_area".into(), ptr, None, 0, 0),
        ],
        0,
    )?;
    let va_type = if crate::target::Target::current() == crate::target::Target::Wasm {
        Type::Pointer(Box::new(Type::Void))
    } else {
        Type::Array(Box::new(Type::Record(va_tag)), Some(1))
    };
    let builtins = HashMap::from([("__builtin_va_list".into(), Binding::Alias(va_type.clone()))]);
    let mut p = Parser {
        attrs: Attrs::default(),
        complex: Vec::new(),
        vectors: Vec::new(),
        label_values: false,
        vla_bound: None,
        vla_saves: Vec::new(),
        vla_sizes: HashMap::new(),
        weak: HashSet::new(),
        aliases: Vec::new(),
        saw_inline: false,
        gnu89_inline: dialect.gnu89_inline,
        inline_only: HashSet::new(),
        external_declared: HashSet::new(),
        permissive,
        token_count: tokens.len(),
        packing,
        next_label: 0,
        loops: Vec::new(),
        breaks: Vec::new(),
        switches: Vec::new(),
        labels: HashMap::new(),
        va_type,
        variadic_params: None,
        tokens,
        tags: vec![HashMap::new()],
        records,
        scopes: vec![builtins],
        signatures: HashMap::new(),
        defined: HashSet::new(),
        globals: BTreeMap::new(),
        internal: HashSet::new(),
        frame_size: 0,
        function_name: String::new(),
        result: Type::Integer(Integer::INT),
    };
    let mut functions = Vec::new();
    while !p.tokens.is_empty() {
        let declaration = p.external_declaration().map_err(|error| {
            let at = tokens.len() - p.tokens.len();
            format!(
                "{error} (after [{}], before [{}])",
                tokens[at.saturating_sub(10)..at].join(" "),
                p.tokens[..p.tokens.len().min(8)].join(" ")
            )
        })?;
        if let Some(function) = declaration {
            functions.push(function);
        }
        p.scopes.truncate(1);
        p.tags.truncate(1);
    }
    for (name, obj) in &mut p.globals {
        if obj.defined && !obj.ty.complete() {
            if let Type::Array(_, n) = &mut obj.ty
                && n.is_none()
            {
                *n = Some(1);
            }
            if !obj.ty.complete() {
                return Err(format!("incomplete definition of '{name}'"));
            }
        }
    }
    // A C99 inline definition with no external declaration in this unit only
    // provides a body for inlining. Emitting it with internal linkage keeps the
    // unit's calls on that body without defining the external symbol.
    for f in &mut functions {
        if p.inline_only.contains(&f.name) && !p.external_declared.contains(&f.name) {
            f.internal = true;
        }
    }
    Ok(Unit {
        weak: p.weak,
        aliases: p.aliases,
        signatures: p.signatures,
        globals: p.globals,
        _records: p.records,
        functions,
    })
}

impl<'a> Parser<'a> {
    fn pointer_conversion(&self, target: &Type, expr: Expr) -> Expr {
        if self.permissive
            && matches!(target.bare(), Type::Pointer(_))
            && matches!(expr.ty().decay(), Type::Pointer(_))
            && !target.accepts(&expr)
        {
            eprintln!("warning: implicit conversion between incompatible pointer types");
            return expr.cast(target.clone().unqualified());
        }
        expr
    }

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
        let valid = crate::macros::identifier(token);
        if !valid || KEYWORDS.split_whitespace().any(|k| k == token) {
            return Err(format!("expected an identifier, found '{token}'"));
        }
        self.take(token);
        Ok(token.into())
    }

    fn binding(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn attributes(&mut self) -> Result<(), String> {
        while matches!(self.peek(), "__attribute__" | "__attribute") {
            self.take(self.peek());
            self.expect("(")?;
            self.expect("(")?;
            loop {
                if self.take(")") {
                    break;
                }
                if self.take(",") {
                    continue;
                }
                let word = self.peek();
                let name = word.trim_matches('_');
                self.take(word);
                let mut args: Vec<&'a str> = Vec::new();
                if self.take("(") {
                    let mut depth = 1;
                    loop {
                        if self.tokens.is_empty() {
                            return Err("unterminated attribute".into());
                        }
                        let t = self.peek();
                        depth += (t == "(") as i32 - (t == ")") as i32;
                        self.take(t);
                        if depth == 0 {
                            break;
                        }
                        args.push(t);
                    }
                }
                match name {
                    "packed" => self.attrs.packed = true,
                    "aligned" => {
                        let n = if args.is_empty() {
                            16
                        } else {
                            let saved = self.tokens;
                            let mut owned = args.clone();
                            owned.push(")");
                            self.tokens = owned.leak();
                            let n = crate::constant::integer(&self.expression(1)?)?;
                            self.tokens = saved;
                            n as usize
                        };
                        if !n.is_power_of_two() {
                            return Err("requested alignment is not a power of two".into());
                        }
                        self.attrs.aligned = self.attrs.aligned.max(n);
                    }
                    "mode" => {
                        let width = match args.as_slice().first().map(|m| m.trim_matches('_')) {
                            Some("QI" | "byte") => 1,
                            Some("HI") => 2,
                            Some("SI") => 4,
                            Some("DI") => 8,
                            Some("word" | "pointer") => crate::target::Target::current().word(),
                            _ => return Err(format!("unsupported machine mode {args:?}")),
                        };
                        self.attrs.mode = Some(width);
                    }
                    "weak" => self.attrs.weak = true,
                    "vector_size" => {
                        let saved = self.tokens;
                        let mut owned = args.clone();
                        owned.push(")");
                        self.tokens = owned.leak();
                        let n = crate::constant::integer(&self.expression(1)?)?;
                        self.tokens = saved;
                        self.attrs.vector_size = Some(n as usize);
                    }
                    "alias" => {
                        let target = args
                            .first()
                            .filter(|a| crate::literal::is_string(a))
                            .ok_or("alias needs a string")?;
                        let (bytes, _) = crate::literal::string(&[target])?;
                        self.attrs.alias =
                            Some(String::from_utf8_lossy(&bytes[..bytes.len() - 1]).into_owned());
                    }
                    "gnu_inline" => self.attrs.gnu_inline = true,
                    // Aliasing, optimization and diagnostic hints do not change the
                    // meaning of a well-defined program for this compiler.
                    "unused" | "used" | "noinline" | "always_inline" | "noclone" | "noipa"
                    | "nothrow" | "pure" | "const" | "noreturn" | "format" | "format_arg"
                    | "malloc" | "alloc_size" | "nonnull" | "warn_unused_result" | "cold"
                    | "hot" | "leaf" | "deprecated" | "fallthrough" | "returns_nonnull"
                    | "stdcall" | "access" | "may_alias" | "optimize" | "unavailable"
                    | "artificial" | "externally_visible" | "no_icf" | "no_reorder"
                    | "returns_twice" | "warning" | "error" | "sentinel" | "flatten"
                    | "no_instrument_function" | "visibility" | "noplt" | "nonstring"
                    | "may_be_unused" => {}
                    _ => return Err(format!("unsupported declaration attribute '{word}'")),
                }
                if self.peek() != ")" {
                    self.expect(",")?;
                }
            }
            self.expect(")")?;
        }
        Ok(())
    }
    fn starts_type(&self) -> bool {
        self.is_type_word(self.peek())
    }
    fn is_type_word(&self, word: &str) -> bool {
        if matches!(word, "__attribute__" | "__attribute") {
            return true;
        }
        matches!(
            word,
            "void" | "struct" | "union" | "enum" | "float" | "double" | "typeof" | "_Alignas" | "_Complex"
        ) || Qualifiers::default().add(word)
            || integer::specifier(word)
            || matches!(self.binding(word), Some(Binding::Alias(_)))
    }

    fn base_type(&mut self) -> Result<Type, String> {
        let mut complex = false;
        let mut q = Qualifiers::default();
        let mut words = Vec::new();
        let mut base = None;
        loop {
            self.attributes()?;
            let word = self.peek();
            if q.add(word) {
                self.take(word);
            } else if word == "_Alignas" {
                self.take(word);
                self.expect("(")?;
                let n = if self.starts_type() {
                    let base = self.base_type()?;
                    self.declarator(base, true)?.ty.align()
                } else {
                    crate::constant::integer(&self.expression(1)?)? as usize
                };
                self.expect(")")?;
                self.attrs.aligned = self.attrs.aligned.max(n);
            } else if word == "typeof" && words.is_empty() && base.is_none() {
                self.take(word);
                self.expect("(")?;
                let ty = if self.starts_type() {
                    let inner = self.base_type()?;
                    self.declarator(inner, true)?.ty
                } else {
                    self.expression(0)?.ty()
                };
                self.expect(")")?;
                base = Some(ty);
            } else if word == "_Complex" {
                self.take(word);
                complex = true;
            } else if matches!(word, "inline" | "_Noreturn") {
                self.saw_inline |= word == "inline";
                self.take(word);
            } else if (integer::specifier(word) || matches!(word, "float" | "double"))
                && base.is_none()
            {
                words.push(word);
                self.take(word);
            } else if words.is_empty() && base.is_none() {
                if self.take("void") {
                    base = Some(Type::Void);
                } else if self.take("enum") {
                    base = Some(self.enum_type()?);
                } else if matches!(word, "struct" | "union") {
                    base = Some(self.record_type()?);
                } else if let Some(Binding::Alias(ty)) = self.binding(word) {
                    base = Some(ty.clone());
                    self.take(word);
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if complex {
            let f = match words.as_slice() {
                [] | ["double"] => Float::Double,
                ["float"] => Float::Single,
                ["long", "double"] | ["double", "long"] => Float::Extended,
                _ => return Err("complex integer types unsupported".into()),
            };
            return Ok(self.complex_type(f)?.qualified(q));
        }
        let ty = if let Some(t) = base {
            t
        } else if words.is_empty() {
            return Err(format!("expected type, found '{}'", self.peek()));
        } else {
            match words.as_slice() {
                ["float"] => Type::Float(Float::Single),
                ["double"] => Type::Float(Float::Double),
                ["long", "double"] | ["double", "long"] => Type::Float(Float::Extended),
                _ if words.iter().any(|w| matches!(*w, "float" | "double")) => {
                    return Err("invalid floating type".into());
                }
                _ => Type::Integer(integer::declared(&words)?),
            }
        };
        Ok(ty.qualified(q))
    }

    fn enum_type(&mut self) -> Result<Type, String> {
        let tag = if self.peek() == "{" {
            None
        } else {
            Some(self.identifier()?)
        };
        let body = self.take("{");
        let prior = tag
            .as_ref()
            .and_then(|name| {
                if body || self.peek() == ";" {
                    self.tags.last().unwrap().get(name)
                } else {
                    self.tags.iter().rev().find_map(|s| s.get(name))
                }
            })
            .cloned();
        let ty = if let Some(existing) = prior {
            if !matches!(existing, Type::Enumeration(..)) {
                return Err("conflicting enum tag".into());
            }
            existing
        } else {
            let ty = Type::Enumeration(self.label(), std::rc::Rc::new(std::cell::OnceCell::new()));
            if let Some(name) = tag {
                self.tags.last_mut().unwrap().insert(name, ty.clone());
            }
            ty
        };
        if !body {
            return Ok(ty);
        }
        let mut next = Some(0i32);
        let mut negative = false;
        loop {
            let name = self.identifier()?;
            let value = if self.take("=") {
                let expr = self.expression(2)?;
                let n = crate::constant::integer(&expr)?;
                let Type::Integer(i) = expr.ty().decay() else {
                    return Err("integer enumerator required".into());
                };
                let fits = if i.unsigned {
                    n <= i32::MAX as u64
                } else {
                    i32::try_from(n as i64).is_ok()
                };
                if !fits {
                    return Err("enumerator exceeds int range".into());
                }
                n as i32
            } else {
                next.ok_or("enumerator exceeds int range")?
            };
            negative |= value < 0;
            if self.scopes.len() == 1
                && (self.globals.contains_key(&name) || self.signatures.contains_key(&name))
            {
                return Err(format!("conflicting enumerator '{name}'"));
            }
            if self
                .scopes
                .last_mut()
                .unwrap()
                .insert(name.clone(), Binding::Enumerator(value))
                .is_some()
            {
                return Err(format!("duplicate enumerator '{name}'"));
            }
            next = value.checked_add(1);
            if !self.take(",") || self.peek() == "}" {
                break;
            }
        }
        self.expect("}")?;
        let Type::Enumeration(_, base) = &ty else {
            unreachable!()
        };
        base.set(Type::Integer(Integer::new(integer::Rank::Int, !negative)))
            .map_err(|_| "duplicate enum definition")?;
        Ok(ty)
    }

    fn record_type(&mut self) -> Result<Type, String> {
        let union = self.peek() == "union";
        self.take(self.peek());
        let outer = std::mem::take(&mut self.attrs);
        self.attributes()?;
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
                let Type::Record(prev) = prev else {
                    return Err(format!("conflicting tag '{name}'"));
                };
                if prev.union != union {
                    return Err(format!("conflicting tag '{name}'"));
                }
                prev.clone()
            } else {
                let new = Record::new(union, &mut self.records);
                self.tags
                    .last_mut()
                    .unwrap()
                    .insert(name, Type::Record(new.clone()));
                new
            }
        } else {
            Record::new(union, &mut self.records)
        };
        let lead = std::mem::replace(&mut self.attrs, outer);
        if body {
            let mut fields = Vec::new();
            while !self.take("}") {
                if self.take("_Static_assert") {
                    self.static_assert()?;
                    continue;
                }
                let pack = self
                    .packing
                    .range(..=self.token_count - self.tokens.len())
                    .next_back()
                    .map_or(0, |(_, n)| *n);
                let anonymous =
                    matches!(self.peek(), "struct" | "union") && self.tokens.get(1) == Some(&"{");
                let saved = std::mem::take(&mut self.attrs);
                let base = self.base_type()?;
                if anonymous && self.take(";") {
                    fields.push((String::new(), base, None, pack, 0));
                    self.attrs = saved;
                    continue;
                }
                let shared = self.attrs.clone();
                loop {
                    let (name, ty) = if self.peek() == ":" {
                        (String::new(), base.clone())
                    } else {
                        let d = self.declarator(base.clone(), false)?;
                        (d.name.unwrap(), d.ty)
                    };
                    let width = if self.take(":") {
                        Some(crate::constant::integer(&self.expression(2)?)? as usize)
                    } else {
                        None
                    };
                    self.attributes()?;
                    if self.vla_bound.take().is_some() {
                        return Err("variably modified member".into());
                    }
                    let ty = self.apply_mode(ty)?;
                    let pack = if self.attrs.packed { 1 } else { pack };
                    fields.push((name, ty, width, pack, self.attrs.aligned));
                    self.attrs = shared.clone();
                    if !self.take(",") {
                        break;
                    }
                }
                self.attrs = saved;
                self.expect(";")?;
            }
            let outer = std::mem::take(&mut self.attrs);
            self.attributes()?;
            let tail = std::mem::replace(&mut self.attrs, outer);
            if lead.packed || tail.packed {
                for f in &mut fields {
                    f.3 = 1;
                }
            }
            record.define(fields, lead.aligned.max(tail.aligned))?;
        }
        Ok(Type::Record(record))
    }

    fn symbol_attributes(&mut self, name: &str) {
        if self.attrs.weak {
            self.weak.insert(name.to_owned());
        }
        if let Some(target) = self.attrs.alias.take() {
            self.aliases.push((name.to_owned(), target));
        }
    }

    // A machine mode attribute replaces an integer type by one of the given width.
    fn apply_mode(&mut self, ty: Type) -> Result<Type, String> {
        let ty = self.apply_width(ty)?;
        match self.attrs.vector_size.take() {
            Some(bytes) => self.vector_type(ty, bytes),
            None => Ok(ty),
        }
    }
    fn apply_width(&mut self, ty: Type) -> Result<Type, String> {
        let Some(width) = self.attrs.mode.take() else {
            return Ok(ty);
        };
        let Type::Integer(i) = ty.clone().decay() else {
            return Err("mode attribute on a non-integer type".into());
        };
        let rank = match width {
            1 => integer::Rank::Char,
            2 => integer::Rank::Short,
            4 => integer::Rank::Int,
            _ => integer::Rank::LongLong,
        };
        Ok(Type::Integer(Integer::new(rank, i.unsigned)).qualified(ty.qualifiers()))
    }

    fn declare(&mut self, name: String, ty: Type) -> Result<Local, String> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(&name) {
            return Err(format!("duplicate local '{name}'"));
        }
        let local = self.aligned_temporary(ty, self.attrs.aligned)?;
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name, Binding::Local(local.clone()));
        Ok(local)
    }
    fn temporary(&mut self, ty: Type) -> Result<Local, String> {
        self.aligned_temporary(ty, 0)
    }
    // Objects sit at frame pointer minus offset, and the frame pointer is
    // 16-byte aligned, so an offset that is a multiple of the alignment works.
    fn aligned_temporary(&mut self, ty: Type, aligned: usize) -> Result<Local, String> {
        let align = ty.align().max(aligned).max(1);
        if align > 16 {
            return Err("automatic object alignment above 16 unsupported".into());
        }
        self.frame_size = self
            .frame_size
            .checked_add(ty.size())
            .map(|end| end.next_multiple_of(align))
            .filter(|size| *size < i32::MAX as usize - 16)
            .ok_or("stack frame too large")?;
        let local = Local {
            offset: self.frame_size,
            ty,
        };
        Ok(local)
    }

    fn typedef(&mut self) -> Result<(), String> {
        self.attrs = Attrs::default();
        let base = self.base_type()?;
        let shared = self.attrs.clone();
        loop {
            let d = self.declarator(base.clone(), false)?;
            let name = d.name.unwrap();
            let ty = self.apply_mode(d.ty)?;
            if self.vla_bound.take().is_some() {
                return Err("variably modified typedef unsupported".into());
            }
            if self.attrs.aligned != 0 {
                return Err("aligned attribute on a typedef unsupported".into());
            }
            self.attrs = shared.clone();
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

    fn static_assert(&mut self) -> Result<(), String> {
        self.expect("(")?;
        let n = crate::constant::integer(&self.expression(1)?)?;
        let msg = if self.take(",") {
            if !crate::literal::is_string(self.peek()) {
                return Err("expected static assertion message".into());
            }
            let Expr::StringLiteral(bytes, _) = self.primary()? else {
                unreachable!()
            };
            String::from_utf8_lossy(&bytes[..bytes.len() - 1]).into_owned()
        } else {
            String::new()
        };
        self.expect(")")?;
        self.expect(";")?;
        if n == 0 {
            Err(format!("static assertion failed: {msg}"))
        } else {
            Ok(())
        }
    }

    fn external_declaration(&mut self) -> Result<Option<Function>, String> {
        if self.take("_Static_assert") {
            self.static_assert()?;
            return Ok(None);
        }
        self.attrs = Attrs::default();
        self.attributes()?;
        if self.take(";") {
            return Ok(None);
        }
        if self.peek() == "asm" {
            let Stmt::Block(items) = self.asm_statement()? else {
                unreachable!()
            };
            if !items.is_empty() {
                return Err("file-scope asm operands".into());
            }
            return Ok(None);
        }
        if self.take("typedef") {
            self.typedef()?;
            return Ok(None);
        }
        let (mut inline, mut external, mut internal) = (false, false, false);
        loop {
            if self.take("inline") {
                inline = true;
            } else if self.take("extern") {
                external = true;
            } else if self.take("static") {
                internal = true;
            } else if crate::target::Target::current() == crate::target::Target::Wasm
                && self.take("_Thread_local")
            {
            } else if matches!(self.peek(), "__attribute__" | "__attribute") {
                self.attributes()?;
            } else {
                break;
            }
        }
        if external && internal {
            return Err("conflicting storage classes".into());
        }
        self.saw_inline = false;
        let base = if !self.starts_type()
            && crate::macros::identifier(self.peek())
            && self.tokens.get(1) == Some(&"(")
        {
            Type::Integer(Integer::INT)
        } else {
            self.base_type()?
        };
        let inline = inline || self.saw_inline;
        if matches!(base, Type::Record(_) | Type::Enumeration(..)) && self.take(";") {
            return Ok(None);
        }
        let shared = self.attrs.clone();
        loop {
            let mut d = self.declarator(base.clone(), false)?;
            if !matches!(d.ty, Type::Function(_)) {
                d.ty = self.apply_mode(d.ty)?;
            }
            let name = d.name.unwrap();
            if let Type::Function(mut sig) = d.ty {
                let old_style = !sig.prototype && !d.params.is_empty();
                if old_style {
                    let mut declared = HashSet::new();
                    while self.starts_type() || self.peek() == "register" {
                        self.take("register");
                        let base = self.base_type()?;
                        loop {
                            let param = self.declarator(base.clone(), false)?;
                            let n = param.name.unwrap();
                            let target = d
                                .params
                                .iter_mut()
                                .find(|p| p.name.as_ref() == Some(&n))
                                .ok_or_else(|| format!("unknown old-style parameter '{n}'"))?;
                            if !declared.insert(n.clone()) {
                                return Err(format!("duplicate parameter declaration '{n}'"));
                            }
                            target.ty = param.ty.decay();
                            if !self.take(",") {
                                break;
                            }
                        }
                        self.expect(";")?;
                    }
                    if self.peek() != "{" {
                        return Err("identifier list requires a definition".into());
                    }
                    sig.params = d.params.iter().map(|p| p.ty.default_argument()).collect();
                }
                if self.scopes[0].contains_key(&name) || self.globals.contains_key(&name) {
                    return Err(format!("conflicting declaration of '{name}'"));
                }
                if let Some(old) = self.signatures.get(&name)
                    && (!old.compatible(&sig) || (internal && !self.internal.contains(&name)))
                {
                    return Err(format!("conflicting declarations of '{name}'"));
                }
                if internal {
                    self.internal.insert(name.clone());
                }
                if sig.prototype
                    || !self.signatures.contains_key(&name)
                    || old_style && !self.signatures[&name].prototype
                {
                    self.signatures.insert(name.clone(), sig.clone());
                }
                self.symbol_attributes(&name);
                let gnu_inline = self.gnu89_inline || self.attrs.gnu_inline;
                if !internal && (!inline || external) {
                    self.external_declared.insert(name.clone());
                }
                let discarded = inline && external && gnu_inline && self.peek() == "{";
                if self.take("{") {
                    if !discarded && !self.defined.insert(name.clone()) {
                        return Err(format!("duplicate function '{name}'"));
                    }
                    if inline && !internal && !external && !gnu_inline {
                        self.inline_only.insert(name.clone());
                    }
                    if !sig.result.passable() && *sig.result != Type::Void
                        || sig.params.iter().any(|t| !t.passable())
                    {
                        return Err("record parameter or result by value unsupported".into());
                    }
                    if self.signatures[&name].params.len() != d.params.len() {
                        return Err("definition disagrees with prototype".into());
                    }
                    self.scopes.push(HashMap::new());
                    self.tags.push(HashMap::new());
                    self.variadic_params = sig.variadic.then(|| sig.params.clone());
                    self.frame_size = if sig.variadic { 176 } else { 0 };
                    self.result = (*sig.result).clone();
                    let mut params = Vec::new();
                    let mut prologue = Vec::new();
                    self.attrs = Attrs::default();
                    for (index, p) in d.params.into_iter().enumerate() {
                        let n = p.name.ok_or("missing parameter name")?;
                        let formal = &sig.params[index];
                        if old_style && p.ty != *formal {
                            let incoming = self.temporary(formal.clone())?;
                            let local = self.declare(n, p.ty.clone())?;
                            prologue.push(Stmt::Initialize(
                                local,
                                vec![InitialValue {
                                    bits: None,
                                    offset: 0,
                                    ty: p.ty.clone(),
                                    expr: Expr::Local(incoming.clone()).cast(p.ty),
                                }],
                            ));
                            params.push(incoming);
                        } else {
                            params.push(self.declare(n, p.ty)?);
                        }
                    }
                    self.labels.clear();
                    self.function_name = name.clone();
                    let mut body = self.block()?;
                    self.finish_vla_saves(&mut body)?;
                    if !prologue.is_empty() {
                        prologue.push(body);
                        body = Stmt::Block(prologue);
                    }
                    if let Some((name, _)) = self.labels.iter().find(|(_, (_, defined))| !*defined)
                    {
                        return Err(format!("undefined label '{name}'"));
                    }
                    if discarded {
                        // A GNU extern inline body is only an inlining candidate.
                        return Ok(None);
                    }
                    return Ok(Some(Function {
                        label_values: std::mem::take(&mut self.label_values),
                        variadic: sig.variadic,
                        internal: self.internal.contains(&name),
                        name,
                        params,
                        result: *sig.result,
                        frame_size: self.frame_size,
                        body,
                    }));
                }
            } else {
                let mut object_type = d.ty;
                if self.scopes[0].contains_key(&name) {
                    return Err(format!("'{name}' already declared as typedef"));
                }
                if self.signatures.contains_key(&name) {
                    return Err(format!("'{name}' already declared as function"));
                }
                self.global_object(name, &mut object_type, internal, external)?;
            }
            self.attrs = shared.clone();
            if !self.take(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(None)
    }

    fn global_object(
        &mut self,
        name: String,
        ty: &mut Type,
        internal: bool,
        external: bool,
    ) -> Result<(), String> {
        if matches!(ty.bare(), Type::Void) {
            return Err("object has void type".into());
        }
        let attrs = self.attrs.clone();
        let obj = self.globals.entry(name.clone()).or_insert_with(|| Object {
            align: 0,
            extent: 0,
            ty: ty.clone(),
            internal,
            defined: false,
            value: None,
        });
        if (internal && !obj.internal) || (!external && !internal && obj.internal) {
            return Err(format!("conflicting linkage of '{name}'"));
        }
        if let (Type::Array(a, n), Type::Array(b, m)) = (&obj.ty, &mut *ty)
            && a == b
            && m.is_none()
        {
            *m = *n;
        }
        let completing = matches!((&obj.ty,&*ty),(Type::Array(a,None),Type::Array(b,_)) if a==b);
        if obj.ty != *ty && !completing {
            return Err(format!("conflicting type of '{name}'"));
        }
        obj.ty = ty.clone();
        obj.defined |= !external;
        obj.align = obj.align.max(attrs.aligned);
        self.symbol_attributes(&name);
        if self.take("=") {
            let entries = self.initializer(ty)?;
            let data = self.static_data(&name, entries)?;
            let obj = self.globals.get_mut(&name).unwrap();
            if obj.value.is_some() {
                return Err(format!("duplicate definition of '{name}'"));
            }
            let end = data.iter().map(|d| d.offset + d.width).max().unwrap_or(0);
            if end > ty.size() {
                obj.extent = end;
            }
            obj.ty = ty.clone();
            obj.value = Some(data);
            obj.defined = true;
        }
        Ok(())
    }

    fn static_data(&self, name: &str, entries: Vec<InitialValue>) -> Result<Vec<Data>, String> {
        let mut data = Vec::new();
        let mut bytes = BTreeMap::new();
        for entry in entries {
            if let Expr::StaticLiteral(symbol, _) = &entry.expr
                && entry.bits.is_none()
                && !matches!(entry.ty.bare(), Type::Pointer(_))
            {
                for mut piece in self.globals[symbol].value.iter().flatten().cloned() {
                    piece.offset += entry.offset;
                    data.push(piece);
                }
                continue;
            }
            let value = crate::constant::initializer(&entry.expr)
                .map_err(|e| format!("{name} initializer at byte {}: {e}", entry.offset))?;
            if let Some(b) = entry.bits {
                for part in b.fragments() {
                    *bytes.entry(entry.offset + part.byte).or_insert(0u64) |=
                        ((value.bits >> part.source) & part.mask) << part.low;
                }
            } else {
                data.push(Data {
                    offset: entry.offset,
                    width: entry.ty.size(),
                    value,
                });
            }
        }
        data.extend(bytes.into_iter().map(|(offset, bits)| Data {
            offset,
            width: 1,
            value: crate::constant::StaticValue {
                high: 0,
                bits,
                symbol: None,
            },
        }));
        data.sort_by_key(|d| d.offset);
        Ok(data)
    }

    fn compound_literal(&mut self, mut ty: Type) -> Result<Expr, String> {
        let entries = self.initializer(&mut ty)?;
        if self.scopes.len() == 1 {
            let name = format!(".Lliteral{}", self.label());
            let data = self.static_data(&name, entries)?;
            self.globals.insert(
                name.clone(),
                Object {
                    align: 0,
                    extent: 0,
                    ty: ty.clone(),
                    internal: true,
                    defined: true,
                    value: Some(data),
                },
            );
            Ok(Expr::StaticLiteral(name, ty))
        } else {
            Ok(Expr::Compound(self.temporary(ty)?, entries))
        }
    }

    fn block(&mut self) -> Result<Stmt, String> {
        let mut items = Vec::new();
        // GNU local labels shadow function-scope labels of the same name.
        let mut shadowed = Vec::new();
        while self.take("__label__") {
            loop {
                let name = self.identifier()?;
                let fresh = (self.label(), false);
                shadowed.push((name.clone(), self.labels.insert(name, fresh)));
                if !self.take(",") {
                    break;
                }
            }
            self.expect(";")?;
        }
        while !self.take("}") {
            if self.take("_Static_assert") {
                self.static_assert()?;
            } else if self.take("typedef") {
                self.typedef()?;
            } else if self.starts_type()
                || matches!(self.peek(), "static" | "extern" | "register" | "auto")
            {
                items.push(self.local_declaration()?);
            } else {
                items.push(self.statement()?);
            }
        }
        for (name, previous) in shadowed.into_iter().rev() {
            if self.labels.get(&name).is_some_and(|(_, defined)| !defined) {
                return Err(format!("undefined local label '{name}'"));
            }
            match previous {
                Some(p) => self.labels.insert(name, p),
                None => self.labels.remove(&name),
            };
        }
        Ok(Stmt::Block(items))
    }

    fn local_declaration(&mut self) -> Result<Stmt, String> {
        let mut items = Vec::new();
        self.attrs = Attrs::default();
        self.attributes()?;
        self.take("__extension__");
        let internal = self.take("static");
        let external = self.take("extern");
        self.take("register");
        self.take("auto");
        let base = self.base_type()?;
        if matches!(base, Type::Record(_) | Type::Enumeration(..)) && self.take(";") {
            return Ok(Stmt::Block(items));
        }
        let shared = self.attrs.clone();
        loop {
            let d = self.declarator(base.clone(), false)?;
            let name = d.name.unwrap();
            let mut ty = if matches!(d.ty, Type::Function(_)) {
                d.ty
            } else {
                self.apply_mode(d.ty)?
            };
            if let Type::Function(sig) = ty {
                if internal
                    || self.globals.contains_key(&name)
                    || self
                        .signatures
                        .get(&name)
                        .is_some_and(|old| !old.compatible(&sig))
                {
                    return Err(format!("conflicting block declaration of '{name}'"));
                }
                let scope = self.scopes.last_mut().unwrap();
                if scope
                    .get(&name)
                    .is_some_and(|old| !matches!(old,Binding::Function(f) if f.compatible(&sig)))
                {
                    return Err(format!("conflicting local '{name}'"));
                }
                scope.insert(name, Binding::Function(sig));
            } else if internal || external {
                if self.vla_bound.take().is_some() {
                    return Err("variable length array with static storage".into());
                }
                if self.scopes.last().unwrap().contains_key(&name) {
                    return Err(format!("duplicate local '{name}'"));
                }
                let symbol = if internal {
                    format!(".Lstatic{}", self.label())
                } else {
                    name.clone()
                };
                self.scopes
                    .last_mut()
                    .unwrap()
                    .insert(name.clone(), Binding::Object(symbol.clone(), ty.clone()));
                self.global_object(symbol.clone(), &mut ty, internal, external)?;
                self.scopes
                    .last_mut()
                    .unwrap()
                    .insert(name, Binding::Object(symbol, ty));
            } else if let Some(count) = self.vla_bound.take() {
                let Type::Array(elem, None) = ty else {
                    return Err("unsupported variable length array".into());
                };
                let size_t = Type::Integer(Integer::SIZE);
                let size = self.temporary(size_t.clone())?;
                let ptr = self.temporary(Type::Pointer(elem.clone()))?;
                let bytes = count
                    .cast(size_t)
                    .binary("*", Expr::Int(elem.size() as u64, Integer::SIZE))?;
                items.push(Stmt::Eval(Expr::Local(size.clone()).assign(bytes)?));
                let storage = Expr::Alloca(Box::new(Expr::Local(size.clone())));
                items.push(Stmt::Eval(Expr::Local(ptr.clone()).assign(storage)?));
                self.vla_sizes.insert(ptr.offset, size);
                // A marker that finish_vla_saves replaces once all saves are known.
                let index = self.vla_saves.len() as u64;
                let save = self.temporary(Type::Pointer(Box::new(Type::Void)))?;
                self.vla_saves.push(save);
                items.insert(
                    items.len() - 2,
                    Stmt::Eval(Expr::StackRestore(Box::new(Expr::Int(index, Integer::SIZE)))),
                );
                let scope = self.scopes.last_mut().unwrap();
                if scope.contains_key(&name) {
                    return Err(format!("duplicate local '{name}'"));
                }
                scope.insert(name, Binding::Vla(ptr, *elem));
            } else {
                if !ty.complete() && !matches!(ty, Type::Array(..)) {
                    return Err("incomplete local object".into());
                }
                if matches!(ty, Type::Array(_, None)) {
                    self.expect("=")?;
                    let entries = self.initializer(&mut ty)?;
                    let var = self.declare(name, ty)?;
                    items.push(Stmt::Initialize(var, entries));
                } else {
                    let var = self.declare(name, ty.clone())?;
                    if self.take("=") {
                        let entries = self.initializer(&mut ty)?;
                        if entries.iter().any(|e| {
                            e.offset >= ty.size() || e.bits.is_none() && e.offset + e.ty.size() > ty.size()
                        }) {
                            return Err("non-static initialization of a flexible array member".into());
                        }
                        items.push(Stmt::Initialize(var, entries));
                    }
                }
            }
            self.attrs = shared.clone();
            if !self.take(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(Stmt::Block(items))
    }

    // GNU asm with an empty template only constrains operands. The outputs keep
    // their values except where an input is tied to them with a matching digit.
    fn asm_statement(&mut self) -> Result<Stmt, String> {
        self.expect("asm")?;
        while matches!(self.peek(), "volatile" | "__volatile__" | "__volatile" | "inline" | "goto") {
            self.take(self.peek());
        }
        self.expect("(")?;
        let mut template = Vec::new();
        while crate::literal::is_string(self.peek()) {
            template.push(self.peek());
            self.take(self.peek());
        }
        let (bytes, _) = crate::literal::string(&template)?;
        if bytes.iter().any(|b| !b.is_ascii_whitespace() && *b != 0) {
            return Err("inline assembly with instructions unsupported".into());
        }
        let mut groups: Vec<Vec<(String, String, Expr)>> = Vec::new();
        while groups.len() < 2 && self.take(":") {
            let mut operands = Vec::new();
            while self.peek() != ":" && self.peek() != ")" {
                let mut name = String::new();
                if self.take("[") {
                    name = self.identifier()?;
                    self.expect("]")?;
                }
                let (constraint, _) = crate::literal::string(&[self.peek()])?;
                self.take(self.peek());
                let constraint = String::from_utf8_lossy(&constraint[..constraint.len() - 1]).into_owned();
                self.expect("(")?;
                let e = self.expression(0)?;
                self.expect(")")?;
                operands.push((name, constraint, e));
                if !self.take(",") {
                    break;
                }
            }
            groups.push(operands);
        }
        while self.take(":") {
            while self.peek() != ":" && self.peek() != ")" {
                self.take(self.peek());
            }
        }
        self.expect(")")?;
        self.expect(";")?;
        let mut groups = groups.into_iter();
        let outputs = groups.next().unwrap_or_default();
        let mut inputs: Vec<_> = groups.next().unwrap_or_default().into_iter().map(Some).collect();
        let mut items = Vec::new();
        for (index, (name, constraint, out)) in outputs.into_iter().enumerate() {
            if !out.is_lvalue() {
                return Err("asm output is not an lvalue".into());
            }
            let tied = inputs.iter().position(|i| {
                i.as_ref().is_some_and(|(_, c, _)| {
                    c == &index.to_string() || !name.is_empty() && c == &format!("[{name}]")
                })
            });
            if let Some(i) = tied {
                let (_, _, value) = inputs[i].take().unwrap();
                items.push(Stmt::Eval(out.assign(value)?));
            } else if constraint.starts_with('+') || out.bits().is_some() {
                items.push(Stmt::Eval(out.cast(Type::Void)));
            } else {
                items.push(Stmt::Eval(Expr::Address(Box::new(out)).cast(Type::Void)));
            }
        }
        for (_, _, e) in inputs.into_iter().flatten() {
            items.push(Stmt::Eval(e.cast(Type::Void)));
        }
        Ok(Stmt::Block(items))
    }

    // Executing a variable length array declaration again, after a loop or a
    // backward goto, first returns the stack to where its previous allocation
    // began. Arrays declared later are out of scope at that point, so their
    // saved positions are forgotten.
    fn finish_vla_saves(&mut self, body: &mut Stmt) -> Result<(), String> {
        let saves = std::mem::take(&mut self.vla_saves);
        if saves.is_empty() {
            return Ok(());
        }
        fn walk(s: &mut Stmt, saves: &[Local]) -> Result<(), String> {
            match s {
                Stmt::Eval(Expr::StackRestore(inner)) if matches!(**inner, Expr::Int(..)) => {
                    let Expr::Int(k, _) = **inner else { unreachable!() };
                    let k = k as usize;
                    let mut yes = Expr::StackRestore(Box::new(Expr::Local(saves[k].clone())));
                    for later in &saves[k + 1..] {
                        let reset = Expr::Local(later.clone()).assign(Expr::Int(0, Integer::INT))?;
                        yes = Expr::Comma(Box::new(reset), Box::new(yes));
                    }
                    let no = Expr::Local(saves[k].clone()).assign(Expr::StackSave)?.cast(Type::Void);
                    let test = Expr::Local(saves[k].clone()).binary("!=", Expr::Int(0, Integer::INT))?;
                    *s = Stmt::Eval(test.conditional(yes, no)?);
                }
                Stmt::Block(items) => {
                    for i in items {
                        walk(i, saves)?;
                    }
                }
                Stmt::If(_, a, b) => {
                    walk(a, saves)?;
                    if let Some(b) = b {
                        walk(b, saves)?;
                    }
                }
                Stmt::Loop { init, body, .. } => {
                    if let Some(i) = init {
                        walk(i, saves)?;
                    }
                    walk(body, saves)?;
                }
                Stmt::Switch { body, .. } | Stmt::Label(_, body) => walk(body, saves)?,
                _ => {}
            }
            Ok(())
        }
        walk(body, &saves)?;
        let mut items = saves
            .iter()
            .map(|s| Ok(Stmt::Eval(Expr::Local(s.clone()).assign(Expr::Int(0, Integer::INT))?)))
            .collect::<Result<Vec<_>, String>>()?;
        items.push(std::mem::replace(body, Stmt::Block(vec![])));
        *body = Stmt::Block(items);
        Ok(())
    }

    // An lvalue that compound assignment reads and then writes: a named object
    // twice, or any other lvalue through a pointer computed once.
    fn twice(&mut self, lhs: Expr) -> Result<(Expr, Expr, Expr), String> {
        let nothing = || Expr::Cast(Box::new(Expr::Int(0, Integer::INT)), Type::Void);
        match &lhs {
            Expr::Local(l) => {
                let again = Expr::Local(l.clone());
                return Ok((nothing(), lhs, again));
            }
            Expr::Global(n, t) => {
                let again = Expr::Global(n.clone(), t.clone());
                return Ok((nothing(), lhs, again));
            }
            _ => {}
        }
        if !lhs.is_lvalue() || lhs.bits().is_some() {
            return Err("compound assignment requires an lvalue".into());
        }
        let address = Expr::Address(Box::new(lhs));
        let t = self.temporary(address.ty())?;
        let setup = Expr::Local(t.clone()).assign(address)?;
        Ok((setup, Expr::Local(t.clone()).dereference()?, Expr::Local(t).dereference()?))
    }

    fn optional_expr(&mut self, end: &str) -> Result<Option<Expr>, String> {
        if self.take(end) {
            return Ok(None);
        }
        let expr = self.expression(0)?;
        self.expect(end)?;
        Ok(Some(expr))
    }

    fn condition(&mut self) -> Result<Expr, String> {
        self.expect("(")?;
        let mut cond = self.expression(0)?;
        self.expect(")")?;
        if self.complex_of(&cond.ty()).is_some() {
            cond = self.complex_truth(cond)?;
        }
        if !cond.ty().decay().scalar() {
            return Err("condition has void type".into());
        }
        Ok(cond)
    }

    fn label(&mut self) -> usize {
        self.next_label += 1;
        self.next_label
    }
    fn named_label(&mut self, name: String, definition: bool) -> Result<usize, String> {
        if let Some((id, defined)) = self.labels.get_mut(&name) {
            if *defined && definition {
                return Err(format!("duplicate label '{name}'"));
            }
            *defined |= definition;
            return Ok(*id);
        }
        let id = self.label();
        self.labels.insert(name, (id, definition));
        Ok(id)
    }
    fn loop_body(&mut self, end: usize, next: usize) -> Result<Box<Stmt>, String> {
        self.breaks.push(end);
        self.loops.push(next);
        let body = self.statement()?;
        self.breaks.pop();
        self.loops.pop();
        Ok(Box::new(body))
    }

    fn statement(&mut self) -> Result<Stmt, String> {
        if matches!(self.peek(), "break" | "continue") {
            let word = self.peek();
            self.take(word);
            self.expect(";")?;
            let id = if word == "break" {
                self.breaks.last()
            } else {
                self.loops.last()
            };
            return Ok(Stmt::Jump(*id.ok_or_else(|| format!("misplaced {word}"))?));
        }
        if self.take("switch") {
            let value = self.condition()?.promote();
            let Type::Integer(ty) = value.ty().decay() else {
                return Err("switch requires an integer".into());
            };
            let end = self.label();
            self.breaks.push(end);
            self.switches.push(SwitchLabels {
                ty,
                cases: Vec::new(),
                default: None,
            });
            let body = Box::new(self.statement()?);
            self.breaks.pop();
            let labels = self.switches.pop().unwrap();
            return Ok(Stmt::Switch {
                value,
                cases: labels.cases,
                default: labels.default,
                end,
                body,
            });
        }
        if matches!(self.peek(), "case" | "default") {
            let id = self.label();
            let n = if self.take("case") {
                Some(crate::constant::integer(&self.expression(2)?)?)
            } else {
                self.expect("default")?;
                None
            };
            let switch = self
                .switches
                .last_mut()
                .ok_or("case or default outside switch")?;
            if let Some(n) = n {
                let n = switch.ty.convert(n);
                if switch.cases.iter().any(|(k, _)| *k == n) {
                    return Err("duplicate case value".into());
                }
                switch.cases.push((n, id));
            } else if switch.default.replace(id).is_some() {
                return Err("duplicate default label".into());
            }
            self.expect(":")?;
            return Ok(Stmt::Label(id, Box::new(self.statement()?)));
        }
        if self.peek() == "asm" {
            return self.asm_statement();
        }
        if self.take("goto") {
            if self.take("*") {
                let target = self.expression(0)?;
                self.expect(";")?;
                if !matches!(target.ty().decay(), Type::Pointer(_)) {
                    return Err("computed goto needs a pointer".into());
                }
                return Ok(Stmt::IndirectJump(target));
            }
            let name = self.identifier()?;
            self.expect(";")?;
            return Ok(Stmt::Jump(self.named_label(name, false)?));
        }
        if self.tokens.get(1) == Some(&":") {
            let name = self.identifier()?;
            self.expect(":")?;
            let id = self.named_label(name, true)?;
            return Ok(Stmt::Label(id, Box::new(self.statement()?)));
        }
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
            let mut expr = self.expression(0)?;
            self.expect(";")?;
            if self.complex_of(&self.result).is_some() || self.complex_of(&expr.ty()).is_some() {
                expr = self.complex_convert(expr, &self.result.clone())?;
            }
            let expr = self.pointer_conversion(&self.result, expr);
            if !self.result.accepts(&expr) {
                return Err("incompatible return type".into());
            }
            return Ok(Stmt::Return(Some(
                expr.cast(self.result.clone().unqualified()),
            )));
        }
        if self.take("if") {
            let cond = self.condition()?;
            let yes = Box::new(self.statement()?);
            let no = if self.take("else") {
                Some(Box::new(self.statement()?))
            } else {
                None
            };
            // Like GCC at every level, drop a branch that a constant condition
            // never takes, unless a label makes it reachable.
            if let Ok(n) = crate::constant::integer(&cond)
                && matches!(cond.ty().decay(), Type::Integer(_))
            {
                let dead = if n != 0 { no.as_deref() } else { Some(&*yes) };
                if dead.is_none_or(|s| !s.has_label()) {
                    return Ok(if n != 0 {
                        *yes
                    } else {
                        no.map_or(Stmt::Block(vec![]), |s| *s)
                    });
                }
            }
            return Ok(Stmt::If(cond, yes, no));
        }
        if self.take("while") {
            let end = self.label();
            let next = self.label();
            let cond = Some(self.condition()?);
            return Ok(Stmt::Loop {
                end,
                next,
                init: None,
                cond,
                step: None,
                body: self.loop_body(end, next)?,
                post: false,
            });
        }
        if self.take("do") {
            let end = self.label();
            let next = self.label();
            let body = self.loop_body(end, next)?;
            self.expect("while")?;
            let cond = Some(self.condition()?);
            self.expect(";")?;
            return Ok(Stmt::Loop {
                end,
                next,
                init: None,
                cond,
                step: None,
                body,
                post: true,
            });
        }
        if self.take("for") {
            self.expect("(")?;
            self.scopes.push(HashMap::new());
            self.tags.push(HashMap::new());
            let end = self.label();
            let next = self.label();
            let init = if self.starts_type() {
                Some(Box::new(self.local_declaration()?))
            } else {
                self.optional_expr(";")?.map(|e| Box::new(Stmt::Eval(e)))
            };
            let cond = self.optional_expr(";")?;
            if cond.as_ref().is_some_and(|e| !e.ty().decay().scalar()) {
                return Err("condition has void type".into());
            }
            let step = self.optional_expr(")")?;
            let body = self.loop_body(end, next)?;
            self.scopes.pop();
            self.tags.pop();
            return Ok(Stmt::Loop {
                end,
                next,
                init,
                cond,
                step,
                body,
                post: false,
            });
        }
        if self.take(";") {
            return Ok(Stmt::Block(Vec::new()));
        }
        let value = self.expression(0)?;
        self.expect(";")?;
        Ok(Stmt::Eval(value))
    }

    fn expression(&mut self, min: u8) -> Result<Expr, String> {
        let mut lhs = self.prefix()?;
        loop {
            let op = self.peek();
            let prec = match op {
                "," => 0,
                "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "^=" | "|=" | "<<=" | ">>=" => 1,
                "?" => 2,
                _ => {
                    if let Some(p) = binary_precedence(op) {
                        p + 1
                    } else {
                        break;
                    }
                }
            };
            if prec < min {
                break;
            }
            self.take(op);
            if op == "?" {
                let yes = self.expression(0)?;
                self.expect(":")?;
                lhs = lhs.conditional(yes, self.expression(prec)?)?;
                continue;
            }
            let mut rhs = self.expression(if prec == 1 { prec } else { prec + 1 })?;
            let vector = self.vector_of(&lhs.ty()).is_some() || self.vector_of(&rhs.ty()).is_some();
            if vector && prec == 1 && op != "=" {
                let (setup, target, again) = self.twice(lhs)?;
                let value = self.vector_binary(op.trim_end_matches('='), again, rhs)?;
                lhs = Expr::Comma(Box::new(setup), Box::new(target.assign(value)?));
                continue;
            } else if vector && op != "," && op != "=" {
                lhs = self.vector_binary(op, lhs, rhs)?;
                continue;
            }
            let complex = self.complex_of(&lhs.ty()).is_some() || self.complex_of(&rhs.ty()).is_some();
            if complex && op == "=" {
                rhs = self.complex_convert(rhs, &lhs.ty().unqualified())?;
            } else if complex && prec == 1 {
                let ty = lhs.ty().unqualified();
                let (setup, target, again) = self.twice(lhs)?;
                let value = self.complex_binary(op.trim_end_matches('='), again, rhs)?;
                let value = self.complex_convert(value, &ty)?;
                lhs = Expr::Comma(Box::new(setup), Box::new(target.assign(value)?));
                continue;
            } else if complex && op != "," {
                lhs = self.complex_binary(op, lhs, rhs)?;
                continue;
            }
            lhs = if op == "," {
                Expr::Comma(Box::new(lhs), Box::new(rhs))
            } else if op == "=" {
                let rhs = self.pointer_conversion(&lhs.ty(), rhs);
                lhs.assign(rhs)?
            } else if prec == 1 {
                if !lhs.is_lvalue() {
                    return Err("compound assignment requires an lvalue".into());
                }
                if let Expr::Local(var) = &lhs {
                    let operand = self.temporary(rhs.ty().decay())?;
                    let save_rhs = Expr::Local(operand.clone()).assign(rhs)?;
                    let value = Expr::Local(var.clone())
                        .binary(op.trim_end_matches('='), Expr::Local(operand))?;
                    lhs = Expr::Comma(Box::new(save_rhs), Box::new(lhs.assign(value)?));
                    continue;
                }
                let bits = lhs.bits();
                let address = Expr::Address(Box::new(lhs));
                let temp = self.temporary(address.ty())?;
                let save = Expr::Local(temp.clone()).assign(address)?;
                let field = |e| {
                    if let Some(b) = bits {
                        Expr::BitField(Box::new(e), b)
                    } else {
                        e
                    }
                };
                let operand = self.temporary(rhs.ty().decay())?;
                let save_rhs = Expr::Local(operand.clone()).assign(rhs)?;
                let rhs = Expr::Local(operand);
                let read = field(Expr::Local(temp.clone()).dereference()?);
                let value = read.binary(op.strip_suffix('=').unwrap(), rhs)?;
                let write = field(Expr::Local(temp).dereference()?).assign(value)?;
                Expr::Comma(
                    Box::new(save),
                    Box::new(Expr::Comma(Box::new(save_rhs), Box::new(write))),
                )
            } else {
                lhs.binary(op, rhs)?
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr, String> {
        let token = self.peek();
        if self.take("_Alignof") || self.take("__alignof__") {
            self.expect("(")?;
            let ty = if self.starts_type() {
                let base = self.base_type()?;
                self.declarator(base, true)?.ty
            } else {
                self.expression(0)?.ty()
            };
            self.expect(")")?;
            if ty.align() == 0 {
                return Err("alignment of incomplete type".into());
            }
            return Ok(Expr::Int(ty.align() as u64, Integer::SIZE));
        }
        let sizeof = self.take("sizeof");
        let saved = self.tokens;
        if self.take("(") && self.starts_type() {
            let base = self.base_type()?;
            let d = self.declarator(base, true)?;
            if d.name.is_some() {
                return Err("unexpected name in type name".into());
            }
            let ty = d.ty;
            self.expect(")")?;
            if self.peek() == "{" {
                let literal = self.compound_literal(ty)?;
                let value = self.postfix(literal)?;
                return if sizeof {
                    Self::size_of(value.ty())
                } else {
                    Ok(value)
                };
            }
            if sizeof {
                return Self::size_of(ty);
            }
            if matches!(ty, Type::Array(..) | Type::Function(_)) {
                return Err("cast to array type".into());
            }
            let arg = self.prefix()?;
            if self.complex_of(&ty).is_some() || self.complex_of(&arg.ty()).is_some() {
                return self.complex_convert(arg, &ty);
            }
            if self.vector_of(&ty).is_some() || self.vector_of(&arg.ty()).is_some() {
                return self.vector_cast(arg, &ty);
            }
            if matches!(ty.bare(), Type::Record(_)) && ty.bare() == arg.ty().bare() {
                // GNU C: a cast to the operand's own record type yields its value.
                let nothing = Expr::Cast(Box::new(Expr::Int(0, Integer::INT)), Type::Void);
                return Ok(Expr::Comma(Box::new(nothing), Box::new(arg)));
            }
            if ty != Type::Void && !(ty.scalar() && arg.ty().decay().scalar()) {
                return Err("cast from void".into());
            }
            if (matches!(ty.bare(), Type::Float(_)) && !arg.ty().arithmetic())
                || (matches!(arg.ty().bare(), Type::Float(_))
                    && !ty.arithmetic()
                    && ty != Type::Void)
            {
                return Err("invalid floating conversion".into());
            }
            return Ok(Expr::Cast(Box::new(arg), ty));
        }
        self.tokens = saved;
        if sizeof {
            let arg = self.prefix()?;
            if arg.bits().is_some() {
                return Err("sizeof bit-field".into());
            }
            if let Expr::Deref(inner, Type::Array(_, None)) = &arg
                && let Expr::Local(p) = &**inner
                && let Some(size) = self.vla_sizes.get(&p.offset)
            {
                return Ok(Expr::Local(size.clone()));
            }
            return Self::size_of(arg.ty());
        }
        if token == "&&" && self.scopes.len() > 1 {
            self.take(token);
            let name = self.identifier()?;
            self.label_values = true;
            return Ok(Expr::LabelAddress(self.named_label(name, false)?));
        }
        if matches!(token, "__real__" | "__imag__") {
            self.take(token);
            let arg = self.prefix()?;
            return self.complex_part(token == "__imag__", arg);
        }
        if matches!(token, "+" | "-" | "!" | "~" | "&" | "*" | "++" | "--") {
            self.take(token);
            let arg = self.prefix()?;
            if matches!(token, "+" | "-" | "!" | "~") && self.complex_of(&arg.ty()).is_some() {
                return self.complex_unary(token, arg);
            }
            if matches!(token, "+" | "-" | "~") && self.vector_of(&arg.ty()).is_some() {
                return self.vector_unary(token, arg);
            }
            return match token {
                "*" => arg.dereference(),
                "&" if (arg.is_lvalue() && arg.bits().is_none())
                    || matches!(arg.ty(), Type::Function(_)) =>
                {
                    Ok(Expr::Address(Box::new(arg)))
                }
                "&" => Err("address-of needs an lvalue".into()),
                "++" | "--" => arg.update(token, false),
                "!" if arg.ty().decay().scalar() => Ok(Expr::Unary(token.into(), Box::new(arg))),
                "+" | "-" if arg.ty().arithmetic() => {
                    Ok(Expr::Unary(token.into(), Box::new(arg.promote())))
                }
                _ if matches!(arg.ty().decay(), Type::Integer(_)) => {
                    Ok(Expr::Unary(token.into(), Box::new(arg.promote())))
                }
                _ => Err(format!("invalid operand for '{token}'")),
            };
        }
        let value = self.primary()?;
        self.postfix(value)
    }

    fn postfix(&mut self, mut value: Expr) -> Result<Expr, String> {
        loop {
            if self.take("(") {
                let Type::Pointer(ty) = value.ty().decay() else {
                    return Err("called object is not a function".into());
                };
                let Type::Function(sig) = *ty else {
                    return Err("called pointer is not a function pointer".into());
                };
                if !sig.result.passable() && *sig.result != Type::Void {
                    return Err("record return ABI unsupported".into());
                }
                let mut args = Vec::new();
                if self.peek() != ")" {
                    loop {
                        let mut arg = self.expression(1)?;
                        let ty = if let Some(t) = sig.params.get(args.len()) {
                            if self.complex_of(t).is_some() || self.complex_of(&arg.ty()).is_some() {
                                arg = self.complex_convert(arg, t)?;
                            }
                            arg = self.pointer_conversion(t, arg);
                            if !t.accepts(&arg) {
                                return Err("incompatible function argument".into());
                            }
                            t.clone()
                        } else if sig.variadic || !sig.prototype {
                            arg.ty().default_argument()
                        } else {
                            return Err("too many function arguments".into());
                        };
                        if !ty.passable() {
                            return Err("argument ABI unsupported".into());
                        }
                        args.push((arg.cast(ty.clone()), ty));
                        if !self.take(",") {
                            break;
                        }
                    }
                }
                self.expect(")")?;
                if args.len() < sig.params.len() {
                    return Err("too few function arguments".into());
                }
                let dest = if matches!(sig.result.bare(), Type::Record(_))
                    || crate::target::Target::current() == crate::target::Target::Wasm
                        && matches!(sig.result.bare(), Type::Float(Float::Extended))
                {
                    Some(self.temporary((*sig.result).clone())?)
                } else {
                    None
                };
                value = Expr::Call(Box::new(value), args, *sig.result, dest);
            } else if self.take("[") {
                let index = self.expression(0)?;
                self.expect("]")?;
                if self.vector_of(&value.ty()).is_some() {
                    value = self.vector_lanes(value);
                }
                value = value.binary("+", index)?.dereference()?;
            } else if matches!(self.peek(), "." | "->") {
                if self.take("->") {
                    value = value.dereference()?;
                } else {
                    self.take(".");
                }
                let name = self.identifier()?;
                let base = value.ty();
                let Type::Record(record) = base.bare() else {
                    return Err("member access requires a record".into());
                };
                let mut field = record
                    .field(&name)
                    .ok_or_else(|| format!("unknown member '{name}'"))?;
                field.ty = field.ty.qualified(base.qualifiers());
                let bits = field.bits;
                value = Expr::Member(Box::new(value), field);
                if let Some(b) = bits {
                    value = Expr::BitField(Box::new(value), b);
                }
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
        if !ty.complete() {
            return Err("sizeof needs a complete object type".into());
        }
        Ok(Expr::Int(ty.size() as u64, Integer::SIZE))
    }

    fn primary(&mut self) -> Result<Expr, String> {
        if self.take("_Generic") {
            self.expect("(")?;
            let ty = self.expression(1)?.ty().decay();
            let mut types = Vec::new();
            let mut selected = None;
            let mut default = None;
            loop {
                self.expect(",")?;
                if self.take("default") {
                    self.expect(":")?;
                    if default.replace(self.expression(1)?).is_some() {
                        return Err("duplicate generic default".into());
                    }
                } else {
                    let base = self.base_type()?;
                    let d = self.declarator(base, true)?;
                    if d.name.is_some() || d.ty.size() == 0 || types.contains(&d.ty) {
                        return Err("invalid generic association type".into());
                    }
                    self.expect(":")?;
                    let expr = self.expression(1)?;
                    if ty == d.ty {
                        selected = Some(expr);
                    }
                    types.push(d.ty);
                }
                if self.take(")") {
                    break;
                }
            }
            return selected
                .or(default)
                .ok_or_else(|| "no matching generic association".into());
        }
        if self.take("__func__") {
            if self.scopes.len() < 2 {
                return Err("__func__ outside function".into());
            }
            let symbol = format!(".Lfunc.{}", self.function_name);
            let ty = Type::Array(
                Box::new(Type::Integer(Integer::CHAR).qualified(Qualifiers {
                    constant: true,
                    ..Qualifiers::default()
                })),
                Some(self.function_name.len() + 1),
            );
            self.globals
                .entry(symbol.clone())
                .or_insert_with(|| Object {
                    align: 0,
                    extent: 0,
                    ty: ty.clone(),
                    internal: true,
                    defined: true,
                    value: Some(
                        self.function_name
                            .bytes()
                            .enumerate()
                            .map(|(offset, b)| Data {
                                offset,
                                width: 1,
                                value: crate::constant::StaticValue {
                                    high: 0,
                                    bits: b as u64,
                                    symbol: None,
                                },
                            })
                            .collect(),
                    ),
                });
            return Ok(Expr::Global(symbol, ty));
        }
        let token = self.peek();
        if self.take("(") {
            if self.peek() == "{" {
                if self.scopes.len() <= 1 {
                    return Err("statement expression outside function".into());
                }
                let Stmt::Block(mut body) = self.statement()? else {
                    unreachable!()
                };
                self.expect(")")?;
                let result = if matches!(body.last(), Some(Stmt::Eval(_))) {
                    let Some(Stmt::Eval(value)) = body.pop() else {
                        unreachable!()
                    };
                    Some(Box::new(value))
                } else {
                    None
                };
                return Ok(Expr::Statements(body, result));
            }
            let expr = self.expression(0)?;
            self.expect(")")?;
            return Ok(expr);
        }
        if crate::literal::is_string(token) {
            let mut parts = Vec::new();
            while crate::literal::is_string(self.peek()) {
                let part = self.peek();
                parts.push(part);
                self.take(part);
            }
            let (bytes, element) = crate::literal::string(&parts)?;
            return Ok(Expr::StringLiteral(bytes, element));
        }
        if crate::literal::quote_offset(token).is_some() {
            self.take(token);
            let (bits, ty) = crate::literal::character(token)?;
            return Ok(Expr::Int(bits, ty));
        }
        if token.as_bytes()[0].is_ascii_digit() || token.starts_with('.') {
            let hex = token.starts_with("0x") || token.starts_with("0X");
            // GNU imaginary constants: an i or j among the suffix letters.
            let suffix_start = token.rfind(|c: char| c.is_ascii_digit() || c == '.').map_or(0, |i| i + 1);
            let (digits, suffix) = token.split_at(suffix_start);
            if !hex && suffix.contains(['i', 'j', 'I', 'J']) {
                self.take(token);
                let rest: String = suffix.chars().filter(|c| !matches!(c, 'i' | 'j' | 'I' | 'J')).collect();
                let real = if digits.contains(['.', 'e', 'E']) || rest.contains(['f', 'F', 'l', 'L']) {
                    crate::float::literal(&format!("{digits}{rest}"))?
                } else {
                    integer::constant(&format!("{digits}{rest}")).map(|(n, i)| Expr::Int(n, i))?
                };
                let f = match real.ty() {
                    Type::Float(f) => f,
                    _ => Float::Double,
                };
                let zero = match f {
                    Float::Extended if crate::target::Target::current() == crate::target::Target::Wasm => Expr::Quad(0, 0),
                    Float::Extended => Expr::Extended(0, 0),
                    f => Expr::Float(0, f),
                };
                return self.make_complex(f, zero, real);
            }
            if token.contains('.')
                || (!hex && token.contains(['e', 'E']))
                || (hex && token.contains(['p', 'P']))
            {
                self.take(token);
                return crate::float::literal(token);
            }
            self.take(token);
            return integer::constant(token).map(|(n, i)| Expr::Int(n, i));
        }
        let name = self.identifier()?;
        let implicit_alloca = name == "alloca"
            && self.permissive
            && self.binding(&name).is_none()
            && !self.signatures.contains_key(&name);
        if name == "__builtin_alloca" || implicit_alloca {
            self.expect("(")?;
            let size = self.expression(1)?;
            self.expect(")")?;
            if !matches!(size.ty().decay(), Type::Integer(_)) {
                return Err("alloca requires integer size".into());
            }
            return Ok(Expr::Alloca(Box::new(
                size.cast(Type::Integer(Integer::SIZE)),
            )));
        }
        if name == "__builtin_expect" {
            self.expect("(")?;
            let tested = self.expression(1)?;
            self.expect(",")?;
            crate::constant::integer(&self.expression(1)?)?;
            self.expect(")")?;
            if !tested.ty().arithmetic() {
                return Err("expected integer expression".into());
            }
            return Ok(tested.cast(Type::Integer(Integer::new(integer::Rank::Long, false))));
        }
        if let Some(e) = self.builtin(&name)? {
            return Ok(e);
        }
        if let Some(base) = name.strip_prefix("__builtin_") {
            // A visible declaration of the library name decides the prototype.
            let declared = match self.binding(base) {
                Some(Binding::Function(sig)) => Some(sig.clone()),
                _ => self.signatures.get(base).cloned(),
            };
            if let Some(sig) = declared {
                return Ok(Expr::Function(base.into(), sig));
            }
        }
        if let Some(function) = builtin_function(&name) {
            return Ok(function);
        }
        if name == "__builtin_offsetof" {
            self.expect("(")?;
            let base = self.base_type()?;
            let mut ty = self.declarator(base, true)?.ty;
            self.expect(",")?;
            let mut offset = 0usize;
            loop {
                let field = self.identifier()?;
                let Type::Record(record) = ty.bare() else {
                    return Err("offsetof requires a record".into());
                };
                let member = record
                    .field(&field)
                    .ok_or_else(|| format!("unknown member '{field}'"))?;
                if member.bits.is_some() {
                    return Err("offsetof bit-field".into());
                }
                offset = offset
                    .checked_add(member.offset)
                    .ok_or("offset too large")?;
                ty = member.ty;
                while self.take("[") {
                    let Type::Array(elem, _) = ty else {
                        return Err("offsetof index requires an array".into());
                    };
                    let index = crate::constant::integer(&self.expression(1)?)?;
                    self.expect("]")?;
                    offset = offset
                        .checked_add(
                            elem.size()
                                .checked_mul(index as usize)
                                .ok_or("offset too large")?,
                        )
                        .ok_or("offset too large")?;
                    ty = *elem;
                }
                if !self.take(".") {
                    break;
                }
            }
            self.expect(")")?;
            return Ok(Expr::Int(offset as u64, Integer::SIZE));
        }
        if matches!(
            name.as_str(),
            "__builtin_va_start" | "__builtin_va_copy" | "__builtin_va_arg" | "__builtin_va_end"
        ) {
            self.expect("(")?;
            let ap = Box::new(self.expression(1)?);
            if ap.ty().decay() != self.va_type.clone().decay() {
                return Err("expected va_list operand".into());
            }
            let expr = match name.as_str() {
                "__builtin_va_end" => Expr::VaEnd(ap),
                "__builtin_va_start" => {
                    self.expect(",")?;
                    self.expression(1)?;
                    Expr::VaStart(
                        ap,
                        self.variadic_params
                            .clone()
                            .ok_or("va_start outside variadic function")?,
                    )
                }
                "__builtin_va_copy" => {
                    self.expect(",")?;
                    let src = self.expression(1)?;
                    if src.ty().decay() != self.va_type.clone().decay() {
                        return Err("invalid source va_list".into());
                    }
                    Expr::VaCopy(ap, Box::new(src))
                }
                _ => {
                    self.expect(",")?;
                    let base = self.base_type()?;
                    let d = self.declarator(base, true)?;
                    if d.name.is_some()
                        || !d.ty.passable()
                        || matches!(d.ty.bare(), Type::Array(..))
                    {
                        return Err("va_arg requires a complete object type".into());
                    }
                    Expr::VaArg(ap, d.ty)
                }
            };
            self.expect(")")?;
            return Ok(expr);
        }
        let local = match self.binding(&name) {
            Some(Binding::Function(sig)) => return Ok(Expr::Function(name.clone(), sig.clone())),
            Some(Binding::Object(n, t)) => return Ok(Expr::Global(n.clone(), t.clone())),
            Some(Binding::Enumerator(n)) => return Ok(Expr::Int(*n as i64 as u64, Integer::INT)),
            Some(Binding::Local(var)) => Some(var.clone()),
            Some(Binding::Vla(ptr, elem)) => {
                return Ok(Expr::Deref(
                    Box::new(Expr::Local(ptr.clone())),
                    Type::Array(Box::new(elem.clone()), None),
                ));
            }
            Some(Binding::Alias(_)) => {
                return Err(format!("type name '{name}' used as an expression"));
            }
            None => None,
        };
        local
            .map(Expr::Local)
            .or_else(|| {
                self.globals
                    .get(&name)
                    .map(|obj| Expr::Global(name.clone(), obj.ty.clone()))
            })
            .or_else(|| {
                self.signatures
                    .get(&name)
                    .map(|s| Expr::Function(name.clone(), s.clone()))
            })
            .map_or_else(|| self.implicit_function(name), Ok)
    }

    // C89 calls to undeclared functions declare `int name()`; GCC still uses the
    // prototype of a library function it knows.
    fn implicit_function(&mut self, name: String) -> Result<Expr, String> {
        if !self.permissive || self.peek() != "(" {
            return Err(format!("undeclared object '{name}'"));
        }
        let function = builtin_function(&format!("__builtin_{name}")).unwrap_or_else(|| {
            Expr::Function(
                name.clone(),
                Signature {
                    result: Box::new(Type::Integer(Integer::INT)),
                    params: vec![],
                    prototype: false,
                    variadic: false,
                },
            )
        });
        if let Expr::Function(_, sig) = &function {
            self.signatures.entry(name).or_insert_with(|| sig.clone());
        }
        Ok(function)
    }
}

// Library functions that GCC also knows as builtins, with their C prototypes.
// The letters stand for: v void, i int, u unsigned, l long, w long long,
// z size_t, d double, f float, e long double, p void *, q const void *,
// c char *, s const char *, F a FILE * or other object pointer.
const LIBRARY: &str = "abort:v exit:vi _Exit:vi memcpy:ppqz memmove:ppqz memset:ppiz memcmp:iqqz     memchr:pqiz mempcpy:ppqz bcopy:vqpz bzero:vpz bcmp:iqqz strlen:zs strnlen:zsz strcmp:iss     strncmp:issz strcpy:ccs stpcpy:ccs strcat:ccs strncpy:ccsz stpncpy:ccsz strncat:ccsz     strchr:csi strrchr:csi index:csi rindex:csi strstr:css strspn:zss strcspn:zss strpbrk:css     strdup:cs strndup:csz malloc:pz calloc:pzz realloc:ppz free:vp puts:is putchar:ii     fputs:isF fputc:iiF putc:iiF fwrite:zqzzF printf:is. sprintf:ics. snprintf:iczs.     fprintf:iFs. vprintf:isF vfprintf:iFsF vsprintf:icsF vsnprintf:iczsF printf_unlocked:is.     fprintf_unlocked:iFs. fputs_unlocked:isF putchar_unlocked:ii abs:ii labs:ll llabs:ww     imaxabs:ww fabs:dd fabsf:ff fabsl:ee floor:dd floorf:ff floorl:ee ceil:dd ceilf:ff ceill:ee     sqrt:dd sqrtf:ff sqrtl:ee copysign:ddd copysignf:fff copysignl:eee fmod:ddd fmodf:fff     fmodl:eee trunc:dd truncf:ff truncl:ee round:dd roundf:ff roundl:ee lround:ld llround:wd     pow:ddd powf:fff powl:eee exp:dd log:dd sin:dd cos:dd fmin:ddd fmax:ddd ldexp:ddi     frexp:ddp modf:ddp nearbyint:dd rint:dd lrint:ld isdigit:ii isalpha:ii isspace:ii     toupper:ii tolower:ii atoi:is";

fn builtin_function(name: &str) -> Option<Expr> {
    let name = name.strip_prefix("__builtin_")?;
    let entry = LIBRARY.split_whitespace().find_map(|e| {
        let (n, code) = e.split_once(':')?;
        (n == name).then_some(code)
    })?;
    let ptr = |t| Type::Pointer(Box::new(t));
    let constant = Qualifiers {
        constant: true,
        ..Qualifiers::default()
    };
    let decode = |c: char| match c {
        'v' => Type::Void,
        'i' => Type::Integer(Integer::INT),
        'u' => Type::Integer(Integer::new(integer::Rank::Int, true)),
        'l' => Type::Integer(Integer::new(integer::Rank::Long, false)),
        'w' => Type::Integer(Integer::new(integer::Rank::LongLong, false)),
        'z' => Type::Integer(Integer::SIZE),
        'd' => Type::Float(Float::Double),
        'f' => Type::Float(Float::Single),
        'e' => Type::Float(Float::Extended),
        'p' | 'F' => ptr(Type::Void),
        'q' => ptr(Type::Void.qualified(constant)),
        'c' => ptr(Type::Integer(Integer::CHAR)),
        's' => ptr(Type::Integer(Integer::CHAR).qualified(constant)),
        _ => unreachable!("library signature code {c}"),
    };
    let variadic = entry.ends_with('.');
    let mut codes = entry.trim_end_matches('.').chars();
    let result = decode(codes.next()?);
    let mut params: Vec<Type> = codes.map(decode).collect();
    // va_list parameters: the trailing F of the v*printf family.
    if name.starts_with('v') && name.contains("printf") {
        params.pop();
        params.push(Type::Pointer(Box::new(Type::Void)));
    }
    Some(Expr::Function(
        name.to_owned(),
        Signature {
            result: Box::new(result),
            params,
            prototype: true,
            variadic,
        },
    ))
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
