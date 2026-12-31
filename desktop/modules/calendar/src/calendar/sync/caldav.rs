//! CalDAV (RFC 4791): iCloud, Fastmail, Nextcloud, Radicale and most others.
//!
//! A look asks for what changed since the last (RFC 6578's sync-collection), or
//! where a server can't say, compares the tag of every event. Events come and go as
//! the text they are.

use super::super::event::Item;
use super::super::ics::{self, Comp};
use super::super::net::{Auth, Got, Res, Trouble, away, check, send, typed};
use super::super::store::{self, Account, Cal, Kept, Sync};
use super::super::tint;
use super::dav::{self, Node, escape};
use rusqlite::Connection;

pub struct Caldav {
    pub a: Account,
    pub password: String,
}

const XML: (&str, &str) = ("Content-Type", "application/xml; charset=utf-8");

/// Where a mail address keeps its calendars, for the services people use.
pub fn server_of(address: &str) -> Option<(&'static str, &'static str)> {
    let d = address.rsplit('@').next()?.to_ascii_lowercase();
    Some(match d.as_str() {
        "icloud.com" | "me.com" | "mac.com" => ("icloud", "https://caldav.icloud.com/"),
        "fastmail.com" | "fastmail.fm" | "fastmail.net" | "sent.com" | "messagingengine.com" => ("fastmail", "https://caldav.fastmail.com/"),
        "mailbox.org" => ("", "https://dav.mailbox.org/"),
        "posteo.de" | "posteo.net" | "posteo.org" | "posteo.eu" => ("", "https://posteo.de:8443/"),
        "gmx.net" | "gmx.de" | "gmx.at" | "gmx.ch" => ("", "https://caldav.gmx.net/"),
        "web.de" => ("", "https://caldav.web.de/"),
        "yahoo.com" | "yahoo.co.uk" | "yahoo.fr" | "yahoo.de" | "ymail.com" => ("", "https://caldav.calendar.yahoo.com/"),
        "aol.com" => ("", "https://caldav.aol.com/"),
        "zoho.com" | "zohomail.com" => ("", "https://calendar.zoho.com/"),
        "runbox.com" => ("", "https://dav.runbox.com/"),
        "disroot.org" => ("", "https://cloud.disroot.org/remote.php/dav/"),
        _ => return None,
    })
}

fn ask(a: &Account, password: &str, method: &str, url: &str, depth: &str, body: &str) -> Res<Got> {
    let auth = Auth::Basic(&a.login, password);
    let got = send(method, url, &auth, &[XML, ("Depth", depth), ("Accept", "application/xml, text/xml")], body.as_bytes())?;
    if got.status == 401 {
        return Err(Trouble::SignIn(match a.brand.as_str() {
            "icloud" => "iCloud doesn't accept this. It wants an app-specific password, not your Apple password.".into(),
            "fastmail" => "Fastmail doesn't accept this. It wants an app password made for calendars.".into(),
            _ => "The server doesn't accept this name and password.".into(),
        }));
    }
    Ok(got)
}

fn join(base: &str, href: &str) -> String {
    url::Url::parse(base).and_then(|b| b.join(href)).map(|u| u.to_string()).unwrap_or_default()
}

const WHO: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:current-user-principal/><d:principal-URL/><d:resourcetype/><c:calendar-home-set/></d:prop></d:propfind>"#;
const HOME: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-home-set/><c:calendar-user-address-set/><c:schedule-outbox-URL/><d:displayname/></d:prop></d:propfind>"#;
const LIST: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/" xmlns:s="http://calendarserver.org/ns/"><d:prop><d:resourcetype/><d:displayname/><a:calendar-color/><a:calendar-order/><c:supported-calendar-component-set/><d:current-user-privilege-set/><d:sync-token/><s:getctag/><s:source/></d:prop></d:propfind>"#;

