//! Invitations as files (iTIP, RFC 5546): what one that came in a mail says, and the
//! ones that go out. Nothing here sends anything.

use super::event::{Answer, Event, Guest, Item, State};
use super::ics::{Comp, Prop};
use super::store;
use super::time::{self, When};
use super::{event, views};
use chrono::NaiveDateTime;

pub struct Invite {
    pub item: Item,
    /// "REQUEST", "CANCEL", "REPLY", "PUBLISH"…
    pub method: String,
}

pub fn read(ics: &str) -> Option<Invite> {
    let mut item = Item::read(ics)?;
    let method = item.tree.text("METHOD").trim().to_uppercase();
    item.tree.drop("METHOD");
    item.tree.comps.iter_mut().for_each(|c| c.props.retain(|p| !p.name.starts_with("X-TUBCAL-ID")));
    Some(Invite { method: if method.is_empty() { "PUBLISH".into() } else { method }, item })
}

impl Invite {
    /// What it's about: the event itself, or the one day of it that's in the file.
    pub fn event(&self) -> &Event {
        self.item.main().unwrap_or(&self.item.events[0])
    }
    /// Only one day of a series.
    pub fn one_day(&self) -> Option<When> {
        if self.item.main().is_some() { None } else { self.item.events[0].rid }
    }
    /// Somebody's answer to an invitation of yours.
    pub fn reply(&self) -> Option<&Guest> {
        (self.method == "REPLY").then(|| self.event().guests.first()).flatten()
    }
}

/// Their newer version over the copy that's here. Your reminders and your colour stay;
/// one day of a series goes in among the others.
pub fn joined(old: &Item, new: &Item) -> Item {
    let it = if new.main().is_some() || old.main().is_none() && new.events.len() >= old.events.len() {
        new.clone()
    } else {
        let mut t = old.tree.clone();
        for e in &new.events {
            t.comps.retain(|c| c.name == "VTIMEZONE" || c.prop("RECURRENCE-ID").and_then(Prop::when).map(|w| event::key(&w)) != e.rid.as_ref().map(event::key));
        }
        for c in &new.tree.comps {
            if c.name != "VTIMEZONE" || !t.comps.iter().any(|z| z.name == c.name && z.text("TZID") == c.text("TZID")) {
                t.comps.push(c.clone());
            }
        }
        Item::of(t).unwrap_or_else(|| old.clone())
    };
    let it = match old.copied() {
        // it goes on under the name its server gave it
        Some(name) => {
            let mut it = it.as_copy(&name);
            (0..it.events.len()).for_each(|i| it.comp_mut(i).set(Prop::new("UID", old.uid())));
            Item::of(it.tree.clone()).unwrap_or(it)
        }
        None => it,
    };
    store::carry(old, it, true)
}

/// Whether the people who are asked have to hear of it. Your reminders, your colour
/// and who said what aren't their business.
pub fn differs(a: &Item, b: &Item) -> bool {
    let plain = |i: &Item| {
        i.events
            .iter()
            .map(|e| {
                let mut e = e.clone();
                (e.alarms, e.tint, e.free, e.private, e.weight) = (vec![], 0, false, false, 0);
                e.guests.iter_mut().for_each(|g| g.answer = Answer::Waiting);
                e
            })
            .collect::<Vec<_>>()
    };
    plain(a) != plain(b)
}

/// The file without what's only yours.
fn bare(it: &Item, method: &str) -> Comp {
    let mut t = it.tree.clone();
    t.drop("METHOD");
    t.props.push(Prop::new("METHOD", method));
    for c in t.comps.iter_mut().filter(|c| c.name != "VTIMEZONE") {
        if let Some(n) = it.copied() {
            c.set(Prop::new("UID", n));
        }
    }
    for c in &mut t.comps {
        c.comps.retain(|a| a.name != "VALARM");
        c.props.retain(|p| !p.name.starts_with("X-TUBCAL"));
    }
    t
}

