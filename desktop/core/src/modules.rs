//! Which modules are on this computer. Tubcal's installers bring only the
//! core, and the core brings `modules.json`: every part there is for this
//! version, with its size and SHA-256. A module is made of parts (its own
//! library, and ones rooms share: the player, libmpv, yt-dlp). On the first
//! start you choose, and only the parts of what you chose are downloaded, each
//! checked against that list before it's unpacked. Settings → Modules adds one
//! while Tubcal runs, or takes one off, which happens at the next start, before
//! anything is loaded, so nothing of it is in use.
//!
//! A part is kept at `modules/<part>/<start of its sha256>/`, outside the
//! program's folder (which an update replaces and an AppImage can't write to).
//! A part that's the same in the next version stays where it is.
//!
//! A build from the repository has no modules.json: every module built beside
//! the program is used (`TUBCAL_MODULES=videos,news` picks some).

use crate::api::{self, Get};
use crate::shell::{self, Entry, Module, Opener};
use crate::{ModuleLine, Modules, catalogue, local, nav, toast, ui};
use catalogue::{ROOMS, choice, parts_of};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const RELEASES: &str = "https://github.com/Shio-T0/Tubcal/releases/download";

// ── what there is ───────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
struct Part {
    file: String,
    sha256: String,
    size: u64,
    /// Unpacked.
    room: u64,
}

#[derive(Clone, Debug, PartialEq)]
struct Manifest {
    /// "linux-x64"
    system: String,
    /// Where the files are: a release's address, or a folder.
    from: String,
    parts: HashMap<String, Part>,
}

impl Manifest {
    fn read(v: &Value) -> Option<Self> {
        let mut parts = HashMap::new();
        for (id, p) in v.get("parts")?.as_object()? {
            let part = Part { file: p.s("file").into(), sha256: p.s("sha256").to_ascii_lowercase(), size: p["size"].as_u64()?, room: p["unpacked"].as_u64()? };
            let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
            if !plain(id) || !plain(&part.file) || part.sha256.len() != 64 || !part.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            parts.insert(id.clone(), part);
        }
        Some(Manifest { system: v.s("system").into(), from: v.s("from").into(), parts })
    }

    fn file(path: &Path) -> Option<Self> {
        Self::read(&serde_json::from_slice(&std::fs::read(path).ok()?).ok()?)
    }
}

fn beside() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.canonicalize().ok()).and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default()
}

/// The parts of this version. None in a build from the repository.
fn manifest() -> Option<&'static Manifest> {
    static M: OnceLock<Option<Manifest>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = Manifest::file(&beside().join("modules.json"))?;
        // to try a release before it's out: its files, in a folder. What's in
        // them is still checked against the list
        if let Some(dir) = std::env::var_os("TUBCAL_MODULES_FROM").filter(|d| !d.is_empty()) {
            m.from = PathBuf::from(dir).to_string_lossy().into_owned();
        }
        Some(m)
    })
    .as_ref()
}

/// Where parts are kept.
pub fn store() -> PathBuf {
    let set = |k: &str| std::env::var_os(k).filter(|d| !d.is_empty()).map(PathBuf::from);
    if let Some(dir) = set("TUBCAL_MODULES_DIR") {
        return dir;
    }
    if cfg!(windows) {
        if let Some(dir) = set("LOCALAPPDATA") {
            return dir.join("Tubcal").join("modules");
        }
    }
    if cfg!(target_os = "macos") {
        return local::home().join("Library/Application Support/Tubcal/modules");
    }
    set("XDG_DATA_HOME").unwrap_or_else(|| local::home().join(".local/share")).join("tubcal").join("modules")
}

fn place_of(store: &Path, id: &str, part: &Part) -> PathBuf {
    store.join(id).join(&part.sha256[..12])
}

/// A part's folder, if it's on this computer.
fn part_dir(id: &str) -> Option<PathBuf> {
    match manifest() {
        Some(m) => Some(place_of(&store(), id, m.parts.get(id)?)).filter(|d| d.is_dir()),
        None => Some(beside()),
    }
}

/// The folder of a part that's files, for the module that uses them (libmpv,
/// yt-dlp). In a build from the repository it's the program's own.
pub fn folder(id: &str) -> Option<PathBuf> {
    part_dir(id)
}

// ── what you chose ──────────────────────────────────────────────────────────

