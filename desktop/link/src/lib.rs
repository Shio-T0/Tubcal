//! The link between Tubcal on a computer and Tubcal on a phone: an encrypted
//! connection (iroh) between two lasting keys that got to know each other once,
//! over a code the computer shows and the phone reads. iroh's public relays help
//! the two find each other and pass the traffic on when there's no direct way; they
//! can't read it.
//!
//! The computer (`host`) answers and never calls. The phone (`guest`) calls while
//! it's in use. What they say is in `wire`: a line for each thing asked, JSON with
//! bytes between. `journal` works out what changed on which side, and when.
//!
//! Both sides are built from this: desktop/modules/phone and android/native/computer.

pub mod code;
pub mod guest;
pub mod host;
pub mod journal;
pub mod wire;

pub use iroh;
pub use journal::{Journal, Page, Records, Want};
pub use wire::{Line, Msg};

/// Said by both; a side that's newer keeps to what the older one knows.
pub const VERSION: u32 = 1;
pub(crate) const LINK: &[u8] = b"tubcal/link/1";
pub(crate) const DOOR: &[u8] = b"tubcal/link/door/1";

/// A device's lasting key, made the first time it's asked for.
pub fn key_in(kept: Option<Vec<u8>>, keep: impl FnOnce(&[u8]) -> std::io::Result<()>) -> Result<iroh::SecretKey, String> {
    if let Some(b) = kept.and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()) {
        return Ok(iroh::SecretKey::from_bytes(&b));
    }
    let k = iroh::SecretKey::generate();
    keep(&k.to_bytes()).map_err(|e| format!("A key for the link couldn’t be kept: {e}"))?;
    Ok(k)
}

/// A name another device gave itself, fit to show: one line, no odd signs.
pub fn plain(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !matches!(*c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f | 0xfeff)).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect()
}

/// How an endpoint is made: over the internet, or for tests on this computer only.
#[derive(Clone, Copy, PartialEq)]
pub enum Reach {
    World,
    Here,
}

pub(crate) async fn bind(key: iroh::SecretKey, alpn: &[u8], reach: Reach) -> Result<iroh::Endpoint, String> {
    use iroh::endpoint::presets;
    let b = match reach {
        Reach::World => iroh::Endpoint::builder(presets::N0),
        Reach::Here => iroh::Endpoint::builder(presets::Minimal).relay_mode(iroh::RelayMode::Disabled),
    };
    b.secret_key(key).alpns(vec![alpn.to_vec()]).bind().await.map_err(|e| format!("No way out to the network: {e}"))
}
