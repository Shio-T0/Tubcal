//! What the rooms can tell somebody who asks, and what they can do when asked.
//! The Assistant asks; the rooms answer. Neither knows the other: a room says
//! what it holds through `Module::knows`, and one that isn't on this computer
//! has nobody to say it, so it isn't there for the Assistant either.
//!
//! Everything here is called on the interface thread. A `Source` does its
//! looking off it (`pool`, or a runtime of its own) and calls `done` back on it.

mod saved;

use crate::{catalogue, shell};
use serde_json::Value;

/// What somebody looks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    /// Words as `terms` gives them. None: whatever is latest.
    pub words: Vec<String>,
    /// Nothing older than this, in seconds; 0 for however old.
    pub since: i64,
    pub most: usize,
}

/// One thing a room found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The room's own name for it: enough to read it or open it later.
    pub id: String,
    pub title: String,
    /// Who it's from, or what it belongs to.
    pub from: String,
    /// When, in seconds; 0 when it has no time.
    pub at: i64,
    /// A line or two of what it says, around the words asked for.
    pub words: String,
    /// How it stands with you: "unread", "12 minutes left".
    pub note: String,
    /// How well it fits (`fit`), to set it among other rooms' findings.
    pub score: f32,
}

/// Somebody a room can write to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    /// The room's own name for them.
    pub to: String,
    pub name: String,
    /// What tells them apart from another of the same name: an address.
    pub note: String,
}

/// Something to send, as it's shown to you before it goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letter {
    pub to: Vec<Person>,
    pub subject: String,
    pub words: String,
    /// What it answers: a `Found::id` of the same room, or nothing.
    pub answers: String,
}

pub type Done<T> = Box<dyn FnOnce(Result<T, String>)>;

/// A room that knows something.
pub trait Source {
    /// What it holds, in a few words: "your email, from every account".
    fn holds(&self) -> &'static str;
    /// Other people's words to you are in it: what's read here isn't taken to a
    /// site on the web without asking you.
    fn private(&self) -> bool {
        false
    }
    /// What `Found::at` is the time of, said before it: "received ".
    fn dated(&self) -> &'static str {
        ""
    }
    /// What stands in the way of looking: "Chat is locked."
    fn trouble(&self) -> Option<String> {
        None
    }
    /// What fits the words, the best first. Only what's on this computer, or in
    /// your own account.
    fn find(&self, ask: Ask, done: Done<Vec<Found>>);
    /// What's new or waiting for you, the most pressing first.
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>);
    /// All of what one says, as plain text.
    fn read(&self, id: &str, done: Done<String>);
    /// Show it in its room.
    fn open(&self, id: &str) -> Result<(), String>;
    /// Play it. A room that plays nothing shows it.
    fn play(&self, id: &str) -> Result<(), String> {
        self.open(id)
    }
    /// It as Saved keeps it.
    fn keep(&self, _id: &str) -> Option<Value> {
        None
    }
    /// The site it can look things up on, for what isn't on this computer:
    /// "YouTube".
    fn site(&self) -> Option<&'static str> {
        None
    }
    /// Asks that site.
    fn look_up(&self, _ask: Ask, done: Done<Vec<Found>>) {
        done(Ok(Vec::new()));
    }
    fn writer(&self) -> Option<&'static dyn Writer> {
        None
    }
}

/// A room that can send something. Whoever calls `send` has shown it to you and
/// heard you say yes.
pub trait Writer {
    /// What it sends: "email".
    fn what(&self) -> &'static str;
    /// It has a line for the subject.
    fn subject(&self) -> bool {
        false
    }
    /// Who a name, or part of one, could be: the likeliest first.
    fn people(&self, name: &str) -> Vec<Person>;
    /// Who an answer to this goes to.
    fn answer_to(&self, _id: &str) -> Vec<Person> {
        Vec::new()
    }
    /// Sends it, and says what became of it: "It goes in 10 seconds."
    fn send(&self, letter: Letter, done: Done<String>);
    /// Puts it in the room's own composer instead, to finish by hand.
    fn edit(&self, letter: Letter);
}

