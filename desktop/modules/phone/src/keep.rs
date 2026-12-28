//! The phones this computer knows, its own key, and the journal of what changed in
//! the rooms. All in `state/phone/`, readable by you only.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use tubcal_core::{fmt, local};
use tubcal_link::{Journal, iroh::SecretKey};

/// A phone, and what it may do here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Phone {
    /// Its lasting key.
    pub id: String,
    pub name: String,
    pub since: i64,
    pub seen: i64,
    /// Your things are kept in step with it.
    pub step: bool,
    /// It may ask the Assistant.
    pub asks: bool,
    /// It may reach Proton Mail Bridge on this computer.
    pub bridge: bool,
}

impl Default for Phone {
    fn default() -> Phone {
        Phone { id: String::new(), name: String::new(), since: 0, seen: 0, step: true, asks: true, bridge: false }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// What this computer is called on the phone.
    name: String,
    phones: Vec<Phone>,
}

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(|| Mutex::new(std::fs::read(folder().join("phones.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()));
static JOURNAL: LazyLock<Mutex<Journal>> = LazyLock::new(|| Mutex::new(std::fs::read(folder().join("journal.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()));

fn folder() -> PathBuf {
    local::state_dir().join("phone")
}

fn write(name: &str, what: &impl Serialize) {
    if let Ok(b) = serde_json::to_vec(what)
        && let Err(e) = local::write_private(&folder().join(name), &b, false)
    {
        eprintln!("tubcal: phone: {name} couldn't be kept: {e}");
    }
}

pub fn my_key() -> Result<SecretKey, String> {
    let path = folder().join("key");
    tubcal_link::key_in(std::fs::read(&path).ok(), |b| local::write_private(&path, b, true))
}

fn kept<T>(f: impl FnOnce(&mut Kept) -> T) -> T {
    f(&mut KEPT.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn phones() -> Vec<Phone> {
    kept(|k| k.phones.clone())
}

pub fn phone(id: &str) -> Option<Phone> {
    kept(|k| k.phones.iter().find(|p| p.id == id).cloned())
}

pub fn change(id: &str, f: impl FnOnce(&mut Phone)) {
    kept(|k| {
        if let Some(p) = k.phones.iter_mut().find(|p| p.id == id) {
            f(p);
            write("phones.json", k);
        }
    });
}

/// It came through the door. One that was linked before keeps how it was set.
pub fn add(id: &str, name: &str) {
    let name = if name.is_empty() { "A phone" } else { name };
    kept(|k| {
        match k.phones.iter_mut().find(|p| p.id == id) {
            Some(p) => p.name = name.into(),
            None => k.phones.push(Phone { id: id.into(), name: name.into(), since: fmt::now(), ..Default::default() }),
        }
        write("phones.json", k);
    });
}

pub fn remove(id: &str) {
    kept(|k| {
        k.phones.retain(|p| p.id != id);
        write("phones.json", k);
    });
    journal(|j| j.unlink(id));
}

/// What's asked of the journal and changed in it, and then written down.
pub fn journal<T>(f: impl FnOnce(&mut Journal) -> T) -> T {
    let mut j = JOURNAL.lock().unwrap_or_else(|e| e.into_inner());
    let out = f(&mut j);
    write("journal.json", &*j);
    out
}

/// What this computer calls itself.
pub fn name() -> String {
    let own = kept(|k| k.name.clone());
    if own.is_empty() { system_name() } else { own }
}

pub fn rename(name: &str) {
    let name = tubcal_link::plain(name);
    kept(|k| {
        k.name = if name == system_name() { String::new() } else { name };
        write("phones.json", k);
    });
}

fn system_name() -> String {
    static NAME: LazyLock<String> = LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        let found = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        #[cfg(windows)]
        let found = std::env::var("COMPUTERNAME").ok();
        #[cfg(not(any(windows, target_os = "macos")))]
        let found = ["/proc/sys/kernel/hostname", "/etc/hostname"].iter().find_map(|f| std::fs::read_to_string(f).ok());
        let name = tubcal_link::plain(&found.unwrap_or_default());
        if name.is_empty() || name == "localhost" { "My computer".into() } else { name }
    });
    NAME.clone()
}
