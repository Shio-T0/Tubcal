//! Where the accounts are kept: one sealed file, `state/chat/vault.json`.
//!
//! In it are the accounts, their sign-in tokens and the key each account's
//! message store is encrypted with. The seal is the Matrix SDK's own
//! (`StoreCipher`: XChaCha20-Poly1305). What opens the seal is one of:
//!
//! - a random key. Windows keeps it in the Credential Manager, a Linux desktop
//!   with a keyring keeps it there, and otherwise it's a file only this user
//!   can read (`state/chat/key`);
//! - a passphrase (PBKDF2). Then nothing on this computer opens it, and Tubcal
//!   asks for it at the start.
//!
//! The file says which, so a keyring that doesn't answer one day is an error
//! to show, never a reason to start afresh.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use matrix_sdk::authentication::AuthSession;
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::OAuthSession;
use matrix_sdk_store_encryption::StoreCipher;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zeroize::Zeroizing;

/// An account on this computer.
#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    /// The name of its folders. Random: a folder's name shouldn't say whose it is.
    pub id: String,
    pub user: String,
    pub homeserver: String,
    /// The name the person gave themselves, as last seen.
    #[serde(default)]
    pub name: String,
    /// The server has the quick kind of sync.
    #[serde(default)]
    pub sliding: String,
    /// What its stores are encrypted with: 32 random bytes, in base64.
    pub key: String,
    /// People who aren't who they were when you checked, while you check again.
    #[serde(default)]
    pub doubt: Vec<String>,
    pub session: Session,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Session {
    Password { session: MatrixSession },
    OAuth { session: OAuthSession },
}

impl Session {
    pub fn of(s: AuthSession) -> Option<Session> {
        match s {
            AuthSession::Matrix(session) => Some(Session::Password { session }),
            AuthSession::OAuth(session) => Some(Session::OAuth { session: *session }),
            _ => None,
        }
    }

    pub fn auth(self) -> AuthSession {
        match self {
            Session::Password { session } => AuthSession::Matrix(session),
            Session::OAuth { session } => AuthSession::OAuth(Box::new(session)),
        }
    }
}

impl Account {
    pub fn store_key(&self) -> Result<Zeroizing<Vec<u8>>, String> {
        B64.decode(&self.key).map(Zeroizing::new).map_err(|_| "This account’s key on this computer is damaged.".into())
    }
}

/// How the vault is shut.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Lock {
    Keyring,
    Credentials,
    File,
    Passphrase,
}

impl Lock {
    pub fn words(self) -> &'static str {
        match self {
            Lock::Keyring => "The key to them is in your desktop’s keyring.",
            Lock::Credentials => "The key to them is in Windows’ Credential Manager.",
            Lock::File => "The key to them is in a file only your user account can read. Whoever can use your account, or takes the disk of a computer that isn’t encrypted, can open them.",
            Lock::Passphrase => "Tubcal asks for it when it starts. It isn’t kept anywhere.",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    v: u32,
    lock: Lock,
    /// The seal's own keys, encrypted by the key or the passphrase.
    cipher: String,
    /// The accounts, encrypted by the seal.
    data: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Inside {
    accounts: Vec<Account>,
}

struct Open {
    lock: Lock,
    seal: StoreCipher,
    /// The seal as it's written in the file.
    cipher: String,
    inside: Inside,
}

/// What a look at the vault found.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Open,
    /// There's a passphrase, and it hasn't been given.
    Shut,
    Trouble(String),
}

static VAULT: Mutex<Option<Open>> = Mutex::new(None);

/// Locked for as long as Tubcal runs. Two at once would each move the same keys
/// on, and messages could no longer be read.
static ALONE: Mutex<Option<std::fs::File>> = Mutex::new(None);

fn alone() -> Result<(), String> {
    use std::fs::TryLockError;
    let mut a = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    if a.is_some() {
        return Ok(());
    }
    private_dir(&dir())?;
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir().join("in-use")).map_err(|e| e.to_string())?;
    // one that's just closing gets a moment
    for n in 0..10 {
        match f.try_lock() {
            Err(TryLockError::WouldBlock) if n == 9 => break,
            Err(TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(200)),
            // locked, or on a disk that can't lock files
            _ => {
                *a = Some(f);
                return Ok(());
            }
        }
    }
    Err("Chat is open in another Tubcal on this computer. Close that one, then try again.".into())
}

