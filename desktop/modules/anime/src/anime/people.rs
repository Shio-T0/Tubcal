//! The people of the room: a character's page (who they are, and every title
//! they're in with the voice they had there), and a voice actor's (or anyone
//! else on a title's staff): their parts year by year, and their other work.
//! Both read one AniList record from the server and compare it with your list.

use super::browse::{face_of, picture};
use super::{Ctx, md, show_of, ss};
use crate::api::{Get, api};
use crate::images::{self, Size};
use crate::{Appearance, CharacterView, Choice, Face, PersonView, Role, RoleYear, Stat, actions, fmt, nav, pool, store, toast, ui};
use serde_json::{Value, json};
use slint::{Color, ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[cfg(test)]
mod tests {
    #[test]
    fn tall_names() {
        assert_eq!(super::tall("竈門 炭治郎"), "竈\n門\n炭\n治\n郎");
        assert_eq!(super::tall("Light Yagami"), "");
        assert_eq!(super::tall("ルフィ"), "ル\nフ\nィ");
        assert_eq!(super::tall(""), "");
    }
}

#[derive(Default)]
struct P {
    // the character on screen
    cid: i64,
    ctoken: u64,
    character: Value,
    spoilers: bool,
    language: String,
    // the person on screen
    pid: i64,
    ptoken: u64,
    person: Value,
    filter: String,
}

thread_local! {
    static S: RefCell<P> = RefCell::new(P::default());
}

fn with<R>(f: impl FnOnce(&mut P) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn cv() -> CharacterView<'static> {
    ui().global::<CharacterView>()
}

fn pv() -> PersonView<'static> {
    ui().global::<PersonView>()
}

pub fn init() {
    let c = cv();
    c.on_toggle_spoilers(|| {
        with(|s| s.spoilers = !s.spoilers);
        fill_character();
    });
    c.on_set_language(|l| {
        with(|s| s.language = l.to_string());
        fill_character();
    });
    c.on_toggle_save(|| {
        let item = with(|s| entity_item("character", &s.character));
        let id = item.s("id").to_string();
        store::remember(&item);
        actions::toggle_save(&id);
    });
    c.on_toggle_favourite(|| {
        let id = with(|s| s.cid);
        favourite("character", id, |on, n| {
            with(|s| {
                s.character["is_favourite"] = json!(on);
                s.character["favourites"] = json!(n);
            });
            fill_character();
        });
    });
    c.on_link(|l| link(&l));

    let p = pv();
    p.on_set_filter(|f| {
        with(|s| s.filter = f.to_string());
        fill_person();
    });
    p.on_toggle_save(|| {
        let item = with(|s| entity_item("staff", &s.person));
        let id = item.s("id").to_string();
        store::remember(&item);
        actions::toggle_save(&id);
    });
    p.on_toggle_favourite(|| {
        let id = with(|s| s.pid);
        favourite("staff", id, |on, n| {
            with(|s| {
                s.person["is_favourite"] = json!(on);
                s.person["favourites"] = json!(n);
            });
            fill_person();
        });
    });
    p.on_link(|l| link(&l));
}

/// A link in a bio: a page of the app, the web, or the spoilers.
pub fn link(l: &str) {
    if l == "spoilers:" {
        with(|s| s.spoilers = true);
        fill_character();
    } else if l.starts_with("https://") || l.starts_with("http://") {
        actions::open_web(l);
    } else if !l.is_empty() {
        nav::go(l);
    }
}

/// Who's on the page, to share them.
pub fn thing(kind: &str) -> Option<super::cards::Thing> {
    with(|s| super::cards::Thing::of(kind, if kind == "character" { &s.character } else { &s.person }))
}

