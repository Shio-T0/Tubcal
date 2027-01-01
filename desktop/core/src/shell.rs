//! What a module plugs into. Each room is a library of its own that Tubcal
//! loads when it's on this computer. It hands over a `Module`: which routes and
//! keys it answers, its pages, and what to do at the moments that matter. The
//! window, the sidebar, Settings, the keys and Saved only ever talk to modules
//! through here, so nothing in the core names a room's code.

use crate::backend::Backend;
use crate::{AppState, Letter, Nav, Room, Section, Shell, StripPlace, catalogue, local, ui};
use serde_json::Value;
use slint::{ComponentFactory, ComponentHandle, Model, ModelRc, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The sidebar's width, and the height of what plays along the foot.
pub const STRIP: f32 = 76.0;

/// What a module answers to. All of it is fixed while Tubcal runs.
#[derive(Default)]
pub struct Info {
    /// Its name in the catalogue: "videos".
    pub id: &'static str,
    /// The first words of its routes: `title` for `title:21`.
    pub pages: &'static [&'static str],
    /// The pages that are tabs of the room: moving between them isn't a step
    /// Back would undo.
    pub tabs: &'static [&'static str],
    /// `g`, then this letter: where it goes, and what that is in words.
    pub letters: &'static [(&'static str, &'static str, &'static str)],
    /// Its sections of Settings.
    pub settings: &'static [&'static str],
}

/// What a module's place in the window says at the moment.
#[derive(Default)]
pub struct Glance {
    /// Beside the room's name in the sidebar: what's new.
    pub note: String,
    /// It has a list for the sidebar.
    pub side: bool,
    /// It has something along the window's foot.
    pub strip: bool,
    /// How each of its sections of Settings is set, in a line.
    pub states: Vec<String>,
}

/// Opens what a module keeps, off the interface thread, once the database is.
pub type Opener = fn(&'static Backend) -> Result<(), String>;

/// A room, or a part rooms share. Every step has a quiet default.
pub trait Module {
    fn info(&self) -> &'static Info;

    // ── life ──
    /// The interface is up; the database isn't yet.
    fn init(&self) {}
    fn opener(&self) -> Option<Opener> {
        None
    }
    /// The database is open.
    fn start(&self) {}
    /// Once a minute.
    fn minute(&self) {}
    /// Tubcal is closing.
    fn shutdown(&self) {}
    /// It's about to be taken off this computer with everything it kept. Files,
    /// tables and choices go by the catalogue; this is for what isn't there (a
    /// password in the system's keyring).
    fn forget(&self) {}

    // ── the window ──
    fn page(&self) -> ComponentFactory {
        Default::default()
    }
    fn side(&self) -> ComponentFactory {
        Default::default()
    }
    fn over(&self) -> Option<ComponentFactory> {
        None
    }
    fn strip(&self) -> Option<ComponentFactory> {
        None
    }
    fn strip_height(&self) -> f32 {
        STRIP
    }
    fn settings(&self, _section: &str) -> ComponentFactory {
        Default::default()
    }
    fn glance(&self) -> Glance {
        Glance::default()
    }

    // ── where you are ──
    /// One of its routes is on screen. `again`: it already was.
    fn show(&self, _route: &str, _again: bool) {}
    /// You went to another room.
    fn left(&self) {}
    /// You went to another page.
    fn page_left(&self, _page: &str) {}
    /// Back, before the window goes anywhere. True: it's been dealt with.
    fn back(&self) -> bool {
        false
    }
    /// One of its sections of Settings is on screen.
    fn settings_shown(&self, _section: &str) {}

    // ── keys ──
    /// Before anyone else: something of the module's is over the window. `None`
    /// leaves the key to the others.
    fn grab(&self, _text: &str, _ctrl: bool, _shift: bool) -> Option<bool> {
        None
    }
    /// In its room.
    fn key(&self, _text: &str, _shift: bool) -> bool {
        false
    }
    /// In any room, when nobody else wanted it.
    fn elsewhere(&self, _text: &str) -> bool {
        false
    }

    // ── what happens elsewhere ──
    /// An entry went on Saved, or came off.
    fn saved_changed(&self, _id: &str) {}
    /// Open a saved entry of its own. False: it isn't, or it can't.
    fn open_saved(&self, _item: &Value) -> bool {
        false
    }
    /// Which modules are here changed (also at the start, once all are in).
    fn arranged(&self) {}
    /// The settings in the database arrived, or were put back.
    fn settings_changed(&self) {}
    /// A private session began, or ended.
    fn private_changed(&self, _on: bool) {}
    /// Your places in what you play arrived.
    fn progress_loaded(&self) {}
    /// An AniList account was linked, or unlinked.
    fn account_changed(&self) {}
    /// Another module (`who`) starts to sound: one thing at a time.
    fn sound_started(&self, _who: &str) {}
    /// What it plays now, or has paused.
    fn playing(&self) -> Option<Playing> {
        None
    }
    /// Does something to what it plays, and says what became of it. None: it plays
    /// nothing.
    fn control(&self, _what: &Control) -> Option<Result<String, String>> {
        None
    }
    /// You follow a channel, or stopped. True: it brings the list up to date
    /// itself, and then says so.
    fn follows_changed(&self, done: Box<dyn FnOnce()>) -> Option<Box<dyn FnOnce()>> {
        Some(done)
    }
    /// A picture this module keeps or fetches in its own way.
    fn pictures(&self) -> Option<crate::images::Source> {
        None
    }
    /// What it can tell the Assistant, if it holds anything (ask.rs).
    fn knows(&self) -> Option<&'static dyn crate::ask::Source> {
        None
    }
    /// What it keeps in step with a phone (share.rs).
    fn shares(&self) -> Option<&'static crate::share::Shared> {
        None
    }
    /// A sign-in a phone may use too, when somebody asks for it there: `{client,
    /// token, until}`.
    fn lend(&self, _what: &str) -> Option<Value> {
        None
    }
    /// The Assistant, asked from a phone (far.rs).
    fn answers(&self) -> Option<&'static dyn crate::far::Answers> {
        None
    }
    /// A line of a development script (devtools.rs).
    fn drive(&self, _cmd: &str, _arg: &str) -> bool {
        false
    }
}