pub fn dir() -> PathBuf {
    tubcal_core::local::state_dir().join("chat")
}

pub fn cache() -> PathBuf {
    tubcal_core::local::cache_dir().join("chat")
}

fn path() -> PathBuf {
    dir().join("vault.json")
}

fn lock() -> std::sync::MutexGuard<'static, Option<Open>> {
    VAULT.lock().unwrap_or_else(|e| e.into_inner())
}

fn random() -> Result<Zeroizing<[u8; 32]>, String> {
    let mut k = Zeroizing::new([0u8; 32]);
    getrandom::fill(k.as_mut()).map_err(|_| "This computer gave no random numbers.".to_string())?;
    Ok(k)
}

/// A key for a new account's stores.
pub fn new_key() -> Result<String, String> {
    Ok(B64.encode(random()?.as_ref()))
}

/// A name for a new account's folders.
pub fn new_id() -> Result<String, String> {
    Ok(random()?[..8].iter().map(|b| format!("{b:02x}")).collect())
}

fn read_file(path: &Path) -> Result<Option<Sealed>, String> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|_| "The file with your chat accounts is damaged.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("The file with your chat accounts couldn’t be read: {e}")),
    }
}

fn unseal(s: &Sealed, seal: StoreCipher) -> Result<Open, String> {
    let bytes = B64.decode(&s.data).map_err(|_| "The file with your chat accounts is damaged.")?;
    let inside = seal.decrypt_value(&bytes).map_err(|_| "The file with your chat accounts is damaged.")?;
    Ok(Open { lock: s.lock, seal, cipher: s.cipher.clone(), inside })
}

const GONE: &str = "If it’s gone for good, remove Chat in Settings → Modules together with what it kept, then add it and sign in again.";

/// Opens the vault, or says what it takes. Asks a keyring, so not on the
/// interface thread.
pub fn open() -> Found {
    if lock().is_some() {
        return Found::Open;
    }
    if let Err(e) = alone() {
        return Found::Trouble(e);
    }
    let sealed = match read_file(&path()) {
        Ok(None) => return Found::Open, // nobody has signed in yet
        Ok(Some(s)) => s,
        Err(e) => return Found::Trouble(e),
    };
    if sealed.lock == Lock::Passphrase {
        return Found::Shut;
    }
    let Some(key) = keep::get(sealed.lock) else {
        return Found::Trouble(match sealed.lock {
            Lock::Keyring => "Your desktop’s keyring didn’t give Tubcal the key to your chats. Unlock it, then try again.".into(),
            Lock::Credentials => format!("Windows’ Credential Manager no longer has the key to your chats. {GONE}"),
            _ => format!("The key to your chats is missing from this computer. {GONE}"),
        });
    };
    let bytes = B64.decode(&sealed.cipher).unwrap_or_default();
    match StoreCipher::import_with_key(key.as_ref(), &bytes).map_err(|_| format!("The key on this computer doesn’t open your chats. {GONE}")).and_then(|c| unseal(&sealed, c)) {
        Ok(o) => {
            *lock() = Some(o);
            Found::Open
        }
        Err(e) => Found::Trouble(e),
    }
}

/// The passphrase opens the vault. It's slow on purpose.
pub fn unlock(passphrase: &str) -> Result<(), String> {
    let Some(sealed) = read_file(&path())? else { return Ok(()) };
    let bytes = B64.decode(&sealed.cipher).map_err(|_| "The file with your chat accounts is damaged.")?;
    let seal = StoreCipher::import(passphrase, &bytes).map_err(|_| "That isn’t the passphrase.")?;
    *lock() = Some(unseal(&sealed, seal)?);
    Ok(())
}

/// Shuts it again: what was read is gone from memory.
pub fn shut() {
    lock().take();
}

pub fn accounts() -> Vec<Account> {
    lock().as_ref().map(|o| o.inside.accounts.clone()).unwrap_or_default()
}