/// A character, a person or a studio as Saved keeps it (the web's shape, so
/// either can open what the other saved).
pub fn entity_item(kind: &str, v: &Value) -> Value {
    let id = v.i("id").unwrap_or(0);
    let route = match kind {
        "character" => "character",
        "staff" => "voice",
        _ => "studio",
    };
    let sub = match kind {
        "character" => v.list("appearances").first().map(|a| a.at("media").s("title").to_string()).unwrap_or_default(),
        "staff" => v.list("occupations").iter().filter_map(Value::as_str).next().unwrap_or("").to_string(),
        _ => "Studio".to_string(),
    };
    let image = picture(v.s("image"));
    json!({
        "id": format!("anilist-{kind}:{id}"),
        "platform": "anime",
        "title": v.s("name"),
        "url": format!("/anime/{route}/{id}"),
        "thumbnail": if image.is_empty() { Value::Null } else { json!(image) },
        "source": if sub.is_empty() { Value::Null } else { json!(sub) },
        "extra": { "kind": kind, "anilist_id": id, "native": v.get("native").cloned().unwrap_or(Value::Null) },
    })
}

/// Heart something on AniList (it's a toggle there), then say how it stands.
pub fn favourite(kind: &'static str, id: i64, done: impl FnOnce(bool, i64) + 'static) {
    if !super::connected() {
        toast::bad("Link AniList in the settings first.");
        return;
    }
    busy(kind, true);
    pool::bg(
        move || api().post("/anime/favourite", &json!({ "kind": kind, "id": id })),
        move |res| {
            busy(kind, false);
            match res {
                Ok(v) => {
                    let on = v.b("is_favourite");
                    toast::say(if on { "In your favourites on AniList" } else { "Out of your favourites" });
                    done(on, v.i("favourites").unwrap_or(0));
                }
                Err(e) => toast::bad(&e),
            }
        },
    );
}

fn busy(kind: &str, on: bool) {
    match kind {
        "character" => cv().set_fav_busy(on),
        "staff" => pv().set_fav_busy(on),
        "anime" => super::title::fav_busy(on),
        _ => ui().global::<crate::StudioView>().set_fav_busy(on),
    }
}

pub fn saved_changed(id: &str) {
    if let Some(n) = id.strip_prefix("anilist-character:").and_then(|x| x.parse::<i64>().ok()) {
        if with(|s| s.cid) == n {
            cv().set_saved(store::is_saved(id));
        }
    }
    if let Some(n) = id.strip_prefix("anilist-staff:").and_then(|x| x.parse::<i64>().ok()) {
        if with(|s| s.pid) == n {
            pv().set_saved(store::is_saved(id));
        }
    }
}

// ── words ───────────────────────────────────────────────────────────────────

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// AniList's fuzzy date: "13 October 1993", "13 October", "1993".
pub fn birth_words(b: &Value) -> String {
    let (y, m, d) = (b.i("year"), b.i("month"), b.i("day"));
    let month = m.and_then(|m| MONTHS.get((m - 1).max(0) as usize)).copied();
    match (d, month, y) {
        (Some(d), Some(m), Some(y)) => format!("{d} {m} {y}"),
        (Some(d), Some(m), None) => format!("{d} {m}"),
        (None, Some(m), Some(y)) => format!("{m} {y}"),
        (_, _, Some(y)) => y.to_string(),
        _ => String::new(),
    }
}

fn role_word(r: &str) -> &'static str {
    match r {
        "MAIN" => "Main role",
        "SUPPORTING" => "Supporting",
        "BACKGROUND" => "In the background",
        _ => "",
    }
}

fn year_of(m: &Value) -> i64 {
    m.i("year").or(m.i("start_year")).unwrap_or(0)
}

/// Your list's word on a title: its status, from the list here or the record.
fn status_of(m: &Value) -> String {
    let id = m.i("id").unwrap_or(0);
    super::entry(id).map(|e| e.s("status").to_string()).unwrap_or_else(|| m.at("list_entry").s("status").to_string())
}

fn seen(status: &str) -> bool {
    matches!(status, "COMPLETED" | "CURRENT" | "REPEATING" | "PAUSED" | "DROPPED")
}

