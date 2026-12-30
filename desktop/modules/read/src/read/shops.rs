//! What Sumidoku reads from, looked after in Tubcal: source lists (the repositories other
//! people keep, by the address you type), the sources in them, folders of your own, and
//! each source's settings and sign-in. Nothing here has a window
//! in it, so the phone uses it too.
//!
//! What a source or a list writes is somebody else's: it's cleaned like the rest
//! (`sumidoku::word`), and one of its links is opened only when it's a web address.

#[cfg(phone)]
use super::sumidoku;
use super::sumidoku::{clean, enc, forget_names, get, is_web, names, tell_it, word};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

// ── what's here ─────────────────────────────────────────────────────────────

/// A source that's installed.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Here {
    pub id: i64,
    pub name: String,
    /// "Version 5 · en", "A folder on this computer".
    pub line: String,
    pub on: bool,
    /// There's a newer version in a list.
    pub newer: bool,
    pub adult: bool,
    /// Files on this device.
    pub local: bool,
}

/// A list of sources somebody keeps.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Shelf {
    pub id: i64,
    pub name: String,
    pub address: String,
    /// "24 sources", or why it couldn't be read.
    pub line: String,
    pub failed: bool,
}

/// A source in one of the lists.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Offer {
    pub list: i64,
    pub key: String,
    pub name: String,
    pub line: String,
    pub adult: bool,
    /// Its id, once it's installed.
    pub id: i64,
}

fn languages(v: &Value) -> String {
    let all = names(v, "languages");
    if all.len() > 3 || all.iter().any(|l| l == "multi") { "Several languages".into() } else { all.iter().map(|l| language(l)).collect::<Vec<_>>().join(", ") }
}

/// A language's name by its code ("pt-BR"), or the code when it isn't one of these.
pub fn language(code: &str) -> String {
    const NAMES: &[(&str, &str)] = &[
        ("ar", "Arabic"), ("bg", "Bulgarian"), ("bn", "Bengali"), ("ca", "Catalan"), ("cs", "Czech"), ("da", "Danish"), ("de", "German"),
        ("el", "Greek"), ("en", "English"), ("es", "Spanish"), ("fa", "Persian"), ("fi", "Finnish"), ("fil", "Filipino"), ("fr", "French"),
        ("he", "Hebrew"), ("hi", "Hindi"), ("hr", "Croatian"), ("hu", "Hungarian"), ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"),
        ("ka", "Georgian"), ("kk", "Kazakh"), ("ko", "Korean"), ("lt", "Lithuanian"), ("mn", "Mongolian"), ("ms", "Malay"), ("my", "Burmese"),
        ("ne", "Nepali"), ("nl", "Dutch"), ("no", "Norwegian"), ("pl", "Polish"), ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"),
        ("sk", "Slovak"), ("sr", "Serbian"), ("sv", "Swedish"), ("ta", "Tamil"), ("th", "Thai"), ("tl", "Tagalog"), ("tr", "Turkish"),
        ("uk", "Ukrainian"), ("ur", "Urdu"), ("vi", "Vietnamese"), ("zh", "Chinese"),
    ];
    if code == "multi" {
        return "Several languages".into();
    }
    let (first, place) = code.split_once(['-', '_']).unwrap_or((code, ""));
    let Some((_, name)) = NAMES.iter().find(|x| x.0.eq_ignore_ascii_case(first)) else { return code.to_string() };
    match place.to_ascii_lowercase().as_str() {
        "" => name.to_string(),
        "br" => format!("{name} (Brazil)"),
        "419" | "la" => format!("{name} (Latin America)"),
        "hans" | "cn" => format!("{name} (simplified)"),
        "hant" | "tw" | "hk" => format!("{name} (traditional)"),
        _ => format!("{name} ({place})"),
    }
}

/// 2: what's for adults is most of what it has.
fn is_adult(v: &Value) -> bool {
    v["contentRating"].as_i64() == Some(2)
}

