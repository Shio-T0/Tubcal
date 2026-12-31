//! Passwords and sign-ins a room keeps, apart from everything else it keeps:
//!
//! - Windows: the Credential Manager (`Tubcal calendar/<who>/<what>`).
//! - Linux: the desktop's keyring through `secret-tool`, when one answers.
//! - Otherwise a file only your account can read, `state/<room>/secrets.json`. The
//!   room's settings say which of them it is.
//! - On a phone the same file, each secret sealed with a key that never leaves the
//!   phone's keystore.
//!
//! Mail has its own (`mail/secret.rs`), which the phone uses too.

use crate::local;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Keyring,
    Credentials,
    File,
}

impl Place {
    pub fn words(self) -> &'static str {
        match self {
            Place::Keyring => "in your desktop's keyring",
            Place::Credentials => "in Windows' Credential Manager",
            Place::File => "in a file only your account can read",
        }
    }
}

/// One room's secrets.
pub struct Drawer {
    pub room: &'static str,
}

static LOCK: Mutex<()> = Mutex::new(());

pub fn place() -> Place {
    if cfg!(windows) {
        return Place::Credentials;
    }
    if cfg!(phone) {
        return Place::File;
    }
    static P: OnceLock<Place> = OnceLock::new();
    *P.get_or_init(|| if keyring::works() { Place::Keyring } else { Place::File })
}

impl Drawer {
    /// Off the interface thread: a keyring can take its time, or ask to be opened.
    pub fn get(&self, who: &str, what: &str) -> Option<String> {
        let _g = LOCK.lock().ok()?;
        let v = match place() {
            Place::Credentials => creds::get(self.room, who, what),
            Place::Keyring => keyring::get(self.room, who, what).or_else(|| self.file_get(who, what)),
            Place::File => self.file_get(who, what),
        };
        v.filter(|s| !s.is_empty())
    }

    pub fn set(&self, who: &str, what: &str, secret: &str) -> Result<(), String> {
        let _g = LOCK.lock().map_err(|_| "busy".to_string())?;
        match place() {
            Place::Credentials => creds::set(self.room, who, what, secret),
            Place::Keyring => {
                keyring::set(self.room, who, what, secret)?;
                // an older copy in the file goes
                self.file_set(who, what, None)
            }
            Place::File => self.file_set(who, what, Some(secret)),
        }
    }

    pub fn forget(&self, who: &str, whats: &[&str]) {
        let Ok(_g) = LOCK.lock() else { return };
        for what in whats {
            match place() {
                Place::Credentials => creds::forget(self.room, who, what),
                Place::Keyring => keyring::forget(self.room, who, what),
                Place::File => {}
            }
            let _ = self.file_set(who, what, None);
        }
    }

    fn file(&self) -> PathBuf {
        local::state_dir().join(self.room).join("secrets.json")
    }

    fn file_get(&self, who: &str, what: &str) -> Option<String> {
        let s = read(&self.file()).ok()?.get(&format!("{who}/{what}")).and_then(Value::as_str).map(str::to_string)?;
        #[cfg(phone)]
        let s = crate::bridge::unseal(&s)?;
        Some(s)
    }

    fn file_set(&self, who: &str, what: &str, secret: Option<&str>) -> Result<(), String> {
        let mut m = read(&self.file())?;
        let key = format!("{who}/{what}");
        match secret {
            Some(s) => {
                #[cfg(phone)]
                let s = &crate::bridge::seal(s)?;
                m.insert(key, Value::String(s.to_string()));
            }
            None => {
                if m.remove(&key).is_none() {
                    return Ok(());
                }
            }
        }
        let bytes = serde_json::to_vec(&m).map_err(|_| "Couldn't write the password down.")?;
        local::write_private(&self.file(), &bytes, true).map_err(|_| "Couldn't save the password.".into())
    }
}

/// A file that can't be read is never taken for an empty one: writing it again
/// would lose what's in it.
fn read(path: &Path) -> Result<Map<String, Value>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "The saved passwords can't be read.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(_) => Err("Couldn't open the saved passwords.".into()),
    }
}

