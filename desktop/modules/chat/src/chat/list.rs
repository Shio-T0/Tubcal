//! The list of conversations, and the spaces beside it.

use super::*;
use crate::matrix::rooms::{Card, Going, Ring, Space};
use crate::matrix::{engine, find, media};
use crate::{Chat, ChatRow, ChatSpace};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
struct List {
    cards: BTreeMap<String, Vec<Card>>,
    spaces: BTreeMap<String, Vec<Space>>,
    /// How many rows are on the page.
    shown: usize,
}

const FIRST: usize = 60;

thread_local! {
    static LIST: RefCell<List> = RefCell::new(List { shown: FIRST, ..Default::default() });
    static ROWS: Rc<VecModel<ChatRow>> = Rc::new(VecModel::default());
    static ASKS: Rc<VecModel<ChatRow>> = Rc::new(VecModel::default());
    static SPACES: Rc<VecModel<ChatSpace>> = Rc::new(VecModel::default());
}

pub fn key(account: &str, room: &str) -> String {
    format!("{account}|{room}")
}

pub fn split(key: &str) -> Option<(String, String)> {
    let (a, r) = key.split_once('|')?;
    Some((a.to_string(), r.to_string()))
}

pub fn card(key: &str) -> Option<Card> {
    let (a, r) = split(key)?;
    LIST.with(|l| l.borrow().cards.get(&a)?.iter().find(|c| c.id == r).cloned())
}

/// Every card, for finding somebody you already talk to.
pub fn cards() -> Vec<Card> {
    LIST.with(|l| l.borrow().cards.values().flatten().cloned().collect())
}

pub fn came(account: String, cards: Vec<Card>) {
    LIST.with(|l| l.borrow_mut().cards.insert(account, cards));
    rebuild();
    talk::card_changed();
}

pub fn spaces_came(account: String, spaces: Vec<Space>) {
    LIST.with(|l| l.borrow_mut().spaces.insert(account, spaces));
    rebuild();
}

/// Forgets accounts that aren't here any more.
pub fn only(accounts: &[String]) {
    LIST.with(|l| {
        let mut l = l.borrow_mut();
        l.cards.retain(|k, _| accounts.contains(k));
        l.spaces.retain(|k, _| accounts.contains(k));
    });
    rebuild();
}

/// "14:32", "Yesterday", "Tue", "3 Mar".
fn when(at: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    match fmt::day_label(at).as_str() {
        "Today" => fmt::clock_at(at),
        "Yesterday" => "Yesterday".into(),
        d if !d.contains(' ') => d.chars().take(3).collect(),
        _ => fmt::date(at),
    }
}

/// Pinned first, what you put aside last, and the latest before the rest.
fn order(a: &Card, b: &Card) -> std::cmp::Ordering {
    b.favourite.cmp(&a.favourite).then(a.low.cmp(&b.low)).then(b.at.cmp(&a.at)).then(a.name.cmp(&b.name))
}

fn is_new(c: &Card) -> bool {
    c.unread > 0 || c.mentions > 0 || c.marked
}

fn wanted(c: &Card, filter: &str, find: &str, inside: Option<&HashSet<String>>) -> bool {
    if c.moved.is_some() {
        return false;
    }
    if !find.is_empty() {
        // what you look for is looked for everywhere
        return find.split_whitespace().all(|w| c.name.to_lowercase().contains(w) || c.alias.as_deref().unwrap_or("").to_lowercase().contains(w) || c.other.as_deref().unwrap_or("").to_lowercase().contains(w));
    }
    if inside.is_some_and(|i| !i.contains(&c.id)) {
        return false;
    }
    match filter {
        "people" => c.direct,
        "groups" => !c.direct,
        "unread" => is_new(c) || super::open_key().is_some_and(|k| k == key(&c.account, &c.id)),
        _ => true,
    }
}

pub fn row(c: &Card, many: bool) -> ChatRow {
    let k = key(&c.account, &c.id);
    // an invitation's picture says you've seen it: only once you let it
    let avatar = if c.invite.is_some() && !prefs::prefs().invite_pictures { None } else { c.avatar.as_deref() };
    let (face_url, face) = face(&c.account, avatar);
    let draft = write::kept(&k).filter(|_| super::open_key().as_deref() != Some(k.as_str()));
    let new = is_new(c);
    ChatRow {
        name: ss(&c.name),
        face,
        face_url,
        crest: crest::image(c.other.as_deref().filter(|_| c.direct).unwrap_or(&c.id)),
        direct: c.direct,
        who: if c.noted { ss("") } else if c.mine { ss("You") } else if c.direct { ss("") } else { ss(first_name(&c.who)) },
        words: ss(draft.clone().unwrap_or_else(|| match (c.noted && !c.words.is_empty(), c.mine) {
            (true, true) => format!("You {}", crate::matrix::talk::yours(&c.words)),
            (true, false) => format!("{} {}", first_name(&c.who), c.words),
            _ => c.words.clone(),
        })),
        time: ss(when(c.at)),
        unread: i32::try_from(c.unread).unwrap_or(i32::MAX),
        named: c.mentions > 0,
        marked: c.marked && new,
        quiet: c.ring == Ring::Never,
        pinned: c.favourite,
        going: match c.going {
            Going::Here => 0,
            Going::Sending => 1,
            Going::Failed => 2,
        },
        draft: draft.is_some(),
        account: if many { ss(&c.account) } else { ss("") },
        account_crest: super::whose(&c.account).map(|a| a.crest).unwrap_or_default(),
        asker: ss(asked(c)),
        head: ss(""),
        key: ss(k),
    }
}