fn about(first: String, v: &Value) -> String {
    [first, languages(v), if is_adult(v) { "Adult".into() } else { String::new() }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn installed() -> Result<Vec<Here>, String> {
    Ok(here_of(&get("/sources")?))
}

fn here_of(v: &Value) -> Vec<Here> {
    let one = |s: &Value| {
        let line = match s["kind"].as_str() {
            Some("local") => "Your own files".to_string(),
            _ => about(format!("Version {}", s["version"].as_i64().unwrap_or(0)), s),
        };
        Some(Here { id: s["id"].as_i64()?, name: word(s, "name", 60), line, on: s["enabled"].as_bool() != Some(false), newer: s["updateVersion"].is_i64(), adult: is_adult(s), local: s["kind"] == "local" })
    };
    let mut all: Vec<Here> = v.as_array().into_iter().flatten().filter_map(one).collect();
    all.sort_by_key(|s| s.name.to_lowercase());
    all
}

pub fn lists() -> Result<Vec<Shelf>, String> {
    Ok(lists_of(&get("/source-repos")?))
}

fn lists_of(v: &Value) -> Vec<Shelf> {
    let one = |l: &Value| {
        let address = word(l, "url", 300);
        let name = word(l, "name", 80);
        let failed = l["fetchError"].as_str().is_some_and(|e| !e.is_empty());
        let n = l["sourceCount"].as_u64().unwrap_or(0) as usize;
        let line = if failed { "It couldn't be read the last time.".to_string() } else { crate::fmt::plural_of(n, "source", "sources") };
        Some(Shelf { id: l["id"].as_i64()?, name: if name.is_empty() { address.clone() } else { name }, address, line, failed })
    };
    v.as_array().into_iter().flatten().filter_map(one).collect()
}

/// What the lists have, by name. `lang` is a language's code, or "" for all.
pub fn offers(q: &str, lang: &str) -> Result<Vec<Offer>, String> {
    Ok(offers_of(&get(&format!("/source-repos/sources?query={}&lang={}", enc(q.trim()), enc(lang)))?))
}

fn offers_of(v: &Value) -> Vec<Offer> {
    let one = |o: &Value| Some(Offer { list: o["repoId"].as_i64()?, key: o["key"].as_str()?.to_string(), name: word(o, "name", 60), line: about(String::new(), o), adult: is_adult(o), id: o["installedId"].as_i64().unwrap_or(0) });
    let mut all: Vec<Offer> = v.as_array().into_iter().flatten().filter_map(one).collect();
    all.sort_by_key(|s| s.name.to_lowercase());
    all
}

pub struct Language {
    pub code: String,
    pub name: String,
}

/// The languages the lists' sources are in, the ones with most first.
pub fn spoken(all: &Value) -> Vec<Language> {
    let mut count: HashMap<String, usize> = HashMap::new();
    for l in all.as_array().into_iter().flatten().flat_map(|o| names(o, "languages")) {
        *count.entry(l).or_default() += 1;
    }
    let mut all: Vec<(String, usize)> = count.into_iter().collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    all.into_iter().map(|(code, _)| Language { name: language(&code), code }).collect()
}

pub fn languages_offered() -> Result<Vec<Language>, String> {
    Ok(spoken(&get("/source-repos/sources")?))
}

// ── adding, updating and taking away ────────────────────────────────────────

/// A list by its address, as it's typed.
pub fn add_list(address: &str) -> Result<(), String> {
    let a = address.trim();
    let whole = if a.contains("://") { a.to_string() } else { format!("https://{a}") };
    if a.is_empty() || !is_web(&whole) {
        return Err("Type the list's web address.".into());
    }
    tell_it("POST", "/source-repos", Some(&json!({ "url": whole }))).map(|_| ())
}

/// The sources from it stay.
pub fn drop_list(id: i64) -> Result<(), String> {
    tell_it("DELETE", &format!("/source-repos/{id}"), None).map(|_| ())
}

/// What the lists have now. One that can't be read says so in its line.
pub fn read_lists() -> Result<(), String> {
    for l in lists()? {
        let _ = tell_it("POST", &format!("/source-repos/{}/refresh", l.id), None);
    }
    Ok(())
}

pub fn install(list: i64, key: &str) -> Result<i64, String> {
    let v = tell_it("POST", "/source-repos/install", Some(&json!({ "repoId": list, "sourceKey": key })))?;
    forget_names();
    v["id"].as_i64().ok_or_else(|| "The source couldn't be installed.".into())
}

pub fn update(id: i64) -> Result<(), String> {
    tell_it("POST", &format!("/sources/{id}/update"), None)?;
    forget_names();
    Ok(())
}

/// What was downloaded of its books goes with it: Sumidoku would leave those files, where
/// nothing in Tubcal finds them again.
pub fn remove(id: i64) -> Result<(), String> {
    #[cfg(phone)]
    let own = own_source()? == Some(id);
    let mut books: Vec<i64> = get("/downloads")?.as_array().into_iter().flatten().filter_map(|d| d["mangaId"].as_i64()).collect();
    books.sort_unstable();
    books.dedup();
    let mut of_it = Vec::new();
    for b in books {
        if get(&format!("/manga/{b}"))?["sourceId"].as_i64() == Some(id) {
            of_it.push(b);
        }
    }
    if !of_it.is_empty() {
        tell_it("POST", "/downloads/delete", Some(&json!({ "mangaIds": of_it })))?;
    }
    tell_it("DELETE", &format!("/sources/{id}"), None)?;
    // on a phone the files are Tubcal's own copies
    #[cfg(phone)]
    if own {
        let _ = std::fs::remove_dir_all(own_folder()?);
    }
    forget_names();
    Ok(())
}

pub fn switch(id: i64, on: bool) -> Result<(), String> {
    tell_it("PATCH", &format!("/sources/{id}"), Some(&json!({ "enabled": on })))?;
    forget_names();
    Ok(())
}

/// A folder of comics on this device: CBZ, ZIP and EPUB files, or folders of pictures.
pub fn add_folder(path: &str) -> Result<(), String> {
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "My files".into());
    register_folder(&name, path)
}

fn register_folder(name: &str, path: &str) -> Result<(), String> {
    // a name in signs only has no letters for a key
    let name = if name.chars().any(|c| c.is_ascii_alphanumeric()) { name.to_string() } else { format!("Files {name}") };
    let v = tell_it("POST", "/sources/internal", Some(&json!({ "type": "local", "name": clean(&name, 60), "paths": [path] })))?;
    forget_names();
    if let Some(id) = v["id"].as_i64() {
        let _ = scan(id);
    }
    Ok(())
}

fn scan(id: i64) -> Result<(), String> {
    tell_it("POST", "/local/scan", Some(&json!({ "sourceId": id }))).map(|_| ())
}

/// Look for new files in every folder.
pub fn scan_all() -> Result<(), String> {
    tell_it("POST", "/local/scan", None).map(|_| ())
}

/// Whether a folder is being gone through: its titles turn up one by one.
pub fn scanning() -> bool {
    get("/tasks?status=pending,running").is_ok_and(|v| v.as_array().is_some_and(|t| t.iter().any(|t| t["kind"].as_str().is_some_and(|k| k.contains("scan")))))
}

/// The folder a phone's own comics are copied into, and a source for it.
#[cfg(phone)]
pub fn own_folder() -> Result<std::path::PathBuf, String> {
    let dir = super::built_in::folder().join("comics");
    std::fs::create_dir_all(&dir).map_err(|_| "The folder for your files can't be made.")?;
    Ok(dir)
}

#[cfg(phone)]
const OWN: &str = "On this phone";

#[cfg(phone)]
fn own_source() -> Result<Option<i64>, String> {
    Ok(installed()?.into_iter().find(|s| s.local && s.name == OWN).map(|s| s.id))
}

/// Files of `title` were put in it: its source is made the first time, and looks again after
/// that. Its book, as soon as it's found.
#[cfg(phone)]
pub fn own_folder_changed(title: &str) -> Result<String, String> {
    match own_source()? {
        Some(id) => scan(id)?,
        None => register_folder(OWN, &own_folder()?.to_string_lossy())?,
    }
    let id = own_source()?.ok_or("The folder for your files is gone.")?;
    for _ in 0..30 {
        let (there, _) = sumidoku::look_in(id, title, 1)?;
        if let Some(c) = there.iter().find(|c| c.title == title) {
            return sumidoku::settle(&c.key);
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    Err("The files are kept, but there was nothing to read in them.".into())
}

/// What's in it: a folder for each title, and its size.
#[cfg(phone)]
pub fn own_titles() -> Result<Vec<(String, u64)>, String> {
    let dirs = std::fs::read_dir(own_folder()?).map_err(|_| "Your files can't be read.")?;
    let size = |d: &std::path::Path| std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
    let mut all: Vec<(String, u64)> = dirs.flatten().filter(|d| d.path().is_dir()).map(|d| (d.file_name().to_string_lossy().into_owned(), size(&d.path()))).collect();
    all.sort_by_key(|t| t.0.to_lowercase());
    Ok(all)
}

/// Delete a title's files. The source goes with the last of them: a folder that's suddenly
/// empty is taken for one that couldn't be read, and its books would stay.
#[cfg(phone)]
pub fn own_drop(title: &str) -> Result<(), String> {
    if !own_titles()?.iter().any(|t| t.0 == title) {
        return Err("Those files are gone already.".into());
    }
    std::fs::remove_dir_all(own_folder()?.join(title)).map_err(|_| "The files couldn't be deleted.")?;
    match own_source()? {
        Some(id) if own_titles()?.is_empty() => remove(id),
        Some(id) => scan(id),
        None => Ok(()),
    }
}

// ── a source's settings ─────────────────────────────────────────────────────

/// One line of a source's settings. A group or a page of them is a `head`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Knob {
    pub key: String,
    /// head | note | switch | choose | many | step | text | secret | list | button | link
    /// | signin (a name and a password) | cookies | web (a page to sign in on) | signed
    pub kind: &'static str,
    pub label: String,
    pub hint: String,
    /// What it does, where Tubcal knows it.
    pub about: String,
    /// `true`, a choice's value, a number, words; the lines of a list.
    pub value: String,
    pub choices: Vec<Pick>,
    pub least: f64,
    pub most: f64,
    pub by: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Pick {
    pub value: String,
    pub name: String,
    pub on: bool,
}

/// How a source is set, as rows, without the ones that don't count as it's set now.
pub fn settings(id: i64) -> Result<Vec<Knob>, String> {
    let v = get(&format!("/sources/{id}/settings"))?;
    let mut out = Vec::new();
    rows(v["settings"].as_array().map(Vec::as_slice).unwrap_or_default(), &v["values"], &mut out);
    Ok(out)
}

/// A setting's own part of the answer, by the kind it is.
fn part<'a>(s: &'a Value, kind: &str) -> Option<&'a Value> {
    s["value"].get(kind)
}

fn list_of(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

fn plain(n: f64) -> String {
    if n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n}") }
}

/// Sumidoku writes the two settings it adds itself in Chinese, and Tubcal's are in English.
fn label_of(s: &Value) -> String {
    match s["key"].as_str().unwrap_or("") {
        "__language" => String::new(),
        "language" | "languages" if !s["title"].as_str().unwrap_or("").is_ascii() => "Language".into(),
        "__base_url" => String::new(),
        "url" if !s["title"].as_str().unwrap_or("").is_ascii() => "Address".into(),
        "paths" if s["type"] == "list" => "Folders".into(),
        _ => word(s, "title", 120),
    }
}

/// The settings of a folder of yours in plain words, and what they do.
fn folder_words(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "oneshotsDir" => ("Folder with single books", "Its name. Each file in it is a title of its own."),
        "exclusions" => ("Folders to leave out", ""),
        "forceModifiedTime" => ("Notice replaced files", "Slower: it looks at every file, not only the folders."),
        "analyzePages" => ("Count pages in advance", ""),
        "analyzeMetadata" => ("Read details in the files", "Titles, authors and descriptions, when a file has them."),
        _ => return None,
    })
}