fn chosen() -> Option<Vec<String>> {
    let list = local::get("modules");
    Some(list.as_array()?.iter().filter_map(Value::as_str).filter(|id| choice(id).is_some()).map(str::to_string).collect())
}

fn choose(ids: &[String]) {
    // in the catalogue's order, each once, and what one needs with it
    let all: Vec<&str> = ROOMS.iter().map(|c| c.id).filter(|id| ids.iter().any(|x| x == id || choice(x).is_some_and(|c| c.needs.contains(id)))).collect();
    local::set("modules", json!(all));
}

fn missing(m: &Manifest, ids: &[String]) -> Vec<&'static str> {
    let store = store();
    parts_of(ids.iter().map(String::as_str)).into_iter().filter(|p| m.parts.get(*p).is_some_and(|part| !place_of(&store, p, part).is_dir())).collect()
}

// ── opening ─────────────────────────────────────────────────────────────────

fn library_name(id: &str) -> String {
    format!("{}tubcal_{id}{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX)
}

fn open(id: &str) -> Result<Box<dyn Module>, String> {
    let path = part_dir(id).map(|d| d.join(library_name(id))).filter(|p| p.is_file()).ok_or("Its files aren't on this computer.")?;
    let trouble = |e: libloading::Error| format!("It couldn't be opened: {e}");
    // It's one of Tubcal's own libraries, built with this core and checked when
    // it was unpacked. It's never closed: its pages and threads use it for as
    // long as Tubcal runs.
    unsafe {
        #[cfg(unix)]
        let lib: libloading::Library = libloading::os::unix::Library::open(Some(&path), libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_LOCAL).map_err(trouble)?.into();
        #[cfg(not(unix))]
        let lib = libloading::Library::new(&path).map_err(trouble)?;
        let entry = *lib.get::<Entry>(b"tubcal_module\0").map_err(trouble)?;
        std::mem::forget(lib);
        Ok(entry())
    }
}

/// The libraries to open for these choices, shared ones first.
fn libraries(ids: &[String]) -> Vec<&'static str> {
    parts_of(ids.iter().map(String::as_str)).into_iter().filter(|p| catalogue::is_library(p)).collect()
}

/// What's built beside a program from the repository.
fn built() -> Vec<String> {
    let only = std::env::var("TUBCAL_MODULES").ok();
    let wanted = |id: &str| only.as_ref().is_none_or(|o| o.split(',').any(|x| x.trim() == id));
    ROOMS.iter().filter(|c| wanted(c.id) && beside().join(library_name(c.id)).is_file()).map(|c| c.id.to_string()).collect()
}

/// Every module here, opened without a window (`--check-backend`).
pub(crate) fn open_all() -> anyhow::Result<Vec<(&'static str, Box<dyn Module>)>> {
    let ids = if manifest().is_some() { chosen().unwrap_or_default() } else { built() };
    libraries(&ids).into_iter().map(|id| open(id).map(|m| (id, m)).map_err(|e| anyhow::anyhow!("{id}: {e}"))).collect()
}

// ── the lists on screen ─────────────────────────────────────────────────────

#[derive(Default)]
struct State {
    /// Ticked on the first start.
    ticked: Vec<String>,
    /// On their way, the first of them now.
    queue: VecDeque<String>,
    progress: f32,
    trouble: HashMap<String, String>,
}

thread_local! {
    static S: RefCell<State> = RefCell::new(State::default());
    static LINES: Rc<VecModel<ModuleLine>> = Rc::new(VecModel::default());
    static RESTART: Cell<bool> = const { Cell::new(false) };
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    S.with(|s| f(&mut s.borrow_mut()))
}

fn g() -> Modules<'static> {
    ui().global::<Modules>()
}

fn here() -> Vec<String> {
    ROOMS.iter().filter(|c| shell::has(c.id)).map(|c| c.id.to_string()).collect()
}

fn size_words(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => "Under 1 MB".into(),
        _ => format!("{:.0} MB", bytes as f64 / 1e6),
    }
}

