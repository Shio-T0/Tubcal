//! Pictures and files: where a message's file is asked for, and how what a
//! picture says about you is taken out before it's sent.
//!
//! A file is known to the interface by an address of ours (`chat:<n>`), which
//! means nothing outside this process. What's fetched is kept only in the
//! account's encrypted media store; the pages' pictures are never written to
//! the disk by Tubcal's own cache.

use super::engine::{self, Live};
use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaRetentionPolicy, MediaThumbnailSettings};
use matrix_sdk::ruma::api::client::media::get_content_thumbnail::v3::Method;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{OwnedMxcUri, UInt};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Known = (String, MediaRequestParameters);

struct Book {
    by_key: HashMap<String, usize>,
    list: Vec<Known>,
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);
const PREFIX: &str = "chat:";

fn address(account: &str, r: MediaRequestParameters) -> String {
    use matrix_sdk::media::UniqueKey;
    let key = format!("{account} {}", r.unique_key());
    let mut g = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    let b = g.get_or_insert_with(|| Book { by_key: HashMap::new(), list: Vec::new() });
    let n = *b.by_key.entry(key).or_insert_with(|| {
        b.list.push((account.to_string(), r));
        b.list.len() - 1
    });
    format!("{PREFIX}{n}")
}

pub fn is_ours(url: &str) -> bool {
    url.starts_with(PREFIX)
}

fn known(url: &str) -> Option<Known> {
    let n: usize = url.strip_prefix(PREFIX)?.parse().ok()?;
    BOOK.lock().ok()?.as_ref()?.list.get(n).cloned()
}

/// The whole file.
pub fn whole(account: &str, source: &MediaSource) -> String {
    address(account, MediaRequestParameters { source: source.clone(), format: MediaFormat::File })
}

/// A picture as a conversation shows it: the smaller one that came with it, the
/// server's smaller one (it can't make one of an encrypted picture), or itself.
pub fn picture(account: &str, source: &MediaSource, small: Option<&MediaSource>, w: u32, h: u32, size: u64) -> String {
    let big = w > 1000 || h > 1000 || size > 1_500_000;
    match (big, small, source) {
        (true, Some(s), _) => whole(account, s),
        (true, None, MediaSource::Plain(_)) => scaled(account, source, Method::Scale, 800, 800),
        _ => whole(account, source),
    }
}

fn scaled(account: &str, source: &MediaSource, how: Method, w: u32, h: u32) -> String {
    let settings = MediaThumbnailSettings::with_method(how, UInt::from(w), UInt::from(h));
    address(account, MediaRequestParameters { source: source.clone(), format: MediaFormat::Thumbnail(settings) })
}

/// Somebody's or some room's picture, small.
pub fn face(account: &str, mxc: &str) -> String {
    if !mxc.starts_with("mxc://") {
        return String::new();
    }
    scaled(account, &MediaSource::Plain(OwnedMxcUri::from(mxc)), Method::Crop, 128, 128)
}

/// Biggest file that's read into memory.
const MOST: u64 = 512 * 1024 * 1024;

/// What's behind one of our addresses, decrypted.
pub async fn bytes(url: &str) -> Result<Vec<u8>, String> {
    let (account, r) = known(url).ok_or("That file isn’t known here any more.")?;
    let live = engine::need(&account)?;
    let b = live.client.media().get_media_content(&r, true).await.map_err(|e| match &e {
        matrix_sdk::Error::Io(_) => "The file is damaged: it isn’t what was sent.".to_string(),
        e => engine::words(e),
    })?;
    if b.len() as u64 > MOST { Err("That file is too big.".into()) } else { Ok(b) }
}

/// For the picture threads.
pub fn fetch(url: &str) -> Option<Vec<u8>> {
    let url = url.to_string();
    engine::rt().block_on(async move { tokio::time::timeout(Duration::from_secs(90), bytes(&url)).await.ok()?.ok() })
}

/// How long pictures and files stay in the encrypted store.
pub fn keep_tidy(l: &Arc<Live>) {
    let c = l.client.clone();
    l.keep(engine::go(async move {
        let policy = MediaRetentionPolicy::new()
            .with_max_cache_size(Some(500 * 1024 * 1024))
            .with_max_file_size(Some(40 * 1024 * 1024))
            .with_last_access_expiry(Some(Duration::from_secs(30 * 86400)));
        let _ = c.media().set_media_retention_policy(policy).await;
        let _ = c.media().clean().await;
    }));
}

