//! Talking to the server that keeps your mail (IMAP): signing in, the
//! folders and what each is for, bringing the copy here up to date, and
//! the changes you make (read, starred, moved, deleted, a sent copy kept).

use super::account::{Account, Kind};
use super::net::{self, MailError, Stream, Trouble};
use super::parse;
use super::store::{self, Flags, Folder};
use imap::types::Flag;
use rusqlite::Connection;
use std::collections::HashMap;
use std::time::Duration;

/// A server's words, short enough to show.
pub fn short(s: &str) -> String {
    let t: String = s.trim().chars().filter(|c| !c.is_control()).collect();
    let t = t.trim_start_matches("* ").trim_start_matches("OK ").trim();
    if t.chars().count() > 160 { format!("{}…", t.chars().take(160).collect::<String>()) } else { t.to_string() }
}

fn fail(e: imap::Error) -> MailError {
    match e {
        imap::Error::Io(e) => MailError::network(format!("The connection broke ({e}).")),
        imap::Error::ConnectionLost => MailError::network("The connection was lost."),
        imap::Error::Bye(b) => MailError::network(format!("The server closed the connection: {}", short(&b.information))),
        imap::Error::No(n) => MailError::server(short(&n.information)),
        imap::Error::Bad(b) => MailError::server(format!("The server didn't understand: {}", short(&b.information))),
        imap::Error::Parse(_) => MailError::server("The server's answer couldn't be read."),
        e => MailError::server(short(&e.to_string())),
    }
}

struct XOAuth2 {
    user: String,
    token: String,
}

impl imap::Authenticator for XOAuth2 {
    type Response = String;
    fn process(&self, challenge: &[u8]) -> String {
        // a challenge after the first answer is the server's error, in JSON;
        // an empty answer lets it finish with NO
        if challenge.is_empty() { format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.token) } else { String::new() }
    }
}

pub struct Imap {
    s: imap::Session<Stream>,
    pub moves: bool,
    pub uidplus: bool,
    pub idle: bool,
    pub special_use: bool,
    line: Option<std::net::TcpStream>,
    selected: Option<String>,
}

fn sign_in_words(a: &Account, server_said: &str) -> String {
    let said = short(server_said);
    match a.kind {
        Kind::Gmail => format!("Gmail turned the sign-in down ({said}). It wants an app password, made at myaccount.google.com/apppasswords, not your usual one."),
        Kind::Proton => format!("Bridge turned the sign-in down ({said}). Use the password Bridge shows for this address, not your Proton password."),
        Kind::Outlook => format!("Outlook turned the sign-in down ({said}). Sign in again from Settings → Mail."),
        Kind::Imap => format!("The server turned the sign-in down ({said}). Check the user name and password."),
    }
}

pub fn connect(a: &Account) -> Result<Imap, MailError> {
    let (stream, greeted) = net::imap_stream(&a.imap, &a.pin_imap)?;
    let line = stream.line();
    let mut client = imap::Client::new(stream);
    if !greeted {
        let g = client.read_greeting().map_err(fail)?;
        let g = String::from_utf8_lossy(&g).to_string();
        if g.starts_with("* BYE") || g.starts_with("* NO") {
            return Err(MailError::network(format!("The server won't take a connection now: {}", short(&g))));
        }
    }
    let user = a.login_name().to_string();
    let session = if a.oauth() {
        let token = super::oauth::access_token(a)?;
        client.authenticate("XOAUTH2", &XOAuth2 { user, token }).map_err(|(e, _)| match e {
            imap::Error::No(n) => MailError::new(Trouble::SignIn, sign_in_words(a, &n.information)),
            e => fail(e),
        })?
    } else {
        let Some(pw) = super::secret::get(&a.id, "password") else {
            return Err(MailError::new(Trouble::SignIn, "There's no password saved for this account. Add it in Settings → Mail."));
        };
        client.login(&user, &pw).map_err(|(e, _)| match e {
            imap::Error::No(n) => MailError::new(Trouble::SignIn, sign_in_words(a, &n.information)),
            e => fail(e),
        })?
    };
    let mut me = Imap { s: session, moves: false, uidplus: false, idle: false, special_use: false, line, selected: None };
    if let Ok(caps) = me.s.capabilities() {
        me.moves = caps.has_str("MOVE");
        me.uidplus = caps.has_str("UIDPLUS");
        me.idle = caps.has_str("IDLE");
        me.special_use = caps.has_str("SPECIAL-USE");
    }
    Ok(me)
}

