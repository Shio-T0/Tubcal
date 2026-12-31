//! Hours and days as they're spoken, made into the way they're written: "at half past
//! two", "ten thirty", "the fourteenth of January". Only where it can be nothing else:
//! "two tickets" and "Eleven Madison Park" stay as they are.

use super::quick::{month, unit, weekday};
use crate::ask::sound::number;

const ORDER: [&str; 20] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth", "twentieth"];

/// "fourteenth", "twenty first": which, and how many words it is.
fn ordinal(w: &[String]) -> Option<(i64, usize)> {
    let one = |w: &str| ORDER.iter().position(|o| *o == w).map(|i| i as i64 + 1);
    let first = w.first()?.as_str();
    if first == "thirtieth" {
        return Some((30, 1));
    }
    if let Some((a, b)) = first.split_once('-') {
        return Some((tens(a)? + one(b).filter(|n| *n < 10)?, 1));
    }
    if let (Some(t), Some(n)) = (tens(first), w.get(1).and_then(|w| one(w)).filter(|n| *n < 10)) {
        return Some((t + n, 2));
    }
    one(first).map(|n| (n, 1))
}

fn tens(w: &str) -> Option<i64> {
    match w {
        "twenty" => Some(20),
        "thirty" => Some(30),
        _ => None,
    }
}

fn half_day(w: &str) -> bool {
    matches!(w, "am" | "pm" | "a.m" | "p.m" | "a.m." | "p.m." | "o'clock" | "oclock")
}

/// A word that can follow an hour, or nothing.
fn ends(w: Option<&String>) -> bool {
    w.is_none_or(|w| {
        half_day(w) || weekday(w).is_some() || matches!(w.as_str(), "-" | "to" | "until" | "till" | "on" | "for" | "in" | "every" | "and" | "tomorrow" | "today" | "tonight" | "this" | "next" | "with" | "at" | "sharp" | "remind")
    })
}

/// A word an hour follows.
fn leads(w: Option<&String>) -> bool {
    w.is_some_and(|w| weekday(w).is_some() || matches!(w.as_str(), "at" | "from" | "to" | "until" | "till" | "around" | "about" | "by" | "before" | "after" | "tomorrow" | "today" | "tonight" | "-"))
}

/// "ten", "ten thirty", "three fifteen": the hour as it's written.
fn hour(w: &[String]) -> Option<(String, usize)> {
    let (h, used) = number(&w[..1])?;
    if !(1..=12).contains(&h) || w[0].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match number(w.get(used..)?).filter(|(m, _)| (10..60).contains(m)) {
        Some((m, more)) if ends(w.get(used + more)) => Some((format!("{h}:{m:02}"), used + more)),
        _ => Some((h.to_string(), used)),
    }
}

pub fn digits(text: &str) -> String {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| w.to_lowercase().replace('’', "'").trim_matches([',', '?', '!', ';']).to_string()).collect();
    // a name is written with a capital, and so is what begins the line
    let small = |i: usize| i == 0 || raw[i].starts_with(|c: char| !c.is_uppercase());
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let w = &low[i..];
        let before = i.checked_sub(1).and_then(|p| low.get(p));
        let made = (|| {
            if !small(i) {
                return None;
            }
            // "half past two", "a quarter to five", "ten past three"
            let a = usize::from(w[0] == "a" && w.get(1).is_some_and(|x| x == "quarter"));
            let way = w.get(a + 1).map(String::as_str);
            let mins = match w[a].as_str() {
                "half" if way == Some("past") => Some(30),
                "quarter" if matches!(way, Some("past" | "to")) => Some(15),
                _ if way == Some("past") => number(&w[a..a + 1]).map(|n| n.0).filter(|n| (1..60).contains(n)),
                _ => None,
            };
            if let Some(m) = mins
                && let Some((h, _)) = w.get(a + 2..a + 3).and_then(number).filter(|(h, _)| (1..=12).contains(h))
                && ends(w.get(a + 3))
            {
                let (h, m) = if way == Some("to") { (if h == 1 { 12 } else { h - 1 }, 60 - m) } else { (h, m) };
                return Some((format!("{h}:{m:02}"), a + 3));
            }
            // "the fourteenth of january", "january fourteenth", "on the fourteenth"
            if let Some((n, used)) = ordinal(w) {
                let of = w.get(used).is_some_and(|x| x == "of") && w.get(used + 1).is_some_and(|x| month(x).is_some()) || w.get(used).is_some_and(|x| month(x).is_some());
                let after = before.is_some_and(|b| month(b).is_some());
                let on = before.is_some_and(|b| b == "the") && i > 1 && matches!(low[i - 2].as_str(), "on" | "by" | "until" | "from" | "to") && ends(w.get(used));
                if (1..=31).contains(&n) && (of || after || on) {
                    let th = match (n % 10, n / 10) {
                        (_, 1) => "th",
                        (1, _) => "st",
                        (2, _) => "nd",
                        (3, _) => "rd",
                        _ => "th",
                    };
                    return Some((format!("{n}{th}"), used));
                }
            }
            if let Some((n, used)) = number(w).filter(|_| !w[0].bytes().all(|b| b.is_ascii_digit())) {
                // "january twenty five", "fourteen january"
                let day = before.is_some_and(|b| b != "may" && month(b).is_some()) || w.get(used).is_some_and(|x| x != "may" && month(x).is_some());
                // "in twenty five minutes": one word is understood as it is
                let long = used > 1 && w.get(used).is_some_and(|x| unit(x).is_some());
                if day && (1..=31).contains(&n) || long {
                    return Some((n.to_string(), used));
                }
            }
            let (h, used) = hour(w)?;
            // "from nine to five", but "one to one"
            if before.is_some_and(|b| b == "to") && i > 1 && !out[out.len() - 2].starts_with(|c: char| c.is_ascii_digit()) && !w.get(used).is_some_and(|x| half_day(x)) {
                return None;
            }
            let half = w.get(used).is_some_and(|x| half_day(x));
            (half || leads(before) && ends(w.get(used))).then_some((h, used))
        })();
        match made {
            Some((s, used)) => {
                out.push(s);
                i += used;
            }
            None => {
                out.push(raw[i].into());
                i += 1;
            }
        }
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::digits;

    #[test]
    fn hours_and_days_as_they_are_spoken() {
        for (said, written) in [
            ("lunch with Ana for friday at one", "lunch with Ana for friday at 1"),
            ("call the bank tomorrow at ten thirty", "call the bank tomorrow at 10:30"),
            ("tea at half past two", "tea at 2:30"),
            ("tea at a quarter to five on sunday", "tea at 4:45 on sunday"),
            ("dentist tuesday three pm", "dentist tuesday 3 pm"),
            ("from nine to five", "from 9 to 5"),
            ("trip on the fourteenth of January", "trip on the 14th of January"),
            ("rent on the first", "rent on the 1st"),
            ("party January twenty third at eight", "party January 23rd at 8"),
            ("oven in twenty five minutes", "oven in 25 minutes"),
            ("ten past three", "3:10"),
        ] {
            assert_eq!(digits(said), written);
        }
        for same in ["dinner at Eleven Madison Park", "buy two tickets", "the first meeting", "One to one with Rui", "One Piece", "bring it to two people", "in two hours", "second opinion on friday", "table for four at 8pm"] {
            assert_eq!(digits(same), same);
        }
    }
}
