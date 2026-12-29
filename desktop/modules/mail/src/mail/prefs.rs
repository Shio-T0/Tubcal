//! Settings → Mail: your accounts (added, checked, changed, taken away) and
//! the room's choices.

use super::account::{self, Account, Kind, Security, Server};
use super::gather::{self, aliases_line, fixed_servers, note_of, steps};
use super::net::{self, Trouble};
use super::{secret, ss, store, vm};
use crate::{MailAccountRow, MailPrefs, fmt, pool, toast, ui};
use serde_json::json;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::time::{Duration, Instant};

fn p() -> MailPrefs<'static> {
    ui().global::<MailPrefs>()
}

#[derive(Default)]
struct Form {
    /// The certificate the last check met, and on which server.
    cert: Option<(String, String)>,
    /// Certificates trusted in this form (host, port, fingerprint), kept
    /// with it until Save, since its servers may not be saved yet.
    pinned: Vec<(String, u16, String)>,
    remove_armed: Option<(String, Instant)>,
    clear_armed: Option<Instant>,
    /// A check whose answer is still wanted (a newer one makes it stale).
    check_no: u64,
}

thread_local! {
    static FORM: RefCell<Form> = RefCell::new(Form::default());
}

fn with<T>(f: impl FnOnce(&mut Form) -> T) -> T {
    FORM.with(|x| f(&mut x.borrow_mut()))
}

pub fn init() {
    let k = p();
    k.on_add(|kind| open_new(&kind));
    k.on_edit_account(|id| open_existing(&id));
    k.on_cancel(|| {
        p().set_edit(ss(""));
        clear_form();
    });
    k.on_save(save);
    k.on_remove(|id| remove(&id));
    k.on_test(|| check(false));
    k.on_trust(trust);
    k.on_sign_in(sign_in);
    k.on_address_edited(|a| address_edited(&a));
    k.on_set(|key, v| set(&key, &v));
    k.on_set_on(|key, v| set_on(&key, v));
    k.on_clear_copy(clear_copy);
    k.on_move_account(|id, by| move_account(&id, by));
    show_prefs();
}

/// Settings → Mail opened.
pub fn shown() {
    show_prefs();
    refresh();
    let size = store::size_on_disk();
    let (msgs, bodies) = store::with(store::counts).unwrap_or((0, 0));
    p().set_store_size(ss(if msgs == 0 {
        "Nothing kept yet.".to_string()
    } else {
        format!("{} mails ({} of them whole), {} on this computer.", fmt::grouped(msgs), fmt::grouped(bodies), super::size_words(size))
    }));
    p().set_secrets_place(ss(format!("Passwords and sign-ins are kept {}.", secret::place().words())));
}

fn show_prefs() {
    let x = super::prefs();
    let k = p();
    k.set_keep(ss(&x.keep));
    k.set_check(ss(&x.check));
    k.set_pictures(ss(&x.pictures));
    k.set_formatted(x.formatted);
    k.set_piles(x.piles);
    k.set_mark_read(x.mark_read);
    k.set_after(ss(&x.after));
    k.set_undo_send(x.undo_send as i32);
    k.set_quote(x.quote);
    k.set_plain_default(x.plain_default);
    k.set_drafts_on_server(x.drafts_on_server);
    k.set_notify(ss(&x.notify));
    k.set_notify_words(x.notify_words);
}

/// The accounts' rows again (their state changed).
pub fn refresh() {
    let accounts = account::load();
    let rows: Vec<MailAccountRow> = accounts
        .iter()
        .map(|a| {
            let (state, bad) = super::account_state(&a.id);
            MailAccountRow {
                id: ss(&a.id),
                kind: ss(a.kind.key()),
                address: ss(&a.address),
                name: ss(a.shown_name()),
                state: ss(if !a.on { "Off: not checked, not shown".to_string() } else { state }),
                bad: a.on && bad,
                on: a.on,
                tint: a.tint as i32,
            }
        })
        .collect();
    p().set_accounts(vm(rows));
}

// ── the form ────────────────────────────────────────────────────────────────