/// A file about to be sent.
#[derive(Clone, Debug)]
pub struct Parcel {
    pub bytes: Arc<Vec<u8>>,
    pub name: String,
    pub mime: String,
    pub w: u32,
    pub h: u32,
    /// How long it plays, when that's known.
    pub secs: f64,
    /// A smaller JPEG, for lists and slow connections.
    pub small: Option<(Vec<u8>, u32, u32)>,
    /// What's known about whoever made it was taken out.
    pub stripped: bool,
    /// It may still say where or with what it was made, and Tubcal can't take
    /// it out of this kind of file.
    pub telling: bool,
}

impl Parcel {
    pub fn is_picture(&self) -> bool {
        self.w > 0 && self.mime.starts_with("image/")
    }
    pub fn is_video(&self) -> bool {
        self.mime.starts_with("video/")
    }
}

/// What kind of file it is, by its first bytes and then its name.
pub fn kind(b: &[u8], name: &str) -> String {
    let at = |i: usize, s: &[u8]| b.get(i..i + s.len()) == Some(s);
    let m = if at(0, b"\xff\xd8\xff") {
        "image/jpeg"
    } else if at(0, b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if at(0, b"GIF8") {
        "image/gif"
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        "image/webp"
    } else if at(4, b"ftyp") {
        match b.get(8..12) {
            Some(b"heic" | b"heix" | b"mif1" | b"msf1") => "image/heic",
            Some(b"avif" | b"avis") => "image/avif",
            Some(b"qt  ") => "video/quicktime",
            Some(b"M4A " | b"M4B ") => "audio/mp4",
            _ => "video/mp4",
        }
    } else if at(0, b"\x1aE\xdf\xa3") {
        if name.to_lowercase().ends_with(".mkv") { "video/x-matroska" } else { "video/webm" }
    } else if at(0, b"%PDF-") {
        "application/pdf"
    } else if at(0, b"OggS") {
        "audio/ogg"
    } else if at(0, b"ID3") || at(0, b"\xff\xfb") {
        "audio/mpeg"
    } else if at(0, b"fLaC") {
        "audio/flac"
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        "audio/wav"
    } else if at(0, b"PK\x03\x04") {
        "application/zip"
    } else if at(0, b"II*\0") || at(0, b"MM\0*") {
        "image/tiff"
    } else {
        match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
            "txt" | "md" | "log" => "text/plain",
            "csv" => "text/csv",
            "json" => "application/json",
            _ => "application/octet-stream",
        }
    };
    m.to_string()
}

/// Gets a file ready. `keep`: leave in what it says about you.
pub fn prepare(bytes: Vec<u8>, name: &str, keep: bool) -> Parcel {
    let mime = kind(&bytes, name);
    let mut p = Parcel { bytes: Arc::new(vec![]), name: super::rooms::clean(name), mime, w: 0, h: 0, secs: 0.0, small: None, stripped: false, telling: false };
    let mut bytes = bytes;
    if !keep {
        match strip(&bytes, &p.mime) {
            Some(b) => {
                bytes = b;
                p.stripped = true;
            }
            None => p.telling = p.mime.starts_with("image/") || p.mime.starts_with("video/"),
        }
    }
    if p.mime.starts_with("image/") {
        let turned = turn_of(&bytes);
        if let Ok(img) = image::load_from_memory(&bytes) {
            let img = apply(img, turned);
            (p.w, p.h) = (img.width(), img.height());
            if p.w > 800 || p.h > 800 || bytes.len() > 400_000 {
                let s = img.thumbnail(800, 800);
                let mut out = std::io::Cursor::new(vec![]);
                if s.to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)).is_ok() {
                    let (w, h) = (s.width(), s.height());
                    // a see-through picture has none: on paper it would turn black
                    if !img.color().has_alpha() || opaque(&s) {
                        p.small = Some((out.into_inner(), w, h));
                    }
                }
            }
        }
    }
    if p.stripped && (p.mime.starts_with("image/") || p.mime.starts_with("video/")) {
        // a camera's file names count your pictures, and a phone's say when
        let end = match p.mime.as_str() {
            "image/jpeg" => "jpg",
            "video/quicktime" => "mov",
            m => m.split('/').nth(1).unwrap_or("bin"),
        };
        p.name = format!("{}.{end}", if p.mime.starts_with("image/") { "picture" } else { "video" });
    }
    p.bytes = Arc::new(bytes);
    p
}

