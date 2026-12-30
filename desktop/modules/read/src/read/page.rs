//! A title's page. What's known of it is there at once; AniList's facts and the chapters
//! come each in their own time, and the sources are asked again behind it when what's known
//! of them is old. A book of your own files gets the facts of the title it's called after.

use super::*;
use crate::{BookFact, BookNear, BookOffer, BookPerson};

/// Chapters shown at a time.
const STRETCH: usize = 100;

#[derive(Default)]
struct State {
    key: String,
    /// The AniList title it is; 0 for a file no title was found for.
    id: i64,
    /// What's shown was asked for with this; anything else is late.
    token: u64,
    sheet: Option<title::Sheet>,
    card: Card,
    opened: works::Opened,
    /// Whether its sources are being asked, for the first time or again.
    looking: bool,
    /// When you'd last been here, for what's new since.
    before: i64,
    stretch: Option<usize>,
    newest: bool,
    offers: Vec<seek::Offer>,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State::default());
    static CLOCK: slint::Timer = slint::Timer::default();
    static LATE: slint::Timer = slint::Timer::default();
}

fn st<T>(f: impl FnOnce(&mut State) -> T) -> T {
    S.with(|s| f(&mut s.borrow_mut()))
}

pub fn init() {
    let g = sh();
    g.on_start(start);
    g.on_toggle_keep(toggle_keep);
    g.on_toggle_save(toggle_save);
    g.on_pick_shelf(|k| pick_shelf(&k));
    g.on_not_this(|| {
        let key = st(|s| s.key.clone());
        works::matched(&key, -1);
        let (id, sheet) = st(|s| (std::mem::take(&mut s.id), s.sheet.take()));
        fill();
        toast::offer("AniList's details are gone from this page.", "Undo", move || {
            works::matched(&key, id);
            if st(|s| s.key == key) {
                st(|s| (s.id, s.sheet) = (id, sheet));
                fill();
            }
        });
    });
    g.on_open_person(|k| {
        let (what, id) = k.split_once(':').unwrap_or(("", "0"));
        if id != "0" && !id.is_empty() {
            in_anime(&k, &format!("https://anilist.co/{}/{id}", if what == "person" { "staff" } else { what }));
        }
    });
    g.on_open_near(|k| match k.split_once(':') {
        Some(("anilist", _)) => nav::go(&format!("book:{k}")),
        Some(("anime", id)) => in_anime(&format!("title:{id}"), &format!("https://anilist.co/anime/{id}")),
        _ => actions::open_web(&k),
    });
    g.on_open_genre(|x| {
        nav::go("read-find");
        find::pick_genre(&x);
    });
    g.on_open_link(|url| actions::open_web(&url));

    g.on_pick_source(|k| match k.as_str() {
        "again" => ask_sources(60, true),
        "other" => sh().set_naming(true),
        _ => choose(&k),
    });
    g.on_look_again(|| ask_sources(60, true));
    g.on_look_for(|q| look_for(&q));
    g.on_choose(|k| choose(&k));
    g.on_read_chapter(|id| reader::open(&st(|s| s.key.clone()), &id));
    g.on_toggle_read(|id| toggle_read(&id));
    g.on_pick_stretch(|k| {
        st(|s| s.stretch = k.parse().ok());
        fill_chapters();
    });
    g.on_step(|by| {
        let to = st(|s| s.stretch.unwrap_or(0) as i32 + by);
        if to >= 0 && (to as usize) < g_stretches() {
            st(|s| s.stretch = Some(to as usize));
            fill_chapters();
        }
    });
    g.on_set_newest_first(|v| {
        st(|s| (s.newest, s.stretch) = (v, None));
        fill_chapters();
    });
    g.on_download(|k| download(&k));
}

fn g_stretches() -> usize {
    sh().get_stretches().row_count().max(1)
}

/// A page of the Anime room, else the web's.
fn in_anime(route: &str, web: &str) {
    if crate::shell::has("anime") { nav::go(route) } else { actions::open_web(web) }
}

/// An answer that's still for the page that's open.
fn mine(token: u64) -> bool {
    st(|s| s.token) == token
}

// ── opening it ──────────────────────────────────────────────────────────────

