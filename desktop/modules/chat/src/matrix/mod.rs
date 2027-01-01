//! Everything that talks Matrix. It runs on threads of its own (a small Tokio
//! runtime) and never touches the interface: what happens is told to
//! `chat::on_event` on the interface thread, as plain values.

pub mod account;
pub mod calls;
pub mod engine;
pub mod find;
pub mod kept;
pub mod letters;
pub mod media;
pub mod rooms;
pub mod send;
pub mod talk;
pub mod vault;
pub mod verify;
#[cfg(not(phone))]
pub mod voice;
#[cfg(not(phone))]
pub mod whisper;
