//! The subtitles of a film or an episode of a series: tracks in the video, files
//! beside it, what came with a stream, and what your add-ons have. Each says
//! where it's from, and the player's column lists them by that. One that has to be
//! fetched is fetched when it's chosen.
//! Their places in the list never change, so a choice stays good when more arrive.
use super::*;
use crate::{Choosing, WayLine};
use std::path::Path;
use tubcal_core::backend::MovieSubtitle;

/// In the menu beside the names of the tracks.
pub(super) const OPEN_FILE: &str = "open-file";
pub(super) const ALL: &str = "all";
const IN_VIDEO: &str = "In the video";
const YOUR_FILES: &str = "Your files";
/// How many of one place are listed before "Show more".
const SHOWN: usize = 10;

#[derive(Default)]
pub(super) struct FilmSubs {
    tracks: Vec<Track>,
    files: Vec<String>,
    request: u64,
    /// Tubcal chose what's shown now, and not in your language: better may come.
    unsettled: bool,
    /// The place that's open in the column (None: the chosen one's).
    open: Option<String>,
    all: bool,
    delay: f64,
}

impl FilmSubs {
    // Off and opening a file also invalidate any pending network selection.
    fn choose(&mut self, key: &str) -> (u64, Option<(usize, Track)>) {
        self.request += 1;
        let track = key.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| self.tracks.get(i).cloned().map(|track| (i, track)));
        (self.request, track)
    }
}

/// What you chose yourself, for the next episode too.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wish {
    title: String,
    /// "" for none.
    lang: String,
    from: String,
}

#[derive(Clone)]
enum Source {
    Loaded(u32),
    Pending(MovieSubtitle),
}

#[derive(Clone)]
struct Track {
    source: Source,
    label: String,
    lang: String,
    default: bool,
    from: String,
}

fn clean(s: &str) -> String {
    s.trim().chars().filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(72).collect()
}

const LANGUAGES: [(&str, &str, &[&str]); 24] = [
    ("en", "English", &["eng"]),
    ("pt", "Portuguese", &["por", "pob", "português"]),
    ("es", "Spanish", &["spa", "spl", "español"]),
    ("fr", "French", &["fre", "fra", "français"]),
    ("de", "German", &["ger", "deu", "deutsch"]),
    ("it", "Italian", &["ita", "italiano"]),
    ("ja", "Japanese", &["jpn", "日本語"]),
    ("ko", "Korean", &["kor"]),
    ("zh", "Chinese", &["chi", "zho", "zht"]),
    ("ru", "Russian", &["rus"]),
    ("uk", "Ukrainian", &["ukr"]),
    ("pl", "Polish", &["pol"]),
    ("nl", "Dutch", &["dut", "nld"]),
    ("sv", "Swedish", &["swe"]),
    ("no", "Norwegian", &["nor", "nob"]),
    ("da", "Danish", &["dan"]),
    ("fi", "Finnish", &["fin"]),
    ("cs", "Czech", &["cze", "ces"]),
    ("hu", "Hungarian", &["hun"]),
    ("ro", "Romanian", &["rum", "ron"]),
    ("el", "Greek", &["gre", "ell"]),
    ("tr", "Turkish", &["tur"]),
    ("ar", "Arabic", &["ara"]),
    ("he", "Hebrew", &["heb"]),
];

fn language(s: &str) -> String {
    let code = s.trim().split(['-', '_']).next().unwrap_or("").to_lowercase();
    if matches!(code.as_str(), "und" | "unknown" | "c" | "posix") {
        return String::new();
    }
    LANGUAGES.iter().find(|(two, name, others)| code == *two || code == name.to_lowercase() || others.contains(&code.as_str())).map(|x| x.0.to_string()).unwrap_or(code)
}

fn name_of(lang: &str) -> &str {
    LANGUAGES.iter().find(|x| x.0 == lang).map_or(lang, |x| x.1)
}

