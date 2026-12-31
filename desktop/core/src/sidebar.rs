//! The sidebar's rooms in groups of your own: a quiet name over a few rooms, or
//! only a line between them. A room is dragged to another place, a group folds
//! away under its name, and Settings → Appearance arranges it all by the keys.
//! Kept in desktop.json (`sidebar`); until you change something, the groups are
//! the ones Tubcal comes with, so those can change with a new version.
//!
//! The arrangement names every room there is, here or not, so one that's added
//! again comes back to where you had it. What's shown is worked out from it each
//! time (`lay`): the host places every row, and the rows glide to their places.
//!
//! Its edge is drawn with the pointer (`drawn_to`), and past the narrowest only the
//! icons are left (`side_width` and `side_icons` in desktop.json).

use crate::{AppState, Arrangement, Nav, Room, SideGroup, SideLine, catalogue, local, shell, toast, ui};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Saved is listed like a room, though the window has it.
pub const SAVED: &str = "saved";

/// A group's name as it's given to a new one.
const NEW_NAME: &str = "New group";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    /// Empty: only a line over its rooms.
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
    #[serde(default)]
    pub rooms: Vec<String>,
}

impl Group {
    fn named(&self) -> bool {
        !self.name.is_empty()
    }
}

fn group(name: &str, rooms: &[&str]) -> Group {
    Group { name: name.into(), folded: false, rooms: rooms.iter().map(|r| r.to_string()).collect() }
}

/// How the sidebar comes.
pub fn defaults() -> Vec<Group> {
    vec![
        group("Watch", &["videos", "anime", "films"]),
        group("Read and listen", &["read", "news", "podcasts"]),
        group("Keep in touch", &["mail", "calendar", "chat"]),
        group("", &["games", "assistant", SAVED]),
    ]
}

/// Every place the sidebar can list, here or not.
pub fn known() -> Vec<&'static str> {
    catalogue::ROOMS.iter().filter(|r| !r.home.is_empty()).map(|r| r.id).chain([SAVED]).collect()
}

/// A name as it's kept: one line, no marks that move the cursor, not too long.
pub fn clean_name(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(40).collect()
}

/// Every room in the arrangement once, and only rooms there are. One it doesn't
/// name yet goes after the one before it as Tubcal comes.
pub fn whole(mut groups: Vec<Group>, known: &[&str]) -> Vec<Group> {
    let mut placed: Vec<String> = Vec::new();
    for g in &mut groups {
        g.name = clean_name(&g.name);
        g.rooms.retain(|id| {
            let keep = known.contains(&id.as_str()) && !placed.contains(id);
            if keep {
                placed.push(id.clone());
            }
            keep
        });
    }
    let mut order: Vec<String> = Vec::new();
    for id in defaults().into_iter().flat_map(|g| g.rooms).chain(known.iter().map(|k| k.to_string())) {
        if known.contains(&id.as_str()) && !order.contains(&id) {
            order.push(id);
        }
    }
    for (i, id) in order.iter().enumerate() {
        if placed.contains(id) {
            continue;
        }
        match order[..i].iter().rev().find_map(|before| find(&groups, before)) {
            Some((g, at)) => groups[g].rooms.insert(at + 1, id.clone()),
            None => {
                if groups.is_empty() {
                    groups.push(Group::default());
                }
                groups[0].rooms.insert(0, id.clone());
            }
        }
        placed.push(id.clone());
    }
    groups
}

/// Which group a room is in, and where.
fn find(groups: &[Group], id: &str) -> Option<(usize, usize)> {
    groups.iter().enumerate().find_map(|(g, gr)| gr.rooms.iter().position(|r| r == id).map(|at| (g, at)))
}

/// A line that lost its last room goes; a named group stays until you take it away.
fn tidy(groups: &mut Vec<Group>) {
    if groups.len() > 1 {
        groups.retain(|g| g.named() || !g.rooms.is_empty());
    }
}

// ── where everything goes ───────────────────────────────────────────────────

