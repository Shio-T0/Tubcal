//! Search: AniList by a name, and what it has without one (trending, popular, the best
//! rated, new), by genre. More comes as you scroll.

use super::*;

#[derive(Default)]
struct State {
    wall: String,
    genre: String,
    query: String,
    titles: Vec<anilist::Media>,
    page: i64,
    more: bool,
    busy: bool,
    token: u64,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State { wall: "trending".into(), ..Default::default() });
}

fn st<T>(f: impl FnOnce(&mut State) -> T) -> T {
    S.with(|s| f(&mut s.borrow_mut()))
}

pub fn init() {
    let g = r();
    g.set_walls(choices(&anilist::WALLS));
    let mut genres = vec![choice("", "Every genre", "")];
    genres.extend(anilist::GENRES.iter().map(|x| choice(x, x, "")));
    g.set_genres(vm(genres));
    g.on_pick_wall(|w| {
        st(|s| s.wall = w.to_string());
        again();
    });
    g.on_pick_genre(|x| pick_genre(&x));
    g.on_search(|q| search(&q));
    g.on_clear_search(|| search(""));
    g.on_next(|| {
        if st(|s| s.more && !s.busy) {
            ask();
        }
    });
}

pub fn pick_genre(genre: &str) {
    st(|s| (s.genre, s.query) = (genre.to_string(), String::new()));
    again();
}

pub fn search(q: &str) {
    let q = q.trim().to_string();
    if st(|s| s.query == q && (!s.titles.is_empty() || s.busy)) {
        return;
    }
    st(|s| s.query = q);
    again();
}

pub fn show() {
    fill();
    if st(|s| s.titles.is_empty() && !s.busy) {
        ask();
    }
}

/// From the first page.
pub fn again() {
    st(|s| {
        s.titles.clear();
        (s.page, s.more, s.busy) = (0, false, false);
    });
    fill();
    ask();
}

fn ask() {
    let (token, page, wall, genre, query) = st(|s| {
        s.token += 1;
        s.busy = true;
        // a name is looked for in every genre
        (s.token, s.page + 1, s.wall.clone(), if s.query.is_empty() { s.genre.clone() } else { String::new() }, s.query.clone())
    });
    r().set_found_busy(true);
    r().set_found_error(ss(""));
    pool::interactive(
        move || anilist::wall(&wall, &query, &genre, page),
        move |res| {
            if st(|s| s.token) != token {
                return;
            }
            r().set_found_busy(false);
            st(|s| s.busy = false);
            match res {
                Ok(w) => {
                    st(|s| {
                        (s.page, s.more) = (page, w.more && !w.titles.is_empty());
                        for m in w.titles {
                            if !s.titles.iter().any(|x| x.id == m.id) {
                                s.titles.push(m);
                            }
                        }
                    });
                    fill();
                }
                Err(e) => {
                    // what's there stays, without asking again by itself
                    st(|s| s.more = false);
                    r().set_found_error(ss(e));
                }
            }
        },
    );
}

fn fill() {
    let g = r();
    let (wall, genre, query, titles) = st(|s| (s.wall.clone(), s.genre.clone(), s.query.clone(), s.titles.clone()));
    g.set_wall(ss(&wall));
    g.set_genre(ss(&genre));
    g.set_genre_name(ss(if genre.is_empty() { "Every genre" } else { &genre }));
    g.set_searching(!query.is_empty());
    if g.get_query() != query.as_str() {
        g.set_query(ss(&query));
    }
    g.set_found(books_model(titles.iter().map(media_row).collect()));
}

/// Words somebody asked for elsewhere (the Assistant, a saved title).
pub fn open(q: &str) {
    nav::go("read-find");
    search(q);
}