impl Track {
    fn new(source: Source, name: &str, lang: &str, from: &str) -> Self {
        let code = language(&clean(lang));
        let (name, language) = (clean(name), name_of(&code));
        // "English", "Portuguese: forced", and the track's own words when they say it all
        let label = if name.is_empty() || name.eq_ignore_ascii_case(&code) || name.eq_ignore_ascii_case(lang.trim()) {
            language.to_string()
        } else if code.is_empty() || language == code || name.to_lowercase().contains(&language.to_lowercase()) {
            name
        } else {
            format!("{language}: {name}")
        };
        Self { source, label, lang: code, default: false, from: if from.is_empty() { "The stream".into() } else { from.into() } }
    }

    fn ready(&self) -> bool {
        !matches!(&self.source, Source::Pending(s) if s.remote())
    }
}

/// The languages to look for, the first most of all: the one chosen in Settings,
/// else this computer's.
fn yours(style: &Value) -> Vec<String> {
    let chosen = language(style.s("lang"));
    let own = std::env::var("LC_ALL").or_else(|_| std::env::var("LC_MESSAGES")).or_else(|_| std::env::var("LANG")).unwrap_or_default();
    let own = language(own.split('.').next().unwrap_or_default());
    let known: Vec<String> = [chosen, own].into_iter().filter(|l| !l.is_empty()).collect();
    if known.is_empty() { vec!["en".into()] } else { known }
}

/// What to show without being asked: the key, and whether that settles it.
/// `last`: the add-ons have answered, so nothing better comes.
fn initial(tracks: &[Track], show: bool, yours: &[String], wish: Option<&Wish>, last: bool) -> (String, bool) {
    let key = |i: usize| (i + 1).to_string();
    if let Some(w) = wish {
        if w.lang.is_empty() {
            return (String::new(), true);
        }
        let same = |t: &Track| t.lang == w.lang;
        if let Some(i) = tracks.iter().position(|t| same(t) && t.from == w.from).or_else(|| tracks.iter().position(|t| same(t) && t.ready())) {
            return (key(i), tracks[i].from == w.from);
        }
        return (String::new(), false);
    }
    if !show {
        return (String::new(), true);
    }
    // the first of your languages there are any in, ready ones before those to fetch
    for (n, lang) in yours.iter().enumerate() {
        let mut those = tracks.iter().enumerate().filter(|(_, t)| t.lang == *lang);
        let first = those.clone().find(|(_, t)| t.ready()).or_else(|| those.next().filter(|_| n == 0 || last));
        if let Some((i, _)) = first {
            return (key(i), n == 0);
        }
    }
    let ready = |f: &dyn Fn(&Track) -> bool| tracks.iter().position(|t| t.ready() && f(t));
    (ready(&|t| t.default).or_else(|| ready(&|_| true)).map(key).unwrap_or_default(), yours.is_empty())
}

