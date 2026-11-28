use crate::ast::Type;
use std::{
    cell::OnceCell,
    rc::{Rc, Weak},
};

#[derive(Debug, Clone, Copy)]
pub struct Bits {
    pub shift: usize,
    pub width: usize,
}
pub struct Fragment {
    pub byte: usize,
    pub low: usize,
    pub source: usize,
    pub mask: u64,
}
impl Bits {
    pub fn fragments(self) -> impl Iterator<Item = Fragment> {
        (0..(self.shift + self.width).div_ceil(8)).map(move |byte| {
            let start = (byte * 8).max(self.shift);
            let end = ((byte + 1) * 8).min(self.shift + self.width);
            Fragment {
                byte,
                low: start - byte * 8,
                source: start - self.shift,
                mask: (1 << (end - start)) - 1,
            }
        })
    }
}
#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub bits: Option<Bits>,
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
    pub fn field(&self, name: &str) -> Option<Field> {
        self.with_layout(|l| {
            l.fields.iter().find_map(|f| {
                if f.name == name {
                    return Some(f.clone());
                }
                if f.name.is_empty()
                    && let Type::Record(inner) = f.ty.bare()
                {
                    let mut member = inner.field(name)?;
                    member.offset += f.offset;
                    member.ty = member.ty.qualified(f.ty.qualifiers());
                    return Some(member);
                }
                None
            })
        })
        .flatten()
    }
    // Each member is (name, type, bit width, packing limit, aligned attribute).
    pub fn define(
        &self,
        members: Vec<(String, Type, Option<usize>, usize, usize)>,
        minimum_align: usize,
    ) -> Result<(), String> {
        let mut fields = Vec::new();
        let mut used_bits = 0usize;
        let mut align = minimum_align.max(1);
        let count = members.len();
        for (index, (name, ty, width, pack, aligned)) in members.into_iter().enumerate() {
            let flexible = matches!(ty, Type::Array(_, None))
                && !self.union
                && index > 0
                && index + 1 == count;
            if !ty.complete() && !flexible {
                return Err(format!("incomplete member '{name}'"));
            }
            if !name.is_empty() && fields.iter().any(|f: &Field| f.name == name) {
                return Err(format!("duplicate member '{name}'"));
            }
            let member_align = if pack == 0 {
                ty.align()
            } else {
                ty.align().min(pack)
            }
            .max(aligned);
            let cursor = if self.union { 0 } else { used_bits };
            let (offset, bits, end) = if let Some(width) = width {
                let Type::Integer(i) = ty.bare() else {
                    return Err("bit-field requires integer type".into());
                };
                let unit = i.size() * 8;
                if width > unit
                    || (i.rank == crate::integer::Rank::Bool && width > 1)
                    || (width == 0 && !name.is_empty())
                {
                    return Err("invalid bit-field width".into());
                }
                let mut start = cursor;
                if width == 0 || pack == 0 && start % unit + width > unit {
                    start = start.next_multiple_of(unit);
                }
                if !name.is_empty() {
                    align = align.max(member_align);
                }
                (
                    start / 8,
                    Some(Bits {
                        shift: start % 8,
                        width,
                    }),
                    start + width,
                )
            } else {
                align = align.max(member_align);
                let offset = cursor.div_ceil(8).next_multiple_of(member_align);
                (offset, None, (offset + ty.size()) * 8)
            };
            used_bits = used_bits.max(end);
            if used_bits.div_ceil(8) >= i32::MAX as usize {
                return Err("record too large".into());
            }
            if bits.is_none() || !name.is_empty() {
                fields.push(Field {
                    name,
                    offset,
                    ty,
                    bits,
                });
            }
        }
        let size = used_bits.div_ceil(8);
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