/// The people an account is in doubt about.
pub fn doubted(id: &str) -> Vec<String> {
    lock().as_ref().and_then(|o| o.inside.accounts.iter().find(|a| a.id == id)).map(|a| a.doubt.clone()).unwrap_or_default()
}

/// Puts somebody in doubt, or takes them out of it.
pub fn doubt(id: &str, user: &str, on: bool) -> Result<(), String> {
    if doubted(id).iter().any(|u| u == user) == on {
        return Ok(());
    }
    change(id, |a| {
        a.doubt.retain(|u| u != user);
        if on {
            a.doubt.push(user.into());
        }
    })
}

/// How it's shut, or would be if somebody signed in now.
pub fn how() -> Lock {
    if let Some(o) = lock().as_ref() {
        return o.lock;
    }
    match read_file(&path()) {
        Ok(Some(s)) => s.lock,
        _ => keep::best(),
    }
}

fn write(o: &Open) -> Result<(), String> {
    let data = o.seal.encrypt_value(&o.inside).map_err(|_| "Your accounts couldn’t be encrypted.")?;
    let sealed = Sealed { v: 1, lock: o.lock, cipher: o.cipher.clone(), data: B64.encode(data) };
    let bytes = serde_json::to_vec(&sealed).map_err(|e| e.to_string())?;
    private_dir(&dir())?;
    tubcal_core::local::write_private(&path(), &bytes, true).map_err(|e| format!("Your accounts couldn’t be saved: {e}"))
}

