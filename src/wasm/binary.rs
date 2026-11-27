pub fn unsigned(mut n: usize, bytes: &mut Vec<u8>) {
    loop {
        let low = (n & 127) as u8;
        n >>= 7;
        bytes.push(low | if n == 0 { 0 } else { 128 });
        if n == 0 {
            return;
        }
    }
}
pub fn signed(mut n: i64, bytes: &mut Vec<u8>) {
    loop {
        let low = (n & 127) as u8;
        n >>= 7;
        let done = n == 0 && low & 64 == 0 || n == -1 && low & 64 != 0;
        bytes.push(low | if done { 0 } else { 128 });
        if done {
            return;
        }
    }
}
pub fn blob(data: &[u8], out: &mut Vec<u8>) {
    unsigned(data.len(), out);
    out.extend(data);
}
pub fn section(id: u8, data: Vec<u8>, out: &mut Vec<u8>) {
    out.push(id);
    blob(&data, out);
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_and_unsigned_leb_have_distinct_stop_conditions() {
        for (v, expected) in [
            (63, &[63][..]),
            (64, &[192, 0]),
            (-64, &[64]),
            (-65, &[191, 127]),
        ] {
            let mut buf = Vec::new();
            signed(v, &mut buf);
            assert_eq!(buf, expected);
        }
        let mut buf = Vec::new();
        unsigned(624485, &mut buf);
        assert_eq!(buf, [229, 142, 38]);
    }
}
