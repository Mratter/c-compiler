use crate::float::Float;
use crate::integer::Integer;
use crate::record::{Bits, Field, Record};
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
            && proto.params.iter().all(|ty| *ty == ty.default_argument())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Void,
    Enumeration(usize, std::rc::Rc<std::cell::OnceCell<Type>>),
    Float(Float),
    Qualified(Box<Type>, Qualifiers),
    Function(Signature),
    Record(Record),
    Integer(Integer),
    Pointer(Box<Type>),
    Array(Box<Type>, Option<usize>),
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
            Self::Qualified(t, _) => t.bare(),
            Self::Enumeration(_, t) => t.get().unwrap_or(self),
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
            Self::Enumeration(_, t) => t.get().map_or(0, Type::size),
            Self::Void | Self::Function(_) => 0,
            Self::Record(r) => r.with_layout(|l| l.size).unwrap_or(0),
            Self::Integer(i) => i.size(),
            Self::Float(f) => f.size(),
            Self::Pointer(_) => crate::target::Target::current().word(),
            Self::Array(element, len) => element.size() * len.unwrap_or(0),
        }
    }
    // Complete object types, including GNU empty records of size zero.
    pub fn complete(&self) -> bool {
        match self {
            Self::Qualified(t, _) => t.complete(),
            Self::Enumeration(_, t) => t.get().is_some(),
            Self::Void | Self::Function(_) | Self::Array(_, None) => false,
            Self::Record(r) => r.with_layout(|_| ()).is_some(),
            Self::Array(e, Some(_)) => e.complete(),
            _ => true,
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
            Self::Enumeration(id, t) => {
                t.get().cloned().unwrap_or_else(|| Self::Enumeration(id, t))
            }
            ty @ Self::Function(_) => Self::Pointer(Box::new(ty)),
            scalar => scalar,
        }
    }
    pub fn arithmetic(&self) -> bool {
        matches!(self.bare(), Self::Integer(_) | Self::Float(_))
    }
    pub fn default_argument(&self) -> Self {
        match self.clone().decay() {
            Self::Integer(i) => Self::Integer(i.promoted()),
            Self::Float(Float::Single) => Self::Float(Float::Double),
            ty => ty,
        }
    }
    fn common_float(&self, other: &Self) -> Float {
        match (self.bare(), other.bare()) {
            (Self::Float(a), Self::Float(b)) => *a.max(b),
            (Self::Float(f), _) | (_, Self::Float(f)) => *f,
            _ => unreachable!(),
        }
    }
    pub fn passable(&self) -> bool {
        match self.bare() {
            Self::Record(r) => r
                .with_layout(|l| l.size != 0 && l.fields.iter().all(|f| f.ty.passable()))
                .unwrap_or(false),
            Self::Array(elem, _) => elem.passable(),
            t => t.scalar(),
        }
    }
    pub fn scalar(&self) -> bool {
        matches!(
            self.bare(),
            Self::Integer(_) | Self::Float(_) | Self::Pointer(_)
        )
    }
    pub fn accepts(&self, rhs: &Expr) -> bool {
        let source = rhs.ty().decay();
        match self {
            Self::Qualified(t, _) => t.accepts(rhs),
            Self::Enumeration(_, t) => t.get().is_some_and(|v| v.accepts(rhs)),
            Self::Record(_) => source == *self && self.complete(),
            Self::Integer(i) if i.rank == crate::integer::Rank::Bool => source.scalar(),
            Self::Integer(_) | Self::Float(_) => source.arithmetic(),

            Self::Pointer(a) => {
                if rhs.null_pointer_constant() {
                    return true;
                }
                let Self::Pointer(b) = source else {
                    return false;
                };
                let compatible = a.bare() == b.bare()
                    || match (a.bare(), b.bare()) {
                        (Self::Function(f), Self::Function(g)) => f.compatible(g),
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
    Float(u64, Float),
    Extended(u16, u64),
    Quad(u64, u64),
    Alloca(Box<Expr>),
    VaStart(Box<Expr>, Vec<Type>),
    VaEnd(Box<Expr>),
    VaCopy(Box<Expr>, Box<Expr>),
    VaArg(Box<Expr>, Type),
    Cast(Box<Expr>, Type),
    Local(Local),
    Compound(Local, Vec<crate::parser::InitialValue>),
    StaticLiteral(String, Type),
    Statements(Vec<crate::parser::Stmt>, Option<Box<Expr>>),
    Global(String, Type),
    StringLiteral(Vec<u8>, Integer),
    Deref(Box<Expr>, Type),
    Address(Box<Expr>),
    Member(Box<Expr>, Field),
    BitField(Box<Expr>, Bits),
    Assign(Box<Expr>, Box<Expr>),
    Comma(Box<Expr>, Box<Expr>),
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>, Type),
    Distance(Box<Expr>, Box<Expr>, usize),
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
    // GNU label value: the address of a label in the current function.
    LabelAddress(usize),
    // The stack allocation pointer, saved and restored around variable length arrays.
    StackSave,
    StackRestore(Box<Expr>),
    Call(Box<Expr>, Vec<(Expr, Type)>, Type, Option<Local>),
}

impl Expr {
    pub fn ty(&self) -> Type {
        match self {
            Self::Local(var) | Self::Compound(var, _) => var.ty.clone(),
            Self::Alloca(_) | Self::LabelAddress(_) | Self::StackSave => {
                Type::Pointer(Box::new(Type::Void))
            }
            Self::StackRestore(_) => Type::Void,
            Self::Statements(_, result) => result.as_ref().map_or(Type::Void, |r| r.ty().decay()),
            Self::VaStart(..) | Self::VaEnd(_) | Self::VaCopy(..) => Type::Void,
            Self::VaArg(_, ty) => ty.clone(),
            Self::StringLiteral(bytes, element) => Type::Array(
                Box::new(Type::Integer(*element)),
                Some(bytes.len() / element.size()),
            ),
            Self::Global(_, ty)
            | Self::StaticLiteral(_, ty)
            | Self::Deref(_, ty)
            | Self::Call(_, _, ty, _) => ty.clone(),
            Self::Function(_, sig) => Type::Function(sig.clone()),
            Self::BitField(inner, _) => inner.ty(),
            Self::Member(_, f) => f.ty.clone(),
            Self::Address(expr) => Type::Pointer(Box::new(expr.ty())),
            Self::Assign(target, _) | Self::Update { target, .. } => target.ty(),
            Self::Offset { base, .. } => base.ty().decay(),
            Self::Comma(_, rhs) => rhs.ty().decay(),
            Self::Conditional(_, _, _, ty) => ty.clone(),
            Self::Distance(..) => Type::Integer(Integer::new(crate::integer::Rank::Long, false)),
            Self::Int(_, i) => Type::Integer(*i),
            Self::Extended(..) | Self::Quad(..) => Type::Float(Float::Extended),
            Self::Float(_, f) => Type::Float(*f),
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
    fn null_pointer_constant(&self) -> bool {
        let value = match self {
            Self::Cast(arg, Type::Pointer(t)) if **t == Type::Void => arg,
            expr => expr,
        };
        crate::constant::integer(value) == Ok(0)
    }
    pub fn bits(&self) -> Option<Bits> {
        match self {
            Self::BitField(_, bits) => Some(*bits),
            Self::Assign(t, _) | Self::Update { target: t, .. } => t.bits(),
            // A comma takes the type of its right operand, bit-field width included,
            // so `(x, s.narrow)` still promotes to int.
            Self::Comma(_, r) => r.bits(),
            _ => None,
        }
    }
    fn integer_promotion(&self, i: Integer) -> Integer {
        if self
            .bits()
            .is_some_and(|b| b.width < 32 || b.width == 32 && !i.unsigned)
        {
            Integer::INT
        } else if self.bits().is_some_and(|b| b.width == 32) {
            Integer::new(crate::integer::Rank::Int, true)
        } else if let Some(b) = self.bits()
            && b.width < i.size() * 8
        {
            Integer {
                precision: Some(b.width as u8),
                ..i
            }
        } else {
            i.promoted()
        }
    }
    pub fn promote(self) -> Self {
        if let Type::Integer(i) = self.ty().decay() {
            let promoted = self.integer_promotion(i);
            self.cast(Type::Integer(promoted))
        } else {
            self
        }
    }
    pub fn is_lvalue(&self) -> bool {
        if let Self::Member(base, _) | Self::BitField(base, _) = self {
            return base.is_lvalue();
        }
        matches!(
            self,
            Self::Local(_)
                | Self::Compound(..)
                | Self::StaticLiteral(..)
                | Self::Global(..)
                | Self::StringLiteral(..)
                | Self::Deref(..)
        )
    }
    pub fn assign(self, rhs: Expr) -> Result<Expr, String> {
        if !self.is_lvalue() || self.ty().contains_const() || !self.ty().accepts(&rhs) {
            return Err("incompatible assignment or invalid lvalue".into());
        }
        let ty = self.ty().unqualified();
        Ok(Self::Assign(Box::new(self), Box::new(rhs.cast(ty))))
    }
    pub fn conditional(self, yes: Expr, no: Expr) -> Result<Self, String> {
        if !self.ty().decay().scalar() {
            return Err("conditional requires scalar test".into());
        }
        let a = yes.ty().decay();
        let b = no.ty().decay();
        let ty = match (&a, &b) {
            (Type::Integer(x), Type::Integer(y)) => {
                Type::Integer(yes.integer_promotion(*x).common(no.integer_promotion(*y)))
            }
            _ if a == b => a,
            (Type::Void, _) | (_, Type::Void) => Type::Void,
            _ if a.arithmetic() && b.arithmetic() => Type::Float(a.common_float(&b)),
            (Type::Pointer(_), _) if no.null_pointer_constant() => a,
            (_, Type::Pointer(_)) if yes.null_pointer_constant() => b,
            (Type::Pointer(x), Type::Pointer(y)) => {
                let base = if x.bare() == y.bare() {
                    x.bare().clone()
                } else if matches!((x.bare(), y.bare()), (Type::Void, _) | (_, Type::Void))
                    && !matches!(x.bare(), Type::Function(_))
                    && !matches!(y.bare(), Type::Function(_))
                {
                    Type::Void
                } else {
                    return Err("incompatible conditional pointer types".into());
                };
                Type::Pointer(Box::new(
                    base.qualified(x.qualifiers().union(y.qualifiers())),
                ))
            }
            (Type::Pointer(_), _) if a.accepts(&no) => a,
            (_, Type::Pointer(_)) if b.accepts(&yes) => b,
            _ => return Err("incompatible conditional alternatives".into()),
        };
        Ok(Self::Conditional(
            Box::new(self),
            Box::new(yes.cast(ty.clone())),
            Box::new(no.cast(ty.clone())),
            ty,
        ))
    }
    pub fn dereference(self) -> Result<Expr, String> {
        let Type::Pointer(element) = self.ty().decay() else {
            return Err("dereference needs a pointer".into());
        };
        if matches!(element.bare(), Type::Void) {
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
        if (matches!(left, Type::Float(_)) || matches!(right, Type::Float(_)))
            && !matches!(op, "&&" | "||")
        {
            if !left.arithmetic()
                || !right.arithmetic()
                || !matches!(
                    op,
                    "+" | "-" | "*" | "/" | "==" | "!=" | "<" | ">" | "<=" | ">="
                )
            {
                return Err("invalid floating operator".into());
            }
            let common = left.common_float(&right);
            return Ok(Self::Binary(
                op.into(),
                Box::new(self.cast(Type::Float(common))),
                Box::new(rhs.cast(Type::Float(common))),
            ));
        }
        if op == "+" && rp && !lp {
            return rhs.binary("+", self);
        }
        let bytes = || Type::Pointer(Box::new(Type::Integer(Integer::CHAR)));
        if lp && !rp && matches!(op, "+" | "-") {
            if matches!(&left, Type::Pointer(elem) if matches!(elem.bare(), Type::Void | Type::Function(_))) {
                // GNU C: arithmetic on void and function pointers counts bytes.
                return Ok(self.cast(bytes()).binary(op, rhs)?.cast(left));
            }
            if matches!(left,Type::Pointer(elem) if elem.size() == 0) {
                return Err("arithmetic on void pointer".into());
            }
            return Ok(Self::Offset {
                base: Box::new(self),
                index: Box::new(rhs),
                subtract: op == "-",
            });
        }
        if op == "-"
            && let (Type::Pointer(a), Type::Pointer(b)) = (&left, &right)
            && a.bare() == b.bare()
            && matches!(a.bare(), Type::Void)
        {
            return self.cast(bytes()).binary("-", rhs.cast(bytes()));
        }
        if op == "-"
            && let (Type::Pointer(a), Type::Pointer(b)) = (&left, &right)
            && a.bare() == b.bare()
            && a.size() != 0
        {
            return Ok(Self::Distance(Box::new(self), Box::new(rhs), a.size()));
        }
        if lp || rp {
            let valid = match op {
                "&&" | "||" => true,
                // Like the GNU dialect, compare distinct pointer types by address.
                "==" | "!=" => lp && rp || left.accepts(&rhs) || right.accepts(&self),
                "<" | ">" | "<=" | ">=" => {
                    matches!((&left,&right),(Type::Pointer(a),Type::Pointer(b)) if a.bare()==b.bare() && !matches!(a.bare(),Type::Function(_)))
                }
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
                let ty =
                    Type::Integer(self.integer_promotion(*a).common(rhs.integer_promotion(*b)));
                (self.cast(ty.clone()), rhs.cast(ty))
            }
            _ => (self, rhs),
        };
        Ok(Self::Binary(op.into(), Box::new(lhs), Box::new(rhs)))
    }
}
