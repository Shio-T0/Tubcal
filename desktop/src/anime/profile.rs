//! Someone's AniList profile, yours from the face in the bar: who they are,
//! their numbers, what kinds they watch, how their list is divided, and their
//! favourites. Yours adds what only your list here can tell: the titles you
//! finished month by month this year, and year by year before it.

use super::browse::{face_of, faces, picture};
use super::{Ctx, md, show_of, shows, ss};
use crate::api::{Get, api, seg};
use crate::images::{self, Size};
use crate::{Face, ProfileView, Share, Show, Stat, WeekDay, fmt, nav, pool, ui};
use chrono::{Datelike, Local, TimeZone};
use serde_json::Value;
use slint::{Color, ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;

#[derive(Default)]
struct Pr {
    name: String,
    token: u64,
    data: Value,
}

thread_local! {
    static S: RefCell<Pr> = RefCell::new(Pr::default());
}

fn with<R>(f: impl FnOnce(&mut Pr) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn pv() -> ProfileView<'static> {
    ui().global::<ProfileView>()
}

pub fn init() {
    let p = pv();
    p.on_open_face(|kind, id| {
        let route = match kind.as_str() {
            "character" => format!("character:{id}"),
            "studio" => format!("studio:{id}"),
            _ => format!("person:{id}"),
        };
        nav::go(&route);
    });
    p.on_link(|l| super::people::link(&l));
}

pub fn open(name: &str, again: bool) {
    let name = if name.is_empty() { super::viewer().s("name").to_string() } else { name.to_string() };
    if name.is_empty() {
        pv().set_error("Link AniList in the settings to see your profile here.".into());
        return;
    }
    if with(|s| s.name == name) && !again {
        fill();
        return;
    }
    if with(|s| s.name != name) {
        with(|s| {
            s.name = name.clone();
            s.data = Value::Null;
        });
        let p = pv();
        p.set_name(name.clone().into());
        p.set_avatar(Image::default());
        p.set_banner(Image::default());
        p.set_figures(ModelRc::default());
        p.set_genres(ModelRc::default());
        p.set_formats(ModelRc::default());
        p.set_shelves(ModelRc::default());
        p.set_favourites(ModelRc::default());
        p.set_characters(ModelRc::default());
        p.set_people(ModelRc::default());
        p.set_studios(ModelRc::default());
        p.set_months(ModelRc::default());
        p.set_years(ModelRc::default());
        p.set_watching(ModelRc::default());
        p.set_about(crate::rich::styled(""));
        p.set_about_empty(true);
        p.set_error("".into());
    }
    let token = with(|s| {
        s.token += 1;
        s.token
    });
    pv().set_loading(true);
    pool::bg(
        move || api().get_slow(&format!("/anime/user/{}", seg(&name)), 60),
        move |res| {
            if with(|s| s.token) != token {
                return;
            }
            let p = pv();
            p.set_loading(false);
            match res {
                Ok(v) => {
                    with(|s| s.data = v);
                    fill();
                }
                Err(e) => p.set_error(e.into()),
            }
        },
    );
}

/// AniList's profile colours, muted to sit with the rest of the room.
pub(crate) fn tint_of(name: &str) -> Color {
    let rgb = match name {
        "blue" => (0x5a, 0x7f, 0xa8),
        "purple" => (0x86, 0x6f, 0xa8),
        "pink" => (0xb0, 0x72, 0x8e),
        "orange" => (0xc0, 0x84, 0x58),
        "red" => (0xb0, 0x5c, 0x52),
        "green" => (0x6c, 0x8f, 0x62),
        "gray" => (0x8a, 0x86, 0x80),
        h if h.starts_with('#') && h.len() == 7 => {
            let n = u32::from_str_radix(&h[1..], 16).unwrap_or(0x8a8680);
            ((n >> 16) as u8, (n >> 8) as u8, n as u8)
        }
        _ => return Color::from_argb_u8(0, 0, 0, 0),
    };
    Color::from_rgb_u8(rgb.0, rgb.1, rgb.2)
}

fn status_word(s: &str) -> &'static str {
    match s {
        "CURRENT" => "Watching",
        "COMPLETED" => "Completed",
        "PLANNING" => "Planning",
        "PAUSED" => "Paused",
        "DROPPED" => "Dropped",
        "REPEATING" => "Rewatching",
        _ => "Other",
    }
}

fn status_tone(s: &str) -> i32 {
    match s {
        "CURRENT" => 0,
        "REPEATING" => 1,
        "COMPLETED" => 4,
        "PLANNING" => 5,
        "PAUSED" => 2,
        _ => 3,
    }
}