impl Imap {
    /// The connection under it, to hang up on a wait from another thread.
    pub fn line(&self) -> Option<std::net::TcpStream> {
        self.line.as_ref()?.try_clone().ok()
    }

    pub fn logout(mut self) {
        let _ = self.s.logout();
    }

    pub fn noop(&mut self) -> Result<(), MailError> {
        self.s.noop().map_err(fail)
    }

    fn select(&mut self, path: &str) -> Result<imap::types::Mailbox, MailError> {
        let mb = self.s.select(path).map_err(fail)?;
        self.selected = Some(path.to_string());
        Ok(mb)
    }

    fn ensure(&mut self, path: &str) -> Result<(), MailError> {
        if self.selected.as_deref() != Some(path) {
            self.select(path)?;
        }
        Ok(())
    }

    // ── folders ─────────────────────────────────────────────────────────

    pub fn folders(&mut self) -> Result<Vec<Folder>, MailError> {
        let names = self.s.list(Some(""), Some("*")).map_err(fail)?;
        let mut out = Vec::new();
        for n in names.iter() {
            let raw = n.name().to_string();
            let delim = n.delimiter().unwrap_or("/").to_string();
            let mut selectable = true;
            let mut role = String::new();
            for at in n.attributes() {
                use imap_proto::NameAttribute as A;
                match at {
                    A::NoSelect => selectable = false,
                    A::Sent => role = "sent".into(),
                    A::Drafts => role = "drafts".into(),
                    A::Archive => role = "archive".into(),
                    A::Junk => role = "junk".into(),
                    A::Trash => role = "trash".into(),
                    A::All => role = "all".into(),
                    A::Flagged => role = "flagged".into(),
                    A::Extension(e) if e.eq_ignore_ascii_case("\\Important") => role = "important".into(),
                    A::Extension(e) if e.eq_ignore_ascii_case("\\NonExistent") => selectable = false,
                    _ => {}
                }
            }
            if raw.eq_ignore_ascii_case("INBOX") {
                role = "inbox".into();
            }
            let shown = shown_path(&raw, &delim);
            let depth = shown.matches(delim.as_str()).count() as i64;
            let name = shown.rsplit(delim.as_str()).next().unwrap_or(&shown).to_string();
            out.push(Folder { path: raw, name, role, delim, depth, selectable, ..Default::default() });
        }
        // servers without SPECIAL-USE: the usual names
        for want in ["sent", "drafts", "archive", "junk", "trash"] {
            if out.iter().any(|f| f.role == want) {
                continue;
            }
            if let Some(f) = out.iter_mut().filter(|f| f.role.is_empty() && f.selectable).find(|f| guess_role(&f.path, &f.delim) == want) {
                f.role = want.into();
            }
        }
        Ok(out)
    }

    /// Unread and total, for a folder that isn't kept here.
    pub fn status(&mut self, path: &str) -> Result<(i64, i64), MailError> {
        let mb = self.s.status(path, "(MESSAGES UNSEEN)").map_err(fail)?;
        Ok((mb.unseen.unwrap_or(0) as i64, mb.exists as i64))
    }

    // ── bringing a folder up to date ───────────────────────────────────

