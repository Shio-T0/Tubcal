//! The room's own rules, apart from the window: what a chapter is called, where
//! reading starts, what can't be read here and what can be downloaded. The phone's
//! Read room (android/native/read) works by the same ones.

use super::model::{self, Book, Chapter, Kind};
use super::store;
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

/// A chapter's title without the number that's shown beside it: "Chapter 12: Rain" is
/// "Rain", and "Chapter 12" says nothing more.
pub fn bare_title(number: f64, title: &str) -> &str {
    let t = title.trim();
    let word = ["chapter", "episode", "chap.", "ch.", "ep."].iter().find(|w| t.get(..w.len()).is_some_and(|h| h.eq_ignore_ascii_case(w)));
    let Some(word) = word.filter(|_| number > 0.0) else { return t };
    let rest = t[word.len()..].trim_start();
    let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    let (n, after) = rest.split_at(digits);
    let rest = after.trim_start();
    let parted = after.is_empty() || n.ends_with('.') || rest.starts_with([':', '-', '–', '—', '.']);
    match n.trim_end_matches('.').parse::<f64>() {
        Ok(n) if n == number && parted => rest.trim_start_matches([':', '-', '–', '—', '.', ' ']),
        _ => t,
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
        return match k.read.len() {
            _ if k.fresh > 0 => String::new(),
            0 => "Not started".into(),
            // marked by hand, without a place
            n => format!("{n} {}{} read", chapter_word(k.kind).to_lowercase(), if n == 1 { "" } else { "s" }),
        };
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

/// What can't be read here, in a sentence.
pub fn locked_words(b: &Book) -> String {
    match b.chapters.iter().filter(|c| c.locked).count() {
        0 => String::new(),
        n => format!("{} {} locked on the site this comes from.", chapters_of(n), if n == 1 { "is" } else { "are" }),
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

pub fn chapters_of(n: usize) -> String {
    fmt::plural_of(n, "chapter", "chapters")
}

/// Chapters to download, oldest first: the `next` five from where you
/// are, the `unread` ones or `all`, without those it has or can't have.
pub fn downloads_wanted(b: &Book, kept: Option<&store::Kept>, what: &str) -> Vec<String> {
    if b.local {
        return Vec::new();
    }
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let from = if what == "next" { start_point(b, kept).and_then(|(c, _)| open.iter().position(|x| x.id == c.id)).unwrap_or(0) } else { 0 };
    let read = |c: &Chapter| kept.is_some_and(|k| k.read.contains(&c.id));
    open[from..].iter().filter(|c| !b.downloaded.contains(&c.id) && (what == "all" || !read(c))).map(|c| c.id.clone()).take(if what == "next" { 5 } else { usize::MAX }).collect()
}

/// What can be downloaded of a book, in words.
pub fn download_offers(b: &Book, kept: Option<&store::Kept>) -> Vec<(&'static str, String)> {
    if b.local {
        return Vec::new();
    }
    let count = |what: &str| downloads_wanted(b, kept, what).len();
    let (next, unread, all) = (count("next"), count("unread"), count("all"));
    let mut out = Vec::new();
    if next == 5 && unread > 5 {
        out.push(("next", "The next 5 unread".to_string()));
    }
    if unread > 0 {
        out.push(("unread", if unread == 1 { "The unread chapter".into() } else { format!("All {unread} unread") }));
    }
    if all > unread {
        out.push(("all", if unread == 0 { chapters_of(all) } else { format!("All {all}, read ones too") }));
    }
    if !b.downloaded.is_empty() {
        out.push(("delete", format!("Delete the {} downloaded", b.downloaded.len())));
    }
    out
}

pub fn queued_words(n: i64) -> String {
    if n <= 0 { "Those are on their way already".into() } else { format!("Downloading {}", chapters_of(n as usize)) }
}

/// Books as their sources have them now, put in the store. How many chapters are new.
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
                if store::media_of(&key) > 0 {
                    s.link(store::media_of(&key), &b.from);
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
    fn what_was_marked_by_hand_counts_as_started() {
        let mut k = store::Kept { kind: Kind::Manga, ..Default::default() };
        assert_eq!(place_note(&k), "Not started");
        k.read.insert("1".into());
        assert_eq!(place_note(&k), "1 chapter read");
        k.read.insert("2".into());
        k.kind = Kind::Webtoon;
        assert_eq!(place_note(&k), "2 episodes read");
    }

    #[test]
    fn a_title_without_its_number() {
        for (n, title, bare) in [(12.0, "Chapter 12: Rain", "Rain"), (12.0, "Chapter 12", ""), (12.5, "Ch. 12.5 - Tea", "Tea"), (3.0, "Episode 3", ""), (3.0, "Ep. 3. Sand", "Sand"), (12.0, "Chapter 1: Again", "Chapter 1: Again"), (2.0, "Chapter 2 of the war", "Chapter 2 of the war"), (4.0, "第4話", "第4話"), (0.0, "Chapter 0", "Chapter 0"), (7.0, "Chapters end", "Chapters end")] {
            assert_eq!(bare_title(n, title), bare, "{title}");
        }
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
        assert_eq!(chapter_name(Kind::Novel, 3.0, "Disconnected."), "Chapter 3: Disconnected.");
        assert_eq!(chapter_name(Kind::Webtoon, 12.0, ""), "Episode 12");
        assert_eq!(chapter_name(Kind::Novel, 0.0, "Prologue"), "Prologue");
        assert_eq!(chapter_name(Kind::Novel, 1.0, "1. Good Morning Brother"), "1. Good Morning Brother");
        assert_eq!(chapter_name(Kind::Webtoon, 1.0, "[Season 1] Ep. 0"), "[Season 1] Ep. 0");
        let blurb = format!("{}\n\n*************\n\nOn sale now.", "A story. ".repeat(30));
        assert!(story_part(&blurb).ends_with("A story."));
        assert_eq!(story_part("Short.\n*****\nMore."), "Short.\n*****\nMore.");
        assert_eq!(clean_description("A <i>story</i>.<br><br><br>Two &amp; three"), "A story.\n\nTwo & three");
    }

    #[test]
    fn what_can_be_downloaded() {
        let mut b = Book { key: "anilist:1".into(), chapters: (1..=9).map(|i| Chapter { id: i.to_string(), number: i as f64, locked: i == 9, ..Default::default() }).collect(), ..Default::default() };
        assert_eq!(locked_words(&b), "1 chapter is locked on the site this comes from.");
        b.downloaded = ["4".to_string()].into();
        let mut k = store::Kept::of(&b);
        k.read.extend(["1".to_string(), "2".to_string()]);
        k.place = Some(store::Place { chapter: "2".into(), ..Default::default() });
        assert_eq!(downloads_wanted(&b, Some(&k), "next"), ["3", "5", "6", "7", "8"]);
        assert_eq!(downloads_wanted(&b, None, "unread").len(), 7);
        assert_eq!(download_offers(&b, Some(&k)).iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["All 5 unread", "All 7, read ones too", "Delete the 1 downloaded"]);
        b.local = true;
        assert!(download_offers(&b, None).is_empty(), "its files are there already");
    }

    #[test]
    fn where_reading_starts() {
        let b = Book {
            key: "anilist:1".into(),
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