fn rows(all: &[Value], values: &Value, out: &mut Vec<Knob>) {
    // only a folder has its paths as a bare list
    let folder = all.iter().any(|s| s["key"] == "paths" && s["type"] == "list");
    let is = |key: &Value, want: bool| key.as_str().filter(|k| !k.is_empty()).is_none_or(|k| (values[k].as_bool() == Some(true)) == want);
    for s in all {
        if !is(&s["requires"], true) || !is(&s["requires_false"], false) {
            continue;
        }
        let key = s["key"].as_str().unwrap_or("").to_string();
        let now = &values[key.as_str()];
        let mut k = Knob { key: key.clone(), label: label_of(s), ..Default::default() };
        if let Some((label, about)) = folder.then(|| folder_words(&key)).flatten() {
            (k.label, k.about) = (label.into(), about.into());
        }
        let picks = |v: &Value, on: &dyn Fn(&str) -> bool| -> Vec<Pick> {
            let titles = v["titles"].as_array();
            // the languages come as codes
            let plain = |value: &str| if matches!(key.as_str(), "language" | "languages") { language(value) } else { value.to_string() };
            list_of(&v["values"]).into_iter().enumerate().map(|(i, value)| Pick { name: clean(&titles.and_then(|t| t.get(i)).and_then(Value::as_str).filter(|t| *t != value).map(String::from).unwrap_or_else(|| plain(&value)), 80), on: on(&value), value }).collect()
        };
        if let Some(g) = part(s, "Group").or_else(|| part(s, "Page")) {
            if !k.label.is_empty() {
                out.push(Knob { kind: "head", hint: word(g, "info", 300), ..k });
            }
            rows(g["items"].as_array().map(Vec::as_slice).unwrap_or_default(), values, out);
            let foot = word(g, "footer", 500);
            if !foot.is_empty() {
                out.push(Knob { kind: "note", label: foot, ..Default::default() });
            }
        } else if let Some(v) = part(s, "Toggle") {
            let on = now.as_bool().or(v["default"].as_bool()).unwrap_or(false);
            out.push(Knob { kind: "switch", hint: word(v, "subtitle", 300), value: on.to_string(), ..k });
        } else if let Some(v) = part(s, "Select").or_else(|| part(s, "Picker")) {
            let value = now.as_str().or(v["default"].as_str()).unwrap_or("").to_string();
            out.push(Knob { kind: "choose", choices: picks(v, &|x| x == value), value, ..k });
        } else if let Some(v) = part(s, "MultiSelect") {
            let chosen = list_of(if now.is_array() { now } else { &v["default"] });
            out.push(Knob { kind: "many", choices: picks(v, &|x| chosen.iter().any(|c| c == x)), value: chosen.join("\n"), ..k });
        } else if let Some(v) = part(s, "Segment") {
            // kept as a number: which of them it is
            let at = now.as_i64().or(v["default"].as_i64()).unwrap_or(0);
            let choices = list_of(&v["options"]).into_iter().enumerate().map(|(i, name)| Pick { value: i.to_string(), name: clean(&name, 80), on: i as i64 == at }).collect();
            out.push(Knob { kind: "choose", choices, value: at.to_string(), ..k });
        } else if let Some(v) = part(s, "Stepper") {
            let (least, most) = (v["minimum_value"].as_f64().unwrap_or(0.0), v["maximum_value"].as_f64().unwrap_or(100.0));
            let at = now.as_f64().or(v["default"].as_f64()).unwrap_or(least);
            out.push(Knob { kind: "step", value: plain(at), least, most, by: v["step_value"].as_f64().filter(|b| *b > 0.0).unwrap_or(1.0), ..k });
        } else if let Some(v) = part(s, "Text") {
            let kind = if v["secure"].as_bool() == Some(true) { "secret" } else { "text" };
            out.push(Knob { kind, hint: word(v, "placeholder", 120), value: now.as_str().or(v["default"].as_str()).unwrap_or("").to_string(), ..k });
        } else if part(s, "EditableList").is_some() || s["type"] == "list" {
            let v = part(s, "EditableList").unwrap_or(&Value::Null);
            out.push(Knob { kind: "list", hint: word(v, "placeholder", 120), value: list_of(if now.is_array() { now } else { &v["default"] }).join("\n"), ..k });
        } else if let Some(v) = part(s, "Link") {
            let url = v["url"].as_str().unwrap_or("");
            if is_web(url) {
                out.push(Knob { kind: "link", value: url.to_string(), ..k });
            }
        } else if let Some(v) = part(s, "Login") {
            let signed = now.as_str().is_some_and(|x| !x.is_empty());
            let label = if k.label.is_empty() { "Account".to_string() } else { k.label.clone() };
            let kind = match v["method"].as_str() {
                _ if signed => "signed",
                Some("basic") => "signin",
                Some("oauth") => "web",
                _ => "cookies",
            };
            let hint = match kind {
                "signin" if v["use_email"].as_bool() == Some(true) => "Email".to_string(),
                "signin" => "Name".to_string(),
                "cookies" => v["url"].as_str().filter(|u| is_web(u)).unwrap_or("").to_string(),
                _ => String::new(),
            };
            out.push(Knob { kind, label, hint, ..k });
        } else if s["value"] == "Button" || part(s, "Button").is_some() {
            if s["notification"].as_str().is_some_and(|n| !n.is_empty()) {
                out.push(Knob { kind: "button", ..k });
            }
        }
    }
}