pub fn show(key: &str, again: bool) {
    if st(|s| s.key == key) {
        if again {
            return self::again();
        }
        // back from the reader, or from another page: only what you did changed
        with(|d| d.book_key = key.to_string());
        let chapters = st(|s| s.opened.book.clone());
        with(|d| {
            if d.book.as_ref().is_none_or(|b| b.key != key) {
                d.book = chapters;
            }
        });
        st(|s| s.stretch = None);
        fill_yours();
        fill_chapters();
        if sh().get_state() == "failed" {
            self::again();
        }
        return;
    }
    let id = store::media_of(key);
    let kept = store::read(|s| s.get(key).cloned());
    let token = st(|s| {
        *s = State { key: key.to_string(), id, token: s.token + 1, before: kept.as_ref().map_or(0, |k| k.opened), ..Default::default() };
        s.token
    });
    with(|d| {
        if d.book.as_ref().is_some_and(|b| b.key != key) {
            d.book = None;
        }
        d.book_key = key.to_string();
    });
    let g = sh();
    g.set_tab(ss("chapters"));
    g.set_whole(false);
    g.set_naming(false);
    g.set_other_name(ss(""));
    g.set_offers(vm(Vec::new()));
    g.set_offers_note(ss(""));
    g.set_error(ss(""));
    g.set_state(ss("loading"));
    if sumidoku::is_loose(key) {
        fill();
        return settle(key.to_string(), token);
    }
    // what's known, while the rest comes
    let met = with(|d| d.media.get(&id).cloned());
    let facts = works::known(id);
    let card = facts.as_ref().map(|f| f.card.clone()).or_else(|| met.as_ref().map(|m| m.card())).or_else(|| kept.map(|k| Card { key: k.key, title: k.title, native: k.native, author: k.author, cover: k.cover, kind: k.kind, line: String::new(), adult: k.adult })).unwrap_or_default();
    st(|s| s.card = card);
    if let Some(m) = met.filter(|m| !m.characters.is_empty() || !m.staff.is_empty()) {
        st(|s| s.sheet = Some(title::sheet(&m)));
        g.set_state(ss("ready"));
    }
    fill();
    if id == 0 {
        return ask_sources(cache::HOUR / 2, false);
    }
    ask_anilist(id, token);
    if facts.is_some_and(|f| f.whole) {
        ask_sources(cache::HOUR / 2, false);
    }
}

/// Its facts and its chapters, asked for again.
pub fn again() {
    let (id, token) = st(|s| (s.id, s.token));
    if id > 0 {
        ask_anilist(id, token);
    }
    if !st(|s| s.looking) {
        ask_sources(60, false);
    }
}

/// A file Sumidoku hadn't met: the page is the one of its lasting key.
fn settle(key: String, token: u64) {
    pool::interactive(
        move || sumidoku::settle(&key),
        move |res| {
            if !mine(token) {
                return;
            }
            match res {
                Ok(new) => nav::replace(&format!("book:{new}")),
                Err(e) => failed(e),
            }
        },
    );
}

fn failed(e: String) {
    let g = sh();
    g.set_state(ss("failed"));
    g.set_error(ss(e));
}

fn ask_anilist(id: i64, token: u64) {
    pool::interactive(
        move || {
            let m = anilist::media(id)?;
            let f = works::meet(&m);
            let s = title::sheet(&m);
            Ok::<_, String>((m, f, s))
        },
        move |res| {
            if let Ok((m, ..)) = &res {
                with(|d| d.media.insert(m.id, m.clone()));
            }
            if !mine(token) {
                return;
            }
            match res {
                Ok((_, f, s)) => {
                    st(|x| {
                        x.sheet = Some(s);
                        if store::media_of(&x.key) > 0 {
                            x.card = f.card;
                        }
                    });
                    sh().set_state(ss("ready"));
                    fill();
                }
                // what's known has to do
                Err(_) if st(|s| !s.card.title.is_empty()) => sh().set_state(ss("ready")),
                Err(e) => return failed(e),
            }
            let asked = st(|s| s.looking || !s.opened.state.is_empty());
            if !asked {
                ask_sources(cache::HOUR / 2, false);
            }
        },
    );
}

