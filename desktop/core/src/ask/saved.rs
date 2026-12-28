//! What you saved, for somebody who asks.

use super::{Ask, Done, Found, List, Page, Source, Whole, around, fit, ranked, short};
use crate::api::{Get, api};
use crate::{pool, saved, store};
use serde_json::Value;

pub struct Saved;

fn found(item: &Value, words: &[String]) -> Found {
    let extra = item.at("extra");
    let from = if item.s("source").is_empty() { item.s("author") } else { item.s("source") };
    let about = format!("{} {} {}", item.s("note"), extra.s("description"), item.s("summary"));
    // what kind of thing it is counts too: "the film I saved"
    let kind = saved::kind_word(item);
    Found {
        id: item.s("id").to_string(),
        title: short(item.s("title"), 120),
        from: [kind, from].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        at: item.i("saved_at").unwrap_or(0),
        words: around(words, &about, 180),
        note: if item.i("done_at").unwrap_or(0) > 0 { "done".into() } else { String::new() },
        score: fit(words, item.s("title"), &format!("{kind} {from}"), &about),
    }
}

/// Everything saved, each entry worked on off the interface thread.
fn look(ask: Ask, done: Done<Vec<Found>>) {
    pool::interactive(
        move || {
            let all = api().get("/saved")?;
            let mut out: Vec<Found> = all.list("items").iter().map(|i| found(i, &ask.words)).collect();
            if ask.words.is_empty() {
                out.retain(|f| f.note.is_empty() && (ask.since == 0 || f.at >= ask.since));
                out.sort_by_key(|f| std::cmp::Reverse(f.at));
                out.truncate(ask.most);
                return Ok(out);
            }
            Ok(ranked(out, &ask))
        },
        done,
    );
}

/// The entry itself, then `with` it on the interface thread.
fn entry(id: &str, with: impl FnOnce(Result<Value, String>) + 'static) {
    let id = id.to_string();
    pool::interactive(
        move || {
            let all = api().get("/saved")?;
            all.list("items").iter().find(|i| i.s("id") == id).cloned().ok_or_else(|| "It isn't on Saved any more.".to_string())
        },
        with,
    );
}

impl Source for Saved {
    fn holds(&self) -> &'static str {
        "what they saved for later from any room, with their own notes"
    }
    fn also(&self) -> &'static str {
        "saved, save, bookmark, bookmarked"
    }
    fn dated(&self) -> &'static str {
        "saved "
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        look(ask, done);
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        look(Ask { words: Vec::new(), ..ask }, done);
    }
    fn lists(&self) -> &'static [List] {
        const ALL: List = List { key: "saved", name: "what they saved for later, the last one first", also: "saved, saved things, saved items, saved for later, save, bookmarks, bookmarked" };
        &[ALL]
    }
    fn list(&self, _key: &str, most: usize, done: Done<Whole>) {
        let name = self.lists()[0].name;
        pool::interactive(
            || {
                let all = api().get("/saved")?;
                let mut out: Vec<Found> = all.list("items").iter().map(|i| found(i, &[])).collect();
                // what's done with goes after what isn't
                out.sort_by_key(|f| (!f.note.is_empty(), std::cmp::Reverse(f.at)));
                Ok(out)
            },
            move |r: Result<Vec<Found>, String>| done(r.map(|all| Whole::list(name, all, most))),
        );
    }
    fn read(&self, id: &str, _about: &str, done: Done<Whole>) {
        entry(id, |r| {
            done(r.map(|i| {
                let extra = i.at("extra");
                let mut out = format!("{} ({})", i.s("title"), saved::kind_word(&i));
                for (what, text) in [("From", i.s("source")), ("Your note", i.s("note")), ("About", extra.s("description")), ("", i.s("summary")), ("Address", i.s("url"))] {
                    if !text.trim().is_empty() {
                        out.push_str(&if what.is_empty() { format!("\n{text}") } else { format!("\n{what}: {text}") });
                    }
                }
                out.into()
            }))
        });
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        entry(id, |r| match r {
            Ok(i) => saved::open_item(&i),
            Err(e) => crate::toast::bad(&e),
        });
        Ok(())
    }
    fn pages(&self) -> Vec<Page> {
        vec![Page::at("Saved", "saved things, saved items, bookmarks, for later", "saved")]
    }
    fn keep(&self, id: &str) -> Option<Value> {
        store::item(id)
    }
}
