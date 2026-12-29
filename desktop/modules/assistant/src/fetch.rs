//! Big files from the web: models and, where there's none, Ollama. Each has its
//! sum written down here, and nothing is kept unless it's that. An archive is
//! unpacked while it comes, so it's never on the disk twice; a line that breaks
//! off is picked up where it was.

use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// As it is.
    File,
    TarBz2,
    TarZst,
    TarGz,
    Zip,
}

#[derive(Clone, Copy, Debug)]
pub struct Thing {
    /// Its folder.
    pub name: &'static str,
    pub from: &'static str,
    pub path: &'static str,
    pub file: &'static str,
    pub ext: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub form: Form,
}

impl Thing {
    fn url(&self) -> String {
        format!("{}/{}/{}{}", self.from, self.path, self.file, self.ext)
    }
}

pub const STOPPED: &str = "Stopped.";

/// It's there, whole: a folder gets its name only once everything in it is.
pub fn here(t: &Thing, store: &Path) -> bool {
    store.join(t.name).is_dir()
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .max_redirects(5)
            .user_agent(concat!("Tubcal/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

/// The bytes of a file on the web, in one piece whatever the line does.
struct Flow<'a> {
    url: String,
    body: Option<Box<dyn Read + Send>>,
    got: u64,
    size: u64,
    hash: Sha256,
    /// Times it broke off since the last byte.
    broke: u32,
    stop: &'a AtomicBool,
    told: &'a dyn Fn(u64),
    trouble: Option<String>,
}

impl<'a> Flow<'a> {
    fn new(t: &Thing, stop: &'a AtomicBool, told: &'a dyn Fn(u64)) -> Self {
        Flow { url: t.url(), body: None, got: 0, size: t.size, hash: Sha256::new(), broke: 0, stop, told, trouble: None }
    }

    fn open(&mut self) -> Result<(), String> {
        let mut r = agent().get(&self.url);
        if self.got > 0 {
            r = r.header("Range", format!("bytes={}-", self.got));
        }
        let host = self.url.split('/').nth(2).unwrap_or("The server").to_string();
        let res = r.call().map_err(|e| match e {
            ureq::Error::StatusCode(n) => format!("{host} answered {n}. Try again later."),
            _ => format!("{host} couldn't be reached. Is this computer online?"),
        })?;
        if self.got > 0 && res.status().as_u16() != 206 {
            return Err("The download was interrupted and can't be resumed. Try again.".into());
        }
        self.body = Some(Box::new(res.into_body().into_reader()));
        Ok(())
    }
}

impl Read for Flow<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                self.trouble = Some(STOPPED.into());
                return Err(io::Error::other(STOPPED));
            }
            if self.got >= self.size {
                return Ok(0);
            }
            let step = match &mut self.body {
                None => match self.open() {
                    Ok(()) => continue,
                    Err(e) => Err(e),
                },
                Some(b) => {
                    let most = buf.len().min((self.size - self.got) as usize);
                    match b.read(&mut buf[..most]) {
                        Ok(0) => Err("The download was interrupted.".to_string()),
                        Ok(n) => Ok(n),
                        Err(_) => Err("The download was interrupted.".to_string()),
                    }
                }
            };
            match step {
                Ok(n) => {
                    self.got += n as u64;
                    self.broke = 0;
                    self.hash.update(&buf[..n]);
                    (self.told)(self.got);
                    return Ok(n);
                }
                Err(e) => {
                    self.body = None;
                    self.broke += 1;
                    if self.broke > 5 || e.contains("answered 4") {
                        self.trouble = Some(e.clone());
                        return Err(io::Error::other(e));
                    }
                    std::thread::sleep(Duration::from_millis(400 * u64::from(self.broke * self.broke)));
                }
            }
        }
    }
}