    /// Brings the copy of one folder up to date: mail gone from the server
    /// goes here too, flags changed elsewhere change here, mail new since
    /// `since` (or all of it) comes in, newest first. `fresh` gets the new
    /// unread mail's rows, for a notification. `progress` is called after
    /// each batch.
    pub fn sync(&mut self, db: &Connection, a: &Account, f: &Folder, since: Option<i64>, fresh: &mut Vec<i64>, progress: &mut dyn FnMut()) -> Result<usize, MailError> {
        let mb = self.select(&f.path)?;
        let validity = mb.uid_validity.unwrap_or(0) as i64;
        let next = mb.uid_next.unwrap_or(0) as i64;
        if f.uidvalidity != 0 && validity != 0 && f.uidvalidity != validity {
            store::wipe_folder(db, &a.id, &f.path);
        }
        let first_look = f.synced == 0 || (f.uidvalidity != validity);
        let known = store::known(db, &a.id, &f.path);
        if mb.exists == 0 {
            store::remove(db, &known.values().map(|(id, _)| *id).collect::<Vec<_>>());
            store::set_folder_state(db, &a.id, &f.path, validity, next);
            store::set_counts(db, &a.id, &f.path, 0, 0);
            return Ok(0);
        }
        // what's still there, and its flags
        if !known.is_empty() {
            let mut uids: Vec<u32> = known.keys().copied().collect();
            uids.sort_unstable();
            let mut present: HashMap<u32, Flags> = HashMap::new();
            for chunk in uids.chunks(2000) {
                let got = self.s.uid_fetch(uid_set(chunk), "(UID FLAGS)").map_err(fail)?;
                for m in got.iter() {
                    if let Some(u) = m.uid {
                        present.insert(u, flags_of(m.flags()));
                    }
                }
            }
            let mut gone = Vec::new();
            let tx = db.unchecked_transaction().ok();
            for (uid, (id, was)) in &known {
                match present.get(uid) {
                    None => gone.push(*id),
                    Some(now) if now != was => store::set_flags(db, *id, *now),
                    _ => {}
                }
            }
            if let Some(tx) = tx {
                let _ = tx.commit();
            }
            store::remove(db, &gone);
        }
        // what's new
        let query = match since {
            Some(t) => format!("SINCE {}", imap_date(t)),
            None => "ALL".into(),
        };
        let found = self.s.uid_search(&query).map_err(fail)?;
        let mut new: Vec<u32> = found.into_iter().filter(|u| !known.contains_key(u)).collect();
        new.sort_unstable_by(|a, b| b.cmp(a));
        let overrides = store::pile_overrides(db);
        let mut added = 0;
        for batch in new.chunks(60) {
            let got = self.s.uid_fetch(uid_set(batch), "(UID FLAGS RFC822.SIZE INTERNALDATE BODYSTRUCTURE BODY.PEEK[HEADER])").map_err(fail)?;
            let _ = db.execute_batch("BEGIN");
            for m in got.iter() {
                let Some(uid) = m.uid else { continue };
                let mut h = parse::head(m.header().unwrap_or_default());
                if h.date == 0 {
                    h.date = m.internal_date().map(|d| d.timestamp()).unwrap_or_else(crate::fmt::now);
                }
                let flags = flags_of(m.flags());
                let attach = m.bodystructure().is_some_and(has_files);
                let mine = a.is_mine(&h.from.addr);
                let pile = if mine || f.role == "sent" {
                    parse::PEOPLE
                } else if let Some(p) = overrides.get(&h.from.addr.to_ascii_lowercase()) {
                    *p
                } else {
                    let p = parse::pile(&h);
                    if p != parse::PEOPLE && store::written_to(db, &h.from.addr) && h.unsub.is_empty() { parse::PEOPLE } else { p }
                };
                if let Ok(id) = store::insert(db, &a.id, &f.path, uid, flags, m.size.unwrap_or(0) as i64, attach, &h, pile) {
                    if id > 0 {
                        added += 1;
                        let mut to = h.to.clone();
                        to.extend(h.cc.iter().cloned());
                        store::note_people(db, &h.from, &to, mine, h.date);
                        if f.role == "inbox" && !flags.seen && !first_look && !mine {
                            fresh.push(id);
                        }
                    }
                }
            }
            let _ = db.execute_batch("COMMIT");
            progress();
        }
        store::set_folder_state(db, &a.id, &f.path, validity, next);
        let unread = store::unread_here(db, &a.id, &f.path);
        store::set_counts(db, &a.id, &f.path, unread, mb.exists as i64);
        Ok(added)
    }