fn fill() {
    let v = with(|s| s.data.clone());
    if v.is_null() {
        return;
    }
    let p = pv();
    let name = v.s("name").to_string();
    let me = !name.is_empty() && super::viewer().s("name").eq_ignore_ascii_case(&name);
    p.set_name(name.clone().into());
    p.set_me(me);
    p.set_tint(tint_of(v.s("color")));
    p.set_web(v.s("site_url").into());
    let want = name.clone();
    let avatar = picture(v.s("avatar"));
    images::when(&avatar, Size::Thumb, move |img| {
        if with(|s| s.name == want) {
            pv().set_avatar(img);
        }
    });
    let want = name.clone();
    images::when(v.s("banner"), Size::Large, move |img| {
        if with(|s| s.name == want) {
            pv().set_banner(img);
        }
    });
    let since = v.i("created_at").and_then(|t| Local.timestamp_opt(t, 0).single()).map(|d| format!("On AniList since {}", d.format("%B %Y"))).unwrap_or_default();
    p.set_since(since.into());
    let once: Vec<&str> = v.list("previous_names").iter().filter_map(Value::as_str).collect();
    p.set_once(if once.is_empty() { "".into() } else { format!("Once called {}", once.join(", ")).into() });
    let about = md::bio(v.s("about"), true);
    p.set_about(crate::rich::styled(&about.markdown));
    p.set_about_empty(about.empty);
    let (fers, fing) = (v.i("followers_count").unwrap_or(0), v.i("following_count").unwrap_or(0));
    p.set_follows(
        format!(
            "{} · {}",
            match fers {
                0 => "No followers yet".to_string(),
                1 => "1 follower".to_string(),
                n => format!("{} followers", fmt::grouped(n)),
            },
            if fing == 0 { "follows no one".to_string() } else { format!("follows {}", fmt::grouped(fing)) }
        )
        .into(),
    );

    // the numbers
    let st = v.at("stats");
    let mut figures = Vec::new();
    let count = st.i("count").unwrap_or(0);
    let eps = st.i("episodes").unwrap_or(0);
    let mins = st.i("minutes").unwrap_or(0);
    let mean = st.f("mean_score").unwrap_or(0.0);
    figures.push(Stat { value: ss(fmt::grouped(count)), label: ss("titles") });
    figures.push(Stat { value: ss(fmt::grouped(eps)), label: ss("episodes") });
    figures.push(Stat { value: ss(format!("{:.0}", mins as f64 / 1440.0)), label: ss("days of watching") });
    if mean > 0.0 {
        figures.push(Stat { value: ss(format!("{mean:.0}")), label: ss("average score") });
    }
    p.set_figures(ModelRc::new(VecModel::from(figures)));
    let dev = st.f("std_dev").unwrap_or(0.0);
    p.set_spread(ss(if mean > 0.0 && dev > 0.0 {
        let who = if me { "Your" } else { "Their" };
        format!("{who} scores sit about {dev:.0} points either side of {mean:.0}.")
    } else {
        String::new()
    }));

    let genres = st.list("genres");
    let top = genres.first().and_then(|g| g.i("count")).unwrap_or(1).max(1);
    p.set_genres(ModelRc::new(VecModel::from(
        genres
            .iter()
            .take(8)
            .map(|g| {
                let n = g.i("count").unwrap_or(0);
                Share { key: ss(g.s("genre")), label: ss(g.s("genre")), value: ss(n.to_string()), share: n as f32 / top as f32, tone: 0 }
            })
            .collect::<Vec<_>>(),
    )));
    let total = |rows: &[Value]| rows.iter().map(|r| r.i("count").unwrap_or(0)).sum::<i64>().max(1);
    let formats = st.list("formats");
    let ft = total(formats);
    let mut fs: Vec<&Value> = formats.iter().collect();
    fs.sort_by_key(|f| -f.i("count").unwrap_or(0));
    p.set_formats(ModelRc::new(VecModel::from(
        fs.iter()
            .enumerate()
            .map(|(i, f)| {
                let n = f.i("count").unwrap_or(0);
                Share { key: ss(f.s("format")), label: ss(super::shape::format_word(f.s("format"))), value: ss(n.to_string()), share: n as f32 / ft as f32, tone: i.min(3) as i32 }
            })
            .collect::<Vec<_>>(),
    )));
    let statuses = st.list("statuses");
    let stt = total(statuses);
    let order = ["CURRENT", "REPEATING", "COMPLETED", "PAUSED", "DROPPED", "PLANNING"];
    let mut ss_: Vec<&Value> = statuses.iter().collect();
    ss_.sort_by_key(|s| order.iter().position(|o| *o == s.s("status")).unwrap_or(9));
    p.set_shelves(ModelRc::new(VecModel::from(
        ss_.iter()
            .map(|s| {
                let n = s.i("count").unwrap_or(0);
                Share { key: ss(s.s("status")), label: ss(status_word(s.s("status"))), value: ss(n.to_string()), share: n as f32 / stt as f32, tone: status_tone(s.s("status")) }
            })
            .collect::<Vec<_>>(),
    )));

    // favourites
    let favs: Vec<Show> = v
        .list("favourites")
        .iter()
        .map(|m| {
            let full = super::media(m.i("id").unwrap_or(0));
            match full {
                Some(full) => show_of(&full, Ctx::Poster),
                None => {
                    let cover = m.s("cover").to_string();
                    Show { id: m.i("id").unwrap_or(0) as i32, title: m.s("title").into(), cover: images::get(&cover, Size::Thumb), cover_url: cover.into(), ..Default::default() }
                }
            }
        })
        .collect();
    p.set_favourites(shows(favs));
    p.set_characters(faces(v.list("favourite_characters").iter().map(|c| face_of(c, "character", String::new())).collect()));
    p.set_people(faces(v.list("favourite_staff").iter().map(|c| face_of(c, "staff", String::new())).collect()));
    p.set_studios(ModelRc::new(VecModel::from(
        v.list("favourite_studios")
            .iter()
            .map(|c| Face { id: c.i("id").unwrap_or(0) as i32, kind: ss("studio"), name: ss(c.s("name")), ..Default::default() })
            .collect::<Vec<Face>>(),
    )));

    // yours alone: what your list here says about the year
    if me {
        fill_mine();
    } else {
        p.set_months(ModelRc::default());
        p.set_years(ModelRc::default());
        p.set_watching(ModelRc::default());
    }
}

