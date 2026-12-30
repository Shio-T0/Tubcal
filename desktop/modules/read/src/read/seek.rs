//! Which of your sources have a title: each is asked for it by its names, all at the same
//! time, and what goes by the same name (and isn't somebody else's) is an offer. The best
//! one is read, the others are in the menu. What was found is kept, so a title's page has
//! its chapters straight away the next time.

use super::anilist::{self, squash};
use super::model::{Card, mostly_cjk};
use super::sumidoku::{self, Shop};
use super::{cache, store};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// A title as the sources are asked for it.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Wanted {
    pub id: i64,
    pub names: Vec<String>,
    pub authors: Vec<String>,
    /// Names of the titles that belong to it: a part two isn't the first part.
    #[serde(default)]
    pub others: Vec<String>,
}

impl Wanted {
    pub fn of(m: &anilist::Media) -> Wanted {
        let own: Vec<String> = m.names().iter().map(|n| squash(n)).collect();
        let near = m.relations.iter().filter(|r| r.media.what == "MANGA" && r.media.format.as_deref() != Some("NOVEL"));
        Wanted {
            id: m.id,
            names: m.names(),
            authors: m.makers().iter().flat_map(|p| [p.name.clone(), p.native.clone()]).flatten().filter(|n| !n.is_empty()).collect(),
            others: near.flat_map(|r| r.media.names()).map(|n| squash(&n)).filter(|n| !own.contains(n)).collect(),
        }
    }
}

/// A source's book that's the title.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// `sumi:<tag>-<id>`.
    pub from: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub cover: String,
    pub source: String,
    pub source_id: i64,
    /// The chapters that can be read, and the last one's number.
    pub chapters: usize,
    pub latest: f64,
    pub lang: String,
    /// How surely it's the title (`fits`).
    pub fit: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Sought {
    pub at: i64,
    /// The best first.
    pub offers: Vec<Offer>,
    /// The sources asked.
    pub asked: Vec<i64>,
    /// The ones that didn't answer, by name.
    pub silent: Vec<String>,
}

const HOUR: i64 = cache::HOUR;
/// How long the sources have, and how long the others have once one has it for sure.
const PATIENCE: Duration = Duration::from_secs(20);
const GRACE: Duration = Duration::from_secs(4);

// ── is it the same one? ─────────────────────────────────────────────────────

/// The marks a subtitle or a remark in brackets begins with.
const MARKS: [&str; 11] = [":", "：", "(", "（", "[", "【", "~", "〜", "～", " - ", " – "];

/// A name without what comes after it, when what comes after is more than a mark of a
/// sequel ("Tokyo Ghoul:re" isn't "Tokyo Ghoul").
fn head(s: &str) -> Option<String> {
    let at = MARKS.iter().filter_map(|m| s.find(m)).filter(|i| *i > 0).min()?;
    let (a, b) = (squash(&s[..at]), squash(&s[at..]));
    (a.chars().count() >= if mostly_cjk(&s[..at]) { 2 } else { 4 } && b.chars().count() >= 6).then_some(a)
}

/// The same name with a remark in brackets behind it: "One Piece (Official Colored)".
fn bare(s: &str) -> Option<String> {
    let at = ["(", "（", "[", "【"].iter().filter_map(|m| s.find(m)).filter(|i| *i > 0).min()?;
    Some(squash(&s[..at])).filter(|a| a.chars().count() >= 2)
}

/// Whether two lists of people have somebody in common; None when that can't be said.
fn same_people(a: &[String], b: &str) -> Option<bool> {
    let words = |s: &str| -> HashSet<String> { s.split(|c: char| !c.is_alphanumeric()).map(squash).filter(|w| w.chars().count() >= if mostly_cjk(w) { 2 } else { 3 }).collect() };
    let theirs = words(b);
    if theirs.is_empty() {
        return None;
    }
    let mine: HashSet<String> = a.iter().flat_map(|n| words(n).into_iter().chain([squash(n)])).collect();
    let joined = squash(b);
    if mine.iter().any(|w| theirs.contains(w) || mostly_cjk(w) && joined.contains(w.as_str())) {
        return Some(true);
    }
    // names in another script say nothing
    let latin = |all: &HashSet<String>| all.iter().any(|w| !mostly_cjk(w));
    (latin(&mine) && latin(&theirs)).then_some(false)
}

