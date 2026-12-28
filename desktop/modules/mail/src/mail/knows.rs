//! What Mail can tell somebody who asks, and the mail it sends for them.

use super::*;
use rusqlite::{Connection, params};
use tubcal_core::pool;
use tubcal_core::ask::{self, Ask, Done, Found, Letter, Page, Source, Whole, Writer, around, fit, short};

pub struct Knows;

/// "account␟thread": a conversation.
fn key(account: &str, thread: &str) -> String {
    format!("{account}\u{1f}{thread}")
}

fn split(id: &str) -> Option<(&str, &str)> {
    id.split_once('\u{1f}')
}

/// Every folder but spam and the bin, account by account.
fn folders(db: &Connection, accounts: &[Account]) -> Vec<(String, String)> {
    box_folders(db, accounts, "starred")
}

/// Your own folders, as the sidebar has them: (box, name).
fn own_folders() -> Vec<(String, String)> {
    use slint::Model;
    m().get_folders().iter().filter(|f| !f.key.is_empty()).take(60).map(|f| (f.key.to_string(), f.label.to_string())).collect()
}

fn on() -> Vec<Account> {
    accounts().into_iter().filter(|a| a.on).collect()
}

fn found(c: &Conv, words: String, score: f32) -> Found {
    let last = c.here.first().or(c.all.last());
    Found {
        id: key(&c.account, &c.thread),
        title: if c.subject.is_empty() { "(no subject)".into() } else { short(&c.subject, 120) },
        from: last.map(|m| m.from.full()).unwrap_or_default(),
        at: last.map(|m| m.date).unwrap_or(c.latest),
        words,
        note: match (c.here.iter().any(|m| !m.flags.seen), c.all.len()) {
            (true, 1) => "unread".into(),
            (true, n) => format!("unread, {n} emails"),
            (false, 1) => String::new(),
            (false, n) => format!("{n} emails"),
        },
        score,
    }
}

/// What a mail says, without what it quotes.
fn said(db: &Connection, m: &store::Msg) -> String {
    store::body(db, m.id).map(|raw| parse::search_text(&parse::letter(&raw))).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| m.snippet.clone())
}

/// The last day a text names: "8 January 2027", "January 8, 2027", "2027-01-08".
fn last_day(text: &str) -> Option<chrono::NaiveDate> {
    let words: Vec<&str> = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    (0..words.len()).rev().find_map(|i| {
        let three = words.get(i..i + 3).map(|w| w.join(" ")).unwrap_or_default();
        ["%d %B %Y", "%B %d %Y"].iter().find_map(|f| chrono::NaiveDate::parse_from_str(&three, f).ok()).or_else(|| chrono::NaiveDate::parse_from_str(words[i], "%Y-%m-%d").ok())
    })
}

/// A journey with a change, in one line, with what leaves and what arrives said: a
/// small model takes the last of the flights for the whole of it. Airports are written
/// "Lisbon (LIS) 07:40", and "09:25 (+1)" is the day after.
fn trip(text: &str) -> Option<String> {
    // where, when, on what day, and whether that day is the one after
    let mut stops: Vec<(String, String, String)> = Vec::new();
    for (i, _) in text.match_indices('(') {
        let Some(code) = text.get(i + 1..i + 4).filter(|c| c.bytes().all(|b| b.is_ascii_uppercase())) else { continue };
        let Some(after) = text[i + 4..].strip_prefix(')') else { continue };
        let after: String = after.chars().take(14).collect();
        let Some(at) = after.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_ascii_digit())).find(|w| w.len() == 5 && w.as_bytes()[2] == b':') else { continue };
        let next = after.contains("+1");
        let day = match last_day(&text[..i]) {
            Some(d) => format!(" on {}", (d + chrono::Duration::days(next.into())).format("%A %-d %B %Y")),
            None if next => " the next day".into(),
            None => String::new(),
        };
        let mut place: Vec<&str> = text[..i].split_whitespace().rev().take(3).take_while(|w| w.chars().next().is_some_and(char::is_uppercase)).collect();
        place.reverse();
        stops.push((format!("{} ({code})", place.join(" ")), at.to_string(), day));
    }
    let (from, to) = (stops.first()?, stops.last()?);
    if stops.len() < 3 {
        return None;
    }
    let line = |all: &[(String, String, String)]| all.iter().map(|(place, at, _)| format!("{place} {at}")).collect::<Vec<_>>().join(", ");
    // there and back: every flight with its day
    if from.0 == to.0 || stops.len() > 6 {
        return Some(format!("The first flight leaves {} at {}{}. All the flights, in order: {}.", from.0, from.1, from.2, stops.iter().map(|(p, at, day)| format!("{p} {at}{day}")).collect::<Vec<_>>().join(", ")));
    }
    Some(format!("DEPARTURE of the journey: from {} at {}{}. ARRIVAL at its end: {} at {}{}. Changes on the way: {}.", from.0, from.1, from.2, to.0, to.1, to.2, line(&stops[1..stops.len() - 1])))
}