/// Its chapters, from the source it's read from; `all` asks every source for it again.
fn ask_sources(ttl: i64, all: bool) {
    let (key, token) = st(|s| {
        s.looking = true;
        (s.key.clone(), s.token)
    });
    fill_reading();
    pool::interactive(
        move || works::open(&key, ttl, all),
        move |res| {
            if !mine(token) {
                return;
            }
            st(|s| s.looking = false);
            match res {
                Ok(o) => took(o),
                Err(e) if sh().get_state() == "ready" => {
                    // the chapters that were there are still good
                    if st(|s| s.opened.book.is_none()) {
                        st(|s| s.opened = works::Opened { state: "trouble", said: e, ..Default::default() });
                    }
                    fill_reading();
                }
                Err(e) => failed(e),
            }
        },
    );
}

fn took(o: works::Opened) {
    let old = o.old;
    let first = st(|s| s.opened.book.is_none());
    if let Some(b) = &o.book {
        store::change(|s| {
            if let Some(k) = s.get_mut(&b.key) {
                k.refresh(b);
                k.visit();
            }
        });
        with(|d| {
            if d.book_key == b.key {
                d.book = Some(b.clone());
            }
        });
        // a file says itself what it is, as far as it knows
        if st(|s| s.id == 0) {
            st(|s| s.card = Card { key: b.key.clone(), title: b.title.clone(), author: b.author.clone(), cover: b.cover.clone(), kind: b.kind, adult: b.adult, ..Default::default() });
            sh().set_state(ss("ready"));
            find_title(b);
        }
    }
    st(|s| {
        s.opened = o;
        if first {
            s.stretch = None;
        }
    });
    fill();
    desk::side();
    follow_downloads();
    if old {
        look_behind();
    } else if !st(|s| s.opened.silent.is_empty()) {
        wait_for_late(0);
    }
}

/// A source that was slower than the others may still answer: what it has joins the menu,
/// or is read from when nobody else had it.
fn wait_for_late(times: u32) {
    let token = st(|s| s.token);
    LATE.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_secs(4), move || {
            if !mine(token) || st(|s| s.looking) {
                return;
            }
            let Some(now) = seek::known(st(|s| s.id)) else { return };
            if st(|s| s.opened.silent != now.silent) {
                st(|s| (s.opened.offers, s.opened.silent) = (now.offers, now.silent));
                if st(|s| s.opened.state == "none" && s.opened.offers.iter().any(|o| o.chapters > 0)) {
                    return ask_sources(cache::HOUR, false);
                }
                fill_reading();
            }
            if times < 12 && !st(|s| s.opened.silent.is_empty()) {
                wait_for_late(times + 1);
            }
        })
    });
}

/// The sources again, while the page is read: only the menu changes.
fn look_behind() {
    let (id, token) = st(|s| (store::media_of(&s.key), s.token));
    sh().set_seeking(true);
    pool::bg(
        move || {
            let f = works::facts(id).ok()?;
            Some(seek::look(&f.wanted, &sumidoku::sources().ok()?))
        },
        move |sought| {
            if !mine(token) {
                return;
            }
            sh().set_seeking(false);
            if let Some(s) = sought {
                st(|x| (x.opened.offers, x.opened.asked, x.opened.silent) = (s.offers, s.asked.len(), s.silent));
                fill_reading();
                wait_for_late(0);
            }
        },
    );
}

/// Which AniList title a file is, by its name. Looked for once.
fn find_title(b: &Book) {
    let token = st(|s| s.token);
    let (key, name, native, kind) = (b.key.clone(), b.title.clone(), b.native.clone(), b.kind);
    pool::bg(
        move || {
            let id = match works::media_for(&key) {
                0 => {
                    let id = anilist::find(&name, &native, kind).ok()?.map_or(-1, |m| m.id);
                    works::matched(&key, id);
                    id
                }
                id => id,
            };
            let m = if id > 0 { anilist::media(id).ok()? } else { return None };
            Some((title::sheet(&m), m))
        },
        move |got| {
            let Some((s, m)) = got else { return };
            let id = m.id;
            with(|d| d.media.insert(id, m));
            if mine(token) {
                st(|x| (x.id, x.sheet) = (id, Some(s)));
                fill();
            }
        },
    );
}

// ── what the page says ──────────────────────────────────────────────────────