fn fill_mine() {
    let p = pv();
    let entries = super::entries();
    let now = Local::now();
    let year = now.year();
    let mut months = [0i32; 12];
    let mut years: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    for e in &entries {
        let d = e.s("completed_at");
        let Ok(day) = chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d") else { continue };
        if day.year() == year {
            months[day.month0() as usize] += 1;
        }
        *years.entry(day.year()).or_default() += 1;
    }
    let most = *months.iter().max().unwrap_or(&0);
    let letters = ["J", "F", "M", "A", "M", "J", "J", "A", "S", "O", "N", "D"];
    let rows: Vec<WeekDay> = months
        .iter()
        .enumerate()
        .map(|(i, n)| WeekDay { label: ss(letters[i]), count: *n, share: if most > 0 { *n as f32 / most as f32 } else { 0.0 }, today: i as u32 == now.month0() })
        .collect();
    let this_year: i32 = months.iter().sum();
    p.set_months(ModelRc::new(VecModel::from(if this_year > 0 { rows } else { Vec::new() })));
    p.set_months_note(ss(match this_year {
        0 => String::new(),
        1 => format!("One title finished in {year}"),
        n => format!("{n} titles finished in {year}"),
    }));
    let first = years.keys().next().copied().unwrap_or(year).max(year - 9);
    let most_y = years.range(first..).map(|x| *x.1).max().unwrap_or(0);
    let ys: Vec<WeekDay> = (first..=year)
        .map(|y| {
            let n = years.get(&y).copied().unwrap_or(0);
            WeekDay { label: ss(format!("’{:02}", y % 100)), count: n, share: if most_y > 0 { n as f32 / most_y as f32 } else { 0.0 }, today: y == year }
        })
        .collect();
    let dated: i32 = years.values().sum();
    p.set_years(ModelRc::new(VecModel::from(if ys.len() > 1 && dated > 0 { ys } else { Vec::new() })));
    p.set_years_note(ss(if dated > 0 { format!("{dated} with the day you finished them") } else { String::new() }));

    let mut watching: Vec<&Value> = entries.iter().filter(|e| matches!(e.s("status"), "CURRENT" | "REPEATING")).collect();
    watching.sort_by_key(|e| -e.i("updated_at").unwrap_or(0));
    p.set_watching(shows(
        watching
            .iter()
            .take(14)
            .map(|e| {
                let mut s = show_of(e.at("media"), Ctx::Poster);
                s.line = ss(format!("{} of {}", s.watched, if s.total > 0 { s.total.to_string() } else { format!("{}+", s.aired) }));
                s
            })
            .collect(),
    ));
}