/// The setting called `key`, wherever it stands.
fn find<'a>(all: &'a [Value], key: &str) -> Option<&'a Value> {
    all.iter().find_map(|s| match part(s, "Group").or_else(|| part(s, "Page")) {
        Some(g) => find(g["items"].as_array().map(Vec::as_slice).unwrap_or_default(), key),
        None => (s["key"] == key).then_some(s),
    })
}

/// `value` as the setting keeps it.
fn as_kept(s: &Value, value: &str) -> Result<Value, String> {
    let lines = || value.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>();
    Ok(if part(s, "Toggle").is_some() {
        json!(value == "true")
    } else if part(s, "Segment").is_some() {
        json!(value.parse::<i64>().map_err(|_| "That isn't one of the choices.")?)
    } else if let Some(v) = part(s, "Stepper") {
        let n: f64 = value.trim().parse().map_err(|_| "That isn't a number.")?;
        // not `clamp`, which panics when a source has its least above its most
        let n = n.max(v["minimum_value"].as_f64().unwrap_or(f64::MIN)).min(v["maximum_value"].as_f64().unwrap_or(f64::MAX));
        if n.fract() == 0.0 { json!(n as i64) } else { json!(n) }
    } else if part(s, "MultiSelect").is_some() || part(s, "EditableList").is_some() || s["type"] == "list" {
        json!(lines())
    } else {
        json!(value)
    })
}

