//! Tubcal's own copy of Ollama, for a computer that has none. It's Ollama's
//! release as it is, in the module's folder with the models it downloads, and it
//! runs while Tubcal does: on an address only this computer has, never at start-up
//! and never for anyone else. Taking the module off takes all of it.

use super::host::Host;
use crate::fetch::{self, Form, Thing};
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const FROM: &str = "https://github.com/ollama/ollama/releases/download";
const VERSION: &str = "v0.40.25";

pub const THING: Thing = if cfg!(windows) {
    Thing { name: "ollama-0.40.25", from: FROM, path: VERSION, file: "ollama-windows-amd64", ext: ".zip", size: 1_808_745_969, sha256: "200af8fb0c11526e1f35fff6302edd18908e571da77d30a228eeed49a73b0ec1", form: Form::Zip }
} else if cfg!(target_os = "macos") {
    Thing { name: "ollama-0.40.25", from: FROM, path: VERSION, file: "ollama-darwin", ext: ".tgz", size: 195_338_844, sha256: "156f23311c9c6fe4c103f9f8dcbb9333856993d670991ab77205cfe23eadd988", form: Form::TarGz }
} else {
    Thing { name: "ollama-0.40.25", from: FROM, path: VERSION, file: "ollama-linux-amd64", ext: ".tar.zst", size: 1_756_992_961, sha256: "48dae470e2cf4a5d42d36dcf8a9364facef4bd277bf2a7a5e7518a9991d4ef99", form: Form::TarZst }
};

struct Running {
    child: Child,
    host: Host,
    /// Windows ends everything in it once this is let go of, however Tubcal ends.
    #[cfg(windows)]
    #[allow(dead_code)]
    job: job::Job,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn store() -> PathBuf {
    crate::folder().join("ollama")
}

pub fn here() -> bool {
    fetch::here(&THING, &store())
}

pub fn bring(stop: &AtomicBool, told: &dyn Fn(u64)) -> Result<(), String> {
    // graphics cards that aren't in this computer need no libraries for them. An
    // NVIDIA card has its driver's files; the rest runs on Vulkan or the processor
    let nvidia = super::models::nvidia();
    let keep = move |name: &str| nvidia || !(name.contains("/cuda_") || name.contains("/mlx_cuda"));
    fetch::bring(&THING, &store(), &keep, stop, told)?;
    // an older one that Tubcal fetched before
    for e in std::fs::read_dir(store()).into_iter().flatten().flatten() {
        let name = e.file_name();
        if name.to_str().is_some_and(|n| n.starts_with("ollama-") && n != THING.name) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    Ok(())
}

/// Takes it off the computer with its models: another Ollama answers now.
pub fn remove() -> Result<(), String> {
    stop();
    std::fs::remove_dir_all(store()).map_err(|e| format!("Tubcal's copy of Ollama can't be deleted: {e}"))
}

fn program() -> PathBuf {
    let d = store().join(THING.name);
    if cfg!(windows) {
        d.join("ollama.exe")
    } else if d.join("bin/ollama").is_file() {
        d.join("bin/ollama")
    } else {
        d.join("ollama")
    }
}

/// Where it answers, started if it isn't running. Waits for it: never on the
/// interface thread.
pub fn host() -> Result<Host, String> {
    let mut r = RUNNING.lock().map_err(|e| e.to_string())?;
    if let Some(run) = r.as_mut() {
        if matches!(run.child.try_wait(), Ok(None)) {
            return Ok(run.host);
        }
        *r = None;
    }
    let run = start()?;
    let host = run.host;
    *r = Some(run);
    drop(r);
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) {
        if host.version().is_ok() {
            return Ok(host);
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    stop();
    Err("Tubcal's copy of Ollama didn't start.".into())
}

fn start() -> Result<Running, String> {
    let no = |e: std::io::Error| format!("Tubcal's copy of Ollama can't be started: {e}");
    // a free one, asked for a moment before it's used
    let port = TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr()).map_err(no)?.port();
    let host = SocketAddr::from(([127, 0, 0, 1], port));
    let home = store();
    std::fs::create_dir_all(home.join("models")).map_err(no)?;
    let mut c;
    if cfg!(unix) {
        // the shell waits for a line that never comes: when Tubcal ends, however it
        // ends, the pipe closes, and Ollama is told to stop
        c = Command::new("/bin/sh");
        c.args(["-c", "\"$0\" serve </dev/null & p=$!; trap 'kill $p' TERM INT; read -r _; kill $p; wait $p"]).arg(program());
    } else {
        c = Command::new(program());
        c.arg("serve");
    }
    c.env("OLLAMA_HOST", host.to_string())
        .env("OLLAMA_MODELS", home.join("models"))
        .env("OLLAMA_KEEP_ALIVE", super::host::KEEP)
        .env("OLLAMA_NOHISTORY", "1")
        .env("OLLAMA_NO_CLOUD", "1")
        .env("OLLAMA_MAX_LOADED_MODELS", "1")
        .env("OLLAMA_NUM_PARALLEL", "1")
        .env_remove("OLLAMA_ORIGINS")
        .current_dir(&home)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // it keeps a key of its own in its home; that belongs in the module's folder
    if cfg!(windows) {
        c.env("USERPROFILE", &home);
    } else {
        c.env("HOME", &home);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let child = c.spawn().map_err(no)?;
    #[cfg(windows)]
    let job = job::Job::of(&child).map_err(no)?;
    Ok(Running {
        child,
        host: Host(host),
        #[cfg(windows)]
        job,
    })
}

/// Ends it, if it runs.
pub fn stop() {
    let Some(mut run) = RUNNING.lock().ok().and_then(|mut r| r.take()) else { return };
    if let Some(mut line) = run.child.stdin.take() {
        let _ = line.write_all(b"\n");
    }
    if cfg!(windows) {
        let _ = run.child.kill();
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        if !matches!(run.child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let _ = run.child.kill();
    let _ = run.child.wait();
}

#[cfg(windows)]
mod job {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };

    pub struct Job(HANDLE);
    // a handle is a number; nobody else has this one
    unsafe impl Send for Job {}

    impl Job {
        pub fn of(child: &std::process::Child) -> io::Result<Job> {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = Job(h);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                if SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&raw const info).cast(), size) == 0 || AssignProcessToJobObject(h, child.as_raw_handle() as HANDLE) == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