/// Put what's known into the lists: the first start's, and Settings → Modules.
fn show() {
    let icons = ui().global::<crate::Icons>();
    let choosing = g().get_choosing();
    let here = here();
    let mut lines = Vec::new();
    with(|s| {
        for c in ROOMS {
            let on = s.ticked.iter().any(|t| t == c.id);
            // a room something ticked adds to comes with it
            let leaned_on = ROOMS.iter().any(|o| o.needs.contains(&c.id) && s.ticked.iter().any(|t| t == o.id));
            let is_here = here.iter().any(|h| h == c.id);
            let size = manifest().map(|m| {
                let get: u64 = missing(m, &[c.id.to_string()]).iter().filter_map(|p| m.parts.get(*p)).map(|p| p.size).sum();
                let room: u64 = c.parts.iter().chain([&c.id]).filter_map(|p| m.parts.get(*p)).map(|p| p.room).sum();
                match (is_here, get) {
                    (true, _) => format!("{} on this computer", size_words(room)),
                    (false, 0) if !choosing => "Already downloaded".into(),
                    (false, get) if choosing => size_words(get),
                    (false, get) => format!("{} to download", size_words(get)),
                }
            });
            let place = s.queue.iter().position(|q| q == c.id);
            lines.push(ModuleLine {
                id: c.id.into(),
                name: c.name.into(),
                words: c.words.into(),
                icon: (c.icon)(&icons),
                size: size.unwrap_or_default().into(),
                with: c.needs.iter().filter_map(|n| choice(n)).map(|n| format!("Needs {}", n.name)).collect::<Vec<_>>().join(", ").into(),
                on: on || leaned_on,
                here: is_here,
                fixed: leaned_on,
                busy: place == Some(0),
                waiting: place.is_some_and(|p| p > 0),
                progress: if place == Some(0) { s.progress } else { 0.0 },
                trouble: s.trouble.get(c.id).cloned().unwrap_or_default().into(),
            });
        }
    });
    LINES.with(|m| {
        if m.row_count() != lines.len() {
            m.set_vec(lines);
            return;
        }
        for (i, line) in lines.into_iter().enumerate() {
            if m.row_data(i).as_ref() != Some(&line) {
                m.set_row_data(i, line);
            }
        }
    });
    let (ticked, busy) = with(|s| (s.ticked.clone(), !s.queue.is_empty()));
    let g = g();
    g.set_busy(busy);
    g.set_anything(!ticked.is_empty());
    let n = here.iter().filter(|id| choice(id).is_some_and(|c| !c.home.is_empty())).count();
    g.set_here_words(match n {
        0 => "No rooms yet".into(),
        1 => "One room".into(),
        n => format!("{n} rooms").into(),
    });
    if let Some(m) = manifest() {
        let get: u64 = missing(m, &ticked).iter().filter_map(|p| m.parts.get(*p)).map(|p| p.size).sum();
        g.set_total(
            match (ticked.is_empty(), get) {
                (true, _) => "Nothing ticked".into(),
                (false, 0) => "Everything selected is downloaded".into(),
                (false, get) if ticked.len() > 1 => format!("{} to download. Rooms share some parts.", size_words(get)),
                (false, get) => format!("{} to download", size_words(get)),
            }
            .into(),
        );
    }
}

/// The window exists: put in what's here, or get ready to ask.
pub(crate) fn init() {
    let g = g();
    LINES.with(|m| g.set_lines(ModelRc::from(m.clone())));
    g.on_tick(|id| {
        with(|s| match s.ticked.iter().position(|t| id == t.as_str()) {
            Some(i) => {
                s.ticked.remove(i);
            }
            None => s.ticked.push(id.to_string()),
        });
        show();
    });
    g.on_get(|| fetch(with(|s| s.ticked.clone())));
    g.on_later(|| {
        choose(&here());
        opened();
    });
    g.on_add(|id| fetch(vec![id.to_string()]));
    g.on_ask(|id| ask(&id));
    g.on_remove(remove);

    let ids = match manifest() {
        Some(_) => chosen(),
        None => {
            g.set_from_source(true);
            Some(built())
        }
    };
    match ids {
        Some(ids) => {
            put_in(&ids);
            if manifest().is_some_and(|m| !missing(m, &ids).is_empty()) {
                // a new version of Tubcal, and its modules didn't come with it
                with(|s| s.ticked = ids);
                g.set_choosing(true);
                g.set_fetching(true);
            }
        }
        None => g.set_choosing(true),
    }
    shell::arrange();
}

