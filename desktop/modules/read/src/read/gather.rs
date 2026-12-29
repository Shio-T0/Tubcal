//! The room's own rules, apart from the window: what a chapter is called, where
//! reading starts, what can't be read here and where else a title is. The phone's
//! Read room (android/native/read) works by the same ones.

use super::model::{self, Book, Card, Chapter, Kind};
use super::{anilist, source, store};
use crate::fmt;

pub const SHELVES: [(&str, &str); 6] = [("CURRENT", "Reading"), ("PLANNING", "Planning"), ("COMPLETED", "Finished"), ("PAUSED", "Paused"), ("DROPPED", "Dropped"), ("REPEATING", "Rereading")];

pub fn chapter_word(kind: Kind) -> &'static str {
    if kind == Kind::Webtoon { "Episode" } else { "Chapter" }
}

pub fn number_text(n: f64) -> String {
    if n <= 0.0 {
        String::new()
    } else if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// "Chapter 12", or the chapter's own title when it has no number.
pub fn chapter_name(kind: Kind, number: f64, title: &str) -> String {
    let t = title.trim();
    let lower = t.to_lowercase();
    // a title that names itself ("Chapter 12", "[Season 1] Ep. 0", "第一話",
    // "1. Good Morning Brother") stays as it is
    let says_so = ["chapter", "episode", "ep.", "ch."].iter().any(|w| lower.contains(w)) || t.starts_with('#') || t.starts_with('第');
    if says_so || (number > 0.0 && model::number_in(t) == number) {
        return t.to_string();
    }
    match number_text(number) {
        n if n.is_empty() => t.to_string(),
        n if t.is_empty() => format!("{} {n}", chapter_word(kind)),
        n => format!("{} {n}: {t}", chapter_word(kind)),
    }
}

pub fn place_note(k: &store::Kept) -> String {
    let Some(p) = &k.place else {
        return if k.fresh > 0 { String::new() } else { "Not started".into() };
    };
    let how = if k.read.contains(&p.chapter) || p.pages == 0 && p.fraction >= 0.98 {
        "finished".to_string()
    } else if p.pages > 0 {
        format!("page {} of {}", p.page + 1, p.pages)
    } else if p.fraction > 0.02 {
        format!("{}% through", (p.fraction * 100.0).round() as i32)
    } else {
        String::new()
    };
    // a book in one piece has no chapters to name
    if k.chapters == 1 {
        return match how.chars().next() {
            Some(c) => format!("{}{}", c.to_uppercase(), &how[c.len_utf8()..]),
            None => "Just started".into(),
        };
    }
    let name = chapter_name(k.kind, p.number, if p.number > 0.0 { "" } else { &p.title });
    if how.is_empty() { name } else { format!("{name} · {how}") }
}

/// The book a title on AniList is: a site's (by AniList's links, or as
/// matched before), else the title itself.
pub fn book_key_for(m: &anilist::Media) -> String {
    store::read(|s| s.book_for(m.id)).or_else(|| m.book_key()).unwrap_or_else(|| format!("anilist:{}", m.id))
}

/// AniList's descriptions carry a little HTML (`<br>`, `<i>`).
pub fn clean_description(s: &str) -> String {
    let s = s.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n");
    let mut out = String::with_capacity(s.len());
    let mut tag = false;
    for c in s.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    let out = out.replace("&quot;", "\"").replace("&amp;", "&").replace("&#039;", "'").replace("&lt;", "<").replace("&gt;", ">");
    let mut lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

/// A summary up to the first line that's only a row of `*`, `-`, `=` or `~`:
/// what follows is usually the author's notices (a store link, a schedule).
pub fn story_part(s: &str) -> &str {
    let mut at = 0;
    for line in s.split_inclusive('\n') {
        let t = line.trim();
        let rule = t.chars().count() >= 5 && t.chars().all(|c| matches!(c, '*' | '-' | '=' | '~' | '_' | '＊' | '―' | '－' | '◇' | '◆'));
        if rule && at >= 200 {
            return s[..at].trim_end();
        }
        at += line.len();
    }
    s
}

/// What can't be read here, in a sentence. MANGA Plus lists only the
/// chapters it has free (and a few locked ones), so what's missing is the gap
/// in the numbers.
pub fn locked_words(b: &Book) -> String {
    let locked = b.chapters.iter().filter(|c| c.locked).count();
    if b.key.starts_with("mplus:") {
        let mut open: Vec<i64> = b.open_chapters().map(|c| c.number.floor() as i64).filter(|n| *n > 0).collect();
        open.sort_unstable();
        open.dedup();
        let gap = open.windows(2).map(|w| (w[0], w[1])).max_by_key(|(a, b)| b - a).filter(|(a, b)| b - a > 1);
        return match gap {
            Some((a, b)) if b - a == 2 => format!("Chapter {} isn't free on MANGA Plus. It keeps the first chapters and the latest three free to read; the rest need its paid membership.", a + 1),
            Some((a, b)) => format!("Chapters {} to {} aren't free on MANGA Plus. It keeps the first chapters and the latest three free to read; the rest need its paid membership.", a + 1, b - 1),
            None if locked > 0 => format!("{} aren't free on MANGA Plus. They need its paid membership.", fmt::plural_of(locked, "chapter", "chapters")),
            None => String::new(),
        };
    }
    match locked {
        0 => String::new(),
        n => format!("{} {} kept for the author's supporters for now.", fmt::plural_of(n, "chapter", "chapters"), if n == 1 { "is" } else { "are" }),
    }
}

/// At most `n` characters, cut at a word.
pub fn clip_words(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    let cut: String = s.chars().take(n).collect();
    let at = cut.rfind(char::is_whitespace).filter(|i| *i > n / 2).unwrap_or(cut.len());
    format!("{}…", cut[..at].trim_end_matches(|c: char| c.is_whitespace() || c == ',' || c == ';'))
}

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n - 1).collect::<String>().trim_end()) }
}