/// The part of a mail that was asked for. A journey stands first and in order: the
/// part alone can begin at the second flight.
fn piece(words: &[String], text: &str) -> String {
    match trip(text) {
        Some(t) => format!("{t} {}", around(words, text, 200)),
        None => around(words, text, 260),
    }
}

/// The search index knows how well a mail fits (bm25). Mail with every word
/// comes first; when there's little of it, mail with some of them follows.
fn search(db: &Connection, places: &[(String, String)], ask: &Ask) -> Vec<Found> {
    let one = |w: &String| format!("\"{}\"*", ask::stem(w).replace('"', ""));
    let all = ask.words.iter().map(one).collect::<Vec<_>>();
    let mut rows: Vec<(i64, f64)> = Vec::new();
    for query in [all.join(" "), all.join(" OR ")] {
        // subject, people, words: what's in the first two says more
        let Ok(mut st) = db.prepare(
            "SELECT s.rowid, bm25(search, 6.0, 5.0, 1.0) FROM search s JOIN messages m ON m.id = s.rowid
             WHERE search MATCH ?1 AND m.date >= ?2 AND m.draft = 0 ORDER BY 2 LIMIT 80",
        ) else {
            break;
        };
        let more: Vec<(i64, f64)> = st.query_map(params![query, ask.since], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default();
        for r in more {
            if !rows.iter().any(|(id, _)| *id == r.0) {
                rows.push(r);
            }
        }
        if rows.len() >= ask.most * 2 {
            break;
        }
    }
    let mut out: Vec<Found> = Vec::new();
    for (id, _) in rows {
        let Some(m) = store::msg(db, id) else { continue };
        if !places.iter().any(|(a, f)| *a == m.account && *f == m.folder) || out.iter().any(|f| f.id == key(&m.account, &m.thread)) {
            continue;
        }
        let text = said(db, &m);
        let from = format!("{} {}", m.from.full(), m.from.addr);
        let c = Conv { account: m.account.clone(), thread: m.thread.clone(), subject: m.subject.clone(), latest: m.date, all: store::thread(db, &m.account, &m.thread, &[]), here: vec![m.clone()] };
        out.push(found(&c, piece(&ask.words, &text), fit(&ask.words, &m.subject, &from, &text)));
        if out.len() >= ask.most * 2 {
            break;
        }
    }
    ask::ranked(out, ask)
}

/// The inbox: what's unread first, and people before newsletters.
fn inbox(db: &Connection, accounts: &[Account], ask: &Ask) -> Vec<Found> {
    let scope = store::Scope { folders: box_folders(db, accounts, "inbox"), hide_snoozed: true, ..Default::default() };
    let mut all = store::conversations(db, &scope, 60);
    all.retain(|c| c.latest >= ask.since);
    let rank = |c: &Conv| {
        let new = c.here.iter().any(|m| !m.flags.seen);
        let person = c.here.first().is_some_and(|m| m.pile == parse::PEOPLE);
        (!new, !person, std::cmp::Reverse(c.latest))
    };
    all.sort_by_key(rank);
    all.truncate(ask.most);
    all.iter()
        .map(|c| {
            let words = c.here.first().map(|m| m.snippet.clone()).unwrap_or_default();
            found(c, short(&words, 160), 1.0)
        })
        .collect()
}

/// Something the database says, off the interface thread.
fn look<T: Send + 'static>(f: impl FnOnce(&Connection, &[Account]) -> T + Send + 'static, done: Done<T>) {
    let accounts = on();
    pool::interactive(move || store::open().map(|db| f(&db, &accounts)).map_err(|_| "The mail kept on this computer can't be opened.".to_string()), done);
}