/// Open these and their parts, the ones that are here. What couldn't be opened
/// says why in the list.
fn put_in(ids: &[String]) -> Vec<Opener> {
    let mut openers = Vec::new();
    for id in libraries(ids) {
        if shell::has(id) || (manifest().is_some() && part_dir(id).is_none()) {
            continue;
        }
        match open(id) {
            Ok(m) => {
                openers.extend(m.opener());
                shell::add(m);
            }
            Err(e) => {
                eprintln!("tubcal: {id}: {e}");
                // a shared part's trouble is said by the rooms that need it
                with(|s| {
                    for c in ROOMS.iter().filter(|c| c.id == id || c.parts.contains(&id)) {
                        s.trouble.insert(c.id.into(), e.clone());
                    }
                });
            }
        }
    }
    openers
}

/// The database is open.
pub(crate) fn start() {
    if g().get_choosing() && !g().get_fetching() {
        let used = used_before();
        g().set_updated(!used.is_empty());
        with(|s| s.ticked = used);
    }
    show();
    if manifest().is_some() {
        prune();
        if g().get_fetching() {
            fetch(with(|s| s.ticked.clone()));
        }
    }
}

/// Settings → Modules is on screen.
pub(crate) fn shown() {
    g().set_asking("".into());
    show();
}

/// Up to 1.16 Tubcal came whole. What of it you've used, by what it kept.
fn used_before() -> Vec<String> {
    let state = local::state_dir();
    let any = |sql: &str| api::api().db().query_row(sql, [], |r| r.get::<_, i64>(0)).is_ok_and(|n| n > 0);
    let kept = |name: &str| std::fs::read(state.join(name)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
    let films = kept("films.json");
    let used = [
        ("videos", any("SELECT count(*) FROM subscriptions") || any("SELECT count(*) FROM history WHERE platform='youtube'")),
        ("anime", any("SELECT count(*) FROM oauth WHERE provider='anilist' AND access_token IS NOT NULL") || any("SELECT count(*) FROM history WHERE platform='anime'")),
        ("films", films.is_object()),
        // it came switched on, so Films alone doesn't say anyone wanted it; an
        // add-on's address typed in does
        ("p2p", !films.b("disable_p2p") && !films["view"].s("stremio").is_empty()),
        ("read", state.join("read.json").is_file()),
        ("podcasts", any("SELECT count(*) FROM podcasts WHERE followed_at IS NOT NULL")),
        ("news", !kept("news.json").list("feeds").is_empty()),
        ("mail", state.join("mail/accounts.json").is_file()),
    ];
    used.into_iter().filter(|(_, used)| *used).map(|(id, _)| id.to_string()).collect()
}

// ── adding ──────────────────────────────────────────────────────────────────

/// Get these, one after another, and open each as it comes.
fn fetch(ids: Vec<String>) {
    let mut wanted: Vec<String> = Vec::new();
    for id in ids {
        for id in choice(&id).into_iter().flat_map(|c| c.needs.iter().copied().chain([c.id])) {
            if !shell::has(id) && !wanted.iter().any(|w| w == id) {
                wanted.push(id.to_string());
            }
        }
    }
    let idle = with(|s| {
        let idle = s.queue.is_empty();
        for id in wanted {
            s.trouble.remove(&id);
            if !s.queue.contains(&id) {
                s.queue.push_back(id);
            }
        }
        idle
    });
    g().set_trouble("".into());
    show();
    if idle {
        next();
    }
}

/// The next one in line.
fn next() {
    let Some(id) = with(|s| {
        s.progress = 0.0;
        s.queue.front().cloned()
    }) else {
        finished();
        return;
    };
    show();
    let Some(m) = manifest() else { return };
    std::thread::spawn(move || {
        let parts = missing(m, std::slice::from_ref(&id));
        let total: u64 = parts.iter().filter_map(|p| m.parts.get(*p)).map(|p| p.size).sum::<u64>().max(1);
        let mut before = 0;
        let mut res = Ok(());
        for p in parts {
            let part = &m.parts[p];
            let last = Cell::new(Instant::now());
            res = bring(&store(), p, part, &m.from, &|n| {
                if last.get().elapsed() > Duration::from_millis(120) {
                    last.set(Instant::now());
                    let done = (before + n) as f32 / total as f32;
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|s| s.progress = done);
                        show();
                    });
                }
            });
            if res.is_err() {
                break;
            }
            before += part.size;
        }
        let _ = slint::invoke_from_event_loop(move || came(id, res));
    });
}

