//! Settings → Calendar: the accounts and their sign-ins, calendars by an address,
//! files, and how the pages are.

use super::net::{Res, Trouble};
use super::room::{self, choice, ss, vm};
use super::store::{self, Account, Cal, Kind};
use super::{event, files, io, oauth, prefs, sync, time, tint, work};
use crate::{AccountLine, CalendarPrefs, actions, pool, toast, ui};
use slint::ComponentHandle;
use std::cell::RefCell;

fn g() -> CalendarPrefs<'static> {
    ui().global::<CalendarPrefs>()
}

/// The form that's open.
#[derive(Default)]
struct Form {
    kind: String,
    /// The account that's signed in again; empty for a new one.
    again: String,
    /// Goes up with every try, so that an answer that comes too late is let go of.
    turn: u64,
    /// "Remove" was pressed once.
    sure: String,
    opened: String,
}

thread_local! {
    static FORM: RefCell<Form> = RefCell::default();
}

fn form<T>(f: impl FnOnce(&mut Form) -> T) -> T {
    FORM.with(|x| f(&mut x.borrow_mut()))
}

pub fn wire() {
    let s = g();
    s.on_open(|k| open(&k));
    s.on_close(close);
    s.on_stop(close);
    s.on_go(go);
    s.on_again(|id| again(&id));
    s.on_remove(|id| remove(&id));
    s.on_look(|id| work::look(Some(&id), true));
    s.on_list(|id| {
        form(|f| f.opened = if f.opened == id.as_str() { String::new() } else { id.to_string() });
        shown();
    });
    s.on_sync_calendar(|id, on| {
        let account = store::with(|c| {
            let mut k = store::calendar(c, i64::from(id))?;
            k.off = !on;
            store::put_calendar(c, &k);
            if !on {
                store::empty(c, k.id);
            }
            Some(k.account)
        });
        if let Some(Some(a)) = account.filter(|_| on) {
            work::look(Some(&a), false);
        }
        room::changed();
    });
    s.on_calendar(|id| {
        crate::nav::go("calendar");
        room::about(i64::from(id));
    });
    s.on_set(|k, v| {
        let n: i64 = v.split(':').next().unwrap_or("").parse().unwrap_or(0);
        prefs::edit(|p| match k.as_str() {
            "week" => p.week = n as u32 % 7,
            "begin" => (p.begin, p.till) = (n as u32, p.till.max(n as u32 + 1)),
            "till" => (p.begin, p.till) = (p.begin.min(n as u32 - 1), n as u32),
            "long" => p.long = n,
            "every" => p.every = n,
            _ => {}
        });
        work::set_every(prefs::get().every);
        shown();
        room::later();
    });
    s.on_set_on(|k, on| {
        prefs::edit(|p| match k.as_str() {
            "weekend" => p.weekend = on,
            "numbers" => p.numbers = on,
            "twelve" => p.twelve = on,
            "cards" => p.cards = on,
            _ => {}
        });
        shown();
        room::later();
    });
    s.on_find_zone(|t| g().set_zone_found(vm(zones_like(&t))));
    s.on_add_zone(|z| {
        prefs::edit(|p| {
            if p.zones.len() < 2 && !p.zones.iter().any(|x| z == x.as_str()) {
                p.zones.push(z.to_string());
            }
        });
        g().set_zone("".into());
        g().set_zone_found(vm(vec![]));
        shown();
        room::later();
    });
    s.on_drop_zone(|z| {
        prefs::edit(|p| p.zones.retain(|x| z != x.as_str()));
        shown();
        room::later();
    });
    s.on_web(|u| actions::open_web(&u));
    s.on_client_file(client_file);
    s.on_bring_in(room::import);
    s.on_take_out(|k| room::export(None, &k));
}

/// Places by the start of their name, as choices.
pub fn zones_like(typed: &str) -> Vec<crate::Choice> {
    let low = typed.trim().to_lowercase().replace(' ', "_");
    if low.is_empty() {
        return vec![];
    }
    let now = time::now();
    let mut v: Vec<(bool, chrono_tz::Tz)> = chrono_tz::TZ_VARIANTS
        .iter()
        .filter(|z| z.name().contains('/') && !z.name().starts_with("Etc/") || **z == chrono_tz::Tz::UTC)
        .filter_map(|z| {
            let name = z.name().to_lowercase();
            let town = name.rsplit('/').next().unwrap_or("").to_string();
            (town.starts_with(&low) || name.contains(&low)).then_some((!town.starts_with(&low), *z))
        })
        .collect();
    v.sort_by_key(|(far, z)| (*far, z.name().len()));
    let mut seen = std::collections::HashSet::new();
    v.retain(|(_, z)| seen.insert(time::town(*z)));
    v.into_iter().take(5).map(|(_, z)| choice(z.name(), &time::town(z), &format!("UTC{}", time::offset_words(z, now)))).collect()
}

