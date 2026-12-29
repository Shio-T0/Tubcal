//! Your own films: the video files in the folders you named in Settings → Films,
//! each matched to its film on Wikipedia by the title and year in its name.
//!
//! The folders are walked off the interface thread, four levels down at most,
//! leaving out hidden folders and anything too small to be a film (samples,
//! extras). A file keeps its match for as long as it's there unchanged; a
//! file Wikipedia couldn't place is asked about again only when it changes.

use super::shape::{is_film_file, name_of_file};
use super::store::{self, Local};
use std::path::{Path, PathBuf};

/// Smaller than this, it's a sample or an extra.
const SMALLEST: u64 = 150 * 1024 * 1024;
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
        } else if meta.is_file() && is_film_file(&name) && meta.len() >= SMALLEST && !name.to_ascii_lowercase().contains("sample") {
            let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            out.push((e.path(), meta.len(), mtime));
        }
    }
}

/// Look through the folders: what's there now, with what was known of each
/// file kept. Then ask Wikipedia about the new ones. Off the interface thread.
/// Returns how many films it found, and how many it couldn't place.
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

/// Keep these as your files, and ask Wikipedia about the new ones.
pub fn settle(found: Vec<Seen>) -> (usize, usize) {
    let old: Vec<Local> = store::read(|d| d.files.clone());
    let mut files: Vec<Local> = found
        .into_iter()
        .map(|Seen { path, name, folder, size, mtime }| {
            if let Some(o) = old.iter().find(|o| o.path == path && o.size == size && o.mtime == mtime) {
                return o.clone();
            }
            let (mut title, mut year) = name_of_file(&name);
            // "Film (1960)/movie.mkv": the folder's name says more
            if year == 0 {
                let (t, y) = name_of_file(&format!("{folder}.mkv"));
                if y > 0 {
                    title = t;
                    year = y;
                }
            }
            Local { path, size, mtime, title, year, id: 0, unknown: false }
        })
        .collect();
    files.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    store::change(|d| d.files = files.clone());
    let mut placed = Vec::new();
    for f in files.iter_mut().filter(|f| f.id == 0 && !f.unknown) {
        match super::lookup::place(&f.title, f.year) {
            Ok(Some(film)) => {
                f.id = film.id;
                placed.push(film);
            }
            Ok(None) => f.unknown = true,
            Err(_) => {}
        }
    }
    store::change(|d| d.files = files.clone());
    // what's known of each, for the lists while nothing else is
    for film in placed {
        if store::brief(film.id).is_none() {
            store::remember(
                film.id,
                store::Brief { title: film.title.clone(), year: film.year.clone(), poster: film.poster.clone(), wiki: film.wiki.clone(), director: film.maker.clone(), ..Default::default() },
            );
        }
    }
    let unknown = files.iter().filter(|f| f.id == 0).count();
    (files.len(), unknown)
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

/// The files that are this film, biggest first (the best copy, usually).
pub fn files_for(id: i64) -> Vec<Local> {
    // Files are indexed by Wikidata id. For a catalogue entry use both
    // parts of the filename, so a remake doesn't pick up an older film.
    let catalogue = (id < 0).then(|| super::known_or_brief(id));
    let matches = |f: &&Local| match &catalogue {
        Some(movie) => f.year > 0 && movie.year.parse::<i32>() == Ok(f.year) && super::shape::same_title(&f.title, &movie.title),
        None => f.id == id,
    };
    let mut v: Vec<Local> = store::read(|d| d.files.iter().filter(matches).cloned().collect());
    // on the phone a file's path is an address Android gives, and Kotlin looks whether it's there
    v.retain(|f| f.path.starts_with("content:") || Path::new(&f.path).exists());
    v.sort_by(|a, b| b.size.cmp(&a.size));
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

/// How a file is described: "MKV · 8.4 GB".
pub fn file_words(f: &Local) -> String {
    let ext = Path::new(&f.path).extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
    let gb = f.size as f64 / 1e9;
    if gb >= 1.0 { format!("{ext} · {gb:.1} GB") } else { format!("{ext} · {} MB", (f.size as f64 / 1e6).round()) }
}