/// A module's parts are all here, or they won't be.
fn came(id: String, res: Result<(), String>) {
    if let Err(e) = res {
        with(|s| {
            s.trouble.insert(id.clone(), e);
            // what adds to it can't come without it
            s.queue.retain(|q| *q != id && !choice(q).is_some_and(|c| c.needs.contains(&id.as_str())));
        });
        next();
        return;
    }
    let mut now = chosen().unwrap_or_default();
    now.push(id.clone());
    choose(&now);
    let had: Vec<&'static str> = shell::all().iter().map(|m| m.info().id).collect();
    let openers = put_in(std::slice::from_ref(&id));
    crate::pool::bg(
        move || openers.iter().try_for_each(|open| open(api::api())),
        move |res| {
            if let Err(e) = res {
                with(|s| s.trouble.insert(id.clone(), e));
            }
            for m in shell::all().into_iter().filter(|m| !had.contains(&m.info().id)) {
                m.settings_changed();
                m.start();
                m.progress_loaded();
            }
            shell::arrange();
            with(|s| s.queue.retain(|q| *q != id));
            if !g().get_choosing()
                && let Some(c) = choice(&id)
                && shell::has(&id)
            {
                match c.home {
                    "" => toast::say(&format!("{} is here", c.name)),
                    home => toast::offer(&format!("{} is here", c.name), "Open", move || nav::go(home)),
                }
            }
            next();
        },
    );
}

/// Nothing left to get.
fn finished() {
    show();
    if !g().get_choosing() {
        return;
    }
    if with(|s| s.trouble.is_empty()) {
        opened();
    } else {
        g().set_trouble("Some downloads failed. Press Download to try again.".into());
    }
}

/// The choice is made: Tubcal opens.
fn opened() {
    let g = g();
    g.set_choosing(false);
    g.set_fetching(false);
    g.set_trouble("".into());
    shell::arrange();
    nav::go_home();
    nav::go(&shell::home());
    crate::take_keys();
    show();
}

// ── downloading ─────────────────────────────────────────────────────────────

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(45 * 60)))
            .max_redirects(5)
            .user_agent(concat!("Tubcal/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

fn reader(from: &str, file: &str) -> Result<Box<dyn Read>, String> {
    if from.starts_with("https://") {
        let url = format!("{}/{file}", from.trim_end_matches('/'));
        let res = agent().get(&url).call().map_err(|e| match e {
            ureq::Error::StatusCode(404) => "GitHub doesn't have it for this version of Tubcal.".to_string(),
            ureq::Error::StatusCode(n) => format!("GitHub answered {n}. Try again later."),
            _ => "GitHub couldn't be reached. Is this computer online?".to_string(),
        })?;
        return Ok(Box::new(res.into_body().into_reader()));
    }
    std::fs::File::open(Path::new(from).join(file)).map(|f| Box::new(f) as Box<dyn Read>).map_err(|e| format!("{file} isn't in {from}: {e}"))
}

/// Download one part, check it, and put it in its place. `told` hears how many
/// bytes are here.
fn bring(store: &Path, id: &str, part: &Part, from: &str, told: &dyn Fn(u64)) -> Result<(), String> {
    let dir = place_of(store, id, part);
    if dir.is_dir() {
        return Ok(());
    }
    let disk = |e: std::io::Error| format!("It couldn't be written to {}: {e}", store.display());
    let home = dir.parent().unwrap_or(store);
    std::fs::create_dir_all(home).map_err(disk)?;
    let mut file = tempfile::tempfile_in(home).map_err(disk)?;
    let mut from = reader(from, &part.file)?;
    let (mut hash, mut got, mut buf) = (Sha256::new(), 0u64, vec![0; 128 * 1024]);
    loop {
        let n = from.read(&mut buf).map_err(|_| "The download was interrupted.".to_string())?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > part.size {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(disk)?;
        told(got);
    }
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != part.size || sum != part.sha256 {
        return Err("The download doesn't match this version of Tubcal, so it was deleted.".into());
    }
    file.rewind().map_err(disk)?;
    let new = tempfile::Builder::new().prefix(".new-").tempdir_in(home).map_err(disk)?;
    unpack(file, new.path(), part.room)?;
    match std::fs::rename(new.path(), &dir) {
        Ok(()) => {
            let _ = new.keep();
            Ok(())
        }
        // another Tubcal put it there first
        Err(_) if dir.is_dir() => Ok(()),
        Err(e) => Err(disk(e)),
    }
}

fn unpack(file: std::fs::File, to: &Path, room: u64) -> Result<(), String> {
    let bad = |_| "The download can't be unpacked.".to_string();
    let mut zip = zip::ZipArchive::new(file).map_err(bad)?;
    let mut left = room;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(bad)?;
        let name = entry.enclosed_name().ok_or("The download can't be unpacked.")?;
        let path = to.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            continue;
        }
        left = left.checked_sub(entry.size()).ok_or("The download is bigger than it should be.")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let size = entry.size();
        let mut out = std::fs::File::create_new(&path).map_err(|e| format!("The download can't be unpacked: {e}"))?;
        std::io::copy(&mut (&mut entry).take(size), &mut out).map_err(|e| format!("The download can't be unpacked: {e}"))?;
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|m| m & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        }
    }
    Ok(())
}

