//! Home: what you'd go on with, large; the rest of that; your list; a few of your
//! add-ons' catalogues and what's free to share.

use super::gather::{self, Going};
use super::meta::Title;
use super::{addons, fl, free, model, region_item, row, row_going, store, title};
use crate::images::{self, Size};
use crate::{FilmRow, fmt, nav, pool};
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;

/// How many catalogues Home shows; Discover has them all.
const CATALOGUES: usize = 4;
const ROW: usize = 24;

struct Row {
    key: String,
    title: String,
    titles: Vec<Title>,
}

#[derive(Default)]
struct H {
    at: i64,
    token: u64,
    rows: Vec<Row>,
    free: Vec<Title>,
    lead: Option<Lead>,
    waiting: usize,
}

struct Lead {
    title: Title,
    going: Option<Going>,
}

thread_local! {
    static S: RefCell<H> = RefCell::new(H::default());
}

fn with<R>(f: impl FnOnce(&mut H) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

pub fn init() {}

/// What it shows is out of date.
pub fn forget() {
    with(|h| h.at = 0);
    if nav::current() == "films" {
        show(true);
    }
}

pub fn show(again: bool) {
    lay();
    if !again && with(|h| fmt::now() - h.at < 3600) {
        return;
    }
    let token = with(|h| {
        h.at = fmt::now();
        h.token += 1;
        h.waiting = 1;
        h.token
    });
    fl().set_home_loading(true);
    fl().set_error("".into());
    pool::bg(
        || {
            addons::learn();
            let shelves: Vec<_> = addons::shelves().into_iter().filter(|s| !s.catalog.needs_genre).take(CATALOGUES).collect();
            std::thread::scope(|s| {
                let asked: Vec<_> = shelves.iter().map(|x| s.spawn(move || addons::catalogue(x, "", 0))).collect();
                shelves.iter().zip(asked).map(|(x, got)| (x.clone(), got.join().unwrap_or_else(|_| Err("It didn’t answer.".into())))).collect::<Vec<_>>()
            })
        },
        move |got| {
            if with(|h| h.token) != token {
                return;
            }
            let error = got.iter().all(|x| x.1.is_err()).then(|| got.iter().find_map(|x| x.1.clone().err())).flatten();
            let rows: Vec<Row> = got
                .into_iter()
                .filter_map(|(s, page)| Some(Row { key: format!("films-discover:{}", s.key), title: s.title, titles: page.ok()?.titles.into_iter().filter(|t| !t.poster.is_empty()).take(ROW).collect() }))
                .filter(|r| !r.titles.is_empty())
                .collect();
            with(|h| {
                // away from the internet, what was there stays
                if !rows.is_empty() || error.is_none() {
                    h.rows = rows;
                }
            });
            fl().set_error(error.unwrap_or_default().into());
            arrived(token);
        },
    );
    if store::read(|d| d.archive) {
        with(|h| h.waiting += 1);
        let country = region_item();
        pool::bg(
            move || free::shelf(country),
            move |got| {
                if with(|h| h.token) != token {
                    return;
                }
                if let Ok(titles) = got {
                    with(|h| h.free = titles);
                }
                arrived(token);
            },
        );
    } else {
        with(|h| h.free.clear());
    }
}

fn arrived(token: u64) {
    let left = with(|h| {
        if h.token == token {
            h.waiting = h.waiting.saturating_sub(1);
        }
        h.waiting
    });
    fl().set_home_loading(left > 0);
    lay();
}

/// The page from what's known.
fn lay() {
    let f = fl();
    let now = fmt::now();
    let mut going: Vec<Going> = gather::going(now);
    going.retain(|g| gather::known(&g.key).is_some_and(|t| !t.name.is_empty()));
    let listed: Vec<String> = gather::shelf("watchlist", None).into_iter().map(|k| k.key).take(ROW).collect();
    super::fill(&listed, || {
        if nav::current() == "films" {
            lay();
        }
    });
    let listed = super::titles(listed);
    lead(&going, &listed);
    f.set_going(model(going.iter().skip(1).take(ROW).map(row_going).collect()));
    let mut rows = Vec::new();
    if !listed.is_empty() {
        rows.push(FilmRow { key: "films-list:watchlist".into(), title: "To watch".into(), items: model(listed.iter().map(row).collect()) });
    }
    with(|h| {
        rows.extend(h.rows.iter().map(|r| FilmRow { key: r.key.as_str().into(), title: r.title.as_str().into(), items: model(r.titles.iter().map(row).collect()) }));
        if !h.free.is_empty() {
            rows.push(FilmRow { key: "".into(), title: "Free on the Internet Archive".into(), items: model(h.free.iter().map(row).collect()) });
        }
    });
    f.set_rows(ModelRc::new(VecModel::from(rows)));
    super::side();
}

/// The large one: what you'd go on with; else a film or a series of your list, or
/// of the first catalogue, another one each day.
fn lead(going: &[Going], listed: &[Title]) {
    let f = fl();
    let pick = |titles: &[Title]| -> Option<Title> {
        let some: Vec<&Title> = titles.iter().filter(|t| !t.still.is_empty() && !gather::seen(&t.key())).take(12).collect();
        let day = (fmt::now() / 86400) as usize;
        (!some.is_empty()).then(|| some[day % some.len()].clone())
    };
    let lead = match going.first() {
        Some(g) => gather::known(&g.key).map(|title| Lead { title, going: Some(g.clone()) }),
        None => pick(listed).or_else(|| with(|h| h.rows.first().and_then(|r| pick(&r.titles)))).map(|title| Lead { title, going: None }),
    };
    let Some(lead) = lead else {
        f.set_has_lead(false);
        with(|h| h.lead = None);
        return;
    };
    let key = lead.title.key();
    let new = with(|h| h.lead.as_ref().map(|l| l.title.key())) != Some(key.clone());
    with(|h| h.lead = Some(lead));
    words();
    f.set_has_lead(true);
    // a catalogue says little of a title: its page says the rest
    if new {
        pool::bg(
            move || addons::title(&key).ok(),
            |t| {
                let Some(t) = t else { return };
                let same = with(|h| match h.lead.as_mut() {
                    Some(l) if l.title.key() == t.key() => {
                        l.title = t;
                        true
                    }
                    _ => false,
                });
                if same {
                    words();
                }
            },
        );
    }
}

/// What the large one says of itself, by the clock.
fn words() {
    let f = fl();
    let Some((t, going)) = with(|h| h.lead.as_ref().map(|l| (l.title.clone(), l.going.clone()))) else { return };
    let now = fmt::now();
    let mut r = match &going {
        Some(g) => row_going(g),
        None => row(&t),
    };
    let id = r.plays.split_once(' ').map(|x| x.1.to_string()).unwrap_or_default();
    let episode = t.episodes.iter().find(|e| e.id == id);
    // an episode's own still is small; across the page the series' looks better
    let still = gather::wide(&t.still, &t.poster);
    if f.get_lead().still_url == still.as_str() && f.get_lead().still.size().width > 0 {
        r.still = f.get_lead().still;
    } else {
        r.still = images::cached(&still).unwrap_or_default();
        let want = still.clone();
        images::when(&still, Size::Large, move |img| {
            let f = fl();
            let mut r = f.get_lead();
            if r.still_url == want.as_str() {
                r.still = img;
                f.set_lead(r);
            }
        });
    }
    r.still_url = still.into();
    let left = going.as_ref().map_or(0.0, |g| g.left);
    r.line = going.as_ref().map(|g| g.label.clone()).unwrap_or_default().into();
    r.note = gather::when_words(&t, left, now).into();
    f.set_lead_label(if left > 0.0 { "Continue" } else { "Play" }.into());
    let overview = episode.map(|e| e.overview.clone()).filter(|o| !o.is_empty()).unwrap_or_else(|| t.overview.clone());
    f.set_lead_overview(overview.into());
    f.set_lead_band(band(&t));
    f.set_lead(r);
}

pub fn clock() {
    words();
}

/// Play the large one.
pub fn play() -> bool {
    let f = fl();
    if f.get_has_lead() {
        let l = f.get_lead();
        title::play(&l.key, &l.plays, false);
    }
    f.get_has_lead()
}

/// The lines on the paper band: the year, how long, what people think of it.
pub fn band(t: &Title) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(gather::band(t).into_iter().map(SharedString::from).collect::<Vec<_>>()))
}