fn tint_of(hex: &str) -> Color {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return Color::from_argb_u8(0, 0, 0, 0);
    }
    let n = u32::from_str_radix(h, 16).unwrap_or(0);
    Color::from_rgb_u8((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

fn set_role_images(r: &mut Role, url: &str, img: &Image) -> bool {
    let mut hit = false;
    if r.character.image_url == url {
        r.character.image = img.clone();
        hit = true;
    }
    if r.show.cover_url == url {
        r.show.cover = img.clone();
        hit = true;
    }
    hit
}

fn roles_model(rows: Vec<Role>) -> ModelRc<Role> {
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, set_role_images);
    ModelRc::from(m)
}

/// A name in Japanese, Chinese or Korean, a character a line, to be read
/// downwards; anything else isn't written that way, and gives "".
fn tall(native: &str) -> String {
    let cjk = |c: char| matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff);
    let chars: Vec<char> = native.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.is_empty() || chars.len() > 14 || !chars.iter().all(|c| cjk(*c) || *c == '・' || *c == 'ー' || *c == '＝') {
        return String::new();
    }
    // the long vowel mark and the dot turn to stand upright in a column
    chars.iter().map(|c| match c {
        'ー' => '｜',
        '・' => '・',
        _ => *c,
    }).map(String::from).collect::<Vec<_>>().join("\n")
}

// ── a character ─────────────────────────────────────────────────────────────

pub fn open_character(id: i64, again: bool) {
    if with(|s| s.cid) != id {
        with(|s| {
            s.cid = id;
            s.character = Value::Null;
            s.spoilers = false;
        });
        let c = cv();
        c.set_id(id as i32);
        c.set_name("".into());
        c.set_native("".into());
        c.set_image(Image::default());
        c.set_appearances(ModelRc::default());
        c.set_vitals(ModelRc::default());
        c.set_bio(crate::rich::styled(""));
        c.set_bio_empty(true);
        c.set_error("".into());
        c.set_tint(Color::from_argb_u8(0, 0, 0, 0));
    } else if !again {
        fill_character();
        return;
    }
    let token = with(|s| {
        s.ctoken += 1;
        s.ctoken
    });
    cv().set_loading(true);
    pool::bg(
        move || api().get(&format!("/anime/character/{id}")),
        move |res| {
            if with(|s| s.ctoken) != token {
                return;
            }
            let c = cv();
            c.set_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.character = v);
                    fill_character();
                }
                Err(e) => c.set_error(e.into()),
            }
        },
    );
}

