//! The one who answers: a language model on this computer, run by Ollama. `host`
//! talks to it, `own` is the copy Tubcal keeps when the computer has none,
//! `models` which ones suit this computer, `talk` a whole answer with the looking
//! round in it, `words` what's written made fit to be said.

pub mod host;
pub mod models;
pub mod own;
pub mod talk;
pub mod words;