pub const ROOM: f32 = 40.0;
const GAP: f32 = 2.0;
const HEAD: f32 = 22.0;
const BEFORE_HEAD: f32 = 10.0;
const LINE: f32 = 15.0;

/// Where a room is in the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub y: f32,
    pub shown: bool,
    pub group: usize,
    /// The first room shown in its group.
    pub leads: bool,
}

/// Where a group's heading is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Head {
    pub y: f32,
    pub height: f32,
    pub shown: bool,
    /// Its rooms that are folded away.
    pub away: usize,
}

#[derive(Debug, Default)]
pub struct Laid {
    pub heads: Vec<Head>,
    pub spots: HashMap<String, Spot>,
    pub height: f32,
}

/// A group is listed in Settings while it has a room here, or none at all yet.
fn listed(g: &Group, here: &dyn Fn(&str) -> bool) -> bool {
    g.rooms.is_empty() || g.rooms.iter().any(|r| here(r))
}

/// The list as it's drawn. A folded group keeps the room you're in shown under
/// its name; `held` is the room being dragged, shown wherever it's held. With only
/// the `icons` there are no names to fold under: lines, and every room.
pub fn lay(groups: &[Group], here: &dyn Fn(&str) -> bool, active: &str, held: Option<&str>, icons: bool) -> Laid {
    let mut out = Laid::default();
    let mut y = 0.0;
    let mut first = true;
    for (gi, g) in groups.iter().enumerate() {
        let named = g.named() && !icons;
        let rooms: Vec<&String> = g.rooms.iter().filter(|r| here(r) || held == Some(r.as_str())).collect();
        // a line with nothing under it isn't drawn; an empty name is a place to drag to
        if rooms.is_empty() && !(named && g.rooms.is_empty()) {
            out.heads.push(Head { y, ..Head::default() });
            continue;
        }
        let height = match (named, first) {
            (true, true) => HEAD,
            (true, false) => {
                y += BEFORE_HEAD;
                HEAD
            }
            (false, true) => 0.0,
            (false, false) => LINE,
        };
        let head_y = y;
        y += height + if named { GAP } else { 0.0 };
        let mut away = 0;
        let mut leads = true;
        for id in rooms {
            let open = !(g.folded && named) || id == active || held == Some(id.as_str());
            if open {
                out.spots.insert(id.clone(), Spot { y, shown: true, group: gi, leads });
                y += ROOM + GAP;
                leads = false;
            } else {
                out.spots.insert(id.clone(), Spot { y: head_y, shown: false, group: gi, leads: false });
                away += 1;
            }
        }
        out.heads.push(Head { y: head_y, height, shown: true, away });
        first = false;
    }
    out.height = (y - GAP).max(0.0);
    out
}

/// The arrangement with `held` put down where its top is nearest `top`.
pub fn held_at(groups: &[Group], held: &str, top: f32, here: &dyn Fn(&str) -> bool, active: &str, icons: bool) -> Vec<Group> {
    let before = lay(groups, here, active, None, icons);
    let mut rest = groups.to_vec();
    rest.iter_mut().for_each(|g| g.rooms.retain(|r| r != held));
    let mut best: Option<(f32, Vec<Group>)> = None;
    for gi in 0..rest.len() {
        if !before.heads.get(gi).is_some_and(|h| h.shown) {
            continue;
        }
        for at in 0..=rest[gi].rooms.len() {
            let mut t = rest.clone();
            t[gi].rooms.insert(at, held.to_string());
            let Some(spot) = lay(&t, here, active, Some(held), icons).spots.get(held).copied() else { continue };
            let off = (spot.y - top).abs();
            if best.as_ref().is_none_or(|(b, _)| off < *b) {
                best = Some((off, t));
            }
        }
    }
    best.map(|(_, t)| t).unwrap_or_else(|| groups.to_vec())
}