fn opaque(img: &image::DynamicImage) -> bool {
    img.to_rgba8().pixels().all(|p| p.0[3] == 255)
}

fn apply(img: image::DynamicImage, turn: u16) -> image::DynamicImage {
    match turn {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Takes out what a picture or a video says about where, when and with what it
/// was made. The picture itself isn't touched, and stays the right way up.
/// None: Tubcal doesn't know how to for this kind.
pub fn strip(b: &[u8], mime: &str) -> Option<Vec<u8>> {
    match mime {
        "image/jpeg" => strip_jpeg(b),
        "image/png" => strip_png(b),
        "image/webp" => strip_webp(b),
        "image/gif" => Some(strip_gif(b)),
        "video/mp4" | "video/quicktime" => strip_mp4(b),
        m if m.starts_with("image/") || m.starts_with("video/") => None,
        _ => None,
    }
}

/// Which way up a JPEG says it goes: 1 to 8.
fn turn_of(b: &[u8]) -> u16 {
    let mut i = 2;
    while b.get(i) == Some(&0xff) && i + 4 <= b.len() {
        let (m, len) = (b[i + 1], usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]])));
        if m == 0xda || len < 2 {
            break;
        }
        if m == 0xe1
            && let Some(x) = b.get(i + 4..i + 2 + len)
            && let Some(t) = x.strip_prefix(b"Exif\0\0")
        {
            return exif_turn(t).unwrap_or(1);
        }
        i += 2 + len;
    }
    1
}

fn exif_turn(t: &[u8]) -> Option<u16> {
    let little = t.get(..2)? == b"II";
    let u16_at = |i: usize| t.get(i..i + 2).map(|x| if little { u16::from_le_bytes([x[0], x[1]]) } else { u16::from_be_bytes([x[0], x[1]]) });
    let u32_at = |i: usize| t.get(i..i + 4).map(|x| if little { u32::from_le_bytes([x[0], x[1], x[2], x[3]]) } else { u32::from_be_bytes([x[0], x[1], x[2], x[3]]) });
    let ifd = u32_at(4)? as usize;
    for k in 0..usize::from(u16_at(ifd)?).min(200) {
        let e = ifd + 2 + k * 12;
        if u16_at(e)? == 0x0112 {
            return u16_at(e + 8).filter(|v| (1..=8).contains(v));
        }
    }
    None
}

fn strip_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let turn = turn_of(b);
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(b.get(..2)?);
    if turn > 1 {
        // only this: which way up
        out.extend_from_slice(b"\xff\xe1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
        out.extend_from_slice(&turn.to_be_bytes());
        out.extend_from_slice(b"\0\0\0\0\0\0");
    }
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xff {
            return None;
        }
        let m = *b.get(i + 1)?;
        if m == 0xff {
            i += 1;
            continue;
        }
        if m == 0xda {
            // the picture itself. What some phones hang on after its end (a
            // second picture, a film) goes
            let rest = &b[i..];
            let end = end_of_scan(rest)?;
            out.extend_from_slice(&rest[..end]);
            return Some(out);
        }
        let len = usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
        if len < 2 {
            return None;
        }
        let seg = b.get(i..i + 2 + len)?;
        // kept: what's needed to draw it. APP0 (JFIF), APP2 when it's the
        // colours, APP14 (Adobe's colour kind); no other APPn, no comments
        let keep = match m {
            0xe0 => seg.get(4..9) == Some(b"JFIF\0"),
            0xe2 => seg.get(4..16) == Some(b"ICC_PROFILE\0"),
            0xee => true,
            0xe1..=0xef | 0xfe => false,
            _ => true,
        };
        if keep {
            out.extend_from_slice(seg);
        }
        i += 2 + len;
    }
}

/// Where the last scan ends, its end mark included. A progressive JPEG has
/// several, with tables between them.
fn end_of_scan(b: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] != 0xff {
            i += 1;
            continue;
        }
        match b[i + 1] {
            0xd9 => return Some(i + 2),
            0x00 | 0xd0..=0xd7 | 0xff => i += if b[i + 1] == 0xff { 1 } else { 2 },
            _ => {
                let len = usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
                i += 2 + len.max(2);
            }
        }
    }
    None
}

fn strip_png(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.get(..8)?.to_vec();
    let mut i = 8;
    loop {
        let len = u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize;
        let kind = b.get(i + 4..i + 8)?;
        let chunk = b.get(i..i.checked_add(len)?.checked_add(12)?)?;
        if !matches!(kind, b"eXIf" | b"tEXt" | b"iTXt" | b"zTXt" | b"tIME") {
            out.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return Some(out);
        }
        i += len + 12;
    }
}