fn count(m: &Mpv) -> usize {
    m.get_str("track-list/count").and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn read_track(m: &Mpv, index: usize, from: &str) -> Option<Track> {
    let prop = |field: &str| m.get_str(&format!("track-list/{index}/{field}")).unwrap_or_default();
    if prop("type") != "sub" {
        return None;
    }
    let id = prop("id").parse::<u32>().ok()?;
    let mut track = Track::new(Source::Loaded(id), &prop("title"), &prop("lang"), from);
    track.default = prop("default") == "yes";
    if track.label.is_empty() {
        track.label = format!("Subtitle {id}");
    }
    Some(track)
}

// mpv's subtitle IDs are independent of both track-list positions and menu
// positions. Only advertise a file if mpv actually appended a new track.
fn add(m: &Mpv, url: &str, title: &str, lang: &str, from: &str) -> Option<Track> {
    let n = count(m);
    m.command(&["sub-add", url, "auto", title, lang]).ok()?;
    (n..count(m)).find_map(|i| read_track(m, i, from))
}

fn add_file(m: &Mpv, path: &str) -> Option<Track> {
    let name = Path::new(path).file_name()?.to_str()?;
    add(m, path, &clean(name), "", YOUR_FILES)
}

/// The menu under the picture: what's ready and the best of the rest. The column
/// has them all.
fn menu(tracks: &[Track], yours: &[String]) -> Vec<Choice> {
    let mut options = vec![Choice { label: "Off".into(), ..Default::default() }];
    let ready = tracks.iter().enumerate().filter(|(_, t)| t.ready()).take(8);
    let best = tracks.iter().enumerate().filter(|(_, t)| !t.ready() && yours.contains(&t.lang)).take(4);
    options.extend(ready.chain(best).map(|(i, t)| Choice { key: (i + 1).to_string().into(), label: t.label.as_str().into(), ..Default::default() }));
    if options.len() <= tracks.len() {
        options.push(Choice { key: ALL.into(), label: "All subtitles…".into(), ..Default::default() });
    }
    options.push(Choice { key: OPEN_FILE.into(), label: "Load subtitle file…".into(), ..Default::default() });
    options
}

fn style() -> Value {
    crate::settings::subtitle_style(store::settings().at("subtitle_style"))
}

fn column() -> Choosing<'static> {
    tubcal_core::ui().global::<Choosing>()
}

/// The menu and the column, from the tracks there are now.
fn refresh() {
    let chosen = p().get_subtitle();
    let yours = yours(&style());
    let shown = S.with(|s| {
        let s = s.borrow();
        let subs = &s.playing.as_ref()?.film_subs;
        let mut places: Vec<(&str, usize)> = Vec::new();
        for t in &subs.tracks {
            match places.iter_mut().find(|x| x.0 == t.from) {
                Some(x) => x.1 += 1,
                None => places.push((&t.from, 1)),
            }
        }
        let from = chosen.parse::<usize>().ok().and_then(|n| subs.tracks.get(n.wrapping_sub(1))).map(|t| t.from.clone()).unwrap_or_default();
        let open = subs.open.clone().unwrap_or_else(|| if from.is_empty() { places.first().map(|x| x.0.to_string()).unwrap_or_default() } else { from.clone() });
        let sources: Vec<Choice> = places.iter().map(|(k, n)| Choice { key: (*k).into(), label: (*k).into(), note: n.to_string().into(), ..Default::default() }).collect();
        let mut lines: Vec<WayLine> =
            subs.tracks.iter().enumerate().filter(|(_, t)| t.from == open).map(|(i, t)| WayLine { key: (i + 1).to_string().into(), words: t.label.as_str().into(), ..Default::default() }).collect();
        // the chosen one is never behind "Show more"
        let most = if subs.all { lines.len() } else { SHOWN.max(lines.iter().position(|l| l.key == chosen).map_or(0, |i| i + 1)) };
        let more = lines.len().saturating_sub(most);
        lines.truncate(most);
        Some((menu(&subs.tracks, &yours), sources, open, lines, more, from, subs.delay))
    });
    let Some((options, sources, open, lines, more, from, delay)) = shown else { return };
    p().set_subtitles(ModelRc::new(VecModel::from(options)));
    let c = column();
    c.set_sub_sources(ModelRc::new(VecModel::from(sources)));
    c.set_sub_source(open.into());
    c.set_subs(ModelRc::new(VecModel::from(lines)));
    c.set_sub_more(more as i32);
    c.set_sub_from(from.into());
    c.set_sub_delay(delay as f32);
}

fn with<R>(f: impl FnOnce(&mut FilmSubs) -> R) -> Option<R> {
    S.with(|s| s.borrow_mut().playing.as_mut().map(|p| f(&mut p.film_subs)))
}