fn people(all: &[title::Someone]) -> ModelRc<BookPerson> {
    let m = Rc::new(VecModel::from(
        all.iter().map(|p| BookPerson { id: ss(p.id.to_string()), name: ss(&p.name), native: ss(&p.native), role: ss(&p.role), image: images::get(&p.image, Size::Thumb), image_url: ss(&p.image) }).collect::<Vec<_>>(),
    ));
    images::watch_model(&m, |p: &mut BookPerson, url, img| {
        let hit = p.image_url == url && !url.is_empty();
        if hit {
            p.image = img.clone();
        }
        hit
    });
    ModelRc::from(m)
}

fn nears(all: &[title::Neighbour]) -> ModelRc<BookNear> {
    let adult = prefs().adult;
    let m = Rc::new(VecModel::from(
        all.iter()
            .filter(|n| adult || !n.adult)
            .map(|n| BookNear { key: ss(&n.key), relation: ss(&n.relation), title: ss(&n.title), line: ss(&n.line), cover: images::get(&n.cover, Size::Thumb), cover_url: ss(&n.cover), hue: hue_of(&n.key) })
            .collect::<Vec<_>>(),
    ));
    images::watch_model(&m, |n: &mut BookNear, url, img| {
        let hit = n.cover_url == url && !url.is_empty();
        if hit {
            n.cover = img.clone();
        }
        hit
    });
    ModelRc::from(m)
}

fn signs(s: &str) -> ModelRc<SharedString> {
    vm(s.chars().map(|c| ss(title::upright(c).to_string())).collect())
}

fn fill() {
    let g = sh();
    let (key, sheet, card, book) = st(|s| (s.key.clone(), s.sheet.clone(), s.card.clone(), s.opened.book.clone()));
    let own = store::media_of(&key) == 0;
    let s = sheet.clone().unwrap_or_default();
    // the cover of a file is its own first page
    let card = Card {
        key: key.clone(),
        title: if s.title.is_empty() { card.title } else { s.title.clone() },
        author: if s.makers.is_empty() { card.author } else { String::new() },
        cover: if s.cover.is_empty() { card.cover } else { s.cover.clone() },
        adult: s.adult || card.adult,
        ..card
    };
    let mut row = base_row(&card);
    let url = card.cover.clone();
    images::when(&card.cover, Size::Thumb, move |img| {
        let mut b = sh().get_book();
        if b.cover_url == url.as_str() {
            b.cover = img;
            sh().set_book(b);
        }
    });
    if row.cover.size().width == 0 {
        row.cover = images::cached(&card.cover).unwrap_or_default();
    }
    g.set_book(row);
    g.set_over(ss(&s.over));
    g.set_romaji(ss(&s.romaji));
    g.set_native(ss(&s.native));
    g.set_upright(if s.upright { signs(&s.native) } else { vm(Vec::new()) });
    // without AniList its source says how it stands
    g.set_status(ss(if sheet.is_none() { book.as_ref().map_or("", |b| b.status.as_str()) } else { s.status }));
    g.set_stamp(signs(s.stamp));
    g.set_makers(people(&s.makers));
    let summary = if s.summary.is_empty() { book.as_ref().map(|b| b.summary.clone()).unwrap_or_default() } else { s.summary.clone() };
    g.set_long(summary.chars().count() > 420 || summary.lines().count() > 4);
    g.set_summary(ss(summary));
    g.set_facts(vm(s.facts.iter().map(|f| BookFact { label: ss(f.label), value: ss(&f.value), sub: ss(&f.sub) }).collect()));
    g.set_genres(vm(s.genres.iter().map(ss).collect()));
    g.set_themes(ss(s.themes.join(", ")));
    g.set_aka(ss(s.aka.join("\n")));
    let mut links: Vec<Choice> = Vec::new();
    if sheet.is_some() {
        links.push(choice(&s.site, "AniList", ""));
    }
    links.extend(s.links.iter().map(|l| choice(&l.url, &l.name, "")));
    g.set_links(vm(links));
    g.set_characters(people(&s.characters));
    g.set_related(nears(&s.related));
    g.set_liked(nears(&s.liked));
    g.set_from_files(own && sheet.is_some() && book.as_ref().is_some_and(|b| b.local));
    let mut tabs = vec![choice("chapters", "Chapters", "")];
    if !s.characters.is_empty() {
        tabs.push(choice("characters", "Characters", ""));
    }
    if g.get_related().row_count() + g.get_liked().row_count() > 0 {
        tabs.push(choice("related", "Related", ""));
    }
    g.set_tabs(vm(tabs.clone()));
    if !s.facts.is_empty() {
        tabs.push(choice("details", "Details", ""));
    }
    g.set_tabs_narrow(vm(tabs));
    fill_yours();
    fill_reading();
}