fn strip_webp(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.get(..12)?.to_vec();
    let mut i = 12;
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let end = i.checked_add(8)?.checked_add(len)?;
        let mut chunk = b.get(i..end)?.to_vec();
        if len % 2 == 1 {
            chunk.push(0);
        }
        match &b[i..i + 4] {
            b"EXIF" | b"XMP " => {}
            b"VP8X" => {
                // its flags no longer promise them
                *chunk.get_mut(8)? &= !0b0000_1100;
                out.extend_from_slice(&chunk);
            }
            _ => out.extend_from_slice(&chunk),
        }
        i = end + len % 2;
    }
    let n = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&n.to_le_bytes());
    Some(out)
}

/// A GIF's comments. (It has no room for a place or a camera.)
fn strip_gif(b: &[u8]) -> Vec<u8> {
    fn walk(b: &[u8]) -> Option<Vec<u8>> {
        let table = |flags: u8| if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0 };
        let mut i = 13 + table(*b.get(10)?);
        let mut out = b.get(..i)?.to_vec();
        let blocks = |mut i: usize| -> Option<usize> {
            while *b.get(i)? != 0 {
                i += 1 + usize::from(b[i]);
            }
            Some(i + 1)
        };
        loop {
            let from = i;
            match *b.get(i)? {
                0x3b => {
                    out.push(0x3b);
                    return Some(out);
                }
                0x21 => {
                    let label = *b.get(i + 1)?;
                    i = blocks(i + 2)?;
                    // XMP comes as an application block of its own
                    let xmp = label == 0xff && b.get(from + 3..from + 11) == Some(b"XMP Data");
                    if label != 0xfe && !xmp {
                        out.extend_from_slice(b.get(from..i)?);
                    }
                }
                0x2c => {
                    i = blocks(i + 10 + table(*b.get(i + 9)?) + 1)?;
                    out.extend_from_slice(b.get(from..i)?);
                }
                _ => return None,
            }
        }
    }
    walk(b).unwrap_or_else(|| b.to_vec())
}

