//! A picture from the open conversation, seen large: looked at closely, saved,
//! opened in another app, or changed a little and saved as a copy (`retouch`).
//! The mail's own picture is never written to.
//!
//! What's done to a picture is kept as an `Edit`, one per step for Undo. The
//! page shows it on a small copy (`Bench`); saving does it again to the whole
//! picture, so the copy is as large as what came.

use super::retouch::{self, Bench, Edit, Grip, Kind, Mark, Part, Tool};
use super::*;
use crate::{Ink, Photo, desk, pool};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// A picture larger than this is made smaller to be looked at,
const LARGE: u32 = 3200;
/// and smaller still to be worked on, so every step shows at once.
const BENCH: u32 = 1800;
/// Steps Undo goes back.
const STEPS: usize = 60;

const INKS: [([u8; 3], &str); 6] = [([222, 62, 52], "Red"), ([245, 188, 50], "Yellow"), ([66, 158, 92], "Green"), ([56, 118, 226], "Blue"), ([17, 17, 18], "Black"), ([255, 255, 255], "White")];
/// A line's thickness, in shares of the longer side of what's shown.
const NIBS: [f32; 3] = [0.004, 0.009, 0.022];

#[derive(Clone, Default, Debug, PartialEq)]
struct Pic {
    url: String,
    name: String,
    who: String,
}

struct Open {
    pic: Pic,
    serial: u64,
    bytes: Option<Arc<Vec<u8>>>,
    view: Option<Pixels>,
    /// Its real size, the right way up.
    size: (u32, u32),
    work: Option<Work>,
}

/// The editor's state.
struct Work {
    now: Edit,
    past: Vec<Edit>,
    bench: Arc<Mutex<Bench>>,
    /// The turn the picture on screen has: a new one takes a moment to draw,
    /// and the crop waits for it.
    drawn: (u8, bool),
    drawing: bool,
    again: bool,
    held: Option<Held>,
    sliding: bool,
    tool: String,
    shape: String,
    /// The shape's width over its height, in pixels.
    ratio: Option<f32>,
    covering: bool,
    inks: [usize; 2],
    nib: usize,
    /// Told once that leaving drops the changes.
    warned: Option<std::time::Instant>,
}

enum Held {
    Frame { from: Part, grip: Grip, x: f32, y: f32 },
    Line,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static SERIAL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn g() -> Photo<'static> {
    ui().global::<Photo>()
}

fn at<T>(f: impl FnOnce(&mut Open) -> T) -> Option<T> {
    OPEN.with(|o| o.borrow_mut().as_mut().map(f))
}

fn work<T>(f: impl FnOnce(&mut Work, (u32, u32)) -> T) -> Option<T> {
    at(|o| {
        let size = o.size;
        o.work.as_mut().map(|w| f(w, size))
    })
    .flatten()
}

/// Whether what was asked for is still wanted.
fn still(serial: u64) -> bool {
    at(|o| o.serial == serial).unwrap_or(false)
}

pub fn shown() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

pub fn init() {
    let p = g();
    p.set_inks(vm(INKS.iter().map(|(c, label)| Ink { ink: slint::Color::from_rgb_u8(c[0], c[1], c[2]), label: ss(label) }).collect()));
    p.on_close(leave);
    p.on_step(step);
    p.on_save(save);
    p.on_save_as(save_as);
    p.on_elsewhere(elsewhere);
    p.on_edit(edit);
    p.on_undo(undo);
    p.on_start_over(start_over);
    p.on_pick_tool(|t| pick_tool(&t));
    p.on_turn(turn);
    p.on_pick_shape(|s| pick_shape(&s));
    p.on_tune(|what, v, down| tune(&what, v, down));
    p.on_pick_cover(|on| choose(|w| w.covering = on));
    p.on_pick_ink(|n| choose(|w| w.inks[w.covering as usize] = (n.max(0) as usize).min(INKS.len() - 1)));
    p.on_pick_nib(|n| choose(|w| w.nib = (n.max(0) as usize).min(NIBS.len() - 1)));
    p.on_hover(hover);
    p.on_press(press);
    p.on_drag(drag);
    p.on_let_go(let_go);
}

// ── which pictures there are ────────────────────────────────────────────────