/// Finds your calendars on a server from its address and your name: where the server
/// says they are (its well-known address), else at the address itself.
pub fn meet(a: &mut Account, password: &str) -> Res<()> {
    let given = typed(&a.server).map_err(Trouble::Refused)?;
    let mut tries = vec![];
    if given.path().len() > 1 {
        tries.push(given.to_string());
    }
    tries.push(join(given.as_str(), "/.well-known/caldav"));
    tries.push(join(given.as_str(), "/"));
    // where some keep it when the well-known address isn't set up
    for p in ["/remote.php/dav/", "/dav/", "/caldav/"] {
        tries.push(join(given.as_str(), p));
    }
    let mut worst = Trouble::Refused("There are no calendars at that address.".into());
    for t in tries {
        let got = match ask(a, password, "PROPFIND", &t, "0", WHO) {
            Ok(g) => g,
            // a wrong password is wrong everywhere
            Err(e @ Trouble::SignIn(_)) => return Err(e),
            Err(e @ Trouble::Away(_)) => {
                worst = e;
                // nothing answers at all: no other path will
                if given.path().len() <= 1 || t != given.as_str() {
                    break;
                }
                continue;
            }
            Err(e) => {
                worst = e;
                continue;
            }
        };
        if got.status != 207 {
            continue;
        }
        let sends = got.head("dav").contains("calendar-auto-schedule");
        let Ok(n) = dav::read(&got.body) else { continue };
        let rows = dav::rows(&n);
        let Some(r) = rows.first() else { continue };
        let href = |n: Option<&Node>| n.and_then(|n| n.find("href")).map(|h| h.text.trim().to_string()).filter(|h| !h.is_empty());
        let principal = href(r.props.kid("current-user-principal")).or_else(|| href(r.props.kid("principal-url")));
        let is_calendar = r.props.kid("resourcetype").is_some_and(|t| t.kid("calendar").is_some());
        if let Some(p) = principal {
            let p = join(&got.url, &p);
            let who = ask(a, password, "PROPFIND", &p, "0", HOME)?;
            if who.status == 207 {
                let n = dav::read(&who.body)?;
                let rows = dav::rows(&n);
                if let Some(r) = rows.first()
                    && let Some(home) = href(r.props.kid("calendar-home-set"))
                {
                    a.server = join(&who.url, &home);
                    a.sends = sends || who.head("dav").contains("calendar-auto-schedule") || r.props.kid("schedule-outbox-url").is_some_and(|u| u.find("href").is_some());
                    let mut mine: Vec<String> = r.props.kid("calendar-user-address-set").map(|s| s.all("href").filter_map(|h| h.text.trim().strip_prefix("mailto:").map(str::to_lowercase)).collect()).unwrap_or_default();
                    if a.login.contains('@') && !mine.contains(&a.login.to_lowercase()) {
                        mine.push(a.login.to_lowercase());
                    }
                    a.mine = mine;
                    return Ok(());
                }
            }
        }
        if is_calendar || r.props.kid("calendar-home-set").is_some_and(|h| h.find("href").is_some()) {
            a.server = href(r.props.kid("calendar-home-set")).map_or(got.url.clone(), |h| join(&got.url, &h));
            a.sends = sends;
            if a.login.contains('@') {
                a.mine = vec![a.login.to_lowercase()];
            }
            return Ok(());
        }
    }
    Err(worst)
}

impl Caldav {
    fn ask(&self, method: &str, url: &str, depth: &str, body: &str) -> Res<Got> {
        ask(&self.a, &self.password, method, url, depth, body)
    }

    fn who(&self) -> &str {
        match self.a.brand.as_str() {
            "icloud" => "iCloud",
            "fastmail" => "Fastmail",
            "nextcloud" => "Nextcloud",
            _ => "The server",
        }
    }

