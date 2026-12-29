//! What Chat can tell somebody who asks: what was said in your conversations,
//! as far as it's kept on this computer. And it writes to them.

use super::*;
use crate::matrix::kept::{self, Said};
use crate::matrix::rooms::Card;
use tubcal_core::ask::{Ask, Done, Found, Letter, Page, Person, Source, Whole, Writer, around, fit, fold, short, terms};
use std::collections::HashMap;
use tubcal_core::post::Carrier;

pub struct Knows;

/// "account|room" and, for one message, "␟event".
fn id_of(s: &Said) -> String {
    format!("{}\u{1f}{}", list::key(&s.account, &s.room), s.event)
}

fn parts(id: &str) -> Option<(String, String, Option<String>)> {
    let (talk, event) = match id.split_once('\u{1f}') {
        Some((t, e)) => (t, Some(e.to_string())),
        None => (id, None),
    };
    list::split(talk).map(|(a, r)| (a, r, event))
}

/// The conversations you're in, the latest first.
fn talks() -> Vec<Card> {
    let mut all: Vec<Card> = list::cards().into_iter().filter(|c| c.invite.is_none() && c.moved.is_none()).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    all
}

fn place(c: &Card) -> String {
    if c.direct { format!("your chat with {}", c.name) } else { c.name.clone() }
}

fn of_card(c: &Card) -> Found {
    Found {
        id: list::key(&c.account, &c.id),
        title: place(c),
        from: if c.mine { "you".into() } else { c.who.clone() },
        at: c.at,
        words: short(&c.words, 200),
        note: match (c.unread, c.mentions) {
            (0, _) => String::new(),
            (n, 0) => format!("{n} unread"),
            (n, _) => format!("{n} unread, you're named"),
        },
        score: 1.0,
    }
}

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "sent "
    }
    fn holds(&self) -> &'static str {
        "their chats on Matrix: what friends and groups wrote"
    }
    fn private(&self) -> bool {
        true
    }
    fn also(&self) -> &'static str {
        "chat, message, conversation, dm, talk to, talked to, talk with, talked with"
    }
    fn latest_whole(&self) -> bool {
        true
    }
    fn names(&self) -> Vec<String> {
        talks().into_iter().map(|c| c.name).collect()
    }
    fn trouble(&self) -> Option<String> {
        letters::Us.trouble()
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        let talks = talks();
        let names: HashMap<String, String> = talks.iter().map(|c| (list::key(&c.account, &c.id), place(c))).collect();
        // a conversation that's asked for by name counts, whatever was said there
        let mut named: Vec<Found> = talks
            .iter()
            .filter_map(|c| {
                let score = fit(&ask.words, &c.name, "", &c.topic);
                (score > 0.0).then(|| Found { score, ..of_card(c) })
            })
            .collect();
        named.sort_by(|a, b| b.score.total_cmp(&a.score));
        named.truncate(2);
        let rooms = talks.into_iter().map(|c| (c.account, c.id, c.name)).collect();
        engine::ask(kept::search(rooms, ask.words.clone(), ask.since, ask.most * 2), move |said| {
            let mut out: Vec<Found> = said
                .iter()
                .map(|s| Found {
                    id: id_of(s),
                    title: names.get(&list::key(&s.account, &s.room)).cloned().unwrap_or_default(),
                    from: if s.mine { "you".into() } else { s.who.clone() },
                    at: s.at,
                    words: around(&ask.words, &s.words, 240),
                    note: String::new(),
                    score: s.score,
                })
                .collect();
            out.extend(named);
            done(Ok(tubcal_core::ask::ranked(out, &ask)));
        });
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        let mut all: Vec<Card> = talks().into_iter().filter(|c| c.at >= ask.since).collect();
        // what names you, what's unread, then the rest; a muted room isn't news
        all.sort_by_key(|c| (c.mentions == 0, c.rings == 0, c.unread == 0, std::cmp::Reverse(c.at)));
        done(Ok(all.iter().take(ask.most).map(of_card).collect()));
    }
    fn read(&self, id: &str, _about: &str, done: Done<Whole>) {
        let Some((account, room, event)) = parts(id) else { return done(Err("That isn't a conversation.".into())) };
        let name = talks().iter().find(|c| c.account == account && c.id == room).map(place).unwrap_or_default();
        engine::ask(kept::stretch(account, room, event, 24), move |r| {
            done(r.map(|all| {
                let mut out = name;
                let mut day = String::new();
                for s in all {
                    let d = fmt::date(s.at);
                    if d != day {
                        out.push_str(&format!("\n\n{d}"));
                        day = d;
                    }
                    out.push_str(&format!("\n{} {}: {}", fmt::clock_at(s.at), if s.mine { "you" } else { &s.who }, s.words));
                }
                out.into()
            }))
        });
    }
    fn pages(&self) -> Vec<Page> {
        vec![Page::at("Chat", "chats, messages, conversations, home", "chat")]
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        let (account, room, _) = parts(id).ok_or("That isn't a conversation.")?;
        nav::go(&format!("chat:{}", list::key(&account, &room)));
        Ok(())
    }
    fn afar(&self, id: &str) -> Option<serde_json::Value> {
        let (account, room, event) = parts(id)?;
        let to = event.map_or(room.clone(), |e| format!("{room}/{e}"));
        Some(serde_json::json!({ "platform": "chat", "url": format!("https://matrix.to/#/{to}"), "extra": { "kind": "chat", "account": account } }))
    }
    fn writer(&self) -> Option<&'static dyn Writer> {
        self.trouble().is_none().then_some(&Knows as &'static dyn Writer)
    }
}

fn person(c: &Card) -> Person {
    Person { to: list::key(&c.account, &c.id), name: c.name.clone(), note: if c.direct { c.other.clone().unwrap_or_default() } else { fmt::plural_of(c.joined as usize, "person", "people") } }
}

impl Writer for Knows {
    fn what(&self) -> &'static str {
        "chat message"
    }
    fn people(&self, name: &str) -> Vec<Person> {
        let words = terms(name);
        let whole = fold(name);
        // people before groups, the ones you talk to most lately first
        let mut all: Vec<(bool, bool, Card)> = talks().into_iter().filter(|c| fit(&words, &c.name, c.other.as_deref().unwrap_or(""), "") > 0.0).map(|c| (fold(&c.name) != whole, !c.direct, c)).collect();
        all.sort_by_key(|(other, group, c)| (*other, *group, std::cmp::Reverse(c.at)));
        all.iter().take(6).map(|(_, _, c)| person(c)).collect()
    }
    fn answer_to(&self, id: &str) -> Vec<Person> {
        let Some((account, room, _)) = parts(id) else { return vec![] };
        talks().iter().filter(|c| c.account == account && c.id == room).map(person).collect()
    }
    fn send(&self, l: Letter, done: Done<String>) {
        let Some((account, room)) = l.to.first().and_then(|p| list::split(&p.to)).filter(|_| l.to.len() == 1) else {
            return done(Err("A message goes to one conversation.".into()));
        };
        engine::ask(kept::write(account, room, l.words), |r| done(r.map(|_| "It's sent.".into())));
    }
    fn edit(&self, l: Letter) {
        if let Some(p) = l.to.first() {
            write::put_by(&p.to, &l.words);
            nav::go(&format!("chat:{}", p.to));
        }
    }
}
