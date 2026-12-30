//! What Read can tell somebody who asks: the titles on your desk and where you are in
//! them, and what AniList has of any other. Where it can be read is asked of your sources.

use super::*;
use tubcal_core::ask::{self, Ask, Done, Found, List, Page, Source, Whole, Wish, fit, ranked, short, terms};

pub struct Knows;

/// "at Chapter 12: Rain".
fn place(k: &store::Kept) -> String {
    match &k.place {
        _ if k.done => "finished".into(),
        Some(p) if p.number > 0.0 || !p.title.is_empty() => format!("at {}", short(&chapter_name(k.kind, p.number, &p.title), 60)),
        _ if k.read.is_empty() => "not begun".into(),
        _ => String::new(),
    }
}

/// "at Chapter 12: Rain, 11 of 40 chapters read, 3 new chapters".
fn stands(k: &store::Kept) -> String {
    let mut out = vec![place(k)];
    out.retain(|p| !p.is_empty());
    // "0 of 124 read" beside a place in chapter 3 is taken for not having begun
    match k.read.len().min(k.chapters) {
        _ if k.chapters == 0 => {}
        0 => out.push(format!("{} in all", fmt::plural_of(k.chapters, "chapter", "chapters"))),
        n => out.push(format!("{n} of {} chapters read", k.chapters)),
    }
    if k.fresh > 0 {
        out.push(fmt::plural_of(k.fresh, "new chapter", "new chapters"));
    }
    out.join(", ")
}

fn found(k: &store::Kept, words: &[String]) -> Found {
    let kind = k.kind.key();
    Found {
        id: k.key.clone(),
        title: short(&k.title, 120),
        from: [k.author.as_str(), kind].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        at: k.opened.max(k.added),
        words: stands(k),
        note: if k.fresh > 0 { "new chapters".into() } else { String::new() },
        score: fit(words, &format!("{} {}", k.title, k.native), &format!("{} {kind} book books", k.author), ""),
    }
}

fn offered(m: &anilist::Media, words: &[String]) -> Found {
    let c = m.card();
    Found {
        id: c.key,
        title: short(&c.title, 120),
        from: [c.kind.key(), &c.author].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" by "),
        words: [title::line(m), m.genres.join(", ")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
        score: fit(words, &format!("{} {}", c.title, m.names().join(" ")), &c.author, &m.genres.join(" ")),
        ..Default::default()
    }
}

