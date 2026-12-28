//! What News can tell somebody who asks: the stories of your feeds.

use super::*;
use tubcal_core::ask::{Ask, Done, Found, List, Page, Source, Whole, around, fit, short};

pub struct Knows;

fn found(st: &store::Store, s: &store::Story, words: String, score: f32) -> Found {
    Found {
        id: s.id.clone(),
        title: short(&s.title, 140),
        from: st.feed(&s.feed).map(store::Feed::shown).unwrap_or_else(|| host_of(&s.link)),
        at: s.at,
        words,
        note: if st.is_read(&s.id) { "read".into() } else { String::new() },
        score,
    }
}

/// What the feed itself says of a story, without its tags.
fn said(s: &store::Story) -> String {
    let text = if s.html.is_empty() { s.summary.clone() } else { plain(&article::from_feed(s).blocks) };
    if text.trim().is_empty() { s.summary.clone() } else { text }
}

fn plain(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        let line = match b {
            Block::Text { plain, .. } | Block::Quote { plain, .. } => plain.as_str(),
            Block::Head { text, .. } | Block::Code { text } => text.as_str(),
            _ => continue,
        };
        out.push_str(line.trim());
        out.push_str("\n\n");
    }
    out
}

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "published "
    }
    fn holds(&self) -> &'static str {
        "the news: stories from the feeds they follow"
    }
    fn also(&self) -> &'static str {
        "news, story, stories, article, headline, headlines, hacker news"
    }
    fn names(&self) -> Vec<String> {
        let st = store::lock();
        st.feeds.iter().map(store::Feed::shown).chain(st.stories.iter().take(400).map(|s| s.title.clone())).collect()
    }
    fn lists(&self) -> &'static [List] {
        const LISTS: [List; 1] = [List { key: "feeds", name: "the feeds News follows", also: "feeds, feed, papers, sites, sources, follow, following, subscribed, subscribed to, subscriptions" }];
        &LISTS
    }
    fn list(&self, _key: &str, most: usize, done: Done<Whole>) {
        let st = store::lock();
        let all = st.feeds.iter().map(|f| Found { id: format!("feed:{}", f.id), title: f.shown(), words: fmt::plural_of(st.stories.iter().filter(|s| s.feed == f.id && !st.is_read(&s.id)).count(), "unread story", "unread stories"), ..Default::default() }).collect();
        done(Ok(Whole::list("the feeds News follows", all, most)));
    }
    fn trouble(&self) -> Option<String> {
        store::lock().feeds.is_empty().then(|| "News follows no feeds yet.".into())
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        pool::interactive(
            move || {
                let st = store::lock();
                // the names first: taking every story's page apart is the slow part
                let mut hits: Vec<(f32, &store::Story)> = st
                    .stories
                    .iter()
                    .filter(|s| ask.since == 0 || s.at >= ask.since)
                    .map(|s| (fit(&ask.words, &s.title, &st.feed(&s.feed).map(store::Feed::shown).unwrap_or_default(), &format!("{} {}", s.summary, s.html)), s))
                    .filter(|(score, _)| *score > 0.0)
                    .collect();
                hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.at.cmp(&a.1.at)));
                hits.truncate(ask.most);
                Ok(hits.into_iter().map(|(score, s)| found(&st, s, around(&ask.words, &said(s), 240), score)).collect())
            },
            done,
        );
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        pool::interactive(
            move || {
                let st = store::lock();
                let mut new: Vec<&store::Story> = st.stories.iter().filter(|s| s.at >= ask.since && !st.is_read(&s.id)).collect();
                new.sort_by_key(|s| std::cmp::Reverse(s.at));
                // no more than two from one paper, so a busy one doesn't fill it
                let mut per: HashMap<&str, usize> = HashMap::new();
                new.retain(|s| {
                    let n = per.entry(s.feed.as_str()).or_default();
                    *n += 1;
                    *n <= 2
                });
                new.truncate(ask.most);
                Ok(new.into_iter().map(|s| found(&st, s, short(&s.summary, 140), 1.0)).collect())
            },
            done,
        );
    }
    fn read(&self, id: &str, _about: &str, done: Done<Whole>) {
        let id = id.to_string();
        let whole = prefs().whole;
        pool::interactive(
            move || {
                let (s, f) = {
                    let st = store::lock();
                    let s = st.story(&id).cloned().ok_or("That story isn't in the feed any more.")?;
                    let f = st.feed(&s.feed).map(store::Feed::shown).unwrap_or_default();
                    (s, f)
                };
                let text = article::cached(&s.id).map(Ok).unwrap_or_else(|| article::read(&s, whole)).map(|a| plain(&a.blocks)).unwrap_or_else(|_| said(&s));
                Ok(format!("{}\n{}, {}\n\n{}", s.title, f, fmt::date(s.at), text).into())
            },
            done,
        );
    }
    fn pages(&self) -> Vec<Page> {
        let mut all = vec![
            Page::at("News", "front page, home, paper, today's news", "news"),
            Page::at("Latest stories", "latest, latest news, newest stories, all stories, unread", "news-latest"),
        ];
        // each paper by its name
        for f in &store::lock().feeds {
            all.push(Page::at(&f.shown(), "", &format!("feed:{}", f.id)));
        }
        all
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        if id.starts_with("feed:") {
            nav::go(id);
            return Ok(());
        }
        if store::lock().story(id).is_none() {
            return Err("That story isn't in the feed any more.".into());
        }
        super::open(id);
        Ok(())
    }
    fn keep(&self, id: &str) -> Option<Value> {
        item_of(id).filter(|i| i["url"].as_str().is_some_and(|u| !u.is_empty()))
    }
    fn afar(&self, id: &str) -> Option<Value> {
        // a feed's name of its own isn't the same on two computers
        match id.strip_prefix("feed:") {
            Some(f) => store::lock().feed(f).map(|f| json!({ "platform": "news", "title": f.shown(), "url": f.url, "extra": { "kind": "feed" } })),
            None => self.keep(id),
        }
    }
}
