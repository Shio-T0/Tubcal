//! What somebody wants from a catalogue, out of their own words: "the best romance
//! anime of 2023", "films by Akira Kurosawa from the fifties". A room takes the
//! phrases it knows, one by one; if any words are left at the end they're most
//! likely part of a name.

use super::{fold, stem};

/// Words to be used up.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    /// As they were written, and folded.
    left: Vec<(String, String)>,
    /// All of it, and how many words that was.
    said: (String, usize),
}

/// Words that ask, and say nothing of what for.
const ASKING: &str = " a about all an and any are at be did does was were has can could do for from give good great i in is list me my nice of on one ones or out please recommend recommendation recommendations recommended search see show some something that the there these to want watch what which with you ";

const DECADES: [(&str, i32); 12] =
    [("twenties", 1920), ("thirties", 1930), ("forties", 1940), ("fifties", 1950), ("sixties", 1960), ("seventies", 1970), ("eighties", 1980), ("nineties", 1990), ("80s", 1980), ("90s", 1990), ("70s", 1970), ("60s", 1960)];

impl Wish {
    pub fn of(words: &str) -> Wish {
        // "sci-fi" is two words here, and so it is in the phrases
        let left: Vec<(String, String)> = words.split(|c: char| !(c.is_alphanumeric() || c == '\'')).map(|w| w.trim_matches('\'')).filter(|w| !w.is_empty()).map(|w| (w.to_string(), bare(&fold(w)))).collect();
        let said = (words.trim().to_string(), left.len());
        Wish { left, said }
    }

    fn at(&self, phrase: &str) -> Option<(usize, usize)> {
        let p = Wish::of(phrase).left;
        if p.is_empty() || p.len() > self.left.len() {
            return None;
        }
        (0..=self.left.len() - p.len()).find(|i| p.iter().zip(&self.left[*i..]).all(|(a, b)| stem(&a.1) == stem(&b.1))).map(|i| (i, p.len()))
    }

    pub fn has(&self, phrase: &str) -> bool {
        self.at(phrase).is_some()
    }

    /// Uses a phrase up, if it's there.
    pub fn take(&mut self, phrase: &str) -> bool {
        let Some((i, n)) = self.at(phrase) else { return false };
        self.left.drain(i..i + n);
        true
    }

    /// Uses up each of these that's there.
    pub fn any(&mut self, phrases: &[&str]) -> bool {
        phrases.iter().fold(false, |got, p| self.take(p) || got)
    }

    /// What comes after one of these, up to a year or a word that begins something
    /// else: "Akira Kurosawa" after "by".
    pub fn after(&mut self, leads: &[&str], ends: &[&str]) -> Option<String> {
        let (i, n) = leads.iter().find_map(|l| self.at(l))?;
        let to = (i + n..self.left.len()).find(|j| *j > i + n && (ends.contains(&self.left[*j].1.as_str()) || year(&self.left[*j].1).is_some() || decade(&self.left[*j].1).is_some())).unwrap_or(self.left.len());
        // "films of the 1970s" aren't by somebody called "the"
        if self.left[i + n..to].iter().all(|w| ASKING.contains(&format!(" {} ", w.1))) {
            return None;
        }
        let out = self.left[i + n..to].iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ");
        self.left.drain(i..to);
        Some(out)
    }

    /// From one year to another: "2023", "the nineties", "since 2015", "before 1980",
    /// "1990 to 1995", "last year".
    pub fn years(&mut self, this: i32) -> Option<(i32, i32)> {
        for (words, y) in [("this year", this), ("last year", this - 1), ("next year", this + 1)] {
            if self.take(words) {
                return Some((y, y));
            }
        }
        if let Some(i) = self.left.iter().position(|w| decade(&w.1).is_some()) {
            let d = decade(&self.left.remove(i).1)?;
            return Some((d, d + 9));
        }
        let i = self.left.iter().position(|w| year(&w.1).is_some_and(|y| y <= this + 5))?;
        let y = year(&self.left.remove(i).1)?;
        let before = i.checked_sub(1).map(|j| self.left[j].1.clone()).unwrap_or_default();
        // "1990 to 1995", "2010-2015"
        let j = if self.left.get(i).is_some_and(|w| matches!(w.1.as_str(), "to" | "and" | "until")) { i + 1 } else { i };
        if let Some(z) = self.left.get(j).and_then(|w| year(&w.1)).filter(|z| *z >= y) {
            self.left.drain(i..=j);
            self.any(&["between"]);
            return Some((y, z));
        }
        let lead = matches!(before.as_str(), "since" | "after" | "before" | "until" | "till");
        if lead {
            self.left.remove(i - 1);
        }
        Some(match before.as_str() {
            "since" => (y, this + 1),
            "after" => (y + 1, this + 1),
            "before" => (1800, y - 1),
            "until" | "till" => (1800, y),
            _ => (y, y),
        })
    }

