//! The reader: a chapter over the whole window. Pages (one, or two side by side, right to
//! left by default), a strip (a webtoon) or words. It keeps your place, marks what's read
//! and moves AniList on, never back.

use super::*;
use crate::{ReadBlock, ReadPage};

#[derive(Default)]
struct Reading {
    key: String,
    chapter: String,
    content: Option<Content>,
    /// Pages: what's shown together (one page, or a spread).
    groups: Vec<(usize, Option<usize>)>,
    group: usize,
    /// The strip: each piece's top, in widths (its height = width × ratio).
    tops: Vec<f32>,
    /// The strip's rows that have their pictures set.
    shown: (usize, usize),
    fraction: f32,
    marked: bool,
    /// The way this book's pages go, when it says so itself.
    rtl: Option<bool>,
    /// The strip's width on screen.
    width: f32,
}

thread_local! {
    static RD: RefCell<Reading> = RefCell::new(Reading::default());
    static CHROME: slint::Timer = slint::Timer::default();
    static PLACE: slint::Timer = slint::Timer::default();
    static PENDING_PLACE: RefCell<Option<(String, store::Place)>> = const { RefCell::new(None) };
}

fn rd<T>(f: impl FnOnce(&mut Reading) -> T) -> T {
    RD.with(|d| f(&mut d.borrow_mut()))
}

pub fn init() {
    let g = r();
    g.on_chrome_poke(poke);
    g.on_turn(turn);
    g.on_chapter_step(chapter_step);
    g.on_strip_moved(strip_moved);
    g.on_text_moved(text_moved);
    g.on_close_reader(close_reader);
    g.on_toggle_spread(|| {
        set_and_show("layout", json!(if r().get_spread() { "single" } else { "double" }));
    });
    g.on_toggle_rtl(|| {
        let was = right_to_left(&prefs());
        // a book that says how it goes is turned round alone
        if rd(|d| d.rtl.is_some()) {
            rd(|d| d.rtl = Some(!was));
        } else {
            set_pref("rtl", json!(!was));
        }
        show_prefs();
        toast::say(if was { "Left to right" } else { "Right to left, as printed in Japan" });
    });
    g.on_set_text_size(|n| set_and_show("text_size", json!(n.clamp(0, 3))));
    g.on_set_tone(|t| set_and_show("tone", json!(t.as_str())));
    g.on_reader_settings(|| nav::go("settings:read"));
    pages::on_arrive(page_arrived);
}

/// The reader follows a changed setting at once.
pub fn prefs_changed(p: &Prefs) {
    let g = r();
    g.set_tone(ss(&p.tone));
    g.set_text_size(p.text_size);
    g.set_strip_width(strip_px(p));
    relayout_pages();
}

fn strip_px(p: &Prefs) -> f32 {
    match p.webtoon_width.as_str() {
        "narrow" => 600.0,
        "wide" => 960.0,
        _ => 760.0,
    }
}

pub fn open(key: &str, chapter: &str) {
    if nav::current().starts_with("reading:") {
        nav::replace(&format!("reading:{key}:{chapter}"));
    } else {
        nav::go(&format!("reading:{key}:{chapter}"));
    }
}

fn poke() {
    let g = r();
    if !g.get_chrome() {
        g.set_chrome(true);
    }
    CHROME.with(|t| {
        t.start(slint::TimerMode::SingleShot, Duration::from_millis(2600), || {
            if r().get_reader_state() == "ready" {
                r().set_chrome(false);
            }
        })
    });
}

fn reading_book() -> Option<Book> {
    let key = rd(|d| d.key.clone());
    with(|d| d.book.clone().filter(|b| b.key == key))
}