/// A new version of Tubcal is downloaded: get the parts it wants before it goes
/// in. The list here comes from the release's page; the one inside the new
/// version decides at the next start, and anything that doesn't match it comes
/// again. Off the interface thread.
pub(crate) fn fetch_for(version: &str) {
    let Some(mine) = manifest() else { return };
    let feed = std::env::var_os("TUBCAL_UPDATE_FEED").filter(|d| !d.is_empty());
    let from = match &feed {
        Some(dir) => PathBuf::from(dir).to_string_lossy().into_owned(),
        None => format!("{RELEASES}/desktop-v{version}"),
    };
    let list = format!("Tubcal-{version}-{}-modules.json", mine.system);
    let read = || -> Option<Manifest> {
        let mut text = Vec::new();
        reader(&from, &list).ok()?.take(1 << 20).read_to_end(&mut text).ok()?;
        Manifest::read(&serde_json::from_slice(&text).ok()?)
    };
    let Some(theirs) = read() else { return };
    // `chosen` reads desktop.json again on this thread, which is what's wanted
    for id in missing(&theirs, &chosen().unwrap_or_default()) {
        if bring(&store(), id, &theirs.parts[id], &from, &|_| {}).is_err() {
            return;
        }
    }
}

// ── taking off ──────────────────────────────────────────────────────────────

fn going(id: &str) -> Vec<&'static crate::catalogue::Choice> {
    ROOMS.iter().filter(|c| c.id == id || (c.needs.contains(&id) && shell::has(c.id))).collect()
}

fn ask(id: &str) {
    let Some(c) = choice(id) else { return };
    let g = g();
    let also: Vec<&str> = going(id).iter().filter(|x| x.id != id).map(|x| x.name).collect();
    g.set_with_data(false);
    g.set_asking_name(c.name.into());
    g.set_asking_also(if also.is_empty() { "".into() } else { format!(" {} goes with it.", also.join(" and ")).into() });
    g.set_asking_data(c.keeps.into());
    g.set_asking(id.into());
}

fn remove() {
    let g = g();
    let id = g.get_asking().to_string();
    let data = g.get_with_data();
    g.set_asking("".into());
    if manifest().is_none() || !shell::has(&id) {
        return;
    }
    let gone = going(&id);
    if data {
        for c in &gone {
            if let Some(m) = shell::find(c.id) {
                m.forget();
            }
        }
    }
    let left: Vec<String> = here().into_iter().filter(|h| !gone.iter().any(|c| c.id == h)).collect();
    // `choose` brings back what something needs, and nothing left needs these
    choose(&left);
    let mut list = local::get("modules_going").as_array().cloned().unwrap_or_default();
    list.extend(gone.iter().map(|c| json!({ "id": c.id, "data": data })));
    local::set("modules_going", Value::Array(list));
    RESTART.with(|r| r.set(true));
    let _ = slint::quit_event_loop();
}

