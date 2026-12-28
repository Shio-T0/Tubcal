//! AniList on Android: the desktop's own half of it (signing in, and what the Anime
//! and Read rooms ask), and the calls Kotlin makes to it (parts/anilist).
#![allow(dead_code)]

use tubcal_core::*;

#[path = "../../../../desktop/modules/anilist/src/backend/mod.rs"]
mod backend;

use backend::AniList;
use bridge::{Answer, n, s};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::OnceLock;

phone!("tubcal/anilist/Lib", open, call);

static API: OnceLock<AniList> = OnceLock::new();

fn open() -> Result<(), String> {
    let b = tubcal_core::backend::Backend::open(&local::state_dir(), local::private())?;
    let _ = API.set(AniList::add(&b)?);
    Ok(())
}

fn api() -> &'static AniList {
    API.get().expect("opened first")
}

fn call(what: &str, a: Value) -> Answer {
    let path = s(&a, "path");
    match what {
        "get" => match api().get_page(path) {
            Ok(v) => Ok(v),
            // when AniList says how long to wait, so does the page
            Err(e) => Err(match e.retry_after {
                Some(t) => format!("{} Try again in {} seconds.", e.message, t.as_secs()),
                None => e.message,
            }),
        },
        "post" => api().post(path, &a["body"]),
        "delete" => api().delete(path),
        "forget" => {
            // asked for again: past what's kept for two minutes
            api().post("/refresh?scope=anime", &json!({}))
        }

        "status" => {
            let v = api().get("/oauth/status")?;
            let client: String = api().db().query_row("SELECT client_id FROM oauth WHERE provider='anilist'", [], |r| r.get(0)).unwrap_or_default();
            Ok(json!({ "configured": v["anilist"]["configured"], "connected": v["anilist"]["connected"], "client": client, "redirect": backend::redirect_uri() }))
        }
        "account" => api().account(),
        "credentials" => api().put("/oauth/anilist/credentials", &a),
        "login" => Ok(json!(api().login()?)),
        "cancel" => {
            api().cancel_login();
            Ok(Value::Null)
        }
        "leave" => api().delete("/oauth/anilist"),
        // the sign-in your computer has, given over the paired link
        "adopt" => {
            let (client, token, until) = (s(&a, "client"), s(&a, "token"), n(&a, "until"));
            if token.is_empty() || until <= tubcal_core::backend::now() {
                return Err("The computer isn't signed in to AniList.".into());
            }
            api().cancel_login();
            api()
                .db()
                .execute("INSERT OR REPLACE INTO oauth(provider,client_id,client_secret,access_token,expires_at) VALUES('anilist',?,'',?,?)", params![client, token, until])
                .map_err(|e| e.to_string())?;
            api().post("/refresh?scope=anime", &json!({}))
        }
        // this far in an episode: past four fifths AniList counts it
        "watched" => api().post("/progress", &json!({ "item_id": s(&a, "id"), "position": a["position"], "duration": a["duration"] })),
        _ => Err(format!("AniList has no call named {what}.")),
    }
}