/// Who invites you, for an invitation.
pub fn asked(c: &Card) -> String {
    let Some(i) = &c.invite else { return String::new() };
    let said = asker(c, &i.name, &i.id);
    match super::one_of_several(&c.account) {
        Some(to) => format!("{said} ({to})"),
        None => said,
    }
}

fn asker(c: &Card, name: &str, id: &str) -> String {
    let who = if name.is_empty() || name == id { id.to_string() } else { format!("{name} ({id})") };
    if c.direct { format!("{who} wants to write to you") } else { format!("{who} invites you") }
}

/// "Anna" of "Anna Bell": the list is narrow.
fn first_name(n: &str) -> &str {
    n.split_whitespace().next().unwrap_or(n)
}

pub fn rebuild() {
    let g = ui().global::<Chat>();
    let (filter, find, space) = (g.get_filter().to_string(), g.get_find().trim().to_lowercase(), g.get_space().to_string());
    LIST.with(|l| {
        let l = l.borrow();
        let many = l.cards.len() > 1;
        let inside: Option<HashSet<String>> = l.spaces.values().flatten().find(|s| key(&s.account, &s.id) == space).map(|s| s.rooms.iter().cloned().collect());
        let mut all: Vec<&Card> = l.cards.values().flatten().filter(|c| c.invite.is_none() && wanted(c, &filter, &find, inside.as_ref())).collect();
        all.sort_by(|a, b| order(a, b));
        let total = all.len();
        let mut rows: Vec<ChatRow> = all.iter().take(l.shown).map(|c| row(c, many)).collect();
        if find.is_empty() {
            let mut last = 0;
            for (r, c) in rows.iter_mut().zip(&all) {
                let part = if c.favourite { 1 } else if c.low { 3 } else { 2 };
                if part != last {
                    r.head = match part {
                        1 => "PINNED".into(),
                        2 if last == 1 => "THE REST".into(),
                        3 => "LOW PRIORITY".into(),
                        _ => Default::default(),
                    };
                    last = part;
                }
            }
        }
        g.set_hidden(i32::try_from(total - rows.len()).unwrap_or(0));
        ROWS.with(|m| sync(m, rows, |a, b| a.key == b.key));

        let mut asks: Vec<&Card> = l.cards.values().flatten().filter(|c| c.invite.is_some()).collect();
        asks.sort_by_key(|c| -c.at);
        ASKS.with(|m| sync(m, asks.iter().map(|c| row(c, many)).collect(), |a, b| a.key == b.key));

        let mut spaces: Vec<ChatSpace> = l
            .spaces
            .values()
            .flatten()
            .map(|s| {
                let (face_url, face) = face(&s.account, s.avatar.as_deref());
                let n: u64 = l.cards.get(&s.account).map(|c| c.iter().filter(|c| s.rooms.contains(&c.id)).map(loud).sum()).unwrap_or(0);
                ChatSpace { id: ss(key(&s.account, &s.id)), name: ss(&s.name), face, face_url, crest: crest::image(&s.id), unread: i32::try_from(n).unwrap_or(0) }
            })
            .collect();
        spaces.sort_by_key(|s| s.name.to_lowercase());
        SPACES.with(|m| sync(m, spaces, |a, b| a.id == b.id));

        let n: u64 = l.cards.values().flatten().map(loud).sum::<u64>() + asks.len() as u64;
        g.set_unread(i32::try_from(n).unwrap_or(0));
    });
}

/// What a room adds to the number beside "Chat".
fn loud(c: &Card) -> u64 {
    if c.invite.is_some() || c.moved.is_some() {
        return 0;
    }
    match c.ring {
        Ring::All => c.unread.max(u64::from(c.marked)),
        Ring::Mentions => c.mentions,
        Ring::Never => 0,
    }
}

/// The conversation after (or before) the open one.
pub fn step(by: isize) -> Option<String> {
    ROWS.with(|m| {
        let rows: Vec<String> = m.iter().map(|r| r.key.to_string()).collect();
        let at = super::open_key().and_then(|k| rows.iter().position(|r| *r == k));
        let n = match at {
            Some(a) => a.checked_add_signed(by)?,
            None if by > 0 => 0,
            None => return None,
        };
        rows.get(n).cloned()
    })
}

