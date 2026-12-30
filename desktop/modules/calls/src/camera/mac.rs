//! A camera on a Mac: AVFoundation, which hands over NV12 when it's asked to.

use super::{Device, GONE, SILENT};
use crate::frames;
use block2::RcBlock;
use dispatch2::DispatchQueue;
use livekit::webrtc::prelude::I420Buffer;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::*;
use objc2_core_media::CMSampleBuffer;
use objc2_core_video::*;
use objc2_foundation::{NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

struct Inner {
    to: SyncSender<I420Buffer>,
}

define_class!(
    // It has nothing to look after when it goes, and no subclass.
    #[unsafe(super(NSObject))]
    #[name = "TubcalCameraFrames"]
    #[ivars = Inner]
    struct Frames;

    unsafe impl NSObjectProtocol for Frames {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Frames {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        unsafe fn took(&self, _output: &AVCaptureOutput, sample: &CMSampleBuffer, _from: &AVCaptureConnection) {
            if let Some(i) = picture(sample) {
                // one that isn't taken in time is dropped
                let _ = self.ivars().to.try_send(i);
            }
        }
    }
);

impl Frames {
    fn new(to: SyncSender<I420Buffer>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Inner { to });
        unsafe { msg_send![super(this), init] }
    }
}

fn picture(sample: &CMSampleBuffer) -> Option<I420Buffer> {
    let p = unsafe { sample.image_buffer() }?;
    let read_only = CVPixelBufferLockFlags::ReadOnly;
    unsafe {
        if CVPixelBufferLockBaseAddress(&p, read_only) != kCVReturnSuccess {
            return None;
        }
        let plane = |n: usize| {
            let at = CVPixelBufferGetBaseAddressOfPlane(&p, n) as *const u8;
            let line = CVPixelBufferGetBytesPerRowOfPlane(&p, n);
            let rows = CVPixelBufferGetHeightOfPlane(&p, n);
            (!at.is_null()).then(|| (std::slice::from_raw_parts(at, line * rows), line))
        };
        let (w, h) = (CVPixelBufferGetWidth(&p) as u32, CVPixelBufferGetHeight(&p) as u32);
        let out = match (plane(0), plane(1)) {
            (Some((light, a)), Some((colour, b))) => frames::from_nv12(light, a, colour, b, w, h),
            _ => None,
        };
        CVPixelBufferUnlockBaseAddress(&p, read_only);
        out
    }
}

fn video() -> Option<&'static AVMediaType> {
    unsafe { AVMediaTypeVideo }
}

pub fn list() -> Vec<Device> {
    let Some(kind) = video() else { return vec![] };
    // it's out of favour, but it's the one call that finds every kind there is
    #[allow(deprecated)]
    let all = unsafe { AVCaptureDevice::devicesWithMediaType(kind) };
    all.iter().map(|d| unsafe { Device { id: d.uniqueID().to_string(), name: d.localizedName().to_string() } }).collect()
}

/// macOS asks once, and the answer is waited for.
fn allowed(kind: &AVMediaType, stop: &AtomicBool) -> Result<(), String> {
    const NO: &str = "macOS doesn’t let Tubcal use the camera: System Settings, Privacy & Security, Camera.";
    let so = unsafe { AVCaptureDevice::authorizationStatusForMediaType(kind) };
    if so == AVAuthorizationStatus::Authorized {
        return Ok(());
    }
    if so != AVAuthorizationStatus::NotDetermined {
        return Err(NO.into());
    }
    let (tell, told) = sync_channel(1);
    let answer = RcBlock::new(move |yes: Bool| {
        let _ = tell.try_send(yes.as_bool());
    });
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(kind, &answer) };
    while !stop.load(Ordering::Relaxed) {
        match told.recv_timeout(Duration::from_millis(200)) {
            Ok(true) => return Ok(()),
            Ok(false) | Err(RecvTimeoutError::Disconnected) => return Err(NO.into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    Err(String::new())
}

pub fn run(id: &str, stop: &AtomicBool, to: &mut dyn FnMut(I420Buffer)) -> Result<(), String> {
    let kind = video().ok_or(GONE)?;
    allowed(kind, stop)?;
    let device = unsafe {
        if id.is_empty() { AVCaptureDevice::defaultDeviceWithMediaType(kind) } else { AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(id)) }
    }
    .ok_or(GONE)?;
    let input = unsafe { AVCaptureDeviceInput::deviceInputWithDevice_error(&device) }.map_err(|e| format!("The camera didn’t start: {}", e.localizedDescription()))?;
    let (tx, rx) = sync_channel(1);
    let frames = Frames::new(tx);
    let queue = DispatchQueue::new("tubcal.camera", None);
    let (session, output) = unsafe { (AVCaptureSession::new(), AVCaptureVideoDataOutput::new()) };
    unsafe {
        session.beginConfiguration();
        if session.canSetSessionPreset(AVCaptureSessionPreset1280x720) {
            session.setSessionPreset(AVCaptureSessionPreset1280x720);
        }
        if !session.canAddInput(&input) || !session.canAddOutput(&output) {
            session.commitConfiguration();
            return Err("The camera didn’t start.".into());
        }
        session.addInput(&input);
        let key: &NSString = &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
        let nv12 = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        let nv12: &AnyObject = &nv12;
        output.setVideoSettings(Some(&NSDictionary::from_slices(&[key], &[nv12])));
        output.setAlwaysDiscardsLateVideoFrames(true);
        output.setSampleBufferDelegate_queue(Some(ProtocolObject::from_ref(&*frames)), Some(&queue));
        session.addOutput(&output);
        session.commitConfiguration();
        session.startRunning();
    }
    let mut quiet = Instant::now();
    let mut done = Ok(());
    while !stop.load(Ordering::Relaxed) {
        if let Ok(i) = rx.recv_timeout(Duration::from_millis(200)) {
            quiet = Instant::now();
            to(i);
        } else if !unsafe { device.isConnected() } {
            done = Err(GONE.into());
            break;
        } else if quiet.elapsed().as_secs() >= 8 {
            done = Err(SILENT.into());
            break;
        }
    }
    unsafe {
        session.stopRunning();
        output.setSampleBufferDelegate_queue(None, None);
    }
    done
}
