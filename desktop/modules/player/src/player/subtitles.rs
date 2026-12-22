//! Film tracks discovered by mpv, beside a file, or delivered with a stream.
//! The menu has stable positions even when a pending caption is added later.
use super::*;
use std::path::Path;
use tubcal_core::backend::MovieSubtitle;

pub(super) const OPEN_FILE: &str = "open-file";

#[derive(Default)]
pub(super) struct FilmSubs {
    tracks: Vec<Track>,
    files: Vec<String>,
    request: u64,
}

impl FilmSubs {
    // Off and opening a file also invalidate any pending network selection.
    fn choose(&mut self, key: &str) -> (u64, Option<(usize, Track)>) {
        self.request += 1;
        let track = key.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| self.tracks.get(i).cloned().map(|track| (i, track)));
        (self.request, track)
    }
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
    machine: bool,
}

fn clean(s: &str) -> String {
    s.trim().chars().filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(72).collect()
}

fn language(s: &str) -> String {
    let code = s.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    match code.as_str() {
        "english" | "eng" => "en",
        "portuguese" | "português" | "por" => "pt",
        "spanish" | "spa" => "es",
        "french" | "fre" | "fra" => "fr",
        "german" | "ger" | "deu" => "de",
        "japanese" | "jpn" => "ja",
        "italian" | "ita" => "it",
        "chinese" | "chi" | "zho" => "zh",
        "korean" | "kor" => "ko",
        "russian" | "rus" => "ru",
        "und" | "unknown" => "",
        _ => return code,
    }
    .into()
}

impl Track {
    fn new(source: Source, name: &str, lang: &str) -> Self {
        let lang = clean(lang);
        let label = if name.trim().is_empty() { lang.clone() } else { clean(name) };
        let lang = language(&lang);
        Self { source, label, lang, default: false, machine: false }
    }

    fn automatic(&self) -> bool {
        !self.machine && !matches!(&self.source, Source::Pending(s) if s.remote())
    }
}

fn initial(tracks: &[Track], style: &Value, keep: Option<String>) -> String {
    if let Some(key) = keep {
        return key;
    }
    if !style.b("show") {
        return String::new();
    }
    let lang = language(style.s("lang"));
    tracks
        .iter()
        .position(|t| t.automatic() && !lang.is_empty() && t.lang == lang)
        .or_else(|| tracks.iter().position(|t| t.automatic() && t.default))
        .or_else(|| tracks.iter().position(Track::automatic))
        .map(|i| (i + 1).to_string())
        .unwrap_or_default()
}

fn count(m: &Mpv) -> usize {
    m.get_str("track-list/count").and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn read_track(m: &Mpv, index: usize) -> Option<Track> {
    let prop = |field: &str| m.get_str(&format!("track-list/{index}/{field}")).unwrap_or_default();
    if prop("type") != "sub" {
        return None;
    }
    let id = prop("id").parse::<u32>().ok()?;
    let mut track = Track::new(Source::Loaded(id), &prop("title"), &prop("lang"));
    track.default = prop("default") == "yes";
    if track.label.is_empty() {
        track.label = format!("Subtitle {id}");
    }
    Some(track)
}

// mpv's subtitle IDs are independent of both track-list positions and menu
// positions. Only advertise a file if mpv actually appended a new track.
fn add(m: &Mpv, url: &str, title: &str, lang: &str) -> Option<Track> {
    let n = count(m);
    m.command(&["sub-add", url, "auto", title, lang]).ok()?;
    (n..count(m)).find_map(|i| read_track(m, i))
}

fn add_file(m: &Mpv, path: &str) -> Option<Track> {
    let name = Path::new(path).file_name()?.to_str()?;
    add(m, path, &clean(name), "")
}

fn choices(tracks: &[Track]) -> Vec<Choice> {
    let mut options = vec![Choice { label: "Off".into(), ..Default::default() }];
    for (i, track) in tracks.iter().enumerate() {
        let note = if matches!(&track.source, Source::Pending(s) if s.remote()) { "Online".into() } else { track.lang.to_uppercase() };
        let label = if track.label.is_empty() { format!("Subtitle {}", i + 1) } else { track.label.clone() };
        options.push(Choice { key: (i + 1).to_string().into(), label: label.into(), note: note.into(), ..Default::default() });
    }
    options.push(Choice { key: OPEN_FILE.into(), label: "Load subtitle file…".into(), ..Default::default() });
    options
}

fn refresh() {
    let options = S.with(|s| s.borrow().playing.as_ref().map(|pl| choices(&pl.film_subs.tracks)));
    if let Some(options) = options {
        p().set_subtitles(ModelRc::new(VecModel::from(options)));
    }
}

pub(super) fn after_load(m: &Mpv, item: &Value) {
    let (keep, captions, files) = S.with(|s| {
        let mut s = s.borrow_mut();
        let keep = s.keep_sub.take();
        let pl = s.playing.as_ref().unwrap();
        (keep, pl.transfer.as_ref().map(MoviePlayback::subtitles).unwrap_or_default(), pl.film_subs.files.clone())
    });
    let mut tracks: Vec<_> = (0..count(m).min(512)).filter_map(|i| read_track(m, i)).collect();
    for sub in item.at("extra").list("subs") {
        if let Some(mut track) = add(m, sub.s("url"), sub.s("label"), sub.s("lang")) {
            track.machine = sub.b("machine");
            tracks.push(track);
        }
    }
    for caption in captions {
        tracks.push(Track::new(Source::Pending(caption.clone()), &caption.label, &caption.lang));
    }
    tracks.extend(files.iter().filter_map(|path| add_file(m, path)));
    let style = crate::settings::subtitle_style(store::settings().at("subtitle_style"));
    let key = initial(&tracks, &style, keep);
    S.with(|s| s.borrow_mut().playing.as_mut().unwrap().film_subs.tracks = tracks);
    apply_sub_style(&style);
    refresh();
    p().set_subtitle("".into());
    pick(m, &key);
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
    } else {
        toast::bad("Could not switch subtitles.");
    }
}