fn clear_form() {
    let k = p();
    for f in [MailPrefs::set_address, MailPrefs::set_name, MailPrefs::set_label, MailPrefs::set_login, MailPrefs::set_password, MailPrefs::set_imap_host, MailPrefs::set_imap_port, MailPrefs::set_smtp_host, MailPrefs::set_smtp_port, MailPrefs::set_signature, MailPrefs::set_aliases, MailPrefs::set_client_id, MailPrefs::set_kind_note, MailPrefs::set_check_state, MailPrefs::set_check_words, MailPrefs::set_fingerprint, MailPrefs::set_sign_in_state] {
        f(&k, ss(""));
    }
    k.set_has_password(false);
    k.set_signed_in(false);
    k.set_servers_open(false);
    with(|f| {
        f.cert = None;
        f.pinned.clear();
        f.check_no += 1;
    });
}

fn put_servers(imap: &Server, smtp: &Server) {
    let k = p();
    k.set_imap_host(ss(&imap.host));
    k.set_imap_port(ss(imap.port.to_string()));
    k.set_imap_sec(ss(imap.security.key()));
    k.set_smtp_host(ss(&smtp.host));
    k.set_smtp_port(ss(smtp.port.to_string()));
    k.set_smtp_sec(ss(smtp.security.key()));
}

fn open_new(kind: &str) {
    clear_form();
    let kind = Kind::from_key(kind);
    let k = p();
    k.set_kind(ss(kind.key()));
    k.set_edit(ss("new"));
    k.set_kind_note(ss(note_of(kind, "")));
    if let Some((i, s, save)) = fixed_servers(kind) {
        put_servers(&i, &s);
        k.set_save_sent(save);
    } else {
        put_servers(&Server::new("", 993, Security::Tls), &Server::new("", 465, Security::Tls));
        k.set_save_sent(true);
        k.set_servers_open(true);
    }
}

fn open_existing(id: &str) {
    let Some(a) = account::load().into_iter().find(|a| a.id == id) else { return };
    clear_form();
    let k = p();
    k.set_edit(ss(&a.id));
    k.set_kind(ss(a.kind.key()));
    k.set_address(ss(&a.address));
    k.set_name(ss(&a.name));
    k.set_label(ss(&a.label));
    k.set_login(ss(if a.login == a.address { "" } else { &a.login }));
    k.set_has_password(secret::get(&a.id, "password").is_some());
    put_servers(&a.imap, &a.smtp);
    k.set_save_sent(a.save_sent);
    k.set_signature(ss(&a.signature));
    k.set_aliases(ss(aliases_line(&a)));
    k.set_client_id(ss(&a.client_id));
    k.set_kind_note(ss(note_of(a.kind, &a.address)));
    k.set_signed_in(a.oauth() && secret::get(&a.id, "refresh").is_some());
    let (state, bad) = super::account_state(&a.id);
    if bad {
        k.set_check_state(ss("bad"));
        k.set_check_words(ss(state));
    }
}

fn address_edited(addr: &str) {
    let k = p();
    let kind = Kind::from_key(&k.get_kind());
    // a new account of any other kind: the servers follow the address
    if kind == Kind::Imap && k.get_edit() == "new" {
        let pre = account::preset(addr);
        if pre.kind != Kind::Imap {
            // a Gmail or Outlook address: that kind of account, with its own steps
            k.set_kind(ss(pre.kind.key()));
            k.set_kind_note(ss(note_of(pre.kind, addr)));
            if let Some((i, s, save)) = fixed_servers(pre.kind) {
                put_servers(&i, &s);
                k.set_save_sent(save);
            }
            return;
        }
        put_servers(&pre.imap, &pre.smtp);
        k.set_save_sent(pre.save_sent);
        k.set_kind_note(ss(pre.note));
    }
}

fn from_form(existing: Option<&Account>) -> Result<Account, String> {
    let k = p();
    let form = gather::Form {
        kind: k.get_kind().into(),
        address: k.get_address().into(),
        name: k.get_name().into(),
        label: k.get_label().into(),
        login: k.get_login().into(),
        imap_host: k.get_imap_host().into(),
        imap_port: k.get_imap_port().into(),
        imap_sec: k.get_imap_sec().into(),
        smtp_host: k.get_smtp_host().into(),
        smtp_port: k.get_smtp_port().into(),
        smtp_sec: k.get_smtp_sec().into(),
        save_sent: k.get_save_sent(),
        signature: k.get_signature().into(),
        aliases: k.get_aliases().into(),
        client_id: k.get_client_id().into(),
    };
    gather::from_form(&form, existing, &with(|f| f.pinned.clone()))
}