// ── the desktop's keyring (Linux) ───────────────────────────────────────────

mod keyring {
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn tool() -> Command {
        let mut c = Command::new("secret-tool");
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    fn service(room: &str) -> String {
        format!("tubcal-{room}")
    }

    /// A lookup that finds nothing says nothing; one with no keyring to ask says
    /// why on stderr.
    pub fn works() -> bool {
        if !cfg!(unix) || cfg!(target_os = "macos") {
            return false;
        }
        match tool().args(["lookup", "service", "tubcal", "probe", "1"]).output() {
            Ok(o) => o.stderr.iter().all(u8::is_ascii_whitespace) && (o.status.success() || o.status.code() == Some(1)),
            Err(_) => false,
        }
    }

    pub fn get(room: &str, who: &str, what: &str) -> Option<String> {
        let o = tool().args(["lookup", "service", &service(room), "account", who, "what", what]).output().ok()?;
        o.status.success().then(|| String::from_utf8(o.stdout).ok()).flatten()
    }

    pub fn set(room: &str, who: &str, what: &str, secret: &str) -> Result<(), String> {
        let mut child = tool()
            .args(["store", "--label", &format!("Tubcal {room} ({what})"), "service", &service(room), "account", who, "what", what])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut i) = child.stdin.take() {
            i.write_all(secret.as_bytes()).map_err(|e| e.to_string())?;
        }
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    }

    pub fn forget(room: &str, who: &str, what: &str) {
        let _ = tool().args(["clear", "service", &service(room), "account", who, "what", what]).output();
    }
}

// ── Windows' Credential Manager ─────────────────────────────────────────────

#[cfg(windows)]
mod creds {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};

    /// What one entry can hold (CRED_MAX_CREDENTIAL_BLOB_SIZE). A sign-in can be
    /// longer: it goes in several.
    const MOST: usize = 2400;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target(room: &str, who: &str, what: &str, n: usize) -> Vec<u16> {
        wide(&if n == 0 { format!("Tubcal {room}/{who}/{what}") } else { format!("Tubcal {room}/{who}/{what}/{n}") })
    }

    fn one(t: &[u16]) -> Option<Vec<u8>> {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 || p.is_null() {
                return None;
            }
            let c = &*p;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
            CredFree(p as *const _);
            Some(bytes)
        }
    }

    pub fn get(room: &str, who: &str, what: &str) -> Option<String> {
        let mut all = one(&target(room, who, what, 0))?;
        let mut n = 1;
        while all.len() == n * MOST {
            let Some(more) = one(&target(room, who, what, n)) else { break };
            all.extend(more);
            n += 1;
        }
        String::from_utf8(all).ok()
    }

    pub fn set(room: &str, who: &str, what: &str, secret: &str) -> Result<(), String> {
        forget(room, who, what);
        for (n, part) in secret.as_bytes().chunks(MOST).enumerate() {
            let mut t = target(room, who, what, n);
            let mut user = wide("tubcal");
            let mut blob = part.to_vec();
            let c = CREDENTIALW {
                Flags: 0,
                Type: CRED_TYPE_GENERIC,
                TargetName: t.as_mut_ptr(),
                Comment: std::ptr::null_mut(),
                LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: std::ptr::null_mut(),
                UserName: user.as_mut_ptr(),
            };
            if unsafe { CredWriteW(&c, 0) } == 0 {
                return Err("Windows couldn't save the password.".into());
            }
        }
        Ok(())
    }

    pub fn forget(room: &str, who: &str, what: &str) {
        for n in 0..12 {
            let t = target(room, who, what, n);
            if unsafe { CredDeleteW(t.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
                break;
            }
        }
    }
}

#[cfg(not(windows))]
mod creds {
    pub fn get(_: &str, _: &str, _: &str) -> Option<String> {
        None
    }
    pub fn set(_: &str, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err("no Credential Manager here".into())
    }
    pub fn forget(_: &str, _: &str, _: &str) {}
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_that_cant_be_read_isnt_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        assert!(super::read(&path).unwrap().is_empty());
        std::fs::write(&path, b"{").unwrap();
        assert!(super::read(&path).is_err());
    }
}