/// What a module plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub title: String,
    /// Whose it is: a channel, a show.
    pub from: String,
    /// In seconds; the length is 0 when it has none (a live stream).
    pub at: f64,
    pub long: f64,
    pub paused: bool,
}

/// What can be done to it, whoever plays it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Pause,
    Go,
    /// Ends it, and closes the player.
    Close,
    Next,
    Again,
    /// To a time, or on (back, below 0) by some seconds.
    To(f64),
    By(f64),
    /// 0 to 1, or more and less of it.
    Volume(f64),
    Louder(f64),
    Mute(bool),
    Speed(f64),
    Small,
    Large,
    Full(bool),
}

/// What plays in Tubcal: what's heard, else what's paused.
pub fn playing() -> Option<(&'static dyn Module, Playing)> {
    let all: Vec<_> = all().into_iter().filter_map(|m| m.playing().map(|p| (m, p))).collect();
    let i = all.iter().position(|(_, p)| !p.paused).unwrap_or(0);
    all.into_iter().nth(i)
}

/// What a module's library hands over (`tubcal_module`).
pub type Entry = fn() -> Box<dyn Module>;

thread_local! {
    static MODULES: RefCell<Vec<&'static dyn Module>> = const { RefCell::new(Vec::new()) };
    static ROOMS: RefCell<Option<Rc<VecModel<Room>>>> = const { RefCell::new(None) };
    static PAGE_OF: Cell<&'static str> = const { Cell::new("") };
}

fn shell() -> Shell<'static> {
    ui().global::<Shell>()
}

/// Every module here, in the catalogue's order.
pub fn all() -> Vec<&'static dyn Module> {
    MODULES.with(|m| m.borrow().clone())
}

pub fn has(id: &str) -> bool {
    find(id).is_some()
}

pub fn find(id: &str) -> Option<&'static dyn Module> {
    all().into_iter().find(|m| m.info().id == id)
}