    /// The events at some addresses, many at a time.
    fn fetch(&self, c: &Connection, cal: &Cal, hrefs: &[String], seen: i64) -> Res<()> {
        for part in hrefs.chunks(60) {
            let list: String = part.iter().map(|h| format!("<d:href>{}</d:href>", escape(h))).collect();
            let body = format!(r#"<?xml version="1.0" encoding="utf-8"?><c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop>{list}</c:calendar-multiget>"#);
            let got = check(self.ask("REPORT", &cal.remote, "1", &body)?, self.who())?;
            let n = dav::read(&got.body)?;
            let tx = c.unchecked_transaction().map_err(|_| away("The calendar's file is busy."))?;
            for r in dav::rows(&n) {
                if r.status == 404 {
                    store::drop_remote(&tx, cal.id, &path_of(&r.href));
                    continue;
                }
                let Some(data) = r.props.kid("calendar-data") else { continue };
                let etag = r.props.kid("getetag").map(|e| e.text.trim().to_string()).unwrap_or_default();
                if let Some(it) = one(&data.text) {
                    store::take(&tx, cal.id, &path_of(&r.href), &etag, &it, seen);
                }
            }
            let _ = tx.commit();
        }
        Ok(())
    }

    /// Every event's tag, for a server that can't say what changed.
    fn compare(&self, c: &Connection, cal: &Cal, seen: i64) -> Res<()> {
        let body = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:getetag/><d:resourcetype/></d:prop></d:propfind>"#;
        let got = check(self.ask("PROPFIND", &cal.remote, "1", body)?, self.who())?;
        let n = dav::read(&got.body)?;
        let ours = store::tags(c, cal.id);
        let mut want = Vec::new();
        let mut there = std::collections::HashSet::new();
        for r in dav::rows(&n) {
            if r.props.kid("resourcetype").is_some_and(|t| t.kid("collection").is_some()) || path_of(&r.href) == path_of(&cal.remote) {
                continue;
            }
            let p = path_of(&r.href);
            let etag = r.props.kid("getetag").map(|e| e.text.trim().to_string()).unwrap_or_default();
            if etag.is_empty() || ours.get(&p) != Some(&etag) {
                want.push(r.href.clone());
            }
            there.insert(p);
        }
        for gone in ours.keys().filter(|k| !there.contains(*k)) {
            store::drop_remote(c, cal.id, gone);
        }
        self.fetch(c, cal, &want, seen)
    }

    fn get(&self, cal: &Cal, path: &str) -> Res<(String, Item)> {
        let got = check(send("GET", &join(&cal.remote, path), &Auth::Basic(&self.a.login, &self.password), &[("Accept", "text/calendar")], &[])?, self.who())?;
        let it = one(&got.text()).ok_or_else(|| away("The server's copy can't be read."))?;
        Ok((got.head("etag").to_string(), it))
    }
}

/// Servers write the same address in several ways: with the host or not, `@` or `%40`.
fn path_of(href: &str) -> String {
    let p = if href.contains("://") { url::Url::parse(href).map(|u| u.path().to_string()).unwrap_or_else(|_| href.to_string()) } else { href.to_string() };
    let mut out = String::with_capacity(p.len());
    let b = p.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // what doesn't need to be written as %xx isn't
        if b[i] == b'%'
            && let Some(v) = p.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            if v.is_ascii_alphanumeric() || b"-._~@:!$'()*+,;=".contains(&v) {
                out.push(v as char);
            } else {
                out.push_str(&format!("%{v:02X}"));
            }
            i += 3;
            continue;
        }
        if b[i].is_ascii() && b[i] != b' ' {
            out.push(b[i] as char);
        } else {
            out.push_str(&format!("%{:02X}", b[i]));
        }
        i += 1;
    }
    out
}

fn one(text: &str) -> Option<Item> {
    Item::read(text)
}

impl super::Remote for Caldav {
    fn calendars(&self) -> Res<Vec<Cal>> {
        let got = check(self.ask("PROPFIND", &self.a.server, "1", LIST)?, self.who())?;
        let n = dav::read(&got.body)?;
        let mut out: Vec<(i64, Cal)> = Vec::new();
        for r in dav::rows(&n) {
            let Some(t) = r.props.kid("resourcetype") else { continue };
            if t.kid("calendar").is_none() || t.kid("schedule-inbox").is_some() || t.kid("schedule-outbox").is_some() {
                continue;
            }
            let comps: Vec<String> = r.props.kid("supported-calendar-component-set").map(|s| s.all("comp").map(|c| c.attr("name").to_ascii_uppercase()).collect()).unwrap_or_default();
            let has = |n: &str| comps.is_empty() || comps.iter().any(|c| c == n);
            if !has("VEVENT") && !has("VTODO") {
                continue;
            }
            let rights = r.props.kid("current-user-privilege-set");
            let may = |n: &str| rights.is_none_or(|s| s.all("privilege").any(|p| p.kid(n).is_some() || p.kid("all").is_some() || p.kid("write").is_some()));
            let name = r.props.kid("displayname").map(|d| d.text.trim().to_string()).filter(|n| !n.is_empty());
            let url = join(&got.url, &r.href);
            let last = path_of(&r.href).trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
            let order = r.props.kid("calendar-order").and_then(|o| o.text.trim().parse().ok()).unwrap_or(1000);
            out.push((
                order,
                Cal {
                    remote: url,
                    name: name.unwrap_or(if last.is_empty() { "Calendar".into() } else { last }),
                    their_tint: r.props.kid("calendar-color").map_or(0, |c| tint::near(&c.text)),
                    shown: true,
                    events: has("VEVENT"),
                    tasks: has("VTODO"),
                    fixed: !may("bind") && !may("write-content"),
                    remind: true,
                    ..Default::default()
                },
            ));
        }
        out.sort_by_key(|(o, _)| *o);
        Ok(out.into_iter().map(|(_, c)| c).collect())
    }

