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
    Function(Signature),
    Record(Record),
    Integer(Integer),
    Pointer(Box<Type>),
    Array(Box<Type>, usize),
}

impl Type {
    pub fn size(&self) -> usize {
        match self {
            Self::Void | Self::Function(_) => 0,
            Self::Record(r) => r.with_layout(|l| l.size).unwrap_or(0),
            Self::Integer(i) => i.size(),
            Self::Pointer(_) => 8,
            Self::Array(element, len) => element.size() * len,
        }
    }
    pub fn align(&self) -> usize {
        match self {
            Self::Array(element, _) => element.align(),
            Self::Record(r) => r.with_layout(|l| l.align).unwrap_or(1),
            _ => self.size(),
        }
    }
    pub fn decay(self) -> Self {
        match self {
            Self::Array(element, _) => Self::Pointer(element),
            ty @ Self::Function(_) => Self::Pointer(Box::new(ty)),
            scalar => scalar,
        }
    }
    pub fn scalar(&self) -> bool {
        matches!(self, Self::Integer(_) | Self::Pointer(_))
    }
    pub fn accepts(&self, rhs: &Expr) -> bool {
        let source = rhs.ty().decay();
        match self {
            Self::Record(_) => source == *self && self.size() != 0,
            Self::Integer(i) if i.rank == crate::integer::Rank::Bool => source.scalar(),
            Self::Integer(_) => matches!(source, Self::Integer(_)),
            Self::Pointer(a) => {
                matches!(rhs, Expr::Int(0, _))
                    || matches!(source, Self::Pointer(ref b) if a == b || **a == Self::Void || **b == Self::Void)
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
        if let Type::Integer(i) = self.ty() {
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
        if !self.is_lvalue() || !self.ty().accepts(&rhs) {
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