/// Which module a route belongs to.
pub fn of_page(page: &str) -> Option<&'static dyn Module> {
    all().into_iter().find(|m| m.info().pages.contains(&page))
}

pub fn is_tab(page: &str) -> bool {
    page == "settings" || all().iter().any(|m| m.info().tabs.contains(&page))
}

/// Where Tubcal opens: the first room here, or the list of modules.
pub fn home() -> String {
    catalogue::ROOMS
        .iter()
        .find(|r| !r.home.is_empty() && has(r.id))
        .map(|r| r.home.to_string())
        .unwrap_or_else(|| "settings:modules".into())
}

/// Put a module in: its shapes are made and its place in the window opens.
/// Nothing it keeps is read yet.
pub fn add(module: Box<dyn Module>) {
    let module: &'static dyn Module = Box::leak(module);
    if has(module.info().id) {
        return;
    }
    MODULES.with(|m| {
        let mut m = m.borrow_mut();
        m.push(module);
        m.sort_by_key(|m| catalogue::place(m.info().id));
    });
    if let Some(source) = module.pictures() {
        crate::images::add_source(source);
    }
    module.init();
}

/// The window's lists, from what's here. Called once every module is in, and
/// again when one is added.
pub fn arrange() {
    let s = shell();
    let icons = ui().global::<crate::Icons>();
    let mut rooms: Vec<Room> = catalogue::ROOMS
        .iter()
        .filter(|r| !r.home.is_empty())
        .filter_map(|r| find(r.id).map(|m| (r, m)))
        .map(|(r, m)| Room { id: r.id.into(), name: r.name.into(), icon: (r.icon)(&icons), route: r.home.into(), note: m.glance().note.into(), ..Room::default() })
        .chain([crate::sidebar::saved_room(&icons)])
        .collect();
    crate::sidebar::fill(&mut rooms);
    let rooms = Rc::new(VecModel::from(rooms));
    s.set_rooms(rooms.clone().into());
    ROOMS.with(|r| *r.borrow_mut() = Some(rooms));
    crate::sidebar::place();
    s.set_strips(list(all().iter().filter_map(|m| m.strip()).collect()));
    s.set_overs(list(all().iter().filter_map(|m| m.over()).collect()));
    let mut letters: Vec<Letter> = all()
        .iter()
        .flat_map(|m| m.info().letters.iter())
        .map(|(key, _, text)| Letter { key: (*key).into(), text: (*text).into() })
        .collect();
    letters.push(Letter { key: "s".into(), text: "Saved".into() });
    letters.push(Letter { key: ",".into(), text: "Settings".into() });
    s.set_letters(list(letters));
    let st = ui().global::<AppState>();
    st.set_has_videos(has("videos"));
    st.set_has_anime(has("anime"));
    st.set_has_films(has("films"));
    st.set_has_read(has("read"));
    st.set_has_podcasts(has("podcasts"));
    st.set_has_news(has("news"));
    st.set_has_mail(has("mail"));
    st.set_has_chat(has("chat"));
    st.set_has_calendar(has("calendar"));
    st.set_has_games(has("games"));
    st.set_has_assistant(has("assistant"));
    st.set_has_player(has("player"));
    crate::settings::arrange();
    strips();
    for m in all() {
        m.arranged();
    }
}

/// `who` starts to sound: everything else is quiet meanwhile.
pub fn sounds(who: &str) {
    all().iter().for_each(|m| m.sound_started(who));
}

fn list<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

/// The last module's is at the very foot (the player's), and another that's shown
/// too stands on it.
fn strips() {
    let mut up = 0.0;
    let mut places: Vec<StripPlace> = all()
        .iter()
        .filter(|m| m.strip().is_some())
        .rev()
        .map(|m| {
            let height = m.strip_height();
            let place = StripPlace { up, height };
            if m.glance().strip {
                up += height;
            }
            place
        })
        .collect();
    places.reverse();
    let s = shell();
    if s.get_strip_places().iter().ne(places.iter().cloned()) {
        s.set_strip_places(list(places));
    }
    ui().global::<AppState>().set_strip(up);
}

