//! What a phone linked to this computer is kept in step with: each room says what
//! it holds as records, and takes the ones that changed on the phone. What changed
//! and when is worked out elsewhere (`link/src/journal.rs`), so a room only has to
//! say what it has and take what it's given. The phone's half is `Shared` in
//! android/app/src/main/kotlin/tubcal/core/Module.kt; a kind's records look the same
//! on both sides.

pub use crate::backend::Records;
use crate::api::api;
use crate::{actions, pool, shell, store};
use serde_json::Value;

/// Some of what a room keeps. A record has a name that's the same on every device,
/// and is whole.
pub struct Shared {
    /// "news.feeds". One whose records lean on another's comes after it.
    pub kinds: &'static [&'static str],
    /// Off the interface thread, like `take`.
    pub all: fn(&str) -> Result<Records, String>,
    /// Null is one that's gone on the phone. What there's no place for is passed over.
    pub take: fn(&str, &Records) -> Result<(), String>,
    /// Then, on the interface thread: the pages show it.
    pub taken: fn(&str),
}

static SAVED: Shared = Shared {
    kinds: &["saved"],
    all: |_| api().saved_records().map_err(|e| e.to_string()),
    take: |_, changes| api().take_saved(changes).map_err(|e| e.to_string()),
    taken: |_| {
        pool::bg(
            || api().saved_records(),
            |all| {
                let Ok(all) = all else { return };
                let before: Vec<String> = store::saved_ids();
                store::set_saved_ids(all.keys().cloned());
                let changed: Vec<&String> = before.iter().filter(|id| !all.contains_key(*id)).chain(all.keys().filter(|id| !before.contains(id))).collect();
                // the page reads its list again either way: a note may be another
                if changed.is_empty() {
                    crate::saved::changed("");
                }
                changed.into_iter().for_each(|id| actions::changed(id));
            },
        )
    },
};

/// Everything that's shared by what's here, in the order it's to be taken.
pub fn all() -> Vec<&'static Shared> {
    std::iter::once(&SAVED).chain(shell::all().iter().filter_map(|m| m.shares())).collect()
}

/// A room's places in what it plays, kept in the database's history: read again.
pub fn places_taken() {
    pool::bg(
        || api().get("/progress"),
        |res: Result<Value, String>| {
            let Ok(p) = res else { return };
            store::set_all_progress(&p["progress"]);
            store::refresh();
            shell::all().iter().for_each(|m| m.progress_loaded());
        },
    );
}
