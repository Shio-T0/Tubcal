//! The room's choices (`desktop.json`, under `chat`), and Settings → Chat.

use super::*;
use crate::matrix::{account, engine, find, vault};
use crate::{Chat, ChatDevice, ChatSet, Choice, Pond, Talk};
use serde_json::{Value, json};
use std::cell::RefCell;

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub receipts: bool,
    pub typing: bool,
    pub strict: bool,
    pub strip: bool,
    pub invite_pictures: bool,
    /// all | people | none
    pub notify: String,
    pub notify_words: bool,
    /// Calls ring.
    pub ring: bool,
    pub pond: bool,
    /// auto | slips | column
    pub look: String,
    /// left | right: where the list of conversations is
    pub side: String,
    pub size: i64,
    pub filter: String,
    /// Accounts whose reminder about a recovery key you put away.
    pub later: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            receipts: false,
            typing: false,
            strict: true,
            strip: true,
            invite_pictures: false,
            notify: "all".into(),
            notify_words: false,
            ring: true,
            pond: true,
            look: "auto".into(),
            side: "left".into(),
            size: 14,
            filter: "all".into(),
            later: vec![],
        }
    }
}

impl Prefs {
    fn read(v: &Value) -> Prefs {
        let d = Prefs::default();
        let b = |k: &str, or: bool| v[k].as_bool().unwrap_or(or);
        let s = |k: &str, may: &[&str], or: &str| v[k].as_str().filter(|x| may.contains(x)).unwrap_or(or).to_string();
        Prefs {
            receipts: b("receipts", d.receipts),
            typing: b("typing", d.typing),
            strict: b("strict", d.strict),
            strip: b("strip", d.strip),
            invite_pictures: b("invite_pictures", d.invite_pictures),
            notify: s("notify", &["all", "people", "none"], &d.notify),
            notify_words: b("notify_words", d.notify_words),
            ring: b("ring", d.ring),
            pond: b("pond", d.pond),
            look: s("look", &["auto", "slips", "column"], &d.look),
            side: s("side", &["left", "right"], &d.side),
            size: v["size"].as_i64().unwrap_or(d.size).clamp(11, 22),
            filter: s("filter", &["all", "people", "groups", "unread"], &d.filter),
            later: v["later"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        }
    }

    fn write(&self) -> Value {
        json!({
            "receipts": self.receipts, "typing": self.typing, "strict": self.strict, "strip": self.strip,
            "invite_pictures": self.invite_pictures, "notify": self.notify, "notify_words": self.notify_words, "ring": self.ring,
            "pond": self.pond, "look": self.look, "side": self.side, "size": self.size, "filter": self.filter, "later": self.later,
        })
    }
}

thread_local! {
    static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

pub fn prefs() -> Prefs {
    PREFS.with(|p| p.borrow_mut().get_or_insert_with(|| Prefs::read(&local::get("chat"))).clone())
}

pub fn change(f: impl FnOnce(&mut Prefs)) {
    let mut p = prefs();
    f(&mut p);
    local::set("chat", p.write());
    PREFS.with(|x| *x.borrow_mut() = Some(p));
    apply();
}

fn apply() {
    let p = prefs();
    engine::set_rules(engine::Rules { receipts: p.receipts, typing: p.typing, strict: p.strict, strip: p.strip, invite_pictures: p.invite_pictures });
    let s = ui().global::<ChatSet>();
    s.set_receipts(p.receipts);
    s.set_typing(p.typing);
    s.set_strict(p.strict);
    s.set_strip(p.strip);
    s.set_invite_pictures(p.invite_pictures);
    s.set_notify(ss(&p.notify));
    s.set_notify_words(p.notify_words);
    s.set_ring(p.ring);
    s.set_pond(p.pond);
    s.set_look(ss(&p.look));
    s.set_side(ss(&p.side));
    s.set_size(p.size as i32);
    ui().global::<Talk>().set_size(p.size as i32);
    ui().global::<Pond>().set_shown(p.pond);
    ui().global::<Chat>().set_filter(ss(&p.filter));
}

fn choices(of: &[(&str, &str)]) -> ModelRc<Choice> {
    model_rc(of.iter().map(|(k, l)| Choice { key: ss(k), label: ss(l), ..Default::default() }).collect())
}

pub fn init() {
    let s = ui().global::<ChatSet>();
    s.set_notifies(choices(&[("all", "Of every new message"), ("people", "Of people, and when I'm named"), ("none", "Never")]));
    s.set_looks(choices(&[("auto", "By kind"), ("slips", "Slips"), ("column", "Column")]));
    s.set_sides(choices(&[("left", "Left"), ("right", "Right")]));
    ui().global::<Chat>().set_filters(choices(&[("all", "All"), ("people", "People"), ("groups", "Groups"), ("unread", "Unread")]));
    apply();
    s.on_set(|k, v| {
        let k = k.to_string();
        change(|p| match k.as_str() {
            "receipts" => p.receipts = v,
            "typing" => p.typing = v,
            "strict" => p.strict = v,
            "strip" => p.strip = v,
            "invite_pictures" => p.invite_pictures = v,
            "notify_words" => p.notify_words = v,
            "ring" => p.ring = v,
            "pond" => p.pond = v,
            _ => {}
        });
        match k.as_str() {
            // how messages are encrypted is settled when an account starts
            "strict" => {
                engine::ask(
                    async {
                        for a in vault::accounts() {
                            let _ = account::again(&a.id).await;
                        }
                    },
                    |_| {},
                );
            }
            "invite_pictures" => list::rebuild(),
            "pond" => {
                if v {
                    pond::show();
                } else {
                    pond::hide();
                }
            }
            _ => {}
        }
    });
    s.on_set_notify(|k| change(|p| p.notify = k.to_string()));
    s.on_set_look(|k| {
        change(|p| p.look = k.to_string());
        talk::relook();
    });
    s.on_set_side(|k| change(|p| p.side = k.to_string()));
    s.on_set_size(|n| change(|p| p.size = i64::from(n).clamp(11, 22)));
    s.on_add_account(|| {
        sign::begin(None);
        nav::go("chat");
    });
    s.on_sign_out(|id| {
        let id = id.to_string();
        ui().global::<ChatSet>().set_leaving("".into());
        talk::forget_account(&id);
        engine::ask(account::sign_out(id), |r| match r {
            Ok(()) => toast::say("Signed out. Its conversations were deleted from this computer."),
            Err(e) => toast::bad(&e),
        });
    });
    s.on_confirm(|id| proof::confirm(&id));
    s.on_recovery(|id| proof::new_key(&id));
    s.on_show_devices(|id| {
        let s = ui().global::<ChatSet>();
        if s.get_devices_of() == id {
            s.set_devices_of("".into());
            return;
        }
        s.set_devices_of(id.clone());
        s.set_devices(model_rc(vec![]));
        s.set_devices_busy(true);
        let want = id.clone();
        engine::ask(find::devices(id.to_string()), move |r| {
            let s = ui().global::<ChatSet>();
            if s.get_devices_of() != want {
                return;
            }
            s.set_devices_busy(false);
            match r {
                Ok(l) => s.set_devices(model_rc(
                    l.into_iter()
                        .map(|d| ChatDevice {
                            note: ss(format!(
                                "{}{}",
                                if d.sure { "Confirmed" } else { "Not confirmed" },
                                if d.seen > 0 { format!(" · last seen {}", fmt::ago(d.seen)) } else { String::new() }
                            )),
                            name: ss(if d.name.is_empty() { &d.id } else { &d.name }),
                            id: ss(d.id),
                            this: d.this,
                            sure: d.sure,
                        })
                        .collect(),
                )),
                Err(e) => toast::bad(&e),
            }
        });
    });
    s.on_save_name(|id| {
        let s = ui().global::<ChatSet>();
        let name = s.get_new_name().trim().to_string();
        s.set_naming("".into());
        if !name.is_empty() {
            engine::ask(find::set_name(id.to_string(), name), |r| match r {
                Ok(()) => accounts(),
                Err(e) => toast::bad(&e),
            });
        }
    });
    s.on_set_pass(|| {
        let s = ui().global::<ChatSet>();
        let (a, b) = (s.get_pass().to_string(), s.get_pass_again().to_string());
        let wrong = if a != b {
            "They aren't the same."
        } else if a.chars().count() < 8 {
            "Take at least eight characters. A few words work well."
        } else {
            ""
        };
        s.set_pass_trouble(wrong.into());
        if wrong.is_empty() {
            set_passphrase(Some(a));
        }
    });
    s.on_drop_pass(|| set_passphrase(None));
    s.on_lock_now(lock);
}

fn set_passphrase(p: Option<String>) {
    let on = p.is_some();
    // stretching a passphrase takes a moment, on purpose
    pool::interactive(
        move || vault::set_passphrase(p.as_deref()),
        move |r| {
            let s = ui().global::<ChatSet>();
            match r {
                Ok(()) => {
                    s.set_pass("".into());
                    s.set_pass_again("".into());
                    toast::say(if on { "Passphrase set. Chat asks for it when Tubcal starts." } else { "Passphrase removed." });
                }
                Err(e) => s.set_pass_trouble(ss(e)),
            }
            lock_words();
        },
    );
}

pub fn lock_words() {
    let s = ui().global::<ChatSet>();
    let how = vault::how();
    s.set_has_passphrase(how == vault::Lock::Passphrase);
    s.set_lock_how(ss(how.words()));
}

pub fn shown() {
    lock_words();
    accounts();
    let s = ui().global::<ChatSet>();
    s.set_leaving("".into());
    s.set_pass_trouble("".into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_as_they_were_kept() {
        let p = Prefs { receipts: true, strict: false, look: "column".into(), side: "right".into(), size: 17, later: vec!["a".into()], ..Default::default() };
        assert_eq!(Prefs::read(&p.write()), p);
    }

    #[test]
    fn a_file_with_nonsense_in_it_gives_the_private_way() {
        assert_eq!(Prefs::read(&json!({"receipts": "yes", "look": "loud", "side": "up", "size": 900, "notify": 4})), Prefs { size: 22, ..Default::default() });
        assert_eq!(Prefs::read(&Value::Null), Prefs::default());
        let d = Prefs::default();
        assert!(!d.receipts && !d.typing && d.strict && d.strip && !d.invite_pictures && !d.notify_words);
    }
}