/// A video's boxes keep their places and sizes (the picture's own addresses
/// count on them): what says where or when is overwritten where it stands.
fn strip_mp4(b: &[u8]) -> Option<Vec<u8>> {
    fn boxes(b: &mut [u8], from: usize, to: usize, depth: u32) -> Option<()> {
        let mut i = from;
        while i + 8 <= to {
            let mut head = 8;
            let mut size = u64::from(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
            if size == 1 {
                size = u64::from_be_bytes(b.get(i + 8..i + 16)?.try_into().ok()?);
                head = 16;
            } else if size == 0 {
                size = (to - i) as u64;
            }
            let end = i.checked_add(usize::try_from(size).ok()?)?;
            if size < head as u64 || end > to {
                return None;
            }
            let kind: [u8; 4] = b[i + 4..i + 8].try_into().ok()?;
            match &kind {
                b"moov" | b"trak" | b"mdia" if depth < 6 => boxes(b, i + head, end, depth + 1)?,
                b"udta" | b"meta" | b"uuid" => {
                    b[i + 4..i + 8].copy_from_slice(b"free");
                    b[i + head..end].fill(0);
                }
                b"mvhd" | b"tkhd" | b"mdhd" => {
                    // when it was made and changed: 4 bytes each, or 8
                    let n = if *b.get(i + head)? == 1 { 16 } else { 8 };
                    b.get_mut(i + head + 4..i + head + 4 + n)?.fill(0);
                }
                _ => {}
            }
            i = end;
        }
        Some(())
    }
    let mut out = b.to_vec();
    let n = out.len();
    boxes(&mut out, 0, n, 0)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbImage};

    fn picture(f: ImageFormat) -> Vec<u8> {
        let img = RgbImage::from_fn(40, 20, |x, y| image::Rgb([(x * 6) as u8, (y * 12) as u8, 90]));
        let mut out = std::io::Cursor::new(vec![]);
        img.write_to(&mut out, f).unwrap();
        out.into_inner()
    }

    fn has(b: &[u8], s: &[u8]) -> bool {
        b.windows(s.len()).any(|w| w == s)
    }

    /// A JPEG that says where it was taken and that it goes on its side.
    fn telling_jpeg() -> Vec<u8> {
        let plain = picture(ImageFormat::Jpeg);
        let mut exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        exif.extend_from_slice(b"GPS 48.8584 N 2.2945 E, Camera 123");
        let mut b = plain[..2].to_vec();
        b.extend_from_slice(b"\xff\xe1");
        b.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        b.extend_from_slice(&exif);
        b.extend_from_slice(b"\xff\xfe\x00\x0cBy Someone");
        b.extend_from_slice(&plain[2..]);
        b.extend_from_slice(b"MotionPhoto with sound");
        b
    }

    #[test]
    fn a_jpeg_keeps_its_picture_and_its_way_up_and_nothing_else() {
        let b = telling_jpeg();
        assert_eq!(turn_of(&b), 6);
        let s = strip(&b, "image/jpeg").unwrap();
        for word in [&b"GPS"[..], b"Camera", b"Someone", b"MotionPhoto"] {
            assert!(has(&b, word) && !has(&s, word));
        }
        assert_eq!(turn_of(&s), 6);
        assert_eq!(image::load_from_memory(&s).unwrap().to_rgb8(), image::load_from_memory(&b).unwrap().to_rgb8());
        // and the sizes that are sent are those of the picture the right way up
        let p = prepare(b, "IMG_20261222_101500.jpg", false);
        assert_eq!((p.w, p.h, p.stripped, p.name.as_str()), (20, 40, true, "picture.jpg"));
    }

    #[test]
    fn a_png_and_a_webp_lose_their_notes() {
        let b = picture(ImageFormat::Png);
        let mut t = b[..33].to_vec();
        for (kind, body) in [(b"tEXt", &b"Author\0Someone"[..]), (b"eXIf", b"MM\0*GPS")] {
            t.extend_from_slice(&(body.len() as u32).to_be_bytes());
            t.extend_from_slice(kind);
            t.extend_from_slice(body);
            t.extend_from_slice(&[0; 4]);
        }
        t.extend_from_slice(&b[33..]);
        assert_eq!(strip(&t, "image/png").unwrap(), b);

        let mut w = b"RIFF\0\0\0\0WEBP".to_vec();
        w.extend_from_slice(b"VP8X\x0a\0\0\0\x0c\0\0\0\0\0\0\0\0\0");
        w.extend_from_slice(b"EXIF\x03\0\0\0GPS\0");
        w.extend_from_slice(b"VP8 \x02\0\0\0ab");
        let s = strip(&w, "image/webp").unwrap();
        assert!(!has(&s, b"GPS") && has(&s, b"VP8 ") && s[20] == 0);
        assert_eq!(u32::from_le_bytes(s[4..8].try_into().unwrap()) as usize, s.len() - 8);
    }

    #[test]
    fn a_video_loses_its_place_and_date_but_no_byte_moves() {
        let bx = |kind: &[u8], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend_from_slice(kind);
            b.extend_from_slice(body);
            b
        };
        let mvhd = bx(b"mvhd", b"\0\0\0\0\xaa\xaa\xaa\xaa\xbb\xbb\xbb\xbbrest");
        let udta = bx(b"udta", &bx(b"\xa9xyz", b"+48.8584+002.2945/"));
        let moov = bx(b"moov", &[mvhd, udta].concat());
        let b = [bx(b"ftyp", b"isom\0\0\0\0"), bx(b"mdat", b"udta is a word here"), moov].concat();
        let s = strip(&b, "video/mp4").unwrap();
        assert_eq!(s.len(), b.len());
        assert!(!has(&s, b"48.8584") && !has(&s, b"\xaa\xaa") && has(&s, b"udta is a word here") && has(&s, b"rest"));
        // one that can't be read is said to be so, not sent as if it were clean
        assert!(strip(&b[..b.len() - 3], "video/mp4").is_none());
    }

    #[test]
    fn a_kind_it_cannot_clean_is_said_to_tell() {
        let p = prepare(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec(), "IMG_1.HEIC", false);
        assert!(p.telling && !p.stripped && p.name == "IMG_1.HEIC");
        let p = prepare(b"%PDF-1.7".to_vec(), "plan.pdf", false);
        assert!(!p.telling && p.name == "plan.pdf" && p.mime == "application/pdf");
    }

    #[test]
    fn a_file_is_what_it_begins_with_not_what_it_is_called() {
        assert_eq!(kind(b"\xff\xd8\xff\xe0", "notes.txt"), "image/jpeg");
        assert_eq!(kind(b"MZ\x90", "holiday.jpg"), "application/octet-stream");
    }
}