/// What's yours: the desk, Saved, your place and your AniList shelf.
pub fn fill_yours() {
    let g = sh();
    let (key, id, book) = st(|s| (s.key.clone(), s.id, s.opened.book.clone()));
    let kept = store::read(|s| s.get(&key).cloned());
    g.set_kept(kept.is_some());
    g.set_saved(crate::store::is_saved(&saved_id(&key)));
    let way = book.as_ref().and_then(|b| start_point(b, kept.as_ref()));
    let place = kept.as_ref().and_then(|k| k.place.clone());
    g.set_can_start(way.is_some());
    let (label, note) = match (way, &book) {
        (Some((_, true)), _) => ("Read it again", "You've read all of it.".to_string()),
        (Some((c, _)), Some(b)) => {
            let name = short(&chapter_name(b.kind, c.number, &c.title), 60);
            match &place {
                Some(p) if p.chapter == c.id => ("Continue", kept.as_ref().map(place_note).unwrap_or(name)),
                Some(_) => ("Continue", name),
                None if kept.as_ref().is_some_and(|k| !k.read.is_empty()) => ("Continue", name),
                None => ("Start reading", name),
            }
        }
        _ => ("Start reading", String::new()),
    };
    g.set_start_label(ss(label));
    g.set_start_note(ss(note));

    let linked = with(|d| d.linked) == Some(true);
    let media = with(|d| d.media.get(&id).cloned());
    let entry = media.as_ref().and_then(|m| m.entry.clone());
    g.set_mine(ss(match (&entry, linked && id > 0) {
        (_, false) => "",
        (Some(_), _) => "known",
        (None, _) => "out",
    }));
    g.set_shelves(vm(SHELVES.iter().map(|(k, l)| choice(k, l, "")).collect()));
    let shelf = entry.as_ref().map(|e| e.status.clone()).unwrap_or_default();
    g.set_shelf_name(ss(SHELVES.iter().find(|s| s.0 == shelf).map_or("Add to AniList", |s| s.1)));
    g.set_shelf(ss(&shelf));
    let read = entry.map_or(0, |e| e.progress);
    g.set_shelf_line(ss(if read > 0 { format!("AniList: {}", read_of(read, media.and_then(|m| m.chapters).unwrap_or(0)).to_lowercase()) } else { String::new() }));
}

/// "English", or "" when it's yours.
fn tongue(lang: &str) -> String {
    if lang.is_empty() || lang == sumidoku::my_language() { String::new() } else { shops::language(lang) }
}

