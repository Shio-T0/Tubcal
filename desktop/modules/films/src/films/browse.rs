//! Discover (your add-ons' catalogues) and Search.

use super::addons::{self, Shelf};
use super::meta::Title;
use super::{fl, model, model_rc, row, store};
use crate::{Choice, Film, nav, pool};
use slint::{ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

#[derive(Default)]
struct B {
    shelves: Vec<Shelf>,
    shelf: String,
    genre: String,
    model: Option<Rc<VecModel<Film>>>,
    seen: HashSet<String>,
    next: Option<usize>,
    asking: bool,
    token: u64,
    asked: String,
    search: u64,
    typing: Option<slint::Timer>,
}

thread_local! {
    static S: RefCell<B> = RefCell::new(B::default());
}

fn with<R>(f: impl FnOnce(&mut B) -> R) -> R {
    S.with(|s| f(&mut s.borrow_mut()))
}

pub fn init() {
    let f = fl();
    f.on_more(more);
    f.on_set_kind(|k| {
        store::set_view("discover", &k);
        fl().set_kind(k);
        first_shelf();
    });
    f.on_set_shelf(|k| pick(&k, ""));
    f.on_set_genre(|g| {
        let shelf = with(|b| b.shelf.clone());
        pick(&shelf, &g);
    });
    f.on_search(|q| search(&q));
    // while you type, a moment after the last letter
    f.on_typed(|q| {
        let q = q.trim().to_string();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(350), move || {
            if q.chars().count() > 1 {
                search(&q);
            }
        });
        with(|b| b.typing = Some(t));
    });
}

// ── discover ────────────────────────────────────────────────────────────────

pub fn forget() {
    with(|b| {
        b.shelves.clear();
        b.model = None;
        b.token += 1;
    });
    if nav::current().starts_with("films-discover") {
        show("", true);
    }
}

pub fn show(shelf: &str, again: bool) {
    if fl().get_kind().is_empty() || with(|b| b.shelves.is_empty()) {
        let kept = store::view("discover");
        fl().set_kind(if kept.is_empty() { "movie".into() } else { kept.into() });
    }
    if with(|b| b.shelves.is_empty()) || again {
        fl().set_found_loading(true);
        let want = shelf.to_string();
        pool::bg(
            || {
                addons::learn();
                addons::shelves()
            },
            move |shelves| {
                with(|b| {
                    b.shelves = shelves;
                    b.model = None;
                });
                arrive(&want);
            },
        );
        return;
    }
    arrive(shelf);
}

/// The catalogue the route names, else the one you were in.
fn arrive(shelf: &str) {
    let named = with(|b| b.shelves.iter().find(|s| s.key == shelf).cloned());
    match named {
        Some(s) => {
            fl().set_kind(s.catalog.kind().word().into());
            if with(|b| b.shelf != s.key || b.model.is_none()) {
                pick(&s.key, "");
            }
        }
        None if with(|b| b.model.is_none()) => first_shelf(),
        None => {}
    }
}

fn first_shelf() {
    let kind = fl().get_kind();
    let first = with(|b| b.shelves.iter().find(|s| s.catalog.kind().word() == kind.as_str()).map(|s| s.key.clone())).unwrap_or_default();
    pick(&first, "");
}

