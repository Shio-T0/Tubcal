//! A picture seen large, and files on their way out: opened from a folder that
//! goes when Tubcal closes, or saved where you say.

use super::*;
use crate::Look;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::path::PathBuf;

/// Pictures larger than this are made smaller for the page.
const LARGE: u32 = 3200;

fn g() -> Look<'static> {
    ui().global::<Look>()
}

thread_local! {
    static AT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A picture's pixels, turned the right way up. Limits keep a small file from
/// unfolding into all the memory there is.
fn pixels(bytes: &[u8], most: u32) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    use image::ImageDecoder;
    let mut r = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut l = image::Limits::default();
    l.max_image_width = Some(20_000);
    l.max_image_height = Some(20_000);
    l.max_alloc = Some(400 * 1024 * 1024);
    r.limits(l);
    let mut d = r.into_decoder().ok()?;
    let turn = d.orientation().ok();
    let mut i = image::DynamicImage::from_decoder(d).ok()?;
    if let Some(t) = turn {
        i.apply_orientation(t);
    }
    if i.width() > most || i.height() > most {
        i = i.resize(most, most, image::imageops::FilterType::CatmullRom);
    }
    let i = i.into_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(i.as_raw(), i.width(), i.height()))
}

pub fn decode(bytes: &[u8], most: u32) -> Option<Image> {
    pixels(bytes, most).map(Image::from_rgba8)
}

pub fn open(key: &str) {
    let l = talk::pictures();
    let g = g();
    let Some(at) = l.iter().position(|p| p.0 == key) else { return };
    AT.with(|a| *a.borrow_mut() = key.to_string());
    if !g.get_shown() {
        // out of the message's field, so the keys are the picture's
        tubcal_core::take_keys();
    }
    g.set_shown(true);
    g.set_name(ss(&l[at].2));
    g.set_who(ss(&l[at].3));
    g.set_has_prev(at > 0);
    g.set_has_next(at + 1 < l.len());
    g.set_picture(Image::default());
    g.set_loading(true);
    let (url, key) = (l[at].1.clone(), key.to_string());
    engine::ask(
        async move {
            let b = media::bytes(&url).await?;
            tokio::task::spawn_blocking(move || pixels(&b, LARGE).ok_or_else(|| "That picture can't be read.".to_string())).await.map_err(|e| e.to_string())?
        },
        move |r| {
            let g = ui().global::<Look>();
            if AT.with(|a| *a.borrow() != key) || !g.get_shown() {
                return;
            }
            g.set_loading(false);
            match r {
                Ok(p) => g.set_picture(Image::from_rgba8(p)),
                Err(e) => {
                    close();
                    toast::bad(&e);
                }
            }
        },
    );
}

pub fn close() {
    let g = g();
    g.set_shown(false);
    g.set_picture(Image::default());
    AT.with(|a| a.borrow_mut().clear());
    tubcal_core::take_keys();
}

pub fn step(by: i32) {
    let l = talk::pictures();
    let Some(at) = AT.with(|a| l.iter().position(|p| p.0 == *a.borrow())) else { return };
    if let Some(n) = at.checked_add_signed(by as isize).and_then(|n| l.get(n)) {
        open(&n.0);
    }
}

pub fn save_shown() {
    let key = AT.with(|a| a.borrow().clone());
    ui().global::<Talk>().invoke_save_file(ss(key));
}

// ── files ────────────────────────────────────────────────────────────────────

/// A name that is only a name: no folders, nothing unseen, not too long, and
/// its ending is what it looks like.
pub fn safe_name(name: &str) -> String {
    let n: String = name
        .chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{ad}'))
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let n = n.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    let n = if n.chars().count() > 120 {
        let (stem, ext) = n.rsplit_once('.').filter(|(_, e)| e.len() <= 8).unwrap_or((n.as_str(), ""));
        let stem: String = stem.chars().take(100).collect();
        if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
    } else {
        n
    };
    let stem = n.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if n.is_empty() {
        "file".into()
    } else if reserved {
        format!("_{n}")
    } else {
        n
    }
}

/// Where a file waits for the program that opens it: in memory where the system
/// has such a place, and only this account's.
fn waiting() -> PathBuf {
    let run = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| cfg!(target_os = "linux") && p.is_dir());
    match run {
        Some(r) => r.join("tubcal-chat"),
        None => local::cache_dir().join("chat-open"),
    }
}

pub fn clear_files() {
    let _ = std::fs::remove_dir_all(waiting());
}

pub fn open_bytes(name: String, bytes: Vec<u8>) {
    if tubcal_core::desk::runs_code(&name) {
        toast::say("Files that can run things are saved, not opened from here.");
        return save_bytes(name, bytes);
    }
    pool::interactive(
        move || {
            // a folder of its own: two files may have one name
            let dir = waiting().join(vault::new_id()?);
            vault::private_dir(&waiting())?;
            vault::private_dir(&dir)?;
            let to = dir.join(&name);
            local::write_private(&to, &bytes, false).map_err(|e| e.to_string())?;
            Ok::<_, String>(to)
        },
        |r| match r {
            Ok(p) => tubcal_core::desk::open_file(&p),
            Err(e) => toast::bad(&format!("Couldn't put the file where it can be opened ({e}).")),
        },
    );
}

pub fn save_bytes(name: String, bytes: Vec<u8>) {
    save(&name, bytes, || {});
}

pub fn save(name: &str, bytes: Vec<u8>, done: impl FnOnce() + Send + 'static) {
    let name = name.to_string();
    std::thread::spawn(move || {
        let picked = rfd::FileDialog::new().set_file_name(&name).set_directory(tubcal_core::desk::downloads()).save_file();
        let Some(p) = picked else { return };
        let r = std::fs::write(&p, &bytes);
        let _ = slint::invoke_from_event_loop(move || match r {
            Ok(()) => {
                done();
                toast::say(&format!("Saved {}", p.display()));
            }
            Err(e) => toast::bad(&format!("Couldn't save it ({e}).")),
        });
    });
}

pub fn init() {
    let g = g();
    g.on_close(close);
    g.on_step(step);
    g.on_save(save_shown);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_is_only_a_name() {
        for (a, b) in [
            ("../../.bashrc", "_.._.bashrc"),
            ("notes.pdf", "notes.pdf"),
            ("a/b\\c:d.txt", "a_b_c_d.txt"),
            // this one shows as "annexe.pdf" and is a program
            ("ann\u{202e}fdp.exe", "annfdp.exe"),
            ("  ", "file"),
            (".hidden", "hidden"),
            ("con.txt", "_con.txt"),
            ("trailing. . ", "trailing"),
        ] {
            assert_eq!(safe_name(a), b, "{a:?}");
        }
        let long = safe_name(&format!("{}.pdf", "あ".repeat(400)));
        assert!(long.ends_with(".pdf") && long.chars().count() <= 104);
    }

    #[test]
    fn a_picture_that_says_it_is_huge_is_refused() {
        assert!(pixels(b"not a picture", 100).is_none());
        let mut b = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(400, 100).write_to(&mut b, image::ImageFormat::Png).unwrap();
        let p = pixels(b.get_ref(), 200).unwrap();
        assert_eq!((p.width(), p.height()), (200, 50));
        // a header that claims 60000 × 60000
        let mut huge = b.into_inner();
        huge[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        assert!(pixels(&huge, 200).is_none());
    }
}
