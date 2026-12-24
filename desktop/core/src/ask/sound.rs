//! What was said aloud, as it was heard: "Nine Lana" is 9Lana, "Beauty Pie" is
//! PewDiePie to an ear that doesn't know the name, and "episode one thousand one
//! hundred and seventy four" is a number.

use super::fold;

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
const ORDER: [&str; 10] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];

/// "first" → 1.
pub fn ordinal(word: &str) -> Option<i64> {
    ORDER.iter().position(|o| *o == word).map(|i| i as i64 + 1)
}

/// The number these words begin with, and how many of them it is.
pub fn number(words: &[String]) -> Option<(i64, usize)> {
    if let Some(n) = words.first().and_then(|w| w.parse::<i64>().ok()) {
        return Some((n, 1));
    }
    let (mut all, mut part, mut used, mut some) = (0, 0, 0, false);
    for (i, w) in words.iter().enumerate() {
        let w = w.as_str();
        if let Some(n) = ONES.iter().position(|o| *o == w) {
            // "seven four" are two numbers
            if some && (part % 10 != 0 || (part % 100 != 0 && n >= 10)) {
                break;
            }
            part += n as i64;
        } else if let Some(n) = TENS.iter().position(|t| !t.is_empty() && *t == w) {
            if some && part % 100 != 0 {
                break;
            }
            part += n as i64 * 10;
        } else if w == "hundred" && some && part > 0 {
            part *= 100;
        } else if w == "thousand" && some && part > 0 {
            all += part * 1000;
            part = 0;
        } else if w == "and" && some && words.get(i + 1).is_some_and(|n| ONES.contains(&n.as_str()) || TENS.contains(&n.as_str())) && (part % 100 == 0) {
            continue;
        } else {
            break;
        }
        some = true;
        used = i + 1;
    }
    some.then_some((all + part, used))
}

/// The words of something said, folded and without what's between them.
pub fn split(text: &str) -> Vec<String> {
    fold(text).split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | ':'))).map(|w| w.trim_matches(['\'', ':'])).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// "12" → "twelve", up to 99; a longer one digit by digit.
fn in_words(n: &str) -> String {
    match n.parse::<usize>() {
        Ok(n) if n < 20 => ONES[n].into(),
        Ok(n) if n < 100 => format!("{}{}", TENS[n / 10], if n % 10 > 0 { ONES[n % 10] } else { "" }),
        _ => n.chars().filter_map(|c| c.to_digit(10)).map(|d| ONES[d as usize]).collect(),
    }
}

/// All of it in one, with the numbers in words: "9Lana" and "nine lana" are the same.
fn squeeze(s: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in fold(s).chars().chain([' ']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out.push_str(&in_words(&digits));
            digits.clear();
        }
        if c.is_alphanumeric() {
            out.push(c);
        }
    }
    out
}

/// How it sounds, as far as a poor ear goes: no vowels but a first one, and what's
/// easily taken for each other the same (b and p, d and t, g and k, v and f, z and s).
fn key(squeezed: &str) -> String {
    let c: Vec<char> = squeezed.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let next = c.get(i + 1).copied().unwrap_or(' ');
        let (s, n) = match (c[i], next) {
            ('p', 'h') => ("f", 2),
            ('t', 'h') => ("t", 2),
            ('c' | 's', 'h') => ("x", 2),
            ('c', 'k') => ("k", 2),
            ('c', 'e' | 'i' | 'y') => ("s", 1),
            ('w', 'r') | ('k', 'n') if i == 0 => ("", 1),
            ('b' | 'p', _) => ("p", 1),
            ('d' | 't', _) => ("t", 1),
            ('c' | 'g' | 'k' | 'q', _) => ("k", 1),
            ('f' | 'v', _) => ("f", 1),
            ('s' | 'z', _) => ("s", 1),
            ('x', _) => ("ks", 1),
            ('j', _) => ("x", 1),
            ('l', _) => ("l", 1),
            ('m', _) => ("m", 1),
            ('n', _) => ("n", 1),
            ('r', _) if i == 0 => ("r", 1),
            ('a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'h' | 'w' | 'r', _) => (if i == 0 { "a" } else { "" }, 1),
            // another script: as it is
            (other, _) => {
                out.push(other);
                i += 1;
                continue;
            }
        };
        if !s.is_empty() && !out.ends_with(s) {
            out.push_str(s);
        }
        i += n;
    }
    out
}