    /// Whole mail for rows that only have their headers here.
    pub fn bodies(&mut self, db: &Connection, a: &Account, path: &str, rows: &[(i64, u32)]) -> Result<(), MailError> {
        if rows.is_empty() {
            return Ok(());
        }
        self.ensure(path)?;
        let by_uid: HashMap<u32, i64> = rows.iter().map(|(id, uid)| (*uid, *id)).collect();
        let uids: Vec<u32> = rows.iter().map(|(_, u)| *u).collect();
        for batch in uids.chunks(10) {
            let got = self.s.uid_fetch(uid_set(batch), "(UID BODY.PEEK[])").map_err(fail)?;
            for m in got.iter() {
                let (Some(uid), Some(raw)) = (m.uid, m.body()) else { continue };
                if let Some(id) = by_uid.get(&uid) {
                    keep_body(db, *id, raw);
                }
            }
        }
        let _ = a;
        Ok(())
    }

    pub fn body(&mut self, path: &str, uid: u32) -> Result<Option<Vec<u8>>, MailError> {
        self.ensure(path)?;
        let got = self.s.uid_fetch(uid.to_string(), "(UID BODY.PEEK[])").map_err(fail)?;
        Ok(got.iter().find(|m| m.uid == Some(uid)).and_then(|m| m.body()).map(<[u8]>::to_vec))
    }

    // ── your changes ────────────────────────────────────────────────────