pub(super) fn init() {
    let c = column();
    c.on_pick_sub_source(|k| {
        with(|s| {
            s.open = Some(k.to_string());
            s.all = false;
        });
        refresh();
    });
    c.on_show_more_subs(|| {
        with(|s| s.all = true);
        refresh();
    });
    c.on_shift_subs(|by| {
        let Some(delay) = with(|s| {
            // to a tenth, or adding tenths ends at 0.30000001
            s.delay = ((s.delay + f64::from(by)) * 10.0).round() / 10.0;
            s.delay
        }) else {
            return;
        };
        if let Some(m) = mpv() {
            let _ = m.set_f64("sub-delay", delay);
        }
        column().set_sub_delay(delay as f32);
    });
}

/// Another item starts: the lists of the one before are gone.
pub(super) fn clear(looking: bool) {
    let c = column();
    c.set_sub_sources(ModelRc::default());
    c.set_subs(ModelRc::default());
    c.set_sub_more(0);
    c.set_sub_from("".into());
    c.set_sub_delay(0.0);
    c.set_sub_looking(looking);
}

pub(super) fn after_load(m: &Mpv, item: &Value) {
    let (keep, captions, files, late) = S.with(|s| {
        let mut s = s.borrow_mut();
        let keep = s.keep_sub.take();
        let pl = s.playing.as_mut().unwrap();
        // what the add-ons answered while the video was still opening
        let late: Vec<Track> = std::mem::take(&mut pl.film_subs.tracks).into_iter().filter(|t| matches!(t.source, Source::Pending(_))).collect();
        (keep, pl.transfer.as_ref().map(MoviePlayback::subtitles).unwrap_or_default(), pl.film_subs.files.clone(), late)
    });
    let mut tracks: Vec<_> = (0..count(m).min(512)).filter_map(|i| read_track(m, i, IN_VIDEO)).collect();
    for sub in item.at("extra").list("subs") {
        tracks.extend(add(m, sub.s("url"), sub.s("label"), sub.s("lang"), sub.s("from")));
    }
    for caption in captions {
        let from = if caption.remote() { item.at("extra").s("whose") } else { "With the video" };
        tracks.push(Track::new(Source::Pending(caption.clone()), &caption.label, &caption.lang, from));
    }
    tracks.extend(files.iter().filter_map(|path| add_file(m, path)));
    tracks.extend(late);
    let style = style();
    let wish = wish_for(item);
    let (key, settled) = match keep {
        Some(key) => (key, true),
        None => initial(&tracks, style.b("show"), &yours(&style), wish.as_ref(), false),
    };
    with(|s| {
        s.tracks = tracks;
        s.unsettled = !settled;
        s.delay = 0.0;
    });
    let _ = m.set_f64("sub-delay", 0.0);
    apply_sub_style(&style);
    p().set_subtitle("".into());
    refresh();
    take(m, &key);
}

fn wish_for(item: &Value) -> Option<Wish> {
    S.with(|s| s.borrow().sub_wish.clone()).filter(|w| !w.title.is_empty() && w.title == item.at("extra").s("key"))
}

/// What the add-ons have for the item that's playing.
pub(super) fn offer(id: &str, subs: Vec<Captions>) {
    if current_id().as_deref() != Some(id) {
        return;
    }
    column().set_sub_looking(false);
    let new: Vec<Track> = subs.iter().filter_map(|c| Some(Track::new(Source::Pending(MovieSubtitle::at(&c.url, &c.label, &c.lang)?), &c.label, &c.lang, &c.from))).collect();
    let item = S.with(|s| s.borrow().playing.as_ref().map(|p| p.item.clone())).unwrap_or_default();
    let loaded = S.with(|s| s.borrow().loaded);
    let style = style();
    let better = with(|s| {
        s.tracks.extend(new);
        if !loaded || !s.unsettled {
            return None;
        }
        s.unsettled = false;
        Some(initial(&s.tracks, style.b("show"), &yours(&style), wish_for(&item).as_ref(), true).0)
    })
    .flatten();
    refresh();
    if let (Some(key), Some(m)) = (better.filter(|k| p().get_subtitle() != k.as_str()), mpv()) {
        take(m, &key);
    }
}