pub fn request(it: &Item) -> String {
    bare(it, "REQUEST").write()
}

/// It's off, for everybody or for those who aren't asked any more.
pub fn cancel(it: &Item, who: &[Guest]) -> String {
    let mut t = bare(it, "CANCEL");
    for c in t.comps.iter_mut().filter(|c| c.name != "VTIMEZONE") {
        let n: u32 = c.text("SEQUENCE").parse().unwrap_or(0);
        c.set(Prop::new("SEQUENCE", (n + 1).to_string()));
        c.set(Prop::new("STATUS", "CANCELLED"));
        c.props.retain(|p| p.name != "ATTENDEE" || who.iter().any(|g| p.value.to_lowercase().ends_with(&format!(":{}", g.email.to_lowercase()))));
    }
    t.write()
}

/// Your answer: only your own line, as the format wants it.
pub fn reply(it: &Item, which: usize, me: &Guest, say: Answer) -> String {
    let from = it.comp(which);
    let mut c = Comp::new("VEVENT");
    let stamp = NaiveDateTime::default() + chrono::Duration::seconds(time::now());
    c.set(Prop::new("DTSTAMP", stamp.format("%Y%m%dT%H%M%SZ").to_string()));
    for n in ["UID", "SEQUENCE", "RECURRENCE-ID", "DTSTART", "DTEND", "DURATION", "RRULE", "SUMMARY", "LOCATION", "ORGANIZER"] {
        if let Some(p) = from.prop(n) {
            c.set(p.clone());
        }
    }
    if let Some(n) = it.copied() {
        c.set(Prop::new("UID", n));
    }
    let mut p = Prop::new("ATTENDEE", format!("mailto:{}", me.email)).with("PARTSTAT", say.code());
    if !me.name.is_empty() {
        p = p.with("CN", &me.name);
    }
    c.set(p);
    let mut t = Comp::calendar();
    t.props.push(Prop::new("METHOD", "REPLY"));
    t.comps.push(c);
    t.with_zones().write()
}

/// What a letter says for those whose mail shows no invitations.
pub fn words(e: &Event, repeats: &str) -> String {
    let mut v = vec![if e.title.is_empty() { "An event".to_string() } else { e.title.clone() }, when(e)];
    for t in [repeats, &e.place, &e.link] {
        if !t.is_empty() {
            v.push(t.to_string());
        }
    }
    if !e.notes.trim().is_empty() {
        v.push(String::new());
        v.push(event::plain(&e.notes));
    }
    v.join("\n")
}

/// Its time, with the clock it goes by: somebody else reads it.
pub fn when(e: &Event) -> String {
    let Some(s) = e.start else { return "No day yet".into() };
    let end = e.end.unwrap_or(s);
    let w = views::when_words(s.local(), end.local(), s.is_day(), false, false);
    if s.is_day() { w } else { format!("{w} ({} time)", time::town(time::here())) }
}