    /// `+FLAGS` or `-FLAGS` on mail in one folder.
    pub fn flag(&mut self, path: &str, uids: &[u32], flag: &str, on: bool) -> Result<(), MailError> {
        if uids.is_empty() {
            return Ok(());
        }
        self.ensure(path)?;
        let op = if on { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
        self.s.uid_store(uid_set(uids), format!("{op} ({flag})")).map_err(fail)?;
        Ok(())
    }

    /// Moves mail to another folder. Returns the new UIDs, by the old ones,
    /// when the server says them.
    pub fn move_to(&mut self, path: &str, uids: &[u32], to: &str) -> Result<HashMap<u32, u32>, MailError> {
        if uids.is_empty() || path == to {
            return Ok(HashMap::new());
        }
        self.ensure(path)?;
        let set = uid_set(uids);
        let target = quote(to);
        let said = if self.moves {
            self.s.run(format!("UID MOVE {set} {target}")).map_err(fail)?.0
        } else {
            let said = self.s.run(format!("UID COPY {set} {target}")).map_err(fail)?.0;
            self.s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").map_err(fail)?;
            if self.uidplus {
                self.s.uid_expunge(&set).map_err(fail)?;
            } else {
                self.s.expunge().map_err(fail)?;
            }
            said
        };
        Ok(copyuid(&String::from_utf8_lossy(&said)))
    }

    /// Gone for good: marked deleted and expunged.
    pub fn destroy(&mut self, path: &str, uids: &[u32]) -> Result<(), MailError> {
        if uids.is_empty() {
            return Ok(());
        }
        self.ensure(path)?;
        let set = uid_set(uids);
        self.s.uid_store(&set, "+FLAGS.SILENT (\\Deleted)").map_err(fail)?;
        if self.uidplus {
            self.s.uid_expunge(&set).map_err(fail)?;
        } else {
            self.s.expunge().map_err(fail)?;
        }
        Ok(())
    }

    /// Puts a mail in a folder (a sent copy, a draft). Returns its UID when
    /// the server says it.
    pub fn append(&mut self, path: &str, raw: &[u8], draft: bool) -> Result<Option<u32>, MailError> {
        let mut flags = vec![Flag::Seen];
        if draft {
            flags.push(Flag::Draft);
        }
        let done = self.s.append(path, raw).flags(flags).finish().map_err(fail)?;
        self.selected = None;
        Ok(done.uids.and_then(|u| u.into_iter().next()).and_then(|m| match m {
            imap_proto::UidSetMember::Uid(u) => Some(u),
            imap_proto::UidSetMember::UidRange(r) => Some(*r.start()),
        }))
    }

    /// Waits on a folder for news (IDLE) up to `wait`. True when something
    /// changed.
    pub fn wait(&mut self, path: &str, wait: Duration) -> Result<bool, MailError> {
        self.select(path)?;
        let mut h = self.s.idle();
        h.timeout(wait);
        h.keepalive(false);
        let out = h.wait_while(imap::extensions::idle::stop_on_any).map_err(fail)?;
        Ok(out == imap::extensions::idle::WaitOutcome::MailboxChanged)
    }
}

/// Parses a whole mail and keeps it, with its snippet and what search reads.
pub fn keep_body(db: &Connection, id: i64, raw: &[u8]) {
    let l = parse::letter(raw);
    let snippet = parse::snippet(&l);
    let mut people = format!("{} {}", l.head.from.name, l.head.from.addr);
    for p in l.head.to.iter().chain(l.head.cc.iter()) {
        people.push(' ');
        people.push_str(&p.name);
        people.push(' ');
        people.push_str(&p.addr);
    }
    store::put_body(db, id, raw, &snippet, &l.head.subject, &people, &parse::search_text(&l));
    // the header fetch can't see attachments a server's BODYSTRUCTURE hid
    if l.files.iter().any(|f| !f.inline) {
        let _ = db.execute("UPDATE messages SET attach = 1 WHERE id = ?1", [id]);
    }
}

fn flags_of(f: &[Flag]) -> Flags {
    let mut out = Flags::default();
    for x in f {
        match x {
            Flag::Seen => out.seen = true,
            Flag::Flagged => out.flagged = true,
            Flag::Answered => out.answered = true,
            Flag::Draft => out.draft = true,
            _ => {}
        }
    }
    out
}

/// Anything in the mail that isn't its words, or a picture inside them.
fn has_files(b: &imap_proto::types::BodyStructure) -> bool {
    use imap_proto::types::BodyStructure as B;
    let attached = |c: &imap_proto::types::BodyContentCommon| c.disposition.as_ref().is_some_and(|d| d.ty.eq_ignore_ascii_case("attachment"));
    match b {
        B::Multipart { bodies, common, .. } => {
            // the pictures of a multipart/related belong to its HTML
            if common.ty.subtype.eq_ignore_ascii_case("related") {
                bodies.iter().skip(1).any(|p| match p {
                    B::Basic { common, .. } => attached(common) || !common.ty.ty.eq_ignore_ascii_case("image"),
                    other => has_files(other),
                }) || bodies.first().is_some_and(has_files)
            } else {
                bodies.iter().any(has_files)
            }
        }
        B::Text { common, .. } => attached(common) || common.ty.subtype.eq_ignore_ascii_case("calendar"),
        B::Basic { common, .. } => {
            let t = common.ty.ty.to_ascii_lowercase();
            !(t == "image" && common.disposition.as_ref().is_some_and(|d| d.ty.eq_ignore_ascii_case("inline"))) && t != "multipart"
        }
        B::Message { .. } => true,
    }
}

/// `1:3,7,9:12`.
pub fn uid_set(uids: &[u32]) -> String {
    let mut v: Vec<u32> = uids.to_vec();
    v.sort_unstable();
    v.dedup();
    let mut out = String::new();
    let mut i = 0;
    while i < v.len() {
        let start = v[i];
        let mut end = start;
        while i + 1 < v.len() && v[i + 1] == end + 1 {
            i += 1;
            end = v[i];
        }
        if !out.is_empty() {
            out.push(',');
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}:{end}"));
        }
        i += 1;
    }
    out
}

