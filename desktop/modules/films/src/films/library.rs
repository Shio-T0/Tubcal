//! Your own films and series: the video files in the folders you named in
//! Settings, each matched to its title by its name: a title and a year, or a
//! series with "S01E02".
//!
//! The folders are walked off the interface thread, four levels down at most,
//! leaving out hidden folders and anything too small to be a film (samples,
//! extras). A file keeps its match for as long as it's there unchanged; one your
//! add-ons couldn't place is asked about again only when it changes.

use super::meta::{Kind, Title};
use super::shape::{episode_of_file, is_film_file, name_of_file, same_title};
use super::{addons, ways};
use super::store::{self, Local};
use std::path::{Path, PathBuf};

/// Smaller than this, it's a sample or an extra. An episode can be short.
const SMALLEST: u64 = 150 * 1024 * 1024;
const SMALLEST_EPISODE: u64 = 40 * 1024 * 1024;
const DEPTH: usize = 4;

fn walk(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, u64, i64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if depth > 0 && !name.eq_ignore_ascii_case("sample") && !name.eq_ignore_ascii_case("extras") && !name.eq_ignore_ascii_case("featurettes") {
                walk(&e.path(), depth - 1, out);
            }
        } else if meta.is_file() && is_film_file(&name) && meta.len() >= smallest(&name) && !name.to_ascii_lowercase().contains("sample") {
            let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            out.push((e.path(), meta.len(), mtime));
        }
    }
}

fn smallest(name: &str) -> u64 {
    if episode_of_file(name).is_some() { SMALLEST_EPISODE } else { SMALLEST }
}

/// Look through the folders: what's there now, with what was known of each file
/// kept. Then ask about the new ones. Off the interface thread. Returns how many
/// it found, and how many it couldn't place.
pub fn scan() -> (usize, usize) {
    let folders = store::read(|d| d.folders.clone());
    let mut found = Vec::new();
    for f in &folders {
        let p = expand(f);
        walk(&p, DEPTH, &mut found);
    }
    settle(
        found
            .into_iter()
            .map(|(path, size, mtime)| {
                let named = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                Seen { path: path.to_string_lossy().to_string(), name: named(path.file_name()), folder: named(path.parent().and_then(|p| p.file_name())), size, mtime }
            })
            .collect(),
    )
}

/// A film file that's there: where, and what it and its folder are called.
pub struct Seen {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub size: u64,
    pub mtime: i64,
}

/// What a file's name and its folder's say it is.
fn named(path: &str, name: &str, folder: &str) -> Local {
    if let Some((title, season, episode)) = episode_of_file(name) {
        // "Twin Peaks/Season 1/S01E02.mkv": the show's own folder says which
        let title = if title.is_empty() {
            let season_folder = folder.to_lowercase().starts_with("season") || folder.to_lowercase().trim_start_matches('s').parse::<i64>().is_ok();
            let from = if season_folder { Path::new(path).ancestors().nth(2).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default() } else { folder.to_string() };
            name_of_file(&format!("{from}.mkv")).0
        } else {
            title
        };
        return Local { title, season, episode, ..Default::default() };
    }
    let (mut title, mut year) = name_of_file(name);
    // "Film (1960)/movie.mkv": the folder's name says more
    if year == 0
        && let (t, y @ 1..) = name_of_file(&format!("{folder}.mkv"))
    {
        (title, year) = (t, y);
    }
    Local { title, year, ..Default::default() }
}

/// The title a file is of, among those a search found: the same name, and the
/// year near enough when the file says one.
fn placed(found: &[Title], f: &Local) -> Option<Title> {
    let kind = if f.episode > 0 { Kind::Series } else { Kind::Movie };
    let mut same: Vec<&Title> = found.iter().filter(|t| t.kind == kind && same_title(&t.name, &f.title)).collect();
    if f.year > 0 && kind == Kind::Movie {
        let off = |t: &Title| t.year.get(..4).and_then(|y| y.parse::<i32>().ok()).map_or(99, |y| (y - f.year).abs());
        same.retain(|t| off(t) <= 1);
        same.sort_by_key(|t| off(t));
    }
    same.first().map(|t| (*t).clone())
}

/// What plays, for a file whose title is known: a series' episode has to be there.
fn plays(t: &Title, f: &Local) -> Result<Option<String>, String> {
    if t.kind == Kind::Movie {
        return Ok(Some(t.key()));
    }
    let whole = addons::title(&t.key())?;
    Ok(whole.episodes.iter().find(|e| (e.season, e.number) == (f.season, f.episode)).map(|e| store::episode_key(&t.key(), &e.id)))
}