pub fn show(key: &str, chapter: &str) {
    let token = next_token();
    let p = prefs();
    let g = r();
    // leaving a chapter half-read keeps your place in it
    save_place_now();
    rd(|d| {
        // a book turned round stays so from chapter to chapter
        let rtl = if d.key == key { d.rtl } else { None };
        *d = Reading { key: key.to_string(), chapter: chapter.to_string(), rtl, ..Default::default() };
    });
    with(|d| {
        if d.book_key != key {
            d.book = None;
            d.book_key = key.to_string();
        }
    });
    g.set_reader_state(ss("loading"));
    g.set_reader_error(ss(""));
    g.set_at_end(false);
    g.set_through(0.0);
    g.set_end_note(ss(""));
    g.set_tone(ss(&p.tone));
    let have = with(|d| d.book.clone());
    if let Some(b) = &have {
        its_own_way(b);
    }
    g.set_rtl(right_to_left(&p));
    g.set_text_size(p.text_size);
    g.set_strip_width(strip_px(&p));
    g.set_blocks(vm(Vec::new()));
    g.set_strip(vm(Vec::new()));
    g.set_page_a(Image::default());
    g.set_page_b(Image::default());
    g.set_chrome(true);
    poke();
    if let Some(b) = &have {
        fill_reader_titles(b, chapter);
    } else {
        let kept = store::read(|s| s.get(key).cloned());
        g.set_chapter_title(ss(kept.as_ref().and_then(|k| k.place.as_ref().filter(|p| p.chapter == chapter).map(|p| p.title.clone())).unwrap_or_default()));
        g.set_chapter_line(ss(kept.map(|k| k.title).unwrap_or_default()));
    }
    let key = key.to_string();
    let chapter = chapter.to_string();
    pool::bg(
        move || -> Result<(Book, Content), String> {
            let b = match have {
                Some(b) => b,
                None => works::book(&key, 6 * 3600)?,
            };
            let c = works::chapter(&b, &chapter)?;
            Ok((b, c))
        },
        move |res| {
            if current_token() != token {
                return;
            }
            match res {
                Ok((b, c)) => {
                    let chapter = rd(|d| d.chapter.clone());
                    with(|d| d.book = Some(b.clone()));
                    store::change(|s| {
                        s.keep(&b).visit();
                    });
                    its_own_way(&b);
                    r().set_rtl(right_to_left(&prefs()));
                    fill_reader_titles(&b, &chapter);
                    lay_out(&b, c);
                    desk::side();
                }
                Err(e) => {
                    r().set_reader_state(ss("failed"));
                    r().set_reader_error(ss(e));
                    if let Some(b) = with(|d| d.book.clone()) {
                        let ch = rd(|d| d.chapter.clone());
                        fill_reader_titles(&b, &ch);
                    }
                }
            }
        },
    );
}

/// A book whose pages go left to right says so once; `R` turns it round again.
fn its_own_way(b: &Book) {
    if b.ltr {
        rd(|d| d.rtl = d.rtl.or(Some(false)));
    }
}

fn right_to_left(p: &Prefs) -> bool {
    rd(|d| d.rtl).unwrap_or(p.rtl)
}