/// A folder nobody else on this computer can look into.
pub fn private_dir(d: &Path) -> Result<(), String> {
    std::fs::create_dir_all(d).map_err(|e| format!("{} couldn’t be made: {e}", d.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn with<T>(f: impl FnOnce(&mut Open) -> T) -> Result<T, String> {
    let mut g = lock();
    if g.is_none() {
        alone()?;
        // the first account: a seal, shut the best way this computer has
        if read_file(&path())?.is_some() {
            return Err("Your chats are locked.".into());
        }
        let seal = StoreCipher::new().map_err(|e| e.to_string())?;
        let key = random()?;
        let how = keep_key(&key)?;
        let cipher = B64.encode(seal.export_with_key(key.as_ref()).map_err(|e| e.to_string())?);
        *g = Some(Open { lock: how, seal, cipher, inside: Inside::default() });
    }
    let o = g.as_mut().expect("just opened");
    let out = f(o);
    write(o)?;
    Ok(out)
}

/// Adds an account, or puts a newer copy of it in place.
pub fn put(a: Account) -> Result<(), String> {
    with(|o| match o.inside.accounts.iter_mut().find(|x| x.id == a.id) {
        Some(x) => *x = a,
        None => o.inside.accounts.push(a),
    })
}

/// The best place this computer has for a key, once it's shown that it gives
/// the key back.
fn keep_key(key: &[u8; 32]) -> Result<Lock, String> {
    let how = keep::best();
    if keep::set(how, key).is_ok() && keep::get(how).is_some_and(|k| k.as_slice() == key) {
        return Ok(how);
    }
    keep::set(Lock::File, key)?;
    Ok(Lock::File)
}

/// Changes an account that's there. Nothing is written when it isn't.
pub fn change(id: &str, f: impl FnOnce(&mut Account)) -> Result<(), String> {
    if !accounts().iter().any(|a| a.id == id) {
        return Ok(());
    }
    with(|o| {
        if let Some(a) = o.inside.accounts.iter_mut().find(|a| a.id == id) {
            f(a);
        }
    })
}

/// Takes an account out, and its files off the disk.
pub fn remove(id: &str) -> Result<(), String> {
    with(|o| o.inside.accounts.retain(|a| a.id != id))?;
    for d in [dir().join(id), cache().join(id)] {
        match std::fs::remove_dir_all(&d) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{} couldn’t be deleted: {e}", d.display())),
            _ => {}
        }
    }
    if accounts().is_empty() {
        forget();
    }
    Ok(())
}

/// From now on a passphrase opens the vault, or (None) a key kept on this
/// computer does. The seal is a new one, so the old key opens nothing more.
pub fn set_passphrase(passphrase: Option<&str>) -> Result<(), String> {
    let mut g = lock();
    let Some(o) = g.as_mut() else { return Err("Sign in first: there’s nothing to lock yet.".into()) };
    let seal = StoreCipher::new().map_err(|e| e.to_string())?;
    let was = o.lock;
    if passphrase.is_none() && was != Lock::Passphrase {
        return Ok(());
    }
    let (how, cipher) = match passphrase {
        Some(p) => (Lock::Passphrase, seal.export(p).map_err(|e| e.to_string())?),
        None => {
            let key = random()?;
            let how = keep_key(&key)?;
            (how, seal.export_with_key(key.as_ref()).map_err(|e| e.to_string())?)
        }
    };
    let new = Open { lock: how, seal, cipher: B64.encode(cipher), inside: o.inside.clone() };
    write(&new)?;
    *o = new;
    if was != Lock::Passphrase {
        // only now: until the new file was written, the old key was the way in
        keep::forget(was);
    }
    Ok(())
}

/// Nobody is signed in any more: the file and the key go.
pub fn forget() {
    let how = how();
    lock().take();
    ALONE.lock().unwrap_or_else(|e| e.into_inner()).take();
    let _ = std::fs::remove_file(path());
    keep::forget(how);
}

/// The random key's place on this computer.
mod keep {
    use super::Lock;
    use base64::Engine;
    use zeroize::Zeroizing;

    pub fn best() -> Lock {
        if cfg!(windows) {
            Lock::Credentials
        } else if keyring::works() {
            Lock::Keyring
        } else {
            Lock::File
        }
    }

    fn file() -> std::path::PathBuf {
        super::dir().join("key")
    }

    /// The key as it's written in its file. A phone's keystore seals it.
    #[cfg(not(phone))]
    fn closed(key: &str) -> Result<Zeroizing<String>, String> {
        Ok(Zeroizing::new(key.to_string()))
    }
    #[cfg(not(phone))]
    fn opened(kept: String) -> Option<String> {
        Some(kept)
    }
    #[cfg(phone)]
    use tubcal_core::bridge::seal as closed;
    #[cfg(phone)]
    fn opened(kept: String) -> Option<String> {
        tubcal_core::bridge::unseal(&kept)
    }

    pub fn get(how: Lock) -> Option<Zeroizing<Vec<u8>>> {
        let text = Zeroizing::new(match how {
            Lock::Keyring => keyring::get()?,
            Lock::Credentials => creds::get()?,
            Lock::File => opened(std::fs::read_to_string(file()).ok()?)?,
            Lock::Passphrase => return None,
        });
        super::B64.decode(text.trim()).ok().map(Zeroizing::new)
    }

    pub fn set(how: Lock, key: &[u8; 32]) -> Result<(), String> {
        let text = Zeroizing::new(super::B64.encode(key));
        match how {
            Lock::Keyring => keyring::set(&text),
            Lock::Credentials => creds::set(&text),
            Lock::File => {
                super::private_dir(&super::dir())?;
                tubcal_core::local::write_private(&file(), closed(&text)?.as_bytes(), true).map_err(|e| format!("The key to your chats couldn’t be saved: {e}"))
            }
            Lock::Passphrase => Ok(()),
        }
    }

    pub fn forget(how: Lock) {
        match how {
            Lock::Keyring => keyring::forget(),
            Lock::Credentials => creds::forget(),
            _ => {}
        }
        let _ = std::fs::remove_file(file());
    }

    /// The desktop's keyring, through libsecret's `secret-tool`.
    mod keyring {
        use std::io::Write;
        use std::process::{Command, Stdio};

        const WHERE: [&str; 4] = ["service", "tubcal-chat", "what", "vault"];

        fn tool() -> Command {
            let mut c = Command::new("secret-tool");
            c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            c
        }

        /// A lookup that finds nothing says nothing; one with no keyring to
        /// ask says why on stderr.
        pub fn works() -> bool {
            if !cfg!(target_os = "linux") {
                return false;
            }
            match tool().args(["lookup", "service", "tubcal-chat", "probe", "1"]).output() {
                Ok(o) => o.stderr.iter().all(u8::is_ascii_whitespace) && (o.status.success() || o.status.code() == Some(1)),
                Err(_) => false,
            }
        }

        pub fn get() -> Option<String> {
            let o = tool().arg("lookup").args(WHERE).output().ok()?;
            o.status.success().then(|| String::from_utf8(o.stdout).ok()).flatten().filter(|s| !s.trim().is_empty())
        }

        pub fn set(secret: &str) -> Result<(), String> {
            let mut child = tool()
                .args(["store", "--label", "Tubcal chat"])
                .args(WHERE)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            if let Some(mut i) = child.stdin.take() {
                i.write_all(secret.as_bytes()).map_err(|e| e.to_string())?;
            }
            let o = child.wait_with_output().map_err(|e| e.to_string())?;
            if o.status.success() { Ok(()) } else { Err(format!("Your keyring wouldn’t keep the key: {}", String::from_utf8_lossy(&o.stderr).trim())) }
        }

        pub fn forget() {
            if cfg!(target_os = "linux") {
                let _ = tool().arg("clear").args(WHERE).output();
            }
        }
    }

    #[cfg(windows)]
    mod creds {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};

        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }

        fn target() -> Vec<u16> {
            wide("Tubcal chat/vault")
        }

        pub fn get() -> Option<String> {
            let t = target();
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

        pub fn set(secret: &str) -> Result<(), String> {
            let mut t = target();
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
            if unsafe { CredWriteW(&c, 0) } == 0 { Err("Windows wouldn’t keep the key to your chats.".into()) } else { Ok(()) }
        }

        pub fn forget() {
            let t = target();
            unsafe {
                CredDeleteW(t.as_ptr(), CRED_TYPE_GENERIC, 0);
            }
        }
    }

    #[cfg(not(windows))]
    mod creds {
        pub fn get() -> Option<String> {
            None
        }
        pub fn set(_: &str) -> Result<(), String> {
            Err("no Credential Manager here".into())
        }
        pub fn forget() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str) -> Account {
        Account {
            id: id.into(),
            user: "@me:example.org".into(),
            homeserver: "https://example.org/".into(),
            name: "Me".into(),
            sliding: "stable".into(),
            key: new_key().unwrap(),
            doubt: vec![],
            session: serde_json::from_value(serde_json::json!({
                "kind": "password",
                "session": { "user_id": "@me:example.org", "device_id": "ABC", "access_token": "very-secret" }
            }))
            .unwrap(),
        }
    }

    fn sealed(cipher: Vec<u8>, seal: &StoreCipher, lock: Lock) -> Sealed {
        let inside = Inside { accounts: vec![account("a1")] };
        Sealed { v: 1, lock, cipher: B64.encode(cipher), data: B64.encode(seal.encrypt_value(&inside).unwrap()) }
    }

    #[test]
    fn the_file_shows_nothing_and_only_its_key_opens_it() {
        let seal = StoreCipher::new().unwrap();
        let key = random().unwrap();
        let s = sealed(seal.export_with_key(key.as_ref()).unwrap(), &seal, Lock::File);
        let text = serde_json::to_string(&s).unwrap();
        for secret in ["very-secret", "@me", "example.org"] {
            assert!(!text.contains(secret) && !text.contains(&B64.encode(secret)));
        }
        let bytes = B64.decode(&s.cipher).unwrap();
        let open = unseal(&s, StoreCipher::import_with_key(key.as_ref(), &bytes).unwrap()).unwrap();
        assert_eq!(open.inside.accounts[0].user, "@me:example.org");
        assert!(StoreCipher::import_with_key(random().unwrap().as_ref(), &bytes).is_err());
    }

    #[test]
    fn a_passphrase_opens_it_and_another_does_not() {
        let seal = StoreCipher::new().unwrap();
        let s = sealed(seal._insecure_export_fast_for_testing("still water").unwrap(), &seal, Lock::Passphrase);
        let bytes = B64.decode(&s.cipher).unwrap();
        assert!(StoreCipher::import("still waters", &bytes).is_err());
        assert!(unseal(&s, StoreCipher::import("still water", &bytes).unwrap()).is_ok());
    }

    #[test]
    fn a_damaged_file_is_never_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("vault.json");
        assert!(read_file(&p).unwrap().is_none());
        std::fs::write(&p, b"{").unwrap();
        assert!(read_file(&p).is_err());
    }
}
