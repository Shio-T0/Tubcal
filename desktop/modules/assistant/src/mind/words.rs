//! From what's written to what's said: a sentence at a time as it comes, without
//! the marks that only mean something on paper.

/// Numbers in brackets point at what was found: "[2]", "[1, 3]".
pub fn refs(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        rest = &rest[i + 1..];
        let Some(end) = rest.find(']') else { break };
        if let Some(all) = numbers(&rest[..end]) {
            for n in all {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
            rest = &rest[end + 1..];
        }
    }
    out
}

fn numbers(inside: &str) -> Option<Vec<usize>> {
    let all: Vec<usize> = inside.split([',', ' ']).filter(|s| !s.is_empty()).map(|s| s.parse().ok()).collect::<Option<_>>()?;
    (!all.is_empty() && all.iter().all(|n| (1..1000).contains(n))).then_some(all)
}

/// Without those numbers, for the page. One that's still coming ("see [1") is held
/// back too.
pub fn without_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        let inside = &rest[i + 1..];
        match inside.find(']') {
            Some(end) if numbers(&inside[..end]).is_some() && !inside[end + 1..].starts_with('(') => {
                out.push_str(rest[..i].trim_end_matches(' '));
                rest = &inside[end + 1..];
            }
            None if inside.len() < 12 && inside.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | ' ')) => {
                out.push_str(rest[..i].trim_end_matches(' '));
                return out;
            }
            _ => {
                out.push_str(&rest[..=i]);
                rest = inside;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What of it is said aloud.
pub fn spoken(text: &str) -> String {
    let text = without_refs(text);
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        let bare = word.trim_matches(|c: char| matches!(c, '(' | ')' | '<' | '>' | ',' | '"'));
        if bare.starts_with("http://") || bare.starts_with("https://") {
            // the name of the site is all anyone can use
            let host = bare.split('/').nth(2).unwrap_or("").trim_start_matches("www.");
            push(&mut out, host);
            continue;
        }
        let clean: String = word.chars().filter(|c| !matches!(c, '*' | '`' | '#' | '|' | '~' | '_' | '•' | '→' | '\u{200d}' | '\u{fe0f}') && !emoji(*c)).collect();
        if clean.is_empty() || clean == "-" || clean == ">" {
            continue;
        }
        push(&mut out, &clean);
    }
    out
}

fn push(out: &mut String, w: &str) {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(w);
}

fn emoji(c: char) -> bool {
    matches!(c as u32, 0x1f000..=0x1faff | 0x2600..=0x27bf | 0x2b00..=0x2bff)
}

/// Shortened words that end in a dot in the middle of a sentence.
const SHORT: &[&str] = &["dr", "mr", "mrs", "ms", "prof", "st", "sr", "sra", "e.g", "i.e", "etc", "vs", "no", "nr", "approx", "z.b", "bzw", "ca", "p.ex", "art", "av"];

/// Cuts what comes into sentences.
#[derive(Default)]
pub struct Sentences {
    text: String,
    given: usize,
}

impl Sentences {
    /// More of the text: the sentences that are whole now.
    pub fn push(&mut self, more: &str) -> Vec<String> {
        self.text.push_str(more);
        let mut out = Vec::new();
        while let Some(end) = self.end() {
            let s = spoken(&self.text[..end]);
            self.text.drain(..end);
            if s.chars().any(char::is_alphanumeric) {
                self.given += 1;
                out.push(s);
            }
        }
        out
    }

    /// The last of it.
    pub fn rest(&mut self) -> Option<String> {
        let s = spoken(&std::mem::take(&mut self.text));
        s.chars().any(char::is_alphanumeric).then_some(s)
    }

    fn end(&self) -> Option<usize> {
        let t = &self.text;
        for (i, c) in t.char_indices() {
            let after = i + c.len_utf8();
            let next = t[after..].chars().next();
            let long = t[..i].trim().chars().count();
            match c {
                '\n' if long > 0 => return Some(after),
                '。' | '！' | '？' | '।' | '؟' if long > 1 => return Some(after),
                '.' | '!' | '?' | '…' | ':' => {
                    // not known to be the end until a space comes after it
                    if !next.is_some_and(char::is_whitespace) || long < 2 {
                        continue;
                    }
                    if c == '.' {
                        let word = t[..i].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("").trim_start_matches(['(', '"', '*']).to_lowercase();
                        // "1. " begins a list, "J. " a name
                        if word.chars().count() == 1 || SHORT.contains(&word.as_str()) || (word.chars().all(|c| c.is_ascii_digit()) && t[..i].trim().len() == word.len()) {
                            continue;
                        }
                    }
                    if c == ':' && long < 12 {
                        continue;
                    }
                    return Some(after);
                }
                // a long first sentence begins to be said at a comma, so the wait is short
                ',' | '、' | '，' | ';' if self.given == 0 && long > 45 && (c != ',' || next.is_some_and(char::is_whitespace)) => return Some(after),
                _ => {}
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_points_at_a_source_is_not_said() {
        assert_eq!(refs("It leaves at 7:40 [1], from T2 [2, 3]."), [1, 2, 3]);
        assert_eq!(without_refs("It leaves at 7:40 [1], from T2 [2, 3]."), "It leaves at 7:40, from T2.");
        assert_eq!(without_refs("It leaves [1"), "It leaves");
        assert_eq!(without_refs("[this](https://a.b) and x[i]"), "[this](https://a.b) and x[i]");
        assert_eq!(spoken("**Two** mails: see https://www.example.org/a/b?c 🎉"), "Two mails: see example.org");
        assert_eq!(spoken("- `one`\n- two"), "one two");
    }

    #[test]
    fn sentences_come_whole() {
        let mut s = Sentences::default();
        let mut got = Vec::new();
        for c in "Dr. Silva wrote at 9.30 a.m. about it. Shall I read it? Yes".chars() {
            got.extend(s.push(&c.to_string()));
        }
        got.extend(s.rest());
        assert_eq!(got, ["Dr. Silva wrote at 9.30 a.m.", "about it.", "Shall I read it?", "Yes"]);
        let mut s = Sentences::default();
        assert_eq!(s.push("はい。金曜日です。それ"), ["はい。", "金曜日です。"]);
        let mut s = Sentences::default();
        let long = "Your flight to Lisbon leaves on Friday morning at seven forty, and the gate";
        assert_eq!(s.push(long), ["Your flight to Lisbon leaves on Friday morning at seven forty,"]);
        assert_eq!(s.rest().as_deref(), Some("and the gate"));
        let mut s = Sentences::default();
        assert!(s.push("1. ").is_empty());
        assert!(Sentences::default().rest().is_none());
    }
}