fn languages(apps: &[Value]) -> Vec<String> {
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    for a in apps {
        for v in a.list("voices") {
            let l = v.s("language");
            if !l.is_empty() {
                *n.entry(l.to_string()).or_default() += 1;
            }
        }
    }
    let mut out: Vec<(String, usize)> = n.into_iter().collect();
    out.sort_by(|a, b| (a.0 != "Japanese").cmp(&(b.0 != "Japanese")).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
    out.into_iter().map(|x| x.0).collect()
}

fn fill_character() {
    let (v, spoilers, mut language) = with(|s| (s.character.clone(), s.spoilers, s.language.clone()));
    if v.is_null() {
        return;
    }
    let c = cv();
    let id = v.i("id").unwrap_or(0);
    c.set_name(v.s("name").into());
    c.set_native(v.s("native").into());
    c.set_native_tall(tall(v.s("native")).into());
    let img = picture(v.s("image"));
    images::when(&img, Size::Thumb, move |i| {
        if with(|s| s.cid) == id {
            cv().set_image(i);
        }
    });
    let aliases: Vec<&str> = v.list("aliases").iter().filter_map(Value::as_str).collect();
    c.set_aliases(if aliases.is_empty() { "".into() } else { format!("Also called {}", aliases.join(", ")).into() });
    let hidden: Vec<&str> = v.list("spoiler_aliases").iter().filter_map(Value::as_str).collect();
    c.set_hidden_aliases(if hidden.is_empty() { "".into() } else { hidden.join(", ").into() });

    let mut vitals = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.trim().is_empty() {
            vitals.push(Stat { label: label.into(), value: value.into() });
        }
    };
    add("Age", v.s("age").to_string());
    add("Birthday", birth_words(v.at("birth")));
    add("Gender", v.s("gender").to_string());
    add("Blood type", v.s("blood_type").to_string());
    c.set_vitals(ModelRc::new(VecModel::from(vitals)));

    let bio = md::bio(v.s("description"), spoilers);
    c.set_bio(crate::rich::styled(&bio.markdown));
    c.set_bio_empty(bio.empty);
    c.set_has_spoilers(bio.spoilers || !hidden.is_empty());
    c.set_spoilers(spoilers);
    let hearts = v.i("favourites").unwrap_or(0);
    c.set_loved(if hearts > 0 { format!("{} people have them among their favourites", fmt::grouped(hearts)).into() } else { "".into() });
    c.set_favourite(v.b("is_favourite"));
    c.set_saved(store::is_saved(&format!("anilist-character:{id}")));
    c.set_web(v.s("site_url").into());

    // what they're best known from (the server sends the most popular first)
    let apps = v.list("appearances");
    let first = apps.first().map(|a| a.at("media"));
    c.set_known_for(first.map(|m| m.s("title").to_string()).unwrap_or_default().into());
    c.set_known_for_id(first.and_then(|m| m.i("id")).unwrap_or(0) as i32);
    c.set_tint(first.map(|m| tint_of(m.s("color"))).unwrap_or(Color::from_argb_u8(0, 0, 0, 0)));

    // every voice they've had, the language you hear most first
    let langs = languages(apps);
    let mut voices: Vec<Face> = Vec::new();
    let mut have = std::collections::HashSet::new();
    for l in &langs {
        for a in apps {
            for x in a.list("voices").iter().filter(|x| x.s("language") == l) {
                if have.insert(x.i("id").unwrap_or(0)) {
                    let note = x.s("dub_group");
                    voices.push(face_of(x, "staff", if note.is_empty() { l.clone() } else { format!("{l} · {note}") }));
                }
            }
        }
    }
    c.set_voices(super::browse::faces(voices));

    if !langs.contains(&language) {
        language = langs.first().cloned().unwrap_or_else(|| "Japanese".into());
        with(|s| s.language = language.clone());
    }
    c.set_languages(ModelRc::new(VecModel::from(langs.iter().map(|l| Choice { key: ss(l), label: ss(l), ..Default::default() }).collect::<Vec<_>>())));
    c.set_language(language.clone().into());

    // in the order they came out: a life told from the start
    let mut ordered: Vec<&Value> = apps.iter().collect();
    ordered.sort_by_key(|a| {
        let m = a.at("media");
        let d = m.s("start_date");
        if d.is_empty() { format!("{:04}-99", year_of(m).max(9999)) } else { d.to_string() }
    });
    let mut seen_n = 0;
    let rows: Vec<Appearance> = ordered
        .iter()
        .map(|a| {
            let m = a.at("media");
            super::remember_known(m);
            if seen(&status_of(m)) {
                seen_n += 1;
            }
            let mut show = show_of(m, Ctx::Poster);
            show.line = ss(super::when_of(m));
            let voice = a.list("voices").iter().find(|x| x.s("language") == language);
            let voice = match voice {
                Some(x) => face_of(x, "staff", x.s("native").to_string()),
                None => Face::default(),
            };
            let y = year_of(m);
            let year = if y > 0 { y.to_string() } else { "Soon".to_string() };
            let (season, after) = match m.s("season") {
                s if !s.is_empty() && y > 0 => (super::shape::season_word(s).to_string(), year.clone()),
                _ => (year.clone(), super::shape::format_word(m.s("format")).to_string()),
            };
            Appearance {
                show,
                year: ss(year),
                season: ss(season),
                after: ss(after),
                role: ss(role_word(a.s("role"))),
                main: a.s("role") == "MAIN",
                voice,
            }
        })
        .collect();
    let total = rows.len();
    c.set_seen_note(ss(match (seen_n, total) {
        (_, 0) => String::new(),
        (0, 1) => "You haven't seen it yet".into(),
        (0, n) => format!("You haven't seen any of the {n} yet"),
        (1, 1) => "You've seen it".into(),
        (s, n) if s == n => format!("You've seen all {n}"),
        (s, n) => format!("You've seen {s} of the {n}"),
    }));
    let m = Rc::new(VecModel::from(rows));
    images::watch_model(&m, |a: &mut Appearance, url, img| {
        let mut hit = false;
        if a.show.cover_url == url {
            a.show.cover = img.clone();
            hit = true;
        }
        if a.voice.image_url == url {
            a.voice.image = img.clone();
            hit = true;
        }
        hit
    });
    c.set_appearances(ModelRc::from(m));
}