/// Where reading a book starts: the chapter you stopped in (if you hadn't
/// finished it), else the first unread one after it, else the first. `true`
/// when everything's been read.
pub fn start_point<'a>(b: &'a Book, kept: Option<&store::Kept>) -> Option<(&'a Chapter, bool)> {
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let first = *open.first()?;
    let Some(k) = kept else { return Some((first, false)) };
    if let Some(p) = &k.place {
        if let Some(i) = open.iter().position(|c| c.id == p.chapter) {
            if !k.read.contains(&p.chapter) {
                return Some((open[i], false));
            }
            if let Some(c) = open[i + 1..].iter().find(|c| !k.read.contains(&c.id)) {
                return Some((c, false));
            }
        }
    }
    match open.iter().find(|c| !k.read.contains(&c.id)) {
        Some(c) => Some((c, false)),
        None => Some((first, true)),
    }
}

/// Pages shown together: the first alone (the cover), then two by two; a
/// wide page (a spread printed as one) alone.
pub fn group_pages(pages: &[model::Page], spread: bool) -> Vec<(usize, Option<usize>)> {
    let wide = |i: usize| pages.get(i).is_some_and(|p| p.w > p.h && p.w > 0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        if !spread || i == 0 || wide(i) || i + 1 >= pages.len() || wide(i + 1) {
            out.push((i, None));
            i += 1;
        } else {
            out.push((i, Some(i + 1)));
            i += 2;
        }
    }
    out
}