/// Keep these as your files, and ask about the new ones.
pub fn settle(found: Vec<Seen>) -> (usize, usize) {
    let old: Vec<Local> = store::read(|d| d.files.clone());
    let mut files: Vec<Local> = found
        .into_iter()
        .map(|Seen { path, name, folder, size, mtime }| match old.iter().find(|o| o.path == path && o.size == size && o.mtime == mtime) {
            Some(o) if !o.plays.is_empty() || o.unknown => o.clone(),
            _ => {
                let named = named(&path, &name, &folder);
                Local { path, size, mtime, ..named }
            },
        })
        .collect();
    files.sort_by_cached_key(|f| (f.title.to_lowercase(), f.season, f.episode));
    store::change(|d| d.files.clone_from(&files));
    // a series' episodes are all found with one question
    let mut asked: std::collections::HashMap<(String, i32, bool), Result<Vec<Title>, String>> = Default::default();
    for f in files.iter_mut().filter(|f| f.plays.is_empty() && !f.unknown && !f.title.is_empty()) {
        let answer = asked.entry((f.title.to_lowercase(), f.year, f.episode > 0)).or_insert_with(|| addons::search(&f.title));
        // nobody answered: it's asked again next time
        let Ok(found) = answer else { continue };
        match placed(found, f).map(|t| (plays(&t, f), t)) {
            Some((Ok(Some(plays)), t)) => {
                f.plays = plays;
                ways::remember(&t);
            }
            Some((Err(_), _)) => {}
            _ => f.unknown = true,
        }
    }
    store::change(|d| d.files.clone_from(&files));
    (files.len(), files.iter().filter(|f| f.plays.is_empty()).count())
}

/// "~/Films" → the home folder's Films.
pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if let Some(rest) = p.strip_prefix("~/") {
        return crate::local::home().join(rest);
    }
    if p == "~" {
        return crate::local::home();
    }
    PathBuf::from(p)
}

/// The files that are this film or episode, the biggest first (the best copy, usually).
pub fn files_for(plays: &str) -> Vec<Local> {
    let mut v: Vec<Local> = store::read(|d| d.files.iter().filter(|f| f.plays == plays).cloned().collect());
    // on the phone a file's path is an address Android gives, and Kotlin looks whether it's there
    v.retain(|f| f.path.starts_with("content:") || Path::new(&f.path).exists());
    v.sort_by_key(|f| std::cmp::Reverse(f.size));
    v
}

/// Subtitles beside a film file: "Film.srt", "Film.en.srt", "Subs/…".
pub fn subtitles_beside(path: &str) -> Vec<(String, String)> {
    let p = Path::new(path);
    let Some(dir) = p.parent() else { return Vec::new() };
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = Vec::new();
    let mut look = |d: &Path, any: bool| {
        if let Ok(entries) = std::fs::read_dir(d) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let lower = name.to_lowercase();
                if (lower.ends_with(".srt") || lower.ends_with(".vtt") || lower.ends_with(".ass")) && (any || lower.starts_with(&stem)) {
                    out.push((e.path().to_string_lossy().to_string(), name));
                }
            }
        }
    };
    look(dir, false);
    for sub in ["Subs", "subs", "Subtitles", "subtitles"] {
        look(&dir.join(sub), true);
    }
    out
}

/// How a file is described: "MKV, 8.4 GB".
pub fn file_words(f: &Local) -> String {
    let ext = Path::new(&f.path).extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    let size = if f.size >= 1_000_000_000 { format!("{:.1} GB", f.size as f64 / 1e9) } else { format!("{} MB", f.size / 1_000_000) };
    if ext.is_empty() { size } else { format!("{ext}, {size}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_by_itself_or_its_folder() {
        let n = |path: &str| {
            let p = Path::new(path);
            let f = named(path, p.file_name().unwrap().to_str().unwrap(), p.parent().unwrap().file_name().unwrap().to_str().unwrap());
            (f.title, f.year, f.season, f.episode)
        };
        assert_eq!(n("/films/Detour (1945)/movie.mkv"), ("Detour".into(), 1945, 0, 0));
        assert_eq!(n("/films/Detour.1945.mkv"), ("Detour".into(), 1945, 0, 0));
        assert_eq!(n("/tv/Twin Peaks/Season 1/S01E02.mkv"), ("Twin Peaks".into(), 0, 1, 2));
        assert_eq!(n("/tv/Twin Peaks (1990)/S01E02.mkv"), ("Twin Peaks".into(), 0, 1, 2));
        assert_eq!(n("/tv/Any/Twin.Peaks.S02E01.mkv"), ("Twin Peaks".into(), 0, 2, 1));
    }

    #[test]
    fn a_remake_is_another_film() {
        let t = |name: &str, year: &str, kind| Title { id: format!("tt{year}000"), name: name.into(), year: year.into(), kind, ..Default::default() };
        let found = [t("The Thing", "2011", Kind::Movie), t("The Thing", "1982", Kind::Movie), t("The Thing", "1982", Kind::Series)];
        let f = |year, episode| Local { title: "Thing".into(), year, episode, ..Default::default() };
        assert_eq!(placed(&found, &f(1982, 0)).unwrap().id, "tt1982000");
        assert_eq!(placed(&found, &f(0, 0)).unwrap().id, "tt2011000");
        assert_eq!(placed(&found, &f(0, 3)).unwrap().kind, Kind::Series);
        assert!(placed(&found, &f(1951, 0)).is_none());
    }
}