    /// What's left, as a name: with the small words in it, that "Night of the Living
    /// Dead" isn't without, and none around it. All of it when no phrase was used.
    pub fn name(&self) -> String {
        if self.left.len() == self.said.1 {
            return self.said.0.clone();
        }
        let asks = |w: &(String, String)| ASKING.contains(&format!(" {} ", w.1));
        let from = self.left.iter().position(|w| !asks(w));
        let to = self.left.iter().rposition(|w| !asks(w));
        match (from, to) {
            (Some(a), Some(b)) => self.left[a..=b].iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" "),
            _ => String::new(),
        }
    }

    /// The words that are left, without those that only ask. Empty: all of it was
    /// understood.
    pub fn rest(&self) -> String {
        self.left.iter().filter(|w| !ASKING.contains(&format!(" {} ", w.1))).map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// The names "Attack on Titan watch order" could have in it, with less and less of
/// what's asked of a name around them: "Attack on Titan". A title with such a word in
/// it comes whole first: "Tokyo Story cast" is "Tokyo Story", then "Tokyo".
pub fn only_names(words: &str) -> Vec<String> {
    const ASKED: &[&str] = &[
        "watch order", "in order", "release date", "release year", "voice actors", "voice actor", "voice cast", "number of episodes", "how many episodes", "episode count", "running time", "how long is", "when did", "who directed", "who made",
        "who wrote", "who voices", "directed by", "episodes", "cast of", "episode", "cast", "characters", "director of", "director", "studio", "runtime", "length", "rating", "score", "plot", "story", "summary", "synopsis", "seasons", "sequel", "soundtrack", "composer", "details", "directed",
        "air date", "next episode", "when does", "subscribers", "filmography", "works", "cost", "awards", "oscars", "win", "won", "music", "english voice", "japanese voice", "voiced by", "voice", "second season", "first season", "third season", "air time", "airs", "finished airing", "still airing", "finished",
    ];
    let mut left = Wish::of(words).left;
    let mut out = Vec::new();
    // the longest first: "next episode" leaves no "next" behind
    let mut asked: Vec<(&str, usize)> = ASKED.iter().map(|a| (*a, Wish::of(a).left.len())).collect();
    asked.sort_by_key(|a| std::cmp::Reverse(a.1));
    while let Some((i, n)) = asked.iter().find_map(|(a, n)| {
        let n = *n;
        // at either end, so that a name stays in one piece
        let at = |left: Vec<(String, String)>| Wish { left, ..Default::default() }.at(a);
        at(left.clone()).filter(|(i, _)| *i == 0).or_else(|| at(left.iter().skip(left.len().saturating_sub(n)).cloned().collect()).map(|_| (left.len() - n, n)))
    }) {
        left.drain(i..i + n);
        // "does Mob Psycho 100 have"
        let around = |w: Option<&(String, String)>| w.is_some_and(|w| matches!(w.1.as_str(), "of" | "is" | "are" | "was" | "were" | "for" | "in" | "from" | "do" | "does" | "did" | "has" | "have" | "had"));
        while around(left.first()) {
            left.remove(0);
        }
        while around(left.last()) {
            left.pop();
        }
        if left.iter().all(|w| ASKING.contains(&format!(" {} ", w.1))) {
            break;
        }
        out.push(left.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" "));
    }
    out
}

/// "Royal Road's": it's Royal Road that's spoken of.
fn bare(w: &str) -> String {
    w.strip_suffix("'s").or(w.strip_suffix("\u{2019}s")).unwrap_or(w).to_string()
}

fn year(w: &str) -> Option<i32> {
    w.parse().ok().filter(|y| w.len() == 4 && (1880..=2100).contains(y))
}

