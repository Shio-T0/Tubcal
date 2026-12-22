//! Tubcal. The program itself is only this: everything is in the core
//! (`desktop/core`), a library the modules share.

// a window program on Windows: no console window behind it (debug builds keep
// theirs, for the log)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    tubcal_core::run()
}