fn current(entry: i64, request: u64) -> bool {
    S.with(|s| {
        let s = s.borrow();
        s.loaded && s.entry == Some(entry) && s.playing.as_ref().is_some_and(|p| p.film_subs.request == request)
    })
}

fn select(m: &Mpv, key: &str, sid: &str) {
    if m.set_str("sid", sid).is_ok() {
        p().set_subtitle(key.into());
        refresh();
    } else {
        toast::bad("Couldn't switch subtitles.");
    }
}

/// You chose one.
pub(super) fn pick(m: &Mpv, key: &str) {
    if key == ALL {
        let pl = p();
        if pl.get_fullscreen() {
            toggle_fullscreen();
        }
        pl.set_tab("subtitles".into());
        pl.set_drawer_open(true);
        return;
    }
    if key != OPEN_FILE {
        S.with(|s| {
            let mut s = s.borrow_mut();
            let wish = s.playing.as_ref().map(|pl| {
                let track = key.parse::<usize>().ok().and_then(|n| pl.film_subs.tracks.get(n.wrapping_sub(1)));
                Wish { title: pl.item.at("extra").s("key").to_string(), lang: track.map(|t| t.lang.clone()).unwrap_or_default(), from: track.map(|t| t.from.clone()).unwrap_or_default() }
            });
            // a file with no language says nothing about the next episode
            s.sub_wish = wish.filter(|w| key.is_empty() || !w.lang.is_empty());
        });
        with(|s| s.unsettled = false);
    }
    take(m, key);
}

fn take(m: &Mpv, key: &str) {
    let Some((entry, request, track)) = S.with(|s| {
        let mut s = s.borrow_mut();
        let entry = s.entry.filter(|_| s.loaded)?;
        let (request, track) = s.playing.as_mut()?.film_subs.choose(key);
        Some((entry, request, track))
    }) else {
        return;
    };
    if key == OPEN_FILE {
        open_file(entry, request);
        return;
    }
    let Some((index, track)) = track else {
        select(m, "", "no");
        return;
    };
    match track.source {
        Source::Loaded(id) => select(m, key, &id.to_string()),
        Source::Pending(caption) => {
            let key = key.to_owned();
            pool::bg(
                move || caption.text().ok(),
                move |text| {
                    if !current(entry, request) {
                        return;
                    }
                    let Some(m) = mpv() else { return };
                    let loaded = text.and_then(|s| add(m, &format!("memory://{s}"), &track.label, &track.lang, &track.from));
                    let Some(Track { source: Source::Loaded(id), .. }) = loaded else {
                        toast::bad("Those subtitles didn't load. Try others, or load a file.");
                        return;
                    };
                    with(|s| s.tracks[index].source = Source::Loaded(id));
                    select(m, &key, &id.to_string());
                },
            );
        }
    }
}