/// The first one with something new, other than the open one.
pub fn next_new() -> Option<String> {
    let open = super::open_key();
    LIST.with(|l| {
        let l = l.borrow();
        let mut all: Vec<&Card> = l.cards.values().flatten().filter(|c| c.invite.is_none() && loud(c) > 0 && c.moved.is_none()).collect();
        all.sort_by(|a, b| order(a, b));
        all.iter().map(|c| key(&c.account, &c.id)).find(|k| Some(k) != open.as_ref())
    })
}

fn told(r: Result<(), String>) {
    if let Err(e) = r {
        toast::bad(&e);
    }
}

pub fn init() {
    let g = ui().global::<Chat>();
    ROWS.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g.set_rows(m.clone().into());
    });
    ASKS.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g.set_asks(m.clone().into());
    });
    SPACES.with(|m| {
        images::watch_model(m, |r, url, img| r.face_url == url && {
            r.face = img.clone();
            true
        });
        g.set_spaces(m.clone().into());
    });
    g.on_pick(|k| open(&k));
    g.on_pick_filter(|k| {
        prefs::change(|p| p.filter = k.to_string());
        LIST.with(|l| l.borrow_mut().shown = FIRST);
        rebuild();
    });
    g.on_typed(|| {
        LIST.with(|l| l.borrow_mut().shown = FIRST);
        rebuild();
    });
    g.on_pick_space(|k| {
        ui().global::<Chat>().set_space(k);
        LIST.with(|l| l.borrow_mut().shown = FIRST);
        rebuild();
        if ui().global::<crate::Nav>().get_section() != "chat" {
            nav::go("chat");
        }
    });
    g.on_show_more(|| {
        LIST.with(|l| l.borrow_mut().shown += FIRST);
        rebuild();
    });
    g.on_answer(|k, yes| {
        let Some((a, r)) = split(&k) else { return };
        let k = k.to_string();
        engine::ask(find::answer(a, r, yes), move |res| match res {
            Ok(()) if yes => open(&k),
            r => told(r),
        });
    });
    g.on_act(|k, what| {
        let Some(c) = card(&k) else { return };
        let (a, r) = (c.account.clone(), c.id.clone());
        match what.as_str() {
            "pin" => {
                engine::ask(find::favourite(a, r, !c.favourite), told);
            }
            "unread" => {
                let new = is_new(&c);
                engine::ask(find::mark_unread(a, r, !new), told);
            }
            "quiet" => {
                engine::ask(find::ring(a, r, if c.ring == Ring::Never { Ring::All } else { Ring::Never }), told);
            }
            "leave" => {
                open(&k);
                about::ask_leave();
            }
            _ => {}
        }
    });
}

/// Their picture, or nothing yet, and the address it's under.
pub fn face(account: &str, mxc: Option<&str>) -> (SharedString, Image) {
    let url = mxc.map(|m| media::face(account, m)).unwrap_or_default();
    let img = images::get(&url, images::Size::Face);
    (ss(url), img)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: &str, at: i64) -> Card {
        Card { account: "a".into(), id: id.into(), name: id.into(), at, ..Default::default() }
    }

    #[test]
    fn pinned_first_put_aside_last_and_the_latest_before_the_rest() {
        let mut l = [c("old", 1), c("new", 9), Card { favourite: true, ..c("pin", 2) }, Card { low: true, ..c("low", 99) }];
        l.sort_by(order);
        assert_eq!(l.map(|c| c.id), ["pin", "new", "old", "low"]);
    }

    #[test]
    fn only_what_should_ring_counts() {
        assert_eq!(loud(&Card { unread: 3, ..c("a", 1) }), 3);
        assert_eq!(loud(&Card { unread: 3, ring: Ring::Never, ..c("a", 1) }), 0);
        assert_eq!(loud(&Card { unread: 3, mentions: 1, ring: Ring::Mentions, ..c("a", 1) }), 1);
        assert_eq!(loud(&Card { marked: true, ..c("a", 1) }), 1);
    }

    #[test]
    fn finding_looks_at_names_and_addresses() {
        let t = Card { name: "Tea House".into(), alias: Some("#tea:example.org".into()), ..c("!r", 1) };
        assert!(wanted(&t, "people", "house te", None));
        assert!(wanted(&t, "all", "#tea", None));
        assert!(!wanted(&t, "all", "coffee", None));
        assert!(!wanted(&t, "people", "", None) && wanted(&t, "groups", "", None));
        assert!(!wanted(&t, "all", "", Some(&HashSet::new())));
        assert_eq!(split("acc|!room:x.org"), Some(("acc".into(), "!room:x.org".into())));
    }
}