/// How surely a source's book is the title: 8 and more by the same name, 5 to 7 by the name
/// without its subtitle or by one of the same name whose author is another; 0 it isn't.
fn fits(w: &Wanted, c: &Card) -> i32 {
    let name = squash(&c.title);
    if name.is_empty() {
        return 0;
    }
    let own: Vec<String> = w.names.iter().map(|n| squash(n)).collect();
    let by_name = if own.contains(&name) {
        8
    } else if w.others.contains(&name) {
        0
    } else if bare(&c.title).is_some_and(|b| own.contains(&b)) || w.names.iter().any(|n| head(n).as_ref() == Some(&name)) {
        6
    } else {
        0
    };
    match (by_name, same_people(&w.authors, &c.author)) {
        (0, _) => 0,
        (n, Some(true)) => n + 1,
        (n, None) => n,
        (n, Some(false)) => if n == 8 { 5 } else { 0 },
    }
}

/// The names to ask a source by, the likeliest first.
fn names_for(w: &Wanted, langs: &[String]) -> Vec<String> {
    let eastern = !langs.is_empty() && langs.iter().all(|l| matches!(l.as_str(), "ja" | "ko" | "zh"));
    let (own, latin): (Vec<&String>, Vec<&String>) = w.names.iter().partition(|n| mostly_cjk(n));
    let latin_first = latin.first().map(|n| n.to_string());
    let short = latin_first.as_ref().and_then(|n| MARKS.iter().filter_map(|m| n.find(m)).filter(|i| *i > 3).min().map(|i| n[..i].trim().to_string()));
    let mut out: Vec<String> = Vec::new();
    let native = own.first().map(|n| n.to_string());
    if eastern {
        out.extend(native.clone());
    }
    out.extend(latin.iter().take(2).map(|n| n.to_string()));
    out.extend(short);
    out.extend(latin.iter().skip(2).take(1).map(|n| n.to_string()));
    if !eastern && langs.len() != 1 {
        out.extend(native);
    }
    let mut seen = HashSet::new();
    out.retain(|n| seen.insert(squash(n)));
    out.truncate(4);
    out
}

/// The best first: surely the title, with something to read, in a language of yours, and
/// the most of it.
fn sort(offers: &mut [Offer], mine: &str) {
    let rank = |o: &Offer| (o.chapters > 0, if o.fit >= 8 { 2 } else { (o.fit >= 6) as i32 }, o.lang == mine || o.lang == "en", o.latest.floor() as i64, o.chapters, o.fit);
    offers.sort_by(|a, b| rank(b).cmp(&rank(a)).then_with(|| a.source.to_lowercase().cmp(&b.source.to_lowercase())));
}

// ── asking ──────────────────────────────────────────────────────────────────

/// One source, asked for the title.
fn ask(w: &Wanted, shop: &Shop) -> Result<Option<Offer>, String> {
    let mut best: Vec<(i32, Card)> = Vec::new();
    let mut said = Err("It wasn't asked.".to_string());
    for name in names_for(w, &shop.langs) {
        match sumidoku::look_in(shop.id, &name, 1) {
            Ok((cards, _)) => {
                said = Ok(());
                for c in cards {
                    let fit = fits(w, &c);
                    if fit > 0 && !best.iter().any(|(_, x)| x.key == c.key) {
                        best.push((fit, c));
                    }
                }
            }
            Err(e) => {
                if said.is_err() {
                    said = Err(e);
                }
                // one that can't answer the first time won't the second
                break;
            }
        }
        if best.iter().any(|(fit, _)| *fit >= 8) {
            break;
        }
    }
    best.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut found: Option<Offer> = None;
    // a list often doesn't say who made a book; its page does
    for (_, c) in best.into_iter().take(3) {
        let b = sumidoku::book(&c.key, HOUR)?;
        // and some pages say less than the list did
        let or = |a: String, b: String| if a.is_empty() || a == sumidoku::UNTITLED { b } else { a };
        let (title, author, cover) = (or(b.title.clone(), c.title), or(b.author.clone(), c.author), or(b.cover.clone(), c.cover));
        let fit = fits(w, &Card { title: title.clone(), author: author.clone(), ..Default::default() });
        let offer = Offer {
            from: b.from.clone(),
            title,
            author,
            cover,
            source: shop.name.clone(),
            source_id: shop.id,
            chapters: b.open_chapters().count(),
            latest: b.open_chapters().map(|c| c.number).fold(0.0, f64::max),
            lang: b.lang.clone(),
            fit,
        };
        let better = found.as_ref().is_none_or(|f| (offer.fit >= 8, offer.chapters) > (f.fit >= 8, f.chapters));
        if fit > 0 && better {
            let sure = fit >= 8 && offer.chapters > 0;
            found = Some(offer);
            if sure {
                break;
            }
        }
    }
    match said {
        Err(e) if found.is_none() => Err(e),
        _ => Ok(found),
    }
}

fn key(id: i64) -> String {
    format!("seek {id}")
}