/// What an account is, in words.
pub fn kind_words(a: &Account) -> &'static str {
    match (a.kind, a.brand.as_str()) {
        (Kind::Google, _) => "Google",
        (Kind::Outlook, _) => "Outlook",
        (Kind::Notion, _) => "Notion",
        (_, "icloud") => "iCloud",
        (_, "fastmail") => "Fastmail",
        (_, "nextcloud") => "Nextcloud",
        _ => "CalDAV",
    }
}

/// How long ago a look was.
fn ago(at: i64) -> String {
    match (time::now() - at) / 60 {
        ..=0 => "just now".into(),
        1 => "a minute ago".into(),
        m @ 2..=59 => format!("{m} minutes ago"),
        m @ 60..=119 => format!("{} hour ago", m / 60),
        m @ 120..=1439 => format!("{} hours ago", m / 60),
        _ => time::local(at).format("on %-d %B").to_string(),
    }
}

/// What the list of sections says of the calendars.
pub fn in_short(accounts: &[Account], cals: &[Cal]) {
    let n = cals.iter().filter(|k| !k.off).count();
    g().set_state(ss(match (accounts.iter().any(|a| !a.trouble.is_empty()), accounts.len(), n) {
        (true, ..) => "An account needs you".into(),
        (_, 0, 0) => "Nothing connected yet".into(),
        (_, 0, _) if !cals.iter().any(Cal::feed) => format!("On this {}", super::DEVICE),
        (_, _, 1) => "1 calendar".into(),
        (_, _, n) => format!("{n} calendars"),
    }));
}

/// Fills the page. Also tells the list of settings how it stands.
pub fn shown() {
    let p = prefs::get();
    let s = g();
    let Some((accounts, cals)) = store::with(|c| (store::accounts(c), store::calendars(c))) else { return };
    let busy = room::busy();
    let lines: Vec<AccountLine> = accounts
        .iter()
        .map(|a| {
            let mine: Vec<&Cal> = cals.iter().filter(|k| k.account == a.id).collect();
            let waits = store::with(|c| store::waiting_at_all(c, &a.id)).unwrap_or(0);
            let state = if busy.contains(&a.id) {
                "Syncing…".into()
            } else if !a.trouble.is_empty() {
                a.trouble.clone()
            } else if a.looked == 0 {
                "Not synced yet".into()
            } else {
                let n = mine.iter().filter(|k| !k.off).count();
                let of = if n == 1 { "1 calendar".to_string() } else { format!("{n} calendars") };
                let w = match waits {
                    0 => String::new(),
                    1 => ", one change waits to go out".into(),
                    n => format!(", {n} changes wait to go out"),
                };
                format!("{of}, synced {}{w}", ago(a.looked))
            };
            AccountLine {
                id: ss(&a.id),
                name: ss(&a.name),
                kind: ss(kind_words(a)),
                state: ss(state),
                bad: !a.trouble.is_empty(),
                shut: a.shut,
                busy: busy.contains(&a.id),
                calendars: vm(mine.iter().map(|k| crate::CalLine { shown: !k.off, ..room::cal_line(k) }).collect()),
            }
        })
        .collect();
    let own: Vec<_> = cals.iter().filter(|k| k.own()).map(room::cal_line).collect();
    let feeds: Vec<_> = cals.iter().filter(|k| k.feed()).map(room::cal_line).collect();
    in_short(&accounts, &cals);
    s.set_accounts(vm(lines));
    s.set_own(vm(own));
    s.set_feeds(vm(feeds));
    s.set_opened(ss(form(|f| f.opened.clone())));
    s.set_shared(oauth::google_shared());
    s.set_week_from(ss(p.week.to_string()));
    s.set_twelve(p.twelve);
    s.set_weekend(p.weekend);
    s.set_numbers(p.numbers);
    s.set_begin(ss(format!("{}:00", p.begin)));
    s.set_till(ss(format!("{}:00", p.till)));
    s.set_long(ss(p.long.to_string()));
    s.set_long_words(ss(match p.long {
        60 => "An hour".into(),
        90 => "An hour and a half".into(),
        n => format!("{n} minutes"),
    }));
    s.set_every(ss(p.every.to_string()));
    s.set_every_words(ss(match p.every {
        0 => "Only when I ask".into(),
        60 => "Every hour".into(),
        n => format!("Every {n} minutes"),
    }));
    s.set_cards(p.cards);
    let now = time::now();
    s.set_zones(vm(p.zones.iter().filter_map(|z| z.parse::<chrono_tz::Tz>().ok()).map(|z| choice(z.name(), &time::town(z), &format!("UTC{}, {} there", time::offset_words(z, now), time::hour_words(time::clock(now, z).time(), p.twelve)))).collect()));
}

