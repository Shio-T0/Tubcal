//! The desktop's core, as far as a room's own work needs it: the files are the
//! desktop's (desktop/core/src), compiled here for Android. A room's crate says
//! `use tubcal_core::*`, as its desktop module does, so its files find
//! `crate::web`, `crate::fmt` and the rest where they expect them.
//!
//! `bridge` is the way to Kotlin and back (core/Rust.kt).

#[path = "../../../../desktop/core/src/blocks.rs"]
pub mod blocks;
#[path = "../../../../desktop/core/src/fmt.rs"]
pub mod fmt;
/// Letters between two people's Tubcals: one room writes them, another carries them.
#[path = "../../../../desktop/core/src/post.rs"]
pub mod post;
#[path = "../../../../desktop/core/src/regions.rs"]
pub mod regions;
#[path = "../../../../desktop/core/src/rich.rs"]
pub mod rich;
#[path = "../../../../desktop/core/src/web.rs"]
pub mod web;

pub mod bridge;
pub mod local;
mod stands;
#[cfg(any(target_os = "android", test))]
mod threads;
pub use stands::{actions, desk, driven, keys, nav, shell, store, toast};

pub use jni;
pub use serde_json;
pub use tubcal_backend as backend;

/// What fits a question, and how well.
#[path = "../../../../desktop/core/src/ask"]
pub mod ask {
    pub mod sound;
    mod wish;
    mod words;
    pub use wish::*;
    pub use words::*;
}
