//! Linking your AniList account, for the card in Settings (`Prefs.anilist*`).

use crate::api::{Get, api};
use crate::{Prefs, actions, images, pool, shell, toast, ui};
use serde_json::json;
use slint::ComponentHandle;
use std::cell::Cell;
use std::time::Duration;

const ANILIST_DEVELOPER: &str = "https://anilist.co/settings/developer";
const LINK_POLLS: u32 = 150; // two seconds apart: five minutes

thread_local! {
    static POLL: slint::Timer = slint::Timer::default();
    static POLLS: Cell<u32> = const { Cell::new(0) };
    /// The steps for a new client were asked for.
    static NEW_CLIENT: Cell<bool> = const { Cell::new(false) };
}

fn p() -> Prefs<'static> {
    ui().global::<Prefs>()
}

pub fn init() {
    let pr = p();
    pr.set_redirect(crate::backend::redirect_uri().into());
    pr.on_ask_anilist(status);
    pr.on_link_anilist(link);
    pr.on_cancel_link(|| {
        api().cancel_login();
        stop_polling();
        p().set_anilist("ready".into());
    });
    pr.on_unlink_anilist(unlink);
    pr.on_new_client(|| {
        NEW_CLIENT.with(|n| n.set(true));
        let pr = p();
        pr.set_anilist_error("".into());
        pr.set_anilist("setup".into());
    });
    pr.on_open_developer(|| actions::open_web(ANILIST_DEVELOPER));
    pr.on_copy_redirect(|| {
        actions::copy(&p().get_redirect());
        toast::say("Copied the redirect URL");
    });
}

/// Whose account it is.
fn who() {
    pool::bg(
        || api().account(),
        |res| {
            let Ok(viewer) = res else { return };
            p().set_anilist_name(viewer.s("name").into());
            images::when(viewer.s("avatar_url"), images::Size::Face, |img| p().set_anilist_face(img));
        },
    );
}

/// The account was linked, or unlinked: the rooms that read it look again.
fn changed() {
    shell::all().iter().for_each(|m| m.account_changed());
}

pub fn status() {
    pool::bg(
        || api().get("/oauth/status"),
        |res| {
            let pr = p();
            match res {
                Ok(v) => {
                    let a = v.at("anilist");
                    let linked = a.b("connected");
                    if linked {
                        stop_polling();
                        NEW_CLIENT.with(|n| n.set(false));
                        who();
                    }
                    // a wait in progress, or the steps asked for, stay
                    if !linked && (pr.get_anilist() == "waiting" || NEW_CLIENT.with(Cell::get)) {
                        return;
                    }
                    pr.set_anilist_error("".into());
                    pr.set_anilist(
                        if linked {
                            "linked"
                        } else if a.b("configured") {
                            "ready"
                        } else {
                            "setup"
                        }
                        .into(),
                    );
                }
                Err(e) => pr.set_anilist_error(e.into()),
            }
        },
    );
}

fn link() {
    let pr = p();
    let id = pr.get_client_id().trim().to_string();
    let secret = pr.get_client_secret().trim().to_string();
    pr.set_anilist_busy(true);
    pr.set_anilist_error("".into());
    pool::bg(
        move || -> Result<bool, String> {
            if !id.is_empty() && !secret.is_empty() {
                api().put("/oauth/anilist/credentials", &json!({ "client_id": id, "client_secret": secret }))?;
            }
            Ok(api().get("/oauth/status")?.at("anilist").b("configured"))
        },
        |res| {
            let pr = p();
            pr.set_anilist_busy(false);
            match res {
                Ok(true) => {
                    NEW_CLIENT.with(|n| n.set(false));
                    pr.set_client_id("".into());
                    pr.set_client_secret("".into());
                    match api().login() {
                        Ok(url) => actions::open_web(&url),
                        Err(e) => {
                            pr.set_anilist_error(e.into());
                            return;
                        }
                    }
                    pr.set_anilist("waiting".into());
                    start_polling();
                }
                Ok(false) => {
                    pr.set_anilist("setup".into());
                    pr.set_anilist_error("Paste the client's ID and secret first.".into());
                }
                Err(e) => pr.set_anilist_error(e.into()),
            }
        },
    );
}

fn start_polling() {
    POLLS.with(|n| n.set(0));
    POLL.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_secs(2), || {
            let n = POLLS.with(|n| {
                n.set(n.get() + 1);
                n.get()
            });
            if n > LINK_POLLS {
                stop_polling();
                let pr = p();
                pr.set_anilist("ready".into());
                pr.set_anilist_error("AniList didn't answer in five minutes. Link AniList tries again.".into());
                return;
            }
            pool::bg(
                || api().get("/oauth/status"),
                |res| {
                    let linked = res.is_ok_and(|v| v.at("anilist").b("connected"));
                    if linked && p().get_anilist() == "waiting" {
                        stop_polling();
                        p().set_anilist("linked".into());
                        who();
                        toast::say("AniList is linked");
                        changed();
                    }
                },
            );
        })
    });
}

fn stop_polling() {
    POLL.with(slint::Timer::stop);
}

fn unlink() {
    p().set_anilist_busy(true);
    pool::bg(
        || api().delete("/oauth/anilist"),
        |res| {
            p().set_anilist_busy(false);
            match res {
                Ok(_) => {
                    p().set_anilist_name("".into());
                    p().set_anilist_face(Default::default());
                    toast::say("AniList isn't linked any more");
                    status();
                    changed();
                }
                Err(e) => p().set_anilist_error(e.into()),
            }
        },
    );
}