fn fill_reading() {
    let g = sh();
    let (o, looking) = st(|s| (s.opened.clone(), s.looking));
    g.set_reading(ss(match (o.state, looking) {
        ("ready", _) => "ready",
        (_, true) | ("", _) => "looking",
        (x, _) => x,
    }));
    g.set_seeking(looking && o.state == "ready");
    g.set_looking_line(ss(match with(|d| d.sources) {
        _ if store::media_of(&st(|s| s.key.clone())) == 0 => "Reading its chapters".to_string(),
        Some(n) if n > 1 => format!("Looking in your {n} sources"),
        _ => "Looking for its chapters".into(),
    }));
    g.set_said(ss(&o.said));
    g.set_silent(ss(match o.silent.as_slice() {
        [] => String::new(),
        all if all.len() > 4 => format!("{} of them didn't answer.", all.len()),
        [one] => format!("{one} didn't answer."),
        [rest @ .., last] => format!("{} and {last} didn't answer.", rest.join(", ")),
    }));
    if let Some(b) = &o.book {
        let own = store::media_of(&b.key) == 0;
        let mut all: Vec<Choice> = o
            .offers
            .iter()
            .filter(|x| x.chapters > 0 || x.from == b.from)
            .map(|x| choice(&x.from, [x.source.clone(), tongue(&x.lang)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "), if x.chapters > 0 { fmt::grouped(x.chapters as i64) } else { String::new() }))
            .collect();
        if !all.iter().any(|c| c.key == b.from.as_str()) {
            all.insert(0, choice(&b.from, &b.source, fmt::grouped(b.open_chapters().count() as i64)));
        }
        if !own {
            all.push(choice("again", "Search again", ""));
            all.push(choice("other", "Search under another name", ""));
        }
        g.set_sources(vm(if own { Vec::new() } else { all }));
        g.set_source(ss(&b.from));
        g.set_source_name(ss([b.source.clone(), tongue(&b.lang)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")));
        g.set_count(ss(match b.open_chapters().count() {
            1 => "1 chapter".to_string(),
            n => format!("{} chapters", fmt::grouped(n as i64)),
        }));
        g.set_locked_note(ss(locked_words(b)));
    }
    fill_chapters();
}

fn fill_chapters() {
    let g = sh();
    let Some(b) = st(|s| s.opened.book.clone()) else {
        g.set_chapters(vm(Vec::new()));
        g.set_stretches(vm(Vec::new()));
        g.set_downloads(vm(Vec::new()));
        return;
    };
    let kept = store::read(|s| s.get(&b.key).cloned());
    let (at, newest, before) = st(|s| (s.stretch, s.newest, s.before));
    let mut order: Vec<&Chapter> = b.chapters.iter().collect();
    if newest {
        order.reverse();
    }
    let count = order.len().div_ceil(STRETCH).max(1);
    // it opens on the stretch where you are
    let here = |s: &Option<store::Kept>| start_point(&b, s.as_ref()).and_then(|(c, _)| order.iter().position(|x| x.id == c.id)).unwrap_or(0) / STRETCH;
    let at = at.unwrap_or_else(|| here(&kept)).min(count - 1);
    st(|s| s.stretch = Some(at));
    let named = |i: usize| {
        let part = &order[i * STRETCH..(i * STRETCH + STRETCH).min(order.len())];
        let word = |c: &Chapter, n: usize| if c.number > 0.0 { number_text(c.number) } else { (n + 1).to_string() };
        match (part.first(), part.last()) {
            (Some(a), Some(z)) => format!("{} – {}", word(a, i * STRETCH), word(z, i * STRETCH + part.len() - 1)),
            _ => String::new(),
        }
    };
    g.set_stretches(vm((0..count).map(|i| choice(i.to_string(), named(i), "")).collect()));
    g.set_stretch(ss(at.to_string()));
    g.set_stretch_name(ss(named(at)));
    g.set_has_earlier(at > 0);
    g.set_has_later(at + 1 < count);
    g.set_newest_first(newest);

    let place = kept.as_ref().and_then(|k| k.place.as_ref()).map(|p| p.chapter.clone()).unwrap_or_default();
    // "Chapter 12" says its number itself, where no chapter has a name
    let named = order.iter().any(|c| !c.title.is_empty());
    let mut last_part = String::new();
    let rows = order
        .iter()
        .skip(at * STRETCH)
        .take(STRETCH)
        .map(|c| {
            // a part is named at its first chapter
            let part = if c.part == last_part { "" } else { c.part.as_str() };
            last_part.clone_from(&c.part);
            let read = kept.as_ref().is_some_and(|k| k.read.contains(&c.id));
            crate::ReadChapter {
                id: ss(&c.id),
                title: ss(if c.title.is_empty() { chapter_name(b.kind, c.number, "") } else { c.title.clone() }),
                number: ss(if named { number_text(c.number) } else { String::new() }),
                when: ss(match c.at {
                    0 => String::new(),
                    t if fmt::now() - t < 30 * 86400 => fmt::ago(t),
                    t => fmt::date(t),
                }),
                part: ss(part),
                read,
                here: c.id == place,
                locked: c.locked,
                fresh: before > 0 && c.at > before && !read && !c.locked,
                loaded: b.downloaded.contains(&c.id),
            }
        })
        .collect();
    g.set_chapters(vm(rows));
    g.set_downloads(vm(download_offers(&b, kept.as_ref()).into_iter().map(|(k, l)| choice(k, l, "")).collect()));
}

// ── what you do ─────────────────────────────────────────────────────────────

pub fn start() {
    let Some(b) = st(|s| s.opened.book.clone()) else { return };
    let kept = store::read(|s| s.get(&b.key).cloned());
    if let Some((c, _)) = start_point(&b, kept.as_ref()) {
        reader::open(&b.key, &c.id);
    }
}

fn toggle_read(id: &str) {
    let Some(b) = st(|s| s.opened.book.clone()) else { return };
    store::change(|s| {
        let k = s.keep(&b);
        if !k.read.remove(id) {
            k.read.insert(id.to_string());
        }
        k.refresh(&b);
        k.visit();
    });
    fill_chapters();
    fill_yours();
    desk::side();
}

/// On the desk, with its chapters when they're known.
fn put_on_desk() {
    let (book, card) = st(|s| (s.opened.book.clone(), s.card.clone()));
    store::change(|s| match &book {
        Some(b) => s.keep(b).visit(),
        None => s.put(&card),
    });
}

fn toggle_keep() {
    let key = st(|s| s.key.clone());
    match store::read(|s| s.get(&key).cloned()) {
        Some(was) => {
            store::change(|s| s.books.retain(|k| k.key != key));
            toast::offer("Removed from your desk", "Undo", move || {
                store::change(|s| s.books.push(was));
                refresh_room();
            });
        }
        None => {
            put_on_desk();
            toast::say("Added to your desk");
        }
    }
    fill_yours();
    fill_chapters();
    desk::side();
}

fn pick_shelf(status: &str) {
    let (id, token) = st(|s| (s.id, s.token));
    let status = status.to_string();
    let now = status.clone();
    pool::interactive(
        move || anilist::set_status(id, &status),
        move |res| match res {
            Ok(()) => {
                with(|d| {
                    d.list_at = 0;
                    if let Some(m) = d.media.get_mut(&id) {
                        m.entry.get_or_insert_with(Default::default).status = now;
                    }
                });
                if mine(token) {
                    fill_yours();
                }
                load_lists(true);
            }
            Err(e) => toast::bad(&e),
        },
    );
}

fn item_of_page() -> Option<Value> {
    let b = sh().get_book();
    if b.key.is_empty() || b.title.is_empty() {
        return None;
    }
    let (s, card) = st(|s| (s.sheet.clone().unwrap_or_default(), s.card.clone()));
    let author = if card.author.is_empty() { s.makers.first().map(|p| p.name.clone()).unwrap_or_default() } else { card.author };
    Some(json!({
        "id": saved_id(&b.key),
        "platform": "read",
        "title": b.title.as_str(),
        "url": s.site,
        "thumbnail": if b.cover_url.is_empty() || b.cover_url.starts_with("sumi:") { Value::Null } else { json!(b.cover_url.as_str()) },
        "source": author,
        "summary": clip_words(&sh().get_summary(), 300),
        "extra": { "kind": "book", "key": b.key.as_str(), "book_kind": card.kind.key(), "author": author, "native": s.native },
    }))
}

fn toggle_save() {
    let Some(item) = item_of_page() else { return };
    let id = item["id"].as_str().unwrap_or("").to_string();
    crate::store::remember(&item);
    actions::toggle_save(&id);
}

pub fn open_site() {
    let site = st(|s| s.sheet.as_ref().map(|s| s.site.clone())).or_else(|| st(|s| s.opened.book.as_ref().map(|b| b.url.clone()))).unwrap_or_default();
    if !site.is_empty() {
        actions::open_web(&site);
    }
}

// ── another source ──────────────────────────────────────────────────────────

/// Read from this one from now on.
fn choose(from: &str) {
    let (id, token) = st(|s| (store::media_of(&s.key), s.token));
    if id == 0 || st(|s| s.opened.book.as_ref().is_some_and(|b| b.from == from)) {
        return;
    }
    let from = from.to_string();
    sh().set_offers_busy(true);
    st(|s| s.looking = true);
    fill_reading();
    pool::interactive(
        move || seek::choose(id, &from),
        move |res| {
            sh().set_offers_busy(false);
            if !mine(token) {
                return;
            }
            st(|s| s.looking = false);
            match res {
                Ok(_) => {
                    sh().set_naming(false);
                    st(|s| s.stretch = None);
                    ask_sources(cache::HOUR, false);
                }
                Err(e) => {
                    toast::bad(&e);
                    fill_reading();
                }
            }
        },
    );
}

fn look_for(q: &str) {
    let q = q.trim().to_string();
    if q.is_empty() {
        return;
    }
    let token = st(|s| s.token);
    let g = sh();
    g.set_offers_busy(true);
    g.set_offers_note(ss(""));
    pool::interactive(
        move || sumidoku::sources().map(|shops| seek::by_name(&q, &shops)),
        move |res| {
            let g = sh();
            g.set_offers_busy(false);
            if !mine(token) {
                return;
            }
            let (offers, silent) = match res {
                Ok(x) => x,
                Err(e) => return g.set_offers_note(ss(e)),
            };
            let mut note = Vec::new();
            if offers.is_empty() {
                note.push("Nothing found.".to_string());
            }
            if !silent.is_empty() {
                note.push(format!("{} didn't answer.", silent.join(", ")));
            }
            g.set_offers_note(ss(note.join(" ")));
            let m = Rc::new(VecModel::from(
                offers
                    .iter()
                    .map(|o| BookOffer { key: ss(&o.from), title: ss(&o.title), line: ss([o.source.as_str(), o.author.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")), cover: images::get(&o.cover, Size::Thumb), cover_url: ss(&o.cover), hue: hue_of(&o.from) })
                    .collect::<Vec<_>>(),
            ));
            images::watch_model(&m, |o: &mut BookOffer, url, img| {
                let hit = o.cover_url == url && !url.is_empty();
                if hit {
                    o.cover = img.clone();
                }
                hit
            });
            g.set_offers(ModelRc::from(m));
            st(|s| s.offers = offers);
        },
    );
}

// ── downloads ───────────────────────────────────────────────────────────────

fn download(what: &str) {
    let Some(b) = st(|s| s.opened.book.clone()) else { return };
    if what == "delete" {
        let ids: Vec<String> = b.downloaded.iter().cloned().collect();
        let words = format!("Delete the {} downloaded here?", chapters_of(ids.len()));
        return toast::offer(&words, "Delete", move || {
            pool::interactive(move || sumidoku::undownload(&b, &ids), |res| {
                if let Err(e) = res {
                    toast::bad(&e);
                }
                count_downloads();
            });
        });
    }
    let kept = store::read(|s| s.get(&b.key).cloned());
    let ids = downloads_wanted(&b, kept.as_ref(), what);
    put_on_desk();
    fill_yours();
    pool::interactive(move || sumidoku::download(&b, &ids), |res| match res {
        Ok(n) => {
            toast::say(&queued_words(n));
            count_downloads();
        }
        Err(e) => toast::bad(&e),
    });
}

/// What's here of the open title, and what's on its way: looked at while something is.
fn count_downloads() {
    let Some(b) = st(|s| s.opened.book.clone()) else { return };
    let token = st(|s| s.token);
    pool::bg(
        move || {
            let waiting = sumidoku::downloads()?.into_iter().find(|l| l.from == b.from).map_or(0, |l| l.waiting);
            Ok::<_, String>((works::book(&b.key, cache::DAY * 365)?, waiting))
        },
        move |res| {
            let Ok((b, waiting)) = res else { return };
            if !mine(token) {
                return;
            }
            let g = sh();
            g.set_coming(ss(if waiting > 0 { format!("{waiting} on the way") } else { String::new() }));
            let changed = st(|s| s.opened.book.as_ref().is_some_and(|x| x.from == b.from && x.downloaded != b.downloaded));
            if changed {
                st(|s| s.opened.book = Some(b.clone()));
                with(|d| {
                    if d.book_key == b.key {
                        d.book = Some(b);
                    }
                });
                fill_chapters();
            }
            if waiting > 0 && page_now() == "book" {
                CLOCK.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_secs(2), count_downloads));
            }
        },
    );
}

fn follow_downloads() {
    sh().set_coming(ss(""));
    if built_in::used() {
        count_downloads();
    }
}

#[cfg(debug_assertions)]
pub fn say() {
    let g = sh();
    println!("{} | {} | {} | {}", g.get_state(), g.get_reading(), g.get_book().title, g.get_said());
    println!("  from {} ({}), start: {} / {}", g.get_source_name(), g.get_count(), g.get_start_label(), g.get_start_note());
    println!("  silent: {}", st(|s| s.opened.silent.join(", ")));
    for i in 0..g.get_sources().row_count() {
        let c = g.get_sources().row_data(i).unwrap_or_default();
        println!("  source {} {}", c.label, c.note);
    }
}