/// A room one place up (`by` < 0) or down, into the group beside it at the ends.
pub fn step(groups: &mut Vec<Group>, id: &str, by: i32, here: &dyn Fn(&str) -> bool) -> bool {
    let Some((gi, at)) = find(groups, id) else { return false };
    let rooms = &groups[gi].rooms;
    let near = if by < 0 { (0..at).rev().find(|&q| here(&rooms[q])) } else { (at + 1..rooms.len()).find(|&q| here(&rooms[q])) };
    if let Some(q) = near {
        let r = groups[gi].rooms.remove(at);
        groups[gi].rooms.insert(q, r);
        return true;
    }
    let other = if by < 0 { (0..gi).rev().find(|&g| listed(&groups[g], here)) } else { (gi + 1..groups.len()).find(|&g| listed(&groups[g], here)) };
    let Some(g) = other else { return false };
    let r = groups[gi].rooms.remove(at);
    if by < 0 { groups[g].rooms.push(r) } else { groups[g].rooms.insert(0, r) }
    tidy(groups);
    true
}

/// A group one place up or down, past the ones that aren't shown.
pub fn step_group(groups: &mut [Group], gi: usize, by: i32, here: &dyn Fn(&str) -> bool) -> bool {
    if gi >= groups.len() {
        return false;
    }
    let other = if by < 0 { (0..gi).rev().find(|&g| listed(&groups[g], here)) } else { (gi + 1..groups.len()).find(|&g| listed(&groups[g], here)) };
    let Some(g) = other else { return false };
    groups.swap(gi, g);
    true
}

/// A new group from this room on: it and the rooms after it in its group.
/// Returns the new group's place.
pub fn split(groups: &mut Vec<Group>, id: &str, name: &str) -> Option<usize> {
    let (gi, at) = find(groups, id)?;
    if at == 0 {
        return None;
    }
    let rooms = groups[gi].rooms.split_off(at);
    groups.insert(gi + 1, Group { name: clean_name(name), folded: false, rooms });
    Some(gi + 1)
}

/// A room to the end of another group.
pub fn move_to(groups: &mut Vec<Group>, id: &str, to: usize) -> bool {
    let Some((gi, at)) = find(groups, id) else { return false };
    if to >= groups.len() || to == gi {
        return false;
    }
    let r = groups[gi].rooms.remove(at);
    groups[to].rooms.push(r);
    tidy(groups);
    true
}

/// A group taken away: its rooms join the one above it (the first's, the one
/// below). Returns the name of the group they joined.
pub fn remove_group(groups: &mut Vec<Group>, gi: usize, here: &dyn Fn(&str) -> bool) -> Option<String> {
    if gi >= groups.len() || groups.len() < 2 {
        return None;
    }
    let up = (0..gi).rev().find(|&g| listed(&groups[g], here)).or(gi.checked_sub(1));
    let gone = groups.remove(gi);
    let joined = match up {
        Some(g) => {
            groups[g].rooms.extend(gone.rooms);
            g
        }
        None => {
            let g = (0..groups.len()).find(|&g| listed(&groups[g], here)).unwrap_or(0);
            let below = std::mem::take(&mut groups[g].rooms);
            groups[g].rooms = gone.rooms.into_iter().chain(below).collect();
            g
        }
    };
    let name = groups[joined].name.clone();
    tidy(groups);
    Some(name)
}

// ── how wide it is ──────────────────────────────────────────────────────────

/// As it comes, the widest it's drawn, and what the page keeps beside it.
const USUAL: f32 = 252.0;
const WIDEST: f32 = 420.0;
const PAGE: f32 = 648.0;
/// How far past its narrowest the edge goes before only the icons are left.
const PAST: f32 = 40.0;

/// Its width with the edge held at `to`, in a window this wide. None: narrower
/// than the names need, so only the icons.
pub fn drawn_to(to: f32, least: f32, window: f32) -> Option<f32> {
    (to >= least - PAST).then(|| to.clamp(least, WIDEST.min(window - PAGE).max(least)).round())
}

// ── on the screen ───────────────────────────────────────────────────────────

