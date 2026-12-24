//! Which models suit this computer. A few that were tried with what the Assistant
//! asks of them: choosing where to look, and answering shortly in your language.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

pub struct Offer {
    pub model: &'static str,
    pub name: &'static str,
    pub words: &'static str,
    /// To download.
    pub size: u64,
    /// In memory while it's used.
    pub room: u64,
}

const GB: u64 = 1_000_000_000;

pub const OFFERS: &[Offer] = &[
    Offer { model: "qwen3.5:2b", name: "Qwen 3.5, small", words: "Quick on any computer. Fine for finding things and short answers.", size: 2_680_000_000, room: 4 * GB },
    Offer { model: "qwen3.5:4b", name: "Qwen 3.5, medium", words: "Understands more, and still answers quickly on most graphics cards.", size: 3_320_000_000, room: 5 * GB },
    Offer { model: "qwen3.5:9b", name: "Qwen 3.5, large", words: "The best at long questions and at putting things together.", size: 6_550_000_000, room: 8 * GB },
    Offer { model: "qwen3.5:27b", name: "Qwen 3.5, very large", words: "For a graphics card with 24 GB, or a Mac with 48.", size: 17_480_000_000, room: 21 * GB },
];

/// What this computer has to think with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Computer {
    pub memory: u64,
    /// The graphics card's own memory; 0 without one Ollama can use.
    pub card: u64,
}

impl Computer {
    /// The one to suggest: the largest that's quick here. On a graphics card it has
    /// to fit there (what doesn't fit is slow), and a processor alone wants a small
    /// one.
    pub fn suits(&self) -> &'static Offer {
        let fits = |o: &&Offer| {
            if self.card >= 3 * GB {
                // the desktop needs a little of the card too
                o.room <= self.card + GB / 2
            } else {
                o.model == OFFERS[0].model || (o.model == OFFERS[1].model && self.memory >= 24 * GB)
            }
        };
        OFFERS.iter().rev().find(fits).unwrap_or(&OFFERS[0])
    }

    /// It runs here, but not at the pace of a talk.
    pub fn slow(&self, o: &Offer) -> bool {
        let suits = self.suits();
        o.room > suits.room && o.room > self.card + GB / 2
    }

    /// It can be had here at all.
    pub fn can(&self, o: &Offer) -> bool {
        o.room <= self.card.max(self.memory.saturating_sub(4 * GB))
    }

    /// "8 GB on the graphics card and 32 GB of memory"
    pub fn words(&self) -> String {
        let gb = |b: u64| (b as f64 / 1_073_741_824.0).round() as u64;
        match (self.card > 0, cfg!(target_os = "macos")) {
            (true, false) => format!("{} GB on the graphics card and {} GB of memory", gb(self.card), gb(self.memory)),
            _ => format!("{} GB of memory", gb(self.memory)),
        }
    }
}

/// How much a model is given to read at most, in tokens: what was found and what
/// was said. More would take memory from the model itself.
pub fn reach(m: &super::host::Model) -> u64 {
    m.reach.clamp(2048, 8192)
}

fn first_number(cmd: &str, args: &[&str]) -> Option<u64> {
    let mut c = Command::new(cmd);
    c.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().filter_map(|l| l.trim().split_whitespace().next()?.parse().ok()).max()
}

/// An NVIDIA card with its driver.
pub fn nvidia() -> bool {
    if cfg!(target_os = "macos") {
        return false;
    }
    if cfg!(windows) { std::path::Path::new("C:\\Windows\\System32\\nvml.dll").exists() } else { std::path::Path::new("/proc/driver/nvidia/version").exists() }
}

fn memory() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        text.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().split(' ').next()?.parse::<u64>().ok()).unwrap_or(0) * 1024
    }
    #[cfg(target_os = "macos")]
    {
        first_number("/usr/sbin/sysctl", &["-n", "hw.memsize"]).unwrap_or(0)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 { m.ullTotalPhys } else { 0 }
    }
}

fn card(memory: u64) -> u64 {
    if cfg!(target_os = "macos") {
        // a Mac's memory is the card's too, most of it
        return memory * 2 / 3;
    }
    let mut most = 0;
    if nvidia() {
        most = first_number("nvidia-smi", &["--query-gpu=memory.total", "--format=csv,noheader,nounits"]).unwrap_or(0) * 1024 * 1024;
    }
    // AMD's driver says it in a file
    for d in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        if let Some(b) = std::fs::read_to_string(d.path().join("device/mem_info_vram_total")).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
            most = most.max(b);
        }
    }
    most
}

/// Looks once. Not on the interface thread.
pub fn computer() -> Computer {
    static C: OnceLock<Computer> = OnceLock::new();
    *C.get_or_init(|| {
        let memory = memory();
        Computer { memory, card: card(memory) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_suggestion_fits_the_computer() {
        let of = |memory: u64, card: u64| Computer { memory: memory << 30, card: card << 30 }.suits().model;
        assert_eq!(of(8, 0), "qwen3.5:2b");
        assert_eq!(of(32, 0), "qwen3.5:4b");
        assert_eq!(of(32, 8), "qwen3.5:9b");
        assert_eq!(of(16, 6), "qwen3.5:4b");
        assert_eq!(of(64, 24), "qwen3.5:27b");
        // a card too small to help
        assert_eq!(of(16, 2), "qwen3.5:2b");
        assert!(!Computer { memory: 16 << 30, card: 0 }.can(&OFFERS[3]));
    }
}