fn fill_reader_titles(b: &Book, chapter: &str) {
    let g = r();
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let at = open.iter().position(|c| c.id == chapter);
    let this = b.chapter(chapter).map(|(_, c)| c.clone()).unwrap_or_default();
    g.set_chapter_title(ss(chapter_name(b.kind, this.number, &this.title)));
    let of = match at {
        Some(i) => format!("{} of {}", i + 1, open.len()),
        None => String::new(),
    };
    g.set_chapter_line(ss([b.title.clone(), of].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")));
    let next = at.and_then(|i| open.get(i + 1));
    let prev = at.and_then(|i| i.checked_sub(1)).and_then(|i| open.get(i));
    g.set_has_next(next.is_some());
    g.set_has_prev(prev.is_some());
    g.set_next_title(ss(next.map(|c| chapter_name(b.kind, c.number, &c.title)).unwrap_or_default()));
    // chapters skipped on the way (locked ones between)
    let skipped = match (b.chapter(chapter), next) {
        (Some((i, _)), Some(n)) => b.chapters[i + 1..].iter().take_while(|c| c.id != n.id).filter(|c| c.locked).count(),
        _ => 0,
    };
    g.set_next_note(ss(match skipped {
        0 => String::new(),
        1 => "1 chapter between is locked.".into(),
        n => format!("{n} chapters between are locked."),
    }));
}

fn lay_out(b: &Book, c: Content) {
    let p = prefs();
    let g = r();
    let place = store::read(|s| s.get(&b.key).and_then(|k| k.place.clone()));
    let chapter = rd(|d| d.chapter.clone());
    let place = place.filter(|pl| pl.chapter == chapter);
    rd(|d| d.content = Some(c.clone()));
    let urls: Vec<String> = match &c {
        Content::Pages { pages } => pages.iter().map(|p| p.url.clone()).collect(),
        Content::Text { blocks } => blocks.iter().filter_map(|b| if let Block::Picture { url } = b { Some(url.clone()) } else { None }).collect(),
    };
    pages::chapter(&urls);
    match &c {
        Content::Pages { pages } if b.kind == Kind::Webtoon => {
            let mut tops = Vec::with_capacity(pages.len() + 1);
            let mut y = 0.0f32;
            let rows: Vec<ReadPage> = pages
                .iter()
                .map(|pg| {
                    tops.push(y);
                    let ratio = if pg.w > 0 && pg.h > 0 { pg.h as f32 / pg.w as f32 } else { 1.5 };
                    y += ratio;
                    ReadPage { url: ss(&pg.url), image: pages::get(&pg.url).unwrap_or_default(), ratio }
                })
                .collect();
            tops.push(y);
            rd(|d| {
                d.tops = tops;
                d.shown = (0, 0);
            });
            g.set_mode(ss("strip"));
            g.set_strip(vm(rows));
            g.set_reader_state(ss("ready"));
            let frac = place.map(|p| p.fraction).unwrap_or(0.0);
            rd(|d| d.fraction = frac);
            // where you were, once the strip is laid out
            let w = (window_width()).min(strip_px(&p));
            let h = window_height();
            strip_moved(0.0, w, h);
            if frac > 0.01 {
                jump_to(frac);
            }
        }
        Content::Pages { pages } => {
            g.set_mode(ss("pages"));
            g.set_pages(pages.len() as i32);
            let groups = group_pages(pages, use_spread(&p, pages));
            let start = place.as_ref().map(|pl| pl.page.max(0) as usize).unwrap_or(0);
            let gi = groups.iter().position(|(a, b)| *a == start || *b == Some(start)).unwrap_or(0);
            rd(|d| {
                d.groups = groups;
                d.group = gi;
            });
            g.set_reader_state(ss("ready"));
            show_group();
        }
        Content::Text { blocks } => {
            let minutes = (c.words() as f64 / 250.0).round() as i64;
            if minutes >= 1 {
                let line = r().get_chapter_line().to_string();
                let about = if minutes == 1 { "about a minute".to_string() } else { format!("about {minutes} minutes") };
                r().set_chapter_line(ss(if line.is_empty() { about } else { format!("{line} · {about}") }));
            }
            let rows: Vec<ReadBlock> = blocks.iter().map(block_row).collect();
            g.set_mode(ss("text"));
            g.set_blocks(vm(rows));
            g.set_reader_state(ss("ready"));
            let pics: Vec<String> = blocks.iter().filter_map(|bl| if let Block::Picture { url } = bl { Some(url.clone()) } else { None }).collect();
            pages::want(&pics);
            let frac = place.map(|p| p.fraction).unwrap_or(0.0);
            rd(|d| d.fraction = frac);
            if frac > 0.01 {
                jump_to(frac);
            }
        }
    }
    // opening a chapter is a place to come back to, before any scrolling
    if g.get_mode() != "pages" {
        remember_place(0, 0);
    }
}

/// Scroll the strip or the text to a fraction of the way down, once laid out.
fn jump_to(frac: f32) {
    slint::Timer::single_shot(Duration::from_millis(160), move || {
        let g = r();
        g.set_jump_fraction(frac);
        if g.get_mode() == "strip" {
            g.set_strip_jump(g.get_strip_jump() + 1);
        } else {
            g.set_text_jump(g.get_text_jump() + 1);
        }
    });
}

fn window_width() -> f32 {
    let w = ui().window();
    w.size().width as f32 / w.scale_factor()
}

fn window_height() -> f32 {
    let w = ui().window();
    w.size().height as f32 / w.scale_factor()
}

fn block_row(b: &Block) -> ReadBlock {
    let styled = |md: &str, plain: &str| slint::StyledText::from_markdown(md).unwrap_or_else(|_| slint::StyledText::from_plain_text(plain));
    match b {
        Block::P { md, plain } if !md.is_empty() => ReadBlock { kind: ss("p"), text: styled(md, plain), ..Default::default() },
        Block::P { plain, .. } => ReadBlock { kind: ss("p"), plain: ss(plain), ..Default::default() },
        Block::Head { text } => ReadBlock { kind: ss("head"), plain: ss(text), ..Default::default() },
        Block::Rule => ReadBlock { kind: ss("rule"), ..Default::default() },
        Block::Picture { url } => ReadBlock { kind: ss("picture"), picture: pages::get(url).unwrap_or_default(), picture_url: ss(url), ratio: 1.4, ..Default::default() },
    }
}

/// Whether pages go two by two: by choice, or (auto) when the window is wide
/// enough for two portrait pages.
fn use_spread(p: &Prefs, pages: &[model::Page]) -> bool {
    match p.layout.as_str() {
        "double" => true,
        "single" => false,
        _ => {
            // one whose size isn't known yet is taken for a page like most
            let portrait = pages.iter().filter(|pg| pg.h > pg.w || pg.w == 0).count() * 2 > pages.len();
            portrait && window_width() > window_height() * 1.25
        }
    }
}

fn relayout_pages() {
    let p = prefs();
    let g = r();
    g.set_rtl(right_to_left(&p));
    let pages = rd(|d| match &d.content {
        Some(Content::Pages { pages }) => Some(pages.clone()),
        _ => None,
    });
    let Some(pages) = pages else { return };
    if g.get_mode() != "pages" {
        return;
    }
    let first = rd(|d| d.groups.get(d.group).map(|g| g.0).unwrap_or(0));
    let groups = group_pages(&pages, use_spread(&p, &pages));
    let gi = groups.iter().position(|(a, b)| *a == first || *b == Some(first)).unwrap_or(0);
    rd(|d| {
        d.groups = groups;
        d.group = gi;
    });
    show_group();
}

fn show_group() {
    let (pages, group, groups) = rd(|d| {
        let pages = match &d.content {
            Some(Content::Pages { pages }) => pages.clone(),
            _ => Vec::new(),
        };
        (pages, d.group, d.groups.clone())
    });
    let Some(&(a, b)) = groups.get(group) else { return };
    let g = r();
    let ratio = |i: usize| pages.get(i).filter(|p| p.w > 0 && p.h > 0).map(|p| p.h as f32 / p.w as f32).unwrap_or(1.45);
    g.set_page_a(pages::get(&pages[a].url).unwrap_or_default());
    g.set_ratio_a(ratio(a));
    g.set_has_b(b.is_some());
    if let Some(b) = b {
        g.set_page_b(pages::get(&pages[b].url).unwrap_or_default());
        g.set_ratio_b(ratio(b));
    }
    g.set_spread(groups.iter().any(|(_, b)| b.is_some()));
    g.set_page(a as i32 + 1);
    g.set_at_end(false);
    let last = b.unwrap_or(a);
    g.set_through((last + 1) as f32 / pages.len().max(1) as f32);
    // this spread first, then what comes next, then one back
    let mut want: Vec<String> = Vec::new();
    for gi in [group, group + 1, group + 2, group + 3, group.saturating_sub(1)] {
        if let Some(&(x, y)) = groups.get(gi) {
            want.push(pages[x].url.clone());
            if let Some(y) = y {
                want.push(pages[y].url.clone());
            }
        }
    }
    pages::touch(&want);
    pages::want(&want);
    rd(|d| d.fraction = (last + 1) as f32 / pages.len().max(1) as f32);
    remember_place(a as i32, pages.len() as i32);
}

/// A picture whose size wasn't known beforehand (sources seldom say):
/// it's as large as it turned out to be. Where it is in the chapter, and its shape.
fn measured(url: &str, img: &Image) -> Option<(usize, f32)> {
    let size = img.size();
    if size.width == 0 || size.height == 0 {
        return None;
    }
    rd(|d| match &mut d.content {
        Some(Content::Pages { pages }) => {
            let i = pages.iter().position(|p| p.url == url && p.w == 0)?;
            (pages[i].w, pages[i].h) = (size.width, size.height);
            Some((i, size.height as f32 / size.width as f32))
        }
        _ => None,
    })
}

/// A piece of the strip gets its real height; what you're looking at stays where it is.
fn stretch_strip(i: usize, ratio: f32) {
    let g = r();
    let m = g.get_strip();
    let Some(mut row) = m.row_data(i) else { return };
    let more = ratio - row.ratio;
    row.ratio = ratio;
    m.set_row_data(i, row);
    let (above, width) = rd(|d| {
        let y = -g.get_strip_y() / d.width.max(1.0);
        let above = d.tops.get(i + 1).is_some_and(|bottom| *bottom <= y + 0.01);
        d.tops.iter_mut().skip(i + 1).for_each(|t| *t += more);
        (above, d.width)
    });
    if above {
        g.set_strip_y(g.get_strip_y() - more * width);
    }
}

fn page_arrived(url: &str, img: &Image) {
    let g = r();
    let size = measured(url, img);
    match g.get_mode().as_str() {
        "pages" if size.is_some_and(|(_, ratio)| ratio < 1.0) => relayout_pages(),
        "pages" => {
            let ratio = size.map(|x| x.1);
            let (pages, group) = rd(|d| {
                let pages = match &d.content {
                    Some(Content::Pages { pages }) => pages.clone(),
                    _ => Vec::new(),
                };
                (pages, d.groups.get(d.group).cloned())
            });
            if let Some((a, b)) = group {
                if pages.get(a).is_some_and(|p| p.url == url) {
                    g.set_page_a(img.clone());
                    g.set_ratio_a(ratio.unwrap_or(g.get_ratio_a()));
                }
                if let Some(b) = b {
                    if pages.get(b).is_some_and(|p| p.url == url) {
                        g.set_page_b(img.clone());
                        g.set_ratio_b(ratio.unwrap_or(g.get_ratio_b()));
                    }
                }
            }
        }
        "strip" => {
            if let Some((i, ratio)) = size {
                stretch_strip(i, ratio);
            }
            let (lo, hi) = rd(|d| d.shown);
            let m = g.get_strip();
            for i in lo..hi.min(m.row_count()) {
                if let Some(mut row) = m.row_data(i) {
                    if row.url == url {
                        row.image = img.clone();
                        m.set_row_data(i, row);
                    }
                }
            }
        }
        _ => {
            let m = g.get_blocks();
            for i in 0..m.row_count() {
                if let Some(mut row) = m.row_data(i) {
                    if row.picture_url == url {
                        row.picture = img.clone();
                        m.set_row_data(i, row);
                    }
                }
            }
        }
    }
}

/// A page on (+1) or back (−1); past the last, the chapter's end.
fn turn(by: i32) {
    poke();
    let g = r();
    // a chapter still on its way has no pages to turn (a press then would
    // count as its end, and the next would skip it)
    if g.get_reader_state() != "ready" {
        return;
    }
    if g.get_mode() != "pages" {
        let h = window_height() * 0.85;
        nav::scroll_by(h * by as f32);
        return;
    }
    let (group, count) = rd(|d| (d.group, d.groups.len()));
    if g.get_at_end() {
        if by > 0 {
            chapter_step(1);
        } else {
            g.set_at_end(false);
            show_group();
        }
        return;
    }
    let next = group as i32 + by;
    if next < 0 {
        if g.get_has_prev() {
            toast::say("First page. Press [ for the previous chapter.");
        }
        return;
    }
    if next as usize >= count {
        g.set_at_end(true);
        g.set_through(1.0);
        rd(|d| d.fraction = 1.0);
        finished_chapter();
        return;
    }
    rd(|d| d.group = next as usize);
    show_group();
}

fn strip_moved(y: f32, w: f32, h: f32) {
    let (tops, shown) = rd(|d| (d.tops.clone(), d.shown));
    if tops.len() < 2 || w <= 0.0 {
        return;
    }
    let total = tops.last().copied().unwrap_or(0.0) * w;
    rd(|d| d.width = w);
    let g = r();
    // the pieces within three screens of the window
    let lo_y = (y - 3.0 * h) / w;
    let hi_y = (y + 4.0 * h) / w;
    let lo = tops.partition_point(|t| *t < lo_y).saturating_sub(1);
    let hi = tops.partition_point(|t| *t < hi_y).min(tops.len() - 1);
    if (lo, hi) != shown {
        let m = g.get_strip();
        let mut want = Vec::new();
        for i in 0..m.row_count() {
            let inside = i >= lo && i < hi;
            let was = i >= shown.0 && i < shown.1;
            if inside == was {
                continue;
            }
            if let Some(mut row) = m.row_data(i) {
                if inside {
                    match pages::get(&row.url) {
                        Some(img) => row.image = img,
                        None => want.push(row.url.to_string()),
                    }
                } else {
                    row.image = Image::default();
                }
                m.set_row_data(i, row);
            }
        }
        // nearest the window first
        let first_visible = tops.partition_point(|t| *t < y / w).saturating_sub(1);
        want.sort_by_key(|u| {
            (0..m.row_count()).find(|i| m.row_data(*i).is_some_and(|r| r.url == u.as_str())).map(|i| (i as i64 - first_visible as i64).abs()).unwrap_or(999)
        });
        pages::want(&want);
        let near: Vec<String> = (lo..hi).filter_map(|i| m.row_data(i).map(|r| r.url.to_string())).collect();
        pages::touch(&near);
        rd(|d| d.shown = (lo, hi));
    }
    let span = (total - h).max(1.0);
    let frac = (y / span).clamp(0.0, 1.0);
    // the end isn't known before the last piece's height is
    let whole = rd(|d| !matches!(&d.content, Some(Content::Pages { pages }) if pages.last().is_some_and(|p| p.w == 0)));
    progressed(frac, whole && y + h >= total - 4.0);
}

fn text_moved(y: f32, span: f32) {
    let frac = if span <= 1.0 { 1.0 } else { (y / span).clamp(0.0, 1.0) };
    progressed(frac, frac >= 0.995);
}

fn progressed(frac: f32, end: bool) {
    let g = r();
    g.set_through(frac);
    rd(|d| d.fraction = frac);
    if end && !g.get_at_end() {
        g.set_at_end(true);
        finished_chapter();
    } else if !end && g.get_at_end() {
        g.set_at_end(false);
    }
    remember_place(0, 0);
}

/// Note where you are (written a moment later, not on every scroll).
fn remember_place(page: i32, pages: i32) {
    let Some(b) = reading_book() else { return };
    let (chapter, fraction) = rd(|d| (d.chapter.clone(), d.fraction));
    let Some((_, c)) = b.chapter(&chapter) else { return };
    let place = store::Place { chapter: chapter.clone(), title: c.title.clone(), number: c.number, page, pages, fraction, at: fmt::now() };
    PENDING_PLACE.with(|p| *p.borrow_mut() = Some((b.key.clone(), place)));
    PLACE.with(|t| t.start(slint::TimerMode::SingleShot, Duration::from_millis(1500), save_place_now));
}

fn save_place_now() {
    let Some((key, place)) = PENDING_PLACE.with(|p| p.borrow_mut().take()) else { return };
    let Some(b) = with(|d| d.book.clone()).filter(|b| b.key == key) else { return };
    store::change(|s| {
        let k = s.keep(&b);
        k.place = Some(place);
    });
}

/// The end of a chapter: it's read, and AniList hears (never back).
fn finished_chapter() {
    if r().get_reader_state() != "ready" || rd(|d| d.content.is_none()) {
        return;
    }
    let marked = rd(|d| std::mem::replace(&mut d.marked, true));
    if marked {
        return;
    }
    let Some(b) = reading_book() else { return };
    let chapter = rd(|d| d.chapter.clone());
    let Some((_, c)) = b.chapter(&chapter).map(|(i, c)| (i, c.clone())) else { return };
    store::change(|s| {
        let k = s.keep(&b);
        k.read.insert(chapter.clone());
        k.refresh(&b);
    });
    save_place_now();
    let p = prefs();
    let media = works::media_for(&b.key);
    let linked = with(|d| d.linked) == Some(true);
    let name = chapter_name(b.kind, c.number, "");
    let g = r();
    if !(p.sync && linked && media > 0 && c.number >= 1.0) || local::private() {
        g.set_end_note(ss(""));
        return;
    }
    let known = with(|d| d.media.get(&media).and_then(|m| m.entry.clone()));
    let n = c.number.floor() as i64;
    pool::bg(
        move || anilist::advance(media, n, known.as_ref()),
        move |res| match res {
            Ok(Some(e)) => {
                with(|d| {
                    if let Some(m) = d.media.get_mut(&media) {
                        m.entry = Some(e.clone());
                    }
                });
                r().set_end_note(ss(format!("Your AniList progress is now {name}.")));
                with(|d| d.list_at = 0);
            }
            Ok(None) => {}
            Err(e) => r().set_end_note(ss(format!("AniList couldn't be updated: {e}"))),
        },
    );
}

fn chapter_step(by: i32) {
    let Some(b) = reading_book() else { return };
    let chapter = rd(|d| d.chapter.clone());
    let open: Vec<&Chapter> = b.open_chapters().collect();
    let Some(i) = open.iter().position(|c| c.id == chapter) else { return };
    let j = i as i32 + by;
    if j < 0 || j as usize >= open.len() {
        toast::say(if by > 0 { "That's the last chapter out." } else { "That's the first chapter." });
        return;
    }
    let next = open[j as usize].id.clone();
    // moving on from the end of one marks it read
    if by > 0 && r().get_at_end() {
        finished_chapter();
    }
    save_place_now();
    self::open(&b.key, &next);
}

fn close_reader() {
    save_place_now();
    if ui().window().is_fullscreen() {
        ui().window().set_fullscreen(false);
    }
    let key = rd(|d| d.key.clone());
    // back where you came from, unless that was another chapter
    if !nav::back() {
        nav::go(&format!("book:{key}"));
    }
}

/// The reader was left (Back, a jump elsewhere).
pub fn reader_left() {
    save_place_now();
    if ui().window().is_fullscreen() && !tubcal_core::ui().global::<crate::Player>().get_fullscreen() {
        ui().window().set_fullscreen(false);
    }
    // the strip's pictures can go, and what was still coming
    pages::chapter(&[]);
    r().set_strip(vm(Vec::new()));
    r().set_page_a(Image::default());
    r().set_page_b(Image::default());
    desk::side();
}

// ── keys ────────────────────────────────────────────────────────────────────

/// The reader's keys.
pub fn key(text: &str) -> bool {
    use slint::platform::Key;
    let g = r();
    poke();
    let mode = g.get_mode().to_string();
    let rtl = g.get_rtl();
    let pages = mode == "pages";
    match text {
        t if is(t, Key::Escape) || is(t, Key::Backspace) => {
            if ui().window().is_fullscreen() {
                ui().window().set_fullscreen(false);
            } else {
                close_reader();
            }
        }
        "q" => close_reader(),
        "f" => {
            let on = !ui().window().is_fullscreen();
            ui().window().set_fullscreen(on);
        }
        "n" | "]" => chapter_step(1),
        "p" | "[" => chapter_step(-1),
        "t" => {
            let now = match g.get_tone().as_str() {
                "auto" if ui().global::<crate::Theme>().get_dark() => "night".to_string(),
                "auto" => "paper".to_string(),
                t => t.to_string(),
            };
            let next = match now.as_str() {
                "paper" => "sepia",
                "sepia" => "night",
                _ => "paper",
            };
            g.invoke_set_tone(ss(next));
        }
        "+" | "=" if mode == "text" => g.invoke_set_text_size((g.get_text_size() + 1).min(3)),
        "-" if mode == "text" => g.invoke_set_text_size((g.get_text_size() - 1).max(0)),
        "d" if pages => g.invoke_toggle_spread(),
        "R" if pages => g.invoke_toggle_rtl(),
        " " if g.get_at_end() && g.get_reader_state() == "ready" => chapter_step(1),
        t if is(t, Key::Return) && g.get_at_end() && g.get_reader_state() == "ready" => chapter_step(1),
        // pages: the arrows go the way the pages do
        t if pages && is(t, Key::LeftArrow) => turn(if rtl { 1 } else { -1 }),
        t if pages && is(t, Key::RightArrow) => turn(if rtl { -1 } else { 1 }),
        " " | "j" | "l" if pages => turn(1),
        "k" | "h" if pages => turn(-1),
        t if pages && (is(t, Key::DownArrow) || is(t, Key::PageDown)) => turn(1),
        t if pages && (is(t, Key::UpArrow) || is(t, Key::PageUp)) => turn(-1),
        t if pages && is(t, Key::Home) => {
            rd(|d| d.group = 0);
            show_group();
        }
        t if pages && is(t, Key::End) => {
            rd(|d| d.group = d.groups.len().saturating_sub(1));
            show_group();
        }
        // a strip or text: a screen at a time, or a little
        " " => turn(1),
        "j" => nav::scroll_by(110.0),
        "k" => nav::scroll_by(-110.0),
        "d" => nav::scroll_by(window_height() * 0.5),
        "u" => nav::scroll_by(-window_height() * 0.5),
        "G" => nav::scroll_by(1e7),
        "g" => nav::scroll_by(-1e7),
        t if is(t, Key::DownArrow) => nav::scroll_by(110.0),
        t if is(t, Key::UpArrow) => nav::scroll_by(-110.0),
        t if is(t, Key::PageDown) => turn(1),
        t if is(t, Key::PageUp) => turn(-1),
        t if is(t, Key::Home) => nav::scroll_by(-1e7),
        t if is(t, Key::End) => nav::scroll_by(1e7),
        _ => return false,
    }
    true
}