thread_local! {
    static GROUPS: RefCell<Vec<Group>> = const { RefCell::new(Vec::new()) };
    /// The room being dragged, and the arrangement as it would be if let go now.
    static HELD: RefCell<Option<(String, Vec<Group>)>> = const { RefCell::new(None) };
    static HEADS: RefCell<Option<Rc<VecModel<SideGroup>>>> = const { RefCell::new(None) };
    static LINES: RefCell<Option<Rc<VecModel<SideLine>>>> = const { RefCell::new(None) };
}

fn side() -> Arrangement<'static> {
    ui().global::<Arrangement>()
}

fn here(id: &str) -> bool {
    id == SAVED || shell::has(id)
}

fn groups() -> Vec<Group> {
    GROUPS.with(|g| g.borrow().clone())
}

fn stored() -> Vec<Group> {
    let v = local::get("sidebar");
    let groups = v.get("groups").cloned().and_then(|g| serde_json::from_value::<Vec<Group>>(g).ok()).unwrap_or_else(defaults);
    whole(groups, &known())
}

/// A change you made: kept, and shown.
fn change(f: impl FnOnce(&mut Vec<Group>) -> bool) -> bool {
    let mut gs = groups();
    if !f(&mut gs) {
        return false;
    }
    let gs = whole(gs, &known());
    local::set("sidebar", serde_json::json!({ "groups": gs }));
    GROUPS.with(|g| *g.borrow_mut() = gs);
    place();
    true
}

pub fn init() {
    GROUPS.with(|g| *g.borrow_mut() = stored());
    let s = side();
    s.set_width(kept_width());
    s.set_narrow(local::get("side_icons").as_bool() == Some(true));
    s.on_draw(|to| {
        let s = side();
        match drawn_to(to, s.get_least(), ui().global::<AppState>().get_window_width()) {
            Some(width) => {
                s.set_width(width);
                narrow(false);
            }
            // opened again, it's as wide as it was before
            None => {
                s.set_width(kept_width());
                narrow(true);
            }
        }
    });
    s.on_drawn(keep_width);
    s.on_set_narrow(|on| {
        narrow(on);
        keep_width();
    });
    s.on_usual_width(|| {
        side().set_width(USUAL);
        narrow(false);
        keep_width();
    });
    s.on_hold(|id, top| {
        let laid = held_at(&groups(), &id, top, &here, &active(), side().get_narrow());
        HELD.with(|h| *h.borrow_mut() = Some((id.to_string(), laid)));
        place();
    });
    s.on_drop(|id| {
        let held = HELD.with(|h| h.borrow_mut().take());
        match held {
            Some((who, mut laid)) if who == id.as_str() => {
                tidy(&mut laid);
                if !change(move |gs| {
                    let moved = *gs != laid;
                    *gs = laid;
                    moved
                }) {
                    place();
                }
            }
            _ => place(),
        }
    });
    s.on_fold(|gi| {
        change(|gs| match gs.get_mut(gi as usize) {
            Some(g) if g.named() => {
                g.folded = !g.folded;
                true
            }
            _ => false,
        });
    });
    s.on_split(|id, line| {
        let mut at = None;
        change(|gs| {
            at = split(gs, &id, if line { "" } else { NEW_NAME });
            at.is_some()
        });
        if let (Some(at), false) = (at, line) {
            rename_soon(at as i32);
        }
    });
    s.on_rename_soon(rename_soon);
    s.on_move_to(|id, gi| {
        change(|gs| move_to(gs, &id, gi as usize));
    });
    s.on_step(|id, by| {
        change(|gs| step(gs, &id, by, &here));
    });
    s.on_rename(|gi, name| {
        let name = clean_name(&name);
        change(|gs| match gs.get_mut(gi as usize) {
            Some(g) if g.name != name => {
                g.name = name;
                true
            }
            _ => false,
        });
    });
    s.on_step_group(|gi, by| {
        change(|gs| step_group(gs, gi as usize, by, &here));
    });
    s.on_add_group(|| {
        let mut at = 0;
        change(|gs| {
            gs.push(Group { name: NEW_NAME.into(), ..Group::default() });
            at = gs.len() - 1;
            true
        });
        side().set_renaming(at as i32);
    });
    s.on_remove_group(|gi| {
        let before = groups();
        let mut joined = None;
        change(|gs| {
            joined = remove_group(gs, gi as usize, &here);
            joined.is_some()
        });
        if let Some(name) = joined {
            let to = if name.is_empty() { "the ones beside them".to_string() } else { name };
            toast::offer(&format!("Its rooms joined {to}"), "Undo", move || {
                change(move |gs| {
                    *gs = before;
                    true
                });
            });
        }
    });
    s.on_reset(|| {
        let before = groups();
        if before == whole(defaults(), &known()) {
            return;
        }
        local::unset("sidebar");
        GROUPS.with(|g| *g.borrow_mut() = stored());
        place();
        toast::offer("Sidebar reset", "Undo", move || {
            change(move |gs| {
                *gs = before;
                true
            });
        });
    });
}