pub(super) fn pick(m: &Mpv, key: &str) {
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
                    let loaded = text.and_then(|s| add(m, &format!("memory://{s}"), &track.label, &track.lang));
                    let Some(Track { source: Source::Loaded(id), .. }) = loaded else {
                        toast::bad("Could not load these subtitles. Try another track or load a file.");
                        return;
                    };
                    S.with(|s| s.borrow_mut().playing.as_mut().unwrap().film_subs.tracks[index].source = Source::Loaded(id));
                    refresh();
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
                subs.tracks.len().to_string()
            });
            refresh();
            select(m, &key, &id.to_string());
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_invalidates_a_previous_selection() {
        let mut subs = FilmSubs::default();
        subs.tracks.push(Track::new(Source::Loaded(9), "English", "en"));
        let (pending, first) = subs.choose("1");
        assert!(matches!(first, Some((0, Track { source: Source::Loaded(9), .. }))));
        let (_, off) = subs.choose("");
        assert!(off.is_none());
        assert_ne!(subs.request, pending);
    }

    #[test]
    fn track_priority_and_manual_off() {
        let mut machine = Track::new(Source::Loaded(3), "Automatic", "en");
        machine.machine = true;
        let mut en = Track::new(Source::Loaded(5), "English", "eng");
        en.default = true;
        let pt = Track::new(Source::Loaded(7), "Português", "por");
        let tracks = [machine, en, pt];
        let style = json!({"show": true, "lang":"pt-BR"});
        assert_eq!(initial(&tracks, &style, None), "3");
        assert_eq!(initial(&tracks, &json!({"show":true,"lang":"en"}), None), "2");
        assert_eq!(initial(&tracks, &style, Some("".into())), "");
        assert_eq!(initial(&tracks, &json!({"show":false}), None), "");
        assert_eq!(initial(&tracks[..1], &style, None), "");
        let menu = choices(&tracks);
        assert!(menu[0].key.is_empty());
        assert_eq!(menu[3].label, "Português");
        assert_eq!(menu.last().unwrap().key, OPEN_FILE);
        assert_eq!(choices(&[]).len(), 2);
    }

    #[test]
    #[ignore = "requires ffmpeg and libmpv"]
    fn mpv_detects_embedded_file_and_stream_captions() {
        let dir = std::env::temp_dir().join(format!("tubcal-cc-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        struct Temp(std::path::PathBuf);
        impl Drop for Temp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _dir = Temp(dir.clone());
        let film = dir.join("test.mkv");
        let sub = dir.join("test.srt");
        std::fs::write(&sub, "1\n00:00:00,000 --> 00:00:04,000\nEmbedded caption\n").unwrap();
        let status = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "color=size=160x90:rate=5:duration=5", "-i"])
            .arg(&sub)
            .args(["-c:v", "mpeg4", "-c:s", "srt", "-metadata:s:s:0", "language=eng"])
            .arg(&film)
            .status()
            .unwrap();
        assert!(status.success());
        let m = Mpv::new().unwrap();
        m.set_str("vo", "null").unwrap();
        m.set_str("ao", "null").unwrap();
        m.set_flag("access-references", false).unwrap();
        m.set_str("sid", "no").unwrap();
        m.set_flag("pause", true).unwrap();
        m.load(film.to_str().unwrap()).unwrap();
        let wait_until = Instant::now() + Duration::from_secs(8);
        while !matches!(m.wait(0.1), Some(Event::FileLoaded)) {
            assert!(Instant::now() < wait_until, "mpv did not load the generated film");
        }
        let embedded: Vec<_> = (0..count(&m)).filter_map(|i| read_track(&m, i)).collect();
        assert_eq!(embedded.len(), 1);
        assert_eq!(embedded[0].lang, "en");
        let local = add_file(&m, sub.to_str().unwrap()).unwrap();
        let extra = add(&m, "memory://1\n00:00:00,000 --> 00:00:04,000\nSelected caption\n", "Português", "pt").unwrap();
        let Source::Loaded(id) = extra.source else { panic!() };
        assert!(!matches!(local.source, Source::Loaded(i) if i == id));
        assert_eq!(extra.lang, "pt");
        m.set_str("sid", &id.to_string()).unwrap();
        m.set_flag("pause", false).unwrap();
        while !m.get_str("sub-text").is_some_and(|s| s.contains("Selected caption")) {
            assert!(Instant::now() < wait_until, "mpv did not display the selected caption");
            m.wait(0.05);
        }
        m.set_str("sid", "no").unwrap();
        assert_eq!(m.get_str("sid").as_deref(), Some("no"));
    }
}