/// What was found the last time.
pub fn known(id: i64) -> Option<Sought> {
    cache::kept(&key(id)).and_then(|(_, v)| serde_json::from_value(v).ok())
}

fn keep(id: i64, s: &Sought) {
    if let Ok(v) = serde_json::to_value(s) {
        cache::put(&key(id), &v);
    }
}

/// Whether to look again: never looked, other sources than then, or a while ago.
pub fn is_old(s: &Sought, shops: &[Shop]) -> bool {
    let now: HashSet<i64> = shops.iter().map(|s| s.id).collect();
    let then: HashSet<i64> = s.asked.iter().copied().collect();
    let age = crate::fmt::now() - s.at;
    now != then || age > if s.offers.is_empty() || !s.silent.is_empty() { HOUR } else { 3 * cache::DAY }
}

static LATE: Mutex<()> = Mutex::new(());

/// An answer that came after the page was shown: in the menu the next time.
fn late(id: i64, o: Offer) {
    let _one = LATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut s) = known(id) else { return };
    s.silent.retain(|n| *n != o.source);
    s.offers.retain(|x| x.from != o.from);
    s.offers.push(o);
    sort(&mut s.offers, &sumidoku::my_language());
    keep(id, &s);
}

/// Ask every source for the title. Returns as soon as it's surely found and the others had
/// a moment, or when nobody else answers.
pub fn look(w: &Wanted, shops: &[Shop]) -> Sought {
    let w = Arc::new(w.clone());
    let (tx, rx) = mpsc::channel::<(usize, Result<Option<Offer>, String>)>();
    for (i, shop) in shops.iter().cloned().enumerate() {
        let (tx, w) = (tx.clone(), w.clone());
        std::thread::spawn(move || {
            let a = ask(&w, &shop);
            if let Err(mpsc::SendError((_, Ok(Some(o))))) = tx.send((i, a)) {
                late(w.id, o);
            }
        });
    }
    drop(tx);
    let mut until = Instant::now() + PATIENCE;
    let mut waiting: Vec<usize> = (0..shops.len()).collect();
    let mut out = Sought { asked: shops.iter().map(|s| s.id).collect(), ..Default::default() };
    while let Ok((i, a)) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        waiting.retain(|x| *x != i);
        match a {
            Ok(Some(o)) => {
                if o.fit >= 8 && o.chapters > 0 {
                    until = until.min(Instant::now() + GRACE);
                }
                out.offers.push(o);
            }
            Ok(None) => {}
            Err(_) => out.silent.push(shops[i].name.clone()),
        }
    }
    out.silent.extend(waiting.iter().map(|i| shops[*i].name.clone()));
    out.at = crate::fmt::now();
    sort(&mut out.offers, &sumidoku::my_language());
    let _one = LATE.lock().unwrap_or_else(|e| e.into_inner());
    // the sources that found it before and are only slow now stay
    for o in known(w.id).into_iter().flat_map(|s| s.offers) {
        if out.silent.contains(&o.source) && !out.offers.iter().any(|x| x.from == o.from) {
            out.offers.push(o);
        }
    }
    sort(&mut out.offers, &sumidoku::my_language());
    keep(w.id, &out);
    out
}

/// What every source has by another name, for you to choose from: the first few of each.
pub fn by_name(q: &str, shops: &[Shop]) -> (Vec<Offer>, Vec<String>) {
    let (tx, rx) = mpsc::channel();
    for (i, shop) in shops.iter().cloned().enumerate() {
        let (tx, q) = (tx.clone(), q.to_string());
        std::thread::spawn(move || {
            let _ = tx.send((i, sumidoku::look_in(shop.id, &q, 1)));
        });
    }
    drop(tx);
    let until = Instant::now() + PATIENCE;
    let mut all: Vec<Option<Vec<Card>>> = shops.iter().map(|_| None).collect();
    while let Ok((i, a)) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        all[i] = a.ok().map(|x| x.0);
    }
    let silent = shops.iter().zip(&all).filter(|x| x.1.is_none()).map(|x| x.0.name.clone()).collect();
    let q = squash(q);
    let mut out: Vec<Offer> = Vec::new();
    for (shop, cards) in shops.iter().zip(all) {
        for c in cards.into_iter().flatten().take(4) {
            out.push(Offer { fit: squash(&c.title).contains(&q) as i32, from: c.key, title: c.title, author: c.author, cover: c.cover, source: shop.name.clone(), source_id: shop.id, ..Default::default() });
        }
    }
    out.sort_by_key(|o| std::cmp::Reverse(o.fit));
    (out, silent)
}