/// The open conversation's pictures in the order they're read: each mail's
/// words, then its files. `asked` is always among them; other small ones (a
/// newsletter's icons) are passed over.
fn pictures(asked: &str) -> Vec<Pic> {
    let mut out: Vec<Pic> = Vec::new();
    for l in m().get_letters().iter().filter(|l| l.open) {
        let mut urls: Vec<(String, String)> = Vec::new();
        for b in l.blocks.iter().chain(l.earlier.iter()).filter(|b| b.kind == "picture") {
            urls.push((b.picture_url.to_string(), b.plain.to_string()));
        }
        for f in l.files.iter() {
            urls.push((f.picture_url.to_string(), f.name.to_string()));
        }
        for (url, words) in urls {
            let icon = images::cached(&url).is_some_and(|i| i.size().width < 64 && i.size().height < 64);
            if url.is_empty() || (icon && url != asked) || out.iter().any(|p| p.url == url) {
                continue;
            }
            let name = part_name(&url).unwrap_or_else(|| web_name(&url, &words));
            out.push(Pic { url, name, who: l.from.to_string() });
        }
    }
    out
}

/// The name a mail gave the picture.
fn part_name(url: &str) -> Option<String> {
    let (id, part) = url.strip_prefix("mail-part:")?.split_once(':')?;
    let (id, part): (i64, usize) = (id.parse().ok()?, part.parse().ok()?);
    with(|s| s.shown.get(&id).and_then(|x| x.letter.files.iter().find(|f| f.part == part)).map(|f| f.name.clone()))
}

