//! A studio's page: what it's known for, what it makes most, how it sits with
//! you (from your list), and everything it made, a year at a time or ranked.
//! The studio's best known page comes first (its picture, its known works and
//! its genres); the list below asks again when you change its order.

use super::people::{entity_item, favourite};
use super::{Ctx, show_of, shows, ss};
use crate::api::{Get, api, query};
use crate::images::{self, Size};
use crate::{Share, Show, ShowYear, Stat, StudioView, actions, fmt, pool, store, ui};
use serde_json::{Value, json};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

struct St {
    id: i64,
    token: u64,
    studio: Value,
    best: Vec<Value>,
    works: Vec<Value>,
    page: i64,
    more: bool,
    sort: String,
    main_only: bool,
}

impl Default for St {
    fn default() -> Self {
        St { id: 0, token: 0, studio: Value::Null, best: Vec::new(), works: Vec::new(), page: 1, more: false, sort: "newest".into(), main_only: true }
    }
}

thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn sv() -> StudioView<'static> {
    ui().global::<StudioView>()
}

/// The studio on the page, to share it.
pub fn thing() -> Option<super::cards::Thing> {
    with(|s| super::cards::Thing::of("studio", &s.studio))
}

pub fn init() {
    let v = sv();
    v.on_set_sort(|s| {
        with(|st| st.sort = s.to_string());
        load_works(true);
    });
    v.on_set_main_only(|on| {
        with(|st| st.main_only = on);
        load_works(true);
    });
    v.on_more_works(|| {
        if with(|s| s.more) {
            with(|s| s.page += 1);
            load_works(false);
        }
    });
    v.on_retry(|| {
        let first = with(|s| s.works.is_empty());
        if with(|s| s.studio.is_null()) {
            load_head();
        }
        load_works(first);
    });
    v.on_toggle_save(|| {
        let item = with(|s| entity_item("studio", &s.studio));
        let id = item.s("id").to_string();
        store::remember(&item);
        actions::toggle_save(&id);
    });
    v.on_toggle_favourite(|| {
        let id = with(|s| s.id);
        favourite("studio", id, |on, n| {
            with(|s| {
                s.studio["is_favourite"] = json!(on);
                s.studio["favourites"] = json!(n);
            });
            fill_head();
        });
    });
}

pub fn saved_changed(id: &str) {
    if let Some(n) = id.strip_prefix("anilist-studio:").and_then(|x| x.parse::<i64>().ok()) {
        if with(|s| s.id) == n {
            sv().set_saved(store::is_saved(id));
        }
    }
}

pub fn open(id: i64, again: bool) {
    if with(|s| s.id) == id && !again {
        fill_head();
        fill_works();
        return;
    }
    if with(|s| s.id) != id {
        with(|s| {
            *s = St { id, token: s.token, ..St::default() };
        });
        let v = sv();
        v.set_id(id as i32);
        v.set_name("".into());
        v.set_kicker("".into());
        v.set_backdrop(Image::default());
        v.set_backdrop_title("".into());
        v.set_figures(ModelRc::default());
        v.set_known_for(ModelRc::default());
        v.set_genres(ModelRc::default());
        v.set_years(ModelRc::default());
        v.set_works(ModelRc::default());
        v.set_yours("".into());
        v.set_error("".into());
        v.set_sort("newest".into());
        v.set_main_only(true);
    }
    load_head();
    load_works(true);
}

/// The studio, and its best known (sorted by popularity, its own work only).
fn load_head() {
    let id = with(|s| s.id);
    sv().set_loading(true);
    pool::bg(
        move || api().get(&format!("/anime/studio/{id}{}", query(&[("sort", "popular"), ("main", "1")]))),
        move |res| {
            if with(|s| s.id != id) {
                return;
            }
            let v = sv();
            v.set_loading(false);
            match res {
                Ok(d) => {
                    with(|s| {
                        s.studio = d.at("studio").clone();
                        s.best = d.list("items").to_vec();
                    });
                    for m in d.list("items") {
                        super::remember_known(m);
                    }
                    fill_head();
                }
                Err(e) => v.set_error(e.into()),
            }
        },
    );
}