fn kept_width() -> f32 {
    local::get("side_width").as_f64().map(|w| w as f32).filter(|w| w.is_finite()).unwrap_or(USUAL).clamp(side().get_least(), WIDEST)
}

fn keep_width() {
    local::set("side_width", serde_json::json!(side().get_width()));
    local::set("side_icons", serde_json::json!(side().get_narrow()));
}

/// Only the icons, or the names too: the list is laid out anew.
fn narrow(on: bool) {
    let s = side();
    if s.get_narrow() != on {
        s.set_renaming(-1);
        s.set_narrow(on);
        place();
    }
}

/// A group's name to be written, in the sidebar. A menu gives the keys back to
/// what had them as it closes, which would end the writing at once: so after.
fn rename_soon(gi: i32) {
    slint::Timer::single_shot(std::time::Duration::from_millis(120), move || side().set_renaming(gi));
}

fn active() -> String {
    ui().global::<Nav>().get_section().to_string()
}

/// How a group is called in a menu: its name, else by its first room.
fn label(g: &Group, rooms: &HashMap<String, String>) -> String {
    if g.named() {
        return g.name.clone();
    }
    match g.rooms.iter().find_map(|r| rooms.get(r)) {
        Some(first) => format!("With {first}"),
        None => "A line".into(),
    }
}

/// Every row to its place: the rooms (whose list `shell` keeps), the headings,
/// and the list in Settings.
pub fn place() {
    let Some(rooms) = shell::rooms() else { return };
    let held = HELD.with(|h| h.borrow().clone());
    let gs = match &held {
        Some((_, laid)) => laid.clone(),
        None => groups(),
    };
    let active = active();
    let laid = lay(&gs, &here, &active, held.as_ref().map(|(id, _)| id.as_str()), side().get_narrow());
    let mut names: HashMap<String, String> = HashMap::new();
    let mut icons: HashMap<String, slint::Image> = HashMap::new();
    for i in 0..rooms.row_count() {
        let Some(mut row) = rooms.row_data(i) else { continue };
        names.insert(row.id.to_string(), row.name.to_string());
        icons.insert(row.id.to_string(), row.icon.clone());
        if put(&mut row, &laid) {
            rooms.set_row_data(i, row);
        }
    }
    let heads: Vec<SideGroup> = gs
        .iter()
        .zip(&laid.heads)
        .map(|(g, h)| SideGroup {
            name: g.name.as_str().into(),
            label: label(g, &names).into(),
            y: h.y,
            height: h.height,
            shown: h.shown,
            folded: g.folded && g.named(),
            away: h.away as i32,
        })
        .collect();
    HEADS.with(|m| sync(&mut m.borrow_mut(), heads, |m| side().set_groups(m)));
    side().set_height(laid.height);
    side().set_shown_groups(laid.heads.iter().filter(|h| h.shown).count() as i32);
    if held.is_none() {
        let lines = lines(&gs, &names, &icons);
        LINES.with(|m| sync(&mut m.borrow_mut(), lines, |m| side().set_lines(m)));
    }
}