fn save() {
    let k = p();
    let edit = k.get_edit().to_string();
    let mut all = account::load();
    let existing = all.iter().find(|a| a.id == edit).cloned();
    let a = match from_form(existing.as_ref()) {
        Ok(a) => a,
        Err(e) => {
            k.set_check_state(ss("bad"));
            k.set_check_words(ss(e));
            return;
        }
    };
    if all.iter().any(|x| x.id != a.id && x.address.eq_ignore_ascii_case(&a.address)) {
        k.set_check_state(ss("bad"));
        k.set_check_words(ss("That address is already here."));
        return;
    }
    let pw = k.get_password().to_string();
    if !pw.is_empty() && !a.oauth() {
        if let Err(e) = secret::set(&a.id, "password", &pw) {
            k.set_check_state(ss("bad"));
            k.set_check_words(ss(format!("The password couldn't be kept: {e}")));
            return;
        }
        k.set_password(ss(""));
        k.set_has_password(true);
    }
    if !a.oauth() && secret::get(&a.id, "password").is_none() {
        k.set_check_state(ss("bad"));
        k.set_check_words(ss("What's the password?"));
        return;
    }
    match all.iter_mut().find(|x| x.id == a.id) {
        Some(x) => *x = a.clone(),
        None => all.push(a.clone()),
    }
    account::save(&all);
    k.set_edit(ss(&a.id));
    super::accounts_changed();
    refresh();
    if a.oauth() && secret::get(&a.id, "refresh").is_none() {
        k.set_check_state(ss(""));
        k.set_check_words(ss("Saved. Now sign in with Microsoft."));
        return;
    }
    check(true);
}

/// Signs in with what the form says (saved first, so the threads and the
/// check use the same account).
fn check(after_save: bool) {
    let k = p();
    let edit = k.get_edit().to_string();
    let existing = account::load().into_iter().find(|a| a.id == edit);
    let a = match from_form(existing.as_ref()) {
        Ok(a) => a,
        Err(e) => {
            k.set_check_state(ss("bad"));
            k.set_check_words(ss(e));
            return;
        }
    };
    // a password typed and not saved is tried as it is
    let typed = k.get_password().to_string();
    let no = with(|f| {
        f.check_no += 1;
        f.cert = None;
        f.check_no
    });
    k.set_check_state(ss("checking"));
    k.set_check_words(ss(if after_save { "Saved. Signing in…" } else { "Signing in…" }));
    k.set_fingerprint(ss(""));
    pool::bg(
        move || {
            let saved = secret::get(&a.id, "password");
            let temp = !typed.is_empty() && saved.as_deref() != Some(typed.as_str()) && !a.oauth();
            if temp {
                // tried under a name of its own, then forgotten
                let mut t = a.clone();
                t.id = format!("{}-check", a.id);
                let _ = secret::set(&t.id, "password", &typed);
                let r = steps(&t);
                secret::forget(&t.id);
                r
            } else {
                steps(&a)
            }
        },
        move |r: Result<String, (String, net::MailError)>| {
            if with(|f| f.check_no) != no {
                return;
            }
            let k = p();
            match r {
                Ok(words) => {
                    k.set_check_state(ss("ok"));
                    k.set_check_words(ss(words));
                }
                Err((step, e)) => {
                    k.set_check_state(ss("bad"));
                    k.set_check_words(ss(&e.words));
                    if let Trouble::Certificate { fingerprint, local: true } = &e.trouble {
                        if !fingerprint.is_empty() {
                            k.set_fingerprint(ss(net::shown_fingerprint(fingerprint)));
                            with(|f| f.cert = Some((step, fingerprint.clone())));
                        }
                    }
                }
            }
        },
    );
}

fn trust() {
    let Some((step, fp)) = with(|f| f.cert.take()) else { return };
    let k = p();
    let port = |p: &str| p.trim().parse::<u16>().unwrap_or(0);
    let (host, at) = if step == "imap" { (k.get_imap_host(), port(&k.get_imap_port())) } else { (k.get_smtp_host(), port(&k.get_smtp_port())) };
    let host = host.trim().to_string();
    if !Server::new(&host, at, Security::Tls).local() {
        // only a server on this computer is trusted this way (Bridge)
        return;
    }
    with(|f| f.pinned.push((host.clone(), at, fp.clone())));
    // Bridge serves both from one certificate: the other server on this
    // computer is expected to show the same one
    let other = if step == "imap" { (k.get_smtp_host(), port(&k.get_smtp_port())) } else { (k.get_imap_host(), port(&k.get_imap_port())) };
    if other.0.trim() == host {
        with(|f| f.pinned.push((host.clone(), other.1, fp.clone())));
    }
    // a saved account on these very servers keeps it at once
    let edit = k.get_edit().to_string();
    let mut all = account::load();
    if let Some(a) = all.iter_mut().find(|a| a.id == edit) {
        let mut changed = false;
        for (h, pt, f) in with(|f| f.pinned.clone()) {
            if a.imap.host == h && a.imap.port == pt {
                a.pin_imap = f.clone();
                changed = true;
            }
            if a.smtp.host == h && a.smtp.port == pt {
                a.pin_smtp = f;
                changed = true;
            }
        }
        if changed {
            account::save(&all);
            super::accounts_changed();
        }
    }
    k.set_fingerprint(ss(""));
    check(false);
}

