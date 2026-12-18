//! Just enough Protocol Buffers to read MANGA Plus: its server answers only in
//! protobuf. A message is read into its fields as they come (number, value),
//! and the caller picks the fields it knows by number. Nothing is generated
//! from a schema; unknown fields are simply never asked for.

#[derive(Clone, Copy, Debug)]
pub enum Val<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    Fixed64(u64),
    Fixed32(u32),
}

/// One message's fields, in order.
#[derive(Clone, Debug, Default)]
pub struct Msg<'a> {
    fields: Vec<(u32, Val<'a>)>,
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut out = 0u64;
    let mut shift = 0;
    loop {
        let byte = *b.get(*i)?;
        *i += 1;
        if shift >= 64 {
            return None;
        }
        out |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(out);
        }
        shift += 7;
    }
}

impl<'a> Msg<'a> {
    /// The fields of `b`, or None if it isn't a well-formed message.
    pub fn parse(b: &'a [u8]) -> Option<Msg<'a>> {
        let mut fields = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let key = varint(b, &mut i)?;
            let (num, wire) = ((key >> 3) as u32, key & 7);
            if num == 0 {
                return None;
            }
            let v = match wire {
                0 => Val::Int(varint(b, &mut i)?),
                1 => {
                    let s = b.get(i..i + 8)?;
                    i += 8;
                    Val::Fixed64(u64::from_le_bytes(s.try_into().ok()?))
                }
                2 => {
                    let n = usize::try_from(varint(b, &mut i)?).ok()?;
                    let s = b.get(i..i.checked_add(n)?)?;
                    i += n;
                    Val::Bytes(s)
                }
                5 => {
                    let s = b.get(i..i + 4)?;
                    i += 4;
                    Val::Fixed32(u32::from_le_bytes(s.try_into().ok()?))
                }
                _ => return None,
            };
            fields.push((num, v));
        }
        Some(Msg { fields })
    }

    fn first(&self, num: u32) -> Option<Val<'a>> {
        self.fields.iter().find(|(n, _)| *n == num).map(|(_, v)| *v)
    }

    pub fn int(&self, num: u32) -> Option<u64> {
        match self.first(num)? {
            Val::Int(n) | Val::Fixed64(n) => Some(n),
            Val::Fixed32(n) => Some(n as u64),
            Val::Bytes(_) => None,
        }
    }

    pub fn str(&self, num: u32) -> String {
        match self.first(num) {
            Some(Val::Bytes(b)) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        }
    }

    /// Whether the field is there at all (an empty string still counts).
    pub fn has(&self, num: u32) -> bool {
        self.first(num).is_some()
    }

    pub fn msg(&self, num: u32) -> Option<Msg<'a>> {
        match self.first(num)? {
            Val::Bytes(b) => Msg::parse(b),
            _ => None,
        }
    }

    /// Every message under a repeated field, in order.
    pub fn msgs(&self, num: u32) -> Vec<Msg<'a>> {
        self.fields
            .iter()
            .filter(|(n, _)| *n == num)
            .filter_map(|(_, v)| match v {
                Val::Bytes(b) => Msg::parse(b),
                _ => None,
            })
            .collect()
    }

    /// The field numbers present, for tests and finding one's way.
    #[cfg(test)]
    pub fn numbers(&self) -> Vec<u32> {
        self.fields.iter().map(|(n, _)| *n).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_messages() {
        // {1: {2: "One Piece", 1: 100020}, 3: 7, 1: {2: "x"}}
        let inner = [0x08, 0xb4, 0x8d, 0x06, 0x12, 0x09, b'O', b'n', b'e', b' ', b'P', b'i', b'e', b'c', b'e'];
        let mut b = vec![0x0a, inner.len() as u8];
        b.extend_from_slice(&inner);
        b.extend_from_slice(&[0x18, 0x07, 0x0a, 0x03, 0x12, 0x01, b'x']);
        let m = Msg::parse(&b).unwrap();
        assert_eq!(m.int(3), Some(7));
        let t = m.msg(1).unwrap();
        assert_eq!(t.int(1), Some(100020));
        assert_eq!(t.str(2), "One Piece");
        assert_eq!(m.msgs(1).len(), 2);
        assert_eq!(m.msgs(1)[1].str(2), "x");
        assert!(m.str(9).is_empty() && !m.has(9));
    }

    #[test]
    fn refuses_what_isnt_a_message() {
        assert!(Msg::parse(&[0x0a, 0x09, 0x01]).is_none()); // runs past the end
        assert!(Msg::parse(&[0x0f]).is_none()); // wire type 7
        assert!(Msg::parse(b"<html>").is_none() || Msg::parse(b"<html>").is_some_and(|m| !m.has(1)));
        assert!(Msg::parse(&[]).is_some_and(|m| m.numbers().is_empty()));
    }
}