    fn look(&self, c: &Connection, cal: &Cal, seen: i64) -> Res<String> {
        // "sync:…", "tag:…": how this server is asked, and from where on
        if !cal.token.starts_with("tag:") {
            let mut token = cal.token.strip_prefix("sync:").unwrap_or("").to_string();
            let whole = token.is_empty();
            let mut want: Vec<String> = Vec::new();
            for round in 0..200 {
                let body = format!(r#"<?xml version="1.0" encoding="utf-8"?><d:sync-collection xmlns:d="DAV:"><d:sync-token>{}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"#, escape(&token));
                let got = self.ask("REPORT", &cal.remote, "0", &body)?;
                if got.status == 404 {
                    return Err(Trouble::Gone);
                }
                if got.status != 207 {
                    if whole && round == 0 && got.status < 500 {
                        // it can't: the other way, from now on
                        want.clear();
                        token.clear();
                        break;
                    }
                    if !whole && matches!(got.status, 400 | 403 | 409 | 410 | 412) {
                        return Err(Trouble::Gone);
                    }
                    check(got, self.who())?;
                    return Err(away("The server's answer isn't one."));
                }
                let n = dav::read(&got.body)?;
                let mut more = false;
                let ours = store::tags(c, cal.id);
                for r in dav::rows(&n) {
                    let p = path_of(&r.href);
                    if p == path_of(&cal.remote) || p.ends_with('/') {
                        more |= r.status == 507;
                        continue;
                    }
                    if r.status == 404 || r.status == 410 {
                        store::drop_remote(c, cal.id, &p);
                        continue;
                    }
                    let etag = r.props.kid("getetag").map(|e| e.text.trim().to_string()).unwrap_or_default();
                    // your own change comes back with the tag it was given
                    if whole || etag.is_empty() || ours.get(&p) != Some(&etag) {
                        want.push(r.href);
                    }
                }
                let next = n.kid("multistatus").and_then(|m| m.kid("sync-token")).map(|t| t.text.trim().to_string()).unwrap_or_default();
                if next.is_empty() {
                    token.clear();
                    break;
                }
                let same = next == token;
                token = next;
                if !more || same {
                    self.fetch(c, cal, &want, seen)?;
                    if whole {
                        store::drop_unseen(c, cal.id, seen);
                    }
                    return Ok(format!("sync:{token}"));
                }
            }
        }
        // the collection's own tag says whether anything changed at all
        let body = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:" xmlns:s="http://calendarserver.org/ns/"><d:prop><s:getctag/><d:sync-token/></d:prop></d:propfind>"#;
        let got = check(self.ask("PROPFIND", &cal.remote, "0", body)?, self.who())?;
        let n = dav::read(&got.body)?;
        let rows = dav::rows(&n);
        let tag = rows.first().and_then(|r| r.props.kid("getctag").or_else(|| r.props.kid("sync-token"))).map(|t| t.text.trim().to_string()).unwrap_or_default();
        let token = format!("tag:{tag}");
        if tag.is_empty() || token != cal.token {
            self.compare(c, cal, seen)?;
        }
        Ok(token)
    }

    fn send(&self, c: &Connection, cal: &Cal, k: &Kept) -> Res<()> {
        let auth = Auth::Basic(&self.a.login, &self.password);
        if k.state == Sync::Gone {
            let url = join(&cal.remote, &k.remote);
            let tag = [("If-Match", k.etag.as_str())];
            let mut got = send("DELETE", &url, &auth, if k.etag.is_empty() { &[] } else { &tag }, &[])?;
            if got.status == 412 {
                // somebody changed it meanwhile; it goes all the same
                got = send("DELETE", &url, &auth, &[], &[])?;
            }
            match check(got, self.who()) {
                Ok(_) | Err(Trouble::Gone) => store::remove(c, k.id),
                Err(e) => return Err(e),
            }
            return Ok(());
        }
        let it = Item::read(&k.text).ok_or_else(|| Trouble::Refused("It can't be read any more.".into()))?;
        let new = k.remote.is_empty();
        let path = if new { path_of(&format!("{}/{}.ics", path_of(&cal.remote).trim_end_matches('/'), file_of(&k.uid))) } else { k.remote.clone() };
        let url = join(&cal.remote, &path);
        let cond = if new { ("If-None-Match", "*") } else { ("If-Match", k.etag.as_str()) };
        let mut heads = vec![("Content-Type", "text/calendar; charset=utf-8")];
        if new || !k.etag.is_empty() {
            heads.push(cond);
        }
        let got = send("PUT", &url, &auth, &heads, outward(&it).as_bytes())?;
        if got.status == 412 || got.status == 404 || got.status == 410 {
            return match self.get(cal, &path) {
                Ok((etag, theirs)) => {
                    // theirs comes in under yours, and it's sent again
                    store::take(c, cal.id, &path, &etag, &theirs, 0);
                    Err(Trouble::Changed)
                }
                Err(Trouble::Gone) if !new => {
                    store::drop_remote(c, cal.id, &path);
                    Err(Trouble::Changed)
                }
                Err(e) => Err(e),
            };
        }
        let got = check(got, self.who())?;
        let etag = got.head("etag").to_string();
        // a server that changed something (or won't say) is asked how it is now
        let (etag, it) = if etag.is_empty() || etag.starts_with("W/") || !it.events[0].guests.is_empty() { self.get(cal, &path)? } else { (etag, it) };
        store::sent(c, k, &path, &etag, &it);
        Ok(())
    }
}

/// A file's name from a UID, whatever's in it.
fn file_of(uid: &str) -> String {
    let s: String = uid.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@')).take(120).collect();
    if s.len() < 6 { super::super::event::new_uid() } else { s }
}

/// As it goes to others: without what's only Tubcal's.
pub fn outward(it: &Item) -> String {
    let mut t = it.tree.clone();
    if it.copied().is_some() {
        // a server that writes to the people in an event leaves these alone (RFC 6638)
        for p in t.comps.iter_mut().flat_map(|c| &mut c.props).filter(|p| p.name == "ATTENDEE" || p.name == "ORGANIZER") {
            p.params.retain(|x| x.0 != "SCHEDULE-AGENT");
            p.params.push(("SCHEDULE-AGENT".into(), vec!["NONE".into()]));
        }
    }
    clean(&mut t);
    t.write()
}

pub fn clean(t: &mut Comp) {
    // a stored event isn't a message about one
    t.props.retain(|p| p.name != "METHOD" && !p.name.starts_with("X-TUBCAL-ID"));
    for c in &mut t.comps {
        c.props.retain(|p: &ics::Prop| !p.name.starts_with("X-TUBCAL-ID"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_address_however_its_written() {
        assert_eq!(path_of("https://dav.tubcal.test/me%40x/Caf%C3%A9 1.ics"), "/me@x/Caf%C3%A9%201.ics");
        assert_eq!(path_of("/me@x/Caf%c3%a9%201.ics"), "/me@x/Caf%C3%A9%201.ics");
        assert_eq!(join("https://dav.tubcal.test/me/work/", "/me/work/a.ics"), "https://dav.tubcal.test/me/work/a.ics");
        assert_eq!(file_of("a/b/../c-1234"), "ab..c-1234");
    }

    #[test]
    fn servers_by_the_address() {
        assert_eq!(server_of("ann@icloud.com").unwrap().0, "icloud");
        assert!(server_of("ann@tubcal.test").is_none());
    }
}
