//! What Read can tell somebody who asks: the books on your desk and where you
//! are in them. Finding a new one asks its site.

use super::*;
use tubcal_core::ask::{self, Ask, Done, Found, Page, Source, Whole, Wish, fit, ranked, short, terms};

pub struct Knows;

fn site(key: &str) -> &'static str {
    let id = key.split(':').next().unwrap_or("");
    source::SOURCES.iter().find(|s| s.id == id).map(|s| s.name).unwrap_or("AniList")
}

fn kind_of(k: &store::Kept) -> &'static str {
    match k.kind {
        Kind::Manga => "manga",
        Kind::Webtoon => "webtoon",
        _ => "novel",
    }
}

/// "at chapter 12 of 40, 3 new".
fn stands(k: &store::Kept) -> String {
    let mut out = Vec::new();
    match &k.place {
        _ if k.done => out.push("finished".to_string()),
        Some(p) if !p.title.is_empty() => out.push(format!("at {}", short(&p.title, 60))),
        Some(p) if p.number > 0.0 => out.push(format!("at chapter {}", p.number)),
        _ => out.push("not begun".into()),
    }
    if k.chapters > 0 {
        out.push(format!("{} of {} chapters read", k.read.len().min(k.chapters), k.chapters));
    }
    if k.fresh > 0 {
        out.push(fmt::plural_of(k.fresh, "new chapter", "new chapters"));
    }
    out.join(", ")
}

