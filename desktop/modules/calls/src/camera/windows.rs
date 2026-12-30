//! A camera on Windows: Media Foundation's source reader, which also turns whatever
//! the camera sends into NV12.

use super::{BUSY, Device, GONE, SILENT, suits};
use crate::frames;
use livekit::webrtc::prelude::I420Buffer;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::core::{Error, GUID, PWSTR, Result as Win};

const FIRST: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Media Foundation, for as long as this thread needs it.
struct Ready;

impl Ready {
    fn new() -> Win<Ready> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                CoUninitialize();
                return Err(e);
            }
        }
        Ok(Ready)
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn attributes(n: u32) -> Win<IMFAttributes> {
    let mut a = None;
    unsafe { MFCreateAttributes(&mut a, n)? };
    a.ok_or_else(Error::empty)
}

fn found() -> Win<Vec<IMFActivate>> {
    let a = attributes(1)?;
    let mut out = vec![];
    unsafe {
        a.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let (mut all, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
        MFEnumDeviceSources(&a, &mut all, &mut n)?;
        if !all.is_null() {
            for i in 0..n as usize {
                // each is taken out, so that it's let go of once
                out.extend(std::ptr::read(all.add(i)));
            }
            CoTaskMemFree(Some(all as *const _));
        }
    }
    Ok(out)
}

fn words(a: &IMFActivate, what: &GUID) -> String {
    let (mut s, mut n) = (PWSTR::null(), 0);
    unsafe {
        if a.GetAllocatedString(what, &mut s, &mut n).is_err() || s.is_null() {
            return String::new();
        }
        let out = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0 as *const _));
        out
    }
}

fn device(a: &IMFActivate) -> Device {
    let name = words(a, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME);
    Device { id: words(a, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK), name: if name.is_empty() { "Camera".into() } else { name } }
}

/// On a thread of its own: the window's thread has COM set up another way.
pub fn list() -> Vec<Device> {
    let look = || {
        let _ready = Ready::new().ok()?;
        Some(found().ok()?.iter().map(device).collect())
    };
    std::thread::spawn(look).join().ok().flatten().unwrap_or_default()
}

fn why(e: Error) -> String {
    let c = e.code();
    if c == E_ACCESSDENIED {
        "Windows doesn’t let apps use the camera: Settings, Privacy & security, Camera.".into()
    } else if c == MF_E_HW_MFT_FAILED_START_STREAMING || c == MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED {
        BUSY.into()
    } else if c == MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED {
        GONE.into()
    } else {
        format!("The camera didn’t start: {}", e.message())
    }
}

pub fn run(id: &str, stop: &AtomicBool, to: &mut dyn FnMut(I420Buffer)) -> Result<(), String> {
    let _ready = Ready::new().map_err(why)?;
    let all = found().map_err(why)?;
    let it = all.iter().find(|a| id.is_empty() || device(a).id == id).ok_or(GONE)?;
    let source: IMFMediaSource = unsafe { it.ActivateObject() }.map_err(why)?;
    let done = read(&source, stop, to);
    // this is what turns its light off
    unsafe {
        let _ = source.Shutdown();
        let _ = it.ShutdownObject();
    }
    done
}

/// Two numbers kept as one.
fn pair(t: &IMFMediaType, what: &GUID) -> (u32, u32) {
    let v = unsafe { t.GetUINT64(what) }.unwrap_or(0);
    ((v >> 32) as u32, v as u32)
}

/// The size and rate that suit a call best, among what the camera has.
fn choose(r: &IMFSourceReader) -> Option<IMFMediaType> {
    let mut best: Option<(i64, IMFMediaType)> = None;
    for i in 0..512 {
        let Ok(t) = (unsafe { r.GetNativeMediaType(FIRST, i) }) else { break };
        let ((w, h), (n, d)) = (pair(&t, &MF_MT_FRAME_SIZE), pair(&t, &MF_MT_FRAME_RATE));
        let rate = if d == 0 { 30.0 } else { f64::from(n) / f64::from(d) };
        // a JPEG has to be opened first: only when it's needed
        let packed = unsafe { t.GetGUID(&MF_MT_SUBTYPE) }.is_ok_and(|g| g == MFVideoFormat_MJPG);
        let score = suits(w, h, rate) - if packed { 1000 } else { 0 };
        if w > 0 && h > 0 && best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, t));
        }
    }
    best.map(|b| b.1)
}

fn read(source: &IMFMediaSource, stop: &AtomicBool, to: &mut dyn FnMut(I420Buffer)) -> Result<(), String> {
    let reader = unsafe {
        let a = attributes(1).map_err(why)?;
        a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).map_err(why)?;
        MFCreateSourceReaderFromMediaSource(source, &a).map_err(why)?
    };
    let native = choose(&reader).ok_or(SILENT)?;
    let size = pair(&native, &MF_MT_FRAME_SIZE);
    unsafe {
        reader.SetCurrentMediaType(FIRST, None, &native).map_err(why)?;
        let t = MFCreateMediaType().map_err(why)?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(why)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(why)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(size.0) << 32 | u64::from(size.1)).map_err(why)?;
        reader.SetCurrentMediaType(FIRST, None, &t).map_err(why)?;
    }
    let mut shape = shape(&reader)?;
    let mut quiet = std::time::Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let (mut flags, mut sample) = (0, None);
        unsafe { reader.ReadSample(FIRST, 0, None, Some(&mut flags), None, Some(&mut sample)) }.map_err(why)?;
        if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
            return Err(GONE.into());
        }
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            shape = self::shape(&reader)?;
        }
        if let Some(i) = sample.and_then(|s: IMFSample| picture(&s, shape)) {
            quiet = std::time::Instant::now();
            to(i);
        } else if quiet.elapsed().as_secs() >= 8 {
            return Err(SILENT.into());
        }
    }
    Ok(())
}

/// Width, height and how far one line is from the next.
fn shape(r: &IMFSourceReader) -> Result<(u32, u32, usize), String> {
    let t = unsafe { r.GetCurrentMediaType(FIRST) }.map_err(why)?;
    let (w, h) = pair(&t, &MF_MT_FRAME_SIZE);
    let line = unsafe { t.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(w) as i32;
    Ok((w, h, line.unsigned_abs().max(w) as usize))
}

fn picture(s: &IMFSample, (w, h, line): (u32, u32, usize)) -> Option<I420Buffer> {
    unsafe {
        let b = s.ConvertToContiguousBuffer().ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        b.Lock(&mut at, None, Some(&mut len)).ok()?;
        let bytes = std::slice::from_raw_parts(at, len as usize);
        // some buffers are handed over without the gaps between their lines
        let line = if bytes.len() >= line * h as usize * 3 / 2 { line } else { w as usize };
        let out = bytes.split_at_checked(line * h as usize).and_then(|(light, colour)| frames::from_nv12(light, line, colour, line, w, h));
        let _ = b.Unlock();
        out
    }
}
