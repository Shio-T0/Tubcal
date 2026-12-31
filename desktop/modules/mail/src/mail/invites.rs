//! A letter about a date, as the Calendar asks for one: an invitation, a change to it or
//! an answer. No window in it: the phone sends them too.

use super::account::{self, Account};
use super::compose;
use super::parse::Person;
use super::{store, work};
use crate::agenda::Letter;
use crate::fmt;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use mail_builder::headers::content_type::ContentType;
use mail_builder::mime::MimePart;

/// Every address of yours in these accounts.
pub fn addresses(all: &[Account]) -> Vec<String> {
    all.iter().filter(|a| a.on).flat_map(Account::identities).map(|i| i.address).filter(|a| !a.is_empty()).collect()
}

/// Puts it in the outbox of the account it's from.
pub fn send(all: &[Account], l: &Letter) -> Result<(), String> {
    let a = all.iter().find(|a| a.on && a.is_mine(&l.from)).ok_or_else(|| format!("{} isn't one of your accounts in Mail.", l.from))?;
    let name = a.identities().into_iter().find(|i| i.address.eq_ignore_ascii_case(&l.from)).map(|i| i.name).unwrap_or_default();
    let to: Vec<Person> = l.to.iter().filter(|(_, a)| account::plausible(a)).map(|(n, a)| Person { name: n.clone(), addr: a.clone() }).collect();
    if to.is_empty() {
        return Err("There's no address to send it to.".into());
    }
    let me = Person { name, addr: l.from.clone() };
    let raw = write(&me, &to, l)?;
    let rcpt: Vec<String> = to.iter().map(|p| p.addr.clone()).collect();
    let line = to.iter().map(Person::full).collect::<Vec<_>>().join(", ");
    store::with(|db| store::queue(db, &a.id, fmt::now(), &raw, &me.addr, &rcpt, &l.subject, &line, "", "")).filter(|id| *id > 0).ok_or("The outbox can't be written.")?;
    work::poke_outbox();
    Ok(())
}

/// The mail as calendars read it: the words, the same as a calendar part (which is what
/// Gmail and Outlook show buttons for), and the file for whoever has neither.
fn write(me: &Person, to: &[Person], l: &Letter) -> Result<Vec<u8>, String> {
    let one = |p: &Person| Address::new_address((!p.name.trim().is_empty()).then(|| p.name.trim().to_string()), p.addr.clone());
    let domain = account::domain_of(&me.addr);
    let id = format!("{}@{}", compose::new_id(), if domain.is_empty() { "tubcal.local" } else { &domain });
    let part = ContentType::new("text/calendar").attribute("charset", "utf-8").attribute("method", l.method);
    let body = MimePart::new("multipart/mixed", vec![
        MimePart::new("multipart/alternative", vec![MimePart::new("text/plain", l.words.clone()), MimePart::new(part, l.ics.clone())]),
        MimePart::new("application/ics", l.ics.clone().into_bytes()).attachment("invite.ics"),
    ]);
    MessageBuilder::new()
        .from(one(me))
        .to(Address::new_list(to.iter().map(one).collect()))
        .subject(l.subject.clone())
        .message_id(id)
        .date(fmt::now())
        .body(body)
        .write_to_vec()
        .map_err(|e| format!("The mail couldn't be prepared ({e})."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::parse;

    #[test]
    fn an_invitation_as_a_mail() {
        let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:a@x\r\nDTSTART:20270105T150000Z\r\nSUMMARY:Café\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let l = Letter { from: "me@tubcal.test".into(), to: vec![("Ana".into(), "ana@tubcal.test".into())], subject: "Invitation: Café".into(), words: "Café\nTuesday".into(), ics: ics.into(), method: "REQUEST" };
        let me = Person { name: "Me".into(), addr: l.from.clone() };
        let to = [Person { name: "Ana".into(), addr: "ana@tubcal.test".into() }, Person { name: String::new(), addr: "ben@tubcal.test".into() }];
        let raw = write(&me, &to, &l).unwrap();
        let text = String::from_utf8_lossy(&raw).to_string();
        assert!(text.contains("text/calendar") && text.contains("method=\"REQUEST\"") && text.contains("invite.ics"), "{text}");
        let got = parse::letter(&raw);
        assert_eq!((got.head.subject.as_str(), got.head.to.len(), got.text.map(|t| t.replace("\r\n", "\n").trim().to_string()).as_deref()), ("Invitation: Café", 2, Some("Café\nTuesday")));
        let inv = got.invite.unwrap();
        assert_eq!((inv.summary.as_str(), inv.method.as_str(), inv.ics.replace("\r\n", "\n") == ics.replace("\r\n", "\n")), ("Café", "REQUEST", true));
    }
}