/// A name for a picture from the web: its address's last word, else its caption.
fn web_name(url: &str, words: &str) -> String {
    let last = url::Url::parse(url).ok().and_then(|u| u.path_segments().and_then(|mut p| p.next_back().map(str::to_string))).unwrap_or_default();
    let last = url::form_urlencoded::parse(format!("a={}", last.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or_default();
    // an address with no name in it is a number or a key
    let named = last.rsplit_once('.').is_some_and(|(stem, end)| !stem.is_empty() && (2..=4).contains(&end.len())) && last.chars().count() <= 60;
    let words: String = words.chars().take(60).collect();
    parse::safe_name(if named { &last } else if words.trim().is_empty() { "picture" } else { &words })
}

/// The name with an ending that says what the file is: "photo.jpg.exe" that
/// holds a JPEG is saved as "photo.jpg.exe.jpg".
fn true_name(name: &str, bytes: &[u8]) -> String {
    let Ok(f) = image::guess_format(bytes) else { return name.to_string() };
    let ends = f.extensions_str();
    let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ends.first() {
        Some(first) if !ends.contains(&end.as_str()) => format!("{name}.{first}"),
        _ => name.to_string(),
    }
}

/// The name of an edited copy: "beach.jpg" gives "beach edited.jpg".
fn copy_name(name: &str, kind: Kind) -> String {
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && Kind::of_name(name) == Some(kind) => (stem, end),
        Some((stem, end)) if !stem.is_empty() && end.len() <= 5 && !end.contains(' ') => (stem, kind.ending()),
        _ => (name, kind.ending()),
    };
    format!("{stem} edited.{end}")
}

// ── looking ─────────────────────────────────────────────────────────────────

fn pixels(img: &image::RgbaImage) -> Pixels {
    Pixels::clone_from_slice(img.as_raw(), img.width(), img.height())
}

fn smaller(img: image::DynamicImage, most: u32) -> image::RgbaImage {
    if img.width() > most || img.height() > most { img.resize(most, most, image::imageops::FilterType::CatmullRom).into_rgba8() } else { img.into_rgba8() }
}

struct Read {
    bytes: Vec<u8>,
    seen: Option<(Pixels, (u32, u32), bool)>,
}

pub fn open(url: &str) {
    let all = pictures(url);
    let Some(i) = all.iter().position(|p| p.url == url) else { return };
    if !shown() {
        // the keys are the picture's now
        crate::take_keys();
    }
    let serial = SERIAL.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    let pic = all[i].clone();
    let place = if all.len() > 1 { format!("{} of {}", i + 1, all.len()) } else { String::new() };
    // the one the mail shows stands in while the whole one is read
    let quick = images::cached(url).unwrap_or_default();
    let size = quick.size();
    OPEN.with(|o| *o.borrow_mut() = Some(Open { pic: pic.clone(), serial, bytes: None, view: None, size: (size.width, size.height), work: None }));
    let p = g();
    p.set_editing(false);
    p.set_busy(false);
    p.set_name(ss(&pic.name));
    p.set_line(ss(line(&pic.who, None, 0, &place)));
    p.set_trouble(ss(""));
    p.set_has_prev(i > 0);
    p.set_has_next(i + 1 < all.len());
    p.set_can_save(false);
    p.set_can_edit(false);
    p.set_see_through(false);
    p.set_loading(true);
    whole(size.width, size.height);
    p.set_picture(quick);
    p.set_fresh(p.get_fresh() + 1);
    p.set_shown(true);
    let url = url.to_string();
    pool::interactive(
        move || {
            let bytes = images::original(&url)?;
            let seen = retouch::read(&bytes).map(|o| {
                let size = (o.img.width(), o.img.height());
                let img = smaller(o.img, LARGE);
                (pixels(&img), size, img.pixels().any(|p| p.0[3] < 255))
            });
            Some(Read { bytes, seen })
        },
        move |r| {
            if !still(serial) {
                return;
            }
            let p = g();
            p.set_loading(false);
            let Some(r) = r else {
                p.set_picture(Image::default());
                p.set_trouble(ss("The picture couldn't be fetched."));
                return;
            };
            p.set_can_save(true);
            p.set_line(ss(line(&pic.who, r.seen.as_ref().map(|s| s.1), r.bytes.len() as u64, &place)));
            match r.seen {
                Some((px, size, clear)) => {
                    whole(size.0, size.1);
                    p.set_see_through(clear);
                    p.set_picture(Image::from_rgba8(px.clone()));
                    p.set_can_edit(true);
                    at(|o| (o.view, o.size) = (Some(px), size));
                }
                None => {
                    p.set_picture(Image::default());
                    p.set_trouble(ss(cannot(&pic.name)));
                }
            }
            at(|o| o.bytes = Some(Arc::new(r.bytes)));
        },
    );
}

/// The page shows all of a picture of this size.
fn whole(w: u32, h: u32) {
    let p = g();
    p.set_full_w(w as i32);
    p.set_full_h(h as i32);
    frame(Part::WHOLE);
}

fn frame(c: Part) {
    let p = g();
    p.set_crop_x(c.x);
    p.set_crop_y(c.y);
    p.set_crop_w(c.w);
    p.set_crop_h(c.h);
}

fn line(who: &str, size: Option<(u32, u32)>, bytes: u64, place: &str) -> String {
    let mut bits = vec![who.to_string()];
    if let Some((w, h)) = size {
        bits.push(format!("{w} × {h}"));
    }
    if bytes > 0 {
        bits.push(size_words(bytes));
    }
    bits.push(place.to_string());
    bits.retain(|b| !b.is_empty());
    bits.join(" · ")
}

fn cannot(name: &str) -> String {
    let end = name.rsplit_once('.').map(|(_, e)| e.to_ascii_uppercase()).filter(|e| (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()));
    let kind = match end.as_deref() {
        Some("JPG" | "JPEG" | "PNG" | "GIF" | "WEBP") | None => "This picture can't be shown here: it's damaged, or too large.".to_string(),
        Some(e) => format!("Tubcal can't show {e} pictures."),
    };
    format!("{kind} You can still download it, or open it in another app.")
}

fn step(by: i32) {
    if g().get_editing() {
        return;
    }
    let Some(url) = at(|o| o.pic.url.clone()) else { return };
    let all = pictures(&url);
    let next = all.iter().position(|p| p.url == url).and_then(|i| i.checked_add_signed(by as isize)).and_then(|i| all.get(i));
    if let Some(n) = next {
        open(&n.url);
    }
}

/// Out of the editor, or out of the picture. Changes not saved ask twice.
fn leave() {
    let p = g();
    if p.get_busy() {
        return;
    }
    if !p.get_editing() {
        return shut();
    }
    let ask = work(|w, _| {
        let ask = w.now != Edit::default() && w.warned.is_none_or(|t| t.elapsed() > Duration::from_secs(6));
        if ask {
            w.warned = Some(std::time::Instant::now());
        }
        ask
    });
    if ask == Some(true) {
        toast::bad("Your changes aren't saved. Press again to drop them.");
        return;
    }
    toast::clear();
    done_editing();
}

pub fn shut() {
    if OPEN.with(|o| o.borrow_mut().take()).is_none() {
        return;
    }
    let p = g();
    p.set_shown(false);
    p.set_editing(false);
    p.set_picture(Image::default());
    crate::take_keys();
}

/// Back to the picture as it came.
fn done_editing() {
    let p = g();
    p.set_editing(false);
    p.set_busy(false);
    let Some((view, size)) = at(|o| {
        o.work = None;
        (o.view.clone(), o.size)
    }) else {
        return;
    };
    whole(size.0, size.1);
    if let Some(v) = view {
        p.set_picture(Image::from_rgba8(v));
    }
    p.set_fresh(p.get_fresh() + 1);
    crate::take_keys();
}

// ── saving ──────────────────────────────────────────────────────────────────

/// Everything a file is made from, to take off the interface thread.
struct Out {
    serial: u64,
    name: String,
    bytes: Arc<Vec<u8>>,
    edit: Option<Edit>,
}

fn out() -> Option<Out> {
    if g().get_busy() {
        return None;
    }
    let out = at(|o| Some(Out { serial: o.serial, name: o.pic.name.clone(), bytes: o.bytes.clone()?, edit: o.work.as_ref().map(|w| w.now.clone()) })).flatten()?;
    if out.edit == Some(Edit::default()) {
        toast::say("Nothing is changed yet.");
        return None;
    }
    Some(out)
}

/// The bytes to write: what came, or the picture with everything done to it.
fn made(bytes: &[u8], edit: Option<&Edit>, kind: Kind) -> Result<Vec<u8>, String> {
    let Some(e) = edit else { return Ok(bytes.to_vec()) };
    let o = retouch::read(bytes).ok_or("the picture can't be read")?;
    retouch::write(retouch::finish(o.img.into_rgba8(), e), kind, o.profile)
}

/// Writes a new file, never over one that's there: "beach.jpg", then
/// "beach (2).jpg".
fn put(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    let (stem, end) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    for n in 1..1000 {
        let path = dir.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){end}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                return match f.write_all(bytes) {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(e.to_string())
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("there are too many files of that name".into())
}

/// "Saved beach.jpg in Downloads": the whole address would push the name out.
fn saved_words(p: &Path) -> String {
    let word = |s: Option<&std::ffi::OsStr>| s.map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    format!("Saved {} in {}", word(p.file_name()), word(p.parent().and_then(Path::file_name)))
}

/// Into the downloads folder: the picture as it came, or the edited copy.
fn save() {
    let Some(o) = out() else { return };
    if o.edit.is_none() && desk::runs_code(&true_name(&o.name, &o.bytes)) {
        toast::say("This file says it's a picture and isn't one. Choose where it goes.");
        return save_as();
    }
    g().set_busy(o.edit.is_some());
    let serial = o.serial;
    let edited = o.edit.is_some();
    pool::bg(
        move || {
            let kind = Kind::after(&o.bytes);
            let bytes = made(&o.bytes, o.edit.as_ref(), kind)?;
            let name = if o.edit.is_some() { copy_name(&o.name, kind) } else { true_name(&o.name, &o.bytes) };
            put(&desk::downloads(), &name, &bytes)
        },
        move |r| {
            if still(serial) && edited {
                g().set_busy(false);
                if r.is_ok() {
                    done_editing();
                }
            }
            match r {
                Ok(p) => toast::offer(&saved_words(&p), "Open folder", move || {
                    if let Some(d) = p.parent() {
                        desk::open_file(d);
                    }
                }),
                Err(e) => toast::bad(&format!("Couldn't save it ({e}).")),
            }
        },
    );
}

/// Where you say. An edited copy is the kind its new name asks for.
fn save_as() {
    let Some(o) = out() else { return };
    let kind = Kind::after(&o.bytes);
    let edited = o.edit.is_some();
    let name = if edited { copy_name(&o.name, kind) } else { true_name(&o.name, &o.bytes) };
    g().set_busy(edited);
    save_where_you_say(
        &name,
        move |p| made(&o.bytes, o.edit.as_ref(), p.file_name().and_then(|n| Kind::of_name(&n.to_string_lossy())).unwrap_or(kind)),
        move |saved| {
            if edited && still(o.serial) {
                g().set_busy(false);
                if saved {
                    done_editing();
                }
            }
        },
    );
}

fn elsewhere() {
    let Some(o) = out().filter(|o| o.edit.is_none()) else { return };
    let name = true_name(&o.name, &o.bytes);
    if desk::runs_code(&name) {
        toast::say("Files that can run things are saved, not opened from here.");
        return save_as();
    }
    use sha2::{Digest, Sha256};
    let url = at(|o| o.pic.url.clone()).unwrap_or_default();
    let key: String = Sha256::digest(url.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    open_outside(&format!("picture-{key}"), &name, &o.bytes);
}

// ── the editor ──────────────────────────────────────────────────────────────

fn edit() {
    let Some((serial, Some(view))) = at(|o| (o.serial, o.view.clone())) else { return };
    if g().get_editing() {
        return;
    }
    pool::interactive(
        move || {
            let img = image::RgbaImage::from_raw(view.width(), view.height(), view.as_bytes().to_vec())?;
            Some(Bench::new(smaller(img.into(), BENCH)))
        },
        move |b| {
            let Some(b) = b.filter(|_| still(serial) && !g().get_editing()) else { return };
            at(|o| {
                o.work = Some(Work {
                    now: Edit::default(),
                    past: Vec::new(),
                    bench: Arc::new(Mutex::new(b)),
                    drawn: (0, false),
                    drawing: false,
                    again: false,
                    held: None,
                    sliding: false,
                    tool: "crop".into(),
                    shape: "free".into(),
                    ratio: None,
                    covering: false,
                    // a line is red, a block black, until you say
                    inks: [0, 4],
                    nib: 1,
                    warned: None,
                })
            });
            let p = g();
            p.set_fresh(p.get_fresh() + 1);
            p.set_grip(ss(""));
            p.set_editing(true);
            crate::take_keys();
            show();
        },
    );
}

/// The tray and the frame, as things are now.
fn show() {
    let p = g();
    work(|w, size| {
        let t = w.now.tone;
        p.set_tool(ss(&w.tool));
        p.set_shape(ss(&w.shape));
        p.set_light(t.light);
        p.set_contrast(t.contrast);
        p.set_colour(t.colour);
        p.set_warmth(t.warmth);
        p.set_covering(w.covering);
        p.set_ink(w.inks[w.covering as usize] as i32);
        p.set_nib(w.nib as i32);
        p.set_altered(w.now != Edit::default());
        p.set_can_undo(!w.past.is_empty());
        p.set_holding(matches!(w.held, Some(Held::Frame { .. })));
        let (fw, fh) = w.now.turned(size.0, size.1);
        p.set_upright(w.ratio.map_or(fw < fh, |r| r < 1.0));
        if w.drawn == (w.now.turns, w.now.mirror) {
            p.set_full_w(fw as i32);
            p.set_full_h(fh as i32);
            frame(w.now.crop);
        }
    });
}

/// Draws the picture again. One drawing at a time: what changes meanwhile is
/// in the next.
fn draw() {
    show();
    let Some(serial) = at(|o| o.serial) else { return };
    let job = work(|w, _| {
        if std::mem::replace(&mut w.drawing, true) {
            w.again = true;
            return None;
        }
        Some((w.bench.clone(), w.now.clone()))
    });
    let Some(Some((bench, edit))) = job else { return };
    let turned = (edit.turns, edit.mirror);
    let mine = bench.clone();
    pool::interactive(
        // a drawing that failed leaves the bench usable
        move || pixels(&bench.lock().unwrap_or_else(|e| e.into_inner()).show(&edit)),
        move |px| {
            // the editor may have been closed, or opened again, meanwhile
            let again = still(serial).then(|| {
                work(|w, _| {
                    Arc::ptr_eq(&w.bench, &mine).then(|| {
                        w.drawing = false;
                        w.drawn = turned;
                        std::mem::take(&mut w.again)
                    })
                })
            });
            let Some(Some(Some(again))) = again else { return };
            g().set_picture(Image::from_rgba8(px));
            show();
            if again {
                draw();
            }
        },
    );
}

impl Work {
    /// Before a change: where Undo comes back to.
    fn keep(&mut self) {
        if self.past.len() >= STEPS {
            self.past.remove(0);
        }
        self.past.push(self.now.clone());
        self.warned = None;
    }

    /// After one that may have changed nothing.
    fn settle(&mut self) {
        if self.past.last() == Some(&self.now) {
            self.past.pop();
        }
    }

    /// The shape in shares of the picture, which is what the frame is in.
    fn share(&self, size: (u32, u32)) -> Option<f32> {
        let (w, h) = self.now.turned(size.0, size.1);
        self.ratio.map(|r| r * h as f32 / w.max(1) as f32)
    }

    fn free(&mut self) {
        self.shape = "free".into();
        self.ratio = None;
    }
}

fn busy() -> bool {
    g().get_busy()
}

fn choose(f: impl FnOnce(&mut Work)) {
    work(|w, _| f(w));
    show();
}

fn pick_tool(t: &str) {
    if ["crop", "light", "draw"].contains(&t) {
        choose(|w| w.tool = t.to_string());
        g().set_grip(ss(""));
    }
}

fn undo() {
    if busy() {
        return;
    }
    let went = work(|w, _| {
        let Some(last) = w.past.pop() else { return false };
        w.now = last;
        w.held = None;
        w.free();
        true
    });
    if went == Some(true) {
        draw();
    }
}

fn start_over() {
    if busy() {
        return;
    }
    work(|w, _| {
        w.keep();
        w.now = Edit::default();
        w.held = None;
        w.free();
        w.settle();
    });
    draw();
}

fn turn(by: i32) {
    if busy() {
        return;
    }
    work(|w, _| {
        w.keep();
        w.held = None;
        match by {
            0 => w.now.flip(),
            n if n < 0 => w.now.turn_left(),
            _ => w.now.turn_right(),
        }
        if by != 0 {
            w.ratio = w.ratio.map(|r| 1.0 / r);
        }
    });
    draw();
}

/// "4:3" as a number.
fn ratio_of(shape: &str) -> Option<f32> {
    let (a, b) = shape.split_once(':')?;
    let (a, b): (f32, f32) = (a.parse().ok()?, b.parse().ok()?);
    (a > 0.0 && b > 0.0).then_some(a / b)
}

fn pick_shape(shape: &str) {
    if busy() {
        return;
    }
    work(|w, size| {
        let (pw, ph) = w.now.turned(size.0, size.1);
        let ratio = if shape == "whole" { Some(pw as f32 / ph.max(1) as f32) } else { ratio_of(shape) };
        let Some(r) = ratio else { return w.free() };
        // a shape lies or stands as the picture does; picked again, the other way
        w.ratio = Some(match w.ratio.filter(|_| w.shape == shape && shape != "whole") {
            Some(now) => 1.0 / now,
            None if shape != "whole" && pw < ph => 1.0 / r,
            None => r,
        });
        w.shape = shape.to_string();
        w.keep();
        if let Some(s) = w.share(size) {
            w.now.crop = retouch::shaped(w.now.crop, s);
        }
        w.settle();
    });
    show();
}

fn tune(what: &str, v: f32, down: bool) {
    if busy() {
        return;
    }
    work(|w, _| {
        if !std::mem::replace(&mut w.sliding, !down) {
            w.keep();
        }
        let t = &mut w.now.tone;
        match what {
            "light" => t.light = v,
            "contrast" => t.contrast = v,
            "colour" => t.colour = v,
            _ => t.warmth = v,
        }
        if down {
            w.settle();
        }
    });
    draw();
}

// ── the pointer ─────────────────────────────────────────────────────────────

fn hover(x: f32, y: f32, rx: f32, ry: f32) {
    let over = work(|w, _| if w.tool == "crop" { retouch::grip_at(w.now.crop, x, y, (rx, ry)) } else { None }).flatten();
    let word = match over {
        None => "",
        Some((0, 0)) => "all",
        Some((0, _)) => "ns",
        Some((_, 0)) => "we",
        Some((a, b)) if a == b => "nw",
        Some(_) => "ne",
    };
    let p = g();
    if p.get_grip() != word {
        p.set_grip(ss(word));
    }
}

fn press(x: f32, y: f32, rx: f32, ry: f32) {
    if busy() {
        return;
    }
    hover(x, y, rx, ry);
    let drew = work(|w, size| {
        w.held = None;
        match w.tool.as_str() {
            "crop" => {
                if let Some(grip) = retouch::grip_at(w.now.crop, x, y, (rx, ry)) {
                    w.keep();
                    w.held = Some(Held::Frame { from: w.now.crop, grip, x, y });
                }
                false
            }
            "draw" if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => {
                w.keep();
                let (pw, ph) = w.now.turned(size.0, size.1);
                // as thick as it looks, however small the piece on screen is
                let seen = (w.now.crop.w * pw as f32).max(w.now.crop.h * ph as f32) / pw.max(ph).max(1) as f32;
                let at = w.now.under(x, y);
                w.now.marks.push(Mark {
                    tool: if w.covering { Tool::Cover } else { Tool::Pen },
                    ink: INKS[w.inks[w.covering as usize]].0,
                    nib: NIBS[w.nib] * seen,
                    points: if w.covering { vec![at, at] } else { vec![at] },
                });
                w.held = Some(Held::Line);
                true
            }
            _ => false,
        }
    });
    if drew == Some(true) { draw() } else { show() }
}

fn drag(x: f32, y: f32) {
    let line = work(|w, size| match w.held {
        Some(Held::Frame { from, grip, x: x0, y: y0 }) => {
            w.now.crop = retouch::pulled(from, grip, x - x0, y - y0, w.share(size));
            false
        }
        Some(Held::Line) => {
            let covering = w.now.marks.last().is_some_and(|m| m.tool == Tool::Cover);
            // a block ends at the edge of what's shown; a line may run off it
            let (x, y) = if covering { (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)) } else { (x.clamp(-0.2, 1.2), y.clamp(-0.2, 1.2)) };
            let to = w.now.under(x, y);
            let Some(m) = w.now.marks.last_mut() else { return false };
            if covering {
                m.points[1] = to;
                return true;
            }
            let far = m.points.last().is_none_or(|p| (p.0 - to.0).abs() + (p.1 - to.1).abs() > 0.001);
            if far {
                m.points.push(to);
            }
            far
        }
        None => false,
    });
    if line == Some(true) { draw() } else { show() }
}

fn let_go() {
    let gone = work(|w, _| {
        let line = matches!(w.held.take(), Some(Held::Line));
        // a press without a drag covers nothing
        let nothing = line && w.now.marks.last().is_some_and(|m| m.tool == Tool::Cover && ((m.points[0].0 - m.points[1].0).abs() < 0.002 || (m.points[0].1 - m.points[1].1).abs() < 0.002));
        if nothing {
            w.now.marks.pop();
        }
        w.settle();
        nothing
    });
    if gone == Some(true) { draw() } else { show() }
}

// ── keys ────────────────────────────────────────────────────────────────────

/// The keys while a picture is over the window. None of them reach the room
/// behind it.
pub fn key(text: &str, ctrl: bool) -> bool {
    use slint::platform::Key;
    let p = g();
    let zoom = |by: f32| {
        p.set_zoom_by(by);
        p.set_zoom_tick(p.get_zoom_tick() + 1);
    };
    let enter = text == "\n" || text == "\r";
    if is_key(text, Key::Escape) || (text == "q" && !p.get_editing()) {
        leave();
    } else if ctrl && text == "s" {
        save();
    } else if p.get_editing() {
        match text {
            "z" if ctrl => undo(),
            _ if ctrl => {}
            _ if enter || text == "s" => save(),
            "S" => save_as(),
            "1" => pick_tool("crop"),
            "2" => pick_tool("light"),
            "3" => pick_tool("draw"),
            "r" => turn(1),
            "R" => turn(-1),
            "m" => turn(0),
            "u" => undo(),
            _ => {}
        }
    } else if !ctrl {
        match text {
            t if is_key(t, Key::LeftArrow) || is_key(t, Key::UpArrow) || t == "h" || t == "k" => step(-1),
            t if is_key(t, Key::RightArrow) || is_key(t, Key::DownArrow) || t == "l" || t == "j" => step(1),
            "s" => save(),
            "S" => save_as(),
            "e" => edit(),
            "o" => elsewhere(),
            "+" | "=" => zoom(1.4),
            "-" => zoom(1.0 / 1.4),
            "0" => zoom(0.0),
            _ => {}
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        retouch::write(image::RgbaImage::from_pixel(6, 4, image::Rgba([9, 9, 9, 255])), Kind::Png, None).unwrap()
    }

    #[test]
    fn names() {
        assert_eq!(web_name("https://a.example/img/Beach%20day.jpg?w=300", ""), "Beach day.jpg");
        assert_eq!(web_name("https://a.example/i/9f3ab2", "Our new shop"), "Our new shop");
        assert_eq!(web_name("https://a.example/", ""), "picture");
        assert_eq!(web_name("https://a.example/%2e%2e%2fx.png", ""), "x.png");
        assert_eq!(true_name("holiday.png", &png()), "holiday.png");
        assert_eq!(true_name("holiday.PNG", &png()), "holiday.PNG");
        assert_eq!(true_name("holiday", &png()), "holiday.png");
        assert_eq!(true_name("holiday.png.exe", &png()), "holiday.png.exe.png");
        assert_eq!(true_name("holiday.exe", b"MZ"), "holiday.exe");
        assert_eq!(copy_name("beach.JPG", Kind::Jpeg), "beach edited.JPG");
        assert_eq!(copy_name("beach.webp", Kind::Jpeg), "beach edited.jpg");
        assert_eq!(copy_name("Dr. Sato's garden", Kind::Png), "Dr. Sato's garden edited.png");
        assert_eq!(copy_name("beach", Kind::Png), "beach edited.png");
        assert_eq!(saved_words(Path::new("/home/me/Downloads/beach (2).jpg")), "Saved beach (2).jpg in Downloads");
    }

    #[test]
    fn a_file_that_is_there_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        for (n, name) in ["a.jpg", "a (2).jpg", "a (3).jpg"].iter().enumerate() {
            let p = put(dir.path(), "a.jpg", &[n as u8]).unwrap();
            assert_eq!(p, dir.path().join(name));
        }
        assert_eq!(std::fs::read(dir.path().join("a.jpg")).unwrap(), [0]);
        assert_eq!(put(dir.path(), "plain", b"x").unwrap(), dir.path().join("plain"));
        assert_eq!(put(dir.path(), "plain", b"x").unwrap(), dir.path().join("plain (2)"));
        assert!(put(&dir.path().join("nowhere"), "a.jpg", b"x").is_err());
    }

    #[test]
    fn what_came_is_saved_as_it_came_and_a_copy_is_whole_size() {
        let b = png();
        assert_eq!(made(&b, None, Kind::Jpeg).unwrap(), b);
        let mut e = Edit::default();
        e.turn_right();
        let copy = made(&b, Some(&e), Kind::Jpeg).unwrap();
        assert_eq!(image::guess_format(&copy).unwrap(), image::ImageFormat::Jpeg);
        let img = retouch::read(&copy).unwrap().img;
        assert_eq!((img.width(), img.height()), (4, 6));
        assert!(made(b"no", Some(&e), Kind::Jpeg).is_err());
    }

    #[test]
    fn what_counts_as_a_picture() {
        assert!(is_photo("image/heic", "a.heic") && is_photo("application/octet-stream", "IMG_1.JPG"));
        assert!(!is_photo("image/svg+xml", "a.svg") && !is_photo("application/octet-stream", "a.exe") && !is_photo("application/pdf", "a.jpg"));
        assert!(cannot("IMG_1.HEIC").starts_with("Tubcal can't show HEIC pictures."));
        assert_eq!(ratio_of("4:3"), Some(4.0 / 3.0));
        assert_eq!(ratio_of("free"), None);
        assert_eq!(line("Anna", Some((40, 30)), 1200, "1 of 2"), "Anna · 40 × 30 · 1 KB · 1 of 2");
    }
}