/// At the start, before anything is opened: what you took off, with its files
/// and, if you said so, what it kept.
pub(crate) fn clear_removed() {
    let list = local::get("modules_going").as_array().cloned().unwrap_or_default();
    if manifest().is_none() || list.is_empty() {
        return;
    }
    let now = chosen().unwrap_or_default();
    let mut sql: Vec<&str> = Vec::new();
    for gone in &list {
        let Some(c) = choice(gone.s("id")).filter(|c| !now.iter().any(|n| n == c.id)) else { continue };
        let delete = |path: PathBuf| {
            let _ = if path.is_dir() && !path.is_symlink() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        };
        c.kept.cache.iter().for_each(|f| delete(local::cache_dir().join(f)));
        if gone.b("data") {
            c.kept.state.iter().for_each(|f| delete(local::state_dir().join(f)));
            c.kept.data.iter().for_each(|f| delete(api::data_dir().join(f)));
            c.kept.choices.iter().for_each(|k| local::unset(k));
            sql.extend(c.kept.sql);
            let uses = |id: &str| choice(id).is_some_and(|c| c.parts.contains(&"anilist"));
            if uses(c.id) && !now.iter().any(|n| uses(n)) {
                sql.extend(catalogue::ANILIST_KEPT);
            }
        }
    }
    if !sql.is_empty() && api::data_dir().join("tubcal.db").is_file() {
        // the list stays, so the next start tries again
        let Ok(b) = crate::backend::Backend::open(&api::data_dir(), true) else { return };
        let db = b.db();
        for s in sql {
            let _ = db.execute(s, []);
        }
        // the freed pages still hold what was deleted
        let _ = db.execute_batch("VACUUM");
    }
    local::unset("modules_going");
}

/// Parts nothing chosen uses, and older versions of the ones in use.
fn prune() {
    let Some(m) = manifest() else { return };
    let used = parts_of(chosen().unwrap_or_default().iter().map(String::as_str));
    std::thread::spawn(move || prune_in(&store(), m, &used));
}

fn prune_in(store: &Path, m: &Manifest, used: &[&str]) {
    let Ok(parts) = std::fs::read_dir(store) else { return };
    for dir in parts.flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        // only folders this file makes
        let known = m.parts.contains_key(&name) || choice(&name).is_some();
        if !known || !dir.path().is_dir() {
            continue;
        }
        let keep = m.parts.get(&name).filter(|_| used.contains(&name.as_str())).map(|p| place_of(store, &name, p));
        match keep {
            None => {
                let _ = std::fs::remove_dir_all(dir.path());
            }
            // the old one stays until the new one is here
            Some(keep) if keep.is_dir() => {
                for old in std::fs::read_dir(dir.path()).into_iter().flatten().flatten().filter(|o| o.path() != keep) {
                    let _ = std::fs::remove_dir_all(old.path());
                }
            }
            Some(_) => {}
        }
    }
}

// ── starting again ──────────────────────────────────────────────────────────

pub(crate) fn restarting() -> bool {
    RESTART.with(Cell::get)
}

/// Tubcal again, in place of this one. The window is closed by now.
pub(crate) fn restart_now() -> anyhow::Result<()> {
    // a new version that's waiting goes in on the way
    if crate::update::on_exit(true) {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    let exe = crate::appimage::appimage().unwrap_or(exe);
    let mut again = std::process::Command::new(exe);
    #[cfg(debug_assertions)]
    crate::devtools::hand_over(&mut again);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(again.exec().into())
    }
    #[cfg(not(unix))]
    {
        // it waits for this one to end: one Tubcal at a time
        again.env("TUBCAL_AFTER", std::process::id().to_string()).spawn()?;
        Ok(())
    }
}

// ── from a script ───────────────────────────────────────────────────────────

