//! Passwords and sign-in tokens, kept apart from the accounts.
//!
//! - Windows: the Credential Manager (`Tubcal mail/<account>/<what>`).
//! - Linux: the desktop's keyring through `secret-tool` (libsecret), when a
//!   keyring answers.
//! - Otherwise a file only your account can read, `state/mail/secrets.json`
//!   (no keyring is running on many plain window-manager desktops). Settings
//!   says which one holds them.
//! - On a phone the same file, each secret sealed with a key the phone's own
//!   keystore holds and never gives out.
//!
//! `what` is `password`, `refresh` (an OAuth refresh token) or `access`.

use serde_json::{Map, Value};
use std::path::PathBuf;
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

pub fn get(account: &str, what: &str) -> Option<String> {
    let _g = LOCK.lock().ok()?;
    let v = match place() {
        Place::Credentials => creds::get(account, what),
        Place::Keyring => keyring::get(account, what).or_else(|| file_get(account, what)),
        Place::File => file_get(account, what),
    };
    v.filter(|s| !s.is_empty())
}

pub fn set(account: &str, what: &str, secret: &str) -> Result<(), String> {
    let _g = LOCK.lock().map_err(|_| "busy".to_string())?;
    match place() {
        Place::Credentials => creds::set(account, what, secret),
        Place::Keyring => {
            keyring::set(account, what, secret)?;
            // an older copy in the file goes
            file_set(account, what, None)
        }
        Place::File => file_set(account, what, Some(secret)),
    }
}

pub fn forget(account: &str) {
    let Ok(_g) = LOCK.lock() else { return };
    for what in ["password", "refresh", "access"] {
        match place() {
            Place::Credentials => creds::forget(account, what),
            Place::Keyring => keyring::forget(account, what),
            Place::File => {}
        }
        let _ = file_set(account, what, None);
    }
}

// ── the file ────────────────────────────────────────────────────────────────

fn file() -> PathBuf {
    super::account::dir().join("secrets.json")
}

fn file_read(path: &std::path::Path) -> Result<Map<String, Value>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "The saved mail credentials are unreadable.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(_) => Err("Couldn’t open the saved mail credentials.".into()),
    }
}

fn file_get(account: &str, what: &str) -> Option<String> {
    let s = file_read(&file()).ok()?.get(&format!("{account}/{what}")).and_then(Value::as_str).map(str::to_string)?;
    #[cfg(phone)]
    let s = crate::bridge::unseal(&s)?;
    Some(s)
}

fn file_set(account: &str, what: &str, secret: Option<&str>) -> Result<(), String> {
    let mut m = file_read(&file())?;
    let key = format!("{account}/{what}");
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
    let bytes = serde_json::to_vec(&m).map_err(|_| "Couldn’t prepare the mail credentials.")?;
    super::account::write_private(&file(), &bytes).map_err(|_| "Couldn’t save the mail credentials on this computer.".into())
}

#[test]
fn corrupt_credentials_are_never_treated_as_an_empty_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.json");
    assert!(file_read(&path).unwrap().is_empty());
    std::fs::write(&path, b"{").unwrap();
    assert!(file_read(&path).is_err());
}

// ── the desktop's keyring (Linux) ───────────────────────────────────────────

mod keyring {
    use std::io::Write;
    use std::process::{Command, Stdio};

    const SERVICE: &str = "tubcal-mail";

    fn tool() -> Command {
        let mut c = Command::new("secret-tool");
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    /// A lookup that finds nothing says nothing; one with no keyring to ask
    /// says why on stderr.
    pub fn works() -> bool {
        if !cfg!(unix) {
            return false;
        }
        match tool().args(["lookup", "service", SERVICE, "probe", "1"]).output() {
            Ok(o) => o.stderr.iter().all(u8::is_ascii_whitespace) && (o.status.success() || o.status.code() == Some(1)),
            Err(_) => false,
        }
    }

    pub fn get(account: &str, what: &str) -> Option<String> {
        let o = tool().args(["lookup", "service", SERVICE, "account", account, "what", what]).output().ok()?;
        if !o.status.success() {
            return None;
        }
        String::from_utf8(o.stdout).ok()
    }

    pub fn set(account: &str, what: &str, secret: &str) -> Result<(), String> {
        let label = format!("Tubcal mail ({what})");
        let mut child = Command::new("secret-tool")
            .args(["store", "--label", &label, "service", SERVICE, "account", account, "what", what])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut i) = child.stdin.take() {
            i.write_all(secret.as_bytes()).map_err(|e| e.to_string())?;
        }
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
        }
    }

    pub fn forget(account: &str, what: &str) {
        let _ = tool().args(["clear", "service", SERVICE, "account", account, "what", what]).output();
    }
}

// ── Windows' Credential Manager ─────────────────────────────────────────────

#[cfg(windows)]
mod creds {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target(account: &str, what: &str) -> Vec<u16> {
        wide(&format!("Tubcal mail/{account}/{what}"))
    }

    pub fn get(account: &str, what: &str) -> Option<String> {
        let t = target(account, what);
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            if CredReadW(t.as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 || p.is_null() {
                return None;
            }
            let c = &*p;
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec();
            CredFree(p as *const _);
            String::from_utf8(bytes).ok()
        }
    }

    pub fn set(account: &str, what: &str, secret: &str) -> Result<(), String> {
        let mut t = target(account, what);
        let mut user = wide("tubcal");
        let mut blob = secret.as_bytes().to_vec();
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
        if unsafe { CredWriteW(&c, 0) } == 0 { Err("Windows couldn't save the password.".into()) } else { Ok(()) }
    }

    pub fn forget(account: &str, what: &str) {
        let t = target(account, what);
        unsafe {
            CredDeleteW(t.as_ptr(), CRED_TYPE_GENERIC, 0);
        }
    }
}

#[cfg(not(windows))]
mod creds {
    pub fn get(_: &str, _: &str) -> Option<String> {
        None
    }
    pub fn set(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err("no Credential Manager here".into())
    }
    pub fn forget(_: &str, _: &str) {}
}