/// How many letters have to change, of the longer one's.
fn near(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let now = (last + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            last = row[j + 1];
            row[j + 1] = now;
        }
    }
    1.0 - row[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

/// How well one name could be heard as the other: 1 the same, 0.85 and more it
/// sounds the same, 0.7 and more it's near, 0 it isn't.
pub fn alike(a: &str, b: &str) -> f32 {
    let (a, b) = (squeeze(a), squeeze(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let letters = near(&a, &b);
    let (x, y) = (key(&a), key(&b));
    let short = x.chars().count().min(y.chars().count());
    if x == y && short >= 3 && letters >= 0.4 {
        return 0.85 + 0.1 * letters;
    }
    if short >= 4 && letters >= 0.55 && near(&x, &y) >= 0.75 {
        return 0.6 + 0.2 * near(&x, &y);
    }
    if letters >= 0.8 && a.chars().count().min(b.chars().count()) >= 5 { letters * 0.9 } else { 0.0 }
}

/// What a title is called in short: "Mushoku Tensei" of "Mushoku Tensei: Jobless
/// Reincarnation Season 2".
fn in_short(title: &str) -> Vec<&str> {
    let mut out = vec![title];
    let mut t = title;
    for cut in [": ", " Season ", " (", " - ", " | "] {
        if let Some((a, _)) = t.split_once(cut) {
            t = a;
        }
    }
    if t != title && !t.trim().is_empty() {
        out.push(t.trim());
    }
    out
}

/// The name of all these that a few words sound like, and how well. A name's
/// first word will do when it's long enough: "Stephan" for Stefan Lindqvist.
pub fn heard<'a>(words: &str, names: &'a [String]) -> Option<(f32, &'a str)> {
    let mut best: Option<(f32, &str)> = None;
    for n in names {
        let whole = in_short(n).into_iter().map(|t| alike(words, t)).fold(0.0, f32::max);
        let first = n.split_whitespace().next().filter(|f| f.chars().count() >= 4 && f.len() < n.len() && !words.trim().contains(' ')).map_or(0.0, |f| alike(words, f) - 0.05);
        let s = whole.max(first);
        if s >= 0.7 && best.is_none_or(|b| s > b.0) {
            best = Some((s, n));
        }
    }
    best
}

/// From how many letters a name is long.
const LONG: usize = 8;

/// Many names at once, to find those that sound just like something said.
#[derive(Default)]
pub struct Names {
    by_key: std::collections::HashMap<String, Vec<(String, usize)>>,
    /// Long names of one word: "Veritasian" is Veritasium, though it ends another way.
    /// Longer ones aren't here, or "Season 2" would be Season 3.
    long: Vec<(String, usize)>,
    /// Each name, and whose it is.
    all: Vec<(String, &'static str)>,
}

impl Names {
    /// `person`: the first name will do.
    pub fn add(&mut self, name: String, of: &'static str, person: bool) {
        let i = self.all.len();
        let first = name.split_whitespace().next().filter(|f| person && f.chars().count() >= 4 && f.len() < name.len());
        for t in in_short(&name).into_iter().chain(first) {
            let s = squeeze(t);
            let k = key(&s);
            if k.chars().count() >= 3 {
                self.by_key.entry(k).or_default().push((s, i));
            }
        }
        if !person && !name.contains(char::is_whitespace) && !name.contains(|c: char| c.is_ascii_digit()) {
            let s = squeeze(&name);
            if s.chars().count() >= LONG {
                self.long.push((s, i));
            }
        }
        self.all.push((name, of));
    }

    /// The names that sound the same, how alike they're written, and whose they are.
    pub fn like(&self, words: &str) -> Vec<(f32, &str, &'static str)> {
        let w = squeeze(words);
        let same = self.by_key.get(&key(&w)).map_or(&[][..], Vec::as_slice);
        let n = w.chars().count();
        // "Monsters" isn't Monster
        let one_more = |a: &str, b: &str| a.strip_suffix('s') == Some(b) || b.strip_suffix('s') == Some(a);
        let nearly = self.long.iter().filter(|(s, _)| n >= LONG && s.chars().next() == w.chars().next() && s.chars().count().abs_diff(n) <= 2 && !same.iter().any(|x| x.0 == *s) && !one_more(s, &w) && near(s, &w) >= 0.79);
        let mut out: Vec<(f32, &str, &'static str)> = same.iter().chain(nearly).map(|(s, i)| (if *s == w { 1.0 } else { near(s, &w) }, self.all[*i].0.as_str(), self.all[*i].1)).collect();
        // "Season 2" sounds nearly like "Season 3"
        let said = numbers(words);
        out.retain(|x| {
            let own = numbers(x.1);
            said.is_empty() || own.is_empty() || own == said
        });
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out
    }
}

/// The numbers in some words, in digits or not: 9 of "9Lana" too.
fn numbers(text: &str) -> Vec<i64> {
    let mut parted = String::new();
    let mut digit = false;
    for c in text.chars() {
        if c.is_ascii_digit() != digit && !parted.is_empty() {
            parted.push(' ');
        }
        digit = c.is_ascii_digit();
        parted.push(c);
    }
    let w = split(&parted);
    let (mut out, mut i) = (Vec::new(), 0);
    while i < w.len() {
        match number(&w[i..]) {
            Some((n, used)) => {
                out.push(n);
                i += used.max(1);
            }
            None => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(t: &str) -> Option<(i64, usize)> {
        number(&split(t))
    }

    #[test]
    fn a_number_is_heard() {
        assert_eq!(n("one thousand one hundred and seventy four of it"), Some((1174, 7)));
        assert_eq!([n("thirty eight"), n("twelve"), n("38 of"), n("two hundred")], [Some((38, 2)), Some((12, 1)), Some((38, 1)), Some((200, 2))]);
        assert_eq!([n("four and a half"), n("seven four"), n("twenty and")], [Some((4, 1)), Some((7, 1)), Some((20, 1))]);
        assert_eq!([n("and four"), n("piece"), n("")], [None, None, None]);
        assert_eq!(ordinal("second"), Some(2));
    }

    #[test]
    fn a_name_is_heard_as_something_else() {
        for (a, b) in [("Beauty Pie", "PewDiePie"), ("pew the pie", "PewDiePie"), ("One Peace", "ONE PIECE"), ("Nine Lana", "9Lana"), ("Mucho Coutense", "Mushoku Tensei"), ("Bosko", "Bosco"), ("chart boards", "Chatbots"), ("claud", "Claude")] {
            assert!(alike(a, b) >= 0.85, "{a} {b} {}", alike(a, b));
        }
        assert!(alike("chatbox", "Chatbots") >= 0.7);
        for (a, b) in [("bad boy", "PewDiePie"), ("Monster", "Naruto"), ("news", "Nas"), ("the video", "Tide"), ("Bleach", "Black"), ("mail", "Emily")] {
            assert!(alike(a, b) < 0.7, "{a} {b} {}", alike(a, b));
        }
    }

    #[test]
    fn a_long_name_may_end_another_way() {
        let mut all = Names::default();
        for n in ["Veritasium", "Monsters", "Attack on Titan Season 3", "Kurzgesagt", "Interstellar"] {
            all.add(n.into(), "videos", false);
        }
        all.add("Christophe".into(), "mail", true);
        let is = |w: &str| all.like(w).first().map(|x| x.1);
        assert_eq!([is("Veritasian"), is("Veritasi"), is("veritasium")], [Some("Veritasium"); 3]);
        assert_eq!([is("Monster"), is("Attack on Titan Season 2"), is("Attack on Titan Season two"), is("Verities"), is("interested")], [None; 5]);
        assert_eq!(is("Attack on Titan Season three"), Some("Attack on Titan Season 3"));
        assert_eq!([numbers("9Lana"), numbers("Nine Lana"), numbers("part twenty one of 3")], [vec![9], vec![9], vec![21, 3]]);
    }

    #[test]
    fn a_name_is_picked_from_ones_own() {
        let names: Vec<String> = ["Veritasium", "PewDiePie", "Mushoku Tensei: Jobless Reincarnation Season 2", "Stefan Lindqvist"].map(String::from).to_vec();
        assert_eq!(heard("Beauty Pie", &names).unwrap().1, "PewDiePie");
        assert_eq!(heard("Mucho Coutense", &names).unwrap().1, names[2]);
        assert_eq!(heard("Stephan", &names).unwrap().1, "Stefan Lindqvist");
        assert!(heard("Interstellar", &names).is_none() && heard("", &names).is_none());
    }
}
