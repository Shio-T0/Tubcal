//! A camera on Linux: Video4Linux, the kernel's own interface, by its device file.
//! The structs are written out from linux/videodev2.h; the test below holds them
//! against the sizes the kernel counts on.

use super::{BUSY, Device, GONE, RATE, SILENT, suits};
use crate::frames;
use livekit::webrtc::prelude::I420Buffer;
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{Error, Result as Io};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};

#[repr(C)]
struct Capability {
    driver: [u8; 16],
    card: [u8; 32],
    bus: [u8; 32],
    version: u32,
    capabilities: u32,
    device: u32,
    rest: [u32; 3],
}

#[repr(C)]
struct FmtDesc {
    index: u32,
    kind: u32,
    flags: u32,
    words: [u8; 32],
    format: u32,
    code: u32,
    rest: [u32; 3],
}

#[repr(C)]
struct FrameSize {
    index: u32,
    format: u32,
    kind: u32,
    /// Its width and height, or the least, the most and the step of each.
    size: [u32; 6],
    rest: [u32; 2],
}

#[repr(C)]
struct FrameTime {
    index: u32,
    format: u32,
    width: u32,
    height: u32,
    kind: u32,
    /// A fraction of a second, or the shortest, the longest and the step.
    time: [u32; 6],
    rest: [u32; 2],
}

#[repr(C, align(8))]
struct Format {
    kind: u32,
    _gap: u32,
    width: u32,
    height: u32,
    format: u32,
    field: u32,
    line: u32,
    size: u32,
    rest: [u32; 44],
}

#[repr(C)]
struct Parm {
    kind: u32,
    capability: u32,
    mode: u32,
    time: [u32; 2],
    rest: [u32; 46],
}

#[repr(C)]
struct Request {
    count: u32,
    kind: u32,
    memory: u32,
    capabilities: u32,
    flags: u32,
}

#[repr(C)]
struct Buffer {
    index: u32,
    kind: u32,
    used: u32,
    flags: u32,
    field: u32,
    time: [i64; 2],
    code: [u32; 4],
    sequence: u32,
    memory: u32,
    offset: u64,
    length: u32,
    rest: u32,
    request: i32,
}

const fn way(dir: u32, nr: u32, size: usize) -> u32 {
    dir << 30 | (size as u32) << 16 | (b'V' as u32) << 8 | nr
}
const READ: u32 = 2;
const WRITE: u32 = 1;
const QUERYCAP: u32 = way(READ, 0, size_of::<Capability>());
const ENUM_FMT: u32 = way(READ | WRITE, 2, size_of::<FmtDesc>());
const S_FMT: u32 = way(READ | WRITE, 5, size_of::<Format>());
const REQBUFS: u32 = way(READ | WRITE, 8, size_of::<Request>());
const QUERYBUF: u32 = way(READ | WRITE, 9, size_of::<Buffer>());
const QBUF: u32 = way(READ | WRITE, 15, size_of::<Buffer>());
const DQBUF: u32 = way(READ | WRITE, 17, size_of::<Buffer>());
const STREAMON: u32 = way(WRITE, 18, 4);
const STREAMOFF: u32 = way(WRITE, 19, 4);
const S_PARM: u32 = way(READ | WRITE, 22, size_of::<Parm>());
const ENUM_SIZES: u32 = way(READ | WRITE, 74, size_of::<FrameSize>());
const ENUM_TIMES: u32 = way(READ | WRITE, 75, size_of::<FrameTime>());

const CAPTURE: u32 = 1;
const MMAP: u32 = 1;
const CAN_CAPTURE: u32 = 1;
const CAN_STREAM: u32 = 0x0400_0000;
const HAS_DEVICE_CAPS: u32 = 0x8000_0000;
/// The picture is broken.
const FLAG_ERROR: u32 = 0x40;

const YUYV: u32 = u32::from_le_bytes(*b"YUYV");
const NV12: u32 = u32::from_le_bytes(*b"NV12");
const MJPG: u32 = u32::from_le_bytes(*b"MJPG");
const JPEG: u32 = u32::from_le_bytes(*b"JPEG");

fn blank<T>() -> T {
    // every one of these is numbers, and nought is a number
    unsafe { std::mem::zeroed() }
}