/// A room to its spot. True: it moved.
fn put(row: &mut Room, laid: &Laid) -> bool {
    let spot = laid.spots.get(row.id.as_str()).copied().unwrap_or(Spot { y: 0.0, shown: false, group: 0, leads: false });
    let was = (row.y, row.shown, row.group, row.leads);
    row.y = spot.y;
    row.shown = spot.shown;
    row.group = spot.group as i32;
    row.leads = spot.leads;
    was != (row.y, row.shown, row.group, row.leads)
}

/// The rooms' places, before their rows are first shown.
pub fn fill(rows: &mut [Room]) {
    let laid = lay(&groups(), &here, &active(), None, side().get_narrow());
    side().set_tip_of("".into());
    for row in rows {
        put(row, &laid);
    }
}

/// The list in Settings: each group listed, and its rooms here under it.
fn lines(gs: &[Group], names: &HashMap<String, String>, icons: &HashMap<String, slint::Image>) -> Vec<SideLine> {
    let shown: Vec<usize> = (0..gs.len()).filter(|&g| listed(&gs[g], &here)).collect();
    let rooms: Vec<&String> = shown.iter().flat_map(|&g| gs[g].rooms.iter().filter(|r| here(r))).collect();
    let mut out = Vec::new();
    for (n, &gi) in shown.iter().enumerate() {
        let g = &gs[gi];
        out.push(SideLine {
            group: gi as i32,
            id: SharedString::new(),
            name: g.name.as_str().into(),
            icon: Default::default(),
            first: n == 0,
            last: n + 1 == shown.len(),
            folded: g.folded && g.named(),
            alone: shown.len() < 2,
        });
        for r in g.rooms.iter().filter(|r| here(r)) {
            out.push(SideLine {
                group: gi as i32,
                id: r.as_str().into(),
                name: names.get(r).cloned().unwrap_or_default().into(),
                icon: icons.get(r).cloned().unwrap_or_default(),
                first: rooms.first() == Some(&r),
                last: rooms.last() == Some(&r),
                folded: false,
                alone: false,
            });
        }
    }
    out
}

/// A model brought up to date in place, so what's on screen stays (and glides),
/// or made again when it has another number of rows.
fn sync<T: Clone + PartialEq + 'static>(model: &mut Option<Rc<VecModel<T>>>, rows: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    if let Some(m) = model.as_ref().filter(|m| m.row_count() == rows.len()) {
        for (i, row) in rows.into_iter().enumerate() {
            if m.row_data(i).as_ref() != Some(&row) {
                m.set_row_data(i, row);
            }
        }
        return;
    }
    let m = Rc::new(VecModel::from(rows));
    *model = Some(m.clone());
    set(m.into());
}

/// The room on screen changed: a folded group shows it.
pub fn section_changed() {
    if GROUPS.with(|g| g.borrow().iter().any(|g| g.folded)) {
        place();
    }
}