fn load_works(first: bool) {
    let (id, sort, main, page) = with(|s| {
        if first {
            s.page = 1;
            s.works.clear();
            s.more = false;
            s.token += 1;
        }
        (s.id, s.sort.clone(), s.main_only, s.page)
    });
    let token = with(|s| s.token);
    let v = sv();
    v.set_works_error("".into());
    v.set_sort(sort.clone().into());
    v.set_main_only(main);
    if first {
        fill_works();
    }
    v.set_loading_more(true);
    let mut q = vec![("sort", sort.clone()), ("page", page.to_string())];
    if main {
        q.push(("main", "1".into()));
    }
    let pairs: Vec<(&str, &str)> = q.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let path = format!("/anime/studio/{id}{}", query(&pairs));
    pool::bg(
        move || api().get(&path),
        move |res| {
            if with(|s| s.id != id || s.token != token) {
                return;
            }
            let v = sv();
            v.set_loading_more(false);
            match res {
                Ok(d) => {
                    with(|s| {
                        let have: HashSet<i64> = s.works.iter().filter_map(|m| m.i("id")).collect();
                        s.works.extend(d.list("items").iter().filter(|m| !have.contains(&m.i("id").unwrap_or(-1))).cloned());
                        s.more = d.b("has_next");
                        if s.studio.is_null() {
                            s.studio = d.at("studio").clone();
                        }
                    });
                    for m in d.list("items") {
                        super::remember_known(m);
                    }
                    if first && with(|s| s.best.is_empty()) {
                        fill_head();
                    }
                    fill_works();
                }
                Err(_) => {
                    // the page's head may well be there: say it here, where the list would be
                    if with(|s| s.page > 1) {
                        with(|s| s.page -= 1);
                    }
                    v.set_works_error("AniList didn't answer this time.".into());
                }
            }
        },
    );
}

