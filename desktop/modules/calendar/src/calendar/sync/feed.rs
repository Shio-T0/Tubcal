//! A calendar somebody publishes at an address (webcal:// or https://…ics): read,
//! never written. Proton Calendar shares its calendars like this, and so do holidays,
//! schools and football clubs.

use super::super::event::Item;
use super::super::net::{Res, Trouble, away};
use super::super::store::{self, Cal};
use crate::web;
use rusqlite::Connection;

/// The address as it's asked for. The link itself can be the key to a calendar, so
/// it's shown only by its host.
pub fn address(s: &str) -> Option<String> {
    let s = s.trim();
    let s = match s.split_once("://") {
        Some((p, rest)) if p.eq_ignore_ascii_case("webcal") || p.eq_ignore_ascii_case("webcals") => format!("https://{rest}"),
        Some(_) => s.to_string(),
        None if s.contains('.') && !s.contains(char::is_whitespace) => format!("https://{s}"),
        None => return None,
    };
    web::web_address(&s).map(|u| u.to_string())
}

pub fn host(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default()
}

/// What an address holds: the name it gives itself, and its events.
pub fn read(url: &str, etag: &str, modified: &str) -> Res<Option<(String, String, Vec<Item>)>> {
    let got = web::feed(url, etag, modified).map_err(away)?;
    if got.status == 304 {
        return Ok(None);
    }
    let text = web::html_text(&got);
    if !text.trim_start_matches('\u{feff}').trim_start().get(..15).is_some_and(|s| s.eq_ignore_ascii_case("BEGIN:VCALENDAR")) {
        return Err(Trouble::Refused("There's no calendar at that address.".into()));
    }
    let head = super::super::ics::parse(&text);
    let name = head.first().map(|c| [c.text("X-WR-CALNAME"), c.text("NAME")].into_iter().find(|n| !n.trim().is_empty()).unwrap_or_default()).unwrap_or_default();
    Ok(Some((name.trim().chars().take(80).collect(), format!("{}\n{}", got.etag, got.modified), Item::read_all(&text))))
}

pub fn look(c: &Connection, cal: &Cal) -> Res<()> {
    let (etag, modified) = cal.token.split_once('\n').unwrap_or(("", ""));
    let Some((name, token, items)) = read(&cal.url, etag, modified)? else {
        store::looked(c, cal.id, Some(&cal.token), "");
        return Ok(());
    };
    put(c, cal, &name, &token, &items);
    Ok(())
}

pub fn put(c: &Connection, cal: &Cal, name: &str, token: &str, items: &[Item]) {
    let seen = store::mark(c);
    let Ok(tx) = c.unchecked_transaction() else { return };
    for it in items {
        let remote = format!("{}{}", if it.task() { "t:" } else { "" }, it.uid());
        store::take(&tx, cal.id, &remote, "", it, seen);
    }
    store::drop_unseen(&tx, cal.id, seen);
    store::looked(&tx, cal.id, Some(token), "");
    if cal.name == cal.their_name && !name.is_empty() && name != cal.name {
        store::put_calendar(&tx, &Cal { name: name.into(), their_name: name.into(), ..cal.clone() });
    }
    let _ = tx.commit();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address("webcal://p01.tubcal.test/a.ics?k=1").unwrap(), "https://p01.tubcal.test/a.ics?k=1");
        assert_eq!(address("tubcal.test/a.ics").unwrap(), "https://tubcal.test/a.ics");
        assert!(address("dentist tuesday").is_none() && address("file:///etc/passwd").is_none());
        assert_eq!(host("https://www.tubcal.test/x"), "tubcal.test");
    }
}