fn say(state: &str, words: &str) {
    g().set_check(ss(state));
    g().set_check_words(ss(words));
}

pub fn open(kind: &str) {
    let s = g();
    form(|f| (f.kind, f.again) = (kind.into(), String::new()));
    for set in [CalendarPrefs::set_address, CalendarPrefs::set_login, CalendarPrefs::set_password, CalendarPrefs::set_client, CalendarPrefs::set_secret] {
        set(&s, "".into());
    }
    say("", "");
    // a second account goes by the same registration
    let k = if kind == "google" { Kind::Google } else { Kind::Outlook };
    if matches!(kind, "google" | "outlook")
        && let Some(a) = store::with(store::accounts).unwrap_or_default().into_iter().find(|a| a.kind == k && !a.client.is_empty())
    {
        s.set_client(ss(&a.client));
        if k == Kind::Google {
            pool::bg(move || oauth::SECRETS.get(&a.id, "client").unwrap_or_default(), |v| g().set_secret(ss(v)));
        }
    }
    s.set_form(ss(kind));
    crate::nav::scroll_top();
}

fn close() {
    form(|f| {
        f.turn += 1;
        (f.kind, f.again) = Default::default();
    });
    oauth::give_up();
    g().set_password("".into());
    g().set_secret("".into());
    g().set_form("".into());
    say("", "");
}

fn again(id: &str) {
    let Some(a) = store::with(|c| store::account(c, id)).flatten() else { return };
    if a.kind == Kind::Caldav {
        let kind = if a.brand.is_empty() { "caldav" } else { &a.brand };
        open(kind);
        form(|f| f.again = a.id.clone());
        g().set_address(ss(&a.server));
        g().set_login(ss(&a.login));
        return;
    }
    open(match a.kind {
        Kind::Google => "google",
        Kind::Outlook => "outlook",
        _ => "notion",
    });
    form(|f| f.again = a.id.clone());
    g().set_client(ss(&a.client));
    if a.kind == Kind::Google && !oauth::google_shared() {
        let who = a.id.clone();
        pool::bg(
            move || oauth::SECRETS.get(&who, "client").unwrap_or_default(),
            |v| {
                g().set_secret(ss(v));
                go();
            },
        );
    } else {
        go();
    }
}

fn go() {
    if g().get_check() == "busy" {
        return;
    }
    let (kind, again, turn) = form(|f| {
        f.turn += 1;
        (f.kind.clone(), f.again.clone(), f.turn)
    });
    let s = g();
    if kind == "feed" {
        return subscribe(&s.get_address(), turn);
    }
    let was = store::with(|c| store::account(c, &again)).flatten();
    let mut a = was.unwrap_or_else(|| Account { id: event::new_uid(), ..Default::default() });
    a.kind = match kind.as_str() {
        "google" => Kind::Google,
        "outlook" => Kind::Outlook,
        "notion" => Kind::Notion,
        _ => Kind::Caldav,
    };
    let (password, secret) = (s.get_password().to_string(), s.get_secret().trim().to_string());
    if a.kind == Kind::Caldav {
        a.brand = if kind == "caldav" { String::new() } else { kind.clone() };
        a.login = s.get_login().trim().to_string();
        a.server = s.get_address().trim().to_string();
        if a.server.is_empty() {
            match sync::caldav::server_of(&if kind == "icloud" { "x@icloud.com".into() } else if kind == "fastmail" { "x@fastmail.com".into() } else { a.login.clone() }) {
                Some((brand, at)) => (a.brand, a.server) = (brand.into(), at.into()),
                None => match a.login.rsplit_once('@') {
                    Some((_, d)) => a.server = format!("https://{d}"),
                    None => return say("bad", "Give the server's address too."),
                },
            }
        }
        say("busy", "Looking for your calendars…");
    } else {
        a.client = s.get_client().trim().to_string();
        say("busy", "Finish signing in in your browser. This page waits for it.");
    }
    let new = again.is_empty();
    let known = if new { store::with(store::accounts).unwrap_or_default() } else { vec![] };
    pool::spawn(move || {
        let res = connect(&mut a, &password, &secret, &known);
        if res.is_err() && new {
            oauth::SECRETS.forget(&a.id, &oauth::WHATS);
        }
        let _ = slint::invoke_from_event_loop(move || arrived(a, res, new, turn));
    });
}