/// Set one, and let the source know if it asked to be told.
pub fn set(id: i64, key: &str, value: &str) -> Result<(), String> {
    let v = get(&format!("/sources/{id}/settings"))?;
    let s = find(v["settings"].as_array().map(Vec::as_slice).unwrap_or_default(), key).ok_or("The source doesn't have this setting any more.")?;
    let mut body = Map::new();
    body.insert(key.to_string(), as_kept(s, value)?);
    let mut also = Vec::new();
    if by_hand(s) {
        also.push(format!("typed={}", enc(key)));
    }
    if let Some(n) = s["notification"].as_str().filter(|n| !n.is_empty()) {
        also.push(format!("notify={}", enc(n)));
    }
    tell_it("PUT", &format!("/sources/{id}/settings?{}", also.join("&")), Some(&Value::Object(body))).map(|_| ())
}

/// Whether its value is words you wrote. An address in them may be on your own network, where a source can't go by
/// itself; a choice is the source's words.
fn by_hand(s: &Value) -> bool {
    part(s, "Text").is_some() || part(s, "EditableList").is_some()
}

/// A button in its settings.
pub fn press(id: i64, key: &str) -> Result<(), String> {
    let v = get(&format!("/sources/{id}/settings"))?;
    let s = find(v["settings"].as_array().map(Vec::as_slice).unwrap_or_default(), key).ok_or("The source doesn't have this button any more.")?;
    tell_it("POST", &format!("/sources/{id}/notify"), Some(&json!({ "notification": s["notification"] }))).map(|_| ())
}