/// What a title is, by AniList's facts.
fn told(s: &title::Sheet) -> String {
    let mut out = vec![format!("{}{}: {}.", s.title, if s.native.is_empty() || s.native == s.title { String::new() } else { format!(" ({})", s.native) }, [s.over.as_str(), s.status].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "))];
    if !s.makers.is_empty() {
        out.push(format!("By {}.", s.makers.iter().map(|p| if p.role.is_empty() { p.name.clone() } else { format!("{} ({})", p.name, p.role.to_lowercase()) }).collect::<Vec<_>>().join(", ")));
    }
    out.extend(s.facts.iter().map(|f| format!("{}: {}{}.", f.label, f.value, if f.sub.is_empty() { String::new() } else { format!(" ({})", f.sub) })));
    for (what, all) in [("Genres", &s.genres), ("Themes", &s.themes)] {
        if !all.is_empty() {
            out.push(format!("{what}: {}.", all.join(", ")));
        }
    }
    if !s.characters.is_empty() {
        out.push(format!("Characters: {}.", s.characters.iter().take(10).map(|p| p.name.clone()).collect::<Vec<_>>().join(", ")));
    }
    if !s.related.is_empty() {
        out.push(format!("Related: {}.", s.related.iter().take(8).map(|n| format!("{} ({})", n.title, n.relation.to_lowercase())).collect::<Vec<_>>().join(", ")));
    }
    if !s.summary.is_empty() {
        out.push(s.summary.clone());
    }
    out.join("\n")
}

/// Its chapters, from the source it's read from.
fn chapters(b: &Book, list: bool) -> String {
    let Some(last) = b.chapters.last() else { return format!("{} has no chapters of it.", b.source) };
    let open = b.open_chapters().count();
    let mut out = format!(
        "In the source {} it has {}{}. The last one is {}{}.",
        b.source,
        chapters_of(b.chapters.len()),
        if open < b.chapters.len() { format!(", {open} of them open") } else { String::new() },
        chapter_name(b.kind, last.number, &last.title),
        if last.at > 0 { format!(", {}", fmt::date(last.at)) } else { String::new() }
    );
    if list {
        let from = b.chapters.len().saturating_sub(20);
        let all: Vec<String> = b.chapters[from..].iter().map(|c| format!("{}{}", short(&chapter_name(b.kind, c.number, &c.title), 60), if c.locked { " (locked)" } else { "" })).collect();
        out.push_str(&format!("\nIts last chapters: {}.", all.join("; ")));
    }
    out
}

/// Its chapters, unless its source takes so long that what AniList said would be given up with it.
fn soon(key: &str) -> Result<Book, String> {
    let (tell, told) = std::sync::mpsc::channel();
    let key = key.to_string();
    std::thread::spawn(move || tell.send(works::book(&key, cache::DAY)));
    told.recv_timeout(std::time::Duration::from_secs(7)).unwrap_or_else(|_| Err("Its source hasn't answered yet.".into()))
}

/// What's wanted, without the words around it: "the manga Chainsaw Man".
fn asked(words: &str) -> String {
    let mut w = Wish::of(words);
    w.any(&["stories about", "novels about", "books about", "manga about", "webtoons about", "stories", "books", "webtoons"]);
    w.any(&["the manga", "manga", "manhwa", "manhua", "the webtoon", "webtoon", "comic", "book"]);
    if w.rest().is_empty() { words.trim().to_string() } else { w.name() }
}

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "the manga and webtoons on their desk, and where they stopped reading; and everything about any manga: story, who made it, chapters, whether it's finished, characters, scores"
    }
    fn at_once(&self) -> bool {
        true
    }
    fn also(&self) -> &'static str {
        "manga, manhwa, webtoon, comic, book, chapter, reading, read"
    }
    fn names(&self) -> Vec<String> {
        store::read(|s| s.books.iter().map(|k| k.title.clone()).collect())
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 1] = [List { key: "desk", name: "the manga on their desk, the last one opened first", also: "desk, reading, reading desk, manga, manga list, webtoons, begun, not begun, unread, been reading" }];
        &LISTS
    }
    fn list(&self, _key: &str, most: usize, done: Done<Whole>) {
        let mut all: Vec<Found> = store::read(|s| s.books.iter().map(|k| found(k, &[])).collect());
        all.sort_by_key(|f| std::cmp::Reverse(f.at));
        done(Ok(Whole::list(self.lists()[0].name, all, most)));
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
        let mine = store::read(|s| s.get(&id).map(|k| format!("Where the user is: {}.", stands(k))));
        pool::interactive(
            move || {
                let media = store::media_of(&id);
                let mut out = Vec::new();
                if media > 0 {
                    let m = anilist::media(media)?;
                    works::meet(&m);
                    out.push(told(&title::sheet(&m)));
                }
                // the sources are only looked through for what's on the desk, or when it's asked
                let near = list || mine.is_some() || media == 0;
                out.push(mine.unwrap_or_else(|| "It isn't on the user's desk.".into()));
                if near {
                    match soon(&id) {
                        Ok(b) => out.push(chapters(&b, list)),
                        Err(e) if media == 0 => return Err(e),
                        Err(e) => out.push(e),
                    }
                }
                Ok(out.join("\n").into())
            },
            done,
        );
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        nav::go(&format!("book:{id}"));
        Ok(())
    }
    fn afar(&self, id: &str) -> Option<Value> {
        // a file of this computer's isn't on the phone
        (store::media_of(id) > 0).then(|| json!({ "id": saved_id(id), "platform": "read", "extra": { "kind": "book", "key": id } }))
    }
    /// Reads on from where you stopped, or a chapter by its number.
    fn play(&self, id: &str, which: Option<i64>, done: Done<String>) {
        let id = id.to_string();
        let Some(n) = which else {
            let (name, at) = store::read(|s| s.get(&id).map(|k| (k.title.clone(), place(k)))).unwrap_or_default();
            let on = store::read(|s| s.get(&id).is_some_and(|k| k.place.as_ref().is_some_and(|p| !k.read.contains(&p.chapter))));
            resume(&id);
            return done(Ok(if on { format!("{name} is open where they stopped, {at}.") } else { "Its page is on the screen, to pick a chapter from.".into() }));
        };
        let of = id.clone();
        pool::interactive(
            move || works::book(&of, cache::DAY),
            move |r: Result<Book, String>| {
                done(r.and_then(|b| {
                    let c = b.chapters.iter().find(|c| c.number == n as f64).ok_or_else(|| format!("{} has no chapter {n} of {}.", b.source, b.title))?;
                    if c.locked {
                        return Err(format!("Chapter {n} of {} is locked on {}.", b.title, b.source));
                    }
                    reader::open(&b.key, &c.id);
                    Ok(format!("Chapter {n} of {} is on the screen.", b.title))
                }))
            },
        );
    }
    fn pages(&self) -> Vec<Page> {
        vec![
            Page::at("Read", "desk, home, books, reading desk, manga", "read"),
            Page::at("Reading list", "list, anilist reading list, manga list", "read-list"),
            Page::at("Manga downloads", "downloads, downloaded manga, downloaded chapters", "read-downloads"),
            Page::at("Manga sources", "sources, sumidoku, lists of sources", "read-sources"),
            Page::with("Find manga", "find, search, find something to read, search manga, browse", "a title", |_, rest| {
                let mut w = Wish::of(rest);
                w.any(&["manga", "books", "book", "webtoons", "webtoon"]);
                find::open(&w.rest());
            }),
        ]
    }
    fn site(&self) -> Option<&'static str> {
        Some("AniList")
    }
    fn facts(&self) -> &'static str {
        "chapters, volumes, mangaka, serialised, serialized, serialization"
    }
    fn by_name(&self, name: &str, done: Done<Vec<Found>>) {
        let q = asked(name);
        pool::interactive(
            move || {
                let all = anilist::search(&q, None)?;
                works::glimpse(&all);
                let mut out: Vec<Found> = all.iter().map(|m| Found { score: m.names().iter().map(|n| ask::called(n, &q)).fold(0.0, f32::max), ..offered(m, &[]) }).collect();
                out.sort_by(|a, b| b.score.total_cmp(&a.score));
                Ok(out)
            },
            done,
        );
    }
    fn look_up(&self, words: &str, done: Done<Whole>) {
        let q = asked(words);
        pool::interactive(
            move || {
                let ask = Ask { words: terms(&q), since: 0, most: 8 };
                let all = anilist::search(&q, None)?;
                works::glimpse(&all);
                Ok(Whole { text: String::new(), within: ranked(all.iter().map(|m| offered(m, &ask.words)).collect(), &ask) })
            },
            done,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_somebody_is_names_the_chapter_and_its_number() {
        let mut k = store::Kept { chapters: 1130, ..Default::default() };
        assert_eq!(stands(&k), "not begun, 1130 chapters in all");
        k.place = Some(store::Place { chapter: "1".into(), number: 1.0, title: "Rain".into(), ..Default::default() });
        assert_eq!(stands(&k), "at Chapter 1: Rain, 1130 chapters in all");
        k.read.insert("1".into());
        assert_eq!(stands(&k), "at Chapter 1: Rain, 1 of 1130 chapters read");
    }

    #[test]
    fn a_title_is_told_in_sentences() {
        let ch = |n: f64, at: i64, locked: bool| Chapter { id: n.to_string(), number: n, at, locked, ..Default::default() };
        let b = Book { source: "Kiln House".into(), title: "The Kiln".into(), chapters: vec![ch(1.0, 1_600_000_000, false), ch(2.0, 1_600_100_000, true)], ..Default::default() };
        let t = chapters(&b, true);
        for part in ["In the source Kiln House it has 2 chapters, 1 of them open. The last one is Chapter 2, ", "Its last chapters: Chapter 1; Chapter 2 (locked)."] {
            assert!(t.contains(part), "no {part:?} in\n{t}");
        }
    }

    #[test]
    fn the_words_around_a_title_go() {
        for (words, name) in [("the manga Chainsaw Man", "Chainsaw Man"), ("Solo Leveling webtoon", "Solo Leveling"), ("manga", "manga")] {
            assert_eq!(asked(words).to_lowercase(), name.to_lowercase());
        }
    }
}
