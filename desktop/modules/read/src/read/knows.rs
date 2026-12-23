//! What Read can tell somebody who asks: the books on your desk and where you
//! are in them. Finding a new one asks its site.

use super::*;
use tubcal_core::ask::{Ask, Done, Found, Source, fit, ranked, short};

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

impl Source for Knows {
    fn holds(&self) -> &'static str {
        "the manga, webtoons and novels on their desk, and where they stopped reading"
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
    fn read(&self, id: &str, done: Done<String>) {
        let id = id.to_string();
        let mine = store::read(|s| s.books.iter().find(|k| k.key == id).map(|k| format!("Where you are: {}", stands(k))));
        pool::interactive(
            move || {
                let b = source::book(&id, 86400)?;
                let mut out = format!("{} by {} ({}, {})\n{}", b.title, if b.author.is_empty() { "an author not named" } else { &b.author }, site(&b.key), b.status, b.summary);
                if let Some(m) = mine {
                    out.push_str(&format!("\n\n{m}"));
                }
                Ok(out)
            },
            done,
        );
    }
    fn open(&self, id: &str) -> Result<(), String> {
        nav::go(&format!("book:{id}"));
        Ok(())
    }
    /// Reads on from where you stopped.
    fn play(&self, id: &str) -> Result<(), String> {
        match store::read(|s| s.books.iter().find(|k| k.key == id).and_then(|k| k.place.as_ref().map(|p| p.chapter.clone()))) {
            Some(chapter) if !chapter.is_empty() => open_reader(id, &chapter),
            _ => nav::go(&format!("book:{id}")),
        }
        Ok(())
    }
    fn site(&self) -> Option<&'static str> {
        Some("MANGA Plus, WEBTOON, Royal Road, Archive of Our Own, Syosetu and Kakuyomu")
    }
    fn look_up(&self, ask: Ask, done: Done<Vec<Found>>) {
        let p = prefs();
        let sites: Vec<&'static str> = source::SOURCES.iter().map(|s| s.id).filter(|s| on(&p, s)).collect();
        pool::interactive(
            move || {
                let q = ask.words.join(" ");
                // every site at once: the slowest would hold up the rest
                let asked: Vec<Result<Vec<Card>, String>> = std::thread::scope(|sc| {
                    let all: Vec<_> = sites.iter().map(|s| sc.spawn(|| source::search(s, &q))).collect();
                    all.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("It stopped.".into()))).collect()
                });
                let mut out: Vec<Found> = Vec::new();
                for c in asked.iter().flatten().flatten() {
                    out.push(Found {
                        id: c.key.clone(),
                        title: short(&c.title, 120),
                        from: site(&c.key).into(),
                        score: fit(&ask.words, &c.title, "", ""),
                        ..Default::default()
                    });
                }
                if out.is_empty()
                    && let Some(Err(e)) = asked.into_iter().find(Result::is_err)
                {
                    return Err(e);
                }
                Ok(ranked(out, &ask))
            },
            done,
        );
    }
}
