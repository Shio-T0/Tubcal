//! Your desk, your AniList list, your own files, and what the sidebar has of them.

use super::*;
use crate::ReadShelf;

thread_local! {
    /// The books in your folders, once they were asked for.
    static SCAN: slint::Timer = slint::Timer::default();
    static FILES: RefCell<Option<Vec<Card>>> = const { RefCell::new(None) };
}

pub fn init() {
    let g = r();
    g.on_pick_shelf(|s| {
        with(|d| d.shelf = s.to_string());
        build_list();
    });
    g.on_open_shelf(|k| match k.as_str() {
        "files" => nav::go("read-files"),
        _ => {
            with(|d| d.shelf = "CURRENT".into());
            nav::go("read-list");
        }
    });
}

/// What you're in the middle of, the last one first.
fn going(books: &[store::Kept]) -> Vec<&store::Kept> {
    let mut all: Vec<&store::Kept> = books.iter().filter(|k| k.place.is_some() && !k.done).collect();
    all.sort_by_key(|k| -k.place.as_ref().map_or(0, |p| p.at));
    all
}

fn yours() -> Vec<store::Kept> {
    let adult = prefs().adult;
    store::read(|s| s.books.iter().filter(|k| adult || !k.adult).cloned().collect())
}

pub fn side() {
    let books = yours();
    let g = r();
    g.set_fresh_count(books.iter().filter(|k| k.fresh > 0).count() as i32);
    g.set_side(books_model(going(&books).into_iter().take(14).map(kept_row).collect()));
}

pub fn build() {
    side();
    let adult = prefs().adult;
    let books = yours();
    let on_the_go = going(&books);
    let mut rest: Vec<&store::Kept> = books.iter().filter(|k| k.place.is_none() || k.done).collect();
    let fresh: Vec<&store::Kept> = rest.iter().filter(|k| k.fresh > 0).copied().collect();
    rest.retain(|k| k.fresh == 0);
    rest.sort_by_key(|k| (k.done, -k.opened.max(k.added)));

    let mut shelves = Vec::new();
    let mut shelf = |key: &str, title: &str, note: String, rows: Vec<ReadBook>| {
        if !rows.is_empty() {
            shelves.push(ReadShelf { key: ss(key), title: ss(title), note: ss(note), books: books_model(rows) });
        }
    };
    shelf("desk", if on_the_go.is_empty() { "On your desk" } else { "Also on your desk" }, String::new(), rest.into_iter().map(kept_row).collect());
    let reading: Vec<anilist::Media> = with(|d| {
        d.lists.iter().filter(|l| matches!(l.status.as_deref(), Some("CURRENT" | "REPEATING"))).flat_map(|l| l.entries.iter()).filter(|m| (adult || !m.adult) && m.kind() != Kind::Novel && !books.iter().any(|k| k.key == m.key())).cloned().collect()
    });
    shelf("list", "Reading on AniList", "Your list".into(), reading.iter().take(24).map(media_row).collect());
    let files = FILES.with(|f| f.borrow().clone());
    match files {
        Some(all) => shelf("files", "Your files", "All of them".into(), all.iter().filter(|c| adult || !c.adult).take(24).map(file_row).collect()),
        None => load_files(),
    }

    let g = r();
    g.set_going(books_model(on_the_go.iter().map(|k| kept_row(k)).collect()));
    g.set_fresh(books_model(fresh.into_iter().map(kept_row).collect()));
    g.set_shelves(vm(shelves));
    let with_new = books.iter().filter(|k| k.fresh > 0).count();
    let mut line = Vec::new();
    match on_the_go.len() {
        0 if books.is_empty() => {}
        0 => line.push(fmt::plural_of(books.len(), "title", "titles")),
        n => line.push(format!("{} on the go", fmt::plural_of(n, "title", "titles"))),
    }
    if with_new > 0 {
        line.push(format!("{with_new} with new chapters"));
    }
    g.set_desk_line(ss(line.join(" · ")));
    let (linked, err) = with(|d| (d.linked, d.list_error.clone()));
    g.set_linked(linked == Some(true));
    g.set_list_note(ss(if err.is_empty() { String::new() } else { format!("Your AniList list couldn't be read: {err}") }));
}

// ── your list ───────────────────────────────────────────────────────────────

pub fn build_list() {
    let adult = prefs().adult;
    let (lists, shelf, linked, err) = with(|d| (d.lists.clone(), d.shelf.clone(), d.linked, d.list_error.clone()));
    let g = r();
    g.set_linked(linked == Some(true));
    g.set_error(ss(if linked == Some(true) { String::new() } else { err }));
    g.set_shelf(ss(&shelf));
    let on = |st: &str| lists.iter().filter(|l| l.status.as_deref() == Some(st)).flat_map(|l| l.entries.iter()).collect::<Vec<_>>();
    g.set_list_shelves(vm(SHELVES.iter().map(|(k, l)| (k, l, on(k).len())).filter(|(k, _, n)| *n > 0 || **k == "CURRENT").map(|(k, l, n)| choice(k, l, n.to_string())).collect()));
    let mut entries = on(&shelf);
    let all = entries.len();
    entries.retain(|m| adult || !m.adult);
    entries.sort_by_key(|m| -m.entry.as_ref().map_or(0, |e| e.updated_at));
    g.set_hidden_note(ss(match all - entries.len() {
        0 => String::new(),
        1 => "One title for adults is left out (Settings → Read).".into(),
        n => format!("{n} titles for adults are left out (Settings → Read)."),
    }));
    g.set_listed(books_model(entries.into_iter().map(media_row).collect()));
}

// ── your own files ──────────────────────────────────────────────────────────

fn file_row(c: &Card) -> ReadBook {
    // one that a title is read from is that title
    let key = works::title_for(&c.key);
    match store::read(|s| s.get(&key).cloned()) {
        Some(k) => kept_row(&k),
        None => ReadBook { line: ss(&c.author), key: ss(key), ..base_row(c) },
    }
}

fn load_files() {
    pool::bg(|| (shops::scanning(), sumidoku::own_files()), |(scanning, res)| {
        let g = r();
        if scanning {
            SCAN.with(|t| t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(1200), load_files));
        }
        g.set_files_known(true);
        match res {
            Ok(all) => {
                let new = FILES.with(|f| f.borrow().as_ref() != Some(&all));
                if new {
                    FILES.with(|f| *f.borrow_mut() = Some(all));
                    match page_now().as_str() {
                        "read" => build(),
                        "read-files" => fill_files(),
                        _ => {}
                    }
                }
                g.set_files_error(ss(""));
            }
            Err(e) => g.set_files_error(ss(e)),
        }
    });
}

/// The folders aren't what they were.
pub fn files_changed() {
    load_files();
}

pub fn show_files(again: bool) {
    fill_files();
    if again {
        pool::bg(shops::scan_all, |_| load_files());
    } else {
        load_files();
    }
}

fn fill_files() {
    let adult = prefs().adult;
    let rows: Vec<ReadBook> = FILES.with(|f| f.borrow().iter().flatten().filter(|c| adult || !c.adult).map(file_row).collect());
    r().set_files(books_model(rows));
}