fn found(k: &store::Kept, words: &[String]) -> Found {
    let kind = kind_of(k);
    Found {
        id: k.key.clone(),
        title: short(&k.title, 120),
        from: [k.author.as_str(), kind, site(&k.key)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        at: k.opened.max(k.added),
        words: stands(k),
        note: if k.fresh > 0 { "new chapters".into() } else { String::new() },
        score: fit(words, &format!("{} {}", k.title, k.native), &format!("{} {kind} book books", k.author), ""),
    }
}

fn sheet(b: &Book, mine: &str, list: bool) -> String {
    let kind = match b.kind {
        Kind::Manga => "manga",
        Kind::Webtoon => "webtoon",
        _ => "novel",
    };
    let mut out = vec![format!("{}, a {kind} by {} on {}. {}.", b.title, if b.author.is_empty() { "an author not named" } else { &b.author }, site(&b.key), if b.status.is_empty() { "Its status isn't given" } else { &b.status }), mine.to_string()];
    if let Some(last) = b.chapters.last() {
        let free = b.open_chapters().count();
        out.push(format!(
            "{}{}. The last one is \"{}\"{}.",
            fmt::plural_of(b.chapters.len(), "chapter", "chapters"),
            if free < b.chapters.len() { format!(", {free} of them free to read here") } else { String::new() },
            short(&last.title, 80),
            if last.at > 0 { format!(", {}", fmt::date(last.at)) } else { String::new() }
        ));
    }
    for (what, text) in [("", b.note.clone()), ("Figures: ", b.stats.clone()), ("Tags: ", b.tags.iter().take(12).cloned().collect::<Vec<_>>().join(", ")), ("", b.summary.clone())] {
        if !text.trim().is_empty() {
            out.push(format!("{what}{text}"));
        }
    }
    if list {
        let from = b.chapters.len().saturating_sub(20);
        let all: Vec<String> = b.chapters[from..].iter().map(|c| format!("{}{}", short(&c.title, 60), if c.locked { " (not free)" } else { "" })).collect();
        out.push(format!("Its last chapters: {}.", all.join("; ")));
    }
    out.join("\n")
}

/// The site that's named, and what's wanted there: "Royal Road's Super Supportive",
/// "the manga Chainsaw Man".
fn asked(words: &str) -> (Option<&'static str>, String) {
    let mut w = Wish::of(words);
    let only = [("royal road", "rr"), ("ao3", "ao3"), ("archive of our own", "ao3"), ("manga plus", "mplus"), ("syosetu", "narou"), ("kakuyomu", "kakuyomu"), ("on webtoon", "webtoon")].iter().find(|(say, _)| w.take(say)).map(|x| x.1);
    w.any(&["stories about", "novels about", "books about", "manga about", "webtoons about", "stories", "novels", "books", "fanfiction", "fanfics", "webtoons"]);
    w.any(&["the manga", "manga", "the webtoon", "webtoon", "light novel", "web novel", "novel", "book"]);
    let q = if w.rest().is_empty() { words.trim().to_string() } else { w.name() };
    (only, q)
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "the manga, webtoons and novels on their desk, and where they stopped reading; and others there are to read"
    }
    fn also(&self) -> &'static str {
        "manga, webtoon, novel, book, chapter, reading, read"
    }
    fn names(&self) -> Vec<String> {
        store::read(|s| s.books.iter().map(|k| k.title.clone()).collect())
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        done(Ok(ranked(store::read(|s| s.books.iter().map(|k| found(k, &ask.words)).collect()), &ask)));
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        // new chapters first, then what was opened last
        let mut all: Vec<Found> = store::read(|s| s.books.iter().filter(|k| !k.done || k.fresh > 0).map(|k| found(k, &[])).collect());
        all.sort_by_key(|f| (f.note.is_empty(), std::cmp::Reverse(f.at)));
        all.truncate(ask.most);
        done(Ok(all));
    }
    fn read(&self, id: &str, about: &str, done: Done<Whole>) {
        let id = id.to_string();
        let mut w = Wish::of(about);
        let list = w.any(&["chapters", "chapter", "contents", "episodes"]);
        let mine = store::read(|s| s.books.iter().find(|k| k.key == id).map(|k| format!("Where the user is: {}", stands(k))));
        pool::interactive(move || Ok(sheet(&source::book(&id, 86400)?, mine.as_deref().unwrap_or("It isn't on the user's desk."), list).into()), done);
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        nav::go(&format!("book:{id}"));
        Ok(())
    }
    fn afar(&self, id: &str) -> Option<Value> {
        id.contains(':').then(|| json!({ "id": saved_id(id), "platform": "read", "extra": { "kind": "book", "key": id } }))
    }
    /// Reads on from where you stopped, or a chapter by its number.
    fn play(&self, id: &str, which: Option<i64>, done: Done<String>) {
        let id = id.to_string();
        let Some(n) = which else {
            let (name, at) = store::read(|s| s.books.iter().find(|k| k.key == id).map(|k| (k.title.clone(), stands(k)))).unwrap_or_default();
            let on = store::read(|s| s.get(&id).is_some_and(|k| k.place.as_ref().is_some_and(|p| !k.read.contains(&p.chapter))));
            resume(&id);
            return done(Ok(if on { format!("{name} is open where they stopped, {at}.") } else { "Its contents are on the screen, to pick a chapter from.".into() }));
        };
        let of = id.clone();
        pool::interactive(
            move || source::book(&of, 86400),
            move |r: Result<Book, String>| {
                done(r.and_then(|b| {
                    let c = b.chapters.iter().find(|c| c.number == n as f64).ok_or_else(|| format!("{} has no chapter {n} here.", b.title))?;
                    if c.locked {
                        return Err(format!("Chapter {n} of {} isn't free to read on {}.", b.title, site(&b.key)));
                    }
                    open_reader(&b.key, &c.id);
                    Ok(format!("Chapter {n} of {} is on the screen.", b.title))
                }))
            },
        );
    }
    fn pages(&self) -> Vec<Page> {
        vec![
            Page::at("Read", "desk, home, books, reading desk, manga, novels", "read"),
            Page::at("Reading list", "list, anilist reading list, manga list", "read-list"),
            Page::with("Find books", "find, search, find something to read, search manga, search novels, browse", "a title", |_, rest| {
                let mut w = Wish::of(rest);
                w.any(&["manga", "novels", "novel", "books", "book", "webtoons", "webtoon"]);
                let q = w.rest();
                nav::go("read-find");
                if !q.is_empty() {
                    r().set_query(ss(&q));
                    search(q);
                }
            }),
        ]
    }
    fn site(&self) -> Option<&'static str> {
        Some("MANGA Plus, WEBTOON, Royal Road, Archive of Our Own, Syosetu and Kakuyomu")
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        let q = asked(name).1;
        self.look_up(
            name,
            Box::new(move |r| {
                done(r.map(|w| {
                    let mut all = w.within;
                    all.iter_mut().for_each(|f| f.score = ask::called(&f.title, &q));
                    all.sort_by(|a, b| b.score.total_cmp(&a.score));
                    all
                }))
            }),
        );
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let (only, q) = asked(words);
        let ask = Ask { words: terms(&q), since: 0, most: 8 };
        let p = prefs();
        let sites: Vec<&'static str> = source::SOURCES.iter().map(|s| s.id).filter(|s| on(&p, s) && only.is_none_or(|o| o == *s)).collect();
        pool::interactive(
            move || {
                // every site at once, and what the slow ones find is left out
                let (tx, rx) = std::sync::mpsc::channel();
                for s in sites.iter().copied() {
                    let (tx, q) = (tx.clone(), q.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send((s, source::search(s, &q)));
                    });
                }
                drop(tx);
                let end = std::time::Instant::now() + std::time::Duration::from_secs(9);
                let mut late = sites.clone();
                let mut out: Vec<Found> = Vec::new();
                let mut trouble = String::new();
                while let Ok((s, res)) = rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now())) {
                    late.retain(|x| *x != s);
                    match res {
                        Ok(all) => out.extend(all.into_iter().map(|c| Found { title: short(&c.title, 120), from: site(&c.key).into(), score: fit(&ask.words, &c.title, "", ""), id: c.key, ..Default::default() })),
                        Err(e) => trouble = e,
                    }
                }
                if out.is_empty() && !(trouble.is_empty() && late.is_empty()) {
                    let names: Vec<&str> = late.iter().filter_map(|s| source::get(s)).map(|s| s.name).collect();
                    return Err(if names.is_empty() { trouble } else { format!("{} didn't answer in time.", names.join(" and ")) });
                }
                Ok(Whole { text: String::new(), within: ranked(out, &ask) })
            },
            done,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_is_told_in_sentences() {
        let ch = |n: f64, at: i64, locked: bool| Chapter { id: n.to_string(), title: format!("Chapter {n}"), number: n, at, locked, ..Default::default() };
        let b = Book { key: "rr:1".into(), kind: Kind::WebNovel, title: "The Kiln".into(), author: "Ada".into(), status: "Ongoing".into(), chapters: vec![ch(1.0, 1_600_000_000, false), ch(2.0, 1_600_100_000, true)], ..Default::default() };
        let t = sheet(&b, "It isn't on the user's desk.", true);
        for part in ["The Kiln, a novel by Ada on Royal Road. Ongoing.", "2 chapters, 1 of them free to read here. The last one is \"Chapter 2\"", "Its last chapters: Chapter 1; Chapter 2 (not free)."] {
            assert!(t.contains(part), "no {part:?} in\n{t}");
        }
    }
}