/// `--modules videos,news` (or `all`, or `none`): choose and download with
/// nothing on screen.
pub(crate) fn from_script(list: Option<std::ffi::OsString>) -> anyhow::Result<()> {
    let names = ROOMS.iter().map(|c| c.id).collect::<Vec<_>>().join(", ");
    let list = list.and_then(|l| l.into_string().ok()).ok_or_else(|| anyhow::anyhow!("Name the modules: {names}; or all, or none."))?;
    let m = manifest().ok_or_else(|| anyhow::anyhow!("This Tubcal was built from the repository; it uses the modules built beside it."))?;
    let ids: Vec<String> = match list.trim() {
        "all" => ROOMS.iter().map(|c| c.id.to_string()).collect(),
        "none" | "" => Vec::new(),
        l => l.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
    };
    if let Some(odd) = ids.iter().find(|id| choice(id).is_none()) {
        anyhow::bail!("There's no module called {odd}. There are: {names}.");
    }
    let mut short = Vec::new();
    for id in missing(m, &ids) {
        let part = m.parts.get(id).ok_or_else(|| anyhow::anyhow!("modules.json doesn't list {id}."))?;
        println!("{id} ({})", size_words(part.size));
        if let Err(e) = bring(&store(), id, part, &m.from, &|_| {}) {
            eprintln!("  {e}");
            short.push(id);
        }
    }
    choose(&ids);
    prune_in(&store(), m, &parts_of(ids.iter().map(String::as_str)));
    anyhow::ensure!(short.is_empty(), "Not everything came: {}. Tubcal gets the rest when it opens.", short.join(", "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            out.start_file(*name, zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
            out.write_all(bytes).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn part(file: &str, bytes: &[u8], room: u64) -> Part {
        let sha256 = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        Part { file: file.into(), sha256, size: bytes.len() as u64, room }
    }

    #[test]
    fn a_part_comes_whole_or_not_at_all() {
        let root = tempfile::tempdir().unwrap();
        let (from, store) = (root.path().join("from"), root.path().join("store"));
        std::fs::create_dir(&from).unwrap();
        let good = zip_of(&[("libtubcal_news.so", b"code"), ("data/list.txt", b"x")]);
        std::fs::write(from.join("news.zip"), &good).unwrap();
        let p = part("news.zip", &good, 5);
        let from_s = from.to_str().unwrap();
        let seen = Cell::new(0);
        bring(&store, "news", &p, from_s, &|n| seen.set(n)).unwrap();
        assert_eq!(seen.get(), good.len() as u64);
        let dir = place_of(&store, "news", &p);
        assert_eq!(std::fs::read(dir.join("libtubcal_news.so")).unwrap(), b"code");
        assert_eq!(std::fs::read(dir.join("data/list.txt")).unwrap(), b"x");
        assert_eq!(std::fs::read_dir(store.join("news")).unwrap().count(), 1, "nothing left over");

        // one byte off, too short, too long, bigger inside than it says
        let mut other = good.clone();
        *other.last_mut().unwrap() ^= 1;
        std::fs::write(from.join("bad.zip"), &other).unwrap();
        let mut bad = Part { file: "bad.zip".into(), ..part("", &good, 5) };
        for want in [bad.clone(), Part { size: bad.size + 1, ..bad.clone() }, Part { size: 10, ..bad.clone() }] {
            bad = want;
            assert!(bring(&store, "films", &bad, from_s, &|_| {}).is_err());
        }
        assert!(bring(&store, "films", &Part { room: 4, ..p.clone() }, from_s, &|_| {}).is_err());
        assert_eq!(std::fs::read_dir(store.join("films")).unwrap().count(), 0);
    }

    #[test]
    fn a_part_stays_in_its_folder() {
        let root = tempfile::tempdir().unwrap();
        let bytes = zip_of(&[("../out.txt", b"x")]);
        let file = root.path().join("f");
        std::fs::write(&file, bytes).unwrap();
        let to = root.path().join("to");
        std::fs::create_dir(&to).unwrap();
        assert!(unpack(std::fs::File::open(file).unwrap(), &to, 100).is_err());
        assert!(!root.path().join("out.txt").exists());
    }

    #[test]
    fn only_what_is_used_is_kept() {
        let root = tempfile::tempdir().unwrap();
        let store = root.path();
        let m = Manifest { system: "x".into(), from: String::new(), parts: ["news", "mail", "mpv"].map(|id| (id.to_string(), part("f", id.as_bytes(), 1))).into() };
        let at = |id: &str| place_of(store, id, &m.parts[id]);
        for dir in [at("news"), store.join("news/old"), at("mail"), store.join("mpv/old"), store.join("yours")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        prune_in(store, &m, &["news", "mpv"]);
        assert!(at("news").is_dir() && !store.join("news/old").exists());
        assert!(!store.join("mail").exists());
        assert!(store.join("mpv/old").is_dir(), "until the new one is here");
        assert!(store.join("yours").is_dir());
    }

    #[test]
    fn a_list_with_odd_names_is_refused() {
        let entry = |file: &str, sha: &str| json!({ "parts": { "news": { "file": file, "sha256": sha, "size": 1, "unpacked": 1 } } });
        let sha = "a".repeat(64);
        assert!(Manifest::read(&entry("news.zip", &sha)).is_some());
        for (file, sha) in [("../news.zip", sha.as_str()), ("a/b.zip", &sha), ("", &sha), ("news.zip", "abc")] {
            assert!(Manifest::read(&entry(file, sha)).is_none());
        }
    }
}