/// Fetches it into its folder in `store`. `keep`: which of an archive's files,
/// by their paths in it.
pub fn bring(t: &Thing, store: &Path, keep: &dyn Fn(&str) -> bool, stop: &AtomicBool, told: &dyn Fn(u64)) -> Result<(), String> {
    if here(t, store) {
        return Ok(());
    }
    let disk = |e: io::Error| format!("It couldn't be written to {}: {e}", store.display());
    std::fs::create_dir_all(store).map_err(disk)?;
    let new = tempfile::Builder::new().prefix(".new-").tempdir_in(store).map_err(disk)?;
    let mut flow = Flow::new(t, stop, told);
    let made = unpack(t, &mut flow, new.path(), keep);
    let trouble = flow.trouble.take();
    if let Err(e) = made {
        // what the line said explains more than what the unpacking made of it
        return Err(trouble.unwrap_or(e));
    }
    check(flow, t)?;
    // an archive with everything in one folder: that folder is the thing
    let inside: Vec<PathBuf> = std::fs::read_dir(new.path()).map_err(disk)?.flatten().map(|e| e.path()).collect();
    let from = match inside.as_slice() {
        [one] if one.is_dir() && t.form == Form::TarBz2 => one.clone(),
        _ => new.path().to_path_buf(),
    };
    let to = store.join(t.name);
    match std::fs::rename(&from, &to) {
        Ok(()) => {
            if from == new.path() {
                let _ = new.keep();
            }
            Ok(())
        }
        Err(_) if to.is_dir() => Ok(()),
        Err(e) => Err(disk(e)),
    }
}

/// Whatever is left after the archive's own end belongs to the sum too.
fn check(mut flow: Flow, t: &Thing) -> Result<(), String> {
    let mut rest = vec![0; 64 * 1024];
    while flow.read(&mut rest).map_err(|e| e.to_string())? > 0 {}
    let sum: String = flow.hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if flow.got != t.size || sum != t.sha256 {
        return Err("The download isn't the file Tubcal expected, so it was deleted.".into());
    }
    Ok(())
}

fn unpack(t: &Thing, flow: &mut Flow, to: &Path, keep: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let bad = |e: io::Error| format!("The download can't be unpacked: {e}");
    match t.form {
        Form::File => {
            let mut out = std::fs::File::create_new(to.join(format!("{}{}", t.file, t.ext))).map_err(bad)?;
            io::copy(flow, &mut out).map_err(bad)?;
            Ok(())
        }
        Form::TarBz2 => untar(bzip2::read::BzDecoder::new(io::BufReader::with_capacity(256 * 1024, flow)), to, keep).map_err(bad),
        Form::TarGz => untar(flate2::read::GzDecoder::new(io::BufReader::with_capacity(256 * 1024, flow)), to, keep).map_err(bad),
        Form::TarZst => {
            let d = ruzstd::decoding::StreamingDecoder::new(io::BufReader::with_capacity(256 * 1024, flow)).map_err(|e| format!("The download can't be unpacked: {e}"))?;
            untar(d, to, keep).map_err(bad)
        }
        Form::Zip => {
            // a zip has its list at the end: all of it first
            let mut file = tempfile::tempfile_in(to).map_err(bad)?;
            io::copy(flow, &mut file).map_err(bad)?;
            file.flush().map_err(bad)?;
            unzip(file, to, keep)
        }
    }
}

fn untar(from: impl Read, to: &Path, keep: &dyn Fn(&str) -> bool) -> io::Result<()> {
    let mut tar = tar::Archive::new(from);
    tar.set_preserve_ownerships(false);
    tar.set_unpack_xattrs(false);
    for e in tar.entries()? {
        let mut e = e?;
        let name = e.path()?.to_string_lossy().replace('\\', "/");
        let name = name.trim_start_matches("./");
        // files and the links between them; nothing else belongs in these
        let kind = e.header().entry_type();
        if !(kind.is_file() || kind.is_symlink() || kind.is_hard_link() || kind.is_dir()) || (!kind.is_dir() && !keep(name)) {
            continue;
        }
        // refuses a path that leads out of the folder, through a link too
        e.unpack_in(to)?;
    }
    Ok(())
}

fn unzip(file: std::fs::File, to: &Path, keep: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("The download can't be unpacked: {e}");
    let mut zip = zip::ZipArchive::new(file).map_err(|e| bad(&e))?;
    for i in 0..zip.len() {
        let mut e = zip.by_index(i).map_err(|e| bad(&e))?;
        let name = e.enclosed_name().ok_or("The download can't be unpacked.")?;
        if e.is_dir() || !keep(&name.to_string_lossy().replace('\\', "/")) {
            continue;
        }
        let path = to.join(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| bad(&e))?;
        }
        let mut out = std::fs::File::create_new(&path).map_err(|e| bad(&e))?;
        io::copy(&mut e, &mut out).map_err(|e| bad(&e))?;
    }
    Ok(())
}

/// "129 MB", "1.8 GB".
pub fn size_words(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 { format!("{:.1} GB", mb / 1000.0) } else { format!("{:.0} MB", mb.max(1.0)) }
}