fn ask<T>(f: &File, what: u32, with: &mut T) -> Io<()> {
    loop {
        // each request goes with the struct its number was made from
        let r = unsafe { libc::ioctl(f.as_raw_fd(), what as _, with as *mut T as *mut c_void) };
        if r >= 0 {
            return Ok(());
        }
        let e = Error::last_os_error();
        if e.raw_os_error() != Some(libc::EINTR) {
            return Err(e);
        }
    }
}

fn words(b: &[u8]) -> String {
    let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

fn open(path: &str) -> Io<File> {
    OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(path)
}

/// Its name, if it's a camera and not a camera's second file, a tuner or an encoder.
fn camera(f: &File) -> Option<String> {
    let mut c: Capability = blank();
    ask(f, QUERYCAP, &mut c).ok()?;
    let can = if c.capabilities & HAS_DEVICE_CAPS != 0 { c.device } else { c.capabilities };
    let is = can & CAN_CAPTURE != 0 && can & CAN_STREAM != 0 && !formats(f).is_empty();
    is.then(|| words(&c.card))
}

pub fn list() -> Vec<Device> {
    let Ok(dir) = std::fs::read_dir("/dev") else { return vec![] };
    let mut found: Vec<u32> = dir.flatten().filter_map(|f| f.file_name().to_str()?.strip_prefix("video")?.parse().ok()).collect();
    found.sort_unstable();
    found
        .into_iter()
        .filter_map(|n| {
            let id = format!("/dev/video{n}");
            let name = camera(&open(&id).ok()?)?;
            // "Integrated Camera: Integrated C"
            let name = name.split(": ").next().unwrap_or_default().to_string();
            Some(Device { name: if name.is_empty() { "Camera".into() } else { name }, id })
        })
        .collect()
}

/// The ways it can send a picture that Tubcal can read.
fn formats(f: &File) -> Vec<u32> {
    let mut out = vec![];
    for index in 0..64 {
        let mut d = FmtDesc { index, kind: CAPTURE, ..blank() };
        if ask(f, ENUM_FMT, &mut d).is_err() {
            break;
        }
        if [YUYV, NV12, MJPG, JPEG].contains(&d.format) {
            out.push(d.format);
        }
    }
    out
}

/// The most pictures a second at a size.
fn rate(f: &File, format: u32, width: u32, height: u32) -> f64 {
    let mut best = 0.0_f64;
    for index in 0..64 {
        let mut t = FrameTime { index, format, width, height, ..blank() };
        if ask(f, ENUM_TIMES, &mut t).is_err() {
            break;
        }
        if t.time[0] > 0 {
            best = best.max(f64::from(t.time[1]) / f64::from(t.time[0]));
        }
        if t.kind != 1 {
            break;
        }
    }
    if best == 0.0 { f64::from(RATE) } else { best }
}

/// The format and size that suit a call best.
fn choose(f: &File) -> Option<(u32, u32, u32)> {
    let mut best: Option<(i64, (u32, u32, u32))> = None;
    for format in formats(f) {
        for index in 0..256 {
            let mut s = FrameSize { index, format, ..blank() };
            if ask(f, ENUM_SIZES, &mut s).is_err() {
                break;
            }
            let (w, h) = if s.kind == 1 {
                (s.size[0], s.size[1])
            } else {
                // any size between two: what's asked for, as near as it goes
                let near = |want: u32, least: u32, most: u32, step: u32| least + (want.clamp(least, most.max(least)) - least) / step.max(1) * step.max(1);
                (near(super::SIZE.0, s.size[0], s.size[1], s.size[2]), near(super::SIZE.1, s.size[3], s.size[4], s.size[5]))
            };
            // a JPEG has to be opened first: only when it's needed
            let work = if matches!(format, MJPG | JPEG) { 1000 } else { 0 };
            let score = suits(w, h, rate(f, format, w, h)) - work;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, (format, w, h)));
            }
            if s.kind != 1 {
                break;
            }
        }
    }
    best.map(|b| b.1)
}

/// The camera's own memory, seen from here.
struct Shared(Vec<(*mut c_void, usize)>);

impl Drop for Shared {
    fn drop(&mut self) {
        for (at, len) in &self.0 {
            unsafe { libc::munmap(*at, *len) };
        }
    }
}

fn why(e: Error) -> String {
    match e.raw_os_error() {
        Some(libc::EBUSY) => BUSY.into(),
        Some(libc::ENODEV | libc::ENOENT | libc::ENXIO) => GONE.into(),
        Some(libc::EACCES | libc::EPERM) => "This account isn’t allowed to use the camera.".into(),
        _ => format!("The camera didn’t start: {e}"),
    }
}

