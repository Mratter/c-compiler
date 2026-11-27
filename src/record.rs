use crate::ast::Type;
use std::{
    cell::OnceCell,
    rc::{Rc, Weak},
};

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub offset: usize,
    pub ty: Type,
}

#[derive(Debug)]
pub struct Layout {
    pub fields: Vec<Field>,
    pub size: usize,
    pub align: usize,
}

#[derive(Debug, Clone)]
pub struct Record {
    pub union: bool,
    layout: Weak<OnceCell<Layout>>,
}

impl PartialEq for Record {
    fn eq(&self, other: &Self) -> bool {
        self.layout.ptr_eq(&other.layout)
    }
}
impl Eq for Record {}

pub type Definitions = Vec<Rc<OnceCell<Layout>>>;

impl Record {
    pub fn new(union: bool, definitions: &mut Definitions) -> Self {
        let cell = Rc::new(OnceCell::new());
        let layout = Rc::downgrade(&cell);
        definitions.push(cell);
        Self { union, layout }
    }
    pub fn with_layout<T>(&self, read: impl FnOnce(&Layout) -> T) -> Option<T> {
        self.layout
            .upgrade()
            .expect("translation unit owns record")
            .get()
            .map(read)
    }
    pub fn define(&self, members: Vec<(String, Type)>) -> Result<(), String> {
        let mut fields = Vec::new();
        let mut size = 0usize;
        let mut align = 1;
        for (name, ty) in members {
            if ty.size() == 0 {
                return Err(format!("incomplete member '{name}'"));
            }
            if fields.iter().any(|f: &Field| f.name == name) {
                return Err(format!("duplicate member '{name}'"));
            }
            align = align.max(ty.align());
            let offset = if self.union {
                0
            } else {
                size.next_multiple_of(ty.align())
            };
            size = size.max(
                offset
                    .checked_add(ty.size())
                    .filter(|n| *n < i32::MAX as usize)
                    .ok_or("record too large")?,
            );
            fields.push(Field { name, offset, ty });
        }
        if fields.is_empty() {
            return Err("empty record unsupported".into());
        }
        let layout = Layout {
            fields,
            size: size.next_multiple_of(align),
            align,
        };
        self.layout
            .upgrade()
            .unwrap()
            .set(layout)
            .map_err(|_| "record already defined".into())
    }
}