/// A source with its room's name.
#[derive(Clone, Copy)]
pub struct Known {
    pub id: &'static str,
    pub name: &'static str,
    pub source: &'static dyn Source,
}

/// Every room here that knows something, in the catalogue's order, and Saved.
pub fn sources() -> Vec<Known> {
    let mut out: Vec<Known> = shell::all()
        .into_iter()
        .filter_map(|m| Some((catalogue::choice(m.info().id)?, m.knows()?)))
        .map(|(c, source)| Known { id: c.id, name: c.name, source })
        .collect();
    out.push(Known { id: "saved", name: "Saved", source: &saved::Saved });
    out
}

// ── words ───────────────────────────────────────────────────────────────────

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

fn cjk(c: char) -> bool {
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
fn at(text: &str, word: &str) -> Option<usize> {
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

/// The best first, the later of two that fit as well; no more than asked for.
pub fn ranked(mut all: Vec<Found>, ask: &Ask) -> Vec<Found> {
    all.retain(|f| f.score > 0.0 && (ask.since == 0 || f.at == 0 || f.at >= ask.since));
    all.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.at.cmp(&a.at)));
    all.truncate(ask.most);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(q: &str) -> Vec<String> {
        terms(q)
    }

    #[test]
    fn a_question_leaves_the_words_that_tell() {
        assert_eq!(t("When does my flight to Lisbon leave?"), ["flight", "lisbon", "leave"]);
        assert_eq!(t("A que horas é a consulta do Médico?"), ["horas", "consulta", "medico"]);
        assert_eq!(t("anna@example.org's mail"), ["anna@example.org", "mail"]);
        assert_eq!(t("Quand part l'avion ?"), ["part", "avion"]);
        // nothing but small words: they're all there is to go by
        assert_eq!(t("the who"), ["the", "who"]);
        assert_eq!(t("進撃の巨人"), ["進撃の巨人"]);
        assert_eq!(fold("ガラスの仮面"), "ガラスの仮面");
        assert!(t(" ?! ").is_empty());
    }

    #[test]
    fn what_is_in_the_name_fits_best() {
        let w = t("flight Lisbon");
        let both = fit(&w, "Your flight to Lisbon", "TAP", "");
        let one = fit(&w, "Your flight", "TAP", "");
        let below = fit(&w, "Your booking", "TAP", "The flight to Lisbon leaves at 07:40");
        assert!(both > one && one > 0.0 && both > below && below > 0.0);
        assert_eq!(fit(&w, "Dinner", "Anna", "on Friday"), 0.0);
        // the beginning of a word, not its middle
        assert_eq!(fit(&t("art"), "Start", "", ""), 0.0);
        assert!(fit(&t("flights"), "Flight TP1355", "", "") > 0.0);
        assert!(fit(&t("巨人"), "進撃の巨人", "", "") > 0.0);
    }

    #[test]
    fn a_line_is_cut_around_what_was_asked() {
        let text = format!("{} the gate closes at 07:10 for Lisbon {}", "before ".repeat(60), "after ".repeat(60));
        let cut = around(&t("gate Lisbon"), &text, 120);
        assert!(cut.contains("gate closes at 07:10 for Lisbon"), "{cut}");
        assert!(cut.chars().count() <= 122 && cut.starts_with('…') && cut.ends_with('…'));
        assert_eq!(around(&t("gate"), "The gate  is\nopen", 120), "The gate is open");
    }

    #[test]
    fn the_best_come_first_and_old_ones_are_left_out() {
        let f = |id: &str, score, at| Found { id: id.into(), score, at, ..Default::default() };
        let all = vec![f("a", 1.0, 50), f("b", 2.0, 10), f("c", 1.0, 90), f("d", 0.0, 99), f("e", 1.0, 0)];
        let ids = |a: &Ask| ranked(all.clone(), a).into_iter().map(|x| x.id).collect::<Vec<_>>();
        assert_eq!(ids(&Ask { most: 9, ..Default::default() }), ["b", "c", "a", "e"]);
        // one without a time can't be too old
        assert_eq!(ids(&Ask { most: 9, since: 40, ..Default::default() }), ["c", "a", "e"]);
        assert_eq!(ids(&Ask { most: 1, ..Default::default() }), ["b"]);
    }
}