fn pick(shelf: &str, genre: &str) {
    let f = fl();
    let kind = f.get_kind();
    let (found, all) = with(|b| {
        let found = b.shelves.iter().find(|s| s.key == shelf).cloned();
        let all: Vec<Choice> = b.shelves.iter().filter(|s| s.catalog.kind().word() == kind.as_str()).map(|s| Choice { key: s.key.as_str().into(), label: s.title.as_str().into(), ..Default::default() }).collect();
        (found, all)
    });
    let m = model_rc(Vec::new());
    f.set_shelves(ModelRc::new(VecModel::from(all)));
    f.set_found(ModelRc::from(m.clone()));
    f.set_found_error("".into());
    f.set_found_loading(false);
    let Some(s) = found else {
        f.set_genres(ModelRc::default());
        with(|b| b.next = None);
        return;
    };
    let genre = if genre.is_empty() && s.catalog.needs_genre { s.catalog.genres.first().cloned().unwrap_or_default() } else { genre.to_string() };
    let mut genres: Vec<Choice> = s.catalog.genres.iter().map(|g| Choice { key: g.as_str().into(), label: g.as_str().into(), ..Default::default() }).collect();
    if !s.catalog.needs_genre && !genres.is_empty() {
        genres.insert(0, Choice { label: "All genres".into(), ..Default::default() });
    }
    f.set_genres(ModelRc::new(VecModel::from(genres)));
    f.set_genre(genre.as_str().into());
    f.set_genre_label(if genre.is_empty() { "All genres".into() } else { genre.as_str().into() });
    f.set_shelf(s.key.as_str().into());
    f.set_shelf_label(s.title.as_str().into());
    with(|b| {
        b.token += 1;
        b.shelf = s.key;
        b.genre = genre;
        b.model = Some(m);
        b.seen.clear();
        b.next = Some(0);
        b.asking = false;
    });
    crate::nav::scroll_top();
    more();
}

/// The next piece of the catalogue. Pieces overlap when it changes meanwhile, so
/// a title is shown once.
fn more() {
    let ask = with(|b| {
        if b.asking {
            return None;
        }
        let shelf = b.shelves.iter().find(|s| s.key == b.shelf)?.clone();
        let from = b.next?;
        b.asking = true;
        Some((shelf, b.genre.clone(), from, b.token))
    });
    let Some((shelf, genre, from, token)) = ask else { return };
    fl().set_found_loading(true);
    fl().set_found_error("".into());
    pool::interactive(
        move || addons::catalogue(&shelf, &genre, from),
        move |got| {
            if with(|b| b.token) != token {
                return;
            }
            let f = fl();
            f.set_found_loading(false);
            let page = match got {
                Ok(p) => p,
                Err(e) => {
                    with(|b| b.asking = false);
                    f.set_found_error(e.into());
                    return;
                }
            };
            let (m, new) = with(|b| {
                b.asking = false;
                b.next = page.next;
                let new: Vec<Title> = page.titles.into_iter().filter(|t| b.seen.insert(t.key())).collect();
                (b.model.clone(), new)
            });
            let none = new.is_empty();
            if let Some(m) = m {
                m.extend(new.iter().map(row));
            }
            // a piece with nothing new isn't the end
            if none && page.next.is_some_and(|n| n < 2000) {
                more();
            }
        },
    );
}

// ── search ──────────────────────────────────────────────────────────────────

/// Look for words in every add-on that can.
pub fn search(q: &str) {
    let q = q.trim().to_string();
    let f = fl();
    if q.is_empty() {
        return;
    }
    with(|b| b.typing = None);
    if f.get_query() != q.as_str() && f.get_query().trim() != q {
        f.set_query(q.as_str().into());
    }
    if nav::current() != "films-search" {
        super::go_to("films-search");
    }
    if with(|b| b.asked == q) {
        return;
    }
    let token = with(|b| {
        b.asked = q.clone();
        b.search += 1;
        b.search
    });
    f.set_searching(true);
    f.set_search_note("".into());
    f.set_results(ModelRc::default());
    let words = q.clone();
    pool::interactive(
        move || addons::search(&words),
        move |got| {
            if with(|b| b.search) != token {
                return;
            }
            let f = fl();
            f.set_searching(false);
            match got {
                Ok(t) if t.is_empty() => f.set_search_note(format!("Nothing found for “{q}”.").into()),
                Ok(t) => f.set_results(model(t.iter().map(row).collect())),
                Err(e) => {
                    with(|b| b.asked.clear());
                    f.set_search_note(e.into());
                }
            }
        },
    );
}

pub fn show_search() {
    let f = fl();
    if with(|b| b.asked.is_empty()) {
        let q = f.get_query();
        if q.trim().is_empty() {
            f.set_search_note("Search for a film, a series or a person.".into());
        } else {
            search(&q);
        }
    }
}
