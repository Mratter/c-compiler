use super::*;

// Paths use member ordinals and array indexes. They distinguish union members
// sharing an address and bit-fields sharing the same allocation unit.
#[derive(Clone)]
struct Subobject {
    ty: Type,
    offset: usize,
    bits: Option<Bits>,
    path: Vec<usize>,
}

impl Subobject {
    fn count(&self) -> Option<usize> {
        match self.ty.bare() {
            Type::Array(_, n) => *n,
            Type::Record(r) => Some(r.with_layout(|l| l.fields.len()).unwrap_or(0)),
            _ => Some(0),
        }
    }

    fn child(&self, n: usize) -> Result<Self, String> {
        let (ty, offset, bits) = match self.ty.bare() {
            Type::Array(t, bound) => {
                let end = n.checked_add(1).and_then(|v| v.checked_mul(t.size()));
                if bound.is_some_and(|k| n >= k)
                    || !t.complete()
                    || end.is_none_or(|v| v >= i32::MAX as usize)
                {
                    return Err("array initializer outside object".into());
                }
                ((**t).clone(), n * t.size(), None)
            }
            Type::Record(r) => {
                let f = r
                    .with_layout(|l| l.fields.get(n).cloned())
                    .flatten()
                    .ok_or("no such record member")?;
                // A GNU static initializer may give a flexible array member
                // elements; the object grows to hold them.
                (f.ty, f.offset, f.bits)
            }
            _ => return Err("initializer designates a scalar subobject".into()),
        };
        let mut path = self.path.clone();
        path.push(n);
        Ok(Self {
            ty,
            offset: self.offset + offset,
            bits,
            path,
        })
    }

    fn aggregate(&self) -> bool {
        matches!(self.ty.bare(), Type::Array(..) | Type::Record(_))
    }

    fn string_array(&self) -> bool {
        matches!(self.ty.bare(), Type::Array(elem,_) if matches!(elem.bare(),Type::Integer(_)))
    }

