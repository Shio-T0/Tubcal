//! Making sure: of this device, of somebody else, and of getting back in.

use super::*;
use crate::matrix::verify::{self, Check, Stage};
use crate::{ChatSign, Proof};

fn g() -> Proof<'static> {
    ui().global::<Proof>()
}

fn view(v: &str) {
    let g = g();
    // which of your accounts it's about
    g.set_whose(ss(one_of_several(&g.get_account()).unwrap_or_default()));
    if g.get_view().is_empty() && !v.is_empty() {
        tubcal_core::take_keys();
    }
    g.set_trouble("".into());
    g.set_busy(false);
    g.set_view(v.into());
}

/// A check moved on, here or on the other side.
pub fn came(c: Option<Check>) {
    let g = g();
    let Some(c) = c else {
        if matches!(g.get_view().as_str(), "ask" | "wait" | "compare" | "confirmed") {
            view("");
        }
        return;
    };
    let was = g.get_view().to_string();
    let now = match c.stage {
        Stage::Asked => "ask",
        Stage::Waiting => "wait",
        Stage::Compare => "compare",
        Stage::Confirmed => "confirmed",
        Stage::Done => "done",
        Stage::Ended => "ended",
    };
    // a new key that hasn't been kept isn't covered by anything
    if was == "made" && !g.get_kept() {
        return;
    }
    g.set_who(ss(&c.name));
    g.set_user(ss(&c.user));
    g.set_own(c.own);
    g.set_account(ss(&c.account));
    g.set_why(ss(if c.why.is_empty() { "It was called off, or took too long. You can start again." } else { &c.why }));
    g.set_signs(model_rc(c.emoji.iter().map(|(s, n)| ChatSign { sign: ss(s), name: ss(n) }).collect()));
    if was != now {
        view(now);
    }
    if c.stage == Stage::Done {
        accounts();
        // their card and their name's shield; `again` looks at both
        about::again();
    }
}

fn told(r: Result<(), String>) {
    let g = g();
    g.set_busy(false);
    if let Err(e) = r {
        if g.get_view().is_empty() { toast::bad(&e) } else { g.set_trouble(ss(e)) }
    }
}

/// This device, by another one or the recovery key.
pub fn confirm(account: &str) {
    let g = g();
    g.set_account(ss(account));
    g.set_own(true);
    g.set_key("".into());
    g.set_password("".into());
    g.set_has_others(false);
    view("device");
    let want = account.to_string();
    engine::ask(crate::matrix::find::devices(want.clone()), move |r| {
        let g = ui().global::<Proof>();
        if g.get_account() == want.as_str() {
            // only a confirmed device can say this one is yours
            g.set_has_others(r.is_ok_and(|l| l.iter().any(|d| !d.this && d.sure)));
        }
    });
}

pub fn person(account: &str, user: &str) {
    engine::ask(verify::ask_person(account.to_string(), user.to_string()), told);
}

pub fn new_key(account: &str) {
    let g = g();
    g.set_account(ss(account));
    engine::ask(verify::new_key(account.to_string()), |r| match r {
        Ok(k) => {
            let g = ui().global::<Proof>();
            g.set_made_key(ss(k));
            g.set_kept(false);
            view("made");
            accounts();
        }
        Err(e) => toast::bad(&e),
    });
}

pub fn close() {
    let g = g();
    if g.get_view() == "made" && !g.get_kept() {
        toast::say("Copy or save the key first. It can't be shown again.");
        return;
    }
    g.set_key("".into());
    g.set_password("".into());
    g.set_made_key("".into());
    view("");
    engine::go(verify::close());
    tubcal_core::take_keys();
}

fn try_key() {
    let g = g();
    let k = g.get_key().trim().to_string();
    if k.is_empty() || g.get_busy() {
        return;
    }
    g.set_busy(true);
    g.set_trouble("".into());
    engine::ask(verify::recover(g.get_account().to_string(), k), |r| {
        let g = ui().global::<Proof>();
        g.set_busy(false);
        match r {
            Ok(()) => {
                g.set_key("".into());
                g.set_own(true);
                view("done");
                accounts();
            }
            Err(e) => g.set_trouble(ss(e)),
        }
    });
}

fn start_over() {
    let g = g();
    if g.get_busy() {
        return;
    }
    g.set_busy(true);
    g.set_trouble("".into());
    let (a, p) = (g.get_account().to_string(), g.get_password().to_string());
    engine::ask(verify::start_over(a.clone(), p), move |r| {
        let g = ui().global::<Proof>();
        g.set_busy(false);
        g.set_password("".into());
        match r {
            Ok(()) => {
                accounts();
                // a new identity without a key would be lost the same way
                view("");
                new_key(&a);
            }
            Err(e) => g.set_trouble(ss(e)),
        }
    });
}

pub fn init() {
    let g = g();
    g.on_yes(|| {
        let g = ui().global::<Proof>();
        match g.get_view().as_str() {
            "ask" => engine::ask(verify::accept(), told),
            "compare" => engine::ask(verify::same(), told),
            _ => {}
        }
    });
    g.on_no(|| {
        let g = ui().global::<Proof>();
        if g.get_view() == "compare" {
            engine::ask(verify::different(), told);
        } else {
            close();
        }
    });
    g.on_close(close);
    g.on_other_device(|| {
        let g = ui().global::<Proof>();
        g.set_busy(true);
        engine::ask(verify::ask_own(g.get_account().to_string()), told);
    });
    g.on_use_key(|| view("key"));
    g.on_try_key(try_key);
    g.on_start_over(|| view("reset"));
    g.on_do_start_over(start_over);
    g.on_copy_key(|| {
        let g = ui().global::<Proof>();
        tubcal_core::actions::copy(&g.get_made_key());
        g.set_kept(true);
        toast::say("Copied. Save it somewhere safe.");
    });
    g.on_save_key(|| {
        let g = ui().global::<Proof>();
        let user = vault::accounts().into_iter().find(|a| a.id == g.get_account().as_str()).map(|a| a.user).unwrap_or_default();
        let words = format!("Recovery key for {user}\n\n{}\n\nWhoever has this key can read the encrypted messages of the account. Keep it safe.\n", g.get_made_key());
        look::save(&format!("recovery key {}.txt", look::safe_name(&user)), words.into_bytes(), || ui().global::<Proof>().set_kept(true));
    });
}

#[cfg(debug_assertions)]
pub fn drive(arg: &str) {
    let g = g();
    let first = || vault::accounts().first().map(|a| a.id.clone()).unwrap_or_default();
    match arg {
        "yes" => g.invoke_yes(),
        "no" => g.invoke_no(),
        "close" => g.invoke_close(),
        "confirm" => confirm(&first()),
        "device" => g.invoke_other_device(),
        "new" => new_key(&first()),
        "copy" => g.invoke_copy_key(),
        "key" => g.invoke_use_key(),
        // for a test to give back later; the clipboard is somebody's
        "print" => {
            eprintln!("chat: key {}", g.get_made_key());
            g.set_kept(true);
        }
        "reset" => g.invoke_start_over(),
        _ => {}
    }
}