/// Whether somebody called it off.
pub fn off(i: &Invite) -> bool {
    i.method == "CANCEL" || i.event().state == State::Off
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:a@b\r\nDTSTAMP:20270101T000000Z\r\nSEQUENCE:2\r\nDTSTART:20270301T150000Z\r\nDTEND:20270301T160000Z\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:Plans\r\nORGANIZER;CN=Anna:mailto:anna@example.org\r\nATTENDEE;CN=Me;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:Me@example.org\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:bo@example.org\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn an_answer_has_only_you_in_it() {
        time::TEST_HERE.with(|h| h.set(Some(chrono_tz::Tz::Europe__Lisbon)));
        let i = read(ASKED).unwrap();
        assert_eq!((i.method.as_str(), i.item.tree.prop("METHOD").is_none()), ("REQUEST", true));
        let me = i.event().guests[0].clone();
        let t = reply(&i.item, 0, &me, Answer::Yes);
        assert!(t.contains("METHOD:REPLY") && t.contains("UID:a@b") && t.contains("SEQUENCE:2") && !t.contains("VALARM"), "{t}");
        assert_eq!((t.matches("ATTENDEE").count(), t.contains("PARTSTAT=ACCEPTED"), t.contains("bo@")), (1, true, false));
        let back = read(&t).unwrap();
        assert_eq!(back.reply().map(|g| (g.email.as_str(), g.answer)), Some(("Me@example.org", Answer::Yes)));
        // and put in the host's own copy
        let host = read(ASKED).unwrap().item.answered(&["me@example.org".into()], back.reply().unwrap().answer, None);
        assert_eq!(host.events[0].guests[0].answer, Answer::Yes);
    }

    /// Outlook gave it another UID: Anna only knows hers.
    #[test]
    fn a_copy_goes_by_the_name_it_was_asked_under() {
        let i = read(ASKED).unwrap();
        let mut c = i.item.as_copy("a@b");
        c.comp_mut(0).set(Prop::new("UID", "040000"));
        let c = Item::of(c.tree).unwrap();
        assert_eq!((c.uid(), c.copied().as_deref()), ("040000", Some("a@b")));
        let t = reply(&c, 0, &c.events[0].guests[0], Answer::Maybe);
        assert!(t.contains("UID:a@b") && !t.contains("040000") && !t.contains("X-TUBCAL"), "{t}");
        // a newer version from Anna, laid over it
        let new = read(&ASKED.replace("SUMMARY:Plans", "SUMMARY:Plans, later")).unwrap();
        let now = joined(&c, &new.item);
        assert_eq!((now.uid(), now.copied().as_deref(), now.events[0].title.as_str()), ("040000", Some("a@b"), "Plans, later"));
        // nobody else can mark theirs so
        assert_eq!(read(&ASKED.replace("SEQUENCE:2", "X-TUBCAL-ID-COPY:other@b")).unwrap().item.copied(), None);
    }

    #[test]
    fn calling_it_off() {
        let i = read(ASKED).unwrap();
        let t = cancel(&i.item, &i.event().guests[1..]);
        assert!(t.contains("METHOD:CANCEL") && t.contains("STATUS:CANCELLED") && t.contains("SEQUENCE:3"));
        assert!(t.contains("bo@example.org") && !t.contains("Me@example.org"));
        assert!(off(&read(&t).unwrap()));
        let r = request(&i.item);
        assert!(r.contains("METHOD:REQUEST") && !r.contains("VALARM") && r.matches("ATTENDEE").count() == 2);
    }

    #[test]
    fn one_day_goes_in_among_the_others() {
        let i = read(ASKED).unwrap();
        let mut old = i.item.clone();
        let mut e = old.events[0].clone();
        (e.alarms, e.tint) = (vec![30], 5);
        let was = old.events[0].clone();
        e.write(old.comp_mut(0), Some(&was));
        let old = Item::of(old.tree).unwrap();
        let day = ASKED.replace("RRULE:FREQ=WEEKLY", "RECURRENCE-ID:20270308T150000Z").replace("DTSTART:20270301T15", "DTSTART:20270308T17").replace("DTEND:20270301T16", "DTEND:20270308T18");
        let d = read(&day).unwrap();
        assert!(d.one_day().is_some());
        let it = joined(&old, &d.item);
        assert_eq!((it.events.len(), it.repeats()), (2, true));
        assert_eq!(joined(&it, &d.item).events.len(), 2);
        // the whole of it, moved: your reminders stay
        let new = read(&ASKED.replace("T150000Z", "T170000Z").replace("T160000Z", "T180000Z")).unwrap();
        let it = joined(&old, &new.item);
        assert_eq!((it.events[0].alarms.clone(), it.events[0].tint), (vec![30], 5));
        assert!(differs(&old, &it) && !differs(&old, &i.item));
    }
}