/// Off the interface thread: what's needed to sign in is put away, and tried.
fn connect(a: &mut Account, password: &str, secret: &str, known: &[Account]) -> Res<()> {
    if a.kind == Kind::Caldav {
        oauth::SECRETS.set(&a.id, "password", password).map_err(Trouble::Refused)?;
    } else {
        if a.kind == Kind::Google && !secret.is_empty() {
            oauth::SECRETS.set(&a.id, "client", secret).map_err(Trouble::Refused)?;
        }
        oauth::sign_in(a)?;
    }
    sync::meet(a)?;
    if known.iter().any(|k| k.kind == a.kind && k.server == a.server && !k.login.is_empty() && k.login.eq_ignore_ascii_case(&a.login)) {
        return Err(Trouble::Refused("This account is here already.".into()));
    }
    Ok(())
}

fn arrived(mut a: Account, res: Res<()>, new: bool, turn: u64) {
    if form(|f| f.turn) != turn {
        // the page was closed meanwhile
        if new {
            pool::spawn(move || oauth::SECRETS.forget(&a.id, &oauth::WHATS));
        }
        return;
    }
    if let Err(e) = res {
        let w = e.words();
        return if w.is_empty() { say("", "") } else { say("bad", &w) };
    }
    if a.name.is_empty() {
        a.name = if a.login.is_empty() { kind_words(&a).into() } else { a.login.clone() };
    }
    (a.trouble, a.shut) = (String::new(), false);
    store::with(|c| store::put_account(c, &a));
    close();
    work::start(std::slice::from_ref(&a));
    work::look(Some(&a.id), true);
    toast::say(if new { "Connected. Your calendars are on their way" } else { "Signed in again" });
    shown();
    room::changed();
}

fn subscribe(typed: &str, turn: u64) {
    let Some(url) = sync::feed::address(typed) else { return say("bad", "That isn't an address of a calendar.") };
    let cals = store::with(store::calendars).unwrap_or_default();
    if let Some(k) = cals.iter().find(|k| k.url == url) {
        return say("bad", &format!("It's here already: {}.", k.name));
    }
    say("busy", "Reading it…");
    let at = url.clone();
    pool::bg(
        move || sync::feed::read(&at, "", ""),
        move |res| {
            if form(|f| f.turn) != turn {
                return;
            }
            let (name, token, items) = match res {
                Ok(Some(x)) => x,
                Ok(None) => return say("bad", "There's nothing at that address."),
                Err(e) => return say("bad", &e.words()),
            };
            let taken: Vec<u8> = cals.iter().map(|k| k.tint).collect();
            let name = if name.is_empty() { sync::feed::host(&url) } else { name };
            let n = items.len();
            store::with(|c| {
                let mut k = Cal { name: name.clone(), their_name: name.clone(), tint: tint::unused(&taken), shown: true, events: true, tasks: true, fixed: true, remind: false, url, ..Default::default() };
                k.id = store::put_calendar(c, &k);
                sync::feed::put(c, &k, &name, &token, &items);
            });
            close();
            work::start(&[]);
            toast::say(&format!("Subscribed to {name}: {}", if n == 1 { "1 event".into() } else { format!("{n} events") }));
            room::changed();
        },
    );
}

fn remove(id: &str) {
    let Some(a) = store::with(|c| store::account(c, id)).flatten() else { return };
    let waits = store::with(|c| store::waiting_at_all(c, id)).unwrap_or(0);
    let extra = match waits {
        0 => String::new(),
        1 => " One change of yours hasn't gone out yet and would be lost.".into(),
        n => format!(" {n} changes of yours haven't gone out yet and would be lost."),
    };
    if form(|f| f.sure != id) {
        toast::offer(&format!("{} and its copies leave this {}. Nothing changes on the server.{extra}", a.name, super::DEVICE), "Remove", {
            let id = id.to_string();
            move || {
                form(|f| f.sure = id.clone());
                remove(&id);
            }
        });
        return;
    }
    form(|f| f.sure.clear());
    toast::clear();
    store::with(|c| store::forget_account(c, &a.id));
    pool::spawn(move || work::forget_ways(&a.id));
    room::changed();
}

fn client_file() {
    files::pick("The client's file from Google", "JSON", &["json"], client_read);
}

fn client_read(path: std::path::PathBuf) {
    let small = path.metadata().is_ok_and(|m| m.is_file() && m.len() < 100_000);
    let got = small.then(|| std::fs::read_to_string(&path).ok()).flatten().and_then(|t| oauth::read_client(&t));
    let _ = slint::invoke_from_event_loop(move || match got {
        Some((id, secret)) => {
            g().set_client(ss(id));
            g().set_secret(ss(secret));
            say("", "");
        }
        None => say("bad", "There's no client ID in that file. It should be the one from \u{201c}Download JSON\u{201d}."),
    });
}

/// The files Tubcal reads, by the ends of their names.
pub const FILES: [&str; 5] = ["ics", "ical", "ifb", "zip", "csv"];

/// Everything a file holds, off the interface thread.
pub fn read(path: &std::path::Path) -> Result<Vec<io::Found>, String> {
    io::read_file(path)
}