/// A module's host says its note, its list, its strip or its settings changed.
pub fn told(id: &str) {
    let Some(m) = find(id) else { return };
    let glance = m.glance();
    if let Some(rooms) = ROOMS.with(|r| r.borrow().clone()) {
        for i in 0..rooms.row_count() {
            let Some(mut row) = rooms.row_data(i) else { continue };
            if row.id == id && row.note != glance.note.as_str() {
                row.note = glance.note.as_str().into();
                rooms.set_row_data(i, row);
            }
        }
    }
    if ui().global::<Nav>().get_section() == id {
        shell().set_side_shown(glance.side);
    }
    crate::settings::states(m.info(), &glance.states);
    strips();
}

/// The sidebar's rows: every room here, and Saved.
pub(crate) fn rooms() -> Option<Rc<VecModel<Room>>> {
    ROOMS.with(|r| r.borrow().clone())
}

/// The room on screen changed: its page and its list in the sidebar.
pub fn section_shown(section: &str) {
    crate::sidebar::section_changed();
    let m = find(section);
    let id = m.map(|m| m.info().id).unwrap_or("");
    if PAGE_OF.with(|p| p.replace(id)) == id {
        return;
    }
    let s = shell();
    match m {
        Some(m) => {
            s.set_page(m.page());
            s.set_side(m.side());
            s.set_side_shown(m.glance().side);
        }
        None => {
            s.set_side_shown(false);
            s.set_side(Default::default());
            s.set_page(Default::default());
        }
    }
}

/// Settings' sections, in order: the window's own, and each module's between.
pub fn sections() -> Vec<Section> {
    let icons = ui().global::<crate::Icons>();
    let mut out: Vec<Section> = Vec::new();
    for s in catalogue::SECTIONS {
        let owner = all().into_iter().find(|m| m.info().settings.contains(&s.key));
        if !s.own && owner.is_none() {
            continue;
        }
        let state = owner
            .and_then(|m| m.info().settings.iter().position(|k| *k == s.key).and_then(|i| m.glance().states.into_iter().nth(i)))
            .unwrap_or_default();
        out.push(Section {
            key: s.key.into(),
            name: s.name.into(),
            icon: (s.icon)(&icons),
            number: format!("{:02}", out.len() + 1).into(),
            state: state.into(),
            apart: s.apart,
        });
    }
    out
}

/// A private session, for modules that ask.
pub fn private() -> bool {
    local::private()
}

/// A module's own shapes: `ui()` gives them, as the window's `ui()` gives the
/// window's. The component is called `Host` in the module's main.slint; it's
/// never shown.
#[macro_export]
macro_rules! host {
    ($id:literal) => {
        thread_local! {
            static HOST: std::cell::Cell<Option<&'static Host>> = const { std::cell::Cell::new(None) };
        }

        /// The module's shapes. They live as long as the app does.
        pub fn ui() -> &'static Host {
            HOST.with(|h| h.get()).expect("the module is in")
        }

        pub(crate) fn open_host() {
            let window = $crate::ui();
            let host = Host::new_hidden(slint::ComponentHandle::window(window), window.shared_globals()).expect("the module's shapes");
            HOST.with(|h| h.set(Some(Box::leak(Box::new(host)))));
            ui().on_told(|| $crate::shell::told($id));
        }

        /// What the host says about the module's place in the window.
        pub(crate) fn glance() -> $crate::shell::Glance {
            let h = ui();
            $crate::shell::Glance {
                note: h.get_note().into(),
                side: h.get_side(),
                strip: h.get_strip(),
                states: vec![h.get_state().into(), h.get_state_2().into()],
            }
        }
    };
}

/// One of a module's views, for the window to place.
#[macro_export]
macro_rules! view {
    ($view:ident) => {
        slint::ComponentFactory::new(|ctx| {
            $view::new_view(ctx.parent_item_tree, ctx.parent_item_tree_index, ui().shared_globals())
                .inspect_err(|e| eprintln!("tubcal: {}: {e}", stringify!($view)))
                .ok()
        })
    };
}