fn open_file(entry: i64, request: u64) {
    const EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa"];
    pool::bg(
        || {
            let path = rfd::FileDialog::new().set_title("Load subtitles").add_filter("Subtitles", EXTENSIONS).pick_file()?;
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            let ok =
                path.is_absolute() && EXTENSIONS.contains(&ext.as_str()) && path.metadata().is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024);
            Some(path.into_os_string().into_string().ok().filter(|_| ok))
        },
        move |result| {
            let Some(path) = result else { return };
            if !current(entry, request) {
                return;
            }
            let Some(path) = path else {
                toast::bad("Choose an SRT, VTT, ASS or SSA file up to 8 MB.");
                return;
            };
            let Some(m) = mpv() else { return };
            let Some(track) = add_file(m, &path) else {
                toast::bad("mpv couldn't read that subtitle file.");
                return;
            };
            let Source::Loaded(id) = track.source else { return };
            let key = S.with(|s| {
                let mut s = s.borrow_mut();
                let subs = &mut s.playing.as_mut().unwrap().film_subs;
                subs.tracks.push(track);
                subs.files.push(path);
                subs.open = None;
                subs.tracks.len().to_string()
            });
            select(m, &key, &id.to_string());
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u32, name: &str, lang: &str) -> Track {
        Track::new(Source::Loaded(id), name, lang, IN_VIDEO)
    }

    fn online(name: &str, lang: &str, from: &str) -> Track {
        Track::new(Source::Pending(MovieSubtitle::at("https://example.org/a.srt", name, lang).unwrap()), name, lang, from)
    }

    #[test]
    fn off_invalidates_a_previous_selection() {
        let mut subs = FilmSubs::default();
        subs.tracks.push(track(9, "English", "en"));
        let (pending, first) = subs.choose("1");
        assert!(matches!(first, Some((0, Track { source: Source::Loaded(9), .. }))));
        let (_, off) = subs.choose("");
        assert!(off.is_none());
        assert_ne!(subs.request, pending);
    }

    #[test]
    fn yours_come_first_and_the_wrong_language_waits() {
        let l = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mut es = track(5, "", "spa");
        es.default = true;
        let mut tracks = vec![es, track(7, "", "por")];
        assert_eq!(initial(&tracks, true, &l(&["pt"]), None, false), ("2".into(), true));
        // nothing in English yet: the video's own, until the add-ons answer
        assert_eq!(initial(&tracks, true, &l(&["en"]), None, false), ("1".into(), false));
        tracks.push(online("English: BluRay", "en", "Any"));
        assert_eq!(initial(&tracks, true, &l(&["en"]), None, false), ("3".into(), true));
        // the second language you read, once there's nothing to wait for
        assert_eq!(initial(&tracks, true, &l(&["de", "en"]), None, false), ("1".into(), false));
        assert_eq!(initial(&tracks, true, &l(&["de", "en"]), None, true), ("3".into(), false));
        assert_eq!(initial(&tracks, false, &l(&["en"]), None, false), (String::new(), true));
    }

    #[test]
    fn what_you_chose_goes_on_with_the_next_episode() {
        let tracks = [track(1, "", "en"), online("English: WEB", "en", "One"), online("English: WEB", "en", "Two")];
        let wish = |lang: &str, from: &str| Some(Wish { title: "series:tt1".into(), lang: lang.into(), from: from.into() });
        assert_eq!(initial(&tracks, true, &[], wish("en", "Two").as_ref(), false), ("3".into(), true));
        assert_eq!(initial(&tracks, true, &[], wish("", "").as_ref(), false), (String::new(), true));
        // that add-on hasn't answered: the same language from the video, for now
        assert_eq!(initial(&tracks[..1], true, &[], wish("en", "Two").as_ref(), false), ("1".into(), false));
    }

    #[test]
    fn a_track_is_called_by_its_language() {
        let name = |n: &str, l: &str| track(1, n, l).label;
        assert_eq!(name("", "eng"), "English");
        assert_eq!(name("SDH", "eng"), "English: SDH");
        assert_eq!(name("English [Forced]", "eng"), "English [Forced]");
        assert_eq!(name("Any words", ""), "Any words");
        // a language without a name here keeps the one it came with
        assert_eq!(name("Croatian", "hr"), "Croatian");
    }

    #[test]
    fn the_menu_is_short_and_leads_to_the_rest() {
        let mut tracks: Vec<Track> = (0..3).map(|i| track(i, "", "en")).collect();
        let keys = |t: &[Track]| menu(t, &["en".into()]).iter().map(|c| c.key.to_string()).collect::<Vec<_>>();
        assert_eq!(keys(&tracks), ["", "1", "2", "3", OPEN_FILE]);
        tracks.extend((0..20).map(|_| online("English", "en", "Any")));
        assert_eq!(keys(&tracks), ["", "1", "2", "3", "4", "5", "6", "7", ALL, OPEN_FILE]);
    }
}