fn sign_in() {
    let k = p();
    let edit = k.get_edit().to_string();
    let Some(a) = account::load().into_iter().find(|a| a.id == edit) else {
        save();
        return;
    };
    if a.client_id.trim().is_empty() {
        k.set_check_state(ss("bad"));
        k.set_check_words(ss("Put in the application (client) ID first, then Save."));
        return;
    }
    k.set_sign_in_state(ss("waiting"));
    k.set_check_state(ss(""));
    k.set_check_words(ss("Finish signing in in your browser. This waits five minutes."));
    pool::bg(
        move || super::oauth::sign_in(&a),
        move |r: Result<(), net::MailError>| {
            let k = p();
            k.set_sign_in_state(ss(""));
            match r {
                Ok(()) => {
                    k.set_signed_in(true);
                    super::accounts_changed();
                    check(false);
                }
                Err(e) => {
                    k.set_check_state(ss("bad"));
                    k.set_check_words(ss(e.words));
                }
            }
        },
    );
}

fn remove(id: &str) {
    let armed = with(|f| f.remove_armed.as_ref().is_some_and(|(x, t)| x == id && t.elapsed() < Duration::from_secs(6)));
    if !armed {
        with(|f| f.remove_armed = Some((id.to_string(), Instant::now())));
        toast::say("Press Remove again to take the account away. Its mail stays on the server; the copy here goes.");
        return;
    }
    with(|f| f.remove_armed = None);
    let mut all = account::load();
    all.retain(|a| a.id != id);
    account::save(&all);
    secret::forget(id);
    super::oauth::forget(id);
    p().set_edit(ss(""));
    clear_form();
    super::accounts_changed();
    refresh();
    toast::say("Account removed.");
}

fn move_account(id: &str, by: i32) {
    let mut all = account::load();
    let Some(i) = all.iter().position(|a| a.id == id) else { return };
    let j = (i as i32 + by).clamp(0, all.len() as i32 - 1) as usize;
    if i == j {
        return;
    }
    let a = all.remove(i);
    all.insert(j, a);
    account::save(&all);
    super::accounts_changed();
    refresh();
}

// ── the room's choices ──────────────────────────────────────────────────────

fn set(key: &str, v: &str) {
    match key {
        "keep" | "check" | "pictures" | "after" | "notify" => super::set_pref(key, json!(v)),
        "undo_send" => super::set_pref(key, json!(v.parse::<i64>().unwrap_or(10))),
        "open-entra" => {
            crate::actions::open_web("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade");
            return;
        }
        _ => return,
    }
    show_prefs();
    if key == "check" || key == "keep" {
        // the threads take the new plan at their next look; now is sooner
        super::look_now();
    }
    if key == "pictures" {
        super::letters();
    }
}

fn set_on(key: &str, v: bool) {
    if let Some(id) = key.strip_prefix("on:") {
        let mut all = account::load();
        if let Some(a) = all.iter_mut().find(|a| a.id == id) {
            a.on = v;
        }
        account::save(&all);
        super::accounts_changed();
        refresh();
        return;
    }
    match key {
        "formatted" | "piles" | "mark_read" | "quote" | "plain_default" | "drafts_on_server" | "notify_words" => super::set_pref(key, json!(v)),
        _ => return,
    }
    show_prefs();
    if key == "piles" {
        super::relist(true);
    }
    if key == "formatted" {
        super::letters();
    }
}

fn clear_copy() {
    let armed = with(|f| f.clear_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(6)));
    if !armed {
        with(|f| f.clear_armed = Some(Instant::now()));
        toast::say("Press again to forget the copy on this computer. It's brought in again from your servers.");
        return;
    }
    with(|f| f.clear_armed = None);
    super::forget_copy();
    shown();
}