    fn next(root: &Self, stack: &mut Vec<Self>) -> Result<(), String> {
        while let Some(last) = stack.pop() {
            let parent = stack.last().unwrap_or(root);
            let i = last.path.last().unwrap() + 1;
            if !matches!(parent.ty.bare(), Type::Record(r) if r.union)
                && parent.count().is_none_or(|n| i < n)
            {
                stack.push(parent.child(i)?);
                break;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Values {
    sequence: usize,
    entries: BTreeMap<Vec<usize>, (usize, InitialValue)>,
    union_members: HashMap<Vec<usize>, usize>,
}

impl Values {
    fn clear(&mut self, path: &[usize]) {
        let keys: Vec<_> = self
            .entries
            .range(path.to_vec()..)
            .take_while(|(key, _)| key.starts_with(path))
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            self.entries.remove(&key);
        }
    }

    fn select(&mut self, root: &Subobject, stack: &[Subobject]) {
        let mut parent = root;
        for child in stack {
            if matches!(parent.ty.bare(),Type::Record(r) if r.union) {
                let member = *child.path.last().unwrap();
                if self
                    .union_members
                    .insert(parent.path.clone(), member)
                    .is_some_and(|old| old != member)
                {
                    self.clear(&parent.path);
                }
            }
            parent = child;
        }
    }

    fn put(&mut self, item: &Subobject, expr: Expr) {
        self.entries.insert(
            item.path.clone(),
            (
                self.sequence,
                InitialValue {
                    bits: item.bits,
                    offset: item.offset,
                    ty: item.ty.clone(),
                    expr,
                },
            ),
        );
        self.sequence += 1;
    }
}

fn member_path(record: &Record, name: &str) -> Option<Vec<usize>> {
    record
        .with_layout(|l| {
            l.fields.iter().enumerate().find_map(|(i, f)| {
                if f.name == name {
                    return Some(vec![i]);
                }
                if f.name.is_empty()
                    && let Type::Record(inner) = f.ty.bare()
                {
                    let mut path = member_path(inner, name)?;
                    path.insert(0, i);
                    return Some(path);
                }
                None
            })
        })
        .flatten()
}

impl Parser<'_> {
    pub(super) fn initializer(&mut self, ty: &mut Type) -> Result<Vec<InitialValue>, String> {
        let root = Subobject {
            ty: ty.clone(),
            offset: 0,
            bits: None,
            path: Vec::new(),
        };
        let mut values = Values::default();
        let count = self.initialize_object(&root, &mut values)?;
        if let Type::Array(_, bound) = ty
            && bound.is_none()
        {
            *bound = Some(count);
        }
        let mut entries: Vec<_> = values.entries.into_values().collect();
        entries.sort_unstable_by_key(|(order, _)| *order);
        Ok(entries.into_iter().map(|(_, v)| v).collect())
    }

    fn initialize_string(
        &mut self,
        item: &Subobject,
        values: &mut Values,
    ) -> Result<usize, String> {
        let Expr::StringLiteral(bytes, element) = self.primary()? else {
            unreachable!()
        };
        let Type::Array(elem, bound) = item.ty.bare() else {
            unreachable!()
        };
        if !matches!(elem.bare(), Type::Integer(i) if *i == element || i.rank == integer::Rank::Char && element == Integer::CHAR)
        {
            return Err("incompatible string initializer".into());
        }
        let width = element.size();
        let length = bytes.len() / width;
        if bound.is_some_and(|n| length - 1 > n) {
            return Err("string initializer too long".into());
        }
        for (i, unit) in bytes
            .chunks_exact(width)
            .take(bound.unwrap_or(length))
            .enumerate()
        {
            let mut bits = [0u8; 8];
            bits[..width].copy_from_slice(unit);
            values.put(
                &item.child(i)?,
                Expr::Int(u64::from_le_bytes(bits), element),
            );
        }
        Ok(length)
    }

    fn initialize_object(
        &mut self,
        root: &Subobject,
        values: &mut Values,
    ) -> Result<usize, String> {
        let braces = self.take("{");
        if braces && self.take("}") {
            return Ok(0);
        }
        let extent = if root.string_array() && crate::literal::is_string(self.peek()) {
            self.initialize_string(root, values)?
        } else if braces && root.aggregate() {
            self.initialize_list(root, values)?
        } else if braces && self.peek() == "{" {
            self.initialize_object(root, values)?
        } else {
            let mut expr = self.expression(1)?;
            if self.complex_of(&root.ty).is_some() || self.complex_of(&expr.ty()).is_some() {
                expr = self.complex_convert(expr, &root.ty.clone().unqualified())?;
            }
            let expr = self.pointer_conversion(&root.ty, expr);
            if !root.ty.accepts(&expr) {
                return Err("incompatible initializer".into());
            }
            values.put(root, expr.cast(root.ty.clone().unqualified()));
            1
        };
        if braces {
            self.take(",");
            self.expect("}")?;
        }
        Ok(extent)
    }

    fn initialize_list(&mut self, root: &Subobject, values: &mut Values) -> Result<usize, String> {
        let mut stack = Vec::new();
        let mut extent = 0;
        loop {
            // A GNU range designator [a ... b] as the last designator.
            let mut range = None;
            if matches!(self.peek(), "." | "[") {
                stack.clear();
                while matches!(self.peek(), "." | "[") {
                    let parent = stack.last().unwrap_or(root);
                    if self.take(".") {
                        let Type::Record(r) = parent.ty.bare() else {
                            return Err("member designator requires a record".into());
                        };
                        let name = self.identifier()?;
                        let path = member_path(r, &name)
                            .ok_or_else(|| format!("unknown member '{name}'"))?;
                        for i in path {
                            stack.push(stack.last().unwrap_or(root).child(i)?);
                        }
                    } else {
                        self.expect("[")?;
                        if !matches!(parent.ty.bare(), Type::Array(..)) {
                            return Err("index designator requires an array".into());
                        }
                        let n = crate::constant::integer(&self.expression(1)?)?;
                        let n = usize::try_from(n).map_err(|_| "array index out of range")?;
                        range = None;
                        if self.take("...") {
                            let m = crate::constant::integer(&self.expression(1)?)?;
                            let m = usize::try_from(m).map_err(|_| "array index out of range")?;
                            if m < n {
                                return Err("empty index range in initializer".into());
                            }
                            range = Some((n, m));
                        }
                        self.expect("]")?;
                        stack.push(parent.child(n)?);
                    }
                }
                self.expect("=")?;
                if let Some((n, m)) = range {
                    // Every element of the range gets the same initializer.
                    let start = self.tokens;
                    let parent = if stack.len() > 1 {
                        stack[stack.len() - 2].clone()
                    } else {
                        root.clone()
                    };
                    let depth = stack.len();
                    for k in n..m {
                        self.tokens = start;
                        stack.truncate(depth - 1);
                        stack.push(parent.child(k)?);
                        extent = self.fill(root, values, &mut stack, extent)?;
                    }
                    self.tokens = start;
                    stack.truncate(depth - 1);
                    stack.push(parent.child(m)?);
                }
            } else if stack.is_empty() {
                if extent != 0 {
                    return Err("too many initializers".into());
                }
                stack.push(root.child(0)?);
            }
            extent = self.fill(root, values, &mut stack, extent)?;
            if self.peek() != "," || self.tokens.get(1) == Some(&"}") {
                break;
            }
            self.expect(",")?;
            if !matches!(self.peek(), "." | "[") {
                Subobject::next(root, &mut stack)?;
            }
        }
        Ok(extent)
    }

    // Initialize the subobject at the top of the designator stack.
    fn fill(
        &mut self,
        root: &Subobject,
        values: &mut Values,
        stack: &mut Vec<Subobject>,
        extent: usize,
    ) -> Result<usize, String> {
        {
            let extent = extent.max(stack[0].path.last().unwrap() + 1);
            values.select(root, stack);
            let mut item = stack.last().unwrap().clone();
            // With elided braces, a string literal initializes the first
            // character array it reaches through nested aggregates.
            if crate::literal::is_string(self.peek()) && item.aggregate() && !item.string_array() {
                let mut probe = item.clone();
                let mut path = Vec::new();
                while probe.aggregate() && !probe.string_array() {
                    probe = probe.child(0)?;
                    path.push(probe.clone());
                }
                if probe.string_array() {
                    stack.extend(path);
                    values.select(root, &stack);
                    item = probe;
                }
            }
            if self.peek() == "{" || item.string_array() && crate::literal::is_string(self.peek()) {
                values.clear(&item.path);
                self.initialize_object(&item, values)?;
            } else {
                let expr = self.expression(1)?;
                while !item.ty.accepts(&expr) && item.aggregate() {
                    item = item.child(0)?;
                    stack.push(item.clone());
                }
                let expr = self.pointer_conversion(&item.ty, expr);
                if !item.ty.accepts(&expr) {
                    return Err("incompatible initializer".into());
                }
                values.select(root, &stack);
                if item.aggregate() {
                    values.clear(&item.path);
                }
                values.put(&item, expr.cast(item.ty.clone().unqualified()));
            }
            Ok(extent)
        }
    }
}