/// Saved's row, among the rooms.
pub fn saved_room(icons: &crate::Icons<'static>) -> Room {
    Room { id: SAVED.into(), name: "Saved".into(), icon: icons.get_bookmark(), route: SAVED.into(), ..Room::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(gs: &[Group]) -> Vec<Vec<&str>> {
        gs.iter().map(|g| g.rooms.iter().map(String::as_str).collect()).collect()
    }

    fn all(_: &str) -> bool {
        true
    }

    #[test]
    fn it_comes_whole_and_keeps_every_room_once() {
        let known = known();
        let d = whole(defaults(), &known);
        let mut flat: Vec<&str> = d.iter().flat_map(|g| g.rooms.iter().map(String::as_str)).collect();
        flat.sort();
        let mut want = known.clone();
        want.sort();
        assert_eq!(flat, want, "every room in the defaults");
        // twice, unknown and missing rooms: each once, the missing after its neighbour
        let mine = vec![group("Mine", &["news", "videos", "news", "gone"]), group("", &["games"])];
        let w = whole(mine, &["videos", "anime", "news", "games"]);
        assert_eq!(ids(&w), [vec!["news", "videos", "anime"], vec!["games"]]);
        // nothing at all: one group with everything
        assert_eq!(ids(&whole(vec![], &["videos", "saved"])), [vec!["videos", "saved"]]);
    }

    #[test]
    fn names_are_one_quiet_line() {
        assert_eq!(clean_name("  Read\n and \t listen "), "Read and listen");
        assert_eq!(clean_name("a\u{1b}[2Jb"), "a [2Jb");
        assert_eq!(clean_name(&"x".repeat(90)).len(), 40);
    }

    #[test]
    fn the_list_is_laid_from_the_groups() {
        let gs = vec![group("Watch", &["videos", "anime"]), group("Talk", &["mail"]), group("", &["games", "saved"])];
        let here = |id: &str| id != "mail";
        let l = lay(&gs, &here, "videos", None, false);
        // the first name has no space over it; a group with nobody here isn't drawn
        assert_eq!(l.heads[0], Head { y: 0.0, height: HEAD, shown: true, away: 0 });
        assert_eq!(l.spots["videos"].y, HEAD + GAP);
        assert!(l.spots["videos"].leads && !l.spots["anime"].leads);
        assert!(!l.heads[1].shown && !l.spots.contains_key("mail"));
        let line = l.heads[2];
        assert_eq!(line.height, LINE);
        assert_eq!(l.spots["games"].y, line.y + LINE);
        assert_eq!(l.height, l.spots["saved"].y + ROOM);
        // folded: the rooms go under the name, but not the one you're in
        let mut f = gs.clone();
        f[0].folded = true;
        let l = lay(&f, &here, "videos", None, false);
        assert!(l.spots["videos"].shown && !l.spots["anime"].shown);
        assert_eq!(l.heads[0].away, 1);
        // a line can't fold
        let mut f = gs.clone();
        f[2].folded = true;
        assert!(lay(&f, &here, "", None, false).spots["games"].shown);
        // a new, empty group shows its name, to drag rooms to
        let e = vec![group("", &["videos"]), group(NEW_NAME, &[])];
        let l = lay(&e, &all, "", None, false);
        assert!(l.heads[1].shown && l.heads[0].height == 0.0);
    }

    #[test]
    fn with_only_icons_the_groups_are_lines_and_nothing_is_folded() {
        let mut gs = vec![group("Watch", &["videos", "anime"]), group("Later", &[]), group("Talk", &["mail"])];
        gs[0].folded = true;
        let l = lay(&gs, &all, "", None, true);
        assert_eq!(l.heads[0], Head { y: 0.0, height: 0.0, shown: true, away: 0 });
        assert_eq!(l.spots["videos"].y, 0.0);
        assert!(l.spots["anime"].shown);
        // a name without rooms has nothing to show
        assert!(!l.heads[1].shown);
        assert_eq!(l.heads[2].height, LINE);
        // a room moved there keeps the names and the folds
        let t = held_at(&gs, "mail", -10.0, &all, "", true);
        assert_eq!(ids(&t), [vec!["mail", "videos", "anime"], vec![], vec![]]);
        assert!(t[0].folded && t[0].name == "Watch" && t[2].name == "Talk");
    }

    #[test]
    fn the_edge_is_drawn_between_the_least_and_the_most() {
        assert_eq!(drawn_to(300.4, 200.0, 1440.0), Some(300.0));
        assert_eq!(drawn_to(900.0, 200.0, 1440.0), Some(WIDEST));
        // it stands at its least for a while, then only the icons are left
        assert_eq!(drawn_to(170.0, 200.0, 1440.0), Some(200.0));
        assert_eq!(drawn_to(159.0, 200.0, 1440.0), None);
        assert_eq!(drawn_to(-20.0, 200.0, 1440.0), None);
        // the page keeps its room in a small window
        assert_eq!(drawn_to(400.0, 200.0, 900.0), Some(252.0));
        assert_eq!(drawn_to(400.0, 200.0, 700.0), Some(200.0));
    }

    #[test]
    fn a_held_room_goes_where_its_held() {
        let gs = vec![group("Watch", &["videos", "anime", "films"]), group("", &["games", "saved"])];
        let l = lay(&gs, &all, "", None, false);
        // where it is: nothing changes
        assert_eq!(held_at(&gs, "anime", l.spots["anime"].y, &all, "", false), gs);
        // to the top
        assert_eq!(ids(&held_at(&gs, "films", -30.0, &all, "", false))[0], ["films", "videos", "anime"]);
        // into the other group, past its line
        let t = held_at(&gs, "videos", l.spots["saved"].y + 10.0, &all, "", false);
        assert_eq!(ids(&t), [vec!["anime", "films"], vec!["games", "saved", "videos"]]);
        // the only room of a line can go back to it
        let gs = vec![group("Watch", &["videos"]), group("", &["saved"])];
        let l = lay(&gs, &all, "", None, false);
        assert_eq!(held_at(&gs, "saved", l.spots["saved"].y, &all, "", false), gs);
        // and when it's let go elsewhere, the line goes with it
        let mut t = held_at(&gs, "saved", 0.0, &all, "", false);
        tidy(&mut t);
        assert_eq!(ids(&t), [vec!["saved", "videos"]]);
    }

    #[test]
    fn rooms_step_over_the_edges_of_groups() {
        let mut gs = vec![group("A", &["videos", "mail", "anime"]), group("B", &["games"]), group("", &["saved"])];
        let here = |id: &str| id != "mail";
        // past a room that isn't here
        assert!(step(&mut gs, "anime", -1, &here));
        assert_eq!(ids(&gs)[0], ["anime", "videos", "mail"]);
        assert!(step(&mut gs, "anime", 1, &here) && step(&mut gs, "anime", 1, &here));
        assert_eq!(ids(&gs), [vec!["videos", "mail"], vec!["anime", "games"], vec!["saved"]]);
        // the only room of a line leaves it, and the line goes
        assert!(step(&mut gs, "saved", -1, &here));
        assert_eq!(ids(&gs), [vec!["videos", "mail"], vec!["anime", "games", "saved"]]);
        assert!(!step(&mut gs, "videos", -1, &here));
        assert!(!step(&mut gs, "saved", 1, &here));
    }

    #[test]
    fn groups_are_made_moved_and_taken_away() {
        let mut gs = vec![group("Watch", &["videos", "anime", "films"]), group("", &["saved"])];
        assert_eq!(split(&mut gs, "videos", "x"), None, "the first room already begins its group");
        assert_eq!(split(&mut gs, "anime", " Later "), Some(1));
        assert_eq!(gs[1], group("Later", &["anime", "films"]));
        assert!(step_group(&mut gs, 1, -1, &all));
        assert_eq!(gs[0].name, "Later");
        assert!(!step_group(&mut gs, 0, -1, &all));
        assert!(move_to(&mut gs, "saved", 0));
        assert_eq!(gs.len(), 2, "the line went with its last room");
        assert_eq!(remove_group(&mut gs, 1, &all).as_deref(), Some("Later"));
        assert_eq!(ids(&gs), [vec!["anime", "films", "saved", "videos"]]);
        assert_eq!(remove_group(&mut gs, 0, &all), None, "the last group stays");
        // the first group's rooms go to the one below
        let mut gs = vec![group("A", &["videos"]), group("B", &["anime"])];
        assert_eq!(remove_group(&mut gs, 0, &all).as_deref(), Some("B"));
        assert_eq!(ids(&gs), [vec!["videos", "anime"]]);
    }

    #[test]
    fn what_was_kept_reads_back() {
        let gs = vec![Group { name: "Watch".into(), folded: true, rooms: vec!["videos".into()] }, group("", &["saved"])];
        let v = serde_json::json!({ "groups": gs });
        let back: Vec<Group> = serde_json::from_value(v["groups"].clone()).unwrap();
        assert_eq!(back, gs);
        // an old or odd file: what can be read of it
        let odd: Vec<Group> = serde_json::from_value(serde_json::json!([{ "rooms": ["news"] }, { "name": "B" }])).unwrap();
        assert_eq!(odd, vec![group("", &["news"]), group("B", &[])]);
    }
}