impl Source for Knows {
    fn dated(&self) -> &'static str {
        "received "
    }
    fn holds(&self) -> &'static str {
        "their email, from every account: bookings, bills, appointments, orders, people"
    }
    fn private(&self) -> bool {
        true
    }
    fn trouble(&self) -> Option<String> {
        on().is_empty().then(|| "No mail account is set up yet (Settings → Mail).".into())
    }
    fn find(&self, ask: Ask, done: Done<Vec<Found>>) {
        look(move |db, accounts| search(db, &folders(db, accounts), &ask), done);
    }
    fn also(&self) -> &'static str {
        "mail, email, e-mail, inbox"
    }
    fn names(&self) -> Vec<String> {
        store::with(|db| store::people_known(db, 400)).unwrap_or_default()
    }
    fn latest(&self, ask: Ask, done: Done<Vec<Found>>) {
        look(move |db, accounts| inbox(db, accounts, &ask), done);
    }
    fn read(&self, id: &str, _about: &str, done: Done<Whole>) {
        let id = id.to_string();
        look(
            move |db, accounts| {
                let (account, thread) = split(&id)?;
                let skip = skip_for(db, accounts, "inbox").remove(account).unwrap_or_default();
                let c = store::conversation(db, account, thread, &skip)?;
                let mut out = format!("Subject: {}", c.subject);
                if let Some(t) = c.all.last().and_then(|m| trip(&said(db, m))) {
                    out.push_str(&format!("\n{t}"));
                }
                // the last few: an answer carries what it answers
                for m in c.all.iter().rev().take(6).rev() {
                    let to = m.to.iter().map(|p| p.short()).collect::<Vec<_>>().join(", ");
                    out.push_str(&format!("\n\nFrom {} to {to}, {}:\n{}", m.from.full(), long_when(m.date), said(db, m)));
                }
                Some(out)
            },
            Box::new(|r| done(r.and_then(|t: Option<String>| t.map(Whole::from).ok_or_else(|| "That conversation isn't here any more.".into())))),
        );
    }
    fn pages(&self) -> Vec<Page> {
        let at = |name: &str, also: &'static str, key: &str| {
            let key = key.to_string();
            Page::done(name, also, move || go_box(&key))
        };
        let mut all = vec![
            at("Inbox", "mail, email, emails, home, unread", "inbox"),
            at("Starred mail", "starred, flagged, important", "starred"),
            at("Snoozed mail", "snoozed", "snoozed"),
            at("Drafts", "draft, unfinished mail", "drafts"),
            Page::done("New email", "compose, composer, compose an email, write an email, writing an email, draft an email, drafting an email, drafting for an email, writing for an email, new mail, new message, mail composer, write mail", || writer::new_mail(None)),
            at("Sent mail", "sent, sent emails", "sent"),
            at("Outbox", "waiting to be sent, scheduled mail", "outbox"),
            at("Mail archive", "archive, archived", "archive"),
            at("Spam", "junk, junk mail", "junk"),
            at("Bin", "trash, deleted mail, rubbish", "trash"),
        ];
        // folders of your own, by their name
        for (key, name) in own_folders() {
            all.push(at(&name, "", &key));
        }
        all
    }
    fn open(&self, id: &str, _part: &str) -> Result<(), String> {
        let (account, thread) = split(id).ok_or("That isn't a conversation.")?;
        nav::go("mail");
        with(|s| {
            s.open = Some(Line::Conv(account.into(), thread.into()));
            s.folds.clear();
        });
        m().set_reader_tick(m().get_reader_tick() + 1);
        letters();
        Ok(())
    }
    fn afar(&self, id: &str) -> Option<Value> {
        // a phone has the same mail in a store of its own: what's the same is the mail's own name
        let (account, thread) = split(id)?;
        let ids: Vec<String> = store::with(|db| {
            let mut q = db.prepare("SELECT msgid FROM messages WHERE account = ?1 AND thread = ?2 AND msgid <> '' ORDER BY date DESC LIMIT 12").ok()?;
            Some(q.query_map(params![account, thread], |r| r.get(0)).ok()?.flatten().collect())
        })??;
        (!ids.is_empty()).then(|| serde_json::json!({ "platform": "mail", "extra": { "kind": "mail", "ids": ids } }))
    }
    fn writer(&self) -> Option<&'static dyn Writer> {
        (!on().is_empty()).then_some(&Knows as &'static dyn Writer)
    }
}

/// The draft a letter makes: a new mail, or an answer to one here.
fn draft(l: &Letter) -> Result<(compose::Draft, Account), String> {
    let to: Vec<Person> = l.to.iter().map(|p| Person { name: p.name.clone(), addr: p.to.clone() }).collect();
    let answered = split(&l.answers).and_then(|(a, t)| store::with(|db| store::thread(db, a, t, &[]).into_iter().rfind(|m| !m.flags.draft && !is_mine(&m.from.addr))).flatten());
    let p = prefs();
    let (mut d, a) = match answered {
        Some(m) => {
            let a = account(&m.account).ok_or("The account that mail came to isn't here any more.")?;
            let raw = store::with(|db| store::body(db, m.id)).flatten();
            let mut d = compose::reply(&a, &m, raw.as_deref(), false);
            if !p.quote {
                d.quote = None;
            }
            if !to.is_empty() {
                d.to = to;
            }
            (d, a)
        }
        None => {
            let a = writer::default_account().ok_or("No mail account is set up yet.")?;
            (compose::Draft { to, subject: l.subject.clone(), ..compose::Draft::blank(&a) }, a)
        }
    };
    d.text = l.words.clone();
    d.plain = p.plain_default;
    Ok((d, a))
}