fn decade(w: &str) -> Option<i32> {
    if let Some((_, d)) = DECADES.iter().find(|d| d.0 == w) {
        return Some(*d);
    }
    w.strip_suffix('s').and_then(year).filter(|y| y % 10 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_of_a_name_is_not_in_it() {
        assert_eq!(only_names("Attack on Titan watch order"), ["Attack on Titan"]);
        assert_eq!(only_names("Tokyo Story cast"), ["Tokyo Story", "Tokyo"]);
        assert_eq!(only_names("cast of Tokyo Story")[0], "Tokyo Story");
        assert_eq!(only_names("Attack on Titan Season 2 watch order")[0], "Attack on Titan Season 2");
        assert_eq!(only_names("One Piece next episode air time").last().map(String::as_str), Some("One Piece"));
        assert_eq!(only_names("Monster finished airing"), ["Monster"]);
        assert_eq!(only_names("How many episodes does Mob Psycho 100 have?"), ["Mob Psycho 100"]);
        assert_eq!(only_names("Who directed Rashomon?"), ["Rashomon"]);
        let mut w = Wish::of("Royal Road's Super Supportive");
        assert!(w.take("royal road") && w.name() == "Super Supportive");
        assert_eq!(Wish::of("Howl's Moving Castle").name(), "Howl's Moving Castle");
        assert!(only_names("Perfect Blue").is_empty() && only_names("cast").is_empty());
    }

    #[test]
    fn a_name_keeps_its_small_words() {
        let mut w = Wish::of("the film Night of the Living Dead");
        w.take("the film");
        assert_eq!(w.name(), "Night of the Living Dead");
        assert_eq!(Wish::of("Show Me Love!").name(), "Show Me Love!");
        assert_eq!(only_names("One Piece next episode air date").last().map(String::as_str), Some("One Piece"));
    }

    #[test]
    fn a_name_is_more_than_an_article() {
        assert_eq!(Wish::of("films of the 1970s").after(&["films of"], &[]), None);
        assert_eq!(Wish::of("films of the Coen brothers 1990").after(&["films of"], &[]).as_deref(), Some("the Coen brothers"));
    }

    #[test]
    fn phrases_are_used_up() {
        let mut w = Wish::of("the best sci-fi anime of 2023");
        assert!(w.take("Sci-Fi") && w.take("best") && w.any(&["anime", "show"]) && !w.take("best"));
        assert_eq!(w.years(2026), Some((2023, 2023)));
        assert_eq!(w.rest(), "");
        // "robots" is the tag "Robot", and "Robot" is "robots"
        assert!(Wish::of("giant robots").has("robot") && Wish::of("robot").has("Robots"));
        // a word is a whole word
        assert!(!Wish::of("Bestiarius").has("best"));
        assert_eq!(Wish::of("the Vinland Saga").rest(), "Vinland Saga");
    }

    #[test]
    fn whose_it_is_ends_where_something_else_begins() {
        let ends = ["from", "in", "since", "before"];
        let mut w = Wish::of("films by Akira Kurosawa from the 1950s");
        assert_eq!(w.after(&["directed by", "by"], &ends).as_deref(), Some("Akira Kurosawa"));
        assert_eq!(w.years(2026), Some((1950, 1959)));
        assert!(w.any(&["films"]) && w.rest().is_empty());
        assert_eq!(Wish::of("stand by").after(&["by"], &ends), None);
        assert_eq!(Wish::of("something like Alice in Borderland").after(&["like"], &[]).as_deref(), Some("Alice in Borderland"));
    }

    #[test]
    fn years_in_all_their_ways() {
        let y = |s: &str| Wish::of(s).years(2026);
        assert_eq!(y("horror from the nineties"), Some((1990, 1999)));
        assert_eq!(y("the '80s"), Some((1980, 1989)));
        assert_eq!(y("since 2015"), Some((2015, 2027)));
        assert_eq!(y("before 1980"), Some((1800, 1979)));
        assert_eq!(y("between 1990 and 1995"), Some((1990, 1995)));
        assert_eq!(y("2010-2015"), Some((2010, 2015)));
        assert_eq!(y("last year"), Some((2025, 2025)));
        // not years
        assert_eq!(y("86"), None);
        assert_eq!(y("Blade Runner 2049"), None);
        let mut w = Wish::of("between 1990 and 1995");
        w.years(2026);
        assert_eq!(w.rest(), "");
    }
}
