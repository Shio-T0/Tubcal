//! The code the computer shows. Both sides make a key out of it: the computer waits
//! behind that key's door for a few minutes, the phone knocks and proves it knows the
//! code. There the two learn each other's lasting keys, and the door closes for good.

use iroh::{EndpointId, SecretKey};
use sha2::{Digest, Sha256};

/// Letters and digits that can't be taken for one another (Crockford's).
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// What the picture of the code says before the code.
const PICTURE: &str = "TUBCAL:";

/// Sixteen signs, eighty bits: nobody guesses it.
pub fn new() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system's random numbers");
    group(&b.map(|b| ALPHABET[usize::from(b) % 32] as char))
}

fn group(s: &[char]) -> String {
    s.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// What the picture holds. Capitals, digits and a colon make it the smallest.
pub fn picture(code: &str) -> String {
    format!("{PICTURE}{}", code.replace('-', ""))
}

/// A code as it was scanned or typed: small letters, spaces, an O for a zero.
pub fn tidy(given: &str) -> Option<String> {
    let given = given.trim();
    let given = given.get(..PICTURE.len()).filter(|p| p.eq_ignore_ascii_case(PICTURE)).map_or(given, |p| &given[p.len()..]);
    let mut out = vec![];
    for c in given.chars() {
        let c = match c.to_ascii_uppercase() {
            ' ' | '-' | '\u{2010}'..='\u{2015}' | '\u{a0}' | '\n' | '\r' | '\t' => continue,
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
            return None;
        }
        out.push(c);
    }
    (out.len() == 16).then(|| group(&out))
}

pub(crate) fn door(code: &str) -> SecretKey {
    let mut h = Sha256::new();
    h.update(b"tubcal link door 1\n");
    h.update(code.as_bytes());
    SecretKey::from_bytes(&h.finalize().into())
}

/// Says that whoever has the key `who` knows the code. Good for this door only.
pub(crate) fn proof(code: &str, who: &EndpointId, door: &EndpointId) -> String {
    let mut h = Sha256::new();
    h.update(b"tubcal link knock 1\n");
    h.update(code.as_bytes());
    h.update(who.as_bytes());
    h.update(door.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_however_it_comes() {
        let c = new();
        assert_eq!(c.len(), 19);
        assert_eq!(tidy(&c).as_deref(), Some(c.as_str()));
        assert_eq!(tidy(&picture(&c)).as_deref(), Some(c.as_str()));
        assert_eq!(tidy(&format!(" {} ", picture(&c).to_lowercase())).as_deref(), Some(c.as_str()));
        assert_eq!(tidy("abcd efgh jkmn opqr").as_deref(), Some("ABCD-EFGH-JKMN-0PQR"));
    }

    #[test]
    fn what_is_no_code_is_none() {
        for t in ["", "https://example.org/x", "ABCD-EFGH", "é", "TUBCAL:", "ABCD-EFGH-JKMN-PQRU"] {
            assert_eq!(tidy(t), None, "{t}");
        }
        assert_ne!(proof("a", &door("a").public(), &door("b").public()), proof("a", &door("b").public(), &door("b").public()));
    }
}