pub fn sign_in(id: i64, key: &str, name: &str, password: &str) -> Result<(), String> {
    tell_it("POST", &format!("/sources/{id}/login/basic"), Some(&json!({ "key": key, "username": name.trim(), "password": password }))).map_err(|_| "The name or the password isn't right, or the source can't be reached.".to_string()).map(|_| ())
}

/// The page to sign in on, for the browser.
pub fn sign_in_page(id: i64, key: &str) -> Result<String, String> {
    let v = tell_it("POST", &format!("/sources/{id}/login/oauth/start"), Some(&json!({ "key": key })))?;
    v["url"].as_str().filter(|u| is_web(u)).map(str::to_string).ok_or_else(|| "The source gave no page to sign in on.".into())
}

/// The address the browser ended on after that.
pub fn signed_in_at(id: i64, key: &str, address: &str) -> Result<(), String> {
    tell_it("POST", &format!("/sources/{id}/login/oauth/complete"), Some(&json!({ "key": key, "url": address.trim() }))).map(|_| ())
}

/// The cookies of a browser that's signed in: a `Cookie:` line, or what an extension exports.
pub fn sign_in_with(id: i64, key: &str, cookies: &str) -> Result<(), String> {
    let all = cookies_of(cookies).ok_or("Those aren't cookies Tubcal can read. Paste them as name=value; name=value.")?;
    tell_it("POST", &format!("/sources/{id}/login/web"), Some(&json!({ "key": key, "cookies": all }))).map(|_| ())
}

