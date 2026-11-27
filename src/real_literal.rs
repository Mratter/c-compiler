use std::cmp::Ordering;

// Unsigned base-2^32 integers for rounding decimal and hexadecimal input exactly once.
#[derive(Clone)]
struct Natural(Vec<u32>);
impl Natural {
    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }
    fn mul_add(&mut self, m: u32, d: u32) {
        let mut carry = d as u64;
        for word in &mut self.0 {
            let n = u64::from(*word) * u64::from(m) + carry;
            *word = n as u32;
            carry = n >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }
    fn shift(&self, bits: usize) -> Self {
        if self.0.is_empty() {
            return self.clone();
        }
        let mut out = vec![0; bits / 32];
        let mut carry = 0;
        for &w in &self.0 {
            let n = (u64::from(w) << (bits % 32)) | carry;
            out.push(n as u32);
            carry = n >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        Self(out)
    }
    fn cmp(&self, r: &Self) -> Ordering {
        self.0
            .len()
            .cmp(&r.0.len())
            .then_with(|| self.0.iter().rev().cmp(r.0.iter().rev()))
    }
    fn sub(&mut self, r: &Self) {
        let mut borrow = 0i64;
        for (i, w) in self.0.iter_mut().enumerate() {
            let n = i64::from(*w) - i64::from(*r.0.get(i).unwrap_or(&0)) - borrow;
            *w = n as u32;
            borrow = i64::from(n < 0);
        }
        self.trim();
    }
    fn bits(&self) -> i32 {
        self.0
            .last()
            .map_or(0, |w| (self.0.len() * 32) as i32 - w.leading_zeros() as i32)
    }
}

// Return the biased exponent and the significand including the explicit leading bit.
pub fn rounded(text: &str, precision: u32, bias: i32) -> Result<(u16, u64), String> {
    let hex = text.starts_with("0x") || text.starts_with("0X");
    let (radix, marker) = if hex {
        (16, ['p', 'P'])
    } else {
        (10, ['e', 'E'])
    };
    let text = if hex { &text[2..] } else { text };
    let (mant, exponent) = if let Some((m, e)) = text.split_once(marker) {
        (
            m,
            e.parse::<i32>().map_err(|_| "invalid floating exponent")?,
        )
    } else if hex {
        return Err("hexadecimal float requires a binary exponent".into());
    } else {
        (text, 0)
    };
    let (whole, frac) = mant.split_once('.').unwrap_or((mant, ""));
    if whole.is_empty() && frac.is_empty() {
        return Err("empty floating significand".into());
    }
    if mant.len() > 20000 {
        return Err("floating significand too long".into());
    }
    let mut n = Natural(Vec::new());
    for c in whole.chars().chain(frac.chars()) {
        n.mul_add(radix, c.to_digit(radix).ok_or("invalid floating digit")?);
    }
    if n.0.is_empty() {
        return Ok((0, 0));
    }
    let scale = exponent.saturating_sub(frac.len() as i32 * if hex { 4 } else { 1 });
    let inf = ((2 * bias + 1) as u16, 1u64 << (precision - 1));
    if scale > 20000 {
        return Ok(inf);
    }
    if scale < -100000 {
        return Ok((0, 0));
    }
    let mut d = Natural(vec![1]);
    if hex {
        if scale >= 0 {
            n = n.shift(scale as usize);
        } else {
            d = d.shift((-scale) as usize);
        }
    } else {
        if scale < -(mant.len() as i32) - 5000 {
            return Ok((0, 0));
        }
        let target = if scale >= 0 { &mut n } else { &mut d };
        for _ in 0..scale.unsigned_abs() {
            target.mul_add(10, 0);
        }
    }
    let mut e = n.bits() - d.bits();
    let below = if e >= 0 {
        n.cmp(&d.shift(e as usize)).is_lt()
    } else {
        n.shift((-e) as usize).cmp(&d).is_lt()
    };
    if below {
        e -= 1;
    }
    if e > bias {
        return Ok(inf);
    }
    if e < 1 - bias - precision as i32 {
        return Ok((0, 0));
    }
    e = e.max(1 - bias);
    let shift = precision as i32 - 1 - e;
    if shift >= 0 {
        n = n.shift(shift as usize);
    } else {
        d = d.shift((-shift) as usize);
    }
    let mut q = 0u128;
    for bit in (0..precision).rev() {
        let part = d.shift(bit as usize);
        if n.cmp(&part).is_ge() {
            n.sub(&part);
            q |= 1u128 << bit;
        }
    }
    match n.shift(1).cmp(&d) {
        Ordering::Greater => q += 1,
        Ordering::Equal if !q.is_multiple_of(2) => q += 1,
        _ => (),
    }
    if q == (1u128 << precision) {
        q >>= 1;
        e += 1;
    }
    if e > bias {
        return Ok(inf);
    }
    let encoded = if q < (1u128 << (precision - 1)) {
        0
    } else {
        (e + bias) as u16
    };
    Ok((encoded, q as u64))
}
