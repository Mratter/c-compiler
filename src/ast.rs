use crate::integer::Integer;
use crate::record::{Field, Record};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub result: Box<Type>,
    pub params: Vec<Type>,
    pub prototype: bool,
    pub variadic: bool,
}
impl Signature {
    pub fn compatible(&self, other: &Self) -> bool {
        if self.prototype && other.prototype {
            return self == other;
        }
        let proto = if self.prototype { self } else { other };
        self.result == other.result
            && !proto.variadic
            && proto
                .params
                .iter()
                .all(|ty| !matches!(ty,Type::Integer(i) if i.promoted()!=*i))
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Void,
    Qualified(Box<Type>, Qualifiers),
    Function(Signature),
    Record(Record),
    Integer(Integer),
    Pointer(Box<Type>),
    Array(Box<Type>, usize),
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Qualifiers {
    pub constant: bool,
    pub volatile: bool,
    pub restrict: bool,
}
impl Qualifiers {
    pub fn add(&mut self, word: &str) -> bool {
        match word {
            "const" | "__const" | "__const__" => self.constant = true,
            "volatile" | "__volatile" | "__volatile__" => self.volatile = true,
            "restrict" | "__restrict" | "__restrict__" => self.restrict = true,
            _ => return false,
        }
        true
    }
    fn union(self, other: Self) -> Self {
        Self {
            constant: self.constant || other.constant,
            volatile: self.volatile || other.volatile,
            restrict: self.restrict || other.restrict,
        }
    }
}
impl Type {
    pub fn bare(&self) -> &Self {
        match self {
            Self::Qualified(t, _) => t,
            _ => self,
        }
    }
    pub fn unqualified(self) -> Self {
        match self {
            Self::Qualified(t, _) => *t,
            t => t,
        }
    }
    pub fn qualifiers(&self) -> Qualifiers {
        match self {
            Self::Qualified(_, q) => *q,
            _ => Qualifiers::default(),
        }
    }
    pub fn qualified(self, q: Qualifiers) -> Self {
        if q == Qualifiers::default() {
            return self;
        }
        match self {
            Self::Array(t, n) => Self::Array(Box::new(t.qualified(q)), n),
            Self::Qualified(t, other) => Self::Qualified(t, q.union(other)),
            t => Self::Qualified(Box::new(t), q),
        }
    }
    fn contains_const(&self) -> bool {
        if self.qualifiers().constant {
            return true;
        }
        match self.bare() {
            Self::Array(t, _) => t.contains_const(),
            Self::Record(r) => r
                .with_layout(|l| l.fields.iter().any(|f| f.ty.contains_const()))
                .unwrap_or(false),
            _ => false,
        }
    }

    pub fn size(&self) -> usize {
        match self {
            Self::Qualified(t, _) => t.size(),
            Self::Void | Self::Function(_) => 0,
            Self::Record(r) => r.with_layout(|l| l.size).unwrap_or(0),
            Self::Integer(i) => i.size(),
            Self::Pointer(_) => 8,
            Self::Array(element, len) => element.size() * len,
        }
    }
    pub fn align(&self) -> usize {
        match self {
            Self::Qualified(t, _) => t.align(),
            Self::Array(element, _) => element.align(),
            Self::Record(r) => r.with_layout(|l| l.align).unwrap_or(1),
            _ => self.size(),
        }
    }
    pub fn decay(self) -> Self {
        match self.unqualified() {
            Self::Array(element, _) => Self::Pointer(element),
            ty @ Self::Function(_) => Self::Pointer(Box::new(ty)),
            scalar => scalar,
        }
    }
    pub fn scalar(&self) -> bool {
        matches!(self.bare(), Self::Integer(_) | Self::Pointer(_))
    }
    pub fn accepts(&self, rhs: &Expr) -> bool {
        let source = rhs.ty().decay();
        match self {
            Self::Qualified(t, _) => t.accepts(rhs),
            Self::Record(_) => source == *self && self.size() != 0,
            Self::Integer(i) if i.rank == crate::integer::Rank::Bool => source.scalar(),
            Self::Integer(_) => matches!(source, Self::Integer(_)),
            Self::Pointer(a) => {
                if crate::constant::integer(rhs) == Ok(0) {
                    return true;
                }
                let Self::Pointer(b) = source else {
                    return false;
                };
                let compatible = a.bare() == b.bare()
                    || match (a.bare(), b.bare()) {
                        (Self::Function(f), Self::Function(g)) => f.compatible(g),
                        (Self::Function(_), _) | (_, Self::Function(_)) => false,
                        (Self::Void, _) | (_, Self::Void) => true,
                        _ => false,
                    };
                compatible && a.qualifiers().union(b.qualifiers()) == a.qualifiers()
            }
            Self::Function(_) | Self::Void | Self::Array(..) => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Local {
    pub offset: usize,
    pub ty: Type,
}

#[derive(Debug)]
pub enum Expr {
    Int(u64, Integer),
    VaStart(Box<Expr>, usize),
    VaEnd(Box<Expr>),
    VaCopy(Box<Expr>, Box<Expr>),
    VaArg(Box<Expr>, Type),
    Cast(Box<Expr>, Type),
    Local(Local),
    Global(String, Type),
    StringLiteral(Vec<u8>),
    Deref(Box<Expr>, Type),
    Address(Box<Expr>),
    Member(Box<Expr>, Field),
    Assign(Box<Expr>, Box<Expr>),
    Update {
        target: Box<Expr>,
        increment: bool,
        post: bool,
    },
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Offset {
        base: Box<Expr>,
        index: Box<Expr>,
        subtract: bool,
    },
    Function(String, Signature),
    Call(Box<Expr>, Vec<(Expr, Type)>, Type),
}

impl Expr {
    pub fn ty(&self) -> Type {
        match self {
            Self::Local(var) => var.ty.clone(),
            Self::VaStart(..) | Self::VaEnd(_) | Self::VaCopy(..) => Type::Void,
            Self::VaArg(_, ty) => ty.clone(),
            Self::StringLiteral(bytes) => {
                Type::Array(Box::new(Type::Integer(Integer::CHAR)), bytes.len())
            }
            Self::Global(_, ty) | Self::Deref(_, ty) | Self::Call(_, _, ty) => ty.clone(),
            Self::Function(_, sig) => Type::Function(sig.clone()),
            Self::Member(_, f) => f.ty.clone(),
            Self::Address(expr) => Type::Pointer(Box::new(expr.ty())),
            Self::Assign(target, _) | Self::Update { target, .. } => target.ty(),
            Self::Offset { base, .. } => base.ty().decay(),
            Self::Int(_, i) => Type::Integer(*i),
            Self::Cast(_, ty) => ty.clone(),
            Self::Unary(op, arg) if op != "!" => arg.ty(),
            Self::Binary(op, lhs, _)
                if !matches!(
                    op.as_str(),
                    "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||"
                ) =>
            {
                lhs.ty()
            }
            _ => Type::Integer(Integer::INT),
        }
    }
    pub fn cast(self, ty: Type) -> Self {
        if self.ty().decay() == ty {
            self
        } else {
            Self::Cast(Box::new(self), ty)
        }
    }
    pub fn promote(self) -> Self {
        if let Type::Integer(i) = self.ty().decay() {
            self.cast(Type::Integer(i.promoted()))
        } else {
            self
        }
    }
    pub fn is_lvalue(&self) -> bool {
        if let Self::Member(base, _) = self {
            return base.is_lvalue();
        }
        matches!(
            self,
            Self::Local(_) | Self::Global(..) | Self::StringLiteral(_) | Self::Deref(..)
        )
    }
    pub fn assign(self, rhs: Expr) -> Result<Expr, String> {
        if !self.is_lvalue() || self.ty().contains_const() || !self.ty().accepts(&rhs) {
            return Err("incompatible assignment or invalid lvalue".into());
        }
        Ok(Self::Assign(Box::new(self), Box::new(rhs)))
    }
    pub fn dereference(self) -> Result<Expr, String> {
        let Type::Pointer(element) = self.ty().decay() else {
            return Err("dereference needs a pointer".into());
        };
        if *element == Type::Void {
            return Err("dereference of void pointer".into());
        }
        Ok(Self::Deref(Box::new(self), *element))
    }
    pub fn update(self, op: &str, post: bool) -> Result<Expr, String> {
        if !self.is_lvalue()
            || self.ty().contains_const()
            || !self.ty().scalar()
            || matches!(self.ty(),Type::Pointer(elem) if elem.size() == 0)
        {
            return Err("increment needs a modifiable lvalue".into());
        }
        Ok(Self::Update {
            target: Box::new(self),
            increment: op == "++",
            post,
        })
    }
    pub fn binary(self, op: &str, rhs: Expr) -> Result<Expr, String> {
        let left = self.ty().decay();
        let right = rhs.ty().decay();
        if !left.scalar() || !right.scalar() {
            return Err("operator needs a value".into());
        }
        let lp = matches!(left, Type::Pointer(_));
        let rp = matches!(right, Type::Pointer(_));
        if op == "+" && rp && !lp {
            return rhs.binary("+", self);
        }
        if lp && !rp && matches!(op, "+" | "-") {
            if matches!(left,Type::Pointer(elem) if elem.size() == 0) {
                return Err("arithmetic on void pointer".into());
            }
            return Ok(Self::Offset {
                base: Box::new(self),
                index: Box::new(rhs),
                subtract: op == "-",
            });
        }
        if lp || rp {
            let valid = match op {
                "&&" | "||" => true,
                "==" | "!=" => left == right || left.accepts(&rhs) || right.accepts(&self),
                "<" | ">" | "<=" | ">=" => left == right,
                _ => false,
            };
            if !valid {
                return Err(format!(
                    "unsupported pointer operator '{op}' or incompatible types"
                ));
            }
        }
        let (lhs, rhs) = match (&left, &right, op) {
            (Type::Integer(_), Type::Integer(_), "<<" | ">>") => (self.promote(), rhs.promote()),
            (Type::Integer(a), Type::Integer(b), _) => {
                let ty = Type::Integer(a.common(*b));
                (self.cast(ty.clone()), rhs.cast(ty))
            }
            _ => (self, rhs),
        };
        Ok(Self::Binary(op.into(), Box::new(lhs), Box::new(rhs)))
    }
}