fn cookies_of(s: &str) -> Option<Map<String, Value>> {
    let s = s.trim();
    let s = s.get(..7).filter(|c| c.eq_ignore_ascii_case("cookie:")).map(|_| s[7..].trim()).unwrap_or(s);
    let mut out = Map::new();
    if s.starts_with(['{', '[']) {
        match serde_json::from_str::<Value>(s).ok()? {
            Value::Array(all) => {
                for c in &all {
                    out.insert(c["name"].as_str().filter(|n| !n.is_empty())?.to_string(), json!(c["value"].as_str()?));
                }
            }
            Value::Object(all) => {
                for (k, v) in all {
                    out.insert(k, json!(v.as_str()?));
                }
            }
            _ => return None,
        }
    } else {
        for c in s.split(';').map(str::trim).filter(|c| !c.is_empty()) {
            let (name, value) = c.split_once('=').filter(|(n, _)| !n.trim().is_empty())?;
            out.insert(name.trim().to_string(), json!(value.trim()));
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn sign_out(id: i64, key: &str) -> Result<(), String> {
    tell_it("POST", &format!("/sources/{id}/login/logout"), Some(&json!({ "key": key, "clearCookies": true }))).map(|_| ())
}

#[cfg(test)]
#[path = "shops_tests.rs"]
mod tests;
