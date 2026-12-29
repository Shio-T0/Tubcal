//! Words: which of a question to look for, and how well something fits them. The
//! phone's rooms use these too (android/native/core), so nothing here knows the window.

use super::sound;

/// Words that are in everything, in the languages people ask in. They only
/// count when nothing else is left.
const SMALL: &str = " a about an and any are at be by can did do does for from has have he her his how i in is it its me my of on or our she so that the their them there they this to was we were what when where which who will with you your \
 o os as um uma uns umas de do da dos das em no na nos nas por para com que e ou se me meu minha meus minhas eu foi ser quando onde quem qual como \
 el la los las un una y en con del al mi mis su sus es que cuando donde quien \
 le les des du et est mon ma mes que qui quand sur dans pour avec \
 der die das und ist ein eine im den dem mit von zu mein meine wann wo wer was \
 il lo gli di che per con mio mia quando dove chi ";

/// Lower case and without accents, so "Médico" finds "medico".
pub fn fold(s: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        // the marks that make another kana of a kana stay
        if is_combining_mark(c) && !('\u{3099}'..='\u{309a}').contains(&c) {
            continue;
        }
        out.extend(c.to_lowercase());
    }
    out.nfc().collect()
}

pub(super) fn cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
}

/// The words of a question worth looking for, folded, each once.
pub fn terms(q: &str) -> Vec<String> {
    let folded = fold(q);
    let mut all: Vec<&str> = Vec::new();
    for w in folded.split(|c: char| !(c.is_alphanumeric() || matches!(c, '@' | '.' | '-' | '_' | '\''))) {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        let w = w.strip_suffix("'s").unwrap_or(w);
        // "l'avion", "d'Anna"
        let w = w.split_once('\'').filter(|(a, _)| a.chars().count() < 3).map_or(w, |(_, b)| b);
        if !w.is_empty() && !all.contains(&w) {
            all.push(w);
        }
    }
    let telling: Vec<&str> = all.iter().copied().filter(|w| !SMALL.contains(&format!(" {w} ")) && (w.chars().count() > 1 || w.chars().all(|c| cjk(c) || c.is_ascii_digit()))).collect();
    let kept = if telling.is_empty() { all } else { telling };
    kept.into_iter().take(12).map(str::to_string).collect()
}

/// A word without the ending that says there are several: "flights" is found by
/// "flight", and "flight" by "flights".
pub fn stem(word: &str) -> &str {
    match word.strip_suffix('s') {
        Some(s) if s.chars().count() > 3 => s,
        _ => word,
    }
}

/// Where a word begins in a text (both folded): at the beginning of one of its
/// words, or anywhere in a script that doesn't part them.
pub(super) fn at(text: &str, word: &str) -> Option<usize> {
    if word.chars().any(cjk) {
        return text.find(word);
    }
    text.match_indices(stem(word)).map(|(i, _)| i).find(|i| text[..*i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
}

/// How well something fits, 0 when no word is in it: what's in its name counts
/// most, and more of the words asked for beats more of one.
pub fn fit(words: &[String], title: &str, from: &str, text: &str) -> f32 {
    if words.is_empty() {
        return 0.0;
    }
    let (title, from, text) = (fold(title), fold(from), fold(text));
    let mut hits = 0;
    let mut sum = 0.0;
    for w in words {
        let here = if at(&title, w).is_some() {
            3.0
        } else if at(&from, w).is_some() {
            2.5
        } else if at(&text, w).is_some() {
            1.0
        } else {
            continue;
        };
        hits += 1;
        // a long word says more than a short one
        sum += here * (0.7 + 0.1 * w.chars().count().min(8) as f32);
    }
    let share = hits as f32 / words.len() as f32;
    sum / words.len() as f32 * (0.4 + 0.6 * share)
}

/// Text on one line, cut at a word.
pub fn short(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most {
        return flat;
    }
    let cut: String = flat.chars().take(most).collect();
    let end = cut.rfind(' ').filter(|i| *i > cut.len() / 2).unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end_matches([',', ';', ':', ' ']))
}

/// The part of a text with the most of the words in it, on one line.
pub fn around(words: &[String], text: &str, most: usize) -> String {
    let flat: Vec<&str> = text.split_whitespace().collect();
    let long = |w: &[&str]| w.iter().map(|x| x.chars().count() + 1).sum::<usize>();
    if long(&flat) <= most || words.is_empty() {
        return short(text, most);
    }
    // which words of the text are asked for
    let marks: Vec<Option<usize>> = flat
        .iter()
        .map(|w| {
            let f = fold(w);
            words.iter().position(|t| at(&f, t).is_some())
        })
        .collect();
    let mut best = (0, 0);
    for (i, _) in marks.iter().enumerate().filter(|(_, m)| m.is_some()) {
        let mut room = 0;
        let mut seen: Vec<usize> = Vec::new();
        for j in i..flat.len() {
            room += flat[j].chars().count() + 1;
            if room > most {
                break;
            }
            if let Some(m) = marks[j].filter(|m| !seen.contains(m)) {
                seen.push(m);
            }
        }
        if seen.len() > best.1 {
            best = (i, seen.len());
        }
    }
    // a little of what comes before
    let mut from = best.0;
    let mut before = 0;
    while from > 0 && before + flat[from - 1].chars().count() < most / 4 {
        from -= 1;
        before += flat[from].chars().count() + 1;
    }
    let cut = short(&flat[from..].join(" "), most);
    if from > 0 { format!("…{cut}") } else { cut }
}

/// Every telling word of a name is in a title: it's what was meant.
pub fn named(name: &str, title: &str) -> bool {
    let (words, title) = (terms(name), fold(title));
    !words.is_empty() && words.iter().all(|w| at(&title, w).is_some())
}

/// Two names are the same, whatever stands between the words.
pub fn same(a: &str, b: &str) -> bool {
    let bare = |s: &str| fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !matches!(*w, "the" | "a" | "an")).collect::<Vec<_>>().join(" ");
    !a.is_empty() && bare(a) == bare(b)
}

/// "Twin Peaks (1990–1991)" without its years, which only tell it from another of that name.
fn undated(title: &str) -> &str {
    let years = |s: &str| s.len() >= 4 && s.as_bytes()[..4].iter().all(u8::is_ascii_digit) && s.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '–'));
    match title.trim_end().strip_suffix(')').and_then(|t| t.rsplit_once(" (")) {
        Some((name, inside)) if !name.is_empty() && years(inside) => name,
        _ => title,
    }
}

/// How surely something of this title is what a name means: 4 it's its name, 3.5 up
/// to the colon, 2.3 it's in it word for word, 2 every word is in it, under 1 it only came up. "Nine Lana" is
/// 9Lana's name too.
pub fn called(title: &str, name: &str) -> f32 {
    let dated = title;
    let title = undated(title);
    if same(title, name) || same(dated, name) || sound::alike(title, name) == 1.0 {
        4.0
    } else if title.split_once(':').is_some_and(|(a, _)| same(a, name)) {
        3.5
    } else if named(name, dated) {
        // word for word in it, or here and there
        let bare = |s: &str| format!(" {} ", fold(s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
        if bare(dated).contains(&bare(name)) { 2.3 } else { 2.0 }
    } else {
        0.5
    }
}