/// A book chosen by hand: from now on the title is read from it. Its lasting key.
pub fn choose(id: i64, from: &str) -> Result<String, String> {
    let b = sumidoku::book(from, HOUR)?;
    store::change(|s| s.link(id, &b.from));
    let _one = LATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = known(id).unwrap_or_default();
    if !s.offers.iter().any(|o| o.from == b.from) {
        s.offers.push(Offer {
            from: b.from.clone(),
            title: b.title.clone(),
            author: b.author.clone(),
            cover: b.cover.clone(),
            source: b.source.clone(),
            source_id: b.source_id,
            chapters: b.open_chapters().count(),
            latest: b.open_chapters().map(|c| c.number).fold(0.0, f64::max),
            lang: b.lang.clone(),
            fit: 8,
        });
        sort(&mut s.offers, &sumidoku::my_language());
        keep(id, &s);
    }
    Ok(b.from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(names: &[&str], authors: &[&str], others: &[&str]) -> Wanted {
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        Wanted { id: 1, names: own(names), authors: own(authors), others: others.iter().map(|s| squash(s)).collect() }
    }

    fn c(title: &str, author: &str) -> Card {
        Card { title: title.into(), author: author.into(), ..Default::default() }
    }

    #[test]
    fn the_title_and_not_its_neighbours() {
        let frieren = w(&["Frieren: Beyond Journey's End", "Sousou no Frieren", "葬送のフリーレン"], &["Kanehito Yamada", "山田鐘人", "Tsukasa Abe"], &["Frieren: Prelude"]);
        assert_eq!(fits(&frieren, &c("FRIEREN - Beyond Journey’s End", "")), 8);
        assert_eq!(fits(&frieren, &c("Sousou no Frieren", "YAMADA Kanehito, ABE Tsukasa")), 9);
        assert_eq!(fits(&frieren, &c("Frieren", "")), 6);
        assert_eq!(fits(&frieren, &c("葬送のフリーレン", "山田鐘人/アベツカサ")), 9);
        assert_eq!(fits(&frieren, &c("Frieren: Prelude", "Kanehito Yamada")), 0);
        assert_eq!(fits(&frieren, &c("Frieren doujinshi", "")), 0);

        let titan = w(&["Attack on Titan", "Shingeki no Kyojin"], &["Hajime Isayama", "諫山創"], &["Attack on Titan: Before the Fall"]);
        assert_eq!(fits(&titan, &c("Attack on Titan: Before the Fall", "")), 0);
        assert_eq!(fits(&titan, &c("Attack on Titan (Official Colored)", "Isayama Hajime")), 7);
        assert_eq!(fits(&titan, &c("Attack on Titan", "Somebody Else")), 5, "the same name, and another's");
        assert_eq!(fits(&titan, &c("Attack on Titan (Anthology)", "Somebody Else")), 0);

        let ghoul = w(&["Tokyo Ghoul:re"], &["Sui Ishida"], &["Tokyo Ghoul"]);
        assert_eq!(fits(&ghoul, &c("Tokyo Ghoul", "Sui Ishida")), 0);
        assert_eq!(fits(&w(&["Tokyo Ghoul:re"], &[], &[]), &c("Tokyo Ghoul", "")), 0, "also when nobody said there was another part");
    }

    #[test]
    fn what_a_source_is_asked() {
        let f = w(&["Frieren: Beyond Journey's End", "Sousou no Frieren", "葬送のフリーレン", "Frieren at the Funeral"], &[], &[]);
        let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(names_for(&f, &langs(&["en"])), ["Frieren: Beyond Journey's End", "Sousou no Frieren", "Frieren", "Frieren at the Funeral"]);
        assert_eq!(names_for(&f, &langs(&["ja"]))[0], "葬送のフリーレン");
        assert_eq!(names_for(&w(&["Berserk", "BERSERK", "ベルセルク"], &[], &[]), &langs(&["en", "ja"])), ["Berserk", "ベルセルク"]);
    }

    #[test]
    fn the_best_offer_comes_first() {
        let o = |source: &str, fit, chapters, latest, lang: &str| Offer { source: source.into(), fit, chapters, latest, lang: lang.into(), ..Default::default() };
        let mut all = vec![o("Short", 9, 12, 12.0, "en"), o("Empty", 9, 0, 0.0, "en"), o("Spanish", 9, 200, 200.0, "es"), o("Whole", 8, 140, 141.0, "en"), o("Loose", 6, 300, 300.0, "en")];
        sort(&mut all, "en");
        assert_eq!(all.iter().map(|o| o.source.as_str()).collect::<Vec<_>>(), ["Whole", "Short", "Spanish", "Loose", "Empty"]);
    }
}