impl Writer for Knows {
    fn what(&self) -> &'static str {
        "email"
    }
    fn subject(&self) -> bool {
        true
    }
    fn people(&self, name: &str) -> Vec<ask::Person> {
        let name = name.trim();
        let known = store::with(|db| store::find_people(db, name, 6)).unwrap_or_default();
        let mut out: Vec<ask::Person> = known.into_iter().map(|c| ask::Person { name: if c.name.is_empty() { c.addr.clone() } else { c.name }, note: c.addr.clone(), to: c.addr }).collect();
        // an address given whole is taken as it is
        if account::plausible(name) && !out.iter().any(|p| p.to.eq_ignore_ascii_case(name)) {
            out.insert(0, ask::Person { to: name.into(), name: name.into(), note: String::new() });
        }
        out
    }
    fn answer_to(&self, id: &str) -> Vec<ask::Person> {
        let l = Letter { answers: id.into(), ..Default::default() };
        let Ok((d, _)) = draft(&l) else { return Vec::new() };
        d.to.into_iter().map(|p| ask::Person { name: p.full(), note: p.addr.clone(), to: p.addr }).collect()
    }
    fn send(&self, l: Letter, done: Done<String>) {
        let sent = draft(&l).and_then(|(d, a)| {
            if d.everyone().is_empty() || d.everyone().iter().any(|r| !account::plausible(r)) {
                return Err("It has nobody to go to.".to_string());
            }
            let pause = prefs().undo_send;
            gather::queue(&d, &a, pause)?;
            Ok(if pause > 0 { format!("It goes out in {pause} seconds. Until then it can be taken back from Mail's Outbox.") } else { "It's on its way.".into() })
        });
        relist(false);
        done(sent);
    }
    fn unaddressed(&self) -> bool {
        true
    }
    fn edit(&self, l: Letter) {
        match draft(&l) {
            Ok((d, _)) => writer::open(d),
            Err(e) => toast::bad(&e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_journey_starts_where_it_starts() {
        let t = trip("Friday 8 January 2027\nLisbon (LIS) 07:40 - Frankfurt (FRA) 11:45, flight TP574\nFrankfurt (FRA) 13:35 - Osaka Kansai (KIX) 09:25 (+1)").unwrap();
        assert!(t.starts_with("DEPARTURE of the journey: from Lisbon (LIS) at 07:40 on Friday 8 January 2027."), "{t}");
        // (+1): it lands on the day after, whatever day it was booked
        assert!(t.contains("ARRIVAL at its end: Osaka Kansai (KIX) at 09:25 on Saturday 9 January 2027. Changes on the way: Frankfurt (FRA) 11:45,"), "{t}");
        assert_eq!(last_day("Booked on 17 December 2026 for January 8, 2027, at 07:40"), chrono::NaiveDate::from_ymd_opt(2027, 1, 8));
        assert!(trip("Lisbon (LIS) 07:40 - Frankfurt (FRA) 11:45, Osaka (KIX) 09:25 (+1)").unwrap().contains("(KIX) at 09:25 the next day."));
        let back = trip("9 May 2027 Lisbon (LIS) 07:40 - Paris (CDG) 11:00\n12 May 2027 Paris (CDG) 13:00 - Lisbon (LIS) 14:30").unwrap();
        assert!(back.contains("leaves Lisbon (LIS) at 07:40 on Sunday 9 May 2027") && back.ends_with("Lisbon (LIS) 14:30 on Wednesday 12 May 2027."), "{back}");
        let p = piece(&["kyoto".into()], "Friday 8 January 2027\nLisbon (LIS) 07:40 - Frankfurt (FRA) 11:45\nFrankfurt (FRA) 13:35 - Osaka Kansai (KIX) 09:25 (+1), then the train to Kyoto");
        assert!(p.starts_with("DEPARTURE of the journey: from Lisbon (LIS) at 07:40") && p.contains("8 January 2027"));
        assert_eq!(trip("Meet me (ASAP) at 07:40 (NOW) or never (é) x"), None);
    }
}