/// Which sites to ask for an AniList title, and under which name.
pub fn asks(m: &anilist::Media) -> Vec<(&'static str, String)> {
    let mut asks: Vec<(&'static str, String)> = Vec::new();
    if m.kind() == Kind::Novel {
        if let Some(t) = anilist::japanese_title(m) {
            asks.push(("narou", t.clone()));
            asks.push(("kakuyomu", t));
        }
        asks.push(("rr", m.title.clone()));
    } else {
        asks.push(("mplus", m.title.clone()));
        asks.push(("webtoon", m.title.clone()));
    }
    asks
}

/// Where AniList says it's published or sold, each once.
pub fn sold(m: &anilist::Media) -> String {
    let mut on: Vec<&str> = Vec::new();
    for l in &m.links {
        let s = l.site.trim();
        if !s.is_empty() && !matches!(s, "Official Site" | "Twitter" | "X" | "Instagram" | "Facebook" | "YouTube") && !on.contains(&s) {
            on.push(s);
        }
    }
    if on.is_empty() { String::new() } else { format!("AniList lists it on {}.", on.join(", ")) }
}

/// Where an AniList title can be read: the sites searched by its names.
pub fn elsewhere(m: &anilist::Media, asks: Vec<(&'static str, String)>) -> Vec<Card> {
    let names = m.names();
    let mut out: Vec<Card> = Vec::new();
    if let Some(k) = m.book_key() {
        if let Ok(b) = source::book(&k, 6 * 3600) {
            out.push(Card::from(&b));
        }
    }
    for (src, q) in asks {
        if let Ok(cards) = source::search(src, &q) {
            for c in cards {
                if names.iter().any(|n| anilist::same_name(n, &c.title)) && !out.iter().any(|x| x.key == c.key) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Books as their sites have them now, put in the store. How many chapters are new.
pub fn take(res: Vec<(String, Result<Book, String>)>) -> usize {
    let now = fmt::now();
    let mut newly = 0;
    store::change(|s| {
        for (key, b) in res {
            if let (Ok(b), Some(k)) = (b, s.get_mut(&key)) {
                let before = k.fresh;
                k.refresh(&b);
                k.looked = now;
                if k.fresh > before {
                    newly += k.fresh - before;
                }
            }
        }
    });
    newly
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pg(w: u32, h: u32) -> model::Page {
        model::Page { url: String::new(), w, h }
    }

    #[test]
    fn spreads_keep_the_cover_and_wide_pages_alone() {
        let pages = vec![pg(800, 1200), pg(800, 1200), pg(800, 1200), pg(1600, 1200), pg(800, 1200), pg(800, 1200)];
        assert_eq!(group_pages(&pages, true), vec![(0, None), (1, Some(2)), (3, None), (4, Some(5))]);
        assert_eq!(group_pages(&pages, false).len(), 6);
    }

    #[test]
    fn chapter_names() {
        assert_eq!(chapter_name(Kind::Manga, 1201.0, "Chapter 1201: Shuri"), "Chapter 1201: Shuri");
        assert_eq!(chapter_name(Kind::WebNovel, 3.0, "Disconnected."), "Chapter 3: Disconnected.");
        assert_eq!(chapter_name(Kind::Webtoon, 12.0, ""), "Episode 12");
        assert_eq!(chapter_name(Kind::WebNovel, 0.0, "Prologue"), "Prologue");
        assert_eq!(chapter_name(Kind::WebNovel, 1.0, "1. Good Morning Brother"), "1. Good Morning Brother");
        assert_eq!(chapter_name(Kind::Webtoon, 1.0, "[Season 1] Ep. 0"), "[Season 1] Ep. 0");
        let blurb = format!("{}\n\n*************\n\nOn sale now.", "A story. ".repeat(30));
        assert!(story_part(&blurb).ends_with("A story."));
        assert_eq!(story_part("Short.\n*****\nMore."), "Short.\n*****\nMore.");
        assert_eq!(clean_description("A <i>story</i>.<br><br><br>Two &amp; three"), "A story.\n\nTwo & three");
    }

    #[test]
    fn what_manga_plus_keeps() {
        let ch = |n: f64, locked: bool| Chapter { id: n.to_string(), number: n, locked, ..Default::default() };
        let b = Book { key: "mplus:100020".into(), chapters: vec![ch(1.0, false), ch(2.0, false), ch(3.0, false), ch(4.0, true), ch(1198.0, true), ch(1199.0, false), ch(1200.0, false), ch(1201.0, false)], ..Default::default() };
        assert!(locked_words(&b).starts_with("Chapters 4 to 1198 aren't free"));
        let rr = Book { key: "rr:1".into(), chapters: vec![ch(1.0, false), ch(2.0, true)], ..Default::default() };
        assert_eq!(locked_words(&rr), "1 chapter is kept for the author's supporters for now.");
    }

    #[test]
    fn where_reading_starts() {
        let b = Book {
            key: "rr:1".into(),
            chapters: (1..=4).map(|i| Chapter { id: i.to_string(), number: i as f64, locked: i == 2, ..Default::default() }).collect(),
            ..Default::default()
        };
        assert_eq!(start_point(&b, None).map(|(c, _)| c.id.as_str()), Some("1"));
        let mut k = store::Kept::of(&b);
        k.read.insert("1".into());
        k.place = Some(store::Place { chapter: "1".into(), ..Default::default() });
        // 2 is locked: on to 3
        assert_eq!(start_point(&b, Some(&k)).map(|(c, _)| c.id.as_str()), Some("3"));
        k.read.extend(["3".to_string(), "4".to_string()]);
        assert_eq!(start_point(&b, Some(&k)).map(|(c, again)| (c.id.as_str(), again)), Some(("1", true)));
    }
}