fn expand(set: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for part in set.split(',') {
        match part.split_once(':') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) {
                    let (lo, hi) = (a.min(b), a.max(b));
                    if hi - lo < 100_000 {
                        out.extend(lo..=hi);
                    }
                }
            }
            None => {
                if let Ok(a) = part.parse() {
                    out.push(a);
                }
            }
        }
    }
    out
}

/// `[COPYUID <validity> <from> <to>]`: old UID → new UID.
fn copyuid(said: &str) -> HashMap<u32, u32> {
    let Some(at) = said.find("COPYUID ") else { return HashMap::new() };
    let rest = &said[at + 8..];
    let end = rest.find(']').unwrap_or(rest.len());
    let parts: Vec<&str> = rest[..end].split_whitespace().collect();
    if parts.len() < 3 {
        return HashMap::new();
    }
    let (from, to) = (expand(parts[1]), expand(parts[2]));
    if from.len() != to.len() {
        return HashMap::new();
    }
    from.into_iter().zip(to).collect()
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn imap_date(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.format("%d-%b-%Y").to_string()).unwrap_or_else(|| "01-Jan-1970".into())
}

/// A folder's path as people read it: modified UTF-7 decoded, and a
/// leading "INBOX." that some servers put before every folder taken off.
pub fn shown_path(raw: &str, delim: &str) -> String {
    let d = utf7_decode(raw);
    let prefix = format!("INBOX{delim}");
    if !delim.is_empty() && d.len() > prefix.len() && d[..prefix.len()].eq_ignore_ascii_case(&prefix) {
        return d[prefix.len()..].to_string();
    }
    d
}

fn guess_role(raw: &str, delim: &str) -> &'static str {
    let shown = shown_path(raw, delim).to_lowercase();
    let last = shown.rsplit(delim).next().unwrap_or(&shown).trim().to_string();
    match last.as_str() {
        "sent" | "sent items" | "sent messages" | "sent mail" | "gesendet" | "gesendete elemente" | "envoyés" | "enviados" => "sent",
        "drafts" | "draft" | "entwürfe" | "brouillons" | "borradores" => "drafts",
        "archive" | "archives" | "archiv" => "archive",
        "junk" | "spam" | "junk e-mail" | "junk email" | "bulk mail" | "junk mail" => "junk",
        "trash" | "deleted items" | "deleted messages" | "bin" | "papierkorb" | "corbeille" | "deleted" => "trash",
        _ => "",
    }
}

