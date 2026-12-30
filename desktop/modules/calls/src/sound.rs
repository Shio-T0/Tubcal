//! The microphone and the loudspeaker. The engine takes the echo of the others out of
//! what you say, and holds noise down. All of it on one thread: a sound system can take
//! its time to answer, and two at once confuse some of them.

use livekit::prelude::{PlatformAudio, RtcAudioSource};
use std::sync::mpsc::{Sender, channel};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub mics: Vec<Device>,
    pub speakers: Vec<Device>,
}

enum Do {
    Look,
    Mic(String),
    Speaker(String),
    /// Whether the microphone is open. Closed, the system's own sign for it goes off too.
    Open(bool),
}

/// Dropping it lets go of both.
pub struct Sound {
    tx: Sender<Do>,
}

impl Sound {
    /// `ready` hears whether there's a sound system at all, `found` what's plugged in.
    pub fn start(ready: impl FnOnce(bool) + Send + 'static, found: impl Fn(Devices) + Send + 'static) -> Sound {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let a = match PlatformAudio::new() {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("tubcal: calls: no sound: {e}");
                    ready(false);
                    return;
                }
            };
            ready(true);
            for d in rx {
                let r = match d {
                    Do::Look => {
                        found(look(&a));
                        Ok(())
                    }
                    Do::Mic(id) => match a.recording_devices().find(|d| named(d.id.as_str(), &id)) {
                        Some(d) => a.switch_recording_device(&d.id),
                        None => Ok(()),
                    },
                    Do::Speaker(id) => match a.playout_devices().find(|d| named(d.id.as_str(), &id)) {
                        Some(d) => a.switch_playout_device(&d.id),
                        None => Ok(()),
                    },
                    Do::Open(true) => a.start_recording(),
                    Do::Open(false) => a.stop_recording(),
                };
                if let Err(e) = r {
                    eprintln!("tubcal: calls: sound: {e}");
                }
            }
        });
        Sound { tx }
    }

    fn ask(&self, d: Do) {
        let _ = self.tx.send(d);
    }
    pub fn look(&self) {
        self.ask(Do::Look);
    }
    /// An empty one is the system's own choice.
    pub fn mic(&self, id: &str) {
        self.ask(Do::Mic(id.into()));
    }
    pub fn speaker(&self, id: &str) {
        self.ask(Do::Speaker(id.into()));
    }
    pub fn open(&self, on: bool) {
        self.ask(Do::Open(on));
    }
}

/// The first in the list is what the system would take.
fn named(has: &str, want: &str) -> bool {
    want.is_empty() || has == want
}

fn look(a: &PlatformAudio) -> Devices {
    let tidy = |id: String, name: String| {
        // the one the system would take, as WebRTC writes it
        let name = match name.trim().strip_prefix("default: ") {
            Some(of) => format!("Default · {of}"),
            None => name.trim().to_string(),
        };
        Device { id, name }
    };
    let mut d = Devices {
        mics: a.recording_devices().map(|d| tidy(d.id.as_str().into(), d.name)).collect(),
        speakers: a.playout_devices().map(|d| tidy(d.id.as_str().into(), d.name)).collect(),
    };
    // Linux lists every loudspeaker once more as something to record from
    d.mics.retain(|m| !m.name.starts_with("Monitor of "));
    d
}

/// What a track of your own is made from.
pub fn source() -> RtcAudioSource {
    RtcAudioSource::Device
}