// ── a person ────────────────────────────────────────────────────────────────

pub fn open_person(id: i64, again: bool) {
    if with(|s| s.pid) != id {
        with(|s| {
            s.pid = id;
            s.person = Value::Null;
            s.filter = "all".into();
        });
        let p = pv();
        p.set_id(id as i32);
        p.set_name("".into());
        p.set_native("".into());
        p.set_image(Image::default());
        p.set_years(ModelRc::default());
        p.set_credits(ModelRc::default());
        p.set_figures(ModelRc::default());
        p.set_vitals(ModelRc::default());
        p.set_bio(crate::rich::styled(""));
        p.set_bio_empty(true);
        p.set_error("".into());
        p.set_filter("all".into());
    } else if !again {
        fill_person();
        return;
    }
    let token = with(|s| {
        s.ptoken += 1;
        s.ptoken
    });
    pv().set_loading(true);
    pool::bg(
        move || api().get(&format!("/anime/staff/{id}")),
        move |res| {
            if with(|s| s.ptoken) != token {
                return;
            }
            let p = pv();
            p.set_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.person = v);
                    fill_person();
                }
                Err(e) => p.set_error(e.into()),
            }
        },
    );
}

fn fill_person() {
    let (v, filter) = with(|s| (s.person.clone(), s.filter.clone()));
    if v.is_null() {
        return;
    }
    let p = pv();
    let id = v.i("id").unwrap_or(0);
    p.set_name(v.s("name").into());
    p.set_native(v.s("native").into());
    let img = picture(v.s("image"));
    images::when(&img, Size::Thumb, move |i| {
        if with(|s| s.pid) == id {
            pv().set_image(i);
        }
    });
    let occupations: Vec<&str> = v.list("occupations").iter().filter_map(Value::as_str).collect();
    let mut kicker: Vec<String> = occupations.iter().take(3).map(|o| o.to_string()).collect();
    if !v.s("language").is_empty() && occupations.iter().any(|o| o.to_lowercase().contains("voice")) {
        kicker.push(v.s("language").to_string());
    }
    p.set_kicker(kicker.join("  ·  ").to_uppercase().into());

    let born = birth_words(v.at("birth"));
    let died = birth_words(v.at("death"));
    let active = v.at("years_active");
    let since = active.i("start");
    let until = active.i("end");
    let mut facts = Vec::new();
    if !born.is_empty() {
        facts.push(format!("Born {born}"));
    }
    if !v.s("home_town").is_empty() {
        facts.push(v.s("home_town").to_string());
    }
    if !died.is_empty() {
        facts.push(format!("Died {died}"));
    }
    p.set_facts(facts.join("  ·  ").into());

    let mut vitals = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.trim().is_empty() {
            vitals.push(Stat { label: label.into(), value: value.into() });
        }
    };
    add("Born", born.clone());
    if died.is_empty() {
        add("Age", v.i("age").map(|a| a.to_string()).unwrap_or_default());
    } else {
        add("Died", died);
    }
    add("From", v.s("home_town").to_string());
    add("Gender", v.s("gender").to_string());
    add("Blood type", v.s("blood_type").to_string());
    add(
        "Working",
        match (since, until) {
            (Some(a), Some(b)) if a == b => a.to_string(),
            (Some(a), Some(b)) => format!("{a} to {b}"),
            (Some(a), None) => format!("Since {a}"),
            _ => String::new(),
        },
    );
    if occupations.len() > 1 {
        add("Work", occupations.join(", "));
    }
    p.set_vitals(ModelRc::new(VecModel::from(vitals)));

    let bio = md::bio(v.s("description"), true);
    p.set_bio(crate::rich::styled(&bio.markdown));
    p.set_bio_empty(bio.empty);
    let hearts = v.i("favourites").unwrap_or(0);
    p.set_loved(if hearts > 0 { format!("{} people have them among their favourites", fmt::grouped(hearts)).into() } else { "".into() });
    p.set_favourite(v.b("is_favourite"));
    p.set_saved(store::is_saved(&format!("anilist-staff:{id}")));
    p.set_web(v.s("site_url").into());

    // their parts, one card a character
    struct R {
        year: i64,
        main: bool,
        seen: bool,
        role: Role,
    }
    let mut all: Vec<R> = Vec::new();
    let mut titles_seen = std::collections::HashSet::new();
    let mut titles = std::collections::HashSet::new();
    for r in v.list("roles") {
        let m = r.at("media");
        super::remember_known(m);
        let mid = m.i("id").unwrap_or(0);
        let status = status_of(m);
        titles.insert(mid);
        if seen(&status) {
            titles_seen.insert(mid);
        }
        let mut show = show_of(m, Ctx::Poster);
        show.line = ss(super::when_of(m));
        let main = r.s("role") == "MAIN";
        for ch in r.list("characters") {
            let face = face_of(ch, "character", String::new());
            all.push(R {
                year: year_of(m),
                main,
                seen: seen(&status),
                role: Role { character: face, show: show.clone(), role: ss(role_word(r.s("role"))), main },
            });
        }
    }
    let roles_n = all.len();
    let main_n = all.iter().filter(|r| r.main).count();
    let mut figures = Vec::new();
    if roles_n > 0 {
        figures.push(Stat { value: ss(roles_n.to_string()), label: ss(if roles_n == 1 { "part" } else { "parts" }) });
        figures.push(Stat { value: ss(main_n.to_string()), label: ss(if main_n == 1 { "main role" } else { "main roles" }) });
    }
    if let Some(a) = since {
        let now = chrono::Datelike::year(&chrono::Local::now()) as i64;
        let end = until.unwrap_or(now);
        figures.push(Stat { value: ss((end - a + 1).max(1).to_string()), label: ss("years at it") });
    }
    if super::connected() && !titles.is_empty() {
        figures.push(Stat { value: ss(format!("{} of {}", titles_seen.len(), titles.len())), label: ss("of their titles seen") });
    }
    p.set_figures(ModelRc::new(VecModel::from(figures)));
    p.set_has_roles(roles_n > 0);
    let mut filters = vec![
        Choice { key: ss("all"), label: ss("Every part"), note: ss(roles_n.to_string()), ..Default::default() },
        Choice { key: ss("main"), label: ss("Main roles"), note: ss(main_n.to_string()), ..Default::default() },
    ];
    if super::connected() {
        let n = all.iter().filter(|r| r.seen).count();
        filters.push(Choice { key: ss("seen"), label: ss("In what you've seen"), note: ss(n.to_string()), ..Default::default() });
    }
    p.set_filters(ModelRc::new(VecModel::from(filters)));
    p.set_filter(filter.clone().into());

    // newest first, a year at a time
    let mut by_year: BTreeMap<i64, Vec<R>> = BTreeMap::new();
    for r in all.into_iter().filter(|r| match filter.as_str() {
        "main" => r.main,
        "seen" => r.seen,
        _ => true,
    }) {
        by_year.entry(r.year).or_default().push(r);
    }
    let years: Vec<RoleYear> = by_year
        .into_iter()
        .rev()
        .map(|(y, mut rs)| {
            rs.sort_by_key(|r| !r.main);
            let mains = rs.iter().filter(|r| r.main).count();
            let note = match (rs.len(), mains) {
                (1, 1) => "a main role".to_string(),
                (1, _) => "one part".to_string(),
                (n, 0) => format!("{n} parts"),
                (n, m) => format!("{n} parts, {m} main"),
            };
            RoleYear { year: ss(if y > 0 { y.to_string() } else { "To come".into() }), note: ss(note), roles: roles_model(rs.into_iter().map(|r| r.role).collect()) }
        })
        .collect();
    p.set_years(ModelRc::new(VecModel::from(years)));

    // other work: songs, direction, the rest
    let mut credits: Vec<(i64, Role)> = v
        .list("credits")
        .iter()
        .map(|c| {
            let m = c.at("media");
            super::remember_known(m);
            let mut show = show_of(m, Ctx::Poster);
            show.line = ss(super::when_of(m));
            let jobs = c.list("roles").iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            (year_of(m), Role { character: Face::default(), show, role: ss(jobs), main: false })
        })
        .collect();
    credits.sort_by_key(|c| -c.0);
    p.set_credits(roles_model(credits.into_iter().map(|c| c.1).collect()));
}