/// IMAP's modified UTF-7 (RFC 3501 5.1.3): `&` + base64 of UTF-16 with
/// `,` for `/`, up to `-`.
pub fn utf7_decode(s: &str) -> String {
    use base64::Engine;
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let chunk = &after[..end];
        if chunk.is_empty() {
            out.push('&');
        } else {
            let b64 = chunk.replace(',', "/");
            match base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64.trim_end_matches('=')) {
                Ok(bytes) => {
                    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                    out.push_str(&String::from_utf16_lossy(&units));
                }
                Err(_) => {
                    out.push('&');
                    out.push_str(chunk);
                    out.push('-');
                }
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Folder names out to the server (folders made here would need it; the
/// tests check it against `utf7_decode`).
#[cfg(test)]
pub fn utf7_encode(s: &str) -> String {
    use base64::Engine;
    let mut out = String::new();
    let mut run: Vec<u16> = Vec::new();
    let flush = |run: &mut Vec<u16>, out: &mut String| {
        if run.is_empty() {
            return;
        }
        let bytes: Vec<u8> = run.iter().flat_map(|u| u.to_be_bytes()).collect();
        out.push('&');
        out.push_str(&base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes).replace('/', ","));
        out.push('-');
        run.clear();
    };
    for c in s.chars() {
        if (' '..='~').contains(&c) {
            flush(&mut run, &mut out);
            if c == '&' {
                out.push_str("&-");
            } else {
                out.push(c);
            }
        } else {
            let mut buf = [0u16; 2];
            run.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
    flush(&mut run, &mut out);
    out
}

/// The folders kept up to date on every look: the inbox, the ones with a
/// job and your own folders (so search finds their mail). Folders that only
/// show mail kept elsewhere (Gmail's labels, Proton's Labels/…) are kept
/// once you've opened them lately.
pub fn kept(f: &Folder, folders: &[Folder], opened_since: i64) -> bool {
    if !f.selectable {
        return false;
    }
    let opened = f.synced >= opened_since && f.synced > 0;
    match f.role.as_str() {
        "inbox" | "sent" | "drafts" | "archive" | "junk" | "trash" => true,
        // Gmail's archive is All Mail; elsewhere (Proton) All Mail repeats the rest
        "all" => !folders.iter().any(|x| x.role == "archive"),
        "flagged" | "important" => false,
        _ => {
            let all_is_archive = folders.iter().any(|x| x.role == "all") && !folders.iter().any(|x| x.role == "archive");
            let a_label = !f.delim.is_empty() && f.path.split(f.delim.as_str()).next().is_some_and(|top| top.eq_ignore_ascii_case("labels"));
            if all_is_archive || a_label { opened } else { true }
        }
    }
}

pub fn hidden_role(role: &str) -> bool {
    matches!(role, "flagged" | "important")
}

pub fn role_order(role: &str) -> usize {
    ["inbox", "drafts", "sent", "archive", "all", "junk", "trash"].iter().position(|r| *r == role).unwrap_or(99)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(path: &str, role: &str) -> Folder {
        Folder { path: path.into(), role: role.into(), delim: "/".into(), selectable: true, ..Default::default() }
    }

    #[test]
    fn own_folders_are_kept() {
        let plain = vec![folder("INBOX", "inbox"), folder("Archive", "archive"), folder("Projects", "")];
        assert!(kept(&plain[2], &plain, 100));
        let gmail = vec![folder("INBOX", "inbox"), folder("[Gmail]/All Mail", "all"), folder("Receipts", "")];
        assert!(kept(&gmail[1], &gmail, 100));
        assert!(!kept(&gmail[2], &gmail, 100));
        let proton = vec![folder("INBOX", "inbox"), folder("Archive", "archive"), folder("All Mail", "all"), folder("Folders/Work", ""), folder("Labels/Red", "")];
        assert!(!kept(&proton[2], &proton, 100));
        assert!(kept(&proton[3], &proton, 100));
        assert!(!kept(&proton[4], &proton, 100));
    }

    #[test]
    fn sets_and_copyuid() {
        assert_eq!(uid_set(&[9, 1, 2, 3, 7, 10, 11, 12]), "1:3,7,9:12");
        let m = copyuid("* OK [COPYUID 38505 304,319:320 3956:3958] Done\r\n");
        assert_eq!(m.get(&304), Some(&3956));
        assert_eq!(m.get(&320), Some(&3958));
    }

    #[test]
    fn folder_names() {
        assert_eq!(utf7_decode("Entw&APw-rfe"), "Entwürfe");
        assert_eq!(utf7_decode("&ZeVnLIqe-"), "日本語");
        assert_eq!(utf7_decode("A &- B"), "A & B");
        for s in ["Entwürfe", "日本語/メモ", "A & B", "plain"] {
            assert_eq!(utf7_decode(&utf7_encode(s)), s);
        }
        assert_eq!(shown_path("INBOX.Sent", "."), "Sent");
        assert_eq!(guess_role("INBOX.Sent Items", "."), "sent");
        assert_eq!(guess_role("Junk E-mail", "/"), "junk");
        assert_eq!(imap_date(1797782400), "20-Dec-2026");
    }
}