pub fn run(id: &str, stop: &AtomicBool, to: &mut dyn FnMut(I420Buffer)) -> Result<(), String> {
    let id = if id.is_empty() { list().into_iter().next().ok_or(GONE)?.id } else { id.to_string() };
    let f = open(&id).map_err(why)?;
    let (format, w, h) = choose(&f).ok_or("Tubcal can’t read this camera’s pictures.")?;
    let mut set: Format = blank();
    (set.kind, set.width, set.height, set.format) = (CAPTURE, w, h, format);
    ask(&f, S_FMT, &mut set).map_err(why)?;
    if set.format != format {
        return Err("Tubcal can’t read this camera’s pictures.".into());
    }
    let mut p: Parm = blank();
    (p.kind, p.time) = (CAPTURE, [1, RATE]);
    // not every camera lets itself be told
    let _ = ask(&f, S_PARM, &mut p);
    let mut r = Request { count: 4, kind: CAPTURE, memory: MMAP, ..blank() };
    ask(&f, REQBUFS, &mut r).map_err(why)?;
    let mut shared = Shared(vec![]);
    for index in 0..r.count {
        let mut b = Buffer { index, kind: CAPTURE, memory: MMAP, ..blank() };
        ask(&f, QUERYBUF, &mut b).map_err(why)?;
        let at = unsafe {
            libc::mmap(std::ptr::null_mut(), b.length as usize, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), b.offset as libc::off_t)
        };
        if at == libc::MAP_FAILED {
            return Err(why(Error::last_os_error()));
        }
        shared.0.push((at, b.length as usize));
        ask(&f, QBUF, &mut b).map_err(why)?;
    }
    let mut kind = CAPTURE;
    ask(&f, STREAMON, &mut kind).map_err(why)?;
    let done = stream(&f, &shared, &set, stop, to);
    let _ = ask(&f, STREAMOFF, &mut kind);
    done
}

fn stream(f: &File, shared: &Shared, set: &Format, stop: &AtomicBool, to: &mut dyn FnMut(I420Buffer)) -> Result<(), String> {
    let mut quiet = 0;
    while !stop.load(Ordering::Relaxed) {
        let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut p, 1, 200) };
        if n == 0 {
            quiet += 1;
            // some take a few seconds to wake up
            if quiet > 40 {
                return Err(SILENT.into());
            }
            continue;
        }
        let mut b = Buffer { kind: CAPTURE, memory: MMAP, ..blank() };
        if let Err(e) = ask(f, DQBUF, &mut b) {
            if e.raw_os_error() == Some(libc::EAGAIN) {
                // unplugged, poll says so again and again
                if p.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                    return Err(GONE.into());
                }
                continue;
            }
            return Err(why(e));
        }
        if let Some((at, len)) = shared.0.get(b.index as usize)
            && b.flags & FLAG_ERROR == 0
        {
            // ours until it's handed back below
            let bytes = unsafe { std::slice::from_raw_parts(*at as *const u8, (b.used as usize).min(*len)) };
            if let Some(i) = read(bytes, set) {
                quiet = 0;
                to(i);
            }
        }
        ask(f, QBUF, &mut b).map_err(why)?;
    }
    Ok(())
}

fn read(bytes: &[u8], set: &Format) -> Option<I420Buffer> {
    let (w, h) = (set.width, set.height);
    let line = |least: u32| set.line.max(least) as usize;
    match set.format {
        YUYV => frames::from_yuyv(bytes, line(w * 2), w, h),
        NV12 => {
            let s = line(w);
            let (light, colour) = bytes.split_at_checked(s * h as usize)?;
            frames::from_nv12(light, s, colour, s, w, h)
        }
        _ => frames::from_jpeg(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_s_numbers() {
        assert_eq!(
            [QUERYCAP, ENUM_FMT, S_FMT, REQBUFS, QUERYBUF, QBUF, DQBUF, STREAMON, STREAMOFF, S_PARM, ENUM_SIZES, ENUM_TIMES],
            [
                0x8068_5600, 0xc040_5602, 0xc0d0_5605, 0xc014_5608, 0xc058_5609, 0xc058_560f, 0xc058_5611, 0x4004_5612, 0x4004_5613, 0xc0cc_5616,
                0xc02c_564a, 0xc034_564b
            ]
        );
    }
}