fn fill_head() {
    let (st, best) = with(|s| (s.studio.clone(), s.best.clone()));
    if st.is_null() {
        return;
    }
    let v = sv();
    v.set_error("".into());
    let id = st.i("id").unwrap_or(0);
    v.set_name(st.s("name").into());
    v.set_kicker(if st.b("animation") { "ANIMATION STUDIO".into() } else { "PRODUCER".into() });
    v.set_favourite(st.b("is_favourite"));
    v.set_saved(store::is_saved(&format!("anilist-studio:{id}")));
    v.set_web(st.s("site_url").into());

    // its best known picture behind its name
    if let Some(m) = best.iter().find(|m| !m.s("banner").is_empty()) {
        v.set_backdrop_title(m.s("title").into());
        let url = m.s("banner").to_string();
        images::when(&url, Size::Large, move |img| {
            if with(|s| s.id) == id {
                sv().set_backdrop(img);
            }
        });
    }
    v.set_known_for(shows(
        best.iter()
            .take(6)
            .map(|m| {
                let mut s = show_of(m, Ctx::Work);
                s.line = ss([super::when_of(m), m.i("score").filter(|x| *x > 0).map(|x| format!("{x}%")).unwrap_or_default()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "));
                s
            })
            .collect(),
    ));

    // what it makes most, among its forty best known
    let mut count: HashMap<String, usize> = HashMap::new();
    for m in &best {
        for g in m.list("genres").iter().filter_map(Value::as_str) {
            *count.entry(g.to_string()).or_default() += 1;
        }
    }
    let mut gs: Vec<(String, usize)> = count.into_iter().collect();
    gs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top = gs.first().map(|g| g.1).unwrap_or(1).max(1);
    let n = best.len().max(1);
    v.set_genres(ModelRc::new(VecModel::from(
        gs.into_iter()
            .take(7)
            .map(|(g, c)| Share { key: ss(&g), label: ss(&g), value: ss(format!("{}%", c * 100 / n)), share: c as f32 / top as f32, tone: 0 })
            .collect::<Vec<_>>(),
    )));

    // how it sits with you
    let mine: Vec<Value> = super::entries().into_iter().filter(|e| e.at("media").list("studio_refs").iter().any(|r| r.i("id") == Some(id))).collect();
    let watched: Vec<&Value> = mine.iter().filter(|e| matches!(e.s("status"), "COMPLETED" | "CURRENT" | "REPEATING" | "PAUSED" | "DROPPED")).collect();
    let planned = mine.iter().filter(|e| e.s("status") == "PLANNING").count();
    let scored: Vec<f64> = watched.iter().filter_map(|e| e.f("score_100")).filter(|s| *s > 0.0).collect();
    let mean = if scored.is_empty() { 0.0 } else { scored.iter().sum::<f64>() / scored.len() as f64 };
    let mut figures = Vec::new();
    // (AniList's page totals stop at 500, so how many they made isn't shown)
    let scores: Vec<i64> = best.iter().filter_map(|m| m.i("score")).filter(|s| *s > 0).collect();
    if !scores.is_empty() {
        figures.push(Stat { value: ss(format!("{}%", scores.iter().sum::<i64>() / scores.len() as i64)), label: ss("their best, on average") });
    }
    if let Some(h) = st.i("favourites").filter(|h| *h > 0) {
        figures.push(Stat { value: ss(fmt::count(h)), label: ss("hearts") });
    }
    if super::connected() {
        figures.push(Stat { value: ss(watched.len().to_string()), label: ss("seen by you") });
        if mean > 0.0 {
            figures.push(Stat { value: ss(format!("{mean:.0}")), label: ss("your average") });
        }
    }
    v.set_figures(ModelRc::new(VecModel::from(figures)));
    let yours = if !super::connected() || (watched.is_empty() && planned == 0) {
        String::new()
    } else {
        let seen = match watched.len() {
            0 => "You haven't seen anything of theirs yet".to_string(),
            1 => "You've seen one title of theirs".to_string(),
            n => format!("You've seen {n} titles of theirs"),
        };
        let score = if mean > 0.0 { format!(", and you score them {mean:.0} on average") } else { String::new() };
        let plan = match planned {
            0 => String::new(),
            1 => ". One more is on your plan".to_string(),
            n => format!(". {n} more are on your plan"),
        };
        format!("{seen}{score}{plan}.")
    };
    v.set_yours(yours.into());
}

fn fill_works() {
    let (works, sort, more) = with(|s| (s.works.clone(), s.sort.clone(), s.more));
    let v = sv();
    v.set_more(more);
    let card = |m: &Value| {
        let mut s = show_of(m, Ctx::Work);
        if !m.b("main") {
            s.note = ss("Credited, not animated by them");
        }
        s
    };
    if sort == "newest" {
        let mut by: BTreeMap<i64, Vec<Show>> = BTreeMap::new();
        let mut order: Vec<i64> = Vec::new();
        for m in &works {
            let y = m.i("year").or(m.i("start_year")).unwrap_or(0);
            if !by.contains_key(&y) {
                order.push(y);
            }
            by.entry(y).or_default().push(card(m));
        }
        // not dated yet first (they're the newest), then the years down
        order.sort_by_key(|y| if *y == 0 { i64::MIN } else { -*y });
        let years: Vec<ShowYear> = order
            .into_iter()
            .map(|y| {
                let items = by.remove(&y).unwrap_or_default();
                let n = items.len();
                ShowYear {
                    year: ss(if y == 0 { "To come".to_string() } else { y.to_string() }),
                    note: ss(if n == 1 { "1 title".to_string() } else { format!("{n} titles") }),
                    items: shows(items),
                }
            })
            .collect();
        v.set_years(ModelRc::new(VecModel::from(years)));
        v.set_works(ModelRc::default());
    } else {
        v.set_years(ModelRc::default());
        v.set_works(shows(works.iter().map(card).collect()));
    }
}
