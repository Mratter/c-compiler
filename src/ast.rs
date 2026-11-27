#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Void,
    Int,
    Char,
    Pointer(Box<Type>),
    Array(Box<Type>, usize),
}

impl Type {
    pub fn size(&self) -> usize {
        match self {
            Self::Void => 0,
            Self::Int => 4,
            Self::Char => 1,
            Self::Pointer(_) => 8,
            Self::Array(element, len) => element.size() * len,
        }
    }
    pub fn align(&self) -> usize {
        match self {
            Self::Array(element, _) => element.align(),
            _ => self.size(),
        }
    }
    pub fn decay(self) -> Self {
        match self {
            Self::Array(element, _) => Self::Pointer(element),
            scalar => scalar,
        }
    }
    pub fn accepts(&self, rhs: &Expr) -> bool {
        let source = rhs.ty().decay();
        match self {
            Self::Int | Self::Char => matches!(source, Self::Int | Self::Char),
            Self::Pointer(a) => {
                matches!(rhs, Expr::Int(0))
                    || matches!(source, Self::Pointer(ref b) if a == b || **a == Self::Void || **b == Self::Void)
            }
            Self::Void | Self::Array(..) => false,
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
    Int(i32),
    Local(Local),
    Global(String, Type),
    StringLiteral(Vec<u8>),
    Deref(Box<Expr>, Type),
    Address(Box<Expr>),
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
    Call(String, Vec<(Expr, Type)>, Type),
}

impl Expr {
    pub fn ty(&self) -> Type {
        match self {
            Self::Local(var) => var.ty.clone(),
            Self::StringLiteral(bytes) => Type::Array(Box::new(Type::Char), bytes.len()),
            Self::Global(_, ty) | Self::Deref(_, ty) | Self::Call(_, _, ty) => ty.clone(),
            Self::Address(expr) => Type::Pointer(Box::new(expr.ty())),
            Self::Assign(target, _) | Self::Update { target, .. } => target.ty(),
            Self::Offset { base, .. } => base.ty().decay(),
            _ => Type::Int,
        }
    }
    pub fn is_lvalue(&self) -> bool {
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
            || matches!(self.ty(), Type::Array(..))
            || matches!(self.ty(),Type::Pointer(elem) if *elem == Type::Void)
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
        if left == Type::Void || right == Type::Void {
            return Err("operator needs a value".into());
        }
        let lp = matches!(left, Type::Pointer(_));
        let rp = matches!(right, Type::Pointer(_));
        if op == "+" && rp && !lp {
            return rhs.binary("+", self);
        }
        if lp && !rp && matches!(op, "+" | "-") {
            if matches!(left,Type::Pointer(elem) if *elem == Type::Void) {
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
        Ok(Self::Binary(op.into(), Box::new(self), Box::new(rhs)))
    }
}
