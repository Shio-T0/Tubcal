//! Your own films: the video files in the folders you named in Settings → Films,
//! each matched to its film on TMDB by the title and year in its name.
//!
//! The folders are walked off the interface thread, four levels down at most,
//! leaving out hidden folders and anything too small to be a film (samples,
//! extras). A file keeps its match for as long as it's there unchanged; a
//! file TMDB couldn't place is asked about again only when it changes.

use super::shape::{is_film_file, name_of_file};
use super::store::{self, Local};
use super::tmdb;
use crate::api::Get;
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
/// file kept. Then ask TMDB about the new ones. Off the interface thread.
/// Returns how many films it found, and how many it couldn't place.
pub fn scan() -> (usize, usize) {
    let folders = store::read(|d| d.folders.clone());
    let mut found = Vec::new();
    for f in &folders {
        let p = expand(f);
        walk(&p, DEPTH, &mut found);
    }
    let old: Vec<Local> = store::read(|d| d.files.clone());
    let mut files: Vec<Local> = found
        .into_iter()
        .map(|(path, size, mtime)| {
            let path_s = path.to_string_lossy().to_string();
            if let Some(o) = old.iter().find(|o| o.path == path_s && o.size == size && o.mtime == mtime) {
                return o.clone();
            }
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let (mut title, mut year) = name_of_file(&name);
            // "Film (1960)/movie.mkv": the folder's name says more
            if year == 0 {
                if let Some(parent) = path.parent().and_then(|p| p.file_name()) {
                    let (t, y) = name_of_file(&format!("{}.mkv", parent.to_string_lossy()));
                    if y > 0 {
                        title = t;
                        year = y;
                    }
                }
            }
            Local { path: path_s, size, mtime, title, year, id: 0, unknown: false }
        })
        .collect();
    files.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    store::change(|d| d.files = files.clone());
    if tmdb::has_key() {
        for f in files.iter_mut().filter(|f| f.id == 0 && !f.unknown) {
            match place(&f.title, f.year) {
                Ok(Some(id)) => f.id = id,
                Ok(None) => f.unknown = true,
                Err(_) => {}
            }
        }
        store::change(|d| d.files = files.clone());
    }
    let unknown = files.iter().filter(|f| f.id == 0).count();
    (files.len(), unknown)
}

/// The film on TMDB a title and year name.
fn place(title: &str, year: i32) -> Result<Option<i64>, String> {
    if title.is_empty() {
        return Ok(None);
    }
    let y = if year > 0 { year.to_string() } else { String::new() };
    let v = tmdb::get("/search/movie", &[("query", title), ("year", &y), ("include_adult", "false")], tmdb::MONTH)?;
    let mut films = super::shape::films(&v);
    if films.is_empty() && year > 0 {
        // the file's year may be a year off TMDB's
        let v = tmdb::get("/search/movie", &[("query", title), ("include_adult", "false")], tmdb::MONTH)?;
        films = super::shape::films(&v).into_iter().filter(|f| f.year.parse::<i32>().is_ok_and(|fy| (fy - year).abs() <= 1)).collect();
    }
    Ok(films.first().map(|f| f.id))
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
    let mut v: Vec<Local> = store::read(|d| d.files.iter().filter(|f| f.id == id).cloned().collect());
    v.retain(|f| Path::new(&f.path).exists());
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

/// A film TMDB knows of, for the briefs: what a details answer says.
pub fn brief_of(v: &serde_json::Value) -> store::Brief {
    let d = super::shape::details(v);
    store::Brief {
        title: if d.film.title.is_empty() { v.s("title").to_string() } else { d.film.title.clone() },
        year: d.film.year.clone(),
        poster: d.film.poster.clone(),
        still: d.film.still.clone(),
        runtime: d.runtime,
        director: super::shape::directors(&d.crew),
        genres: d.genres.iter().map(|g| g.1.clone()).collect(),
    }
}
